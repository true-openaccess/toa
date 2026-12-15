# TOA brand assets

The single source of truth is [brand.json](brand.json), generated and verified
by [scripts/brand/build.py](../scripts/brand/build.py) using the Python standard
library only (no browser or image library required).

## The mark

Four equal `20×20` squares sit on a `64×64` integer grid (`padding: 4`,
`gap: 16`), linked by four centred `8`-unit bridges (`wall: 4` on the hollow
top-right square). Together they form an open `O` depicting interconnected,
self-organising objects with no central hub:

- **Top-left node and left/top bridges** (`#0b5cad` light / `#6fadf7` dark):
  the primary TOA engineering blue (`--accent`).
- **Bottom-left and bottom-right nodes and bottom/right bridges** (`#1a2028`
  light / `#e6ebf0` dark): structural ink (`--ink`).
- **Top-right hollow square** (`#b85c0a` light / `#f0a050` dark): hash amber
  (`--hash`), marking sealed, tamper-evident content.
- **Gazettoa derivative**: adds a centred `8×8` amber index square inside the
  open ring, representing the optional read-only library browser.

Every coordinate of the canonical geometry is even, so `32×32`, `64×64`, and
all larger power-of-two exports align cleanly to integer pixels; smaller
exports use exact analytic rectangle coverage and 8× supersampled rounded icon
corners. All assets inherit the repository's default licence (`MIT` in
[REUSE.toml](../REUSE.toml)).

## Files

| File | Use |
| --- | --- |
| `brand.json` | Canonical geometry, palette, and export list |
| `toa-logo.svg`, `toa-logo-dark.svg` | Transparent TOA mark for light and dark backgrounds |
| `toa-logo-mono.svg`, `toa-logo-mono-dark.svg` | Single-colour TOA mark (`#1a2028` / `#e6ebf0`) |
| `toa-icon.svg` | `1024×1024` dark mark on `#132033` rounded square (`rx=180`, 60% circle-safe mark extent) |
| `toa-logo-{16..1024}.png` | Transparent square PNGs (light palette) |
| `toa-logo-white-{16..1024}.png` | Square PNGs on solid white (`#ffffff`) |
| `toa-icon-{16,24,32,180,256,512,1024}.png` | Dark rounded-square icon PNGs (suitable for GitHub/org avatars) |
| `gazettoa-logo*.svg`, `gazettoa-icon.svg` | Matching Gazettoa derivative SVGs |
| `gazettoa-logo-{16..512}.png`, `gazettoa-icon-{180,512}.png` | Matching Gazettoa derivative PNGs |
| `library/` | Self-hosted TOA 0.2 four-object brand release (below) |

Running the generator also updates the favicon copies in
`site/src/assets/{favicon.svg,favicon-32.png,apple-touch-icon.png}` and, when
run inside the `toa-dev` workspace where `../gaze/` is present, the matching
Gazettoa copies in `../gaze/web/assets/`. Both release repositories keep their
own copies with no runtime cross-repository link.

Inline navigation marks in `site/src/*.html` (28 px) and `gaze/web/index.html`
(22 px) use `var(--accent)`, `currentColor`, and `var(--hash)` so theme
switching works without extra requests.

## Self-hosted TOA 0.2 brand library

[library/](library/) holds four sealed TOA 0.2 objects mirroring the four
squares of the mark itself:

- Bottom-left: `doc_a903978231af1680862a3cde54ffe5529d3d0110` — canonical
  geometry and palette specification (`brand.json`)
- Top-left: `doc_83d5fd00b2053f47cc3d4c29177afcc095b3a7c8` — official TOA mark
  SVG (light and dark, with SHA-256 digests)
- Bottom-right: `doc_001d35d4625e7b123f4ce0623a75aa4eeb35604c` — official
  Gazettoa derivative mark SVG
- Top-right: `lib_f8e5ba761292559d0eb3fc9b1d9175513e6e5f4e` — frozen `lib`
  release bundling the three `doc` objects

`library/.gitattributes` sets `* -text` so the hashed object bytes stay
identical across platforms.

## Regeneration and checks

From the root of `toa/`:

```sh
python scripts/brand/build.py
python scripts/brand/build.py --check
```

Pass `--toa-only` when checking a standalone checkout of `true-openaccess/toa`
without a sibling `gaze/` directory. To verify the self-hosted brand objects
with `toa`:

```sh
toa check --types brand/library
toa verify --types --no-workspace brand/library
```
