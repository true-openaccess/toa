#!/usr/bin/env python3
"""Builds, checks, packages, and publishes the TOA Agent Skill (skills/toa/).

The skill follows the Agent Skills specification (SKILL.md plus references/, examples/,
LICENSE.md, and LICENSES/). Generated files stay in sync with their authoritative sources:
- references/commands.md: from `toa --help`, `toa-<prefix> --help`, and crates/toa-core/codes.jsonl
- references/formats.md: from spec/0.3/en/{ch03,ch05}.md, spec/0.3/types/*.schema.json
- LICENSES/*.txt: from LICENSES/*.txt at the repository root
- examples/official/**: from examples/official/** at the repository root

Release archives (`--package`) bundle the skill folder together with `toa`, the nine standard
type tools under `bin/`, and `THIRD-PARTY-LICENSES.txt` inside top-level `toa/`.
Standard library only (Python 3.10+)."""

from __future__ import annotations

import argparse
import difflib
import hashlib
import json
import os
import re
import shlex
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]  # toa/
SKILL = ROOT / "skills" / "toa"
SPEC_EN = ROOT / "spec" / "0.3" / "en"
SPEC_TYPES = ROOT / "spec" / "0.3" / "types"
CODES_JSONL = ROOT / "crates" / "toa-core" / "codes.jsonl"
SITE_SRC = ROOT / "site" / "src"
REPO_EXAMPLES_OFFICIAL = ROOT / "examples" / "official"

STANDARD = "0.3"
SITE_URL = "https://true-openaccess.github.io/toa/"
GITHUB_URL = "https://github.com/true-openaccess/toa"
RELEASES_LATEST_DL = f"{GITHUB_URL}/releases/latest/download"

# Standard types in chapter order (chapters 12 to 20).
STANDARD_TYPES = (
    ("ifc", 12, "Interface (module definition)"),
    ("ckt", 13, "Circuit (netlist)"),
    ("tbn", 14, "Testbench"),
    ("tpl", 15, "Test plan"),
    ("evd", 16, "Evidence record"),
    ("adp", 17, "Adapter"),
    ("doc", 18, "Document"),
    ("lib", 19, "Frozen library"),
    ("lay", 20, "Layout"),
)
TYPE_PREFIXES = tuple(p for p, _, _ in STANDARD_TYPES)
ALL_BINS = ("toa",) + tuple(f"toa-{p}" for p in sorted(TYPE_PREFIXES))
LICENSE_TEXTS = ("MIT", "CC-BY-4.0", "CC0-1.0")

RELEASE_TARGETS = (
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
    "x86_64-pc-windows-msvc",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
)

ALLOWED_FRONT = {"name", "description", "license", "compatibility", "metadata", "allowed-tools"}
FENCE = re.compile(r"^(```+)([^\n]*)\n(.*?)^\1[ \t]*$", re.M | re.S)
INTERNAL_LEAK_RE = re.compile(r"(?:[A-Za-z]:\\|/home/[a-zA-Z0-9._-]+/|/Users/[a-zA-Z0-9._-]+/)")
DEFAULT_ZIP_EPOCH = 1796169600  # 2026-12-02T00:00:00Z fallback when git is unavailable


class Failed(Exception):
    pass


def read_text(path: Path) -> str:
    return path.read_bytes().decode("utf-8").replace("\r\n", "\n")


