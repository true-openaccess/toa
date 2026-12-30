"""Package the official TOA mark for web and desktop without changing brand/."""
import json
import struct
import sys
from pathlib import Path

APPS = Path(__file__).resolve().parent
BRAND = APPS.parent / "brand"
UI = APPS / "viewer-ui"
ICONS = APPS / "desktop/icons"
sys.path.insert(0, str(APPS.parent / "scripts/brand"))
from build import render_png

spec = json.loads((BRAND / "brand.json").read_bytes())


def icon(size):
    original = BRAND / f"toa-icon-{size}.png"
    if original.exists():
        return original.read_bytes()
    return render_png(spec, size, "dark", False, bg_hex=spec["icon"]["background"],
                      rounded=True, framed_ratio=spec["icon"]["mark_ratio"])


def ico(sizes):
    directory = struct.pack("<HHH", 0, 1, len(sizes))
    payload = bytearray()
    for size in sizes:
        data = icon(size)
        offset = 6 + 16 * len(sizes) + len(payload)
        directory += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
        payload.extend(data)
    return directory + payload


def icns():
    blocks = bytearray()
    for tag, size in [(b"ic07", 128), (b"ic08", 256), (b"ic09", 512), (b"ic10", 1024)]:
        png = icon(size)
        blocks.extend(struct.pack(">4sI", tag, len(png) + 8))
        blocks.extend(png)
    return struct.pack(">4sI", b"icns", len(blocks) + 8) + blocks


for name in ["toa-logo.svg", "toa-logo-dark.svg"]:
    (UI / name).write_bytes((BRAND / name).read_bytes())
(UI / "favicon.svg").write_bytes((BRAND / "toa-icon.svg").read_bytes())
(UI / "favicon-32.png").write_bytes(icon(32))
(UI / "apple-touch-icon.png").write_bytes(icon(180))
for name, size in [("32x32", 32), ("128x128", 128), ("128x128@2x", 256), ("icon", 512)]:
    (ICONS / f"{name}.png").write_bytes(icon(size))
(ICONS / "icon.ico").write_bytes(ico([16, 24, 32, 48, 256]))
(ICONS / "icon.icns").write_bytes(icns())
