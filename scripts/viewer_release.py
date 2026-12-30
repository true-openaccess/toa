"""Check the independent Viewer release and write portable SHA-256 manifests."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import tomllib

ROOT = Path(__file__).resolve().parents[1]


def validate(root, tag=None, require_notes=False):
    apps = root / "apps"
    desktop = apps / "desktop"
    version = tomllib.loads((desktop / "Cargo.toml").read_text("utf-8"))["package"]["version"]
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", version):
        raise ValueError("expected a numeric X.Y.Z Viewer version")
    ui = (apps / "viewer-ui/app.js").read_text("utf-8")
    versions = {
        "desktop/tauri.conf.json": json.loads((desktop / "tauri.conf.json").read_bytes())["version"],
        "local/Cargo.toml": tomllib.loads((apps / "local/Cargo.toml").read_text("utf-8"))["package"]["version"],
        "viewer-ui/app.js": re.findall(r'^const VIEWER_VERSION = "([^"]+)"$', ui, re.M),
    }
    for name, value in versions.items():
        if value != ([version] if isinstance(value, list) else version):
            raise ValueError(f"{name} must specify Viewer {version}")
    if tag is not None and tag != f"viewer-v{version}":
        raise ValueError(f"expected viewer-v{version}, got {tag!r}")
    notes = desktop / "release-notes" / f"{version}.md"
    if require_notes or notes.exists():
        if not notes.is_file() or not notes.read_text("utf-8").startswith(f"# TOA Viewer {version}\n"):
            raise ValueError(f"missing or mismatched release notes in {notes}")
    return version


def sums(directory):
    output = directory / "SHA256SUMS.txt"
    lines = []
    for path in sorted(directory.iterdir(), key=lambda p: p.name):
        if path == output or not path.is_file():
            continue
        with path.open("rb") as file:
            digest = hashlib.file_digest(file, "sha256").hexdigest()
        lines.append(f"{digest}  {path.name}\n")
    if not lines:
        raise ValueError("no files to checksum")
    output.write_bytes("".join(lines).encode("utf-8"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    check = commands.add_parser("validate")
    check.add_argument("--tag")
    check.add_argument("--require-notes", action="store_true")
    commands.add_parser("sums").add_argument("directory", type=Path)
    args = parser.parse_args()
    try:
        if args.command == "validate":
            print(validate(ROOT, args.tag, args.require_notes))
        else:
            sums(args.directory)
    except (ValueError, OSError, KeyError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
