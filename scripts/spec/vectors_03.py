"""Test vector definitions added in TOA 0.3 for the layout type `lay` (chapters 9, 20)."""
from __future__ import annotations

import hashlib
import json
import re
from decimal import Decimal
from pathlib import Path

H = "0123456789abcdef0123456789abcdef01234567"
H1 = "1" * 40
H2 = "2" * 40
H3 = "3" * 40
H4 = "4" * 40
H5 = "5" * 40
H6 = "6" * 40
H7 = "7" * 40
H8 = "88cc" + "8" * 36
H9 = "9" * 40
HA = "a" * 40
HB = "b" * 40
SHA_A = "3b7d" + "a" * 60
SHA_B = "9f1e" + "b" * 60
MD5_A = "7c4a8d09ca3762af61e59520943dc264"

OBJ_LAY = {"toaName": "object", "toaDependency": True, "toaPrefix": "lay"}
OBJ_IFC = {"toaName": "object", "toaDependency": True, "toaPrefix": "ifc"}
OBJ_CKT = {"toaName": "object", "toaDependency": True, "toaPrefix": "ckt"}


def names_03(h40: str, h64: str, base_names: list[tuple[str, str | None]]) -> list[tuple[str, str | None]]:
    """Name vectors for 0.3: `lay` is now a registered prefix; format names `gds` and `oas` remain unregistered."""
    updated = []
    for val, note in base_names:
        if val == f"lay_{h40}":
            updated.append((val, "The prefix of layouts, registered in 0.3 (chapters 9, 20)."))
        elif val == f"ifc_{h64}":
            updated.append((val, "Reserved for a later hash algorithm: not an object name in 0.3; tools do not enter, rename or remove it."))
        else:
            updated.append((val, note))
    longest_lay = 64 - len("lay_draft-")
    return updated + [
        (f"gds_{h40}", "A file-format name never registered as a type prefix (chapter 9, 20.2); still an object name (2.1)."),
        (f"oas_{h40}", "Another file-format name never registered as a type prefix (chapter 9); still an object name (2.1)."),
        (f"lay_{h64}", "Reserved 64-digit form with the lay prefix (2.1)."),
        ("lay_draft-ota-core", "A layout draft name (2.4, chapter 20)."),
        ("lay_draft-" + "a" * longest_lay, "A layout draft name of 64 characters, the maximum length (2.4, 3.1)."),
        ("lay_draft-" + "a" * (longest_lay + 1), "A layout draft name of 65 characters, exceeding 64 (2.4, 3.1)."),
    ]


# Extra `manifests.json` vectors for 0.3: (id, type, text, valid, rule, section, note, yaml_rule).
MANIFESTS_03 = [
    ("lay-minimal", "lay", "toa: 1\ntype: lay\ntitle: Standard CMOS layout\n", True, "fields", "3.2.1, 20.1",
     "Minimal manifest of a layout object.", None),
    ("lay-digit-title-quoted", "lay",
     "toa: 1\ntype: lay\ntitle: '10-bit SAR ADC hard macro GDS'\nlicense: MIT\n",
     True, "yaml", "3.2.3", "A title starting with an ASCII digit must be quoted under rule 10 of 3.2.3.", 10),
    ("lay-digit-title-unquoted", "lay",
     "toa: 1\ntype: lay\ntitle: 10-bit SAR ADC hard macro GDS\n",
     False, "yaml", "3.2.3", "An unquoted plain scalar starting with 0-9 that is not a valid number breaks rule 10.", 10),
    ("lay-locked-gds-dep", "lay",
     "toa: 1\ntype: lay\ntitle: '64x32 SRAM hard macro GDS'\n"
     f"dependencies:\n  toa:\n  - ifc_{HA}\n  - ckt_{HB}\n  file:\n"
     f"  - file: sram_64x32_m1m4.gds\n    sha256: '{SHA_A}'\n    note: Locked external GDSII payload\n",
     True, "fields", "9, 20.4",
     "Default locked external GDS pointer: sha256 in dependencies.file (quoted because it starts with a digit) fixes the bytes.", None),
    ("lay-unlocked-gds-dep", "lay",
     "toa: 1\ntype: lay\ntitle: Foundry macro wrapper\n"
     "dependencies:\n  file:\n  - file: macro_nda.gds\n    match: ['MACRO_NDA_V1']\n    note: NDA forbids publishing SHA-256\n",
     True, "fields", "9, 20.4",
     "NDA unlocked external input: sha256 is omitted in dependencies.file; the object name does not fix the external GDS bytes.", None),
    ("lay-secondary-files", "lay",
     "toa: 1\ntype: lay\ntitle: Internal PDK layout\n"
     "dependencies:\n  file:\n"
     f"  - {{file: pdk_tech.lyk, sha256: '{SHA_A}'}}\n"
     f"  - {{file: layers.lyk, sha256: '{SHA_B}', note: Secondary file loaded by pdk_tech.lyk}}\n",
     True, "fields", "9, 20.1",
     "Representative external file and its secondary loaded file both registered with sha256 for reverse byte verification.", None),
    ("lay-derived-gds-ref", "lay",
     "toa: 1\ntype: lay\ntitle: Frozen GDS from Laylark run\n"
     f"references:\n  toa:\n  - {{object: lay_{H9}, note: Evaluated from main.lyk:main}}\n",
     True, "fields", "20.1, 20.4",
     "A static kind: gds object derived from kind: laylark points back via references.toa rather than base.", None),
    ("lay-invalid-dep-name", "lay",
     "toa: 1\ntype: lay\ntitle: Layout with malformed dependency name\n"
     "dependencies:\n  toa:\n  - lay_notahash\n",
     False, "fields", "2.4, 3.3.1",
     "An entry in dependencies.toa that is neither an object name nor a draft name is invalid in both sealing and reading.", None),
    ("lay-draft-in-title", "lay",
     "toa: 1\ntype: lay\ntitle: lay_draft-a\n",
     False, "fields", "2.4",
     "A whole draft name outside a place that names objects stops sealing (2.4).", None),
]
TEXT_ONLY_03 = {"lay-draft-in-title"}


# Extra `places.json` vectors for 0.3:
# dict items with keys: id, type, text, valid, places, disclose (optional), reading (optional),
# draft_outside (optional), section (optional), note.
EX1_LAY = (
    "kind: laylark\n"
    "language: laylark_0_2\n"
    "uses:\n"
    f"  std: lay_{H1}\n"
    "classes:\n"
    "  route_iface.lyk:StdCmosRoute:\n"
    "    tech: StdCmosRoute\n"
    "techmap:\n"
    "  StdCmosRoute:\n"
    "    abstract: true\n"
    "    source: {self: route_iface.lyk}\n"
    "    bases: [StdCmos]\n"
    "  StdCmos:\n"
    "    abstract: true\n"
    f"    source: {{object: lay_{H1}, path: std_cmos.lyk}}\n"
    "    bases: [BaseTech]\n"
)

EX2_LAY = (
    "kind: laylark\n"
    "language: laylark_0_2\n"
    "uses:\n"
    "  pdk: external\n"
    "cells:\n"
    "  ota.lyk:OTA_CORE:\n"
    "    tech: StdCmosRoute\n"
    "    minreq: [StdCmosRoute]\n"
    f"    ifc: ifc_{HA}\n"
    f"    ckt: ckt_{HB}\n"
    "entries:\n"
    "  main.lyk:main:\n"
    "    tech: TargetPdk\n"
    "    minreq: [StdCmosRoute]\n"
    "    netlists:\n"
    f"      schematic: ckt_{HB}\n"
    "techmap:\n"
    "  TargetPdk:\n"
    "    abstract: false\n"
    "    source: {slot: pdk, path: tech.lyk}\n"
    "    bases: [AnonIface1]\n"
    "  AnonIface1:\n"
    "    abstract: true\n"
    "    source: anonymous\n"
    "    bases: [StdCmosRoute]\n"
    "  StdCmosRoute:\n"
    "    abstract: true\n"
    f"    source: {{object: lay_{H2}, path: route_iface.lyk}}\n"
    "    bases: [StdCmos]\n"
    "  StdCmos:\n"
    "    abstract: true\n"
    f"    source: {{object: lay_{H1}, path: std_cmos.lyk}}\n"
    "    bases: [BaseTech]\n"
)

EX3_LAY = (
    "kind: gds\n"
    "file: sram_64x32_m1m4.gds\n"
    "size: 18452096\n"
    f"md5: '{MD5_A}'\n"
    "process: Foundry28LP\n"
    "tops:\n"
    "  SRAM_64X32:\n"
    f"    ifc: ifc_{HA}\n"
    f"    ckt: ckt_{HB}\n"
)

