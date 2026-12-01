"""The texts of evals/data/texts.jsonl keep to the filter of SPEC.md."""
import json, os, re, sys, unicodedata
from collections import Counter

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import make_texts as M  # noqa: E402

PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "data", "texts.jsonl")
ROWS = [json.loads(l) for l in open(PATH, encoding="utf-8")]


def test_counts():
    c = Counter((r["set"], r["lang"]) for r in ROWS)
    assert c[("messages", "en")] == 60 and c[("sentences", "en")] == 60
    assert all(c[("sentences", l)] == 20 for l in ("es", "de", "fr", "pt", "it", "el", "pl", "tr"))
    assert len(ROWS) == 280 and len({r["id"] for r in ROWS}) == 280


def test_every_text_passes_the_filter():
    for r in ROWS:
        t = r["text"]
        assert M.clean(t, r["lang"]) == t, r
        assert 40 <= len(t) <= 140 and unicodedata.is_normalized("NFC", t) and "  " not in t and t == t.strip()
        assert not re.search(r"www|http|@|[\n\t]", t)
        assert all(len(w) <= 25 for w in re.findall(r"[^\W\d_]+", t))


def test_clean_rules():
    ok = "Do you have any information about the Commodore 64?"
    assert M.clean(ok, "en") == ok
    assert M.clean("Short one.", "en") is None                                  # under 40
    assert M.clean("It’s “quoted” text that is long enough to pass the filter.", "en") == "It's \"quoted\" text that is long enough to pass the filter."
    assert M.clean("Visit www.example.com for the information about this thing.", "en") is None
    assert M.clean("Here is an email me@example.org that is long enough to pass.", "en") is None
    assert M.clean("Two  spaces in the middle of a sentence that is long enough.", "en") is None
    assert M.clean("Line one of the text that is long\nline two of the text goes on.", "en") is None
    assert M.clean("Emoji in a text that is long enough to pass the filter 😀 yes.", "en") is None
    assert M.clean("Ένα κείμενο στα ελληνικά που είναι αρκετά μεγάλο για να περάσει.", "en") is None   # wrong script
    assert M.clean("Ένα κείμενο στα ελληνικά που είναι αρκετά μεγάλο για να περάσει.", "el")
    assert M.clean("A" * 26 + " is a word that is too long for the filter to pass it.", "en") is None
    cut = M.clean("word " * 40 + "end", "en")                                   # over 140: cut at the last word that fits
    assert cut == ("word " * 28).strip() and len(cut) == 139
