#!/usr/bin/env python3
"""Picks the texts of one job: select.py TEXTS [--lang L] [--set S] [--shard I/N] [--limit N] [--format jsonl|job]"""
import argparse, json
p = argparse.ArgumentParser()
p.add_argument("texts"); p.add_argument("--lang"); p.add_argument("--set"); p.add_argument("--shard", default="0/1"); p.add_argument("--limit", type=int, default=0); p.add_argument("--ids", help="file with one id per line: only these")
a = p.parse_args()
i, n = map(int, a.shard.split("/"))
rows = [json.loads(l) for l in open(a.texts, encoding="utf-8") if l.strip()]
rows = [r for r in rows if (not a.lang or r["lang"] == a.lang) and (not a.set or r["set"] == a.set)]
rows = [r for k, r in enumerate(rows) if k % n == i]
if a.ids:
    want = {l.strip() for l in open(a.ids) if l.strip()}
    rows = [r for r in rows if r["id"] in want]
if a.limit: rows = rows[: a.limit]
for r in rows: print(json.dumps(r, ensure_ascii=False))
