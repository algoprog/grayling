#!/usr/bin/env python3
"""Scores the runs of evals/SPEC.md: reads runs/<system>/<date>.jsonl, checks them, writes results.json and report.md.

    python3 evals/score.py                      # strict: a missing text or n, or a bad header, is an error (exit 1)
    python3 evals/score.py --lenient            # a system's incomplete texts are dropped (for a run in progress)
    python3 evals/score.py --runs DIR --texts FILE --about FILE --out DIR --boot 10000

Python 3.11, numpy only. The definitions are the ones of SPEC.md; where it leaves room they are fixed below and said in the report.

Words and suggestions
  * The word being typed at n is the last run of letters and digits of the text before the caret, with the apostrophes and hyphens
    inside it or at its end (`cur_word`). A suggestion is the text that would stand in its place (so `cur` + what is added).
  * A suggestion is right at n when the text, with the suggestion put in place of the word being typed, is a beginning of the text
    that ends at a boundary (the next character is no letter and no digit, or the text ends) and has grown by at least one
    character. One that would change a letter already typed is not right. The second table folds capitals (`fold`).
  * The person takes a suggestion that adds two characters or more, as soon as it is right (of several that are right, the one that
    adds most); one key. With `auto_space` the space after it, when the text goes on with one, is free. Saved = 1 - keys / characters.

Grayling's own records (they hold `word`, `next`, `conf`, `theta`, `show`) are scored with what Tab really does (`walk_tab`).
"""
import argparse, datetime, glob, gzip, json, os, re, sys
from collections import OrderedDict

for _v in ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS"):  # at most 8 threads for the bootstrap's matrix products
    os.environ.setdefault(_v, "4")
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
HEADER_FIELDS = ["system", "version", "device", "os", "settings", "date", "auto_space", "wait_ms", "notes"]
KS = [0, 1, 2, 3, 4]
MIN_ADD = 2  # a person does not take a suggestion that adds one character or less
BOOT = 10000
# Grayling's rows: (id, label, precision whose thresholds decide what shows; None: every guess)
G_ROWS = [("as_it_comes", "as it comes (0.2)", "0.2"), ("surer", "Surer (0.5)", "0.5"), ("always", "always", None)]


# ---------------------------------------------------------------- words and the rule of the right suggestion

def _alnum(c):
    return c.isalnum()


def cur_word(prefix):
    """The word being typed: the last run of letters and digits of `prefix`, with ' and - inside it or at its end ('' after a space)."""
    i = len(prefix)
    while i > 0 and (_alnum(prefix[i - 1]) or prefix[i - 1] in "'-’"):
        i -= 1
    w = prefix[i:]
    j = 0
    while j < len(w) and not _alnum(w[j]):  # a quote or a hyphen that begins it is not part of the word
        j += 1
    return w[j:]


def fold_text(s):
    """Capitals folded, one character for one (so that lengths stay)."""
    out = []
    for c in s:
        low = c.lower()
        out.append(low if len(low) == 1 else c)
    return "".join(out)


def right_add(text, n, x, fold=False):
    """How many characters putting `x` in place of the word being typed adds after the n typed ones when the result is a beginning of
    `text` that ends at a boundary; 0 when it is not (a letter changed, no boundary, nothing added)."""
    cur = cur_word(text[:n])
    start = n - len(cur)
    end = start + len(x)
    if end <= n or end > len(text):
        return 0
    seg = text[start:end]
    if fold:
        if fold_text(seg) != fold_text(x):
            return 0
    elif seg != x:
        return 0
    if end < len(text) and _alnum(text[end]):
        return 0
    return end - n


def walk(text, sugg, k, auto_space, fold=False):
    """The person who knows what to type and takes a suggestion of the first `k` as soon as it is right. `sugg(n)` gives the suggestions
    in order. Returns (keys, moments) where each moment is (shown, first suggestion right) at a place the walk stood on."""
    L = len(text)
    pos, keys, moments = 0, 0, []
    while pos < L:
        s = sugg(pos)
        moments.append((bool(s), bool(s) and right_add(text, pos, s[0], fold) > 0))
        best = 0
        for x in s[:k]:
            a = right_add(text, pos, x, fold)
            if a >= MIN_ADD and a > best:
                best = a
        keys += 1
        if best:
            pos += best
            if auto_space and pos < L and text[pos] == " ":
                pos += 1
        else:
            pos += 1
    return keys, moments


# ---------------------------------------------------------------- Grayling: what Tab really does

def grey_of(rec, row_p, prefix):
    """What the grey text shows for one of the engine's answers (packages/grayling/src/web/logic.ts `greyOf`, `afterSpace`): (word, next)
    or None. `row_p`: the precision whose answer and threshold decide (a key of `p`/`theta`), or None for every guess."""
    if row_p is None:
        word, nxt = rec["word"], rec["next"]
        show, show_next = bool(word or nxt), bool(nxt)
    elif row_p == "0.2":
        word, nxt, show, show_next = rec["word"], rec["next"], rec["show"], rec["show_next"]
    else:
        q = rec["p"][row_p]
        word, nxt, show, show_next = q["word"], q["next"], q["show"], q["show_next"]
    if not show:
        return None
    nxt = nxt if show_next else ""
    if prefix[-1:].isspace():  # after a space typed: never more whitespace
        word = word.lstrip()
        if not word:
            word, nxt = nxt.lstrip(), ""
    if not word and not nxt:
        return None
    return word, nxt


