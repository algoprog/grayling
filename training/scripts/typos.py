#!/usr/bin/env python3
"""Words typed wrong: the data, the numbers and the fits behind `typo.json` and `misspellings.json` of the engine
(server/suggest/py/hydor_suggest/fixes.py, docs/plans/word-suggestions.md "Words typed wrong").

Everything here runs on a CPU. The engine is the app's own code, found relative to this file; the small model is a release folder
(`grayling-49m`) and Qwen3.5-0.8B-Base is a running llama-server (`--llm-url`, as the app starts it: `-np 1 -c 2048`, one server per
process that asks, or let several shards share one: they only read). The steps, in order:

    data         the items: words typed wrong (real ones, and synthetic ones in 20 languages) and right words, as items.json
    edits        how real typos differ from the right word (the costs of the slips in chars.py come from these counts)
    features     for each item, what the engine computes for both plans (the small model alone; with Qwen3.5): the regression's inputs
    fit          the two logistic regressions into typo.json: the held-out report both ways first, then the fit on everything
    evaluate     what the engine shows (`want: fix`) on items it was never fitted on, for both plans
    report       the numbers of `evaluate`: fixed, wrong fixes, right words flagged, time
    open         at each letter of a word being typed, what the engine would offer (check_open), for typos and right words
    open-report  the numbers of `open`
    misspellings the list of common misspellings (`misspellings.json`) out of the corrections

Where the typos come from. The real ones are the corrections people committed on GitHub: the GitHub Typo Corpus (Hagiwara and Mita,
LREC 2020, https://aclanthology.org/2020.lrec-1.835/), of which the Hugging Face dataset `chirunder/github_typo_corrections` is a copy
(columns `text`, the line before the commit, and `correction`, the line after). Make its JSON lines of [text, correction]:

    python -c "import json,pyarrow.parquet as pq; \
t=pq.read_table('gh.parquet').to_pylist(); \
open('gh.jsonl','w',encoding='utf-8').writelines(json.dumps([r['text'],r['correction']],ensure_ascii=False)+'\\n' for r in t)"

where `gh.parquet` is `data/train-*.parquet` of the dataset (pip install pyarrow huggingface_hub; `huggingface-cli download
chirunder/github_typo_corrections --repo-type dataset`). The synthetic ones are made from the FLORES-200 dev sentences
(`data/flores/<lang>.jsonl` of this folder: `python data/flores.py`): one slip in one word, as real slips are distributed (`edits`). The
right words come from the same texts and from any JSON lines file with a `text` per line (and `lang`, `prev_agent` for the agent's reply
the message answers, as `data/messages_oasst2.jsonl` has them). A set made of your own writing is private: name it with `--private` where
a command prints words (`fit`, `report`, `open-report`) and only counts of it are printed; its words are in the items files on disk.

A whole run, on one computer with a llama-server at :8080 (about an hour for the 14,000 items and both plans on 6 processes):

    python scripts/typos.py data --out runs/typos --corrections gh.jsonl --flores data/flores \\
        --clean oasst=data/messages_oasst2.jsonl:4:2400 --clean enron=data/email_enron.jsonl:3:1200
    python scripts/typos.py features --items runs/typos/items.json --until 10300 --model-dir $REL --llm-url http://127.0.0.1:8080 \\
        --out runs/typos/d5_0.jsonl --shard 0/6            # and 1/6 ... 5/6
    python scripts/typos.py fit --features runs/typos/d5_*.jsonl --out typo.json --show-both .35 --show-small .55 --open-both .65 --open-small .72
    python scripts/typos.py evaluate --items runs/typos/items.json --from 10300 --model-dir $REL --llm-url http://127.0.0.1:8080 \\
        --out runs/typos/fe_0.jsonl --shard 0/6
    python scripts/typos.py report --results runs/typos/fe_*.jsonl
    python scripts/typos.py misspellings --corrections gh.jsonl --words words_alpha.txt --tokenizer $REL/tokenizer.json \\
        --wiki for_machines.txt --dicts dicts --texts clean --out misspellings.json

The features of items the list of misspellings knows are made without it (`--listed` puts it back): the list is a rule on top, built from
the same corrections, and the regression must not learn from it. `evaluate` shows the engine as it ships (`--no-listed` leaves the list out).

The list has three parts. The first is the one the engine had from the start (corrections committed at least five times on GitHub, words of
`words_alpha.txt` left out). The second adds what that left out although it is no word anywhere the list is used: corrections of three letters
(`teh`), and Wikipedia's lists of common misspellings (`--wiki`: the raw text of "Wikipedia:Lists of common misspellings/For machines",
https://en.wikipedia.org/w/index.php?title=Wikipedia:Lists_of_common_misspellings/For_machines&action=raw), each kept only when it is a word
of none of the Hunspell dictionaries of English and the languages the sentence correction knows (`--dicts`: a folder of .dic and .aff, as in
https://github.com/LibreOffice/dictionaries; pip install spylls) and is not written twice in their text (`--texts`: <lang>.train.txt and
<lang>.dev.txt of research/sentence-fix ft/data/clean), nor the beginning of longer words written twice in the English one (a word still being
typed is checked from its fourth letter: `noth` would be taken for `north` on the way to `nothing`). The third, `elsewhere`, names the entries of the first part that are words of one of
those languages after all (`adress` is Swedish, `curent` Romanian): the word fixer uses them only in English, but the whole-sentence gate,
which uses the list in every language, does not take them for misspellings.
"""
import argparse
import collections
import glob
import json
import os
import random
import re
import sys
import time
import unicodedata
import zlib

os.environ.setdefault('CUDA_VISIBLE_DEVICES', '')
HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
ENGINE = os.path.join(ROOT, 'server', 'suggest', 'py')

RATE = 0.02                                   # the share of words taken to be wrong (fixes.SLIP is minus its log, 1 in 50)
TYPO_WEIGHTS = {'gh': .7, 'syn': .3}          # what each set of typos counts for in the fit
CLEAN_WEIGHTS = {'gh': .4, 'oasst': .3, 'enron': .15, 'syn': .15}
FLORES_LANGS = {'eng_Latn': 'latin', 'deu_Latn': 'de', 'fra_Latn': 'fr', 'spa_Latn': 'latin', 'por_Latn': 'latin', 'ell_Grek': 'greek',
                'ita_Latn': 'latin', 'nld_Latn': 'latin', 'pol_Latn': 'latin', 'rus_Cyrl': 'cyr', 'tur_Latn': 'latin', 'swe_Latn': 'latin',
                'ron_Latn': 'latin', 'ces_Latn': 'latin', 'ukr_Cyrl': 'cyr', 'fin_Latn': 'latin', 'hun_Latn': 'latin', 'ind_Latn': 'latin',
                'vie_Latn': 'latin', 'swh_Latn': 'latin'}
KEYBOARDS = {'latin': ['qwertyuiop', 'asdfghjkl', 'zxcvbnm'], 'greek': [';ςερτυθιοπ', 'ασδφγηξκλ', 'ζχψωβνμ'],
             'cyr': ['йцукенгшщзхъ', 'фывапролджэ', 'ячсмитьбю'], 'de': ['qwertzuiopü', 'asdfghjklöä', 'yxcvbnm'],
             'fr': ['azertyuiop', 'qsdfghjklm', 'wxcvbn']}


