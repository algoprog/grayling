#!/usr/bin/env python3
"""Suggestions inside a text: places in messages with one to six words taken out, and how often the first guess is the word taken out
(server/suggest/py/hydor_suggest/infill.py, docs/plans/word-suggestions.md "Inside a text").

Both models read from the left, so the likely words are listed from the left (`infill.nbest`) and each is weighed by how well the text
after the caret follows it (`infill.fitting`: a share `directly` of the chance goes to "the first token of the text after the caret
comes right after this word"). `dump` asks the engine itself for each place (`Engine.suggest` with `after`), and takes what `nbest` listed
and what each word's row says about the text after out of the engine's own calls, so the dump is what the app computes. `report` mixes them
again with `infill.fitting` for each share `directly` and prints how often the first guess is right: from the left alone, and with the text
after, for the last word before the text and when more words are to come, and how many suggestions would show at a given precision.

    python scripts/inside.py dump --messages data/messages_oasst2.jsonl --model-dir $REL --llm-url http://127.0.0.1:8080 \\
        --surface chat --limit 1500 --out runs/inside/mid_oasst_0.jsonl --shard 0/6          # and 1/6 ... 5/6
    python scripts/inside.py report --results runs/inside/mid_oasst_*.jsonl

The messages are JSON lines with a `text` (and `lang`, `prev_agent` as in data/messages_oasst2.jsonl). A place: the typed letters (none,
one or two of a word), the words taken out are the ones after them up to the text that is kept (`rest`: how many are still to come).
The dump holds the words of the messages (`want`, the listed words): it stays on the computer; `report` prints numbers only.
"""
import argparse
import glob
import json
import os
import random
import re
import sys
import time
import unicodedata

os.environ.setdefault('CUDA_VISIBLE_DEVICES', '')
HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
ENGINE = os.path.join(ROOT, 'server', 'suggest', 'py')
WORDS_LISTED = 8                  # the words of `nbest` that are kept in the dump (it lists about five)
DIRECTLY = (0.0, 0.2, 0.3, 0.4, 0.5, 0.6, 0.8, 1.0)


def read_lines(path):
    with open(path, encoding='utf-8') as f:
        for line in f:
            if line.strip():
                yield json.loads(line)


def letters(s):
    """The word without what follows it (a comma, a full stop), to compare words."""
    return re.sub(r"[^\w’'\-]+$", '', s)


# ---- the dump ------------------------------------------------------------------------------------------------------------------------
def places(rows, rng, limit):
    """Places inside messages: {id, left, typed, word, suffix, rest, l, reply, lang}. In each message of nine words or more, 1 to 6 words
    in a row (mostly 1) are taken out after its third word; for each of them the first 0, 1 and 2 letters (up to the word's length - 1)."""
    out = []
    for r in rows:
        text = unicodedata.normalize('NFC', r['text'])
        if '```' in text:
            continue
        toks = [(m.start(), m.end()) for m in re.finditer(r'\S+', text)]
        if len(toks) < 9:
            continue
        k = rng.choices([1, 2, 3, 4, 5, 6], [.5, .2, .12, .08, .05, .05])[0]
        room = min(len(toks) - k - 1, 80)
        i = rng.randrange(2, room) if room > 2 else 2
        suffix = text[toks[i + k - 1][1]:]
        for j in range(k):
            s, e = toks[i + j]
            word = text[s:e]
            for n in ((0,) if len(word) < 2 else (0, 1) if len(word) < 4 else (0, 1, 2)):
                out.append({'id': f"{r['id']}:{i}:{j}:{n}", 'left': text[:s], 'typed': word[:n], 'word': word, 'suffix': suffix, 'rest': k - 1 - j,
                            'l': n, 'reply': r.get('prev_agent') or '', 'lang': r.get('lang')})
        if len(out) >= limit:
            break
    return out[:limit]


