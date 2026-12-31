# TOA 0.3 workflows and handoff guide

Practical procedures for AI agents and operators using `toa` and its nine type tools (`toa-ifc`,
`toa-ckt`, `toa-tbn`, `toa-tpl`, `toa-evd`, `toa-adp`, `toa-doc`, `toa-lib`, `toa-lay`). For full option flags
and diagnostic codes see [commands.md](commands.md); for YAML syntax and schema rules see
[formats.md](formats.md).

## Check and upgrade the TOA skill

1. **Identify the installed copy.** In the active `toa/` skill directory, read
   `metadata.version` in `SKILL.md` and run `bin/toa --version --json`
   (use `.\bin\toa.exe --version --json` in PowerShell). Compare the `version` field in the
   `kind: "version"` record with the metadata. The `toa` field identifies the standard.
   Report any mismatch between the documentation and binaries before proceeding.
2. **Check the latest stable release.** Read the tag on [GitHub Releases](https://github.com/true-openaccess/toa/releases/latest),
   the `tag_name` in the [release API](https://api.github.com/repos/true-openaccess/toa/releases/latest),
   or run `gh release view --repo true-openaccess/toa --json tagName --jq .tagName`.
   Compare it with `v<metadata.version>`. If the installed bundle matches, it is current.
   If the installed version is newer, report that and avoid a downgrade.
3. **Confirm the upgrade.** Tell the user the installed and proposed versions and the
   installation directory. Unless the user already authorized the replacement, ask before
   overwriting it. If several agents or projects have separate copies, update and verify each
   approved copy separately.

### Download and verify the platform package

Work in a new, empty temporary directory outside the installation. Download
`https://github.com/true-openaccess/toa/releases/latest/download/toa-skill-<target>.zip`
and [SHA256SUMS](https://github.com/true-openaccess/toa/releases/latest/download/SHA256SUMS)
from the same release. Select the target for the machine running the agent.

| Platform | Target |
| --- | --- |
| Linux x86-64 | `x86_64-unknown-linux-musl` |
| Linux ARM64 | `aarch64-unknown-linux-musl` |
| Windows x86-64 | `x86_64-pc-windows-msvc` |
| macOS Apple Silicon | `aarch64-apple-darwin` |
| macOS Intel | `x86_64-apple-darwin` |

**Verify before extracting.** Stop if a download fails, the zip lacks a unique checksum or its
SHA-256 differs. On Linux or macOS, set `TARGET` to the appropriate value above. Check that
the output names the selected zip and says `OK`.

```sh
TARGET=x86_64-unknown-linux-musl
base=https://github.com/true-openaccess/toa/releases/latest/download
zip="toa-skill-$TARGET.zip"
curl -fLO "$base/$zip" && curl -fLO "$base/SHA256SUMS" || exit 1
awk -v file="$zip" '$2 == file {print; n++} END {exit n != 1}' SHA256SUMS > selected.sha256 || exit 1
if [ "$(uname -s)" = Darwin ]; then
    shasum -a 256 -c selected.sha256 || exit 1
else
    sha256sum -c selected.sha256 || exit 1
fi
unzip "$zip" -d stage
```

On Windows, run in PowerShell.

```powershell
$ErrorActionPreference = "Stop"
$base = "https://github.com/true-openaccess/toa/releases/latest/download"
$zip = "toa-skill-x86_64-pc-windows-msvc.zip"
Invoke-WebRequest "$base/$zip" -OutFile $zip
Invoke-WebRequest "$base/SHA256SUMS" -OutFile SHA256SUMS
$rows = @(Select-String -Path SHA256SUMS -Pattern "  $([regex]::Escape($zip))$")
if ($rows.Count -ne 1) { throw "Expected one checksum for $zip" }
$expected = $rows[0].Line.Split()[0]
$actual = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
if ($actual -ne $expected) { throw "SHA-256 mismatch for $zip" }
Expand-Archive -LiteralPath $zip -DestinationPath stage
```

### Replace and verify

Check that `stage/toa/SKILL.md` and the staged binaries match the approved release. On Windows,
wait for all `bin/toa*.exe` processes using that installation to exit. From outside the skill
directory, move the old `toa/` to a backup outside the agent's skills directory. Move the whole
`stage/toa/` into its place so obsolete files cannot survive an upgrade.

From the new `toa/`, rerun `bin/toa --version --json`. Confirm the new `metadata.version`
matches the release tag without the leading `v`, the CLI and all nine `tools` entries
(`adp`, `ckt`, `doc`, `evd`, `ifc`, `lay`, `lib`, `tbn`, `tpl`). Check their paths point into the
new `bin/` and the final result has `ok: true`. If replacement or verification fails, restore
the backup. Never combine documentation and binaries from different releases.

## 1. Fetching and verifying objects

- **Workspace resolution order** for a bare object name (`ckt_...`):
  1. The directory holding another object/draft passed by path on the same command line.
  2. A direct child directory of the current directory with that exact name.
  3. Local directories and `local` sources in the workspace (`workspace.source.jsonl` in the current
     directory unless `--no-workspace` is set, plus any `-w FILE|DIR|ADDRESS` arguments).
- **Fetching remote trees safely:**
  - `toa -w https://github.com/example/lib.git fetch -r <name> -o objects/ --json`
  - Only hosts written in the user's own workspace list (`workspace.source.jsonl` in cwd or
    `-w FILE`) connect automatically. Hosts discovered inside library lists or sidecar
    `*.source.jsonl` files require explicit human approval; with `--json`, `toa` never prompts and
    exits `1` with `status: "incomplete"` and a diagnostic naming `host`. Ask the human before
    re-running with `--allow-host HOST`.
  - Pass `--offline` whenever working strictly with local objects and libraries.
  - To inspect one verified file without writing a directory, use `toa fetch -p FILE <name>` (plain
    stdout only; `-p` cannot be combined with `--json`).
- **Verifying local objects and directories:**
  - `toa --json verify --types DIR_OR_OBJECT` checks tree rules, `toa.yaml`, content hashes, JSON
    Schemas, and type tools. Content-check failures appear as `info` hints in `verify --types`.
  - On a directory, `verify` also reports drafts (with their would-be sealed name), unreferenced
    objects (for example left behind after `seal -k`), and `.toa-tmp-*` leftovers from killed runs.
- **Mapping local external files (PDK device definitions, simulation models):**
  - Run `toa source -dr <target> -o workspace.source.jsonl` to inspect all object and file
    dependencies and write skeleton `{"file": "...", "path": ""}` lines into a local workspace list.
  - Have the user fill in local paths. File lines are honored **only** in the user's own lists,
    never in lists inside a library.
  - Run `toa --json source -drc <target>` to verify every object and file dependency resolves
    (`complete: true`).

## 2. Creating, drafting, editing, and sealing

1. **Start from scratch** with `toa new TYPE [TARGET...] [-o DIR] [--name TAG]`:
   - `toa new ifc -o work` writes `work/ifc_draft-new/`.
   - `toa new ckt ifc_draft-new -o work` writes `work/ckt_draft-new/` and fills both
     `dependencies.toa` and `ckt.yaml`'s `ifc` field automatically.
   - Required placeholders are written as `TOA-FILL-IN`. `toa seal` always rejects `TOA-FILL-IN`
     even with `-f`.
2. **Edit existing sealed objects** with `toa draft`:
   - Single object (next generation, `base` set to original):
     `toa draft ckt_<hash> -o work`
   - Whole dependency tree in one directory (drafts reference each other by draft names):
     `toa draft -r tpl_<hash> -o work`
   - Replace an object (keep the original's `base` instead of advancing generation; requires the
     original's `base` locally when sealing):
     `toa draft --replace ckt_<hash> -o work`
3. **Follow TOA's strict YAML subset** when editing `toa.yaml` and `<prefix>.yaml` (details in
   [formats.md](formats.md)):
   - UTF-8 without BOM, LF line endings only, trailing LF, no tabs outside quoted/block scalars,
     no trailing spaces, no `---`/`...`, single space after `:` and `-`.
   - Floating-point numbers must include a decimal point and signed exponent (`1.0e-9`, never `1e-9`).
   - Quote strings starting with digits/`+`/`-`/`.` (such as `'23.1.0'`, `'2026-12-01'`) and words
     like `'on'`, `'off'`, `'yes'`, `'no'`, `'n'`, `'y'`.
4. **Check and preview before sealing:**
   - Run `toa --json <prefix> check work/<draft>` to inspect hard rules (`forceable: false`) and
     content checks (`forceable: true`).
   - Run `toa --json seal -n work` to preview sealing order, final hash names, draft-name
     substitutions, and all diagnostics without modifying disk.
5. **Seal or freeze:**
   - `toa --json seal work` seals all drafts directly inside `work` atomically: substitutes draft
     names at manifest and schema-marked positions, generates `history.json`, checks schemas and
     type tools, runs a second-pass hash check with installed git if inside a git repository,
     renames directories and sidecars, and writes `<name>.source.jsonl`.
   - Unchanged drafts automatically resolve back to their `base` object (`how: "unchanged"`).
   - `toa --json seal -k work` freezes copies into hash-named objects while keeping drafts editable.
   - `toa --json seal -f work` allows `forceable: true` content checks to pass (hard rules never
     pass with `-f`); ask the human before passing `-f` and report every bypassed check.
   - Clean up unwanted frozen copies later after inspecting `toa --json verify work`.

### Keep Python bytecode out of sealed objects

When running an analysis script directly from a sealed testbench, use
`python -B tbn_<hash>/analyze.py` or set `PYTHONDONTWRITEBYTECODE=1`.
Write analysis results outside the object. Imports can otherwise create
`__pycache__/*.pyc` beside the script. Git ignore rules can hide those files
from `git status`, but TOA hashes them. `toa verify` reports `E_NAME_MISMATCH`
and `toa seal` stops with `E_SEAL_CHANGED` even for a sibling draft.
Review the reported paths, remove only confirmed generated files and verify
again. Restore modified originals from a trusted copy.

## 3. Tidying and publishing a library

`toa` never runs `git commit` or `git push`. Prepare the library, review disclosures with the human,
verify a clean checkout, and let the human commit and push:

1. Ensure the library root has `.gitattributes` containing `* -text` (no drafts remaining inside
   the library directory).
2. Check out the currently published baseline into a detached worktree:
   ```sh illustrative
   git worktree add --detach ../published origin/main
   ```
3. Preview everything that will become public (do not skip `-n`):
   ```sh illustrative
   toa --json source . --publish --to https://github.com/example/lib.git --base ../published --latest -n
   ```
   Review every `public` record with the human: `object` (files and byte counts), `file_dep`
   (`file`, `match`, `sha256`), `disclose` (values marked `toaDisclose`, such as model section
   names), `address`, `name_only`, `ancestor`, `external_dep`, `foreign`, and `changed`.
4. After human approval, run the same command without `-n` to tidy sidecar source lists, rebuild
   `library.source.jsonl`, and update `latest` marks (use `--mark NAME` / `--unmark NAME` if a
   series forked and `W_LATEST_CANDIDATES` is reported).
5. Ask the human to commit with `git add -A && git commit`, then verify a clean checkout against
   the published baseline before pushing:
   ```sh illustrative
   git worktree add --detach ../check HEAD
   toa --json check ../check --base ../published --types
   ```
   Pass `--rules platform.rules.jsonl` if the target hosting platform provides a rules table.
   Note that repository-side rules (first-parent chain, SHA-1 format, git tree hashes) are checked
   by `git` in library CI (`tests/ci/library-ci.sh`), not by `toa check`, and are listed in
   `unchecked`.
6. **Removing a published object:** run `toa new removal NAME --reason "..." --commit <sha> --to <addr>`
   before removing the directory and its `.source.jsonl` with `git rm`, then re-run
   `toa source . --publish --to <addr>`.
7. **Optional timestamping:** to prove an object name existed by a given date before or at
   publication, put a timestamp proof (such as an OpenTimestamps `.ots` file over the bare object
   name without newline) in `<name>.stamps/`.

## Check external RNL symbol packages

For a named `@USE-PACKAGE` dependency, pass each local package directory
explicitly. Use the same paths when checking and sealing.

```sh illustrative
toa ifc check IFC --rnl-path ./pdk_symbols
toa ckt check CKT --rnl-path ./pdk_symbols --rnl-path ./shared_symbols
toa seal DRAFT --rnl-path ./pdk_symbols
toa verify --types LIBRARY --rnl-path ./pdk_symbols
toa check --types LIBRARY --rnl-path ./pdk_symbols
```

TOA reads UTF-8 `.rnl` files directly in each real directory and one
subdirectory deep, skipping hidden names and links. Keep files within
16 MiB each and 64 MiB total per request. RNL receives virtual files only.
These packages supply names during checks and stay outside the sealed hash.
Explicit package paths must still resolve inside the object (`RNL2207`).
If a name cannot be resolved (`RNL2205`), check the package name, version
and search directories before sealing.

### Check testbench schematics across objects

For netlists, TOA 0.3 §14.4 applies the hygiene rules in §13.4 item 3.
`toa-tbn check` does not validate `@RNL` records. Only `toa-ckt` and
`toa-ifc` use `--rnl-path` during type checks. To check a testbench with
its interface and optional DUT, run `toa export rnl` from their common
parent to generate a Format 3 manifest, then run
`rnl check --manifest library.rnl.json --offline` with RNL 0.7.0 or later.

## Open a TOA library in RNL Viewer

Run `toa export rnl` from a common parent of the local units and symbol packages. The default
target is the current directory. You can also select directories, source lists, objects or
drafts. The manifest refers to the existing files, so keep the library in place.

1. Preview the export with `toa --json export rnl -n`. Check the `export` counts, any
   diagnostics and the final result. The preview writes nothing.
2. Run the same command without `-n` to write `library.rnl.json`. To select a different output
   file, pass `-o FILE` on both runs. For the web viewer put the manifest in a common parent
   directory so every unit, package and search directory is below it. Only the local and
   desktop viewers can follow paths going up with `..`.
3. Open `library.rnl.json` in RNL Viewer. In the web viewer, select its folder when prompted.

For example, from a workspace containing a copy of the bundled `official` library, start with
its testbench and leave an external device named `nfet` outside the library.

```sh
toa --json export rnl official -o library.rnl.json --entry strongarm-comp/offset.g1 --leaf nfet -n
toa --json export rnl official -o library.rnl.json --entry strongarm-comp/offset.g1 --leaf nfet
```

Fetch dependencies locally first. The exporter writes a Format 3 library with relative
sources. Repeat `--entry` to order starting files by object name, path or label. A plan
selects its exact testbench and DUT pairs. Variants share physical sources but have
separate logical paths and per-file redirects, including nested includes. The summary
counts logical files and file-level subcircuit bindings. Repeat `--leaf` to add external
names to the inferred leaves.

Use `rnl` 0.7.0 or another Format 3 reader. Run `rnl check --manifest library.rnl.json --offline` and inspect
`rnl view --manifest library.rnl.json --offline --no-svg` for the expected bindings.
Pass `--entry LOGICAL_PATH` to RNL to select another entry. Solve into a new directory
with `-o DIR` to keep TOA files unchanged. Re-export after changing dependencies.

## 4. Assembling circuits and simulation handoffs (`toa-run.json`)

Neither `toa` nor any type tool executes simulators or analysis scripts. Assembly produces
self-contained netlist inputs plus a machine-readable handoff file `toa-run.json` (`"toa": "run/1"`).

### Circuit netlist assembly (`toa-ckt assemble`)

```sh illustrative
toa --json ckt assemble ckt_<hash> -o ckt-out
```

Writes renamed netlists (`7.6` collision-free subcircuit renaming), a top include file, and
`toa-run.json` with `"kind": "circuit"`, `subckt`, `renamed`, and `check_only` (device definition
files and `symbol.rnl` kept out of the netlist so they do not conflict with PDK models). Useful for
LVS, schematic viewing, or downstream EDA tools.

For a Laylark consumer, choose `toa ckt assemble CKT --relative [--format spice|spectre|cdl]`. See [layout handoff](#layout-handoff-with-toa-lay).

### Test plan inspection and simulation assembly (`toa-tpl`)

1. Expand all tests and see which config supplied each value:
   `toa --json tpl tests tpl_<hash>`
2. Dry-run assembly to verify objects, probes, and local model files:
   `toa --json tpl assemble tpl_<hash> -t <test> -n`
3. Assemble a run directory:
   - **Official run (`kind: "run"`):** all inputs are sealed objects, or pass `-k` to freeze drafts
     into objects first (`-k --no-plan` freezes selected test inputs without freezing an unfinished
     plan draft). Output directory must not already contain files. Required to create an evidence
     record with `toa evd new`.
   - **Debug run (`kind: "debug"`):** assembling drafts without `-k`. Re-assembling into the same
     debug directory replaces previously written files unless results already exist there.
   - **SPICE limitation:** `W_TPL_MC_SPICE` warns when a statistical test
     starts with a SPICE testbench netlist. The plan can be sealed, but
     `toa tpl assemble` stops for that test. TOA 0.3 Annex D.3 defines
     Monte Carlo assembly for Spectre only.
   - **Monte Carlo options:** `--mode each|batch` (when the plan omits `statistics.mode`),
     `--sample K` (single sample `K`).
   - **Mixed Spectre/SPICE netlists:** pass `--lang-switch` when Spectre includes SPICE files/models.

### Reading `toa-run.json` to run a simulation

Key fields of `toa-run.json` (`"toa": "run/1"`):

| Field | Meaning |
| --- | --- |
| `kind` | `"circuit"`, `"debug"`, or `"run"` (only `"run"` is accepted by `toa evd new`) |
| `top` | Top entry netlist file to pass to the simulator (`null` for Monte Carlo `mode: "each"`, where each item in `mc.samples` has its own `dir` and `top`) |
| `simulator` | `name`, testbench `flags`, target `results` directory name, and expected `format` (`psfascii` or `nutascii`) |
| `analysis` | `entry` (absolute path to analysis script), `sha256`, `python` constraint, `packages`, `packages_sha256` |
| `conditions` | Resolved parameters, options, models (with local `path` and `sha256`), `probes` (full hierarchical paths), `probe_nets` |
| `conditions_json` | Exact JSON payload to write verbatim to `<results>/conditions.json` (no local paths or hashes) |
| `mc` | Present for Monte Carlo runs: `mode`, `first`, `last`, and (for `each`) `samples[]` with per-sample `dir`, `top`, `conditions`, and `conditions_json` |
| `objects` / `written` | Verified input objects and SHA-256 checksums of every file `toa` wrote (`toa evd new` re-verifies all of these) |
| `record_draft` | Present when `kind == "run"`: pre-populated `toa.yaml` and `evd.yaml` skeleton |

**Simulation handoff checklist (with human oversight):**

1. Invoke the simulator on `top` inside the run directory, passing `simulator.flags` plus the
   simulator flags needed to write `simulator.format` output into `simulator.results` (do not
   override format or output location; keep any local sandbox/scheduler launcher out of the command
   recorded later in `evd.yaml`).
2. Write `conditions_json` verbatim into `<results>/conditions.json` (for Monte Carlo `mode: "each"`,
   write each sample's `mc.samples[i].conditions_json` into that sample's `<results>/conditions.json`;
   for `mode: "batch"`, split results per sample and add `"sample": k`).
3. **Get human approval** before running `analysis.entry` (Rule 3: fetched scripts are untrusted).
   Once approved, run `python <analysis.entry> <results> <output>` (once per sample for Monte Carlo).
4. Keep the run directory outside any TOA library—`toa-run.json` and assembled entry netlists hold
   absolute machine paths.

## 5. Evidence records (`evd`) and Monte Carlo statistics

1. **Create an evidence record draft from an official run (`kind: "run"`):**
   ```sh illustrative
   toa --json evd new run-dir -o drafts
   ```
   `toa-evd new` re-verifies every object in `objects` and every SHA-256 in `written` before
   creating the draft, rejecting tampered or `debug` runs.
2. **Fill in the `TOA-FILL-IN` fields** in `evd.yaml` (and add `license` / `author` in `toa.yaml`
   if desired):
   - `environment.simulator.version`: exact simulator version string (quoted if it starts with a
     digit, e.g. `'23.1.0'`).
   - `environment.simulator.command`: the simulator command with paths relative to the run
     directory—never absolute machine paths (`E_EVD_COMMAND`) and never local sandbox/job-scheduler
     wrappers.
   - `metrics`: measured numbers (or per-metric stats maps for `kind: mc`).
   - `evidence`: key summary files copied under `evidence/` (not raw multi-gigabyte waveforms).
3. **Monte Carlo (`kind: mc`) statistics:**
   - Write per-sample results into `<draft>/evidence/samples.csv`.
   - Run `toa --json evd check --fix <draft>` to compute exact IEEE 754 binary64 statistics
     (`'n'`, `failed`, `mean`, `sigma`, `min`, `max`), update `evd.yaml` in place without altering
     other fields or comments, and run all `evd` checks.
4. **Seal the evidence record:** `toa --json seal drafts` (note `toaSealedManifest: true`: all
   referenced objects in an `evd` must already be sealed objects, never drafts).
5. **Reproduce or compare records:**
   - Reproduce an existing record's inputs into a fresh official run directory:
     `toa --json evd assemble evd_<hash> -o rerun`
   - Compare two records of the same testbench:
     `toa --json evd compare evd_<hashA> evd_<hashB>` -> `result` is `same`, `different`,
     `insufficient`, or `statistics` (for two `mc` records with different inputs).

## Layout handoff with toa-lay

Chapter 20 defines `lay` for source layouts and GDS streams.
Laylark 0.2 is a separate installation. Use the
[complete five-object example](../examples/lay-workflow.md) to try this offline.

### Create and seal a layout

Start with `toa lay template` and `toa lay schema`. Run `toa new lay -o lib --name design`,
fill in `lib/lay_draft-design/toa.yaml` and replace the placeholder in `lay.yaml`.
Use a title, a license and explicit `dependencies.toa` and `dependencies.file` for
all referenced objects and external files. Choose one layout kind.

| Kind | Files and bindings |
| --- | --- |
| `laylark` | Set `language: laylark_0_2`. Put modules under `src/` with an SPDX header and `from __future__ import laylark_0_2`. Keep process classes separate from module-level cells and entries. List `classes`, `cells` and `entries` by `file.lyk:Symbol`. Declare slots in `uses` and each process in `techmap` with its source, abstract flag and direct technology bases. |
| `gds` | For a static stream use `kind: gds`, `path: data/macro.gds` and its byte `size`. For an external stream use `file: macro.gds` instead of `path`, declare the file dependency and map it locally. Check the stream's structure names before binding it. A GDS object supplies bytes to a design via `--gds-file`. It has no executable entry. |

```sh
toa -w workspace.source.jsonl lay check lib/lay_draft-design --json
toa -w workspace.source.jsonl seal -n lib
toa -w workspace.source.jsonl seal lib
```

Pass a `lay` object or draft directory to `toa-lay check`. A bare `.lyk` file
gives usage exit 2. Use `laylark check src/main.lyk --json` for that file.
Native `toa-lay` checks and forwarded Laylark errors both emit `code: E_LAYOUT`;
when `message` begins with `Laylark check: `, inspect its payload for the nested
Laylark diagnostic, including its code and source location.

Inspect diagnostics and the final `unchecked` list. The optional checker reads the
language version from `laylark --version`, mounts available slots against `src/`,
and performs a read-only check. Missing tools, unresolved external slots and
transitive mounts can leave checks incomplete. Resolve the slots and run
`laylark check --config eval-config.json --deep --json` after assembly.
Never edit a sealed object in place. Start revisions with `toa draft`.

### Prepare a circuit and choose a root

Use `toa ckt assemble CKT --relative [--format spice|spectre|cdl] -o circuit`
to inspect the portable netlist tree independently. Select a dialect appropriate
for the top circuit and inspect its top subcircuit and rewritten includes.
Portable CDL aggregation rejects language switches. An external CDL file may
switch to SPICE or Spectre within that file. A child inherits the active dialect
and returns control to its parent's dialect.

Use `-w workspace.source.jsonl` for local object libraries and private file mappings.
Supply the sealed `lay_<hash>` or an explicit object directory. For debugging, a
draft in the resolved graph sets `draft: true`. Seal the whole graph and reassemble
before recording a reproducible result. Start with `-n` and use a dedicated run
directory outside every input root. Replace uppercase placeholders below.

```sh
toa -w workspace.source.jsonl lay assemble DESIGN --entry main.lyk:main --netlist sch=CKT -o run -n
toa -w workspace.source.jsonl lay assemble DESIGN --entry main.lyk:main --netlist sch=CKT -o run
```

`--entry FILE:FUNC` selects an `@entry` and uses its declared process and logical
netlists. For an isolated `@cell`, supply a concrete `--tech` key or
`TARGET:FILE:CLASS`, exact positive micrometre values for `--dbu` and `--grid`,
and arguments matching the cell signature. Supply positional values in `--args`
and named values in `--kwargs`. Use tagged JSON for exact numbers. For a cell
taking only a width `w`, bind its top instance to `Mini` in logical netlist `sch`.

```sh
toa lay assemble DESIGN --cell cells.lyk:Block --tech Demo --dbu 0.001 --grid 0.005 --args '[]' --kwargs '{"w":{"kind":"num","value":"4"}}' --netlist sch=CKT --bind-netlist sch:Mini -o run-cell
```

Windows PowerShell can strip JSON quotes from `--args` and `--kwargs`.
Prefer `--spec bindings.json` or call the executable with a Python argument
list and pass each JSON value as one argument.

### Redirect a process and avoid name collisions

Use root IDs from the object names or the assembled `roots` map. A global
`--override` follows imports and aliases to the defining class (root, module
and original class name). Two local aliases can therefore match the same rule.
Even with caller-specific overrides, the entry binds one implementation. Before
entry, Laylark requires it to satisfy every loaded top-level cell that declares
only `@abstract` interfaces; top-level cells naming a concrete implementation and
technology-class `@cell` methods are checked when called, with mismatches
reporting `E18-4`.
Inspect `load_overrides` before building.

| Intent | Option |
| --- | --- |
| Replace matching imports of a technology across the tree | `--override TechKey=PDK:tech.lyk:Alt` |
| Change imports for just one caller root | `--override CALLER_ROOT:TechKey=PDK:tech.lyk:Alt` |
| Redirect one load by its original path and symbol | `--raw-override CALLER_ROOT:CALLER_FILE:FROM_PATH:FROM_SYMBOL=TARGET:TO_PATH:TO_SYMBOL`. Omit `CALLER_FILE:` for a root-wide rule. |
| Supply an external mount locally | `--mount pdk=DIR` or `--mount CALLER_ROOT:pdk=DIR` |

A caller-specific choice takes precedence over the tree default. A file-specific
raw rule can exempt one file. Avoid conflicting rules for the same source.
Two libraries can both generate `PAD`. Assign distinct prefixes using
`--gds-name 'ROOT_A=*:A_{name}'` and `--gds-name 'ROOT_B=*:B_{name}'`.
Rules are ordered. Put a narrow pattern before the catch-all. Inspect the final
structure manifest for accidental merges or collisions.

For repeatable settings or names containing delimiters, save a JSON object and pass
`--spec bindings.json`. Replace the IDs and keep local paths out of published objects.
Do not also set the same binding on the command line.

```json
{
  "overrides": [{"tech_key": "Demo", "target": "PDK", "file": "tech.lyk", "class": "Alt"}],
  "netlists": {"sch": {"file": "models.lib", "format": "spice", "section": "tt"}},
  "gds_names": {"ROOT_A": [{"pattern": "*", "template": "A_{name}"}]}
}
```

### Check external inputs

- `--netlist LOGICAL=CKT|FILE` selects a circuit or an explicit local file.
  A structured `file` in `--spec` names a declared dependency resolved via the
  workspace. Set `format` if complete successful dialect scans disagree.
  `--copy-netlists` requires a self-contained external netlist. Otherwise keep
  the original include tree available.
- `--gds-file RELPATH=LAY|FILE` binds a search key to a GDS object or stream.
  Check for local files shadowing staged keys and for different bytes under one
  key. Structure renaming cannot repair a file-content conflict.
- Lock external bytes with `sha256` in `dependencies.file` where possible.
  If an NDA precludes publishing a digest, use the permitted descriptive or
  matching fields. Inspect `W_LAYOUT`, `unlocked` and `verified_files`. A local
  observed digest cannot substitute for a published lock. Secondary imports
  and includes must also match applicable file fingerprints.
- On reassembly, unmanaged files in search directories can change lookup.
  If preflight fails, preserve the files and choose a fresh run directory.

### Check which inputs are locked

Start with `toa lay assemble DESIGN -n --json`. Read `run.input_coverage` in
the `layout` record and `unchecked` in the final `result`. A completed run
also stores `input_coverage` in `toa-run.json`. Each row identifies a discovered
`laylark`, `netlist` or `gds` input by physical `path`, observed `sha256` and
its source or binding. Paths and hashes are local review data.

| Status | What it covers |
| --- | --- |
| `sealed` | Bytes in a verified sealed object, including original circuit sources before rewriting |
| `draft` | Bytes in an editable object |
| `locked` | An external input verified against a declared SHA-256 |
| `unlocked` | `no_sha256` for a declaration without a digest, `undeclared_secondary` for a secondary input without a matching declaration, `local_dir` for a bare directory or `cli_file` for a direct file argument |

An external GDS stream keeps its own lock status even when its pointer object
is sealed. Copying a netlist does not lock it. The older `verified_files` and
`unlocked` lists track dependency checks and explicit files. They can include
unused declarations and omit undeclared secondary files. An empty `unlocked`
list alone does not establish coverage.

For a release candidate, run `toa lay assemble DESIGN --require-locked-inputs -o run`.
This CLI-only switch rejects every draft or unlocked input and every incomplete
check, including dynamic `gds_file` and `waiver` uses. Expect `E_LAYOUT`, exit 1
and no run directory changes, even with `-n`. Omit the switch for a full dry-run
report. Static assembly cannot guarantee what the evaluator will read later.
Keep inputs unchanged between assembly and execution or recheck their hashes.

**Mode B: one sealed design, two environments.** Declare `uses: {pdk: external}`
and a technology source `{slot: pdk, path: tech.lyk}`. Load the same public
symbol from `@pdk/tech.lyk` in both environments. With the same upper-level
`lay_<hash>`, use `--mount pdk=PUBLIC_PDK` for a sealed synthetic PDK and
`--mount pdk=PRIVATE_ADAPTER` for an authorized local adapter. A bare adapter
directory is unlocked. For strict private runs, mount a sealed adapter object
and pin every external module it loads, including helpers, in its
`dependencies.file`. Map private files through the local workspace. Keep
the private adapter and both runs separate from the shared design.

Use `pdk` as the common external process slot across templates. Point it at
the Laylark root containing the modules loaded as `@pdk/...`, or supply a
Laylark object name or directory to use its `src/` and nested bindings.

```sh illustrative
toa lay check DESIGN --mount pdk=./technology --json
toa verify --types --mount pdk=./technology LIBRARY --json
```

Repeat `--mount SLOT=LAY|DIR` for distinct slots. These read-only checks
fill only slots declared `external`. Concrete object and file bindings stay
in force. Other objects ignore unused slots. `workspace` is reserved.
Review `unchecked` for unavailable tools or unresolved inputs. Pass the
mount again when assembling. Check-time mounts do not change object hashes.

### Bind an external GDS stream

For a standalone `kind: gds` object, put the following dependency in `toa.yaml`.
Replace the example digest with the file's SHA-256. Quote digit-leading hashes
so the TOA YAML reader treats them as strings.

```yaml
dependencies:
  file:
    - file: pad.gds
      sha256: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
```

In `lay.yaml`, use the exact byte count and key `tops` by original structure name.
An empty mapping declares a top without an interface or circuit association.

```yaml
kind: gds
file: pad.gds
size: 4096
tops:
  PAD: {}
```

Map the file in the workspace and pass `--gds-file pad.gds=GDS_OBJECT` to
`toa lay assemble`. In the consuming Laylark cell, map each used source
(layer, datatype) pair explicitly, even when the output numbers stay the same.
For example, keep layer 1, remap layer 2 and deliberately discard layer 99.

```python
pad = gds_file("pad.gds", root="PAD", layers={
    (1, 0): layer(1, 0),
    (2, 0): layer(20, 0),
    (99, 0): None,
})
place(pad)
```

Omitting `layers` supplies an empty map. In strict mode a missing entry for
any used source pair raises `E12-4`.

### Run Laylark separately

TOA reads source roots in place. The two handoff documents are `eval-config.json`
and `toa-run.json`. Assembly also stages required netlist and GDS inputs. Check
`kind: layout`, `draft`, the effective bindings and the SHA-256 of every `written`
path. The list includes the config and excludes `toa-run.json` itself. The tool
does not run Laylark. Keep raw TOA `--json` logs, `eval-config.json` and
`toa-run.json` local. They can contain machine-specific absolute paths.

Run these from the run directory. The first command checks without writing files.
Add `--deep` for deeper checking. The last command replays assertions offline.

```sh
laylark check --config eval-config.json --json
laylark build --config eval-config.json --out-dir out --check --json
laylark assert out/layout.gds out/check-evidence.json --json
```

By default, `--check-level auto` can skip subcell assertions, and violations
alone still allow exit 0. To check subcells and waivers and fail on violations
or unchecked assertions, run this from the run directory with a fresh output path.

```sh
laylark build --config eval-config.json --out-dir full --check --check-level full --fail-on violation,unchecked --json
```

For cross-machine handoff, share the authorized Laylark outputs `layout.gds`,
`structure-manifest.json`, `check-evidence.json` and `eval-report.json`, plus
`check-report.json` when built with `--check`.

Keep `--out-dir`, `--out` and `--record` disjoint from every declared `roots`
directory, `netlist_map` root, `gds_search_paths` directory and `eval-config.json`.
Neither side may equal, contain or sit inside the other. Overlap causes exit 4
without writes. Use `run/out` only when `run/` itself is not an input root and
the output is clear of every input. Read the final JSON Lines result and inspect
the number of assertions actually exercised before reporting coverage.

### Export a layout preview

Use a trusted layout run. Preview export reads module trees, staged GDS files
and netlists including their dependencies. Review the dry-run file list before
sharing. Repeat assembly if the inputs change.

```sh illustrative
toa lay export run --mode mixed -o local.json
toa lay export run --mode embed --json
toa lay export run --mode web -n
toa lay export run --mode web --map urls.json -o web.json
```

- `mixed` references local directories by file list and digest. Keep it on the source machine.
- `embed` emits JSON Lines containing the envelope and `attachments_base64`. Decode the attachments in the host.
- `web` inlines UTF-8 text. Map binary files to direct HTTPS URLs serving the exact original bytes.

For `web` or `mixed`, an optional `--map` file such as
`{"ip/pad.gds":"https://example.org/ip/pad.gds"}` selects a unique relative
name or a virtual path from `-n`. Mapping one file in mixed mode switches
its directory to web delivery, so supply URLs for all binaries there.
Export does not upload anything. Pass the `eval_config` string in
`laylark.workspace_envelope` 0.1 unchanged to preserve exact integers.

### Prepare a public draft

```sh
toa lay sanitize DESIGN -o review/lay_draft-public --redact-tech Demo --strip-entries internal.lyk
```

Choose a new draft directory. `--redact-tech` replaces private technology
bindings with external slots. `--strip-entries` removes a whole source file
and its entries. Check that no retained module still loads it. Review each
`sanitize-review` record. The tool keeps possible secondary `dependencies.file`
references by default. Use `--drop-file DEP_FILE` only after checking indirect
loads and includes. Inspect raw layer numbers, coordinates, comments, attachments
and private names by hand. Check and seal the reviewed draft separately.

## 6. JSON Lines record reference

Every `--json` invocation emits one JSON object per line with `"kind"`. Common non-`diag` record
kinds:

| Command | Record `kind` and key fields |
| --- | --- |
| `--version` | `version`: `name`, `version`, `toa`, `git`, `tools[]`, `not_tools[]` |
| `new` | `written`: `path`, `what` (`draft` \| `removal`), `fill[]` |
| `draft` | `draft`: `from`, `draft`, `path` |
| `seal` | `sealed` (or `frozen` with `-k`): `draft`, `object`, `how` (`new` \| `unchanged` \| `existing`), `path`; `renamed` |
| `verify` | `object`: `name`, `path`, `ok`, `referenced`; `draft`: `name`, `path`, `would_be`; `list`: `path`, `ok`; `leftover`: `path` |
| `source` | `object`: `name`, `state`, `path`\|`source`; `file`: `file`, `for[]`, `state`, `path`, `tier`; `update` (`-u`) |
| `source --publish` | `tidied`, `library`, `public` (`what`: `object`\|`file_dep`\|`disclose`\|`address`\|`name_only`\|`ancestor`\|`external_dep`\|`foreign`\|`changed`) |
| `fetch` | `fetched`: `name`, `path`, `from` |
| `export rnl` | `export`: `format`, `path`, `dry_run`, `files`, `entries`, `bindings`, `symbols`, `leaves` |
| `index` | `library`: `key`, `address`, `ok`, `objects`, `new`, `gone` |
| `tpl tests` | `test`: `name`, `configs[]`, `inputs` (each value paired with `from`) |
| `toa-ckt assemble` | `assembled` with `dir`, `run` (full `toa-run.json` object) |
| `toa-lay assemble` | `layout` with `dir`, `dry_run`, `run` (layout handoff) |
| `evd new` | `record`: `draft`, `path`, `fill[]` |
| `evd check --fix` | `fixed`: `path`, `changes[]` |
| `evd compare` | `compare`: `result`, `differences[]`, `stats` (for `statistics`) |
| diagnostics | `diag`: `level`, `code`, `spec`, `object`, `path`, `message`, `forceable`, plus optional `host`, `key`, `line`, `tool`, `test`, `rules`, `rule`, `statistics` |
| final line | `result`: `status` (`done`\|`problems`\|`incomplete`\|`usage`), `ok`, `errors`, `warnings`, `unchecked[]`, `why[]` |

## Examples

The [`examples/`](../examples/) folder bundles a self-contained copy of the sample library
(`examples/official/`), two dummy external files (`examples/local/devices.cdl` and
`examples/local/models.lib`), and `examples/workspace.source.jsonl`. Every runnable walkthrough
below is executed in CI against the compiled `toa` binaries:

- [examples/01-verify-and-inspect.md](../examples/01-verify-and-inspect.md) — Verify objects and
  libraries, resolve dependencies, expand a test plan, and build a local index.
- [examples/02-draft-and-seal.md](../examples/02-draft-and-seal.md) — Create drafts from scratch
  and from existing objects, preview sealing, verify unchanged drafts return to base, and seal a
  new generation.
- [examples/03-assemble-and-evd.md](../examples/03-assemble-and-evd.md) — Assemble a circuit
  netlist tree, assemble an official test run (`toa-run.json`), and draft an evidence record.
- [examples/lay-workflow.md](../examples/lay-workflow.md) — Seal a five-object library, redirect a process, verify a layout handoff and sanitize a draft.