# ---- small helpers ---------------------------------------------------------------------------------------------------------------
def isl(c):
    return unicodedata.category(c)[0] in 'LM'


def core(w):
    """(what comes before the letters, the letters, what follows) of a word with punctuation round it."""
    i, j = 0, len(w)
    while i < j and not isl(w[i]):
        i += 1
    while j > i and not isl(w[j - 1]):
        j -= 1
    return w[:i], w[i:j], w[j:]


def usable(w):
    """A word the engine looks at: two letters or more, letters and apostrophes, not in capitals, no capital inside."""
    return len(w) >= 2 and all(isl(c) or c in "'’" for c in w) and not (w.isupper() and len(w) > 1) and not any(c.isupper() for c in w[1:])


def osa(a, b):
    """The edit distance with swaps of two letters (optimal string alignment): each slip costs 1."""
    n, m = len(a), len(b)
    D = [[0] * (m + 1) for _ in range(n + 1)]
    for i in range(n + 1):
        D[i][0] = i
    for j in range(m + 1):
        D[0][j] = j
    for i in range(1, n + 1):
        for j in range(1, m + 1):
            D[i][j] = min(D[i - 1][j] + 1, D[i][j - 1] + 1, D[i - 1][j - 1] + (a[i - 1] != b[j - 1]))
            if i > 1 and j > 1 and a[i - 1] == b[j - 2] and a[i - 2] == b[j - 1]:
                D[i][j] = min(D[i][j], D[i - 2][j - 2] + 1)
    return D[n][m]


def read_lines(path):
    with open(path, encoding='utf-8') as f:
        for line in f:
            if line.strip():
                yield json.loads(line)


def shard_of(spec):
    k, n = (int(x) for x in spec.split('/'))
    if not 0 <= k < n:
        raise SystemExit(f'--shard k/n: 0 <= k < n, not {spec}')
    return k, n


class LlmError(Exception):
    """Replaced by the engine's own (hydor_suggest.llm.LlmError) when the engine is loaded."""


def engine_modules():
    global LlmError
    sys.path.insert(0, ENGINE)
    from hydor_suggest import fixes, vocab                       # noqa: E402
    from hydor_suggest.engine import Engine                      # noqa: E402
    from hydor_suggest.llm import dense_from_top, LlmError       # noqa: E402,F811
    return Engine, fixes, vocab, dense_from_top


def load_engine(a):
    Engine, fixes, vocab, dense_from_top = engine_modules()
    e = Engine()
    e.load(a.model_dir, None, a.llm_url or None, a.threads, {'fix': True})
    if not a.listed:
        e.scorer.listed = {}                                      # the list of misspellings is a rule on top of the scores
    return e, fixes, vocab, dense_from_top


def rows_for(e, vocab, dense_from_top, pr, slot, large=True):
    """small(path), large(path), and the memos: the rows of the small model and of Qwen3.5 after the text before the word, as the engine's
    `_fix` makes them."""
    rel = e.release
    runner = slot.runner.at(pr.slm_ids)
    memo, rows = {}, {}

    def small(path):
        p = memo.get(path)
        if p is None:
            p = memo[path] = vocab.spread(runner.logprobs(tuple(int(x) + vocab.NSPEC for x in path)), rel.eos)[0]
        return p

    def big(path):
        p = rows.get(path)
        if p is None:
            ids, lps = e.client.top_logprobs(pr.llm_prompt + list(path))
            p = rows[path] = dense_from_top(ids, lps, rel.V, small(path))
        return p
    return small, (big if large and e.client is not None else None), memo, rows


def plan_of(e, np, pr):
    _, lang, slot = e.choose_plan(pr.surface, pr.target_ids, np.concatenate([pr.agent_ids, pr.doc_ids]), True, pr.target_text,
                                  pr.agent_ctx or pr.doc_ctx)
    return lang, slot


def add_engine_args(p):
    p.add_argument('--model-dir', required=True, help='the release folder (grayling-49m)')
    p.add_argument('--llm-url', default='', help='a llama-server with Qwen3.5-0.8B-Base: without it only the small model is run')
    p.add_argument('--threads', type=int, default=2)
    p.add_argument('--shard', default='0/1', help='k/n: every n-th item, from the k-th')
    p.add_argument('--out', required=True)


# ---- data ----------------------------------------------------------------------------------------------------------------------
CODE = re.compile(r'[{}<>=\\|;`$@#_*~\[\]]|://|\(\)|->|&&')


def github_typos(path, rng):
    """One word typed wrong in a line of prose, from the corrections: {left, typed, gold, tail, right, d, latin}. Lines of code, lines
    that changed in more than one word, a word that is not letters, changes of more than two slips, and a typo and its right word seen
    before (case aside) are left out."""
    seen, out = set(), []
    for a, b in read_lines(path):
        if not a or not b or len(a) > 400:
            continue
        a, b = unicodedata.normalize('NFC', a.strip()), unicodedata.normalize('NFC', b.strip())
        a, b = re.sub(r'^[-*#/>.\s\d]+', '', a), re.sub(r'^[-*#/>.\s\d]+', '', b)
        if not a or not b or CODE.search(a) or CODE.search(b):
            continue
        wa, wb = a.split(), b.split()
        if len(wa) != len(wb) or not 6 <= len(wa) <= 60:
            continue
        diff = [i for i in range(len(wa)) if wa[i] != wb[i]]
        if len(diff) != 1:
            continue
        i = diff[0]
        pa, ca, sa = core(wa[i])
        pb, cb, sb = core(wb[i])
        if pa != pb or sa != sb or pa:
            continue
        if not ca or not cb or not all(isl(c) or c in "'’" for c in ca + cb):
            continue
        if len(cb) < 3 or len(ca) < 2 or ca.lower() == cb.lower():
            continue
        d = osa(ca, cb)
        if d > 2:
            continue
        if sum(isl(c) or c.isspace() for c in b) / len(b) < 0.88:
            continue
        key = (ca.lower(), cb.lower())
        if key in seen:
            continue
        seen.add(key)
        out.append({'left': ' '.join(wa[:i]), 'typed': ca, 'gold': cb, 'tail': sa, 'right': ' '.join(wa[i + 1:]), 'd': d,
                    'latin': all(ord(c) < 0x250 for c in ca + cb)})
    rng.shuffle(out)
    return out


def neighbours(name):
    keys = KEYBOARDS[name]
    pos = {c: (r, i + [0, .25, .75][r]) for r, row in enumerate(keys) for i, c in enumerate(row)}
    return {c: [d for d in pos if d != c and abs(pos[c][0] - pos[d][0]) <= 1 and abs(pos[c][1] - pos[d][1]) <= 1.1] for c in pos}