def cmd_dump(a):
    sys.path.insert(0, ENGINE)
    from hydor_suggest import infill
    from hydor_suggest.engine import Engine
    rng = random.Random(a.seed)
    rows = list(read_lines(a.messages))
    if a.langs:
        rows = [r for r in rows if r.get('lang') in set(a.langs.split(','))]
    if a.split and any(r.get('split') == a.split for r in rows):
        rows = [r for r in rows if r.get('split') == a.split]
    rng.shuffle(rows)
    k, n = (int(x) for x in a.shard.split('/'))
    items = places(rows, rng, a.limit)[k::n]
    e = Engine()
    e.load(a.model_dir, None, a.llm_url or None, a.threads, {})

    seen = {}
    real_nbest, real_fitting = infill.nbest, infill.fitting

    def nbest(row_fn, index, R, *args, **kw):                      # what the engine lists from the left
        t = time.perf_counter()
        words = real_nbest(row_fn, index, R, *args, **kw)
        seen.update(R=R, words=words, ms_nbest=(time.perf_counter() - t) * 1000)
        return words

    def fitting(words, row_fn, after_ids, *args, **kw):            # and how each word's row says the text after the caret follows
        seen['follows'] = [float(row_fn(w.path)[int(after_ids[0])]) for w in words[:WORDS_LISTED]] if len(after_ids) else []
        out = real_fitting(words, row_fn, after_ids, *args, **kw)
        seen['mixed'] = [(w.text, c) for w, c in out[:WORDS_LISTED]]
        return out
    infill.nbest, infill.fitting = nbest, fitting
    try:
        with open(a.out, 'w', encoding='utf-8') as f:
            for it in items:
                seen.clear()
                req = {'surface': a.surface, 'text': it['left'] + it['typed'], 'after': it['suffix'][:300],
                       'reply': it['reply'] if a.surface == 'chat' else ''}
                t = time.perf_counter()
                out = e.suggest(req)
                ms = (time.perf_counter() - t) * 1000
                R = seen.get('R', b'')
                words = [{'w': w.text[len(R):].decode('utf-8', 'ignore'), 'p': round(w.chance, 5), 'f': round(fl, 6)}
                         for w, fl in zip(seen.get('words', []), seen.get('follows', []))]
                f.write(json.dumps({'id': it['id'], 'l': it['l'], 'rest': it['rest'], 'want': it['word'][len(it['typed']):], 'plan': out['plan'],
                                    'lang': it['lang'], 'words': words, 'word': out['word'], 'conf': round(out['conf'], 5), 'theta': round(out['theta'], 4),
                                    'ms': round(ms), 'ms_nbest': round(seen.get('ms_nbest', 0.0))}, ensure_ascii=False) + '\n')
                f.flush()
    finally:
        infill.nbest, infill.fitting = real_nbest, real_fitting


# ---- the report ----------------------------------------------------------------------------------------------------------------------
def best(r, directly, infill, np):
    """(the word, its chance) the engine would show for this place at this share `directly`, mixed with the engine's own `fitting`."""
    ws = r['words']
    if not ws:
        return None, 0.0
    words = [infill.Word(w['w'].encode(), w['p'], (i,), w['p']) for i, w in enumerate(ws)]
    follows = [w['f'] for w in ws]
    ranked = infill.fitting(words, lambda path: np.array([follows[path[0]]], dtype=np.float32), [0], directly)
    w, c = ranked[0]
    return ws[w.path[0]]['w'], min(1.0, float(c))