def g_sugg(text, recs, row_p):
    """The first suggestion of an engine answer as the text that stands in place of the word being typed (for right@1, first@k):
    the word, or the next word when the word is whole."""
    def f(n):
        g = grey_of(recs[n], row_p, text[:n])
        if not g:
            return []
        return [cur_word(text[:n]) + (g[0] or g[1])]
    return f


# After a word that Tab took the app may add a space (the app's rules A to C, used when `space` is true):
#  A. the text Tab put in ends in a letter, a digit or one of . , ! ? ; : -> a space is added (never when the text after the caret begins with
#     whitespace or a character of C: not the case at the end of the typed text, which is all these runs have);
#  B. after an added space the next word that was shown with the word loses its leading space; a second Tab takes it (rule A again);
#  C. if the next character of the text is one of . , ; : ! ? ) ] } … % ' ’ - the person types it and the app removes the added space (no key, no
#     gain); in French (`lang` fr) the space stays before ; : ! ?
# So, with the space added, the next character of the text decides: a space: free (no key); the end of the text, or a character of C: no cost; any
# other (a quote, a slash, a French ? with no space before it): one key more (Backspace for the wrong space).
SPACE_AFTER = set(".,!?;:")
RULE_C = set(".,;:!?)]}…%'’-")
FRENCH_KEEPS = set(";:!?")


def walk_tab(text, recs, row_p, fold=False, log=None, space=False, lang=None):
    """The Tab key of the app (packages/grayling/src/web/suggester.ts `tab`, logic.ts `takeWord`; crates/grayling-typing the same): it puts
    in the word. Without `space` (Grayling 0.1.x) no space is added by itself and the next word then shows with the space it begins with; with
    `space` the app adds a space by the rules above. When the next word that was shown with the taken word is right (and long enough), a second
    Tab takes it; otherwise the engine is asked again at the new place (its record for that n). -> (word and next together) is not used.
    Returns the keys; `log` (a list) gets (n, what Tab put in, second Tab or not)."""
    L = len(text)
    pos, keys, pending = 0, 0, None
    while pos < L:
        ins, second, shown_next = None, False, None
        if pending is not None:
            x, pending = pending, None
            if x and _inserts_right(text, pos, x, fold):
                ins, second = x, True
        if ins is None:
            g = grey_of(recs[pos], row_p, text[:pos])
            if g:
                insert = g[0] or g[1]
                if _inserts_right(text, pos, insert, fold):
                    ins, shown_next = insert, (g[1] if (g[0] and g[1]) else None)
        if ins is None:
            keys += 1
            pos += 1
            continue
        if log is not None:
            log.append((pos, ins, second))
        keys += 1
        pos += len(ins)
        if not space or not (ins[-1].isalnum() or ins[-1] in SPACE_AFTER):
            pending = shown_next
            continue
        c = text[pos] if pos < L else None
        if c is None:
            continue                       # the end of the text: no cost
        if c.isspace():
            pos += 1                       # the added space is the text's own: free
            pending = shown_next.lstrip() if shown_next else None   # rule B
        elif c in RULE_C and not (lang == "fr" and c in FRENCH_KEEPS):
            pass                           # the person types it, the app removes the space: no cost
        else:
            keys += 1                      # Backspace for the wrong space
    return keys


def _inserts_right(text, pos, ins, fold):
    """Whether putting `ins` in after the characters typed gives the text up to a boundary, adding two characters or more."""
    end = pos + len(ins)
    if len(ins) < MIN_ADD or end > len(text):
        return False
    a, b = text[pos:end], ins
    if (fold_text(a) != fold_text(b)) if fold else (a != b):
        return False
    return end == len(text) or not _alnum(text[end])


# ---------------------------------------------------------------- bounds (after Trnka and McCoy, 2008)

def oracle_first(text):
    """A system that completes every word as soon as its first letter is typed."""
    def f(n):
        if n >= 1 and _alnum(text[n - 1]) and (n == 1 or not _alnum(text[n - 2])):
            e = n
            while e < len(text) and _alnum(text[e]):
                e += 1
            return [cur_word(text[:n]) + text[n:e]]
        return []
    return f


def oracle_before(text):
    """A system that predicts every word before it is typed."""
    def f(n):
        if n < len(text) and _alnum(text[n]) and (n == 0 or not _alnum(text[n - 1])):
            e = n
            while e < len(text) and _alnum(text[e]):
                e += 1
            return [cur_word(text[:n]) + text[n:e]]
        return []
    return f


# ---------------------------------------------------------------- one text, one system -> numbers

WORD_RE = re.compile(r"[^\W_]+")


def first_at_k(text, first, fold):
    """For k = 0..4: (words whose first suggestion is right after k letters, words of at least k + 2 letters). `first(n)` -> [x] | []."""
    out = {}
    for k in KS:
        r = d = 0
        for m in WORD_RE.finditer(text):
            if len(m.group(0)) < k + 2:
                continue
            d += 1
            s = first(m.start() + k)
            if s and right_add(text, m.start() + k, s[0], fold) > 0:
                r += 1
        out[k] = (r, d)
    return out


def metrics_s(text, sugg, auto_space, fold):
    """Numbers of one text for a system that gives a list of suggestions: dict name -> (numerator, denominator)."""
    L = len(text)
    k1, mom = walk(text, sugg, 1, auto_space, fold)
    k3, _ = walk(text, sugg, 3, auto_space, fold)
    m = {"saved@1": (L - k1, L), "saved@3": (L - k3, L), "right@1": (sum(1 for s, r in mom if r), sum(1 for s, r in mom if s)),
         "shown": (sum(1 for s, r in mom if s), len(mom))}
    for k, v in first_at_k(text, lambda n: sugg(n)[:1], fold).items():
        m["first@%d" % k] = v
    return m


