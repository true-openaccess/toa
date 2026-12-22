#!/usr/bin/env python3
"""Write and check the test vectors of the TOA standard: spec/vectors/ for 0.1, spec/0.2/vectors/ for 0.2,
spec/0.3/vectors/ for 0.3.

    python scripts/spec/vectors.py                 # check the vectors of every version as they are committed
    python scripts/spec/vectors.py --write         # write them again from the definitions below
    python scripts/spec/vectors.py --git           # also cross-check every hash with git
    python scripts/spec/vectors.py --version 0.2   # only one version

The definitions in this file are the source of the vectors; the README.md beside them
describes their format. Python 3.10 or later, standard library only; --git needs git.
Where PyYAML and jsonschema are installed, the manifest vectors of 0.2 are also checked
against spec/0.2/types/manifest.schema.json, and the vectors of places that name objects
against the field definitions of the types. Every manifest vector of 0.2 is read by yamlsub.py,
the reader of the YAML subset (3.2.3) beside this file.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import re
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
from decimal import Decimal
from fractions import Fraction
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
VECTORS = ROOT / "spec" / "vectors"  # of 0.1; use() sets it for each version

# ---------------------------------------------------------------- the algorithm (2.2)


def _tree(node: dict, algo: str) -> bytes:
    entries = []
    for name, value in node.items():
        if isinstance(value, dict):
            entries.append((name.encode() + b"/", b"40000 " + name.encode() + b"\0" + _tree(value, algo)))
        else:
            entries.append((name.encode(), b"100644 " + name.encode() + b"\0" + _blob(value, algo)))
    body = b"".join(entry for _, entry in sorted(entries))
    return hashlib.new(algo, b"tree " + str(len(body)).encode() + b"\0" + body).digest()


def _blob(data: bytes, algo: str) -> bytes:
    return hashlib.new(algo, b"blob " + str(len(data)).encode() + b"\0" + data).digest()


def _nest(files: dict[str, bytes]) -> dict:
    root: dict = {}
    for path, data in files.items():
        *dirs, leaf = path.split("/")
        node = root
        for part in dirs:
            node = node.setdefault(part, {})
        node[leaf] = data
    return root


def hash_files(files: dict[str, bytes], algo: str = "sha1") -> str:
    return _tree(_nest(files), algo).hex()


def tree_body(entries: list[tuple[str, str, bytes]]) -> bytes:
    """The body of a git tree written exactly as given: (mode, name, id) in this order."""
    return b"".join(mode.encode() + b" " + name.encode() + b"\0" + oid for mode, name, oid in entries)


def git_tree_id(body: bytes) -> str:
    return hashlib.sha1(b"tree " + str(len(body)).encode() + b"\0" + body).hexdigest()


# ---------------------------------------------------------------- the definitions

HASH = [
    {
        "id": "object",
        "files": {"toa.yaml": b"type: doc\nlicense: MIT\n", "README.md": b"hello\n"},
        "note": "A whole object: a manifest and one more file.",
    },
    {
        "id": "order",
        "files": {"a.txt": b"1\n", "a/z": b"2\n", "a-b": b"3\n", "a0": b"4\n"},
        "note": "Order of entries: a-b, a.txt, the directory a, a0. A directory sorts as if its name ended in '/'.",
    },
    {
        "id": "bytes",
        "files": {"empty": b"", "crlf.txt": b"x\r\n"},
        "note": "Bytes as they are: an empty file, and a CR LF line end that is not converted.",
    },
]

HASH_SECTION = "2.2, 2.3"


def noncanonical() -> list[dict]:
    """Git trees that list the files of the vector 'object' in a form other than the canonical one (2.2, 7.4)."""
    files = next(v for v in HASH_NOW if v["id"] == "object")["files"]
    readme, entry = _blob(files["README.md"], "sha1"), _blob(files["toa.yaml"], "sha1")
    canonical = hash_files(files)
    cases = [
        ("canonical", [("100644", "README.md", readme), ("100644", "toa.yaml", entry)], True,
         "The canonical tree: its id is the hash of the files."),
        ("mode-leading-zero", [("100644", "README.md", readme), ("0100644", "toa.yaml", entry)], False,
         "The mode of toa.yaml written 0100644."),
        ("order-swapped", [("100644", "toa.yaml", entry), ("100644", "README.md", readme)], False,
         "The two entries in the wrong order."),
    ]
    out = []
    for case_id, entries, valid, note in cases:
        body = tree_body(entries)
        out.append({
            "id": case_id,
            "files_of": "object",
            "tree_body_hex": body.hex(),
            "git_tree_id": git_tree_id(body),
            "hash": canonical,
            "valid": valid,
            "section": "2.2, 7.4",
            "note": note + ("" if valid else " Git gives the tree another id; a directory named after that id is not a valid object."),
        })
    return out


H40 = hash_files(HASH[0]["files"])            # a 40-digit lowercase hexadecimal value
H64 = hash_files(HASH[0]["files"], "sha256")  # a 64-digit one

# (value, note); every value is checked against both forms, so each entry says what it is.
NAMES = [
    # valid object names (2.1)
    (f"tb_{H40}", "The shortest registered prefix."),
    (f"ifc_{H40}", None),
    (f"ckt_{H40}", None),
    (f"evd_{H40}", None),
    (f"doc_{H40}", None),
    (f"lib_{H40}", None),
    (f"lay_{H40}", "A prefix no type is registered for is still an object name."),
    (f"x9_{H40}", "Prefix of 2 characters: a letter, then a digit."),
    (f"abcdefgh_{H40}", "Prefix of 8 characters, the longest."),
    (f"a1234567_{H40}", "Prefix of 8 characters with digits."),
    # not object names (2.1)
    (f"a_{H40}", "Prefix of 1 character."),
    (f"abcdefghi_{H40}", "Prefix of 9 characters."),
    (f"1p_{H40}", "Prefix starting with a digit."),
    (f"IFC_{H40}", "Upper case in the prefix."),
    (f"i-p_{H40}", "Hyphen in the prefix."),
    (f"ifc_{H40.upper()}", "Upper-case hexadecimal."),
    (f"ifc_{H40[:39]}", "39 hexadecimal digits."),
    (f"ifc_{H40}0", "41 hexadecimal digits."),
    (f"ifc_{H40[:39]}g", "A character that is not hexadecimal."),
    (f"my_ifc_{H40}", "Two underscores."),
    (f"ifc__{H40}", "Two underscores in a row."),
    (f"ifc-{H40}", "No underscore."),
    (f"ifc_{H40}\n", "A line end after the name: the whole string must match."),
    (f" ifc_{H40}", "A space before the name."),
    ("tb_ac", "An ordinary string; other lengths than 40 and 64 have no special meaning."),
    ("", "The empty string."),
    # the reserved form (2.1)
    (f"ifc_{H64}", "Reserved for a later hash algorithm: not an object name in 0.1, and must not be renamed or removed by tools."),
    (f"lay_{H64}", "Reserved form with another prefix."),
    (f"ifc_{H64[:63]}", "63 digits: neither an object name nor the reserved form."),
    # valid draft names (2.4)
    ("ckt_draft-lee-sky130", None),
    ("ifc_draft-1", "A tag of one digit."),
    ("evd_draft-a", "A tag of one letter."),
    ("lay_draft-x", "Any prefix."),
    ("ckt_draft-" + "a" * 40, "A tag of 40 characters, the longest."),
    ("ckt_draft-x-", "A tag may end with a hyphen; it only has to start with a letter or digit."),
    ("ckt_draft-a--b", "Hyphens may follow each other."),
    # not draft names (2.4)
    ("ckt_draft-", "An empty tag."),
    ("ckt_draft--x", "A tag starting with a hyphen."),
    ("ckt_draft-" + "a" * 41, "A tag of 41 characters."),
    ("ckt_draft-Lee", "Upper case in the tag."),
    ("ckt_draft-a.b", "A dot in the tag; names of sidecar files start with a draft name and a dot."),
    ("ckt_draft-a_b", "An underscore in the tag."),
    ("ckt_draft-a b", "A space in the tag."),
    ("ckt_draft_x", "No hyphen after 'draft'."),
    ("ckt-draft-x", "No underscore."),
    ("i_draft-x", "Prefix of 1 character."),
    ("IMP_draft-x", "Upper case in the prefix."),
    ("ckt_DRAFT-x", "'draft' in upper case."),
    ("ckt_draft-x\n", "A line end after the name."),
    ("ckt_draft-x.notes", "The notes directory of a draft: a name beside a draft, not a draft name."),
    ("ckt_draft-x.source.jsonl", "The source list of a draft."),
]

PREFIX = r"[a-z][a-z0-9]{1,7}"
OBJECT_RE = re.compile(PREFIX + r"_[0-9a-f]{40}")
RESERVED_RE = re.compile(PREFIX + r"_[0-9a-f]{64}")
DRAFT_RE = re.compile(PREFIX + r"_draft-[a-z0-9][a-z0-9-]{0,39}")


def classify(value: str) -> dict:
    # \Z, not $: a trailing line end must not match (2.1).
    whole = lambda rx: re.fullmatch(rx.pattern + r"\Z", value) is not None  # noqa: E731
    draft = CURRENT["draft"](value) if CURRENT["draft"] else whole(DRAFT_RE)
    return {"object_name": whole(OBJECT_RE), "reserved": whole(RESERVED_RE), "draft_name": draft}


def name_vectors() -> list[dict]:
    out = []
    for value, note in CURRENT["names"]():
        row = {"value": value, **classify(value)}
        row["section"] = "2.4" if "draft" in value.lower() else "2.1"
        if note:
            row["note"] = note
        out.append(row)
    return out


# ---------------------------------------------------------------- the definitions of 0.2

HASH_02 = [
    {
        "id": "object",
        "files": {"toa.yaml": b"toa: 1\ntype: doc\ntitle: Hello\n", "README.md": b"hello\n"},
        "note": "A whole object: a manifest and one more file.",
    },
    HASH[1],
    HASH[2],
]


def names_02() -> list:
    h40 = hash_files(HASH_02[0]["files"])
    h64 = hash_files(HASH_02[0]["files"], "sha256")
    longest = 64 - len("ckt_draft-")
    return [
        (f"ifc_{h40}", None),
        (f"ckt_{h40}", None),
        (f"tbn_{h40}", None),
        (f"tpl_{h40}", None),
        (f"evd_{h40}", None),
        (f"adp_{h40}", None),
        (f"doc_{h40}", None),
        (f"lib_{h40}", None),
        (f"tb_{h40}", "The prefix of the testbenches of 0.1; in 0.2 an unregistered prefix, still an object name."),
        (f"lay_{h40}", "A prefix no type is registered for is still an object name."),
        (f"x9_{h40}", "Prefix of 2 characters: a letter, then a digit."),
        (f"abcdefgh_{h40}", "Prefix of 8 characters, the longest."),
        (f"a_{h40}", "Prefix of 1 character."),
        (f"abcdefghi_{h40}", "Prefix of 9 characters."),
        (f"1p_{h40}", "Prefix starting with a digit."),
        (f"IFC_{h40}", "Upper case in the prefix."),
        (f"ifc_{h40.upper()}", "Upper-case hexadecimal."),
        (f"ifc_{h40[:39]}", "39 hexadecimal digits."),
        (f"ifc_{h40}0", "41 hexadecimal digits."),
        (f"my_ifc_{h40}", "Two underscores."),
        (f"ifc-{h40}", "No underscore."),
        (f"ifc_{h40}\n", "A line end after the name: the whole string must match."),
        (f" ifc_{h40}", "A space before the name."),
        ("tb_ac", "An ordinary string; other lengths than 40 and 64 have no special meaning."),
        ("", "The empty string."),
        (f"ifc_{h64}", "Reserved for a later hash algorithm: not an object name in 0.2; tools do not enter, rename or remove it."),
        (f"ifc_{h64[:63]}", "63 digits: neither an object name nor the reserved form."),
        ("ckt_draft-lee-sky130", None),
        ("ifc_draft-1", "A tag of one digit."),
        ("tpl_draft-a", "A tag of one letter."),
        ("lay_draft-x", "Any prefix."),
        ("ckt_draft-" + "a" * longest, "The whole draft name has 64 characters, the longest a name may have (3.1)."),
        ("abcdefgh_draft-" + "a" * (64 - 15), "A prefix of 8 characters, and a draft name of 64 characters."),
        ("ckt_draft-x-", "A tag may end with a hyphen; it only has to start with a letter or digit."),
        ("ckt_draft-", "An empty tag."),
        ("ckt_draft--x", "A tag starting with a hyphen."),
        ("ckt_draft-" + "a" * (longest + 1), "The whole draft name has 65 characters, more than a name may have (3.1)."),
        ("ckt_draft-Lee", "Upper case in the tag."),
        ("ckt_draft-a.b", "A dot in the tag; names of sidecar files start with a draft name and a dot."),
        ("ckt_draft-a_b", "An underscore in the tag."),
        ("ckt_draft_x", "No hyphen after 'draft'."),
        ("ckt_draft-x\n", "A line end after the name."),
        ("ckt_draft-x.notes", "The notes directory of a draft: a name beside a draft, not a draft name."),
    ]


def draft_02(value: str) -> bool:
    return re.fullmatch(PREFIX + r"_draft-[a-z0-9][a-z0-9-]*\Z", value) is not None and len(value) <= 64


H = "0123456789abcdef0123456789abcdef01234567"
# Manifests (3.2): id, the type of the object, the text of toa.yaml, whether it is valid when the object is
# sealed, the rule it keeps or breaks ("yaml": the subset of 3.2.3; "fields": 3.2.1, 3.2.4, 3.3, 2.4),
# the section and a note.
MANIFESTS = [
    ("minimal", "doc", "toa: 1\ntype: doc\ntitle: Hello\n", True, "fields", "3.2.1", "The three fields every manifest has."),
    ("all-fields", "ckt",
     "toa: 1\ntype: ckt\ntitle: A comparator\ndescription: |\n  Two lines\n  of text.\ntags: [comparator, sky130]\n"
     "author: Alice Zhang\nlicense: MIT OR Apache-2.0\nbase: ckt_" + H + "\ndependencies:\n  toa:\n  - ifc_" + H + "\n"
     "  file:\n  - {file: devices.spice, match: ['version 1']}\nreferences:\n  toa:\n  - {object: doc_" + H + ", note: a note}\n",
     True, "fields", "3.2.1, 3.3", "All ten fields; items as strings and as mappings."),
    ("toa-not-first", "doc", "type: doc\ntoa: 1\ntitle: Hello\n", True, "fields", "3.2.4", "toa should come first, but need not."),
    ("item-extra-key", "doc", "toa: 1\ntype: doc\ntitle: Hello\nreferences:\n  toa:\n  - {object: ifc_" + H + ", why: later}\n",
     True, "fields", "3.3.1", "A key a tool does not know in an item is ignored."),
    ("reserved-name", "doc", "toa: 1\ntype: doc\ntitle: Hello\nreferences:\n  toa:\n  - ifc_" + H + H[:24] + "\n",
     True, "fields", "3.3.1", "A name of the reserved 64-digit form is reported, not rejected."),
    ("quoted-1e-9", "doc", "toa: 1\ntype: doc\ntitle: Hello\ndescription: '1e-9'\n", True, "yaml", "3.2.3", "1e-9 quoted is a string."),
    ("no-toa", "doc", "type: doc\ntitle: Hello\n", False, "fields", "3.2.4", "No format number, as an object of 0.1."),
    ("no-title", "evd", "toa: 1\ntype: evd\n", False, "fields", "3.2.1", "title is required for every type, evidence too."),
    ("title-nonbreaking-space", "doc", 'toa: 1\ntype: doc\ntitle: "\\u00a0"\n', True, "fields", "3.2.1",
     "A nonbreaking space is neither U+0020 nor a control character."),
    ("title-control", "doc", 'toa: 1\ntype: doc\ntitle: "\\x7f"\n', False, "fields", "3.2.1",
     "A title consisting of the DEL control character."),
    ("unknown-field", "doc", "toa: 1\ntype: doc\ntitle: Hello\nname: hello\n", False, "fields", "3.2.4",
     "A field outside the ten is an error when sealing, and ignored when reading."),
    ("unknown-column", "doc", "toa: 1\ntype: doc\ntitle: Hello\ndependencies:\n  env: [python]\n", False, "fields", "3.3.1",
     "A column a tool does not know is an error when sealing."),
    ("base-list", "doc", "toa: 1\ntype: doc\ntitle: Hello\nbase: [doc_" + H + "]\n", False, "fields", "3.4",
     "base is one object name, not a list."),
    ("toa-string", "doc", "toa: '1'\ntype: doc\ntitle: Hello\n", False, "fields", "3.2.1", "toa is the integer 1."),
    ("toa-float", "doc", "toa: 1.0\ntype: doc\ntitle: Hello\n", False, "fields", "3.2.4",
     "The YAML reader distinguishes the integer 1 from the floating-point value 1.0."),
    ("empty-license", "doc", "toa: 1\ntype: doc\ntitle: Hello\nlicense: ''\n", False, "fields", "3.2.2",
     "An empty string is not an SPDX license expression."),
    ("file-name-bom", "doc", 'toa: 1\ntype: doc\ntitle: Hello\nreferences: {file: ["a\\ufeff.txt"]}\n',
     False, "fields", "3.3.1", "A file name cannot contain U+FEFF, even if escaped in the manifest."),
    ("draft-name-elsewhere", "doc", "toa: 1\ntype: doc\ntitle: doc_draft-a\n", False, "fields", "2.4",
     "A value that is a whole draft name outside a place that names objects."),
    ("unquoted-1e-9", "doc", "toa: 1\ntype: doc\ntitle: Hello\ndescription: 1e-9\n", False, "yaml", "3.2.3",
     "No decimal point, and it starts with a digit: it must be quoted."),
    ("midpoint-down", "doc", "toa: 1\ntype: doc\ntitle: Hello\nreferences: {toa: [{object: ifc_" + H + ", midpoint: 9007199254740993.0}]}\n",
     True, "yaml", "3.2.3", "At the midpoint, the even binary64 value is 9007199254740992.0."),
    ("midpoint-up", "doc", "toa: 1\ntype: doc\ntitle: Hello\nreferences: {toa: [{object: ifc_" + H + ", midpoint: 9007199254740995.0}]}\n",
     True, "yaml", "3.2.3", "At the midpoint, the even binary64 value is 9007199254740996.0."),
    ("tagged-nonfinite", "doc", "toa: 1\ntype: doc\ntitle: Hello\nreferences: {toa: [{object: ifc_" + H + ", values: [.inf, {float: '.inf'}, -.inf, .nan]}]}\n",
     True, "yaml", "3.2.3", "An extension distinguishes a nonfinite number from a mapping or string."),
    ("unquoted-on", "doc", "toa: 1\ntype: doc\ntitle: Hello\ntags: [on]\n", False, "yaml", "3.2.3", "on must be quoted."),
    ("crlf", "doc", "toa: 1\r\ntype: doc\r\ntitle: Hello\r\n", False, "yaml", "3.2.3", "CR LF line ends."),
    ("bom", "doc", "﻿toa: 1\ntype: doc\ntitle: Hello\n", False, "yaml", "3.2.3", "A byte order mark."),
    ("no-final-lf", "doc", "toa: 1\ntype: doc\ntitle: Hello", False, "yaml", "3.2.3", "The file does not end with LF."),
    ("tab", "doc", "toa: 1\ntype: doc\ntitle: Hello\ntags:\n\t- a\n", False, "yaml", "3.2.3", "A tab used to indent."),
    ("document-marker", "doc", "---\ntoa: 1\ntype: doc\ntitle: Hello\n", False, "yaml", "3.2.3", "A --- line."),
    ("anchor", "doc", "toa: 1\ntype: doc\ntitle: &t Hello\ndescription: *t\n", False, "yaml", "3.2.3", "An anchor and an alias."),
    ("duplicate-key", "doc", "toa: 1\ntype: doc\ntitle: Hello\ntitle: Again\n", False, "yaml", "3.2.3", "A key twice."),
    ("folded", "doc", "toa: 1\ntype: doc\ntitle: Hello\ndescription: >\n  folded\n", False, "yaml", "3.2.3",
     "A folded block scalar."),
    ("multiline-quoted", "doc", "toa: 1\ntype: doc\ntitle: 'Hello\n  world'\n", False, "yaml", "3.2.3",
     "A quoted scalar over two lines."),
]
TEXT_ONLY = {"draft-name-elsewhere"}  # checked by the object rules, outside the manifest definition
# The rule of 3.2.3 each "yaml" case above keeps or breaks.
YAML_RULE = {"midpoint-down": 9, "midpoint-up": 9, "tagged-nonfinite": 9, "quoted-1e-9": 10, "unquoted-1e-9": 10, "unquoted-on": 10, "crlf": 1, "bom": 1, "no-final-lf": 1,
             "tab": 4, "document-marker": 2, "anchor": 3, "duplicate-key": 3, "folded": 7, "multiline-quoted": 5}
# More "yaml" cases, two or more for every rule of 3.2.3: id, the text after the three fields every manifest has,
# whether it keeps the rules, the rule, and a note. Each keeps every other rule; the type is doc.
B3 = "toa: 1\ntype: doc\ntitle: Hello\n"
REF = "references:\n  toa:\n  - "  # an item of references.toa, whose keys other than object and note are ignored
YAML = [
    ("y1-printable", 'description: "Gr\u00fc\u00dfe \u4f60\u597d \\e[0m \\x7f"\n', True, 1,
     "Characters beyond ASCII are written as they are; ESC and DEL only as escapes in double quotes."),
    ("y1-esc", "description: a\x1b[0mb\n", False, 1, "A raw ESC."),
    ("y1-del", "description: a\x7fb\n", False, 1, "A raw DEL."),
    ("y1-nel", "description: a\x85b\n", False, 1, "A raw U+0085, a control character of C1."),
    ("y1-feff", "description: a\ufeffb\n", False, 1, "U+FEFF inside the file."),
    ("y1-fffe", "description: a\ufffeb\n", False, 1, "U+FFFE, which is no character."),
    ("y2-depth-16", REF + "{object: ifc_" + H + ", x: " + "[" * 12 + "a" + "]" * 12 + "}\n", True, 2,
     "Sixteen levels: the top mapping, references, the list toa, the item, and twelve lists inside each other."),
    ("y2-depth-17", REF + "{object: ifc_" + H + ", x: " + "[" * 13 + "a" + "]" * 13 + "}\n", False, 2,
     "Seventeen levels."),
    ("y2-directive", "%YAML 1.2\n", False, 2, "A directive."),
    ("y3-quoted-keys", "'description': Quoted keys\n\"tags\": [a]\n", True, 3, "Keys may be quoted."),
    ("y3-complex-key", "? description\n: complex\n", False, 3, "A complex key."),
    ("y3-tag", "description: !!str tagged\n", False, 3, "A tag."),
    ("y3-number-key", REF + "{object: ifc_" + H + ", 1: one}\n", False, 3, "A key read as an integer."),
    ("y4-tabs-inside", "description: 'a\tb'\nauthor: |\n  a\tb\n", True, 4,
     "A tab inside a quoted scalar and in the content of a block scalar."),
    ("y4-tab-comment", "description: text # a\tcomment\n", False, 4, "A tab in a comment."),
    ("y4-tab-after-colon", "description:\ttext\n", False, 4, "A tab after a colon."),
    ("y5-one-line", "tags: [a, 'b c', \"d\"]\n", True, 5, "A flow collection on one line."),
    ("y5-plain-two-lines", "description: one\n  two\n", False, 5, "A plain scalar continued on the next line."),
    ("y5-flow-two-lines", "tags: [a,\n  b]\n", False, 5, "A flow collection over two lines."),
    ("y6-block", "dependencies:\n  toa:\n  - ifc_" + H + "\n  file:\n  - file: devices.spice\n    match: ['version 1']\n"
     "tags:\n- a\n- b\n", True, 6,
     "Sequences indented as much as their keys; a mapping that starts on the line of its -."),
    ("y6-dash-dash", "tags:\n- - a\n", False, 6, "A block sequence on the line of a -."),
    ("y6-dash-alone", "tags:\n-\n", False, 6, "A - with nothing after it and nothing below."),
    ("y6-block-on-key-line", "tags: - a\n", False, 6, "A block sequence on the line of its key."),
    ("y6-misaligned", "dependencies:\n    toa: []\n  file: []\n", False, 6, "Two entries of one mapping indented unlike."),
    ("y7-block", "description: |\n  one\n\n    two\n\n\n" + REF + "object: ifc_" + H + "\n    note: |-\n      a note\n",
     True, 7,
     "Spaces beyond the indentation are kept, empty lines at the end are not; the content of the note is indented "
     "more than its key, which starts on the line of a -."),
    ("y7-header-comment", "description: | # a comment\n  text\n", False, 7, "A comment after the header."),
    ("y7-indicator", "description: |2\n  text\n", False, 7, "An indentation indicator."),
    ("y7-first-empty", "description: |\n\n  text\n", False, 7, "The first line of the content is empty."),
    ("y7-no-content", "description: |\nauthor: Alice\n", False, 7, "No content."),
    ("y7-under-key", REF + "object: ifc_" + H + "\n    note: |\n    text\n", False, 7,
     "The content is indented as much as its key, more than the line's -."),
    ("y8-flow", REF + "{object: ifc_" + H + ", note: 'a, b'}\ntags: [a , b,c]\ndependencies: {}\n", True, 8,
     "Spaces before and after a comma; a comma in a quoted scalar; an empty mapping."),
    ("y8-trailing-comma", "tags: [a, b,]\n", False, 8, "A trailing comma."),
    ("y8-empty-value", REF + "{object: ifc_" + H + ", note:}\n", False, 8, "A flow mapping entry without a value."),
    ("y8-space-value", REF + "{object: ifc_" + H + ", note: }\n", False, 8, "Only a space after the colon."),
    ("y8-space-in-bracket", "tags: [ a]\n", False, 8, "A space right after the opening bracket."),
    ("y8-no-space", REF + "{object: ifc_" + H + ", note:x}\n", False, 8, "No space after a colon in a flow mapping."),
    ("y9-numbers", REF + "{object: ifc_" + H + ", i: -12, f: 1.0e-9, g: 1.2345678901234567890123456789e-12, "
     "z: ~, b: true, s: 0.5}\n", True, 9, "Integers, floating-point numbers of any length, null and a boolean."),
    ("y9-19-digits", REF + "{object: ifc_" + H + ", i: 1234567890123456789}\n", False, 9, "An integer of 19 digits."),
    ("y9-infinite", REF + "{object: ifc_" + H + ", f: 1.0e+999}\n", False, 9, "A floating-point number with no finite value."),
    ("y10-quoted", "description: 'on'\nauthor: '2026-10-30'\ntags: ['007', '<<']\n", True, 10, "Quoted, they are strings."),
    ("y10-merge", "tags: [<<]\n", False, 10, "<< must be quoted."),
    ("y10-true-case", "tags: [True]\n", False, 10, "True in any case must be quoted."),
    ("y11-plain", "description: a#b c:d http://example.org/x?y=1\n", True, 11,
     "# and : inside a plain scalar, when no space comes before # and none after :."),
    ("y11-question", "description: ?a\n", False, 11, "A plain scalar that starts with ?."),
    ("y11-colon-space", "description: a: b\n", False, 11, "A plain scalar that contains ': '."),
    ("y11-key-colon", "description:: x\n", False, 11, "A key that ends with :."),
    ("y12-escapes", "description: \"\\e\\x41\\u00e9\\U0001F600\\\\\\\"\"\nauthor: 'it''s'\n", True, 12,
     "Escapes of double quotes; a quote doubled in single quotes."),
    ("y12-slash", "description: \"a\\/b\"\n", False, 12, "The escape \\/."),
    ("y12-backslash-space", "description: \"a\\ b\"\n", False, 12, "A backslash before a space."),
    ("y12-surrogate", "description: \"\\ud800\"\n", False, 12, "Half of a surrogate pair."),
    ("y12-after-quote", "description: 'a'b\n", False, 12, "Something after the closing quote."),
    ("y13-comments", "# a comment\ndescription: |\n  # content, not a comment\ntags: [a] # a comment\n"
     "author: Alice   # after spaces\n", True, 13, "Comments on their own lines and after values."),
    ("y13-after-key", "dependencies: # a comment\n  toa: []\n", False, 13,
     "A comment after a key with nothing after it."),
    ("y13-after-dash", "tags:\n- # a comment\n  - a\n", False, 13, "A comment after a - with nothing after it."),
    ("y14-spaces", "description: Hello   # a comment after spaces\ntags: [a,   b]\n", True, 14,
     "Several spaces may stand before a comment and around a comma."),
    ("y14-trailing-space","description: text \n", False, 14, "A line that ends with a space."),
    ("y14-space-line", "description: text\n  \nauthor: Alice\n", False, 14, "A line of spaces only."),
    ("y14-two-spaces", "description:  text\n", False, 14, "Two spaces after a colon."),
    ("y14-dash-spaces", "tags:\n-  a\n", False, 14, "Two spaces after a -."),
    # The five kinds of round 8, each where no field check can stand in for the syntax: positive and negative.
    ("y6-dash-below", "references:\n  toa:\n  -\n    object: ifc_" + H + "\n    note: below its dash\n", True, 6,
     "A - with nothing after it, and the mapping it holds on the next lines, indented more than the -."),
    ("y6-dash-alone-ignored", REF + "object: ifc_" + H + "\n    x:\n    -\n", False, 6,
     "A - with nothing after it and nothing below, in a key of an item that reading ignores: only the syntax fails."),
    ("y6-scalar-below", "description:\n  text\n", False, 6, "A plain scalar on the line below its key."),
    ("y6-flow-below", "tags:\n  [a]\n", False, 6, "A flow collection on the line below its key."),
    ("y6-scalar-below-dash", "tags:\n-\n  a\n", False, 6, "A plain scalar on the line below its -."),
    ("y8-space-before-close", "tags: [a ]\n", False, 8, "A space right before the closing bracket."),
    ("y13-comment-after-block", "description: |\n  one\n # a comment, indented less\nauthor: Alice\n", True, 13,
     "A comment line indented less than the content of a block scalar ends the content, and is ignored."),
    ("y13-content-after-comment", "description: |\n  one\n # a comment, indented less\n  two\n", False, 6,
     "After the comment that ended the block scalar, a line indented more than its key belongs to no collection."),
    ("y11-hash-in-flow", "tags: [a#b, rev#2]\n", True, 11, "# inside a plain scalar of a flow collection, with no space before it."),
    ("y11-space-hash-in-flow", "tags: [a #b]\n", False, 11, "' #' inside a flow collection: a plain scalar does not contain it."),
    ("y10-other-digit", "description: \u00b2a\nauthor: \u0660a\n", True, 10,
     "Only 0 to 9 are digits: a plain scalar may start with another character that Unicode calls a digit."),
    ("y3-long-quoted-item", "tags:\n- '" + "k" * 1025 + "'\n", True, 3,
     "A quoted sequence item is a value and is not subject to the implicit key limit."),
]
for style in ("block", "flow"):
    for spelling, quote, letter in (("plain", "", "k"), ("quoted", '"', "k"),
                                    ("plain-unicode", "", "界"), ("quoted-unicode", "'", "界")):
        for length in (1024, 1025):
            key = quote + letter * (length - 2 * len(quote)) + quote
            ref = (f"{REF}object: ifc_{H}\n    {key}: 1\n" if style == "block"
                   else f"{REF}{{object: ifc_{H}, {key}: 1}}\n")
            case = f"y3-key-{length}" if (style, spelling) == ("block", "plain") else f"y3-key-{style}-{spelling}-{length}"
            YAML.append((case, ref, length == 1024, 3,
                         f"A {style} mapping key of {length} Unicode characters as written, including any quotes."))
# Cases a reader that is not sealing judges otherwise than sealing (3.2.4): unknown fields and columns are ignored.
READING = {"unknown-field": True, "unknown-column": True, "empty-license": True}


# Places that name objects in type files (chapter 9): id, the type, the text of the type file, whether it passes
# the field definition, the places as (JSON pointer, "value" or "key") with the marks expected there, and a note.
SIM = ("conditions: {parameters: {}, options: {}, models: []}\n"
       "environment:\n  simulator: {name: spectre, version: '23.1.0.071', command: spectre input.scs}\nmetrics: {}\n")
OBJ = {"toaName": "object", "toaDependency": True}
SEALED = {"toaName": "sealed", "toaDependency": True}
PLACES = [
    ("ckt-draft", "ckt",
     "ifc: ifc_draft-comp\nsubckt: comp\nform: transistor\nfiles:\n  netlist: [comp.scs]\n"
     "uses:\n  latch: ckt_draft-latch\n  buf: ckt_" + H + "\n", True,
     [("/ifc", "value", {**OBJ, "toaPrefix": "ifc"}), ("/uses/buf", "value", {**OBJ, "toaPrefix": "ckt"}),
      ("/uses/latch", "value", {**OBJ, "toaPrefix": "ckt"})],
     "A draft: draft names and object names alike are places; sealing replaces the draft names."),
    ("ckt-wrong-prefix", "ckt",
     "ifc: tbn_" + H + "\nsubckt: comp\nform: transistor\nfiles:\n  netlist: [comp.scs]\n", False, [],
     "An object of another prefix does not pass the schema with the mark, so it is no place, and the file fails."),
    ("ckt-draft-elsewhere", "ckt",
     "ifc: ifc_" + H + "\nsubckt: comp\nform: transistor\nfiles:\n  netlist: [comp.scs]\nprocess: ckt_draft-x\n", True,
     [("/ifc", "value", {**OBJ, "toaPrefix": "ifc"})],
     "process is not a place: the field definition lets it pass, but sealing stops on the draft name there (2.4)."),
    ("lib-keys", "lib",
     "members:\n  ckt_draft-a: {label: a}\n  ifc_" + H + ": {group: g}\n", True,
     [("/members/ckt_draft-a", "key", OBJ), ("/members/ifc_" + H, "key", OBJ)],
     "The keys of members are places, of any prefix; keys and values are replaced alike."),
    ("tpl-null", "tpl",
     "configs:\n  a: {tbn: tbn_draft-t, dut: ckt_" + H + "}\n  b: {dut: null}\ntests:\n- [a, b]\n", True,
     [("/configs/a/dut", "value", {**OBJ, "toaPrefix": "ckt"}), ("/configs/a/tbn", "value", {**OBJ, "toaPrefix": "tbn"})],
     "null removes a key when combining (15.2): it is no place."),
    ("tpl-blank-parameter", "tpl", "configs:\n  a: {parameters: {vdd: '   '}}\ntests:\n- [a]\n", False, [],
     "A string parameter must contain a non-whitespace character."),
    ("tpl-blank-option", "tpl", 'configs:\n  a: {options: {temp: " \\u00a0"}}\ntests:\n- [a]\n', False, [],
     "A string option consisting of spaces, including a nonbreaking space, has no value to write."),
    ("tpl-model-name-bom", "tpl", 'configs:\n  a: {models: [{file: "a\\ufeff.scs"}]}\ntests:\n- [a]\n', False, [],
     "A model file cannot have U+FEFF in its name."),
    ("evd-sealed", "evd",
     "kind: sim\ndut: ckt_" + H + "\ntbn: tbn_" + H + "\nadp: adp_" + H + "\n" + SIM, True,
     [("/adp", "value", {**SEALED, "toaPrefix": "adp"}), ("/dut", "value", {**SEALED, "toaPrefix": "ckt"}),
      ("/tbn", "value", {**SEALED, "toaPrefix": "tbn"})],
     "What an evidence record names is marked sealed: it must already be objects."),
    ("evd-draft", "evd",
     "kind: sim\ndut: ckt_draft-x\ntbn: tbn_" + H + "\n" + SIM, False,
     [("/tbn", "value", {**SEALED, "toaPrefix": "tbn"})],
     "A draft name where the mark is sealed does not pass, so it is no place, and sealing stops; the draft is not sealed first (7.1)."),
    ("adp-items", "adp",
     "kind: ifc\nifc: [ifc_" + H + ", ifc_draft-b]\npins: same\n", True,
     [("/ifc/0", "value", {**OBJ, "toaPrefix": "ifc"}), ("/ifc/1", "value", {**OBJ, "toaPrefix": "ifc"})],
     "Every item of a list can be a place."),
    ("evd-manifest-draft", "evd",
     "kind: sim\ndut: ckt_" + H + "\ntbn: tbn_" + H + "\n" + SIM, True,
     [("/dut", "value", {**SEALED, "toaPrefix": "ckt"}), ("/tbn", "value", {**SEALED, "toaPrefix": "tbn"})],
     "The type file is fine, but toaSealedManifest at the root of the field definition says that what the manifest "
     "names must already be objects: the draft names in its dependencies.toa and references.toa stop sealing."),
    ("conflicting-marks", "xcf", "ref: ckt_" + H + "\n", True, [],
     "An object name passes both branches of the anyOf, one marked object and the other sealed: the marks conflict, "
     "so the field definition is at fault, and a tool must not use it (chapter 9)."),
    ("conflicting-marks-draft", "xcf", "ref: ckt_draft-x\n", True,
     [("/ref", "value", {**OBJ, "toaPrefix": "ckt"})],
     "The same field definition, but a draft name passes only the branch marked object: on this value nothing "
     "conflicts. Whether marks conflict is decided value by value."),
    ("tpl-disclose", "tpl",
     "configs:\n  tt: {models: [{file: models.scs, section: tt}, {file: extra.scs}]}\n"
     "  ff: {models: [{file: models.scs, section: ff}]}\n  none: {models: null}\ntests:\n- [tt]\n- [ff]\n", True, [],
     "The sections of models are marked toaDisclose: a tool that tidies before publishing lists them (chapter 11). "
     "A model without a section, and null, give nothing."),
    ("evd-disclose", "evd",
     "kind: sim\ndut: ckt_" + H + "\ntbn: tbn_" + H + "\nconditions:\n  parameters: {}\n  options: {}\n  models:\n"
     "  - {file: models.scs, section: tt}\n  - {file: devices.va}\n"
     "environment:\n  simulator: {name: spectre, version: '23.1.0.071', command: spectre input.scs}\nmetrics: {}\n", True,
     [("/dut", "value", {**SEALED, "toaPrefix": "ckt"}), ("/tbn", "value", {**SEALED, "toaPrefix": "tbn"})],
     "The section of a model in an evidence record is marked toaDisclose, found by the then of the field definition "
     "that kind selects."),
]

TOKEN_DISCLOSE = {}
for edge, token in [
    ("space", '"x temp=27"'), ("unicode-space", '"tt\\u00a01"'),
    ("line-comment", '"x//y"'), ("block-comment", '"x/*y"'),
    ("tail-backslash", "'slow\\'"), ("tail-lf", '"ok\\n"'),
    ("inner-backslash", "'a\\b'"), ("spice-expression", json.dumps("'1.8*k'")),
]:
    valid = edge in {"inner-backslash", "spice-expression"}
    for field, key in [("parameters", "vdd"), ("options", "temp"), ("probes", "mid")]:
        PLACES.append((f"tpl-{field}-{edge}", "tpl", f"configs:\n  a: {{{field}: {{{key}: {token}}}}}\ntests:\n- [a]\n",
                       valid, [], f"Netlist token boundary for {field}: {edge}."))
    section_id = f"tpl-section-{edge}"
    PLACES.append((section_id, "tpl", f"configs:\n  a: {{models: [{{file: model.scs, section: {token}}}]}}\ntests:\n- [a]\n",
                   valid, [], f"Model section uses the same netlist token boundary: {edge}."))
    if valid:
        TOKEN_DISCLOSE[section_id] = ["/configs/a/models/0/section"]

for field, key in [("parameters", "vdd"), ("options", "temp")]:
    for valid, token in [(True, '"a/b"'), (False, '"a/*b"')]:
        text = (f"ifc: ifc_{H}\nsocket: dut\nfiles: {{netlist: [tb.scs]}}\n"
                "analyze: {entry: analyze.py, python: '3.10', results: psfascii}\n"
                "metrics: [{id: gain, unit: V/V, better: higher, tolerance: {abs: 0}}]\n")
        text += f"{field}: {{{key}: {{description: A default, default: {token}}}}}\n"
        PLACES.append((f"tbn-{field}-{'safe' if valid else 'comment'}", "tbn", text, valid,
                       [("/ifc", "value", {**OBJ, "toaPrefix": "ifc"})],
                       "A testbench default must be a single netlist token."))

for valid, token in [(True, '"latch.MID"'), (False, '"latch\\u2003MID"')]:
    text = f"kind: sim\ndut: ckt_{H}\ntbn: tbn_{H}\nprobes: {{mid: {token}}}\n" + SIM
    PLACES.append((f"evd-probe-{'safe' if valid else 'unicode-space'}", "evd", text, valid,
                   [("/dut", "value", {**SEALED, "toaPrefix": "ckt"}), ("/tbn", "value", {**SEALED, "toaPrefix": "tbn"})],
                   "The net of a probe in an evidence record cannot contain Unicode White_Space."))

# The values marked toaDisclose (chapter 9), as JSON pointers; none in the other cases.
DISCLOSE = {**TOKEN_DISCLOSE, "tpl-disclose": ["/configs/ff/models/0/section", "/configs/tt/models/0/section"],
            "evd-disclose": ["/conditions/models/0/section"]}
# The manifest beside a type file, where a case needs one, and the draft names in it that toaSealedManifest forbids.
MANIFEST_OF = {
    "evd-manifest-draft": ("toa: 1\ntype: evd\ntitle: A record\ndependencies:\n  toa:\n  - ckt_" + H + "\n  - tbn_" + H
                           + "\n  - ckt_draft-x\nreferences:\n  toa:\n  - {object: tpl_draft-p, note: the plan}\n",
                           ["/dependencies/toa/2", "/references/toa/0/object"]),
}
SEALED_MANIFEST = {"evd"}  # the types whose field definitions have toaSealedManifest at the root
# Field definitions written into a case instead of types/<type>.schema.json, for faults no published one has:
# two branches of an anyOf, one marked object and the other sealed, conflict on a value that passes both.
CONFLICT_SCHEMA = {
    "$schema": "https://json-schema.org/draft/2020-12/schema", "type": "object",
    "properties": {"ref": {"anyOf": [
        {"type": "string", "pattern": r"^ckt_([0-9a-f]{40}|draft-[a-z0-9][a-z0-9\-]*)$", **OBJ, "toaPrefix": "ckt"},
        {"type": "string", "pattern": "^ckt_[0-9a-f]{40}$", **SEALED, "toaPrefix": "ckt"}]}}}
SCHEMA_OF = {"conflicting-marks": CONFLICT_SCHEMA, "conflicting-marks-draft": CONFLICT_SCHEMA}
# The values or keys on which the marks conflict, as (JSON pointer, "value" or "key"); none in the other cases.
CONFLICTS = {"conflicting-marks": [("/ref", "value")]}
NAME_MARKS = ("toaName", "toaDependency", "toaPrefix")


def place_vectors() -> list[dict]:
    rows = []
    for i, ty, text, valid, places, note in PLACES:
        row = {"id": i, "type": ty, "text": text, "valid": valid,
               "places": [{"pointer": ptr, "at": at, **marks} for ptr, at, marks in places],
               "conflicts": [{"pointer": ptr, "at": at} for ptr, at in CONFLICTS.get(i, [])],
               "disclose": DISCLOSE.get(i, []),
               "sealed_manifest": ty in SEALED_MANIFEST}
        if i in SCHEMA_OF:
            row["schema"] = SCHEMA_OF[i]
        if i in MANIFEST_OF:
            row["manifest"], row["manifest_drafts"] = MANIFEST_OF[i]
        rows.append({**row, "section": "9", "note": note})
    for extra in CURRENT.get("extra_places", ()):
        row = {
            "id": extra["id"], "type": extra["type"], "text": extra["text"], "valid": extra["valid"],
            "places": [{"pointer": ptr, "at": at, **marks} for ptr, at, marks in extra["places"]],
            "conflicts": [], "disclose": extra.get("disclose", []),
            "sealed_manifest": extra["type"] in SEALED_MANIFEST,
        }
        if "reading" in extra:
            row["reading"] = extra["reading"]
        if "draft_outside" in extra:
            row["draft_outside"] = extra["draft_outside"]
        if "manifest" in extra:
            row["manifest"], row["manifest_drafts"] = extra["manifest"], extra["manifest_drafts"]
        rows.append({**row, "section": extra.get("section", "9"), "note": extra["note"]})
    return rows


def manifest_drafts(manifest: dict) -> list[str]:
    """The draft names in dependencies.toa and references.toa of a manifest, as JSON pointers."""
    found = []
    for field in ("dependencies", "references"):
        for n, item in enumerate((manifest.get(field) or {}).get("toa") or []):
            name, ptr = (item, f"/{field}/toa/{n}") if isinstance(item, str) else (item.get("object"), f"/{field}/toa/{n}/object")
            if isinstance(name, str) and draft_02(name):
                found.append(ptr)
    return found


def find_places(schema, value, pointer: str, passes) -> list[dict]:
    """The places that name objects (chapter 9), for the keywords the field definitions of 0.2 use,
    and the values marked toaDisclose, with "at": "disclose"."""
    found = []
    if not isinstance(schema, dict):
        return found
    marks = {k: v for k, v in schema.items() if k in NAME_MARKS}
    if "toaName" in marks and isinstance(value, str) and passes(schema, value):
        found.append({"pointer": pointer, "at": "value", **marks})
    if schema.get("toaDisclose") is True and passes(schema, value):
        found.append({"pointer": pointer, "at": "disclose"})
    for key in ("allOf", "anyOf", "oneOf"):
        for sub in schema.get(key, []):
            found += find_places(sub, value, pointer, passes)
    if "if" in schema:
        branch = schema.get("then") if passes(schema["if"], value) else schema.get("else")
        found += find_places(branch, value, pointer, passes)
    if isinstance(value, dict):
        props, more, names = schema.get("properties", {}), schema.get("additionalProperties"), schema.get("propertyNames")
        for k, v in value.items():
            here = pointer + "/" + k.replace("~", "~0").replace("/", "~1")
            found += find_places(props[k] if k in props else more, v, here, passes)
            if isinstance(names, dict) and "toaName" in names and passes(names, k):
                found.append({"pointer": here, "at": "key", **{m: x for m, x in names.items() if m in NAME_MARKS}})
    if isinstance(value, list):
        for i, v in enumerate(value):
            found += find_places(schema.get("items"), v, f"{pointer}/{i}", passes)
    return found


def merge_places(found: list[dict]) -> tuple[list[dict], list[dict]]:
    """The places, one for each value or key, and the values or keys whose marks conflict (chapter 9)."""
    by = {}
    for f in found:
        by.setdefault((f["pointer"], f["at"]), []).append(f)
    places, conflicts = [], []
    for (ptr, at), fs in sorted(by.items()):
        if all(f == fs[0] for f in fs):
            places.append(fs[0])
        else:
            conflicts.append({"pointer": ptr, "at": at})
    return places, conflicts


def check_places() -> list[str]:
    """The vectors of places against the field definitions, where jsonschema is installed."""
    import vectors_03
    try:
        import yaml
        Validator = field_validator()
        Reading = field_validator(reading=True)
    except ImportError as e:
        if os.environ.get("CI"):
            return [f"the conformance checks need jsonschema and PyYAML: {e}"]
        return []

    def passes(schema, value) -> bool:
        return Validator(schema).is_valid(value)

    problems = []
    for row in place_vectors():
        schema = row.get("schema")
        if schema is None:
            schema = json.loads((FIELD_DEFINITIONS / f"{row['type']}.schema.json").read_bytes(), parse_float=Decimal)
        elif errors := pattern_problems(schema, f"places.json {row['id']}"):
            problems += errors
            continue
        data = yaml_value(row["text"])
        if passes(schema, data) != row["valid"]:
            problems.append(f"places.json {row['id']}: the field definition says {'invalid' if row['valid'] else 'valid'}")
        if "reading" in row and Reading(schema).is_valid(data) != row["reading"]:
            problems.append(f"places.json {row['id']}: reading gives {not row['reading']}, expected {row['reading']}")
        found = find_places(schema, data, "", passes)
        disclose = sorted({f["pointer"] for f in found if f["at"] == "disclose"})
        got, conflicts = merge_places([f for f in found if f["at"] != "disclose"])
        if disclose != row["disclose"]:
            problems.append(f"places.json {row['id']}: the values marked toaDisclose are {disclose}")
        if got != row["places"]:
            problems.append(f"places.json {row['id']}: the field definition gives the places {got}")
        if conflicts != row["conflicts"]:
            problems.append(f"places.json {row['id']}: the marks conflict at {conflicts}")
        if (schema.get("toaSealedManifest") is True) != row["sealed_manifest"]:
            problems.append(f"places.json {row['id']}: toaSealedManifest of the field definition differs")
        if "manifest" in row and manifest_drafts(yaml_value(row["manifest"])) != row["manifest_drafts"]:
            problems.append(f"places.json {row['id']}: the draft names of the manifest differ")
        if "draft_outside" in row:
            got_outside = vectors_03.drafts_outside_places(data, row["places"], draft_02)
            if got_outside != row["draft_outside"]:
                problems.append(f"places.json {row['id']}: draft names outside places are {got_outside}")
    return problems


def manifest_vectors() -> list[dict]:
    rows = [(i, ty, text, valid, rule, sec, note, YAML_RULE.get(i)) for i, ty, text, valid, rule, sec, note in MANIFESTS]
    rows += [(i, "doc", B3 + text, valid, "yaml", "3.2.3", note, n) for i, text, valid, n, note in YAML]
    rows += list(CURRENT.get("extra_manifests", ()))
    out = []
    for i, ty, text, valid, rule, sec, note, n in rows:
        row = {"id": i, "type": ty, "text": text, "valid": valid, "reading": READING.get(i, valid), "rule": rule}
        syntax = rule == "fields" or valid
        row["syntax"] = syntax
        if rule == "yaml":
            row["yaml_rule"] = n
        if syntax:
            value = yaml_value(text)
            try:
                json.dumps(value, allow_nan=False)
            except ValueError:
                row["typed_value"] = typed_value(value)
            else:
                row["value"] = value
        out.append({**row, "section": sec, "note": note})
    return out


def typed_value(value):
    """A YAML tree with scalar types and binary64 bits, including nonfinite values."""
    if type(value) is int:
        return {"i": str(value)}
    if type(value) is float:
        bits = struct.unpack("<Q", struct.pack("<d", value))[0]
        return {"f": "nan" if math.isnan(value) else str(bits)}
    if isinstance(value, str):
        return {"s": value}
    if isinstance(value, list):
        return [typed_value(item) for item in value]
    if isinstance(value, dict):
        return {"m": [[k, typed_value(v)] for k, v in value.items()]}
    return value


def yaml_value(text: str):
    """What a manifest that keeps 3.2.3 reads as, by the reader of yamlsub.py."""
    import yamlsub
    return yamlsub.load(text.encode())


def names_03() -> list:
    import vectors_03
    h40 = hash_files(HASH_02[0]["files"])
    h64 = hash_files(HASH_02[0]["files"], "sha256")
    return vectors_03.names_03(h40, h64, names_02())


def _load_03() -> dict:
    import vectors_03
    return {
        "dir": ROOT / "spec" / "0.3" / "vectors",
        "types": ROOT / "spec" / "0.3" / "types",
        "hash": HASH_02,
        "names": names_03,
        "draft": draft_02,
        "manifests": True,
        "lay": True,
        "extra_manifests": vectors_03.MANIFESTS_03,
        "extra_text_only": vectors_03.TEXT_ONLY_03,
        "extra_places": vectors_03.PLACES_03,
    }


VERSIONS = {
    "0.1": {"dir": ROOT / "spec" / "vectors", "hash": HASH, "names": lambda: NAMES, "draft": None, "manifests": False},
    "0.2": {"dir": ROOT / "spec" / "0.2" / "vectors", "types": ROOT / "spec" / "0.2" / "types",
            "hash": HASH_02, "names": names_02, "draft": draft_02, "manifests": True},
    "0.3": _load_03(),
}
CURRENT = VERSIONS["0.1"]
HASH_NOW = HASH


def use(version: str):
    """Make the functions below work on the vectors of one version."""
    global VECTORS, HASH_NOW, CURRENT, FIELD_DEFINITIONS
    CURRENT = VERSIONS[version]
    VECTORS = CURRENT["dir"]
    HASH_NOW = CURRENT["hash"]
    FIELD_DEFINITIONS = CURRENT.get("types", ROOT / "spec" / "0.2" / "types")


# ---------------------------------------------------------------- writing and checking


def dump(data) -> bytes:
    return (json.dumps(data, indent=2, ensure_ascii=False, allow_nan=False) + "\n").encode()


# The file samples.csv of a Monte Carlo record (16.3): id, the ids of the metrics in their order, first, last, the
# text, and None when the file keeps 16.3 or else what it breaks, and a note. The statistics are computed below.
SAMPLES = [
    ("two-metrics", ["offset", "delay"], 1, 4,
     "sample,offset,delay\n1,1.5e-3,2.0e-10\n2,-2.5e-3,\n3,,\n4,0.5e-3,3.0e-10\n", None,
     "Sample 2 did not give delay; the simulation of sample 3 failed. Values may be written with or without exponent."),
    ("decision", ["ok"], 11, 15, "sample,ok\n11,1\n12,0\n13,1\n14,1\n15,0\n", None,
     "A metric of 0 and 1: mean is the fraction that gave 1. The range starts at first."),
    ("one-sample", ["gain"], 7, 7, "sample,gain\n7,42.0\n", None, "n is 1: mean, min and max, but no sigma."),
    ("signed-zero", ["gain"], 1, 2, "sample,gain\n1,-0.0\n2,0.0\n", None,
     "The two representations of zero are equal in comparisons of values and statistics."),
    ("none-given", ["gain"], 1, 2, "sample,gain\n1,\n2,\n", None, "No sample gave the metric: n is 0, and only n and failed are written."),
    ("quoted", ["gain"], 1, 1, "sample,gain\n1,\"42.0\"\n", "value", "A quoted field."),
    ("spaces", ["gain"], 1, 1, "sample,gain\n1, 42.0\n", "value", "A space in a field."),
    ("no-decimal-point", ["gain"], 1, 1, "sample,gain\n1,1e-9\n", "value", "1e-9 lacks the decimal point required by 3.2.3."),
    ("unsigned-exponent", ["gain"], 1, 1, "sample,gain\n1,1.0e9\n", "value",
     "The decimal point is present but the exponent lacks a sign."),
    ("infinite", ["gain"], 1, 1, "sample,gain\n1,.inf\n", "value", ".inf is not written."),
    ("out-of-order", ["gain"], 1, 2, "sample,gain\n2,1.0\n1,2.0\n", "samples", "The samples are not in order."),
    ("missing-sample", ["gain"], 1, 3, "sample,gain\n1,1.0\n3,2.0\n", "samples", "Sample 2 has no line."),
    ("header", ["gain", "noise"], 1, 1, "sample,noise,gain\n1,1.0,2.0\n", "header",
     "The columns are not in the order of the metrics of the testbench."),
    ("no-final-lf", ["gain"], 1, 1, "sample,gain\n1,1.0", "lines", "The last line does not end with LF."),
    ("columns", ["gain"], 1, 1, "sample,gain\n1,1.0,2.0\n", "columns", "A line with more fields than the header."),
    ("order", ["x"], 1, 3, "sample,x\n1,0.1\n2,0.2\n3,0.3\n", None,
     "Added in the order of the samples, (0.1 + 0.2) + 0.3 is 0.6000000000000001, and the mean 0.20000000000000004; "
     "another order gives 0.2. Only the order of 16.3 passes."),
    ("plus-sign", ["gain"], 1, 1, "sample,gain\n+1,1.0\n", "samples", "The number of a sample is [1-9][0-9]*, with no sign."),
    ("leading-zero", ["gain"], 1, 1, "sample,gain\n01,1.0\n", "samples", "A sample number has no leading zero."),
    ("overflow-sum", ["x"], 1, 2, "sample,x\n1,1.0e+308\n2,1.0e+308\n", "overflow",
     "The mean could be written, but the sum overflows first: no record can be written for these samples."),
    ("overflow-square", ["x"], 1, 2, "sample,x\n1,1.0e+200\n2,-1.0e+200\n", "overflow",
     "The square of a difference from the mean overflows when computing sigma."),
]


def read_samples(text: str, metrics: list[str], first: int, last: int) -> list[list[float | None]]:
    """The values of samples.csv by sample and metric (16.3); raises ValueError with what is broken."""
    import yamlsub
    if not text.endswith("\n") or "\r" in text:
        raise ValueError("lines")
    lines = text[:-1].split("\n")
    if lines[0] != ",".join(["sample", *metrics]):
        raise ValueError("header")
    rows = []
    for line in lines[1:]:
        fields = line.split(",")
        if len(fields) != len(metrics) + 1:
            raise ValueError("columns")
        if not re.fullmatch(r"[1-9][0-9]*", fields[0]):
            raise ValueError("samples")
        rows.append((int(fields[0]), fields[1:]))
    if [k for k, _ in rows] != list(range(first, last + 1)):
        raise ValueError("samples")
    out = []
    for _, fields in rows:
        values = []
        for f in fields:
            if f == "":
                values.append(None)
            elif yamlsub.INT.fullmatch(f) or (yamlsub.FLOAT.fullmatch(f) and math.isfinite(float(f))):
                values.append(float(f))
            else:
                raise ValueError("value")
        out.append(values)
    return out


def sample_statistics(rows: list[list[float | None]], metrics: list[str]) -> dict:
    """The statistics of 16.3: binary64, each step rounded to nearest, added in the order of the samples.

    Python's float arithmetic is binary64, rounds to nearest with ties to even, and fuses nothing. A step that
    overflows raises ValueError("overflow"): the statistics cannot be computed (16.3)."""
    def step(v: float) -> float:
        if math.isinf(v):
            raise ValueError("overflow")
        return v

    stats = {}
    for j, m in enumerate(metrics):
        xs = [r[j] for r in rows if r[j] is not None]
        s = {"n": len(xs), "failed": len(rows) - len(xs)}
        if xs:
            total = 0.0
            for x in xs:
                total = step(total + x)
            mean = step(total / len(xs))
            s.update(mean=mean, min=min(xs), max=max(xs))
            if len(xs) >= 2:
                sq = 0.0
                for x in xs:
                    d = step(x - mean)
                    sq = step(sq + step(d * d))
                s["sigma"] = step(math.sqrt(step(sq / (len(xs) - 1))))
        stats[m] = s
    return stats


def sample_vectors() -> list[dict]:
    rows = []
    for i, metrics, first, last, text, broken, note in SAMPLES:
        row = {"id": i, "metrics": metrics, "first": first, "last": last, "text": text, "valid": broken is None}
        try:
            stats = sample_statistics(read_samples(text, metrics, first, last), metrics)
            got = None
        except ValueError as e:
            got = str(e)
        if got != broken:
            raise SystemExit(f"samples {i}: read as {got or 'valid'}, the case says {broken or 'valid'}")
        if broken is None:
            row["statistics"] = stats
        else:
            row["broken"] = broken
        rows.append({**row, "section": "16.3", "note": note})
    return rows


# Test plans (15.2, 15.4): id, the text of tpl.yaml, the defaults of the testbench, what is broken (None when the
# plan keeps 15.2 and items 2 and 4 of 15.4), and a note. The tests are computed below.
T1 = "tbn_" + H
D1 = "ckt_" + H
D2 = "ckt_" + "f" * 40
DEFAULTS = {"parameters": {"vdd": 1.8, "tramp": 1.0e-6}, "options": {"temp": 27}}
PLANS = [
    ("expand", "configs:\n  offset:\n    tbn: " + T1 + "\n    dut: " + D1 + "\n    probes: {latch_p: latch.LP}\n"
     "    requirements: {offset: {min: -5.0e-3, max: 5.0e-3}}\n"
     "  tt:\n    models:\n    - {file: models.scs, section: tt}\n"
     "  ss:\n    models:\n    - {file: models.scs, section: ss}\n    requirements: {offset: {max: 8.0e-3}}\n"
     "  hot:\n    options: {temp: 125}\n    parameters: {vdd: 1.62}\n"
     "tests:\n- [offset, [tt, ss], hot]\n", DEFAULTS, None,
     "A list in one position gives one test per config; mappings merge key by key, the right side winning; the "
     "defaults of the testbench lie at the bottom."),
    ("product", "configs:\n  a: {tbn: " + T1 + ", dut: " + D1 + "}\n  b: {dut: " + D2 + "}\n"
     "  tt: {models: [{file: models.scs, section: tt}]}\n  ff: {models: [{file: models.scs, section: ff}]}\n"
     "  cold: {options: {temp: -40}}\n  hot: {options: {temp: 125}}\n"
     "tests:\n- [a, [tt, ff], [cold, hot]]\n- [a, b, tt]\n", DEFAULTS, None,
     "Two positions with lists give their Cartesian product, in order; the dut on the right replaces the one on the left."),
    ("null-and-lists", "configs:\n  base:\n    tbn: " + T1 + "\n    dut: " + D1 + "\n"
     "    requirements: {offset: {min: -5.0e-3, max: 5.0e-3}}\n"
     "  cells:\n    models:\n    - {file: cells.spi}\n"
     "  tt:\n    models:\n    - {file: models.scs, section: tt}\n    - {file: cells.spi}\n"
     "  post:\n    models: null\n    requirements: {offset: {min: null}}\n    parameters: {vdd: null}\n"
     "  extra:\n    models:\n    - {file: parasitics.scs}\n"
     "tests:\n- [base, cells, tt]\n- [base, cells, tt, post, extra]\n", DEFAULTS, None,
     "Models are joined left to right, keeping the first per file and optional section; null removes a key, and what is "
     "on its right is joined anew; a parameter removed takes the default again."),
    ("single-config-list", "configs:\n  a: {tbn: " + T1 + ", dut: " + D1 + ", "
     "models: [{file: cells.spi}, {file: cells.spi}, {file: transistors.scs}]}\ntests:\n- [a]\n",
     DEFAULTS, None, "A list is deduplicated even when written by a single config."),
    ("model-extensions", "configs:\n  a: {tbn: " + T1 + ", dut: " + D1 + ", "
     "models: [{file: models.scs}, {file: models.scs, future: 1}, {file: models.scs, section: tt}]}\n"
     "  b: {models: [{file: models.scs, section: tt, future: 1}, {file: models.scs, section: ss}]}\n"
     "tests:\n- [a, b]\n", DEFAULTS, None,
     "Extension fields do not affect model identity. Different sections and an absent section stay in their original order."),
    ("config-twice", "configs:\n  a: {tbn: " + T1 + ", dut: " + D1 + "}\n  b: {options: {temp: 125}}\n"
     "tests:\n- [[a, b], [a, b]]\n", DEFAULTS, "config-twice",
     "The test a/a, expanded from the row, holds a twice."),
    ("two-tbn", "configs:\n  a: {tbn: " + T1 + ", dut: " + D1 + "}\n  b: {tbn: null}\n"
     "tests:\n- [a, b]\n", DEFAULTS, "tbn", "Two configs write tbn, one of them null."),
    ("kind", "configs:\n  a: {tbn: " + T1 + ", dut: " + D1 + ", parameters: {vdd: 1.8}}\n  b: {parameters: 3}\n"
     "tests:\n- [a, b]\n", DEFAULTS, "kind", "parameters is a mapping on the left and a single value on the right."),
    ("kind-null", "configs:\n  a: {tbn: " + T1 + ", dut: " + D1 + ", parameters: {vdd: 1.8}}\n  b: {parameters: null}\n"
     "tests:\n- [a, b]\n", DEFAULTS, None, "A null that removes a mapping is no conflict of kind."),
    ("no-dut", "configs:\n  a: {tbn: " + T1 + "}\n  tt: {models: [{file: models.scs, section: tt}]}\n"
     "tests:\n- [a, tt]\n", DEFAULTS, "missing", "The combined test has no dut."),
]


class PlanBroken(Exception):
    pass


def unique_items(items: list, models: bool) -> list:
    def identity(item):
        if models and isinstance(item, dict) and isinstance(item.get("file"), str):
            if "section" not in item or isinstance(item["section"], str):
                return (item["file"], item.get("section"))
        return item

    unique = []
    for item in items:
        key = identity(item)
        if all(key != identity(earlier) for earlier in unique):
            unique.append(item)
    return unique


def combine(configs: dict, names: list[str], defaults: dict) -> dict:
    """Rule 1 of 15.2 on one test, with items 2 and 4 of 15.4."""
    if len(set(names)) != len(names):
        raise PlanBroken("config-twice")
    if sum("tbn" in configs[n] for n in names) > 1:
        raise PlanBroken("tbn")

    def merge(left: dict, right: dict, root: bool = False) -> dict:
        out = dict(left)
        for k, v in right.items():
            if v is None:
                out.pop(k, None)
            elif k not in out:
                if isinstance(v, dict):
                    out[k] = merge({}, v)
                elif isinstance(v, list):
                    out[k] = unique_items(v, root and k == "models")
                else:
                    out[k] = v
            elif isinstance(out[k], dict) != isinstance(v, dict) or isinstance(out[k], list) != isinstance(v, list):
                raise PlanBroken("kind")
            elif isinstance(v, dict):
                out[k] = merge(out[k], v)
            elif isinstance(v, list):
                out[k] = unique_items(out[k] + v, root and k == "models")
            else:
                out[k] = v
        return out

    test: dict = {}
    for n in names:
        test = merge(test, configs[n], root=True)
    if "tbn" not in test or "dut" not in test:
        raise PlanBroken("missing")
    for field in ("parameters", "options"):
        given = test.get(field, {})
        test[field] = {**defaults[field], **given}
    return test


def expand(plan: dict, defaults: dict) -> list[dict]:
    """Rule 2 of 15.2: every row expanded, in order, and each test combined."""
    import itertools
    tests = []
    for row in plan["tests"]:
        choices = [p if isinstance(p, list) else [p] for p in row]
        for names in itertools.product(*choices):
            tests.append({"name": "/".join(names), "input": combine(plan["configs"], list(names), defaults)})
    return tests


def plan_vectors() -> list[dict]:
    import yamlsub
    rows = []
    for i, text, defaults, broken, note in PLANS:
        plan = yamlsub.load(text.encode())
        row = {"id": i, "text": text, "defaults": defaults, "valid": broken is None}
        try:
            tests, got = expand(plan, defaults), None
        except PlanBroken as e:
            tests, got = None, str(e)
        if got != broken:
            raise SystemExit(f"plans {i}: read as {got or 'valid'}, the case says {broken or 'valid'}")
        if broken is None:
            row["tests"] = tests
        else:
            row["broken"] = broken
        rows.append({**row, "section": "15.2, 15.4", "note": note})
    return rows


# Assembling for Spectre (7.6, Annex D.2): small objects, the input of one run, and the files assembling writes.
# Local paths are written as placeholders: <file:NAME> for the local file a file line gives, <object:NAME> for the
# directory of an object, <run> for the run directory.
def _obj(prefix: str, title: str, deps: list[str], files: dict[str, str]) -> tuple[str, dict[str, str]]:
    manifest = f"toa: 1\ntype: {prefix}\ntitle: {title}\n"
    if deps:
        manifest += "dependencies:\n  toa:\n" + "".join(f"  - {d}\n" for d in deps)
    all_files = {"toa.yaml": manifest, **files}
    return f"{prefix}_" + hash_files({p: t.encode() for p, t in all_files.items()}), all_files


def assembly_vectors() -> list[dict]:
    ifc_a, ifc_a_files = _obj("ifc", "An amplifier", [], {"ifc.yaml": (
        "module: amp\npins:\n- {name: inp, kind: analog, direction: in}\n- {name: out, kind: analog, direction: out}\n"
        "- {name: vdd, kind: supply}\n- {name: vss, kind: ground}\n")})
    ifc_b, ifc_b_files = _obj("ifc", "A bias", [], {"ifc.yaml": (
        "module: bias\npins:\n- {name: out, kind: analog, direction: out}\n- {name: vdd, kind: supply}\n"
        "- {name: vss, kind: ground}\n")})
    amp = "subckt amp (inp out vdd vss)\nR1 (inp mid) resistor r=1k\nR2 (mid out) resistor r=1k\nends amp\n"
    ckt_d, ckt_d_files = _obj("ckt", "An amplifier of two resistors", [ifc_a], {
        "ckt.yaml": f"ifc: {ifc_a}\nsubckt: amp\nform: transistor\nfiles:\n  netlist: [amp.scs]\n", "amp.scs": amp})
    bias = "subckt bias (out vdd vss)\nR1 (vdd out) resistor r=10k\nR2 (out vss) resistor r=10k\nends bias\n"
    ckt_c, ckt_c_files = _obj("ckt", "A divider", [ifc_b], {
        "ckt.yaml": f"ifc: {ifc_b}\nsubckt: bias\nform: transistor\nfiles:\n  netlist: [bias.scs]\n", "bias.scs": bias})
    amp2 = ("subckt amp (inp out vdd vss)\nR1 (inp mid) resistor r=1k\nR2 (mid out) resistor r=1k\n"
            "B1 (mid vdd vss) bias\nends amp\n")
    ckt_d2, ckt_d2_files = _obj("ckt", "An amplifier with a bias", [ifc_a, ckt_c], {
        "ckt.yaml": f"ifc: {ifc_a}\nsubckt: amp\nform: transistor\nfiles:\n  netlist: [amp.scs]\nuses:\n  bias: {ckt_c}\n",
        "amp.scs": amp2})

    def tbn(netlist: str) -> tuple[str, dict[str, str]]:
        return _obj("tbn", "A ramp", [ifc_a], {
            "tbn.yaml": (f"ifc: {ifc_a}\nsocket: amp_socket\nprobes:\n- {{name: mid, description: The middle node}}\n"
                         "files:\n  netlist: [tb.scs]\nanalyze: {entry: analyze.py, python: '>=3.10', results: psfascii}\n"
                         "metrics:\n- {id: gain, unit: '1', better: higher, tolerance: {abs: 1.0e-3}}\n"
                         "parameters:\n  vdd: {unit: V, description: Supply voltage, default: 1.8}\n"
                         "  tramp: {unit: s, description: Duration of the ramp, default: 1.0e-6}\n"
                         "options:\n  temp: {description: Temperature in degrees Celsius, default: 27}\n"),
            "tb.scs": netlist, "analyze.py": "print('gain')\n"})
    tb = ("V0 (vdd 0) vsource dc=vdd\nV1 (inp 0) vsource type=pwl wave=[0 0 tramp vdd]\nI0 (inp out vdd 0) amp_socket\n"
          "save I0.mid\ntran1 tran stop=tramp\n")
    tbn_t, tbn_t_files = tbn(tb)
    tb2 = ("subckt bias (a b)\nR0 (a b) resistor r=1\nends bias\n" + tb + "XF (out 0) bias\n")
    tbn_t2, tbn_t2_files = tbn(tb2)
    wrapper = "subckt amp_socket (p1 p2 p3 p4)\ntoa_dut (p1 p2 p3 p4) amp\nends amp_socket\n"
    conditions = "conditions:\n  parameters: {vdd: 1.2}\n  options: {}\n  models:\n  - {file: models.scs, section: tt}\n"
    c8, t8 = ckt_c[4:12], tbn_t2[4:12]
    cases = [
        ("basic", {ifc_a: ifc_a_files, ckt_d: ckt_d_files, tbn_t: tbn_t_files},
         f"dut: {ckt_d}\ntbn: {tbn_t}\nprobes: {{mid: mid}}\n" + conditions,
         "simulator lang=spectre\ninclude \"<file:models.scs>\" section=tt\n"
         f"include \"<object:{ckt_d}>/amp.scs\"\n" + wrapper + f"include \"<run>/src/tbn-{tbn_t[4:]}/tb.scs\"\n"
         "parameters tramp=1.0e-6 vdd=1.2\ntoaConditions options temp=27\n",
         {f"src/tbn-{tbn_t[4:]}/tb.scs": tb.replace("I0.mid", "I0.toa_dut.mid")},
         "No name clashes. The first netlist of the testbench is always copied, here for its probe; the parameter not "
         "given takes its default, written as the testbench writes it; parameters and options are sorted by name."),
        ("clash", {ifc_a: ifc_a_files, ifc_b: ifc_b_files, ckt_c: ckt_c_files, ckt_d2: ckt_d2_files,
                   tbn_t2: tbn_t2_files},
         f"dut: {ckt_d2}\ntbn: {tbn_t2}\nprobes: {{mid: mid}}\n" + conditions,
         "simulator lang=spectre\ninclude \"<file:models.scs>\" section=tt\n"
         f"include \"<run>/src/ckt-{ckt_d2[4:]}/amp.scs\"\ninclude \"<run>/src/ckt-{ckt_c[4:]}/bias.scs\"\n" + wrapper
         + f"include \"<run>/src/tbn-{tbn_t2[4:]}/tb.scs\"\nparameters tramp=1.0e-6 vdd=1.2\ntoaConditions options temp=27\n",
         {f"src/ckt-{ckt_c[4:]}/bias.scs": bias.replace("bias", f"bias__{c8}"),
          f"src/ckt-{ckt_d2[4:]}/amp.scs": amp2.replace(") bias\n", f") bias__{c8}\n"),
          f"src/tbn-{tbn_t2[4:]}/tb.scs": tb2.replace("bias", f"bias__{t8}").replace("I0.mid", "I0.toa_dut.mid")},
         "The circuit below and the testbench both define bias: each is renamed with the first 8 digits of its own "
         "object, and so are their instances, the key of uses included; amp is defined once and stays. The circuit "
         "tested comes first, then the others by object name, each from its rewritten copy."),
    ]
    rows = []
    for i, objects, run_input, entry, rewritten, note in cases:
        rows.append({"id": i, "simulator": "spectre",
                     "objects": {n: dict(sorted(f.items())) for n, f in sorted(objects.items())},
                     "input": run_input, "entry": entry, "rewritten": dict(sorted(rewritten.items())),
                     "section": "7.6, D.2", "note": note})
    return rows + assembly_more()


def assembly_more() -> list[dict]:
    """SPICE, Verilog-A, Monte Carlo, an adapter, and runs where the tool stops (7.6, 13.4, 14.2, 14.4, Annex D)."""
    pins4 = ("- {name: inp, kind: analog, direction: in}\n- {name: out, kind: analog, direction: out}\n"
             "- {name: vdd, kind: supply}\n- {name: vss, kind: ground}\n")
    ifc_a, ifc_a_f = _obj("ifc", "An amplifier", [], {"ifc.yaml": "module: amp\npins:\n" + pins4})
    ifc_b, ifc_b_f = _obj("ifc", "A bias", [], {"ifc.yaml": (
        "module: bias\npins:\n- {name: out, kind: analog, direction: out}\n- {name: vdd, kind: supply}\n"
        "- {name: vss, kind: ground}\n")})
    ifc_a2, ifc_a2_f = _obj("ifc", "An amplifier, pins in another order", [], {"ifc.yaml": (
        "module: amp2\npins:\n- {name: vdd, kind: supply}\n- {name: vss, kind: ground}\n"
        "- {name: in, kind: analog, direction: in}\n- {name: o, kind: analog, direction: out}\n")})

    def ckt(ifc, subckt, files: dict[str, str], uses: dict[str, str] | None = None, deps=()):
        y = f"ifc: {ifc}\nsubckt: {subckt}\nform: transistor\nfiles:\n  netlist: [{', '.join(files)}]\n"
        if uses:
            y += "uses:\n" + "".join(f"  {k}: {v}\n" for k, v in uses.items())
        return _obj("ckt", f"A circuit {subckt}", [ifc, *deps], {"ckt.yaml": y, **files})

    def tbn(netlists: dict[str, str], results: str = "psfascii"):
        return _obj("tbn", "A ramp", [ifc_a], {
            "tbn.yaml": (f"ifc: {ifc_a}\nsocket: amp_socket\nprobes:\n- {{name: mid, description: The middle node}}\n"
                         f"files:\n  netlist: [{', '.join(netlists)}]\n"
                         f"analyze: {{entry: analyze.py, python: '>=3.10', results: {results}}}\n"
                         "metrics:\n- {id: gain, unit: '1', better: higher, tolerance: {abs: 1.0e-3}}\n"
                         "parameters:\n  vdd: {unit: V, description: Supply voltage, default: 1.8}\n"
                         "  tramp: {unit: s, description: Duration of the ramp, default: 1.0e-6}\n"
                         "options:\n  temp: {description: Temperature in degrees Celsius, default: 27}\n"),
            **netlists, "analyze.py": "print('gain')\n"})

    def conditions(models: str, extra: str = "", params: str = "{vdd: 1.2}") -> str:
        return (f"conditions:\n  parameters: {params}\n  options: {{}}\n  models:\n  - {models}\n" + extra)

    def h8(name: str) -> str:
        return name.split("_")[1][:8]

    def src(name: str, path: str) -> str:
        prefix, digits = name.split("_")
        return f"src/{prefix}-{digits}/{path}"

    sp_head = "simulator lang=spectre\ninclude \"<file:models.scs>\" section=tt\n"
    sp_tail = "parameters tramp=1.0e-6 vdd=1.2\ntoaConditions options temp=27\n"
    wrapper = "subckt amp_socket (p1 p2 p3 p4)\ntoa_dut (p1 p2 p3 p4) amp\nends amp_socket\n"
    stim = ("V0 (vdd 0) vsource dc=vdd\nV1 (inp 0) vsource type=pwl wave=[0 0 tramp vdd]\n"
            "I0 (inp out vdd 0) amp_socket\n")
    amp = "subckt amp (inp out vdd vss)\nR1 (inp mid) resistor r=1k\nR2 (mid out) resistor r=1k\nends amp\n"
    ckt_d, ckt_d_f = ckt(ifc_a, "amp", {"amp.scs": amp})
    cases = []

    # ---- Spectre with Verilog-A: modules renamed, a SPICE stretch matched without regard to case
    va = ("`include \"disciplines.vams\"\nmodule gain(a, b);\ninout a, b;\nelectrical a, b;\n"
          "analog V(b) <+ 2.0 * V(a);\nendmodule\n")
    amp3 = "subckt amp (inp out vdd vss)\nR1 (inp mid) resistor r=1k\nG1 (mid out) gain\nends amp\n"
    ckt_d3, ckt_d3_f = ckt(ifc_a, "amp", {"amp.scs": amp3, "gain.va": va})
    tb_va = va.replace("2.0 *", "3.0 *")
    tb3 = ("ahdl_include \"tb_gain.va\"\nsubckt Resistor (a b)\nR0 (a b) resistor r=1\nends Resistor\n" + stim
           + "XG (out 0) gain\nXR (out 0) Resistor\nsimulator lang=spice\nXS out 0 GAIN\nsimulator lang=spectre\n"
           "save I0.mid\ntran1 tran stop=tramp\n")
    tbn3, tbn3_f = tbn({"tb.scs": tb3, "tb_gain.va": tb_va})
    d8, t8 = h8(ckt_d3), h8(tbn3)
    cases.append(("spectre-verilog-a", "spectre", {ifc_a: ifc_a_f, ckt_d3: ckt_d3_f, tbn3: tbn3_f},
        f"dut: {ckt_d3}\ntbn: {tbn3}\nprobes: {{mid: mid}}\n" + conditions("{file: models.scs, section: tt}"),
        sp_head + f"include \"<run>/{src(ckt_d3, 'amp.scs')}\"\nahdl_include \"<run>/{src(ckt_d3, 'gain.va')}\"\n"
        + wrapper + f"include \"<run>/{src(tbn3, 'tb.scs')}\"\n" + sp_tail,
        {src(ckt_d3, "gain.va"): va.replace("module gain(", f"module gain__{d8}("),
         src(ckt_d3, "amp.scs"): amp3.replace(") gain\n", f") gain__{d8}\n"),
         src(tbn3, "tb_gain.va"): tb_va.replace("module gain(", f"module gain__{t8}("),
         src(tbn3, "tb.scs"): tb3.replace("XG (out 0) gain", f"XG (out 0) gain__{t8}")
            .replace("XS out 0 GAIN", f"XS out 0 gain__{t8}").replace("I0.mid", "I0.toa_dut.mid")},
        None, None,
        "The circuit and the testbench both define the Verilog-A module gain, and both are renamed; the netlist of "
        "Verilog-A is included by ahdl_include, and the testbench's own by its first netlist, by the relative path "
        "that still works between rewritten copies. Between simulator lang=spice and lang=spectre, GAIN is matched "
        "without regard to case; Resistor, defined once, and the primitive resistor stay as they are."))

    # ---- SPICE: names matched without regard to case
    bias_sp = ".subckt bias out vdd vss\nR1 vdd out 10k\nR2 out vss 10k\n.ends bias\n"
    ckt_c, ckt_c_f = ckt(ifc_b, "bias", {"bias.sp": bias_sp})
    amp_sp = ".subckt amp inp out vdd vss\nR1 inp mid 1k\nR2 mid out 1k\nXB1 mid vdd vss BIAS\n.ends amp\n"
    ckt_ds, ckt_ds_f = ckt(ifc_a, "amp", {"amp.sp": amp_sp}, {"bias": ckt_c}, [ckt_c])
    tb_sp = (".subckt Bias a b\nR0 a b 1\n.ends Bias\nV0 vdd 0 dc {vdd}\nV1 inp 0 pwl(0 0 {tramp} {vdd})\n"
             "XI0 inp out vdd 0 amp_socket\nXF out 0 bias\n.save v(XI0.mid)\n.tran 1n {tramp}\n")
    tbn_s, tbn_s_f = tbn({"tb.sp": tb_sp}, "nutascii")
    c8, s8 = h8(ckt_c), h8(tbn_s)
    spice_objects = {ifc_a: ifc_a_f, ifc_b: ifc_b_f, ckt_c: ckt_c_f, ckt_ds: ckt_ds_f, tbn_s: tbn_s_f}
    spice_input = f"dut: {ckt_ds}\ntbn: {tbn_s}\nprobes: {{mid: mid}}\n"
    cases.append(("spice-clash", "spice", spice_objects,
        spice_input + conditions("{file: models.lib, section: tt}"),
        "<title>\n.lib \"<file:models.lib>\" tt\n"
        f".include \"<run>/{src(ckt_ds, 'amp.sp')}\"\n.include \"<run>/{src(ckt_c, 'bias.sp')}\"\n"
        ".subckt amp_socket p1 p2 p3 p4\nXtoa_dut p1 p2 p3 p4 amp\n.ends\n"
        f".include \"<run>/{src(tbn_s, 'tb.sp')}\"\n.param tramp=1.0e-6 vdd=1.2\n.temp 27\n.end\n",
        {src(ckt_c, "bias.sp"): bias_sp.replace("bias", f"bias__{c8}"),
         src(ckt_ds, "amp.sp"): amp_sp.replace("vss BIAS", f"vss bias__{c8}"),
         src(tbn_s, "tb.sp"): tb_sp.replace("Bias", f"Bias__{s8}").replace("XF out 0 bias", f"XF out 0 Bias__{s8}")
            .replace("XI0.mid", "XI0.Xtoa_dut.mid")},
        None, None,
        "SPICE ignores case: Bias of the testbench and bias of the circuit below clash, and each is renamed from its "
        "own spelling; BIAS and bias, their instances, are matched without regard to case and rewritten. The first "
        "line, the title, is a comment whose text is for the tool."))

    tb_ambiguous = tb_sp.replace("XI0.mid", "XI0.Mid")
    tbn_ambiguous, tbn_ambiguous_f = tbn({"tb.sp": tb_ambiguous}, "nutascii")
    tbn_ambiguous_f["tbn.yaml"] = tbn_ambiguous_f["tbn.yaml"].replace(
        "files:", "- {name: MID, description: Output}\nfiles:", 1)
    new_tbn = "tbn_" + hash_files({p: text.encode() for p, text in tbn_ambiguous_f.items()})
    cases.append(("spice-ambiguous-probe", "spice",
        {**{k: v for k, v in spice_objects.items() if k != tbn_s}, new_tbn: tbn_ambiguous_f},
        spice_input.replace(tbn_s, new_tbn).replace("{mid: mid}", "{mid: mid, MID: out}")
        + conditions("{file: models.lib, section: tt}"),
        None, None, "probe", None,
        "A SPICE reference XI0.Mid matches both mid and MID, so no netlist is written."))

    # ---- Monte Carlo in Spectre: an analysis with a list of nodes, an instance whose first node is named noise
    tb4 = (stim + "R5 noise 0 resistor r=1k\nsave I0.mid\ntran1 tran stop=tramp\nnoise1 (out 0) noise start=1 stop=1G\n")
    tbn4, tbn4_f = tbn({"tb.scs": tb4})
    mc_line = ("toaMonteCarlo montecarlo variations=mismatch sampling=lds seed=12345 firstrun=1 numruns=200 "
               "donominal=no savefamilyplots=yes dut=[I0] {\n")
    cases.append(("spectre-mc", "spectre", {ifc_a: ifc_a_f, ckt_d: ckt_d_f, tbn4: tbn4_f},
        f"dut: {ckt_d}\ntbn: {tbn4}\nprobes: {{mid: mid}}\n" + conditions(
            "{file: models.scs, section: tt}",
            "  statistics: {method: mismatch, sampling: lds, points: 200, seed: 12345, mode: batch}\n"),
        sp_head + f"include \"<object:{ckt_d}>/amp.scs\"\n" + wrapper + f"include \"<run>/{src(tbn4, 'tb.scs')}\"\n"
        + sp_tail,
        {src(tbn4, "tb.scs"): tb4.replace("I0.mid", "I0.toa_dut.mid").replace("tran1 tran", mc_line + "tran1 tran")
            .replace("stop=1G\n", "stop=1G\n}\n")},
        None, None,
        "The braces go from the first analysis statement to the last; noise1, with its list of nodes, is an analysis, "
        "and R5, whose first node is named noise, is not. The parameters are written in the order of Annex D.2."))

    # ---- An adapter: the pins of the circuit tested connected to the ports the adapter matches them with
    amp2 = "subckt amp2 (vdd vss in o)\nR1 (in o) resistor r=1k\nends amp2\n"
    ckt_e, ckt_e_f = ckt(ifc_a2, "amp2", {"amp2.scs": amp2})
    adp, adp_f = _obj("adp", "From amp to amp2", [ifc_a, ifc_a2], {
        "adp.yaml": f"kind: ifc\nifc: [{ifc_a}, {ifc_a2}]\npins: {{inp: in, out: o, vdd: vdd, vss: vss}}\n"})
    tb = stim + "save I0.mid\ntran1 tran stop=tramp\n"
    tbn_t, tbn_t_f = tbn({"tb.scs": tb})
    cases.append(("spectre-adapter", "spectre", {ifc_a: ifc_a_f, ifc_a2: ifc_a2_f, ckt_e: ckt_e_f, adp: adp_f,
                                                 tbn_t: tbn_t_f},
        f"dut: {ckt_e}\ntbn: {tbn_t}\nadp: {adp}\nprobes: {{mid: o}}\n" + conditions("{file: models.scs, section: tt}"),
        sp_head + f"include \"<object:{ckt_e}>/amp2.scs\"\n"
        + "subckt amp_socket (p1 p2 p3 p4)\ntoa_dut (p3 p4 p1 p2) amp2\nends amp_socket\n"
        + f"include \"<run>/{src(tbn_t, 'tb.scs')}\"\n" + sp_tail,
        {src(tbn_t, "tb.scs"): tb.replace("I0.mid", "I0.toa_dut.o")},
        None, None,
        "The circuit tested has the pins vdd, vss, in and o; the adapter matches them with vdd, vss, inp and out of the "
        "testbench, its ports p3, p4, p1 and p2, so the wrapper connects them in that order."))

    # ---- Where the tool stops
    sub = "save I0.mid\n"
    tb5 = stim + "include \"sub.scs\"\ntran1 tran stop=tramp\n"
    tbn5, tbn5_f = tbn({"tb.scs": tb5, "sub.scs": sub})
    cases.append(("stop-probe-included", "spectre", {ifc_a: ifc_a_f, ckt_d: ckt_d_f, tbn5: tbn5_f},
        f"dut: {ckt_d}\ntbn: {tbn5}\nprobes: {{mid: mid}}\n" + conditions("{file: models.scs, section: tt}"),
        None, None, "probe", None,
        "The probe is in a file the first netlist includes, not at its top level (7.6, 14.4)."))
    basic = {ifc_a: ifc_a_f, ckt_d: ckt_d_f, tbn_t: tbn_t_f}
    basic_input = f"dut: {ckt_d}\ntbn: {tbn_t}\nprobes: {{mid: mid}}\n"
    cases.append(("stop-value-backslash", "spectre", basic,
        basic_input + conditions("{file: models.scs, section: tt}", "", "{vdd: 1.2, tramp: 'slow\\'}"),
        None, None, "value", None,
        "A string value ends with a backslash. In the assembled line, tramp comes first, so a backslash would "
        "precede the space before vdd=1.2. Assembly stops on the trailing backslash in the value (7.6)."))
    cases.append(("stop-path-quote", "spectre", basic, basic_input + conditions("{file: models.scs, section: tt}"),
        None, None, "path", {"models.scs": "/pdk/a\"b/models.scs"},
        "The local path of a model file holds a double quote, which would close the quotes it is written in (7.6)."))
    two = ("subckt stage (a b)\nR1 (a b) resistor r=1k\nends stage\nsubckt Stage (a b)\nR1 (a b) resistor r=2k\n"
           "ends Stage\nsubckt amp (inp out vdd vss)\nX1 (inp mid) stage\nX2 (mid out) Stage\nends amp\n")
    ckt_f, ckt_f_f = ckt(ifc_a, "amp", {"amp.scs": two})
    cases.append(("stop-case-collision", "spectre", {ifc_a: ifc_a_f, ckt_f: ckt_f_f, tbn_t: tbn_t_f},
        f"dut: {ckt_f}\ntbn: {tbn_t}\nprobes: {{mid: mid}}\n" + conditions("{file: models.scs, section: tt}"),
        None, None, "names", None,
        "One object defines stage and Stage, which differ only in case: Spectre tells them apart, but they collide "
        "when names are judged without regard to case (7.6, 13.4)."))
    cases.append(("stop-spice-mc", "spice", spice_objects, spice_input + conditions(
            "{file: models.lib, section: tt}",
            "  statistics: {method: mismatch, sampling: lds, points: 200, seed: 12345, mode: batch}\n"),
        None, None, "simulator", None, "Annex D.3 defines no form of Monte Carlo for SPICE."))
    amp_g = ".subckt amp inp out vdd vss\nR1 inp mid 1k\nXG1 mid out gain\n.ends amp\n"
    ckt_g, ckt_g_f = ckt(ifc_a, "amp", {"amp.sp": amp_g, "gain.va": va})
    cases.append(("stop-spice-verilog-a", "spice", {ifc_a: ifc_a_f, ckt_g: ckt_g_f, tbn_s: tbn_s_f},
        f"dut: {ckt_g}\ntbn: {tbn_s}\nprobes: {{mid: mid}}\n" + conditions("{file: models.lib, section: tt}"),
        None, None, "language", None, "A run in SPICE cannot include a netlist in Verilog-A (Annex D.3)."))

    rows = []
    for i, simulator, objects, run_input, entry, rewritten, stops, file_lines, note in cases:
        row = {"id": i, "simulator": simulator,
               "objects": {n: dict(sorted(f.items())) for n, f in sorted(objects.items())}, "input": run_input}
        if file_lines:
            row["file_lines"] = file_lines
        if stops:
            row["stops"] = stops
        else:
            row["entry"], row["rewritten"] = entry, dict(sorted(rewritten.items()))
        sections = "7.6, D.3" if simulator == "spice" else "7.6, D.2"
        rows.append({**row, "section": sections, "note": note})
    return rows


FIELD_DEFINITIONS = ROOT / "spec" / "0.2" / "types"
PATTERN_SPECIAL = r"\^$.|?*+()[]{}"
ASCII_DIGITS = "0123456789"


def field_pattern(p: str) -> re.Pattern[str]:
    """Compile a portable pattern of chapter 9, as schema::field_pattern does."""
    if not p.startswith("^") or not p.endswith("$"):
        raise ValueError("write a pattern from ^ to $")
    body = p[1:-1]
    pos = 0

    def peek() -> str:
        return body[pos:pos + 1]

    def take() -> str:
        nonlocal pos
        c = peek()
        pos += 1
        return c

    def take_if(c: str) -> bool:
        if peek() == c:
            take()
            return True
        return False

    def escape(in_class: bool) -> str:
        nonlocal pos
        c = take()
        if not c:
            raise ValueError("incomplete escape")
        if c == "u":
            digits = body[pos:pos + 4]
            if len(digits) != 4 or any(d not in "0123456789abcdefABCDEF" for d in digits):
                raise ValueError(r"use four hexadecimal digits after \u")
            pos += 4
            scalar = chr(int(digits, 16))
            if "\ud800" <= scalar <= "\udfff":
                raise ValueError("a Unicode escape must name a scalar value")
            return scalar
        if c in PATTERN_SPECIAL or c == "/" or (in_class and c == "-"):
            return c
        raise ValueError(f"escape \\{c} is outside the portable subset")

    def class_char() -> str:
        c = take()
        if c == "\\":
            return escape(True)
        if not c or c in "[]^$-" or "\ud800" <= c <= "\udfff":
            raise ValueError("a character class item must be a literal, an escape or a range")
        if c in "&~|" and peek() == c:
            raise ValueError(f"escape one of the two {c} characters in the class")
        return c

    def character_class() -> None:
        take_if("^")
        while True:
            first = class_char()
            if take_if("-") and first > class_char():
                raise ValueError("a character class range must be in scalar order")
            if take_if("]"):
                return

    def decimal_digits() -> bool:
        start = pos
        while (c := peek()) and c in ASCII_DIGITS:
            take()
        return pos > start

    groups = 0
    can_repeat = False
    while pos < len(body):
        c = take()
        if c == "(":
            groups += 1
            can_repeat = False
        elif c == ")" and groups > 0:
            groups -= 1
            can_repeat = True
        elif c == "|" and groups > 0:
            can_repeat = False
        elif c == "[":
            character_class()
            can_repeat = True
        elif c == "\\":
            escape(False)
            can_repeat = True
        elif c in "*+?{" and can_repeat:
            if c == "{":
                if not decimal_digits():
                    raise ValueError("a counted quantifier must begin with decimal digits")
                if take_if(","):
                    decimal_digits()
                if not take_if("}"):
                    raise ValueError("invalid counted quantifier")
            can_repeat = False
        elif c not in PATTERN_SPECIAL and not ("\ud800" <= c <= "\udfff"):
            can_repeat = True
        else:
            raise ValueError(f"{c!r} is outside the portable subset in this position")
    if groups:
        raise ValueError("unclosed group")
    # Check numeric bounds in the engine too. Callers use fullmatch for the actual end.
    return re.compile(p)


def pattern_problems(node, where: str) -> list[str]:
    if not isinstance(node, dict):
        return []
    problems = []
    pattern = node.get("pattern")
    properties = node.get("patternProperties", {})
    patterns = list(properties) if isinstance(properties, dict) else []
    if isinstance(pattern, str):
        patterns.append(pattern)
    for p in patterns:
        try:
            field_pattern(p)
        except (ValueError, re.error, OverflowError, RecursionError) as e:
            problems.append(f"{where}: {p!r}: {e}")
    for keyword in ("$defs", "properties", "patternProperties", "dependentSchemas"):
        children = node.get(keyword)
        if isinstance(children, dict):
            for child in children.values():
                problems += pattern_problems(child, where)
    for keyword in ("prefixItems", "allOf", "anyOf", "oneOf"):
        children = node.get(keyword)
        if isinstance(children, list):
            for child in children:
                problems += pattern_problems(child, where)
    for keyword in (
        "additionalProperties",
        "propertyNames",
        "items",
        "contains",
        "not",
        "if",
        "then",
        "else",
        "unevaluatedItems",
        "unevaluatedProperties",
        "contentSchema",
    ):
        problems += pattern_problems(node.get(keyword), where)
    return problems


def check_patterns(directory: Path | None = None) -> list[str]:
    """Check the portable pattern rules of chapter 9."""
    target = FIELD_DEFINITIONS if directory is None else directory
    return [p for path in sorted(target.glob("*.schema.json"))
            for p in pattern_problems(json.loads(path.read_bytes(), parse_float=Decimal), f"types/{path.name}")]


def exact_number(value):
    if type(value) in (int, Decimal) or type(value) is float and math.isfinite(value):
        return Fraction(value)
    return None


def same_value(left, right) -> bool:
    number = exact_number(left)
    if number is not None:
        return number == exact_number(right)
    if type(left) is not type(right):
        return False
    if isinstance(left, dict):
        return left.keys() == right.keys() and all(same_value(left[k], right[k]) for k in left)
    if isinstance(left, list):
        return len(left) == len(right) and all(same_value(a, b) for a, b in zip(left, right))
    return left == right


def field_validator(reading=False):
    """Evaluate TOA's full-string patterns, YAML types and exact JSON numbers."""
    from jsonschema import Draft202012Validator, ValidationError, validators

    def pattern(_, p, value, schema):
        if isinstance(value, str) and re.fullmatch(p, value) is None:
            yield ValidationError(f"{value!r} does not match {p!r}")

    def pattern_properties(validator, patterns, value, schema):
        if isinstance(value, dict):
            for p, sub in patterns.items():
                for key, item in value.items():
                    if re.fullmatch(p, key) is not None:
                        yield from validator.descend(item, sub, path=key, schema_path=p)

    def additional_properties(validator, sub, value, schema):
        if not isinstance(value, dict) or sub is False and reading:
            return
        for key, item in value.items():
            if key not in schema.get("properties", {}) and not any(
                re.fullmatch(p, key) is not None for p in schema.get("patternProperties", {})
            ):
                yield from validator.descend(item, sub, path=key)

    def constant(_, const, value, schema):
        if not same_value(const, value):
            yield ValidationError(f"{value!r} differs from {const!r}")

    def enumeration(_, choices, value, schema):
        if not any(same_value(choice, value) for choice in choices):
            yield ValidationError(f"{value!r} is outside {choices!r}")

    def numeric(op):
        def check(_, bound, value, schema):
            if type(value) not in (int, float, Decimal):
                return
            number = exact_number(value)
            if number is None or not op(number, exact_number(bound)):
                yield ValidationError(f"{value!r} fails the numeric constraint {bound!r}")
        return check

    types = Draft202012Validator.TYPE_CHECKER.redefine_many({
        "integer": lambda _, value: type(value) is int,
        "number": lambda _, value: exact_number(value) is not None,
    })
    return validators.extend(Draft202012Validator, {
        "pattern": pattern, "patternProperties": pattern_properties, "additionalProperties": additional_properties,
        "const": constant, "enum": enumeration,
        "minimum": numeric(lambda x, y: x >= y), "maximum": numeric(lambda x, y: x <= y),
        "exclusiveMinimum": numeric(lambda x, y: x > y), "exclusiveMaximum": numeric(lambda x, y: x < y),
        "multipleOf": numeric(lambda x, y: x % y == 0),
    }, type_checker=types)


