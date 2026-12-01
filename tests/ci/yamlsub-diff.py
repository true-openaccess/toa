#!/usr/bin/env python3
"""Read texts with scripts/spec/yamlsub.py, for the difference test in tests/vectors.rs.

    python3 -I yamlsub-diff.py <directory of yamlsub.py>  < texts  > readings

Each line of input is one text, in hexadecimal. Each line of output is a JSON object: {"ok": true,
"v": value} with the value read, or {"ok": false, "why": message}. Values are written so that both
sides compare them exactly: an integer as {"i": digits}, a floating-point number as {"f": its 64
bits as a decimal integer, or "nan"}, a string as {"s": text}, a mapping as {"m": [[key, value],
...]} in the order written, a list as a list, null and booleans as themselves.
"""
import json
import math
import struct
import sys

sys.path.insert(0, sys.argv[1])
from yamlsub import Broken, load  # noqa: E402


def canon(v):
    if v is None or isinstance(v, bool):
        return v
    if isinstance(v, int):
        return {"i": str(v)}
    if isinstance(v, float):
        return {"f": "nan" if math.isnan(v) else str(struct.unpack("<Q", struct.pack("<d", v))[0])}
    if isinstance(v, str):
        return {"s": v}
    if isinstance(v, list):
        return [canon(x) for x in v]
    if isinstance(v, dict):
        return {"m": [[k, canon(x)] for k, x in v.items()]}
    raise TypeError(type(v).__name__)


for line in sys.stdin:
    data = bytes.fromhex(line.strip())
    try:
        out = {"ok": True, "v": canon(load(data))}
    except Broken as e:
        out = {"ok": False, "why": str(e)}
    except Exception as e:  # a fault of the reader itself: said, so the test shows it
        out = {"ok": False, "why": f"yamlsub.py failed: {type(e).__name__}: {e}", "fault": True}
    sys.stdout.write(json.dumps(out) + "\n")
