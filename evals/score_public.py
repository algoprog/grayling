#!/usr/bin/env python3
"""Typing saved on public texts beyond the comparison, with score.py's own functions (Python 3.11, numpy).

    python3 evals/score_public.py --texts public_flores.jsonl --run grayling=runs/grayling-flores.jsonl.gz --run grayling-small=... --out FILE.json

A run is a file of run_grayling.py (`--texts` the same file). Each text is scored as the app does it, with the space after Tab (`walk_tab`, space=True: "as it
works"), at the precisions asked (default 0.2, More, and 0.4, Balanced). For each system and precision:

  pooled    keys saved over all the texts (sum of keys saved / sum of characters), with a 95% bootstrap interval over the texts (10,000 draws, seed 0)
  macro     the mean over the languages of each language's keys saved, the interval from resampling the texts within each language
  per_lang  each language's keys saved (its texts pooled) and its interval (a handful of texts: wide)
  and the share of moments where the first suggestion is shown and right (`right@1`, `shown`) and `first@0..4`, pooled.
"""
import argparse, json, os, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import numpy as np  # noqa: E402
import score as S  # noqa: E402


def lang2(code):
    return {"fra": "fr"}.get(code.split("_")[0], code.split("_")[0])


def macro_ci(per_text, groups, B, seed=0):
    """Mean over groups of sum(num)/sum(den); resampling the texts of each group on its own."""
    rng = np.random.default_rng(seed)
    pts, boots = [], np.zeros(B)
    for g, idx in groups.items():
        num = np.array([per_text[i][0] for i in idx], float)
        den = np.array([per_text[i][1] for i in idx], float)
        pts.append(num.sum() / den.sum() if den.sum() else np.nan)
        c = rng.multinomial(len(idx), [1.0 / len(idx)] * len(idx), size=B).astype(float)
        sd = c @ den
        boots += np.where(sd > 0, (c @ num) / np.where(sd > 0, sd, 1), 0)
    m = np.nanmean(pts)
    lo, hi = np.percentile(boots / len(groups), [2.5, 97.5])
    return {"value": float(m), "lo": float(lo), "hi": float(hi), "languages": len(groups)}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--texts", required=True)
    ap.add_argument("--run", action="append", required=True, help="NAME=FILE (a run of run_grayling.py)")
    ap.add_argument("--precision", action="append", default=None, help="0.2 and 0.4 by default")
    ap.add_argument("--diff", action="append", default=[], help="A,B: the paired difference A minus B of the pooled keys saved (names of --run), with its interval")
    ap.add_argument("--out", required=True)
    ap.add_argument("--boot", type=int, default=S.BOOT)
    a = ap.parse_args()
    precisions = a.precision or ["0.2", "0.4"]
    texts = [json.loads(l) for l in open(a.texts, encoding="utf-8") if l.strip()]
    res = {"texts": os.path.basename(a.texts), "n_texts": len(texts), "chars": sum(len(t["text"]) for t in texts), "boot": a.boot, "systems": {}}
    for item in a.run:
        name, path = item.split("=", 1)
        header, recs, errs, problems = S.read_run(path)
        missing = [t["id"] for t in texts if t["id"] not in recs or set(recs[t["id"]]) != set(range(len(t["text"])))]
        if missing or problems:
            raise SystemExit("%s: %d texts without whole records (%s), problems %s" % (path, len(missing), missing[:3], problems[:3]))
        plans = {}
        for d in recs.values():
            for r in d.values():
                plans[r.get("plan")] = plans.get(r.get("plan"), 0) + 1
        sysres = {"run": os.path.basename(path), "version": header.get("version"), "device": header.get("device"), "plans": plans, "precisions": {}}
        C = S.boot_counts(len(texts), a.boot)
        per_text_all = {}
        for p in precisions:
            per = [S.metrics_g(t["text"], [recs[t["id"]][n] for n in range(len(t["text"]))], p, False, space=True, lang=lang2(t["lang"])) for t in texts]
            per_text_all[p] = [m["saved@1"] for m in per]
            cell = {"pooled": {}}
            for nm in ["saved@1", "right@1", "shown"] + ["first@%d" % k for k in S.KS]:
                cell["pooled"][nm] = S.ratio_ci([m[nm][0] for m in per], [m[nm][1] for m in per], C)
            by = {}
            for i, t in enumerate(texts):
                by.setdefault(t["lang"], []).append(i)
            cell["macro"] = macro_ci([per[i]["saved@1"] for i in range(len(texts))], by, a.boot)
            cell["per_lang"] = {}
            for lg, idx in sorted(by.items()):
                Cl = S.boot_counts(len(idx), a.boot)
                cell["per_lang"][lg] = S.ratio_ci([per[i]["saved@1"][0] for i in idx], [per[i]["saved@1"][1] for i in idx], Cl)
            sysres["precisions"][p] = cell
        sysres["_per_text"] = per_text_all
        res["systems"][name] = sysres
    res["diffs"] = {}
    for d in a.diff:
        x, y = d.split(",")
        C = S.boot_counts(len(texts), a.boot)
        res["diffs"][d] = {p: S.diff_ci([m[0] for m in res["systems"][x]["_per_text"][p]], [m[1] for m in res["systems"][x]["_per_text"][p]],
                                        [m[0] for m in res["systems"][y]["_per_text"][p]], [m[1] for m in res["systems"][y]["_per_text"][p]], C) for p in precisions}
        for p in precisions:
            q = res["diffs"][d][p]
            print("%s at %s: %+.1f points [%+.1f, %+.1f]" % (d.replace(",", " minus "), p, 100 * q["value"], 100 * q["lo"], 100 * q["hi"]))
    for s_ in res["systems"].values():
        s_.pop("_per_text", None)
    with open(a.out, "w", encoding="utf-8") as f:
        json.dump(res, f, indent=1, ensure_ascii=False)
    for name, s in res["systems"].items():
        for p, c in s["precisions"].items():
            q = c["pooled"]["saved@1"]
            print("%-16s %s  pooled %.1f%% [%.1f, %.1f]  mean of languages %.1f%% [%.1f, %.1f]  right@1 %.1f shown %.1f" % (name, p, 100 * q["value"], 100 * q["lo"], 100 * q["hi"], 100 * c["macro"]["value"], 100 * c["macro"]["lo"], 100 * c["macro"]["hi"], 100 * c["pooled"]["right@1"]["value"], 100 * c["pooled"]["shown"]["value"]))


if __name__ == "__main__":
    main()
