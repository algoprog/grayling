#!/usr/bin/env python3
"""Turns the artifacts of the runs into the record files of evals/SPEC.md.

  merge.py ios  --out evals/runs/ios-quicktype/DATE.jsonl   ARTIFACT_DIR...   (one folder per iOS job: ios-out)
  merge.py mac  --out-dir evals/runs  --date DATE            ARTIFACT_DIR...   (folders with completions-*.jsonl and candidates-*.jsonl)

For iOS the raw states of a job (what the test read from the bar, `states.jsonl`) are joined with what the app saw in the box
(`app-texts.jsonl`): a text whose box did not hold exactly the typed prefix at every state becomes an {"id","error"} line.
"""
import argparse, collections, glob, json, os, re, sys, unicodedata

WORD = re.compile(r"[^\W_]|'|’", re.U)
QUOTES = "\"'“”‘’„«»‹›"


def partial(prefix):
    i = len(prefix)
    while i > 0 and (prefix[i - 1].isalnum() or prefix[i - 1] in "'’"):
        i -= 1
    return prefix[i:]


def bar_to_s(items, typed):
    """Suggestions of the bar in the order of importance (middle, then left, then right), without copies of what is typed and non-words."""
    if not items:
        return []
    items = sorted(items, key=lambda r: r["x"])
    width = max(r["x"] + r["w"] for r in items)
    mid = [r for r in items if r["x"] <= width / 2 < r["x"] + r["w"]]
    order = mid + [r for r in items if r not in mid]
    out = []
    for r in order:
        t = r["t"].strip()
        core = t.strip(QUOTES)
        if not any(c.isalnum() for c in t):
            continue                                   # emoji and the like
        if typed and core == typed:                    # a copy of what is typed (also the quoted one)
            continue
        if t not in out:
            out.append(t)
    return out


def same(typed, box):
    """The box holds what was typed. The Greek keyboard shows a final sigma (ς) for a σ at the end of the text until a letter follows."""
    typed, box = unicodedata.normalize("NFC", typed), unicodedata.normalize("NFC", box)
    return box == typed or (typed.endswith("σ") and box == typed[:-1] + "ς")


def grey_to_s(grey, typed):
    """The inline prediction as the text it would leave in the box in place of the word being typed (the whole phrase, when it is one)."""
    g = grey.rstrip("\n")
    if not g.strip():
        return []
    return [typed + g.rstrip()] if typed else [g.strip()]


def jl(path):
    if not os.path.exists(path):
        return []
    return [json.loads(l) for l in open(path, encoding="utf-8") if l.strip()]


def ios_header(args, stats):
    d = args.dirs[0]
    dev = open(os.path.join(d, "device.txt")).read().split()
    xcode = " ".join(open(os.path.join(d, "xcode.txt")).read().split()[:4]) if os.path.exists(os.path.join(d, "xcode.txt")) else ""
    rt, dt = dev[0].replace("_", " "), dev[1].replace("_", " ")
    if args.inline:
        return {
            "system": "ios-inline", "version": f"{rt} simulator, {xcode}", "device": f"{dt} (Simulator, GitHub-hosted macOS runner)", "os": rt,
            "date": args.date or "", "auto_space": True, "wait_ms": 150,
            "settings": {
                "grey_text": "what follows the caret in the box after every change: UITextView.inlinePredictionType = .yes, the switch Show Predictions Inline on (KeyboardInlinePrediction, KeyboardInlineCompletion)",
                "typing": "touches on the keys of the software keyboard, one character at a time (the same typist as ios-quicktype)",
                "off": ["auto-correction", "auto-capitalisation", "full stop shortcut", "smart punctuation", "check spelling"],
                "on": ["predictive text (KeyboardPrediction)", "inline predictions"],
                "languages": {"en": "en_US"},
                "keyboards": args.keyboards,
            },
            "notes": ("s holds the grey text as the text it would leave in the box in place of the word being typed: the typed part of the word and the grey text after it, "
                      "the whole phrase when there are several words (`has been`); one suggestion at most. Only English was run (whether the simulator offers grey text in the other languages was not tried). "
                      "Texts that could not be typed exactly are error lines (in one, a quotation mark typed after a space took the grey text in first). "
                      "Each text starts in a fresh launch of the app and a reset of the keyboard, as for ios-quicktype."),
        }
    return {
        "system": "ios-inline" if args.inline else "ios-quicktype", "version": f"{rt} simulator, {xcode}", "device": f"{dt} (Simulator, GitHub-hosted macOS runner)", "os": rt,
        "date": args.date or "", "auto_space": True, "wait_ms": 150,
        "settings": {
            "bar": "QuickType, the element `Typing Predictions` of the keyboard (accessibility tree), read before every character",
            "typing": "touches on the keys of the software keyboard (hardware keyboard off), one character at a time; shift for capitals; a layer switch for digits and punctuation",
            "off": ["auto-correction", "auto-capitalisation", "full stop shortcut", "smart punctuation", "check spelling", "inline predictions"],
            "on": ["predictive text (KeyboardPrediction)"],
            "keyboards": "one keyboard enabled per run: " + args.keyboards,
        },
        "notes": ("Items of the bar: the one in the middle first, then left, then right; the quoted copy of the typed word and emoji are left out. "
                  "'ms' of a state: from the end of the touch to the last change of the bar. Each text starts in a fresh launch of the app and an emptied "
                  "Library/Keyboard of the simulator; see evals/apple/README.md for what was checked about learning."),
    }