ALL_MARKS_LAY = (
    "kind: laylark\n"
    "language: laylark_0_2\n"
    "uses:\n"
    "  pdk: {file: pdk_tech.lyk}\n"
    "  util: lay_draft-util\n"
    "gds:\n"
    "  macros/ip.gds: {file: ip_macro.gds, size: 2048, tops: [IP_CORE]}\n"
    f"  macros/public.gds: {{object: lay_{H8}}}\n"
    "cells:\n"
    "  ota.lyk:OTA:\n"
    "    tech: [StdCmos, StdCmosRoute]\n"
    "    ifc: ifc_draft-ota\n"
    "    ckt: ckt_draft-ota\n"
    "classes:\n"
    "  helper.lyk:GeomHelper: {}\n"
    "  local_tech.lyk:LocalTech: {tech: LocalTech}\n"
    "entries:\n"
    "  _internal/run.lyk:_build:\n"
    "    tech: PrivPdk\n"
    "    netlists:\n"
    "      cal: {file: cal.sp, format: spice, section: tt}\n"
    "      sch: {ckt: ckt_draft-ota, format: spectre}\n"
    "techmap:\n"
    "  PrivPdk:\n"
    "    abstract: false\n"
    "    source: {file: pdk_tech.lyk, path: tech.lyk, symbol: FoundryPdk}\n"
    "    bases: [LocalTech]\n"
    "  LocalTech:\n"
    "    abstract: true\n"
    "    source: {self: local_tech.lyk}\n"
    "    bases: [StdCmosRoute]\n"
    "  StdCmosRoute:\n"
    "    abstract: true\n"
    "    source: {object: lay_draft-iface, path: route_iface.lyk}\n"
    "    bases: [StdCmos]\n"
    "  StdCmos:\n"
    "    abstract: true\n"
    f"    source: {{object: lay_{H1}, path: std_cmos.lyk}}\n"
    "    bases: [BaseTech]\n"
)

QUOTING_EDGES_LAY = (
    "kind: laylark\n"
    "language: laylark_0_2\n"
    "uses:\n"
    "  'on': external\n"
    "  'no': external\n"
    "gds:\n"
    "  '00_macro.gds':\n"
    "    file: '00_macro.gds'\n"
    "    size: 512\n"
    "    tops: ['on', 'no', 'Null', 'Y', '=', '<<']\n"
    "entries:\n"
    "  '01_top.lyk:main':\n"
    "    tech: 'Null'\n"
    "  main.lyk:main:\n"
    "    tech: 'Y'\n"
    "techmap:\n"
    "  'Null':\n"
    "    abstract: false\n"
    "    source: {slot: 'on', path: tech.lyk, symbol: 'Null'}\n"
    "    bases: ['Y']\n"
    "  'Y':\n"
    "    abstract: false\n"
    "    source: {slot: 'no', path: tech.lyk, symbol: 'Y'}\n"
    "    bases: [BaseTech]\n"
)

