# Changelog

## v0.3.4

The TOA 0.3 standard and its test vectors are unchanged.

- The Agent Skill adds `references/viewer.md` and the optional Node 18+
  helper `scripts/viewer.mjs` for TOA Viewer 0.1.2+ offline panels and
  desktop Agent connections.
- The helper now runs when invoked through a symbolic link or Windows
  directory junction. Importing it as a module still runs no commands.
- The Skill explains how to check testbench schematics across objects
  with `toa export rnl` and `rnl check --manifest library.rnl.json`.
  The scope of `toa-tbn check` is unchanged.

## v0.3.3

The TOA 0.3 standard and its test vectors are unchanged.

- Use `--rnl-path DIR` with `toa ckt check`, `toa ifc check`, `toa seal`,
  `toa verify --types` or `toa check --types`. Repeat the option to search
  multiple directories for external RNL symbol packages by name. TOA reads
  these packages without copying them into objects or changing sealed
  hashes. Explicit package paths outside the object still fail with
  `RNL2207`.
- `toa-tpl check` and `toa seal` now warn with `W_TPL_MC_SPICE` when a test
  specifies `statistics` and its testbench's first netlist is SPICE.
  The warning allows sealing. `toa tpl assemble` still stops for that test
  because TOA 0.3 Annex D.3 defines no SPICE Monte Carlo simulation form.

## v0.3.2

The TOA 0.3 standard and its test vectors are unchanged.

- Repeat `--mount SLOT=LAY|DIR` with `toa lay check` or `toa verify --types`
  to fill slots declared as `external` without changing sealed object hashes.
  Both Laylark 0.2 static checks and the `toa-types` class graph follow the
  mounted sources, including nested object bindings. The Agent Skill
  recommends `pdk` as the shared name for an external process slot.
- On a hash mismatch, `E_NAME_MISMATCH` and `E_SEAL_CHANGED` now list up to
  five suspect paths in the sealed directory, including Python bytecode
  (`__pycache__/`, `*.pyc`, `*.pyo`) and untracked files hidden by
  `.gitignore` when Git is available. Sealing still stops on a changed
  sibling object as required by §7.1. Review the paths and remove only
  unintended generated files. The Agent Skill also recommends `python -B`
  or `PYTHONDONTWRITEBYTECODE=1` when running analysis scripts.

## v0.3.1

The TOA 0.3 standard and its test vectors are unchanged.

- `toa lay assemble` adds `input_coverage` to `toa-run.json`. It lists each
  discovered Laylark (`.lyk`), netlist and GDS input with its SHA-256 and
  status (`sealed`, `draft`, `locked` or `unlocked`). The existing
  `verified_files` and `unlocked` lists keep their original meaning.
  Dynamic `gds_file` and `waiver` uses appear in `unchecked`.
- Use `toa lay assemble --require-locked-inputs` to reject drafts, unlocked
  inputs and incomplete checks before writing the run directory. This
  CLI-only option also applies to dry runs (`-n`). It checks inputs at
  assembly time and cannot detect later changes.
- The Agent Skill's Mode B guide shows how to reuse one sealed layout with
  a public synthetic PDK and an authorized private adapter.

## v0.3.0

- TOA 0.3 is frozen. Chapter 20 adds `lay`, the ninth standard type.
  Use `toa lay check` for Laylark 0.2 sources and GDS objects, `toa lay assemble`
  to prepare a local evaluation, and `toa lay sanitize` to prepare a separate
  draft for disclosure review. `toa ckt assemble --relative` produces portable
  circuit inputs. The Agent Skill includes all nine type tools and a runnable
  layout workflow.
- **Breaking change:** `toa export rnl` writes only RNL Format 3. Use
  `library.rnl.json` and a Format 3 reader such as `rnl` 0.7.0. Update scripts
  that expect Format 2, its filename or its summary. Shared testbenches get
  distinct entries for each `(tbn, dut)` pair, with isolated bindings even
  through nested includes.
