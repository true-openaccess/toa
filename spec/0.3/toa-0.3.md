# TOA library format standard, version 0.3

TOA (true open access) is a format standard for design libraries. Objects and the relations between them are written in plain files: naming an object gives the same value as git's tree hash, but needs no git. Version `0.3` publishes and shares objects through git repositories, so the same library works online and offline, in public and in private. Every object is named by the hash of its content, so a name always stands for the same content. This document is the standard of version `0.3`.

- The English text is normative. The Chinese version, `toa-0.3.zh.md`, is a translation; where the two differ, the English text prevails. The English terms are the only normative terminology; each translation keeps its own glossary. Annex B lists the differences from earlier versions.
- Chapters 12 to 20, the type specifications of the nine types, and Annex D, the simulator bindings, are part of this standard.
- The test vectors in `vectors/` are informative. Where they and this text differ, this text prevails (1.6).
- The core of the manifest is frozen from version `0.2` on: later versions only add to it and change nothing in it (chapter 10). All valid objects of version `0.2` remain valid in version `0.3`. The other parts make no promise of compatibility between versions `0.x`. Version `0.3` is not compatible with version `0.1`.
- Any tool, website or EDA integration may implement this standard. A reference tool, `toa`, is published with it.

## 1 Overview

### 1.1 Scope

TOA is a format for design libraries: an interface, its circuits and layouts, the testbenches and test plans that measure it, evidence records, documents about them, adapters between interfaces, and frozen libraries that freeze a set of them are all kept in it. Each of these is an object, a directory named by the hash of its content. Objects do not depend on git: the hash in an object name is the value git computes as a tree hash, but computing it needs no git (2.2). Version `0.3` publishes and shares objects through libraries, which are git repositories; on one machine, objects may also be kept in plain directories, which source lists point to by `local` sources (5.1). Objects point to each other by name only, so a design is the same design wherever its objects are kept.

This standard defines:

- how an object is named, and how the name is computed from its files (chapter 2);
- what an object directory may hold: its manifest, its dependencies and references, its lineage and its type file (chapter 3);
- the files kept beside an object: notes, its source list, a removal record and timestamp proofs (chapter 4);
- source lists, which say where objects can be found (chapter 5);
- libraries: what a library is, how objects are arranged in it, and the checks it must pass (chapter 6);
- the operations on objects: sealing, freezing, publishing, fetching, verifying, following updates and assembling (chapter 7);
- the workspace list and the index (chapter 8);
- how types of object are registered and specified (chapter 9), and how the standard evolves (chapter 10);
- what must be said about security (chapter 11);
- the type specifications of the nine types (chapters 12 to 20), and the simulator bindings (Annex D).

TOA does not define which licences a library accepts, who may write to a library, how contributions are reviewed, where accounts come from, or what a website looks like. Each deployment settles these for itself.

### 1.2 Structure of this standard

Chapters 2 to 4 define objects, chapters 5 and 6 where objects are kept, and chapters 7 and 8 what tools do with them. Chapter 9 registers the types of object, and chapters 12 to 20 are the type specifications of the types. Annex A lists the limits set throughout the text, Annex B lists the differences from versions `0.2` and `0.1`, and Annex C lists what is left for later versions; these three annexes are informative. Annex D gives the ways of writing that concern only one simulator; it is normative, and is revised separately as simulators change. Notes, examples and paragraphs marked "informative" or "recommendation" are informative as well. Everything else is normative.

### 1.3 Requirement words

- **must**, **must not**: a requirement. An object or library that fails one is not a valid TOA object or TOA library; a tool that fails one does not conform to this standard (1.6).
- **should**, **should not**: a recommendation. There may be reasons to do otherwise, but they should be understood first.
- **may**: something allowed.

### 1.4 Terms

| Term | Meaning |
|---|---|
| adapter | An object that says that two different objects can stand in for each other, and how they correspond (type `adp`, chapter 17). Version `0.3` defines adapters between interfaces only |
| ancestor | An object named in the history of another object (3.4) |
| arrangement | How the objects of a library or of a directory are placed. Only the name of an object directory has meaning (6.2) |
| assemble | Write, from one test of a test plan or from the inputs of an evidence record, a set of files that can be simulated directly, to produce an evidence record or only for debugging (7.6) |
| check | Test whether something keeps the rules of this standard, as the library check (6.4) and the type check (3.5) do. Not to be confused with verify |
| config | A named fragment of settings in a test plan, such as a corner or a temperature. A test is made of several configs (chapter 15) |
| cross-check hash | The value computed as the hash of an object, with SHA-256 in place of SHA-1. It is not part of the name and serves only for independent checks (2.2) |
| dependency | An object or file listed in the `dependencies` of a manifest: something that must be at hand to use the object (3.3) |
| dependency tree | An object, with all the objects fetched along `dependencies.toa`, level by level (3.3) |
| deployment | A party that uses TOA, such as a library, a platform or a CI service, and settles what this standard leaves open |
| device definition file | A file that gives the names and terminals of cells of libraries left out of export (a PDK is one), such as a file of empty subcircuits written by an export tool, a CDL file for LVS, or the main model file. A circuit depends on it; it serves only for checking and drawing, and never enters a simulation (chapter 13) |
| draft | An object directory that has not been sealed yet. Its name is a draft name (2.4) |
| fetch | Get the files of an object by its name (7.3) |
| field definition | The definition of the type file of a type in JSON Schema, `types/<prefix>.schema.json`, which gives the places that name objects by marks (chapter 9) |
| file dependency | An item of `dependencies.file`: a file that an object needs but that is not published with it, such as a device definition file or a model file (3.3) |
| file line | A line of a source list that matches a file dependency to a file on the user's machine; only in the user's local lists, and never in a public library (5.1, 7.6) |
| freeze | Make an object from a copy of a draft, leaving the draft itself as it is. Before an evidence record is produced, tools do this to the drafts it uses (7.1, 7.6). Not to be confused with frozen library |
| frozen library | An object that freezes a set of objects, such as one release of a library: its members are listed in its `dependencies.toa` (type `lib`, chapter 19). Not to be confused with library |
| generation | For people, how far an object is down its series: the length of its history plus one (3.4) |
| group | A path that a source list gives an object, such as a library and a design. Groups are only for people (5.1) |
| hard rule | A rule of the type check that is not a content check: one that fails stops sealing with an error, and forced sealing cannot let it pass either (3.5) |
| history | The list of an object's ancestors along `base`, in its file `history.json` (3.4) |
| index | Data derived by reading libraries: who depends on or refers to an object, where and when it appeared, what libraries say about it (8.2) |
| library | A git repository, the whole repository, that holds objects: how version `0.3` publishes and shares them. It only answers where objects are (6.1). Objects kept in a plain directory on one machine are in no library |
| library check | The checks the maintainer of a library makes on every new commit before moving the publication branch, in a part on the directory and a part on the repository (6.4) |
| library list | The source list at the top of a library, `library.source.jsonl`, listing all objects of the library (5.2) |
| latest mark | `"latest": true` on an object line of a library list: this library recommends the object in place of the generations in its history (5.1, 7.5) |
| layout | An object that holds a parametric physical layout in Laylark `0.2` source or a static GDSII layout (type `lay`, chapter 20) |
| lineage | Which object an object is a newer version of: `base` and `history.json` (3.4). Not to be confused with source |
| manifest | The file `toa.yaml` at the top of every object: its format, its type, its basic information and its relations to other objects. The manifest has the same fields for every type (3.2) |
| mark | A custom keyword of a field definition: `toaName`, `toaDependency` and `toaPrefix` give a place that names objects, `toaSealedManifest` says that what the manifest names must already be objects when sealing, and `toaDisclose` gives a value to be listed to the user before publishing (chapter 9). Not to be confused with latest mark |
| note | One file in the notes directory of an object: what one library adds to say about it, never changed once published (4.1) |
| object | A directory whose name is computed from its content, with a manifest at its top. It never changes (chapter 3) |
| object name | `<prefix>_<hash>`, the name of an object (2.1) |
| prefix | The part of an object name before the underscore; it is also the name of the object's type (2.1) |
| publication branch | The branch of a library that others are meant to see; the users of the library say which, `main` by default (6.3) |
| published | In the latest commit of a library's publication branch (6.3) |
| readable name | A name of an object for people, such as `strongarm-comp/wrap-lee.g2`. It is written in the `label` of a source list, and given by whoever puts the object into a library (5.1, 6.2) |
| reference | An object or file listed in the `references` of a manifest: something related, but not needed (3.3) |
| removal record | A file that may be left where an object was removed: what it was, where it came from, where it can still be found (4.2) |
| series | The objects linked along `base`: the generations of one design (3.4) |
| seal | Turn a draft into an object: compute its name, rename its directory and put the name in place of the draft name. A sealed object can no longer be changed; to change it, copy it to a draft (7.1) |
| sidecar file | A file or directory beside an object directory whose name starts with the object name: the notes directory, the source list, the removal record and the stamps directory. Sidecar files are not part of the object (chapter 4) |
| simulator binding | The ways of writing that concern only one simulator: the statements of the entry file, the wrapper subcircuit, how Monte Carlo is run (Annex D) |
| source | Where an object can be fetched: a git repository or a local directory (5.1). Not to be confused with lineage |
| source list | A list of objects in the format of chapter 5, each with cached information and its known sources; it may include other source lists. The library list and the workspace list are source lists |
| test | All the inputs that one run of a test plan needs, with the requirements on metrics: it is made of several configs, and named by their names joined by `/` (chapter 15) |
| test plan | An object that says which testbenches measure which circuits under which conditions, and what the metrics must reach (type `tpl`, chapter 15) |
| type, type specification | The kind of an object, named by its prefix; the document that gives the type file, the files in an object and the type check of one type (chapter 9, chapters 12 to 20) |
| type check | The check that a tool makes by the type specification of a type, including whether the type file and the dependencies agree; it has hard rules and content checks (3.5) |
| type file | The file `<prefix>.yaml` at the top of an object, such as `ckt.yaml`: the information particular to its type (3.5) |
| valid | Meeting every requirement of this standard that applies; the opposite is invalid |
| verify | Recompute the hash of an object and compare it with its name (7.4). Not to be confused with check |
| well-formed object tree | A directory that keeps the rules of 3.1, which look only at names and kinds of entry |
| workspace list | A source list in the user's working directory that lists all objects the current design uses, usually by including the library lists of some libraries (8.1) |

### 1.5 Principles

- **An object is known by its name alone.** Two objects with the same name are the same object, in whichever library, mirror or copy they are found.
- **Between objects, only names are written, never addresses.** Where an object is found is answered by source lists, including the workspace list, and by the index, all of which are outside the object.
- **An object never changes.** Any change to its content gives another name, and so another object (3.6).
- **TOA is only a thin layer.** The manifest is the same for every type, and holds only the basic information of the object and its relations to other objects (3.2, 3.3); the information particular to a type of object is written in its type file (3.5); what the files in an object already say is not written again.

Two properties of TOA follow from these principles. They are said here for readers, and add no requirement:

- **A design assembles itself.** When every object carries its source list beside it (chapter 4), that list says where the object and the objects it depends on can be found (5.2). Starting from one object and following `dependencies` level by level, a tool gathers everything needed to use that object, whatever its type: from an evidence record, for example, the circuit tested, the whole tree of circuits it uses, the testbenches and the interfaces. No catalogue or registry kept by anyone is needed (7.3, 7.6).
- **A change cannot pass unnoticed.** An object is fixed by its name, the name is the hash of its content, and the names of the objects it depends on are written in its manifest, and so are part of that content too. Changing any object gives it another name: the objects that depended on the old one still depend on it, unchanged, and do not silently come to mean something else. Anyone who has an object can compute its name again and see whether it is the one named (7.4). `base` and `history.json` (3.4) record which object each object is a newer version of, so the generations of a design can be followed back name by name.

### 1.6 Conformance

This section gathers the requirements of the other chapters by what they apply to. It adds none of its own.

- **A valid object** has an object name (2.1) and is a well-formed object tree (3.1) whose hash is the hash in its name (2.2). Its manifest keeps 3.2 and 3.3, and its `type` is its prefix; its type file, where present, is written as 3.5 says; its `history.json`, where present, keeps 3.4. A tool that knows the object's type also makes the type check by its type specification (3.5); a tool that does not cannot, and the object is still valid as far as that tool can tell.
- **A valid library** keeps 6.1, and every commit along the first parents of its publication branch passes the library check (6.4) against the commit before it.
- **A conforming tool** keeps the requirements on what it does:
  - any tool that reads objects treats an unknown prefix as an object (2.1); reading a manifest, it treats the format number as 3.2.4 says, ignores fields it does not know and keeps columns it does not know (3.3); and it reads the source lists of others leniently (5.1);
  - a tool that reads files can read at least the sizes this standard states (Annex A);
  - a tool that seals or freezes keeps 7.1, and one that publishes keeps 7.2;
  - a tool that fetches keeps the steps of 7.3;
  - a tool that verifies keeps 7.4, and verifies on the occasions 7.4 lists;
  - a tool that removes objects keeps 6.5, and one that writes removal records keeps 4.2;
  - a tool that builds an index keeps 8.3, one that assembles keeps what 7.6 and Annex D say on assembling, and one that runs simulations keeps what they say on running;
  - every tool keeps chapter 11.
- **Test vectors.** The test vectors give, for each input, whether it is valid and the section it keeps or breaks. A tool passes a vector when it tells valid from invalid as the vector does; it need not report the section. The test vectors are informative: where they and this text differ, this text prevails.

## 2 Object names

### 2.1 Form

```text
object name = prefix "_" hash
prefix      = a lowercase letter, then 1 to 7 lowercase letters or digits   2 to 8 characters
hash        = 40 characters, each 0-9 or a-f                               lowercase hexadecimal
```

- **Splitting.** An object name holds exactly one underscore. What comes before it is the prefix, what comes after it the hash. Neither the prefix nor the hash contains an underscore.
- **The hash always has 40 digits.** It is the value computed by 2.2, written in full, not shortened and not in upper case.
- **Object names are compared as whole strings,** case-sensitively. To decide whether a string is an object name, the whole string must match, with nothing before or after it, a line end included.
- **The reserved form.** `prefix_` followed by 64 lowercase hexadecimal digits is reserved for a later hash algorithm.
  - A library of version `0.3` must not hold such a name. It is also longer than the 64 characters a name may have (3.1).
  - A tool that meets a directory of this form in a working directory must not enter, rename or remove it, and should report it.
  - Other lengths have no special meaning: `ab_cd` is an ordinary string.
- **The prefix is the name of the type.** The `type` of the manifest must be the prefix, character for character (3.2). A type has no other name. The identity of an object is its hash.
- **Every type this standard defines has a prefix of three letters** (chapter 9). A type that users define for themselves follows the form above, with 2 to 8 characters.
- **Only one prefix is valid for a given content.** The manifest is part of the hash, and its `type` must be the prefix, so the same content under another prefix is not a valid object. Every tool can check this without knowing the type. There is no further check that one content has one name.
  - The same object may be kept several times in one library (6.2).
- **A tool that meets a prefix it does not know** must still treat the directory as an object: list it, verify its name and its `type`, copy it, fetch it by name and carry its sidecar files with it. It need not check a type specification or show details.

### 2.2 Computing the hash

The hash of a set of files is defined first. The input is a number of paths, each with the bytes of a file; a path is divided into levels of directory by `/`.

1. **The hash of a file:** `SHA-1("blob " + the number of bytes of the file in decimal + a 0 byte + all bytes of the file)`.
2. **The hash of a directory:** list the direct entries of the directory, one per entry:
   - a file: `"100644 " + the file name + a 0 byte + the hash of the file (20 raw bytes)`;
   - a subdirectory: `"40000 " + the directory name + a 0 byte + the hash of the subdirectory (20 raw bytes)`.
   - The entries are sorted by the bytes of their names, a subdirectory's name sorting as if it ended in `/`.
   - Joined end to end, the entries form the body. The hash of the directory is `SHA-1("tree " + the number of bytes of the body in decimal + a 0 byte + the body)`.
3. **The hash of the set of files** is the hash of the top directory, written as 40 lowercase hexadecimal digits.

- **The hash of an object** is the value computed in this way from all files in the object directory. **Only a well-formed object tree (3.1) has a hash of an object:** a directory that breaks the rules must be reported as invalid, and its hash must not be computed by skipping the entries that break them.
- **Files are taken byte for byte:** no conversion of line ends, no filter of any kind.
- **The hash depends only on the names and contents of the files** in the directory, not on what the directory is called, where it is, or in which commit.
- **Computing the hash without git,** an implementation should use SHA-1 with collision detection. An object in which a collision is detected must be judged invalid.
- **Git.** In a library that keeps the rules of 3.1 and 6.1, this value is the id git stores for the directory, its tree hash. This follows from the rules and is not the definition. The two differ in two cases, and in both the algorithm of this section prevails:
  - The settings of the repository break the rules (conversion of line ends, filters, ignore rules), and git stores bytes other than those in the working directory.
  - The tree stored in the repository is not written canonically: a mode with a leading 0, entries out of order, an entry name holding `/`. Git gives such a tree another id. Verifying from the listing must find it (7.4).
- **The cross-check hash:** the same three steps with SHA-256 in place of SHA-1 (the hashes of files and subdirectories are then 32 raw bytes) give a value of 64 hexadecimal digits. It is not part of the name and serves only for the independent checks of chapter 11. It equals the tree hash that git's SHA-256 object format computes for the same directory.

### 2.3 Test vectors

| Content of the directory (file name: content) | Hash | Cross-check hash (SHA-256) |
|---|---|---|
| `toa.yaml`: `toa: 1\ntype: doc\ntitle: Hello\n`; `README.md`: `hello\n` | `423d2049b4789ceddf09078513c8b3edbedfc267` | `74914dd02bc28b34dab5c3357a4a705d01cd04ba83eedbcc1121db8c52487d76` |
| `a.txt`: `1\n`; `a/z`: `2\n`; `a-b`: `3\n`; `a0`: `4\n` (tests the order: `a-b`, `a.txt`, the directory `a`, `a0`) | `497bcf8f72cdfb77f6ab7d4e0ac6cfeaafa81c8c` | `6405c1e3597fbe6fd1f4f30a3f99bed0edb1858cb9d72e829ee1116ce4012b7d` |
| `empty`: an empty file; `crlf.txt`: `x\r\n` (tests bytes taken as they are) | `372f060b024c23ddf17d022472fff124c6d37efb` | `cd440b4b25949dc63433404279def2ffcb0ff07a3a3ad3c3b0177b1078df2d4c` |

- `\n` is a line feed byte (0x0A), `\r` the byte 0x0D. Both values of all three rows were checked with git, in a repository of the SHA-1 and one of the SHA-256 object format.
- The last two rows only test the algorithm: they have no `toa.yaml` and are not valid objects; they only have a hash of a set of files.
- **Trees not written canonically.** For the two files of the first row, a git tree that writes the mode of `toa.yaml` as `0100644` has the id `32973ac4f1a02ebeca0022a3ccbb0ef3c2c35c29`, and one that lists the two entries in the opposite order has `d9adbf60c9e48210c431d2009d215ee363944fcc`. Neither is the hash of these files, and a directory named after either is not a valid object.
- These vectors, these trees and more vectors on object names and draft names are in the test vectors (1.6).

### 2.4 Draft names

- **An object directory that has not been sealed has a draft name:** `<prefix>_draft-<tag>`. The tag is one or more lowercase letters, digits or hyphens, starting with a letter or a digit; the whole draft name, like any other name, is at most 64 characters long (3.1).
- **A draft name can never be an object name,** since what follows its underscore is not 40 hexadecimal digits.
- **A tag holds no dot.** The sidecar files of a draft are named `<draft name>.notes/` and `<draft name>.source.jsonl`; they hold a dot, so they are never taken for another draft.
- **The form is reserved.** A draft name may be written only in the places that name objects: the `base`, `dependencies.toa` and `references.toa` of a manifest (3.3), and the places of a type file that the field definition of its type gives by marks (chapter 9), values and keys of mappings alike. Sealing replaces only these places (7.1). Anywhere else in a manifest or a type file, a value or a key of a mapping that as a whole has the form of a draft name is invalid: it is not replaced, and sealing stops with an error.
- **No draft name may appear on a publication branch.** This covers:
  - the names of directories and files, and names that start with a draft name and a dot;
  - every value and every key of a mapping anywhere in the `toa.yaml` and the type file of every object.
- Other branches may hold drafts.

## 3 Object directories

### 3.1 Well-formed object trees

A directory is a valid object only if all of the following hold:

1. **It holds only regular files and directories:** no symbolic links, junctions, submodules or device files, and no empty directories. In git the mode of every entry is `100644` or `40000`, so no file is executable.
2. **It has a `toa.yaml` at its top, a regular file** (3.2). The file `history.json` (3.4) and the type file `<prefix>.yaml` (3.5, where `<prefix>` is the object's own prefix) at the top have fixed meanings, whatever the type, and where present they must be regular files.
3. **Every name** (of a file, and of every directory on its path):
   - uses only `A-Z a-z 0-9 . _ -` and is 1 to 64 characters long;
   - starts with a letter, a digit or an underscore. So no name starts with a dot: `.git`, `.gitattributes`, `.gitignore` and `.gitmodules` cannot occur in an object;
   - does not end with a dot;
   - is not, in the part before its first dot and in any case, `con`, `prn`, `aux`, `nul`, `com0` to `com9` or `lpt0` to `lpt9`.
4. **No two names in one directory differ only in case.**
5. **No name at any level within the object is an object name or a draft name.** Objects do not nest.
6. **No limit of size:** this standard limits neither the size of a file or of a whole object nor the number of files; the platforms that host libraries each have limits of their own, see the recommendations of 6.2. Paths within an object should be short, so that they can be checked out on Windows (the path budget of 6.2).

- **These rules look only at names and kinds of entry,** never at the content of files.
- **Checked on a listing of git,** two more things must hold: no path occurs twice, and every directory on the path of an entry is itself listed as a directory. A git tree can hold an entry whose name contains `/`, which in the listing looks like an ordinary path; this check is what finds it.
- **On a file system without permission bits (Windows),** verifying from the files does not check whether a file is executable. The second computation of sealing (7.1) and the library check find it.
- An object fetched from elsewhere must be checked on its listing before it is written to disk (7.3).

### 3.2 The manifest `toa.yaml`

#### 3.2.1 Fields

- **Every object has exactly one manifest, `toa.yaml`, at its top.** It has this name, and the same fields, for every type.
- **The manifest has the ten fields below,** and `toa` should be written first:

  | Field | Requirement | Value | Meaning |
  |---|---|---|---|
  | `toa` | must, and should be written first | an integer, `1` in `0.3` | The version of the format of the manifest (3.2.4). It is not the version of the design, so it is not called `version` |
  | `type` | must | the prefix | The type of the object: its prefix, character for character, such as `ckt`. A prefix that happens to be a word such as `on` or `no` is quoted (3.2.3, rule 10) |
  | `title` | must | a string with a character other than U+0020 or a control character (U+0000 to U+001F and U+007F to U+009F), which should be one short line | A title of one line. A platform reads no other file to build its index (8.3), so this is what lists show |
  | `description` | may | a string | What the object is, in a paragraph or a few. A longer text belongs in `README.md` |
  | `tags` | may | a list of strings, none of them empty | Words to find the object by |
  | `author` | may | a string | A credit, in free text. It is fixed with the content, and is no proof of identity (below) |
  | `license` | may | an SPDX licence expression | The licence of the whole object (3.2.2) |
  | `base` | may | one object name (2.1), not a name of the reserved form, which should have the prefix of this object | The previous version of this object (3.4) |
  | `dependencies` | may | a mapping | The objects and files that must be at hand to use this object (3.3) |
  | `references` | may | a mapping | The objects and files related to this object but not needed (3.3) |

- **The manifest field definition** describes sealed manifests at format 1. JSON Schema treats `1` and `1.0` as the same numeric value, so check the YAML type of `toa` separately (3.2.3). In a draft, `base` may name another draft, whose name is resolved at sealing (2.4, 7.1).
- In a draft, both `dependencies.toa` and `references.toa` may also name drafts (2.4).
- **Type specifications add no fields to the manifest.** The information particular to a type of object is written in its type file (3.5). So a tool that does not know a type can still read every manifest: fetching all dependencies, verifying, publishing and building an index read only the manifest.
- **`author` goes with the content.** It is in the manifest, and so in the hash: every copy passed on as it is keeps it, and a copy with another `author` is another object, with another name. It is no proof of identity: anyone can write any name. Who put an object into a library is shown by a signed commit (6.3), and that it existed by some day by the evidence of chapter 11.
- **There is no field called `name`,** neither in the manifest nor at the top level of a type file. "Object name" means a name computed from the content, such as `ckt_…`, and a field called `name` would easily be confused with it. A series is marked out by `base` (3.4); the names for people are the title and the readable name (6.2); a name that a type needs for itself is held in a field named for its use, such as the `module` of an interface.
- **The manifest does not hold the object's own name.** No file can hold its own hash.
- **Names of fields.** The name of every field this standard and its type specifications define is one lowercase English word. Where two words are needed, the field is nested, as in `simulator: {name, version}`. Underscores are not forbidden, but no standard field uses one. This is about the names of fields only: values, such as the names of ports, subcircuits and metrics, keep their own rules.

#### 3.2.2 Licence

- **`license` may be left out.** For an object without it, tools show "no licence declared"; others cannot assume that the object may be used. Whether such objects are accepted is for each library to decide (1.1): a library may, for example, require the field.
- **Where it is written,** it is nonempty and must follow the syntax of an SPDX licence expression: licence identifiers, `LicenseRef-<name>`, `AND`, `OR`, `WITH`, brackets and `+`. The operators are written in capitals: `and`, `or` and `with` are not operators.
- `DocumentRef-…` must not be used: it points to an SPDX document outside the object. `NONE` and `NOASSERTION` are not licence expressions and must not be used either.
- For every `LicenseRef-<name>` in the expression, the object must hold a file at its top whose name starts with `LICENSE` and whose content is the full text of that licence.
- A licence identifier should be one on the SPDX licence list. A tool that does not know an identifier should warn, and must not judge the object invalid for it: the list grows, and tools need not follow it.
- **When an object carries a licence file, `license` is still worth writing:** a machine can read this line, while which licence a full text is can only be guessed.
- Whether files in an object carry licence headers, and how they agree with `license`, is for the type specifications to say.
- **When sealing, the checks in this section, including the check for an empty licence string, are content checks** (3.5): by default a failure stops sealing with an error, and forced sealing lets it pass. A tool that reads a `license` that breaks the syntax shows it as written, and says that it breaks the syntax.

#### 3.2.3 Syntax

A manifest is written in a subset of YAML; type files are written in the same way (3.5). The rules below look only at how the file is written; they do not depend on how any YAML library reads version `1.1` or `1.2` of YAML. With them, a tool can read a manifest without a YAML library.

- **What the rules do not allow is not allowed,** even where YAML allows it: once frozen, the syntax can only be relaxed, never tightened (chapter 10), so where a case was in doubt the stricter reading was taken.
- **Each rule has test vectors** (1.6): a manifest that keeps it and one that breaks it, and for a manifest that keeps the rules, the values read.

1. **The whole file:** UTF-8 without a byte order mark. Lines end with LF only, and the file ends with LF. Every character is one that YAML counts as printable, less a few: a tab (only where rule 4 allows it), LF, U+0020 to U+007E, U+00A0 to U+D7FF, U+E000 to U+FFFD and U+10000 to U+10FFFF, but not U+2028, U+2029 or U+FEFF. So the file holds no CR, NUL, ESC, DEL or other control character (U+0000 to U+001F but tab and LF, U+007F to U+009F, U+0085 among them), and no U+FFFE or U+FFFF. A string that needs one of these writes it with an escape in double quotes (rule 12). A tool must be able to read a manifest of up to 1 MiB, and may refuse a larger one.
2. **One document:** no directives (`%YAML`, `%TAG`), and no line `---` or `...`. The top is a block mapping whose keys start in the first column. Nesting is at most 16 levels deep, the top mapping being level 1.
3. **No anchors, aliases or tags.** No mapping holds the same key twice. Every key is a string: a plain scalar read as a string, or a quoted scalar (rules 10 to 12). As written, its quotes included, a key is at most 1024 characters long, as YAML allows for an implicit key. No complex keys (`?`), and no flow collection as a key.
4. **Indentation is made of spaces.** No tab occurs anywhere, a comment included, except inside a quoted scalar and in the content of a block scalar.
5. **One line each:** a plain scalar, a quoted scalar and a flow collection each start and end on the same line. A text of several lines is written as a block scalar.
6. **Block collections:**
   - A mapping entry is a key, `:`, and then either one space and a value on the same line, or nothing at all. A value on the line of its key is a scalar, a flow collection or the header of a block scalar; a block collection never starts on the line of its key. When nothing follows the `:`, the value is the block collection on the next lines, which is indented more than the key or, for a sequence, may be indented as much as the key; with no such lines the value is null.
   - A sequence entry is `-` and then either one space and a value (a scalar, a flow collection or the header of a block scalar); or one space and the first entry of a mapping whose other entries are indented to the same column as that first key; or nothing at all, with a block collection on the next lines indented more than the `-`. A `-` with nothing after it and no such lines is an error. A block sequence never starts on the line of a `-`: `- - a` is not used.
   - The entries of one collection have the same indentation.
7. **Block scalars:** the header is `|` or `|-` and nothing else; the folded headers `>` and `>-` are not used. Nothing follows the header on its line, not a space and not a comment. Its content is on the next lines and has at least one line. It is indented more than the key whose value it is or, for an entry of a sequence, more than its `-`. The indentation of the content is that of its first line, which must not be empty; every other line of the content is empty or has at least that indentation, and the content ends before the first line that is not empty and is indented less. The value is the lines of the content, each without that indentation and ending with LF; empty lines at the end of the content are not part of it; with `|-` the last LF is left out too. So spaces beyond the indentation are part of the value.
8. **Flow collections:** `[…]` and `{…}`, which may nest, on one line. Their entries are separated by `,`; spaces may stand before and after a `,`, and nowhere else between the brackets except in scalars and after the `:` of an entry: none right after `[` or `{`, and none right before `]` or `}`. There is no trailing comma and no empty entry. An entry of a flow mapping is a key, `:`, one space and a value that is not empty: null is written `null` or `~`, so `{a:}`, `{a: }` and `{a: , b: 1}` are not used. An entry of a flow sequence is a scalar or a flow collection. A plain scalar in a flow collection contains none of `,` `[` `]` `{` `}`. `[]` and `{}` are an empty sequence and an empty mapping.
9. **Plain scalars** (without quotes) are read by this table:

   | Written | Read as |
   |---|---|
   | empty, `~`, `null` | null |
   | `true`, `false` | a boolean |
   | `[-+]?(0\|[1-9][0-9]{0,17})` | an integer (at most 18 digits) |
   | `[-+]?(0\|[1-9][0-9]*)\.[0-9]+([eE][-+][0-9]+)?`, whose value, rounded to the nearest IEEE 754 binary64 number with ties to even, is finite | a floating-point number |
   | `.inf`, `-.inf`, `.nan` | a floating-point number |
   | anything else | a string, under rules 10 and 11 |

   A floating-point number must have a decimal point, and its exponent must have a sign, as in `1.0e-9`. `1e-9` and `1.e-9` are not numbers: they fall in the last row and start with a digit, so they are either written again as `1.0e-9` or quoted as strings (rule 10). Written so, they are read alike by YAML 1.1 and 1.2: a library that reads by YAML 1.1, such as Python's PyYAML, reads `1e-9` as a string. A floating-point number may have any number of digits. Empty is null only as the value of a block mapping entry (rule 6). `.inf`, `-.inf` and `.nan` must not be written where a value goes into JSON, such as the conditions and metrics of an evidence record (chapter 16).

10. **Quotes are required** for a scalar that falls in the last row of the table and:
    - starts with a digit (`0` to `9`), `+`, `-` or `.`; for example `'2026-10-30'`, `'23.1.0'`, `'1e-9'`, `'0x1F'`, `'007'`, `'../lib'`;
    - equals, in any case, `y`, `n`, `yes`, `no`, `on`, `off`, `true`, `false` or `null`; for example `'on'`, `'True'`, `'NULL'`;
    - or equals `=` or `<<`.

    Keys keep this rule too.
11. **A plain scalar read as a string** does not start with a space or with any of `-` `?` `:` `,` `[` `]` `{` `}` `#` `&` `*` `!` `|` `>` `'` `"` `%` `@` `` ` ``; does not contain `: ` or ` #`; and does not end with `:` or a space. Keys keep this rule too, so `x:: 1` is not used; and `?a` and `:a` are not used, though YAML 1.2 reads them as strings.
12. **Quoted scalars:** in single quotes, `''` stands for one quote, and there is no other escape. In double quotes, the escapes are `\0` `\a` `\b` `\t` `\n` `\v` `\f` `\r` `\e` `\"` `\\` `\N` `\_` `\L` `\P`, `\x` with 2, `\u` with 4 and `\U` with 8 hexadecimal digits; no other escape is allowed: not `\/`, and not a backslash before a space or a tab. A `\u` or `\U` escape stands for a Unicode scalar value, not for half of a surrogate pair. After its closing quote, a quoted scalar is followed by what may follow a plain scalar in the same place. Quoted scalars and block scalars are always strings.
13. **Comments and empty lines:** outside the content of a block scalar, an empty line, and a line whose first character other than spaces is `#`, are ignored. After a value on its line, one or more spaces and `#` start a comment to the end of the line. A comment follows only a value: not a key or a `-` with nothing after it (rule 6), and not the header of a block scalar (rule 7). Within the content of a block scalar, `#` is content.
14. **Spaces:** no line ends with a space or a tab, so an empty line holds nothing, inside a block scalar or not. Where rules 6 and 8 say one space, it is exactly one: `key:  value` and `-  a` are not used.

#### 3.2.4 Reading and writing

- **The format number `toa`:**
  - A manifest must have the field `toa`. A directory without it is not a valid object, and no deployment can make an exception: this standard is not compatible with older objects that lack it.
  - `toa` should be written first. This is not required, since general YAML writers often sort keys.
  - A manifest whose `toa` is `1` is read as this section says.
  - `toa` goes up only when the manifest has to make an incompatible change; the core of the manifest is frozen (chapter 10), so this should not happen. A tool that meets a value larger than it knows still reads `type`, `base`, `dependencies` and `references`, still verifies and finds all the objects listed in `dependencies.toa`, and tells the user that the object may use something it does not know.
- **An object whose manifest breaks these rules is not a valid object.** Tools report it, do not assemble it and do not take it as part of a dependency tree. They may still list it by name, copy it and verify its hash.
- **Sealing must stop with an error on a manifest that breaks the syntax,** and must not rewrite it for the author: whether `on` was meant as a string or a boolean is not for a tool to guess.
- **Reading,** a tool must ignore fields of the manifest it does not know, and must not reject an object for them: later formats may add fields. The library check lets them pass too (6.4).
- **Sealing checks strictly:** a field other than the ten of 3.2.1 is an error. A tool seals only for a format it knows.
- **The version of a type specification is not written in the object.** A type specification changes only compatibly; an incompatible change takes a new prefix, which is a new type (chapter 10).
- **Objects do not change, so a format is never upgraded in place.** A valid object written in any version of the format must stay readable forever (chapter 10).

### 3.3 Dependencies and references

The relations between objects are written in two fields of the manifest: `dependencies`, what must be at hand to use the object, and `references`, what is related but not needed. Both fields are written in the same way, and each is divided into columns: the column `toa` lists objects, and the column `file` lists files outside the object.

```yaml
dependencies:
  toa:
  - ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5
  - ckt_f1ede73af6ba50ae0621e34b2b6f6b946dbf1ff1
  file:
  - {file: sky130_fd_pr.devices.spice, match: ['SKY130 device definitions 0.0.4']}
references:
  toa:
  - ckt_3a9c5e7f1b2d4c6e8a0b9d1f3e5c7a9b2d4f6e8a
  - {object: ckt_7be1d3f5a7c9e1b3d5f7a9c1e3b5d7f9a1c3e5b7, note: experimental lower-power version}
  file:
  - {file: razavi-2015.pdf, note: the topology this design follows}
```

#### 3.3.1 Syntax

- **Both fields are mappings whose keys are the names of columns.** The name of a column is one lowercase English word. `0.3` defines two columns: `toa` and `file`. A column that is not used is not written; either field may be left out as well.
- **Each item of a column is a string or a mapping.** In the column `toa`, a string is an object name, and a mapping must have `object`; in the column `file`, a string is a file name, and a mapping must have `file`. Further keys of a mapping are ignored, when reading and when sealing alike: a later version may add fields to an item, and older tools still understand the item.
- **The column `toa`:** no object appears twice. The keys of a mapping:

  | Key | Requirement | Value | Meaning |
  |---|---|---|---|
  | `object` | must | an object name | The object |
  | `note` | may | a string | One sentence, for people only; tools do not read it |

  - **Names of the reserved form:** when an item is a name of the 64-digit form reserved by 2.1, a tool knows it as an object but cannot fetch it: it reports it, and does not reject the object.
- **The column `file`:** no file name appears twice. A type file that mentions a file uses this name. The keys of a mapping:

  | Key | Requirement | Value | Meaning |
  |---|---|---|---|
  | `file` | must | a file name: not `.` or `..`, without `/`, `\` and `"`, and without control characters (U+0000 to U+001F and U+007F to U+009F), U+2028, U+2029 or U+FEFF | What the file is called |
  | `match` | may | a list of one or more strings that are not empty | Strings that must all occur in the file, such as a line with its version. They confirm that the file at hand is the right one, while allowing it to be renamed or slightly changed |
  | `sha256` | may | 64 lowercase hexadecimal digits | The SHA-256 of the whole file. Written only where this value may be made public and the file must be the same byte for byte |
  | `note` | may | a string | One sentence, for people only; tools do not read it |

  - **A tool verifies what each item writes:** for an item with `match` only, it checks only that these strings all occur in the file; for an item with `sha256`, it must check the hash of the whole file; for an item with both, it checks both.
  - Each item of `dependencies.file` should write `match` or `sha256`, at least one of them. For an item with neither, a tool can match the file only by its name, and gives a warning.
  - File dependencies themselves must not enter a public library. An object only says what it needs; the files are on the user's machine, and are matched by file lines in the user's local source lists (5.1, 7.6).
  - One file dependency is one file. Whether to list only the main file, or also the files it includes, is for the author to decide. **Recommendation:** an object that depends on files of a PDK lists all the PDK files concerned, each with its fingerprint, so that others can confirm they use the same version.
- **Columns are open.** Relations added later, such as addresses or environments (the version and packages of Python), are all added as new columns, never as new top-level fields (chapter 10). Every object to be fetched for a new column must also be listed in `dependencies.toa`: a new column holds only further information, so older tools can always fetch all the objects. A tool that reads a column it does not know:
  - in `dependencies`: keeps it as it is and tells the user "this object needs something more, and this tool cannot tell whether it is all there", but does not reject the object, and the library check lets it pass too (6.4). Assembling and running stop on it: what is missing is unknown, and the results of a run could not be trusted (7.6).
  - in `references`: shows it as it is.
  - When sealing, a column the tool does not know is an error (3.2.4).

#### 3.3.2 Dependencies

- **Dependencies only say "find all of these",** and do not require that they be used. Whether and how they are used is for the type file to say (3.5); listing more only means fetching and verifying more.
- **The objects listed in `dependencies.toa` must be found.** They are looked up among the objects that a workspace list lists when expanded (8.1): the objects on the publication branches of the libraries it includes, and the objects it lists itself. A dependency not found there is dangling, and a tool must report it.
- **The dependency tree:** an object, with all the objects fetched along `dependencies.toa` level by level, each object counted once. It is fetched in the same way for every type, without looking at the type: with the dependency tree, a tool has all the objects needed to use the object.
- **File dependencies:** the `dependencies.file` of all objects in the dependency tree, taken together, are all the files needed to use it. When several objects list the same file (the same `file`, `match` and `sha256`), it counts once. Tools match them one by one with the file lines of the workspace list (7.6).
- **Dependencies fix the whole tree.** The manifest is part of the hash, so the name of an object fixes every object it depends on, level by level to the bottom.
- **They point one way only, from the later object to the earlier one.** A circuit depends on the interface it implements, never the other way round; which circuits an interface has is found by the reverse lookup of the index (8.2). Dependencies cannot form a cycle: the name of an object depends on the names of the objects it depends on.
- **When an object depended on has been removed and a removal record left,** a tool reports in which library it was removed and gives what the removal record says (4.2).
- **The library check knows no workspace list.** It lists the dependencies not in the library itself (6.4, item 9); whether these are allowed is for the deployment to say.

#### 3.3.3 References

- **The objects in `references` need not be found.** Tools do not fetch them, and do not follow them further.
- **Uses:** saying how this object relates to other objects and other material, such as whose contents it merges, which design it was ported from, whose structure it borrows, which objects a document is about, or which test plan an evidence record follows. Each is written with a sentence in `note`.
- **An object never changes, so it can only point to objects that already exist.** An object that appears later than the original, such as a better implementation, points back to the original in its own `references`; through the reverse lookup of the index, it is then shown with the original (8.2).

#### 3.3.4 Only what is written here is a relation

- **Relations between objects are in three places only:** `base` (3.4), `dependencies` and `references`. Anywhere else in a manifest or a type file, a string that looks like an object name is no concern of general tools.
- **The objects and files a type file uses must also be listed in `dependencies`** (3.5).
- **Other files in an object do not write paths of other objects.** Files such as netlists and scripts must not point outside the object by a path, a relative path such as `../` included; relations between objects use object names only, written in the manifest and the type file. So an object does not depend on where it is kept, and no file is included twice by two parents. A type specification says how its own files are checked.
- **`base` is not a dependency.** Fetching a dependency tree does not fetch the object `base` points to; it is fetched when it is used, such as when sealing writes `history.json` (3.4), or to tell whether a draft copied with the `base` of an object was changed (7.1). The source list beside an object still lists it (5.2), so it can be found. The names in `history.json` are not fetched at all.

### 3.4 Lineage: `base` and `history.json`

- **`base` is the previous version of this object:** the same thing, which this object means to succeed. It is one object name, which should have the prefix of the object itself. What is frozen is only that "`base` is an object name" (chapter 10), so that a series can go on when a type later changes its prefix.
- **Whether to write `base`, ask:** would it be reasonable for a library to mark the new object latest, recommending it to everyone in place of the old one? If so, write `base`; if not, write the old one in `references` (3.3).
  - A newer version after fixing errors, changing sizes or adding explanations: write `base`.
  - Merging the contents of several objects, porting to another process, borrowing someone else's structure: write them in `references`, each with a sentence in `note`. Such an object counts from generation 1.
  - Objects actually used: write them in `dependencies`.
  - When two lines of versions merge: the line that is carried on is written in `base`, the other in `references`.
- **`base` only says which object is the previous version, never which one to use now.** Which one to use now is said by libraries, by marking it `latest` in their library lists (5.2, 7.5).
- **A series** is the objects linked along `base`: the generations of one design.
- **The generation:** an object without `base` is of generation 1; for an object with `base`, the generation is the length of its history plus one. The generation is for people: tools write it in readable names (6.2), and never in the manifest. Two objects may have the same generation, and it says nothing about who made them or when.
- **What is brought in from outside TOA:** objects hold no addresses.
  - Upstream content that is to be kept on record is sealed as it is into an object; an object changed from it writes it in `base` when it is a newer version of it, and in `references` otherwise.
  - Where the upstream is is written in `README.md` or in the notes beside the object (4.1). These are for people only; tools do not read them.
  - The licence and credits of the upstream go with the licence files and the `author` of the object.
- **`history.json` is written by sealing:** a file at the top of the object directory. Its content is a JSON object with one key only, `history`: a list of object names, the most recent first, that is `base` followed by the `history` of `base`.
  - An object with `base` must have this file; an object without `base` must not, and is of generation 1. A tool must be able to read a `history.json` of up to 1 MiB.
- **It has exactly one way of being written:** an indentation of two spaces, one name per line, ending with LF; byte for byte what Python's `json.dumps({"history": names}, indent=2)` writes, followed by one LF. It is part of the object and of its hash, so different tools must write the same bytes. For example, for an object of generation 3:

  ```json
  {
    "history": [
      "ckt_cd15342bb4ed1cc1137937195f7cf3c3b8b03af5",
      "ckt_9d0c2a4e6f8b1d3f5a7c9e0b2d4f6a8c1e3b5d7f"
    ]
  }
  ```

- **Before sealing copies the `history` of the previous version,** the previous version must be found on the machine and verified from its files (7.4). A previous version without `history.json` is of generation 1.
- **The library check verifies it** (6.4, item 4): it is written the one way; its first item is `base`; when `base` is in the library too, the other items are its `history`; when only a removal record of `base` is left in the library, the other items are the `history` of the removal record (4.2); otherwise the other items are not checked.
- **`history.json` is part of the object and of its hash.** So every object carries its full lineage, and when one link of the chain is lost, the earlier ancestors can still be found.
- **What it proves:** the ancestors it names that can be found have a fixed content and existed before the object.
- **What it does not prove:** who the author is, on which day it was made, or that nothing was borrowed from outside the list. The part whose ancestors cannot be found is only declared. When checking against removal records, only the `history` in a verified record (4.2) counts as verified; with an unverified one, that part is only declared too. An index must keep the verified part apart from the declared one (8.3).

### 3.5 Type files

- **The information particular to a type of object is written in its type file:** the file `<prefix>.yaml` at the top of the object, such as `ifc.yaml` or `ckt.yaml`. The pins of an interface, the subcircuits a circuit uses, the metrics of a testbench, the conditions of a test plan and the results of an evidence record are all there. Whether there is one, and what it holds, is defined by the type specification (chapter 9). In `0.3`, documents have no type file.
- **It is written like a manifest:** it keeps every rule of 3.2.3, and one that breaks them is treated as 3.2.4 says. This holds whatever the type, so a tool that does not know the type can still check how the file is written. A tool must be able to read a type file of up to 1 MiB, and may refuse a larger one.
- **It holds only what other files do not.** The parameters and default values of subcircuits already in a netlist, and the hash of each file, are not written again in a type file.
- **The objects and files it uses are listed in the dependencies first:** an object that a type file uses for something, such as "which circuit this subcircuit comes from", is written in it directly by its object name, but must also be listed in the `dependencies.toa` of the manifest. A file outside the objects that it mentions must also be listed in `dependencies.file`, under the same file name. The half on objects is written as a mark in the field definition (chapter 9), and the type check checks the half on files; where they disagree, it is an error that can never be let pass.
- **The converse is not required:** dependencies only say "find all of these" (3.3.2). A dependency that the type file does not use is no error and gives no warning; listing more only means fetching and verifying more. So the same object name is written twice: the manifest says "find it", and the type file says "what to do with it". General tools trust only the manifest.
- **Which places of a type file name objects is given by marks in the field definition of its type** (chapter 9). Only these places may hold draft names, which sealing replaces by object names, values and keys of mappings alike (2.4, 7.1). That the object named must be listed in `dependencies.toa`, must have one of some prefixes, or must already be an object when sealing, is written as a mark too.
- **The files in an object:** the section "Files" of a type specification says which files occur in objects of its type. Whatever the type, `toa.yaml`, the type file, `history.json`, `README.md` and licence files at the top whose names start with `LICENSE` (3.2.2) count as files that occur. Images do not: in `0.3` no type carries images. What `README.md` says is not checked. Whether an object holds a file that its specification does not list is a content check (below).
- **Content checks:** the checks of what is written in files are called content checks. They are: the files in an object (above), the licence (3.2.2), and the items marked as content checks in the type check of each type specification. Where the text of a content check says must or must not, it says what sealing checks by default, not what makes an object valid (1.3, 1.6).
  - When sealing, a failed content check stops sealing with an error by default, and the tool lists which checks failed. A tool may offer an option to force sealing, such as `-f`: when the user explicitly asks for it, the tool seals anyway, letting only content checks pass. The checks of a well-formed object tree (3.1), of the syntax and fields of the manifest and the type file (3.2, 3.5), of the dependencies and the places that name objects, and the hard rules of the type check (below) can never be let pass.
  - What a tool cannot judge, such as a netlist with an include of a file that the tool cannot understand, gives a warning, not an error.
  - Forced sealing still gives a valid object: content checks are made when sealing, and verifying, the library check and the index never reject an object for them; where a deployment requires the library check to make the type check too, what fails a content check is only reported (6.4). Tools and platforms that know the type may mark it as "failed content checks" when they show it; whether a library accepts such an object is for the library to decide (1.1).
- **The type check:** when sealing, a tool checks the object by its type specification: the fields of the type file, the files in the object, and whether everything the type file uses is in the dependencies. The section on the type check of each type specification says which kind each item is:
  - **Hard rules:** one that fails stops sealing with an error, and can never be let pass. Those written in the field definition, that is the fields, the forms of the values and what the marks say, can be checked by any tool that has the field definition of the type, without knowing the type; those written in the text are checked by tools that know the type.
  - **Content checks:** see the item above.
  - **A type without a field definition** is still sealed, only without a type check (7.1). The tool then does not know which places of the type file name objects: when the type file holds a value or a key of a mapping that as a whole is a draft name, sealing stops with an error (2.4). Where a tool gets the field definitions of other types is for the tool to decide; those of the types defined by this standard are published with it.
- **Reading,** a tool must ignore fields of a type file it does not know; when sealing, the type check checks strictly by the type specification.
- **Who reads type files:** tools that do not know a type read the manifest, and those with the field definition also read the places of the type file that name objects by it; what they do is fetching objects, fetching all dependencies, verifying, publishing, source lists, the library check and the relations in the index. Tools that know a type also read its type file; what they do is the type check, assembling and running, comparing evidence records, and the pages of a website particular to each type.

### 3.6 Immutability

- Once the content of an object is fixed, so is its name. Any change gives another name, and so another object.
- To change an existing object, copy it to a draft (7.1), change it and seal it. When the new object is a newer version of the original, its `base` points back to the original (3.4).

## 4 Sidecar files

Beside an object directory, in the same parent directory, there may be four things whose names start with the object name. They are sidecar files: they are not part of the object and not part of its hash.

| Name | What it is |
|---|---|
| `<object name>.notes/` | The notes directory: what this library adds to say about the object (4.1) |
| `<object name>.source.jsonl` | The source list: the known sources of this object and of the objects it needs (chapter 5) |
| `<object name>.removed.json` | The removal record: the object was removed from here (4.2) |
| `<object name>.stamps/` | The stamps directory: proofs from third parties that the object name existed at a time (4.3) |

- **No other name may start with `<object name>.`** This holds for the directories of the library itself, not within a notes or stamps directory, where no name is taken as a sidecar file. Within those two directories no name, at any level, is an object name, so nothing in them is taken for an object; draft names are kept out of them as out of every place (2.4).
- **They must be regular directories and regular files,** not symbolic links. A tool must be able to read a source list or a removal record of up to 1 MiB, and may refuse a larger one.
- **When an object is kept several times in a library,** each copy may have sidecar files of its own. 4.1 says how their notes relate.
- A library may hold sidecar files of an object without the object itself. A removal record is such a file; other sidecar files may then be anywhere.

### 4.1 Notes

- **One note, one file:** `<object name>.notes/<file name>.md`. The file name keeps item 3 of 3.1, must end with `.md`, and should be written `<date>-<short name>.md`, such as `20261118-erratum.md`.
- **The directory holds only regular `.md` files placed directly in it,** no subdirectories. A tool must be able to read a note of up to 1 MiB.
- **A note is known by the object name and its file name,** not by where in the library its notes directory is. When an object is kept several times in a library and each copy has a notes directory, notes of the same file name must have the same content, and together they count as one notes directory.
- **Notes are only added:** once a note is on the publication branch, its content must not be changed and it must not be removed. The whole notes directory may move with its object. A correction is a further note. The one exception: when the object is removed (6.5), its notes may be removed with it, or later: the notes of an object that is not in the library may be removed at any time.
- **Notes are what this library says about the object.** The same object may have different notes in the original library and in a fork. An index keeps them per library.
- **Who wrote a note** is told by the commit that added the file. A credit in the file is only text.
- **Showing notes, a tool must treat them as untrusted text,** and say which library they come from (chapter 11).
- **States for machines, such as withdrawn or superseded, are not written in notes** but in the files that the maintainer of the library keeps (6.6).
- Uses: errata, clarifications, additions. A correction to the text of an interface is a note, not a new interface.

### 4.2 Removal records

After an object has been removed from a library (6.5), a file may be left where it was, telling others what was removed, where it came from and where it can still be found.

- **This standard does not require one.** To remove every trace of an object from the current state of a library, none is left. A tool that removes objects should be able to write one.
- **The file:** `<object name>.removed.json`. It counts wherever it is in the library, and should be in the parent directory where the object was. It is a JSON object in UTF-8; a tool must be able to read a removal record of up to 1 MiB. Member names must be unique after JSON string decoding, including in nested objects. A lenient reader disregards the invalid record. The publication check rejects it (6.4).
- **Fields:**

  | Field | Requirement | Meaning |
  |---|---|---|
  | `toa` | must | `"removed/2"` |
  | `object` | must | The name of the removed object, the same as in the file name |
  | `commit` | may | A commit of the publication branch that holds the object, given by the user, such as the last one before the removal |
  | `path` | must | The path of the object in the library; when `commit` is written, its path in that commit |
  | `license` | must, if the object has one | Copied from the object's manifest |
  | `label` | may | A name for people, as in 5.1 |
  | `base` | must, if the object has one | Copied from the object's manifest |
  | `history` | must, if the object has one | Copied from the object's `history.json` |
  | `reason` | may | Why it was removed. Free text, of any length |
  | `sources` | may | Known sources elsewhere, only `git` sources (5.1) |

- **The content is read from the object directory:** a tool first verifies the object by reading its files (7.4), and copies the fields above from it only when it matches. It does not read git.
- **What it says must be true** (6.4, item 8), compared with a checkout of the previous head: when the object is there, `license`, `base` and `history` are those of it; when the object is not there but a removal record of the same name is, `object`, `license`, `base` and `history` are those of that record, so an existing record cannot change the lineage. When neither is there, it cannot be confirmed: a deployment may reject it, or only give a notice. When `commit` is written, a deployment may confirm it with git: it is in the history of the new commit, and at its `path` is the object the name says.
- **Verified records:** two kinds of removal record are verified. One was compared with the object in the previous head when it was added to the library, and agreed; so is a later one that is the same as a verified record by the item above. The other was compared with the object itself, and agreed, wherever the object was found, such as in another library an index reads: objects are named by their content, so any copy verified by 7.4 can be compared with, and `license`, `base` and `history` are compared. Any other is unverified, whether the deployment accepted it or not, and its `history` counts only as declared (3.4, 8.3).
- **A library may hold several removal records of one object,** such as when several copies were removed: they agree in `object`, `license`, `base` and `history`, and the library list has one line for the object (5.2).
- **It may be changed, removed or moved.** A changed removal record is checked like a new one. When the object comes back later, the removal record may stay.
- **Uses:**
  - Someone who looks for the name sees it marked as removed in the library list (5.2), and reads the record where the object was.
  - When `commit` is written, `commit` and `path` let them still fetch it from the history of this library (7.3); `sources` gives other places.
  - `history` lets the lineage of the object's descendants still be verified link by link (3.4, 8.3); with an unverified record, that part counts only as declared.
- The text of a removal record is written by others, and is treated as chapter 11 says.

### 4.3 Timestamp proofs

A library may keep beside an object proofs, made by third parties, that the object name existed at some time. This standard requires none, and does not say which kinds of proof may be kept.

- **The directory:** `<object name>.stamps/`. What it holds keeps only the rules that every path outside objects keeps, the names of its levels and the path budget (6.2), and those of every sidecar directory: no name in it is an object name or a draft name (above).
- **Proofs may be added, replaced or removed at any time.** Nothing else in a library depends on them. A tool leaves a file it does not know as it is.
- **A tool checks a proof itself,** against the service that made it. The library check looks at the stamps directory only as at any other path (6.4, item 5). What a proof shows, and what it does not, is said in chapter 11.
- **When an object is kept several times in a library,** each copy may have a stamps directory; together they count as one. A draft has none, since its name is not yet fixed.
- **A recommendation, not a requirement:** stamp the object name, its ASCII bytes with no line end, with OpenTimestamps, and name the file by its date and its kind, such as `20261124-btc.ots`; once the proof is anchored, replace it by its completed form. A proof made for a name holds for that object wherever it is kept. Other proofs, such as a time-stamp token of RFC 3161, may be kept as well.

## 5 Source lists

A source list is a file whose name ends in `.source.jsonl`. It lists some TOA objects, each with some cached information and zero or more known sources, and it may include other source lists. The source list beside an object, the library list at the top of a library and the user's workspace list are all of this one kind. A file inside an object directory is content of the object, never a source list, whatever its name.

### 5.1 Format

- UTF-8 without a byte order mark, lines ending with LF. One JSON object per line. Member names must be unique after JSON string decoding, including in nested objects.
- **Header:** the first line is `{"toa": "source/2"}`.
- **Every other line is an object line, an include line or a file line.** A line with `file` is a file line; a line with `object` and without `file` is an object line; a line with `include` is an include line. A line with `include` and `object` or `file`, or with none of the three, is invalid.
- **An object line says something about one object:**

  | Field | Requirement | Meaning |
  |---|---|---|
  | `object` | must | The object name |
  | `label` | may | Cached: a name for people, such as `strongarm-comp/wrap-lee.g2`, the readable name (6.2). Free text, from which tools must not infer anything |
  | `base` | may | Cached: its `base` (3.4) |
  | `dependencies` | may | Cached: its `dependencies.toa` (3.3) |
  | `license` | may | Cached: its licence |
  | `group` | may | Its group (below) |
  | `removed` | may | Only in a library list: `true` means the object was removed from this library (5.2) |
  | `latest` | may | Only in a library list: `true` means this library recommends the object in place of the generations in its history (5.2, 7.5) |
  | `sources` | may | A list of known sources |

  - `label` and `license` are strings. `base` is an object name, and `dependencies` a list of object names. The type of an object is its prefix and is not written in the list.
- **An include line brings in the content of another source list:**

  | Field | Requirement | Meaning |
  |---|---|---|
  | `include` | must | The path of the included list: `name/name/…`, each part keeping item 3 of 3.1, ending in `.source.jsonl` |
  | `sources` | may | Where to find the list. Each source points to a root directory (a library, or a local directory) to which the path of `include` is relative. A `git` source has no `path` here |
  | `group` | may | The group the included objects are put in |
  | `branch` | may | When the source is a library, its publication branch (6.3); `main` when not written |

- **A file line matches a file dependency to a file on the user's machine** (7.6):

  | Field | Requirement | Meaning |
  |---|---|---|
  | `file` | must | The file name of a file dependency (3.3) |
  | `path` | must | The path of the file on this machine: absolute, or relative to the directory of this list. Separated by `/`, without control characters or invisible format characters. The empty string means not filled in yet (7.6) |
  | `object` | may | A list of object names or draft names: this line is only for these objects (7.6) |
  | `sha256` | may | 64 lowercase hexadecimal digits: the SHA-256 of this file on the machine. A line with it and without `object` is only for objects that write the same `sha256` for this file (7.6) |

  - **File lines are only in the user's own lists:** the workspace list (8.1), which the user names as a file or a tool finds by its default name, and the lists it includes on the machine, by include lines without `sources` or by `local` sources, as long as they are not lists of a library (below). A tool uses the file lines of these lists only.
  - **Lists of a library are never the user's own,** wherever they are found: the library list `library.source.jsonl`, its volumes under `library.source/`, the source list beside an object, these names compared without regard to case, and any other list in a directory that holds a library list, or below one, whether reached by an include line, by a `local` source, or by a directory or an address used as a workspace list (8.1). They must not hold file lines (5.3, 6.4, item 6); when one does, as when a list fetched from an address does, the tool drops these lines and warns. So local paths do not enter public libraries, and the author of a library cannot point the file dependencies of its users to files of the author's choosing.
  - **The default workspace list** is `workspace.source.jsonl` in the current directory. The user must explicitly name a list in any other directory. A library cloned from others is written by others. The user keeps their own list in a working directory outside it.
  - **The hosts in a list that is not the user's own** are not the user's choice: a tool that asks the user before connecting to a host, or that connects without asking to the hosts the user wrote, treats them as hosts the user has not agreed to (7.3, chapter 11).
  - File lines only match file dependencies to files on the machine; which sections are used, and in what order, is written in the `models` of test plans and evidence records, not here.

- **What paths are relative to:**
  - in a list in a library (the library list, its volumes, the source list beside an object): `include` and `local` are relative to the root of the library;
  - in any other list: relative to the directory of the list.
  - An include line without `sources` refers to a list in the same place as the list that holds it: the same library, the same machine, or the same commit fetched from an address.
- **Expanding includes:**
  - A list is read once, however often it is included, so a cycle is read once too. The tool sets the limits on the number of levels of including and on the total size of all lists.
  - **The order of expansion:** the lines of a list in their order, with the lines of an included list, itself expanded, in the place of its include line. A list comes in only at the place where it is first included. The first line of the second tier of file lines is counted in this order (7.6).
  - A list that cannot be read affects only itself.
  - **A tool may follow the include lines of every list,** whoever wrote the list. Tools and platforms may also leave unfollowed the include lines of the source lists of third parties, for example following only the lists the user wrote and the library lists of libraries they trust (chapter 11). An include line with `sources` is resolved in the order of 7.3: what is already on the machine first (when one of its `git` addresses is the address of a library on the machine, that library is used), then its sources. Whether to connect to a host is for the tool and the user to decide; this standard does not say (chapter 11).
  - In the list of a library fetched from an address, a source with a path relative to the library is a place in that library: the `git` address of that library with this path.
- **Groups:**
  - `group` is a group path: one or more parts separated by `/`, each keeping item 3 of 3.1.
  - The group of an object is the `group` of each include line on the way to it, joined in order, followed by the `group` of its own line. A level without `group` adds no part.
  - An object included along several ways appears under each of their groups.
  - The type of an object is not part of its group: tools group by prefix.
  - Groups are only for people. Looking up, verifying, fetching dependencies and fetching objects ignore them.
- **Every source is one of:**

  | Written | Meaning |
  |---|---|
  | `{"git": address, "commit": commit, "path": path}` | In a git repository. `commit` and `path` may be left out. No other keys |
  | `{"local": path}` | In a directory on the machine. No other keys |

- **A `git` address:**

  ```text
  https://host[:port]/path
  ssh://[user@]host[:port]/path
  ```

  - Host: parts separated by dots, each 1 to 63 letters, digits or hyphens, not starting or ending with a hyphen. Written in lower case.
  - Port: 1 to 65535.
  - User: only in an `ssh` address. `A-Z a-z 0-9 . _ -`, not starting with a hyphen.
  - Path: `A-Z a-z 0-9 . _ ~ / -`; no part is empty, `.` or `..`.
  - No password, query or fragment.
  - **Two addresses are the same** when, with the host in lower case and a trailing `/` removed, they are the same string.
- **`commit`** is 40 lowercase hexadecimal digits: any commit of that repository that holds the object. It should be the earliest commit that holds it, counting back along first parents on the publication branch.
- **`path`** is the path of the object directory in that commit: relative, separated by `/`, each part keeping item 3 of 3.1.
- **`local`** is, on an object line, the path of the object directory itself, and on an include line the path of the root directory. It is absolute, or relative as said above. It is separated by `/`, and holds no control characters and no invisible format characters.
- **Later forms of source:** a source with neither `git` nor `local` is ignored when read.
- **Cached information can always be computed again from the object** (except `label` and `group`; `removed` is computed from the removal record). `latest` is not cached information: it is what the library says. Where it differs from the object, the object prevails.
- **The same object may be on several lines;** they are merged when read.
- **Reading the lists of others, leniently, from the largest unit down:**
  - A list larger than the tool can read, or whose header has a version the tool does not know, is ignored as a whole. A list without a header is read as this version.
  - A line with invalid JSON, a non-object value or duplicate decoded member names, an object line whose `object` is not an object name, and an invalid include line or file line: the line is dropped.
  - A cached field of the wrong shape, an invalid source: only that field or source is dropped.
  - Unknown fields are ignored. Which sources are tried for each object is for the tool to decide (7.3).
- **The lists on a publication branch are checked strictly** (6.4, item 6): the header is `{"toa": "source/2"}` and nothing more; every line, field and source is valid; the `git` sources of include lines have no `path`; an include line without `sources` points to a list in the same commit; `removed` and `latest` occur only in the library list and its volumes; there are no file lines; local paths are only those 5.3 allows. Which addresses a list points to, and which libraries' lists it includes, is not restricted.

### 5.2 Where they are used

| Place | File | Content |
|---|---|---|
| Beside an object | `<object name>.source.jsonl` | The object itself, and the objects needed to use it |
| At the top of a library | `library.source.jsonl`, and in volumes the lists it includes under `library.source/` | All objects of the library, and those removed with a removal record left; it may include other lists |
| In the user's working directory | `workspace.source.jsonl` (the default name) | All objects the current design uses, and the local files of its file dependencies: usually the library lists of some libraries, included, and file lines (8.1) |
| Anywhere else | Any file whose name ends in `.source.jsonl` | Caches of tools or users |

- **The source list beside an object:**
  - Its first line is the object itself. Whoever takes the object with this list has, at the same time, what it depends on and where those are. Before publication this line has no source; publication adds it (5.3).
  - The other lines are the objects needed to use it: the other objects of its dependency tree (3.3), and the object its `base` points to. The object `base` points to is not followed further; earlier ancestors in `history.json` are not listed; the objects of `references` are not listed. This does not depend on the type, and holds for frozen libraries too (chapter 19).
  - These lines carry cached information too. Whoever uses the object knows, before fetching anything, which objects the whole tree has and where each is.
  - Order of sources: `git` sources first, local paths after. How many are kept after the tidying of publication is for the tool that writes the list.
  - It may have include lines too, for example to include the library lists of the libraries it uses.
  - **It only helps to find addresses.** Which objects are needed to use the object is said by the dependencies in its manifest, not by this list. When the dependency tree is large, such as that of a large frozen library, this list need not list the objects of the dependency tree one by one: it may point with include lines to the library lists of the libraries that hold them instead, and may leave out the cached fields. A tool must be able to read such a list of up to 1 MiB.
- **The library list:**
  - One line per object, sorted by object name. Sources are `{"local": path}`: the path is relative to the root of the library (in volumes too) and has only the form `name/name/…`, each part keeping item 3 of 3.1. For an object kept several times in the library, which copies have their paths written is for the tool.
  - **Readable names and groups:** each object may have a `label` and a `group`. They are written by the maintainer of the library and are not caches: a tool that writes the list again must keep them. The readable name is chosen by whoever puts the object into the library (6.2); how objects are grouped is for the library, for example by interface name.
  - **Objects removed with a removal record left** (6.5) are listed too, with `"removed": true`; their source is the path of the removal record without the trailing `.removed.json`, usually where the object was. When a removed object is put back, `removed` is taken off its line.
  - **Latest marks:** the line of an object may have `"latest": true`: this library recommends the object in place of the generations in its history (3.4). The mark counts only here, in the library list and its volumes, like `removed`; written in any other source list it means nothing. It is written by the maintainer too, and must be kept when the list is written again.
    - A marked object is in this library and not removed. Of two marked objects in this library, neither is in the `history` of the other (6.4, item 6). Two marked objects that branched from one ancestor are allowed; a tool reports both.
    - Marks may be moved or taken away at any time: to a better generation when one comes, or away from one found to be wrong.
  - Someone looking for something in a library reads this list first, instead of walking the whole library.
  - **Including other lists:** the maintainer may add include lines to the library list, for example to include by address the lists of the libraries that the objects of this library depend on. A user who includes this one library then finds the whole tree. When a tool writes the list again, it should keep these include lines.
  - **Volumes when it grows large:** the object lines go into several lists under `library.source/`, and `library.source.jsonl` keeps the header, the include lines of the volumes and the include lines the maintainer added. They should be split by the first two digits of the hash, `00.source.jsonl` to `ff.source.jsonl`, so that looking up a name reads one volume; a tool must be able to read a volume of up to 16 MiB. Every list under `library.source/` must be included.
  - The sources and other cached fields of object lines are derived, written by the tools of the maintainer's side, and may lag behind. Where the list and the library differ, the library prevails.
  - A contribution should not change it; the maintainer writes it again after merging. After merging two branches it is always written again, whether git reported a conflict or not; when it is written again, the `label`, `group` and `latest` written by the maintainer are kept.

### 5.3 Local paths and publication

- **On the machine, a source list may hold local paths.** It is then a local cache too, which saves walking directories every time.
- **On a publication branch:**
  - no list has a `local` source, except the library list and its volumes;
  - the `local` sources of the library list and its volumes are only the paths relative to the library described in 5.2;
  - no list holds file lines (5.1);
  - which `git` addresses a list holds, and which lists it includes, is not restricted.
- **The objects published this time** are the objects of the library whose source lists beside them have not been tidied yet: the list still has a `local` source; or its first line (the object itself) does not have the address of this library yet; or it has, but the path that source gives is not where the object now is in the library (the object was moved). An object without a list beside it counts too, and gets one. So objects that were moved, and the objects of a library whose address changed, count too, though they are not new.
- **Publishing (7.2), a tool changes only the source lists beside the objects published this time,** and must:
  1. Remove every `local` source. An include line whose sources were all local is removed as a whole.
  2. Add, to every object of the list that is in this library (the object itself and the objects it needs), the address of the library it is being published to and the path of the object in it, without a commit. Where that address is already written with a path that is no longer the object's, the path is changed to the present one.
  3. Keep the `git` addresses of other places.
  4. After this, for every object of the list that is not in this library and has no `git` source left: keep only `object` on its line, drop the cached readable name, `base`, dependencies and licence, and list the object to the user. Once public, others cannot find these objects by name (chapter 11).
  5. List to the user the ancestors in the `history.json` of these new objects that are neither in this library nor in a library with a `git` address in the workspace list.
- When any source list being published holds a file line, the tool stops and does not publish: file lines are only in the user's local lists (5.1).
- **Before writing, the tool must list to the user what goes public with these objects** (chapter 11): the name, readable name, files and size of each; the `file`, `match` and `sha256` of their `dependencies.file`; the values of their type files marked `toaDisclose` (chapter 9); the addresses it will write, since the addresses of other places become public with the list, and the user name in an `ssh` address may be a personal account; and the names of steps 4 and 5. How it shows them is for the tool, which may let the user remove addresses that should not become public.
- **The address of this library:**
  - given by the user. Tools do not read git's remote settings.
  - An `https` address loses its user name and password. The host is written in lower case.
  - A tool does not rewrite the form `user@host:path` by itself: on an ordinary server its path is relative to the home directory, and as an `ssh://` address it may point elsewhere. The user is asked for an address of the form `https://` or `ssh://`.
  - An address that does not keep 5.1 (a local directory, for example) is not added, and the user is told.
- **The source lists beside objects already tidied are not changed.** Tidied is said of the present address of this library and the present path of the object: the first line has the present address of this library, and the path of that source is where the object now is. A list beside an object that was moved, or in a library whose address changed, is tidied again as above; that the address of the library changed, the user must say plainly, and a tool does not decide it by itself. Objects brought in by a fork have lists that point to the original library, whose first lines do not have the address of the fork yet: the first time they are published in the fork, they are tidied as above, which adds the address of the fork and keeps that of the original library, as when a contribution is merged into another library (below).
- **When a contribution is merged into another library,** the maintainer's side of that library tidies the new objects in the same way: it adds its own address and keeps the earlier ones.
- **`local` sources in a list obtained from elsewhere:** only paths relative to a library, in a list in that library, are used; they are places in that library, and once resolved they must still be within its directory. Others are ignored.

### 5.4 A cache

- A source list that is missing, out of date or wrong does not affect whether an object is valid.
- A tool must not reject an object because a source list is missing or fails; when one way does not lead anywhere, it takes another (7.3).
- Everything in a source list is written by others, and is treated as chapter 11 says.

## 6 Libraries

### 6.1 What a library is

- **A library is a git repository, the whole repository.** This is how version `0.3` publishes and shares objects; the objects themselves do not depend on git (1.1). Version `0.3` does not define a directory within a repository as a library. A repository may hold other files, but this section and 6.2 and 6.4 apply to the whole repository.
- **A library is not a level with a meaning of its own:** the identity of objects and the relations between them do not depend on it, and it has no identifier.
- **The repository must use the SHA-1 object format.** A tool that creates a library should say so explicitly, and a tool that reads one should check it.
- **The whole library holds only regular files and directories.** On the publication branch every entry has the mode `100644` or `40000`: no symbolic links, no submodules, no executable files.
- **There is exactly one `.gitattributes`, at the root of the library, named `.gitattributes` in lower case.**
  - It must have a line `* -text`.
  - No other line may set `text`, `eol`, `crlf`, `filter`, `ident` or `working-tree-encoding`, or define a macro (`[attr]`).
  - No `.gitattributes` may be anywhere else, in any case. On a file system that ignores case, git reads `.GITATTRIBUTES` as if it were this file.
- **No `.gitmodules` may be anywhere,** in any case.
- **The root of a library may hold:**

  | File | Requirement | Content |
  |---|---|---|
  | `library.yaml` | may | `toa: library/1`; `title` and `description` for display. Written as 3.2.3 says; a tool must be able to read it up to 1 MiB |
  | `library.source.jsonl`, and in volumes `library.source/` | should | The library list of all objects (5.2) |

- **A library writes neither its own address nor its own publication branch.** An address or branch name written in the library would not hold for a fork or a mirror. The one exception is the addresses that publication adds to source lists, which are caches.
- **A library need not be complete in itself:** its objects may depend on and refer to objects in other libraries.

### 6.2 Arrangement

- **A tool must find objects at any depth of a library, and must not read any meaning from their paths.** Only the name of an object directory has meaning.
- **The same object may be kept several times in one library;** all copies are the same object, and this is not an error. An object name may only be the name of a directory.
- **The readable name** is a name of an object for people, such as `strongarm-comp/wrap-lee.g2`. It is not a path: it is written in the `label` of an object line of a source list (5.1), and chosen by whoever puts the object into the library. When a tool creates an object, it makes one for the user as the type specification suggests (chapters 12 to 20), and does not check later that it still agrees with the object. A part such as `g2` in a readable name is the generation (3.4). The group (`group`) gives a higher level, for example by design. The members of a frozen library may have readable names and groups too, written in the type file of the frozen library (chapter 19).
- **Every name of a level outside objects** keeps items 3 and 4 of 3.1, except that it may start with a dot (`.gitattributes`, `.gitignore`, `.github/`). No directory that holds an object or a sidecar file, at any depth, starts with a dot: the paths of objects in source lists may not either (5.1, 5.2).
- **Windows:** with git's default settings, a checkout fails at a full path of 260 characters, and then the whole library cannot be checked out. A tool that clones a library must turn on `core.longpaths` for that repository.
- **Recommendation (arrangement):** with either arrangement below, knowing the name of an object tells where it is, and tools support both:
  - **Flat:** all objects side by side in one directory, each directory named by its object name, with the sidecar files beside it. Suited to working directories and small libraries.

    ```text
    ckt_1ec6249c…/
    ckt_1ec6249c….source.jsonl
    ifc_945cdda7…/
    ifc_945cdda7….notes/20261007-clk-edge.md
    tbn_ad96a147…/
    library.source.jsonl
    ```

  - **Directories by the first two digits of the hash:** `<first two digits of the hash>/<object name>/`, with the sidecar files beside the object, such as `1e/ckt_1ec6249c…/` and `94/ifc_945cdda7…/`. When there are many objects, no directory holds too many entries: each commit rewrites small trees, Windows lists directories quickly, and sites such as GitHub list them in full. This arrangement is recommended when there are so many objects that the web pages of the hosting platform cannot list one directory in full.
  - With either arrangement, a library is browsed by the readable names and groups that the library list and the index give.
- **Recommendation (path budget):** the path of any file in a library, counted from the root of the library, is recommended to be at most 190 characters. On Windows a checkout fails at a full path of 260 characters (above); this leaves about 70 characters for the directory where the user checks the library out.
- **Recommendation (size):** this standard does not limit the size of objects and files (3.1). Platforms that host libraries each have their limits, such as on the size of a single file, of a single push and of the whole repository, and on the number of entries a web page lists in one directory; look at the limits of the platform used before putting objects into a library. How large files, such as layouts and post-layout netlists, are kept is left for later (Annex C).

### 6.3 The publication branch and "published"

- **Which branch is the publication branch is said by those who use the library:** the `branch` of the include line that includes the library (5.1, 8.1), `main` when not written. What the user's own lists say comes first. The maintainer of a library says it for their own library in the same way.
  - A branch name: `A-Z a-z 0-9 . _ / -`, starting with a letter or digit, not containing `..`, not ending with `/` or `.lock`.
- **An object is published in a library** when its directory is in the latest commit of that library's publication branch: others can get it from this library now.
- **Whether an object is published is decided, where needed, by the deployment and the user with git,** for example by the remote-tracking ref of the branch (`refs/remotes/origin/<branch>`): an object committed locally but not yet pushed is not published. This standard does not require tools to decide it: what a tool is given is a checkout, such as what was published, checked out by the user with git, and the tool checks the directory (6.4).
- **This is the only test of whether an object is in a library.** That the object can be fetched by name from the library's address does not mean it is in the library: objects on unmerged branches or in dropped commits may be fetched too.
- **The commit that puts an object on the publication branch should be signed,** with the SSH or GPG signing that git has. A tool that commits signs by the user's git settings. A verified signature shows who put the object into this library, in that commit; it does not show who wrote the object, and the date of the commit is still the one the committer wrote (chapter 11).
- The `commit` of a source list can be used to confirm where an object came from: it is an ancestor of the publication branch, and the tree hash at its `path` equals the hash of the object.

### 6.4 The library check

- **The maintainer of a library must check as below every commit that a move of the publication branch adds, before moving it.** These are the commits from the new head back along first parents to the current head, which must be on that chain. Each is checked against the commit before it on the chain, its first parent. The new head is then checked once more against the current head, so that two commits that remove an object and add it back cannot change what was published (items 7 and 8).
- **The previous head** of a commit is so its first parent on that chain; for a move by one commit, it is the current head of the publication branch. When the publication branch is pushed for the first time and has no head yet, the previous head of its first commit is the empty tree: everything in it is new.
- **The check has two parts, and it is done only when both are done:**
  - **The part on the directory:** checked in a clean checkout of the new commit; what is compared with the previous head (items 7 and 8) is compared with a checkout of it. A clean checkout holds only the files of the new commit, written as their raw bytes, without line-ending conversion or filters (6.1, 7.4). What item 1 says about files, the hash of item 2, and items 3 to 9 belong to this part.
  - **The part on the repository:** the new commit itself is checked with git. The new commit is a descendant of the previous head; if it is not, history was rewritten, and it is rejected. The repository has the SHA-1 format. The tree hash that git keeps for every object directory equals the hash in its name, which also stops trees not written the canonical way (2.2). A commit whose listing cannot be read is rejected. On a checkout that cannot show file modes and symbolic links, such as one on Windows, these two of item 1 belong to this part too, and are checked in git's listing.
  - Who does which part is for the deployment to decide: for example a tool checks the directory, and a few git commands in CI check the repository.
- **A deployment may add rules of its own,** such as what a platform requires of licences or of what files hold: they can only be stricter, and cannot let pass any item of this section.
- **A deployment may require the library check to make the type check too** (3.5), as part of the part on the directory: what fails a hard rule, written in the field definition or in the text alike, is rejected; what fails a content check is only reported, and whether to accept it is for the library to decide. It reads type files as readers do: fields it does not know pass, as in item 4. Where this is not required, the library check makes no type check (item 4).
- **Removal** (6.5) is not restricted: no list of removals is required, and no removal record.
- The size of every file is looked at before the file is read. Directories and listings are counted while they are read, and rejected as soon as they exceed the limit the deployment sets, not after they have been read in full.

1. **Repository and whole library:** the repository has the SHA-1 format, and the new commit is a descendant of the previous head (the part on the repository, above); `.gitattributes` and `.gitmodules` keep 6.1; `library.yaml`, where present, keeps 6.1; the library has no symbolic links, submodules or executable files. Git does not keep empty directories, so an empty directory in a clean checkout is most likely a submodule.
2. **Every directory whose name is an object name:**
   - the hash computed from its files by 2.2 equals the hash in its name (7.4); the tree hash that git keeps equals it too (the part on the repository, above);
   - it is a well-formed object tree (3.1);
   - when an object is kept several times, every copy is checked so;
   - an object name is not the name of anything other than a directory.
3. **No draft names** (the places of 2.4).
4. **The files of every object:** `toa.yaml` keeps the syntax of 3.2, its fields are valid (3.2, 3.3) and its `type` is the prefix, while content checks (3.5) are not made; the type file, where present, keeps the syntax of 3.5; `history.json` is written the one way and agrees with `base` (3.4); an object whose `base` has a prefix other than its own is listed to the maintainer. Unknown fields and columns are let pass (3.2.4, 3.3.1); an object without the field `toa` is invalid.
5. **Outside objects:** the rules on the names of every level (6.2): items 3 and 4 of 3.1, so no two names in one directory differ only in case, and no directory that holds an object or a sidecar file starts with a dot; outside `.notes` and `.stamps` directories, names that start with an object name and a dot are only of four kinds: the `.notes` directory, the regular file `.source.jsonl`, the regular file `.removed.json` and the `.stamps` directory; within those directories, no name at any level is an object name (chapter 4). The path budget is only a recommendation (6.2), and is not checked.
6. **Source lists** (every file outside object directories whose name ends in `.source.jsonl`; a file inside an object directory is content of the object, not a source list): valid when read strictly (5.1), with no file lines; no `local` source in any list but the library list and its volumes, whose `local` sources are paths relative to the library; an include line without `sources` points to a list in this commit; every list under `library.source/` is included from `library.source.jsonl`; there is no `workspace.source.jsonl`, the name compared without regard to case, anywhere in the library, since a workspace list is the user's own and is kept outside libraries (5.1). `latest` marks keep 5.2: every marked object is in this library and not removed, and of two marked objects in this library, neither is in the `history` of the other. Where lists point is not checked.
7. **Notes directories:** only regular `.md` files placed directly in them; notes of the same name beside copies of the same object have the same content; compared with the checkout of the previous head, no note (known by object name and file name) was changed or removed, except the notes of an object that is not in the new commit.
8. **Removal records are true:** every removal record added or changed keeps 4.2, and is true compared with the checkout of the previous head (4.2). When the previous head holds neither the object nor a removal record of the same name, it cannot be confirmed: a deployment may reject it, or only give a notice; either way its `history` counts only as declared (4.2). Objects that disappeared need not leave a record, and existing records need not stay.
9. **The dependencies not in this library are listed** (`dependencies.toa`, 3.3). Whether a public library allows them is for the deployment to say. The objects of `references` are not checked.

- An error in one object is reported for that object only, and must not keep the check from going on with the others.

### 6.5 Removal

- **This standard does not restrict removing objects.** What is removed is this copy in this library. The object name stays, and so do the dependencies on it and references to it from others, the records of it in every `history.json`, and the copy in this library's git history.
- **A removal record is not required** (4.2). With one, others can still follow the object; without one, the current state of the library holds no trace of it (git history still does; see below). A tool that removes objects should be able to leave one where the object was; the library check only checks that records left are true (6.4, item 8).
- The source list beside the object is removed with it (when a removal record is left, the `git` sources of other places in that list are copied into it); the notes directory and the stamps directory may stay or be removed too.
- In the library list: an object with a removal record left is marked `removed` (5.2); one without has its line removed.
- **Withdrawing an object is marking it** (6.6), not removing it: a withdrawn object is still there; the library only says not to use it any more.
- **Removing does not mean others cannot get it.** What was pushed to a public library should be treated as public: git history still has it, and others may have copied it long ago. To erase it from history (for example restricted content uploaded by mistake), history must be rewritten, which the library check rejects (item 1); the deployment deals with this outside this standard.
- Source lists are caches, and may be removed or written again at any time.

### 6.6 Other files of a library that change

States such as withdrawn and superseded, aliases and the rules for contributions are kept in files that the maintainer of a library looks after. Their formats are outside version `0.3`. They speak only for their own library: of one object in two libraries, each library says its own.

## 7 Operations

### 7.1 Sealing, freezing and copying to a draft

Sealing turns drafts into objects; freezing copies objects out of drafts. Both are done before committing, and both may be done again and again. An object cannot be changed after it is sealed: to change it, copy it to a draft (below).

- **It completes, or it changes nothing.** One sealing is one whole, however many drafts and directories it takes: when any step fails (including a directory held open by another program, or a rename that fails), every file and directory name already changed, of every draft of that sealing, must be restored, and every draft is left as it was. Only where nothing is removed, as in freezing (below) and fetching (7.3), may objects already verified and put in place stay; the drafts and all other files are still left as they were.
- **What sealing needs:** when an object is sealed, every object it names, that is, every object written in `base`, `dependencies.toa`, `references.toa` and the places of the type file that name objects (2.4), must already be sealed. An object that still names a draft must not be sealed. A tool may go down level by level along what is named, seal the named drafts first, and then replace the draft names in the levels above; the steps below do this.
- **Places marked `sealed` do not take this way.** A place that the field definition marks `"toaName": "sealed"` (chapter 9) must already be an object when sealing, such as what an evidence record names (16.2). When it holds a draft name, sealing fails with an error at once, without sealing the named draft first: the design so sealed would not be the one the record ran. So do the `dependencies.toa` and `references.toa` of the manifest, for a type whose field definition has `toaSealedManifest` at its root (chapter 9), such as evidence records (16.2).
- **Some of the drafts may be sealed alone.** The user chooses the drafts to seal; the drafts they name, level by level down, are sealed with them. Other drafts are not sealed, and an unfinished draft does not keep others from being sealed. When the user chooses none, all drafts of the directory are chosen.
- **Drafts not sealed have names replaced too.** Once a draft sealed this time has its object name, the tool puts the new object name in place of the draft name in every other draft of the same directory that names it (replacing as the first sub-step of step 3 does). Places marked `sealed`, and the `dependencies.toa` and `references.toa` of a type with `toaSealedManifest` (chapter 9), are not replaced: a draft there keeps the draft name, and fails when it is sealed (above). Only drafts in the same directory are changed: the tool does not look for drafts in other directories that name it. A draft in the same directory that cannot be read (its manifest not keeping 3.2.3 for the moment, for example) is skipped and reported to the user, and does not make this sealing fail; it will later come under the next item.
- **A named draft that is missing is reported.** When a draft is sealed, frozen or assembled and a draft it names cannot be found in its directory, the tool reports this to the user and stops. For example, that draft was already sealed in another directory, and its name replaced.
- **A draft not changed is sealed back to the original object.** Sealing and freezing both use this.
  - **How to tell:** only D and B are looked at, not what other objects the machine has. The `base` of a draft D (after the first sub-step of step 3) names an object B, found on the machine and verified (7.4); otherwise this item does not apply. On a copy of D: `base` is replaced by the `base` that B itself writes, only the characters of the value (as in the first sub-step of step 3), and when B has no `base`, the `base` line of D is removed with its line end; `history.json` is the one of B, and when B has none, any in the copy is removed; the named drafts are replaced by the names they would get if they were sealed now (7.6); then the hash is computed by 2.2. When the name so computed equals B, D is B unchanged. B is verified, so its `history.json` is what the copy should have, and the `base` of B need not be on the machine.
  - When B has no `base` and the `base` line of D does not hold only `base: ` and an object name (for example, a name in quotes, a comment at the end of the line, or a block), D counts as changed and is sealed as usual.
  - **Sealing:** sub-steps 2 to 6 of step 3 are not done. D and its source list are removed, and B is used: the name this sealing obtains is B, and the drafts of the same directory that name D get the name of B (above). The notes directory of D: when B is in the same directory, it is merged into the notes directory of B by sub-step 5 of step 3; otherwise it is renamed to the notes directory of B and left where it is.
  - **Freezing:** nothing is copied; B is used.
  - **The purpose:** a draft copied as the next generation (copying to a draft, below) and sealed without change does not make an empty new generation; when a whole tree is copied to drafts, only the drafts changed and the levels above them get new versions, and those not changed go back to the original objects. A draft copied with the `base` of the object, unchanged, gets the original name by usual sealing already. When B is itself an empty new generation of its `base` (sealing by this standard cannot make one; it can only have been made elsewhere), an unchanged draft copied from B with the `base` of B goes back to the `base` of B: the result depends only on D and B, and is the same on every machine.

1. **Tell four kinds of directory apart:**
   - a directory with a draft name: one to be sealed now, or another draft;
   - a directory with an object name whose content matches its name: left alone;
   - a directory with an object name that is not a well-formed object tree, or whose content does not match its name: **stop with an error, without renaming anything.** It may be someone else's object that was changed;
   - an object name that occurs several times: each copy by the two rules above (6.2).
2. **Order the drafts to be sealed by what they name,** the named drafts first. A cycle is an error.
3. **For each draft, in that order:** after the first sub-step, a draft not changed (above) is handled by that item, and sub-steps 2 to 6 below are not done.
   1. Put the object names obtained so far in place of the draft names, only in the places that name objects: `base`, `dependencies.toa` and `references.toa` of the manifest (including `object` in mappings), and the places of the type file that the field definition gives by marks (chapter 9). When a value or a key of a mapping of the manifest or the type file is still, as a whole string, of the form of a draft name after this, it is an error (2.4).
      - **Only the characters of the value are replaced.** Quotes, indentation, comments and all other bytes of the file stay as they are. A draft name and an object name both use only lowercase letters, digits, underscores and hyphens, which need no escape in any form of scalar, so the replacement has one result. Where the mark is in `propertyNames`, the keys of the mapping are replaced in the same way.
      - **So a draft name in a draft must be written as it is:** as a scalar on one line without escapes. Sealing stops with an error on a draft name written otherwise.
      - **Other files of the object need no replacing:** they write no names or paths of other objects (3.3). A file that needs no change is left as it is, not one byte changed.
   2. For a draft with `base`, write `history.json` (3.4). When `base` cannot be found on the machine, or is not verified, it is an error. For a draft without `base`, remove any `history.json` in it.
   3. Check: a well-formed object tree; the syntax and fields of the manifest (3.2, 3.3); `type` equals the prefix; the syntax of the type file (3.5); the type check, including the files of the object (3.5). A tool seals types it does not know as well; it only cannot make the type check. A failed content check is an error by default, and is let pass in forced sealing (3.5). When the manifest, the type file or `history.json` is larger than A.1 says, a warning is given: other tools may not be able to read it.
   4. Compute the hash **in both ways:** once from the files by 2.2, and once by handing the files to git with the actual settings of this repository (ignore rules, attributes and file modes all apply). For example `git add`, then `git write-tree`, with a temporary index and a temporary object directory (git's `GIT_INDEX_FILE` and `GIT_OBJECT_DIRECTORY`): this borrows only the settings of the repository, writes nothing into its object store, and is deleted after use. When the two differ, it is an error, and the tool says why (often a file ignored by `.gitignore`, an executable file, or converted line ends).
      - **A draft in a git repository** must have the second computation: when git cannot be run there, sealing stops with an error.
      - **A draft that is not in a git repository** has only the first computation. The tool must tell the user that the second was not made, as something it did not check. When the object is later committed to a library, verifying it before publication (7.2) and the library check (6.4, item 2) find what the second computation would have found.
   5. Rename the directory to `<prefix>_<hash>`. Its notes directory and source list are renamed with it. That the object is elsewhere in the library already is not an error.
      - **When the object is already in the same directory,** it is not an error: the draft is removed and the existing copy kept. For example, the draft was frozen (below) and is then sealed without change; or two drafts in the same directory have the same content. The files of the draft's notes directory are merged into the notes directory of the existing object, and files of the same name but different content are an error; the source list of the draft is removed, and the source list of the existing object is not written again.
      - When something that is not a directory has the new name, it is an error.
   6. Write its source list (5.2).
4. **Sealing needs no saved table of names.** Drafts name each other by their draft names, and that is enough.

- **Freezing:** an object is copied out of a draft, and the draft itself is left as it is. Before an evidence record is made, a tool does this to the drafts it uses (7.6); a user may freeze at any time too.
  - **From the bottom up:** the drafts named by a draft to be frozen, level by level down, are frozen first.
  - **Each draft:** its files are copied into a temporary directory, and sub-steps 1 to 4 of step 3 above are done on the copy, with the names of the frozen objects put in; then the copy is renamed to its object name and placed in the directory of the draft, and its source list is written. The draft, its sidecar files and the drafts that name it are left as they are.
    - The computation by git in sub-step 4 uses the settings of the place where the copy ends up, that is, of the repository of the draft. As in sealing, a draft in a git repository must have it, and freezing stops with an error when git cannot be run there; a draft not in a git repository has only the first computation, and the user is told.
  - **The name:** the name of a frozen object is the name the draft would get if it were sealed now (7.6). `base` is as the draft writes it, so a frozen object is a side line, not inserted into the chain of lineage of the regular versions. A draft not changed has no new object frozen out of it; the original object is used (above).
  - **Already there:** when an object of this name is already in the same directory (the design unchanged and frozen again), nothing is copied: the existing copy is used, after it is verified by 7.4; when it fails, it is treated as the third kind of directory of step 1: stop with an error, without overwriting it. The source list of the existing object is not written again. When the draft is later sealed without change, it gets this name too, and is handled by sub-step 5 of step 3.
  - **Copies, not links:** the files of a frozen object must be copies, and must not be hard links: otherwise changing the draft later would change the frozen object with it. Copy-on-write may be used where the file system supports it.
  - As with sealing, it completes, or it changes nothing.
  - Finding and cleaning up frozen objects that nothing names is a function of tools; this standard does not say.

- **Copying to a draft:** an object cannot be changed after it is sealed, nor turned back into a draft. To go on changing it, copy it to a draft; the object itself is left as it is.
  - What the new draft writes in `base` is for the tool. The `history.json` in the new draft is removed, and written again at sealing.
  - **Recommendation (informative):** a tool offers two modes. By default `base` points to this object: the new draft is its next generation (3.4, 3.6). With a command-line option, it copies the `base` of the object: the new draft is to replace this object, not to be its next generation.
  - What names the old object is left as it is. Evidence records run on it stay valid, and still test the old object.
  - A tool may go up along what is named, copy the objects that name it to drafts as well, and point them to the draft names of the new drafts; except evidence records, which record only what was run.
  - **Recommendation (informative):** a tool may copy an object together with the whole dependency tree below it (along `dependencies.toa`, not following `base` or `references`) to drafts in one directory, the drafts naming each other by their draft names; places marked `sealed`, and the two places of the manifest of a type with `toaSealedManifest`, keep naming the objects. When one leaf is changed, after sealing only it and the levels above it get new versions, and those not changed go back to the original objects (above).
  - The tool chooses the draft names. When something in the same directory already has such a name, it is an error.
  - Old objects no longer used are cleaned up by the user.
- **A commit hook is optional and only checks:** it refuses a commit that has draft names or directories whose names do not match. It does not rename anything.
- **The real guarantee is the library check of 6.4,** not the tools on a user's machine.

### 7.2 Publishing

Before objects that have been sealed are put on the publication branch, a tool must:

1. Make sure there are no drafts; and verify from the files each object published this time (5.3, 7.4).
2. Tidy, by 5.3, the source lists beside the objects published this time. An object without one is given one.
3. Write the library list again (the maintainer's side may do this after merging).
4. Run the part of 6.4 on the directory, on the library as it is now, after the tidying: the source lists are checked as they will be committed.

- **Committing and pushing are done by git,** run by the user or the deployment. What tools do is the tidying and the checks before the commit.
- **These changes are made in a commit.** A git push cannot change commits that already exist, so "removing local paths when pushing" cannot be done; what can be done is to check once more before pushing, and not to push what fails.

### 7.3 Fetching

Fetching gets the files of an object by its name.

- **Where to look, in order:**
  1. What is already on the machine: local libraries and directories the user gives, by name. This standard does not require tools to have a cache. **It must be verified from its files before it is used** (7.4): a local copy may have been changed too.
  2. What the workspace list gives: the objects it lists, and the libraries it includes. For a library with a library list, the list is read first, then the object fetched.
  3. The addresses given by the source lists at hand.
- **Whether to connect to a host** is for the tool and the user to decide; this standard does not say (chapter 11). The hosts of lists that are not the user's own are not taken as agreed to (5.1). When git's configuration rewrites an address, as `url.<base>.insteadOf` does, the host the address is rewritten to must be agreed to as well: a tool checks the address git will connect to, and does not set aside the user's configuration of git, which proxies and credentials need.
- **Fetching from a git address takes fixed steps:**
  1. **The name first.** The name to fetch must be a whole object name; otherwise nothing is done. How many sources are tried for an object is for the tool.
  2. **An invalid source** (5.1) is dropped and never handed to git.
  3. **Calling git:** the address is placed after `--`, so that it cannot be read as an option. Git must not prompt for input; a tool that needs to ask the user asks before calling git. It does not follow redirects. A timeout is set, and when it runs out, git and the processes git started are ended. Only the transports `https` and `ssh` are allowed (git's `GIT_ALLOW_PROTOCOL`). No remote pointing to this address is left on the machine.
     - **Credentials** (the user's git credentials, credential helpers, keys) are used, like connecting to a host, as the tool and the user decide: a tool must not use them for a host the user has not agreed to. What automated services use is for the deployment (chapter 11).
  4. **Git checks what it receives** (`fetch.fsckObjects`).
  5. **Before anything is written to disk,** the listing is read, and every level of every path is checked by 3.1, as are modes. The listing is counted while it is read, and reading stops beyond a limit the tool sets itself.
  6. **The files are written, as raw bytes, into a temporary directory.** Before each file is written, its target path is confirmed to be within the temporary directory. Then the hash is computed again by 2.2, and the syntax of the manifest and `type` equals the prefix are checked. Only when all of this passes is the directory renamed into place; when any step fails, the temporary directory is removed completely.
  - Steps 4 and 5 each stand on their own: neither may be left out because the other was done.
- **Sidecar files, the lists of libraries and whole libraries take these steps too.**
  - To fetch a list (an include line of 5.1), the latest commit of that branch is fetched, and only that one list is read in it, its size looked at first.
  - The notes and source list beside an object are fetched by the `path` of a source, from the latest commit of that branch; only when the source has a `commit` is that commit used.
  - **Which branch:** the publication branch of the library (6.3). For the source of an object line, it is the `branch` of the include line by which that line was reached, the nearest one when there are several; `main` when none is written (5.1).
  - A whole library is cloned without a checkout first, and checked out only after its listing has been checked by items 1, 2 and 5 of 6.4, as far as the listing shows them; or it is never checked out, and only what is stored in git is read. A symbolic link in a notes directory, once checked out, would point outside the library.
- **Fetching by name directly:** `git fetch <address> <hash>` fetches only this one directory. It needs protocol version 2 of git (the default from git `2.26`), or a server that allows fetching any object by its id.
- **Fallbacks, in this order,** each taking the steps above and checking the host and the object as they do: when fetching by name fails, the `path` of the source is used, in its `commit` where one is written, and otherwise in the latest commit of the publication branch (above); failing that, the whole library is cloned; failing that, when a removal record of the object is left in the library, its `commit` and `path`, or its `sources`, are tried (4.2). When the server ignores the filter of a partial clone, the tool must tell the user that this was a full clone.
- **Several at once:** to fetch several objects, one request is made per address. A single name the other side does not have makes the whole request fail; it is then split up and retried, and the failing address is remembered for the rest of this run.
- **Keeping them:** a fetched object should be written as files. When it is kept only in git's store, a ref must be made for it, or git will clean it away.
- **Large files:** for an object with large files, the directory is fetched first, then only the files missing on the machine.
- **Sidecar files do not come with the object.** Fetching by name gets only the object directory.
- **Passing objects offline:** with `git bundle`, or by copying object directories. What is received is always verified from its files.
- A fetched object proves only that its content is the one its name stands for. Whether it is in some library is decided separately, by 6.3.

### 7.4 Verifying

| Way | What it does | When it holds |
|---|---|---|
| Verifying from the files | Compute the hash again by 2.2 and compare it with the directory's name; check 3.1; check the syntax of the manifest (3.2); check that `type` equals the prefix | Anywhere. It is the final word |
| Verifying from the listing | Read only git's listing: the stored tree hash equals the name; the canonical tree hash rebuilt from the listing equals it too; the modes and names of entries keep the rules | In a repository obtained through git with `fsckObjects` on, or after `git fsck`. Not in a repository that was copied |

- **Rebuilding:** the files of the listing are put together into trees by the rules of 2.2 for directories, with the hashes of files taken from the listing, without reading their content. When the stored tree has modes with a leading 0, entries out of order, entry names with `/` or empty directories, the rebuilt hash differs from the stored one.
- **When objects must be verified:**

  | Occasion | Way |
  |---|---|
  | An object obtained from elsewhere, before it is renamed into place | From the files (7.3, step 6) |
  | An object already on the machine: before it is used (its dependency tree fetched, assembled, its file dependencies listed), before its `history` is copied, before it is published | From the files |
  | The library check: every object of the new commit | From the files in the part on the directory, and item 4 of 6.4; the tree hash git keeps, in the part on the repository (6.4) |
  | An index taking in an object | Read from an address: from the listing, and the checks of the manifest; read from a local directory: from the files, and the checks of the manifest |

- Objects that are exported or copied must be written as raw bytes. Ways that convert line ends by the settings of the machine, such as `git archive <hash>`, must not be used.
- In a git working directory, when verifying from the files fails while git reports no change, the cause is usually conversion at checkout or stray files in the directory, not a changed object.

### 7.5 Updates and subscriptions

- **A library is what it broadcasts.** Comparing the sets of object names of a library read at two times gives the objects added and those that disappeared; those that disappeared must be reported, with the content of their removal record where one was left. What was read the earlier time is given by the user, such as the last output of an index: this standard does not require tools to remember what they last saw of each library.
- **An object P that others depend on has a newer version N** when all of these hold:
  - a library the user reads marks N `latest` in its library list (5.2);
  - the verified part (8.3) of the `history` of N holds P, that is, N and P are in one series (3.4).
- **When N and P have different dependencies,** a tool must say so, for example when the interface a circuit implements has changed: the side that follows may have to change other dependencies too; where the ports changed, the netlist must change too, or an adapter be written (chapter 17).
- **Which libraries say so is for the user to weigh.** A tool reports which libraries mark N, and on the publication branches of which libraries N and P are found; it does not conclude for the user who made N.
  - A mark is what one library says. A fork carries all objects of its original library and may mark what it likes, so a mark in a fork does not show that N is from the original author; users judge by which libraries they trust.
  - A public platform may add: both were added by the same verified account.
  - The `author` an object writes about itself must not be used to judge this. A mark covers only the generations in the history of N: a newer version made by someone else can be marked only in their own library, and the user sees which library that is.
- **Descendants that no library marks** are listed only when the user asks for them; they are not offered as newer versions.
- **Following is voluntary, and level by level.** The depending object is copied to a draft, its dependency changed and the draft sealed, which gives its newer version; existing evidence records stay with the old version. Following once makes a new object at every level of depending objects above; a tool should tell the user first how many there will be.
- **There is no shortcut through evidence records:** a record tests the dependency tree of its circuit as it is, and cannot use another version of a submodule in place of the one the tree names (chapter 16).

### 7.6 Assembling

Assembling writes the inputs of one run as a set of files that can be simulated directly, to make an evidence record of the kind `sim` or `mc` (chapter 16), or only for debugging. The input is a test put together in a test plan (chapter 15), or the inputs written out in full in an evidence record: the circuit tested (`dut`), the testbench (`tbn`), an adapter (`adp`) where one is needed, the wiring of probes, models, options, parameters, and for Monte Carlo the `statistics`. The switches of the simulator come from the testbench (chapter 14). This section gives the general steps; how each line is written for a given simulator is in Annex D. Following this section and Annex D, different tools write the same statements, subcircuit names and probe paths for the same inputs; only local paths differ. Assembling runs no simulation: simulations are run and analysis scripts called by the user, or by another tool the user uses, below called the person or tool running the simulation; the items of this section on running speak to them.

- **A run that makes an evidence record uses only objects.** `dut`, `tbn` and `adp` of the input and their whole dependency trees, and the test plan the record names, must all be objects. When the input has drafts, the assembling tool, before assembling, freezes an object (7.1) from each draft used, from the bottom up, the drafts they name included; then it assembles from these objects, the person or tool running the simulation runs the files assembled, and the record writes the names of these objects. Because freezing comes before assembling, changing drafts while the run goes on does not affect this run; running again with the design unchanged freezes the same objects again.
  - So every named draft must be one that can be frozen. For example, when another circuit tested in a draft test plan is half changed and fails its checks, the test plan cannot be frozen. Then the record may name no test plan and write no `test`, since its inputs are written out in full anyway (16.2); or the unfinished part may be split off into another test plan.
- **Assembling only for debugging may use drafts.** In assembling that makes no evidence record, the objects of the input may be drafts (2.4), and drafts are not verified by 7.4.
- **The name a draft would get if it were sealed now:** first this name is computed for the drafts it names, level by level down; then sub-steps 1 and 2 of step 3 of 7.1 are done on a copy of this draft: these names are put into the manifest and the type file, and `history.json` is written for a draft with `base`, or removed for one without; then the hash is computed by 2.2. But when the draft is an object B unchanged (7.1), this name is B, not computed as above. When `base` cannot be found on the machine, this name cannot be computed, and assembling only for debugging stops too. Freezing uses this very name (7.1); in assembling only for debugging, wherever the hash in an object name is used below, a draft uses this name too. So the files assembled from a draft are the same as those assembled after it is frozen or sealed.
- **Fetching the dependency trees:** the dependency trees (3.3) of the circuit tested, the testbench and the adapter, each object fetched once; each object is verified before it is used (7.4). When the `dependencies` of an object in a dependency tree have columns the tool does not know, the tool stops (3.3.1).
- **Checking sealed inputs for assembly:** read type fields by 3.5, ignoring fields the tool does not know. Before writing anything, stop and report the reason if the initiating test plan or evidence record, or any sealed object in its input dependency trees, cannot be read or fails a known hard rule of its type.
- **Only simulators and languages in Annex D are assembled.** For a simulator or netlist language that Annex D does not cover, or a way of writing that Annex D says is not supported, the tool stops.
- **File dependencies:**
  - Each file listed in `models` is matched to a file on the machine by the file lines (below); when one cannot be matched, the tool stops. These files are file dependencies of the object that holds the input: of the test plan when a test of the test plan is run, of the evidence record when an evidence record is reproduced.
  - Further files listed in the `dependencies.file` of the test plan or evidence record are matched to files on the machine too, and the tool stops when one cannot be matched. Further files are those not in `models`: for a test plan, those in the `models` of no test of the plan; for an evidence record, those not in its `models`; such as PDK files included by the main model file. They are not included in the simulation. When assembling one test of a test plan, the files listed by the `models` of its other tests need not be matched.
  - Other file dependencies of the dependency tree, such as the device definition files of circuits, do not go into the simulation; the tool lists to the user those not matched, and does not stop.
- **File lines:** file dependencies are matched to files on the machine by the file lines of source lists (5.1). A tool uses the file lines of the workspace list with its includes expanded, counting only the lists that 5.1 allows to hold file lines; 8.1 has an example.
  - What all workspaces of a machine share, such as the paths of a PDK, is written in one local list, which each workspace list includes (8.1).
  - A file line whose `path` is the empty string is not filled in yet: the tool takes it as not matched and lists it to the user; it is not a format error.
- **How file lines are matched:** "stops" below applies only to files that go into the simulation, and to the further files listed by the test plan or evidence record (above); for other file dependencies in the same case, the tool only reports, and does not stop. When an object O needs a file dependency F, only the file lines whose `file` is F are looked at, in three tiers:
  1. lines whose `object` holds O. `object` matches only by the names written in it, without regard to the lineage of O or to other objects;
  2. lines without `object` and with a `sha256` equal to the `sha256` that O writes for F. When O writes no `sha256` for F, this tier is empty;
  3. lines with neither `object` nor `sha256`.

  - When a tier has a match, the later tiers are not looked at. A line whose `object` does not hold O is only for the objects it lists, and does not enter the second or third tier.
  - When a tier has more than one match: in the first and third tiers this is ambiguous, and the tool stops; in the second tier, lines with the same `sha256` have the same content, and the first in the order of expansion (5.1) is used.
  - The file chosen is checked by the `match` and `sha256` that O writes for F (3.3.1); when the line has a `sha256`, the file must agree with it too. When this fails, the tool stops, without looking in the next tier.
  - When no tier has a match, the tool stops, and tells the user to add O to the `object` of a file line, or to add a file line; lines skipped because they have a `sha256` are listed too.
  - When two objects need files of the same name that are not the same thing, this tells them apart: those with a `sha256` each land on their own line in the second tier; those that cannot be told apart so are told apart by `object`.
  - When file dependencies counted as one after merging (3.3.2) are matched to different files on the machine, the tool reports it.
- **Keeping the file lines of the workspace list up to date (informative):** when an object is matched to a file by `object`, the new objects derived from it, the objects it becomes when sealed, the objects frozen from it and new evidence records all have names not in `object`, and are no longer matched. After deriving, sealing, freezing or writing an evidence record, a tool should remind the user that the file lines may need changing. A tool may offer a mode that changes the file lines itself: at sealing, it puts object names in place of draft names in `object`; at freezing, it adds the names of the frozen objects; at writing an evidence record, it adds the name of the record.
  - For example, model files are file dependencies of the test plan. While the test plan is a draft, each change of the design gives the frozen test plan another name; a file line matched only by `object` needs another name added every time.
  - **Recommendation:** model files usually have no `object`; to tell apart different files of the same name, use `sha256`. `object` is kept for the few cases that cannot be told apart otherwise.
- **Listing and checking all that is needed (informative):** a tool should be able to start from an object, list all objects and file dependencies its dependency tree needs, and check whether they can all be found, be matched and agree with their fingerprints, listing every problem instead of stopping at the first. A tool may also write the file dependencies not yet matched as file lines with an empty `path`, for the user to fill in.
- **The run directory:** a tool writes one directory for a run. Assembling does not copy objects: files not rewritten are included directly from the object directories; only the files to be rewritten (below) are written into the run directory. No name at any level of the run directory is an object name or a draft name, so a scan of a library never takes it for an object.
- **Handed to whoever runs the simulation:** the assembling tool should write the inputs of the run as a machine-readable description into the run directory, for the person or tool running the simulation: for example the objects used, the objects frozen, the top file, the simulator and its `flags`, where the results go and in what format, and the content of `conditions.json`. Its format is for the tool to decide. When it holds local paths, the run directory should not go into a public library (5.3).
- **Names of subcircuits:**
  - Scope: the circuits of the dependency tree of the circuit tested, and the testbench. The subcircuits and Verilog-A modules they define all count, modules being treated like subcircuits. Names defined in model files do not count and are not changed; a tool that can read model files may warn of names that clash with them, but changes no file.
  - Whether names clash is judged without regard to case, because SPICE ignores case. Only a name that clashes by this rule is changed, and where it is, its definitions and every instance of it are rewritten, and nothing else: an instance is matched to a definition as the language at that instance matches names, as written in Spectre and Verilog-A, and without regard to case in SPICE, including a section under `simulator lang=spice` (Annex D). A name that is not changed is not rewritten, whatever its case.
  - A name defined by only one object, and not the name of the wrapper subcircuit, stays as it is. Otherwise it is written `<original name>__<first 8 digits of the hash>`, with the hash in the name of the object that defines it; each name that still clashes after this change is written with all 40 digits instead, and the others keep 8; when they still clash, the tool stops, as when two definitions in one object differ only in case. The name of the wrapper subcircuit is the `socket` of the testbench, and is kept for it alone. This rule looks only at the dependency tree and the object names, so the same tree always gives the same names.
  - The instances of the keys of `uses` (chapter 13) in the netlists of circuits are changed to the name in the run of the `subckt` of that circuit. So a key of `uses` may differ from the `subckt` of the circuit below, and a circuit below used by several circuits above may be used under a different key by each.
- **The wrapper subcircuit:** a tool always writes a wrapper subcircuit, named by the `socket` of the testbench, with the ports `p1` to `pN`, N being the number of pins of the interface of the testbench, counted by `width`. It holds only one instance: the `subckt` of the circuit tested (by its name in the run), with the instance name that Annex D gives.
  - When the testbench and the circuit tested have the same interface, the pins are connected one to one in order.
  - When they differ, there must be an adapter (chapter 17); each pin of the circuit tested is connected to the ports of the pin of the testbench that the adapter matches with it, bit by bit for a pin of `width` N.
- **Probes:** probes and the instances of `socket` are only at the top level of the first netlist of the testbench: not in a file it includes, not in its other netlists, and not inside a subcircuit; and the testbench defines no subcircuit named `socket` (14.2). When it is otherwise, the tool stops. In that netlist, each `<instance>.<probe>` (chapter 14) is found by the boundaries of names: `<instance>` is an instance name of `socket`, `<probe>` is a probe name of the testbench, and the characters right before and after are not characters a name can have. Match the instance and probe names using the language at the reference: as written in Spectre and without regard to case in SPICE, including a section under `simulator lang=spice`. Each part must match uniquely. If more than one instance or more than one probe declaration matches, the tool stops and lists the candidates. A matched reference is replaced with the full path of the net: `<instance>`, then the instance name in the wrapper subcircuit, then the net that `probes` of the input gives, with the hierarchy separator that Annex D gives. Before running, the tool checks that each such net is in the circuit tested: a net of its subcircuit, or, for a net further down, the instances down to it and the net. When a net is missing, or the tool cannot tell, it stops: it never runs with a probe that leads nowhere.
- **Files to be rewritten:** the first netlist of the testbench (for the probes, and for Monte Carlo too); the netlist files and Verilog-A files in which a name changes: where a subcircuit or module that is renamed is defined or instantiated, or where an instance of a key of `uses` is changed; and the files that include these, all the way up to the one listed in `files.netlist`. The rewritten files are written into the run directory under `src/<prefix>-<hash>/` (joined by a hyphen, so it is not an object name), at their paths in the object, so the relative paths between rewritten files still work; relative paths to files not rewritten are replaced with the paths of those files in the object directory. The `` `include `` lines of Verilog-A are changed in the same way; one that points to a file not in the object names a header file of the simulator, such as `disciplines.vams` or `constants.vams`, and is left as it is.
- **The entry file** is the only file given to the simulator, named as Annex D says. It holds these, in this order, and nothing else:
  1. the beginning that Annex D asks for;
  2. the models: one line for each item of `models`, in the order of the list, with the absolute path of the local file the file line gives, resolved by the rules of lists (5.1), and with the section where `section` is written;
  3. the netlists of the circuits: the circuit tested first, the others sorted by object name; for each circuit, in the order of its `files.netlist`, each by its absolute path: the file in the object directory, or for a rewritten file its copy in the run directory;
  4. the wrapper subcircuit;
  5. the first netlist of the testbench, its rewritten copy in the run directory, by its absolute path; it includes the others (14.2);
  6. the conditions of this run: each parameter of the testbench, with the value the input gives, or else its default, sorted by the bytes of the names; each option the testbench declares, with the value the input gives, or else its default, sorted by name too; an option with neither a value given nor a default is not written;
  7. the end that Annex D asks for.
  - **Every path of a file in the entry file is absolute:** what a relative path is relative to differs between simulators, and the run directory is not moved once it is written.
  - **A number is written as it is in the YAML,** so `1.0e-6` is written `1.0e-6`; a boolean as `1` or `0`; a string as it is: the author writes it as the simulator wants it.
  - **What is written into a netlist is checked before anything is written,** after combining: every path and every value written into the entry file or a rewritten file, that is a string value of `parameters` or `options`, a `section`, a net of `probes`, the path of a file of `models`, the paths of netlists and of copies in the run directory, and the path of the run directory itself, holds no control character (U+0000 to U+001F, U+007F to U+009F), none of U+2028, U+2029 and U+FEFF, and no double quote `"`, which alone can close the quotes a path is written in; a single quote may stand, as in an expression of SPICE such as `.param vdd='1.8*k'`. The string values of `parameters` and `options`, model `section` names, and `probes` nets may contain no Unicode White_Space character, nor the sequences `//` or `/*`, and may not end with `\`. The tool stops if any such path or value ends with `\`. A backslash elsewhere is written unchanged. When anything cannot be written safely so, the tool stops: a value written into a netlist never starts another statement or closes its quotes.
  - The netlists of the testbench do not declare its parameters, and do not set the options it declares (chapter 14); when they do, the tool stops.
  - When the `subckt` of the circuit tested has parameters without defaults, the tool stops and says which ones (13.2).
- **Running the simulator:** the person or tool running the simulation adds the `flags` of the item for this simulator in `simulators` of the testbench; when there is no such item, no switches are added, and a tool running it tells the user. They add themselves only the switches needed for the simulator to write the results into `<results>` in the format of `analyze.results` (chapter 14). `flags` must not change the format or the place of the results; when a tool running the simulation can see a conflict, it stops. How the command is written is for the person or tool running the simulation; `environment.simulator.command` of the evidence record writes down this command as it was, with its paths relative to the run directory (chapter 16).
- **The results** are written by the person or tool running the simulation in the format of `analyze.results` of the testbench into a directory `<results>`, with `conditions.json`, and then they call the analysis script (chapter 14).
- **A Monte Carlo simulation** (an evidence record of the kind `mc`) is assembled and run as above, with these additions:
  - Each sample is one simulation. With `mode: each`, each sample is run alone, as the first and only sample of its simulation. With `mode: batch`, all samples of this record are run in one simulation, and the results are then split by sample. Sample k is what the first way gives (chapter 16).
  - Mismatch is applied to the block measured only, not to the devices of the testbench.
  - How to make the simulator run it, and how to split the results, is in Annex D. For a simulator that Annex D does not cover, the tool stops.
  - The results of each sample go into a directory `<results>` of their own, under the same file names as for a run without `statistics`. A sample with no results is one whose simulation failed.
  - In each directory, `conditions.json` holds the conditions with `statistics`, and `sample`; the analysis script is called once for each sample, as for any run.
  - Then the person or tool writing the record writes `evidence/samples.csv`, and computes the statistics of `metrics` from it (16.3).
- A tool must not run commands carried by objects on its own, and must not install dependencies that objects list on its own (chapter 11).
- **Implementation (informative):** this standard prescribes only the results: which objects are frozen, and which files assembling writes. How they are reached is for the tool.
  - Computing the name a draft would get if it were sealed now needs only the manifest and the type file changed in memory, and `history.json` generated. Other files are not changed: their hashes can be computed while they are read, keeping only the hash of each file, without reading the design into memory.
  - The files rewritten for renaming are written into the run directory anyway, and can be rewritten line by line; unchanged files are included directly from the object directories.
  - A tool may cache the hashes of files, for example by path, size and modification time, so as not to read unchanged files again; it may also work in steps with temporary files.
  - Freezing copies files (7.1), which takes disk space, not memory.
- **Exporting as a working directory (informative):** a tool may export a dependency tree as a working directory that can be simulated and drawn directly, for example with names changed by the rules above and relative paths replaced with local paths, and bring it back as drafts after changes there. How to export and bring back is for the tool; this standard does not say.

## 8 Workspace list and index

### 8.1 The workspace list

The workspace list is a source list (5.1) in the user's working directory that lists all objects the current design uses, and the local files of its file dependencies. Its default name is `workspace.source.jsonl`.

```text
{"toa": "source/2"}
{"include": "library.source.jsonl", "group": "official", "branch": "main", "sources": [{"git": "https://example.org/toa-lib.git"}, {"local": "../checkouts/toa-lib"}]}
{"include": "library.source.jsonl", "group": "mylib", "sources": [{"local": "../mylib"}]}
{"include": "team/shared.source.jsonl", "group": "team"}
{"object": "ckt_…", "group": "mine/blocks", "sources": [{"local": "blocks/ckt_…"}]}
{"include": "pdk.source.jsonl", "sources": [{"local": "/opt/toa"}]}
{"file": "sky130.lib.spice", "path": "/pdk/sky130A/libs.tech/ngspice/sky130.lib.spice"}
{"file": "models.scs", "object": ["tpl_4c1e9a7b3d5f2e8c0a6b4d2f9e1c3a5b7d9f0e2a"], "path": "/pdk/gf180/models/models.scs"}
```

- **To use a library is to include its library list.** The `sources` of the include line say where the library is: an address others can use too, and where it is checked out on this machine. When there is a local checkout, a tool may walk that library instead of reading its list (the list is a cache, 5.2).
- When the list of a library includes the lists of other libraries (5.2), those libraries come in too. When the address of one of them is the address of a library in the workspace list, the local one is used (7.3).
- It may also include other lists of the working directory, or list objects directly (lines 4 and 5 of the example).
- **Using only one library or directory:** a tool may also let the user give a directory or the address of a library directly, taken as a workspace list that includes only it. The lists read from it are lists of a library, not the user's own: their file lines are dropped, and their hosts are not agreed to (5.1).
- **Which local file stands for each file dependency is written here too:** in file lines (5.1), such as lines 7 and 8 of the example; 7.6 says how they are matched. File lines that all workspaces of a machine share, such as the paths of a PDK, are written in one local list, which each workspace list includes (line 6 of the example).
- **A frozen library is used like this:** an include line whose `include` is the path in a library of the source list beside the frozen library, such as `lib_5d0e7b3a….source.jsonl`. That list lists the frozen library and its whole dependency tree, each with its sources, or, when it would be too large, points with include lines to library lists instead (5.2, chapter 19). Which members a frozen library has is said by its `dependencies.toa`; the list only helps to find addresses. A frozen library may also be listed on an object line; a tool expands it along its `dependencies.toa`, and for where to fetch them looks first at the source list beside it.
- **Scope:** all objects listed once it is expanded form a scope, in which dependencies are looked up by name (3.3).
- **Groups:** the `group` of an include line usually names the library, and the `group` in the library list adds a level (a design, for example); the level of the type is given by the prefix. The user sees levels such as `official/strongarm-comp/circuits/…`, not a flat list of objects.
- **Lists the user wrote and lists others wrote are read the same way.** Tools may treat them differently only when connecting to hosts: the tool of the sample libraries connects without asking to the hosts the user wrote into their own list, and asks before others. This is how that tool does it; this standard does not say (chapter 11).
- A workspace list holds local paths, and should not enter a public library (5.3).

### 8.2 What the index is

- The index is derived data: what is found by reading the libraries a workspace list includes. When lost, it can be built again.
- The library list is what each library hands to an index ready-made. An index may use it directly, but the list is a cache; where trust is needed (a platform taking in objects), it must be checked against the objects themselves.
- The index answers three kinds of question:
  - **Reverse lookup:** who depends on an object (whose `dependencies.toa` lists it); who refers to it (whose `references.toa` lists it); whose `base` it is.
  - **Where and when:** in which libraries, at which paths it is (one library may have several); when the index first saw it.
  - **State:** the notes of each library on it; each library's removal records, `latest` marks, and withdrawn and superseded marks.

### 8.3 Requirements on the index

- **Building an index reads only small files:** listing, searching, filtering and the relations between objects read only the manifest, the type file and `history.json`, together with the sidecar files and the library lists. Other files of an object, such as netlists, scripts and evidence, are fetched when someone wants to see them. This is why type specifications put the information needed for display in the type file (3.5). A library in a local directory has no listing of git, so verifying reads all files of an object to compute its hash (7.4), but only computes the hash, and parses no other file.
- **Provenance:** every fact of an index, such as a dependency, a note or a latest mark, is recorded with the library it came from. This is what a deployment needs when it filters by the libraries a reader may see; how to filter is for the deployment.
- **Evidence records matched to test plans:** an index should match an evidence record, by its inputs as put together, to every test with the same inputs in any test plan, not only to the one it refers to. "The same inputs" here is as in 16.4, except that the simulators are not compared: a test has no simulator. So when a test plan has a new generation, the old records are shown on the new plan too.
- **Only direct relations are stored.** "All descendants of an object" is found at query time by following `base` step by step.
- **`history.json` is recorded in two parts:** from the object, the links that can be followed along `base`, each link's `history` agreeing, form the verified part; what comes after is the declared part. The generation is computed from the length of the history (3.4). An object whose `history` disagrees with the chain of `base` that can be found is marked invalid.
- **When a link is left in its library only as a removal record,** it is checked against the `history` of the removal record. Only the `history` in a verified record (4.2) counts as the verified part; with an unverified one, that part counts only as declared. When an index can find the object, such as in another library that happens to hold it, it compares the record with it (4.2); when the object cannot be found anywhere and the index has not read it before, it writes that it has not verified the record.
- **Reverse lookups and subscriptions use only the verified part.**
- **Objects whose `base` cannot be found are kept in a column of their own:** the nearest ancestor in their `history` that can be found is recorded, marked "declared by the object itself, with a gap". This column is only for people; it is not mixed into the reverse lookups above, and is not used to judge newer versions.
- **Dates:** the index records when it first saw each object, once for each place. A deployment that wants the dates and signatures of commits reads them with git itself, and says that the committers wrote them (6.3). A public platform should also record when it first took in the object, and the verified account.
- **The same files without a declared lineage.** An index should point out an object O that holds a file byte for byte the same as a file of another object P (the file hashes of 2.2 are equal, which the listing gives; where the files were read, their SHA-256 hashes are equal too), when all four conditions below hold. A tool that checks objects on a machine should say the same, within the objects it can find. The hint names the earliest such P and the files; it may list the other objects too, and an index may say on the page of P which later objects hold its files. It is a hint for people: never a reason to judge an object invalid, and not counted among the problems of an object.
  - **P is earlier than O.** An index goes by when it first saw each of the two, within one library too; when that was at the same time, there is no hint. When the library check compares with the previous head (6.4), the objects there count as earlier than those added. Other tools use the dates they have, and say which they went by; when the order cannot be told, there is no hint.
  - **The authors differ.** The two `author` fields (3.2.1) are compared after removing white space at both ends, taking each run of white space inside as one space, and ignoring the case of letters. When only one of the two has an `author`, they differ; when neither has one, there is no hint.
  - **The two are not related.** Neither is in the `base` or the `history` (3.4) of the other, and neither depends on or refers to the other (3.3).
  - **The file is not left out.** These files are not compared:
    - licence texts: files whose names start with `LICENSE` or `COPYING`, and files under a directory `LICENSES/`;
    - `history.json`, which follows from other objects: two objects made from the same `base` have the same `history.json`;
    - very small files, the empty file among them. How small is for the tool; this standard does not say;
    - a file of O that is also in an object of the lineage of O (its `base` and `history`) that can be found: O has declared where it came from, as when two objects are made from the same ancestor;
    - files held by many objects that are not related to each other, or by objects of many different authors, such as templates and common includes. How many is for the tool; this standard does not say.
- **Cross-check hash:** when an index has read all files of an object, it records the cross-check hash of 2.2; when it has not, it marks the object as not yet cross-checked. When one name gives two different cross-check hashes in two places, it raises an alarm.
- **An object that cannot be read is recorded alone; a library that cannot be read is recorded alone.** Everything else goes on as usual.
- **The layout of the index is outside version `0.3`.** It should be split up so that resolving one name reads one small file. A tool that writes an index documents its format as its own, which may change. The formats of a platform's index and records of what it took in are left for later too (Annex C).
- A published index must not hold local paths.

## 9 Types

| Type | Prefix, also its `type` | Type file | What `dependencies.toa` lists | Type specification |
|---|---|---|---|---|
| Interface | `ifc` | `ifc.yaml` | Usually nothing | Chapter 12 |
| Circuit | `ckt` | `ckt.yaml` | The interface it implements; the circuits it uses | Chapter 13 |
| Testbench | `tbn` | `tbn.yaml` | The interface it measures | Chapter 14 |
| Test plan | `tpl` | `tpl.yaml` | The testbenches, circuits tested and adapters it uses | Chapter 15 |
| Evidence record | `evd` | `evd.yaml` | The circuit tested; the testbench; an adapter when one is needed | Chapter 16 |
| Adapter | `adp` | `adp.yaml` | At least the two objects it maps to each other | Chapter 17 |
| Document | `doc` | none | Usually nothing; the objects it is about are listed in `references.toa` | Chapter 18 |
| Frozen library | `lib` | `lib.yaml` | Its members | Chapter 19 |
| Layout | `lay` | `lay.yaml` | The interfaces and circuits its cells correspond to; the layouts and process definitions it uses | Chapter 20 |

- **The prefix is the name of the type:** `type` holds it, and the type file is named after it. The English names in the table are for people only.
- **The prefixes of the types defined by this standard all have three letters.** Types that users define themselves follow 2.1: 2 to 8 characters.
- **The dependencies in the table are only a description.** Fetching dependencies does not look at the type; it only follows `dependencies.toa` (3.3). Which places of a type file name objects, and what types those objects are, is given by the marks of the field definition (below).
- The manifests of all types have the same ten fields (3.2.1).
- **A type specification** says whether the type has a type file and which fields it has, which places name objects, which files the object holds, what the type check checks, and the readable name tools suggest. The specification of each type that has a type file comes with a definition of the fields in JSON Schema, `types/<prefix>.schema.json`, which describes its type file; a type without a type file, such as documents, has none. The definition of the fields is the one source of "which fields there are, which are required and what form their values take"; the text gives the rules that JSON Schema cannot express.
- **Regular expressions.** Both `pattern` and the keys of `patternProperties` match the whole string, from its actual start to its actual end. The table lists all the allowed syntax. Its match results are the same for Unicode scalar strings in ECMAScript Unicode (`u`) mode, Rust `regex` and Python `re` when matched to the whole string. A tool must reject a field definition containing a pattern outside this subset.

  | Part | Allowed syntax |
  |---|---|
  | Anchors | Start with `^` and end with `$`. Between them every `^` and `$` is escaped, except for the negation marker at the start of a character class. |
  | Literal characters outside a class | Any Unicode scalar character except `\ ^ $ . ? * + ( ) [ ] { }` and the vertical bar (U+007C). An unescaped `.` has no wildcard form in this subset. |
  | Escapes | Use a backslash before any character reserved outside a class or before `/`. In a character class, `\-` is also allowed. Use `\uXXXX` with exactly four ASCII hexadecimal digits for a BMP Unicode scalar value. Write supplementary characters directly. |
  | Character classes | Use `[...]` or `[^...]` with one or more single characters, escapes or inclusive ranges such as `a-z`. Range endpoints are single characters or escapes, in ascending scalar order or equal. Within a class, use escapes for literal `[ ] \ ^ $ -`. For adjacent `&&`, `~~` or vertical bars, escape at least one of the pair. A hyphen without an escape only marks a range. |
  | Groups and alternatives | Use ordinary capturing groups `( … )`. Use a vertical bar for alternatives only within a group. |
  | Quantifiers | A literal, escape, character class or group may have one of `*`, `+`, `?`, `{n}`, `{n,}`, `{n,m}`. Counts use ASCII decimal digits with at least one digit each. For `{n,m}`, `n` is at most `m`. |

  For example, `^(a|b)$` matches `a` or `b`. To match any one Unicode scalar, use `[\u0000-􏿿]`. The final range endpoint is the literal U+10FFFF. Use `not` to express negation at the schema level when needed.
- **Numbers.** Only finite values pass `number`. The values `.inf`, `-.inf` and `.nan` fail (3.2.3). An `integer` must be read as an integer by 3.2.3. JSON Schema may count floating-point values such as `1.0` as integers, so apply the YAML rule as well. Numeric values in `const`, `enum`, `minimum`, `maximum`, `exclusiveMinimum`, `exclusiveMaximum` and `multipleOf` use their exact mathematical JSON values. Compare these to the integer or binary64 value read from YAML without first rounding the numbers in the field definition. Nonfinite YAML floats fail `minimum`, `maximum`, `exclusiveMinimum`, `exclusiveMaximum` and `multipleOf` even when `type` is omitted. When a decimal bound is not exactly representable in binary64, the YAML value is still compared at its exact binary64 value. For example, YAML `0.1` is slightly greater than a JSON bound of `0.1`.
- **Marks:** a field definition gives the places of a type file that name objects, and the values to be listed to the user before publishing, by the custom keywords below. JSON Schema allows custom keywords, and validators that do not know them can still use the field definition. A tool with the field definition replaces names and checks by the marks, without knowing the type.

  | Keyword | Where | Meaning |
  |---|---|---|
  | `"toaName": "object"` | a schema that describes a string; in `propertyNames`, the key of the mapping | An object is named here. In a draft it may be a draft name, which sealing and freezing replace by an object name (2.4, 7.1) |
  | `"toaName": "sealed"` | as above | An object is named here, and when sealing it must already be an object: a draft name here stops sealing with an error, is not replaced, and the draft named is not sealed first either (7.1) |
  | `"toaDependency": true` | in the same schema as `toaName` | The object named must also be listed in the `dependencies.toa` of the manifest (3.5) |
  | `"toaPrefix"`: a prefix, or a list of prefixes | in the same schema as `toaName` | The prefix of the object named must be one of them |
  | `"toaSealedManifest": true` | at the root of the field definition | What the manifest of this type names, that is what `dependencies.toa` and `references.toa` hold, must also already be objects when sealing: a draft name there stops sealing with an error, is not replaced, and the draft named is not sealed first either (7.1) |
  | `"toaDisclose": true` | a schema that describes a value | A value to be listed to the user before publishing, such as the sections of models in test plans and evidence records: made public, it tells which PDK is used (5.3, chapter 11). It is no rule, and checks nothing |

  - **Which places:** the type file is evaluated against the field definition by JSON Schema 2020-12. A string value is a place that names objects when a schema with `toaName` applies to it in this evaluation and the value passes that schema; when that schema is in `propertyNames`, the key of the mapping is the place. No other value or key is. Which values a schema applies to follows the evaluation of JSON Schema: every branch of `anyOf` applies, for example, and of `if`, `then` applies when it passes and `else` when it does not. Only whether the value passes the schema with the mark counts, not whether the whole file passes. The test vectors have examples (1.6).
  - **The values marked `toaDisclose`** are found the same way: a schema with `toaDisclose` applies to the value in this evaluation, and the value passes that schema.
  - **Marks that conflict on the same value are a fault of the field definition.** When more than one schema with `toaName` applies to a value or key, and it passes them all, their `toaName`, `toaDependency` and `toaPrefix` must all be the same; two branches of an `anyOf` that both pass, one marked `object` and the other `sealed`, for example, conflict. On a conflict, a tool must not use the field definition, and reports it; sealing stops with an error. The test vectors have this case.
  - **So drafts must pass too:** a schema with `"toaName": "object"` has a `pattern` that accepts both object names and draft names of the same prefix. One with `"toaName": "sealed"` accepts only object names: a draft name there does not pass, and sealing stops with an error.
  - **What `toaName`, `toaDependency`, `toaPrefix` and `toaSealedManifest` say are all hard rules** (3.5): one that fails stops sealing with an error, and can never be let pass. `toaDisclose` is no rule.
  - Apart from `toaSealedManifest`, marks are only for type files. The places of a manifest that name objects are the three fixed ones (2.4, 3.3); `toaSealedManifest` only says that two of them must already be objects when sealing, and adds no place.
- **Type specifications are published with every revision of this standard.** A type specification changes only compatibly (chapter 10), so each prefix has one current specification, which says which versions of the common rules (chapters 2 to 8) it needs.
- **Layouts and open `kind` (`lay`, chapter 20):** layouts use the single registered prefix `lay` rather than format names such as `gds` or `oas`. The root of `lay.yaml` requires only an open `kind` identifier; version `0.3` defines `laylark` (parametric Laylark `0.2` source kept under `src/`, with derived binary layouts left outside the object hash) and `gds` (static GDSII binary layouts). A tool that does not know a `kind` keeps the object as it is, verifies its hash and fetches along `dependencies.toa`.
- **Large external files, locked pointers and unlocked external inputs:** objects must not depend on git's filters (6.1). Small public files may be kept inside the object itself; large or restricted external files, such as external GDSII files referenced by `file` in `lay.yaml` (chapter 20), are listed in `dependencies.file` in one of two explicitly distinguished modes:
  - **Locked external file pointer (default):** the corresponding item in `dependencies.file` gives `sha256` together with the byte `size` in `lay.yaml` (with `md5` optional for Laylark interoperability), fixing the exact bytes of the external file so general tools can verify the manifest without carrying the binary file in the object.
  - **Unlocked external input (NDA exception):** when a non-disclosure agreement forbids publishing even the `sha256` digest, `sha256` may be omitted in `dependencies.file` while `size` is still required in `lay.yaml`. In this mode the object name does not fix the bytes of the external file and gives no byte-for-byte reproducibility guarantee across environments; tools warn at check time and record the input as unlocked when assembling (chapter 20).
- **Transitive dependencies of external files:** when any TOA object depends on an external file through `dependencies.file`, even a `sha256` lock on that file fixes only that file's own bytes and cannot automatically fix secondary files that the external file itself loads or includes. Objects meant for public sharing should therefore either use TOA objects throughout, ensure that external files have no secondary dependencies, or list every secondary file with its fingerprint in `dependencies.file` as well (3.3.1); every secondary file explicitly listed in `dependencies.file` is reverse-checked against the physical bytes actually loaded or included when assembling (chapter 20).
- **Adding a type** means writing a type specification and registering one row in this table. Registering keeps prefixes from being used twice; for a type that is not registered, tools all the same check that `type` equals the prefix, check how the type file is written, and fetch dependencies along `dependencies.toa`. Chapters 2 to 8 need no change.
- **Units (recommendation):** for the units in type files, such as the `unit` of the metrics and parameters of a testbench, the SI units of the table below are recommended, without SI prefixes; numbers in files are written in scientific notation, such as `7.0e-11` seconds, not 70 ps. SI prefixes and engineering notation are a matter of display. Units not in the table may be used too; tools only give a hint, not an error.

  | Quantity | Unit |
  |---|---|
  | Voltage | `V` |
  | Current | `A` |
  | Time | `s` |
  | Frequency | `Hz` |
  | Resistance | `Ohm` |
  | Capacitance | `F` |
  | Inductance | `H` |
  | Power | `W` |
  | Energy | `J` |
  | Charge | `C` |
  | Temperature | `degC` (the temperature option of simulators is in degrees Celsius) |
  | Angle | `deg` |
  | Gain, ratio and other quantities without dimension | `1` |
  | Decibel | `dB` |
  | Voltage noise spectral density | `V/sqrt(Hz)` |
  | Digital code | `LSB` |
  | Number of bits | `bit` |
  | Percentage | `%` |
  | Decibels relative to the carrier | `dBc` |
  | Decibels relative to 1 mW | `dBm` |
  | Absolute temperature | `K` |

- **Words that are never registered as prefixes:**
  - the names of devices on Windows: `con`, `prn`, `aux`, `nul`, `com0` to `com9`, `lpt0` to `lpt9`;
  - the words YAML may read as something other than a string: `y`, `n`, `yes`, `no`, `on`, `off`, `true`, `false`, `null`;
  - words of TOA itself: `toa` (its type file would be called `toa.yaml`, the name of the manifest), `new`, `draft`, `seal`, `check`, `verify`, `fetch`, `index`, `note`, `source`, `lock`, `library`, `latest`, `removed`, `removal`, and the names of the fields of manifests and type files that are not named after a prefix, such as `type`, `name`, `base`, `files`, `uses`, `configs`, `tests` and `process`;
  - names of file formats: `lef`, `def`, `gds`, `oas`, `spef`, `sdc`, `upf`;
  - words that mean something else elsewhere: `cell`, `view`, `module`, `entity`, `component`, `model`, `net`, `mod`;
  - names that this standard and its drafts have used for types: `ip`, `imp`, `ver`, `tb`.
- **Prefixes starting with `x`** are left for private and experimental types. They are never registered.

## 10 Versions and evolution

- **The version of a type specification is not written in objects.** The specification of a type changes only compatibly: it adds fields that may be left out, and allows more values. An incompatible change takes a new prefix, which is a new type; objects of the old prefix stay valid, and tools must keep reading them.
- **The common rules (chapters 2 to 8) follow the version of this standard.**
  - During `0.x` they may change, and a change may make existing sample objects invalid; the frozen core below excepted.
  - From `1.0` on, an object or library that is valid must not become invalid by a revision of this standard: limits are only raised, reserved names are not added to, and the forms that must be quoted are not added to.
- **The core of the manifest is frozen from `0.2` on: it is only added to, never changed.** What is frozen: object names and hashes (chapter 2); well-formed object trees (3.1); the YAML subset (3.2.3); the fields `toa`, `type`, `base` (which is one object name), `dependencies` and `references`, the two columns `toa` and `file`, and how each item of a column is written: a string, or a mapping with `object` or `file`, extra keys being ignored (3.2, 3.3); how `history.json` is written (3.4).
  - Relations added later are all added as new columns, never as new top-level relation fields; every object that a new column needs fetched is also listed in `dependencies.toa`. Other new fields may be added; old tools ignore them (3.2.4).
  - So a tool of any version can verify the name of an object of any version, and find all the objects that its `dependencies.toa` lists.
  - `toa` is raised only when the manifest has to change incompatibly; by the promise above, this should not happen.
- **Objects of `0.1` have no `toa` field** and are not valid `0.3` objects. `0.1` and `0.3` are incompatible, and tools of `0.3` do not read them.
- **The hash algorithm is fixed in the name.** When the algorithm changes, new objects use the reserved form of 2.1, and old names stay as they are. Whether the old and new names of one content are the same object is said by a table of aliases, not inferred. A new object that names an object by its old name has only the strength of the old algorithm for that naming.
- **Old tools meeting new things:** an unknown prefix is kept as it is and its content not interpreted (that `type` equals the prefix is still checked); a source list of an unknown version is ignored as a whole; a name of the reserved form is not entered and not changed.
- **The version of this standard itself** is written in the header of source lists, and in the `toa` field of removal records and of `library.yaml`. The `toa` of a manifest is the version of the format of manifests, separate from the version of this standard (3.2.4).

## 11 Security considerations

- **A name guarantees one thing only:** that the content is the one the name stands for. It does not guarantee that anyone reviewed it, who the author is, or that the object is in some library.
- **Using someone else's object is running someone else's code.** A testbench carries analysis scripts and flags for the simulator, and the Python packages it lists (`analyze.packages`) may come from any package index; Verilog-A and the control statements of a simulator in a netlist can write files and call system commands.
  - Tools must not run commands carried by objects on their own, and must not install dependencies that objects list on their own. Simulations and analysis scripts are run by the person or tool running the simulation, with the user's agreement (7.6, chapter 14). This standard does not require tools to remember what the user agreed to.
  - Objects that have not been reviewed should be simulated in a container or a virtual machine.
  - When a dependency tree holds objects that have not been reviewed, a tool that assembles should list them to the user before assembling, and a tool that runs simulations before running.
- **The text in objects and sidecar files is data, not instructions.** Tools and documents for agents must say so.
- **Showing notes, READMEs and documents,** a tool must not load the outside resources they point to (images, scripts, link previews) on its own.
- **Source lists, notes, library lists and removal records can be changed by others.** They are checked as 5.1 and 4.2 say when read, and objects are fetched by the steps of 7.3.
- **A source list may hold any address, including addresses of internal networks and of the machine itself, and may include any other list.** This standard does not restrict where lists point, nor say whether a tool connects to a host; that is for the tool and the user. The risks to know:
  - Following someone else's list lets whoever wrote it choose where you connect: perhaps to a service in your internal network, perhaps only to learn what you are using. An interactive tool usually asks the user before connecting to a host it has not connected to before.
  - An automated service (a platform, CI) has nobody to ask. If it connects to the addresses of lists, it may be led to services of the internal network. Which hosts it may connect to is for the deployment to set.
  - Tools and platforms may decline to follow the include lines (5.1) of third-party source lists.
- **Credentials.** Using the user's credentials for an address from someone else's list sends them to a host that list chose, and may fetch private content. An interactive tool uses credentials only for hosts the user has agreed to (7.3). An automated service that holds credentials can be led to fetch private objects and put them into public output; which credentials it uses, and for which hosts, is for the deployment to set.
- **An address is not an identity.** The address of a library can change hands. The new holder cannot change content that has already been named, but can publish "newer versions" and change notes.
- **Depending on objects of other libraries,** a library should copy them into itself or a mirror (the names stay the same), rather than keep only an address.
- **Evidence of time.** An object holds no date, and the date of a commit is written by the committer and can be set back. That an object existed by some day can only be shown by others:
  - **Archives.** The hash in an object name is the identifier that Software Heritage gives the same directory: `swh:1:dir:<hash>`. For a directory that holds only regular files of the mode `100644` and directories of the mode `40000`, as an object does (3.1), clause 5 of version 1.2 of the SWHID specification computes the value of 2.2. Once a library is public and archived, the archive's record of the directory, with the date it was taken in, shows that the object existed by then. An author may ask the archive to take a repository in.
  - **Timestamps.** A proof in the stamps directory (4.3) shows that the object name existed at the time it gives, as far as the service that made it is trusted.
  - **Signed commits** (6.3) show who put an object into a library, not when.
  - None of these shows who made an object, or who has the right to be named its author. TOA gives evidence: the `author` of the manifest (3.2.1), the lineage (3.4), signatures and dates. People weigh it; this standard decides nothing about it.
- **SHA-1:** at considerable cost, the author of an object can make two objects with the same name and different content. Git detects this when transferring. An index records the cross-check hash when it reads the files of an object (2.2, 8.3), and raises an alarm when one name has different cross-check hashes in different places.
- **What leaks when private and public libraries are used together:**
  - `history.json` carries the names of all internal ancestors. It is part of the object and cannot be removed.
  - `dependencies` and `references` carry the names of the internal objects they name; the file names, `match` and `sha256` of `dependencies.file` carry which PDK files are used; test plans and evidence records also carry the names of model files and of sections, and circuits carry the names of device definition files. These are part of the object and cannot be removed either.
  - Source lists carry addresses; the user name in an `ssh` address may be a personal account.
  - `label`, `base`, `dependencies` and `license` in source lists are cached content. That is why an object without a public source keeps only its name at publication (5.3).
  - Before an internal object is made public, the tool that tidies before publishing (5.3, 7.2) must list these by 5.3, including the `file`, `match` and `sha256` of `dependencies.file`, and the values of type files marked `toaDisclose` (chapter 9).
- **Symbolic links:** none anywhere in a library (6.1). Before checking out a library that has not been checked, look at its listing (7.3).
- **Parsing:** reading any file or listing has limits of size and depth, and the size is looked at before reading. An error in one object, sidecar file or library affects only that one.
- **Every argument handed to git** (address, commit, branch name, path) must not be readable as an option: it is first checked by the syntax of this standard, then placed after `--`, or confirmed not to start with a hyphen.

## 12 Type specification `ifc`: interface

An interface says what a module is: its name, what it does and its pins, like the header of a subcircuit. It has no process and no metrics: those belong to its circuits, testbenches and test plans. The prefix is `ifc`.

### 12.1 The manifest

- **Usually no dependencies:** an interface usually depends on no object, and has no file dependencies either.
- `base` names its previous version, such as a newer version whose pins changed (12.3).

### 12.2 The type file `ifc.yaml`

| Field | Requirement | Value | Meaning |
|---|---|---|---|
| `module` | must | `[a-z][a-z0-9]*(-[a-z0-9]+)*` | The name of the module, such as `strongarm-comp`. It need not be unique: two interfaces may have the same one. Its symbol package is called `<module>-sym` |
| `pins` | must | a list of one or more pins | Its pins, in the order of the subcircuit's ports |

Each pin:

| Field | Requirement | Value | Meaning |
|---|---|---|---|
| `name` | must | `[a-zA-Z][a-zA-Z0-9_]*` | The name of the port. It is the name of the pin, not of an object |
| `kind` | may | `analog`, `digital`, `supply` or `ground` | What the pin carries. A pin without it is drawn as an ordinary signal |
| `direction` | may | `in`, `out` or `inout` | Its direction |
| `width` | may | an integer from 1 | The width of a bus; 1 when not written (below) |
| `description` | may | a string | What it is for |

- **A bus:** a pin of `width` N stands for N ports of the subcircuit that follow each other, in the order of the netlist. This standard does not say what the ports are called in a netlist, such as `LSB<5>` or `LSB_5`, nor which bit each is: tools match pins and ports by position, never by name. A tool that exports an interface should write a bus as one pin with `width`, not as one pin per bit.
- **Probes are not in the interface.** A testbench defines the probes it observes (chapter 14); which net of a circuit each is connected to, test plans and evidence records say (chapters 15 and 16).

### 12.3 Files

| File | Requirement | Content |
|---|---|---|
| `toa.yaml` | must | The manifest |
| `ifc.yaml` | must | The type file |
| `history.json` | when `base` is written | Its lineage, written by sealing (3.4) |
| `symbol.rnl` | should | The symbol of this interface in RNL `0.4`: a package named `<module>-sym` that draws the module; the netlists that use it apply it to their subcircuits. Circuits and testbenches that draw this module use this package rather than a copy of it |
| `README.md` | may | More about the interface, for people |
| `LICENSE…` | when `license` has a `LicenseRef-` | The text of the licence (3.2.2) |

- Besides these, an interface holds no other files. Models, netlists and longer texts belong in circuits, testbenches and documents.
- **Which package draws a subcircuit is decided by which object is named, not by the name of the package.** In a circuit, the subcircuit it defines is drawn with the `symbol.rnl` of the interface named by the `ifc` of its `ckt.yaml`, and each subcircuit in `uses` with that of the interface named by the `ifc` of that circuit; in a testbench, the module measured is drawn with that of the interface named by the `ifc` of `tbn.yaml`. A tool gives these files to RNL as the packages of those names. The name of the package cannot hold the object name, because a file cannot hold the hash of its own object (3.2.1). It is the same with an adapter: the block measured in a testbench is drawn with the symbol of the testbench's interface, and the circuit with the symbol of its own interface; when the two packages share a name, a tool gives only the one to be drawn each time.
- **Two interfaces may have the same `module`** (above), and then their packages share a name too. A tool gives only the package to be drawn each time (above), so the shared name never draws the wrong one, and makes no object invalid.
- **The symbol goes with the interface.** A changed symbol is a new interface, and the circuits that depend on the old interface do not change with it. So the symbol should be drawn before the interface is sealed. To change it later all the same, make a new interface whose `base` is the old one; a library may mark it `latest` (5.2), and the authors of circuits follow it one by one if they wish (7.5). When the pins of the old and new interfaces can be matched, an adapter may be written (chapter 17), so that the testbenches of the old interface can also measure the new circuits.

### 12.4 Type check

1. `ifc.yaml` keeps the rules of 12.2.
2. The names of pins are unique, compared without regard to case.
3. **The terminals of the symbol:** when `symbol.rnl` is present, the terminals of its `@PIN`s match the pins. Terminals that go to the same port, by the same name compared without regard to case or by the same position, are one terminal drawn in several places; this is allowed, as schematics often draw a supply or ground pin more than once.

   For example, a supply pin `VDD` drawn in two places is written as two `@PIN`s with `terminal="VDD"`, and keeps this item.

   Terminals are written as in RNL `0.4` (its sections `9.2.4` and `11.3`): `terminal=` is a name, a number, or an array of them; a name goes to the port of the subcircuit with that name, a number to the port at that position, counted from 1. The positions of the pins are counted in the order of `pins`, a pin of width N taking N of them. What the bits of a bus are called is up to the subcircuit of the circuit (12.2), so only their number is checked here; whether the names are right is checked on the side of the circuit (13.4). A tool that can read RNL checks this item.

   When the `terminal=` of a `@PIN` is an array, each terminal in it is matched on its own: one whose name matches a pin of width 1 is that pin's terminal; a number is matched by position; the rest are matched to buses by their number. So arrays are not for buses only. For example, a bundled pin of Virtuoso, one `@PIN` that joins several signals of different names, written `terminal=["EN", "RST", "DIN"]`, stands for three pins of width 1, `EN`, `RST` and `DIN`, and keeps this item.

   The terminals of all the `@PIN`s of the symbol, those in arrays included, are first made one set, each port counted once (above); then a pin of width 1 needs its terminal in the set, and the buses together need as many of the other terminals as they have bits, a terminal written as a position going to the bit at that position. Every terminal must be matched to a port. So one array may hold the bits of several buses, and the bits of one bus may be in several arrays. A record `@PIN` is followed by its bracket with no space between, as RNL writes it: `@PIN (` is not read as a pin.
4. The object holds only the files listed in 12.3 (3.5).

- A correction to the text of an interface is a note (4.1), not a new interface. A new interface is made only when its pins or its symbol change.

- **Hard rules:** items 1 and 2; one that fails stops sealing with an error, and can never be let pass (3.5). The fields and the forms of the values of item 1 are written in the field definition, the rest in the text of 12.2; item 2 is written in this section.
- **Content checks:** items 3 and 4, an error by default, let pass when sealing is forced (3.5).

`ifc.yaml` has no places that name objects, so its field definition has no marks.

### 12.5 Readable name

Tools suggest `<module>`, such as `strongarm-comp` (6.2).

### 12.6 Example

`toa.yaml`:

```yaml
toa: 1
type: ifc
license: MIT
title: StrongARM latched comparator
description: Clocked comparator with a regenerative latch; output valid in the evaluation phase.
```

`ifc.yaml`:

```yaml
module: strongarm-comp
pins:
- {name: inp, kind: analog, direction: in}
- {name: inn, kind: analog, direction: in}
- {name: clk, kind: digital, direction: in}
- {name: outp, kind: digital, direction: out}
- {name: outn, kind: digital, direction: out}
- {name: vdd, kind: supply}
- {name: vss, kind: ground}
```

## 13 Type specification `ckt`: circuit

A circuit is one version of a design of an interface: a netlist with the files it needs. It holds only the design itself: under what conditions it is tested, and what the metrics must reach, are written in test plans (chapter 15). The prefix is `ckt`.

### 13.1 The manifest

- **`dependencies.toa`** lists the interface it implements, and every circuit used in `uses`.
- **`dependencies.file`** lists device definition files: files that give the names and terminals of the cells it uses from libraries left out of export (a PDK is one); for example, a file of empty subcircuits written by an export tool from the symbols, a CDL file for LVS, or the main model file. They serve only to check the cells in the netlist and to draw schematics, and never enter a simulation; the model files used in simulation are written in test plans and evidence records (chapters 15 and 16). **Recommendation:** the export tool generates device definition files from the PDK and the other libraries left out of export, with a fingerprint.
  - **Libraries left out of export:** which libraries are left out of export is the user's choice. A PDK is such a library, and a library of Verilog-A that comes from a vendor may be one too. A circuit that uses cells of these libraries lists device definition files as in the item above. Leaving a library out is the user's choice: tools do not judge licences, and do nothing about them.
  - A circuit that uses only ideal elements or Verilog-A of its own, or only composes other circuits, lists none. One that uses Verilog-A cells of a library left out of export lists device definition files all the same.
  - **The content of the cells (informative):** what the cells of a library left out of export really hold, such as Verilog-A code, is needed only in simulation. Like the model files of a PDK, it is written in the `models` of test plans, and a file line matches it to the local file (7.6); `.va` files count as Verilog-A by their extension, are included by `ahdl_include`, and have no section; for a simulator that does not support Verilog-A, the tool stops (Annex D).
- **`base`** names the previous version of this design. A port to another process, or a variant made only for one simulation, such as one with an ideal model in place of a submodule, writes no `base`, and lists the original circuit in `references` instead (3.4): it starts a series of its own, and is never taken for a newer version of the original circuit.

### 13.2 The type file `ckt.yaml`

| Field | Requirement | Value | Meaning |
|---|---|---|---|
| `ifc` | must | an object name with the prefix `ifc` | The interface it implements |
| `subckt` | must | `[A-Za-z_][A-Za-z0-9_]*` | Which subcircuit in the files of `files.netlist` is this module; for a Verilog-A module, the name of that module. Its ports are the pins of the interface, in the order of the pins, a pin of `width` N taking N ports |
| `form` | must | `[a-z][a-z0-9_-]*` | How this circuit itself is written (below) |
| `files` | must | `{netlist}` | `netlist`: a list of netlist files and Verilog-A files, at least one, as paths within the object, separated by `/`. When a run is assembled, they are included in this order |
| `uses` | may | a mapping from subcircuit names to object names with the prefix `ckt` | Subcircuits that the netlist instantiates and that other circuits define (below) |
| `process` | may | a string | The name of the process, such as `sky130`, for people only (below) |

- **`form`** is judged by the content of this circuit's own files, not by what it uses:
  - `ideal`: a model built from ideal elements;
  - `va`: a behavioural model in Verilog-A;
  - `transistor`: a circuit of transistors, even when it uses other circuits as well;
  - `passive`: only passive devices of a process, such as a resistor string or a capacitor array;
  - `gates`: a gate-level netlist, only instances of the standard cells of a process;
  - `composition`: only instances of other modules and the wires between them, no devices and no model code;
  - `mixed`: several of the above in this level itself.

  Other values may be used; tools that do not know a value show it as it is.
- **`files.netlist`** lists the files that are included directly when a run is assembled: netlist files and Verilog-A files. Verilog-A is treated like a netlist: it may be listed directly, or included by a netlist with `ahdl_include`. Other files, such as included netlists and RNL packages, are included by the listed files through relative paths and not listed again: their extensions and the include statements tell what they are. Which languages can be run is said in Annex D.
- **Verilog and SystemVerilog are not part of `0.3`:** `.v` and `.sv` files are not among the files a circuit holds; for an object that holds them, sealing gives an error by default (3.5, 13.3, Annex D.1).
- **The top level of a netlist file should hold only definitions:** definitions of subcircuits; includes of files in this object; switches of language; comments. Instances, sources, analyses, options, parameters and models should all be inside subcircuits, or not in the circuit at all. Then, when a run is assembled, including a circuit adds only definitions, never more circuitry or settings. The top level of a Verilog-A file should likewise hold only modules and other definitions. For a file that does not keep this, the type check only warns, and does not stop sealing (item 4 of 13.4).
- **The parameters in a netlist:** when a circuit is the circuit tested, every parameter of its subcircuit must have a default, since when a run is assembled no values are given to the parameters of the circuit tested (7.6). A subcircuit that is only used by other circuits may have parameters without defaults, given values by the instances above it. Sealing does not check this; a tool may tell the user which circuits therefore cannot be tested directly. On export from Maestro, design variables that are given values from outside are fixed as numbers.
- **`uses`:** the key is the name of a subcircuit instantiated in this netlist, and the value is the circuit that defines it. The key need not equal the `subckt` of that circuit: when assembling, the tool changes the instances of this key to the name that the lower subcircuit has in the run (7.6).
- **`process`** is only for display, and tools never match by it: which files are used is said by `dependencies.file` and their fingerprints. It should be written when `form` is `transistor`, `passive` or `gates`, or `mixed` with devices of a process.
- **Places that name objects:** `ifc`, and every value of `uses`. The field definition gives these places by marks, with their prefixes, and that they must all be listed in `dependencies.toa` (chapter 9).
- **Changing a submodule** gives a new circuit at every level above it (7.5).
- **`description`** (3.2.1) says what this design is.

### 13.3 Files

| File | Requirement | Content |
|---|---|---|
| `toa.yaml` | must | The manifest |
| `ckt.yaml` | must | The type file |
| `history.json` | when `base` is written | Its lineage (3.4) |
| the files listed in `files.netlist`, and the files they include or refer to by relative paths, such as included netlists, Verilog-A files and their header files, and RNL packages | must | The design |
| `README.md` | should | What the design is, how it was made, what is known of it |
| `LICENSE…` | when `license` has a `LicenseRef-` | The text of the licence (3.2.2) |

- `.v` and `.sv` files are not counted in the table above, even when included (Annex D.1).

- A file may start with a comment line holding a licence header, `SPDX-License-Identifier: <expression>`. When it does, the object must write `license`, and every licence of the header must be one named in `license`. This is a content check (3.5).

### 13.4 Type check

1. `ckt.yaml` keeps the rules of 13.2; every file in `files.netlist` is in the object, and no path is listed twice.
2. **`ckt.yaml` agrees with the dependencies** (3.5): `ifc` and every value of `uses` are in `dependencies.toa`; `ifc` has the prefix `ifc`, so it is an interface; every value of `uses` has the prefix `ckt`, so it is a circuit. All of this item is written as marks in the field definition (13.2).
3. **How netlists and Verilog-A are written:**
   - they hold no model files of a process and no model cards: no `.model` blocks with parameters of a process;
   - they include no library of a process, and no device definition file: the tool supplies these from the dependencies;
   - every `include`, `.include`, `.lib`, `ahdl_include` and Verilog-A `` `include `` names a relative path that stays within the object, without `..`, absolute paths or environment variables: so they point neither to file dependencies nor to other objects (3.3). `.lib` has a meaning only for testbenches: the top level of a circuit should not hold it (item 4). A Verilog-A `` `include `` that points to a file not in the object is of a header file that comes with the simulator, such as `disciplines.vams`, and does not break this rule;
   - they hold no local paths, host names, user names or strings shaped like keys;
   - the type of a device that drawing needs is written in an `@DEVICE` of the RNL header record, such as `@DEVICE(model=…, terminals=…, type=…)`; no `.model` is written for drawing, not even one without parameters such as `.model nch nmos`;
   - whether a `.model`, or a `model` of Spectre, breaks this item is judged where the tool can tell: one with the parameters of a process does, and one for an ideal element inside a subcircuit, without parameters, does not, such as `model sw0 switch` (item 4). Where the tool cannot tell, it tells the user, as 3.5 says of what a tool cannot check, and gives no error.
4. **The top level should hold only definitions (warning only):** the statements at the top level of the netlist files listed in `files.netlist`, and of the netlist files they include, should only be:
   - definitions of subcircuits: `subckt` or `inline subckt` to `ends` in Spectre, `.subckt` to `.ends` in SPICE;
   - includes of files in this object: `include`, `.include`, `ahdl_include`;
   - switches of language: `simulator lang=…`;
   - comments and blank lines.

   Instances, sources, analyses, options, `parameters` and `.param`, `.model` and Spectre's `model`, `global` and `.global`, and any other statements should not be at the top level. The `.model` of an ideal element goes inside a subcircuit. The top level of a Verilog-A file should hold only the definitions `module` to `endmodule`, `nature` and `discipline`, compiler directives such as `` `include `` and macros, and comments. A tool looks only at the keyword at the start of each statement at the top level, and does not parse the rest of the statement; a continuation line counts as part of its statement. For what does not keep this, the tool warns, listing the statements, and does not stop sealing.
5. **Subcircuits:** when the tool can read the netlists, `subckt` is defined in the files of `files.netlist` (it may be a Verilog-A module among them), with as many ports as the interface has pins, counting `width`; every key of `uses` is instantiated in the netlist, and not defined in this object.
6. **Everything used comes from somewhere:** when the tool can read the netlists, every subcircuit instantiated in them is a subcircuit or Verilog-A module defined in this object, a key of `uses`, or a cell defined by `.subckt` or `.model` in a device definition file. When the tool cannot read the device definition files, it lists the remaining names to the user. When `form` is `transistor`, `passive` or `gates`, or `mixed` with devices of a process, and there is no file dependency, it warns.
7. The object holds only the files listed in 13.3 (3.5); `.v` and `.sv` files are not counted.
8. A tool that can read RNL checks the netlists with it.
9. **The terminal names of the symbol are ports (warning only):** when the interface named by `ifc` has a `symbol.rnl`, and the tool can find it and read the netlists, every terminal of the symbol written as a name should be a port of the `subckt`, compared without regard to case; terminals written as numbers are not counted. For what does not keep this, the tool warns, listing the terminals, and does not stop sealing.

- **Hard rules:** items 1 and 2; one that fails stops sealing with an error, and can never be let pass (3.5). Item 2 and the fields of item 1 are written in the field definition, the rest of item 1 in the text of 13.2 and in this section.
- **Content checks:** items 3, 5, 6, 7 and 8, and the licence header of 13.3, an error by default, let pass when sealing is forced (3.5).
- Items 4 and 9 give warnings only.
- **Case:** whether names clash, of subcircuits, of Verilog-A modules and keys of `uses`, is judged without regard to case, as assembling does (7.6): when two definitions in one object differ only in case, a warning is given, since when a run is assembled they collide and the tool stops. Which definition an instance refers to, and whether a key of `uses` is instantiated, is judged as the language at the instance matches names (7.6): as written in Spectre and Verilog-A, and without regard to case in SPICE, including in a section under `simulator lang=spice`. So with a key `stage` of `uses`, a Spectre netlist that writes `x2 (m z vdd vss) Stage` does not instantiate it, and `Stage` must come from somewhere else (item 6).
- A subcircuit with the same name as one of another circuit is no error: when a run is assembled, it is renamed by the rules of 7.6.

### 13.5 Readable name

Tools suggest `<module>/<short name>.g<generation>`, such as `strongarm-comp/wrap-lee.g2` (6.2). `<module>` is the `module` of the interface named by `ifc`; when that interface cannot be found, the object name in `ifc` stands for it. The short name is asked of the user; for the generation see 3.4.

### 13.6 Example

A circuit of transistors that depends on a device definition file. `toa.yaml`:

```yaml
toa: 1
type: ckt
license: CERN-OHL-P-2.0
title: Lee's dynamic latch comparator in SKY130
dependencies:
  toa:
  - ifc_6c2f0e9a8b7d6c5e4f3a2b1c0d9e8f7a6b5c4d3e
  file:
  - {file: sky130_fd_pr.devices.spice, match: ['SKY130 device definitions 0.0.4']}
```

`ckt.yaml`:

```yaml
ifc: ifc_6c2f0e9a8b7d6c5e4f3a2b1c0d9e8f7a6b5c4d3e
subckt: dyn_latch_cmp
form: transistor
process: sky130
files:
  netlist: [dyn_latch_cmp.spice]
```

Another circuit, composed from it, with no file dependencies. Its name is `ckt_1ec6249c0d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a`, and the circuit above is `ckt_f1ede73af6ba50ae0621e34b2b6f6b946dbf1ff1`. Its netlist instantiates the latch with the subcircuit name `latch`, and the instance name is `latch` too; when a run is assembled, the subcircuit name is changed to the name the lower one has in the run (7.6). `toa.yaml`:

```yaml
toa: 1
type: ckt
license: CERN-OHL-P-2.0
author: Alice Zhang
title: StrongARM comparator built from Lee's dynamic latch
base: ckt_cd15342bb4ed1cc1137937195f7cf3c3b8b03af5
dependencies:
  toa:
  - ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5
  - ckt_f1ede73af6ba50ae0621e34b2b6f6b946dbf1ff1
```

`ckt.yaml`:

```yaml
ifc: ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5
subckt: strongarm_lee
form: composition
uses:
  latch: ckt_f1ede73af6ba50ae0621e34b2b6f6b946dbf1ff1
files:
  netlist: [strongarm_comp.scs]
```

## 14 Type specification `tbn`: testbench

A testbench is one version of a way of measuring an interface: a netlist, the flags added when it runs, and an analysis script that turns the results into metrics. It is independent of processes: in which process and under what conditions it is run, and what the metrics must reach, are written in test plans (chapter 15). Anyone may write testbenches for any interface, and an interface may have many. The prefix is `tbn`.

### 14.1 The manifest

- **`dependencies.toa`** lists the interface it measures.
- **`dependencies.file`** is usually not written. The standard does not stop a testbench from holding things that depend on a process, such as a load made of devices of a process; it then lists device definition files as a circuit does (chapter 13).
- `base` names its previous version.

### 14.2 The type file `tbn.yaml`

| Field | Requirement | Value | Meaning |
|---|---|---|---|
| `ifc` | must | an object name with the prefix `ifc` | The interface it measures |
| `socket` | must | `[A-Za-z_][A-Za-z0-9_]*` | The name of the subcircuit that its netlist uses for the block measured (below) |
| `probes` | may | a list of `{name, description}` | Nodes inside the block measured that it observes (below) |
| `files` | must | `{netlist}` | `netlist`: a list of netlist files, at least one, the first being the one that is run; the others are files it includes, directly or through other files |
| `analyze` | must | a mapping | The analysis script: `entry`, `python` (the versions of Python it needs, such as `'>=3.10'`) and `results` (below) must be written; `packages` (a file listing the Python packages it needs, each with an exact version) may be |
| `metrics` | must | a list of one or more metrics | What it measures (below) |
| `parameters` | may | a mapping from names, each `[A-Za-z_][A-Za-z0-9_]*`, to `{unit, description, default}` | The parameters that the testbench's own netlist uses, such as the amplitude of a stimulus, a load or the supply; not those of the circuit tested. `description` must be written; `unit` and `default` may be left out (below) |
| `options` | may | a mapping from names, each `[a-z][a-z0-9_]*`, to `{description, default}` | Options of the simulator that may be given values from outside, such as `temp` (below). `description` must be written; `default` may be left out |
| `simulators` | may | a list of `{name, version, flags}`, `version` and `flags` being optional | Simulators the author has run it with, and the flags to add when running (below) |

Each metric:

| Field | Requirement | Value | Meaning |
|---|---|---|---|
| `id` | must | `[a-zA-Z][a-zA-Z0-9_]*` | Its name, such as `offset` |
| `unit` | must | a string | Its unit; the table of chapter 9 is recommended |
| `better` | must | `lower`, `higher` or `none` | Which way is better |
| `tolerance` | must | `{abs}`, `{rel}` or both, numbers | How far apart two results may be and still agree (below) |
| `description` | may | a string | How it is measured |

- **The block measured.** The first netlist instantiates the block measured at its top level as a subcircuit named `socket`, and no netlist of the testbench defines it itself or instantiates it elsewhere (7.6). `socket` is the name of a subcircuit, not of an instance: for example, with `socket: strongarm_comp`, the netlist writes `I0 (inp inn clk outp outn vdd vss) strongarm_comp`, and the instance name is `I0`. Its ports are the pins of the interface, in the order of the pins, a pin of `width` N taking N ports. When assembling, the tool writes a wrapper subcircuit named `socket` that connects the circuit tested into it (7.6). The name is not `dut`, because in an evidence record that is an object name.
- **Probes** are nodes inside the block measured that the testbench observes, such as the two nodes of a latch. `name` is written like the `id` of a metric, and `description` must be written, saying what the node is. In the netlist a probe is written as `<instance>.<probe>`, where `<instance>` is an instance of `socket`, such as `I0.latch_p`; besides the probes, the netlist names nothing inside the block measured. The language at the reference decides how names are matched. In Spectre case must match exactly. In SPICE, including under `simulator lang=spice`, case is ignored. If more than one probe declaration matches, assembly stops and reports the ambiguity (7.6). Which net of a circuit a probe is connected to, test plans and evidence records say (chapters 15 and 16); when assembling, the tool puts the full path of that net in place of the probe (7.6). So the testbench measures every circuit of the interface without change, whatever the circuit calls its nets.
- **`analyze.results`** is the format of the results the analysis script reads: `psfascii` (PSF ASCII, a directory as Spectre writes it) or `nutascii` (the ASCII raw file of SPICE, one file `results.raw` holding every analysis). Later versions may add other formats. The person or tool running the simulation has the simulator write its results in this format (7.6, Annex D).
- **Tolerance:** two results `a` and `b` of a metric agree when `|a − b| ≤ max(abs, rel × max(|a|, |b|))`, an `abs` or `rel` not written counting as 0. Neither result is taken as the reference.
- **The description and unit of a parameter:** every parameter must have a `description` saying what it is, as a probe must. `unit` may be left out; the design variables exported from Maestro, for example, have no unit. Where it is left out, sealing gives a warning, not an error.
- **The defaults of parameters and options** are single numbers, strings or booleans. Where test plans and evidence records give no value, the default is used (chapter 15).
- **The settings of the simulator belong to the testbench.** A testbench should be reproducible by itself, so from outside, values can be given only to what it declares:
  - `parameters` and `options` are all that can be given values from outside. Test plans and evidence records give values only to these parameters and options (chapters 15 and 16). An option name has the form `[a-z][a-z0-9_]*`, and is not the name of a parameter.
  - Settings such as accuracy, for example `reltol` and `errpreset` of Spectre, are written in the testbench's own netlist, and not given from outside.
  - The `flags` of each item of `simulators` are a list of the flags added to the command line when running, such as `['+aps']`. When running, the person or tool running the simulation uses the `flags` of the item of the simulator used (7.6). A tool running simulations must not refuse to run because the simulator is a different one; with a different one, there are no `flags` to use, and it tells the user.
- **A metric keeps its meaning.** Within the generations of one testbench, the meaning of an `id` never changes; a metric that means something else takes another `id`. Test plans and evidence records name a metric by the object name of the testbench and the `id`, so metrics of the same name in other testbenches are never mixed in.
- **Places that name objects:** `ifc`. The field definition gives these places by marks, with their prefixes, and that they must all be listed in `dependencies.toa` (chapter 9).
- **`description`** (3.2.1) says what the testbench measures and how.

### 14.3 Files

| File | Requirement | Content |
|---|---|---|
| `toa.yaml` | must | The manifest |
| `tbn.yaml` | must | The type file |
| `history.json` | when `base` is written | Its lineage (3.4) |
| the netlists listed in `files.netlist`, and the files they include | must | The netlists and the files they need |
| the `entry` of `analyze` | must | The analysis script |
| the `packages` of `analyze` | when written | The Python packages it needs, each with an exact version |
| other files the analysis script uses | may | Modules it imports and data it reads, in the directory of `entry` or below it |
| `README.md` | should | What it measures and how, for people |

- **The netlists** are not run alone: they hold no model files and no circuit of the block measured; they do not declare the parameters of `parameters`, and set none of the options that `options` declares: the assembling tool writes these together with the conditions (7.6). Settings such as accuracy are written in the netlists. A netlist in SPICE holds no `.end`.
- **The analysis script** is called as `<entry> <results> <output>`. It reads the simulation results of one run, or of one sample of a Monte Carlo simulation, from the directory `<results>`, and writes into `<output>` a file `metrics.json` (one number per metric, by `id`) and a directory `evidence/`. In a Monte Carlo simulation it is called once for each sample, and needs nothing written for it (7.6).
- **`conditions.json`:** before calling the script, the person or tool calling it writes into `<results>` a file `conditions.json`, a JSON object:
  - `conditions`: the conditions of the evidence record being made (chapter 16);
  - `probes`: a mapping from each `<instance>.<probe>` written in the netlist to its full path in this run, such as `"I0.latch_p": "I0.toa_dut.latch.LP"` (7.6). When a testbench instantiates `socket` several times, each instance has an entry of its own. The script uses this path to find signals in the results, without guessing the hierarchy itself;
  - `sample`: for a sample of a Monte Carlo simulation, the number of the sample.

  The script may use them, for example for a threshold of half the supply.
- **It is someone else's code** (chapter 11). A tool that calls analysis scripts must not run it without the user's agreement; it should show it, and its difference from the previous version, before running a version for the first time; and it should run it in a process and directory of its own. This is no isolation: a testbench that has not been reviewed should run in a container or virtual machine.
- A file may start with a licence header, as for circuits (chapter 13).

### 14.4 Type check

1. `tbn.yaml` keeps the rules of 14.2; every file in `files.netlist`, the `entry` and, when written, the `packages` are in the object, and no path is listed twice in `files.netlist`.
2. The `id`s of the metrics are unique; the names of the probes are unique; the names of the options are unique, and none is the name of a parameter.
3. **`tbn.yaml` agrees with the dependencies** (3.5): `ifc` is in `dependencies.toa`; it has the prefix `ifc`, so it is an interface. All of this item is written as marks in the field definition (14.2).
4. The netlists keep the rules for the netlists of circuits (item 3 of 13.4).
5. The netlists instantiate a subcircuit named `socket`, only at the top level of the first netlist, and define no subcircuit of that name. When the tool can read them, every instance of it has as many ports as the interface has pins, counting `width`.
6. Every name of the form `<instance>.<name>` in the netlists, where `<instance>` is an instance of `socket`, has a `<name>` that matches exactly one probe declaration under the rules of 14.2, and is at the top level of the first netlist (7.6).
7. The netlists declare none of the parameters of `parameters`, and set none of the options that `options` declares.
8. The object holds only the files listed in 14.3 (3.5); `.v` and `.sv` files are not counted.
9. Every netlist of `files.netlist` but the first is included by the first, directly or through other files.

- **Hard rules:** items 1 to 3; one that fails stops sealing with an error, and can never be let pass (3.5). Item 3 and the fields of item 1 are written in the field definition, the rest in the text of 14.2 and in this section.
- **Content checks:** items 4 to 9, and the licence header (14.3), an error by default, let pass when sealing is forced (3.5).

For Monte Carlo assembly, at least one analysis statement must be at the top level of the testbench's first netlist (D.2). Every analysis statement must be at the top level of that netlist or inside the braces of a top-level `sweep`. An analysis inside those braces counts as part of that `sweep`. Between successive top-level analysis statements only comments and blank lines may appear. If a condition fails, assembly stops and reports the reason.

### 14.5 Readable name

Tools suggest `<module>/<short name>.g<generation>`, such as `strongarm-comp/offset-ramp.g1` (6.2). `<module>` is the `module` of the interface named by `ifc`; when that interface cannot be found, the object name in `ifc` stands for it. The short name is asked of the user; for the generation see 3.4.

### 14.6 Example

`toa.yaml`:

```yaml
toa: 1
type: tbn
license: CERN-OHL-P-2.0
title: Input-referred offset by a slow ramp
dependencies:
  toa:
  - ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5
```

`tbn.yaml`:

```yaml
ifc: ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5
socket: strongarm_comp
probes:
- {name: latch_p, description: Positive node of the regenerative latch}
- {name: latch_n, description: Negative node of the regenerative latch}
files:
  netlist: [tb.scs]
simulators:
- {name: spectre, version: '21.1', flags: ['+aps']}
analyze: {entry: analyze.py, python: '>=3.10', packages: requirements.txt, results: psfascii}
metrics:
- {id: offset, unit: V, better: lower, tolerance: {abs: 2.0e-4}}
parameters:
  vdd: {unit: V, description: Supply voltage, default: 1.8}
  tramp: {unit: s, description: Duration of the input ramp, default: 1.0e-6}
options:
  temp: {description: Temperature in degrees Celsius, default: 27}
```

## 15 Type specification `tpl`: test plan

A test plan says which testbenches measure which circuits under which conditions, and what the metrics must reach. It is like a view of Maestro, but with only two rules: several named configs are combined into one test, and a position that holds several configs expands into as many tests. The prefix is `tpl`.

### 15.1 The manifest

- **`dependencies.toa`** lists every testbench, circuit tested and adapter that its tests use.
- **`dependencies.file`** lists every model file that `models` uses, with `match`, and with `sha256` when it may be made public (3.3).
- `base` names its previous version, such as a newer version with a few more corners.

### 15.2 The type file `tpl.yaml`

`tpl.yaml` has only two fields:

| Field | Requirement | Value | Meaning |
|---|---|---|---|
| `configs` | must | a mapping from config names to mappings | Each config may write any of the keys of the table below, as many as it likes. A config name has the form `[A-Za-z0-9][A-Za-z0-9_.-]*` |
| `tests` | must | a list | Each item is a sequence of config names; a position may be a list of names, expanded by rule 2 |

The keys a config may write, which are also the keys a combined test may have:

| Key | Value | Meaning |
|---|---|---|
| `tbn` | an object name with the prefix `tbn` | Which testbench to use |
| `dut` | an object name with the prefix `ckt` | Which circuit to test |
| `adp` | an object name with the prefix `adp` | Which adapter to use when the testbench and the circuit have different interfaces (chapter 17) |
| `probes` | a mapping from probe names to nets | Which net of the circuit tested each probe of the testbench is connected to (chapter 16) |
| `models` | a list of `{file, section}`, `section` being optional | The models written for the simulator, in order; `file` is a file name in `dependencies.file` |
| `options` | a mapping from names to single values | The values of options that the testbench declares, such as `temp` (chapter 14) |
| `parameters` | a mapping from names to single values | The values of the testbench's parameters |
| `statistics` | a mapping | With it, the run is a Monte Carlo simulation; its fields are given in chapter 16; `mode` may be left out, and is then chosen by whoever runs it |
| `requirements` | a mapping from metric `id`s to `{min, max}` | What the metrics of the testbench must reach; the numbers are in the unit of the metric (below) |

- **A test plan names no simulator.** Which simulator, which flags and what accuracy settings belong to the testbench (chapter 14); a test plan only gives values to the parameters and options that the testbench declares.
- **Rule 1, combining:** a test is a sequence of configs, merged from left to right:
  - **Mappings are merged key by key, all the way down.** For example, with `parameters: {vdd: 9.0e-1, vin: 1.0e-4}` on the left and `parameters: {vdd: 8.1e-1}` on the right, the result is `{vdd: 8.1e-1, vin: 1.0e-4}`. So is the `{min, max}` in `requirements`: when the right writes only `max`, the `min` of the left stays.
  - **Models are joined from left to right.** Of items with the same `file` and the same optional `section`, only the first is kept. Ignore extension fields when comparing the items (3.5). An item without `section` is distinct from an item with a section for the same file. The resulting order is the order in which the models are written for the simulator. For example, the config of a corner gives the sections for MOS and passive devices, and a config on its right that writes only `models` includes one more file that post-layout simulation needs. A wrong join, such as two MOS corners of one library joined in one test, makes the simulator report an error and not run.
  - **Of single values the rightmost is taken,** such as `dut`, `temp` in `options`, or one parameter in `parameters`.
  - **Writing `null` removes:** a key whose value is written as `null` is removed from the result, and whatever is written for it to its left no longer counts; it may be written again to its right. For example, `requirements: {offset: {min: null}}` removes the lower limit of `offset`; `models: null` empties the models, and configs to its right join new ones.
  - **The defaults of the testbench lie at the very bottom:** the parameters and options that no config writes, or whose value a `null` removed, take the `default` of the testbench.
- **Rule 2, expanding:** when a position in the sequence holds not one config name but a list of config names, one test is made for each of them. When several positions hold lists, the tests are their Cartesian product. The tests come in the order of the rows, and within a row in the order of the product, the last position changing fastest, each list in its order. Each test expanded is combined with the chosen config in the position of its list. The standard does not limit the number of tests expanded; a tool may compute the total first, and warn or stop when it is too large.
- **The name of a test** is the names of the configs it uses, in order, joined by `/`, such as `offset/ss/hot`.
- **How requirements are judged:** `{min, max}` is a closed interval, and a value equal to a bound meets it; with only one side written, the other side is unbounded. An ordinary simulation is judged by the value of this run; a Monte Carlo simulation is judged sample by sample, and a sample that did not give the metric fails. From this, the fraction of samples that pass, which is the yield, can be computed. `0.3` sets no requirements of its own on statistics, such as an upper limit of `sigma` (Annex C).
- **Recommendation (order of writing):** write from the general to the particular: first the config of the testbench with the circuit tested; then corners, temperatures and sweep values; last, extra models to include and requirements loosened or tightened in single cases. Models are given by the configs of corners, and the config of the testbench with the circuit tested writes no models, so that the models of two corners are never joined; when a Monte Carlo simulation needs different sections, use a config of a corner of its own, rather than adding to another corner. Models that all corners share, such as those of standard cells and of IO, are written as one config, placed to the left of the corners: a corner often has four to seven models, and models are joined from left to right, so the shared ones need not be written again in every corner. When expanding, a tool may mark which config each value comes from.
- **A combined test is the input of one run,** plus the requirements on metrics. It is the same set of inputs as that of an evidence record (chapter 16), so running a test once gives one evidence record.
- **Places that name objects:** the `tbn`, `dut` and `adp` of every config. The field definition gives these places by marks, with their prefixes, and that they must all be listed in `dependencies.toa` (chapter 9).

### 15.3 Files

| File | Requirement | Content |
|---|---|---|
| `toa.yaml` | must | The manifest |
| `tpl.yaml` | must | The type file |
| `history.json` | when `base` is written | Its lineage (3.4) |
| `README.md` | may | What this test plan measures, and why its conditions were chosen |

### 15.4 Type check

1. `tpl.yaml` keeps the rules of 15.2; every config named in `tests` is defined; after expanding, the names of all tests are unique. A config that no test uses gives a warning.
2. **How a row is written:** in each test expanded from a row (rule 2), no config occurs twice; only one config writes `tbn`, writing it `null` included, so that a change of testbench does not carry over the requirements of the previous one; when combining, no key is a mapping on one side and a single value or a list on the other, a `null` that removes it aside. Otherwise, an error.
3. **Agreement with the dependencies** (3.5): the `tbn`, `dut` and `adp` of every config are in `dependencies.toa`, with the prefixes `tbn`, `ckt` and `adp` (written as marks in the field definition, 15.2); the files in `models` are in `dependencies.file`.
4. Every combined test has `tbn` and `dut`. When these objects can be found: when the two have the same interface, there is no `adp`; when their interfaces differ, there is one `adp`, and it maps exactly these two interfaces.
5. When the testbench can be found, for every combined test: `probes` writes exactly the probes that the testbench defines; `parameters` writes only parameters that the testbench has, and every parameter of the testbench has a value or a default; `options` writes only options that the testbench declares; `requirements` writes only metrics that the testbench has.
6. `statistics` keeps the rules of chapter 16.

- **Hard rules:** all six items; one that fails stops sealing with an error, and can never be let pass (3.5). The objects of item 3 and the fields of item 1 are written in the field definition, the rest in the text of 15.2 and in this section.
- **Content checks:** only the files in the object and the licence, as 3.5 says.

### 15.5 Common uses (informative)

| Use | How it is written |
|---|---|
| One testbench over several corners | `[offset, [tt, ss, ff]]` |
| Corners × temperatures | `[offset, [tt, ss, ff], [cold, room, hot]]` |
| Sweeping a parameter | One config for each value (`vcm_0: {parameters: {vcm: 3.0e-1}}` …), `[offset, tt, [vcm_0, vcm_1, vcm_2]]` |
| Running a testbench only on some corners | List only those corners in its row |
| Different requirements on one corner | Add at the end of that row a config that writes only `requirements` |
| Several testbenches, several circuits | Write each "testbench with circuit" as one config, each with rows of its own |
| Requirements on a submodule | Write some more rows whose `dut` is the circuit of the submodule; or write a test plan of its own for the submodule |
| Monte Carlo | Add a config that writes `statistics` |

**Exporting from Maestro:** TOA considers only exporting from Virtuoso, not importing back. Each Maestro test becomes one testbench and one config, with no models in the config; the simulator settings of the test go into the testbench; the design variables of the circuit tested that are given values from outside are fixed as numbers; each corner becomes one config, corner groups being split by value, and the nominal corner also becomes the config of a corner, such as `nom`; each sweep value becomes one config; last, one row "test × corners × sweeps" is written. In Maestro the variables of a corner take precedence over global variables; on export, writing the configs of corners to the right of the sweep values has this effect. Optimizations, sweeps of device parameters, statistical corners, models for one test only, the run environment and the state of the GUI are not exported.

### 15.6 Readable name

Tools suggest `<module>/<short name>.g<generation>`, such as `strongarm-comp/signoff.g1` (6.2). `<module>` is the `module` of the interface of the `dut` of the first test. The short name is asked of the user; for the generation see 3.4.

### 15.7 Example

`toa.yaml`:

```yaml
toa: 1
type: tpl
license: CC-BY-4.0
title: StrongARM comparator offset over corners
dependencies:
  toa:
  - tbn_ad96a1470e2d4c6b8a9f1e3d5c7b9a0e2f4d6c8b
  - ckt_1ec6249c0d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a
  file:
  - {file: sky130.lib.spice, match: ['SKY130 model release 0.0.4']}
```

`tpl.yaml`:

```yaml
configs:
  offset:
    tbn: tbn_ad96a1470e2d4c6b8a9f1e3d5c7b9a0e2f4d6c8b
    dut: ckt_1ec6249c0d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a
    probes: {latch_p: latch.LP, latch_n: latch.LM}
    requirements: {offset: {max: 2.0e-3}}
  tt: {models: [{file: sky130.lib.spice, section: tt}]}
  ss: {models: [{file: sky130.lib.spice, section: ss}]}
  ff: {models: [{file: sky130.lib.spice, section: ff}]}
  tt_mc: {models: [{file: sky130.lib.spice, section: tt_mm}]}
  cold: {options: {temp: -40}}
  room: {options: {temp: 27}}
  hot: {options: {temp: 125}}
  vdd_lo: {parameters: {vdd: 1.62}}
  loose: {requirements: {offset: {max: 3.0e-3}}}
  mc200: {statistics: {method: mismatch, points: 200, sampling: lds, seed: 12345}}
tests:
- [offset, [tt, ss, ff], [cold, room, hot]]
- [offset, ss, hot, vdd_lo, loose]
- [offset, tt_mc, room, mc200]
```

The first row expands into 9 tests, from `offset/tt/cold` to `offset/ff/hot`. In the second row `vdd` takes `1.62`, and the upper limit of `offset` is loosened to 3 mV. The third row is a Monte Carlo simulation: the models are the section `tt_mm`, given by the corner of its own `tt_mc`, not joined with `tt`; each of the 200 samples is judged against the upper limit of `offset`.

## 16 Type specification `evd`: evidence record

An evidence record is what someone got by examining a design: which object was examined, how, under which conditions, and what came out. The prefix is `evd`. Its `kind` says which kind of evidence record it is. Version `0.3` defines two kinds: `sim`, a simulation, in which one testbench is run on a circuit; and `mc`, a Monte Carlo simulation, in which one testbench is run on many samples of the statistical variations of the circuit. Later versions may add other kinds, such as sign-off checks, measurements of silicon and characterisation.

### 16.1 Manifest

- **`dependencies.toa`** lists the circuit tested (`dut`), the testbench (`tbn`) and, when one is used, the adapter (`adp`).
- **`dependencies.file`** lists every model file that `conditions.models` uses, with its known fingerprints: `match`, and `sha256` when it may be made public. So the record alone says which files were used. It may also list more, such as the PDK files that the main model file includes: those listed beyond what is used are only verified, never included in the simulation (7.6).
- **`references.toa`** may list the test plan it was run from.
- **`title`** must be written, as for every type, and is generated by the tool that creates the record: for a run from a test plan, from the `title` of the test plan and the name of the test, such as `StrongARM comparator offset over corners, offset/ss/hot`; otherwise it is asked of the user.
- `base` is usually not written: an evidence record tells of one run, and running again gives a new record.

### 16.2 Type file `evd.yaml`

Every evidence record has:

| Field | Requirement | Value | Meaning |
|---|---|---|---|
| `kind` | must | `[a-z][a-z0-9_-]*` | The kind of evidence record. `0.3` defines `sim` and `mc` |

- **A kind a tool does not know:** the tool keeps the evidence record and shows it as it is, and checks it only by the common rules (chapters 2 to 8) and `kind`. Other kinds are defined by later revisions of this specification; this does not change what `sim` and `mc` are.

An evidence record of the kind `sim` also has:

| Field | Requirement | Value | Meaning |
|---|---|---|---|
| `dut` | must | an object name with the prefix `ckt` | The circuit tested. Later versions may allow other types |
| `tbn` | must | an object name with the prefix `tbn` | The testbench run, only one |
| `adp` | must, when the two have different interfaces | an object name with the prefix `adp` | The adapter used (chapter 17) |
| `test` | may | a string | Which test of the test plan was run, such as `offset/ss/hot`. When it is written, `references.toa` holds exactly one test plan |
| `conditions` | must | a mapping | The conditions actually run, in three slots (below) |
| `probes` | when the testbench defines probes | a mapping from probe names to nets | The net of the circuit tested that each probe is, in this run (below) |
| `environment` | must | a mapping | The environment (below) |
| `metrics` | must | a mapping from the `id` of a metric to a number | The value of each metric, as the analysis gave it. Metrics that were not obtained are left out |
| `evidence` | may | a list of `{path, format}`, with an optional `label` | Files under `evidence/` (below) |

- **The inputs are written in full, so that the record alone can be reproduced.** A record run from a test plan also copies in the combined inputs, and does not rely on the test plan.
- **What a record names is always an object.** An evidence record may itself be a draft, but its `dut`, `tbn` and `adp`, and what `dependencies.toa` and `references.toa` hold, are all object names. To run on drafts, the assembling tool first freezes objects from the drafts used, and the record names the frozen objects (7.6). The field definition marks `dut`, `tbn` and `adp` `sealed`, and gives the two places of the manifest by `toaSealedManifest` at its root (chapter 9).
- **The tree tested is the dependency tree of `dut` as it is.** An evidence record cannot use another circuit in place of one of the tree; to test another version of a submodule, make newer versions of the levels above it (7.5) and test those.
- **One evidence record, one testbench, one point of conditions.** A sweep over conditions gives several evidence records.
- **`conditions`** holds only what may change from one environment to another; the dependency tree, the netlists and the analysis are fixed by the object names of `dut`, `tbn` and `adp` (3.3):
  - `parameters`: the value of each parameter of the testbench, including one given no value, which takes its default; each a single number, string or boolean, never a list;
  - `options`: the value of each option that the testbench declares and that has a value (chapter 14), including one that takes its default, such as `temp`; an option with neither a value given nor a default is left out (7.6); settings such as accuracy are in the netlist of the testbench, not here;
  - `models`: as actually written for the simulator, in order: each item is `{file, section}`, where `file` is a file name in `dependencies.file`, and `section` is left out when there is none.
- **`probes`** gives, for each probe the testbench defines, a net of the circuit in `dut`: a net of its subcircuit, such as `LP`, or a net further down, written as the names of the instances down to it and the net, joined by `.`, such as `latch.LP`. It holds those probes and no others. Like `dut` and `conditions`, it is an input of the run: another circuit of the same interface may give other nets to the same testbench.
- **`environment`:** `simulator` must be written, with `name`, `version` and `command`: `command` is the simulator's own command line that ran it, flags included, written as it was, with its paths relative to the run directory (7.6). A local launcher that only starts the simulator, such as a sandbox, a job scheduler or a container, is not part of it and is not written: like a local path, it belongs to the machine. `pdk` (`process`, `release`, for people only), `analysis` (`python`, `packages`), `system` (`os`, `cpu`, `threads`) and `note` may be written. Nothing in `environment` holds a local path, a host name or a user name. `version` is the full version the simulator reports, patch number included.
- **`evidence`:** the `format` of each item is `spectrum`, `curve`, `waveform`, `table` or `json`, and says what kind of data the file holds.
- **No `.inf`, `-.inf` or `.nan` is written in conditions and metrics:** they are written into JSON (3.2.3).
- **Positions that name objects:** `dut`, `tbn` and `adp`. The field definition gives these places by marks, with their prefixes, and that they must all be listed in `dependencies.toa`; they are marked `sealed`: when sealing they must already be objects (chapter 9, 7.1).
- **`description`** (3.2.1) holds anything else a reader should know, such as why a metric is missing.

### 16.3 The kind `mc`

An evidence record of the kind `mc` is a Monte Carlo simulation: under one set of conditions, the testbench is run on many samples of the statistical variations that the models describe. It has the fields of `sim` and keeps their rules, except for these two:

| Field | Requirement | Value | Meaning |
|---|---|---|---|
| `conditions` | must | a mapping | As for `sim`, with a fourth slot, `statistics`, which must be written (below) |
| `metrics` | must | a mapping from the `id` of a metric to `{n, failed, mean, sigma, min, max}` | The statistics of each metric over the samples (below) |

- **`statistics`** gives the sampling plan and the range of this run separately:

  | Field | Requirement | Value | Meaning |
  |---|---|---|---|
  | `method` | must | `mismatch`, `process` or `both` | Sampling plan: the variations drawn, the mismatch between devices, the variation of the process, or both |
  | `sampling` | must | `random`, `lds` or `lhs` | Sampling plan: plain random, a low-discrepancy sequence, or Latin hypercube sampling |
  | `points` | must | a whole number, 1 or more | Sampling plan: the total number of samples. With `lhs`, the samples are spread over this many bins |
  | `seed` | must | a positive whole number; when the simulator does not accept it, the tool stops at assembly (Annex D) | Sampling plan: the seed of the random numbers, as actually used; never left to a default |
  | `first` | may | a whole number from 1 to `points`; 1 when not written | The number of the first sample of this run |
  | `last` | may | a whole number from `first` to `points`; `points` when not written | The number of the last sample of this run |
  | `mode` | must | `each` or `batch` | How it was run (7.6): `each`, one simulation for each sample; `batch`, all samples of this run in one simulation |

  - The samples of this record are those from `first` to `last`. Within one sampling plan (the same `method`, `sampling`, `points` and `seed`), sample k is always the same sample, whatever the range of this run.
  - The statistical models are in the model files of `models`, as for any run.
- **Sample k** is what a simulation of that sample alone gives, as a record of the same sampling plan with `first` and `last` both k and with `mode` `each` would hold it. A run with `batch` agrees with it within the tolerance of each metric, but need not be equal to it bit for bit.
- **`metrics`** holds every metric of the testbench, even one that no sample gave. For each, over the samples of the record:
  - `n` is the number of samples that gave the metric, and `failed` the number that did not, so that `n + failed` is `last − first + 1`; the key `n` is quoted, written `'n'` (item 10 of 3.2.3);
  - `mean`, `min` and `max` are written when `n` is 1 or more, and `sigma`, the standard deviation with `n − 1` as divisor, when `n` is 2 or more;
  - the person or tool writing the record computes them from `samples.csv`, never the analysis script, and in one way, so that they are the same everywhere: each value, written in decimal, is rounded to the nearest IEEE 754 binary64 number, ties to even; the arithmetic is in binary64, and every step rounds to the nearest, ties to even, with no fused multiply-add; `mean` is the sum of the values, added in the order of the samples, divided by `n`; `sigma` is the square root of the sum of the squares of each value minus `mean`, added in the order of the samples, divided by `n − 1`; `min` and `max` are the least and the greatest value. When any step overflows, the statistics cannot be computed, and these samples cannot be written as a record: the tool stops and says so. Each is written as a number that reads back as the same binary64 number, in a form of rule 9 of 3.2.3. For comparisons of values and statistics, `-0.0` and `0.0` are the same number. For a metric whose values are 0 or 1, such as a decision, `mean` is so the fraction of samples that gave 1.
- **`evidence/samples.csv`** must be in the record, listed in `evidence` with the `format` `table`. It is a CSV file in UTF-8 whose lines end in LF, the last one too. Its fields are separated by `,`, with no spaces and no quotes:
  - its first line is `sample` followed by the `id` of each metric, in the order of the `metrics` of the testbench;
  - then comes one line for each sample, from `first` to `last` in order, and no other line: its number, then the value of each metric, left empty when the sample did not give it. A sample whose simulation failed has a line with every value empty;
  - the number of a sample is written as `[1-9][0-9]*`, with no sign or leading zero. A value is written as an integer or a floating-point number from the table of 3.2.3 (rule 9), excluding `.inf`, `-.inf` and `.nan`, and reads back as the same number.
- **No yield is recorded.** The requirements are in the test plan (chapter 15): anyone can hold `samples.csv` against them, and a changed requirement needs no new run.
- **What the analysis script writes into `evidence/`** for each sample is not kept, except that the person or tool writing the record may keep it for some samples, each under `evidence/samples/<k>/`.

### 16.4 Comparing two evidence records

This section is how evidence records are compared, and the common definition of two records agreeing, so that different platforms and tools reach the same conclusion and compute the same numbers for the same two records. Core tools do not compare evidence records and need not implement it; platforms or other tools compare by it; how the result of a comparison is shown, such as whether it is called "reproduced" or "results agree", is for the platform.

Two records are compared only when they are of the same testbench (the same `tbn`). Two records "have the same inputs" when they have the same `dut`, `adp` and `probes`; the same `conditions` (the same `models`, and in `statistics` only `first`, `last` and `mode` may differ); each file of the same name with the same `file`, `match` and `sha256` in `dependencies.file`, its `note` not compared; and simulators of the same name and the same full version. Numbers are compared as numbers: an integer and a floating-point number are not told apart, and their exact values are compared, so `125` equals `125.0`, while `9007199254740993` does not equal `9007199254740992.0`. The commands of the simulators are not compared between the two records: how a command is written is for the tool (7.6). Compare `models` item by item, in list order, by `file` and the optional `section`. Ignore extension fields in the items (3.5).

- **Two `sim` records:** they are compared metric by metric, and each metric is in one of three cases: one given by both is compared by its tolerance (chapter 14); one given by one and not by the other is a disagreement; one given by neither is skipped. The conclusion is reached in this order:
  1. when any metric disagrees, including one given by one side only, the records disagree;
  2. otherwise, when at least one metric was compared by its tolerance, they agree;
  3. otherwise the evidence is insufficient, as when both simulations failed because a model file was not found.
- **Two `mc` records, sample by sample:** they are compared so when their inputs are the same. For the samples both records have (the intersection of their ranges from `first` to `last`), each sample and each metric falls into the three cases of the item above, and the conclusion is reached in the order of the item above; when they have no sample in common, the evidence is insufficient.
- **Two `mc` records, by statistics:** they are compared so otherwise, such as with another circuit, another version of the simulator or another model file. The statistics are computed again from the `samples.csv` of both (16.3). For each metric, the tool gives the following for both records, and their differences:
  - `n`, the number of samples that gave the metric;
  - the fraction that did not, that is `failed / (n + failed)`;
  - `mean`;
  - `sigma`, only when `n` is 2 or more.

  A difference is the value of the second record minus that of the first, and when it is shown, which record is the first is marked. A comparison by statistics concludes neither "agree" nor "disagree". It is computed the same way whatever the numbers of samples, and the differences are reported as they are; whether a difference is random fluctuation or a real one is for the user to judge. A tool may also show the tolerance of each metric, for the user's reference.
- **The simulation environment and the testbench's recommendation:** each record is compared with its testbench, not with the other record: the name of the simulator is among the `simulators` of the testbench; when the testbench gives a `version` for this simulator, the version is the same; and the `command` includes the `flags` of that item. When they do not match, the tool notes separately that "the simulation environment does not match the testbench's recommendation"; this is not a disagreement of metrics, and does not change the conclusions above.

### 16.5 Files

| File | Requirement | Content |
|---|---|---|
| `toa.yaml` | must | The manifest |
| `evd.yaml` | must | The type file |
| `history.json` | when `base` is written | Its lineage (3.4) |
| `evidence/` | may; for `mc`, `evidence/samples.csv` must be there | Key evidence, such as the data of a plot. Not raw simulation data |
| `README.md` | may | Anything a reader should know |

- An evidence record holds no other files.

### 16.6 Type check

For an evidence record of the kind `sim` or `mc`:

1. `evd.yaml` keeps the rules of 16.2; the object holds only the files listed in 16.5 (3.5; this half is a content check).
2. **Agreement with the dependencies** (3.5): `dut`, `tbn` and, when written, `adp` are all in `dependencies.toa`, with the prefixes `ckt`, `tbn` and `adp` (written as marks in the field definition, 16.2); every file that `conditions.models` uses is in `dependencies.file`. The dependencies may list more (3.3.2).
3. Every `path` of `evidence` is a file under `evidence/` in the object.
4. When the objects can be found: when `dut` and `tbn` have the same interface there is no `adp`, and when they differ `adp` maps exactly these two interfaces; every key of `metrics` is the `id` of a metric of the testbench; `probes` names exactly the probes the testbench defines; `parameters` gives exactly each parameter of the testbench; `options` gives each option that the testbench declares and that has a value, and no others.
5. When `test` is written, `references.toa` holds exactly one test plan. When that can be found, it has a test of this name, and the record and that test have the same inputs as 16.4 says, except the simulators: the same `tbn`, `dut`, `adp` and `probes`; the same `conditions` (the same `models` by `file` and optional `section` in list order, ignoring extension fields in the items (3.5), and in `statistics` only `first`, `last` and `mode` may differ); and each file of the same name with the same `file`, `match` and `sha256` in `dependencies.file`, its `note` not compared; numbers compared as 16.4 says. The inputs of the test are those combined by 15.2, with the default values of the testbench (14.2) where the test gives none, as item 4 requires of the record. When they differ, the check fails. When the test plan cannot be found, this item is not checked, and the tool says so.
6. No draft name is in the places that name objects (`dut`, `tbn`, `adp`), nor in `dependencies.toa` or `references.toa` (16.2). When one is, the check fails; sealing does not first seal the drafts named either (7.1). The first three are the mark `sealed` in the field definition; the two of the manifest are given by `toaSealedManifest` at the root of the field definition.

For an evidence record of the kind `mc`, also:

7. `statistics` keeps the rules of 16.3.
8. `metrics` has every metric of the testbench (16.3); for each, `n + failed` equals `last − first + 1`, and `mean`, `sigma`, `min` and `max` are written as `n` requires.
9. `evidence/samples.csv` is in the object and listed in `evidence` with the `format` `table`; it keeps the format of 16.3, with one line for each sample from `first` to `last` in order, and its columns are the metrics of the testbench in their order; the `n`, `failed`, `mean`, `sigma`, `min` and `max` of each metric are those computed from it by 16.3, number for number.

- **Hard rules:** all items, except the half of item 1 on the files in the object; one that fails stops sealing with an error, and can never be let pass (3.5). The `dut`, `tbn` and `adp` of items 2 and 6, the two places of the manifest of item 6, and the fields of item 1 are written in the field definition, the rest in the text of 16.2 and 16.3 and in this section.
- **Content checks:** the half of item 1 on the files in the object, and the licence (3.5).

### 16.7 Readable name

A tool suggests `<module>/<UTC time>-<short name>`, for example `strongarm-comp/20261103T1200Z-wrap-off` (6.2). `<module>` is the `module` of the interface of the circuit in `dut`; when that cannot be found, the object name in `dut` stands for it. The time is the UTC time at which the record is created, written as `YYYYMMDDTHHMMZ`; the short name is asked of the user, and for a run from a test plan the name of the test may be used.

### 16.8 Example

A simulation run from the test plan of 15.7. `toa.yaml`:

```yaml
toa: 1
type: evd
license: MIT
author: Alice Zhang
title: StrongARM comparator offset over corners, offset/ss/hot
dependencies:
  toa:
  - ckt_1ec6249c0d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a
  - tbn_ad96a1470e2d4c6b8a9f1e3d5c7b9a0e2f4d6c8b
  file:
  - {file: sky130.lib.spice, match: ['SKY130 model release 0.0.4']}
references:
  toa:
  - tpl_4c1e9a7b3d5f2e8c0a6b4d2f9e1c3a5b7d9f0e2a
```

`evd.yaml`:

```yaml
kind: sim
dut: ckt_1ec6249c0d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a
tbn: tbn_ad96a1470e2d4c6b8a9f1e3d5c7b9a0e2f4d6c8b
test: offset/ss/hot
probes: {latch_p: latch.LP, latch_n: latch.LM}
conditions:
  parameters: {vdd: 1.8, tramp: 1.0e-6}
  options: {temp: 125}
  models:
  - {file: sky130.lib.spice, section: ss}
environment:
  simulator: {name: spectre, version: '23.1.0.071', command: spectre input.scs +aps -format psfascii -raw results}
  analysis: {python: '3.11.9'}
metrics:
  offset: 1.7e-3
```

A Monte Carlo simulation run from `offset/tt_mc/room/mc200`. Its `toa.yaml` is the same as above, except that its `title` is `StrongARM comparator offset over corners, offset/tt_mc/room/mc200`. The `command` in both examples is only how one tool running the simulation writes it (7.6). `evd.yaml`:

```yaml
kind: mc
dut: ckt_1ec6249c0d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a
tbn: tbn_ad96a1470e2d4c6b8a9f1e3d5c7b9a0e2f4d6c8b
test: offset/tt_mc/room/mc200
probes: {latch_p: latch.LP, latch_n: latch.LM}
conditions:
  parameters: {vdd: 1.8, tramp: 1.0e-6}
  options: {temp: 27}
  models:
  - {file: sky130.lib.spice, section: tt_mm}
  statistics: {method: mismatch, sampling: lds, points: 200, seed: 12345, mode: batch}
environment:
  simulator: {name: spectre, version: '23.1.0.071', command: spectre input.scs +aps -format psfascii -raw results}
  analysis: {python: '3.11.9'}
metrics:
  offset: {'n': 199, failed: 1, mean: 8.0e-5, sigma: 1.93e-3, min: -5.12e-3, max: 5.47e-3}
evidence:
- {path: evidence/samples.csv, format: table}
```

## 17 Type specification `adp`: adapter

An adapter says that two different objects can stand for each other, and how they correspond. `0.3` defines only one kind: an adapter between two interfaces, which says that they are the same module, and how their pins correspond. For example, an old and a new interface may differ only in how the symbol is drawn, or in the names or order of the pins. With an adapter, a testbench that measures one interface can measure a circuit of the other. The prefix is `adp`.

### 17.1 Manifest

- **`dependencies.toa`** lists at least the two objects it maps.
- `base` names its previous version, as when a mapping of a pin has been corrected.

### 17.2 Type file `adp.yaml`

| Field | Requirement | Value | Meaning |
|---|---|---|---|
| `kind` | must | `[a-z][a-z0-9_-]*` | The kind of adapter. `0.3` defines only `ifc` |
| `ifc` | must, with `kind: ifc` | a list of two object names with the prefix `ifc` | The two interfaces mapped, called A and B below |
| `pins` | must, with `kind: ifc` | `same`, or a mapping of one or more entries from the pin names of A to the pin names of B | How the pins correspond |

- **`pins` must be written,** so that a forgotten mapping never silently falls back to matching by position and connects a supply to a signal.
  - **`same`:** the pins of the two are exactly the same, as when only the symbol is drawn differently. The tool checks that the names, order, directions and `width` of the pins are the same on both sides, and the pins correspond one to one, in order.
  - **A mapping:** which pin of B each pin of A corresponds to.
- **The mapping works both ways.** The interface of the testbench may be A or B; the adapter serves in either case.
- **A pin whose `width` is N** corresponds to a pin of the other side whose `width` is also N, bit by bit.
- **A kind a tool does not know:** the tool keeps it and shows it as it is, and does not use it for assembling.
- **Positions that name objects:** the two items of `ifc`. The field definition gives these places by marks, with their prefixes, and that they must all be listed in `dependencies.toa` (chapter 9).

### 17.3 Using it

- In a test of a test plan and in an evidence record, when the interface of the testbench differs from the interface of the circuit tested, `adp` must be written, naming the adapter used; the adapter is also listed among the dependencies (chapters 15 and 16).
- When assembling, the tool connects the pins of the circuit tested to the ports of the wrapper subcircuit as the adapter says (7.6).
- An index may group interfaces that correspond to each other through adapters, such as a website showing "compatible interfaces", with their circuits and testbenches.

### 17.4 Files

| File | Requirement | Content |
|---|---|---|
| `toa.yaml` | must | The manifest |
| `adp.yaml` | must | The type file |
| `history.json` | when `base` is written | Its lineage (3.4) |
| `README.md` | may | Why the two objects can stand for each other |

### 17.5 Type check

For an adapter of the kind `ifc`:

1. `adp.yaml` keeps the rules of 17.2; the two items of `ifc` differ, and both are in `dependencies.toa` with the prefix `ifc` (written as marks in the field definition, 17.2).
2. When the two interfaces can be found, the tool checks what it can:
   - with `pins: same`: the number, names, order, directions and `width` of the pins are the same on both sides;
   - with a mapping: each pin of A is exactly one key, and each pin of B exactly one value; two pins that correspond have the same `width`, and the same direction, unless one of them is `inout` or has no direction written.

- Whether the symbols of the two interfaces differ only in how they are drawn, a tool cannot check; that is for whoever writes the adapter.

- **Hard rules:** items 1 and 2; one that fails stops sealing with an error, and can never be let pass (3.5). The fields and the marks of item 1 are written in the field definition, the rest in the text of 17.2 and in this section.
- **Content checks:** only the files in the object and the licence, as 3.5 says.

### 17.6 Readable name

A tool suggests `<module>/<short name>`, for example `strongarm-comp/new-symbol` (6.2). `<module>` is the `module` of A; the short name is asked of the user.

### 17.7 Example

`toa.yaml`:

```yaml
toa: 1
type: adp
license: CC0-1.0
title: StrongARM comparator, redrawn symbol
dependencies:
  toa:
  - ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5
  - ifc_2b7d9f1a3c5e7b9d1f3a5c7e9b1d3f5a7c9e1b3d
```

`adp.yaml`:

```yaml
kind: ifc
ifc:
- ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5
- ifc_2b7d9f1a3c5e7b9d1f3a5c7e9b1d3f5a7c9e1b3d
pins: {inp: in_p, inn: in_n, clk: clk, outp: out_p, outn: out_n, vdd: vdd, vss: vss}
```

## 18 Type specification `doc`: document

A document is a text about other objects: a design note, a guide to a testbench, an architecture, a reference. Its body is the `README.md` of the object. The prefix is `doc`.

### 18.1 Manifest

- **The objects it is about are listed in `references.toa`:** a document can be read without them. Objects it only mentions in passing need only be mentioned in `README.md`.
- `dependencies` is usually not written. When it is, fetching the document fetches them with it (3.3.2).
- What kind of document it is, such as `design-note` or `tbn-guide`, may be written among its `tags`.
- A correction to another object is a note beside that object (4.1), not a document.

### 18.2 Type file

A document has no type file. A date the author fills in proves nothing: a website uses the date of publication, and a date that is needed is written in the body.

### 18.3 Files

| File | Requirement | Content |
|---|---|---|
| `toa.yaml` | must | The manifest |
| `history.json` | when `base` is written | Its lineage (3.4) |
| `README.md` | must | The body, in Markdown |

- Showing a document, a tool must not load resources outside the object on its own (chapter 11).

### 18.4 Type check

1. The object holds only the files listed in 18.3 (3.5), so there is no `doc.yaml`.
2. `README.md` exists.

Both are content checks: by default they are errors, and forced sealing lets them pass (3.5). What `README.md` says is not checked. A document has no type file, and so no field definition and no marks.

### 18.5 Readable name

A tool suggests `<module>/<short name>`, for example `strongarm-comp/kickback-mitigation` (6.2). `<module>` is the `module` of the first interface in `references.toa`; when there is no interface, or it cannot be found, this level is left out, as in `kickback-mitigation`. The short name is asked of the user.

### 18.6 Example

```yaml
toa: 1
type: doc
license: CC-BY-4.0
title: Reducing kickback in StrongARM comparators
tags: [design-note, comparator]
references:
  toa:
  - ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5
```

## 19 Type specification `lib`: frozen library

A frozen library is a set of objects frozen as an object: a library as it was at one moment, such as one release of it, or a selection of objects from several libraries. It lists its members in `dependencies.toa`; since it is an object, that list never changes. The prefix is `lib`.

- In this standard a library is still the git repository that holds objects (6.1). A frozen library is an object, kept in libraries like any other.

### 19.1 Manifest

- **`dependencies.toa` lists its members.** The dependencies of the members need not be listed: they are fetched along the `dependencies.toa` of each member (3.3).
- **Which members there are is settled by `dependencies.toa`.** The source list beside a frozen library only helps find addresses: it lists the frozen library and its whole dependency tree, each with its sources; when that is too large, it may use include lines instead, pointing to the library lists of the libraries the members are in (5.2).
- **`title`** says which release it is, such as `TOA official library, 2026-12`.
- **The next release** writes `base` with the previous one. A library marks the latest release `latest` (5.2).
- **When there are many members:** a tool must be able to read a manifest of up to 1 MiB (3.2.3), enough to list about ten thousand members. A larger release is split into several frozen libraries, and one frozen library lists them as its members.

### 19.2 Type file `lib.yaml`

| Field | Requirement | Value | Meaning |
|---|---|---|---|
| `members` | may | a mapping from object names to `{label, group}` | The readable names and groups of the members, written as in 5.1. A member not written has none |

- The readable names and groups of a frozen library, like those of a library list, show how the members are grouped; unlike those, they are fixed with the frozen library and never change.
- **Positions that name objects:** the keys of `members`. The field definition gives them by marks in `propertyNames`, with that they must all be listed in `dependencies.toa`; any prefix may be used (chapter 9).
- A frozen library that needs no readable names or groups may have no `lib.yaml`.

### 19.3 Files

| File | Requirement | Content |
|---|---|---|
| `toa.yaml` | must | The manifest |
| `lib.yaml` | may | The type file |
| `history.json` | when `base` is written | Its lineage (3.4) |
| `README.md` | may | Notes on the release |

### 19.4 Using it

- **A workspace list that includes the source list beside a frozen library** uses that frozen library (8.1).
- **Fetching a frozen library** means fetching its dependency tree: it, its members and the dependencies of the members.
- **The library list and a frozen library differ:** the library list changes, as objects are added, removed and marked; the members of a frozen library never change, and only say which objects there were at one moment.
- A frozen library may be a member of another, such as an official release made of several parts. A document may name it in `references.toa`, such as the notes of a release.
- Unlike a git tag, a frozen library is an object: it does not change once sealed, other objects can depend on it, it can take members from several libraries, and it does not depend on any one repository still being there.

### 19.5 Type check

1. `dependencies.toa` has at least one member.
2. When there is a `lib.yaml`, it keeps the rules of 19.2, and every key of `members` is in `dependencies.toa`.

- **Hard rules:** both items; one that fails stops sealing with an error, and can never be let pass (3.5). Item 2 is written in the field definition, with marks for the keys; item 1 in this section.
- **Content checks:** only the files in the object and the licence, as 3.5 says.

### 19.6 Readable name

A tool suggests `<short name>.g<generation>`, for example `toa-official.g3` (6.2). The short name is asked of the user; for the generation, see 3.4.

### 19.7 Example

`toa.yaml`:

```yaml
toa: 1
type: lib
license: CC0-1.0
title: TOA official library, 2026-12
base: lib_3b9e5c1d7a2f4e6b8c0d9a1e3f5b7c9d2e4f6a8b
dependencies:
  toa:
  - ckt_1ec6249c0d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a
  - ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5
  - tbn_ad96a1470e2d4c6b8a9f1e3d5c7b9a0e2f4d6c8b
```

`lib.yaml`:

```yaml
members:
  ckt_1ec6249c0d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a: {label: strongarm-comp/wrap-lee.g2, group: strongarm-comp}
  ifc_945cdda7d9b4c0f6a2e1d3b5c7a9e0f1d2c3b4a5: {label: strongarm-comp, group: strongarm-comp}
  tbn_ad96a1470e2d4c6b8a9f1e3d5c7b9a0e2f4d6c8b: {label: strongarm-comp/offset-ramp.g1, group: strongarm-comp}
```

## 20 Type specification `lay`: layout

A layout object holds either parametric layout source code in Laylark `0.2` (`kind: laylark`) or a static GDSII binary layout (`kind: gds`). All layouts share the single registered prefix `lay` rather than format names such as `gds` or `oas` (chapter 9). The root of `lay.yaml` requires only an open `kind` identifier and carries no `toaSealedManifest`, so drafts may refer to drafts and sealing replaces their names automatically (7.1). Version `0.3` adds no `kind` field to `ckt`, and leaves signoff evidence kinds (`drc`, `lvs`) and post-layout netlist objects (`pex`) to later versions (Annex C).

### 20.1 Manifest, dependencies and division of responsibilities

- **`dependencies.toa`:** lists every object named at a `toaDependency` place in `lay.yaml` (3.5), **including all public transitive process-class ancestors named in `techmap`**. In a chain such as `TargetPdk -> AnonIface1 -> StdCmosRoute -> StdCmos -> BaseTech`, both `StdCmosRoute` and `StdCmos` are named directly through `source.object` in `techmap` and must appear in `dependencies.toa` (3.3.2), whereas `uses` lists only direct cross-root mount slots.
  - When tidying before publication (5.2, 5.3), `toa` fills in the repository's public git address for dependencies kept in the library being published even if they previously had only `local` sources; for an out-of-library ancestor that has no public git source left after `local` sources are stripped, only an `object` line remains and is reported. Whether a recipient can fetch the full public ancestor tree therefore depends on a usable public source existing in sidecar `.source.jsonl` files, workspace or library source lists, or a local cache. Pre-publication checks should specifically warn when an out-of-library process ancestor in `techmap` lacks a public git source.
- **`dependencies.file`:** lists every external single file name referenced by `uses`, `gds`, `entries.*.netlists`, `techmap` and `file` in `kind: gds`, together with any secondary files explicitly registered by the author under 3.3.1.
  - **Transitive boundary of external files:** locking a representative external file in `dependencies.file` with `sha256` fixes only that file's own bytes and cannot automatically lock unrecorded secondary files that the external file loads or includes. Objects intended for public sharing should therefore use TOA objects throughout, ensure that external files have no secondary dependencies, or list every secondary file with its fingerprint in `dependencies.file` as well; every secondary file listed in `dependencies.file` is reverse-checked against the physical bytes actually loaded or included at assembly time (20.6).
- **`references.toa`:** holds optional weak associations that do not pull objects during dependency fetching (3.3), such as pointing a static `kind: gds` object back to the `kind: laylark` object from which it was evaluated (never `base`, 3.4), or recording a related `ckt` without pulling its circuit dependency tree.
- **Confidentiality and raw layer numbers:** writing raw layer numbers such as `layer(L, D)` in Laylark source is not a hard sealing error, since private libraries and open-source process implementations use them legitimately. Pre-publication disclosure relies on `toaDisclose` (chapter 9, chapter 11) to list sensitive external file names, netlist sections and process strings to the author—`toaDisclose` only displays values and performs neither automatic redaction nor any confidentiality guarantee—together with `"external"` slots, `toa-lay sanitize` (20.3) and optional Laylark cleanliness warnings (20.5).

| Concern | TOA `0.3` (object and assembly layer) | Laylark `0.2` (language and evaluation engine) |
|---|---|---|
| Object versioning, content hash and integrity | `lay_<sha1>`, `base`, `history.json`, `dependencies.toa`, `dependencies.file` and `toa verify` | No `package`, `version`, `package_md5` or `laylark.lock.json`; reads only actually loaded `.lyk` files and records per-file byte MD5 digests in reports and evidence |
| Cross-module dependencies and name isolation | `uses` in `lay.yaml` maps a local `<slot>` to `lay_<hash>`, `{file}` or `external`; assembly compiles the tree into `roots.<id>.mounts` | Source writes `load("@<slot>/<rel>.lyk", "Sym")` or `waiver(target="@<slot>/...")`, where `<slot>` is strictly local to the caller root; `arg_hash()` strips `root_id` and `label` |
| Class mapping, anonymous processes and porting | `techmap` records the process-class projection DAG up to `BaseTech` and its sources; assembly compiles `--override` and `--raw-override` into `load_overrides` | `eval-config.json` (`"schema_version": "0.2"`) applies single-hop non-transitive `load_overrides`; modules export real class names without mandatory `tech_interface` or `tech_impl` aliases |
| External netlist supply | `entries.<file:func>.netlists` binds logical netlist names to `ckt_<hash>` or an external `file`; assembly expands `ckt` portably and writes `netlist_map` | `netlist_map` replaces the entire configuration of a declared logical name with authorized external `roots` (zero copy into `src/`), and `check-evidence.json` embeds `netlist_snapshots` |
| Organization of `class` definitions across files | Type check reports a content-check error if a file with a module-top `@cell` or `@entry` embeds a `BaseTech` subclass (including cross-file inheritance), warns on plain `class` definitions, and permits `@cell` methods inside a process class body | The language itself does not force one `class` per file, preserving single-file test convenience |

### 20.2 Type file `lay.yaml`, portable patterns and marks

- **Root and open `kind`:** `types/lay.schema.json` requires only `kind` (`^[a-z][a-z0-9_\-]*$`) at the root, without `additionalProperties: false` and without `toaSealedManifest`. Unknown `kind` values pass the field definition, keep their files and hashes unchanged, and skip type content checks (16.2, 17.2).
- **Known `kind` branches:** `laylark` and `gds` are specified in top-level `allOf` / `if` / `then` branches; each `then` sets `additionalProperties: false` and re-lists `kind` in its `properties` so the root `kind` is accepted, while readers of sealed objects still ignore unknown extension fields (3.5). All field names are single lowercase English words without underscores.
- **Dynamic mappings:** `uses`, `gds`, `cells`, `classes`, `entries`, `techmap`, `entries.*.netlists` and `tops` all validate keys through `propertyNames` and values through `additionalProperties` (never `patternProperties` paired with `additionalProperties: false`), so lenient reading still validates values and collects `toaName` and `toaDisclose` marks.
- **Mutually exclusive `oneOf` branches:** wherever `oneOf` distinguishes an object-name string, a constant string (`"external"` or `"anonymous"`) and a mapping, every object-name string branch explicitly sets `"type": "string"`, its exact `pattern` and `"maxLength": 64` alongside `toaName`, `toaDependency` and `toaPrefix`; `"external"` and `"anonymous"` are separate unmarked `const` branches; every mapping branch explicitly sets `"type": "object"` and `"additionalProperties": false` (and excludes sibling discriminator keys), preventing non-strings or hybrid mappings from matching multiple branches or creating mark conflicts.

| Element | Portable pattern (chapter 9 subset) | Meaning |
|---|---|---|
| Public `.lyk` path | `^([A-Za-z0-9]([A-Za-z0-9._\-]{0,62}[A-Za-z0-9_\-])?/)*[A-Za-z0-9]([A-Za-z0-9._\-]{0,59})?\.lyk$` | At most 64 characters per segment, no leading `.`, no `.git`, and no segment starting with `_` |
| Any in-root `.lyk` path | `^([A-Za-z0-9_]([A-Za-z0-9._\-]{0,62}[A-Za-z0-9_\-])?/)*[A-Za-z0-9_]([A-Za-z0-9._\-]{0,59})?\.lyk$` | Allows segments starting with `_`; used by `entries` and `techmap.*.source.self` |
| Normalized relative POSIX path | `^[A-Za-z0-9_]([A-Za-z0-9._\-]{0,62}[A-Za-z0-9_\-])?(/[A-Za-z0-9_]([A-Za-z0-9._\-]{0,62}[A-Za-z0-9_\-])?)*$` | In-object file path (`path` of `kind: gds`) and `gds` keys; no leading `/`, `./`, `..` or `.git` |
| Public exported symbol | `^[A-Za-z][A-Za-z0-9_]*$` | Laylark identifier not starting with `_`; reserved keywords are excluded by a text hard rule |
| Any in-root symbol or `TechKey` | `^[A-Za-z_][A-Za-z0-9_]*$` | Allows `_` prefix; `techmap` keys, `classes.*.tech` and `entries.*.tech` also forbid `"BaseTech"` |
| Local slot name `<slot>` | `^[A-Za-z0-9_][A-Za-z0-9_\-]*$` | Matches Laylark `0.2` slot syntax character for character |
| Public `cells` / `classes` key | `^([A-Za-z0-9]([A-Za-z0-9._\-]{0,62}[A-Za-z0-9_\-])?/)*[A-Za-z0-9]([A-Za-z0-9._\-]{0,59})?\.lyk:[A-Za-z][A-Za-z0-9_]*$` | `"<pub_file.lyk>:<Symbol>"` |
| `entries` key | `^([A-Za-z0-9_]([A-Za-z0-9._\-]{0,62}[A-Za-z0-9_\-])?/)*[A-Za-z0-9_]([A-Za-z0-9._\-]{0,59})?\.lyk:[A-Za-z_][A-Za-z0-9_]*$` | `"<file.lyk>:<FuncName>"`, allowing `_` path segments and `_` function names within the same root |
| Single file name in `dependencies.file` | `^[^/\\"\u0000-\u001f\u007f-\u009f\u2028\u2029\ufeff]+$` | Combined with `not: {enum: [".", ".."]}` |
| External GDS structure name | `^[^\u0000-\u001f\u007f-\u009f\u2028\u2029\ufeff]+$` | Non-empty Unicode string without control characters (`tops` keys and `gds.*.tops` items) |
| Logical netlist name | `^[^\u0000-\u001f\u007f-\u009f\u2028\u2029\ufeff]+$` | Non-empty string without control characters (`entries.*.netlists` keys) |
| Lowercase MD5 digest | `^[0-9a-f]{32}$` | Optional 32-digit hexadecimal `md5` for external GDSII files |

- **Object-tree checks beyond regular expressions:** regular expressions check lexical form and segment length only; they do not replace 3.1. Every path referring to a file inside the object (the file part of `cells`, `classes` and `entries`, `techmap.*.source.self`, and `path` of `kind: gds`) as well as every `gds` staging key must also pass per-segment 3.1 checks (rejecting Windows reserved device names such as `CON`, `com0` or `CON.gds`, `..` and control characters), per-segment object-name and draft-name checks (rejecting nested object or draft names such as `lay_draft-a/foo.gds`), and directory-level case-collision checks, with in-object paths checked for exact-case file existence. `techmap.*.source.{object,file,slot}.path` uses the public `.lyk` path pattern.
- **Frozen common rules and YAML quoting:** all dynamic mapping keys and non-`toaName` strings remain subject to the frozen core:
  1. Any value or mapping key outside `toaName` places whose whole string has the form of a draft name (2.4, such as an external GDS structure literally named `lay_draft-a`) fails sealing even when quoted.
  2. Every YAML mapping key as written, quotes included, is at most 1024 characters long (3.2.3).
  3. If a legacy external GDS `STRNAME` hits either frozen rule or contains control characters or non-UTF-8 bytes, it may be omitted from `tops` (or `gds.*.tops`) and reported by the tool without blocking encapsulation of the GDS file.
  4. Under 3.2.3, `main.lyk:main` contains neither `": "` nor a trailing colon and need not be quoted; scalars or keys starting with a digit, `+`, `-` or `.` (such as `'01_top.lyk:main'`), matching `y`, `n`, `yes`, `no`, `on`, `off`, `true`, `false` or `null` in any case, equal to `=` or `<<`, or starting with `- ? : , [ ] { } # & * ! | > ' " % @` or `` ` `` must be quoted (and quoting names such as `'$TOP'` is recommended).

| `kind` | Place in `lay.yaml` | `toaName` | `toaDependency` | `toaPrefix` | `toaDisclose` |
|---|---|---|---|---|---|
| `laylark` | `uses.*` (string branch) | `object` | `true` | `lay` | — |
| `laylark` | `uses.*.file` | — | — | — | `true` |
| `laylark` | `gds.*.object` | `object` | `true` | `lay` | — |
| `laylark` | `gds.*.file` | — | — | — | `true` |
| `laylark` | `cells.*.ifc` | `object` | `true` | `ifc` | — |
| `laylark` | `cells.*.ckt` | `object` | `true` | `ckt` | — |
| `laylark` | `entries.*.netlists.*` (string branch) | `object` | `true` | `ckt` | — |
| `laylark` | `entries.*.netlists.*.ckt` | `object` | `true` | `ckt` | — |
| `laylark` | `entries.*.netlists.*.file` | — | — | — | `true` |
| `laylark` | `entries.*.netlists.*.section` | — | — | — | `true` |
| `laylark` | `techmap.*.source.object` | `object` | `true` | `lay` | — |
| `laylark` | `techmap.*.source.file` | — | — | — | `true` |
| `gds` | `file` | — | — | — | `true` |
| `gds` | `tops.*.ifc` | `object` | `true` | `ifc` | — |
| `gds` | `tops.*.ckt` | `object` | `true` | `ckt` | — |
| `gds` | `process` | — | — | — | `true` |

### 20.3 Parametric layouts: `kind: laylark`

| File or directory | Requirement | Content |
|---|---|---|
| `toa.yaml` | must | The manifest (`toa: 1`, `type: lay`) |
| `lay.yaml` | must | The type file (`kind: laylark`) |
| `history.json` | when `base` is written | Its lineage (3.4) |
| `src/` | must | The Laylark `0.2` mount root: holds at least one `.lyk` file, and may hold small public data files (such as display style JSON referenced by `tool_config` or small public embedded GDS files) |
| `README.md` | should | Design notes, parameter usage, process assumptions and known limitations |
| `LICENSE…` | when `license` uses `LicenseRef-` | Full licence text (3.2.2) |

- **Why `src/` is a subdirectory:** assembly points `roots.<id>.path` at `lay_<hash>/src`, keeping `toa.yaml`, `lay.yaml`, `history.json`, `README.md` and `LICENSE…` strictly outside the Laylark mount root; every in-object `.lyk` relative path in `lay.yaml` is relative to `src/`. Derived GDS outputs from evaluating Laylark are never stored inside a `kind: laylark` object, and this standard sets no arbitrary file-size threshold.

| Field | Requirement | Value | Meaning |
|---|---|---|---|
| `kind` | must | `laylark` | Parametric Laylark layout object |
| `language` | must | `laylark_0_2` | Exact Laylark `0.2` file-marker identifier (aligned exclusively to Laylark `0.2` with `from __future__ import laylark_0_2` and the `1,191`-byte UTF-8 LF prelude of MD5 `7095291bba5ab78d7a3f0021c7bbeb1b`; `laylark_0_1` and leading zeros are rejected) |
| `uses` | may | mapping `<slot>` to `lay_<hash>`, `{file: "<dep_file>"}` or `"external"` | Cross-root slots referenced by `load("@<slot>/...", ...)` and `waiver(target="@<slot>/...")` |
| `gds` | may | mapping `"<norm_rel_path>"` to `{object: "lay_<hash>"}` or `{file, size, md5?, tops?}` | External GDSII files referenced by `gds_file(...)` outside `src/` |
| `cells` | may | mapping `"<pub_file.lyk>:<CellName>"` to `{tech, minreq?, ifc?, ckt?}` | Module-top `@cell` definitions exported for cross-root `load`, single-cell evaluation and indexing |
| `classes` | may | mapping `"<pub_file.lyk>:<ClassName>"` to `{tech?: <TechKey>}` | Exported classes (plain static classes and `BaseTech` process classes), written under their actual exported names |
| `entries` | may | mapping `"<file.lyk>:<FuncName>"` to `{tech, minreq?, netlists?}` | Directly runnable module-top `@entry` functions |
| `techmap` | may | mapping `<TechKey>` to `{abstract, source, bases}` | Process-class projection DAG up to `BaseTech` for all process classes involved in the object |

- **`kind: laylark` has neither `role` nor `package`:** resources are declared directly through `cells`, `classes` and `entries`, and dependencies through `uses`, `techmap` and `gds`.
- **Semantics of the fields of `kind: laylark`:**
  1. **`uses` (local slot table):** each `<slot>` is strictly local to this object, so different `lay` objects may use the same `<slot>` name (such as `pdk` or `util`) without conflict; cycles among root-level `mounts` are valid and only actual module-level `load` cycles fail (`E4-5`). A `"lay_<hash>"` value binds to another `kind: laylark` object; `{file: "<dep_file>"}` binds to an item of `dependencies.file` naming a top-level representative `.lyk` file in a private local directory whose canonical physical parent directory becomes the mount root at assembly time (subject to the secondary-file boundary in 20.1); `"external"` leaves an unlocked slot outside `dependencies.file` to be supplied at assembly time by `--mount`, `--override` or `--raw-override`.
  2. **`gds` (external GDS map):** keys are normalized relative POSIX paths (`./foo.gds` and `foo.gds` both normalize to `foo.gds`); small public GDS files kept inside `src/` are found first in the caller's directory and need not be listed here. `{object: "lay_<hash>"}` names a `kind: gds` object; `{file, size, md5?, tops?}` names an item of `dependencies.file` (`size` is a non-negative byte count and `tops` is a duplicate-free list of external `STRNAME` strings; omitting `sha256` in `dependencies.file` makes it an unlocked external input under chapter 9 and 20.4).
  3. **`cells` (exported `@cell` table):** each key `"<pub_file.lyk>:<CellName>"` has no `_`-prefixed segment or symbol, and `<CellName>` **must be directly defined at the module top level of `<pub_file.lyk>`** (facade assignment re-exports must not be listed in `cells`, ensuring both cross-root `load` and direct single-cell location). `tech` (required, a `TechKey` or `"BaseTech"`, or a non-empty duplicate-free list of them for `@cell(tech=(A, B))`) matches the `@cell(tech=...)` binding in source. `minreq` (optional non-empty duplicate-free list of `TechKey` or `"BaseTech"`) is an advisory hint for search and porting only, never a proof of compatibility or a substitute for Laylark `0.2` runtime checks. `ifc` names the implemented `ifc_<hash>`; `ckt` names the corresponding `ckt_<hash>` (its single top `subckt`, indicating design correspondence rather than proof that LVS passed). When both `ifc` and `ckt` are written, `cell.ifc == ckt.ifc` must hold; writing only `ckt` implies `ckt.ifc`.
  4. **`classes` (exported class table):** each key `"<pub_file.lyk>:<ClassName>"` uses the actual exported class name (no `_` segment or `_` symbol) and may be either a direct top-level `class` definition or a public facade assignment re-export. Plain non-`BaseTech` static classes are written `{}` without `tech`; `BaseTech` process classes **must** write `tech: <TechKey>` (never `{}` and never `"BaseTech"`), naming a node of `techmap` (when defined in `<pub_file.lyk>`, `source.self == <pub_file.lyk>` and `(source.symbol ?? <TechKey>) == <ClassName>`; when re-exported by a facade assignment, traceable to the original defining class).
  5. **`entries` (runnable `@entry` table):** each key `"<file.lyk>:<FuncName>"` may use `_` path segments and `_` function names within the same root, and `<FuncName>` **must be an `@entry` function directly defined at the module top level of `<file.lyk>`** (facade assignment re-exports are forbidden so Laylark `E5-5` cannot occur). `entries` never carries `ifc` or `ckt`. `tech` (required string, not `"BaseTech"`) names an `abstract: false` concrete process class in `techmap` matching `@entry(tech=...)`. `minreq` is advisory only. `netlists` maps each non-empty logical netlist name declared in `@entry(netlists=...)` to one of three mutually exclusive forms compiled into `netlist_map`: `"ckt_<hash>"` (starting dialect chosen from the reachable netlist closure: `"spectre"` if any `.scs` file is present, else `"spice"` by Annex D.1), `{ckt: "ckt_<hash>", format?: "spice"|"cdl"|"spectre"}` (**`section` is forbidden**, because portable assembly writes a unsectioned top include file on which passing `section` fails in Laylark), or `{file: "<dep_file>", format?: "spice"|"cdl"|"spectre", section?: "<str>"}` (`file` and `section` carry `toaDisclose: true`; if `format` is omitted, `"format"` stays omitted in `netlist_map` rather than guessed from the file extension).
  6. **`techmap` (process-class projection DAG and sources):** `techmap` records the **process-class projection DAG** of all `BaseTech` subclasses involved in the object; plain non-`BaseTech` mixin base classes (such as `HelperMixin` in `class Pdk(BaseTech, HelperMixin)`) are excluded from `techmap` and `bases`. Keys forbid `"BaseTech"` and use the class name referenced in source unless two process classes from different origins collide in the same `lay.yaml`, in which case the importer renames the local key and records the exported name in `source.symbol` (exporters always keep real class names). Each entry has `abstract` (boolean), `bases` (non-empty duplicate-free list in declaration order of other `techmap` keys or `"BaseTech"`), and `source` in one of five forms:
     - `{self: "<file.lyk>", symbol?: "<ClassName>"}`: defined in `src/<file.lyk>` of this object (`symbol` defaults to `<TechKey>`);
     - `{object: "lay_<hash>", path: "<pub_file.lyk>", symbol?: "<ClassName>"}`: exported by another public `lay` object (used identically for direct and transitive ancestors; `path` and `symbol` forbid `_` prefixes);
     - `{file: "<dep_file>", path?: "<pub_file.lyk>", symbol?: "<ClassName>"}`: from a private root in `dependencies.file` (`path` forbids `_` segments; if written, that file must exist inside the mounted root directory and match the `load` target; if omitted, it defaults to the actual file name of `<dep_file>` inside the mounted directory after file-line mapping, failing check or assembly if a local file-line rename disagrees with the `load` path in source);
     - `{slot: "<slot>", path: "<pub_file.lyk>", symbol?: "<ClassName>"}`: loaded via `load("@<slot>/<path>", ...)` from an `"external"` slot in `uses` (`path` and `symbol` forbid `_` prefixes);
     - `"anonymous"`: an elided intermediate private process class, or the downstream projection of an `_`-private process ancestor inside an upstream root (preserving edges to the nearest public ancestors).
  7. **Nominal class identity, facade re-export tracing and full-source C3 linearization:** class equivalence, duplicate `bases` checks, compatibility (`requires ⊆ provides`, never relaxed upward to parent interfaces) and whole-tree `--override` matching are all decided by tracing static facade assignment re-exports (such as `load("./iface.lyk", _I="I"); PublicI = _I`) back to the **actual defining class identity** `(defining_root_id, defining_file, defining_class_name)` (plus `"BaseTech"`), never assuming two keys or facade paths are distinct without tracing; when an unreadable external module prevents proving whether two exports share an origin, tools record `unchecked` rather than asserting inequality, and two items in one `bases` list must not resolve to the same defining identity. Because omitting plain non-`BaseTech` mixin base classes can change diamond C3 merge order in either direction (causing both false positives and false negatives), **C3 linearization (`E3-9`) must never be asserted to pass or fail from the `techmap` projection alone**: tools run C3 verification if and only if the complete source class graph (plain mixins included) is readable, and otherwise record `unchecked`.
- **Private process sanitization and the two workflows:**
  - **Mode B (recommended, external slot from draft onward, identical hash internally and publicly):** source imports a neutral slot and class name (such as `load("@pdk/tech.lyk", "TargetPdk")`) with `uses.pdk: external` and `techmap.TargetPdk.source: {slot: pdk, path: tech.lyk}`. Internal runs pass `--override` locally outside the repository, and the sealed `lay_<hash>` is published unchanged.
  - **Mode A (internally sealed `dependencies.file`, sanitized into a new draft before publication):** internal objects bind `uses.pdk: {file: ...}`. Before publishing, `toa-lay sanitize LAY -o DRAFT_DIR [--redact-tech KEY...] [--strip-entries FILE...] [--drop-file DEP_FILE...]` writes a **brand-new draft directory** (`lay_draft-<tag>`, never mutating the sealed object and omitting the private object from `base` and `history.json` by default):
    1. rewrites specified private `uses` slots from `{file: ...}` (or private `lay_*`) to `external`;
    2. rewrites specified private `techmap` nodes from `{file: ...}` or `{object: ...}` to `{slot: ..., path: ...}` or `"anonymous"` (preserving `bases` edges to public ancestors) and cleans up linked private `uses` bindings that are no longer valid;
    3. when `--strip-entries FILE` removes private entry files, removes references to them across `entries`, `source.self`, `cells`, `classes` and `gds`, reports related `references`, and **statically verifies that no remaining `.lyk` file in `src/` still has a `load` pointing to a removed file** (failing rather than writing a broken draft if any reference remains);
    4. **cleans `dependencies.toa` and `dependencies.file` conservatively:** removes only items statically proven to belong solely to redacted or stripped entries (or explicitly named by `--drop-file`), while **retaining by default** any extra secondary files registered under 20.1 that are not directly named in `lay.yaml` and listing them (along with any shared dependencies still referenced elsewhere) for human confirmation;
    5. runs `toa-lay check` hard rules on the generated draft and fails if any hard rule fails;
    6. performs no source AST rewriting and makes no NDA guarantee, explicitly reporting remaining source risks (such as private `load` paths, coordinates, `layer(L, D)` calls, member names and comments) for the author to review before running `toa seal` and `toa source --publish`.

### 20.4 Static binary layouts: `kind: gds`

| Field | Requirement | Value | Meaning |
|---|---|---|---|
| `kind` | must | `gds` | Static GDSII binary layout object |
| `path` | mutually exclusive with `file` | normalized relative POSIX path inside the object | Small public GDSII file stored directly inside the object |
| `file` | mutually exclusive with `path` | single file name in `dependencies.file` (`toaDisclose`) | Large or NDA-restricted external GDSII file |
| `size` | must with `file`; may with `path` | non-negative integer | Byte length of the GDSII file (when written with `path`, must equal the actual file size) |
| `md5` | may | 32 lowercase hexadecimal digits | Optional content digest matching Laylark `gds_file(..., md5=...)` (written only when public disclosure is permitted) |
| `tops` | may | mapping `<StrName>` to `{ifc?: "ifc_<hash>", ckt?: "ckt_<hash>"}` | Exported top-level GDSII structures and their corresponding `ifc` and `ckt` |
| `process` | may | string (`toaDisclose`) | Human-readable process label, for display only |

- **Locked pointers versus unlocked external inputs (applies equally to `gds.*.file` in `kind: laylark`):**
  1. **Locked external GDS (default):** the matching `dependencies.file` entry carries `sha256` together with `size` in `lay.yaml`, locking the exact bytes (with `md5` optional for Laylark interoperability).
  2. **Unlocked external input (NDA exception):** `sha256` is omitted in `dependencies.file` while `size` is still required in `lay.yaml` (writing `match` in `dependencies.file` is recommended under 3.3.1 to avoid a missing-fingerprint warning). The object name **does not fix** the external GDS bytes and provides no cross-environment byte-for-byte reproducibility guarantee.
- **External `STRNAME` range:** `tops` keys allow any non-empty Unicode string without control characters (covering legacy external names containing `.`, `$`, `-`, `?` or exceeding 32 characters). Names containing control characters or non-UTF-8 bytes, or hitting the frozen 2.4 draft-name ban or 3.2.3 1024-character key limit, may be omitted and reported without blocking encapsulation (20.2).
- **Files and derivation:** a `kind: gds` object holds `toa.yaml`, `lay.yaml`, `history.json` (when `base` is written), the single file at `path` (when embedded), `README.md` and `LICENSE…`. When derived from evaluating a `kind: laylark` object, it records the source `lay` object in `references.toa` with a `note` rather than `base`. Because general repository tools may read in-object files into memory as a whole, large GDSII payloads should use `file` rather than `path`.

### 20.5 Type check and readable name

- **Suggested readable name (`label`, 6.2):** when `cells` (or `tops` in `kind: gds`) names a single unique `ifc` that can be found locally, tools suggest `<module>/<short>.g<gen>`; otherwise `<short>.g<gen>`.
- **Type check for `kind: laylark`:**
  1. `lay.yaml` satisfies `types/lay.schema.json` (including `language == "laylark_0_2"` and all `toaName`, `toaDependency` and `toaPrefix` marks), and every `file` in `uses`, `gds`, `entries.*.netlists` and `techmap` is listed in `dependencies.file`.
  2. `src/` exists and contains at least one `.lyk` file.
  3. Every file path in the keys of `cells`, `classes` and `entries` passes 3.1 path, per-segment object/draft-name and exact-case existence checks inside `src/`; `cells` and `classes` keys contain no `_`-prefixed segment or symbol; no symbol name is a Laylark reserved keyword; every key of `gds` passes 3.1 path and per-segment object/draft-name checks.
  4. In `cells`, whenever both `ifc` and `ckt` are written and `ckt` is readable locally, `cell.ifc == ckt.ifc`.
  5. `techmap` has no `"BaseTech"` key, forms an acyclic DAG in which every node reaches `"BaseTech"` along `bases`, and has no duplicate resolved defining class identities within any single node's `bases`; every `TechKey` referenced by `cells`, `classes` and `entries` is defined in `techmap` (or is `"BaseTech"`, except in `classes.*.tech` and `entries.*.tech`); every `entries.*.tech` node has `abstract == false`; every `source.slot` is declared `"external"` in `uses`; every `source.self` file passes 3.1 checks and exists in `src/`.
  6. Whenever a `lay_*` object named in `uses` or `gds` is readable locally, `uses` targets have `kind == "laylark"` and `gds` targets have `kind == "gds"`.
  7. No extra files exist outside the table in 20.3, and file `SPDX-License-Identifier` headers agree with `license` in `toa.yaml` (3.2.2, 3.5).
  8. Every `.lyk` file under `src/` is valid UTF-8 whose first non-docstring statement (after optional blank lines, `#` comments and at most one plain string-literal module docstring) is `from __future__ import laylark_0_2`.
  9. **Placement of `class` definitions across files:** for every `.lyk` file under `src/` that contains a **module-top `@cell` or `@entry`**, tools statically trace all module-top `class` definitions and their base-class chains (across same-file inheritance, aliased `load`, facade re-exports, in-root `_` modules and `techmap` of locally readable upstream `lay` objects): any class provably inheriting from `BaseTech` fails this content check; if an unreadable external base prevents deciding whether a class inherits from `BaseTech`, tools record `unchecked` with the reason rather than downgrading silently to a warning. Class-body `@cell` methods inside a `BaseTech` class definition file are not module-top `@cell` functions and pass.
  10. Scanning all `load("@<slot>/<rel>.lyk", ...)` calls and statically resolvable `waiver(target="@<slot>/...")` calls under `src/`, every `<slot>` is declared in `uses` and `<rel>` has no `_`-prefixed segment; non-literal dynamic `waiver` targets are recorded as `unchecked`.
  11. **Resource eligibility and bidirectional local metadata consistency:** every `<file.lyk>:<FuncName>` in `entries` is directly defined at top level of `<file.lyk>` as `@entry` (no facade re-exports); every `<pub_file.lyk>:<CellName>` in `cells` is directly defined at top level of `<pub_file.lyk>` as `@cell`; every `<pub_file.lyk>:<ClassName>` in `classes` is either a direct top-level `class` or a valid public assignment re-export. Statically resolvable `@cell(tech=...)` and `@entry(tech=...)` bindings match `cells.*.tech` and `entries.*.tech`. All locally resolvable classes (`classes` and `techmap.*.source.self`) are checked bidirectionally: exported `BaseTech` subclasses carry `tech` in `classes` while plain classes are `{}`; `@abstract` matches `techmap.*.abstract`; projected `BaseTech` bases and their order match `techmap.*.bases`; locally defined `classes.<file>:<ClassName>.tech` nodes satisfy `source.self == <file>` and `(source.symbol ?? <TechKey>) == <ClassName>`; for `techmap.*.source.file`, when local file lines are available, the target path exists in the mounted directory and exports the symbol.
  12. **Upstream consistency and full-source C3 check:** when upstream `lay_*` objects in `techmap` are readable locally, their exported file, class name, `abstract` flag and projected `bases` edges match; **if and only if** the complete source class graph (including all plain non-`BaseTech` mixin bases) is readable locally, C3 linearization is checked (`E3-9` fails the content check), whereas projection-only or `anonymous`/unreadable external gaps are recorded as `unchecked`.
  13. When a conforming Laylark `0.2` executable is available on `PATH`, tools invoke its read-only `--json` static check (and optional cleanliness check) with an absolute path and timeout; if absent or older than `0.2`, tools record `unchecked` and never skip silently.
  14. **Warnings (do not block sealing):** a file with a module-top `@cell` or `@entry` embeds a class confirmed not to inherit from `BaseTech`.
  15. Source calls `gds_file(...)` with a literal relative path absent from both the caller's directory and `gds`.
  16. An external `gds.*.file` entry omits `sha256` in `dependencies.file` (warning that it is an unlocked external input, alongside 3.3.1 if `match` is also absent).
  - **Hard rules for `kind: laylark`:** items 1 to 6 (never bypassed by `-f`, 3.5); **content checks:** items 7 to 13 (errors by default at sealing, bypassable with `-f`); **warnings:** items 14 to 16.
- **Type check for `kind: gds`:**
  - **Hard rules:** `lay.yaml` passes `types/lay.schema.json` (`path` XOR `file`, `size` present with `file`); `path` passes 3.1 checks and exists with exact case as a regular file inside the object; `file` is listed in `dependencies.file`; `tops` entries satisfy `ifc == ckt.ifc` when `ckt` is readable locally.
  - **Content checks:** no extra files exist outside 20.4; `SPDX-License-Identifier` headers agree with `license`; for `path` (and for `file` when available locally via file lines; otherwise recorded as `unchecked`), `size` and `md5` match the actual bytes and a shallow 6-byte GDSII `HEADER` screen verifies at least 6 bytes starting with `00 06 00 02` followed by a valid 2-byte version number; if a shallow `BGNSTR`/`STRNAME` scanner is available and the file is readable, every key of `tops` is verified to exist in the GDS library, otherwise recorded as `unchecked`.
  - **Warnings:** an external `file` whose `dependencies.file` entry omits `sha256` warns that it is an unlocked external input.

### 20.6 Assembling for Laylark `0.2`

```text
toa lay assemble LAY [-o DIR] [-n] [--spec FILE.json]
  [--entry FILE:FUNC
    | --cell FILE:CELL --tech TARGET:FILE:CLASS --dbu UM --grid UM
      [--name STRNAME] [--args JSON] [--kwargs JSON] [--bind-netlist LOGICAL:SUBCKT]]
  [--mount [CALLER_ROOT:]SLOT=LAY|DIR]...
  [--override [CALLER_ROOT:]TECH_KEY=TARGET:FILE:CLASS]...
  [--raw-override CALLER_ROOT[:CALLER_FILE]:FROM_PATH:FROM_SYMBOL=TARGET:TO_PATH:TO_SYMBOL]...
  [--netlist LOGICAL=CKT|FILE]...
  [--gds-name ROOT=PATTERN:TEMPLATE]...
  [--gds-file RELPATH=LAY|FILE]...
```

- **CLI delimiter boundaries and `--spec FILE.json`:**
  - In `--mount`, `--override`, `--raw-override`, `--netlist` and `--gds-file`, `=` must appear **exactly once** (`0` or `>= 2` occurrences, such as `--netlist sch=v2=foo.sp`, are rejected with instructions to use `--spec FILE.json`).
  - The left-hand side of `--raw-override` split on `:` must contain **exactly `2` colons** (`CALLER_FILE` omitted) or **exactly `3` colons** (`CALLER_FILE` present); paths containing `:` require `--spec FILE.json`.
  - `--gds-name ROOT=PATTERN:TEMPLATE` requires `=` **exactly once** and `:` in `PATTERN:TEMPLATE` **exactly once**; `--bind-netlist LOGICAL:SUBCKT` requires `:` **exactly once**.
  - `TARGET:FILE:CLASS` and `TARGET:TO_PATH:TO_SYMBOL` split from the right on the last two colons (`rsplitn` of `3`), accommodating a Windows drive-letter colon in a local directory target (such as `<drive>:/pdk/dir:tech.lyk:Tech`) while verifying that `FILE` / `TO_PATH` contains no `:` and `CLASS` / `TO_SYMBOL` is a valid identifier.
  - `--spec FILE.json` is a duplicate-key-free JSON object (unknown keys rejected) with optional keys `entry`, `single_cell` (`file`, `cell`, `tech`, `dbu`, `grid`, `name?`, `pos_args?`, `args?`, `netlist_binding?`), `mounts` (`[{"caller_root"?, "slot", "target"}]`), `overrides` (`[{"caller_root"?, "tech_key", "target", "file", "class"}]`), `raw_overrides` (7-field objects), `netlists` (same mutually exclusive 3-branch union as `entries.*.netlists`, forbidding `section` with `ckt`), `gds_names` (`{root_id -> [{"pattern", "template"}]}`) and `gds_files` (`{rel_path -> target}`). Duplicate entries within `--spec` or any conflicting binding between `--spec` and CLI flags fail immediately without silent overriding. `--entry` and `--cell` are mutually exclusive; when neither is passed and `entries` has exactly one entry, that entry is selected.
- **Compilation rules for `eval-config.json` and `toa-run.json`:**
  1. **Three-layer separation, draft debug mode and reverse physical check of secondary files:**
     - **Layer 1 (object verification versus `roots` registration):** the target `LAY` and every TOA object introduced via CLI or `--spec` are verified recursively along `dependencies.toa` (hash verification per 7.4, hard rules of known types, and rejection of unknown `dependencies` columns). Among verified objects, **only `kind: laylark` objects are registered in `roots`** (`kind: gds` and `ckt` never enter `roots`, preventing Laylark `E4-10`), each unique `kind: laylark` object appearing once under `root_id = "lay_<hash>"` (or its draft name) with `path` set to the resolved absolute path of its read-only `src/`, `label` set to its readable name, and `mounts` populated from `lay_*` items in `uses` (preserving nominal class identity); local directories are deduplicated by canonical physical path. When any target or dependency is a draft, assembly runs in explicit debug mode: `toa-run.json` sets `"draft": true` and records the real `lay_draft-...` name (never forging a sealed `lay_<hash>`), warning that reproducible runs require `toa seal` first.
     - **Layer 2 (post-override reachable module closure and `waiver` fallback):** starting from `entry_file` (or `single_cell.file` and `single_cell.tech.file`), assembly traces reachable `.lyk` modules under effective `mounts` and `load_overrides`, resolving literal `load("@<slot>/...", ...)` and static literal `waiver(target="@<slot>/...")` requests (without loading modules only targeted by `waiver`). If any loaded module contains a **non-literal dynamic or aliased `waiver` call**, conservative fallback prepares and verifies all `{file: ...}` slots in that object's `uses` and fails on any unmounted `"external"` slot unless explicitly bound with `--mount` (or explicitly waived with a warning).
     - **Layer 3 (on-demand external preparation and dual-filename reverse byte verification):** only `{file: ...}` slots reached by the Layer 2 closure require matching local file lines in `workspace.source.jsonl` (deduplicated by canonical physical directory into `file_01`, `file_02`, …, or reusing `lay_<hash>` if the directory is already an enrolled `lay_<hash>/src`). For **every physical file actually loaded** inside a `file:` mount root and **every physical file included** by an external `file` netlist, assembly reverse-matches the owning object's `dependencies.file` using **both the pre-symlink canonical requested file name and the post-symlink resolved physical file name**: every matched declaration must have all declared fingerprints (`sha256`, `match`) verified directly against the bytes of the final physical file read (never skipped because a file line points elsewhere or because an in-root symlink renamed `layers.lyk` to `layers-v2.lyk`), and any coexisting file-line mapping must resolve to the same physical file or identical bytes; ambiguity, conflicting declarations or byte mismatches stop assembly immediately. Unused extra `dependencies.file` items in loaded objects are checked per 7.6 and recorded, while unloaded private modules do not block. Like 7.6, the run directory is bound to local object and file-line paths rather than relocated across machines as an archive.
  2. **`--mount` compilation:** `--mount [CALLER_ROOT:]SLOT=LAY|DIR` defaults `CALLER_ROOT` to the entry root (or `single_cell.root`) and binds `"external"` slots per caller root; attempting to overwrite a slot statically bound in `uses` or bound twice by `--mount` fails.
  3. **`--override`, `--raw-override`, Q4-B precedence and pre-write preflight:** `--raw-override` emits a 7-tuple `(caller_root, caller_file?, canonical_from_path, from_symbol) -> (to_root, to_path, to_symbol)` directly into `load_overrides`. `--override [CALLER_ROOT:]TECH_KEY=TARGET:FILE:CLASS` resolves `TECH_KEY` in `techmap` to its actual defining class identity (tracing facade re-exports for `object`, `self`, `file` and mounted `slot` sources; matching local `(owner_root, "@Sl/P", S ?? TECH_KEY)` for unmounted `slot`; rejecting `"anonymous"`). Without `CALLER_ROOT:`, the **pre-override root dependency tree** (reachable from `LAY` via static `uses` and `--mount`) is scanned while **strictly excluding newly introduced override target roots and their own dependency trees** (preventing self-referential `E4-5` cycles when an overriding implementation inherits the original interface), rewriting every normalized `load` and static `waiver` request (including aliases, `../` normalized to `./`, multi-slot aliases and `DefClass.Method` preserving `.Method`) whose pre-override target matches, in one single non-recursive hop. Precedence and conflicts follow four fixed rules:
     - multiple hits of the **same** CLI `--override` rule across files of one `caller_root` merge into **one** root-level 4-tuple `(caller_root, null, canonical_from_path, from_symbol)` (avoiding `E4-10`);
     - an explicit `CALLER_ROOT:TECH_KEY=...` rule **strictly takes precedence over and replaces** the rule expanded on that `CALLER_ROOT` from a whole-tree shorthand before writing `eval-config.json`;
     - two different rules at the same level hitting the same defining identity (whole-tree) or the same `(caller_root, canonical_from_path, from_symbol)` (per-root) fail;
     - any `--raw-override` colliding on the exact 4-tuple `(caller_root, caller_file_or_null, canonical_from_path, from_symbol)` with another `--raw-override` or expanded shorthand fails, whereas file-level (`caller_file != null`) and root-level (`caller_file == null`) rules coexist validly.
     Same-root `./P` overrides affect only `load("./P", ...)` from other modules in that root, never internal references within `P` itself. Before writing to disk, preflight validates all 7 fields of every `load_overrides` entry (registered `caller_root` and `to_root`, in-root non-escaping `caller_file`, valid `./...` or `@<slot>/...` `from_path`, non-keyword non-`_`-prefixed `from_symbol` and `to_symbol`, non-`_`-segmented `to_path` physically existing in `to_root`), permits **file-level exemptions** pointing back to the original target while checking module cycles on the **post-override actual module load graph**, checks **`load_overrides` before `mounts`** for every `load` and static `waiver` symbol (failing with `E4-9` notice if any unoverridden symbol—including sibling symbols in a multi-symbol `load`—hits an unmounted slot), and enforces all four override directions (`abstract -> abstract`, `abstract -> concrete`, `concrete -> concrete`, and `concrete -> abstract` which fails with `E18-11` if it lands on the final binding of **any `@entry` in the loaded module closure**, even an unselected one; tuples mixing concrete classes defer to call time, and class-body `@cell` methods require the exact bound receiver class).
  4. **Netlists and `netlist_map`:** a CLI `--netlist LOGICAL=CKT|FILE` (or `--spec` `netlists.<LOGICAL>`) replaces `entries.<entry>.netlists.<LOGICAL>` **as a whole** (dropping old `format`, `section` and fingerprints; duplicate CLI bindings or CLI-versus-`--spec` conflicts fail; `toa-run.json` records both original and effective bindings), and in `--entry` mode every `netlist_map` key is checked against `@entry(netlists=...)` when statically parseable. Logical names never form filesystem paths directly; staged netlists are sorted by UTF-8 byte order of logical name into `DIR/netlists/nl-0001/`, `DIR/netlists/nl-0002/`, … (`{logical -> dir}` recorded in `toa-run.json`). A `ckt_<hash>` branch runs portable relative assembly (20.7) into `DIR/netlists/nl-XXXX/` and writes in `netlist_map` `{"path": "<input.scs|input.sp|input.cdl>", "format": "<spectre|spice|cdl>", "roots": ["./netlists/nl-XXXX"]}` without `section`. An external `file` branch verifies the main file and any declared secondary included files (item 1) and defaults to authorizing its resolved parent directory `<abs_dir>` (`"roots": ["<abs_dir>"]`, preserving relative includes and optional `section`; or `"roots": ["./netlists/nl-XXXX"]` only when explicitly copied with no external includes), keeping `"format"` omitted whenever `format` is omitted in the effective binding. Nothing is ever written into `lay_<hash>/src/`.
  5. **Single-cell mode (`--cell`):** omits `entry_root`, `entry_file` and `entry_name`; verifies `FILE` inside `single_cell.root` without symlink escape (allowing in-root `_` segments) and verifies `CELL` as a non-keyword `@cell` **directly defined at top level of `FILE`**; writes `single_cell.name` from `--name STRNAME` when given and omits `name` (never `null`) otherwise; resolves `--tech` (`TECH_KEY` or `TARGET:FILE:CLASS`) to a concrete class in `roots` with symlink check, requiring no `_` path segment and a publicly exported non-`_` class name when `tech.root != single_cell.root`, and a direct top-level `class` definition when in the same root; parses `--dbu` and `--grid` directly from decimal text into exact positive rationals (never through binary64) with `grid / dbu` a positive integer, writing `{"num": "...", "den": "...", "text": "..."}`; encodes `--args` (`pos_args`) and `--kwargs` (`args`) in the TOA `0.3` external argument subset (`bool`, `string`, `null`, `{"kind": "int", "value": <int>}`, `{"kind": "num", "value": "<decimal or fraction>"}`, `{"kind": "bytes", "base64": "..."}`, JSON arrays for `list`, `{"kind": "tuple", "items": [...]}`, `{"kind": "set", "items": [...]}` with hashable items, and `{"kind": "dict", "entries": [[k, v], ...]}` with hashable keys or plain JSON objects without a `"kind"` key), rejecting with distinct messages bare JSON numbers, Laylark-forbidden function values (`E5-1`), and Laylark values outside the `0.3` encoding (`class`, `layer`, non-root `netlist_view`); writes each `--netlist` into **both** `single_cell.netlists.<LOGICAL>` (never `"roots": null`) and `netlist_map.<LOGICAL>`; and compiles `--bind-netlist LOGICAL:SUBCKT` (requiring a declared `LOGICAL`) into `single_cell.netlist_binding = {"netlist": LOGICAL, "subckt": SUBCKT}`.
  6. **External GDS byte checks, conservative static analysis and search-directory purity:** on-demand pruning of `gds:` entries applies **only** when every loaded module of an object provably uses direct literal `gds_file(...)` paths (no aliasing such as `f = gds_file`, indirect calls, `*args`/`**kwargs` or dynamic path expressions); any non-provable construct triggers conservative fallback staging and verifying **all** `gds:` entries of that object (and failing on potential undeclared conflicts with other roots), and an undeclared static `gds_file("macro.gds")` missing from the caller's directory and undeclared in its `gds:` is **never** allowed to silently resolve to another root's staged `macro.gds`. Every staged external GDS (`kind: gds` `file` and `gds.*.file`) undergoes mandatory verification of `dependencies.file` and file-line fingerprints (`sha256`, `match`) plus actual byte `size`, `sha256` and `md5` even for single-source files (unlocked files still verify `size` and any declared `match`/`md5` and are listed as unlocked in `toa-run.json`). Normalized keys must pass 3.1 path and per-segment object/draft-name checks; distinct sources mapping to the same relative path deduplicate only when their byte SHA-256 digests are identical (otherwise failing before writing, alongside case-insensitive and file/directory prefix collisions); same-directory embedded files shadowing `--gds-file` or `gds:` entries are detected and reported; before re-assembling into an existing directory, a **search-directory purity preflight** ensures `DIR/gds` and every `DIR/netlists/nl-XXXX` will hold only files explicitly prepared and verified for this run, **refusing re-assembly and leaving user files untouched** if any unmanaged extra file or symlink is present; `DIR/gds` is written as a resolved absolute path in `gds_search_paths` only when external GDS files are staged.
  7. **`gds_names` compilation:** preserves order as `[{"pattern": ..., "template": ...}]` on `roots.<id>.gds_names`, rejecting empty or duplicate `pattern` strings per root before writing.
  8. **Handoff files (`eval-config.json` and `toa-run.json`), no auto-execution:** omits empty `load_overrides` and `netlist_map` (never `null`), writes `DIR/eval-config.json` (`"schema": "laylark.eval_config"`, `"schema_version": "0.2"`) and `DIR/toa-run.json` (`"toa": "run/1"`, `"kind": "layout"`) containing a non-empty `written: [{"path": "...", "sha256": "..."}]` **strictly excluding `toa-run.json` itself** (all relative paths checked per 3.1 and per-segment object/draft-name rules) plus `draft`, target name, entry or `single_cell`, root sources, logical netlist directory and original/effective bindings, override summary, secondary-file checks, unlocked external inputs and `eval-config.json` path. Assembly never executes `laylark build` automatically (7.6).

### 20.7 Portable relative-path circuit assembly

For `ckt` netlists supplied to `toa-lay assemble` (and `toa-ckt assemble --relative`), portable circuit assembly extends `ckt` assembly (excluding testbenches, probes, `socket`, device definition files and `symbol.rnl`) with four rules:

1. **Relative POSIX include paths:** all participating netlist files across the `ckt` dependency tree are written under `src/<prefix>-<hash>/...` in the output directory, and the top summary file and every rewritten file use **POSIX relative paths relative to the including file's own directory** (never absolute paths, while keeping 13.4's ban on `..` in `ckt` sources).
2. **Independent top-level `ckt.subckt` preservation and lossless cross-dialect instance verification:**
   - Only the single designated top-level `ckt.subckt` name is protected from renaming (auxiliary subcircuits defined in the same top `ckt` object are not protected).
   - **Pre-rewrite all-instance binding classification (under include-inherited dialect):** every recognizable instance across the entire netlist tree is classified before renaming under its source object and **effective dialect at the point of inclusion** (an internally included file inherits the current dialect of the `include` / `.include` statement rather than resetting by its own file extension) into one of four categories: local subcircuit definition, cross-object `uses` subcircuit definition, visible `model` declaration, or external/black-box cell (such as PDK cells from device definition files or built-in primitives).
   - **Collision avoidance including external/black-box names:** each subcircuit tracks `(defining_dialect, written_name, ll_lookup_name)` (folded to lowercase in `"spice"`, exact case in `"spectre"` and `"cdl"`). Non-top subcircuits avoid case-insensitive collisions not only with other subcircuits, but also with **all visible `model` names and external/black-box instance master names** matched under each instance's effective dialect (renaming clashing non-top definitions with `__<8hex>`, or `__<40hex>` if needed, and rewriting their callers so a folded SPICE subcircuit `amp` never captures a Spectre black-box instance `amp`).
   - **Post-rewrite lossless re-resolution and exact top match:** re-resolving every instance in the final namespace under its effective dialect must preserve all bindings without loss—forbidding any known subcircuit edge from degenerating into a black box, any model or black-box instance from being captured by a visible subcircuit, or any instance from shifting to another definition (failing assembly if the protected top `ckt.subckt` collides unresolvably). Under `"spectre"` and `"cdl"`, `ckt.yaml` `subckt` must match the definition name with **exact case**. Separate logical netlists use independent namespaces.
3. **Unsupported languages rejected:** any `.va`, `.vams`, `.v` or `.sv` file anywhere in the reachable netlist closure (indirect includes included) fails assembly immediately because Laylark `0.2` has no built-in Verilog-A or Verilog netlist adapter.
4. **Mixed SPICE / Spectre dialect switching and strict `format: "cdl"`:** following Annex D.1, `.scs` is `spectre` and all other supported netlist extensions (`.sp`, `.spi`, `.spice`, `.cir`, `.cdl`, `.inc`, `.net` and extensionless files) are `spice` (or `cdl` when explicitly requested). The summary top file initializes its language state to the effective `format` (`"spectre"` / `input.scs` if any `.scs` exists when `format` is omitted, else `"spice"` / `input.sp`), and while iterating through each `ckt`'s `files.netlist` (**the first file included**), emits `simulator lang=spectre` or `simulator lang=spice` before `include "..."` / `.include "..."` whenever the file's extension dialect differs from the current language state. Files nested via internal `include` inside a single netlist file inherit the including statement's dialect unless the included file switches language itself; to switch by extension, the author lists the file in `files.netlist` (or splits a `ckt`) and removes the old internal include edge. Because `simulator lang` cannot switch back to case-sensitive `"cdl"`, explicit `format: "cdl"` fails if the reachable closure contains **any `.scs` file** or **any `simulator lang=spectre` / `simulator lang=spice` statement**, and otherwise writes pure `input.cdl`.

### 20.8 Examples

All 40-digit object hashes, 64-digit SHA-256 digests and 32-digit MD5 digests below are illustrative placeholders.

- **Example 1: process interface object `lay_2222...` (`kind: laylark`).** `toa.yaml` and `lay.yaml`:

```yaml
toa: 1
type: lay
license: MIT
title: OpenPDK CMOS routing process interface
dependencies:
  toa:
    - lay_1111111111111111111111111111111111111111
```

```yaml
kind: laylark
language: laylark_0_2
uses:
  cmos: lay_1111111111111111111111111111111111111111
classes:
  iface.lyk:StdCmosRoute:
    tech: StdCmosRoute
  util.lyk:RouteUtil: {}
techmap:
  StdCmosRoute:
    abstract: true
    source:
      self: iface.lyk
    bases:
      - StdCmos
  StdCmos:
    abstract: true
    source:
      object: lay_1111111111111111111111111111111111111111
      path: iface.lyk
    bases:
      - BaseTech
```

- **Example 2: portable OTA layout `lay_9999...` with an `"external"` process slot (`kind: laylark`).** `src/ota.lyk`, `src/main.lyk`, `toa.yaml` and `lay.yaml` (note that both `lay_2222...` and its transitive public ancestor `lay_1111...` appear in `dependencies.toa`):

```python
from __future__ import laylark_0_2

load("@route/iface.lyk", "StdCmosRoute")

@cell(name="ota_core", tech=StdCmosRoute)
def OTA_CORE(w):
    place(box((0, 0), (w, 1)), layer=tech().l_m1)
```

```python
from __future__ import laylark_0_2

load("./ota.lyk", "OTA_CORE")
load("@pdk/tech.lyk", "TargetPdk")

@entry(
    tech=TargetPdk,
    dbu=TargetPdk.dbu,
    grid=TargetPdk.grid,
    netlists={"sch": "placeholder.scs"},
)
def main():
    sch = netlist("sch")
    place(OTA_CORE(w=4), subckt=sch.subckts["ota_core"])
```

```yaml
toa: 1
type: lay
license: MIT
title: Two-stage OTA layout
dependencies:
  toa:
    - ifc_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
    - ckt_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
    - lay_2222222222222222222222222222222222222222
    - lay_1111111111111111111111111111111111111111
```

```yaml
kind: laylark
language: laylark_0_2
uses:
  route: lay_2222222222222222222222222222222222222222
  pdk: external
cells:
  ota.lyk:OTA_CORE:
    tech: StdCmosRoute
    ifc: ifc_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
    ckt: ckt_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
entries:
  main.lyk:main:
    tech: TargetPdk
    minreq:
      - StdCmosRoute
    netlists:
      sch: ckt_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
techmap:
  TargetPdk:
    abstract: false
    source:
      slot: pdk
      path: tech.lyk
    bases:
      - AnonIface1
  AnonIface1:
    abstract: true
    source: anonymous
    bases:
      - StdCmosRoute
  StdCmosRoute:
    abstract: true
    source:
      object: lay_2222222222222222222222222222222222222222
      path: iface.lyk
    bases:
      - StdCmos
  StdCmos:
    abstract: true
    source:
      object: lay_1111111111111111111111111111111111111111
      path: iface.lyk
    bases:
      - BaseTech
```

- **Example 3: locked external hard-macro GDSII object `lay_88cc...` (`kind: gds`).** `toa.yaml` (digit-leading strings quoted per 3.2.3) and `lay.yaml`:

```yaml
toa: 1
type: lay
license: MIT
title: '10-bit SAR ADC hard macro GDS'
dependencies:
  toa:
    - ifc_cccccccccccccccccccccccccccccccccccccccc
  file:
    - {file: sar_adc_10b.gds, sha256: '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef'}
```

```yaml
kind: gds
file: sar_adc_10b.gds
size: 4829184
md5: a1b2c3d4e5f60718293a4b5c6d7e8f90
process: sky130
tops:
  SAR_ADC_10B:
    ifc: ifc_cccccccccccccccccccccccccccccccccccccccc
```

- **Example 4: `eval-config.json` from normal-entry assembly.** Assembling `lay_9999...` with a concrete open-source implementation `lay_5555...` (`concrete -> concrete` override `TargetPdk=lay_5555...:sky130.lyk:Sky130`) writes `/work/run/eval-config.json`:

```json
{
  "schema": "laylark.eval_config",
  "schema_version": "0.2",
  "entry_root": "lay_9999999999999999999999999999999999999999",
  "entry_file": "main.lyk",
  "entry_name": "main",
  "roots": {
    "lay_1111111111111111111111111111111111111111": {
      "path": "/work/lib/lay_1111111111111111111111111111111111111111/src",
      "label": "openpdk-cmos"
    },
    "lay_2222222222222222222222222222222222222222": {
      "path": "/work/lib/lay_2222222222222222222222222222222222222222/src",
      "label": "openpdk-route",
      "mounts": {
        "cmos": "lay_1111111111111111111111111111111111111111"
      }
    },
    "lay_5555555555555555555555555555555555555555": {
      "path": "/work/lib/lay_5555555555555555555555555555555555555555/src",
      "label": "sky130-tech",
      "mounts": {
        "route": "lay_2222222222222222222222222222222222222222"
      }
    },
    "lay_9999999999999999999999999999999999999999": {
      "path": "/work/lib/lay_9999999999999999999999999999999999999999/src",
      "label": "ota/alice.g1",
      "mounts": {
        "route": "lay_2222222222222222222222222222222222222222"
      }
    }
  },
  "load_overrides": [
    {
      "caller_root": "lay_9999999999999999999999999999999999999999",
      "from_path": "@pdk/tech.lyk",
      "from_symbol": "TargetPdk",
      "to_root": "lay_5555555555555555555555555555555555555555",
      "to_path": "sky130.lyk",
      "to_symbol": "Sky130"
    }
  ],
  "netlist_map": {
    "sch": {
      "path": "input.scs",
      "format": "spectre",
      "roots": ["./netlists/nl-0001"]
    }
  },
  "check_level": "auto",
  "mode": "conservative"
}
```

- **Example 5: `eval-config.json` from single-cell (`--cell`) assembly.** Assembling `ota.lyk:OTA_CORE` of `lay_9999...` directly (without touching `main.lyk` or its unmounted `@pdk` slot) with `--tech`, exact `--dbu` / `--grid`, typed `--kwargs`, `--netlist` and `--bind-netlist` writes `/work/run-cell/eval-config.json` (omitting `entry_root`, `entry_file`, `entry_name` and empty `load_overrides`, while writing both `single_cell.netlists` and `netlist_map`):

```json
{
  "schema": "laylark.eval_config",
  "schema_version": "0.2",
  "roots": {
    "lay_1111111111111111111111111111111111111111": {
      "path": "/work/lib/lay_1111111111111111111111111111111111111111/src",
      "label": "openpdk-cmos"
    },
    "lay_2222222222222222222222222222222222222222": {
      "path": "/work/lib/lay_2222222222222222222222222222222222222222/src",
      "label": "openpdk-route",
      "mounts": {
        "cmos": "lay_1111111111111111111111111111111111111111"
      }
    },
    "lay_5555555555555555555555555555555555555555": {
      "path": "/work/lib/lay_5555555555555555555555555555555555555555/src",
      "label": "sky130-tech",
      "mounts": {
        "route": "lay_2222222222222222222222222222222222222222"
      }
    },
    "lay_9999999999999999999999999999999999999999": {
      "path": "/work/lib/lay_9999999999999999999999999999999999999999/src",
      "label": "ota/alice.g1",
      "mounts": {
        "route": "lay_2222222222222222222222222222222222222222"
      }
    }
  },
  "single_cell": {
    "root": "lay_9999999999999999999999999999999999999999",
    "file": "ota.lyk",
    "cell": "OTA_CORE",
    "pos_args": [],
    "args": {
      "w": {"kind": "num", "value": "4"}
    },
    "tech": {
      "root": "lay_5555555555555555555555555555555555555555",
      "file": "sky130.lyk",
      "class": "Sky130"
    },
    "dbu": {"num": "1", "den": "1000", "text": "0.001"},
    "grid": {"num": "1", "den": "200", "text": "0.005"},
    "netlists": {
      "sch": {"path": "input.scs", "format": "spectre"}
    },
    "netlist_binding": {
      "netlist": "sch",
      "subckt": "ota_core"
    }
  },
  "netlist_map": {
    "sch": {
      "path": "input.scs",
      "format": "spectre",
      "roots": ["./netlists/nl-0001"]
    }
  },
  "check_level": "auto",
  "mode": "conservative"
}
```

- **Example 6: structured `--spec FILE.json` input with `=` in a logical netlist name, `:` in a `gds_names` pattern and a legal file-level exemption.** For an independent object `lay_7777...` (`uses: {util: external}`, `@entry` declaring `netlists={"sch=v2": "placeholder.scs"}`, `keep_orig.lyk` and `other.lyk` both loading `./iface.lyk:StdIface`, and a module-top `@cell` with default structure name `"A:B"`), redirecting `./iface.lyk:StdIface` at root level to `lay_6666...:new_iface.lyk:NewIface` while exempting `keep_orig.lyk` back to the original target:

```json
{
  "entry": "main.lyk:main",
  "mounts": [
    {"caller_root": "lay_7777777777777777777777777777777777777777", "slot": "util", "target": "/work/local/util_lib"}
  ],
  "raw_overrides": [
    {
      "caller_root": "lay_7777777777777777777777777777777777777777",
      "from_path": "./iface.lyk",
      "from_symbol": "StdIface",
      "to_root": "lay_6666666666666666666666666666666666666666",
      "to_path": "new_iface.lyk",
      "to_symbol": "NewIface"
    },
    {
      "caller_root": "lay_7777777777777777777777777777777777777777",
      "caller_file": "keep_orig.lyk",
      "from_path": "./iface.lyk",
      "from_symbol": "StdIface",
      "to_root": "lay_7777777777777777777777777777777777777777",
      "to_path": "iface.lyk",
      "to_symbol": "StdIface"
    }
  ],
  "netlists": {
    "sch=v2": {"ckt": "ckt_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "format": "spectre"}
  },
  "gds_names": {
    "lay_7777777777777777777777777777777777777777": [
      {"pattern": "A:B", "template": "A_B_RENAMED"}
    ]
  }
}
```

## Annex A (informative) Limits

The limits set throughout the text, gathered for implementers. Where this annex and the text differ, the text prevails.

### A.1 Sizes a tool must be able to read

For the files that general tools parse, this standard sets only how large a file a tool must at least be able to read; larger ones may be refused. When sealing, a tool warns of a file larger than the size given here (7.1). This standard sets no limit on the size of the other files of an object (3.1).

| File | A tool must be able to read at least | Section |
|---|---|---|
| A manifest, a type file, `history.json`, `library.yaml`, a note, the source list beside an object, a removal record | 1 MiB each | 3.2.3, 3.5, 3.4, 6.1, 4.1, chapter 4 |
| A volume of a library list | 16 MiB | 5.2 |

### A.2 Limits on names and syntax

| What | Limit | Section |
|---|---|---|
| Prefix of an object name | 2 to 8 characters; 3 for the types this standard defines | 2.1, chapter 9 |
| Hash in an object name | exactly 40 hexadecimal digits; 64 reserved | 2.1 |
| A name of a file or directory, object names and draft names included | 1 to 64 characters | 3.1, 2.4 |
| Nesting in a manifest or type file | 16 levels | 3.2.3 |
| A mapping key in a manifest or type file | 1024 characters as written, including quotes | 3.2.3 |
| An integer in a manifest or type file | 18 digits | 3.2.3 |

Other lengths, counts and levels, such as the lengths of the fields of a source list, the levels of include, or how many sources are tried for each object, this standard does not set; they are for tools.

### A.3 Recommendations

| What | Recommended at most | Section |
|---|---|---|
| The path of any file in a library | 190 characters | 6.2 |

## Annex B (informative) Differences from earlier versions

B.1 lists the additions of version `0.3` over version `0.2`; B.2 and B.3 retain the record of how version `0.2` changed from version `0.1`.

### B.1 Differences of version 0.3 from version 0.2

- **Compatibility (chapter 10):** the frozen manifest core (`toa: 1`) and all eight object types of `0.2` (`ifc`, `ckt`, `tbn`, `tpl`, `evd`, `adp`, `doc`, `lib`) remain unchanged and `100%` compatible. Version `0.3` adds no `kind` field to `ckt`.
- **Layouts registered (chapter 9, chapter 20):** the previously reserved prefix `lay` is registered with `lay.yaml` and field definition `types/lay.schema.json`. Its root uses an open `kind` field without `toaSealedManifest`; `0.3` defines `kind: laylark` (aligned exclusively to Laylark `0.2` with `language: laylark_0_2`, keeping source under `src/`, declaring resources directly through `cells`, `classes` and `entries` without `role` or `package`, mapping cross-root `@<slot>` dependencies through `uses`, and recording the process-class projection DAG up to `BaseTech` in `techmap`) and `kind: gds` (encapsulating static GDSII layouts via embedded `path` or external `file`).
- **External file locking and transitive boundaries (chapter 9, chapter 20):** external GDSII dependencies distinguish locked pointers (`sha256` in `dependencies.file` plus `size` in `lay.yaml`) from unlocked external inputs (NDA exception omitting `sha256`, which does not fix external file bytes or guarantee cross-environment byte reproduction). The transitive secondary-file boundary of `dependencies.file` and the pre- and post-symlink reverse physical byte verification of explicitly declared secondary files at assembly time are specified.
- **Layout assembly, sanitization and portable circuit assembly (chapter 20):** chapter 20 specifies `toa-lay check`, `toa-lay sanitize`, `toa-lay assemble` (generating Laylark `0.2` `eval-config.json` and `toa-run.json` whose `written` list excludes itself), and portable relative-path circuit assembly for layout netlist consumers (preserving only the designated top `ckt.subckt`, verifying lossless cross-dialect instance bindings across SPICE, Spectre and CDL, switching `simulator lang` at `files.netlist` boundaries, and rejecting Verilog-A and Verilog).
- **Deferred items updated (Annex C):** Annex C updates the layout entry and lists what remains deferred beyond `0.3`.

### B.2 Differences of version 0.2 from version 0.1

The main changes of `0.2`: the manifest holds only the basic information of an object and its relations to other objects, the same for every type, and its core is frozen from now on; domain information goes into type files; the conditions to test under and the values the metrics must reach are written in the new test plans.

- **The manifest (3.2):**
  - It has only ten fields: `toa`, `type`, `title`, `description`, `tags`, `author`, `license`, `base`, `dependencies`, `references`. Type specifications no longer add fields to it; any other field is an error at sealing, and is ignored when reading.
  - The new `toa: 1` must be present, and should be written first; it is the version of the format of the manifest; an object without it is not valid. The core of the manifest is frozen from `0.2` on: it is only added to, never changed (chapter 10).
  - `title` must always be written; that of an evidence record is generated by the tool that creates the record.
  - `license` may be left out; whether such objects are accepted is for each library.
  - No item of `tags` is empty, and `base` is never a name of the reserved form.
  - `base` holds only one object name, meaning the previous version, and should have the same prefix as the object itself; it was a list of object names, meaning "the objects this was changed from".
  - There is no longer a field called `name`: the name of an interface is now the `module` of `ifc.yaml`; testbenches, circuits and frozen libraries no longer write one.
  - The `origin` of a circuit is removed: an object holds no addresses; the upstream is sealed as an object as it is, and named in `base` or `references` (3.4).
- **The YAML subset (3.2.3):** the folded block scalars `>` and `>-` are no longer used; it is stated that a floating-point number has a decimal point and an exponent a sign; `.inf` and `.nan` are not written in conditions and metrics. Every rule is now written out case by case, and what it does not allow is not allowed: only the characters YAML counts as printable, so no ESC, DEL or other control character; no comment after a key or `-` whose value is on the next lines, nor after a block scalar header; no space after `[` or `{` or before `]` or `}`; no empty value in a flow mapping; exactly one space after `:` and `-`; no line ending with a space; how the content of a block scalar is indented and read. Each rule has test vectors that keep and break it. A key is at most 1024 characters long; a digit is 0 to 9; finite means as a binary64 number. The size of a manifest changes from "at most" to "a tool must be able to read at least".
- **Relations (3.3):**
  - The rule "a value of the manifest that is a whole object name is a reference" is removed. Objects are related only in three places: `base`, `dependencies` and `references`.
  - `dependencies` and `references` are new, each with two columns, `toa` and `file`, and the set of columns is open; each item of a column may be a string or a mapping, and extra keys are ignored; later relations are all added as new columns, and objects to be fetched are also listed in `dependencies.toa`. A dependency only says that it must be found, not that it is used.
  - Dependencies are fetched level by level along `dependencies.toa`, the same for all types; fetching a dependency tree no longer brings the object `base` points to, which is fetched when it is used (3.3.4); the rule of `0.1` 5.2 on "which types are followed further" is removed.
  - The `external` of `0.1` 3.5 is merged into `dependencies.file`; each item has only `file`, `match`, `sha256` and `note`, and `name`, `role`, `version` and `process` are removed. Whether to list only the main file or everything is for the author; listing all the related PDK files is recommended.
  - `lock.json` and `members.source.jsonl` no longer have a fixed meaning, and the rule on "how fields that hold references are named" is removed.
  - The files of an object do not hold paths of other objects.
  - A file name of `dependencies.file` is not `.` or `..`, and holds no `"` and no control character.
- **Lineage (3.4):** `history.json` no longer has `generation`; the generation is its length plus one. A series is the objects linked along `base`; `name` is no longer looked at. The rule that a draft writes `base: []` is removed.
- **Type files (3.5):** new. The information particular to each type of object is in `<prefix>.yaml`, written in the YAML subset of the manifest; the objects and files it uses must first be listed in `dependencies`, which the type check checks; the places that name objects, that they must be in the dependencies and their prefixes, are given by marks in the field definition (chapter 9), and are hard rules that cannot be let pass; a type specification says which files objects of the type have, and whether each item of its type check is a hard rule or a content check; other files, like any content check that fails, are an error at sealing by default, and sealing may be forced; images are not files of any type.
- **Size (3.1, Annex A):** the size of a single file or a whole object, and the number of files, are no longer limited; for the files that general tools parse, only the size a tool must at least be able to read is set; the lengths and levels of paths within an object and the path budget of a library are now recommendations.
- **Processes and models:** a circuit lists its device definition files (any files that give the names and terminals of cells of libraries left out of export, such as a PDK; which libraries are left out is the user's choice) in `dependencies.file`, not model files; the models used in a simulation, their sections and their order, are written in the `models` of test plans and evidence records; the `process` of `ckt.yaml` is for display only; file dependencies are matched to local paths by the file lines of the workspace list, with no `process` part; the local file map of `0.1`, `local-files.yaml`, is removed.
- **Source lists (chapter 5):** the format identifier changes to `source/2`; the cached field `refs` is replaced by `base` and `dependencies`; the source list beside an object lists by the dependency tree, only helps find addresses, and when too large may use include lines pointing to library lists; the `label`, `group` and `latest` of a library list are written by the maintainer, and must be kept when the list is written again; the line on "the list of members within an object" is removed; file lines are new, matching file dependencies to local files, allowed only in the user's local lists, in place of the local file map of `0.1`.
- **Removal records (4.2):** the format identifier changes to `removed/2`; `license` must be copied when the object has one; a library may hold several records of one object, which agree; `base` has only one name; `commit` may be left out; the content is read from the object directory, and whether it is true is checked against the checkout of the previous head, against the record of the same name where only that is there; one that cannot be confirmed may be rejected or only noticed by the deployment; a record compared with the object itself, wherever it was found, is verified; the `history` of an unverified record counts only as declared (3.4, 8.3).
- **Libraries (chapter 6):** a flat arrangement and directories by the first two digits of the hash are both written as recommendations; a readable name is no longer a path but the `label` in the library list, given by whoever puts the object into the library; `core.longpaths` changes from "should" to "must"; `library.yaml` drops `name`, and its syntax is checked. Item 4 of the library check now checks the syntax of type files instead of `lock.json` and the list of members, and lets unknown fields and columns pass; the latest mark of item 6 looks only at the history; item 9 lists only dependencies not in this library. The library check is split into a part on the directory and a part on the repository, and checks every commit a move adds along first parents against the one before it, and the new head against the current head; names outside objects that differ only in case are checked too; no directory holding objects starts with a dot; only the library list and its volumes may have `local`; no `workspace.source.jsonl` is in a library; the first push takes the empty tree as its previous head; and a deployment may add rules that are only stricter, and may require the type check; how to decide what is published is left to the deployment and git. The files of a library that change no longer include a "register of processes".
- **Operations (chapter 7):**
  - Sealing replaces draft names only in the places that name objects; an object that names drafts must not be sealed, and the tool first seals the drafts named, except for evidence records; some of the drafts may be sealed alone, and the drafts in the same directory that name them have the names replaced with them; when the same directory already holds the object, the draft is removed and the existing object kept. Freezing is new: it copies an object out of a draft and leaves the draft as it is. Unsealing is removed, replaced by copying a draft out of an object, which leaves the object as it is; the tool sets the `base` of the new draft (7.1). A draft not changed goes back to the original object at sealing and at freezing: with `base` replaced by the `base` of the original object and its `history.json` taken, the name computed equals that object; a tool may copy a whole dependency tree to drafts (7.1). Copying to a draft makes the next generation by default, as recommended; a sealing is undone as a whole, and only freezing and fetching may keep objects already put in place; a draft in a git repository needs git for the second computation; the pass handed to git at sealing writes nothing into the object store of the repository (7.1). Tidying before publishing changes only source lists not yet tidied, and writes no commit numbers into the lists; before writing, it must list to the user what goes public (5.3, chapter 11), and the library check runs on the lists as tidied (7.2); committing and pushing are for git (5.3, 7.2).
  - Assembling is rewritten: the input is a test of a test plan or an evidence record; a run that produces an evidence record uses only objects, and drafts in the input are first frozen, while assembling only for debugging may use drafts; objects are not copied; subcircuits of the same name are renamed by one fixed rule; a wrapper subcircuit is always written, and adapters map different interfaces; `conditions.json` gives the full paths of probes; `lock.json` is not written; file dependencies are matched by the `object` and `sha256` of file lines in three tiers; the command that calls the simulator is for the tool, and the evidence record writes it as it was; the assembling tool should write the inputs as a machine-readable description for the person or tool running the simulation (7.6). Names clash without regard to case, but only names that clash are rewritten, matched by the language at the instance, including in a section under `simulator lang=spice`; probes and instances of `socket` are only at the top level of the first netlist of the testbench, which includes its other netlists; what is written into a netlist is checked before writing, with no control characters and no double quotes, and every file is written in the entry file by its absolute path (7.6, 14.2). 13.4 judges clashes without regard to case and references by the language at the instance, including under `simulator lang=spice`, as 7.6 does.
  - What depends on one simulator only is moved to Annex D.
  - Only the user's own lists give file lines, and their hosts count as agreed to; the lists of a library never do, wherever they are found, known by their names in any case, or by being inside a library; the default workspace list is in the current directory and a list in any other directory must be explicitly named; an address rewritten by git's configuration must be agreed to too; by path, an object is fetched from the head of the publication branch when the source has no `commit`, then from the whole library, then by the removal record (5.1, 7.3).
- **The index (chapter 8):** reverse lookup is split into "what depends on it" and "what refers to it"; building an index reads only manifests, type files and `history.json`, and fetches other files as needed; cross-check hashes are recorded only when the files were read; a workspace list uses a frozen library by including the source list beside it; dates become the time the index first saw an object, and commits are not read; a tool may take a directory or the address of a library as a workspace list.
- **Versions (chapter 10):** the frozen core is stated, with the promise that a tool of any version can verify objects and find all their dependencies.
- **Types (chapter 9, chapters 12 to 19):** the type specifications are in this text, as chapters 12 to 19. The prefixes of the types this standard defines are all three letters; the prefix `tb` changes to `tbn`; test plans, `tpl`, and adapters, `adp`, are new. The prefixes `toa` and `tb` can no longer be registered. Chapter 9 gains a table of recommended units and the marks of field definitions, and a few more words that are never registered as prefixes. Type by type:
  - `ifc`: `name` is renamed `module`, and goes into `ifc.yaml` with `pins`; `probes` is removed: probes are defined by testbenches; a pin may be drawn in several places on the symbol, as several terminals of the same name or position, the terminals of the whole symbol read as one set (12.4).
  - `ckt`: `ifc`, `form`, `files` and `uses` go into `ckt.yaml`; `subckt` is new; `form` drops `rtl`; `files.netlist` may list Verilog-A files directly; the outermost level of a netlist file should hold only definitions, and one that does not only gets a warning; sealing with Verilog or SystemVerilog files is an error by default; `uses` keeps only subcircuit names mapped to object names, and a key need not equal the `subckt` of the level below; `files` keeps only `netlist`; `specifications` is removed: its `process` becomes a `process` for display only, and operating conditions and targets move into test plans; the requirements on subcircuits in `uses` are removed, and are written as test plans of the submodules; `parameters`, `external`, `origin` and `name` are removed; `dependencies.file` lists device definition files.
  - `tbn` (formerly `tb`): the fields go into `tbn.yaml`; `name` is removed, and metrics are named by `id`; it defines its probes (names with descriptions); `parameters` may have default values; `presets` is removed, and conditions are written in test plans; `run` is removed, and the simulator's flags are written in the `flags` of `simulators`; `options` is new, declaring the simulator options that may be given values from outside; `analyze.requirements` is renamed `analyze.packages`; `files` keeps only `netlist`; `conditions.json` gives the full paths of probes.
  - `tpl`: new. `tpl.yaml` has only `configs` and `tests`, and two rules: combining and expanding; writing `null` removes a key; no simulator is written; how a row is written is judged in each test expanded from it; the tests come in a fixed order, and a parameter that a `null` removed takes its default.
  - `evd`: the fields go into `evd.yaml`; a record is for one testbench only, and `tbs` changes to `tbn`; metrics are written by `id`; `adp` and `test` may be written, and the test plan is listed in `references.toa`; `lock.json` is removed; `conditions.models` is written as actually written for the simulator, and the model files are listed in `dependencies.file`; `statistics` separates the sampling plan from the range of this run (`first`, `last`), and `run` is renamed `mode`; `environment.simulator.command` must be written; what a record names is always an object, and to run on drafts the tool first freezes objects; `title` is generated by the tool; the `kind` of each item of `evidence` is renamed `format`; rules for comparing `sim` records are added; a Monte Carlo comparison sample by sample needs samples in common, and a comparison by statistics only computes the statistics of both sides and their differences, without a conclusion; simulation commands are not compared between two records, but each with its testbench, and a mismatch is noted separately; a record whose inputs differ from those of the test it names, compared as 16.4 says without the simulators, fails the type check; the statistics of `mc` are computed from `samples.csv` in one way, binary64 in the order of the samples, and checked number for number; `samples.csv` is written as 16.3 now says field by field; decimal values round to the nearest binary64 number, every step rounds to nearest, ties to even, without fused multiply-add, and a step that overflows stops the record; files in `dependencies.file` are compared by `file`, `match` and `sha256`, numbers by their exact values (16.4).
  - `adp`: new. `0.2` defines only adapters between interfaces; `pins` must be written; `dependencies.toa` lists at least the two objects it maps.
  - `doc`: `refs` becomes `references.toa`; `date` is removed; there is no type file; `dependencies` may be written; images and data files are no longer carried, and the links in `README.md` are not checked.
  - `lib`: the list of members, `members.source.jsonl`, becomes `dependencies.toa`; `name` is removed; the readable names and groups of the members are written in `lib.yaml`.
- **Annexes:** Annex A is split into "sizes a tool must be able to read", "limits on names and syntax" and "recommendations"; Annex B of `0.1`, "left for later versions", becomes Annex C; Annex D, "simulator bindings", is new, and does not write the command that calls the simulator.
- **Test vectors (2.3):** the manifest of the first line gains `toa: 1` and `title`, so the hash and the cross-check hash both changed; they have been verified with git.

### B.3 Where the sections of `0.1` went

| `0.1` | `0.2` |
|---|---|
| Foreword | Foreword, rewritten |
| 1.1 to 1.3 | 1.1 to 1.3, with chapters and wording updated |
| 1.4 Terms | 1.4, rewritten |
| 1.5 Principles | 1.5, with a principle added: "a thin layer only" |
| 1.6 Conformance | 1.6, rewritten |
| 2.1, 2.2 | Unchanged; 2.1 adds the length of the prefixes of standard types |
| 2.3 Test vectors | 2.3, with a new first line |
| 2.4 Draft names | 2.4, draft names written only in places that name objects |
| 3.1 | 3.1, the fixed files are now `history.json` and type files, with no limit on size |
| 3.2.1 Common fields | 3.2.1, rewritten |
| 3.2.2 Licence | 3.2.2, may be left out |
| 3.2.3 Syntax | 3.2.3, block scalars and floating-point numbers changed; type files are written the same way |
| 3.2.4 Reading and writing | 3.2.4, the format number and strict sealing |
| 3.3 References | 3.3 Dependencies and references, rewritten |
| 3.4 Lineage | 3.4, rewritten |
| 3.5 External dependencies | Merged into 3.3.1 (file dependencies), and 5.1 and 7.6 (the file lines of source lists); 3.5 is now type files |
| 3.6 Immutability | Unchanged |
| Chapter 4, 4.1, 4.3 | Unchanged, with sizes changed to "must be able to read at least" |
| 4.2 Removal records | 4.2, the format identifier, `base` and `commit` changed |
| 5.1 Format | 5.1, the cached fields changed |
| 5.2 Where they are used | 5.2, the rule of following by type removed; marks written by the maintainer must be kept |
| 5.3, 5.4 | 5.4 unchanged; in 5.3 the names of cached fields follow the change, "the objects published this time" (moved objects included) and the address of this library changed, and no commits are written |
| 6.1, 6.5 | Unchanged; a small change to `library.yaml` in 6.1 |
| 6.3 The publication branch | 6.3, deciding what is published left to the deployment and git |
| 6.2 Arrangement | 6.2, the arrangement and the path budget now recommendations, the readable name now `label` |
| 6.4 The library check | 6.4, split into a part on the directory and a part on the repository; items 1, 2, 4, 6, 7, 8 and 9 changed; a deployment may require the type check |
| 6.6 | 6.6, the register of processes removed |
| 7.1 Sealing | 7.1, what is replaced changed, some drafts may be sealed alone, freezing added, unsealing replaced by copying a draft out |
| 7.2 to 7.4 | Unchanged; 7.2 says that committing is for git, small changes to 7.3 and 7.4 |
| 7.5 Updates and subscriptions | 7.5, `ifc` and `name` no longer looked at, tools not required to remember the last commit seen |
| 7.6 Assembling | 7.6, rewritten; what depends on a simulator moved to Annex D |
| 8.1 to 8.3 | 8.1 to 8.3, frozen libraries, reverse lookup, cross-check hashes, reading only small files and dates changed |
| Chapter 9 | Chapter 9, rewritten |
| Chapter 10 | Chapter 10, the frozen core added |
| Chapter 11 | Chapter 11, small changes |
| Type specifications `ifc`, `ckt`, `tb`, `evd`, `doc`, `lib` | Chapters 12, 13, 14, 16, 18, 19; `tb` renamed `tbn` |
| None | Chapter 15, test plans `tpl`, and chapter 17, adapters `adp`, new |
| Annex A | Annex A, rewritten |
| Annex B | Annex C |
| None | Annex D, simulator bindings, new |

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

## Annex D (normative) Simulator bindings

This annex gives what depends on one simulator only; 7.6 refers to it. It is revised separately, as simulators require: adding a simulator adds a section, and does not change the text. A tool assembles only for the simulators and languages in this annex.

### D.1 Languages of netlists

- **The extension of a file name decides its language:**

  | Extension | Language |
  |---|---|
  | `.scs` | Spectre |
  | `.va`, `.vams` | Verilog-A |
  | `.v`, `.sv` | Verilog, SystemVerilog: not supported in `0.3`. They are not files that circuits and testbenches have, and sealing with them is an error by default (3.5, 13.3, 14.3) |
  | others | SPICE |

- **The model files listed in `models` take their language from their extension too,** as netlist files do.
- When the first netlist of the testbench is in Spectre, the run is assembled in the Spectre way (D.2); when it is in SPICE, in the SPICE way (D.3).
- The string values of `parameters` and `options`, model `section` names, and `probes` nets may contain no Unicode White_Space character, nor the sequences `//` or `/*`, and may not end with `\`. Check these values before writing (7.6).
- Which languages each kind of run can include is given in its section. When a file cannot be included, the tool stops.
- As in 7.6, assembly stops if a path or value to be written into a netlist ends with `\`. A backslash elsewhere is written unchanged.

### D.2 Spectre

- **Languages it can include:** Spectre and SPICE, by `include`; Verilog-A, by `ahdl_include`.
- **The entry file** is named `input.scs`; its first line is `simulator lang=spectre`, and it has no closing line.
- **How the lines are written:**

  | Line | Form |
  |---|---|
  | a model in Spectre or SPICE, without a section | `include "<path>"` |
  | a model in Spectre or SPICE, with a section | `include "<path>" section=<section>` |
  | a model in Verilog-A | `ahdl_include "<path>"` |
  | a netlist, in Spectre or SPICE | `include "<path>"` |
  | a netlist, in Verilog-A | `ahdl_include "<path>"` |
  | the parameters | one statement `parameters <name>=<value> …` |
  | the options | one statement `toaConditions options <name>=<value> …` |

- **A model in Verilog-A has no section:** when an item of `models` is a Verilog-A file and has a `section`, the tool stops.

- **The wrapper subcircuit:**

  ```text
  subckt <socket> (p1 p2 … pN)
  toa_dut (<ports>) <subckt>
  ends <socket>
  ```

  `<ports>` are the ports connected by 7.6, and `<subckt>` is the name in the run of the subcircuit of the circuit tested.
- **The hierarchy separator** is `.`, so the full path of a probe looks like `I0.toa_dut.latch.LP`.
- **Files written in SPICE (informative):** this standard does not say how Spectre switches language when it includes a netlist or model file written in SPICE; assembling writes `include` all the same. For example, the models of standard cells are often a file written in SPICE, `<cells>.spi`, which a test plan lists in `models`; in ADE of Virtuoso, Spectre reads such a file as it is; by D.1 it counts as SPICE, and assembling writes `include` all the same. A file that needs the switch makes it itself, or the user deals with it. A tool may offer a mode of assembling that switches language before and after such files (`simulator lang=spice`, `simulator lang=spectre`), off by default; with it on, the entry file written differs from the default one; an evidence record run in this mode says so in `environment.note`.
- **Verilog-A cells of a library left out of export (informative):** say a circuit instantiates a cell `<vacell>` written in Verilog-A, from a library that the user leaves out of export (13.1). The circuit lists a device definition file in `dependencies.file`, such as the empty subcircuits that an export tool writes from the symbols, which gives the name and terminals of `<vacell>`; a test plan lists its code, `<vacell>.va`, in `dependencies.file` and in `models`, and a file line of the workspace list matches it to the local file (7.6); by D.1 it counts as Verilog-A, and assembling writes `ahdl_include`; this item of `models` has no `section`.
- **The format of results:** only `psfascii` is supported for `analyze.results`; for any other, the tool stops.
- **Analysis statements** are the statements of these types of analysis: `dc`, `ac`, `tran`, `noise`, `xf`, `sp`, `stb`, `pz`, `sens`, `pss`, `pac`, `pnoise`, `pxf`, `psp`, `qpss`, `hb`, `envlp`, and `sweep`.
- **Monte Carlo:** At least one analysis statement must be at the top level of the testbench's first netlist. Every analysis statement must be at the top level of that netlist or inside the braces of a top-level `sweep`. An analysis inside those braces counts as part of that `sweep`. Between successive top-level analysis statements only comments and blank lines may appear. If a condition fails, assembly stops and reports the reason. In the copy of that netlist, the analysis statements are put inside the braces of one statement `toaMonteCarlo montecarlo <parameters> { … }`; the statements before and after them stay outside. The statement is written as a line `toaMonteCarlo montecarlo <parameters> {` right before the first analysis statement, and a line `}` right after the last; the other lines stay as they are. Its parameters are written as `<name>=<value>`, one space between them, in the order of the table below, `numbins` right after `sampling`, and `dut=[…]` last, its instances in the order of the netlist with one space between them. When the tool cannot tell where the analysis statements are, it stops. The parameters of this statement:

  | `statistics` | Spectre |
  |---|---|
  | `method`: `mismatch`, `process` or `both` | `variations=mismatch`, `variations=process` or `variations=all` |
  | `sampling`: `random`, `lds` or `lhs` | `sampling=standard`, `sampling=lds` or `sampling=lhs`; with `lhs`, also `numbins=<points>` |
  | `seed` | `seed=<seed>`; when Spectre does not accept the seed, the tool stops |
  | the samples of this simulation | `firstrun=` followed by the first sample number, and `numruns=` followed by the number of samples |
  | always | `donominal=no` and `savefamilyplots=yes` |

  - With `mismatch` or `both`, the statement also has `dut=[<instance> …]`, listing the instances of `socket` in the netlist: without it, Spectre would apply mismatch to the devices of the testbench as well.
  - With `mode: batch`, Spectre names the result files of sample k `toaMonteCarlo-<k>_<name>`, `<k>` perhaps with leading zeros; without that prefix, the name is `<name>`.
  - With `lhs`, the number of bins is fixed at the number of points of the plan, so running sample k alone (`firstrun=k numruns=1`) gives the same sample as the k-th of the whole batch. Without `numbins`, Spectre makes `numruns + firstrun - 1` bins, and gives other samples. (Informative: this has been confirmed on Spectre `26.1` with `method` set to `mismatch`; other versions, and `process` and `both`, have not been confirmed yet.)

### D.3 SPICE

This section follows the forms of ngspice. Where other SPICE simulators write things differently, `0.3` gives no guarantee. (Informative: the forms of this section have not yet been confirmed in practice on ngspice.)

- **Languages it can include:** SPICE. Spectre and Verilog-A are not supported, for netlists and for the model files listed in `models` alike: the tool stops.
- **The entry file** is named `input.sp`. Its first line is the title, written as a comment; its last line is `.end`.
- **How the lines are written:**

  | Line | Form |
  |---|---|
  | a model, without a section | `.include "<path>"` |
  | a model, with a section | `.lib "<path>" <section>` |
  | a netlist of an object | `.include "<path>"` |
  | the parameters | one statement `.param <name>=<value> …` |
  | the option `temp` | `.temp <value>` |
  | the other options | one statement `.options <name>=<value> …` |

- **The wrapper subcircuit:**

  ```text
  .subckt <socket> p1 p2 … pN
  Xtoa_dut <ports> <subckt>
  .ends
  ```

- **The hierarchy separator** is `.`; the full path of a probe looks like `XI0.Xtoa_dut.XLATCH.LP`, with letter case as written in the netlist. Simulators that separate hierarchy with `:` are not supported in `0.3`.
- **The format of results:** only `nutascii` is supported for `analyze.results`; for any other, the tool stops. The person or tool running the simulation has ngspice write the results as an ASCII raw file `<results>/results.raw` (7.6); the testbench need set nothing for this.
- **Monte Carlo:** `0.3` defines no form for SPICE; the tool stops.
