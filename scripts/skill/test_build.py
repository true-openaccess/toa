"""Unit tests for scripts/skill/build.py."""

from __future__ import annotations

import importlib.util
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

BUILD_PATH = Path(__file__).resolve().parent / "build.py"
SPEC = importlib.util.spec_from_file_location("toa_skill_build", BUILD_PATH)
assert SPEC and SPEC.loader
MOD = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = MOD
SPEC.loader.exec_module(MOD)


class FrontMatterTests(unittest.TestCase):
    def test_parses_scalars_and_metadata(self):
        text = (
            "---\n"
            "name: toa\n"
            "description: Work with TOA 0.2 objects.\n"
            "license: See LICENSE.md\n"
            "compatibility: Bundles toa 0.2.0.\n"
            "metadata:\n"
            '  version: "0.2.0"\n'
            '  standard: "0.2"\n'
            "---\n"
            "# Body\n"
        )
        fields, body = MOD.parse_front_matter(text)
        self.assertEqual(fields["name"], "toa")
        self.assertEqual(fields["metadata"], {"version": "0.2.0", "standard": "0.2"})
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
                    '  standard: "0.2"\n'
                    "---\n"
                    "# Body\n"
                ).encode("utf-8")
            )
            errs = MOD.check_manifest(root, expected_version="0.2.0")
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
            "compatibility: Uses toa 0.2.0. Optional: rnl.\n"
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
                "description: Work with TOA 0.2 objects.\r\n"
                "license: MIT\r\n"
                "compatibility: Bundles toa 0.2.0.\r\n"
                "metadata:\r\n"
                '  version: "0.2.0"\r\n'
                '  standard: "0.2"\r\n'
                "---\r\n"
                "# Body\r\n"
            ).encode("utf-8")
            (root / "SKILL.md").write_bytes(crlf_skill)
            errs = MOD.check_manifest(root, expected_version="0.2.0")
            self.assertEqual(len(errs), 1)
            self.assertIn("CRLF", errs[0])
            self.assertIn(".gitattributes", errs[0])


class PackagingTests(unittest.TestCase):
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
