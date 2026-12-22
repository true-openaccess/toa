# Test vectors of TOA 0.3

Data for testing an implementation of the standard against the rules of TOA `0.3` (`toa-0.3.md` beside this folder). Section numbers such as (2.2) refer to the standard.

- **What an expectation says.** Each vector gives the expected value, or whether the input is valid, and the section that a valid input satisfies or an invalid one breaks. It gives no message or problem code of any tool, so every implementation can use the same vectors.
- **Bytes as they are.** The [`.gitattributes`](.gitattributes) here is `* -text`: git stores and checks out every file in this directory byte for byte. The vector `bytes` depends on it, since one of its files ends in CR LF. Copy these files as raw bytes; a copy that converts line ends no longer matches.
- **Source.** The vectors are written by [`scripts/spec/vectors.py`](../../../scripts/spec/vectors.py) and [`scripts/spec/vectors_03.py`](../../../scripts/spec/vectors_03.py), which also check them: `python scripts/spec/vectors.py --version 0.3 --git` recomputes every value and cross-checks the hashes with git, in a SHA-1 and a SHA-256 repository.
- **Licence.** CC0-1.0, like all data of this repository.

## Files

| Path | Content |
| --- | --- |
| `hash.json` | Hashes of sets of files (2.2, 2.3), and git trees that list the same files in a non-canonical form |
| `hash/<id>/` | The files of each hash vector, as files. The hash of the directory `hash/<id>/` is the `hash` of that vector |
| `names.json` | Strings tested against the forms of an object name, the reserved form and a draft name (2.1, 2.4) |
| `manifests.json` | Manifests `toa.yaml`, valid or not when an object is sealed (3.2, 3.3) |
| `places.json` | Type files, and the places in them that name objects and the values to be listed before publishing, given by the marks of the field definitions (chapter 9) |
| `samples.json` | The file `samples.csv` of Monte Carlo records, valid or not, and the statistics computed from it (16.3) |
| `plans.json` | Test plans, and the tests they expand into, combined (15.2, 15.4) |
| `assembly.json` | Small objects, the input of a run, and the files that assembling for Spectre and SPICE writes (7.6, Annex D) |
| `schema.json` | Exact numeric comparisons and portable regular expressions (chapter 9) |
| `sources.json` | Duplicate decoded JSON member names in source lists and removal records (4.2, 5.1) |
| `lay.json` | Adversarial conformance fixtures for the `lay` layout type: portable relative circuit assembly (20.7), overrides and waivers (20.6), full-source C3 versus `techmap` projection (20.3, 20.5), and external GDS, dual-filename symlink checks, `sanitize` and run-directory purity (20.3, 20.6) |

## `hash.json`

`vectors` is a list of sets of files:

| Field | Content |
| --- | --- |
| `id` | Name of the vector |
| `dir` | Where its files are, relative to this directory |
| `files` | The same files as JSON: path, with `/` between levels, to the content as a string. All contents are ASCII; `\n` is the byte 0x0A and `\r` the byte 0x0D |
| `hash` | The hash of the set of files (2.2): 40 lowercase hexadecimal digits |
| `sha256` | The same three steps with SHA-256: the cross-check hash (2.2) |
| `valid_object` | Whether the set of files is also a valid object. Only `object` is: the others have no `toa.yaml` and only test the algorithm (2.3) |
| `section`, `note` | The sections tested, and what the vector is about |

`noncanonical_trees` is a list of git trees, written byte for byte, that all list the two files of the vector `object`:

| Field | Content |
| --- | --- |
| `id` | Name of the case |
| `files_of` | The vector whose files the tree lists |
| `tree_body_hex` | The body of the git tree, in hexadecimal: entries of a mode, a space, a name, a 0 byte and 20 bytes of id |
| `git_tree_id` | The id git gives this tree: SHA-1 of `"tree " + length + 0 byte + body` |
| `hash` | The hash of the files the tree lists (2.2) |
| `valid` | Whether the tree is canonical. A tree that is not gives a `git_tree_id` other than `hash`; verifying from the listing must find it (7.4), and a directory named after its id is not a valid object (2.2) |

