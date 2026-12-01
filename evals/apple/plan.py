#!/usr/bin/env python3
"""Reads evals/apple/plan.json and prints the job matrices as GITHUB_OUTPUT lines."""
import json, os
d = os.path.dirname(os.path.abspath(__file__))
p = json.load(open(os.path.join(d, "plan.json")))
print("probe=" + json.dumps(p.get("probe", [])))
print("mac=" + json.dumps(p.get("mac", [])))
print("ios=" + json.dumps(p.get("ios", [])))
print("par=" + str(int(p.get("par", 2))))
