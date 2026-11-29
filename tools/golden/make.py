"""Writes the reference numbers the Rust engine is checked against (crates/grayling/tests/golden), from the Python engine Grayling was
ported from (Hydor's server/suggest/py, with the whole-word confidence merged in). Run once:

  python tools/golden/make.py --ref <hydor>/server/suggest/py [--out crates/grayling/tests/golden]

Needs numpy, onnxruntime, onnx, tokenizers and safetensors. The models are tiny and random; nothing is downloaded.
"""
import argparse
import json
import math
import os
import random
import shutil
import sys

ap = argparse.ArgumentParser()
ap.add_argument('--ref', required=True)
ap.add_argument('--out', default=os.path.join(os.path.dirname(__file__), '..', '..', 'crates', 'grayling', 'tests', 'golden'))
a = ap.parse_args()
sys.path.insert(0, a.ref)
sys.path.insert(0, os.path.join(a.ref, 'tests'))
os.environ['CUDA_VISIBLE_DEVICES'] = ''

import numpy as np  # noqa: E402
import helpers  # noqa: E402
from hydor_suggest import cache as C, chars as CH, decode as D, engine as E, fixes as F, infill as I, lid as L, llm as M, mix as X  # noqa: E402
from hydor_suggest import vocab as V  # noqa: E402
from hydor_suggest.config import config_from_dict  # noqa: E402
from hydor_suggest.ort_slm import OrtSlm, last_logits, log_softmax  # noqa: E402
from hydor_suggest.tokbytes import PrefixIndex, end_token_ids, starts_with_whitespace, token_bytes  # noqa: E402

out = os.path.abspath(a.out)
shutil.rmtree(out, ignore_errors=True)
os.makedirs(out)
rnd = random.Random(7)


def f32(x):
    """Floats that survive JSON: 9 significant digits are enough for a float32."""
    return [float('%.9g' % v) if math.isfinite(v) else None for v in np.asarray(x, dtype=np.float32).reshape(-1)]


def write(name, obj):
    with open(os.path.join(out, name), 'w', encoding='utf-8') as f:
        json.dump(obj, f, ensure_ascii=False, separators=(',', ':'))


# ---- the tiny release, and a personal model beside it ------------------------------------------------------------------------
tiny = os.path.join(out, 'tiny')
cfg = helpers.make_release(tiny, seed=0, with_replay=False)
pers = os.path.join(out, 'personal')
os.makedirs(pers)
slm_cfg = config_from_dict(cfg['slm'])
helpers.save_weights(os.path.join(pers, 'model.safetensors'), helpers.random_weights(slm_cfg, 5))
helpers.write_json(os.path.join(pers, 'config.json'), cfg)
helpers.write_json(os.path.join(pers, 'meta.json'), {'format': 'hydor-suggest-personal/1', 'languages': {'eng_Latn': 5000, 'ell_Grek': 100}})
# other shapes of the small model: the transformer, a sliding window, no factorised embedding, no sandwich norms
shapes = {}
for name, kw in {'tf': dict(arch='tf', n_layers=3, emb_rank=0, d=24, heads=4, kv_heads=1), 'window': dict(arch='lfm', n_layers=5, emb_rank=8, d=32, window=5),
                 'plain': dict(arch='lfm', n_layers=4, emb_rank=0, d=32, sandwich=False, qk_norm=False, rotary=1.0, kernel=4), 'k1': dict(arch='lfm', n_layers=3, d=32, emb_rank=16, kernel=1)}.items():
    base = dict(vocab=90, ffn=48, heads=4, kv_heads=2, kernel=3, max_len=128)
    base.update(kw)
    c = config_from_dict(base)
    d = os.path.join(out, 'shape-' + name)
    os.makedirs(d)
    helpers.save_weights(os.path.join(d, 'model.safetensors'), helpers.random_weights(c, 3))
    from hydor_suggest.config import config_to_dict
    helpers.write_json(os.path.join(d, 'config.json'), {'slm': config_to_dict(c)})
    helpers.write_graph(d, c)
    shapes[name] = (c, d)