def check_assembly() -> list[str]:
    """The objects of the assembly vectors keep their field definitions and 3.2.3, where jsonschema is installed."""
    import yamlsub
    try:
        Validator = field_validator()
    except ImportError as e:
        if os.environ.get("CI"):
            return [f"the conformance checks need jsonschema and PyYAML: {e}"]
        return []
    problems = []
    for row in assembly_vectors():
        for name, files in row["objects"].items():
            prefix = name.split("_")[0]
            for path, text in files.items():
                if not path.endswith(".yaml"):
                    continue
                data = yamlsub.load(text.encode())
                kind = "manifest" if path == "toa.yaml" else prefix
                schema = json.loads((FIELD_DEFINITIONS / f"{kind}.schema.json").read_bytes(), parse_float=Decimal)
                for e in Validator(schema).iter_errors(data):
                    problems.append(f"assembly.json {row['id']} {name}/{path}: {e.message}")
        yamlsub.load(row["input"].encode())
    return problems


def schema_vectors() -> list[dict]:
    """Field definition conformance cases for chapter 9."""
    rows = []

    def value_case(id, rule, value, valid, note="Apply the field rule to the value read from YAML."):
        rows.append({"id": id, "schema": '{"properties":{"x":' + rule + '}}',
                     "input": f"x: {value}\n", "valid": valid, "section": "9", "note": note})

    for form, bound in (("integer", "9007199254740993"),
                        ("decimal", "9007199254740993.0"), ("exponent", "9.007199254740993e15")):
        for key, raw in (("const", bound), ("enum", f"[{bound}]"),
                         ("minimum", bound), ("maximum", bound)):
            wrong = "9007199254740994" if key == "maximum" else "9007199254740992"
            rule = '{"' + key + '":' + raw + '}'
            note = f"Use the exact JSON {form} for {key}, without rounding to binary64."
            value_case(f"{key}-{form}", rule, "9007199254740993", True, note)
            value_case(f"{key}-{form}-neighbor", rule, wrong, False, note)
    for id, rule, good, bad in (
        ("maximum-neighbor", '{"maximum":9007199254740992}', "9007199254740992", "9007199254740993"),
        ("exclusive-minimum", '{"exclusiveMinimum":9007199254740992.0}', "9007199254740993", "9007199254740992"),
        ("exclusive-maximum", '{"exclusiveMaximum":9007199254740993.0}', "9007199254740992", "9007199254740993"),
        ("multiple", '{"multipleOf":2}', "9007199254740992", "9007199254740993"),
        ("multiple-decimal", '{"multipleOf":2.5e-1}', "0.75", "0.7500000001"),
        ("exact-binary64", '{"const":0.1000000000000000055511151231257827021181583404541015625}', "0.1", "0.10000000000000002"),
        ("nested-constant", '{"const":{"a":[9007199254740993.0]}}', "{a: [9007199254740993]}", "{a: [9007199254740992]}"),
        ("whole-pattern", '{"pattern":"^a$"}', "a", '"a\\n"'),
        ("yaml-integer", '{"type":"integer"}', "1", "1.0"),
    ):
        value_case(id, rule, good, True)
        value_case(f"{id}-invalid", rule, bad, False)

    # JSON objects and numbers remain distinct even at the JSON reader's internal number tag.
    key = '"$serde_json::private::Number"'
    marker_object = "{" + key + ': "7"}'
    for keyword, operand in (("const", marker_object), ("enum", f"[{marker_object}]")):
        rule = '{"' + keyword + '":' + operand + '}'
        note = "A JSON object with this member name remains an object."
        value_case(f"{keyword}-number-tag-object", rule, marker_object, True, note)
        value_case(f"{keyword}-number-tag-integer", rule, "7", False, note)
    for keyword in ("const", "enum"):
        data = {"patternProperties": 1, "pattern": "^[]a&&b]$"}
        rule = json.dumps({keyword: data if keyword == "const" else [data]})
        value_case(f"{keyword}-schema-keywords-as-data", rule, json.dumps(data), True,
                   "A field name in constant data does not introduce a schema keyword.")
    for keyword in ("minimum", "maximum", "exclusiveMinimum", "exclusiveMaximum", "multipleOf"):
        rule = json.dumps({keyword: 10})
        for name, value in (("inf", ".inf"), ("negative-inf", "-.inf"), ("nan", ".nan")):
            value_case(f"{keyword}-{name}", rule, value, False,
                       "A nonfinite float fails a numeric constraint even without a type keyword.")
    note = "YAML 0.1 is rounded up from the exact decimal JSON bound."
    value_case("decimal-maximum-binary64", '{"maximum":0.1}', "0.1", False, note)
    value_case("decimal-minimum-binary64", '{"minimum":0.1}', "0.1", True, note)
    value_case("decimal-maximum-binary64-below", '{"maximum":0.1}', "0.09999999999999999", True,
               "The next lower binary64 value is below the exact decimal JSON bound.")

    for id, key, valid in (("pattern-key", "a", True), ("pattern-key-final-lf", '"a\\n"', False)):
        rows.append({"id": id, "schema": '{"patternProperties":{"^a$":{}},"additionalProperties":false}',
                     "input": f"{key}: 1\n", "valid": valid, "section": "9",
                     "note": "The final anchor must match at the actual end of the property name."})

    for name, pattern, ok in [
        ("missing-start", "a$", False), ("missing-end", "^a", False),
        ("escaped-end", r"^a\$", False), ("internal-start", "^a^b$", False),
        ("internal-end", "^a$b$", False), ("empty-match", "^$", True),
        ("intersection", "^[a&&b]$", False), ("subtraction", "^[a--b]$", False),
        ("symmetric-difference", "^[a~~b]$", False),
        ("class-double-pipe", "^[a||b]$", False), ("nested-class", "^[a[b]]$", False),
        ("empty-class", "^[]$", False), ("empty-negated-class", "^[^]$", False),
        ("leading-close", "^[]a&&b]$", False), ("leading-negated-close", "^[^]]$", False),
        ("leading-close-literal", "^[]a]$", False), ("bare-close", "^a]$", False),
        ("leading-close-before-literal-pipe", r"^[]\|a]$", False),
        ("leading-close-subtraction", "^[]--[a]]$", False),
        ("leading-close-symmetric-difference", "^[]~~[a]]$", False),
        ("leading-close-before-nested-class", "^[^][b]]$", False),
        ("bare-class-hyphen", "^[a-]$", False), ("bare-class-caret", "^[a^]$", False),
        ("bare-class-dollar", "^[$]$", False), ("escaped-class-dollar", r"^[\$]$", True),
        ("reversed-range", "^[z-a]$", False), ("unfinished-class", "^[a$", False),
        ("class-ranges", r"^[A-Za-z0-9_\-\^]+$", True), ("negated-class", "^[^a-z]$", True),
        ("literal-class-punctuation", "^[.&~z]$", True),
        ("identity-escape", r"^[a\&]$", False), ("bare-escaped-hyphen", r"^\-$", False),
        ("shorthand", r"^\d$", False), ("boundary", r"^\ba$", False),
        ("unicode-property", r"^\p{L}$", False), ("backreference", r"^(a)\1$", False),
        ("short-hex", r"^\x26$", False), ("braced-hex", r"^\x{26}$", False),
        ("control-escape", r"^\n$", False), ("octal-escape", r"^\0$", False),
        ("braced-unicode", r"^\u{41}$", False), ("short-unicode", r"^\u041$", False),
        ("malformed-unicode", r"^\u00G1$", False), ("lone-surrogate", r"^\uD800$", False),
        ("surrogate-pair", r"^\uD83D\uDE00$", False),
        ("escaped-class", r"^[a\[\]\u0026]$", True),
        ("escaped-punctuation", r"^\^\$\\\.\*\+\?\(\)\[\]\{\}\|\/$", True),
        ("unicode", r"^(\u0041|😀|\u000D)$", True),
        ("top-alternation", "^a|b$", False), ("grouped-alternation", "^(a|b)$", True),
        ("unclosed-group", "^(a$", False), ("unexpected-close", "^a)$", False),
        ("noncapturing-group", "^(?:a)$", False), ("inline-case", "^(?i)a$", False),
        ("inline-multiline", "^(?m:a)$", False), ("inline-dotall", "^(?s:a)$", False),
        ("comment-group", "^(?#comment)a$", False),
        ("named-group", "^(?<x>a)$", False), ("python-named-group", "^(?P<x>a)$", False),
        ("lookahead", "^(?=a)a$", False), ("lookbehind", "^a(?<=a)$", False),
        ("atomic-group", "^(?>a)$", False), ("dot", "^.$", False),
        ("review-dot", r"^(?:.|\x26)$", False),
        ("review-possessive", r"^[a\[\]\x26]++a$", False),
        ("possessive", r"^[a\[\]\u0026]++a$", False), ("lazy", "^a+?$", False),
        ("stacked-quantifier", "^a{2}*$", False), ("quantifier-without-atom", "^*a$", False),
        ("malformed-count", "^a{,2}$", False), ("unclosed-count", "^a{2$", False),
        ("non-ascii-count", "^a{٢}$", False), ("reversed-count", "^a{3,2}$", False),
        ("quantifiers", "^a*b+c?d{2}e{1,}f{1,3}$", True),
        ("literal-backslash", r"^\\1$", True), ("literal-parenthesis", r"^\(?=a\)$", True),
        ("literal-backslash-before-lookaround", r"^\\(?=a)$", False),
    ]:
        for keyword in ("pattern", "patternProperties"):
            schema = {keyword: pattern if keyword == "pattern" else {pattern: {}}}
            note = f"{pattern!r} is {'in' if ok else 'outside'} the portable pattern subset."
            rows.append({"id": f"{keyword}-{name}", "schema": json.dumps(schema), "valid_definition": ok,
                         "section": "9", "note": note})
    for name, pattern, good, bad in (
        ("escaped-class", r"^[a\[\]\u0026]$", '"&"', '"b"'),
        ("escaped-closing-bracket", r"^[\]a]$", '"]"', '"b"'),
        ("grouped-escapes", r"^(\u0041|\/|\u0009|[\-])$", '"A"', '"b"'),
        ("all-scalars-cr", r"^[\u0000-􏿿]$", r'"\r"', '""'),
        ("all-scalars-lf", r"^[\u0000-􏿿]$", r'"\n"', '"ab"'),
        ("all-scalars-line-separator", r"^[\u0000-􏿿]$", r'"\u2028"', '"ab"'),
        ("all-scalars-supplementary", r"^[\u0000-􏿿]$", '"😀"', '"ab"'),
    ):
        note = "The pattern must match the entire decoded string."
        value_case(f"pattern-{name}-match", json.dumps({"pattern": pattern}), good, True, note)
        value_case(f"pattern-{name}-mismatch", json.dumps({"pattern": pattern}), bad, False, note)
        definition = json.dumps({"patternProperties": {pattern: {}}, "additionalProperties": False})
        for label, key, valid in (("match", good, True), ("mismatch", bad, False)):
            rows.append({"id": f"patternProperties-{name}-{label}", "schema": definition,
                         "input": f"{key}: 1\n", "valid": valid, "section": "9",
                         "note": "Only matching property names are allowed."})
    return rows