def metrics_g(text, recs, row_p, fold, space=False, lang=None):
    """The same for Grayling's records: saved by what Tab does (`walk_tab`); the rest for the first suggestion alone."""
    L = len(text)
    sugg = g_sugg(text, recs, row_p)
    k1, mom = walk(text, sugg, 1, False, fold)
    kt = walk_tab(text, recs, row_p, fold, space=space, lang=lang)
    m = {"saved@1": (L - kt, L), "saved@3": (L - kt, L), "saved_word_only": (L - k1, L),
         "right@1": (sum(1 for s, r in mom if r), sum(1 for s, r in mom if s)), "shown": (sum(1 for s, r in mom if s), len(mom))}
    for k, v in first_at_k(text, sugg, fold).items():
        m["first@%d" % k] = v
    return m


def metrics_bound(text, which, auto_space):
    L = len(text)
    f = oracle_first(text) if which == "first_letter" else oracle_before(text)
    keys, _ = walk(text, f, 1, auto_space, False)
    return {"saved@1": (L - keys, L), "saved@3": (L - keys, L)}


# ---------------------------------------------------------------- reading and checking the runs

def read_run(path):
    """-> (header, records {id: {n: record}}, errors {id: message}, problems [str], raw_other)"""
    header, recs, errs, problems = None, {}, {}, []
    opener = gzip.open if path.endswith(".gz") else open
    with opener(path, "rt", encoding="utf-8") as f:
        for i, line in enumerate(f, 1):
            line = line.strip()
            if not line:
                continue
            try:
                r = json.loads(line)
            except ValueError as e:
                problems.append("%s line %d: not JSON (%s)" % (path, i, e))
                continue
            if i == 1:
                header = r
            elif "id" in r and "error" in r and "n" not in r:
                errs[r["id"]] = r["error"]
            elif "id" in r and "n" in r:
                if r["n"] in recs.setdefault(r["id"], {}):
                    problems.append("%s: text %s has n=%s twice" % (path, r["id"], r["n"]))
                recs[r["id"]][r["n"]] = r
    return header, recs, errs, problems


def check_run(name, path, header, recs, errs, texts, lenient=False):
    """Problems of one run: the header, and every text and n. Returns (problems, set of the ids that are whole).

    A system need not have run every text: it may have run only some of the sets or languages (a phone keyboard in English only). Of each
    (set, language) group of texts it has either every text (or an error line for it) or none; a group it has in part is a problem (unless
    `lenient`, for a run in progress). A text with records must have every n."""
    problems = []
    if not isinstance(header, dict):
        return ["%s: no header line" % path], set()
    for k in HEADER_FIELDS:
        if k not in header:
            problems.append("%s: the header has no %r" % (path, k))
    if header.get("system") != name:
        problems.append("%s: the header's system %r is not the folder's name %r" % (path, header.get("system"), name))
    whole = set()
    gtype = any("word" in r for d in recs.values() for r in d.values())
    for t in texts:
        if t["id"] in errs:
            continue
        d = recs.get(t["id"])
        if not d:
            continue  # not run: judged by group below
        want = set(range(len(t["text"])))
        missing = sorted(want - set(d))
        extra = sorted(set(d) - want)
        if missing:
            problems.append("%s: text %s misses n = %s%s" % (path, t["id"], missing[:8], " …" if len(missing) > 8 else ""))
            continue
        if extra:
            problems.append("%s: text %s has n beyond its length: %s" % (path, t["id"], extra[:8]))
            continue
        bad = None
        for n, r in d.items():
            if gtype:
                for k in ("word", "next", "conf", "theta", "show"):
                    if k not in r:
                        bad = "n=%d has no %r" % (n, k)
                if "show_next" not in r:
                    bad = bad or "n=%d has no 'show_next'" % n
                if not bad and ("0.5" not in r["theta"] or "0.5" not in r.get("p", {})):
                    bad = "n=%d has no answer for precision 0.5 (`p`, `theta`)" % n
            else:
                s = r.get("s")
                if not isinstance(s, list) or any(not isinstance(x, str) for x in s):
                    bad = "n=%d: `s` is not a list of strings" % n
            if bad:
                break
        if bad:
            problems.append("%s: text %s: %s" % (path, t["id"], bad))
            continue
        whole.add(t["id"])
    if not lenient:
        for g in sorted({(t["set"], t["lang"]) for t in texts}):
            ids = [t["id"] for t in texts if (t["set"], t["lang"]) == g and t["id"] not in errs]
            have = [i for i in ids if i in recs]
            if have and len(have) != len(ids):
                problems.append("%s: has %d of the %d texts of %s/%s (a system has all the texts of a group or none)" % (path, len(have), len(ids), g[0], g[1]))
    return problems, whole


