#!/usr/bin/env python3
"""Shows, for one text and one system (or one row of Grayling: grayling:as_it_comes|surer|always, or grayling:space_as_it_comes|space_surer|space_always), what the person of SPEC.md does: where
a suggestion is taken and what it was. For checking a few positions by hand.

    python3 evals/trace.py ibus-typing-booster "oasst2:94f455d9-86e8-486b-a1b4-3ff1a93feb08" [k]
"""
import glob, json, os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import score as S  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))


def main():
    system, tid = sys.argv[1], sys.argv[2]
    k = int(sys.argv[3]) if len(sys.argv) > 3 else 1
    name, _, row = system.partition(":")
    text = next(t for t in map(json.loads, open(os.path.join(HERE, "data", "texts.jsonl"), encoding="utf-8")) if t["id"] == tid)["text"]
    path = sorted(glob.glob(os.path.join(HERE, "runs", name, "*.jsonl*")), key=lambda p: p.replace(".gz", ""))[-1]
    header, recs, errs, _ = S.read_run(path)
    d = recs[tid]
    L = len(text)
    if "word" in d[0]:
        space = (row or "").startswith("space_")
        p = {"as_it_comes": "0.2", "surer": "0.5", "always": None}[(row or "as_it_comes").replace("space_", "")]
        lang = next(x["lang"] for x in map(json.loads, open(os.path.join(HERE, "data", "texts.jsonl"), encoding="utf-8")) if x["id"] == tid)
        sugg = S.g_sugg(text, [d[n] for n in range(L)], p)
        log = []
        keys = S.walk_tab(text, [d[n] for n in range(L)], p, log=log, space=space, lang=lang)
        print("%s %s: Tab keys %d of %d characters (saved %.1f%%)" % (system, tid, keys, L, 100 * (1 - keys / L)))
        print(text)
        for n, ins, second in log:
            print("  n=%3d  %-28r Tab%s puts in %r" % (n, text[:n][-26:], " (the next word shown with it)" if second else "", ins))
        return
    else:
        sugg = lambda n: list(d[n]["s"])  # noqa: E731
        keys = S.walk(text, sugg, k, bool(header.get("auto_space")))[0]
        print("%s %s: keys %d of %d characters (saved %.1f%%), first %d suggestion(s), auto_space %s" % (system, tid, keys, L, 100 * (1 - keys / L), k, header.get("auto_space")))
    print(text)
    pos = 0
    while pos < L:
        s = sugg(pos)
        best, bx = 0, None
        for x in s[:k]:
            a = S.right_add(text, pos, x)
            if a >= S.MIN_ADD and a > best:
                best, bx = a, x
        if best:
            print("  n=%3d  %-28r takes %-18r adds %r" % (pos, text[:pos][-26:], bx, text[pos:pos + best]))
            pos += best
            if header.get("auto_space") and pos < L and text[pos] == " ":
                pos += 1
        else:
            pos += 1


if __name__ == "__main__":
    main()
