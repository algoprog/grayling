#!/usr/bin/env python3
"""Word lists for finishing the word being typed: the likely whole words that begin with the letters typed, with how often they are used.

Two steps (Python 3.10+, numpy, tokenizers and regex; reads the pretraining text, never changes it):

  count  python3 build_wordlist.py count --data DIR --tokenizer FILE --counts DIR [--langs eng_Latn,spa_Latn] [--max-tokens N] [--threads 8]
         DIR is the pretraining folder of the research (web_<config>[_b].train.{tok,off}.npy shards of Qwen3.5 token ids, one document each,
         and manifest.json that says which languages a config holds); FILE is the tokenizer.json of the model release. The documents are
         decoded and the words counted: runs of letters (and marks) with an apostrophe or a hyphen inside, at most 24 characters, only
         letters of the language's script (a Latin-script word in a Greek text is not counted), counted by their lower-case form with the
         casing seen most often. Languages written without spaces (Chinese, Japanese, Thai, Lao, Khmer, Burmese, Tibetan) get no list.
         `--max-tokens` counts a sample (the first N tokens of each language); the default is all of it. One file counts/<FLORES code>.tsv.gz
         (key, form, count; counts under 2 left out) for each language.
  pack   python3 build_wordlist.py pack --counts DIR --out FILE [--min-count 5] [--max-words 150000] [--min-words ...]
         keeps, for each language, the words seen at least `--min-count` times, the `--max-words` commonest at most, and writes one file
         (format below) that the engine reads (`Engine.load(..., words=FILE)` in the Python package, `Engine::load_word_list`). With `--budget-mb` the
         count is raised, the same for every language, until the file is that small: the larger a language's text, the more words it keeps.

File format "GRWL" 1 (little endian):
  magic b"GRWL", u8 version = 1, u16 languages; then for each language: u8 length and the FLORES code (utf-8), u64 offset of its section from
  the start of the file, u32 length of the section, u32 number of words. A code that has no section of its own repeats another's offset.
  A section holds the words sorted by their lower-case form (utf-8 bytes), each as: varint shared (bytes shared with the word before), varint
  suffix length * 4 + casing, the suffix bytes, [varint mask when the casing is 3], u8 q. Casing: 0 as the key, 1 first letter capital,
  2 all capitals, 3 the capitals are the bits of the mask (bit i: letter i). q = round(8 * log2(count)): the frequency is 2^(q / 8).
"""
import argparse
import gzip
import json
import math
import os
import struct
import sys
import time
import unicodedata
from collections import Counter
from multiprocessing import Pool

import numpy as np
import regex

WORD = regex.compile(r"[\p{L}\p{M}]+(?:['’\-][\p{L}\p{M}]+)*")
MAX_CHARS = 24
CHUNK_TOKENS = 3_000_000
# script tag of a FLORES code -> the first word of the Unicode names of its letters
SCRIPTS = {"Latn": {"LATIN"}, "Arab": {"ARABIC"}, "Cyrl": {"CYRILLIC"}, "Deva": {"DEVANAGARI"}, "Beng": {"BENGALI"}, "Ethi": {"ETHIOPIC"},
           "Tfng": {"TIFINAGH"}, "Olck": {"OL"}, "Armn": {"ARMENIAN"}, "Geor": {"GEORGIAN"}, "Grek": {"GREEK"}, "Guru": {"GURMUKHI"},
           "Gujr": {"GUJARATI"}, "Knda": {"KANNADA"}, "Mlym": {"MALAYALAM"}, "Orya": {"ORIYA"}, "Sinh": {"SINHALA"}, "Taml": {"TAMIL"},
           "Telu": {"TELUGU"}, "Hang": {"HANGUL"}, "Hebr": {"HEBREW"}}
NO_SPACES = {"Hani", "Hans", "Hant", "Jpan", "Thai", "Laoo", "Khmr", "Mymr", "Tibt"}
_script_cache = {}


def script_of(ch):
    s = _script_cache.get(ch)
    if s is None:
        s = unicodedata.name(ch, "?").split()[0]
        _script_cache[ch] = s
    return s