PLACES_03 = [
    {
        "id": "lay-example-1-iface",
        "type": "lay",
        "text": EX1_LAY,
        "valid": True,
        "places": [
            ("/techmap/StdCmos/source/object", "value", OBJ_LAY),
            ("/uses/std", "value", OBJ_LAY),
        ],
        "section": "9, 20.3, 20.8",
        "note": "Example 1 (kind: laylark process interface): uses and techmap.source.object are marked object places.",
    },
    {
        "id": "lay-example-2-ota",
        "type": "lay",
        "text": EX2_LAY,
        "valid": True,
        "places": [
            ("/cells/ota.lyk:OTA_CORE/ckt", "value", OBJ_CKT),
            ("/cells/ota.lyk:OTA_CORE/ifc", "value", OBJ_IFC),
            ("/entries/main.lyk:main/netlists/schematic", "value", OBJ_CKT),
            ("/techmap/StdCmos/source/object", "value", OBJ_LAY),
            ("/techmap/StdCmosRoute/source/object", "value", OBJ_LAY),
        ],
        "section": "9, 20.3, 20.8",
        "note": "Example 2 (kind: laylark with external slot and anonymous intermediate ancestor): external and anonymous are unmarked const branches.",
    },
    {
        "id": "lay-example-3-gds-file",
        "type": "lay",
        "text": EX3_LAY,
        "valid": True,
        "places": [
            ("/tops/SRAM_64X32/ckt", "value", OBJ_CKT),
            ("/tops/SRAM_64X32/ifc", "value", OBJ_IFC),
        ],
        "disclose": ["/file", "/process"],
        "section": "9, 20.4, 20.8",
        "note": "Example 3 (kind: gds with external file): file and process carry toaDisclose; tops entries name ifc and ckt.",
    },
    {
        "id": "lay-gds-embedded-path",
        "type": "lay",
        "text": (
            "kind: gds\n"
            "path: macros/sram_small.gds\n"
            "size: 4096\n"
            "tops:\n"
            "  'SRAM.64X32$1?A-B':\n"
            f"    ifc: ifc_{HA}\n"
        ),
        "valid": True,
        "places": [("/tops/SRAM.64X32$1?A-B/ifc", "value", OBJ_IFC)],
        "section": "20.2, 20.4",
        "note": "Embedded kind: gds with path and legacy external STRNAME characters (., $, ?, -).",
    },
    {
        "id": "lay-all-marks-and-drafts",
        "type": "lay",
        "text": ALL_MARKS_LAY,
        "valid": True,
        "places": [
            ("/cells/ota.lyk:OTA/ckt", "value", OBJ_CKT),
            ("/cells/ota.lyk:OTA/ifc", "value", OBJ_IFC),
            ("/entries/_internal~1run.lyk:_build/netlists/sch/ckt", "value", OBJ_CKT),
            ("/gds/macros~1public.gds/object", "value", OBJ_LAY),
            ("/techmap/StdCmos/source/object", "value", OBJ_LAY),
            ("/techmap/StdCmosRoute/source/object", "value", OBJ_LAY),
            ("/uses/util", "value", OBJ_LAY),
        ],
        "disclose": [
            "/entries/_internal~1run.lyk:_build/netlists/cal/file",
            "/entries/_internal~1run.lyk:_build/netlists/cal/section",
            "/gds/macros~1ip.gds/file",
            "/techmap/PrivPdk/source/file",
            "/uses/pdk/file",
        ],
        "manifest": (
            "toa: 1\ntype: lay\ntitle: Draft OTA layout\ndependencies:\n  toa:\n"
            f"  - lay_{H1}\n  - lay_draft-iface\n  - lay_draft-util\n"
            "references:\n  toa:\n  - {object: ckt_draft-ota, note: pre-layout schematic}\n"
        ),
        "manifest_drafts": ["/dependencies/toa/1", "/dependencies/toa/2", "/references/toa/0/object"],
        "section": "7.1, 9, 20.3",
        "note": "All seven toaName positions (accepting both sealed hashes and draft names) and all five toaDisclose positions in kind: laylark, with zero mark conflicts; sealed_manifest is false so toa seal resolves manifest_drafts.",
    },
    {
        "id": "lay-yaml-quoting-edges",
        "type": "lay",
        "text": QUOTING_EDGES_LAY,
        "valid": True,
        "places": [],
        "disclose": ["/gds/00_macro.gds/file"],
        "section": "3.2.3, 20.2",
        "note": "YAML 3.2.3 quoting edges in lay.yaml: digit-leading keys ('01_top.lyk:main', '00_macro.gds'), unquoted colon key (main.lyk:main), and YAML 1.1 reserved words ('on', 'no', 'Null', 'Y', '=', '<<').",
    },
    {
        "id": "lay-draft-elsewhere",
        "type": "lay",
        "text": "kind: gds\npath: macro.gds\nprocess: lay_draft-a\n",
        "valid": True,
        "places": [],
        "disclose": ["/process"],
        "draft_outside": ["/process"],
        "section": "2.4, 20.2",
        "note": "process is not a toaName place: lay.schema.json accepts the string, and the object check of 2.4 stops sealing on the draft name.",
    },
    {
        "id": "lay-draft-key-in-tops",
        "type": "lay",
        "text": "kind: gds\npath: macro.gds\ntops:\n  lay_draft-a: {}\n",
        "valid": True,
        "places": [],
        "draft_outside": ["/tops/lay_draft-a"],
        "section": "2.4, 20.2, 20.4",
        "note": "A mapping key equal to a draft name outside toaName passes the field definition and is rejected at sealing by 2.4.",
    },
    {
        "id": "lay-tops-key-1024",
        "type": "lay",
        "text": "kind: gds\npath: macro.gds\ntops:\n  " + ("S" * 1024) + ": {}\n",
        "valid": True,
        "places": [],
        "section": "3.2.3, 20.2, 20.4",
        "note": "A 1024-character unquoted STRNAME key reaches the 3.2.3 implicit key limit; 1025 characters fails YAML syntax (manifests.json y3-key-1025).",
    },
    {
        "id": "lay-unknown-kind-oasis",
        "type": "lay",
        "text": "kind: oasis\npath: macro.oas\nsize: 1024\n",
        "valid": True,
        "places": [],
        "section": "9, 20",
        "note": "Open kind at the root of lay.schema.json: an unknown future kind passes the root schema without triggering laylark or gds branches.",
    },
    {
        "id": "lay-reading-unknown-fields",
        "type": "lay",
        "text": (
            "kind: laylark\n"
            "language: laylark_0_2\n"
            "future_top_flag: true\n"
            "uses:\n"
            "  pdk: {file: pdk_tech.lyk, future_hint: fast}\n"
            "cells:\n"
            f"  ota.lyk:OTA: {{tech: BaseTech, ifc: ifc_{HA}, future_cell_tag: v2}}\n"
        ),
        "valid": False,
        "reading": True,
        "places": [("/cells/ota.lyk:OTA/ifc", "value", OBJ_IFC)],
        "disclose": ["/uses/pdk/file"],
        "section": "3.2.4, 9, 20.3",
        "note": "Unknown fields fail strict sealing validation (additionalProperties: false) but pass lenient reading without breaking oneOf branch selection.",
    },
    {
        "id": "lay-bad-language",
        "type": "lay",
        "text": "kind: laylark\nlanguage: laylark_0_1\n",
        "valid": False,
        "reading": False,
        "places": [],
        "section": "20.3",
        "note": "kind: laylark aligns exclusively to Laylark 0.2 (language: laylark_0_2).",
    },
    {
        "id": "lay-bad-basetech-key",
        "type": "lay",
        "text": (
            "kind: laylark\nlanguage: laylark_0_2\n"
            "techmap:\n  BaseTech: {abstract: true, source: anonymous, bases: [BaseTech]}\n"
        ),
        "valid": False,
        "reading": False,
        "places": [],
        "section": "20.3",
        "note": "BaseTech is the built-in root and cannot appear as a key of techmap.",
    },
    {
        "id": "lay-bad-classes-basetech",
        "type": "lay",
        "text": "kind: laylark\nlanguage: laylark_0_2\nclasses:\n  tech.lyk:MyTech: {tech: BaseTech}\n",
        "valid": False,
        "reading": False,
        "places": [],
        "section": "20.3",
        "note": "classes.*.tech must name a node of techmap, never BaseTech.",
    },
    {
        "id": "lay-bad-entries-basetech",
        "type": "lay",
        "text": "kind: laylark\nlanguage: laylark_0_2\nentries:\n  main.lyk:main: {tech: BaseTech}\n",
        "valid": False,
        "reading": False,
        "places": [],
        "section": "20.3",
        "note": "entries.*.tech must name a concrete techmap node, never BaseTech.",
    },
    {
        "id": "lay-bad-private-cell",
        "type": "lay",
        "text": "kind: laylark\nlanguage: laylark_0_2\ncells:\n  _priv/ota.lyk:OTA: {tech: BaseTech}\n",
        "valid": False,
        "reading": False,
        "places": [],
        "section": "20.2, 20.3",
        "note": "Public cells keys forbid underscore-prefixed path segments and symbols.",
    },
    {
        "id": "lay-bad-private-class",
        "type": "lay",
        "text": "kind: laylark\nlanguage: laylark_0_2\nclasses:\n  tech.lyk:_Hidden: {}\n",
        "valid": False,
        "reading": False,
        "places": [],
        "section": "20.2, 20.3",
        "note": "Public classes keys forbid underscore-prefixed class names.",
    },
    {
        "id": "lay-bad-uses-int",
        "type": "lay",
        "text": "kind: laylark\nlanguage: laylark_0_2\nuses:\n  pdk: 42\n",
        "valid": False,
        "reading": False,
        "places": [],
        "section": "9, 20.3",
        "note": "The object-name branch in uses.* explicitly requires type: string, so non-string scalars cannot slip past pattern.",
    },
    {
        "id": "lay-bad-uses-wrong-prefix",
        "type": "lay",
        "text": f"kind: laylark\nlanguage: laylark_0_2\nuses:\n  pdk: ckt_{H1}\n",
        "valid": False,
        "reading": False,
        "places": [],
        "section": "9, 20.3",
        "note": "uses.* accepts only lay_<hash>, lay_draft-<tag>, {file} or external.",
    },
    {
        "id": "lay-bad-uses-draft-65",
        "type": "lay",
        "text": "kind: laylark\nlanguage: laylark_0_2\nuses:\n  pdk: lay_draft-" + ("a" * 55) + "\n",
        "valid": False,
        "reading": False,
        "places": [],
        "section": "2.4, 20.3",
        "note": "A 65-character draft name exceeds maxLength: 64 in uses.*.",
    },
    {
        "id": "lay-bad-netlist-ckt-section",
        "type": "lay",
        "text": (
            "kind: laylark\nlanguage: laylark_0_2\n"
            "entries:\n  main.lyk:main:\n    tech: Pdk\n    netlists:\n"
            f"      sch: {{ckt: ckt_{HB}, format: spectre, section: tt}}\n"
            "techmap:\n  Pdk: {abstract: false, source: {self: main.lyk}, bases: [BaseTech]}\n"
        ),
        "valid": False,
        "reading": False,
        "places": [("/entries/main.lyk:main/netlists/sch/ckt", "value", OBJ_CKT)],
        "disclose": ["/entries/main.lyk:main/netlists/sch/section"],
        "section": "20.3, 20.6",
        "note": "ckt netlist bindings forbid section in both sealing and reading modes because portable assembly writes an unsectioned top file.",
    },
    {
        "id": "lay-bad-netlist-hybrid",
        "type": "lay",
        "text": (
            "kind: laylark\nlanguage: laylark_0_2\n"
            "entries:\n  main.lyk:main:\n    tech: Pdk\n    netlists:\n"
            f"      sch: {{ckt: ckt_{HB}, file: top.sp}}\n"
            "techmap:\n  Pdk: {abstract: false, source: {self: main.lyk}, bases: [BaseTech]}\n"
        ),
        "valid": False,
        "reading": False,
        "places": [("/entries/main.lyk:main/netlists/sch/ckt", "value", OBJ_CKT)],
        "disclose": ["/entries/main.lyk:main/netlists/sch/file"],
        "section": "20.3",
        "note": "ckt and file branches of entries.*.netlists are mutually exclusive even under lenient reading.",
    },
    {
        "id": "lay-bad-techmap-hybrid",
        "type": "lay",
        "text": (
            "kind: laylark\nlanguage: laylark_0_2\n"
            "techmap:\n  Pdk:\n    abstract: false\n"
            "    source: {self: a.lyk, slot: pdk, path: a.lyk}\n"
            "    bases: [BaseTech]\n"
        ),
        "valid": False,
        "reading": False,
        "places": [],
        "section": "20.3",
        "note": "techmap.*.source branches forbid mixing discriminator keys from multiple source forms.",
    },
    {
        "id": "lay-bad-gds-both-path-file",
        "type": "lay",
        "text": "kind: gds\npath: a.gds\nfile: b.gds\nsize: 128\n",
        "valid": False,
        "reading": False,
        "places": [],
        "disclose": ["/file"],
        "section": "20.4",
        "note": "kind: gds forbids writing both path and file.",
    },
    {
        "id": "lay-bad-gds-file-no-size",
        "type": "lay",
        "text": "kind: gds\nfile: b.gds\n",
        "valid": False,
        "reading": False,
        "places": [],
        "disclose": ["/file"],
        "section": "20.4",
        "note": "kind: gds requires size when file is used.",
    },
    {
        "id": "lay-bad-gds-neither",
        "type": "lay",
        "text": "kind: gds\nsize: 128\n",
        "valid": False,
        "reading": False,
        "places": [],
        "section": "20.4",
        "note": "kind: gds requires either path or file.",
    },
    {
        "id": "lay-bad-tops-control",
        "type": "lay",
        "text": 'kind: gds\npath: a.gds\ntops:\n  "BAD\\x07NAME": {}\n',
        "valid": False,
        "reading": False,
        "places": [],
        "section": "20.2, 20.4",
        "note": "tops keys forbid ASCII and Unicode control characters.",
    },
]


def _tree(node: dict) -> bytes:
    entries = []
    for name, value in node.items():
        if isinstance(value, dict):
            entries.append((name.encode() + b"/", b"40000 " + name.encode() + b"\0" + _tree(value)))
        else:
            blob = hashlib.sha1(b"blob " + str(len(value)).encode() + b"\0" + value).digest()
            entries.append((name.encode(), b"100644 " + name.encode() + b"\0" + blob))
    body = b"".join(entry for _, entry in sorted(entries))
    return hashlib.sha1(b"tree " + str(len(body)).encode() + b"\0" + body).digest()


def _hash_files(files: dict[str, str]) -> str:
    root: dict = {}
    for path, text in files.items():
        *dirs, leaf = path.split("/")
        node = root
        for part in dirs:
            node = node.setdefault(part, {})
        node[leaf] = text.encode("utf-8")
    return _tree(root).hex()


def _obj(prefix: str, title: str, toa_deps: list[str], files: dict[str, str],
         file_deps: list[dict] | None = None) -> tuple[str, dict[str, str]]:
    manifest = f"toa: 1\ntype: {prefix}\ntitle: '{title}'\n"
    if toa_deps or file_deps:
        manifest += "dependencies:\n"
        if toa_deps:
            manifest += "  toa:\n" + "".join(f"  - {d}\n" for d in toa_deps)
        if file_deps:
            manifest += "  file:\n"
            for fd in file_deps:
                parts = [f"file: {fd['file']}"]
                if "sha256" in fd:
                    parts.append(f"sha256: '{fd['sha256']}'")
                if "match" in fd:
                    ms = ", ".join(f"'{m}'" for m in fd["match"])
                    parts.append(f"match: [{ms}]")
                manifest += "  - {" + ", ".join(parts) + "}\n"
    all_files = {"toa.yaml": manifest, **files}
    return f"{prefix}_{_hash_files(all_files)}", dict(sorted(all_files.items()))


