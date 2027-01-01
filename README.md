# TOA (True-OpenAccess)

<a href="https://plain-analog.github.io/" rel="noopener">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://plain-analog.github.io/badges/v1/included-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://plain-analog.github.io/badges/v1/included-light.svg">
    <img alt="PlainAnalog Included" src="https://plain-analog.github.io/badges/v1/included.svg" height="24">
  </picture>
</a>

TOA is a plain-text format standard for circuit design libraries where every design object is a directory named by the content hash of its files, making designs self-organizing, tamper-evident, and agent-native.

- **Website:** <https://true-openaccess.github.io/toa/>
- **Standard (TOA 0.3):** [HTML & PDF](https://true-openaccess.github.io/toa/en/spec/0.3/) · [English Markdown](spec/0.3/toa-0.3.md) (normative) · [Chinese Markdown](spec/0.3/toa-0.3.zh.md)
- **Tools reference:** <https://true-openaccess.github.io/toa/en/tools.html> · [Changelog](CHANGELOG.md)
- **TOA Viewer 0.1.4:** [Open online](https://true-openaccess.github.io/toa/viewer/) · [Download](https://github.com/true-openaccess/toa/releases/tag/viewer-v0.1.4)
- **Gazettoa (library browser):** <https://true-openaccess.github.io/gazettoa/>

## Install

`toa` ships with nine type tools (`toa-ifc`, `toa-ckt`, `toa-tbn`, `toa-tpl`, `toa-evd`, `toa-adp`, `toa-doc`, `toa-lib`, `toa-lay`) implementing TOA 0.3. Keep `toa` and `toa-<prefix>` in the same directory on your `PATH`.

### Prebuilt binaries

Download the archive for your platform from [GitHub Releases (`v0.3.4`)](https://github.com/true-openaccess/toa/releases/tag/v0.3.4) and verify it against `SHA256SUMS`:

| Platform | Archive |
| --- | --- |
| Linux (x86_64, static musl) | `toa-v0.3.4-x86_64-unknown-linux-musl.tar.gz` |
| Linux (aarch64, static musl) | `toa-v0.3.4-aarch64-unknown-linux-musl.tar.gz` |
| Windows (x86_64, static MSVC) | `toa-v0.3.4-x86_64-pc-windows-msvc.zip` |
| macOS (Apple Silicon) | `toa-v0.3.4-aarch64-apple-darwin.tar.gz` |
| macOS (Intel) | `toa-v0.3.4-x86_64-apple-darwin.tar.gz` |

### Build from source

Requires Rust 1.89 or later:

```sh
git clone https://github.com/true-openaccess/toa.git
cd toa
cargo build --release --locked -p toa-cli    # builds toa and toa-<prefix> in target/release/
```

Or install all binaries directly to Cargo's bin directory:

```sh
cargo install --path crates/toa-cli --locked
```

Verify the installation:

```sh
toa --version
```

## Quick start

### Create, check, and seal a circuit

```sh
toa new ifc
toa new ckt ifc_draft-new
# fill in the TOA-FILL-IN fields and netlist files
toa ckt check ckt_draft-new
toa seal ./
```

### Fetch from another library and assemble a simulation run

```sh
toa -w https://github.com/example/lib.git fetch -r tpl_<hash>
toa source -dr tpl_<hash> -o workspace.source.jsonl
# fill in local model file paths in workspace.source.jsonl
toa tpl assemble tpl_<hash> -n              # check that objects and files are ready
toa tpl assemble tpl_<hash> -t <test>       # write the run directory and toa-run.json
```

### Tidy and check a library before publishing with git

`toa` never commits or pushes. Tidy the library, verify it against the published baseline, then commit and push with `git`:

```sh
toa seal ./
git worktree add --detach ../published origin/main
toa source . --publish --to https://github.com/example/lib.git --base ../published --latest -n
toa source . --publish --to https://github.com/example/lib.git --base ../published --latest
git add -A && git commit -m "Publish updated circuit"
git worktree add --detach ../check HEAD
toa check ../check --base ../published --types
git push
```

## The reference tool

`toa` organizes objects; it never runs simulations or analysis scripts. The core `toa` handles the common rules (chapters 1 to 11); each type tool `toa-<prefix>` checks and assembles its type (chapters 12 to 20), and `toa <prefix> ...` forwards directly to it. Every command supports `--help` and `--json`.

| Command | What it does |
| --- | --- |
| `toa new TYPE [TARGET...]`, `toa new removal TARGET...` | create an empty draft of a type, or write removal records for library objects |
| `toa draft TARGET...` | copy drafts out of objects (`-r` whole dependency tree, `--replace` keep `base`) |
| `toa seal TARGET...` | seal drafts into hash-named objects (`-k` freeze and keep drafts, `-f` force content checks) |
| `toa verify TARGET...` | verify objects, drafts, directories, and source lists (`--types`, `--sha256`) |
| `toa source TARGET...` | locate objects and file dependencies (`-d` deps, `-r` tree, `-c` check, `-u` updates, `-o` write list) |
| `toa source LIBDIR --publish --to ADDRESS` | tidy sidecar source lists, rebuild `library.source.jsonl`, and list disclosures before committing |
| `toa fetch TARGET...` | fetch and verify objects by name (`-r` tree, `-o` target dir, `-p` print one file) |
| `toa check LIBDIR` | run the library check on a checkout (`--base`, `--types`, `--rules`) |
| `toa index` | build a sharded JSON index of the libraries in a workspace |
| `toa ckt assemble CKT --relative` | prepare portable circuit netlists for layout |
| `toa lay check LAY` / `toa lay sanitize LAY -o lay_draft-public` | check a Laylark 0.2 or GDS object and prepare a separate draft for disclosure review |
| `toa lay assemble LAY -o run` | write `eval-config.json` and `toa-run.json` for a separate Laylark invocation |
| `toa lay export run --mode mixed -o local.json` | export a `laylark.workspace_envelope` 0.1 preview in `mixed`, `embed` or `web` mode |
| `toa export rnl [TARGET...]` | write an RNL Format 3 manifest (`library.rnl.json`) to open local circuits, testbenches, and drafts in place |

Use `rnl` 0.7.0 or another Format 3 reader for `library.rnl.json`. For a layout walkthrough see the [five-object example](skills/toa/examples/lay-workflow.md) and [preview export guide](crates/toa-cli/doc/lay-export.md).

Every type tool implements `check`, `label`, `schema`, and `template`. In addition: `toa-ckt assemble`, `toa-tpl tests`, `toa-tpl assemble` (`-k` freezes drafts first), `toa-evd check --fix` (computes Monte Carlo statistics from `samples.csv`), `toa-evd new`, `toa-evd assemble`, and `toa-evd compare`. Assembling writes `toa-run.json` for whichever simulator or script runs the job.

Short options may be combined (`-drc`), and each letter keeps the same meaning across commands.

## Repository map

| Path | Content |
| --- | --- |
| `spec/0.3/` | The TOA 0.3 standard in English and Chinese, field definitions (`types/`), and test vectors (`vectors/`) |
| `spec/0.2/` | The previous standard and its compatibility test vectors |
| `spec/0.1/` | The earlier TOA 0.1 draft standard (retained for reference) |
| `crates/` | Reference tool workspace: `toa-core`, `toa-types`, `toa-repo`, `toa-cli` (`toa` and its nine type tools) |
| `tests/` | Conformance tests, network/git tests, and library CI script (`tests/ci/library-ci.sh`) |
| `examples/` | Small TOA 0.2 sample libraries |
| `skills/toa/` | Agent Skill package source for TOA 0.3 (`SKILL.md`, references, and runnable examples) |
| `site/` | Project website source and build script |
| `i18n/` | Translations and glossaries; English is the only core language |
| `scripts/` | Build and verification scripts for the standard, i18n, and Agent Skill |

## Licenses

Code is under MIT. The specification text and documentation (`spec/`, `docs/`, `crates/**/doc/`) are under CC-BY-4.0. Test data and examples (`spec/vectors/`, `spec/0.2/vectors/`, `spec/0.3/vectors/`, `tests/`, `examples/`) are under CC0-1.0, except the Rust/shell/Python test runner code under `tests/` which is MIT. [`REUSE.toml`](REUSE.toml) gives the full mapping and [`LICENSES/`](LICENSES/) holds the license texts.
