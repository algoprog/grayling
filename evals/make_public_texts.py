#!/usr/bin/env python3
"""Texts for the README's typing-saved numbers (Python 3.11, standard library only): public texts beyond the comparison of SPEC.md.

    python3 -I evals/make_public_texts.py --flores DIR --enron FILE --out-dir DIR

  --flores DIR   FLORES-200 as one file per language, `<code>.jsonl` (`id`, `lang`, `split`, `text`; the field `split` "devtest" is taken)
  --enron FILE   the 700 test emails of the model card, one JSON object a line (`id`, `text`), from corbt/enron-emails

Writes `public_flores.jsonl` (set "flores") and `public_enron.jsonl` (set "enron"), the form evals/data/texts.jsonl has (`id`, `set`, `lang`, `text`):

  * FLORES: every language of the files that is written with spaces (not Chinese, Japanese, Thai, Lao, Khmer, Burmese, Shan, Tibetan, Dzongkha,
    Cantonese: 193 of the 204), 5 devtest sentences each, as make_texts.py picks them: in the order of the SHA-256 of the sentence (hex digest of
    its UTF-8, ascending), the first 5; each cut after its 16th word.
  * Enron: 200 of the 700 emails, in the order of the SHA-256 of the id, the first 200 (the line breaks of the email kept), each cut after its 12th word.

No filter of letters: the text is typed as it stands (NFC, line ends as \\n, the ends trimmed).
"""
import argparse, hashlib, json, os, re, sys, unicodedata

NO_SPACES = {"Hani", "Hans", "Hant", "Jpan", "Thai", "Laoo", "Khmr", "Mymr", "Tibt"}
WORD = re.compile(r"\S+")


def sha(s):
    return hashlib.sha256(s.encode("utf-8")).hexdigest()


def clean(t):
    return unicodedata.normalize("NFC", t.replace("\r\n", "\n").replace("\r", "\n")).strip()


def first_words(t, n):
    """The text up to the end of its n-th word (whitespace-separated)."""
    ms = list(WORD.finditer(t))
    return t[:ms[n - 1].end()] if len(ms) >= n else t


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--flores", required=True)
    ap.add_argument("--enron", required=True)
    ap.add_argument("--out-dir", required=True)
    a = ap.parse_args()
    os.makedirs(a.out_dir, exist_ok=True)
    rows = []
    for fn in sorted(os.listdir(a.flores)):
        if not fn.endswith(".jsonl"):
            continue
        code = fn[:-6]
        if code.split("_")[1] in NO_SPACES:
            continue
        cands = []
        with open(os.path.join(a.flores, fn), encoding="utf-8") as f:
            for l in f:
                r = json.loads(l)
                if r["split"] == "devtest":
                    cands.append((r["id"], clean(r["text"])))
        seen = set()
        n = 0
        for i, t in sorted(cands, key=lambda c: sha(c[1])):
            if not t or "\n" in t or t in seen:
                continue
            seen.add(t)
            rows.append({"id": i, "set": "flores", "lang": code, "text": first_words(t, 16)})
            n += 1
            if n == 5:
                break
    with open(os.path.join(a.out_dir, "public_flores.jsonl"), "w", encoding="utf-8") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    langs = {r["lang"] for r in rows}
    print("flores: %d texts, %d languages, %d characters" % (len(rows), len(langs), sum(len(r["text"]) for r in rows)), file=sys.stderr)
    emails = []
    with open(a.enron, encoding="utf-8") as f:
        for l in f:
            r = json.loads(l)
            emails.append((r["id"], clean(r["text"])))
    out = [{"id": i, "set": "enron", "lang": "eng_Latn", "text": first_words(t, 12)} for i, t in sorted(emails, key=lambda e: sha(e[0]))[:200] if t]
    with open(os.path.join(a.out_dir, "public_enron.jsonl"), "w", encoding="utf-8") as f:
        for r in out:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    print("enron: %d texts, %d characters" % (len(out), sum(len(r["text"]) for r in out)), file=sys.stderr)


if __name__ == "__main__":
    main()