def _src(name: str, rel: str) -> str:
    prefix, digits = name.split("_")
    return f"src/{prefix}-{digits}/{rel}"


def _h8(name: str) -> str:
    return name.split("_")[1][:8]


def lay_doc() -> dict:
    """Adversarial test vectors for chapter 20 (`lay` check, sanitize, assemble, and 20.7 portable circuit assembly)."""
    ifc_two, ifc_two_f = _obj("ifc", "Two-pin block", [], {
        "ifc.yaml": "module: two\npins:\n- {name: a, kind: analog, direction: in}\n- {name: b, kind: analog, direction: out}\n",
    })

    # ---- Group 1: Portable relative-path circuit assembly (20.7)
    ckt_ref, ckt_ref_f = _obj("ckt", "Spectre leaf ref", [ifc_two], {
        "ckt.yaml": f"ifc: {ifc_two}\nsubckt: ref_leaf\nform: transistor\nfiles:\n  netlist: [ref.scs]\n",
        "ref.scs": "subckt ref_leaf (a b)\nR0 (a b) resistor r=2k\nends ref_leaf\n",
    })
    ckt_bias, ckt_bias_f = _obj("ckt", "SPICE child bias calling Spectre leaf", [ifc_two, ckt_ref], {
        "ckt.yaml": (f"ifc: {ifc_two}\nsubckt: bias_blk\nform: transistor\nfiles:\n  netlist: [bias.sp]\n"
                     f"uses:\n  ref_leaf: {ckt_ref}\n"),
        "bias.sp": ".subckt bias_blk a b\nX1 a b ref_leaf\n.ends bias_blk\n",
    })
    ckt_ota, ckt_ota_f = _obj("ckt", "Spectre top ota calling SPICE child", [ifc_two, ckt_bias], {
        "ckt.yaml": (f"ifc: {ifc_two}\nsubckt: ota\nform: transistor\nfiles:\n  netlist: [ota.scs]\n"
                     f"uses:\n  bias_blk: {ckt_bias}\n"),
        "ota.scs": "subckt ota (a b)\nXB (a b) bias_blk\nends ota\n",
    })
    ckt_first_sp, ckt_first_sp_f = _obj("ckt", "SPICE file first then Spectre top", [ifc_two], {
        "ckt.yaml": f"ifc: {ifc_two}\nsubckt: top_mix\nform: transistor\nfiles:\n  netlist: [helper.sp, top.scs]\n",
        "helper.sp": ".subckt helper a b\nR1 a b 1k\n.ends helper\n",
        "top.scs": "subckt top_mix (a b)\nXH (a b) helper\nends top_mix\n",
    })
    ckt_spice_amp, ckt_spice_amp_f = _obj("ckt", "SPICE subcircuit AMP", [ifc_two], {
        "ckt.yaml": f"ifc: {ifc_two}\nsubckt: AMP\nform: transistor\nfiles:\n  netlist: [sub.sp]\n",
        "sub.sp": ".subckt AMP a b\nR1 a b 5k\n.ends AMP\n",
    })
    ckt_bb_top, ckt_bb_top_f = _obj("ckt", "Spectre top with black-box amp and SPICE child AMP", [ifc_two, ckt_spice_amp], {
        "ckt.yaml": (f"ifc: {ifc_two}\nsubckt: top_bb\nform: transistor\nfiles:\n  netlist: [top.scs]\n"
                     f"uses:\n  AMP: {ckt_spice_amp}\n"),
        "top.scs": "subckt top_bb (a b)\nXBB (a mid) amp\nXSUB (mid b) AMP\nends top_bb\n",
    })
    amp8 = _h8(ckt_spice_amp)
    ckt_inc_parent, ckt_inc_parent_f = _obj("ckt", "Spectre file internally including .inc without lang switch", [ifc_two], {
        "ckt.yaml": f"ifc: {ifc_two}\nsubckt: top_inc\nform: transistor\nfiles:\n  netlist: [top.scs]\n",
        "top.scs": 'include "cells.inc"\nsubckt top_inc (a b)\nX1 (a b) amp_pdk\nends top_inc\n',
        "cells.inc": "subckt helper_inc (a b)\nX0 (a b) amp_pdk\nends helper_inc\n",
    })
    ckt_bad_case, ckt_bad_case_f = _obj("ckt", "Spectre top subckt case mismatch", [ifc_two], {
        "ckt.yaml": f"ifc: {ifc_two}\nsubckt: ota\nform: transistor\nfiles:\n  netlist: [ota.scs]\n",
        "ota.scs": "subckt OTA (a b)\nR1 (a b) resistor r=1k\nends OTA\n",
    })
    ckt_va, ckt_va_f = _obj("ckt", "Circuit with Verilog-A", [ifc_two], {
        "ckt.yaml": f"ifc: {ifc_two}\nsubckt: amp_va\nform: mixed\nfiles:\n  netlist: [amp.scs, gain.va]\n",
        "amp.scs": "subckt amp_va (a b)\nG1 (a b) gain\nends amp_va\n",
        "gain.va": "module gain(a, b);\ninout a, b;\nendmodule\n",
    })
    ckt_cdl, ckt_cdl_f = _obj("ckt", "Pure CDL hierarchy", [ifc_two], {
        "ckt.yaml": f"ifc: {ifc_two}\nsubckt: OTA_CORE\nform: transistor\nfiles:\n  netlist: [ota.cdl]\n",
        "ota.cdl": ".SUBCKT OTA_CORE a b\nRR1 a b 1k\n.ENDS OTA_CORE\n",
    })

    order_mixed = sorted([ckt_bias, ckt_ref])
    mixed_lines = ["simulator lang=spectre", f'include "{_src(ckt_ota, "ota.scs")}"']
    cur_lang = "spectre"
    for dep in order_mixed:
        dep_file = "bias.sp" if dep == ckt_bias else "ref.scs"
        want_lang = "spice" if dep_file.endswith(".sp") else "spectre"
        if want_lang != cur_lang:
            mixed_lines.append(f"simulator lang={want_lang}")
            cur_lang = want_lang
        inc_kw = ".include" if cur_lang == "spice" else "include"
        mixed_lines.append(f'{inc_kw} "{_src(dep, dep_file)}"')
    mixed_entry = "\n".join(mixed_lines) + "\n"

    relative_assembly = [
        {
            "id": "bidirectional-mixed-switch",
            "scope": "complete-object",
            "valid": True,
            "target": ckt_ota,
            "format": None,
            "objects": {
                ifc_two: ifc_two_f,
                ckt_ota: ckt_ota_f,
                ckt_bias: ckt_bias_f,
                ckt_ref: ckt_ref_f,
            },
            "entry_name": "input.scs",
            "entry": mixed_entry,
            "rewritten": {
                _src(ckt_ota, "ota.scs"): ckt_ota_f["ota.scs"],
                _src(ckt_bias, "bias.sp"): ckt_bias_f["bias.sp"],
                _src(ckt_ref, "ref.scs"): ckt_ref_f["ref.scs"],
            },
            "section": "20.7",
            "note": "Spectre top ota calls SPICE bias_blk which calls Spectre ref_leaf: top summary uses relative POSIX paths and emits simulator lang switches with .include in SPICE mode and include in Spectre mode.",
        },
        {
            "id": "first-file-switches-lang",
            "scope": "complete-object",
            "valid": True,
            "target": ckt_first_sp,
            "format": None,
            "objects": {ifc_two: ifc_two_f, ckt_first_sp: ckt_first_sp_f},
            "entry_name": "input.scs",
            "entry": (
                "simulator lang=spectre\n"
                "simulator lang=spice\n"
                f'.include "{_src(ckt_first_sp, "helper.sp")}"\n'
                "simulator lang=spectre\n"
                f'include "{_src(ckt_first_sp, "top.scs")}"\n'
            ),
            "rewritten": {
                _src(ckt_first_sp, "helper.sp"): ckt_first_sp_f["helper.sp"],
                _src(ckt_first_sp, "top.scs"): ckt_first_sp_f["top.scs"],
            },
            "section": "20.7",
            "note": "The closure contains .scs so input.scs starts in spectre, and the very first file helper.sp switches to spice with .include and back to spectre with include for top.scs.",
        },
        {
            "id": "blackbox-capture-avoided",
            "scope": "complete-object",
            "valid": True,
            "target": ckt_bb_top,
            "format": None,
            "objects": {ifc_two: ifc_two_f, ckt_bb_top: ckt_bb_top_f, ckt_spice_amp: ckt_spice_amp_f},
            "entry_name": "input.scs",
            "entry": (
                "simulator lang=spectre\n"
                f'include "{_src(ckt_bb_top, "top.scs")}"\n'
                "simulator lang=spice\n"
                f'.include "{_src(ckt_spice_amp, "sub.sp")}"\n'
            ),
            "rewritten": {
                _src(ckt_bb_top, "top.scs"): (
                    f"subckt top_bb (a b)\nXBB (a mid) amp\nXSUB (mid b) amp__{amp8}\nends top_bb\n"
                ),
                _src(ckt_spice_amp, "sub.sp"): (
                    f".subckt amp__{amp8} a b\nR1 a b 5k\n.ends amp__{amp8}\n"
                ),
            },
            "section": "20.7",
            "note": "SPICE subcircuit AMP folds to lowercase amp in Laylark and would capture Spectre black-box instance amp if unrenamed; pre-rewrite all-instance classification renames SPICE AMP to amp__<8hex>, rewrites the cross-dialect Spectre caller XSUB to amp__<8hex>, and preserves black-box XBB -> amp.",
        },
        {
            "id": "spectre-include-inc-inherits-lang",
            "scope": "complete-object",
            "valid": True,
            "target": ckt_inc_parent,
            "format": "spectre",
            "objects": {ifc_two: ifc_two_f, ckt_inc_parent: ckt_inc_parent_f},
            "inherited_dialect_of_inc": "spectre",
            "section": "13.2, 20.7",
            "note": "In top.scs, internal include \"cells.inc\" without simulator lang= inherits spectre case-sensitivity rather than resetting to spice by the .inc extension; per 13.2, only top.scs is listed in files.netlist.",
        },
        {
            "id": "stop-top-subckt-case-mismatch",
            "scope": "complete-object",
            "valid": False,
            "stops": "top-case",
            "target": ckt_bad_case,
            "format": "spectre",
            "objects": {ifc_two: ifc_two_f, ckt_bad_case: ckt_bad_case_f},
            "section": "20.7",
            "note": "Under spectre and cdl, ckt.yaml subckt ('ota') must match the subcircuit definition ('OTA') with exact case.",
        },
        {
            "id": "stop-verilog-a-rejected",
            "scope": "complete-object",
            "valid": False,
            "stops": "language",
            "target": ckt_va,
            "format": None,
            "objects": {ifc_two: ifc_two_f, ckt_va: ckt_va_f},
            "section": "20.7",
            "note": "Any .va, .vams, .v or .sv file in the reachable netlist closure fails portable relative assembly immediately.",
        },
        {
            "id": "cdl-explicit-valid",
            "scope": "complete-object",
            "valid": True,
            "target": ckt_cdl,
            "format": "cdl",
            "objects": {ifc_two: ifc_two_f, ckt_cdl: ckt_cdl_f},
            "entry_name": "input.cdl",
            "entry": f'* TOA portable CDL\n.include "{_src(ckt_cdl, "ota.cdl")}"\n',
            "rewritten": {_src(ckt_cdl, "ota.cdl"): ckt_cdl_f["ota.cdl"]},
            "section": "20.7",
            "note": "Explicit format: cdl on a pure CDL closure writes input.cdl without simulator lang statements and checks exact-case top subckt OTA_CORE.",
        },
        {
            "id": "stop-cdl-rejects-scs-or-lang-switch",
            "scope": "complete-object",
            "valid": False,
            "stops": "format-cdl",
            "target": ckt_ota,
            "format": "cdl",
            "objects": {ifc_two: ifc_two_f, ckt_ota: ckt_ota_f, ckt_bias: ckt_bias_f, ckt_ref: ckt_ref_f},
            "section": "20.7",
            "note": "Explicit format: cdl fails if any .scs file or simulator lang statement appears in the reachable closure.",
        },
    ]

    # ---- Group 2: Overrides, re-exports, waivers and Q4-B precedence (20.6)
    lay_std, lay_std_f = _obj("lay", "Base StdCmos interface", [], {
        "lay.yaml": (
            "kind: laylark\nlanguage: laylark_0_2\n"
            "classes:\n  std.lyk:StdCmos: {tech: StdCmos}\n"
            "techmap:\n  StdCmos: {abstract: true, source: {self: std.lyk}, bases: [BaseTech]}\n"
        ),
        "src/std.lyk": "from __future__ import laylark_0_2\n@abstract\nclass StdCmos(BaseTech):\n    pass\n",
    })
    lay_impl_a, lay_impl_a_f = _obj("lay", "Concrete process SkyA", [lay_std], {
        "lay.yaml": (
            f"kind: laylark\nlanguage: laylark_0_2\nuses:\n  std: {lay_std}\n"
            "classes:\n  sky_a.lyk:SkyA: {tech: SkyA}\n"
            "techmap:\n"
            "  SkyA: {abstract: false, source: {self: sky_a.lyk}, bases: [StdCmos]}\n"
            f"  StdCmos: {{abstract: true, source: {{object: {lay_std}, path: std.lyk}}, bases: [BaseTech]}}\n"
        ),
        "src/sky_a.lyk": (
            'from __future__ import laylark_0_2\nload("@std/std.lyk", "StdCmos")\n'
            "class SkyA(StdCmos):\n"
            "    dbu = 0.001\n"
            "    grid = 0.005\n"
            '    @cell(name="rule_method")\n'
            "    def RuleMethod(self):\n"
            "        m1 = layer(1, 0)\n"
            "        place(box((0, 0), (1, 1)), layer=m1)\n"
            '        assert_width(m1, 0.2, name="width")\n'
        ),
    })
    lay_impl_b, lay_impl_b_f = _obj("lay", "Concrete process SkyB", [lay_std], {
        "lay.yaml": (
            f"kind: laylark\nlanguage: laylark_0_2\nuses:\n  std: {lay_std}\n"
            "classes:\n  sky_b.lyk:SkyB: {tech: SkyB}\n"
            "techmap:\n"
            "  SkyB: {abstract: false, source: {self: sky_b.lyk}, bases: [StdCmos]}\n"
            f"  StdCmos: {{abstract: true, source: {{object: {lay_std}, path: std.lyk}}, bases: [BaseTech]}}\n"
        ),
        "src/sky_b.lyk": (
            'from __future__ import laylark_0_2\nload("@std/std.lyk", "StdCmos")\n'
            "class SkyB(StdCmos):\n"
            "    dbu = 0.001\n"
            "    grid = 0.005\n"
        ),
    })

    overrides_and_waivers = [
        {
            "id": "precedence-and-multi-file-merge",
            "scope": "static-snippet",
            "valid": True,
            "objects": {lay_std: lay_std_f, lay_impl_a: lay_impl_a_f, lay_impl_b: lay_impl_b_f},
            "cli_overrides": [
                f"StdCmos={lay_impl_a}:sky_a.lyk:SkyA",
                f"lay_sub:StdCmos={lay_impl_b}:sky_b.lyk:SkyB",
            ],
            "expected_load_overrides": [
                {
                    "caller_root": "lay_top",
                    "from_path": "@std/std.lyk",
                    "from_symbol": "StdCmos",
                    "to_root": lay_impl_a,
                    "to_path": "sky_a.lyk",
                    "to_symbol": "SkyA",
                },
                {
                    "caller_root": "lay_sub",
                    "from_path": "@std/std.lyk",
                    "from_symbol": "StdCmos",
                    "to_root": lay_impl_b,
                    "to_path": "sky_b.lyk",
                    "to_symbol": "SkyB",
                },
            ],
            "section": "20.6",
            "note": "Partial static-assertion scenario: multiple files in lay_top hitting the same whole-tree --override merge into one root-level 4-tuple, while explicit lay_sub:StdCmos=... replaces the whole-tree expansion on lay_sub.",
        },
        {
            "id": "stop-same-level-override-conflict",
            "scope": "static-snippet",
            "valid": False,
            "stops": "override-conflict",
            "cli_overrides": [
                f"StdCmos={lay_impl_a}:sky_a.lyk:SkyA",
                f"StdCmosAlias={lay_impl_b}:sky_b.lyk:SkyB",
            ],
            "section": "20.6",
            "note": "Partial static-assertion scenario: two whole-tree --override rules whose facade re-export chains resolve to the same defining class identity fail immediately.",
        },
        {
            "id": "stop-raw-override-4tuple-conflict",
            "scope": "static-snippet",
            "valid": False,
            "stops": "override-conflict",
            "cli_overrides": [f"lay_top:StdCmos={lay_impl_a}:sky_a.lyk:SkyA"],
            "cli_raw_overrides": [f"lay_top::@std/std.lyk:StdCmos={lay_impl_b}:sky_b.lyk:SkyB"],
            "section": "20.6",
            "note": "Partial static-assertion scenario: --raw-override colliding on the exact 4-tuple (lay_top, null, '@std/std.lyk', 'StdCmos') with an expanded --override fails.",
        },
        {
            "id": "file-level-exemption-to-original",
            "scope": "static-snippet",
            "valid": True,
            "raw_overrides": [
                {
                    "caller_root": f"lay_{H7}",
                    "from_path": "./iface.lyk",
                    "from_symbol": "StdIface",
                    "to_root": f"lay_{H6}",
                    "to_path": "new_iface.lyk",
                    "to_symbol": "NewIface",
                },
                {
                    "caller_root": f"lay_{H7}",
                    "caller_file": "keep_orig.lyk",
                    "from_path": "./iface.lyk",
                    "from_symbol": "StdIface",
                    "to_root": f"lay_{H7}",
                    "to_path": "iface.lyk",
                    "to_symbol": "StdIface",
                },
            ],
            "section": "20.6",
            "note": "Partial static-assertion scenario: root-level (caller_file omitted) and file-level (caller_file: 'keep_orig.lyk') rules have distinct 4-tuples and coexist validly, allowing file-level exemption back to the original target.",
        },
        {
            "id": "multi-slot-same-origin-and-exclude-target-tree",
            "scope": "static-snippet",
            "valid": True,
            "objects": {lay_std: lay_std_f, lay_impl_a: lay_impl_a_f},
            "pre_override_roots": ["lay_top", lay_std],
            "newly_introduced_override_roots": [lay_impl_a],
            "expected_rewritten_slots_in_lay_top": ["@std_a/std.lyk", "@std_b/std.lyk"],
            "override_applied_inside_lay_impl_a": False,
            "section": "20.6",
            "note": "Partial static-assertion scenario: both @std_a and @std_b mounted to lay_std in lay_top are rewritten, while newly introduced target root lay_impl_a (which itself loads @std/std.lyk:StdCmos) is excluded from the scan domain to prevent a self-referential E4-5 cycle.",
        },
        {
            "id": "waiver-override-before-mount",
            "scope": "static-snippet",
            "valid": True,
            "source_snippet": (
                'from __future__ import laylark_0_2\n'
                'load("@pdk/tech.lyk", "TargetPdk")\n'
                '@cell(name="wrap", tech=TargetPdk)\n'
                'def WRAP():\n'
                '    waiver(reason="verified", target="@pdk/tech.lyk:TargetPdk.RuleMethod:width")\n'
            ),
            "unmounted_slots": ["pdk"],
            "cli_overrides": [f"TargetPdk={lay_impl_a}:sky_a.lyk:SkyA"],
            "expected_load_overrides": [
                {
                    "caller_root": "lay_top",
                    "from_path": "@pdk/tech.lyk",
                    "from_symbol": "TargetPdk",
                    "to_root": lay_impl_a,
                    "to_path": "sky_a.lyk",
                    "to_symbol": "SkyA",
                }
            ],
            "section": "20.6",
            "note": "Partial static-assertion snippet: load_overrides takes precedence over mounts for both load and static waiver(reason='verified', target='@pdk/tech.lyk:TargetPdk.RuleMethod:width') inside an active @cell, preserving .RuleMethod and :width and succeeding without --mount pdk=...",
        },
        {
            "id": "stop-partial-unmounted-load",
            "scope": "static-snippet",
            "valid": False,
            "stops": "unmounted-slot",
            "source_snippet": 'from __future__ import laylark_0_2\nload("@pdk/tech.lyk", "TargetPdk", "OtherHelper")\n',
            "unmounted_slots": ["pdk"],
            "cli_overrides": [f"TargetPdk={lay_impl_a}:sky_a.lyk:SkyA"],
            "section": "20.6",
            "note": "Partial static-assertion snippet: in a multi-symbol load from an unmounted slot, overriding TargetPdk leaves sibling OtherHelper unoverridden on @pdk, failing preflight (E4-9).",
        },
        {
            "id": "stop-dynamic-waiver-unmounted-external",
            "scope": "static-snippet",
            "valid": False,
            "stops": "dynamic-waiver",
            "source_snippet": (
                'from __future__ import laylark_0_2\n'
                'def apply_w(t):\n'
                '    waiver(reason="dynamic", target=t)\n'
                '@cell(name="wrap", tech=BaseTech)\n'
                'def WRAP(t):\n'
                '    apply_w(t)\n'
            ),
            "unmounted_slots": ["pdk"],
            "section": "20.6",
            "note": "Partial static-assertion snippet: a non-literal dynamic waiver(reason='dynamic', target=t) inside an active @cell helper triggers conservative fallback requiring all external slots in uses to be mounted (or explicitly waived).",
        },
    ]

    # ---- Group 3: Full-source C3 linearization vs techmap projection, and BaseTech placement (20.3, 20.5)
    lay_c3_fail, lay_c3_fail_f = _obj("lay", "Diamond where techmap projection hides plain mixin C3 conflict", [], {
        "lay.yaml": (
            "kind: laylark\nlanguage: laylark_0_2\n"
            "classes:\n  diamond.lyk:D: {tech: D}\n"
            "techmap:\n"
            "  A: {abstract: true, source: {self: diamond.lyk}, bases: [BaseTech]}\n"
            "  B: {abstract: true, source: {self: diamond.lyk}, bases: [A]}\n"
            "  C: {abstract: true, source: {self: diamond.lyk}, bases: [A]}\n"
            "  D: {abstract: false, source: {self: diamond.lyk}, bases: [B, C]}\n"
        ),
        "src/diamond.lyk": (
            "from __future__ import laylark_0_2\n"
            "class M:\n    pass\n"
            "@abstract\nclass A(BaseTech):\n    pass\n"
            "@abstract\nclass B(A, M):\n    pass\n"
            "@abstract\nclass C(M, A):\n    pass\n"
            "class D(B, C):\n"
            "    dbu = 0.001\n"
            "    grid = 0.005\n"
        ),
    })
    lay_c3_anon, lay_c3_anon_f = _obj("lay", "Projection with anonymous ancestor reports unchecked C3", [lay_std], {
        "lay.yaml": (
            f"kind: laylark\nlanguage: laylark_0_2\nuses:\n  pdk: external\n"
            "entries:\n  main.lyk:main: {tech: TargetPdk}\n"
            "techmap:\n"
            "  TargetPdk: {abstract: false, source: {slot: pdk, path: tech.lyk}, bases: [AnonMid]}\n"
            "  AnonMid: {abstract: true, source: anonymous, bases: [StdCmos]}\n"
            f"  StdCmos: {{abstract: true, source: {{object: {lay_std}, path: std.lyk}}, bases: [BaseTech]}}\n"
        ),
        "src/main.lyk": (
            'from __future__ import laylark_0_2\nload("@pdk/tech.lyk", "TargetPdk")\n'
            '@cell(name="unit", tech=BaseTech)\ndef _UNIT():\n    place(box((0, 0), (1, 1)), layer=layer(1, 0))\n'
            "@entry(tech=TargetPdk, dbu=0.001, grid=0.005)\ndef main():\n    place(_UNIT())\n"
        ),
    })
    lay_method_cell_ok, lay_method_cell_ok_f = _obj("lay", "BaseTech file with class-body @cell method", [], {
        "lay.yaml": (
            "kind: laylark\nlanguage: laylark_0_2\n"
            "classes:\n  pdk.lyk:MyPdk: {tech: MyPdk}\n"
            "techmap:\n  MyPdk: {abstract: false, source: {self: pdk.lyk}, bases: [BaseTech]}\n"
        ),
        "src/pdk.lyk": (
            "from __future__ import laylark_0_2\n"
            "class MyPdk(BaseTech):\n"
            "    dbu = 0.001\n"
            "    grid = 0.005\n"
            '    @cell(name="via_stack")\n'
            "    def via_stack(self):\n"
            "        place(box((0, 0), (1, 1)), layer=layer(1, 0))\n"
        ),
    })
    lay_top_cell_basetech_bad, lay_top_cell_basetech_bad_f = _obj(
        "lay", "Module-top @cell file embedding BaseTech subclass", [lay_std], {
            "lay.yaml": (
                f"kind: laylark\nlanguage: laylark_0_2\nuses:\n  std: {lay_std}\n"
                "cells:\n  bad.lyk:INV: {tech: LocalTech}\n"
                "techmap:\n"
                "  LocalTech: {abstract: false, source: {self: bad.lyk}, bases: [StdCmos]}\n"
                f"  StdCmos: {{abstract: true, source: {{object: {lay_std}, path: std.lyk}}, bases: [BaseTech]}}\n"
            ),
            "src/bad.lyk": (
                'from __future__ import laylark_0_2\nload("@std/std.lyk", "StdCmos")\n'
                "class LocalTech(StdCmos):\n"
                "    dbu = 0.001\n"
                "    grid = 0.005\n"
                '@cell(name="inv", tech=LocalTech)\ndef INV():\n    place(box((0, 0), (1, 1)), layer=layer(1, 0))\n'
            ),
        },
    )

    c3_and_projection = [
        {
            "id": "full-source-fails-c3-while-projection-looks-valid",
            "scope": "static-check-object",
            "target": lay_c3_fail,
            "objects": {lay_c3_fail: lay_c3_fail_f},
            "projection_looks_linearizable": True,
            "full_source_readable": True,
            "c3_result": "error",
            "valid_content": False,
            "section": "20.3, 20.5",
            "note": "In techmap, B([A]), C([A]), D([B, C]) looks linearizable, but in diamond.lyk plain mixin M reverses order between B(A, M) and C(M, A), failing C3 (E3-9).",
        },
        {
            "id": "projection-only-reports-unchecked-not-c3-verdict",
            "scope": "static-check-object",
            "target": lay_c3_anon,
            "objects": {lay_std: lay_std_f, lay_c3_anon: lay_c3_anon_f},
            "full_source_readable": False,
            "c3_result": "unchecked",
            "valid_content": True,
            "section": "20.3, 20.5",
            "note": "When anonymous or unmounted external nodes leave the full source class graph incomplete, tools record unchecked rather than asserting C3 pass or fail from techmap.",
        },
        {
            "id": "class-body-cell-method-in-basetech-allowed",
            "scope": "complete-object",
            "target": lay_method_cell_ok,
            "objects": {lay_method_cell_ok: lay_method_cell_ok_f},
            "valid_content": True,
            "section": "20.5",
            "note": "Complete Laylark 0.2 concrete BaseTech class (with required dbu and grid) defining a class-body @cell method via_stack: not a module-top @cell function, passes check item 9.",
        },
        {
            "id": "stop-module-top-cell-with-traced-basetech-subclass",
            "scope": "static-check-object",
            "target": lay_top_cell_basetech_bad,
            "objects": {lay_std: lay_std_f, lay_top_cell_basetech_bad: lay_top_cell_basetech_bad_f},
            "valid_content": False,
            "section": "20.5",
            "note": "bad.lyk has a module-top @cell INV and defines LocalTech inheriting imported StdCmos (traced via lay_std techmap to BaseTech), failing check item 9.",
        },
    ]

    # ---- Group 4: External GDS, dual-filename symlink reverse checks, sanitize and search-dir purity (20.3, 20.6)
    lay_two_entries, lay_two_entries_f = _obj(
        "lay", "Two entries where only tapeout uses private GDS", [], {
            "lay.yaml": (
                "kind: laylark\nlanguage: laylark_0_2\n"
                "gds:\n  macros/secret.gds: {file: secret.gds, size: 1024}\n"
                "classes:\n  local_pdk.lyk:LocalPdk: {tech: LocalPdk}\n"
                "entries:\n"
                "  pub.lyk:main: {tech: LocalPdk}\n"
                "  priv.lyk:tapeout: {tech: LocalPdk}\n"
                "techmap:\n  LocalPdk: {abstract: false, source: {self: local_pdk.lyk}, bases: [BaseTech]}\n"
            ),
            "src/local_pdk.lyk": (
                "from __future__ import laylark_0_2\n"
                "class LocalPdk(BaseTech):\n"
                "    dbu = 0.001\n"
                "    grid = 0.005\n"
                '    @cell(name="unit")\n'
                "    def UNIT(self):\n"
                "        place(box((0, 0), (1, 1)), layer=layer(1, 0))\n"
            ),
            "src/pub.lyk": (
                'from __future__ import laylark_0_2\nload("./local_pdk.lyk", "LocalPdk")\n'
                "@entry(tech=LocalPdk, dbu=0.001, grid=0.005)\ndef main():\n    place(LocalPdk.UNIT())\n"
            ),
            "src/priv.lyk": (
                'from __future__ import laylark_0_2\nload("./local_pdk.lyk", "LocalPdk")\n'
                '@entry(tech=LocalPdk, dbu=0.001, grid=0.005)\ndef tapeout():\n    place(gds_file("macros/secret.gds"))\n'
            ),
        },
        file_deps=[{"file": "secret.gds", "sha256": SHA_A}],
    )
    lay_priv_sec, lay_priv_sec_f = _obj(
        "lay", "Mode A internal layout with secondary PDK file", [lay_std], {
            "lay.yaml": (
                "kind: laylark\nlanguage: laylark_0_2\n"
                f"uses:\n  std: {lay_std}\n  pdk: {{file: pdk_tech.lyk}}\n"
                "entries:\n"
                "  pub.lyk:main: {tech: FoundryPdk}\n"
                "  tapeout.lyk:full: {tech: FoundryPdk}\n"
                "techmap:\n"
                "  FoundryPdk: {abstract: false, source: {file: pdk_tech.lyk, path: pdk_tech.lyk}, bases: [StdCmos]}\n"
                f"  StdCmos: {{abstract: true, source: {{object: {lay_std}, path: std.lyk}}, bases: [BaseTech]}}\n"
            ),
            "src/pub.lyk": (
                'from __future__ import laylark_0_2\nload("@pdk/pdk_tech.lyk", "FoundryPdk")\n'
                '@cell(name="unit", tech=BaseTech)\ndef _UNIT():\n    place(box((0, 0), (1, 1)), layer=layer(1, 0))\n'
                "@entry(tech=FoundryPdk, dbu=0.001, grid=0.005)\ndef main():\n    place(_UNIT())\n"
            ),
            "src/tapeout.lyk": (
                'from __future__ import laylark_0_2\nload("@pdk/pdk_tech.lyk", "FoundryPdk")\n'
                '@cell(name="full", tech=BaseTech)\ndef _FULL():\n    place(box((0, 0), (2, 2)), layer=layer(1, 0))\n'
                "@entry(tech=FoundryPdk, dbu=0.001, grid=0.005)\ndef full():\n    place(_FULL())\n"
            ),
        },
        file_deps=[
            {"file": "pdk_tech.lyk", "sha256": SHA_A},
            {"file": "layers.lyk", "sha256": SHA_B},
        ],
    )

    external_files_sanitize_and_purity = [
        {
            "id": "unselected-entry-private-gds-skipped",
            "scope": "complete-object",
            "valid": True,
            "target": lay_two_entries,
            "selected_entry": "pub.lyk:main",
            "objects": {lay_two_entries: lay_two_entries_f},
            "staged_gds": [],
            "section": "20.6",
            "note": "Complete Laylark 0.2 object (LocalPdk split into local_pdk.lyk with dbu/grid): pub.lyk uses no gds_file calls (and no aliasing), so assembling pub.lyk:main prunes priv.lyk's secret.gds on demand.",
        },
        {
            "id": "stop-aliased-gds-file-conservative-fallback",
            "scope": "static-snippet",
            "valid": False,
            "stops": "conservative-gds",
            "source_snippet": "from __future__ import laylark_0_2\nread_macro = gds_file\n",
            "declared_gds": {"macros/secret.gds": {"file": "secret.gds", "size": 1024}},
            "missing_local_files": ["secret.gds"],
            "section": "20.6",
            "note": "Partial static-assertion snippet: aliasing gds_file prevents static pruning and forces conservative staging and byte verification of every declared gds: entry.",
        },
        {
            "id": "stop-undeclared-gds-cross-root-isolation",
            "scope": "static-snippet",
            "valid": False,
            "stops": "undeclared-gds-shadow",
            "root_a_staged_gds": ["macro.gds"],
            "root_b_undeclared_literal_call": 'gds_file("macro.gds")',
            "present_in_root_b_src": False,
            "section": "20.6",
            "note": "Partial static-assertion scenario: Root B calls gds_file('macro.gds') neither present in Root B's caller directory nor declared in Root B's gds:; assembly blocks it from silently reading Root A's staged DIR/gds/macro.gds.",
        },
        {
            "id": "stop-single-source-gds-byte-mismatch",
            "scope": "assembly-fixture",
            "valid": False,
            "stops": "gds-fingerprint",
            "target": lay_two_entries,
            "selected_entry": "priv.lyk:tapeout",
            "objects": {lay_two_entries: lay_two_entries_f},
            "local_file_bytes": {"secret.gds": {"size": 1024, "sha256": SHA_B}},
            "section": "20.6",
            "note": "Even a single-source external GDS file must verify actual bytes against size, sha256 and md5.",
        },
        {
            "id": "stop-symlink-renamed-secondary-lyk",
            "scope": "assembly-fixture",
            "valid": False,
            "stops": "secondary-file-fingerprint",
            "target": lay_priv_sec,
            "objects": {lay_std: lay_std_f, lay_priv_sec: lay_priv_sec_f},
            "mount_dir_files": {
                "pdk_tech.lyk": {"load_request": "./layers-v2.lyk", "sha256": SHA_A},
                "layers-v2.lyk": {"symlink_to": "layers.lyk"},
                "layers.lyk": {"sha256": "0" * 64},
            },
            "section": "20.6",
            "note": "pdk_tech.lyk loads ./layers-v2.lyk which resolves via symlink to layers.lyk; post-symlink reverse matching hits dependencies.file 'layers.lyk' and catches the tampered SHA-256.",
        },
        {
            "id": "secondary-lyk-external-file-line-matching-bytes",
            "scope": "assembly-fixture",
            "valid": True,
            "target": lay_priv_sec,
            "objects": {lay_std: lay_std_f, lay_priv_sec: lay_priv_sec_f},
            "mount_dir_files": {
                "pdk_tech.lyk": {"load_request": "./layers.lyk", "sha256": SHA_A},
                "layers.lyk": {"sha256": SHA_B},
            },
            "external_file_line": {"layers.lyk": {"path": "/mirror/pdk/layers.lyk", "sha256": SHA_B}},
            "section": "20.6",
            "note": "When a local file line maps layers.lyk outside the mount root, assembly checks the actual loaded mount_dir/layers.lyk bytes AND verifies consistency with the file-line target.",
        },
        {
            "id": "stop-symlink-renamed-secondary-netlist",
            "scope": "static-snippet",
            "valid": False,
            "stops": "secondary-netlist-fingerprint",
            "primary_netlist": {"file": "top.sp", "includes": ["sub-v2.sp"]},
            "dependencies_file": [
                {"file": "top.sp", "sha256": SHA_A},
                {"file": "sub.sp", "sha256": SHA_B},
            ],
            "netlist_dir_files": {
                "top.sp": {"sha256": SHA_A},
                "sub-v2.sp": {"symlink_to": "sub.sp"},
                "sub.sp": {"sha256": "f" * 64},
            },
            "section": "20.6",
            "note": "Partial static-assertion scenario: dual-filename reverse matching applies equally to included files of external file netlists: sub-v2.sp -> sub.sp hits dependencies.file 'sub.sp' and stops on tampered bytes.",
        },
        {
            "id": "sanitize-retains-secondary-file-and-blocks-dangling-load",
            "scope": "assembly-fixture",
            "valid": True,
            "target": lay_priv_sec,
            "objects": {lay_std: lay_std_f, lay_priv_sec: lay_priv_sec_f},
            "sanitize_args": ["--redact-tech", "FoundryPdk", "--strip-entries", "tapeout.lyk"],
            "expected_uses_pdk": "external",
            "expected_retained_dependencies_file": ["layers.lyk"],
            "stops_if_pub_loads_stripped_tapeout": "dangling-load",
            "section": "20.3",
            "note": "toa-lay sanitize rewrites pdk to external, strips tapeout.lyk (verifying pub.lyk does not load it), and retains unreferenced secondary file layers.lyk by default for human confirmation.",
        },
        {
            "id": "stop-reassembly-unmanaged-file-and-written-excludes-self",
            "scope": "static-snippet",
            "valid": False,
            "stops": "unmanaged-search-dir-file",
            "previous_toa_run": {
                "toa": "run/1",
                "kind": "layout",
                "draft": False,
                "written": [
                    {"path": "eval-config.json", "sha256": SHA_A},
                    {"path": "gds/macros/secret.gds", "sha256": SHA_B},
                ],
            },
            "toa_run_excludes_self_from_written": True,
            "existing_dir_files": [
                "eval-config.json",
                "toa-run.json",
                "gds/macros/secret.gds",
                "gds/unmanaged_extra.gds",
                "user_notes.txt",
            ],
            "preserves_user_files": True,
            "section": "20.6",
            "note": "Partial static-assertion scenario: toa-run.json excludes itself from written; re-assembly into an existing directory refuses when unmanaged files or symlinks exist inside DIR/gds or DIR/netlists/nl-XXXX while leaving user_notes.txt untouched.",
        },
    ]

    return {
        "about": (
            "Adversarial conformance fixtures for the TOA 0.3 layout type `lay`: portable relative circuit assembly "
            "(20.7), overrides and waivers (20.6), full-source C3 versus techmap projection (20.3, 20.5), and external "
            "GDS, dual-filename symlink checks, sanitize and run-directory purity (20.3, 20.6). See README.md."
        ),
        "relative_assembly": relative_assembly,
        "overrides_and_waivers": overrides_and_waivers,
        "c3_and_projection": c3_and_projection,
        "external_files_sanitize_and_purity": external_files_sanitize_and_purity,
    }