## `names.json`

`vectors` is a list of strings. Each says, for the whole string, with nothing before or after it:

| Field | Content |
| --- | --- |
| `value` | The string. Some end in a line end or start with a space, written as JSON escapes |
| `object_name` | Whether it is an object name (2.1) |
| `reserved` | Whether it has the form reserved for a later hash algorithm, prefix and 64 hexadecimal digits (2.1). Such a name is not an object name in `0.3` |
| `draft_name` | Whether it is a draft name (2.4) |
| `section` | The section that defines the form it has or misses |
| `note` | What the case is about, where it is not plain |

At most one of `object_name`, `reserved` and `draft_name` is true. A string for which all three are false is an ordinary string: outside the places that name objects it has no meaning (3.3.4).

## `manifests.json`

`vectors` is a list of manifests:

| Field | Content |
| --- | --- |
| `id` | Name of the case |
| `type` | The type of the object the manifest belongs to; its prefix is the expected `type` |
| `text` | The whole file `toa.yaml`, as a JSON string; some cases have a byte order mark, CR or a tab, written as JSON escapes |
| `valid` | Whether the manifest is valid when the object is sealed (3.2.4) |
| `reading` | Whether it is valid to a reader that is not sealing, which ignores fields and keeps columns it does not know (3.2.4, 3.3.1) |
| `rule` | `yaml` for a case about the subset of YAML (3.2.3), `fields` for one about the fields and the relations (3.2.1, 3.2.4, 3.3, 2.4) |
| `yaml_rule` | Only for the rule `yaml`: the number of the rule of 3.2.3 that the case keeps or, when `valid` is false, breaks. Each other rule is kept |
| `syntax` | Whether the file keeps 3.2.3. A case of the rule `fields` always does; one of the rule `yaml` does when `valid` is true |
| `typed_value` | Used in place of `value` when the YAML tree includes a nonfinite floating-point number. Types and ordered mapping entries are encoded as described below |
| `value` | Normally present when `syntax` is true: what the file is read as, in JSON. A tool should check this as well as `valid`, since a check of the fields may fail a file for another reason than its syntax |
| `section`, `note` | The section the case keeps or breaks, and what it is about |

Every rule of 3.2.3 has at least one case that keeps it and one that breaks it. A tool passes a case when it judges it valid or not as `valid` says, and reads the value `value` gives; it need not name the rule `yaml_rule` gives, which only says what the case is about. All cases are also read by `scripts/spec/yamlsub.py`, a reader that follows 3.2.3 rule by rule, and the valid ones by PyYAML too, which must read the same values.

The runner checks both reading and sealing. Cases `unknown-field` and `unknown-column` are accepted by readers and rejected by sealing (3.2.4, 3.3.1). Case `empty-license` is accepted by readers and fails the content check on ordinary sealing (3.2.2). Case `toa-float` fails in both modes because YAML reads `1.0` as floating point, even when an ordinary JSON Schema validator accepts it as an integer. Case `draft-name-elsewhere` is decided by the object rules (2.4).

For `typed_value`, an integer is `{"i":"<decimal>"}`, a floating-point number is `{"f":"<unsigned binary64 bits in decimal>"}` or `{"f":"nan"}`, and a string is `{"s":"<text>"}`. A mapping is `{"m":[[key,value],…]}` in the original order. Sequences are arrays, and booleans and null use the corresponding JSON values.

## `places.json`

`vectors` is a list of type files:

| Field | Content |
| --- | --- |
| `id` | Name of the case |
| `type` | The type; the field definition is `types/<type>.schema.json`, unless `schema` is given |
| `schema` | Only in some cases: a field definition written into the case, used instead, for faults that no published field definition has |
| `text` | The whole type file, as a JSON string |
| `valid` | Whether the type file passes the field definition when sealing. Rules in the text, such as no draft name outside the places (2.4), are not part of this |
| `reading` | Optional: whether lenient reading (ignoring `additionalProperties: false` while preserving `oneOf` branch selection and `not` guards) accepts the type file when different from or tested alongside `valid` |
| `draft_outside` | Optional: JSON Pointers to values or mapping keys equal to a draft name outside `places`, which pass the field definition and stop sealing under 2.4 |
| `places` | The places that name objects, in the order of `pointer`: `pointer` is a JSON Pointer to the value, or to the entry of the mapping whose key is the place; `at` is `value` or `key`; the other fields are the marks found there, `toaName`, `toaDependency` and `toaPrefix`. A value or key on which the marks conflict is no place |
| `conflicts` | The values or keys on which the marks conflict, as `pointer` and `at`: more than one schema with `toaName` applies and passes, and their `toaName`, `toaDependency` or `toaPrefix` differ. The field definition is then at fault, and a tool must not use it (chapter 9) |
| `disclose` | JSON Pointers, in order, to the values marked `toaDisclose`: what a tool that tidies before publishing lists to the user (chapter 11) |
| `sealed_manifest` | Whether the field definition has `"toaSealedManifest": true` at its root: what the manifest of this type names must already be objects when sealing |
| `manifest`, `manifest_drafts` | Only in some cases: a manifest `toa.yaml` beside the type file, and JSON Pointers to the draft names in its `dependencies.toa` and `references.toa`. When `sealed_manifest` is true, each of them stops sealing |
| `section`, `note` | The section, and what the case is about |

A value is a place only when it passes the schema with the mark (chapter 9), so a draft name where the mark is `sealed`, or an object of another prefix, is no place. Whether marks conflict is decided value by value: in `conflicting-marks-draft`, a draft name passes only the branch marked `object`, so the same field definition gives a place there. These vectors are checked against the field definitions when jsonschema is installed.

## `samples.json`

`vectors` is a list of files `evidence/samples.csv`:

| Field | Content |
| --- | --- |
| `id` | Name of the case |
| `metrics` | The `id` of each metric of the testbench, in order |
| `first`, `last` | The range of samples of the record |
| `text` | The whole file, as a JSON string |
| `valid` | Whether the file keeps 16.3 |
| `statistics` | Only when it does: for each metric, `n` and `failed`, and `mean`, `sigma`, `min` and `max` as `n` requires, computed as 16.3 says. A tool passes the case when it computes the same binary64 numbers |
| `broken` | Only when it does not: what is broken, one of `lines`, `header`, `columns`, `samples`, `value` and `overflow` (a step of the computation overflows, so no record can be written). It only says what the case is about; a tool need not name it |
| `section`, `note` | The section, and what the case is about |

In comparisons of values and statistics, `-0.0` equals `0.0`.

## `plans.json`

`vectors` is a list of test plans:

| Field | Content |
| --- | --- |
| `id` | Name of the case |
| `text` | The whole type file `tpl.yaml` |
| `defaults` | The `default` of each parameter and option of the testbench, which lie at the bottom (15.2) |
| `valid` | Whether the plan keeps rules 1 and 2 of 15.2 and items 2 and 4 of 15.4 |
| `tests` | Only when it does: every test, in the order of the rows and of the Cartesian product, with its `name` and its combined `input` |
| `broken` | Only when it does not: `config-twice`, `tbn`, `kind` (a key that is a mapping on one side and not on the other) or `missing` (no `tbn` or `dut`). It only says what the case is about |
| `section`, `note` | The sections, and what the case is about |

Numbers in `input` are JSON numbers; the spelling in `text` is what a run writes (7.6, `assembly.json`).

## `assembly.json`

`vectors` is a list of runs for Spectre and SPICE.