def source_vectors() -> list[dict]:
    first, second = "doc_" + "a" * 40, "doc_" + "b" * 40
    line = lambda name: json.dumps({"object": name})
    head = '{"toa":"source/2"}\n'
    return [
        {"id": "duplicate-name", "kind": "source", "valid": False, "objects": [second],
         "section": "5.1", "note": "The object member is repeated in a single line.",
         "input": head + f'{{"object":"{first}","object":"{second}"}}\n' + line(second) + "\n"},
        {"id": "duplicate-decoded-nested", "kind": "source", "valid": False, "objects": [second],
         "section": "5.1", "note": "The nested keys decode to the same local member name.",
         "input": head + f'{{"object":"{first}","sources":[{{"local":"one","l\\u006fcal":"two"}}]}}\n' + line(second) + "\n"},
        {"id": "duplicate-header", "kind": "source", "valid": False, "objects": [second],
         "section": "5.1", "note": "Both header keys decode to toa.",
         "input": '{"toa":"source/2","t\\u006fa":"source/2"}\n' + line(second) + "\n"},
        {"id": "separate-rows-merge", "kind": "source", "valid": True, "objects": [first, second],
         "section": "5.1", "note": "Separate lines for one object merge when each line has unique members.",
         "input": head + line(first) + "\n" + line(first) + "\n" + line(second) + "\n"},
        {"id": "distinct-nested-scopes", "kind": "source", "valid": True, "objects": [first],
         "section": "5.1", "note": "The same member name is allowed in distinct nested objects.",
         "input": head + f'{{"object":"{first}","sources":[{{"local":"one"}},{{"local":"two"}}]}}\n'},
        {"id": "extension-with-number-tag", "kind": "source", "valid": True, "objects": [first],
         "section": "5.1", "note": "A nested extension object with this member name preserves the source line.",
         "input": head + (f'{{"object":"{first}","future":'
                          '{"$serde_json::private::Number":"text note"}}\n')},
        {"id": "duplicate-removed", "kind": "removal", "object": first, "valid": False,
         "section": "4.2", "note": "The object member is repeated in a removal record.",
         "input": f'{{"toa":"removed/2","object":"{second}","object":"{first}","path":"{first}"}}\n'},
        {"id": "duplicate-removed-nested", "kind": "removal", "object": first, "valid": False,
         "section": "4.2", "note": "The nested keys in the removal record both decode to git.",
         "input": (f'{{"toa":"removed/2","object":"{first}","path":"{first}",'
                   '"sources":[{"git":"https://example.invalid/one","g\\u0069t":"https://example.invalid/two"}]}\n')},
        {"id": "unique-removed", "kind": "removal", "object": first, "valid": True,
         "section": "4.2", "note": "A removal record with unique decoded member names.",
         "input": f'{{"toa":"removed/2","object":"{first}","path":"{first}"}}\n'},
    ]


