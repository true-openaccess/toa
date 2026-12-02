import json
from pathlib import Path
import shutil
import sys
import tempfile
import unittest

from vectors import check_patterns, pattern_problems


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