def in_script(word, scripts):
    return all(unicodedata.category(c).startswith("M") or script_of(c) in scripts or c in "'-" for c in word)


def shards(data, config):
    out = []
    for name in ("web_%s" % config, "web_%s_b" % config):
        t, o = os.path.join(data, name + ".train.tok.npy"), os.path.join(data, name + ".train.off.npy")
        if os.path.exists(t) and os.path.exists(o):
            out.append((t, o))
    return out


def count_chunk(args):
    """Counter of the exact word forms in documents [a, b) of a shard."""
    tokfile, offfile, a, b, tokenizer = args
    tok = _TOK.get(tokenizer)
    if tok is None:
        from tokenizers import Tokenizer
        tok = _TOK[tokenizer] = Tokenizer.from_file(tokenizer)
    t = np.load(tokfile, mmap_mode="r")
    o = np.load(offfile)
    c = Counter()
    for i in range(a, b, 500):
        docs = [t[o[j]:o[j + 1]].tolist() for j in range(i, min(i + 500, b))]
        for text in tok.decode_batch(docs, skip_special_tokens=True):
            c.update(WORD.findall(text))
    return c


_TOK = {}


def chunks_of(o, limit):
    out, a, taken = [], 0, 0
    n = len(o) - 1
    while a < n and (limit <= 0 or taken < limit):
        b = a + 1
        while b < n and o[b] - o[a] < CHUNK_TOKENS:
            b += 1
        out.append((a, b))
        taken += int(o[b] - o[a])
        a = b
    return out


def cmd_count(a):
    man = json.load(open(os.path.join(a.data, "manifest.json")))["languages"]
    os.makedirs(a.counts, exist_ok=True)
    want = set(a.langs.split(",")) if a.langs else None
    t0 = time.time()
    with Pool(a.threads) as pool:
        for config, v in sorted(man.items()):
            codes = v["flores"]
            if want is not None and not (want & set(codes)):
                continue
            script = codes[0].split("_")[1]
            if script in NO_SPACES:
                print(config, "written without spaces: no list", flush=True)
                continue
            files = shards(a.data, config)
            if not files:
                print(config, "no text", flush=True)
                continue
            scripts = SCRIPTS.get(script)
            jobs, got = [], 0  # whole chunks of documents, until the sample (if any) is there
            for tokfile, offfile in files:
                o = np.load(offfile)
                for (x, y) in chunks_of(o, a.max_tokens - got if a.max_tokens > 0 else 0):
                    jobs.append((tokfile, offfile, x, y, a.tokenizer))
                    got += int(o[y] - o[x])
                if a.max_tokens > 0 and got >= a.max_tokens:
                    break
            forms = Counter()
            for c in pool.imap_unordered(count_chunk, jobs):
                forms.update(c)
            # by lower-case key: total, the commonest form
            total, best = Counter(), {}
            for form, n in forms.items():
                form = form.replace("’", "'")
                if len(form) > MAX_CHARS or (scripts and not in_script(form, scripts)):
                    continue
                key = form.lower()
                if len(key) != len(form):
                    continue
                total[key] += n
                if key not in best or n > best[key][1]:
                    best[key] = (form, n)
            kept = [(k, best[k][0], n) for k, n in total.items() if n >= 2]
            kept.sort(key=lambda r: -r[2])
            path = os.path.join(a.counts, codes[0] + ".tsv.gz")
            with gzip.open(path, "wt", encoding="utf-8") as f:
                for k, form, n in kept:
                    f.write("%s\t%s\t%d\n" % (k, form, n))
            print("%s %s: %d forms, %d words seen twice or more, %.0f s" % (config, codes, len(forms), len(kept), time.time() - t0), flush=True)
            for extra in codes[1:]:
                with open(os.path.join(a.counts, extra + ".alias"), "w") as f:
                    f.write(codes[0])


def varint(n):
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def casing(key, form):
    if form == key:
        return 0, None
    if form == key[:1].upper() + key[1:]:
        return 1, None
    if form == key.upper():
        return 2, None
    mask = 0
    for i, (k, f) in enumerate(zip(key, form)):
        if k != f:
            mask |= 1 << i
    return 3, mask