def drafts_outside_places(data, places: list[dict], is_draft) -> list[str]:
    """JSON Pointers to values or mapping keys that are draft names outside `toaName` places (2.4)."""
    place_set = {(p["pointer"], p["at"]) for p in places}
    found: list[str] = []

    def walk(node, ptr: str):
        if isinstance(node, str):
            if is_draft(node) and (ptr, "value") not in place_set:
                found.append(ptr)
        elif isinstance(node, dict):
            for k, v in node.items():
                here = ptr + "/" + k.replace("~", "~0").replace("/", "~1")
                if is_draft(k) and (here, "key") not in place_set:
                    found.append(here)
                walk(v, here)
        elif isinstance(node, list):
            for idx, item in enumerate(node):
                walk(item, f"{ptr}/{idx}")

    walk(data, "")
    return sorted(found)


def _entry_initial_dialect(row: dict) -> str:
    """Initial netlist dialect of a relative_assembly entry file (Annex D.1, 20.7)."""
    fmt = row.get("format")
    if fmt in ("cdl", "spice", "spectre"):
        return fmt
    entry_name = (row.get("entry_name") or "").lower()
    if entry_name.endswith(".cdl"):
        return "cdl"
    if entry_name.endswith(".scs"):
        return "spectre"
    if entry_name.endswith((".sp", ".spi", ".spice", ".cir", ".inc", ".net")):
        return "spice"
    return "spice"


