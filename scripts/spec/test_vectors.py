import json
from pathlib import Path
import shutil
import sys
import tempfile
import unittest

from vectors import check_patterns, pattern_problems
from vectors_03 import check_entry_dialect


class FieldPatternTest(unittest.TestCase):
    def test_pattern_and_pattern_properties(self):
        root = Path(tempfile.mkdtemp(prefix="toa-pattern-vectors-"))
        try:
            schema = root / "example.schema.json"
            for keyword in ("pattern", "patternProperties"):
                for pattern, valid in (
                    (r"^\bword$", False),
                    (r"^\p{L}+$", False),
                    (r"^foo\$", False),
                    (r"^foo\\$", True),
                    (r"^\\p$", True),
                ):
                    value = pattern if keyword == "pattern" else {pattern: {}}
                    schema.write_bytes(json.dumps({keyword: value}).encode("utf-8"))
                    self.assertEqual(not check_patterns(root), valid, f"{keyword}: {pattern!r}")
        except BaseException:
            print(f"Test scratch retained at {root}", file=sys.stderr)
            raise
        else:
            shutil.rmtree(root)

    def test_schema_children_and_literal_data(self):
        broken = {"pattern": "^.$"}
        valid = {"pattern": "^[a-z]+$"}
        for keyword, bad_children, good_children in (
            ("$defs", {"name": broken}, {"name": valid}),
            ("properties", {"name": broken}, {"name": valid}),
            ("patternProperties", {"^a$": broken}, {"^a$": valid}),
            ("dependentSchemas", {"x": broken}, {"x": valid}),
            ("additionalProperties", broken, valid),
            ("propertyNames", broken, valid),
            ("prefixItems", [broken], [valid]),
            ("items", broken, valid),
            ("contains", broken, valid),
            ("allOf", [broken], [valid]),
            ("anyOf", [broken], [valid]),
            ("oneOf", [broken], [valid]),
            ("not", broken, valid),
            ("if", broken, valid),
            ("then", broken, valid),
            ("else", broken, valid),
            ("unevaluatedItems", broken, valid),
            ("unevaluatedProperties", broken, valid),
            ("contentSchema", broken, valid),
        ):
            with self.subTest(keyword=keyword):
                self.assertEqual(len(pattern_problems({keyword: bad_children}, "test")), 1)
                self.assertEqual(pattern_problems({keyword: good_children}, "test"), [])
        self.assertEqual(
            len(pattern_problems({"properties": {"x": {"$defs": {"bad": broken}}}}, "test")),
            1,
        )
        self.assertEqual(
            pattern_problems({"properties": {"x": {"$defs": {"ok": valid}}}}, "test"),
            [],
        )
        literal = {"patternProperties": 1, "properties": {"x": broken}, "dependentSchemas": {"x": broken}}
        self.assertEqual(pattern_problems({"const": literal, "enum": [literal]}, "test"), [])


class EntryDialectCheckTest(unittest.TestCase):
    def test_initial_dialect_and_include_keywords(self):
        for entry_name in ("input.sp", "input.cir", "input.spice"):
            row = {"id": entry_name, "entry_name": entry_name, "entry": '.include "src/ckt-a/top.sp"\n'}
            self.assertEqual(check_entry_dialect(row), [], entry_name)
        bad_spice = {"id": "bad-sp", "entry_name": "input.sp", "entry": 'include "src/ckt-a/top.sp"\n'}
        self.assertEqual(len(check_entry_dialect(bad_spice)), 1)
        ok_spectre = {"id": "ok-scs", "entry_name": "input.scs", "entry": 'include "src/ckt-a/top.scs"\n'}
        self.assertEqual(check_entry_dialect(ok_spectre), [])
        bad_spectre = {"id": "bad-scs", "entry_name": "input.scs", "entry": '.include "src/ckt-a/top.sp"\n'}
        self.assertEqual(len(check_entry_dialect(bad_spectre)), 1)

    def test_cdl_rejects_simulator_lang_variants(self):
        for variant in (
            "SIMULATOR LANG=SPECTRE",
            "simulator lang=spice  ",
            "simulator lang=spice ; comment",
            "simulator lang=spectre // comment",
            "  Simulator   Lang = Spice  $ trailing",
        ):
            with self.subTest(variant=variant):
                row = {
                    "id": "cdl-bad",
                    "format": "cdl",
                    "entry_name": "input.cdl",
                    "entry": f'* header\n{variant}\n.include "src/ckt-a/top.cdl"\n',
                }
                problems = check_entry_dialect(row)
                self.assertEqual(len(problems), 1, f"{variant!r} -> {problems}")
        ok_comment = {
            "id": "cdl-comment",
            "format": "cdl",
            "entry_name": "input.cdl",
            "entry": '* simulator lang=spectre\n.include "src/ckt-a/top.cdl"\n',
        }
        self.assertEqual(check_entry_dialect(ok_comment), [])

    def test_mixed_switch_variants(self):
        row = {
            "id": "mixed",
            "entry_name": "input.scs",
            "entry": (
                "  SIMULATOR  LANG = SPICE ; switch to spice\n"
                '.INCLUDE "src/ckt-a/sub.sp"\n'
                "simulator lang=spectre // back to spectre\n"
                'include "src/ckt-b/top.scs"\n'
            ),
        }
        self.assertEqual(check_entry_dialect(row), [])
