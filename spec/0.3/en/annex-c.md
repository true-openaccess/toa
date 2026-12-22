## Annex C (informative) Left for later versions

Version `0.3` leaves these open. Until a later version defines them, deployments and tools decide for themselves, and what they decide is not part of TOA.

- **Withdrawn and superseded marks, aliases:** the files of a library that change (6.6) have no format in `0.3`.
- **The layout of an index,** and the index and records of a platform that takes in objects (8.3).
- **The table of aliases and SHA-256:** which old and new names stand for the same content when the hash algorithm changes (chapter 10); the way to move from SHA-1 to SHA-256.
- **Signoff evidence, post-layout netlists, large-blob streaming and layout ecosystem extensions:** chapter 9 and chapter 20 define `lay` (`kind: laylark` and `kind: gds`) together with locked and unlocked external GDSII file dependencies, while leaving these follow-up parts for later versions and companion tools:
  - physical verification signoff kinds in `evd`, such as `drc` and `lvs` (chapter 16);
  - post-layout parasitic-extracted netlist objects (`pex`);
  - adding a `kind` field to `ckt` (not added in `0.3`);
  - streaming reads and writes for large binary blobs in repository tools (`toa-repo`), and remote address columns for large external files;
  - layout import and export in `toa-virtuoso`, layout rendering in Gazettoa, and other binary layout formats such as `kind: oasis`.
- **A subdirectory of a repository as a library:** `0.3` defines only a whole repository as a library (6.1).
- **Other columns of dependencies:** `dependencies` and `references` may gain columns later, such as addresses and environments (3.3); the Python version and packages that the analysis script of a testbench needs may then move into a column for the environment.
- **Kinds of relation:** such as saying in `references` whether something was "ported from" or "drew on" another object; telling dependencies needed at run time from dependencies that only say where something came from. Each is added as a new column, or as a field within a column.
- **Configurations:** using another combination of submodules (behavioural, transistor level, post-layout) without making new objects all the way up, like the config view of OpenAccess.
- **Requirements on statistics:** `0.3` judges Monte Carlo requirements only sample by sample (chapter 15); requirements such as an upper limit on `sigma` or a lower limit on yield are to be added later.
- **Other adapters:** adapters between testbenches (how their metrics correspond), and adapters of other types (chapter 17).
- **Other external tool rule decks:** chapter 20 defines how `lay` uses local process directories, external GDSII files and external netlists; external DRC/LVS foundry rule decks outside Laylark `0.2` remain open.
- **Removing private intermediate versions before publication:** the lineage carries the names of private generations out with it; a tool may help an author point `base` straight to the previous public version (chapter 20 specifies `toa-lay sanitize` for redacting private process bindings into a fresh `lay` draft).
- **Verilog and SystemVerilog:** `0.3` does not take them in; sealing a circuit or testbench that has such files is an error by default (3.5, Annex D.1), and portable circuit assembly for `lay` rejects them (chapter 20).
- **Other simulators:** Annex D has only the basic forms for Spectre and SPICE; Monte Carlo in SPICE, and simulators that write hierarchy differently, such as Xyce, are to be added later.
