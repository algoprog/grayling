"""Reference answers of the Python engine with the real models, for a check on this computer (never committed: FLORES text).

  python tools/golden/real.py --ref <hydor>/server/suggest/py --model <release folder> --flores <folder> [--llm http://127.0.0.1:PORT] --out dev/real

Writes real.json (requests, and the answers with the small model alone and with both), slm.json (logits of a few contexts) and
tokens.json (token bytes, allowed sets and near words of the real tokenizer)."""
import argparse
import hashlib
import json
import os
import random
import sys

ap = argparse.ArgumentParser()
for k in ('ref', 'model', 'flores', 'out'):
    ap.add_argument('--' + k, required=True)
ap.add_argument('--llm')
a = ap.parse_args()
sys.path.insert(0, a.ref)
os.environ['CUDA_VISIBLE_DEVICES'] = ''
import numpy as np  # noqa: E402
from hydor_suggest import chars as CH, vocab as V  # noqa: E402
from hydor_suggest.engine import Engine  # noqa: E402
from hydor_suggest.ort_slm import last_logits  # noqa: E402

os.makedirs(a.out, exist_ok=True)
rnd = random.Random(1)
LANGS = ('eng_Latn ell_Grek deu_Latn fra_Latn spa_Latn por_Latn ita_Latn nld_Latn pol_Latn ces_Latn tur_Latn fin_Latn hun_Latn swe_Latn vie_Latn ind_Latn rus_Cyrl ukr_Cyrl bul_Cyrl srp_Cyrl '
         'arb_Arab heb_Hebr pes_Arab hin_Deva ben_Beng tam_Taml tel_Telu kor_Hang kat_Geor hye_Armn swh_Latn hau_Latn yor_Latn tsn_Latn fij_Latn amh_Ethi mya_Mymr tha_Thai jpn_Jpan zho_Hans').split()
sents = {}
for lang in LANGS:
    p = os.path.join(a.flores, lang + '.jsonl')
    if os.path.exists(p):
        with open(p, encoding='utf-8') as f:
            sents[lang] = [d for d in map(json.loads, f) if d['split'] == 'dev']


def slip(w):
    i = rnd.randrange(len(w))
    k = rnd.random()
    if k < .35 and len(w) > 3:
        return w[:i] + w[i + 1:]
    if k < .65 and i + 1 < len(w):
        return w[:i] + w[i + 1] + w[i] + w[i + 2:]
    if k < .8:
        return w[:i] + w[i] + w[i:]
    return w[:i] + rnd.choice(w) + w[i + 1:]