# ---- slm.json: logits after chunks of tokens -----------------------------------------------------------------------------------
slm = []
for name, (c, d) in [('tiny', (slm_cfg, tiny)), *shapes.items()]:
    m = OrtSlm(c, os.path.join(d, 'model.safetensors'), threads=1, folders=[d])
    r = np.random.default_rng(11)
    st, chunks = None, []
    for n in (9, 1, 1, 6, 1, 17, 2):
        ids = [int(x) for x in r.integers(6, c.vocab, n)]
        row, st = last_logits(m, ids, st)
        chunks.append({'ids': ids, 'logits': f32(row)})
    slm.append({'folder': name if name == 'tiny' else 'shape-' + name, 'chunks': chunks})
write('slm.json', slm)

# ---- text and vocab --------------------------------------------------------------------------------------------------------------
TEXTS = ['', 'hello', 'hello ', 'hello wor', '  two  spaces\there\nand there ', 'tab\tend\t', 'non breaking', 'em space then', 'sep\x1cunit\x1fend ', 'line sep par ', 'ideographic　space',
         'Καλημέρα σας, τι κάνε', 'naïve café', 'éclair', 'emoji 😀 here 👩‍👩‍👧', 'हिन्दी में लिख', 'مرحبا بالعالم', 'a​zero width', 'x\x85next', ' lead', '\n\nnew', 'one', 'trailing \n', 'ﬁ ligature ΐ ΐ', 'Ａ full', 'q̣̇']
vocab = {'nfc': [[t, V.nfc(t)] for t in TEXTS], 'split': [[t, *V.split_typed(t)] for t in TEXTS],
         'last': [[t, n, V.last_words(t, n)] for t in TEXTS for n in (0, 1, 2, 100)],
         'prefix': [[list(p), V.build_prefix(*p)] for p in [('', '', ''), ('a', '', ''), ('', 'u', ''), ('a', 'u', 'd'), ('', '', 'd')]],
         'ids': [[s, list(ag), list(us), list(do), m, V.prefix_from_ids(s, ag, us, do, m)] for s in ('chat', 'doc', 'text') for ag, us, do in [((), (), ()), ((7, 8, 9), (), ()), ((7,), (10, 11), ()), ((), (), (12, 13, 14))] for m in (256, 2)],
         'space': [[c, chr(c).isspace()] for c in [*range(0, 0x100), 0x1680, 0x180e, *range(0x2000, 0x2010), 0x2028, 0x2029, 0x202f, 0x205f, 0x2060, 0x3000, 0xfeff]]}
write('vocab.json', vocab)

# ---- tokbytes --------------------------------------------------------------------------------------------------------------------
from tokenizers import Tokenizer  # noqa: E402
tok = Tokenizer.from_file(os.path.join(tiny, 'tokenizer.json'))
Vq = cfg['llm_vocab']
tb = token_bytes(tok, Vq)
ends = end_token_ids(tok, Vq)
index = PrefixIndex(tb, ends)
RS = ['', ' ', '  ', '\n', '\n\n', ' \n', '\t', ' t', ' th', ' the', 'th', 'the', ' hello', 'hello w', '  x', '\n a', ' 1', '1', ' κ', 'κα', ' καλ', 'q', ' zz', ' é', ' ü', ' ~', '\n\n- ', '   ', ' \t']
tokb = {'bytes': [None if b is None else b.hex() for b in tb], 'ends': ends, 'ends_word': [int(i) for i in index.ends_ids], 'ws_only': [int(i) for i in np.flatnonzero(index.ws_only)],
        'allowed': [[R, sorted(int(x) for x in index.allowed(R.encode()))] for R in RS],
        'step': [[R, s, sorted(int(x) for x in index.step_allowed(R.encode(), s))] for R in RS for s in (False, True)],
        'closing': sorted([k.hex(), sorted(int(x) for x in v)] for k, v in index.closing.items()), 'max_len': index.max_len,
        'starts_ws': [[b.hex(), starts_with_whitespace(b)] for b in [b'', b' a', b'a ', b'\n', b'\xc2\xa0x', b'\xe2\x80\x83', b'\xe3\x80\x80y', b'\xc2', b'\xe2\x80', b'\x1c', b'\x0b', b'\xc2\x85']],
        'encode': [[t, [int(i) for i in tok.encode(t, add_special_tokens=False).ids]] for t in TEXTS + helpers.ENGLISH + helpers.GREEK]}