SIM_LANG_RE = re.compile(r"^\s*simulator\s+lang\s*=\s*(spice|spectre)\b", re.IGNORECASE)
SPECTRE_INC_RE = re.compile(r"^\s*include\s+", re.IGNORECASE)
SPICE_INC_RE = re.compile(r"^\s*\.include\s+", re.IGNORECASE)


def _strip_netlist_comment(line: str, lang: str) -> str:
    """Strip full-line and trailing netlist comments outside quotes for dialect checks."""
    stripped = line.lstrip()
    if not stripped:
        return ""
    if stripped.startswith("*") and not (lang == "cdl" and stripped.startswith("*.")):
        return ""
    in_single = False
    in_double = False
    for i, ch in enumerate(line):
        if ch == "'" and not in_double:
            in_single = not in_single
        elif ch == '"' and not in_single:
            in_double = not in_double
        elif not in_single and not in_double:
            if ch == "/" and line[i:i + 2] == "//":
                return line[:i].strip()
            if lang in ("spice", "cdl") and ch == ";":
                return line[:i].strip()
            if lang == "spice" and ch == "$" and i > 0 and line[i - 1].isspace():
                return line[:i].strip()
    return line.strip()


def check_entry_dialect(row: dict) -> list[str]:
    """Validate simulator lang switches and include/.include syntax in a relative_assembly entry."""
    cid = row.get("id", "<unknown>")
    cur_lang = _entry_initial_dialect(row)
    problems: list[str] = []
    for line in row["entry"].splitlines():
        code = _strip_netlist_comment(line, cur_lang)
        if not code:
            continue
        if m := SIM_LANG_RE.match(code):
            target = m.group(1).lower()
            if cur_lang == "cdl":
                problems.append(f"lay.json {cid}: simulator lang={target} emitted in cdl mode")
            else:
                cur_lang = target
        elif SPECTRE_INC_RE.match(code) and cur_lang != "spectre":
            problems.append(f"lay.json {cid}: Spectre 'include' emitted in {cur_lang} mode")
        elif SPICE_INC_RE.match(code) and cur_lang == "spectre":
            problems.append(f"lay.json {cid}: SPICE '.include' emitted in spectre mode")
    return problems


