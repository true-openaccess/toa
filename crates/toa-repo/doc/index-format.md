# The index of `toa`, format 4

Status: format 4 since 2026-11-29, with the fifth draft of the tool (`docs/toa-commands.md` 3.8).
The format may still change before the tool's first release; readers check the version.

Format 4 against format 3: the index reads no commits. Gone are a library's `commit`, `date` and
`previous`; a location's `first_commit`, `first_date` and `first_signature`; an object's `first`;
the `commit` and `date` of notes, timestamp proofs and removal records. New is `first_seen`, the
time the index first saw an object, a place or a removal record, and a library's `gone`. The
same files of 8.3 are put in order by `first_seen`. Problems carry the section of the standard
under `spec`, as every `--json` record does.

The standard leaves the layout of an index to the tool that writes it (8.2, 8.3). This is the
format of the reference tool `toa`. It is the tool's own format: it is versioned, and it may change
between versions of the tool; a reader checks the version first.

Section numbers such as (8.3) refer to the standard, `toa/spec/0.2/toa-0.2.md`.

## 1 What the index is

`toa index` reads every library the workspace includes (8.1; docs/toa-commands.md 2.1), and writes
what it found:

- every object directory of every library, verified (7.4), with the cross-check hash of its files
  (2.2), its manifest and its type file;
- where each object is: library and path, and when the index first saw it there (8.2, 8.3);
- what each library says about it: notes (4.1), timestamp proofs (4.3), removal records (4.2),
  source lists and `latest` marks (5);
- the direct relations, both ways: who depends on it and who refers to it, `base` and who builds
  on it, the verified and the declared part of `history.json` and the generation, and the newer
  versions the `latest` marks give (3.4, 5.2, 7.5, 8.3).

It is derived data: when lost, it can be built again (8.2), with new times of first seeing.

## 2 Layout

```text
<out>/
  index.json                   the root: format version, the libraries, counts, alarms
  libraries/<key>.json         one per library
  objects/<hh>/<name>.json     one per object name; <hh> is the first two hex digits of its hash
  problems.jsonl               every finding, one JSON object per line (section 8)
  state.json                   what a later run needs (section 9); readers ignore it
```

- **Resolving one name reads one small file** (8.3): `objects/<hh>/<name>.json`, where `<hh>` is
  taken from the 40 hex digits after the underscore. A name the index does not know has no file.
- Every file is UTF-8 JSON without a byte order mark, ending with LF. Paths inside the index use
  `/`.
- **No local paths** (8.3): the index holds paths relative to the root of each library, and `git`
  addresses as the workspace list writes them, never a path of the machine that built it. A
  library that is only on the machine (a `local` source) appears with its key and without an
  address.
- `<out>` may hold other files: only the five entries above are written, and replaced as a whole:
  written into a temporary directory first, the old entries set aside, the new ones renamed into
  place; when a rename fails, the old ones are put back, so the index is the old one or the new
  one, never part of each. A run killed on the way leaves its temporary directory; the next run
  first finishes it: once the new index was whole there (it holds `.ready`), the new entries left
  there are put in place, else the old entries set aside are put back. When that cannot be done,
  the run stops and says where the entries are.

## 3 `index.json`

```json
{
  "toa-index": 4,
  "tool": "toa 0.2.3",
  "standard": "0.2",
  "built": "2026-11-29T12:00:00Z",
  "libraries": [
    {"key": "official", "address": "https://github.com/example/lib", "branch": "main", "objects": 120, "readable": true}
  ],
  "counts": {"objects": 431, "valid": 425, "names": 450},
  "alarms": [
    {"kind": "sha256-conflict", "name": "ckt_…", "places": [{"library": "a", "path": "…", "sha256": "…"}]}
  ],
  "same_files": {"min_size": 256, "common_groups": 5, "common_authors": 5, "common_cap": 200, "listed": 50}
}
```

- `toa-index` is the format version. A reader that does not know the version stops.
- `built` is the start of the run, UTC. It is also the `first_seen` of everything first seen in
  this run.
- **Times** are ISO 8601 in UTC, to the second (`2026-11-29T12:00:00Z`). They are the times of
  this tool's runs, never dates written by committers.