write('tokbytes.json', tokb)

# ---- rows for decoding: the tiny model's, and peaked ones made of them ------------------------------------------------------------
model = OrtSlm(slm_cfg, os.path.join(tiny, 'model.safetensors'), threads=1, folders=[tiny])


class RowsOf:
    """row_fn(path) after a context, the small model's; `sharp` makes them peaked, as a real model's are."""
    def __init__(self, ctx, sharp=1.0):
        self.runner = E.SlmRunner(model)
        self.runner.prepare([V.BOS, V.DOC] + [int(x) for x in V.to_slm(ctx)])
        self.sharp, self.seen = sharp, {}

    def __call__(self, path):
        path = tuple(int(x) for x in path)
        if path not in self.seen:
            lp = self.runner.logprobs(tuple(x + V.NSPEC for x in path)) * np.float32(self.sharp)
            lp = log_softmax(np.where(np.isfinite(lp), lp, -np.inf).astype(np.float32))
            self.seen[path] = V.spread(lp, 0)[0]
        return self.seen[path]


def enc(s):
    return [int(i) for i in tok.encode(s, add_special_tokens=False).ids]


CONTEXTS = ['the quick brown', 'hello', 'this is a test of', 'καλημέρα σας τι', 'could you please', '']
dec = []
for ci, ctx in enumerate(CONTEXTS):
    for R in ['', ' ', ' t', ' th', ' w', ' κ', ' πρ', 'e', '\n', ' q', ' hel', ' 1']:
        for sharp in (1.0, 4.0):
            rows = RowsOf(enc(ctx), sharp)
            d = D.decode(rows, index, R.encode(), (), 8)
            item = {'context': ctx, 'R': R, 'sharp': sharp, 'produced': d.produced.hex(), 'conf': d.conf, 'ended': d.ended, 'path': list(d.path), 'tokens': d.tokens, 'eot': d.eot,
                    'text': D.text_after(d.produced, R.encode()), 'marg': D.marginal(rows, index, d, R.encode()), 'marg0': D.marginal(rows, index, d, R.encode(), budget=0),
                    'marg_big': D.marginal(rows, index, d, R.encode(), budget=200, min_mass=0.0), 'marg_theta': [[t, D.marginal(rows, index, d, R.encode(), theta=t)] for t in (0.01, 0.2, 0.9)]}
            if d.ended and not d.eot:
                d2 = D.decode(rows, index, b'', d.path, 8)
                item['next'] = {'text': D.next_word_text(d2.produced), 'conf': d2.conf, 'path': list(d2.path), 'marg': D.marginal(rows, index, d2, b'', d.path)}
            words = I.nbest(rows, index, R.encode())
            item['nbest'] = [[w.text.hex(), w.chance, list(w.path), w.top] for w in words]
            after = enc(' the')
            item['fitting'] = [[w.text.hex(), c] for w, c in I.fitting(words, rows, after)]
            # every row that was read, so that the other side needs no model
            item['rows'] = [[list(p), f32(r)] for p, r in rows.seen.items()]
            dec.append(item)
# (the rows are big: only every sixth case keeps them)
write('decode.json', [x for i, x in enumerate(dec) if i % 6 == 0])

