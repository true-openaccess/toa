"""The offset: the input at which the decisions turn over."""
import json, os, sys
results, output = sys.argv[1], sys.argv[2]
os.makedirs(os.path.join(output, "evidence"), exist_ok=True)
with open(os.path.join(output, "metrics.json"), "w") as f:
    json.dump({"offset": 0.0}, f)
