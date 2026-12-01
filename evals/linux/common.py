"""Shared by the drivers of the Linux programs (run inside the container)."""
import json, os, sys


def cur_word(prefix):
    """The word being typed (as evals/score.py defines it)."""
    i = len(prefix)
    while i > 0 and (prefix[i - 1].isalnum() or prefix[i - 1] in "'-’"):
        i -= 1
    w = prefix[i:]
    j = 0
    while j < len(w) and not w[j].isalnum():
        j += 1
    return w[j:]


def texts_of(argv):
    """argv: [prog, texts.jsonl, outdir, date, optional limit]"""
    texts = [json.loads(l) for l in open(argv[1], encoding="utf-8") if l.strip()]
    if len(argv) > 4 and int(argv[4]):
        texts = texts[: int(argv[4])]
    return texts, argv[2], argv[3]


def write_run(out, system, header, recs, errors=()):
    d = os.path.join(out, system)
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, header["date"] + ".jsonl"), "w", encoding="utf-8") as f:
        f.write(json.dumps(header, ensure_ascii=False) + "\n")
        for r in recs:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
        for i, e in errors:
            f.write(json.dumps({"id": i, "error": e}, ensure_ascii=False) + "\n")