| Field | Content |
| --- | --- |
| `id` | Name of the case |
| `simulator` | `spectre` (Annex D.2) or `spice` (Annex D.3) |
| `objects` | Each object, by its name, as a mapping from its paths to the content of its files. The names are the hashes of these files (2.2) |
| `input` | The input of the run, as an evidence record or a combined test writes it: `dut`, `tbn`, `probes` and `conditions` |
| `file_lines` | Only in some cases: the local path that the file line of a file of `models` gives, where the case needs a path of its own |
| `entry` | Only when the run is assembled: the entry file, `input.scs` or `input.sp`, with the local paths, all absolute (7.6), written as placeholders: `<file:NAME>` for the local file the file line of `NAME` gives, `<object:NAME>` for the directory of the object `NAME`, `<run>` for the run directory. The first line of `input.sp`, the title, is written `<title>`: a comment whose text is for the tool (Annex D.3) |
| `rewritten` | Only when the run is assembled: the files rewritten into the run directory, by their paths in it, and their content |
| `stops` | Only when the tool must stop and write nothing: why, one of `probe`, `value`, `path`, `names`, `simulator` and `language`. It only says what the case is about; a tool need not name it |
| `section`, `note` | The sections, and what the case is about |

A tool passes a case when, given the objects and a file line for each file of `models`, it writes the same entry file once its local paths are replaced by the placeholders, and the same rewritten files; or, for a case with `stops`, when it stops and writes nothing. The objects of these cases keep their field definitions and 3.2.3, which `vectors.py` checks.

## `schema.json`

Each case gives a `schema` as JSON text so numeric spellings survive transport. It gives either the expected `valid_definition` for a regular expression, or YAML `input` and whether it passes the field definition (`valid`).

## `sources.json`

Each case gives JSON `input`, the `kind` (`source` or `removal`), and whether strict reading accepts it (`valid`). For a source list, `objects` is the list that remains after lenient reading and merging its object lines. For a removal record, `object` is the name expected from the sidecar path.

## `lay.json`

Four groups of adversarial conformance cases for Chapter 20 (`lay`):

| Group | Content |
| --- | --- |
| `relative_assembly` | Portable relative-path circuit assembly (20.7): bidirectional SPICE/Spectre calls, first-file `simulator lang=` switching, pre-rewrite all-instance black-box capture avoidance, `.inc` dialect inheritance from the including statement, exact-case top `ckt.subckt` check, `.va` rejection, and explicit `format: "cdl"` positive/negative cases |
| `overrides_and_waivers` | `--mount`, `--override` and `--raw-override` compilation (20.6): multi-file root-level merge, per-root precedence over whole-tree expansion, same-level and 4-tuple conflicts, file-level exemption back to the original target, multi-slot same-origin rewrite with newly introduced target-root exclusion, `waiver` override-before-mount, unoverridden sibling symbol failure, and dynamic `waiver` conservative fallback |
| `c3_and_projection` | Full-source C3 linearization versus `techmap` projection and `BaseTech` placement (20.3, 20.5): plain mixin `M` causing full-source C3 (`E3-9`) failure where `techmap` looks linearizable, `anonymous` projection reporting `unchecked`, and class-body `@cell` methods inside `BaseTech` passing check item 9 while module-top `@cell` files embedding traced `BaseTech` subclasses fail |
| `external_files_sanitize_and_purity` | External GDS pruning versus `gds_file` aliasing conservative fallback, cross-root isolation of undeclared `gds_file` paths, single-source external GDS byte verification, pre-/post-symlink dual-filename reverse `dependencies.file` byte checks (for both `.lyk` and external `file` netlists), `toa-lay sanitize` conservative retention of secondary `dependencies.file` entries, search-directory purity preflight on re-assembly, and `toa-run.json` excluding itself from `written` (20.3, 20.6) |

Every TOA object embedded in `lay.json` has its real canonical SHA-1 object name (2.2) and is checked by `vectors.py` against YAML 3.2.3 and `spec/0.3/types/*.schema.json`. Each case carries a `scope` field indicating how much of a full Laylark run it represents: `complete-object` (self-contained valid TOA/Laylark object), `static-check-object` (complete object exercising a `toa-lay check` rule), `assembly-fixture` (complete object paired with external local file/mount inputs), or `static-snippet` (partial static-assertion snippet or CLI scenario, not a standalone executable Laylark package).

## Not here yet

Vectors for well-formed object trees (3.1), `history.json` (3.4), the other rules of type files and source lists (5.1), library checks (6.4) and file lines (5.1, 7.6) are to follow. Trees that git cannot hold, such as names that differ only in case or reserved names of Windows, will be described in JSON rather than stored as files.