# ---- mix, lid, cache, llm ----------------------------------------------------------------------------------------------------------
r = np.random.default_rng(1)
gate = X.Gate.load(os.path.join(tiny, 'gate.json'))
mix = []
for _ in range(12):
    p = r.dirichlet(np.full(Vq, 0.05)).astype(np.float32)
    q = r.dirichlet(np.full(Vq, 0.3)).astype(np.float32)
    feats = X.gate_features(p, q, 0.01, int(r.integers(0, 60)), 1)
    lam = gate.lam(feats)
    pos = int(round(math.expm1(feats[5])))
    mix.append({'p': f32(p), 'q': f32(q), 'unk': 0.01, 'position': pos, 'features': [float(x) for x in feats], 'lam': lam, 'out': f32(X.linear(p, q, lam))})
write('mix.json', {'cases': mix[:6], 'switch': [[lang, X.Switch.load(os.path.join(tiny, 'switch.json')).choice(lang)] for lang in ('eng_Latn', 'ell_Grek', 'xyz', None)],
                   'lam_extremes': [[f, X.Gate(w=[1.0] * 7, b=0.0, mu=[0.0] * 7, sd=[1e-6] * 7).lam(f)] for f in ([1.0] * 7, [-1.0] * 7, [0.0] * 7)]})
lid = L.Lid.load(tiny)
ltexts = helpers.ENGLISH + helpers.GREEK + ['the quick καλημέρα', 'x y z', 'hello', 'const x = 1; // foo']
write('lid.json', [{'text': t, 'ids': enc(t), 'scores': [float(x) for x in lid.scores(enc(t))], 'guess': [lid.guess(enc(t))[0], lid.guess(enc(t))[1], lid.guess(enc(t))[2]], 'letters': L.mostly_letters(t)} for t in ltexts] +
      [{'text': t, 'letters': L.mostly_letters(t)} for t in ['', '   ', 'abc 123', 'हिन्दी में लिख रहा हूँ', 'https://example.com/a/b?c=1', 'ok!', 'naïve é', '1 2 3']])
caches = []
texts = [enc(t) for t in helpers.ENGLISH[:5]]
sc = C.SessionCaches(Vq, 2)
sc.set('s', texts)
for fit in ('mix', 'llm'):
    for extras in ([], [enc('thank you for the fix')]):
        st = sc.state('s', extras, tuple(map(len, extras)))
        st.add_sequence(enc('could you please'))
        for hist in (None, enc('could you please')[-1], enc('the')[0], 5):
            p = r.dirichlet(np.full(Vq, 0.2)).astype(np.float32)
            h = st.bos if hist is None else hist
            ids, pc = st.row(h)
            caches.append({'fit': fit, 'extras': extras, 'history': hist, 'typed': hist is not None, 'N': st.N, 'seen': st.seen(h, 1 if hist is not None else 0), 'ids': [int(x) for x in ids], 'probs': [float(x) for x in pc],
                           'p': f32(p), 'mixed': f32(st.mix(p, hist, hist is not None, C.DEFAULT_FITS[fit]))})
write('cache.json', {'texts': texts, 'typed': enc('could you please'), 'cases': caches[:8], 'empty_mu': C.DEFAULT_FITS['mix'].mu(0, 0), 'mu': [[N, s, C.DEFAULT_FITS['llm'].mu(N, s)] for N in (1, 10, 5000) for s in (0, 1)]})
dense = []
for tail in (False, True):
    ids = np.array([3, 9, 100, Vq + 5, 2])
    lps = np.log(np.array([0.3, 0.2, 0.1, 0.05, 0.02], dtype=np.float32))
    t = r.dirichlet(np.full(Vq, 0.3)).astype(np.float32) if tail else None
    dense.append({'ids': ids.tolist(), 'lps': f32(lps), 'tail': f32(t) if tail else None, 'out': f32(M.dense_from_top(ids, lps, Vq, t))})
