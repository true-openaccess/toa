# `toa-virtuoso`: Cadence Virtuoso designs into TOA drafts

`toa-virtuoso` is the companion tool that turns schematics and Maestro verification views made in
Cadence Virtuoso into TOA 0.2 drafts. `toa` then seals and publishes them. It is released apart from
`toa` and is **not bundled** in this skill package:

- Releases (Linux x86_64/aarch64 musl, Windows x86_64 MSVC, macOS arm64/x86_64, with `SHA256SUMS`):
  <https://github.com/true-openaccess/toa-virtuoso/releases>
- Full guide (options, configuration files, Maestro preparation):
  <https://github.com/true-openaccess/toa-virtuoso#readme>
- Check the install with `toa-virtuoso --version` (this note describes 0.1.1).

It needs `toa` 0.2 (for `toa seal`, `toa source --publish`, `toa check --types`) and git 2.24+;
`rnl` 0.6+ is optional, as for `toa`.

## What it does and does not do

- Reads offline exports copied from a Virtuoso host and writes drafts flat at the root of a library
  (a local git repository).
- Does **not** launch Virtuoso, run simulations, seal, commit, or push.
- Keeps foundry and PDK files out of objects: process devices and skipped libraries are declared in
  an element-definition file that circuits reference through `dependencies.file`.

## Commands

| Command | Writes |
| --- | --- |
| `toa-virtuoso convert EXPORT_DIR --into LIBRARY --license EXPR [options]` | An `ifc` and a `ckt` draft for every cell with ports, from an `rnl-virtuoso` export (0.11.0+ recommended, 0.10.0+ supported) |
| `toa-virtuoso convert DIR --netlists --source NAME --into LIBRARY --license EXPR` | The same from a directory of Spectre netlists with RNL 0.4 drawings, one subcircuit per file |
| `toa-virtuoso maestro VIEW_DIR --netlists DIR --into LIBRARY --license EXPR [options]` | A `tbn` draft per enabled test and one `tpl` draft for the view; ADE calculator expressions become Python analysis scripts. The circuits measured must already be in `LIBRARY` |
| `toa-virtuoso next LIBRARY [--dry-run]` | After exporting again into a library of sealed objects: drops unchanged drafts, rewrites references to the sealed names, and makes changed drafts next generations (`base`) |
| `toa-virtuoso lib LIBRARY --name NAME --title TEXT --license EXPR` | A frozen library (`lib`) draft of the drafts and latest objects, with their readable names |
| `toa-virtuoso check LIBRARY` | Nothing; checks drafts and objects against TOA 0.2 as sealing would |

Exit codes: `0` done, `1` problems found (for `maestro`, also when an enabled test fails to
export), `2` usage error. `--dry-run` on `convert`, `maestro`, `next` and `lib` writes nothing.
There is no `--json` output.

Options worth knowing:

- `convert`: `--init` (make `LIBRARY` a new library), `--process NAME`, `--devices FILE` (device
  table), `--device-file FILE` with `--write-device-file` (write the element-definition file outside
  the library) or without it (read and hash an existing one), `--skip-lib LIB` (libraries not
  exported: their cells become devices), `--names FILE`, `--allow-partial`.
- `maestro`: `--drawing CELL=DIR` (the testbench cell `CELL` exported by `rnl-virtuoso` into `DIR`, so
  the testbench carries its schematic; without it the testbench has no drawing and `maestro`, its
  `--report` and `check` say which ones and how to add it), `--config FILE` (units, tolerances,
  descriptions of metrics), `--defaults` (guess
  what the configuration leaves out and say so in each metric's description), `--report FILE`
  (a Markdown report for the designer, also with `--dry-run`), `--model-sums FILE`,
  `--skip-lib LIB` with `--device-dir DIR`, `--other-views DIR`, `--veriloga DIR`.

## A typical round

1. **On the Virtuoso host** (a person's machine and account): export the schematics with
   `rnl-virtuoso`, skipping PDK and vendor libraries; copy the Maestro view and the nominal netlist
   of each test, and export each testbench cell too (for `--drawing`). Copy everything without
   line-ending conversion (files with CR are rejected).
2. **Schematics:** `toa-virtuoso convert EXPORT_DIR --into LIB --init --license EXPR ...`
3. **Verification views:** run `toa-virtuoso maestro ... --drawing CELL=DIR --defaults --report report.md --dry-run`
   first, have the designer fill in the configuration the report proposes, then export with
   `--config`.
4. **Only when `LIB` already holds sealed objects:** `toa-virtuoso next LIB --dry-run`, then
   `toa-virtuoso next LIB`.
5. `toa-virtuoso lib LIB --name NAME --title TEXT --license EXPR`, then `toa-virtuoso check LIB`.
6. In `LIB`: `toa seal ./`, remove `toa-virtuoso.yaml`, and preview publishing with
   `toa source . --publish --to ADDRESS --latest -n` (see [workflows.md](workflows.md)).
7. A person reviews the disclosure summary, commits and pushes with `git`; then
   `toa check --types .`.

## Rules for agents

- Running anything on the Virtuoso host, and which libraries count as PDK or vendor libraries
  (`--skip-lib`), are the person's decisions.
- Never copy foundry model files, PDK paths, or device-model text into drafts or into files the
  library publishes; reference them through the element-definition file instead.
- Do not invent units or tolerances: use `--defaults` only to draft a configuration, and show the
  `--report` to the designer before the final `maestro` export.
- Choosing the license (`--license`), the publish address, and committing or pushing stay with the
  person, as for `toa` itself.