def slip(w, near_of, rng):
    """One slip in a word, in the shares real ones have (`edits`): a letter left out .34, two swapped .16, one too many .26 (the same
    again 40% of the time, else a key beside it), another letter .24 (a key beside it); the first letter less often."""
    n = len(w)
    for _ in range(30):
        kind = rng.choices(['miss', 'trans', 'extra', 'sub'], [.34, .16, .26, .24])[0]
        i = rng.choices(range(n), [.4 if k == 0 else 1 for k in range(n)])[0]
        c = w[i]
        base = unicodedata.normalize('NFD', c.lower())[0]
        near = near_of.get(c.lower()) or near_of.get(base) or []
        if kind == 'miss' and n >= 4:
            x = w[:i] + w[i + 1:]
        elif kind == 'trans' and i + 1 < n and w[i] != w[i + 1]:
            a, d = w[i], w[i + 1]
            if i == 0 and a.isupper():
                a, d = a.lower(), d.upper()
            x = w[:i] + d + a + w[i + 2:]
        elif kind == 'extra':
            e = c.lower() if rng.random() < .4 or not near else rng.choice(near)
            x = w[:i + 1] + e + w[i + 1:]
        elif kind == 'sub' and near:
            e = rng.choice(near)
            x = w[:i] + (e.upper() if c.isupper() else e) + w[i + 1:]
        else:
            continue
        if x.lower() != w.lower():
            return unicodedata.normalize('NFC', x)
    return None


def synthetic(flores, langs, per_lang, rng):
    """One typo and two right words in each of per_lang FLORES dev sentences of each language (a word of three letters or more, from the
    third word on, not in capitals)."""
    out = []
    for lang in langs:
        path = os.path.join(flores, f'{lang}.jsonl')
        if not os.path.exists(path):
            print(f'  no {path}: skipped', file=sys.stderr)
            continue
        near_of = neighbours(FLORES_LANGS.get(lang, 'latin'))
        rows = [r for r in read_lines(path) if r.get('split') == 'dev']
        rng.shuffle(rows)
        n = 0
        for r in rows:
            text = unicodedata.normalize('NFC', r['text'])
            good = []
            for i, m in enumerate(re.finditer(r'\S+', text)):
                w, st = m.group(), m.start()
                k = len(w)
                while k and not isl(w[k - 1]):
                    k -= 1
                c, s = w[:k], w[k:]
                if i >= 2 and len(c) >= 3 and all(isl(x) or x in "'’" for x in c) and not c.isupper() and not any(x.isupper() for x in c[1:]):
                    good.append((i, st, c, s))
            if len(good) < 4:
                continue
            picks = rng.sample(good, 3)
            i, st, c, s = picks[0]
            t = slip(c, near_of, rng)
            if not t:
                continue
            out.append({'id': f"{r['id']}:t", 'lang': lang, 'left': text[:st].rstrip(), 'typed': t, 'gold': c, 'tail': (s + ' ')[:1], 'kind': 'typo'})
            for i, st, c, s in picks[1:]:
                out.append({'id': f"{r['id']}:{i}", 'lang': lang, 'left': text[:st].rstrip(), 'typed': c, 'gold': None, 'tail': (s + ' ')[:1],
                            'kind': 'clean'})
            n += 1
            if n >= per_lang:
                break
    return out


def parse_source(spec, named):
    """[NAME=]FILE[:PER[:LIMIT]] -> (name, file, per, limit or None)."""
    name = None
    m = re.match(r'^(\w+)=(.+)$', spec)
    if m:
        name, spec = m.group(1), m.group(2)
    elif named:
        raise SystemExit(f'--clean NAME=FILE: {spec}')
    m = re.search(r':(\d+)(?::(\d+))?$', spec)
    per = limit = None
    if m:
        per, limit, spec = int(m.group(1)), int(m.group(2)) if m.group(2) else None, spec[:m.start()]
    return name or os.path.splitext(os.path.basename(spec))[0], spec, per, limit


def cmd_data(a):
    os.makedirs(a.out, exist_ok=True)
    items = []
    gh = github_typos(a.corrections, random.Random(a.seed)) if a.corrections else []
    print(f'{len(gh)} typos in prose out of the corrections ({sum(o["latin"] for o in gh)} in Latin letters)', file=sys.stderr)
    if gh:
        with open(os.path.join(a.out, 'gh_typos.json'), 'w', encoding='utf-8') as f:
            json.dump(gh, f, ensure_ascii=False)
    rng = random.Random(a.seed + 2)
    for k, o in enumerate([o for o in gh if usable(o['typed']) and usable(o['gold'])][:a.gh_typos]):
        L = o['left'] + (' ' if o['left'] else '')
        items.append({'id': f'gh{k}', 'group': f'gh{k}', 'set': 'gh', 'before': L + o['typed'] + o['tail'] + ' ', 'typed': o['typed'],
                      'gold': o['gold'], 'kind': 'typo', 'surface': 'text'})
        words = (L + o['gold'] + o['tail'] + ' ' + o['right']).split()
        pos = [i for i, w in enumerate(words) if usable(core(w)[1]) and not core(w)[0] and len(core(w)[2]) <= 1 and i != len(o['left'].split())]
        for i in rng.sample(pos, min(1, len(pos))):
            p, c, s = core(words[i])
            items.append({'id': f'gh{k}c{i}', 'group': f'gh{k}', 'set': 'gh', 'before': ' '.join(words[:i] + ['']) + c + s + ' ', 'typed': c,
                          'gold': None, 'kind': 'clean', 'surface': 'text'})
    if a.flores:
        for o in synthetic(a.flores, a.langs.split(','), a.per_lang, random.Random(a.seed + 1)):
            items.append({'id': o['id'], 'group': o['id'].split(':')[0], 'set': 'syn', 'lang': o['lang'],
                          'before': o['left'] + ' ' + o['typed'] + o['tail'].strip() + ' ', 'typed': o['typed'], 'gold': o['gold'],
                          'kind': o['kind'], 'surface': 'text'})
    for spec, named in [(s, False) for s in a.messages] + [(s, True) for s in a.clean]:
        name, path, per, limit = parse_source(spec, named)
        per, limit = per or a.per, limit or a.limit
        rows = list(read_lines(path))
        rng.shuffle(rows)
        n = 0
        for r in rows:
            text = unicodedata.normalize('NFC', r['text'])
            if '```' in text:
                continue
            toks = [(m.start(), m.group()) for m in re.finditer(r'\S+', text)]
            pos = [i for i, (st, w) in enumerate(toks)
                   if usable(core(w)[1]) and not core(w)[0] and len(core(w)[2]) <= 1 and '/' not in w and i < 150]
            for i in rng.sample(pos, min(per, len(pos))):
                p, c, s = core(toks[i][1])
                st = toks[i][0]
                items.append({'id': f'{name}{n}', 'group': f'{name}{n}', 'set': name, 'lang': r.get('lang'), 'before': text[:st] + c + s + ' ',
                              'typed': c, 'gold': None, 'kind': 'clean', 'surface': 'chat' if 'prev_agent' in r else 'text',
                              'reply': r.get('prev_agent') or ''})
                n += 1
            if n >= limit:
                break
    rng.shuffle(items)
    with open(os.path.join(a.out, 'items.json'), 'w', encoding='utf-8') as f:
        json.dump(items, f, ensure_ascii=False)
    print(len(items), 'items', dict(collections.Counter(f"{i['set']}/{i['kind']}" for i in items)))


