# TOA 0.2 workflows and handoff guide

Practical procedures for AI agents and operators using `toa` and its eight type tools (`toa-ifc`,
`toa-ckt`, `toa-tbn`, `toa-tpl`, `toa-evd`, `toa-adp`, `toa-doc`, `toa-lib`). For full option flags
and diagnostic codes see [commands.md](commands.md); for YAML syntax and schema rules see
[formats.md](formats.md).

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
| `index` | `library`: `key`, `address`, `ok`, `objects`, `new`, `gone` |
| `tpl tests` | `test`: `name`, `configs[]`, `inputs` (each value paired with `from`) |
| `assemble` | `assembled`: `dir`, `run` (full `toa-run.json` object) |
| `evd new` | `record`: `draft`, `path`, `fill[]` |
| `evd check --fix` | `fixed`: `path`, `changes[]` |
| `evd compare` | `compare`: `result`, `differences[]`, `stats` (for `statistics`) |
| diagnostics | `diag`: `level`, `code`, `spec`, `object`, `path`, `message`, `forceable`, plus optional `host`, `key`, `line`, `tool`, `test`, `rules`, `rule`, `statistics` |
| final line | `result`: `status` (`done`\|`problems`\|`incomplete`\|`usage`), `ok`, `errors`, `warnings`, `unchecked[]`, `why[]` |

## Examples

The [`examples/`](../examples/) folder bundles a self-contained copy of the TOA 0.2 sample library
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