def write_lf(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(text.replace("\r\n", "\n").encode("utf-8"))


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def cargo_version(root: Path = ROOT) -> str:
    text = read_text(root / "Cargo.toml")
    m = re.search(r'^\[workspace\.package\]\s*(?:[^\[]*?)^version\s*=\s*"([^"]+)"', text, re.M | re.S)
    if not m:
        raise Failed("Cargo.toml: could not find [workspace.package] version")
    return m.group(1)


# --- finding and running toa ------------------------------------------------------------------------

def find_toa(given: str | None) -> Path:
    """Locate `toa`: --toa, else $TOA, else CARGO_TARGET_DIR, else toa/target, else PATH."""
    exe = ".exe" if os.name == "nt" else ""
    candidates: list[str | Path | None] = [given, os.environ.get("TOA")]
    ctd = os.environ.get("CARGO_TARGET_DIR")
    if ctd:
        candidates += [Path(ctd) / "debug" / f"toa{exe}", Path(ctd) / "release" / f"toa{exe}"]
    candidates += [
        ROOT / "target" / "debug" / f"toa{exe}",
        ROOT / "target" / "release" / f"toa{exe}",
        shutil.which("toa"),
    ]
    for cand in candidates:
        if cand and Path(cand).is_file():
            return Path(cand).resolve()
    raise Failed("no toa binary found: build with `cargo build --locked -p toa-cli` or pass --toa PATH")


def run_cmd(argv: list[str], cwd: Path | None = None, env: dict[str, str] | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(argv, cwd=cwd, env=env, capture_output=True, text=True, encoding="utf-8")


def toa_version_info(toa: Path) -> dict:
    r = run_cmd([str(toa), "--version", "--json"])
    if r.returncode != 0:
        raise Failed(f"{toa} --version --json failed (exit {r.returncode}):\n{r.stderr or r.stdout}")
    lines = [json.loads(line) for line in r.stdout.splitlines() if line.strip()]
    ver = next((rec for rec in lines if rec.get("kind") == "version"), None)
    if not ver:
        raise Failed(f"{toa} --version --json emitted no version record:\n{r.stdout}")
    return ver


# --- generators -------------------------------------------------------------------------------------

def generate_commands_md(toa: Path) -> str:
    """Generate references/commands.md from `toa --help`, `toa-<prefix> --help`, and codes.jsonl."""
    info = toa_version_info(toa)
    ver = info["version"]
    std = info["toa"]

    r = run_cmd([str(toa), "--help"])
    if r.returncode != 0:
        raise Failed(f"{toa} --help failed:\n{r.stderr or r.stdout}")
    core_help = r.stdout.replace("\r\n", "\n").rstrip()

    out = [
        f"# `toa` {ver} command and diagnostic reference",
        "",
        "<!-- Generated by scripts/skill/build.py from `toa --help`, `toa-<prefix> --help`, "
        "and crates/toa-core/codes.jsonl. Edit those, not this file. -->",
        "",
        f"Reference CLI output for **`toa` {ver} (TOA {std})**. Every command and type tool "
        "accepts global options before or after the subcommand and supports `--json` for "
        "JSON Lines output. License: MIT (see `../LICENSE.md`).",
        "",
        "## Core CLI (`toa`)",
        "",
        "```text",
        core_help,
        "```",
        "",
        "## Type tools (`toa-<prefix>`)",
        "",
        "Each standard type ships a companion executable `toa-<prefix>` in the same directory "
        "as `toa`. Invoke directly (`toa-ckt check ...`) or through the core dispatcher "
        "(`toa ckt check ...`).",
        "",
    ]

    exe = ".exe" if toa.suffix.lower() == ".exe" else ""
    for prefix, ch, label in STANDARD_TYPES:
        tool_bin = toa.parent / f"toa-{prefix}{exe}"
        if not tool_bin.is_file():
            raise Failed(f"missing sibling type tool {tool_bin}")
        rt = run_cmd([str(tool_bin), "--help"])
        if rt.returncode != 0:
            raise Failed(f"{tool_bin} --help failed:\n{rt.stderr or rt.stdout}")
        out += [
            f"### `toa-{prefix}` — {label} (chapter {ch})",
            "",
            "```text",
            rt.stdout.replace("\r\n", "\n").rstrip(),
            "```",
            "",
        ]

    # Diagnostic codes from crates/toa-core/codes.jsonl
    codes = []
    for raw in read_text(CODES_JSONL).splitlines():
        raw = raw.strip()
        if not raw:
            continue
        obj = json.loads(raw)
        if "code" in obj:
            codes.append(obj)

    out += [
        "## Diagnostic codes (`crates/toa-core/codes.jsonl`)",
        "",
        "Codes prefixed with `E_` are errors, `W_` warnings, and `I_` informational messages "
        "at their default severity. In `--json` diagnostics, `level` gives the effective "
        "severity for that command (for example, content-check errors drop to warnings in "
        "`toa check --types` and to info in `toa verify --types`). Codes with `raise: true` "
        "may be escalated by a `--rules` table.",
        "",
        "| Code | Default level | Spec | Raise | Meaning |",
        "| --- | --- | --- | --- | --- |",
    ]
    for c in codes:
        spec = c.get("spec") or "–"
        raise_s = "yes" if c.get("raise") else "no"
        meaning = str(c.get("meaning", "")).replace("|", "\\|")
        out.append(f"| `{c['code']}` | `{c['level']}` | {spec} | {raise_s} | {meaning} |")
    out.append("")
    return "\n".join(out)


def extract_md_section(text: str, heading: str) -> str:
    """Extract a Markdown section starting with exact `heading` line up to the next heading of equal or higher level."""
    lines = text.splitlines()
    level = len(heading) - len(heading.lstrip("#"))
    try:
        start = next(i for i, l in enumerate(lines) if l.strip() == heading.strip())
    except StopIteration:
        raise Failed(f"heading not found: {heading!r}") from None
    end = len(lines)
    for i in range(start + 1, len(lines)):
        m = re.match(r"^(#+)\s+", lines[i])
        if m and len(m.group(1)) <= level:
            end = i
            break
    return "\n".join(lines[start:end]).rstrip()


def _collect_marks(node: object, path: str = "") -> list[tuple[str, dict]]:
    """Walk a JSON Schema and collect `(field_path, {toa*: val})` annotations."""
    found: list[tuple[str, dict]] = []
    if isinstance(node, dict):
        marks = {k: v for k, v in node.items() if k.startswith("toa")}
        if marks:
            found.append((path or "(root)", marks))
        props = node.get("properties")
        if isinstance(props, dict):
            for k, v in props.items():
                child = f"{path}.{k}" if path else k
                found.extend(_collect_marks(v, child))
        pnames = node.get("propertyNames")
        if isinstance(pnames, dict):
            found.extend(_collect_marks(pnames, f"{path}.<key>" if path else "<key>"))
        addl = node.get("additionalProperties")
        if isinstance(addl, dict):
            found.extend(_collect_marks(addl, f"{path}.*" if path else "*"))
        items = node.get("items")
        if isinstance(items, dict):
            found.extend(_collect_marks(items, f"{path}[]" if path else "[]"))
        for branch_key in ("anyOf", "oneOf", "allOf"):
            branches = node.get(branch_key)
            if isinstance(branches, list):
                for b in branches:
                    found.extend(_collect_marks(b, path))
        for cond_key in ("then", "else"):
            sub = node.get(cond_key)
            if isinstance(sub, dict):
                # Label conditional kind branches when present in sibling `if`.
                label = path
                if_node = node.get("if")
                if isinstance(if_node, dict):
                    kind_const = (if_node.get("properties") or {}).get("kind", {}).get("const")
                    if kind_const:
                        label = f"[kind={kind_const}]" if not path else f"{path}[kind={kind_const}]"
                found.extend(_collect_marks(sub, label))
    return found


def _dedupe_marks(items: list[tuple[str, dict]]) -> list[tuple[str, dict]]:
    seen = set()
    out = []
    for p, m in items:
        key = (p, json.dumps(m, sort_keys=True))
        if key not in seen:
            seen.add(key)
            out.append((p, m))
    return out


def _schema_summary_lines(prefix: str, ch: int, label: str) -> list[str]:
    schema_path = SPEC_TYPES / f"{prefix}.schema.json"
    if prefix == "doc" and not schema_path.exists():
        return [
            f"### `{prefix}` — {label} (chapter {ch})",
            "",
            f"- Type file: none (`{prefix}` has no `{prefix}.yaml`; only `toa.yaml`, `README.md`, and attachments).",
            "",
        ]
    s = json.loads(read_text(schema_path))
    lines = [
        f"### `{prefix}` — {label} (chapter {ch})",
        "",
        f"- Type file: `{prefix}.yaml` (schema: `{schema_path.relative_to(ROOT).as_posix()}`)",
    ]
    req = s.get("required", [])
    props = list((s.get("properties") or {}).keys())
    if req:
        lines.append("- Required top-level fields: " + ", ".join(f"`{k}`" for k in req))
    opt = [k for k in props if k not in req]
    if opt:
        lines.append("- Optional top-level fields: " + ", ".join(f"`{k}`" for k in opt))
    # Kind-conditioned branches (e.g., evd kind=sim / kind=mc, adp kind=ifc)
    for branch in s.get("allOf", []):
        if_node = branch.get("if", {})
        then_node = branch.get("then", {})
        kind_const = (if_node.get("properties") or {}).get("kind", {}).get("const")
        if kind_const and isinstance(then_node, dict):
            t_req = then_node.get("required", [])
            t_props = list((then_node.get("properties") or {}).keys())
            choices = [case.get("required", []) for case in then_node.get("oneOf", [])]
            required = [f"`{k}`" for k in t_req]
            if choices and all(choices):
                groups = ["(" + ", ".join(f"`{k}`" for k in fields) + ")" for fields in choices]
                required.append("exactly one of " + " or ".join(groups))
                conditional = {k for fields in choices for k in fields}
            else:
                conditional = set()
            t_opt = [k for k in t_props if k not in t_req and k not in conditional]
            req_s = ", ".join(required) or "none"
            opt_s = ", ".join(f"`{k}`" for k in t_opt) if t_opt else "none"
            lines.append(f"- When `kind: {kind_const}` — required: {req_s}; optional: {opt_s}")
    marks = _dedupe_marks(_collect_marks(s))
    if marks:
        mark_parts = []
        for path, m in marks:
            kv = ", ".join(f"`{k}={json.dumps(v)}`" for k, v in m.items())
            mark_parts.append(f"`{path}` ({kv})")
        lines.append("- TOA schema marks: " + "; ".join(mark_parts))
    lines.append("")
    return lines


def generate_formats_md() -> str:
    """Generate references/formats.md from spec/0.3/en/{ch03,ch05}.md, spec/0.3/types/*.schema.json."""
    ch03 = read_text(SPEC_EN / "ch03.md")
    ch05 = read_text(SPEC_EN / "ch05.md")

    sec_3_1 = extract_md_section(ch03, "### 3.1 Well-formed object trees")
    sec_3_2_1 = extract_md_section(ch03, "#### 3.2.1 Fields")
    sec_3_2_3 = extract_md_section(ch03, "#### 3.2.3 Syntax")
    sec_5_1 = extract_md_section(ch05, "### 5.1 Format")
    sec_5_2 = extract_md_section(ch05, "### 5.2 Where they are used")

    out = [
        f"# TOA {STANDARD} file formats and type schemas",
        "",
        "<!-- Generated by scripts/skill/build.py from spec/0.3/en/ch03.md, spec/0.3/en/ch05.md, "
        "spec/0.3/types/*.schema.json. Edit those, not this file. -->",
        "",
        f"> Excerpts from the TOA {STANDARD} library format standard and summaries of its JSON Schema "
        f"field definitions. The English standard prevails where anything differs: "
        f"{SITE_URL}en/spec/{STANDARD}/. License: CC-BY-4.0 (see `../LICENSE.md`).",
        "",
        "## Object directories and universal manifest (chapter 3)",
        "",
        sec_3_1,
        "",
        "### 3.2 The manifest `toa.yaml`",
        "",
        sec_3_2_1,
        "",
        sec_3_2_3,
        "",
        "## Source lists `*.source.jsonl` (chapter 5)",
        "",
        sec_5_1,
        "",
        sec_5_2,
        "",
        "## Standard type files (chapters 12–20)",
        "",
        "Each type file `<prefix>.yaml` uses the same YAML subset (3.2.3) and is validated "
        "against `spec/0.3/types/<prefix>.schema.json` (obtainable at runtime via "
        "`toa <prefix> schema`, and empty draft templates via `toa <prefix> template`).",
        "",
    ]
    for prefix, ch, label in STANDARD_TYPES:
        out.extend(_schema_summary_lines(prefix, ch, label))

    return "\n".join(out).rstrip() + "\n"


def generated_static_files() -> dict[str, bytes]:
    """Files generated purely from repository sources (no compiled `toa` needed)."""
    out: dict[str, bytes] = {
        "references/formats.md": generate_formats_md().encode("utf-8"),
    }
    for lic in LICENSE_TEXTS:
        out[f"LICENSES/{lic}.txt"] = (ROOT / "LICENSES" / f"{lic}.txt").read_bytes()
    for p in sorted(REPO_EXAMPLES_OFFICIAL.rglob("*")):
        if p.is_file():
            rel = p.relative_to(REPO_EXAMPLES_OFFICIAL).as_posix()
            out[f"examples/official/{rel}"] = p.read_bytes()
    return out


def generated_all_files(toa: Path) -> dict[str, bytes]:
    out = generated_static_files()
    out["references/commands.md"] = generate_commands_md(toa).encode("utf-8")
    return out


def skill_files(skill_root: Path = SKILL) -> list[str]:
    return sorted(p.relative_to(skill_root).as_posix() for p in skill_root.rglob("*") if p.is_file())


def write_generated(toa: Path) -> None:
    # Remove stale files under examples/official/ before syncing.
    official_dst = SKILL / "examples" / "official"
    if official_dst.exists():
        shutil.rmtree(official_dst)
    for rel, data in generated_all_files(toa).items():
        target = SKILL / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
        print(f"wrote skills/toa/{rel}")


# --- checks -----------------------------------------------------------------------------------------

def parse_front_matter(text: str) -> tuple[dict, str]:
    """Parse Agent Skills YAML frontmatter supporting scalar values and 1-level nested mappings (metadata)."""
    m = re.match(r"---\n(.*?)\n---\n(.*)", text, re.S)
    if not m:
        raise Failed("SKILL.md: missing YAML frontmatter delimited by ---")
    fields: dict[str, object] = {}
    key: str | None = None
    in_map = False
    for raw in m.group(1).split("\n"):
        if not raw.strip() or raw.lstrip().startswith("#"):
            continue
        if re.match(r"\S", raw):
            k, sep, val = raw.partition(":")
            if not sep:
                raise Failed(f"SKILL.md: malformed frontmatter line: {raw!r}")
            key = k.strip()
            v = val.strip()
            if v == "":
                fields[key] = {}
                in_map = True
            else:
                if not _is_quoted(v) and (": " in v or v.endswith(":") or " #" in v):
                    raise Failed(f"SKILL.md: frontmatter key {key!r} has an unquoted scalar with ': ' or ' #'; quote it or rephrase")
                fields[key] = _unquote(v)
                in_map = False
        elif key is not None:
            stripped = raw.strip()
            if in_map and isinstance(fields[key], dict):
                sk, sep, sv = stripped.partition(":")
                if not sep:
                    raise Failed(f"SKILL.md: malformed nested frontmatter line: {raw!r}")
                sv_s = sv.strip()
                if not _is_quoted(sv_s) and (": " in sv_s or sv_s.endswith(":") or " #" in sv_s):
                    raise Failed(f"SKILL.md: frontmatter key {key}.{sk.strip()} has an unquoted scalar with ': ' or ' #'")
                fields[key][sk.strip()] = _unquote(sv_s)
            else:
                if ": " in stripped or stripped.endswith(":") or " #" in stripped:
                    raise Failed(f"SKILL.md: continued frontmatter value for {key!r} contains ': ' or ' #'")
                fields[key] = f"{fields[key]} {stripped}".strip()
    return fields, m.group(2)


def _is_quoted(v: str) -> bool:
    return len(v) >= 2 and v[0] == v[-1] and v[0] in ("'", '"')


def _unquote(v: str) -> str:
    if _is_quoted(v):
        return v[1:-1]
    return v


def check_manifest(skill_root: Path = SKILL, expected_version: str | None = None) -> list[str]:
    errors: list[str] = []
    skill_md = skill_root / "SKILL.md"
    if not skill_md.is_file():
        return [f"{skill_md}: missing SKILL.md"]
    raw = skill_md.read_bytes()
    if b"\r" in raw:
        errors.append(
            "skills/toa/SKILL.md: contains CR bytes (CRLF); check out with LF (.gitattributes) "
            "before checking or packaging"
        )
    fields, body = parse_front_matter(raw.decode("utf-8").replace("\r\n", "\n").replace("\r", "\n"))

    name = fields.get("name")
    if name != "toa":
        errors.append(f"SKILL.md: name is {name!r}, expected 'toa'")
    if not isinstance(name, str) or not re.fullmatch(r"[a-z0-9]+(-[a-z0-9]+)*", name) or len(name) > 64:
        errors.append("SKILL.md: name must be lowercase letters, digits, and hyphens (<= 64 chars)")

    desc = fields.get("description")
    if not isinstance(desc, str) or not desc or len(desc) > 1024:
        errors.append(f"SKILL.md: description must be 1..1024 characters (got {len(desc) if isinstance(desc, str) else 0})")

    compat = fields.get("compatibility")
    if not isinstance(compat, str) or not compat or len(compat) > 500:
        errors.append(f"SKILL.md: compatibility must be 1..500 characters (got {len(compat) if isinstance(compat, str) else 0})")

    if not isinstance(fields.get("license"), str) or not fields["license"]:
        errors.append("SKILL.md: license is missing")

    unknown = set(fields.keys()) - ALLOWED_FRONT
    for k in sorted(unknown):
        errors.append(f"SKILL.md: frontmatter key {k!r} is not in {sorted(ALLOWED_FRONT)}")

    meta = fields.get("metadata")
    if not isinstance(meta, dict):
        errors.append("SKILL.md: metadata mapping with version and standard is required")
    else:
        sv = meta.get("version")
        ss = meta.get("standard")
        if not isinstance(sv, str) or not sv:
            errors.append("SKILL.md: metadata.version is missing")
        if ss != STANDARD:
            errors.append(f"SKILL.md: metadata.standard is {ss!r}, expected {STANDARD!r}")
        if expected_version and sv != expected_version:
            errors.append(f"SKILL.md: metadata.version is {sv!r}, expected {expected_version!r}")
        if expected_version and isinstance(compat, str) and expected_version not in compat:
            errors.append(f"SKILL.md: compatibility does not mention version {expected_version!r}")

    body_lines = body.count("\n")
    if body_lines > 500:
        errors.append(f"SKILL.md: body has {body_lines} lines; keep under 500 and move details to references/")
    return errors


def check_version_against_toa(toa: Path, skill_root: Path = SKILL) -> list[str]:
    errors: list[str] = []
    fields, _ = parse_front_matter(read_text(skill_root / "SKILL.md"))
    meta = fields.get("metadata") if isinstance(fields.get("metadata"), dict) else {}
    skill_ver = meta.get("version")
    skill_std = meta.get("standard")

    info = toa_version_info(toa)
    if info.get("version") != skill_ver:
        errors.append(f"version mismatch: SKILL.md says {skill_ver!r}, but `{toa.name} -V` reports {info.get('version')!r}")
    if info.get("toa") != skill_std:
        errors.append(f"standard mismatch: SKILL.md says {skill_std!r}, but `{toa.name} -V` reports {info.get('toa')!r}")

    found_tools = {t["prefix"]: t for t in info.get("tools", []) if "prefix" in t}
    for prefix in TYPE_PREFIXES:
        t = found_tools.get(prefix)
        if not t:
            errors.append(f"`{toa.name} -V` did not report type tool toa-{prefix}")
        elif "error" in t:
            errors.append(f"type tool toa-{prefix} reported error: {t['error']}")
        elif t.get("version") != skill_ver or t.get("toa") != skill_std:
            errors.append(
                f"type tool toa-{prefix} version/standard mismatch: got {t.get('version')}/{t.get('toa')}, "
                f"expected {skill_ver}/{skill_std}"
            )
    return errors


def check_links(skill_root: Path = SKILL) -> list[str]:
    """Every relative Markdown link inside skills/toa resolves inside the skill; SKILL.md links
    every reference and script, LICENSE.md, and examples/; references/workflows.md links every examples/*.md."""
    errors: list[str] = []
    linked: dict[str, set[str]] = {}
    root_resolved = skill_root.resolve()

    for md in sorted(skill_root.rglob("*.md")):
        name = md.relative_to(skill_root).as_posix()
        # Strip fenced code blocks before scanning links.
        text = FENCE.sub("", read_text(md))
        for target in re.findall(r"\]\(([^)\s]+)\)", text):
            if re.match(r"([a-z][a-z0-9+.-]*:|#|//)", target):
                continue
            rel_part = target.split("#", 1)[0]
            if not rel_part:
                continue
            resolved = (md.parent / rel_part).resolve()
            try:
                rel_to_skill = resolved.relative_to(root_resolved).as_posix()
            except ValueError:
                errors.append(f"{name}: link {target!r} escapes the skill directory")
                continue
            if not resolved.exists():
                errors.append(f"{name}: broken relative link {target!r}")
            else:
                linked.setdefault(name, set()).add(rel_to_skill)

    files = skill_files(skill_root)
    skill_links = linked.get("SKILL.md", set())
    wf_links = linked.get("references/workflows.md", set())

    for f in files:
        if f.startswith(("references/", "scripts/")) and f not in skill_links:
            errors.append(f"SKILL.md does not link {f}")
        if re.fullmatch(r"examples/[^/]+\.md", f) and f not in wf_links:
            errors.append(f"references/workflows.md does not link {f}")
    if "LICENSE.md" not in skill_links:
        errors.append("SKILL.md does not link LICENSE.md")
    if any(f.startswith("examples/") for f in files) and "examples" not in skill_links:
        errors.append("SKILL.md does not link the folder examples/")
    return errors


def check_site_texts() -> list[str]:
    """Ensure site/src/agents.html and site/src/llms.txt list all 5 platform skill downloads,
    SHA256SUMS, and every SKILL.md / references/*.md file."""
    errors: list[str] = []
    agents = read_text(SITE_SRC / "agents.html")
    llms = read_text(SITE_SRC / "llms.txt")

    if re.search(r'<h2 id="skill">.*?planned', agents, re.I | re.S):
        errors.append("site/src/agents.html: section #skill still says 'planned'")

    required_urls = [f"{RELEASES_LATEST_DL}/toa-skill-{t}.zip" for t in RELEASE_TARGETS]
    required_urls.append(f"{RELEASES_LATEST_DL}/SHA256SUMS")

    doc_files = [f for f in skill_files() if f == "SKILL.md" or f.startswith("references/")]

    for page_name, content in (("agents.html", agents), ("llms.txt", llms)):
        for url in required_urls:
            if url not in content:
                errors.append(f"site/src/{page_name} is missing download URL {url}")
        for f in doc_files:
            if f not in content:
                errors.append(f"site/src/{page_name} does not mention skill file {f}")
    return errors


def check_no_cr_or_leaks(skill_root: Path = SKILL) -> list[str]:
    errors: list[str] = []
    for f in skill_files(skill_root):
        p = skill_root / f
        raw = p.read_bytes()
        if b"\r" in raw:
            errors.append(
                f"skills/toa/{f}: contains CR bytes (CRLF); check out with LF (.gitattributes) "
                "before checking or packaging"
            )
        try:
            text = raw.decode("utf-8")
        except UnicodeDecodeError:
            continue
        if INTERNAL_LEAK_RE.search(text):
            errors.append(f"skills/toa/{f}: contains a machine-specific absolute path")
    return errors


def check_generated_files(expected: dict[str, bytes]) -> list[str]:
    errors: list[str] = []
    for rel, data in sorted(expected.items()):
        target = SKILL / rel
        if not target.is_file():
            errors.append(f"skills/toa/{rel}: missing generated file; run python scripts/skill/build.py")
            continue
        actual = target.read_bytes()
        if actual != data:
            try:
                diff = list(
                    difflib.unified_diff(
                        actual.decode("utf-8").splitlines(),
                        data.decode("utf-8").splitlines(),
                        "on disk",
                        "generated",
                        lineterm="",
                        n=0,
                    )
                )[:20]
                detail = "\n" + "\n".join(line[:240] for line in diff)
            except UnicodeDecodeError:
                detail = f" (bytes differ: {len(actual)} vs {len(data)})"
            errors.append(f"skills/toa/{rel}: out of sync with sources; run python scripts/skill/build.py{detail}")
    return errors


def check_no_extra_files() -> list[str]:
    errors: list[str] = []
    allowed_top = {"SKILL.md", "LICENSE.md"}
    official_expected = {
        f"examples/official/{p.relative_to(REPO_EXAMPLES_OFFICIAL).as_posix()}"
        for p in REPO_EXAMPLES_OFFICIAL.rglob("*")
        if p.is_file()
    }
    for f in skill_files():
        if f in allowed_top:
            continue
        if f.startswith(("references/", "scripts/", "LICENSES/")):
            continue
        if f.startswith("examples/official/"):
            if f not in official_expected:
                errors.append(f"skills/toa/{f}: extra file not present in examples/official/")
            continue
        if f.startswith("examples/"):
            continue
        errors.append(f"skills/toa/{f}: unexpected file in skill source tree")
    return errors


def _exec_example_command(
    line: str,
    toa: Path,
    skill_root: Path,
    work_dir: Path,
    env: dict[str, str],
) -> tuple[subprocess.CompletedProcess, list[str]]:
    expanded = line.replace("${WORK}", work_dir.as_posix()).replace("$WORK", work_dir.as_posix())
    tokens = shlex.split(expanded)
    if not tokens:
        raise Failed("empty command")
    cmd = tokens[0]
    exe = ".exe" if toa.suffix.lower() == ".exe" else ""
    if cmd == "toa":
        argv = [str(toa), *tokens[1:]]
    elif cmd.startswith("toa-"):
        argv = [str(toa.parent / f"{cmd}{exe}"), *tokens[1:]]
    elif cmd in ("python3", "python"):
        argv = [sys.executable, *tokens[1:]]
    else:
        raise Failed(f"unsupported command in runnable example block: {cmd!r}")
    return run_cmd(argv, cwd=skill_root, env=env), tokens


def check_examples(toa: Path, skill_root: Path = SKILL) -> list[str]:
    """Run every runnable `sh` code block in examples/*.md with `toa` inside isolated temp dirs."""
    errors: list[str] = []
    example_docs = sorted((skill_root / "examples").glob("*.md"))
    if not example_docs:
        return ["examples/: no *.md example walkthrough files found"]

    before_files = skill_files(skill_root)
    env = os.environ.copy()
    env["PATH"] = str(toa.parent) + os.pathsep + env.get("PATH", "")

    total_cmds = 0
    for md in example_docs:
        rel_md = md.relative_to(skill_root).as_posix()
        text = read_text(md)
        with tempfile.TemporaryDirectory(prefix="toa-skill-ex-") as tmp:
            work_dir = Path(tmp)
            for m in FENCE.finditer(text):
                words = m.group(2).split()
                if not words or words[0] not in ("sh", "bash"):
                    continue
                if "fragment" in words or "illustrative" in words:
                    continue
                expect_error = "error" in words
                block_line = text[: m.start()].count("\n") + 2
                for offset, raw_line in enumerate(m.group(3).splitlines()):
                    stripped = raw_line.strip()
                    if not stripped or stripped.startswith("#"):
                        continue
                    where = f"{rel_md}:{block_line + offset}"
                    total_cmds += 1
                    try:
                        proc, tokens = _exec_example_command(stripped, toa, skill_root, work_dir, env)
                    except Failed as e:
                        errors.append(f"{where}: {e}")
                        continue
                    if expect_error:
                        if proc.returncode == 0:
                            errors.append(f"{where}: marked `error`, but exited 0:\n{proc.stdout}")
                    else:
                        if proc.returncode != 0:
                            errors.append(
                                f"{where}: exited {proc.returncode}: {stripped}\n"
                                f"stdout:\n{proc.stdout}\nstderr:\n{proc.stderr}"
                            )
                            continue
                        if "--json" in tokens:
                            out_lines = [l for l in proc.stdout.splitlines() if l.strip()]
                            if not out_lines:
                                errors.append(f"{where}: --json produced empty stdout")
                                continue
                            try:
                                recs = [json.loads(l) for l in out_lines]
                            except ValueError as e:
                                errors.append(f"{where}: invalid JSON Lines output: {e}\n{proc.stdout}")
                                continue
                            last = recs[-1]
                            if last.get("kind") != "result" or last.get("status") != "done" or not last.get("ok"):
                                errors.append(f"{where}: final --json result not done/ok: {last}")

    if total_cmds == 0:
        errors.append("examples/*.md: found 0 runnable commands")
    after_files = skill_files(skill_root)
    if after_files != before_files:
        errors.append(f"running examples modified files inside {skill_root}: {set(after_files) ^ set(before_files)}")
    else:
        print(f"checked {total_cmds} example commands across {len(example_docs)} files with {toa.name}")
    return errors


def check_static() -> list[str]:
    ver = cargo_version()
    return list(
        dict.fromkeys(
            check_manifest(SKILL, expected_version=ver)
            + check_links(SKILL)
            + check_site_texts()
            + check_no_cr_or_leaks(SKILL)
            + check_generated_files(generated_static_files())
            + check_no_extra_files()
        )
    )


def check_all(toa: Path) -> list[str]:
    ver = cargo_version()
    return list(
        dict.fromkeys(
            check_manifest(SKILL, expected_version=ver)
            + check_version_against_toa(toa, SKILL)
            + check_links(SKILL)
            + check_site_texts()
            + check_no_cr_or_leaks(SKILL)
            + check_generated_files(generated_all_files(toa))
            + check_no_extra_files()
            + check_examples(toa, SKILL)
        )
    )


# --- packaging and verifying release zips -----------------------------------------------------------

def git_commit() -> str:
    r = run_cmd(["git", "-C", str(ROOT), "rev-parse", "HEAD"])
    return r.stdout.strip() if r.returncode == 0 else "unknown"


def zip_timestamp() -> tuple[int, int, int, int, int, int]:
    r = run_cmd(
        ["git", "-C", str(ROOT), "log", "-1", "--format=%ct", "--", "skills/toa", "spec/0.3", "examples/official", "Cargo.toml"]
    )
    epoch = int(r.stdout.strip()) if r.returncode == 0 and r.stdout.strip().isdigit() else DEFAULT_ZIP_EPOCH
    return time.gmtime(max(epoch, 315532800))[:6]  # zip min year is 1980


def _zip_add_bytes(zf: zipfile.ZipFile, arcname: str, data: bytes, stamp: tuple[int, ...], executable: bool) -> None:
    info = zipfile.ZipInfo(arcname, date_time=stamp)
    info.compress_type = zipfile.ZIP_DEFLATED
    info.create_system = 3  # Unix, so Info-ZIP unzip honors Unix permission bits
    mode = (stat.S_IFREG | 0o755) if executable else (stat.S_IFREG | 0o644)
    info.external_attr = mode << 16
    zf.writestr(info, data)


def package_zip(
    dest: Path,
    bin_dir: Path,
    target: str,
    third_party_licenses: Path | None,
    allow_missing_third_party: bool = False,
    skill_root: Path = SKILL,
) -> None:
    """Write a platform skill zip containing `toa/` with skill files, `bin/<10 binaries>`, and licenses."""
    is_windows = "windows" in target.lower()
    ext = ".exe" if is_windows else ""

    binaries: list[tuple[str, Path]] = []
    for name in ALL_BINS:
        p = bin_dir / f"{name}{ext}"
        if not p.is_file():
            raise Failed(f"missing binary for packaging: {p}")
        binaries.append((f"{name}{ext}", p))

    if third_party_licenses is not None:
        if not third_party_licenses.is_file():
            raise Failed(f"missing third-party licenses file: {third_party_licenses}")
    elif not allow_missing_third_party:
        raise Failed("--third-party-licenses is required (or pass --allow-missing-third-party-licenses)")

    src_entries: list[tuple[str, bytes]] = []
    crlf_files: list[str] = []
    for rel in skill_files(skill_root):
        data = (skill_root / rel).read_bytes()
        if b"\r" in data:
            crlf_files.append(f"skills/toa/{rel}")
        src_entries.append((f"toa/{rel}", data))
    if crlf_files:
        listed = ", ".join(crlf_files[:5]) + (f" (and {len(crlf_files) - 5} more)" if len(crlf_files) > 5 else "")
        raise Failed(
            f"cannot package skill files with CR bytes (CRLF): {listed}; "
            "check out with LF (.gitattributes) first"
        )

    dest.parent.mkdir(parents=True, exist_ok=True)
    stamp = zip_timestamp()
    with zipfile.ZipFile(dest, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        for arcname, data in src_entries:
            _zip_add_bytes(zf, arcname, data, stamp, executable=arcname.startswith("toa/scripts/"))
        if third_party_licenses is not None:
            _zip_add_bytes(
                zf,
                "toa/THIRD-PARTY-LICENSES.txt",
                third_party_licenses.read_bytes().replace(b"\r\n", b"\n"),
                stamp,
                executable=False,
            )
        for fname, path in binaries:
            _zip_add_bytes(zf, f"toa/bin/{fname}", path.read_bytes(), stamp, executable=not is_windows)

    size_bytes = dest.stat().st_size
    print(f"wrote {dest} ({size_bytes} bytes, {size_bytes / 1_000_000:.1f} MB)")


def verify_package(
    zip_path: Path,
    bin_dir: Path,
    target: str,
    run_examples: bool = False,
    allow_missing_third_party: bool = False,
) -> list[str]:
    """Verify a built platform skill zip: layout, permissions, LF text files, binary SHA-256 parity, and execution."""
    errors: list[str] = []
    if not zip_path.is_file():
        return [f"{zip_path}: archive does not exist"]
    is_windows = "windows" in target.lower()
    ext = ".exe" if is_windows else ""

    expected_skill = {f"toa/{rel}" for rel in skill_files(SKILL)}
    expected_bins = {f"toa/bin/{name}{ext}": bin_dir / f"{name}{ext}" for name in ALL_BINS}

    with zipfile.ZipFile(zip_path, "r") as zf:
        names = set(zf.namelist())
        for req in sorted(expected_skill):
            if req not in names:
                errors.append(f"{zip_path.name}: missing skill file {req}")
            elif req.startswith("toa/scripts/") and not ((zf.getinfo(req).external_attr >> 16) & 0o111):
                errors.append(f"{zip_path.name}: {req} lacks Unix executable bits")
            elif b"\r" in zf.read(req):
                errors.append(f"{zip_path.name}: {req} contains CR bytes (CRLF); skill archive files must use LF")
        if not allow_missing_third_party:
            if "toa/THIRD-PARTY-LICENSES.txt" not in names:
                errors.append(f"{zip_path.name}: missing toa/THIRD-PARTY-LICENSES.txt")
            elif b"\r" in zf.read("toa/THIRD-PARTY-LICENSES.txt"):
                errors.append(f"{zip_path.name}: toa/THIRD-PARTY-LICENSES.txt contains CR bytes (CRLF)")
        for arcname, src_bin in sorted(expected_bins.items()):
            if arcname not in names:
                errors.append(f"{zip_path.name}: missing binary {arcname}")
                continue
            info = zf.getinfo(arcname)
            if not is_windows:
                mode = (info.external_attr >> 16) & 0o777
                if info.create_system != 3 or (mode & 0o111) != 0o111:
                    errors.append(
                        f"{zip_path.name}: {arcname} lacks Unix executable bits "
                        f"(create_system={info.create_system}, mode={oct(mode)})"
                    )
            if not src_bin.is_file():
                errors.append(f"{zip_path.name}: reference binary missing at {src_bin}")
            else:
                zip_hash = sha256_bytes(zf.read(arcname))
                src_hash = sha256_file(src_bin)
                if zip_hash != src_hash:
                    errors.append(f"{zip_path.name}: {arcname} SHA-256 {zip_hash} != {src_bin} {src_hash}")

    if run_examples and not errors:
        with tempfile.TemporaryDirectory(prefix="toa-skill-pkg-") as tmp:
            unpack_dir = Path(tmp)
            if os.name != "nt" and shutil.which("unzip"):
                r = run_cmd(["unzip", "-q", str(zip_path), "-d", str(unpack_dir)])
                if r.returncode != 0:
                    errors.append(f"unzip failed: {r.stderr or r.stdout}")
                    return errors
            else:
                with zipfile.ZipFile(zip_path, "r") as zf:
                    zf.extractall(unpack_dir)
                if os.name != "nt":
                    # Python's extractall does not restore Unix mode bits; restore from external_attr.
                    with zipfile.ZipFile(zip_path, "r") as zf:
                        for info in zf.infolist():
                            mode = (info.external_attr >> 16) & 0o777
                            if mode:
                                os.chmod(unpack_dir / info.filename, mode)

            unpacked_skill = unpack_dir / "toa"
            unpacked_toa = unpacked_skill / "bin" / f"toa{ext}"
            if os.name != "nt":
                for name in ALL_BINS:
                    bpath = unpacked_skill / "bin" / f"{name}{ext}"
                    if not os.access(bpath, os.X_OK):
                        errors.append(f"unpacked {bpath} is not executable")
            errors.extend(check_manifest(unpacked_skill, expected_version=cargo_version()))
            errors.extend(check_version_against_toa(unpacked_toa, unpacked_skill))
            errors.extend(check_links(unpacked_skill))
            errors.extend(check_examples(unpacked_toa, unpacked_skill))

    return errors


# --- site plain-text publishing ---------------------------------------------------------------------

def build_site(site_dir: Path) -> None:
    """Copy plain-text skill files into SITE_DIR/skill/toa/ and write SITE_DIR/skill/manifest.json."""
    out_skill = site_dir / "skill"
    shutil.rmtree(out_skill, ignore_errors=True)
    files = skill_files(SKILL)
    for rel in files:
        dst = out_skill / "toa" / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(SKILL / rel, dst)
        if rel.startswith("scripts/"):
            dst.chmod(0o755)

    manifest = {
        "name": "toa",
        "version": cargo_version(),
        "standard": STANDARD,
        "commit": git_commit(),
        "releases": {
            "latest": f"{GITHUB_URL}/releases/latest",
            "checksums": f"{RELEASES_LATEST_DL}/SHA256SUMS",
            "packages": {t: f"{RELEASES_LATEST_DL}/toa-skill-{t}.zip" for t in RELEASE_TARGETS},
        },
        "files": [
            {
                "path": rel,
                "url": f"{SITE_URL}skill/toa/{rel}",
                "bytes": (SKILL / rel).stat().st_size,
                "sha256": sha256_file(SKILL / rel),
            }
            for rel in files
        ],
    }
    write_lf(out_skill / "manifest.json", json.dumps(manifest, indent=2) + "\n")
    print(f"wrote {out_skill} ({len(files)} plain-text files + manifest.json)")


# --- CLI --------------------------------------------------------------------------------------------

def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--toa", help="path to the `toa` binary (default: $TOA, CARGO_TARGET_DIR, target/, PATH)")
    ap.add_argument("--check", action="store_true", help="run all checks (including running examples with `toa`)")
    ap.add_argument("--check-static", action="store_true", help="run static checks without executing `toa`")
    ap.add_argument("--site", type=Path, help="copy plain-text skill sources and manifest.json into a built site")
    ap.add_argument("--package", type=Path, help="write a platform skill zip archive to this path")
    ap.add_argument("--verify-package", type=Path, help="verify an existing platform skill zip archive")
    ap.add_argument("--bin-dir", type=Path, help="directory holding the 10 compiled executables for --package/--verify-package")
    ap.add_argument("--target", help="target triple for --package/--verify-package (e.g. x86_64-pc-windows-msvc)")
    ap.add_argument("--third-party-licenses", type=Path, help="THIRD-PARTY-LICENSES.txt to include in --package")
    ap.add_argument(
        "--allow-missing-third-party-licenses",
        action="store_true",
        help="allow packaging/verifying without THIRD-PARTY-LICENSES.txt (dry runs only)",
    )
    ap.add_argument("--run-examples", action="store_true", help="with --verify-package: unpack and run examples")
    args = ap.parse_args(argv)

    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(errors="backslashreplace")

    try:
        if args.site:
            build_site(args.site)
            return 0
        if args.package:
            if not args.bin_dir or not args.target:
                raise Failed("--package requires --bin-dir and --target")
            package_zip(
                args.package,
                args.bin_dir,
                args.target,
                args.third_party_licenses,
                allow_missing_third_party=args.allow_missing_third_party_licenses,
            )
            return 0
        if args.verify_package:
            if not args.bin_dir or not args.target:
                raise Failed("--verify-package requires --bin-dir and --target")
            errs = verify_package(
                args.verify_package,
                args.bin_dir,
                args.target,
                run_examples=args.run_examples,
                allow_missing_third_party=args.allow_missing_third_party_licenses,
            )
            if errs:
                print("\n".join(errs), file=sys.stderr)
                return 1
            print(f"ok: verified {args.verify_package.name}")
            return 0
        if args.check_static:
            errs = check_static()
            if errs:
                print("\n".join(errs), file=sys.stderr)
                return 1
            print("ok: static skill checks passed")
            return 0
        toa = find_toa(args.toa)
        if args.check:
            errs = check_all(toa)
            if errs:
                print("\n".join(errs), file=sys.stderr)
                return 1
            print("ok: skill package is whole, in sync, and all examples passed")
            return 0
        write_generated(toa)
    except Failed as e:
        print(e, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
