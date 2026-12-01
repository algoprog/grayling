"""The word list the FUTO OCR checks its readings against: the words that the other keyboards' strips showed (their run files) and the words of the English texts.
usage: python3 make_lexicon.py TEXTS.jsonl RUN_FILE... > lex.txt          (run files may be .gz)"""
import gzip, json, re, sys

words = {"i", "i'm", "i'd", "i'll", "i've", "a"}
for path in sys.argv[2:]:
    for l in (gzip.open if path.endswith(".gz") else open)(path, "rt", encoding="utf-8"):
        r = json.loads(l)
        for s in r.get("s", []):
            words.add(s.lower())
for l in open(sys.argv[1], encoding="utf-8"):
    r = json.loads(l)
    if r["lang"] == "en":
        for t in re.findall(r"[A-Za-z0-9'’\-]+", r["text"]):
            words.add(t.lower())
print("\n".join(sorted(words)))