def cmd_report(a):
    import numpy as np
    sys.path.insert(0, ENGINE)
    from hydor_suggest import infill
    files = [p for f in a.results for p in sorted(glob.glob(f))]
    R = [r for p in files for r in read_lines(p)]
    if not R:
        raise SystemExit('no results')
    plans = {p: sum(r['plan'] == p for r in R) for p in ('llm', 'mix', 'slm')}
    print(len(R), 'places; plans', plans, '; ms p50/p90', np.percentile([r['ms'] for r in R], [50, 90]).tolist(),
          '; nbest ms p50', float(np.percentile([r['ms_nbest'] for r in R], 50)))
    shares = [float(x) for x in a.directly.split(',')]
    selections = (('all', lambda r: True), ('last word before the text', lambda r: r['rest'] == 0), ('more words to come', lambda r: r['rest'] > 0),
                  ('no letters typed', lambda r: r['l'] == 0), ('letters typed', lambda r: r['l'] > 0))

    def hit(r, w):
        w = w.lstrip() if r['l'] == 0 else w
        return letters(w) == letters(r['want'])

    def curve(S, d):
        got, conf = [], []
        for r in S:
            w, c = best(r, d, infill, np)
            got.append(w is not None and hit(r, w))
            conf.append(c)
        return np.array(got, dtype=float), np.array(conf)

    def shown_at(got, conf, p):
        o = np.argsort(-conf)
        cum = np.cumsum(got[o]) / np.arange(1, len(o) + 1)
        k = np.flatnonzero(cum >= p)
        return (k[-1] + 1) / len(o) if len(k) else 0.0

    for name, f in selections:
        S = [r for r in R if f(r)]
        if not S:
            continue
        listed = np.mean([any(hit(r, w['w']) for w in r['words']) for r in S])
        print(f'== {name}: {len(S)} places; the right word is in the list {listed:.3f}')
        for d in shares:
            got, conf = curve(S, d)
            mark = '  (the engine\'s)' if abs(d - infill.DIRECTLY) < 1e-9 else '  (from the left alone)' if d == 0 else ''
            print(f'   directly {d:.1f}: first guess right {got.mean():.3f}   shown at precision .3 {shown_at(got, conf, .3):.3f}  .4 {shown_at(got, conf, .4):.3f}'
                  f'  .5 {shown_at(got, conf, .5):.3f}{mark}')
    if a.thresholds:
        for label, ps in ([('all files', files)] + ([(os.path.basename(p), [p]) for p in files] if a.per_file and len(files) > 1 else [])):
            S = [r for p in ps for r in read_lines(p)]
            for d in (0.0, infill.DIRECTLY):
                got, conf = curve(S, d)
                print(label, f'directly {d:.1f}', len(S), ' '.join(f'th {t}: shown {np.mean(conf >= t):.2f} right {got[conf >= t].mean() if (conf >= t).any() else 0:.2f};'
                                                                    for t in (float(x) for x in a.thresholds.split(','))))
    # what the engine itself showed
    engine_got = np.array([bool(r['word']) and hit(r, r['word']) for r in R], dtype=float)
    shown = np.array([r['conf'] >= r['theta'] and bool(r['word']) for r in R])
    print(f'the engine\'s own answers: first guess right {engine_got.mean():.3f}; shown at the thresholds it used {shown.mean():.3f}, '
          f'right when shown {engine_got[shown].mean() if shown.any() else 0:.3f}')


def main():
    p = argparse.ArgumentParser(description=__doc__.split('\n')[0], formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest='cmd', required=True)
    q = sub.add_parser('dump', help='ask the engine for each place')
    q.add_argument('--messages', required=True, help='JSON lines with a "text" (and "lang", "prev_agent")')
    q.add_argument('--model-dir', required=True, help='the release folder (hydor-suggest-49m)')
    q.add_argument('--llm-url', default='', help='a llama-server with Qwen3.5-0.8B-Base: without it the small model alone answers')
    q.add_argument('--surface', default='text', choices=('text', 'chat', 'doc'), help='chat reads the agent reply of each message')
    q.add_argument('--limit', type=int, default=1500, help='places (about three for each word taken out)')
    q.add_argument('--langs', default='', help='only these languages (FLORES codes, comma-separated)')
    q.add_argument('--split', default='test', help='the messages of this split, when the file has one')
    q.add_argument('--threads', type=int, default=2)
    q.add_argument('--shard', default='0/1', help='k/n: every n-th place, from the k-th')
    q.add_argument('--seed', type=int, default=5)
    q.add_argument('--out', required=True)
    q.set_defaults(fn=cmd_dump)
    q = sub.add_parser('report', help='how often the first guess is right, for each share `directly`')
    q.add_argument('--results', nargs='+', required=True, help='the files `dump` wrote (patterns are expanded)')
    q.add_argument('--directly', default=','.join(str(x) for x in DIRECTLY), help='the shares of the chance that go to the text after the caret')
    q.add_argument('--thresholds', default='.1,.23,.38,.57,.7', help='the confidences a table of shown and right is made at ("" for none)')
    q.add_argument('--per-file', action='store_true', help='that table for each file too')
    q.set_defaults(fn=cmd_report)
    a = p.parse_args()
    a.fn(a)


if __name__ == '__main__':
    main()