def load_runs(runs_dir, texts, lenient):
    """-> (systems OrderedDict name -> {header, recs, gtype, path}, error ids, problems)"""
    systems, all_errs, problems, wholes = OrderedDict(), {}, [], {}
    for d in sorted(glob.glob(os.path.join(runs_dir, "*"))):
        files = sorted(glob.glob(os.path.join(d, "*.jsonl")) + glob.glob(os.path.join(d, "*.jsonl.gz")), key=lambda p: p.replace(".gz", ""))
        if not os.path.isdir(d) or not files:
            continue
        name, path = os.path.basename(d), files[-1]
        rel = os.path.relpath(path, os.path.dirname(os.path.abspath(runs_dir)))  # as "runs/<system>/<date>.jsonl": no folder of this computer
        header, recs, errs, pr = read_run(path)
        pr = [p.replace(path, rel) for p in pr]
        p2, whole = check_run(name, rel, header, recs, errs, texts, lenient)
        problems += pr + p2
        for i, e in errs.items():
            all_errs.setdefault(i, []).append("%s: %s" % (name, e))
        systems[name] = {"header": header, "recs": recs, "path": rel,
                         "gtype": any("word" in r for dd in recs.values() for r in dd.values())}
        wholes[name] = whole
    ids = {t["id"] for t in texts}
    for i in all_errs:
        if i not in ids:
            problems.append("an error line for the unknown text %s" % i)
    for name, s in systems.items():
        for i in s["recs"]:
            if i not in ids:
                problems.append("%s: records of the unknown text %s" % (name, i))
    # SPEC: a text that a system could not type is left out for every system; the other texts are used where a system has them
    covered = {n: wholes[n] - set(all_errs) for n in systems}
    common = [t["id"] for t in texts if t["id"] not in all_errs and any(t["id"] in c for c in covered.values())]
    for n in systems:
        systems[n]["covered"] = covered[n]
        systems[n]["whole"] = wholes[n]
        systems[n]["errors"] = sorted(i for i in all_errs if any(m.startswith(n + ":") for m in all_errs[i]))
    return systems, all_errs, common, problems


# ---------------------------------------------------------------- aggregation, bootstrap

def boot_counts(n, B, seed=0):
    """The resamples of n texts as counts (B x n): the same for every table of the same texts, so that differences are paired."""
    rng = np.random.default_rng(seed)
    return rng.multinomial(n, [1.0 / n] * n, size=B).astype(np.float64)


def ratio_ci(num, den, C):
    """Point value, 95% interval of sum(num)/sum(den) over resamples of the texts (counts C: B x n)."""
    num, den = np.asarray(num, float), np.asarray(den, float)
    if den.sum() == 0:
        return None
    pt = num.sum() / den.sum()
    sn, sd = C @ num, C @ den
    ok = sd > 0
    b = sn[ok] / sd[ok]
    lo, hi = np.percentile(b, [2.5, 97.5])
    return {"value": float(pt), "lo": float(lo), "hi": float(hi), "n": int(len(num)), "den": float(den.sum())}


def diff_ci(num_a, den_a, num_b, den_b, C):
    """a - b, paired over the texts."""
    num_a, den_a, num_b, den_b = (np.asarray(x, float) for x in (num_a, den_a, num_b, den_b))
    if den_a.sum() == 0 or den_b.sum() == 0:
        return None
    pt = num_a.sum() / den_a.sum() - num_b.sum() / den_b.sum()
    sa, da, sb, db = C @ num_a, C @ den_a, C @ num_b, C @ den_b
    ok = (da > 0) & (db > 0)
    b = sa[ok] / da[ok] - sb[ok] / db[ok]
    lo, hi = np.percentile(b, [2.5, 97.5])
    return {"value": float(pt), "lo": float(lo), "hi": float(hi), "n": int(len(num_a))}


def groups_of(texts):
    """(id, label, predicate) of the groups of the tables."""
    other = ("es", "de", "fr", "pt", "it", "el", "pl", "tr")
    g = [("messages_en", "messages, English", lambda t: t["set"] == "messages"),
         ("sentences_en", "sentences, English", lambda t: t["set"] == "sentences" and t["lang"] == "en"),
         ("sentences_other", "sentences, the 8 other languages together", lambda t: t["set"] == "sentences" and t["lang"] != "en")]
    names = {"es": "Spanish", "de": "German", "fr": "French", "pt": "Portuguese", "it": "Italian", "el": "Greek", "pl": "Polish", "tr": "Turkish"}
    for l in other:
        g.append(("sentences_" + l, "sentences, " + names[l], (lambda l: lambda t: t["set"] == "sentences" and t["lang"] == l)(l)))
    return [x for x in g if any(x[2](t) for t in texts)]


def totals_of(s):
    """What the run file holds, before any text is left out: texts, error lines, states, and the states with something shown (for the
    notes of each platform to be checked against)."""
    states = shown = 0
    for i in s["whole"]:
        for r in s["recs"][i].values():
            states += 1
            shown += bool(r["show"] and (r["word"] or r["next"])) if "word" in r else bool(r["s"])
    return {"texts": len(s["whole"]), "error_texts": len(s["errors"]), "states": states, "states_shown": shown}