def expected() -> dict[str, bytes]:
    hash_rows = [{"id": v["id"], "dir": f"hash/{v['id']}",
                  "files": {p: d.decode() for p, d in sorted(v["files"].items())},
                  "hash": hash_files(v["files"]), "sha256": hash_files(v["files"], "sha256"),
                  "valid_object": "toa.yaml" in v["files"], "section": HASH_SECTION, "note": v["note"]} for v in HASH_NOW]
    out = {
        "hash.json": dump({"about": "Hashes of sets of files (2.2, 2.3). See README.md.", "vectors": hash_rows,
                           "noncanonical_trees": noncanonical()}),
        "names.json": dump({"about": "Object names, the reserved form and draft names (2.1, 2.4). See README.md.",
                            "vectors": name_vectors()}),
    }
    if CURRENT["manifests"]:
        out["manifests.json"] = dump({"about": "Manifests toa.yaml, valid or not when an object is sealed (3.2, 3.3). "
                                               "See README.md.", "vectors": manifest_vectors()})
        out["schema.json"] = dump({"about": "Exact field numbers and portable patterns (chapter 9).",
                                   "vectors": schema_vectors()})
        out["sources.json"] = dump({"about": "Member names in source lists and removal records (4.2, 5.1).",
                                    "vectors": source_vectors()})
        out["places.json"] = dump({"about": "Places that name objects in type files, given by the marks of the field "
                                            "definitions (chapter 9). See README.md.", "vectors": place_vectors()})
        out["samples.json"] = dump({"about": "The file samples.csv of Monte Carlo records, and the statistics computed "
                                             "from it (16.3). See README.md.", "vectors": sample_vectors()})
        out["plans.json"] = dump({"about": "Test plans combined and expanded into tests (15.2, 15.4). See README.md.",
                                  "vectors": plan_vectors()})
        out["assembly.json"] = dump({"about": "Objects, the input of a run, and the files assembling writes for Spectre and SPICE "
                                              "(7.6, Annex D). See README.md.", "vectors": assembly_vectors()})
    if CURRENT.get("lay"):
        import vectors_03
        out["lay.json"] = dump(vectors_03.lay_doc())
    return out