REQ = []
for lang, ss in sents.items():
    for d in rnd.sample(ss, 4):
        t, ws = d['text'], d['text'].split(' ')
        cut = rnd.randrange(max(1, len(t) // 4), len(t))
        REQ.append({'surface': 'text', 'text': t[:cut]})
        REQ.append({'surface': 'chat', 'text': t[:cut], 'reply': d['prev'] or 'The build is done and the tests pass.', 'session': 'one'})
        REQ.append({'surface': 'doc', 'text': t[:cut], 'doc': d['prev']})
        if len(ws) > 6:
            k = rnd.randrange(3, len(ws) - 2)
            REQ.append({'surface': 'text', 'text': ' '.join(ws[:k]) + ' ', 'after': ' ' + ' '.join(ws[k + 1:])[:280]})
            REQ.append({'surface': 'text', 'text': ' '.join(ws[:k]) + ' ' + ws[k][:2], 'after': ' ' + ' '.join(ws[k + 1:])[:280]})
            if ws[k].isalpha() and len(ws[k]) > 3:
                REQ.append({'surface': 'text', 'text': ' '.join(ws[:k]) + ' ' + slip(ws[k]) + ' ', 'fix': True})
                REQ.append({'surface': 'text', 'text': ' '.join(ws[:k]) + ' ' + slip(ws[k]), 'fix': True})
                REQ.append({'surface': 'text', 'text': ' '.join(ws[:k]) + ' ' + ws[k] + ', ', 'fix': True, 'want': 'fix'})
for t in ['Please let me know if you have any ques', 'Thank you for your ', 'I will be there at 10', 'teh quick ', 'I definately ', 'Can you fix the bug in foo_bar.', 'Θα ήθελα να μου πεις ποιο ποδήλατο είναι καλύετρο ', 'see https://exa', 'can you\nplease ', 'ok  two spaces ']:
    REQ.append({'surface': 'chat', 'text': t, 'fix': True})
marg = {'mix': {'0.2': 0.0816, '0.25': 0.1423, '0.3': 0.2073, '0.4': 0.3388, '0.5': 0.4953, '0.55': 0.5868, '0.6': 0.7024}, 'llm': {'0.2': 0.0915, '0.25': 0.1554, '0.3': 0.2314, '0.4': 0.3749, '0.5': 0.5478, '0.55': 0.6451, '0.6': 0.7618},
        'slm': {'0.2': 0.1112, '0.25': 0.1731, '0.3': 0.2397, '0.4': 0.3863, '0.5': 0.5478, '0.55': 0.637, '0.6': 0.792}}
SESSION = ['Could you look at why the suggestions are slow?', 'I measured it: the small model takes 15 ms, llama-server 27 ms a step.', 'ok, then please make the gate faster']
runs = []
for name, url in [('slm', None)] + ([('both', a.llm)] if a.llm else []):
    for conf in ('greedy', 'marg'):
        e = Engine()
        e.load(a.model, None, url, 2, {'fix': True, 'word_conf': conf}, None, marg)
        e.session('one', SESSION, [True, False, True])
        ans = []
        for q in REQ:
            ans.append(e.suggest(dict(q)))
        e.base.model.close()
        ms = sorted(x['ms']['total'] for x in ans)
        print(name, conf, len(ans), 'answers; p50', ms[len(ms) // 2], 'p90', ms[int(len(ms) * .9)], 'ms; shown', sum(x['show'] for x in ans), 'fixes', sum('fix' in x for x in ans))
        runs.append({'name': name, 'word_conf': conf, 'llm': url is not None, 'answers': ans})
json.dump({'requests': REQ, 'session': {'id': 'one', 'texts': SESSION, 'own': [True, False, True]}, 'calibration_marg': marg, 'runs': runs}, open(os.path.join(a.out, 'real.json'), 'w'), ensure_ascii=False)

e = Engine()
e.load(a.model, None, None, 2, {'fix': True})
rel = e.release
slm = []
for q in REQ[::25]:
    ids = [V.BOS, V.DOC] + [int(x) for x in V.to_slm(e.encode(q['text']))]
    row, _ = last_logits(e.base.model, ids)
    top = np.argsort(-row)[:200]
    fin = row[np.isfinite(row)].astype(np.float64)
    slm.append({'ids': ids, 'top': [int(x) for x in top], 'logits': [float('%.9g' % x) for x in row[top]], 'logsumexp': float(np.log(np.exp(fin - fin.max()).sum()) + fin.max())})
json.dump(slm, open(os.path.join(a.out, 'slm.json'), 'w'))
h = hashlib.sha256()
for b in rel.tb:
    h.update(b'\xff' if b is None else len(b).to_bytes(2, 'little') + b)
texts = [d['text'] for ss in sents.values() for d in rnd.sample(ss, 25)]
tokens = {'sha256': h.hexdigest(), 'none': sum(b is None for b in rel.tb), 'ends_word': int(rel.index.ends_word.sum()), 'ws_only': int(rel.index.ws_only.sum()), 'max_len': rel.index.max_len,
          'step': [[R, s, len(x), int(np.bitwise_xor.reduce(np.asarray(x, dtype=np.int64))) if len(x) else 0] for R in ['', ' ', ' t', ' the', 'ing', ' κα', ' при', ' 中', '\n', '\n\n', ' 1', '  x', ' é', 'मा'] for s in (False, True) for x in [rel.index.step_allowed(R.encode(), s)]],
          'encode': [[t, e.encode(t).tolist()] for t in texts],
          'lid': [[t, *rel.lid.guess(e.encode(t))] for t in texts[::5]],
          'words': [[k, w, sorted(int(x) for x in rel.chars.words(k, w))] for k in (CH.STARTS, CH.GOES_ON) for w in ['teh', 'recieve', 'καλύετρο', 'привте', 'bgu', 'définitivment', 'αρχίο']],
          'beginnings': [[k, w, sorted(int(x) for x in rel.chars.beginnings(k, w))] for k in (CH.STARTS, CH.GOES_ON) for w in ['definately', 'καλύετρο', 'привте']]}
json.dump(tokens, open(os.path.join(a.out, 'tokens.json'), 'w'), ensure_ascii=False)
print(len(REQ), 'requests,', len(slm), 'contexts,', len(texts), 'texts')
