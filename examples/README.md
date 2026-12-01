# Small examples

Four small TOA 0.2 libraries and a workspace list, made by the reference tool `toa` from drafts.
They are for tests and documentation; the case libraries of TOA are separate repositories.

The libraries here are the files of each library at its last commit, without the git history.
The conformance test `toa/tests/examples.rs` builds them again from the drafts it holds, step by
step and with fixed dates, so every object name and commit is the same on every machine:

```sh
cargo test --test examples                                   # build, check, compare with this directory
TOA_EXAMPLES_WRITE=1 cargo test --test examples              # write this directory again
TOA_EXAMPLES_OUT=/some/empty/dir cargo test --test examples  # keep the git repositories and their index
```

Each step seals the drafts (`toa seal`), tidies the source lists and gives or moves the `latest`
marks (`toa source --publish --latest`), and commits. Every commit passes the library check (6.4) against the one
before, and `toa index` over the workspace list finds no problem. The addresses
`https://example.org/toa-examples/<library>.git` are made up, and so are the devices (`nfet`,
`pfet`), the device definition file `devices.cdl` and the model file `models.lib`: no process
design kit is named. The objects lie flat at the top of each library, one of the two layouts 6.2
recommends; the readable names and groups are in the library lists (the names as the type tools suggest them at sealing, the groups as a maintainer writes them).

| Library | What it shows |
|---|---|
| `official` | A module definition `strongarm-comp` (`ifc.yaml` with its pins), a circuit netlist `razavi.g1` that depends on a device definition file, a testbench `offset.g1` (socket, parameters and options with defaults, the format of results) and a test plan `signoff.g1` whose configs expand into four tests, sealed together while naming each other by draft names. A note added after publication beside the module definition. Its first release frozen as a frozen library `official.g1` (type `lib`): its members are its `dependencies.toa`, their readable names in `lib.yaml` |
| `lee` | Another module definition `dyn-latch-cmp`; `lee.g2`, copied out of `lee.g1` with `toa draft` (the next generation by default), so its `base` is g1 and it is of generation 2. The library list is in volumes under `library.source/`; `toa source --publish --latest` moved its `latest` mark from g1 to g2. `lee.g1` was removed later: `toa new removal` wrote a removal record where it was, the directory was removed, and its line in the list is marked `removed`. The lineage of g2 still checks through the record |
| `alice` | `wrap-lee.g1` and `g2`, circuit netlists of official's module definition made of lee's (`uses`), and an evidence record (`evd`, `kind: sim`) of g1 with official's testbench, under the conditions of one test of official's plan, which it names in `references`; it does not write that test as its `test`, since the test's `dut` is another (16.6 item 5). `toa source --publish --latest` moved its `latest` mark from g1 to g2, so the index offers g2 as the newer version of g1 (7.5). Its library list includes the lists of `official` and `lee` by address, lines its maintainer added |
| `official-chen` | A fork of `official` taken after the release: the same objects under the same names and marks, and a new circuit netlist `lowkick.g1` that refers to `razavi.g1` (`references`) without `base`, so it starts a series of its own and is not a newer version of it. A document that refers to both, and a note of its own |
| `workspace.source.jsonl` | The workspace list including the four library lists, each by its address and by a local checkout beside the list |

Where to look:

- An object directory, its name the hash of its content, and the files beside it: the
  `ifc_…` directory of `official` and its `.notes` and `.source.jsonl`.
- A source list beside an object that needs objects of other libraries, each with the address,
  commit and path where it is published (5.1, 5.2): the one beside alice's `evd_…`, which lists
  its dependency tree.
- A library list in volumes, with a removed object and a `latest` mark: `lee/library.source.jsonl`
  and `lee/library.source/`; the removal record `lee/ckt_….removed.json`.
- `history.json` of an object with an ancestor: alice's second circuit netlist.
- A frozen library and its members: `official/lib_…/toa.yaml` and `lib.yaml`.

The local sources in the workspace list point to directories beside it. `toa index` reads them
as directories, so it runs here too: `toa index -o /some/dir` (the index is not kept here). The
git repositories, with their history, are built with `TOA_EXAMPLES_OUT`.

All files here are CC0-1.0 (`toa/REUSE.toml`), and every object says so in its `license`.
