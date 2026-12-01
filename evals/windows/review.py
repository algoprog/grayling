#!/usr/bin/env python3
"""Hand check of the OCR readings: random crops with what was read under them, in sheets to look at.

  review.py sample <artifacts folder> <texts.jsonl> <out folder> [--strip N] [--edge N] [--seed S]
      writes <out>/strip-01.png ... edge-01.png ... (ten crops a sheet, numbered) and <out>/sample.json (what each number is)
  review.py tally <out folder> <wrong.json>
      wrong.json: {"strip": [numbers misread], "edge": [numbers misread]}: prints the error rates

A crop is the strip (or the grey text and the typed text before it), as it was photographed; under it, the reading as it went into the record. It counts as misread when any
word of the reading is not what the picture says, or a word of the picture is missing. (The typed word that the strip shows in the middle is not a candidate; the Tab key cap
is not part of Edge's text.)
"""
import json, os, random, re, sys
from PIL import Image, ImageDraw, ImageFont
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import merge

FONT = None
for f in ('/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf', '/usr/share/fonts/dejavu/DejaVuSans.ttf'):
    if os.path.exists(f): FONT = ImageFont.truetype(f, 16)
FONT = FONT or ImageFont.load_default()
TOP, LINE = 24, 29


def partial_of(prefix):
    m = re.search(r"[^\W_]+(?:'[^\W_]+)*'?$", prefix)
    return m.group(0) if m else ''


def strip_items(arts, texts, keep=None):
    out = []
    for d in sorted(os.listdir(arts)):
        sd = os.path.join(arts, d, 'hwkb')
        if not d.startswith('windows-hardware-keyboard.') or not os.path.exists(os.path.join(sd, 'words.jsonl')): continue
        words = {}
        for l in open(os.path.join(sd, 'words.jsonl'), encoding='utf-8-sig'):
            if l.strip(): j = json.loads(l); words[j['f']] = j
        for l in open(os.path.join(sd, 'manifest.jsonl'), encoding='utf-8-sig'):
            j = json.loads(l)
            if 'f' not in j: continue
            cands, ok, w = merge.strip_read(words.get(j['f'], {}), partial_of(texts[j['id']][:j['n']]))
            if ((cands and ok) if keep is None else ('strip', j['id'], j['n']) in keep) and os.path.exists(os.path.join(sd, 'shots', j['f'])):
                ent = words.get(j['f'], {}); pt = partial_of(texts[j['id']][:j['n']])
                old = [x for x in merge.strip_candidates(sorted([q[:5] for q in ent.get('w', [])], key=lambda q: q[1]), pt)[0] if x != pt]
                out.append({'kind': 'strip', 'id': j['id'], 'n': j['n'], 'pic': os.path.join(sd, 'shots', j['f']), 'words': w or [q[:5] for q in ent.get('w', [])], 'reading': cands, 'old': old, 'typed': texts[j['id']][:j['n']]})
    return out


def edge_items(arts, texts, lang_of):
    out = []
    for d in sorted(os.listdir(arts)):
        sd = os.path.join(arts, d, 'edge')
        if not d.startswith('edge-text-prediction.') or not os.path.exists(os.path.join(sd, 'boxes.jsonl')): continue
        man = {}
        for l in open(os.path.join(sd, 'manifest.jsonl'), encoding='utf-8-sig'):
            j = json.loads(l)
            if 'f' in j: man[j['f']] = j
        for l in open(os.path.join(sd, 'boxes.jsonl'), encoding='utf-8-sig'):
            bx = json.loads(l)
            if bx.get('grey', 0) <= merge.GREY_MIN or bx['f'] not in man: continue
            m = man[bx['f']]; pre = texts[m['id']][:m['n']]
            g = merge.ghost_text(bx, partial_of(pre))
            merge.CONSENSUS = False; g_old = merge.ghost_text(bx, partial_of(pre)); merge.CONSENSUS = True
            pic = os.path.join(sd, 'boxes', bx['f'])
            if os.path.exists(pic): out.append({'kind': 'edge', 'id': m['id'], 'n': m['n'], 'pic': pic, 'box': bx, 'reading': [g] if g else [], 'old': [g_old] if g_old else [], 'typed': pre, 'lang': lang_of[m['id']]})
    return out


def crop_strip(it):
    im = Image.open(it['pic']).convert('RGB')
    ws = it['words']
    if not ws: return im.resize((im.width * 2, im.height * 2))
    x0 = max(0, min(w[1] for w in ws) - 14); x1 = min(im.width, max(w[1] + w[3] for w in ws) + 200)   # (a missed word shows)
    y0 = max(0, min(w[2] for w in ws) - 12); y1 = min(im.height, max(w[2] + w[4] for w in ws) + 12)
    return im.crop((int(x0), int(y0), int(x1), int(y1))).resize((int((x1 - x0) * 2), int((y1 - y0) * 2)), Image.LANCZOS)