def section(rows):
    """rows: (key, form, count). -> bytes of one language's section."""
    ent = []
    for key, form, n in rows:
        c, mask = casing(key, form)
        # the form must be what the casing gives back
        if c == 3 and "".join(k.upper() if mask >> i & 1 else k for i, k in enumerate(key)) != form:
            continue
        ent.append((key.encode("utf-8"), c, mask, max(0, min(255, round(8 * math.log2(n))))))
    ent.sort(key=lambda e: e[0])
    out, prev = bytearray(), b""
    for kb, c, mask, q in ent:
        s = 0
        while s < len(kb) and s < len(prev) and kb[s] == prev[s]:
            s += 1
        suf = kb[s:]
        out += varint(s) + varint(len(suf) * 4 + c) + suf
        if c == 3:
            out += varint(mask)
        out.append(q)
        prev = kb
    return bytes(out), len(ent)


def cmd_pack(a):
    full = {}
    for fn in sorted(os.listdir(a.counts)):
        if fn.endswith(".tsv.gz"):
            rows = []
            with gzip.open(os.path.join(a.counts, fn), "rt", encoding="utf-8") as f:
                for line in f:
                    k, form, n = line.rstrip("\n").split("\t")
                    if int(n) < a.min_count or len(rows) >= a.max_words:
                        break  # sorted by count
                    rows.append((k, form, int(n)))
            if len(rows) >= a.min_words:
                full[fn[:-7]] = rows
    cut = a.min_count
    while True:
        langs = {c: [r for r in rows if r[2] >= cut] for c, rows in full.items()}
        langs = {c: r for c, r in langs.items() if len(r) >= a.min_words}
        secs = {c: section(r) for c, r in langs.items()}
        size = sum(len(s[0]) for s in secs.values())
        if not a.budget_mb or size <= a.budget_mb * 1e6:
            break
        cut = max(cut + 1, int(cut * 1.15))  # a count that is the same for every language: the larger a language's text, the more words it keeps
    print("words seen at least %d times (at most %d for a language)" % (cut, a.max_words))
    aliases = {}
    for fn in sorted(os.listdir(a.counts)):
        if fn.endswith(".alias"):
            target = open(os.path.join(a.counts, fn)).read().strip()
            if target in langs:
                aliases[fn[:-6]] = target
    secs = {c: section(r) for c, r in langs.items()}
    names = sorted(list(secs) + list(aliases))
    head = 4 + 1 + 2 + sum(1 + len(c.encode()) + 8 + 4 + 4 for c in names)
    offs, pos = {}, head
    for c in sorted(secs):
        offs[c] = pos
        pos += len(secs[c][0])
    with open(a.out, "wb") as f:
        f.write(b"GRWL" + bytes([1]) + struct.pack("<H", len(names)))
        for c in names:
            src = aliases.get(c, c)
            f.write(bytes([len(c.encode())]) + c.encode() + struct.pack("<QII", offs[src], len(secs[src][0]), secs[src][1]))
        for c in sorted(secs):
            f.write(secs[c][0])
    total = sum(len(s[0]) for s in secs.values())
    print("%d languages (%d with a list of their own), %d words, %.1f MB" % (len(names), len(secs), sum(s[1] for s in secs.values()), total / 1e6))
    for c in sorted(secs, key=lambda c: -secs[c][1])[:12]:
        print("  %s %d words %.2f MB" % (c, secs[c][1], len(secs[c][0]) / 1e6))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("count")
    c.add_argument("--data", required=True)
    c.add_argument("--tokenizer", required=True)
    c.add_argument("--counts", required=True)
    c.add_argument("--langs", default="")
    c.add_argument("--max-tokens", type=int, default=0)
    c.add_argument("--threads", type=int, default=8)
    p = sub.add_parser("pack")
    p.add_argument("--counts", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--min-count", type=int, default=5)
    p.add_argument("--max-words", type=int, default=150000)
    p.add_argument("--budget-mb", type=float, default=0, help="raise the count a word needs (the same for every language) until the lists take at most this")
    p.add_argument("--min-words", type=int, default=200)
    a = ap.parse_args()
    {"count": cmd_count, "pack": cmd_pack}[a.cmd](a)


if __name__ == "__main__":
    main()