# ---- how real typos differ from the right word -----------------------------------------------------------------------------------
def single_edit(t, w, near_keys, base_char, vowels):
    """The one edit that turns w (the right word) into t (what was typed): (kind, where, length of the longer), or None."""
    n, m = len(t), len(w)
    if n == m:
        d = [i for i in range(n) if t[i] != w[i]]
        if len(d) == 1:
            i = d[0]
            x, y = t[i], w[i]
            if x.lower() == y.lower():
                return 'case', i, n
            if base_char(x) == base_char(y):
                return 'diac', i, n
            if near_keys(x, y):
                return 'sub_adj', i, n
            if base_char(x) in vowels and base_char(y) in vowels:
                return 'vowel', i, n
            return 'sub', i, n
        if len(d) == 2 and d[1] == d[0] + 1 and t[d[0]] == w[d[1]] and t[d[1]] == w[d[0]]:
            return 'trans', d[0], n
        return None
    if n == m - 1:
        for i in range(m):
            if w[:i] + w[i + 1:] == t:
                if w[i] in "'’":
                    return 'miss_apos', i, m
                dbl = (i and w[i] == w[i - 1]) or (i + 1 < m and w[i] == w[i + 1])
                return ('miss_dbl' if dbl else 'miss'), i, m
    if n == m + 1:
        for i in range(n):
            if t[:i] + t[i + 1:] == w:
                if t[i] in "'’":
                    return 'extra_apos', i, n
                dbl = (i and t[i] == t[i - 1]) or (i + 1 < n and t[i] == t[i + 1])
                adj = (i and near_keys(t[i], t[i - 1])) or (i + 1 < n and near_keys(t[i], t[i + 1]))
                return ('extra_dbl' if dbl else 'extra_adj' if adj else 'extra'), i, n
    return None


def cmd_edits(a):
    sys.path.insert(0, ENGINE)
    from hydor_suggest.chars import VOWELS, base_char, near_keys
    rows = json.load(open(a.typos, encoding='utf-8'))
    c, first, tot = collections.Counter(), collections.Counter(), 0
    for o in rows:
        e = single_edit(o['typed'], o['gold'], near_keys, base_char, VOWELS)
        tot += 1
        k = e[0] if e else 'two+'
        c[k] += 1
        if e and e[1] == 0:
            first[k] += 1
    for k, v in c.most_common():
        print(f'{k:12} {v:6} {v / tot:.3f}  first-letter {first[k] / v:.3f}')


# ---- the features ------------------------------------------------------------------------------------------------------------------
def cmd_features(a):
    import numpy as np
    e, X, V, dense = load_engine(a)
    rel = e.release
    sc = X.Scorer({p: {**d, 'show': -1.0, 'open': -1.0} for p, d in e.scorer.plans.items()}, e.scorer.listed)       # every score is kept
    k, n = shard_of(a.shard)
    items = json.load(open(a.items, encoding='utf-8'))[:a.until or None][k::n]
    with open(a.out, 'w', encoding='utf-8') as f:
        for it in items:
            before, after = it['before'], it.get('after', '')
            t = X.word_at(before, after, False, False)
            r = {k_: it.get(k_) for k_ in ('id', 'group', 'typed', 'gold', 'kind', 'set', 'lang')}
            if t is None or t.typed != it['typed'] or not X.worth(t, before):
                r['skip'] = 'none' if t is None else 'other' if t.typed != it['typed'] else 'worth'
                f.write(json.dumps(r, ensure_ascii=False) + '\n')
                continue
            r['known'] = X.known(t.typed, [(it.get('reply') or '').lower()], [before[:t.start].lower(), t.tail.lower()])
            pr = e.prepare({'surface': it['surface'], 'text': before[:t.start], 'reply': it.get('reply') or ''})
            lang, slot = plan_of(e, np, pr)
            r['guess'] = lang
            small, large, memo, rows = rows_for(e, V, dense, pr, slot)
            t0 = time.perf_counter()
            x, y = {}, {}
            X.check_word(small, None, rel.chars, rel.index, e.encode, sc, t, None, x, lang)
            t1 = time.perf_counter()
            if 'x' in x and large is not None:
                try:
                    X.check_word(small, large, rel.chars, rel.index, e.encode, sc, t, None, y, lang)
                except LlmError:                                  # llama-server gave no probabilities for a prompt: no row of Qwen3.5 for this one
                    y = {}
            r.update(small={q: x.get(q) for q in ('x', 'word', 'typed_small', 'tokens')}, both={q: y.get(q) for q in ('x', 'word')},
                     rs=len(memo), rl=len(rows), ms_s=round((t1 - t0) * 1000), ms=round((time.perf_counter() - t0) * 1000), cap=t.typed[:1].isupper(),
                     first=not before[:t.start].strip() or before[:t.start].rstrip()[-1:] in '.!?:\n')
            f.write(json.dumps(r, ensure_ascii=False) + '\n')
            f.flush()


# ---- the fit -----------------------------------------------------------------------------------------------------------------------
def group_half(r):
    """Which half of the data an item is in: both of a pair (a typo and a right word of its line) are in the same one."""
    g = r.get('group') or r['id'].split('c')[0].split(':')[0]
    return zlib.crc32(g.encode()) % 2


def right_fix(r, word):
    return r['kind'] == 'typo' and bool(word) and word.lower() == r['gold'].lower()


def fit_rows(rs, plan):
    X, y, m = [], [], []
    for r in rs:
        d = r.get(plan) or {}
        if not d.get('x') or r.get('known'):
            continue
        X.append(d['x'])
        y.append(float(right_fix(r, d['word'])))
        m.append(r)
    import numpy as np
    return np.array(X), np.array(y), m


def logistic(X, y, w, l2=2e-3):
    """Weighted logistic regression by Newton steps on the standardised inputs, a small ridge on the weights; (weights, bias) in the inputs'
    own units."""
    import numpy as np
    mu = np.average(X, axis=0, weights=w)
    sd = np.sqrt(np.average((X - mu) ** 2, axis=0, weights=w)) + 1e-6
    Z = np.c_[(X - mu) / sd, np.ones(len(X))]
    th = np.zeros(Z.shape[1])
    w = w / w.sum()
    for _ in range(300):
        p = 1 / (1 + np.exp(-np.clip(Z @ th, -30, 30)))
        g = Z.T @ (w * (p - y)) + l2 * np.r_[th[:-1], 0]
        H = (Z * (w * p * (1 - p))[:, None]).T @ Z + l2 * np.diag(np.r_[np.ones(len(th) - 1), 0]) + 1e-9 * np.eye(len(th))
        s = np.linalg.solve(H, g)
        th -= s
        if np.abs(s).max() < 1e-9:
            break
    return th[:-1] / sd, float(th[-1] - (th[:-1] * mu / sd).sum())


def weights_of(rs, m, rate, tw, cw):
    import numpy as np
    nt = collections.Counter(r['set'] for r in rs if r['kind'] == 'typo')
    nc = collections.Counter(r['set'] for r in rs if r['kind'] == 'clean')
    return np.array([rate * tw[r['set']] / nt[r['set']] if r['kind'] == 'typo' else (1 - rate) * cw[r['set']] / nc[r['set']] for r in m])


def parse_weights(s):
    return {k: float(v) for k, v in (p.split('=') for p in s.split(',') if p)}


