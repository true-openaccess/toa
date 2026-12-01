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
        broken = {"pattern": "^[]a&&b]$"}
        for keyword, children in (
            ("$defs", {"name": broken}),
            ("properties", {"name": broken}),
            ("patternProperties", {"^a$": broken}),
            ("additionalProperties", broken),
            ("propertyNames", broken),
            ("prefixItems", [broken]),
            ("items", broken),
            ("contains", broken),
            ("allOf", [broken]),
            ("anyOf", [broken]),
            ("oneOf", [broken]),
            ("not", broken),
            ("if", broken),
            ("then", broken),
            ("else", broken),
        ):
            with self.subTest(keyword=keyword):
                self.assertEqual(len(pattern_problems({keyword: children}, "test")), 1)
        literal = {"patternProperties": 1, "properties": {"x": broken}}
        self.assertEqual(pattern_problems({"const": literal, "enum": [literal]}, "test"), [])