def read_dir(directory: Path) -> dict[str, bytes]:
    files = {}
    for path in sorted(directory.rglob("*")):
        if path.is_file():
            files[path.relative_to(directory).as_posix()] = path.read_bytes()
    return files


def write():
    for v in HASH_NOW:
        target = VECTORS / "hash" / v["id"]
        if target.exists():
            shutil.rmtree(target)
        for rel, data in v["files"].items():
            path = target / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
    for name, data in expected().items():
        (VECTORS / name).write_bytes(data)
    (VECTORS / ".gitattributes").write_bytes(b"* -text\n")


def check(with_git: bool) -> list[str]:
    problems = []
    if (VECTORS / ".gitattributes").read_bytes() != b"* -text\n":
        problems.append(".gitattributes must be exactly '* -text'")
    for name, data in expected().items():
        if (VECTORS / name).read_bytes() != data:
            problems.append(f"{name} is not what the definitions give; run with --write")
    table = json.loads((VECTORS / "hash.json").read_bytes())
    for row in table["vectors"]:
        on_disk = read_dir(VECTORS / row["dir"])
        if on_disk != {p: s.encode() for p, s in row["files"].items()}:
            problems.append(f"{row['dir']}: the files on disk differ from hash.json")
        elif hash_files(on_disk) != row["hash"] or hash_files(on_disk, "sha256") != row["sha256"]:
            problems.append(f"{row['dir']}: hashes differ")
    if with_git:
        problems += cross_check_with_git(table)
    if CURRENT["manifests"]:
        bad_definitions = check_patterns()
        problems += bad_definitions + check_yaml() + check_schema_vectors() + check_source_vectors()
        if not bad_definitions:
            problems += check_manifests() + check_places() + check_assembly()
            if CURRENT.get("lay"):
                import vectors_03
                problems += vectors_03.check_lay(FIELD_DEFINITIONS, field_validator)
    return problems