write('llm.json', {'dense': dense, 'vocab': Vq, 'cut': [[n, len(M.cut_prompt(list(range(n))))] for n in (0, 1, 1500, 1501, 1800, 1801, 2101, 5000)]})

# ---- chars -----------------------------------------------------------------------------------------------------------------------
alpha = 'abcdefghijklmnopqrstuvwxyzABCXYZàâäéèêëïîôöùûüçñßøåæœİığşłżαβγδεζηάέήίόύώϊΐςσΑΩабвгдеёжзийкїўґшщъыьэюя\'’-_1 !́̈हिंमक్عمح日ひア한กข'
table = CH.CharTable(tb)
pairs = [('teh', 'the'), ('recieve', 'receive'), ('helo', 'hello'), ('hallo', 'hello'), ('quikc', 'quick'), ('Bug', 'bug'), ('bgu', 'bug'), ('dont', "don't"), ('cafe', 'café'), ('naive', 'naïve'), ('καλημερα', 'καλημέρα'), ('κλαημέρα', 'καλημέρα'),
         ('привте', 'привет'), ('spelll', 'spell'), ('speling', 'spelling'), ('xthe', 'the'), ('ab', 'ba'), ('a', 'b'), ('wrod', 'word'), ('thier', 'their'), ('lazzy', 'lazy'), ('iazy', 'lazy'), ("it’s", "it's"), ('ΣΑΣ', 'σας')]
chars = {'base': [[c, CH.base_char(c)] for c in dict.fromkeys(alpha)], 'word_char': [[c, CH.is_word_char(c)] for c in dict.fromkeys(alpha)],
         'near': [[x, y, CH.near_keys(x, y)] for x, y in [('a', 's'), ('a', 'l'), ('q', 'w'), ('é', 'r'), ('y', 'z'), ('t', 'z'), ('α', 'σ'), ('й', 'ц'), ('ш', 'щ'), ('A', 'S'), ('p', 'q'), ('ё', 'н'), (';', 'ς')]],
         'mask': [[w, str(int(CH.letters_mask(w)))] for w in ['the', 'hello', 'καλημέρα', 'привет', "don't", 'é', '']],
         'length': [int(x) for x in table.length], 'kind': {}, 'words': [], 'beginnings': [], 'longer': [], 'advance': []}
for k in (CH.STARTS, CH.GOES_ON):
    chars['kind'][str(k)] = [int(x) for x in table._of[k][0]]
    for w in ['the', 'teh', 'hello', 'helo', 'καλ', 'κα', 'proejct', 'x', 'results', 'assistnat', 'a', 'ευχ']:
        chars['words'].append([k, w, sorted(int(x) for x in table.words(k, w))])
        chars['beginnings'].append([k, w, sorted(int(x) for x in table.beginnings(k, w))])
        chars['longer'].append([k, w, sorted(int(x) for x in table.longer(k, w))])
for typed, word in pairs:
    w = CH.TypedWord(typed)
    # the whole word at once, and in two parts (as words of several tokens are put together)
    arr = np.zeros((1, CH.MAX_CHARS), dtype=np.int32)
    arr[0, :len(word)] = [ord(c) for c in word]
    rows, before, last, reached = CH.advance(w, w.start(), arr, np.array([len(word)], dtype=np.int32), reach=True)
    item = {'typed': typed, 'word': word, 'row': [float(x) for x in rows[0]], 'reached': float(reached[0]), 'extra': [float(x) for x in w.extra]}
    if len(word) >= 4:
        h = len(word) // 2
        a1, a2 = np.zeros((1, CH.MAX_CHARS), dtype=np.int32), np.zeros((1, CH.MAX_CHARS), dtype=np.int32)
        a1[0, :h] = [ord(c) for c in word[:h]]
        a2[0, :len(word) - h] = [ord(c) for c in word[h:]]
        r1, b1, l1, _ = CH.advance(w, w.start(), a1, np.array([h], dtype=np.int32))
        r2, _, _, re2 = CH.advance(w, CH.Aligned(r1[0], b1[0], int(l1[0])), a2, np.array([len(word) - h], dtype=np.int32), reach=True)
        item['halves'] = {'at': h, 'first': [float(x) for x in r1[0]], 'row': [float(x) for x in r2[0]], 'reached': float(re2[0])}
    chars['advance'].append(item)
