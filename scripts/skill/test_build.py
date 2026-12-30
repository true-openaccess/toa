"""Unit tests for scripts/skill/build.py."""

from __future__ import annotations

import importlib.util
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile
from pathlib import Path

BUILD_PATH = Path(__file__).resolve().parent / "build.py"
SPEC = importlib.util.spec_from_file_location("toa_skill_build", BUILD_PATH)
assert SPEC and SPEC.loader
MOD = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = MOD
SPEC.loader.exec_module(MOD)


class LayoutTests(unittest.TestCase):
    def test_layout_is_the_ninth_standard_type(self):
        self.assertEqual(MOD.STANDARD, "0.3")
        self.assertEqual(len(MOD.STANDARD_TYPES), 9)
        self.assertEqual(MOD.ALL_BINS, ("toa", "toa-adp", "toa-ckt", "toa-doc", "toa-evd",
                                       "toa-ifc", "toa-lay", "toa-lib", "toa-tbn", "toa-tpl"))
        text = MOD.generate_formats_md()
        self.assertLess(text.index("### `lib`"), text.index("### `lay`"))
        self.assertIn("spec/0.3/types/lay.schema.json", text)
        self.assertNotIn("unreleased", text)

    def test_gds_source_requires_exactly_one_alternative(self):
        line = next(line for line in MOD.generate_formats_md().splitlines() if "`kind: gds`" in line)
        self.assertIn("required: `kind`, exactly one of (`path`) or (`file`, `size`)", line)
        self.assertEqual(line.split("optional: ")[1], "`md5`, `tops`, `process`")

    def test_layout_help_follows_library_help(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name in MOD.ALL_BINS:
                (Path(tmp) / name).touch()
            with patch.object(MOD, "toa_version_info", return_value={"version": "0.3.0", "toa": "0.3"}), \
                    patch.object(MOD, "run_cmd") as run:
                run.return_value.returncode = 0
                run.return_value.stdout = "sample help"
                text = MOD.generate_commands_md(Path(tmp) / "toa")
            heading = "### `toa-lay` — Layout (chapter 20)"
            self.assertLess(text.index("### `toa-lib`"), text.index(heading))
            run.assert_called_with([str(Path(tmp) / "toa-lay"), "--help"])


class FrontMatterTests(unittest.TestCase):
    def test_parses_scalars_and_metadata(self):
        text = (
            "---\n"
            "name: toa\n"
            "description: Work with TOA 0.3 objects.\n"
            "license: See LICENSE.md\n"
            "compatibility: Bundles toa 0.3.0.\n"
            "metadata:\n"
            '  version: "0.3.0"\n'
            '  standard: "0.3"\n'
            "---\n"
            "# Body\n"
        )
        fields, body = MOD.parse_front_matter(text)
        self.assertEqual(fields["name"], "toa")
        self.assertEqual(fields["metadata"], {"version": "0.3.0", "standard": "0.3"})
        self.assertIn("# Body", body)

    def test_manifest_catches_version_mismatch_and_unknown_key(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "SKILL.md").write_bytes(
                (
                    "---\n"
                    "name: toa\n"
                    "description: Short.\n"
                    "license: MIT\n"
                    "compatibility: Uses toa 0.1.0.\n"
                    "extra: nope\n"
                    "metadata:\n"
                    '  version: "0.1.0"\n'
                    '  standard: "0.3"\n'
                    "---\n"
                    "# Body\n"
                ).encode("utf-8")
            )
            errs = MOD.check_manifest(root, expected_version="0.3.0")
            joined = "\n".join(errs)
            self.assertIn("extra", joined)
            self.assertIn("metadata.version", joined)
            self.assertIn("compatibility does not mention version", joined)

    def test_rejects_unquoted_colon_space_in_frontmatter(self):
        bad = (
            "---\n"
            "name: toa\n"
            "description: Short.\n"
            "license: MIT\n"
            "compatibility: Uses toa 0.3.0. Optional: rnl.\n"
            "---\n"
            "# Body\n"
        )
        with self.assertRaises(MOD.Failed):
            MOD.parse_front_matter(bad)

    def test_manifest_reports_crlf_clearly_without_frontmatter_crash(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            crlf_skill = (
                "---\r\n"
                "name: toa\r\n"
                "description: Work with TOA 0.3 objects.\r\n"
                "license: MIT\r\n"
                "compatibility: Bundles toa 0.3.0.\r\n"
                "metadata:\r\n"
                '  version: "0.3.0"\r\n'
                '  standard: "0.3"\r\n'
                "---\r\n"
                "# Body\r\n"
            ).encode("utf-8")
            (root / "SKILL.md").write_bytes(crlf_skill)
            errs = MOD.check_manifest(root, expected_version="0.3.0")
            self.assertEqual(len(errs), 1)
            self.assertIn("CRLF", errs[0])
            self.assertIn(".gitattributes", errs[0])


class PackagingTests(unittest.TestCase):
    def test_scripts_are_allowed_and_must_be_linked(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "scripts").mkdir()
            (root / "scripts/demo.mjs").write_bytes(b"// test\n")
            (root / "LICENSE.md").touch()
            manifest = root / "SKILL.md"
            manifest.write_bytes(b"[License](LICENSE.md)\n")
            self.assertEqual(MOD.check_links(root), ["SKILL.md does not link scripts/demo.mjs"])
            manifest.write_bytes(b"[License](LICENSE.md)\n[Run](scripts/demo.mjs)\n")
            self.assertEqual(MOD.check_links(root), [])
            with patch.object(MOD, "skill_files", return_value=["scripts/demo.mjs", "other/demo.mjs"]):
                self.assertEqual(len(MOD.check_no_extra_files()), 1)
                self.assertIn("other/demo.mjs", MOD.check_no_extra_files()[0])

    def test_site_exports_helper(self):
        with tempfile.TemporaryDirectory() as tmp:
            MOD.build_site(Path(tmp))
            helper = Path(tmp) / "skill/toa/scripts/viewer.mjs"
            self.assertEqual(helper.read_bytes(), (MOD.SKILL / "scripts/viewer.mjs").read_bytes())
            if sys.platform != "win32":
                self.assertTrue(helper.stat().st_mode & 0o111)

    def test_package_rejects_crlf_skill_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            skill = t / "skill"
            skill.mkdir()
            (skill / "SKILL.md").write_bytes(b"---\r\nname: toa\r\n---\r\n# Body\r\n")
            bin_dir = t / "bin"
            bin_dir.mkdir()
            for name in MOD.ALL_BINS:
                (bin_dir / f"{name}.exe").write_bytes(b"MZ")
            with self.assertRaises(MOD.Failed) as ctx:
                MOD.package_zip(
                    t / "out.zip",
                    bin_dir,
                    "x86_64-pc-windows-msvc",
                    None,
                    allow_missing_third_party=True,
                    skill_root=skill,
                )
            self.assertIn("CRLF", str(ctx.exception))
    def test_unix_zip_sets_executable_bits_and_detects_hash_mismatch(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            bin_dir = t / "bin"
            bin_dir.mkdir()
            for name in MOD.ALL_BINS:
                (bin_dir / name).write_bytes(f"#!/bin/sh\necho {name}\n".encode("utf-8"))
            tp = t / "THIRD-PARTY-LICENSES.txt"
            tp.write_bytes(b"Licences used:\n")
            archive = t / "toa-skill-x86_64-unknown-linux-musl.zip"

            MOD.package_zip(archive, bin_dir, "x86_64-unknown-linux-musl", tp)
            errs = MOD.verify_package(archive, bin_dir, "x86_64-unknown-linux-musl", run_examples=False)
            self.assertEqual(errs, [])

            # Verify Unix executable bits in zip metadata.
            with zipfile.ZipFile(archive, "r") as zf:
                self.assertTrue((zf.getinfo("toa/scripts/viewer.mjs").external_attr >> 16) & 0o111)
                info = zf.getinfo("toa/bin/toa")
                self.assertEqual(info.create_system, 3)
                self.assertEqual((info.external_attr >> 16) & 0o777, 0o755)
                md_info = zf.getinfo("toa/SKILL.md")
                self.assertEqual((md_info.external_attr >> 16) & 0o777, 0o644)

            # Mutating a source binary must fail SHA-256 parity check.
            (bin_dir / "toa").write_bytes(b"tampered")
            errs = MOD.verify_package(archive, bin_dir, "x86_64-unknown-linux-musl", run_examples=False)
            self.assertTrue(any("SHA-256" in e for e in errs), errs)


if __name__ == "__main__":
    unittest.main()