- `alarms` lists what must be looked at by people: one name with two different cross-check hashes
  in two places (8.3, chapter 11).
- `same_files`: the numbers this tool chose for the same files of 8.3 (the `same_files` of each
  object, section 5).

## 4 `libraries/<key>.json`

```json
{
  "key": "official",
  "groups": ["official"],
  "address": "https://github.com/example/lib",
  "branch": "main",
  "readable": true,
  "library_yaml": {"toa": "library/1", "title": "…"},
  "includes": [
    {"from": "library.source.jsonl", "include": "library.source.jsonl", "branch": "main",
     "sources": [{"git": "https://…"}]}
  ],
  "objects": ["ckt_…", "ifc_…"],
  "removed": ["ckt_…"],
  "gone": [{"name": "ckt_…", "removal": "ckt/…/ckt_….removed.json"}],
  "problems": [{"level": "error", "code": "E_LIB_ATTRIBUTES", "spec": "6.1", "path": ".gitattributes", "message": "…"}]
}
```

- **The key** is the `group` of the include line that brings the library in, joined with `/` when
  it is included through several levels (`libraries/<a>/<b>.json`); when a line has no group, the
  key is the host and path of the address with every character other than `[a-z0-9-]` made `-`;
  for a directory given with `-w`, the same form of its name. When two libraries would get the
  same key, the second gets the same form of its branch appended when the first is another branch
  of the same repository, else that form of its address, then `-2`, `-3`, … while still taken.
- **One library, one record:** a library is an address and a publication branch. Two include
  lines with the same address (5.1, "two addresses are the same") and the same `branch` are one
  library; `groups` lists every group it is reached by. Two branches of one repository are two
  libraries. The index uses the first available local checkout across those lines before
  trying the address, even when the first line gives only the address.
- `readable: false`, with the reason in `problems` (`E_INDEX_LIBRARY`, with `host` when a host was
  not allowed), for a library that could not be read this time; the rest of the record is then
  the previous run's, if any (8.3).
- `library_yaml` is `library.yaml` read by the rules of 3.2.3 and written as in section 6.
- `includes` are the include lines of the library list that point to other libraries (those with
  `sources`).
- `objects` are the object names whose directories are in the library now; `removed` the names
  that have only a removal record here; `gone` the objects that were here the last time and are
  not now, each with the path of its removal record here, or `null` (7.5).
- `problems` are those of the library check (6.4) that are about the library, not about one
  object. The problems of an object are in its own file.

## 5 `objects/<hh>/<name>.json`

One file per name the index knows: every object found in a library, every name with a removal
record, and every name that something depends on, refers to or builds on.

```json
{
  "toa-index": 4,
  "name": "ckt_1ec6249c…",
  "prefix": "ckt",
  "present": true,
  "first_seen": "2026-11-03T12:00:00Z",
  "valid": true,
  "problems": [],
  "sha256": "<64 hex>",
  "manifest": {"toa": 1, "type": "ckt", "title": "StrongARM comparator wrapping Lee's latch", "license": "MIT",
               "base": "ckt_cd15…", "dependencies": {"toa": ["ifc_945c…", "ckt_f1ed…"]}},
  "type_file": {"ifc": "ifc_945c…", "subckt": "wrap", "form": "composition", "files": {"netlist": ["wrap.scs"]}},
  "title": "StrongARM comparator wrapping Lee's latch",
  "references": [{"name": "ifc_945c…", "at": "toa.yaml:dependencies/toa/0", "kind": "dependency"}],
  "base": ["ckt_cd15…"],
  "history": {
    "listed": ["ckt_cd15…"],
    "verified": ["ckt_cd15…"],
    "declared": [],
    "nearest": null,
    "state": "verified",
    "generation": 2,
    "generation_state": "verified"
  },
  "files": [{"path": "toa.yaml", "size": 412, "blob": "<40 hex>", "sha256": "<64 hex>"}],
  "locations": [
    {"library": "official", "path": "ckt/strongarm-comp/wrap-lee.g2/ckt_1ec6…",
     "first_seen": "2026-11-03T12:00:00Z",
     "notes": [{"file": "20261103-clk.md", "size": 812, "text": "…"}],
     "stamps": [{"file": "20261124-btc.ots", "kind": "opentimestamps", "size": 1210}],
     "source_list": "ckt/strongarm-comp/wrap-lee.g2/ckt_1ec6….source.jsonl",
     "label": "strongarm-comp/wrap-lee.g2",
     "latest": true}
  ],
  "same_files": {"earlier": [], "later": [], "common": []},
  "removals": [
    {"library": "fork", "path": "ckt/…/ckt_1ec6….removed.json", "first_seen": "…", "valid": true,
     "confirmed": false, "record": {"toa": "removed/2", "object": "ckt_1ec6…", "path": "…"}}
  ],
  "depended_by": [{"name": "tpl_…", "at": "toa.yaml:dependencies/toa/1"}],
  "referenced_by": [{"name": "doc_…", "at": "toa.yaml:references/toa/0"}],
  "base_by": ["ckt_77aa…"],
  "newer": [{"name": "ckt_77aa…", "marked_by": ["official"], "together": ["official"], "dependencies_changed": false}]
}
```

