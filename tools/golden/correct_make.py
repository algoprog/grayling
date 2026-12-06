#!/usr/bin/env python3
"""The golden file of the sentence-correction gate (crates/grayling/tests/data/correct_golden.json): the language model's answers with their token
log-probabilities for sentences of real typing, learner corpora, FLORES and informal text (recorded by the research, `runs/cand/v2m2i_s0/*.jsonl`, the
adapter of the release at scale 1, Q8_0), and what the research's own Python gate (`ft/edit_gate.py`, `scripts/common.py: guard`) makes of each at the four
settings of `gate.json`: the shown sentence, and the aligned edits (kind, confidence, words). The Rust gate must give the same on every one, with no model.
  correct_make.py RESEARCH_DIR GATE.json OUT.json [seed]        (run with the research's Python: it has rapidfuzz)"""
import json, os, random, re, sys

research, gate_path, out_path = sys.argv[1:4]
seed = int(sys.argv[4]) if len(sys.argv) > 4 else 7
os.chdir(research)
os.environ["EDIT_KINDS"] = "coarse"
sys.path.insert(0, "scripts"); sys.path.insert(0, "ft")
import edit_gate as E
from common import guard

G = json.load(open(gate_path))["settings"]
TAU = {name: {k: (v if v is not None else 1e9) for k, v in s["thresholds"].items()} for name, s in G.items()}
RUN = "runs/cand/v2m2i_s0/"
# (file, changed, unchanged): sentences whose answer differs from the sentence, and ones it leaves alone
SETS = [("typed", 100, 40), ("pipe_bea_dev", 40, 10), ("pipe_conll14", 25, 5), ("pipe_falko_test", 25, 5), ("pipe_akces_test", 20, 5),
        ("pipe_ua_gec_test", 20, 5), ("pipe_cows_test", 20, 5), ("pipe_greek_gnc", 20, 5), ("pipe_informal_clean", 10, 5)]
SETS += [(f"pipe_flores_dev_{l}", 6, 6) for l in ("deu_Latn", "ell_Grek", "eng_Latn", "fra_Latn", "ita_Latn", "pol_Latn", "por_Latn", "spa_Latn", "tur_Latn")]
rng = random.Random(seed)
W = re.compile(r"[^\W\d_]+", re.U)
records = []
for name, n_ch, n_un in SETS:
    rows = [json.loads(l) for l in open(RUN + name + ".jsonl", encoding="utf8")]
    rows = [r for r in rows if r.get("lp") and 3 <= len(r["text"]) <= 400]
    ch = [r for r in rows if r["out"].strip() != r["text"]]; un = [r for r in rows if r["out"].strip() == r["text"]]
    rng.shuffle(ch); rng.shuffle(un)
    for r in ch[:n_ch] + un[:n_un]:
        fin = guard(r["text"], r["out"], 0.5)
        E_ = E.edits(r["text"], fin, r["lp"]) if fin != r["text"] else []
        rec = {"set": name, "text": r["text"], "out": r["out"], "lp": [[t[0], t[1]] for t in r["lp"]],
               "guard_ok": fin != r["text"],
               "edits": [{"kind": k, "conf": c, "i1": i1, "i2": i2, "new": new} for k, c, i1, i2, new in E_],
               "known": sorted({w for w in W.findall(r["text"].lower()) if E.V.get(w, 0) >= 2}),
               "final": {s: E.final_edit(r, TAU[s]) for s in G}}
        records.append(rec)
json.dump({"gate": {s: G[s]["thresholds"] for s in G}, "records": records}, open(out_path, "w"), ensure_ascii=False, separators=(",", ":"))
n_shown = {s: sum(1 for r in records if r["final"][s] != r["text"]) for s in G}
print(len(records), "records; sentences with a shown change by setting:", n_shown)
