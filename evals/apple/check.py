#!/usr/bin/env python3
"""Checks a record file against evals/SPEC.md: check.py RUNS.jsonl [more files] [--texts evals/data/texts.jsonl]

For every text of the set: present, or an {"id","error"} line; n runs 0 .. len-1 once each; s is a list of strings that are not
copies of the typed word; no state twice; no id that is not in the set. Texts of a language that the header says was left out are listed.
Exit code 1 when a check fails."""
import argparse, collections, json, os, re, sys

HEADER = ["system", "version", "device", "os", "settings", "date", "auto_space", "wait_ms", "notes"]


def check(path, texts):
    rows = [json.loads(l) for l in open(path, encoding="utf-8") if l.strip()]
    bad = []
    if not rows:
        return ["empty file"], {}
    h = rows[0]
    bad += [f"header lacks {k}" for k in HEADER if k not in h]
    states = collections.defaultdict(dict)
    errors = {}
    for r in rows[1:]:
        if "error" in r:
            errors[r["id"]] = r["error"]
        elif r.get("id") not in texts:
            bad.append(f"unknown id {r.get('id')}")
        else:
            n = r.get("n")
            if n in states[r["id"]]:
                bad.append(f"{r['id']}: state {n} twice")
            states[r["id"]][n] = r
            if not (isinstance(r.get("s"), list) and all(isinstance(x, str) and x for x in r["s"])):
                bad.append(f"{r['id']} n={n}: s is not a list of non-empty strings")
            elif 0 <= (n if isinstance(n, int) else -1) < len(texts[r["id"]]["text"]):
                t = texts[r["id"]]["text"]
                m = re.search(r"[\w']*$", t[:n])
                if m.group(0) and m.group(0) in r["s"]:
                    bad.append(f"{r['id']} n={n}: s holds a copy of the typed word")
    langs = (h.get("settings") or {}).get("languages")
    left = []
    stats = collections.Counter()
    for tid, t in texts.items():
        if isinstance(langs, dict) and t["lang"] not in langs:
            left.append(tid); continue
        if tid in errors:
            stats["errors"] += 1; continue
        st = states.get(tid)
        if not st:
            bad.append(f"{tid}: missing"); continue
        want = set(range(len(t["text"])))
        if set(st) != want:
            miss = sorted(want - set(st)); extra = sorted(set(st) - want)
            bad.append(f"{tid}: n wrong (missing {miss[:5]}…, extra {extra[:5]})")
        else:
            stats["texts"] += 1; stats["states"] += len(st); stats["shown"] += sum(1 for r in st.values() if r["s"])
    stats["left_out_for_language"] = len(left)
    return bad, stats


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("files", nargs="+")
    ap.add_argument("--texts", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "data", "texts.jsonl"))
    a = ap.parse_args()
    texts = {}
    for l in open(a.texts, encoding="utf-8"):
        if l.strip():
            r = json.loads(l); texts[r["id"]] = r
    code = 0
    for f in a.files:
        bad, st = check(f, texts)
        print(f"{f}: {dict(st)}; {'OK' if not bad else str(len(bad)) + ' problems'}")
        for b in bad[:30]:
            print("   ", b)
        code |= bool(bad)
    sys.exit(code)