write('chars.json', chars)

# ---- fixes -----------------------------------------------------------------------------------------------------------------------
scorer = F.Scorer.load()
wa = []
for before, after, apart, typing in [('hello teh', '', False, True), ('hello teh ', '', False, True), ('hello te', 'h world', False, True), ('hello ', 'teh', True, True), ('say "teh"', '', False, True), ("it's 'teh' ", '', False, True), ('end. Teh', '', False, True),
                                     ('in Paris', '', False, True), ('line\nTeh', '', False, True), ('(teh)', ' x', False, True), ('teh...', '', False, True), ('teh....', '', False, True), ('foo/teh', '', False, True), ('a', '', False, True), ('', '', False, True),
                                     ('   ', '', False, True), ('καλημερα ', '', False, True), ('naïve tset', '', False, True), ("don't", '', False, True), ("dont'", '', False, True), ('x teh,', ' and', False, False), ('teh', '', False, False), ("'", 'abc', False, True), ('foo `teh', '', False, True),
                                     ('the snake_teh', '', False, True), ('teh-known', '', False, True), ('TEH', '', False, True), ('camelCase', '', False, True), ('日本語', '', False, True), ('teh', '.py', False, True), ('teh', ' file', False, True), ('well,teh', '', False, True), ('x—teh', '', False, True)]:
    t = F.word_at(before, after, apart, typing)
    wa.append({'before': before, 'after': after, 'apart': apart, 'typing': typing, 'target': None if t is None else {'start': t.start, 'typed': t.typed, 'lead': t.lead, 'tail': t.tail, 'open': t.open, 'plain': t.plain, 'name': t.name}, 'worth': t is not None and F.worth(t, before)})
kn = [[w, o, m, F.known(w, o, m)] for w, o, m in [('teh', ['the teh thing'], []), ('teh', [], ['teh']), ('teh', [], ['teh teh']), ('teh', [], ['teh', 'teh']), ('Teh', ['xteh tehx'], []), ("teh", ["'teh'"], []), ('a', ['banana'], [])]]
checks = []
SENT = ['the quick brown fox jumps over the lazy dog', 'this is a test of the word suggestions', 'could you please fix the bug in the parser', 'thank you very much for your help with this', 'καλημέρα σας τι κάνετε σήμερα', 'ευχαριστώ πολύ για τη βοήθεια σας', 'please run the build and send me the results']


def slip(w):
    i = rnd.randrange(len(w))
    k = rnd.random()
    if k < .3 and len(w) > 2:
        return w[:i] + w[i + 1:]
    if k < .6 and i + 1 < len(w):
        return w[:i] + w[i + 1] + w[i] + w[i + 2:]
    if k < .8:
        return w[:i] + w[i] + w[i:]
    return w[:i] + rnd.choice('etaoinsr') + w[i + 1:]


llm_table = {}
rs = np.random.RandomState(3)
for i in range(Vq):
    ids = rs.choice(Vq, size=50, replace=False)
    p = np.exp(rs.randn(50) * 2.0)
    p = 0.97 * p / p.sum()
    order = np.argsort(-p)
    llm_table[i] = [(int(ids[j]), float('%.9g' % np.float32(np.log(p[j])))) for j in order]
write('fake-llm.json', [[[i for i, _ in llm_table[k]], [lp for _, lp in llm_table[k]]] for k in range(Vq)])


