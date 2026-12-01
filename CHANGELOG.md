# Changelog

## v0.2.0

First public release of the reference tool `toa` and its eight standard type tools, implementing [TOA 0.2](https://true-openaccess.github.io/toa/en/spec/0.2/).

### Commands

- **Core (`toa`):**
  - `toa new TYPE [TARGET...]` and `toa new removal TARGET...` — create draft scaffolds from templates and write removal records.
  - `toa draft TARGET...` — copy objects into drafts (`-r` dependency tree, `--replace` retain `base`).
  - `toa seal TARGET...` — seal drafts into content-addressed objects with two-pass git verification (`-k` freeze while keeping drafts, `-f` allow content-check errors, `-n` dry run); unchanged drafts return to their base object.
  - `toa verify TARGET...` — verify objects, drafts, directories, and source lists (`--types`, `--sha256`).
  - `toa source TARGET...` — locate objects and resolve file dependencies (`-d`, `-r`, `-c`, `-u`, `-o`), and `toa source LIBDIR --publish --to ADDRESS` to tidy sidecar source lists, rebuild library lists, update `latest` marks, and report public disclosures before committing.
  - `toa fetch TARGET...` — fetch and verify objects by name (`-r`, `-o`, `-p`, `-n`) via system git or built-in git.
  - `toa check LIBDIR` — run directory-side library checks (`--base`, `--types`, `--rules`).
  - `toa index` — build a sharded, incremental index across workspace libraries (`-o`, `--full`, `--follow-includes`).
- **Type tools (`toa-ifc`, `toa-ckt`, `toa-tbn`, `toa-tpl`, `toa-evd`, `toa-adp`, `toa-doc`, `toa-lib`; also invokable as `toa <prefix> ...`):**
  - All eight provide `check`, `label`, `schema`, and `template`.
  - `toa-ckt assemble` writes a renamed netlist tree and `toa-run.json` (`kind: circuit`).
  - `toa-tpl tests` expands a test plan; `toa-tpl assemble` builds run directories and `toa-run.json` (with `-k` draft freezing, Monte Carlo `each`/`batch` modes, and `--lang-switch`).
  - `toa-evd new` creates an evidence record draft from an official run directory; `toa-evd assemble` reproduces a record's run inputs; `toa-evd compare` compares two records; `toa-evd check --fix` computes Monte Carlo statistics from `evidence/samples.csv` and updates `evd.yaml`.
- **Machine interface:** `--json` emits JSON Lines ending in a `result` record (`status`: `done`, `problems`, `incomplete`, or `usage`); exit codes `0`, `1`, `2`, `130`, `141`.

### Supported platforms

Prebuilt release archives (`toa`, all eight `toa-<prefix>` binaries, `LICENSE`, `README.md`, `CHANGELOG.md`, `THIRD-PARTY-LICENSES.txt`, plus `SHA256SUMS`):

- Linux x86_64 (`x86_64-unknown-linux-musl`, statically linked)
- Linux aarch64 (`aarch64-unknown-linux-musl`, statically linked)
- Windows x86_64 (`x86_64-pc-windows-msvc`, statically linked CRT)
- macOS Apple Silicon (`aarch64-apple-darwin`)
- macOS Intel (`x86_64-apple-darwin`)

### Known issues

These issues do not block the 0.2.0 release and are tracked for a follow-up patch release:

- **Nested sub-schema regex checks (`R13-1`):** Chapter 9 requires rejecting field definitions containing patterns outside the portable regex subset. The Rust schema validator currently misses patterns inside nested sub-schema `$defs` (for example `properties.x.$defs.bad.pattern`; root-level `$defs` are checked), and the Python conformance script `scripts/spec/vectors.py` misses `dependentSchemas`.
- **Regex compilation size limit (`R13-2`):** Portable patterns with very large bounded repetition counts (for example `^(a{500000}|b)$`) can exceed Rust `regex`'s default 10 MiB compiled NFA size limit, causing field-definition validation to fall back to `unchecked`.
- **Built-in git partial clone:** The built-in git backend (`--git=builtin`, or `auto` when system git `< 2.29` is unavailable) does not support partial clone; the first `toa index` against a remote repository fetches the full snapshot.