def compute(runs_dir, texts_path, boot=BOOT, lenient=False, about=None):
    texts = [json.loads(l) for l in open(texts_path, encoding="utf-8") if l.strip()]
    ids = [t["id"] for t in texts]
    problems = []
    if len(set(ids)) != len(ids):
        problems.append("texts.jsonl: an id is used twice")
    systems, errs, common, pr = load_runs(runs_dir, texts, lenient)
    problems += pr
    by_id = {t["id"]: t for t in texts}
    use = [by_id[i] for i in common]
    out = OrderedDict(problems=problems, texts_used=len(use), texts_all=len(texts), texts_left_out=errs, systems=OrderedDict())
    if problems and not lenient:
        return out
    # per text numbers for every row, for the texts a system has
    rows = OrderedDict()  # row id -> {"label", "system", "fold": {False/True: {tid: metrics}}}
    for name, s in systems.items():
        h = s["header"]
        aspace = bool(h.get("auto_space"))
        mine = [t for t in use if t["id"] in s["covered"]]
        if s["gtype"]:
            for space in (False, True):
                for rid, label, p in G_ROWS:
                    key = name + ":" + ("space_" if space else "") + rid
                    rows[key] = {"system": name, "kind": "grayling", "space": space, "fold": {},
                                 "label": "%s, %s, %s" % (name, "space after Tab" if space else "Tab without a space", label)}
                    for fold in (False, True):
                        rows[key]["fold"][fold] = {t["id"]: metrics_g(t["text"], [s["recs"][t["id"]][n] for n in range(len(t["text"]))], p, fold,
                                                                      space=space, lang=t["lang"]) for t in mine}
                    if not space:
                        rows[key]["nospace"] = rows[key]["fold"][False]  # Grayling's Tab without a space: the same numbers
        else:
            rows[name] = {"system": name, "label": name, "kind": "list", "fold": {}}
            # the same with no space put in by the program: every accepted suggestion is one key and every space is typed
            rows[name]["nospace"] = {t["id"]: metrics_s(t["text"], (lambda d: lambda n: list(d[n]["s"]))(s["recs"][t["id"]]), False, False) for t in mine}
            for fold in (False, True):
                rows[name]["fold"][fold] = {}
                for t in mine:
                    d = s["recs"][t["id"]]
                    rows[name]["fold"][fold][t["id"]] = metrics_s(t["text"], (lambda d: lambda n: list(d[n]["s"]))(d), aspace, fold)
    for which, label in (("first_letter", "bound: every word completed after its first letter"), ("before", "bound: every word predicted before it is typed")):
        for aspace in (False, True):
            key = "bound:%s:%s" % (which, "auto_space" if aspace else "no_auto_space")
            rows[key] = {"system": "bound", "label": label + (", the space free" if aspace else ""), "kind": "bound",
                         "fold": {False: {t["id"]: metrics_bound(t["text"], which, aspace) for t in use}}}
            rows[key]["fold"][True] = rows[key]["fold"][False]
            if not aspace:
                rows[key]["nospace"] = rows[key]["fold"][False]
    out["systems"] = OrderedDict((n, {"header": s["header"], "path": s["path"], "kind": "grayling" if s["gtype"] else "list",
                                      "texts": len(s["covered"]), "totals": totals_of(s)}) for n, s in systems.items())
    out["rows"] = OrderedDict((k, {"label": v["label"], "system": v["system"], "kind": v["kind"]}) for k, v in rows.items())
    # tables: a system's cell is None where it has none of the group's texts
    out["tables"] = OrderedDict()
    out["diffs"] = OrderedDict()
    ref = "grayling:as_it_comes" if "grayling:as_it_comes" in rows else None
    ref_sp = "grayling:space_as_it_comes" if "grayling:space_as_it_comes" in rows else None
    cache = {}

    def counts(n):
        if n not in cache:
            cache[n] = boot_counts(n, boot)
        return cache[n]

    for gid, glabel, pred in groups_of(use):
        sel = [t for t in use if pred(t)]
        tab = {"label": glabel, "texts": len(sel), "chars": sum(len(t["text"]) for t in sel), "strict": OrderedDict(), "nocase": OrderedDict(),
               "nospace": OrderedDict()}
        for fold, key in ((False, "strict"), (True, "nocase")):
            for rk, row in rows.items():
                per = row["fold"][fold]
                mine = [t for t in sel if t["id"] in per]
                names = ["saved@1", "saved@3"] if row["kind"] == "bound" else (["saved@1", "saved@3", "saved_word_only", "right@1", "shown"] if row["kind"] == "grayling" else ["saved@1", "saved@3", "right@1", "shown"])
                if row["kind"] != "bound":
                    names += ["first@%d" % k for k in KS]
                cells = {}
                for nm in names:
                    if not mine:
                        cells[nm] = None
                        continue
                    num = [per[t["id"]][nm][0] for t in mine]
                    den = [per[t["id"]][nm][1] for t in mine]
                    cells[nm] = ratio_ci(num, den, counts(len(mine)))
                    if cells[nm]:
                        cells[nm]["texts"] = len(mine)
                tab[key][rk] = cells
        # the space typed by the person, for every program (letters as they are)
        for rk, row in rows.items():
            per = row.get("nospace")
            if per is None:
                continue
            mine = [t for t in sel if t["id"] in per]
            cells = {}
            for nm in (["saved@1", "saved@3"] if row["kind"] == "bound" else ["saved@1", "saved@3", "right@1", "shown"]):
                if not mine:
                    cells[nm] = None
                    continue
                cells[nm] = ratio_ci([per[t["id"]][nm][0] for t in mine], [per[t["id"]][nm][1] for t in mine], counts(len(mine)))
            tab["nospace"][rk] = cells
        out["tables"][gid] = tab
        if ref:
            dn = {}
            for rk, row in rows.items():
                if rk == ref or row["kind"] == "bound" or "nospace" not in row:
                    continue
                a, b = rows[ref]["nospace"], row["nospace"]
                both = [t for t in sel if t["id"] in a and t["id"] in b]
                dn[rk] = {nm: (diff_ci([a[t["id"]][nm][0] for t in both], [a[t["id"]][nm][1] for t in both],
                                       [b[t["id"]][nm][0] for t in both], [b[t["id"]][nm][1] for t in both], counts(len(both))) if both else None)
                          for nm in ("saved@1", "saved@3")}
            out.setdefault("diffs_nospace", OrderedDict())[gid] = dn
        for ref_key, out_key in ((ref, "diffs"), (ref_sp, "diffs_space")):
            if not ref_key:
                continue
            dd = {}
            for rk, row in rows.items():
                if rk == ref_key or row["kind"] == "bound":
                    continue
                dd[rk] = {}
                a, b = rows[ref_key]["fold"][False], row["fold"][False]
                both = [t for t in sel if t["id"] in a and t["id"] in b]
                for nm in ("saved@1", "saved@3"):
                    dd[rk][nm] = diff_ci([a[t["id"]][nm][0] for t in both], [a[t["id"]][nm][1] for t in both],
                                         [b[t["id"]][nm][0] for t in both], [b[t["id"]][nm][1] for t in both], counts(len(both))) if both else None
            out.setdefault(out_key, OrderedDict())[gid] = dd
    # speed: the time of each answer in ms where the records have one
    out["speed"] = OrderedDict()
    for name, s in systems.items():
        ms = [r["ms"] for t in use if t["id"] in s["covered"] for r in s["recs"][t["id"]].values() if isinstance(r.get("ms"), (int, float))]
        if ms:
            a = np.array(ms)
            sp = {"answers": len(ms), "median_ms": float(np.median(a)), "mean_ms": float(a.mean()), "p90_ms": float(np.percentile(a, 90)),
                  "p99_ms": float(np.percentile(a, 99)), "max_ms": float(a.max())}
            e = [r["engine_ms"] for t in use if t["id"] in s["covered"] for r in s["recs"][t["id"]].values() if isinstance(r.get("engine_ms"), (int, float))]
            if e:
                sp["engine_median_ms"] = float(np.median(e))
            out["speed"][name] = sp
    out["boot"] = boot
    out["generated"] = datetime.datetime.now().isoformat(timespec="seconds")
    return out