def cmd_fit(a):
    import numpy as np
    sys.path.insert(0, ENGINE)
    from hydor_suggest.fixes import FEATURES
    tw, cw = parse_weights(a.typo_weights), parse_weights(a.clean_weights)
    R = [r for f in a.features for p in glob.glob(f) for r in read_lines(p)]
    print(len(R), 'items; skipped:', collections.Counter(r.get('skip') for r in R).most_common(4))
    R = [r for r in R if 'skip' not in r]
    measure = set(a.only_measure.split(',')) if a.only_measure else set()
    fitted = [r for r in R if r['set'] not in measure]
    for st in {r['set'] for r in fitted}:
        if (st in {r['set'] for r in fitted if r['kind'] == 'typo'} and st not in tw) or (st in {r['set'] for r in fitted if r['kind'] == 'clean'} and st not in cw):
            raise SystemExit(f'set {st!r}: no weight (--typo-weights / --clean-weights), or name it in --only-measure')
    out = {}
    for plan in ('both', 'small'):
        use = [i for i, n in enumerate(FEATURES) if not (plan == 'small' and n == 'small_odds') and n != 'cost']
        # held out: fitted on one half and measured on the other, both ways (sets named in --only-measure are only ever measured)
        held = []
        for h in (0, 1):
            tr = [r for r in fitted if group_half(r) == h]
            te = [r for r in R if group_half(r) == 1 - h]
            Xa, ya, ma = fit_rows(tr, plan)
            Xb, yb, mb = fit_rows(te, plan)
            w, b = logistic(Xa[:, use], ya, weights_of(tr, ma, a.rate, tw, cw))
            held += list(zip(1 / (1 + np.exp(-(Xb[:, use] @ w + b))), mb))
        n_clean = sum(r['kind'] == 'clean' for r in R)
        for th in (float(t) for t in a.thresholds.split(',')):
            rep = {}
            for st in sorted({r['set'] for r in R if r['kind'] == 'typo'}):
                n = sum(r['set'] == st and r['kind'] == 'typo' for r in R)
                hit = [r for v, r in held if v >= th and r['set'] == st and r['kind'] == 'typo']
                ok = sum(right_fix(r, r[plan]['word']) for r in hit)
                rep[st] = (round(ok / n, 3), round((len(hit) - ok) / n, 3))
            flagged = [(r['set'], r['typed'], r[plan]['word']) for v, r in held if v >= th and r['kind'] == 'clean']
            shown = [f for f in flagged if f[0] not in set(a.private)]
            print(plan, th, 'fixed, wrong fix', rep, 'right words flagged', len(flagged), 'of', n_clean,
                  'by set', dict(collections.Counter(f[0] for f in flagged)), shown[:40] if th in (.35, .55) else '')
        Xa, ya, ma = fit_rows(fitted, plan)
        w, b = logistic(Xa[:, use], ya, weights_of(fitted, ma, a.rate, tw, cw))
        full = np.zeros(len(FEATURES))
        full[use] = w
        out[plan] = {'w': [round(float(x), 4) for x in full], 'b': round(float(b), 4)}
        print(plan, 'fitted on', len(Xa), 'words', dict(zip([FEATURES[i] for i in use], [round(float(x), 3) for x in w])), 'b', out[plan]['b'])
    out['both'].update(show=a.show_both, open=a.open_both)
    out['small'].update(show=a.show_small, open=a.open_small)
    nt = collections.Counter(r['set'] for r in fitted if r['kind'] == 'typo')
    nc = collections.Counter(r['set'] for r in fitted if r['kind'] == 'clean')
    note = a.fitted_on or (f'{sum(nt.values()):,} words typed wrong ({", ".join(f"{v:,} {k}" for k, v in sorted(nt.items()))}) and {sum(nc.values()):,} '
                           f'right words ({", ".join(f"{v:,} {k}" for k, v in sorted(nc.items()))}); {a.rate:.0%} of the words taken to be wrong')
    with open(a.out, 'w', encoding='utf-8') as f:
        json.dump({'features': FEATURES, 'plans': out, 'fitted_on': note}, f, ensure_ascii=False)
        f.write('\n')
    print('wrote', a.out)


# ---- what the engine shows ---------------------------------------------------------------------------------------------------------
def cmd_evaluate(a):
    e, X, V, dense = load_engine(a)
    k, n = shard_of(a.shard)
    items = json.load(open(a.items, encoding='utf-8'))[a.start:][k::n]
    with open(a.out, 'w', encoding='utf-8') as f:
        for it in items:
            req = {'surface': it['surface'], 'text': it['before'], 'reply': it.get('reply') or '', 'fix': True, 'want': 'fix'}
            r = {q: it.get(q) for q in ('id', 'group', 'typed', 'gold', 'kind', 'set', 'lang')}
            t = time.perf_counter()
            c0 = e.client.calls if e.client else 0
            r['both'] = e.suggest(req).get('fix') if e.client else None
            r['ms'] = round((time.perf_counter() - t) * 1000)
            r['qwen'] = (e.client.calls - c0) if e.client else 0
            client, e.client = e.client, None
            t = time.perf_counter()
            r['small'] = e.suggest(req).get('fix')
            r['ms_s'] = round((time.perf_counter() - t) * 1000)
            e.client = client
            f.write(json.dumps(r, ensure_ascii=False) + '\n')
            f.flush()


def cmd_report(a):
    import numpy as np
    R = [r for f in a.results for p in glob.glob(f) for r in read_lines(p)]
    private = set(a.private)
    print(len(R), 'items')
    plans = [p for p in ('both', 'small') if any(r.get(p) for r in R)]
    for plan in plans:
        for st in sorted({r['set'] for r in R if r['kind'] == 'typo'}):
            T = [r for r in R if r['kind'] == 'typo' and r['set'] == st]
            ok = sum(bool(r[plan]) and r[plan]['word'].lower() == r['gold'].lower() for r in T)
            wrong = sum(bool(r[plan]) for r in T) - ok
            print(plan, st, len(T), f'fixed {ok / len(T):.3f} wrong {wrong / len(T):.3f} of shown right {ok / max(1, ok + wrong):.3f}')
        C = [r for r in R if r['kind'] == 'clean']
        F = [r for r in C if r[plan]]
        print(plan, 'right words', len(C), dict(collections.Counter(r['set'] for r in C)), 'flagged', len(F), dict(collections.Counter(r['set'] for r in F)))
        print('   ', [(r['set'], r['typed'], r[plan]['word']) for r in F if r['set'] not in private][:60])
    L = collections.defaultdict(list)
    for r in R:
        if r['set'] == 'syn' and r['kind'] == 'typo' and plans:
            L[r['lang']].append(bool(r[plans[0]]) and r[plans[0]]['word'].lower() == r['gold'].lower())
    if L:
        print('fixed by language (synthetic typos):', {k: (round(float(np.mean(v)), 2), len(v)) for k, v in sorted(L.items(), key=lambda x: -np.mean(x[1]))})
    C = [r for r in R if r['kind'] == 'clean']
    T = [r for r in R if r['kind'] == 'typo']
    if C and T:
        print('ms (both plans) right words p50/p90/p99', np.percentile([r['ms'] for r in C], [50, 90, 99]), 'asked Qwen', round(float(np.mean([r['qwen'] > 0 for r in C])), 3),
              '| typos p50/p90', np.percentile([r['ms'] for r in T], [50, 90]), '| small alone right words p50/p90', np.percentile([r['ms_s'] for r in C], [50, 90]))


