"""FUTO Keyboard draws its suggestion words without accessibility nodes. RunTest saved the strip of every state as a picture
(files/strip_<out>/<id-hash>_<n>.png) and a record with "crop": NAME and "s": []. This script (run in the gray-android container,
which has tesseract) reads the three slots of each picture and writes the records with "s" filled: middle, left, right; as RunTest's
filter does: only words, nothing that equals what is typed of the word.
usage (container, with the venv that has rapidocr-onnxruntime and scipy: /work/ocrvenv/bin/python): ocr_strip.py RECORDS.jsonl CROPDIR TEXTS.jsonl OUT.jsonl [--debug F.json] [--lexicon words.txt] [--rapid-cache earlier-F.json] [--corrections ocr/fu_corrections.json]"""
import hashlib, json, os, re, subprocess, sys, tempfile
from multiprocessing import Pool
from PIL import Image, ImageOps
import numpy as np

SLOTS = [(2, 272), (278, 554), (562, 828)]   # left, middle, right (x in the 830-pixel strip; the dividers are at 273 and 557)
TEXT_ROWS = 84                                # the small underline under a word is below this


def slot_image(img, k):
    a = np.asarray(img.convert("L"))[:TEXT_ROWS, SLOTS[k][0]:SLOTS[k][1]]
    return a


def ink(a):
    return (a > 110).sum()


_ENG = None


def _eng():
    global _ENG
    if _ENG is None:
        from rapidocr_onnxruntime import RapidOCR
        _ENG = RapidOCR(intra_op_num_threads=1, inter_op_num_threads=1)
    return _ENG


def _tess(arr, psm):
    im = Image.fromarray(255 - arr)
    ys, xs = np.where(arr > 110)
    im = im.crop((max(0, xs.min() - 10), max(0, ys.min() - 10), min(im.width, xs.max() + 10), min(im.height, ys.max() + 10)))
    im = ImageOps.expand(im.resize((im.width * 3, im.height * 3), Image.LANCZOS), border=40, fill=255)
    with tempfile.NamedTemporaryFile(suffix=".png") as f:
        im.save(f.name)
        r = subprocess.run(["nice", "-n", "10", "tesseract", f.name, "stdout", "--psm", str(psm), "-l", "eng"], capture_output=True, text=True)
    return r.stdout.strip()


def _rapid(arr):
    im = 255 - arr
    im = np.pad(im, ((30, 30), (30, 30)), constant_values=255)
    im = np.array(Image.fromarray(im).resize((im.shape[1] * 2, im.shape[0] * 2), Image.LANCZOS))
    r, _ = _eng()(np.stack([im] * 3, -1))
    return " ".join(x[1] for x in sorted(r, key=lambda x: x[0][0][0])).strip() if r else ""


def components(arr):
    """Number of separate groups of ink rows, top to bottom: a dotted 'i' (dot, gap, stem) has two, a bar has one."""
    rows = (arr > 110).any(axis=1).astype(int)
    return int(((rows[1:] == 1) & (rows[:-1] == 0)).sum() + rows[0])


def ocr(job):
    """The readings of one slot: {'rapid': ..., 't7': ..., 't8': ..., 'shape': 'bar'|'dotted'|None}. job = (key, array, rapid_cache_text or None)."""
    key, arr, cached = job
    ys, xs = np.where(arr > 110)
    if len(xs) == 0:
        return key, {}
    out = {"rapid": cached if cached is not None else _rapid(arr), "t7": _tess(arr, 7), "t8": _tess(arr, 8)}
    w = xs.max() - xs.min() + 1
    out["h"] = int(ys.max() - ys.min() + 1)
    if w <= 12:   # a single narrow stroke: "I" (one piece) or "i" (stroke and dot)
        out["shape"] = "dotted" if components(arr) >= 2 else "bar"
    return key, out


def norm(t):
    return t.replace("\u2019", "'").replace("\u2018", "'").strip()


def decide(reads, lex):
    """One text for a slot from the engines' readings: votes, plus a check against the word list."""
    if not reads:
        return ""
    if reads.get("shape") == "dotted": return "i"
    if reads.get("shape") == "bar": return "I"
    return _caps_fix(_decide(reads, lex), reads)