def check_yaml() -> list[str]:
    """Every manifest vector against the reader of 3.2.3 in yamlsub.py; and against PyYAML where it is installed."""
    import math
    import yamlsub
    try:
        import yaml
    except ImportError:
        yaml = None

    def same(a, b) -> bool:
        if isinstance(a, float) and isinstance(b, float) and math.isnan(a) and math.isnan(b):
            return True
        if type(a) is not type(b):
            return False
        if isinstance(a, dict):
            return a.keys() == b.keys() and all(same(a[k], b[k]) for k in a)
        if isinstance(a, list):
            return len(a) == len(b) and all(same(x, y) for x, y in zip(a, b))
        return a == b

    problems, kept, broken = [], set(), set()
    for row in manifest_vectors():
        try:
            value, why = yamlsub.load(row["text"].encode()), None
        except yamlsub.Broken as e:
            value, why = None, e
        if row["rule"] == "fields" or row["valid"]:
            if why:
                problems.append(f"manifests.json {row['id']}: breaks 3.2.3, {why}")
                continue
            if row["rule"] == "yaml":
                kept.add(row["yaml_rule"])
            agrees = (typed_value(value) == row["typed_value"] if "typed_value" in row
                      else same(value, row["value"]))
            if not row["syntax"] or not agrees:
                problems.append(f"manifests.json {row['id']}: the value read differs")
            if yaml is not None and not same(yaml.safe_load(row["text"]), value):
                problems.append(f"manifests.json {row['id']}: PyYAML reads another value")
        else:
            broken.add(row["yaml_rule"])
            if why is None:
                problems.append(f"manifests.json {row['id']}: keeps 3.2.3")
            elif why.rule != row["yaml_rule"]:
                problems.append(f"manifests.json {row['id']}: breaks rule {why.rule} of 3.2.3, not {row['yaml_rule']}")
    for n in range(1, 15):
        if n not in kept or n not in broken:
            problems.append(f"manifests.json: rule {n} of 3.2.3 lacks a case that {'keeps' if n not in kept else 'breaks'} it")
    return problems