# ---- a word still being typed -------------------------------------------------------------------------------------------------------
def cmd_open(a):
    import numpy as np
    e, X, V, dense = load_engine(a)
    rel = e.release
    sc = X.Scorer({p: {**d, 'show': -1.0, 'open': -1.0} for p, d in e.scorer.plans.items()}, e.scorer.listed)
    X.OPEN_MARGIN = 0.0                                                     # every candidate's chance is recorded
    items = json.load(open(a.items, encoding='utf-8'))
    rng = random.Random(a.seed)
    ty = [i for i in items if i['kind'] == 'typo' and i['set'] == 'gh' and len(i['typed']) >= 5][:a.typos]
    cl = []
    for spec in a.clean.split(','):
        st, n = spec.split('=')
        cl += [i for i in items if i['kind'] == 'clean' and i['set'] == st and len(i['typed']) >= 5][:int(n)]
    items = ty + cl
    rng.shuffle(items)
    k, n = shard_of(a.shard)
    with open(a.out, 'w', encoding='utf-8') as f:
        for it in items[k::n]:
            w, before, g = it['typed'], it['before'], it['gold']
            head = before[:before.rfind(w)]
            first = 0
            if g:
                while first < min(len(w), len(g)) and w[first] == g[first]:
                    first += 1
            r = {q: it.get(q) for q in ('id', 'typed', 'gold', 'kind', 'set', 'lang')}
            r['steps'] = []
            pr = e.prepare({'surface': it['surface'], 'text': head, 'reply': it.get('reply') or ''})
            lang, slot = plan_of(e, np, pr)
            small, large, memo, rows = rows_for(e, V, dense, pr, slot)
            for j in range(max(4, (first + 1) if g else 4), len(w) + 1):
                t = X.word_at(head + w[:j], '', False, True)
                if t is None or not X.worth(t, head + w[:j]):
                    continue
                x, y = {}, {}
                X.check_open(small, None, rel.chars, rel.index, e.encode, sc, t, None, x, lang)
                if 'chance' in x and large is not None:
                    try:
                        X.check_open(small, large, rel.chars, rel.index, e.encode, sc, t, None, y, lang)
                    except LlmError:
                        y = {}
                r['steps'].append({'k': j, 'exact': x.get('exact'), 'small': [x.get('word'), x.get('chance')], 'both': [y.get('word'), y.get('chance')]})
            r['rs'], r['rl'] = len(memo), len(rows)
            f.write(json.dumps(r, ensure_ascii=False) + '\n')
            f.flush()


def cmd_open_report(a):
    import numpy as np
    R = [r for f in a.results for p in glob.glob(f) for r in read_lines(p)]
    T = [r for r in R if r['kind'] == 'typo']
    C = [r for r in R if r['kind'] == 'clean']
    private = set(a.private)
    print(len(T), 'typos', len(C), 'right words; rows read: small', round(float(np.mean([r['rs'] for r in R])), 1), 'large', round(float(np.mean([r['rl'] for r in R])), 1))
    for plan in ('both', 'small'):
        if not any(s[plan][1] is not None for r in R for s in r['steps']):
            continue
        for th in (float(t) for t in a.thresholds.split(',')):
            hit = wrong = early = saved = 0
            for r in T:
                f = next(((s['k'], s[plan][0]) for s in r['steps'] if s[plan][1] is not None and s[plan][1] >= th), None)
                if f:
                    if f[1] and f[1].lower() == r['gold'].lower():
                        hit += 1
                        early += f[0] < len(r['typed'])
                        saved += len(r['typed']) - f[0]
                    else:
                        wrong += 1
            fl = [(r['set'], r['typed'], f) for r in C if (f := next(((r['typed'][:s['k']], s[plan][0], round(s[plan][1], 2)) for s in r['steps']
                                                                        if s[plan][1] is not None and s[plan][1] >= th), None))]
            print(plan, th, f'typos: right word before or at its end {hit / len(T):.3f} (before the end {early / len(T):.3f}), wrong {wrong / len(T):.3f}; '
                  f'right words flagged {len(fl)}/{len(C)} = {100 * len(fl) / len(C):.2f}%', f'(letters saved {saved})',
                  [x for x in fl if x[0] not in private][:14] if th in (.8, .9) and plan == 'both' else '')


# ---- the list of common misspellings ---------------------------------------------------------------------------------------------------
ENDINGS = ('s', 'd', 'ed', 'ing', 'ly', 'es', 'r', 'n')
# (in the typed word, in the right one): a spelling that varies (British and American, endings) is no slip
VARIANTS = (('our', 'or'), ('or', 'our'), ('is', 'iz'), ('iz', 'is'), ('ys', 'yz'), ('yz', 'ys'), ('tre', 'ter'), ('ter', 'tre'), ('ogue', 'og'),
            ('og', 'ogue'), ('ence', 'ense'), ('ense', 'ence'), ('ce', 'se'), ('se', 'ce'), ('ae', 'e'), ('e', 'ae'), ('oe', 'e'), ('ey', 'ay'),
            ('ll', 'l'), ('l', 'll'), ('programme', 'program'))
VARIANT_PARTS = ('our', 'or', 'is', 'iz', 'ys', 'yz', 'tre', 'ter', 'ogue', 'og', 'ence', 'ense', 'ce', 'se', 'ae', 'e', 'oe', 'ey', 'programme')
DOUBLED = re.compile(r'(cancel|model|travel|label|signal|channel|level|marshal|fulfil|enrol|instal|total|initial|equal|dial|jewel|fuel|program)')
# read by hand after the first run of the script: misspellings seen fewer times than --min that are worth having, and entries that are not
ADD = 'wether accomodate succesful langauge preceeding psuedo immediatly refered relevent excercise untill inadvertantly desireable analagous lifecyle ocurred identifer endianess'.split()
DROP = {'kaystack', 'simpy', 'usin', 'montain', 'spinanker', 'furter'}
PROJECT_WORDS = {'kubernetes', 'javascript', 'github', 'docker', 'middleware', 'typescript', 'postgres'}
# the Hunspell dictionaries of the second part (file names without .dic/.aff): English, and the languages of the sentence correction written
# in Latin letters (Greek, Russian and Ukrainian cannot hold an English misspelling); German also with a capital (its nouns)
DICTS = {'en': ('en_US', 'en_GB', 'en_CA', 'en_AU'), 'de': ('de_DE_frami', 'de_AT_frami', 'de_CH_frami'), 'es': ('es_ES',), 'fr': ('fr_FR',),
         'it': ('it_IT',), 'pt': ('pt_PT', 'pt_BR'), 'pl': ('pl_PL',), 'tr': ('tr_TR',), 'cs': ('cs_CZ',), 'nl': ('nl_NL',), 'sv': ('sv_SE',),
         'ro': ('ro_RO',)}
# read by hand: a dictionary's root that is no word of its own (no "teh" in 45,000 Turkish sentences of the text samples)
ROOTS = {'teh': 'tr'}


def variant(x, y):
    """Whether the two differ as spellings of one word do (an ending, British against American), which is no misspelling."""
    if any(x + s == y or y + s == x for s in ENDINGS):
        return True
    for p, q in VARIANTS:
        for m in re.finditer(p, x):
            if x[:m.start()] + q + x[m.end():] == y and p in VARIANT_PARTS:
                return p not in ('ce', 'se') or x.endswith(p)
    if re.sub('ll', 'l', x) == re.sub('ll', 'l', y) and x != y and re.search(r'l+(ed|ing|er|ation|or|ors|ment|ments|y|s)?$', x) and DOUBLED.search(x):
        return True
    return False


