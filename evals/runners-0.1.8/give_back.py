#!/usr/bin/env python3
"""Writes give-back.md from records/give-back/<with|without>/<runner>-<plan>/memory_<plan>.json (python3 evals/runners-0.1.8/give_back.py).

`with`: the host as the branch builds it (it gives freed memory back to the system when the models are let go: malloc_trim on Linux/glibc,
malloc_zone_pressure_relief on macOS). `without`: the same commit built without that call (bench.yml's `without_give_back`)."""
import json, os

HERE = os.path.dirname(os.path.abspath(__file__))
G = os.path.join(HERE, "records", "give-back")


def mem(d, plan):
    p = os.path.join(d, "memory_%s.json" % plan)
    return json.load(open(p))[plan] if os.path.exists(p) else None


def cell(m, key, extra_key):
    a, e = m[key], m[extra_key]["host"] if key == "host_loaded" else m[extra_key]
    if a is None:
        return "—"
    s = "%.0f own, %.0f mapped" % tuple(a) if a[1] is not None else "%.0f resident" % a[0]
    if e and "footprint" in e:
        s += "; **footprint %.0f**" % e["footprint"]
    return s


L = ["# The memory given back when the models are let go (the host of this branch)\n"]
w = L.append
w("Host of commit `aa75234` (version 0.1.8), built on each runner in release mode by `bench.yml` (`source=build`), models let go after 6 s idle (the memory run of `bench_host.py`: 30 texts typed, then wait). "
  "**with**: as the branch builds it, the host gives freed memory back to the system when the models are let go (glibc `malloc_trim(0)`, as 0.1.7 did on Linux; on macOS the new `malloc_zone_pressure_relief(NULL, 0)`). "
  "**without**: the same commit with that call removed (`without_give_back=yes`; the workflow deletes the call before building). MB. "
  "Linux: own (`RssAnon`) and mapped (`RssFile`). macOS: resident size, and the **physical footprint** (`proc_pid_rusage`'s `ri_phys_footprint`, which `vmmap -summary`'s \"Physical footprint\" matched in every record), which is the number of Activity Monitor's Memory column.\n")
w("| runner | setup | host | models loaded | models let go |")
w("|---|---|---|---|---|")
for rn in ("macos-15", "ubuntu-24.04"):
    for plan in ("small", "both"):
        for side in ("without", "with"):
            m = mem(os.path.join(G, side, "%s-%s" % (rn, plan)), plan)
            if not m:
                continue
            w("| %s | %s | %s | %s | %s |" % (rn, {"small": "small model alone", "both": "both models"}[plan], side, cell(m, "host_loaded", "extra_mb"), cell(m, "host_unloaded", "host_unloaded_extra_mb")))
w("")
out = os.path.join(HERE, "give-back.md")
txt = "\n".join(L)
tail = os.path.join(HERE, "give-back-notes.md")
if os.path.exists(tail):
    txt += "\n" + open(tail, encoding="utf-8").read()
open(out, "w", encoding="utf-8").write(txt)
print("give-back.md written")