Field by field:

- `present`: whether an object directory of this name is in some library. `false` for a name known
  only from relations or removal records; such a file has only `name`, `prefix`, `present`,
  `first_seen` (when it was ever seen), `history` (`{"listed": …}` from a valid removal record,
  else `null`), `removals`, `depended_by`, `referenced_by`, `base_by` and `newer`.
- `first_seen`: the earliest time the index saw an object directory of this name, in any library.
  Kept from run to run, also when the object is gone.
- `valid` and `problems`: verifying (7.4) and the library check of the object (6.4), plus the
  lineage across objects (8.3). Problems use the form of section 8. Each copy is checked on its
  own; the fields read from the object (`manifest`, `type_file`, `references`, `files`, ...) come
  from a verified copy with current analysis, preferring a library read this run. After an
  upgrade, a retained location may have no compatible analysis. If no verified copy supplies
  the missing analysis, the index keeps the location and dates, sets `valid: false` and reports
  `E_INDEX_ANALYSIS`. Empty file and reference arrays in that case mean details are unavailable.
- `sha256`: the cross-check hash of 2.2, for a valid object read from a library on this machine.
  A library read by its address gives only the small files 8.3 names (the entry file, the type
  file, `history.json`), checked by git's listing: `sha256` is then `null`, as is the `sha256` of
  its other files. Two places giving two values raise an alarm (section 3) and `sha256` is then
  `null`.
- `manifest`: `toa.yaml` read by 3.2.3, written as JSON (section 6); `type_file`: the type file
  `<prefix>.yaml` likewise, as it is (3.5). How to show each type is the reader's. `null` when it
  cannot be read.
- `title`: the manifest's `title` (3.2.1); absent when the manifest cannot be read.
- `references`: every object of `dependencies.toa` and `references.toa` (3.3), in the order
  written, with `at` = `toa.yaml:<field>/toa/<index>` and `kind` = `dependency` or `reference`.
- `history`, the two parts of 8.3:
  - `listed`: `history.json` as written;
  - `verified`: from the start, the links that can be followed along `base`, each link found in
    the index (or as a confirmed removal record, below) and with a `history` that agrees;
  - `declared`: what comes after;
  - `nearest`: when `base` cannot be found, the nearest name in `listed` that can be. Only for
    people; reverse lookups and `newer` do not use it (8.3);
  - `state`: `none` (no `base`), `verified`, `partial` (a verified start, then declared), `gap`
    (the first link cannot be found), or `invalid` (a found link disagrees; the object is then
    invalid, with `E_INDEX_HISTORY`);
  - `generation`: the length of `listed` plus one (3.4); `generation_state`: `verified`.