def dictionary_words(folder, words):
    """{language: the words of `words` that its Hunspell dictionaries hold}"""
    from spylls.hunspell import Dictionary
    from spylls.hunspell.data import aff
    post = aff.RepPattern.__post_init__

    def safe(self):                                                       # a REP pattern that is no regular expression (in one dictionary)
        try:
            post(self)
        except re.error:
            self.regexp = re.compile(re.escape(self.pattern))
    aff.RepPattern.__post_init__ = safe
    out = {}
    for lang, names in DICTS.items():
        hit = set()
        for name in names:
            d = Dictionary.from_files(os.path.join(folder, name))
            hit |= {w for w in words if w not in hit and (d.lookup(w) or (lang == 'de' and d.lookup(w.capitalize())))}
        out[lang] = hit
        print(lang, len(hit), 'of', len(words), 'are words of', ', '.join(names), file=sys.stderr)
    return out


def text_counts(folder, words):
    """{language: how often each of `words` stands in its text sample}, for the languages with one (English left out)"""
    out, T = {}, re.compile(r'\w+')
    for lang in DICTS:
        files = [os.path.join(folder, f'{lang}.{s}.txt') for s in ('train', 'dev')]
        if lang == 'en' or not all(os.path.exists(f) for f in files):
            continue
        c = collections.Counter()
        for f in files:
            for line in open(f, encoding='utf-8'):
                c.update(w for w in T.findall(line.lower()) if w in words)
        out[lang] = c
    return out


def read_wiki(path):
    """Wikipedia's list for machines: {misspelling: [corrections]}, misspellings in lower-case letters only"""
    out = {}
    for line in open(path, encoding='utf-8'):
        m = re.match(r'^\s*([a-z]+)->(.+?)\s*$', line)
        if m:
            ys = [y.strip() for y in m.group(2).split(',') if re.fullmatch(r"[a-z][a-z' -]*[a-z]", y.strip())]
            if ys:
                out[m.group(1)] = ys
    return out


def cmd_misspellings(a):
    from tokenizers import Tokenizer
    tok = Tokenizer.from_file(a.tokenizer)
    W = re.compile(r'[A-Za-z]+')
    pairs, seen, word_right = collections.Counter(), set(), collections.Counter()
    for line in read_lines(a.corrections):
        t, c = line
        if not t or not c or len(t) > 600:
            continue
        wa, wb = W.findall(t), W.findall(c)
        for w in wb:
            word_right[w.lower()] += 1
        if len(wa) != len(wb):
            continue
        d = [i for i in range(len(wa)) if wa[i] != wb[i]]
        if len(d) != 1:
            continue
        x, y = wa[d[0]].lower(), wb[d[0]].lower()
        if x == y or len(x) < 3:
            continue
        key = (x, y, c[:60])
        if key in seen:
            continue
        seen.add(key)
        pairs[(x, y)] += 1
    by = collections.defaultdict(collections.Counter)
    for (x, y), n in pairs.items():
        by[x][y] += n
    out, short = {}, {}
    for x, c in by.items():
        y, n = c.most_common(1)[0]
        if n < 3 or n / sum(c.values()) < .8 or pairs.get((y, x), 0) / n > .1:
            continue                                                      # seen rarely, corrected to different words, or corrected both ways
        if osa(x, y) > 2 or len(y) < 3 or not y.isalpha():
            continue
        if len(tok.encode(' ' + x, add_special_tokens=False).ids) < 2 and n < 12:
            continue                                                      # a word the tokenizer knows
        if word_right[x] > 0.15 * n and word_right[x] > 1:
            continue                                                      # stands in corrected lines: a word or a name
        if word_right[y] < 8 or variant(x, y):
            continue
        (out if len(x) >= 4 and len(y) >= 4 else short)[x] = (y, n)        # the first part had four letters at least
    words = {w.strip() for w in open(a.words, encoding='utf-8')}
    keep = {}
    for x, (y, n) in out.items():
        if n < a.min or x in words:                                       # a word of its own
            continue
        if y not in words and y not in PROJECT_WORDS:
            continue
        keep[x] = (y, n)
    for x in ADD:
        if x in out:
            keep[x] = out[x]
    keep = {x: v for x, v in keep.items() if x not in DROP and len(x) >= 4 and not (x + 'e' == v[0] and len(x) <= 5)}
    first = len(keep)
    elsewhere, why = {}, collections.Counter()
    if a.dicts:                                                           # the second and third parts
        more = {x: (y, n) for x, (y, n) in {**out, **short}.items() if x not in keep and n >= a.min and x not in DROP}
        wiki = read_wiki(a.wiki) if a.wiki else {}
        for x, ys in wiki.items():
            if x in keep or x in more or len(x) < 3:
                continue
            y = max(ys, key=lambda y: (pairs.get((x, y), 0), -ys.index(y)))   # the one most corrected to on GitHub, else the first
            if not variant(x, y):
                more[x] = (y, sum(by[x].values()))
        more = {x: v for x, v in more.items() if not (x + 'e' == v[0] and len(x) <= 5)}
        look = set(more) | set(keep) | {w for y, _ in more.values() for w in y.replace('-', ' ').split()}
        D = dictionary_words(a.dicts, sorted(look))
        C = text_counts(a.texts, look) if a.texts else {}
        begins = collections.Counter()                                    # a word still being typed passes through its beginnings (4 letters on)
        if a.texts:
            starts = {x for x in more if len(x) >= 4}
            for s in ('train', 'dev'):
                for line in open(os.path.join(a.texts, f'en.{s}.txt'), encoding='utf-8'):
                    for w in re.findall(r'[a-z]+', line.lower()):
                        begins.update(w[:k] for k in range(4, len(w)) if w[:k] in starts)

        def words_of(x):                                                  # the languages x is a word of: a dictionary's, or twice in a text
            return sorted({lang for lang, d in D.items() if x in d and ROOTS.get(x) != lang} | {lang for lang, c in C.items() if c[x] >= 2})
        for x, (y, n) in sorted(more.items()):
            if not all(w in D['en'] or w in PROJECT_WORDS for w in y.replace('-', ' ').split()):
                why['the right one no English word'] += 1
            elif words_of(x):
                why['a word of ' + ('English' if 'en' in words_of(x) else 'another language')] += 1
            elif begins[x] >= 2:
                why['the beginning of longer English words'] += 1
            else:
                keep[x] = (y, n)
        elsewhere = {x: words_of(x) for x in sorted(keep) if words_of(x)}
        print('second part:', len(keep) - first, 'of', len(more), 'candidates;', dict(why), '; third part (words elsewhere):', len(elsewhere))
    rows = [f'"{x}":"{y}"' for x, (y, n) in sorted(keep.items())]
    text = ('{"source":"corrections committed at least %s times on GitHub (github-typo-corpus, Hagiwara and Mita 2020): a word typed wrong and the right one; '
            'real words and spelling variants left out' % ('five' if a.min == 5 else a.min))
    if a.dicts:
        text += ('; and those of three letters, and Wikipedia\'s lists of common misspellings, that are words of no Hunspell dictionary of English, '
                 'German, Spanish, French, Italian, Portuguese, Polish, Turkish, Czech, Dutch, Swedish or Romanian; elsewhere: the entries that are '
                 'words of one of those languages after all (the whole-sentence gate does not take them for misspellings)')
    text += '",\n"words":{\n'

    def lines_of(rows):
        line, lines = '', []
        for r in rows:
            if len(line) + len(r) + 1 > 150:
                lines.append(line)
                line = ''
            line += r + ','
        lines.append(line.rstrip(','))
        return '\n'.join(lines)
    with open(a.out, 'w', encoding='utf-8') as f:
        f.write(text + lines_of(rows) + '}')
        if a.dicts:
            f.write(',\n"elsewhere":{\n' + lines_of([f'"{x}":"{",".join(v)}"' for x, v in elsewhere.items()]) + '}')
        f.write('}\n')
    print(len(keep), 'misspellings,', os.path.getsize(a.out), 'bytes ->', a.out)


