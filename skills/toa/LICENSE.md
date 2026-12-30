# Licenses of the TOA skill package

Copyright 2026 many-question and contributors of the TOA project, <https://github.com/true-openaccess/toa>.
Each file in this skill package keeps the license of its kind in the repository, as recorded in
[`REUSE.toml`](https://github.com/true-openaccess/toa/blob/main/REUSE.toml). Full license texts
are in `LICENSES/`.

| Files | License | Why |
| --- | --- | --- |
| `SKILL.md`, `LICENSE.md`, `references/commands.md`, `references/workflows.md`, `references/toa-virtuoso.md`, `references/viewer.md`, `scripts/viewer.mjs` | [MIT](LICENSES/MIT.txt) | Repository default for code, configuration, CLI help, diagnostic codes, and tool guides |
| `references/formats.md` | [CC-BY-4.0](LICENSES/CC-BY-4.0.txt) | Excerpts from the TOA 0.3 library format standard and schema summaries. Reuse with attribution: "TOA library format standard 0.3, the TOA project, <https://github.com/true-openaccess/toa>", and note any changes |
| `examples/**`, `LICENSES/**` | [CC0-1.0](LICENSES/CC0-1.0.txt) | Sample objects copied from the repository's CC0-1.0 `examples/official/`, runnable walkthroughs, and bundled license text copies |
| `bin/toa` and `bin/toa-*` (prebuilt release archives only) | [MIT](LICENSES/MIT.txt) | Compiled executables of the `toa` reference tool and its nine standard type tools; third-party Rust crate notices are included in `THIRD-PARTY-LICENSES.txt` at the root of each prebuilt skill archive |

These terms and the texts in `LICENSES/` match the source repository at the commit the package was
built from; the source repository is authoritative if anything differs.