def check_manifests() -> list[str]:
    """Check manifest fields in both modes, where jsonschema is installed."""
    try:
        import yaml
        Reading = field_validator(reading=True)
        Sealing = field_validator()
    except ImportError as e:
        if os.environ.get("CI"):
            return [f"the conformance checks need jsonschema and PyYAML: {e}"]
        return []
    schema = json.loads((FIELD_DEFINITIONS / "manifest.schema.json").read_bytes(), parse_float=Decimal)
    problems = []
    for row in manifest_vectors():
        if row["syntax"]:
            data = yaml_value(row["text"])
            valid_object = row["id"] not in (TEXT_ONLY | CURRENT.get("extra_text_only", set()))
            got = {
                "reading": valid_object and Reading(schema).is_valid(data),
                "valid": valid_object and Sealing(schema).is_valid(data) and data.get("license") != "",
            }
        else:
            got = {"reading": False, "valid": False}
        for mode, ok in got.items():
            if ok != row[mode]:
                problems.append(f"manifests.json {row['id']}: {mode} gives {ok}, expected {row[mode]}")
    return problems


def check_schema_vectors() -> list[str]:
    problems = []
    try:
        Validator = field_validator()
    except ImportError:
        Validator = None
    for row in schema_vectors():
        schema = json.loads(row["schema"], parse_float=Decimal)
        errors = pattern_problems(schema, row["id"])
        if "valid_definition" in row:
            if (not errors) == row["valid_definition"]:
                continue
        elif not errors and (Validator is None or Validator(schema).is_valid(yaml_value(row["input"])) == row["valid"]):
            continue
        problems.append(f"schema.json {row['id']}: result differs from the vector ({errors})")
    return problems