- `files`: every file of the object, sorted by path, with its size, git blob id and SHA-256.
- `locations`: every directory of this object in every library:
  - `first_seen`: when the index first saw the object at this path of this library.
  - `notes`: the notes beside this copy (4.1), each with its size; `text` is the note as written
    when it is at most 64 KiB, else `null`. Notes are untrusted text of others (chapter 11).
  - `stamps`: the timestamp proofs beside this copy (4.3): every file of its `.stamps/`
    directory, in directories inside it too, sorted by `file`, its path relative to the
    directory. With each: `kind`, **only a hint guessed from the extension** (`opentimestamps`
    for `.ots`, `rfc3161` for `.tsr`, `other` otherwise), and its size. **The proofs are not
    checked**: a reader that shows them checks a proof itself, or says it did not.
  - `source_list`: the path of the source list beside this copy, or `null`.
  - `label`: the `label` of this object's line in the library list or the volumes it includes
    (the first line of the object wins), else of the object's own line in the source list beside
    this copy, else `null`. Free text of others (5.1): shown, never used to find anything.
  - `latest`: whether a line of this object in the library list or its volumes is marked
    `"latest": true` (5.2). A mark is read only there.
- `removals`: every removal record of this name in every library, with its path, when the index
  first saw it, whether it keeps 4.2 and is true (`valid`), whether it is confirmed (`confirmed`),
  and its fields as written. A record counts as a link of `verified` only when it is confirmed: its
  `history`, `base` and `license` are those of the object
  itself, as a copy that verifies gives them in this run or gave them in an earlier one, or those
  of a record confirmed in an earlier run (`state.json`). A first index of a library that holds
  only the record has nothing to confirm it with: the history through it is `declared`, and the
  state `gap` or `partial`.
- `depended_by`, `referenced_by`, `base_by`: the reverse lookups of 8.2, from valid objects only,
  with the place of the relation. `base_by` uses only the verified part (8.3).
- `newer`: the newer versions of 7.5: valid objects N that some library marks `latest`, whose
  verified `history` holds this object. Each with the libraries that mark it (`marked_by`), the
  libraries in which both are (`together`), and whether its dependencies differ from this
  object's (`dependencies_changed`). A confirmed removal can verify the link even after the
  old directory is gone. An unconfirmed removal alone cannot.
  - The key `dependencies_changed` is always present. It is `true` for different requirements
    and `false` for equal requirements. Compare object names and external files (file name,
    match strings and SHA-256), ignoring order and notes.
  - It is `null` when the two manifests cannot be compared, for example when the old object
    survives only as a confirmed removal. Readers of format 4 should preserve this third state
    and test explicitly for `false` before reporting unchanged dependencies.
- `same_files`: the same files without a declared lineage (8.3), over all the libraries of the
  index; only for a present object. A hint for people, never a judgement and never a problem;
  `toa check` gives the same hints (`I_SAME_FILES`) from the same code.
  - `earlier`: the objects P earlier than this one O that hold a file byte for byte the same (the
    same git blob) as a file of O, where the two `author`s differ, and neither is in the lineage
    of the other nor names the other. **Earlier is told by each object's earliest `first_seen`**
    across all libraries, even after a move. A shared library is named when there is one
    (`basis`: `library`), otherwise `basis` is `dates`. **Seen at the same time, they are not told
    apart, and there is no hint** — as for everything an index's first run finds. Each with its
    `author` as written (`null` when none) and the `files` as pairs `[path in O, path in P]`.
  - `later`: the same seen from P.
  - `common`: the paths of this object's files that are common files, not compared (held by
    objects of more than 5 groups or authors, or by 200 objects or more; `index.json`
    `same_files`).
  - Not compared at all: licence texts, `history.json`, files under 256 bytes, and a file that an
    object of O's lineage holds too. `earlier` and `later` hold at most 50 objects each;
    `earlier_more` and `later_more`, present only then, count the rest.

## 6 Manifests as JSON

The values of `toa.yaml` and of type files are written by the table of 3.2.3:

| In the file | In the index |
|---|---|
| null | `null` |
| boolean | `true`, `false` |
| integer | a JSON integer |
| finite floating-point number | a JSON number with a fraction or an exponent (`1.0`, `2.5e-9`) |
| string (plain, quoted or block) | a JSON string |
| sequence | an array |
| mapping | an object, keys in the order written |

The style a value was written in is not kept. A reader needs no YAML library.

## 7 What is read, and how

- **A library on this machine** (a `local` source of the workspace list that is a directory, or
  a directory given with `-w`) is read as a directory, like `toa check` reads a checkout; `.git`
  is skipped, and no commit is read. Its objects are verified from their files: each new object's
  files are read once, for its hash.