class Large:
    def __init__(self, prompt):
        self.prompt, self.memo = list(prompt), {}

    def __call__(self, path):
        path = tuple(int(x) for x in path)
        if path not in self.memo:
            last = (self.prompt + list(path))[-1] if self.prompt or path else 0
            t = llm_table[int(last) % Vq]
            self.memo[path] = M.dense_from_top(np.array([i for i, _ in t]), np.array([lp for _, lp in t], dtype=np.float32), Vq, np.full(Vq, 1.0 / Vq, dtype=np.float32))
        return self.memo[path]


for si, s in enumerate(SENT):
    ws = s.split(' ')
    for k in range(1, len(ws)):
        for typed in (ws[k], slip(ws[k])):
            before = ' '.join(ws[:k]) + ' ' + typed
            for tail, open_ in (('', False), (' ' + ' '.join(ws[k + 1:]) if k + 1 < len(ws) else '.', False), ('', True)):
                t = F.word_at(before, tail if not open_ else '', False, open_)
                if t is None or not F.worth(t, before):
                    continue
                small = RowsOf(enc(before[:t.start].rstrip(' ')) if False else enc(before[:t.start - len(t.lead)]), 3.0)
                large = Large(enc(before[:t.start - len(t.lead)])) if (si + k) % 2 else None
                fn = F.check_open if t.open else F.check_word
                tr = {}
                fix = fn(small, large, table, index, lambda x: np.asarray(enc(x), dtype=np.int64), scorer, t, None, tr, None if k % 3 else 'eng_Latn')
                checks.append({'before': before, 'after': tail if not open_ else '', 'typing': open_, 'context': before[:t.start - len(t.lead)], 'large': large is not None, 'lang': None if k % 3 else 'eng_Latn',
                               'fix': None if fix is None else [fix.word, fix.conf], 'trace': {k2: (v if not isinstance(v, np.ndarray) else v.tolist()) for k2, v in tr.items()}})
rnd.shuffle(checks)
write('fixes.json', {'word_at': wa, 'known': kn, 'checks': checks[:120], 'sharp': 3.0,
                     'dress': [[w, t, F.dress(w, t)] for w, t in [('the', 'Teh'), ('the', 'teh'), ('Paris', 'pairs'), ('éa', 'Ea')]],
                     'accents_only': [[x, y, F.accents_only(x, y)] for x, y in [('café', 'cafe'), ('cafe', 'cafés'), ('Σας', 'σάς'), ('the', 'teh')]],
                     'unaccented': [[t, F.unaccented_writer(t)] for t in ['', 'plain text', 'café text', 'καλημερα', 'καλημέρα', 'йод', "don’t"]]})
with open(os.path.join(a.ref, 'hydor_suggest', 'typo.json'), encoding='utf-8') as f:
    open(os.path.join(out, 'typo.json'), 'w', encoding='utf-8').write(f.read())

# ---- the whole engine --------------------------------------------------------------------------------------------------------------
llm = helpers.FakeLlama(Vq, script=lambda prompt: llm_table[int(prompt[-1]) % Vq])
REQ = []
for s in SENT:
    ws = s.split(' ')
    for k in (1, 2, 3, 5):
        if k >= len(ws):
            continue
        ctx = ' '.join(ws[:k])
        for tail in (' ', ' ' + ws[k][:1], ' ' + ws[k][:2], ''):
            REQ.append({'surface': rnd.choice(['chat', 'doc', 'text']), 'text': ctx + tail})
        REQ.append({'surface': 'chat', 'text': ctx + ' ' + ws[k][:1], 'reply': 'the tests pass now and the build works', 'prev': 'could you please fix the bug', 'session': 'one'})
        REQ.append({'surface': 'doc', 'text': ctx + ' ', 'doc': 'this is a test of the word suggestions. we are writing a message'})
        REQ.append({'surface': 'text', 'text': ctx + ' ', 'after': ' ' + ' '.join(ws[k + 1:]) if k + 1 < len(ws) else ' x'})
        REQ.append({'surface': 'text', 'text': ctx + ' ' + ws[k][:1], 'after': ' ' + ws[0], 'apart': False})
        REQ.append({'surface': 'text', 'text': ctx + ' ' + ws[k][:1], 'after': ws[0] + ' more', 'apart': True})
        REQ.append({'surface': 'chat', 'text': ctx + ' ' + slip(ws[k]) + ' ', 'fix': True})
        REQ.append({'surface': 'text', 'text': ctx + ' ' + slip(ws[k]), 'fix': True, 'want': 'fix'})
        REQ.append({'surface': 'text', 'text': ctx + ' ' + slip(ws[k]) + ', and', 'fix': True})