def check_source_vectors() -> list[str]:
    def unique_object(pairs):
        obj = dict(pairs)
        if len(obj) != len(pairs):
            raise ValueError("duplicate member")
        return obj

    problems = []
    for row in source_vectors():
        valid = True
        objects = set()
        for line in row["input"].splitlines():
            try:
                obj = json.loads(line, object_pairs_hook=unique_object)
            except ValueError:
                valid = False
                continue
            if row["kind"] == "source" and "object" in obj:
                objects.add(obj["object"])
        if valid != row["valid"] or "objects" in row and objects != set(row["objects"]):
            problems.append(f"sources.json {row['id']}: validity or lenient read differs from the vector")
    return problems


def git(cwd: Path, *args, data: bytes | None = None) -> str:
    env = {**os.environ, "GIT_CONFIG_NOSYSTEM": "1", "HOME": str(cwd), "XDG_CONFIG_HOME": str(cwd)}
    return subprocess.run(["git", "-c", "core.autocrlf=false", *args], cwd=cwd, input=data, env=env,
                          capture_output=True, check=True).stdout.decode().strip()


def cross_check_with_git(table: dict) -> list[str]:
    def remove_readonly(remove, path, error):
        # Git writes its loose objects read-only, which prevents unlinking them on Windows.
        if sys.platform != "win32" or remove != os.unlink or not isinstance(error[1], PermissionError):
            raise error[1]
        os.chmod(path, stat.S_IWRITE)
        remove(path)

    problems = []
    tmp = Path(tempfile.mkdtemp(prefix="toa-vector-git-"))
    passed = False
    try:
        for fmt, key in (("sha1", "hash"), ("sha256", "sha256")):
            repo = tmp / fmt
            repo.mkdir()
            git(repo, "init", "-q", f"--object-format={fmt}")
            for row in table["vectors"]:
                for rel, text in row["files"].items():
                    path = repo / row["dir"] / rel
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(text.encode())
            git(repo, "add", "-A")
            root = git(repo, "write-tree")
            for row in table["vectors"]:
                got = git(repo, "rev-parse", f"{root}:{row['dir']}")
                if got != row[key]:
                    problems.append(f"{row['dir']}: git ({fmt}) gives {got}, hash.json says {row[key]}")
        repo = tmp / "sha1"
        for row in table["noncanonical_trees"]:
            got = git(repo, "hash-object", "-t", "tree", "--literally", "--stdin", data=bytes.fromhex(row["tree_body_hex"]))
            if got != row["git_tree_id"]:
                problems.append(f"noncanonical {row['id']}: git gives {got}, hash.json says {row['git_tree_id']}")
        passed = not problems
    finally:
        if passed:
            shutil.rmtree(tmp, onerror=remove_readonly)
        else:
            print(f"Test scratch retained at {tmp}", file=sys.stderr)
    return problems


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--write", action="store_true", help="write the vectors from the definitions")
    ap.add_argument("--git", action="store_true", help="also cross-check the hashes with git")
    ap.add_argument("--version", choices=sorted(VERSIONS), help="only this version")
    args = ap.parse_args()
    problems = []
    for version in [args.version] if args.version else sorted(VERSIONS):
        use(version)
        if args.write:
            write()
        problems += [f"{version}: {p}" for p in check(args.git)]
    for p in problems:
        print("error:", p, file=sys.stderr)
    if not problems:
        print("vectors: ok" + (" (cross-checked with git)" if args.git else ""))
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