def _caps_fix(t, reads):
    """The engines read x-height words without ascenders ("so") as capitals ("SO"): capitals are cap-height tall (34+ pixels), x-height is ~26."""
    h = reads.get("h", 99)
    if len(t) >= 2 and t.isalpha() and t.isupper() and h <= 30:
        return t.lower()
    if len(t) == 1 and t.isalpha():
        # one letter: a, c, e, m, n, o, r, s, u, v, w, x, z have no ascender or descender: x-height (~25 px) if lower case, cap-height (~34) if capital
        if h <= 30:
            return t.lower()
        if t.lower() in "acemnorsuvwxz" and h >= 32:
            return t.upper()
    return t


def _decide(reads, lex):
    cands = {}
    for i, k in enumerate(("rapid", "t7", "t8")):
        t = norm(reads.get(k, ""))
        t = t.strip(".,;:") if k != "rapid" and t.strip(".,;:") and t.strip(".,;:") in {norm(reads.get(j, "")) for j in ("rapid", "t7", "t8")} else t
        if t:
            cands.setdefault(t, [0, i])[0] += 1
    best, bs = "", -1
    for t, (votes, first) in cands.items():
        score = votes * 2 + (3 if t.lower() in lex else 0) + (1 if t in lex else 0) - first * 0.01
        if score > bs:
            best, bs = t, score
    return best


WORD = re.compile(r"[\w'’\-\.,?!:;() \"]+")


def is_word(s):
    return bool(s) and WORD.fullmatch(s) is not None and any(c.isalnum() for c in s)


def unquote(s):
    return s.strip("\u201c\u201d\u2018\u2019\"'\u00ab\u00bb")


def main():
    recs_path, cropdir, texts_path, out_path = sys.argv[1:5]
    debug = sys.argv[sys.argv.index("--debug") + 1] if "--debug" in sys.argv else None
    lex = set()
    if "--lexicon" in sys.argv:
        lex = {w.strip().lower() for w in open(sys.argv[sys.argv.index("--lexicon") + 1], encoding="utf-8") if w.strip()}
    cache = {}
    if "--rapid-cache" in sys.argv:    # reuse earlier rapid readings of the same slot pictures (a --debug file of an earlier run)
        c = json.load(open(sys.argv[sys.argv.index("--rapid-cache") + 1], encoding="utf-8"))
        how0 = c.get("how", {})
        cache = {k: v for k, v in c["words"].items()}
    texts = {}
    for l in open(texts_path, encoding="utf-8"):
        if l.strip():
            t = json.loads(l); texts[t["id"]] = t["text"]
    recs = [json.loads(l) for l in open(recs_path, encoding="utf-8") if l.strip()]
    jobs, seen, per = [], set(), {}
    for r in recs:
        if "crop" not in r:
            continue
        im = Image.open(os.path.join(cropdir, r["crop"]))
        slots = []
        for k in range(3):
            a = slot_image(im, k)
            if ink(a) < 25:
                slots.append(None); continue
            h = hashlib.sha1(a.tobytes()).hexdigest()
            slots.append(h)
            if h not in seen:
                seen.add(h); jobs.append((h, a, cache.get(h)))
        per[r["crop"]] = slots
    print(len(per), "pictures,", len(jobs), "different slots to read", file=sys.stderr)
    with Pool(int(os.environ.get("OCR_PROCS", "6"))) as p:
        res = list(p.imap_unordered(ocr, jobs, chunksize=16))
    reads = dict(res)
    words = {k: decide(v, lex) for k, v in reads.items()}
    if "--corrections" in sys.argv:    # readings fixed by eye (slot hash -> word)
        words.update(json.load(open(sys.argv[sys.argv.index("--corrections") + 1], encoding="utf-8"))["corrections"])
    how = {"slots": len(reads), "rapid_disagrees_with_tesseract": sum(1 for v in reads.values() if v and norm(v["rapid"]) not in (norm(v["t7"]), norm(v["t8"])))}
    print("read:", how, file=sys.stderr)
    with open(out_path, "w", encoding="utf-8") as out:
        for r in recs:
            if "crop" in r:
                sl = per[r["crop"]]
                typed = texts[r["id"]][: r["n"]]
                part = re.split(r"[ \n]", typed)[-1]
                s = []
                for k in (1, 0, 2):
                    w = words.get(sl[k]) if sl[k] else None
                    if not w or not is_word(w):
                        continue
                    if part and unquote(w) == part:
                        continue
                    s.append(w)
                r = dict(r); r["s"] = s; r.pop("crop")
            out.write(json.dumps(r, ensure_ascii=False) + "\n")
    if debug:
        json.dump({"slots": per, "words": words, "reads": reads, "how": how}, open(debug, "w"), ensure_ascii=False)


if __name__ == "__main__":
    main()