- **A library given by its address** is fetched as `toa fetch` fetches (docs/toa-commands.md 3.6):
  the head of its publication branch (`branch` of the include line, `main` when not written; 6.3)
  into a temporary repository in the system's temporary directory, removed when the run ends.
  Nothing is kept. Its objects are verified from git's listing (7.4).
- **Hosts:** those written in the workspace lists are connected to; others are asked in a
  terminal, else not allowed (docs/toa-commands.md 2.5): `--allow-host`, `-y`. `--offline`
  connects nowhere.
- **The library list is not trusted for objects** (8.2): objects are found in the listing. The list
  is read for its include lines, labels and `latest` marks.
- **Includes:** the include lines of the workspace lists that have sources are libraries. Include
  lines of the lists of libraries are followed only with `--follow-includes`. To index libraries
  listed only in another local workspace list, pass that list explicitly with `-w FILE`.
- **A library that cannot be read is recorded alone** (8.3); the rest goes on.

## 8 `problems.jsonl`

One line per finding, in the form every `toa` command prints with `--json`, with the place added:

```json
{"kind": "diag", "level": "error", "code": "E_LIB_TREE_HASH", "spec": "6.4", "library": "official", "object": "ckt_…", "path": "ckt/…/ckt_…", "message": "…"}
```

`library` and `object` are present when known. Paths are relative to the root of the library.

## 9 Running again

`toa index` reads `<out>/state.json` when it is there, and compares with what it wrote last time:

- **Read again every time:** the library lists and the sidecar files (notes, source lists, removal
  records, timestamp proofs): notes, `latest` marks and where an object is may change, its name
  does not.
- **Object verification and reuse:** recheck local files and remote tree listings. Reuse analysis
  only when both runs verified the object, the source kind is the same, and the saved analysis has
  the current version. A change of analysis version discards the saved analysis and keeps the dates
  and confirmed removal records.
- **`first_seen`** of every object, place and removal record is kept; what is seen for the first
  time gets the start of this run.
- **Gone:** objects that were in a library and are not now are listed in its `gone`, with the
  removal record left for them (7.5).
- **`--full`** reads every object again; the times of first seeing are kept. To start from
  nothing, remove `<out>`.
- `state.json` holds what was read; its content is the tool's own. A state of another format
  version is not used: the next run reads everything again, and the times start again.

## 10 The command

```text
toa index [-o DIR] [--full] [--follow-includes]
```

With the global options of `toa` (docs/toa-commands.md 2.1): `-w` adds a workspace list, a
library's directory or a library's address; `--no-workspace`; `--offline`, `--allow-host`, `-y`;
`--json`.

- `-o DIR`: where the index is written; the current directory by default. The new entries are
  written into a temporary directory inside it and moved into place.
- Output: with `--json`, a `library` record for each library (`key`, `address`, `ok`, `objects`,
  `new`, `gone`), the findings of libraries that could not be read, and the `result` line.
- **Exit codes:** `0` the index was written (objects and libraries with problems are recorded, not
  failures); `1` the index was written but some library could not be read (`status:
  incomplete`), or it could not be written; `2` a usage error.

`toa fetch NAME -p FILE` writes one file of an object to standard output, for example the symbol
of a module definition; `toa fetch NAME -o DIR` gives the whole object (docs/toa-commands.md 3.6).

## 11 Correspondence with the requests of Gazettoa

| Request | Where |
|---|---|
| 1 a versioned format, in shards | sections 2 and 3: `toa-index: 4`, one file per name |
| 2 per object | section 5 |
| 3 per library | section 4 |
| 4 reverse lookups and newer versions | section 5: `depended_by`, `referenced_by`, `base_by`, `newer` |
| 5 runs again, reading only what is new | section 9 |
| 6 in CI | section 10: `--allow-host`, `--offline`, `-y`, exit 1 |
| 7 a few files | section 10: `toa fetch -p`, `toa fetch -o` |
| 8 findings as JSON | section 8 |
| 9 the same files of 8.3 | section 5: `same_files`, ordered by `first_seen` |

Dates of commits and signatures are not in the index (docs/toa-commands.md 3.8): a site that
wants them reads them with git itself. They are written by committers themselves (8.3).
