## Annex C (informative) Left for later versions

Version `0.2` leaves these open. Until a later version defines them, deployments and tools decide for themselves, and what they decide is not part of TOA.

- **Withdrawn and superseded marks, aliases:** the files of a library that change (6.6) have no format in `0.2`.
- **The layout of an index,** and the index and records of a platform that takes in objects (8.3).
- **The table of aliases and SHA-256:** which old and new names stand for the same content when the hash algorithm changes (chapter 10); the way to move from SHA-1 to SHA-256.
- **Layouts and large files:** the prefix `lay` is reserved. How large files such as layouts and post-layout netlists are kept, for example by a column of addresses, or by treating a large file as a file dependency with `sha256` (chapter 9).
- **A subdirectory of a repository as a library:** `0.2` defines only a whole repository as a library (6.1).
- **Other columns of dependencies:** `dependencies` and `references` may gain columns later, such as addresses and environments (3.3); the Python version and packages that the analysis script of a testbench needs may then move into a column for the environment.
- **Kinds of relation:** such as saying in `references` whether something was "ported from" or "drew on" another object; telling dependencies needed at run time from dependencies that only say where something came from. Each is added as a new column, or as a field within a column.
- **Configurations:** using another combination of submodules (behavioural, transistor level, post-layout) without making new objects all the way up, like the config view of OpenAccess.
- **Requirements on statistics:** `0.2` judges Monte Carlo requirements only sample by sample (chapter 15); requirements such as an upper limit on `sigma` or a lower limit on yield are to be added later.
- **Other adapters:** adapters between testbenches (how their metrics correspond), and adapters of other types (chapter 17).
- **File dependencies that do not enter the simulation:** such as how process files for layout and DRC rules are used.
- **Removing private intermediate versions before publication:** the lineage carries the names of private generations out with it; a tool may help an author point `base` straight to the previous public version.
- **Verilog and SystemVerilog:** `0.2` does not take them in; sealing a circuit or testbench that has such files is an error by default (3.5, Annex D.1).
- **Other simulators:** Annex D has only the basic forms for Spectre and SPICE; Monte Carlo in SPICE, and simulators that write hierarchy differently, such as Xyce, are to be added later.
