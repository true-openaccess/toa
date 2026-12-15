# TOA Brand Geometry and Palette Specification

This document records the single canonical source (`brand/brand.json`) for the
official TOA (True-OpenAccess) mark and its Gazettoa browser derivative.

The mark places four equal `20x20` squares on a `64x64` integer grid linked by
four centered `8`-unit bridges (`padding: 4`, `gap: 16`, top-right hollow square
wall `4`). It forms an open `O` representing four interconnected, self-organising
objects with no central hub. Gazettoa adds a centered `8x8` amber index square.

```json
{
  "schema": "toa-brand/1",
  "name": "TOA",
  "full_name": "True-OpenAccess",
  "browser_name": "Gazettoa",
  "license": "MIT",
  "grid": {
    "size": 64,
    "padding": 4,
    "node": 20,
    "gap": 16,
    "bridge": 8,
    "ring_wall": 4,
    "index_dot": 8
  },
  "paths": {
    "primary": "M4 4H24V10H40V18H24V24H18V40H10V24H4Z",
    "ink": "M4 40H24V46H40V40H46V24H54V40H60V60H40V54H24V60H4Z",
    "seal": "M40 4H60V24H40ZM44 8V20H56V8Z",
    "index": {
      "x": 28,
      "y": 28,
      "width": 8,
      "height": 8
    }
  },
  "palette": {
    "light": {
      "primary": "#0b5cad",
      "ink": "#1a2028",
      "seal": "#b85c0a"
    },
    "dark": {
      "primary": "#6fadf7",
      "ink": "#e6ebf0",
      "seal": "#f0a050"
    },
    "mono": {
      "primary": "#1a2028",
      "ink": "#1a2028",
      "seal": "#1a2028"
    },
    "mono_dark": {
      "primary": "#e6ebf0",
      "ink": "#e6ebf0",
      "seal": "#e6ebf0"
    },
    "css": {
      "primary": "var(--accent)",
      "ink": "currentColor",
      "seal": "var(--hash)"
    }
  },
  "icon": {
    "canvas": 1024,
    "radius": 180,
    "background": "#132033",
    "mark_ratio": 0.6
  },
  "exports": {
    "toa_png_sizes": [
      16,
      24,
      32,
      48,
      64,
      128,
      256,
      512,
      1024
    ],
    "toa_icon_sizes": [
      16,
      24,
      32,
      180,
      256,
      512,
      1024
    ],
    "gazettoa_png_sizes": [
      16,
      24,
      32,
      48,
      64,
      128,
      256,
      512
    ],
    "gazettoa_icon_sizes": [
      180,
      512
    ]
  },
  "library": {
    "git_url": "https://github.com/true-openaccess/toa.git",
    "path_prefix": "brand/library"
  }
}
```