REQ += [{'surface': 'text', 'text': ''}, {'surface': 'chat', 'text': '   '}, {'surface': 'text', 'text': 'x' * 200}, {'surface': 'text', 'text': 'καλημέρα σας τι κάνετε σήμερα ', 'precision': 0.5}, {'surface': 'chat', 'text': 'the quick brown fox jumps ', 'precision': 0.25, 'switch': False},
        {'surface': 'chat', 'text': 'hello ', 'next': False, 'cache': False}, {'surface': 'text', 'text': 'é caf', 'precision': 0.6}, {'surface': 'text', 'text': 'hello wor', 'typed_words': 1}, {'surface': 'chat', 'text': 'hello wor', 'reply': 'one two three four five', 'context_words': 2},
        {'surface': 'chat', 'text': 'the quick ', 'theta': {'mix': 0.01, 'slm': 0.02, 'llm': 0.03}}, {'surface': 'text', 'text': 'const x = foo_bar(1); // baz ', 'fix': True}]
points = {'mix': {'0.2': 0.05, '0.6': 0.7}, 'slm': {'0.2': 0.02}}
marg = {'mix': {'0.2': 0.04, '0.3': 0.1, '0.4': 0.2, '0.5': 0.4}, 'llm': {'0.2': 0.06, '0.4': 0.3}, 'slm': {'0.2': 0.01, '0.4': 0.1}}
runs = []
for name, kw in {'slm': dict(llm_url=None), 'both': dict(llm_url=llm.url), 'personal': dict(llm_url=llm.url, personal_dir=pers), 'personal-slm': dict(llm_url=None, personal_dir=pers)}.items():
    for conf in ('greedy', 'marg'):
        e = E.Engine()
        loaded = e.load(tiny, threads=1, options={'fix': True, 'word_conf': conf}, calibration=points, calibration_marg=marg, **kw)
        e.session('one', ['could you please fix the bug in the parser', 'the tests pass now and the build works', 'thank you very much'], [True, False, True])
        answers = []
        for q in REQ:
            x = e.suggest(dict(q))
            x.pop('ms')
            answers.append(x)
        runs.append({'name': name, 'word_conf': conf, 'llm': kw.get('llm_url') is not None, 'personal': 'personal_dir' in kw, 'loaded': loaded, 'answers': answers})
        for s in (e.base, e.personal):
            if s is not None:
                s.model.close()
llm.stop()
write('engine.json', {'requests': REQ, 'session': {'id': 'one', 'texts': ['could you please fix the bug in the parser', 'the tests pass now and the build works', 'thank you very much'], 'own': [True, False, True]}, 'calibration': points, 'calibration_marg': marg, 'runs': runs})
for d in ['tiny', 'personal'] + ['shape-' + n for n in shapes]:
    g = os.path.join(out, d, 'slm.onnx')
    if os.path.exists(g):
        os.remove(g)
for root, _, files in os.walk(out):
    for f in sorted(files):
        print(os.path.relpath(os.path.join(root, f), out), os.path.getsize(os.path.join(root, f)))
shown = sum(1 for r in runs for x in r['answers'] if x['word'])
fixed = sum(1 for r in runs for x in r['answers'] if x.get('fix'))
print(len(REQ), 'requests;', shown, 'with a word;', fixed, 'with a fix;', sum(1 for c in checks if c['fix']), 'of', len(checks), 'checks fixed')
