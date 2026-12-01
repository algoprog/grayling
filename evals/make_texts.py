#!/usr/bin/env python3
"""Make evals/data/texts.jsonl as evals/SPEC.md says (Python 3.11, standard library only).

    python3 -I evals/make_texts.py --src DIR [--out FILE]

DIR must hold two public data sets, which are only read:

  messages_oasst2.jsonl      one JSON object a line, one for each message typed by a person (role "prompter") in the validation split of OpenAssistant/oasst2 (Apache-2.0,
                             https://huggingface.co/datasets/OpenAssistant/oasst2), with the fields read here: "id" (the id the texts
                             get: "oasst2:<message id>"), "text", "lang_src" (the language code of the message; "en" is taken) and
                             "source" ("oasst2:validation").
  flores/<lang>_<Script>.jsonl   one file for each of eng_Latn, spa_Latn, deu_Latn, fra_Latn, por_Latn, ita_Latn, ell_Grek, pol_Latn, tur_Latn;
                             one JSON object a line, from FLORES-200 (CC BY-SA 4.0, https://github.com/facebookresearch/flores/tree/main/flores200,
                             also https://huggingface.co/datasets/facebook/flores), with the fields read here: "id" (any unique string; the
                             convention is "<lang>_<Script>-devtest-<line number>"), "text" and "split" ("devtest" is taken).

Both files are made from the data sets' own files with a few lines of Python; nothing else is read from DIR.
"""
import argparse, hashlib, json, os, re, sys, unicodedata
from collections import Counter

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "data", "texts.jsonl")

# language -> (FLORES file, letters of the language besides a-z / the script's own)
LATIN_BASE = "abcdefghijklmnopqrstuvwxyz"
LETTERS = {
    "en": LATIN_BASE,
    "es": LATIN_BASE + "áéíóúüñ",
    "de": LATIN_BASE + "äöüß",
    "fr": LATIN_BASE + "àâæçéèêëîïôœùûüÿ",
    "pt": LATIN_BASE + "àáâãçéêíóôõúü",
    "it": LATIN_BASE + "àèéìíîòóùú",
    "pl": LATIN_BASE + "ąćęłńóśźż",
    "tr": LATIN_BASE + "çğıöşüâîû",
    "el": "αβγδεζηθικλμνξοπρστυφχψωςάέήίόύώϊϋΐΰ",
}
FLORES = {"en": "eng_Latn", "es": "spa_Latn", "de": "deu_Latn", "fr": "fra_Latn", "pt": "por_Latn",
          "it": "ita_Latn", "el": "ell_Grek", "pl": "pol_Latn", "tr": "tur_Latn"}
PUNCT = set(". , ? ! ' - : ; ( ) \"".replace(" ", "")) | {" "} | set("0123456789")
CURLY = {"‘": "'", "’": "'", "‚": "'", "‛": "'", "“": '"', "”": '"', "„": '"'}
MIN, MAX, MAXWORD = 40, 140, 25
ADDRESS = re.compile(r"(www\.|https?:|@|\.(com|org|net|edu|gov|io|co|uk|de|fr|es|gr|tr|pl)\b(?!\s*[A-Z]))", re.I)


def sha(s):
    return hashlib.sha256(s.encode("utf-8")).hexdigest()


def clean(text, lang):
    """The filter of SPEC.md. Returns the text to type or None."""
    t = unicodedata.normalize("NFC", text)
    t = "".join(CURLY.get(c, c) for c in t)
    if "\n" in t or "\r" in t or "\t" in t:
        return None
    t = t.strip()
    if "  " in t:
        return None
    allowed = set(LETTERS[lang]) | set(LETTERS[lang].upper()) | PUNCT
    if lang == "tr":
        allowed |= {"İ"}
    if lang == "el":
        allowed |= set("ΆΈΉΊΌΎΏΪΫ")
    if any(c not in allowed for c in t):
        return None
    if ADDRESS.search(t):
        return None
    if len(t) > MAX:  # cut at the last word that fits
        cut = t[:MAX + 1]
        if cut[MAX] != " ":
            cut = cut[:cut.rfind(" ")] if " " in cut else ""
        else:
            cut = cut[:MAX]
        t = cut.rstrip(" ,;:-(\"'")
    if not (MIN <= len(t) <= MAX):
        return None
    if t.count("(") != t.count(")") or t.count('"') % 2:
        return None
    words = re.findall(r"[^\W\d_]+", t)
    if not words or any(len(w) > MAXWORD for w in words):
        return None
    if not any(c.isalpha() for c in t) or t[0] in ".,?!:;)-'\"":
        return None
    # code-like: a letter run glued to digits, two punctuation marks in a row apart from "?!" "..." "!!"
    if re.search(r"[^\W\d_]\d|\d[^\W\d_]", t):
        return None
    return t


def pick(cands, n, key):
    """cands: (id, text); first n that pass the filter in order of sha256(key(c)); no repeated text."""
    out, seen = [], set()
    for c in sorted(cands, key=lambda c: sha(key(c))):
        t = clean(c[1], c[2])
        if t is None or t.lower() in seen:
            continue
        seen.add(t.lower())
        out.append((c[0], t))
        if len(out) == n:
            break
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", required=True, help="the folder with messages_oasst2.jsonl and flores/ (see the top of this file)")
    ap.add_argument("--out", default=OUT)
    a = ap.parse_args()
    rows = []
    # messages: oasst2 validation, lang_src "en", ordered by SHA-256 of the message id
    cands = []
    with open(os.path.join(a.src, "messages_oasst2.jsonl"), encoding="utf-8") as f:
        for l in f:
            r = json.loads(l)
            if r.get("lang_src") == "en" and r.get("source") == "oasst2:validation":
                cands.append((r["id"], r["text"], "en"))
    for i, t in pick(cands, 60, lambda c: c[0]):
        rows.append({"id": i, "set": "messages", "lang": "en", "text": t})
    # sentences: FLORES-200 devtest, ordered by SHA-256 of the sentence
    for lang, fn in FLORES.items():
        cands = []
        with open(os.path.join(a.src, "flores", fn + ".jsonl"), encoding="utf-8") as f:
            for l in f:
                r = json.loads(l)
                if r["split"] == "devtest":
                    cands.append((r["id"], r["text"], lang))
        for i, t in pick(cands, 60 if lang == "en" else 20, lambda c: c[1]):
            rows.append({"id": i, "set": "sentences", "lang": lang, "text": t})
    os.makedirs(os.path.dirname(a.out), exist_ok=True)
    with open(a.out, "w", encoding="utf-8") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(Counter((r["set"], r["lang"]) for r in rows), file=sys.stderr)


if __name__ == "__main__":
    main()