def check_lay(field_definitions: Path, field_validator) -> list[str]:
    """Verify every TOA object embedded in `lay.json` against 2.2 hashing, 3.2.3 YAML and 0.3 field definitions."""
    import yamlsub

    try:
        Sealing = field_validator(reading=False)
    except ImportError:
        Sealing = None

    doc = lay_doc()
    problems: list[str] = []
    VALID_SCOPES = {"complete-object", "static-check-object", "assembly-fixture", "static-snippet"}
    for group in ("relative_assembly", "overrides_and_waivers", "c3_and_projection", "external_files_sanitize_and_purity"):
        seen_ids = set()
        for row in doc[group]:
            cid = row["id"]
            if cid in seen_ids:
                problems.append(f"lay.json {group}: duplicate id {cid}")
            seen_ids.add(cid)
            if row.get("scope") not in VALID_SCOPES:
                problems.append(f"lay.json {group}/{cid}: invalid or missing scope {row.get('scope')!r}")
            if group == "relative_assembly" and "entry" in row:
                problems += check_entry_dialect(row)
            if group == "overrides_and_waivers" and "source_snippet" in row:
                snippet = row["source_snippet"]
                if "rule=" in snippet:
                    problems.append(f"lay.json {cid}: illegal waiver parameter 'rule=' in source_snippet")
            for obj_name, files in row.get("objects", {}).items():
                prefix, digest = obj_name.split("_")
                if _hash_files(files) != digest:
                    problems.append(f"lay.json {group}/{cid}: hash mismatch on {obj_name}")
                for rel, text in files.items():
                    if not rel.endswith(".yaml"):
                        continue
                    try:
                        data = yamlsub.load(text.encode("utf-8"))
                    except yamlsub.Broken as e:
                        problems.append(f"lay.json {group}/{cid} {obj_name}/{rel}: breaks 3.2.3: {e}")
                        continue
                    if Sealing is not None:
                        kind = "manifest" if rel == "toa.yaml" else prefix
                        schema = json.loads((field_definitions / f"{kind}.schema.json").read_bytes(), parse_float=Decimal)
                        for err in Sealing(schema).iter_errors(data):
                            problems.append(f"lay.json {group}/{cid} {obj_name}/{rel}: {err.message}")
            if group == "external_files_sanitize_and_purity" and "previous_toa_run" in row:
                written_paths = {w["path"] for w in row["previous_toa_run"]["written"]}
                if "toa-run.json" in written_paths:
                    problems.append(f"lay.json {cid}: toa-run.json must not list itself in written")
    return problems