# ---- the command line --------------------------------------------------------------------------------------------------------------
def main():
    p = argparse.ArgumentParser(description=__doc__.split('\n')[0], formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest='cmd', required=True)

    q = sub.add_parser('data', help='items.json: typos, synthetic typos and right words')
    q.add_argument('--out', required=True, help='a folder: items.json and gh_typos.json go there')
    q.add_argument('--corrections', help='JSON lines of [text, correction] (the GitHub Typo Corpus)')
    q.add_argument('--flores', help='data/flores: <lang>.jsonl files with the dev sentences')
    q.add_argument('--messages', action='append', default=[], metavar='[NAME=]FILE[:PER[:LIMIT]]',
                   help='JSON lines with a "text" (and "lang", "prev_agent"): right words from it; the set is named after the file unless NAME= says')
    q.add_argument('--clean', action='append', default=[], metavar='NAME=FILE[:PER[:LIMIT]]', help='the same, with the name of the set')
    q.add_argument('--langs', default=','.join(FLORES_LANGS), help='FLORES languages of the synthetic typos (comma-separated)')
    q.add_argument('--per-lang', type=int, default=80, help='FLORES sentences with a typo in each language')
    q.add_argument('--gh-typos', type=int, default=3600, help='typos out of the corrections that are used')
    q.add_argument('--per', type=int, default=4, help='right words taken from each message')
    q.add_argument('--limit', type=int, default=2400, help='right words taken from each file at most')
    q.add_argument('--seed', type=int, default=7)
    q.set_defaults(fn=cmd_data)

    q = sub.add_parser('edits', help='how real typos differ from the right word')
    q.add_argument('--typos', required=True, help='gh_typos.json')
    q.set_defaults(fn=cmd_edits)

    q = sub.add_parser('features', help='the regression\'s inputs for each item, for both plans')
    q.add_argument('--items', required=True)
    q.add_argument('--until', type=int, default=0, help='only the items before this one (the others are for `evaluate --from`)')
    q.add_argument('--listed', action='store_true', help='with the list of misspellings (misspellings.json), as the engine ships')
    add_engine_args(q)
    q.set_defaults(fn=cmd_features)

    q = sub.add_parser('fit', help='the two logistic regressions into typo.json')
    q.add_argument('--features', nargs='+', required=True, help='the files `features` wrote (patterns are expanded)')
    q.add_argument('--out', required=True)
    q.add_argument('--only-measure', default='', help='sets (comma-separated) that are measured and never fitted on: your own writing')
    q.add_argument('--private', nargs='*', default=[], help='sets whose words are never printed (only counts)')
    q.add_argument('--show-both', type=float, default=.35, help='the chance from which a fix shows, with Qwen3.5')
    q.add_argument('--show-small', type=float, default=.55, help='the same, with the small model alone')
    q.add_argument('--open-both', type=float, default=.65, help='the chance from which a fix shows for a word still being typed, with Qwen3.5')
    q.add_argument('--open-small', type=float, default=.72)
    q.add_argument('--rate', type=float, default=RATE, help='the share of words taken to be wrong')
    q.add_argument('--typo-weights', default=','.join(f'{k}={v}' for k, v in TYPO_WEIGHTS.items()))
    q.add_argument('--clean-weights', default=','.join(f'{k}={v}' for k, v in CLEAN_WEIGHTS.items()))
    q.add_argument('--thresholds', default='.3,.35,.4,.5,.55,.6', help='the chances the held-out report is made at')
    q.add_argument('--fitted-on', default='', help='the sentence typo.json carries about its data (made from the counts when left out)')
    q.set_defaults(fn=cmd_fit)

    q = sub.add_parser('evaluate', help='what the engine shows, on items it was never fitted on')
    q.add_argument('--items', required=True)
    q.add_argument('--from', dest='start', type=int, required=True, help='the first item to evaluate (the `until` of `features`)')
    q.add_argument('--no-listed', dest='listed', action='store_false', help='without the list of misspellings')
    add_engine_args(q)
    q.set_defaults(fn=cmd_evaluate, listed=True)

    q = sub.add_parser('report', help='the numbers of `evaluate`')
    q.add_argument('--results', nargs='+', required=True)
    q.add_argument('--private', nargs='*', default=[], help='sets whose words are never printed')
    q.set_defaults(fn=cmd_report)

    q = sub.add_parser('open', help='at each letter of a word being typed, what the engine would offer')
    q.add_argument('--items', required=True)
    q.add_argument('--typos', type=int, default=900, help='typos of the corrections (five letters or more)')
    q.add_argument('--clean', default='oasst=900,gh=300,syn=300', help='right words of five letters or more: SET=COUNT, comma-separated')
    q.add_argument('--seed', type=int, default=4)
    q.add_argument('--listed', action='store_true')
    add_engine_args(q)
    q.set_defaults(fn=cmd_open)

    q = sub.add_parser('open-report', help='the numbers of `open`')
    q.add_argument('--results', nargs='+', required=True)
    q.add_argument('--private', nargs='*', default=[])
    q.add_argument('--thresholds', default='.3,.5,.6,.7,.8,.9,.95')
    q.set_defaults(fn=cmd_open_report)

    q = sub.add_parser('misspellings', help='misspellings.json out of the corrections')
    q.add_argument('--corrections', required=True)
    q.add_argument('--words', required=True, help='a word list, one word a line (words_alpha.txt): only a filter, it is not shipped')
    q.add_argument('--tokenizer', required=True, help='the release\'s tokenizer.json')
    q.add_argument('--out', required=True)
    q.add_argument('--min', type=int, default=5, help='the fewest corrections of a word')
    q.add_argument('--wiki', help='the second part: Wikipedia\'s lists of common misspellings, for machines (raw text)')
    q.add_argument('--dicts', help='the second and third parts: a folder of Hunspell dictionaries (the names in DICTS)')
    q.add_argument('--texts', help='text samples, <lang>.train.txt and <lang>.dev.txt: a word written twice in one is a word of that language; '
                   'English\'s: no entry may begin longer words written twice in it')
    q.set_defaults(fn=cmd_misspellings)

    a = p.parse_args()
    a.fn(a)


if __name__ == '__main__':
    main()
