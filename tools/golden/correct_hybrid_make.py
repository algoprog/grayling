#!/usr/bin/env python3
"""The golden file of the sentence gate's hybrid rule (crates/grayling/tests/data/correct_hybrid.json): recorded answers of the language model with
their token log-probabilities (the research's runs, `runs/cand/v2m2i_s0/*.jsonl`, as for correct_golden.json) and the sentence the research's Python
(`ft/sgate.py`: V2 with the clause rule, the misspellings list as non-words) shows at each setting of the gate file. Every record where the hybrid rule
shows something other than the published per-edit gate at some setting is in it, and as many others; the Rust gate must give the same on each.
  correct_hybrid_make.py RESEARCH_DIR GATE.json OUT.json [seed]     (GATE.json: crates/grayling/src/data/correct-gate.json; run with the research's Python)"""
import json, os, random, re, sys

research, gate_path, out_path = (os.path.abspath(p) for p in sys.argv[1:4])
seed = int(sys.argv[4]) if len(sys.argv) > 4 else 7
os.environ["MISSP"] = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../crates/grayling/src/data/misspellings.json")
os.chdir(research)
sys.path.insert(0, "ft")
import sgate as S
import edit_gate as E

G = json.load(open(gate_path)); assert G["rule"] == "hybrid"
PUB = json.load(open("export/grayling-0.8b-v2/gate.json"))["settings"]
RUN = "runs/cand/v2m2i_s0/"
SETS = ["typed", "pipe_bea_dev", "pipe_conll14", "pipe_falko_test", "pipe_akces_test", "pipe_ua_gec_test", "pipe_cows_test", "pipe_greek_gnc", "pipe_informal_clean"]
SETS += [f"pipe_flores_dev_{l}" for l in ("deu_Latn", "ell_Grek", "eng_Latn", "fra_Latn", "ita_Latn", "pol_Latn", "por_Latn", "spa_Latn", "tur_Latn")]
W = re.compile(r"[^\W\d_]+", re.U)
rng = random.Random(seed)
records = []
for name in SETS:
    raw = [json.loads(l) for l in open(RUN + name + ".jsonl", encoding="utf8")]
    raw = [r for r in raw if r.get("lp") and 3 <= len(r["text"]) <= 400]
    pool = S.Pool([S.Rec(r) for r in raw], name)
    hyb = {s: S.finals(pool, S.policy(pool, {"v": "V2", "score": "kind2", "tau": g["thresholds"], "tau_whole": g["whole"], "rule": "clause"}, "missp")) for s, g in G["settings"].items()}
    per = {s: S.finals(pool, S.policy(pool, {"v": "V0", "tau": PUB[s]["thresholds"]}, "base")) for s in G["settings"]}
    if name == "typed":   # the file's own numbers again (a check that it is the gate that was measured)
        n = [r for r in pool.R if r.text != r.orig]; f5 = [f for f, r in zip(hyb["5%"], pool.R) if r.text != r.orig]
        print("typed fixed completely at 5%:", round(sum(f == r.orig for f, r in zip(f5, n)) / len(n), 4), "file:", round(G["settings"]["5%"]["typed_fixed"], 4))
    differ = [i for i in range(len(raw)) if any(hyb[s][i] != per[s][i] for s in G["settings"])]
    same = [i for i in range(len(raw)) if i not in set(differ) and raw[i]["out"].strip() != raw[i]["text"]]
    rng.shuffle(same)
    take = sorted(differ[:100] + same[:max(5, min(len(differ), 40))])
    for i in take:
        r = raw[i]
        records.append({"set": name, "text": r["text"], "out": r["out"], "lp": [[t[0], t[1]] for t in r["lp"]],
                        "known": sorted({w for w in W.findall(r["text"].lower()) if E.V.get(w, 0) >= 2}),
                        "final": {s: hyb[s][i] for s in G["settings"]}, "per_edit_differs": i in differ})
    print(name, len(raw), "differ", len(differ), "kept", len(take))
json.dump({"note": __doc__.split("\n")[0], "records": records}, open(out_path, "w"), ensure_ascii=False)
print(len(records), "records,", sum(r["per_edit_differs"] for r in records), "where the hybrid rule differs from the per-edit gate")
