#!/usr/bin/env python3
"""Generate and verify TOA and Gazettoa brand assets from brand/brand.json.

Standard library only (Python 3.11+). Produces byte-identical SVGs, RGBA PNGs
(via zlib/struct with exact rectangle coverage and supersampled rounded icon
corners), responsive site favicons, and the self-hosted TOA 0.2 brand library
under brand/library/ whose four sealed objects mirror the four squares of the
mark (spec doc -> TOA mark doc & Gazettoa mark doc -> frozen lib release).

Usage, from the root of the TOA repository (toa/):
    python scripts/brand/build.py             generate all assets (and gaze/ if present)
    python scripts/brand/build.py --check     verify every committed asset byte for byte
    python scripts/brand/build.py --toa-only  skip sibling ../gaze/ copies
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
import shutil
import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent  # toa/
BRAND = ROOT / "brand"
SPEC_PATH = BRAND / "brand.json"
LIB_DIR = BRAND / "library"
SITE_SRC = ROOT / "site" / "src"
SITE_ASSETS = SITE_SRC / "assets"
GAZE_ROOT = ROOT.parent / "gaze"
GAZE_WEB = GAZE_ROOT / "web"
GAZE_ASSETS = GAZE_WEB / "assets"

SITE_PAGES = [
    "index.html",
    "tools.html",
    "agents.html",
    "spec-page.html",
    "timeline.html",
    "translation.html",
]

PNG_SIG = b"\x89PNG\r\n\x1a\n"
INLINE_SVG_RE = re.compile(r'(<a class="brand"(?:\s+[a-zA-Z0-9_-]+="[^"]*")*\s*>\s*)(<svg\b[^>]*>.*?</svg>)', re.S)


def hex_rgb(color: str) -> tuple[int, int, int]:
    c = color.lstrip("#")
    if len(c) != 6:
        raise ValueError(f"expected 6-digit hex colour, got {color!r}")
    return int(c[0:2], 16), int(c[2:4], 16), int(c[4:6], 16)


def rects_for_mark(spec: dict, gazettoa: bool = False) -> list[tuple[str, float, float, float, float]]:
    """Decompose the canonical mark into non-overlapping axis-aligned rectangles."""
    g = spec["grid"]
    p, n, gap, b, w = g["padding"], g["node"], g["gap"], g["bridge"], g["ring_wall"]
    far = p + n + gap
    bc = p + (n - b) / 2.0
    bf = far + (n - b) / 2.0
    items = [
        # primary (top-left node + left and top bridges)
        ("primary", p, p, n, n),
        ("primary", bc, p + n, b, gap),
        ("primary", p + n, bc, gap, b),
        # ink (bottom-left and bottom-right nodes + bottom and right bridges)
        ("ink", p, far, n, n),
        ("ink", p + n, bf, gap, b),
        ("ink", far, far, n, n),
        ("ink", bf, p + n, b, gap),
        # seal (top-right hollow square split into 4 disjoint frame bars)
        ("seal", far, p, n, w),
        ("seal", far, p + n - w, n, w),
        ("seal", far, p + w, w, n - 2 * w),
        ("seal", far + n - w, p + w, w, n - 2 * w),
    ]
    if gazettoa:
        idx = spec["paths"]["index"]
        items.append(("seal", idx["x"], idx["y"], idx["width"], idx["height"]))
    return items


def mark_svg(spec: dict, palette_name: str, gazettoa: bool = False, size: int | None = None,
             inline: bool = False) -> str:
    pal = spec["palette"][palette_name]
    paths = spec["paths"]
    s = spec["grid"]["size"]
    attrs = f'width="{size}" height="{size}" ' if size is not None else ""
    if inline:
        head = f'<svg {attrs}viewBox="0 0 {s} {s}" aria-hidden="true">'
    else:
        head = f'<svg xmlns="http://www.w3.org/2000/svg" {attrs}viewBox="0 0 {s} {s}">'
    parts = [
        f'<path fill="{pal["primary"]}" d="{paths["primary"]}"/>',
        f'<path fill="{pal["ink"]}" d="{paths["ink"]}"/>',
        f'<path fill="{pal["seal"]}" fill-rule="evenodd" d="{paths["seal"]}"/>',
    ]
    if gazettoa:
        idx = paths["index"]
        parts.append(
            f'<rect x="{idx["x"]}" y="{idx["y"]}" width="{idx["width"]}" '
            f'height="{idx["height"]}" fill="{pal["seal"]}"/>'
        )
    if inline:
        return head + "".join(parts) + "</svg>"
    return head + "\n" + "\n".join(parts) + "\n</svg>\n"


def favicon_svg(spec: dict, gazettoa: bool = False) -> str:
    lt = spec["palette"]["light"]
    dk = spec["palette"]["dark"]
    paths = spec["paths"]
    s = spec["grid"]["size"]
    style = (
        f".p{{fill:{lt['primary']}}}.k{{fill:{lt['ink']}}}.s{{fill:{lt['seal']}}}"
        f"@media(prefers-color-scheme:dark){{"
        f".p{{fill:{dk['primary']}}}.k{{fill:{dk['ink']}}}.s{{fill:{dk['seal']}}}}}"
    )
    parts = [
        f'<path class="p" d="{paths["primary"]}"/>',
        f'<path class="k" d="{paths["ink"]}"/>',
        f'<path class="s" fill-rule="evenodd" d="{paths["seal"]}"/>',
    ]
    if gazettoa:
        idx = paths["index"]
        parts.append(
            f'<rect class="s" x="{idx["x"]}" y="{idx["y"]}" '
            f'width="{idx["width"]}" height="{idx["height"]}"/>'
        )
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {s} {s}">\n'
        f"<style>{style}</style>\n"
        + "\n".join(parts)
        + "\n</svg>\n"
    )


def icon_svg(spec: dict, gazettoa: bool = False) -> str:
    ic = spec["icon"]
    pal = spec["palette"]["dark"]
    paths = spec["paths"]
    g = spec["grid"]
    canvas = ic["canvas"]
    extent = g["size"] - 2 * g["padding"]  # 56
    target = canvas * ic["mark_ratio"]     # 737.28
    scale = target / extent
    offset = (canvas - g["size"] * scale) / 2.0
    parts = [
        f'  <path fill="{pal["primary"]}" d="{paths["primary"]}"/>',
        f'  <path fill="{pal["ink"]}" d="{paths["ink"]}"/>',
        f'  <path fill="{pal["seal"]}" fill-rule="evenodd" d="{paths["seal"]}"/>',
    ]
    if gazettoa:
        idx = paths["index"]
        parts.append(
            f'  <rect x="{idx["x"]}" y="{idx["y"]}" width="{idx["width"]}" '
            f'height="{idx["height"]}" fill="{pal["seal"]}"/>'
        )
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {canvas} {canvas}">\n'
        f'<rect width="{canvas}" height="{canvas}" rx="{ic["radius"]}" fill="{ic["background"]}"/>\n'
        f'<g transform="translate({offset:.4f} {offset:.4f}) scale({scale:.6f})">\n'
        + "\n".join(parts)
        + "\n</g>\n</svg>\n"
    )


def encode_png(width: int, height: int, rgba: bytes) -> bytes:
    """Encode an RGBA8 buffer to a deterministic PNG (compression level 9)."""
    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    stride = width * 4
    raw = bytearray((stride + 1) * height)
    mv = memoryview(rgba)
    for y in range(height):
        raw[y * (stride + 1)] = 0
        raw[y * (stride + 1) + 1 : (y + 1) * (stride + 1)] = mv[y * stride : (y + 1) * stride]
    idat = zlib.compress(bytes(raw), level=9)
    return PNG_SIG + chunk(b"IHDR", ihdr) + chunk(b"IDAT", idat) + chunk(b"IEND", b"")


def render_png(
    spec: dict,
    size: int,
    palette_name: str,
    gazettoa: bool = False,
    bg_hex: str | None = None,
    rounded: bool = False,
    framed_ratio: float | None = None,
) -> bytes:
    """Rasterize the mark with exact analytic coverage for rectangles and supersampled corners."""
    g = spec["grid"]
    grid_size = g["size"]
    extent = grid_size - 2 * g["padding"]
    if framed_ratio is not None:
        scale = (size * framed_ratio) / extent
    else:
        scale = size / grid_size
    offset = (size - grid_size * scale) / 2.0

    pal = {k: hex_rgb(v) for k, v in spec["palette"][palette_name].items()}
    rects = []
    for role, rx, ry, rw, rh in rects_for_mark(spec, gazettoa=gazettoa):
        rects.append((
            pal[role],
            offset + rx * scale,
            offset + ry * scale,
            offset + (rx + rw) * scale,
            offset + (ry + rh) * scale,
        ))

    bg = hex_rgb(bg_hex) if bg_hex is not None else None
    radius = (size * spec["icon"]["radius"] / spec["icon"]["canvas"]) if (rounded and bg is not None) else 0.0

    # Precompute 1D pixel overlaps for each rectangle for speed and exactness.
    rect_spans = []
    for col, x0, y0, x1, y1 in rects:
        ix0, ix1 = max(0, math.floor(x0)), min(size, math.ceil(x1))
        iy0, iy1 = max(0, math.floor(y0)), min(size, math.ceil(y1))
        xcov = [min(x + 1.0, x1) - max(float(x), x0) for x in range(ix0, ix1)]
        ycov = [min(y + 1.0, y1) - max(float(y), y0) for y in range(iy0, iy1)]
        rect_spans.append((col, ix0, ix1, xcov, iy0, iy1, ycov))

    # Build RGB/A buffer initialized to background (premultiplied accumulation).
    out = bytearray(size * size * 4)
    if bg is not None and not rounded:
        br, bgc, bb = bg
        row_bytes = bytes((br, bgc, bb, 255)) * size
        for y in range(size):
            out[y * size * 4 : (y + 1) * size * 4] = row_bytes
    elif bg is not None and rounded:
        br, bgc, bb = bg
        row_full = bytes((br, bgc, bb, 255)) * size
        r_ceil = math.ceil(radius)
        r_sq = radius * radius
        sub = 8
        inv_sub = 1.0 / sub
        inv_n = 1.0 / (sub * sub)
        for y in range(size):
            if r_ceil <= y < size - r_ceil:
                out[y * size * 4 : (y + 1) * size * 4] = row_full
                continue
            out[y * size * 4 : (y + 1) * size * 4] = row_full
            for x in (*range(min(r_ceil, size)), *range(max(r_ceil, size - r_ceil), size)):
                cx_d = max(radius - (x + 0.5), (x + 0.5) - (size - radius), 0.0)
                cy_d = max(radius - (y + 0.5), (y + 0.5) - (size - radius), 0.0)
                dist = math.hypot(cx_d, cy_d)
                idx = (y * size + x) * 4
                if dist <= radius - 0.72:
                    continue
                if dist >= radius + 0.72:
                    out[idx : idx + 4] = b"\x00\x00\x00\x00"
                    continue
                inside = 0
                for sy in range(sub):
                    py = y + (sy + 0.5) * inv_sub
                    dy = max(radius - py, py - (size - radius), 0.0)
                    dy2 = dy * dy
                    for sx in range(sub):
                        px = x + (sx + 0.5) * inv_sub
                        dx = max(radius - px, px - (size - radius), 0.0)
                        if dx * dx + dy2 <= r_sq:
                            inside += 1
                a = round(inside * inv_n * 255)
                if a == 0:
                    out[idx : idx + 4] = b"\x00\x00\x00\x00"
                else:
                    out[idx + 3] = a

    # Fast exact path: fill interior opaque pixels in bulk, blend only fractional boundary pixels.
    edges: dict[tuple[int, int], list[float]] = {}
    for (cr, cg, cb), ix0, ix1, xcov, iy0, iy1, ycov in rect_spans:
        full_x0 = ix0 + (1 if xcov and xcov[0] < 1.0 - 1e-12 else 0)
        full_x1 = ix1 - (1 if xcov and xcov[-1] < 1.0 - 1e-12 else 0)
        full_w = max(0, full_x1 - full_x0)
        solid_row = bytes((cr, cg, cb, 255)) * full_w if full_w else b""
        for dy, cy in enumerate(ycov):
            y = iy0 + dy
            if cy >= 1.0 - 1e-12:
                if full_w:
                    s = (y * size + full_x0) * 4
                    out[s : s + full_w * 4] = solid_row
                for dx in range(ix0, full_x0):
                    cx = xcov[dx - ix0]
                    acc = edges.setdefault((dx, y), [0.0, 0.0, 0.0, 0.0])
                    acc[0] += cr * cx; acc[1] += cg * cx; acc[2] += cb * cx; acc[3] += cx
                for dx in range(max(full_x1, full_x0), ix1):
                    cx = xcov[dx - ix0]
                    acc = edges.setdefault((dx, y), [0.0, 0.0, 0.0, 0.0])
                    acc[0] += cr * cx; acc[1] += cg * cx; acc[2] += cb * cx; acc[3] += cx
            else:
                for dx, cx in enumerate(xcov):
                    cov = cx * cy
                    acc = edges.setdefault((ix0 + dx, y), [0.0, 0.0, 0.0, 0.0])
                    acc[0] += cr * cov; acc[1] += cg * cov; acc[2] += cb * cov; acc[3] += cov

    for (x, y), (sr, sg, sb, a) in edges.items():
        if a <= 0.0:
            continue
        idx = (y * size + x) * 4
        if bg is not None:
            ac = min(1.0, a)
            inv = 1.0 - ac
            br, bgc, bb = bg
            out[idx] = round(min(255.0, sr + br * inv))
            out[idx + 1] = round(min(255.0, sg + bgc * inv))
            out[idx + 2] = round(min(255.0, sb + bb * inv))
            out[idx + 3] = 255
        else:
            ac = min(1.0, a)
            out[idx] = round(min(255.0, sr / a))
            out[idx + 1] = round(min(255.0, sg / a))
            out[idx + 2] = round(min(255.0, sb / a))
            out[idx + 3] = round(ac * 255.0)

    return encode_png(size, size, bytes(out))


def git_blob_hash(data: bytes) -> bytes:
    return hashlib.sha1(f"blob {len(data)}\0".encode("ascii") + data).digest()


def git_tree_hash(files: dict[str, bytes]) -> str:
    """Compute the canonical TOA 0.2 section 2.2 (Git SHA-1) tree hash."""
    entries = []
    for name in sorted(files.keys(), key=lambda s: s.encode("utf-8")):
        entries.append(b"100644 " + name.encode("utf-8") + b"\0" + git_blob_hash(files[name]))
    body = b"".join(entries)
    return hashlib.sha1(f"tree {len(body)}\0".encode("ascii") + body).hexdigest()


def sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def build_brand_library(spec: dict, toa_svg: bytes, toa_dark_svg: bytes,
                        gaz_svg: bytes, gaz_dark_svg: bytes) -> tuple[dict[str, bytes], dict[str, str]]:
    """Build the 4-object self-hosted TOA 0.2 diamond DAG library mirroring the mark."""
    lic = spec["license"]
    spec_bytes = (json.dumps(spec, indent=2) + "\n").encode("utf-8")

    # 1. Bottom-left (ink): canonical geometry and palette specification
    spec_readme = (
        "# TOA Brand Geometry and Palette Specification\n\n"
        "This document records the single canonical source (`brand/brand.json`) for the\n"
        "official TOA (True-OpenAccess) mark and its Gazettoa browser derivative.\n\n"
        "The mark places four equal `20x20` squares on a `64x64` integer grid linked by\n"
        "four centered `8`-unit bridges (`padding: 4`, `gap: 16`, top-right hollow square\n"
        "wall `4`). It forms an open `O` representing four interconnected, self-organising\n"
        "objects with no central hub. Gazettoa adds a centered `8x8` amber index square.\n\n"
        "```json\n"
        + spec_bytes.decode("utf-8")
        + "```\n"
    ).encode("utf-8")
    spec_manifest = (
        f"toa: 1\n"
        f"type: doc\n"
        f"title: TOA brand geometry and palette specification\n"
        f"license: {lic}\n"
        f"tags: [brand, specification]\n"
        f"description: Canonical 64x64 grid, SVG paths, and light/dark/mono palette for TOA and Gazettoa.\n"
    ).encode("utf-8")
    spec_files = {"toa.yaml": spec_manifest, "README.md": spec_readme}
    h_spec = f"doc_{git_tree_hash(spec_files)}"

    # 2. Top-left (blue): official TOA mark
    toa_readme = (
        "# TOA Official Mark\n\n"
        f"Derived from `{h_spec}`.\n\n"
        "## Light (`toa-logo.svg`)\n\n"
        f"- SHA-256: `{sha256_hex(toa_svg)}`\n\n"
        "```svg\n" + toa_svg.decode("utf-8") + "```\n\n"
        "## Dark (`toa-logo-dark.svg`)\n\n"
        f"- SHA-256: `{sha256_hex(toa_dark_svg)}`\n\n"
        "```svg\n" + toa_dark_svg.decode("utf-8") + "```\n"
    ).encode("utf-8")
    toa_manifest = (
        f"toa: 1\n"
        f"type: doc\n"
        f"title: TOA official logo mark\n"
        f"license: {lic}\n"
        f"tags: [brand, logo, toa]\n"
        f"description: Canonical light and dark SVG sources for the TOA (True-OpenAccess) mark.\n"
        f"dependencies:\n"
        f"  toa:\n"
        f"  - {h_spec}\n"
    ).encode("utf-8")
    toa_files = {"toa.yaml": toa_manifest, "README.md": toa_readme}
    h_toa = f"doc_{git_tree_hash(toa_files)}"

    # 3. Bottom-right (ink): Gazettoa derivative mark
    gaz_readme = (
        "# Gazettoa Official Mark\n\n"
        f"Derived from `{h_spec}`. Adds a centered `8x8` amber index square inside the open\n"
        "ring of the TOA mark to signify the optional read-only library browser.\n\n"
        "## Light (`gazettoa-logo.svg`)\n\n"
        f"- SHA-256: `{sha256_hex(gaz_svg)}`\n\n"
        "```svg\n" + gaz_svg.decode("utf-8") + "```\n\n"
        "## Dark (`gazettoa-logo-dark.svg`)\n\n"
        f"- SHA-256: `{sha256_hex(gaz_dark_svg)}`\n\n"
        "```svg\n" + gaz_dark_svg.decode("utf-8") + "```\n"
    ).encode("utf-8")
    gaz_manifest = (
        f"toa: 1\n"
        f"type: doc\n"
        f"title: Gazettoa official logo mark\n"
        f"license: {lic}\n"
        f"tags: [brand, logo, gazettoa]\n"
        f"description: Canonical light and dark SVG sources for the Gazettoa derivative mark.\n"
        f"dependencies:\n"
        f"  toa:\n"
        f"  - {h_spec}\n"
    ).encode("utf-8")
    gaz_files = {"toa.yaml": gaz_manifest, "README.md": gaz_readme}
    h_gaz = f"doc_{git_tree_hash(gaz_files)}"

    # 4. Top-right (amber hollow 0): frozen brand release library
    lib_readme = (
        "# TOA Brand Release Library\n\n"
        "This frozen TOA 0.2 library bundles the canonical TOA and Gazettoa brand\n"
        "identity objects. Its four objects mirror the four squares of the mark itself:\n\n"
        f"- Bottom-left (ink): `{h_spec}` — geometry and palette specification\n"
        f"- Top-left (blue): `{h_toa}` — official TOA mark\n"
        f"- Bottom-right (ink): `{h_gaz}` — Gazettoa derivative mark\n"
        "- Top-right (amber `0`): this frozen `lib` object\n"
    ).encode("utf-8")
    lib_manifest = (
        f"toa: 1\n"
        f"type: lib\n"
        f"title: TOA official brand library, release 1\n"
        f"license: {lic}\n"
        f"tags: [brand, release]\n"
        f"description: Frozen four-object release of the TOA and Gazettoa brand specification and SVG marks.\n"
        f"dependencies:\n"
        f"  toa:\n"
        f"  - {h_spec}\n"
        f"  - {h_toa}\n"
        f"  - {h_gaz}\n"
    ).encode("utf-8")
    lib_yaml = (
        "members:\n"
        f"  {h_spec}: {{label: brand/spec.g1, group: brand}}\n"
        f"  {h_toa}: {{label: brand/toa-mark.g1, group: brand}}\n"
        f"  {h_gaz}: {{label: brand/gazettoa-mark.g1, group: brand}}\n"
    ).encode("utf-8")
    lib_files = {"toa.yaml": lib_manifest, "lib.yaml": lib_yaml, "README.md": lib_readme}
    h_lib = f"lib_{git_tree_hash(lib_files)}"

    names = {"spec": h_spec, "toa": h_toa, "gaz": h_gaz, "lib": h_lib}
    out: dict[str, bytes] = {}
    out[".gitattributes"] = b"* -text\n"
    for obj_name, files in [(h_spec, spec_files), (h_toa, toa_files), (h_gaz, gaz_files), (h_lib, lib_files)]:
        for fname, data in files.items():
            out[f"{obj_name}/{fname}"] = data

    # Source lists (matching toa/examples/official/ convention).
    git_url = spec["library"]["git_url"]
    prefix = spec["library"]["path_prefix"]
    meta = [
        (h_spec, "brand/spec.g1", []),
        (h_toa, "brand/toa-mark.g1", [h_spec]),
        (h_gaz, "brand/gazettoa-mark.g1", [h_spec]),
        (h_lib, "brand.g1", [h_spec, h_toa, h_gaz]),
    ]
    lib_rows = ['{"toa": "source/2"}']
    for obj, label, deps in sorted(meta, key=lambda r: r[0]):
        rec: dict = {"object": obj, "label": label}
        if deps:
            rec["dependencies"] = deps
        rec["license"] = lic
        rec["group"] = "brand"
        rec["latest"] = True
        rec["sources"] = [{"local": obj}]
        lib_rows.append(json.dumps(rec))
    out["library.source.jsonl"] = ("\n".join(lib_rows) + "\n").encode("utf-8")

    # Sidecar source list for the frozen release library (and each member).
    by_name = {obj: (label, deps) for obj, label, deps in meta}
    for obj, label, deps in meta:
        rows = ['{"toa": "source/2"}']
        seen = []
        stack = [obj]
        while stack:
            cur = stack.pop(0)
            if cur in seen:
                continue
            seen.append(cur)
            for d in by_name[cur][1]:
                stack.append(d)
        for cur in seen:
            clabel, cdeps = by_name[cur]
            rec = {"object": cur}
            if cur == obj:
                rec["label"] = clabel
            if cdeps:
                rec["dependencies"] = cdeps
            rec["license"] = lic
            rec["sources"] = [{"git": git_url, "path": f"{prefix}/{cur}"}]
            rows.append(json.dumps(rec))
        out[f"{obj}.source.jsonl"] = ("\n".join(rows) + "\n").encode("utf-8")

    return out, names


def expected_outputs(spec: dict, include_gaze: bool) -> tuple[dict[Path, bytes], dict[str, str]]:
    files: dict[Path, bytes] = {}
    ratio = spec["icon"]["mark_ratio"]
    bg_icon = spec["icon"]["background"]

    # TOA SVGs
    toa_light = mark_svg(spec, "light", False).encode("utf-8")
    toa_dark = mark_svg(spec, "dark", False).encode("utf-8")
    files[BRAND / "toa-logo.svg"] = toa_light
    files[BRAND / "toa-logo-dark.svg"] = toa_dark
    files[BRAND / "toa-logo-mono.svg"] = mark_svg(spec, "mono", False).encode("utf-8")
    files[BRAND / "toa-logo-mono-dark.svg"] = mark_svg(spec, "mono_dark", False).encode("utf-8")
    files[BRAND / "toa-icon.svg"] = icon_svg(spec, False).encode("utf-8")

    # Gazettoa SVGs
    gaz_light = mark_svg(spec, "light", True).encode("utf-8")
    gaz_dark = mark_svg(spec, "dark", True).encode("utf-8")
    files[BRAND / "gazettoa-logo.svg"] = gaz_light
    files[BRAND / "gazettoa-logo-dark.svg"] = gaz_dark
    files[BRAND / "gazettoa-logo-mono.svg"] = mark_svg(spec, "mono", True).encode("utf-8")
    files[BRAND / "gazettoa-logo-mono-dark.svg"] = mark_svg(spec, "mono_dark", True).encode("utf-8")
    files[BRAND / "gazettoa-icon.svg"] = icon_svg(spec, True).encode("utf-8")

    # TOA PNGs (transparent, white background, dark rounded app icon)
    for sz in spec["exports"]["toa_png_sizes"]:
        files[BRAND / f"toa-logo-{sz}.png"] = render_png(spec, sz, "light", False)
        files[BRAND / f"toa-logo-white-{sz}.png"] = render_png(spec, sz, "light", False, bg_hex="#ffffff")
    for sz in spec["exports"]["toa_icon_sizes"]:
        files[BRAND / f"toa-icon-{sz}.png"] = render_png(
            spec, sz, "dark", False, bg_hex=bg_icon, rounded=True, framed_ratio=ratio
        )

    # Gazettoa PNGs
    for sz in spec["exports"]["gazettoa_png_sizes"]:
        files[BRAND / f"gazettoa-logo-{sz}.png"] = render_png(spec, sz, "light", True)
    for sz in spec["exports"]["gazettoa_icon_sizes"]:
        files[BRAND / f"gazettoa-icon-{sz}.png"] = render_png(
            spec, sz, "dark", True, bg_hex=bg_icon, rounded=True, framed_ratio=ratio
        )

    # TOA site favicons (apple-touch-icon is full-bleed square; iOS clips corners itself)
    files[SITE_ASSETS / "favicon.svg"] = favicon_svg(spec, False).encode("utf-8")
    files[SITE_ASSETS / "favicon-32.png"] = files[BRAND / "toa-logo-32.png"]
    files[SITE_ASSETS / "apple-touch-icon.png"] = render_png(
        spec, 180, "dark", False, bg_hex=bg_icon, rounded=False, framed_ratio=ratio
    )

    # Gazettoa web favicons (only when sibling gaze/ checkout exists)
    if include_gaze and GAZE_ASSETS.is_dir():
        files[GAZE_ASSETS / "favicon.svg"] = favicon_svg(spec, True).encode("utf-8")
        files[GAZE_ASSETS / "favicon-32.png"] = files[BRAND / "gazettoa-logo-32.png"]
        files[GAZE_ASSETS / "apple-touch-icon.png"] = render_png(
            spec, 180, "dark", True, bg_hex=bg_icon, rounded=False, framed_ratio=ratio
        )

    # Self-hosted TOA 0.2 brand library
    lib_files, names = build_brand_library(spec, toa_light, toa_dark, gaz_light, gaz_dark)
    for rel, data in lib_files.items():
        files[LIB_DIR / rel] = data

    return files, names


def check_inline_svgs(spec: dict, include_gaze: bool) -> list[str]:
    problems: list[str] = []
    want_toa = mark_svg(spec, "css", gazettoa=False, size=28, inline=True)
    for page in SITE_PAGES:
        path = SITE_SRC / page
        text = path.read_bytes().decode("utf-8")
        m = INLINE_SVG_RE.search(text)
        if not m:
            problems.append(f"{path}: missing inline brand <svg>")
        elif m.group(2) != want_toa:
            problems.append(f"{path}: inline brand <svg> differs from canonical brand.json")
    if include_gaze and (GAZE_WEB / "index.html").is_file():
        want_gaz = mark_svg(spec, "css", gazettoa=True, size=22, inline=True)
        path = GAZE_WEB / "index.html"
        text = path.read_bytes().decode("utf-8")
        m = INLINE_SVG_RE.search(text)
        if not m:
            problems.append(f"{path}: missing inline brand <svg>")
        elif m.group(2) != want_gaz:
            problems.append(f"{path}: inline brand <svg> differs from canonical brand.json")
    return problems


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Generate or verify TOA and Gazettoa brand assets.")
    ap.add_argument("--check", action="store_true", help="Verify committed assets without writing.")
    ap.add_argument("--toa-only", action="store_true", help="Do not read or write sibling ../gaze/.")
    args = ap.parse_args(argv)

    spec = json.loads(SPEC_PATH.read_bytes().decode("utf-8"))
    include_gaze = not args.toa_only and GAZE_ROOT.is_dir()
    files, names = expected_outputs(spec, include_gaze=include_gaze)

    if args.check:
        problems = []
        for path, want in sorted(files.items()):
            if not path.is_file():
                problems.append(f"missing: {path}")
            else:
                got = path.read_bytes()
                if got != want:
                    problems.append(f"out of date: {path} (got {len(got)} B, want {len(want)} B)")
        # Ensure no stale sealed object directories remain in brand/library/.
        if LIB_DIR.is_dir():
            expected_lib = {p.resolve() for p in files if p.is_relative_to(LIB_DIR)}
            for actual in sorted(LIB_DIR.rglob("*")):
                if actual.is_file() and actual.resolve() not in expected_lib:
                    problems.append(f"unexpected file in brand/library: {actual}")
        problems.extend(check_inline_svgs(spec, include_gaze=include_gaze))
        if problems:
            for msg in problems:
                print(msg, file=sys.stderr)
            print("Run `python scripts/brand/build.py` and review the changes.", file=sys.stderr)
            return 1
        print(f"OK: {len(files)} generated files and inline brand SVGs match brand/brand.json")
        print(f"Library release: {names['lib']}")
        return 0

    # Replace brand/library/ cleanly so old hashes never linger when regenerating.
    if LIB_DIR.exists():
        shutil.rmtree(LIB_DIR)
    for path, data in sorted(files.items()):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)

    total_kb = sum(len(d) for d in files.values()) / 1024.0
    print(f"Wrote {len(files)} files ({total_kb:.1f} KiB total).")
    for k, v in names.items():
        print(f"  {k}: {v}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