- `toa lay export` creates a `laylark.workspace_envelope` 0.1 preview from a
  layout run. Choose `mixed` for local files, `embed` for inline attachments
  or `web` for inline text and HTTPS resources. Export never publishes files.

## v0.2.4

This patch updates `toa` and its eight type tools. The [TOA 0.2 standard](https://true-openaccess.github.io/toa/en/spec/0.2/) and its test vectors are unchanged.

### Changes

- `toa export rnl` writes an RNL Format 2 library manifest (default `rnl.lib.json`).
  Open local circuits, testbenches and drafts in place, with per-unit bindings, interface
  symbol packages and entry points selected from test plans. Use `-n` to check the export
  without writing, `--entry` to order starting units and `--leaf` for external devices.
  For the web viewer, place the manifest in a common parent of all referenced directories.

## v0.2.3

This patch updates `toa` and its eight type tools. The [TOA 0.2 standard](https://true-openaccess.github.io/toa/en/spec/0.2/) and its test vectors are unchanged.

**If you appended plans to a source list with an earlier version**, check the model paths in the assembled netlists. If two plans use different models with the same file name, regenerate the list from the original mappings into a new file. Updating the tools alone cannot restore a mapping omitted by an earlier version.

### Changes

- `toa source -o` keeps existing lines and adds object-specific file mappings when a later
  invocation resolves the same file and hash to a different path. Plans appended separately
  now assemble with the same models as plans written together.
- `toa index` prefers a readable verified copy with current analysis after an upgrade. With
  only obsolete analysis available, it keeps the locations and reports `E_INDEX_ANALYSIS`.
  Moving an object no longer changes its order in `same_files`.
- `toa source -u` and the index compare file requirements as well as object dependencies.
  A confirmed removal can still have verified successors in `newer`. In format 4,
  `dependencies_changed` remains a boolean for comparable manifests and is explicitly
  `null` when the comparison is unavailable. Readers should distinguish `null` from `false`.
- `toa index` uses a local checkout supplied by any group for the same address and branch.
  `toa fetch` finds objects through local lists included by the user's own workspace list.
  For indexing, use `-w FILE` to select such an inner list directly.

## v0.2.2

Patch release of `toa` and its eight standard type tools (implementing [TOA 0.2](https://true-openaccess.github.io/toa/en/spec/0.2/); the standard and test vectors are unchanged). It fixes what two independent code reviews of 0.2.1 found. Several fixes change what the tools report, so that they judge as the standard says.

### Changed behaviour

- **Lists of a library resolved from the library root (5.1):** in the volumes under `library.source/` and in the source list beside an object, `local` sources and `include` lines without `sources` are now relative to the root of the library, not to the directory of the list. Before, `toa verify library.source.jsonl` run from outside the library reported the objects its volumes give as `not on this machine` and still passed; now they are found and verified. The same base is used when fetching, locating and indexing.
- **Spectre components, Verilog-A primitives and SPICE `X` lines (13.4 item 6):** the names of Spectre's built-in components (`resistor`, `capacitor`, …) count as defined only for Spectre statements. A Verilog-A module has a list of its own: the primitives of table E.1 of annex E of Verilog-AMS (`resistor`, `ipulse`, `vcvs`, `mosfet`, …), matched without regard to case where nothing else of that name is defined (E.2.1). `ccvs`, `cccs` and a mutual inductor, which Verilog-AMS cannot instantiate (E.3.1), and the other components of Spectre (`vsource`, `bsource`, …) are not in it: a module that instantiates one now gives `E_UNDEFINED` (or `I_ELEMENTS`). A SPICE `X` line names a subcircuit, so `X1 a b resistor` with no such subcircuit now gives `E_UNDEFINED` (or `I_ELEMENTS` when device definition files are listed).
- **Verilog-A instances with attributes:** an instance with attributes before it on its line, `(* … *)`, is checked as one without them. 0.2.1 skipped such an instance: a module or component it names that is defined nowhere now gives `E_UNDEFINED` (or `I_ELEMENTS`), and `toa-ckt check` exits 1 where it exited 0. Attributes and parameters are read as Verilog writes them: a `'` in a number (`'h1`, `4'b0`, `'sd3`) is no quote, and a backslash in a string escapes the character after it, so `(* s = "a\"*)" *)` ends where it should. 0.2.1 also skipped an instance whose parameters have such a number (`#(.dc('sd3))`); it is now checked the same way.
- **Dry runs of several drafts in a repository with a filter driver:** `toa seal -n` and `toa seal -k -n` ask git for each file that has a `filter` attribute at the file's own path, as sealing does. Before, the files of several drafts with the same attributes were all given to git at the path of the first, so a clean filter that uses the path (`%f`) could let a dry run pass where sealing stops with `E_SEAL_GIT_HASH`. The same goes for attributes that `git check-attr` writes alike and git applies apart: a driver named `unset` or `unspecified`; `ident`, `text` or `crlf` set and the string value `set`; `text` or `crlf` unset and the string `unset` where a file with neither is converted (`core.autocrlf`, `eol=lf`, `eol=crlf`); `working-tree-encoding` set or unset. Each file with one of these is given to git at its own path, and so is a file with `text` the string `unset` and a `crlf` attribute, which git then reads in place of `text`. `core.autocrlf` is read as git reads it: a key with no value is true, an empty value false.
- **Bounds of field definitions on 32-bit targets:** `minLength`, `maxLength`, `minItems`, `maxItems`, `minProperties` and `maxProperties` are kept as 64-bit values. A build for `wasm32` no longer cuts a large bound and now judges as a 64-bit build does.
- **Cross-check hashes per copy (8.3):** the index keeps the SHA-256 cross-check hash of every copy of an object, not one per name and library, so two copies of one name in one library with different hashes now raise the `sha256-conflict` alarm. The index's `state.json` keeps more (its internal version changes), so the first run of 0.2.2 reads every library again; the times first seen are kept. For a library on this machine, the hash of each copy is computed in every run from the reading that checks the files' SHA-1, never kept from the last run: a file changed in place under the same SHA-1 does not keep the hash of what was there.
- **An index interrupted while it was put in place:** a run now marks its temporary directory once the new index is whole there. A run killed after that is finished by the next one, which puts the rest of the new index in place; before, the next run could combine new entries with the old `state.json`. When the entries cannot be moved, `toa index` stops and says where they are. A run that fails while it puts its index in place gives up its new index before it puts the old entries back, so a run killed while it cleans up leaves the old index; when a new entry already in place cannot be moved back, the old entries stay set aside and the next run puts the new index in place. The next run takes only an entry that is not there as missing: an entry it cannot look at stops it, and everything is left as it is. The directory the old entries are set aside in is made before the new index is marked whole, so a run that cannot make it leaves nothing the next run would take for a whole index, however far its cleaning up went before it was killed. A run that cannot read the directory of the index, to look for what a killed run left there, stops and says so, and leaves it; a directory not there yet is a first index. Only the index reads its directory so strictly: `toa verify` and cleaning up after killed runs pass over an entry they cannot read and go on with the others, as 0.2.1 did.
- **Type tools that fail half way:** the field definition (`schema`) and the template of a type tool are taken only when the tool exits 0 with a last line `result` whose `status` is `done`. A tool that wrote part of its answer and then failed is a failure.
- **Files of the objects a check names:** the type tools and the run commands read the manifest, the type file and other files of the objects and drafts a target names without following links, with the size limit of 6.4. A file there that is not read (a link, not a plain file, too large) is said in `unchecked`, not taken as missing; so do `toa-tpl assemble`, `toa-evd assemble` and `toa-evd new` for the objects they check, and `toa-evd compare` says that the testbench is there and not read. A copy of the testbench here whose files do not verify is said so by `toa-evd compare` too, with why, never as not on this machine and to be fetched; it still exits 1. A file is checked on the handle it is then read from, never opened again by its path.
- **`toa_types::check` for a type not known here:** returns nothing, as it is documented to. Before, a draft name in the type file of such a type gave `E_DRAFT_NAME`.
- **One error per field in `toa-<prefix> check`, `toa verify --types`, `toa check --types` and runs:** a type tool checking a draft on its own reported an error of its own and the same error of the field definition, under two codes. The field definition's error at a field the type check already reported is now left out. `toa verify --types` and `toa check --types`, which add what the type tools say to what the field definition says, leave it out the same way: before, they said such a field twice, under the two codes. So do the checks of a sealed object a run starts from (`toa run`, `toa-<prefix> assemble`): its `E_RUN_FIELD` stops say such a field once. Only an error that `-f` does not let pass leaves the field definition's out: where the type check's error at a field is one `-f` lets pass, the field definition's error there is still said.
- **Names in a saved index state:** names in `state.json` that are not object names are left out, with what was kept of them, and said as `W_INDEX_DATES`.
- **`outln!` and `out_raw!` no longer exported by `toa-cli`:** the two macros were for the commands of `toa-cli` only and are now private to it. Code outside the crate that used them no longer builds. What the commands write is unchanged.
- **`Fetcher::lists` set through `Fetcher::set_lists` (`toa-repo`):** the field is now private, read with `Fetcher::lists()`. Setting the lists drops what was made of the lists before: the index of their lines, so lookups never go through the lines of lists replaced, and the `dependencies` their lines cached, so `Fetcher::locate` gives those of the lists now. What the lists of libraries and the lists beside objects cached stays. A dependency given by the workspace lists and by another list is taken from the workspace lists, whichever was read first, as a new `Fetcher` takes it.
- **Files given to git borrowed (`toa-repo`):** `git::FilesAt` holds `FileAt<'a>`, which is `(&'a str, &'a [u8], bool)`: a file's path, its bytes and whether it is executable, borrowed from the caller. `Git::tree_of_files` takes `files: &[FileAt<'_>]` and `Git::trees_of_files` takes `dirs: &[FilesAt<'_>]`, where they took owned `(String, Vec<u8>, bool)`. A backend that implements these two methods changes their signatures; a caller passes `(name.as_str(), bytes.as_slice(), exe)`.
- **`E_PIN_TWICE` under 12.4:** a pin name there twice in `ifc.yaml` is said with `spec` 12.4, the section that makes the rule and the one the table of codes gives. It was said with 12.2, the section of the fields.
- **A library given by address whose listing cannot be read for its check:** `toa index` takes it as not read this time, keeping what was read of it last time, as when its listing cannot be read at all. It never indexes a listing the check did not read with it. A library whose check cannot run at all is not read this time either; 0.2.1 indexed its objects and said `E_INDEX_LIBRARY`.

### Fixes

- **Temporary directories of several runs at once:** a run's lock in a directory now has a name never used before, and its file is removed before it is unlocked. Before, a run cleaning up after a killed run could remove the lock another run held, and a third run could then remove that run's temporary directory while it was in use (seen as an occasional `E_SEAL_GIT_HASH`).
- **Freezing stopped while git checks the objects:** a stop (Ctrl-C) that comes while git computes the trees of the objects frozen undoes them, as a stop before does. Before, the objects and their source lists stayed, and the command still ended with code 130.
- **Locks of a freeze that fails:** the names a freeze takes are given up on every way out, and `toa-<prefix>` gives up its locks before it ends, as `toa` does. Before, `toa-tpl assemble -k` whose freezing failed left an empty `.toa-tmp-*.lock` beside the drafts, which `toa verify` then reported as `W_LEFTOVER`.
- **An instance of a Verilog-A module with its parameters written close (`stage#(.k(1)) x0 (a, b)`):** its module is `stage`, as for `stage #(.k(1))`. A probe through such an instance of a run's tree now reaches the nets of `stage`; 0.2.1 stopped with `E_RUN_PROBE` (the instance is of `stage#`, which is no subcircuit of the tree). An instance of a testbench's socket written so in a module the testbench includes is no longer missed: `toa-tbn check` gives `E_SOCKET` and the run commands stop with `E_RUN_TBN`, as for `dut_block #(…)`; 0.2.1 let it pass and assembled the run.
- **Deeply nested patterns:** the matcher used for patterns that `regex` does not take keeps the pattern as a flat list and evaluates it with its own stack, so groups nested thousands deep no longer exhaust the stack.

### Performance

What the commands write is unchanged by these.

- **Patterns that `regex` does not take:** a single character or class in a repetition is compared directly, and the matcher reuses one work list. A string of 500,000 characters checked against `^(a{500000}|b)$` takes about 4 ms instead of 19 ms, with 22 allocations instead of 500,023.
- **Dry runs of sealing (`toa seal -n`):** the files of the drafts are given to git as they were read, not copied for it first. Twenty drafts of 10 MiB each need 200 MiB less memory.
- **Lists of libraries given by address:** a list read once is shared by every lookup in it, not copied for each name. Looking up 2,000 names in a list of 20,000 objects went from about 20 s to a few milliseconds.
- **Libraries checked and indexed:** the directory of each object is found through a map, not a scan of the whole listing; indexing a library from git reads its listing once, for the check and the index together.
- **Assembly (`toa-ckt assemble`, `toa-tpl assemble`, …):** the name of a dependency's subcircuit is found through a map, and the files rewritten are moved into the run directory's list and written from it, not copied.

### Tests

- New tests for each fix above, each failing on 0.2.1 where it can on the machine that runs it (the 32-bit bounds are checked on 64-bit targets by their values; the file links of drafts on Unix).
- A test of eight processes making temporary directories in one directory at once, in a test binary of its own.
- Stand-ins that stop a run at a chosen step (the steps of putting an index in place, a git whose first listing fails) make the failures of the index deterministic; the attributes git writes alike are checked through a dry run and sealing, each way.
- The test of the table of codes reads all production code, not only what comes before the first test module of a file; the table is checked for repeated codes and sections; a new test checks every diagnostic of representative commands against the table, and that each code of those commands is said under its own section (`E_FIELD_UNKNOWN` under 3.2.4 from `toa`, under 12.2 and 14.2 from `toa-ifc` and `toa-tbn`).

## v0.2.1

Patch release of `toa` and its eight standard type tools (implementing [TOA 0.2](https://true-openaccess.github.io/toa/en/spec/0.2/); the standard and test vectors are unchanged).

### Fixes

- **Read-only RNL checks:** Switched `toa-ifc check` and `toa-ckt check` from `rnl preview --request` to `rnl dump --request` (introduced in RNL core `0.6.5`). RNL checks remain confined to in-memory bytes of the checked objects (no host files can be read) and no longer invoke the layout solver, preventing hangs on large schematics. When `rnl` is older than `0.6.5` (or does not support `dump --request`), `toa` never falls back to `preview` and records the skipped check in `unchecked` stating that `rnl` 0.6.5 or later is required.
- **Nested sub-schema regex checks (`R13-1`):** `toa-core` now validates portable Chapter 9 patterns inside nested `$defs` sub-schemas (such as `properties.x.$defs.*.pattern`), and `scripts/spec/vectors.py` traverses all JSON Schema 2020-12 sub-schema keywords including `dependentSchemas`, `unevaluatedItems`, `unevaluatedProperties`, and `contentSchema`.
- **Large bounded regex repetition counts (`R13-2`):** Valid Chapter 9 patterns whose bounded repetition counts exceed Rust `regex`'s default compiled NFA size limit (for example `^(a{500000}|b)$`) are now evaluated directly with an exact length-clamped AST matcher instead of failing compilation and falling back to `unchecked`.
- **Test suite reliability:** Integration tests now locate built workspace binaries independently of Cargo's `build.build-dir` layout, and Unix tests copy/create temporary executables via child processes to avoid intermittent multi-threaded `Text file busy` (`ETXTBSY`) errors on Linux.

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