def crop_edge(it):
    im = Image.open(it['pic']).convert('RGB'); bx = it['box']
    last = max([bx['band']] + [w[5] for w in bx.get('w', [])])
    y0 = TOP + bx['band'] * LINE - 6; y1 = min(im.height, TOP + (last + 1) * LINE + 8)
    x1 = min(im.width, bx.get('gmax', im.width) + 45)
    c = im.crop((10, max(0, y0), x1, y1))
    return c.resize((int(c.width * 1.5), int(c.height * 1.5)), Image.LANCZOS)


def sheet(items, start, path):
    rows = [(crop_strip(it) if it['kind'] == 'strip' else crop_edge(it)) for it in items]
    H = sum(r.height + 30 for r in rows) + 10
    W = max(max(r.width for r in rows) + 60, 700)
    S = Image.new('RGB', (W, H), (255, 255, 255)); d = ImageDraw.Draw(S); y = 5
    for k, (it, r) in enumerate(zip(items, rows)):
        d.text((4, y + r.height // 2 - 8), str(start + k), fill=(200, 0, 0), font=FONT)
        S.paste(r, (50, y)); y += r.height
        rd = lambda L: '  |  '.join(L) if L else '(nothing)'
        d.text((50, y + 2), ('typed ...' + it['typed'][-14:] + '   OLD: ' + rd(it['old']) + '      NEW: ' + rd(it['reading'])), fill=(0, 0, 160), font=FONT)
        y += 30
        d.line((0, y - 2, W, y - 2), fill=(180, 180, 180))
    S.save(path)


def main():
    a = sys.argv[1:]
    if a[0] == 'tally':
        wrong = json.load(open(a[2])); smp = json.load(open(os.path.join(a[1], 'sample.json')))
        for k in ('strip', 'edge'):
            n = sum(1 for s in smp if s['kind'] == k)
            for which in ('old', 'new'):
                w = len(wrong.get(k + '_' + which, []))
                print(k, which, 'sample', n, 'misread', w, 'rate %.1f%%' % (100 * w / max(1, n)))
        return
    arts, tp, out = a[1], a[2], a[3]
    opt = lambda n, d: int(a[a.index(n) + 1]) if n in a else d
    random.seed(opt('--seed', 0)); os.makedirs(out, exist_ok=True)
    texts, lang_of = {}, {}
    for l in open(tp, encoding='utf-8'):
        j = json.loads(l); texts[j['id']] = j['text']; lang_of[j['id']] = j['lang']
    keep = {(m['kind'], m['id'], m['n']) for m in json.load(open(a[a.index('--like') + 1]))} if '--like' in a else None
    ss = strip_items(arts, texts, keep); es = edge_items(arts, texts, lang_of)
    sel = []
    if '--like' in a:      # the same places as an earlier sample (what is read there now)
        sel = [it for it in ss + es if (it['kind'], it['id'], it['n']) in keep]
        ss = es = []
    sel += random.sample(ss, min(opt('--strip', 160), len(ss))) if ss else []
    # Edge: every language gets a share (up to 18 each), English the rest
    quota = opt('--edge', 160); by = {}
    for it in es: by.setdefault(it['lang'], []).append(it)
    pick = []
    if not es: by = {}
    for lg, L in by.items():
        if lg != 'en': pick += random.sample(L, min(18, len(L)))
    pick += random.sample(by.get('en', []), min(max(0, quota - len(pick)), len(by.get('en', []))))
    random.shuffle(pick); sel += pick
    meta = []
    for kind in ('strip', 'edge'):
        L = [s for s in sel if s['kind'] == kind]
        for k in range(0, len(L), 10):
            sheet(L[k:k + 10], k + 1, os.path.join(out, f'{kind}-{k // 10 + 1:02d}.png'))
        for k, it in enumerate(L): meta.append({'kind': kind, 'number': k + 1, 'id': it['id'], 'n': it['n'], 'reading': it['reading'], 'old': it['old'], 'lang': it.get('lang', 'en')})
    json.dump(meta, open(os.path.join(out, 'sample.json'), 'w'), indent=1, ensure_ascii=False)
    print(len([s for s in sel if s['kind'] == 'strip']), 'strip crops,', len([s for s in sel if s['kind'] == 'edge']), 'edge crops; Edge by language:', {k: len(v) for k, v in by.items()})


if __name__ == '__main__':
    main()