# ---------------------------------------------------------------- the report

def pct(c, d=1):
    if not c:
        return "n/a"
    return "%.*f%% [%.*f, %.*f]" % (d, 100 * c["value"], d, 100 * c["lo"], d, 100 * c["hi"])


def pt(c):
    """A bare percentage for the summary table."""
    return "n/a" if not c else "%.1f" % (100 * c["value"])


def pp(c):
    if not c:
        return "n/a"
    return "%+.1f [%+.1f, %+.1f]" % (100 * c["value"], 100 * c["lo"], 100 * c["hi"])


def md_table(head, rows):
    out = ["| " + " | ".join(head) + " |", "|" + "|".join(["---"] + ["---:"] * (len(head) - 1)) + "|"]
    out += ["| " + " | ".join(r) + " |" for r in rows]
    return "\n".join(out)


def about_for(name, A):
    """The text parts of a system: its entry of about.json (a key that is the system's name, else the first entry whose `match`, a regular
    expression, fits it), else `generic`."""
    systems = A.get("systems") or {}
    if name in systems:
        return systems[name]
    for v in systems.values():
        if v.get("match") and re.search(v["match"], name):
            return v
    return A.get("generic", {})


def render(res, about):
    L = []
    A = about or {}
    order = A.get("platform_order") or []

    def plat(system):
        return about_for(system, A).get("platform") or "Other"

    def label(rk):
        r = res["rows"][rk]
        if r["kind"] == "bound":
            return r["label"]
        ap = about_for(r["system"], A).get("approximate")
        return r["label"] + (" (approximate)" if ap else "")

    # rows of a table in the order of the platforms, a row of its own naming each platform
    sysrows = [k for k in res["rows"] if res["rows"][k]["kind"] != "bound"]
    boundrows = [k for k in res["rows"] if res["rows"][k]["kind"] == "bound"]
    plats = [p for p in order if any(plat(res["rows"][k]["system"]) == p for k in sysrows)]
    plats += sorted({plat(res["rows"][k]["system"]) for k in sysrows} - set(plats))

    def grouped(fill, width, with_bounds=True):
        out = []
        for p in plats:
            body = [fill(k) for k in sysrows if plat(res["rows"][k]["system"]) == p]
            if any(r is not None for r in body):
                out.append(["**%s**" % p] + [""] * (width - 1))
                out += body
        if with_bounds:
            body = [fill(k) for k in boundrows]
            if any(r is not None for r in body):
                out.append(["**Bounds**"] + [""] * (width - 1))
                out += body
        return out

    L.append("# Grayling beside other programs that suggest words")
    L.append("")
    L.append(A.get("intro", "What is compared: what a person is shown while typing, and how many keys that would save them (evals/SPEC.md)."))
    L.append("")
    L.append("%d texts in the set, %d used (%d left out because a system could not type them, for every system, as SPEC.md says). A system has "
             "every text of a set and language or none: those that ran English only have no number for the 8 other languages (n/a). Intervals: "
             "95%%, bootstrap over texts (%d draws, seed 0)." % (res["texts_all"], res["texts_used"], len(res["texts_left_out"]), res["boot"]))
    if res["texts_left_out"]:
        L.append("")
        L.append("Left out: " + "; ".join("%s (%s)" % (i, ", ".join(m)) for i, m in res["texts_left_out"].items()))
    main = [g for g in ("messages_en", "sentences_en", "sentences_other") if g in res["tables"]]
    langs = [g for g in res["tables"] if g not in main]

    # ---- the summaries
    gl = {"messages_en": "messages EN", "sentences_en": "sentences EN", "sentences_other": "8 other languages"}

    def summary(key):
        head = ["system"]
        for g in main:
            head += ["%s saved@1" % gl[g], "saved@3", "right@1", "shown"]

        def fill(k):
            if k not in res["tables"][main[0]][key]:
                return None
            row = [label(k)]
            for g in main:
                c = res["tables"][g][key][k]
                if res["rows"][k]["kind"] == "bound":
                    row += [pt(c["saved@1"]), "", "", ""]
                else:
                    row += [pt(c["saved@1"]), pt(c["saved@3"]), pt(c["right@1"]), pt(c["shown"])]
            return row

        rows = [r for r in grouped(fill, len(head)) if r is not None]
        # a "Bounds" heading with no row under it is not kept
        return md_table(head, rows)

    if main:
        L += ["", "## Summary", "",
              "Percent of the keys saved (`saved@1`: the first suggestion alone; `saved@3`: the first three, a keyboard's strip) and, of the moments where "
              "something is shown, how often the first suggestion is right (`right@1`) and the share of moments where something is shown (`shown`). "
              "Letters compared as they are; intervals are in the tables below. n/a: the system has no record for those texts. Approximate: read from "
              "pictures by OCR. Grayling has one suggestion and the Tab key (the word, then the next word shown with it): its two `saved` columns are one number. "
              "**As each program works:** phone keyboards and some others put in a space by themselves after a suggestion (`auto_space` in each header), "
              "which saves the key for it. Grayling has two rows of each kind: *Tab without a space* (the released Grayling: Tab puts in the word and no space) "
              "and *space after Tab* (the app adds a space after a word that Tab takes, by the rules in `walk_tab` of `score.py`; the engine's suggestions "
              "are the same records, scored again)."]
        L += ["", summary("strict")]
        L += ["", "Texts: " + "; ".join("%s %d (%d characters)" % (gl[g], res["tables"][g]["texts"], res["tables"][g]["chars"]) for g in main) + "."]
        if all("nospace" in res["tables"][g] for g in main):
            L += ["", "## Summary: the space typed by the person, for every program", "",
                  "The same numbers as if no program put in a space by itself: each accepted suggestion is one key and every space is typed by the person "
                  "(Grayling's next word still brings the space it begins with, as one Tab puts it in). Because the free space is worth several points to the "
                  "programs that have it, both tables are reported (SPEC.md, Scoring). Grayling's rows are the same as above (its Tab adds no space); "
                  "`right@1` and `shown` change a little because the person's path through the text changes. The bounds are those with no free space. "
                  "Grayling's *space after Tab* rows are not repeated here: with every space typed they equal the *Tab without a space* rows."]
            L += ["", summary("nospace")]
            if res.get("diffs_nospace"):
                L += ["", "### Grayling (as it comes) minus each program, the space typed by the person", "",
                      "Percentage points of keys saved, paired bootstrap over the texts both have; above 0: Grayling saves more. Each cell: `saved@1` then `saved@3`."]
                head = ["against"] + [gl[g] for g in main]

                def dfill(rk):
                    if rk not in res["diffs_nospace"][main[0]]:
                        return None
                    return [label(rk)] + ["%s; %s" % (pp(res["diffs_nospace"][g][rk]["saved@1"]), pp(res["diffs_nospace"][g][rk]["saved@3"])) for g in main]
                rows = [r for r in grouped(dfill, len(head), with_bounds=False) if r is not None]
                L += ["", md_table(head, rows)]

    def main_table(gid, key):
        tab = res["tables"][gid]

        def fill(rk):
            c = tab[key][rk]
            if res["rows"][rk]["kind"] == "bound":
                return [label(rk), pct(c["saved@1"]), "", "", ""]
            return [label(rk), pct(c["saved@1"]), pct(c["saved@3"]), pct(c["right@1"]), pct(c["shown"])]
        return md_table(["system", "saved@1", "saved@3", "right@1", "shown"], grouped(fill, 5))

    L += ["", "## Keys saved and how often the first suggestion is right", "",
          "`saved@1`: keys saved with the first suggestion alone; `saved@3`: with the first three. `right@1`: of the moments where something is shown, "
          "the share whose first suggestion is right; `shown`: the share of moments where something is shown. Letters are compared as they are."]
    for gid in main:
        t = res["tables"][gid]
        L += ["", "### %s (%d texts, %d characters)" % (t["label"], t["texts"], t["chars"]), "", main_table(gid, "strict")]
    L += ["", "### Without regard to capitals", "", "A person may be happy with either: the same, capitals not compared."]
    for gid in main:
        t = res["tables"][gid]
        L += ["", "**%s**" % t["label"], "", main_table(gid, "nocase")]
    if langs:
        L += ["", "### By language (sentences)", "", "20 texts each: wide intervals."]
        for gid in langs:
            t = res["tables"][gid]
            L += ["", "**%s** (%d texts, %d characters)" % (t["label"], t["texts"], t["chars"]), "", main_table(gid, "strict")]
    L += ["", "## By letters typed", "", "`first@k`: the share of words (of at least k + 2 letters) whose first suggestion is right after k letters of the word; k = 0 is the next word."]
    for gid in main:
        t = res["tables"][gid]
        rows = grouped(lambda rk: [label(rk)] + [pct(t["strict"][rk]["first@%d" % k]) for k in KS], 6, with_bounds=False)
        L += ["", "**%s**" % t["label"], "", md_table(["system"] + ["k = %d" % k for k in KS], rows)]
    for key, title, who in (("diffs_space", "## Differences from Grayling with the space after Tab (as it comes)", "Grayling with the space after Tab, as it comes"),
                            ("diffs", "## Differences from Grayling, Tab without a space (as it comes)", "Grayling with Tab without a space, as it comes")):
        if not res.get(key):
            continue
        L += ["", title, "", "Keys saved, in percentage points: %s minus the row, paired bootstrap over the texts both have. Above 0: Grayling saves more." % who]
        for gid in main:
            if gid not in res[key]:
                continue
            d = res[key][gid]
            rows = [r for r in grouped(lambda rk: [label(rk), pp(d[rk]["saved@1"]), pp(d[rk]["saved@3"])] if rk in d else None, 3, with_bounds=False) if r is not None]
            L += ["", "**%s**" % res["tables"][gid]["label"], "", md_table(["against", "saved@1", "saved@3"], rows)]
    if res["speed"]:
        L += ["", "## Speed", "", "The time of each answer in ms, where the records have one: for Grayling the HTTP API on this computer (CPU only; the engine's own time beside it), "
              "for ibus-typing-booster and Presage the program's own call, for the iPhone the time from the end of the touch to the last change of the bar. These are not "
              "key-to-screen times and are not comparable across platforms (each ran on another machine, loaded with other jobs)."]
        rows = []
        for n, s in res["speed"].items():
            rows.append([n, str(s["answers"]), "%.0f" % s["median_ms"], "%.0f" % s["p90_ms"], "%.0f" % s["p99_ms"], "%.0f" % s["max_ms"], "%.0f" % s["engine_median_ms"] if "engine_median_ms" in s else "–"])
        L += ["", md_table(["system", "answers", "median", "p90", "p99", "max", "engine median"], rows)]
    L += ["", "## What each system is, and what was shown"]
    for p in plats:
        L += ["", "### %s" % p]
        for name, s in res["systems"].items():
            if plat(name) != p:
                continue
            h = s["header"]
            a = about_for(name, A)
            tot = s["totals"]
            L += ["", "#### %s" % a.get("title", name), ""]
            if a.get("approximate"):
                L += ["**Approximate:** %s." % a["approximate"], ""]
            if a.get("what"):
                L += [a["what"], ""]
            L.append("- Record: `%s`: %d texts, %d states, %d with something shown%s" % (s["path"], tot["texts"], tot["states"], tot["states_shown"],
                     "; %d text(s) could not be typed (left out for every system)" % tot["error_texts"] if tot["error_texts"] else ""))
            L.append("- Version: %s" % h.get("version"))
            L.append("- Device: %s; %s" % (h.get("device"), h.get("os")))
            L.append("- Run: %s; `auto_space` %s; read after %s ms" % (h.get("date"), h.get("auto_space"), h.get("wait_ms")))
            st = h.get("settings")
            if isinstance(st, dict):
                L.append("- Settings: " + "; ".join("%s: %s" % (k, v) for k, v in st.items()))
            elif isinstance(st, list):
                L.append("- Settings: " + "; ".join(str(v) for v in st))
            elif st:
                L.append("- Settings: %s" % st)
            if a.get("shows"):
                L.append("- What it shows: %s" % a["shows"])
            if h.get("notes"):
                L.append("- Notes: %s" % h["notes"])
    L += ["", "## What was not measured"]
    nm = A.get("not_measured", [])
    if isinstance(nm, dict):
        for k in ["All"] + [p for p in order if p in nm] + sorted(set(nm) - set(order) - {"All"}):
            if k in nm:
                L += ["", "**%s**" % ("All platforms" if k == "All" else k)] + ["- " + x for x in nm[k]]
    else:
        L += ["- " + x for x in nm]
    L += ["", "## Where the comparison is unfair"]
    for x in A.get("unfair", ["Phones' keyboards are made for thumbs and slips; they learn from their person, and so does Grayling, but nothing had been learnt."]):
        L.append("- " + x)
    L += ["", "## How it is scored", ""]
    L.append(A.get("method", "See evals/SPEC.md. A suggestion is right when putting it in gives the text up to a boundary; a person takes a suggestion that adds two "
                   "characters or more as soon as it is right; Grayling's number follows the Tab key."))
    return "\n".join(L) + "\n"


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--runs", default=os.path.join(HERE, "runs"))
    ap.add_argument("--texts", default=os.path.join(HERE, "data", "texts.jsonl"))
    ap.add_argument("--about", default=os.path.join(HERE, "about.json"))
    ap.add_argument("--out", default=HERE)
    ap.add_argument("--boot", type=int, default=BOOT)
    ap.add_argument("--lenient", action="store_true")
    a = ap.parse_args(argv)
    res = compute(a.runs, a.texts, a.boot, a.lenient)
    if res["problems"]:
        print("PROBLEMS (%d):" % len(res["problems"]), file=sys.stderr)
        for p in res["problems"][:12]:
            print("  " + p, file=sys.stderr)
        if len(res["problems"]) > 12:
            print("  … and %d more" % (len(res["problems"]) - 12), file=sys.stderr)
        if not a.lenient:
            return 1
    about = json.load(open(a.about, encoding="utf-8")) if os.path.exists(a.about) else {}
    md = render(res, about)
    with open(os.path.join(a.out, "results.json"), "w", encoding="utf-8") as f:
        json.dump(res, f, indent=1, ensure_ascii=False, default=str)
    with open(os.path.join(a.out, "report.md"), "w", encoding="utf-8") as f:
        f.write(md)
    print(md)
    return 0


if __name__ == "__main__":
    sys.exit(main())