def merge_ios(args):
    """Folders later on the command line replace earlier results of the same text (a repair run), but an error never replaces a result."""
    results = {}                      # id -> (ok, lines)
    stats = collections.Counter()
    for d in args.dirs:
        sel = jl(os.path.join(d, "select.jsonl"))
        states = collections.defaultdict(dict)
        for r in [x for f in sorted(glob.glob(os.path.join(d, "states-*.jsonl"))) for x in jl(f)]:
            states[r["i"]][r["n"]] = r
        app = collections.defaultdict(lambda: collections.defaultdict(list))
        for r in [x for f in sorted(glob.glob(os.path.join(d, "texts-*.jsonl"))) for x in jl(f) if x["i"] != "calib"]:
            app[r["i"]][r["n"]].append(r["text"])
        errs = {r["i"]: r.get("error") for r in jl(os.path.join(d, "errors.jsonl"))}
        for k, t in enumerate(sel):
            i, text, tid = str(k), t["text"], t["id"]
            u = list(text)
            why = errs.get(i)
            st = states.get(i, {})
            retries = 0
            if not why:
                for n in range(len(u) + 1):
                    if n not in st:
                        why = f"no state at n={n}"; break
                    seen_texts = app[i].get(n, [])
                    # the last text the box held at n (an accent that was typed again after a wrong first try leaves two)
                    if not seen_texts or not same("".join(u[:n]), seen_texts[-1]):
                        why = f"the box held {seen_texts!r} at n={n}, not the typed text"; break
                    retries += len(seen_texts) > 1
            if why:
                if tid not in results:
                    results[tid] = (False, [{"id": tid, "error": why}])
                continue
            lines = []
            for n in range(len(u)):
                r = st[n]
                typed = partial("".join(u[:n]))
                lines.append({"id": tid, "n": n, "s": grey_to_s(r.get("grey", ""), typed) if args.inline else bar_to_s(r["bar"], typed), "ms": r["ms"]})
            results[tid] = (True, lines)
            stats["retries"] += retries
    order = [json.loads(l)["id"] for l in open(args.texts, encoding="utf-8") if l.strip()]
    body = [ln for tid in order if tid in results for ln in results[tid][1]]
    for tid, (ok, lines) in results.items():
        stats["texts" if ok else "errors"] += 1
        stats["states"] += len(lines) if ok else 0
    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    with open(args.out, "w", encoding="utf-8") as f:
        f.write(json.dumps(ios_header(args, stats), ensure_ascii=False, sort_keys=True) + "\n")
        for r in body:
            f.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")
    print(dict(stats), "->", args.out)


def merge_mac(args):
    for kind in ("completions", "candidates"):
        head, body, langs = None, [], {}
        for d in args.dirs:
            for p in sorted(glob.glob(os.path.join(d, f"{kind}-*.jsonl"))):
                rows = jl(p)
                if not rows:
                    continue
                if head is None:
                    head = rows[0]
                langs.update((rows[0].get("settings") or {}).get("languages", {}))
                body += rows[1:]
        if head is None:
            print("no", kind); continue
        head["settings"]["languages"] = langs
        out = os.path.join(args.out_dir, f"macos-{kind}", f"{args.date}.jsonl")
        os.makedirs(os.path.dirname(out), exist_ok=True)
        with open(out, "w", encoding="utf-8") as f:
            f.write(json.dumps(head, ensure_ascii=False, sort_keys=True) + "\n")
            for r in body:
                f.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")
        print(kind, len(body), "lines ->", out)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("kind", choices=["ios", "mac"])
    ap.add_argument("dirs", nargs="+")
    ap.add_argument("--out"); ap.add_argument("--out-dir"); ap.add_argument("--date"); ap.add_argument("--inline", action="store_true"); ap.add_argument("--texts", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "data", "texts.jsonl")); ap.add_argument("--header"); ap.add_argument("--keyboards", default="")
    a = ap.parse_args()
    merge_ios(a) if a.kind == "ios" else merge_mac(a)
