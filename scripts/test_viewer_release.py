import hashlib
from pathlib import Path
import tempfile
import unittest

import viewer_release as release


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.apps = self.root / "apps"
        self.notes = self.apps / "desktop/release-notes/1.2.3.md"
        self.files = {
            "desktop/Cargo.toml": '[package]\nversion = "1.2.3"\n',
            "local/Cargo.toml": '[package]\nversion = "1.2.3"\n',
            "desktop/tauri.conf.json": '{"version":"1.2.3"}',
            "viewer-ui/app.js": 'const VIEWER_VERSION = "1.2.3"\n',
            "desktop/release-notes/1.2.3.md": "# TOA Viewer 1.2.3\n\nNotes\n",
        }
        for name, content in self.files.items():
            path = self.apps / name
            path.parent.mkdir(exist_ok=True, parents=True)
            path.write_bytes(content.encode())

    def test_all_versions_must_agree(self):
        self.assertEqual(release.validate(self.root, "viewer-v1.2.3", True), "1.2.3")
        for name, content in self.files.items():
            with self.subTest(name=name):
                path = self.apps / name
                path.write_bytes(content.replace("1.2.3", "1.2.4").encode())
                with self.assertRaises(ValueError):
                    release.validate(self.root, require_notes=True)
                path.write_bytes(content.encode())

    def test_tag_and_optional_notes(self):
        for tag in ["v1.2.3", "viewer-v1.2.4", "viewer-v1.2.3-rc1", ""]:
            with self.assertRaises(ValueError):
                release.validate(self.root, tag)
        self.notes.unlink()
        self.assertEqual(release.validate(self.root), "1.2.3")
        with self.assertRaises(ValueError):
            release.validate(self.root, require_notes=True)

    def test_sums_are_sorted_and_repeatable(self):
        with self.assertRaises(ValueError):
            release.sums(self.root)
        for name in ["z", "A"]:
            (self.root / name).write_bytes(name.encode())
        for _ in range(2):
            release.sums(self.root)
            expected = "".join(f"{hashlib.sha256(n.encode()).hexdigest()}  {n}\n" for n in "Az")
            self.assertEqual((self.root / "SHA256SUMS.txt").read_bytes(), expected.encode())
