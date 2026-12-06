#!/usr/bin/env python3
"""The word list of the sentence-correction gate (crates/grayling/src/correct/vocab.rs) from the research's `ft/data/vocab.json` (a JSON object whose keys are
the words that occur at least twice in the real sentences the adapter was made from): 40-bit hashes of the lower-cased words, sorted.
  make_vocab.py ft/data/vocab.json OUT.bin
Format: b"GLVOC1\\0\\0", the number of words as a little-endian u64, then 5-byte little-endian hashes in increasing order; the hash is FNV-1a (64 bit)
of the UTF-8 bytes of the word, shifted right by 24 bits."""
import hashlib, json, struct, sys


def h(word):
    x = 0xCBF29CE484222325
    for b in word.encode("utf-8"):
        x = ((x ^ b) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return x >> 24


if __name__ == "__main__":
    words = json.load(open(sys.argv[1], encoding="utf8"))
    hs = sorted({h(w.lower()) for w in words})
    with open(sys.argv[2], "wb") as f:
        f.write(b"GLVOC1\0\0" + struct.pack("<Q", len(hs)))
        for x in hs:
            f.write(struct.pack("<Q", x)[:5])
    print(len(words), "words,", len(hs), "hashes,", hashlib.sha256(open(sys.argv[2], "rb").read()).hexdigest())
