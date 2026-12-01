#!/usr/bin/env python3
"""Puts the shards of a run together: evals/runs/<system>/<date>[-<os>].jsonl, a header and the records in the order of the texts.

  merge.py <artifacts folder> <texts.jsonl> <runs folder> [--date YYYY-MM-DD]

An artifact is the folder of one job; its name is `<system>.<os>.<shard>` (see plan.json), and it holds `<step>/records.jsonl` and
`<step>/meta.json` (step: predict, hwkb or edge) written by the drivers.
"""
import json, os, re, sys, collections, datetime

HEAD = {
    'windows-text-prediction': dict(step='predict', auto_space=True, wait_ms=0, settings=(
        "Windows.Data.Text.TextPredictionGenerator (the API of the touch keyboard's suggestion strip), asked with GetCandidatesAsync("
        "partial word, 3, Predictions, previous words of the sentence, at most 4) and, where nothing of a word is typed, GetNextWordCandidatesAsync(3, previous words); "
        "no learning (the API has none and the person's typing is never given to Windows)")),
    'windows-hardware-keyboard': dict(step='hwkb', auto_space=True, wait_ms=700, settings=(
        "Settings > Time & language > Typing: 'Show text suggestions when typing on the physical keyboard' on; autocorrect, highlighting of misspelled words, "
        "capitalising of sentences, the full stop after two spaces, multilingual suggestions off; typing insights and personalisation off; typed with SendInput into Notepad")),
    'edge-text-prediction': dict(step='edge', auto_space=False, wait_ms=1000, settings=(
        "Edge as it comes (no policy, a fresh profile, no account, no sync, no flags): the grey text of its text prediction in a plain textarea, typed with SendInput "
        "as a person types (nothing pressed but the letters); 1 s after each key a picture of the box is taken, and what is grey in it is read with Windows' own OCR")),
}

def consensus(passes, miss=(), minsup=2):
    """The words of the strip: those of the first pass (the OCR as it was) and the slots that it did not read (`miss`: the ink of a word where the first pass found none). A slot's
    text is what the other passes read there (the most common), else what the slot read alone gave. (Words that other passes found where there was no ink are not added:
    an emoji is read as `an` by two passes.)"""
    base = [w for w in passes[0] if str(w[0]).strip()]
    if not base:       # the first pass read nothing: the words that two of the others found
        cl = []
        for pi, ws in enumerate(passes[1:], 1):
            for w in ws:
                if not str(w[0]).strip(): continue
                for k in cl:
                    if pi not in k['p'] and min(w[1] + w[3], k['x1']) - max(w[1], k['x0']) > 0.5 * min(w[3], k['x1'] - k['x0']) and abs((w[2] + w[4] / 2) - k['cy']) < 10:
                        k['m'].append(w); k['p'].add(pi); break
                else: cl.append({'m': [w], 'p': {pi}, 'x0': w[1], 'x1': w[1] + w[3], 'cy': w[2] + w[4] / 2})
        for k in cl:
            if len(k['p']) >= minsup:
                cnt = collections.Counter(m[0] for m in k['m']); best = max(cnt.values())
                base.append(next(m for m in k['m'] if cnt[m[0]] == best))
    out = list(base)
    for m in miss:
        t, x, y, wd, h = m[:5]
        seen = collections.Counter(w[0] for p in passes[1:] for w in p
                                   if str(w[0]).strip() and min(x + wd, w[1] + w[3]) - max(x, w[1]) > 0.5 * min(wd, w[3]) and abs((y + h / 2) - (w[2] + w[4] / 2)) < 10)
        t = seen.most_common(1)[0][0] if seen else t
        if len(t) % 2 == 0 and len(t) >= 2 and t[:len(t) // 2].lower() == t[len(t) // 2:].lower(): t = t[:len(t) // 2]   # (`itit`, `pypy`: the slot read twice)
        out.append([t, x, y, wd, h])
    return out


CONSENSUS = True   # words found by several passes of the OCR (see consensus)
BAND = 150    # the height of the strip's pictures


def clean_strip_words(ws):
    """Only the strip's own words: the topmost row of words (the typed line, when the band holds it, is below), not the small labels of icons (flags, emoji), not a lone capital
    letter that is a clock or a symbol read as a letter, not a symbol. Returns (words, readable): a strip cut by the edge of the picture, or a row of more than eight words
    (the typed line, no strip), is not readable."""
    ws = [w for w in ws if str(w[0]).strip() and re.search(r'[^\W_]', w[0]) and not re.search(r"[^\w'’.,:;!?()\"-]", w[0])]
    if not ws: return [], True
    top = min(w[2] + w[4] / 2 for w in ws)
    ws = [w for w in ws if w[2] + w[4] / 2 - top < 14]
    if len(ws) > 8: return [], False
    if any(w[2] + w[4] > BAND - 8 or w[2] < 2 for w in ws): return [], False
    ws = [w for w in ws if not (w[0].isupper() and 2 <= len(w[0]) <= 3 and w[4] < 9.5) and not (len(re.sub(r'[^\w]', '', w[0])) == 1 and w[0] not in ('a', 'A', 'I'))]
    ws = [[re.sub(r"'([A-Z])\b", lambda m: "'" + m.group(1).lower(), w[0])] + list(w[1:]) for w in ws]   # (Al'S -> Al's)
    return ws, True


GAP = 16.0    # pixels: a gap wider than this between two words in the strip's picture separates two candidates (a space inside one is about 5)
JOIN = 2.0    # a gap narrower than this: one word that OCR cut in two


def strip_candidates(words, partial):
    """The words OCR read in the picture of the band -> candidates left to right (the band above the typed line holds nothing but the strip).
    A candidate is a run of words with small gaps (a phrase has spaces in it). The typed word itself, which the strip shows too, is left out."""
    ws = sorted(words, key=lambda w: w[1])
    runs = []
    for w in ws:
        if runs and w[1] - (runs[-1][-1][1] + runs[-1][-1][3]) <= GAP and abs(w[2] - runs[-1][-1][2]) < 14: runs[-1].append(w)
        else: runs.append([w])
    cands = []
    for r in runs:
        t = r[0][0]
        for a, b in zip(r, r[1:]): t += ('' if b[1] - (a[1] + a[3]) < JOIN else ' ') + b[0]
        cands.append(t)
    return cands, 0


def box_records(step_dir, texts):
    """manifest.jsonl + boxes.jsonl (Edge's grey text, in pictures of the box) -> records {"id", "n", "s"}."""
    boxes = {}
    for l in open(os.path.join(step_dir, 'boxes.jsonl'), encoding='utf-8-sig'):
        if l.strip():
            j = json.loads(l); boxes[j['f']] = j
    recs, empty = [], 0
    for l in open(os.path.join(step_dir, 'manifest.jsonl'), encoding='utf-8-sig'):
        if not l.strip(): continue
        j = json.loads(l)
        if 'error' in j: recs.append(j); continue
        prefix = texts[j['id']][:j['n']]
        m = re.search(r"[^\W_]+(?:'[^\W_]+)*'?$", prefix)
        partial = m.group(0) if m else ''
        bx = boxes.get(j['f'], {})
        ghost = ghost_text(bx, partial) if bx.get('grey', 0) > GREY_MIN else ''
        if bx.get('grey', 0) > GREY_MIN and not ghost: empty += 1
        recs.append({'id': j['id'], 'n': j['n'], 's': [ghost] if ghost else [], 'grey': bx.get('grey', 0)})
    return recs, empty


GREY_MIN = 40   # grey pixels right of the typed text: fewer than this is no grey text


def ghost_text(bx, partial):
    """What Edge's grey text says, as the text that would stand in place of the word being typed (the typed part of the word first).
    The picture's words: those right of the typed text (or on the lines below it) are the grey text; a word that holds the end of the typed text and the
    start of the grey text is cut at the typed part; the Tab key cap after the grey text is not a word."""
    end, band, gmax = bx['black_end'], bx['band'], bx.get('gmax', 10 ** 6)
    ws = []
    for t, x, y, w, h, b in (consensus(bx['wp']) if bx.get('wp') and CONSENSUS else bx.get('w', [])):
        if t.lower() == 'tab' and (w < 32 or h < 16): continue
        if b > band or (b == band and x + w > end + 6): ws.append((b, x, w, t))
    ws.sort()
    # the Tab key cap is drawn after the grey text and its grey pixels are the last ones: a word that ends where they end is the key cap (OCR reads it as El, E, Tab, CD ...)
    while ws and ws[-1][1] + ws[-1][2] > gmax - 6: ws.pop()
    if not ws: return ''
    first = ws[0]
    b, x, w, t = first
    head, rest = '', [r[3] for r in ws[1:]]
    if b == band and x < end - 2:                                        # one word holds the typed part and the start of the grey part
        if partial and t.lower().startswith(partial.lower()): tail = t[len(partial):]
        else: tail = t[int(round(len(t) * max(0.0, min(1.0, (end - x) / w)))):]
        head = partial + tail if tail else partial
        out = ([head] if tail else []) + rest
        if not tail: return (partial + ' ' + ' '.join(rest)).strip()
        return ' '.join(out).strip()
    if partial and b == band and x - end <= 4:                           # the grey part of the word being typed, apart from the typed part for OCR
        return ' '.join([partial + t] + rest).strip()
    return ' '.join(([partial] if partial else []) + [t] + rest).strip()


def strip_read(entry, partial):
    """One picture's entry of words.jsonl -> (candidates, readable, the words of the strip)."""
    if entry.get('unread', 0) > 0: return [], False, []   # ink of a word that no reading could make out: the strip is not read
    miss = []
    for m in entry.get('miss', []):
        if len(m) < 5: continue
        t, wd, h = m[0], m[3], m[4]
        if m[1] < 10 or m[1] + wd > 1024 - 10: continue       # ink at the edge of the picture is the edge of the window (a black line), not a slot of the strip
        if t in ('A', 'a', 'I', 'l', '|', '1'):       # a lone letter that the OCR could not read alone was guessed from its shape: a stroke is an I, a small round letter an a, the rest (symbols) is not a word
            if wd <= 3: t = 'I'
            elif 5 <= wd <= 8 and h <= 8: t = 'a'
            else: continue
        miss.append([t] + list(m[1:5]))
    raw = consensus(entry['wp'], miss) if entry.get('wp') and CONSENSUS else entry.get('w', [])
    ws, ok = clean_strip_words(raw)
    c, _ = strip_candidates(ws, partial)
    if c and partial and c[0] == partial and partial[0].islower(): c[0] = partial[0].upper() + partial[1:]   # the first slot repeats the typed word only with its first letter capital: the OCR lost the capital (`Co` read as `co`)
    return [x for x in c if x != partial], ok, ws


def hwkb_records(step_dir, texts):
    """manifest.jsonl + words.jsonl -> records {"id", "n", "s"}."""
    words = {}
    for l in open(os.path.join(step_dir, 'words.jsonl'), encoding='utf-8-sig'):
        if l.strip():
            j = json.loads(l); words[j['f']] = j
    recs, dropped = [], 0
    for l in open(os.path.join(step_dir, 'manifest.jsonl'), encoding='utf-8-sig'):
        if not l.strip(): continue
        j = json.loads(l)
        if 'error' in j: recs.append(j); continue
        text = texts[j['id']]
        prefix = text[:j['n']]
        m = re.search(r"[^\W_]+(?:'[^\W_]+)*'?$", prefix)
        partial = m.group(0) if m else ''
        w = words.get(j['f'], {})
        c, readable, _ = strip_read(w, partial)
        if not readable: dropped += 1
        d = 0
        recs.append({'id': j['id'], 'n': j['n'], 's': [x for x in c if x != partial]})
    return recs, dropped


def main():
    a = sys.argv[1:]
    arts, texts_path, runs = a[0], a[1], a[2]
    date = a[a.index('--date') + 1] if '--date' in a else datetime.date.today().isoformat()
    order, texts = {}, {}
    for i, l in enumerate(open(texts_path, encoding='utf-8')):
        if l.strip():
            j = json.loads(l); order[j['id']] = i; texts[j['id']] = j['text']
    groups = collections.defaultdict(list)
    for d in sorted(os.listdir(arts)):
        m = re.match(r'(?P<sys>[a-z-]+)\.(?P<os>[a-z0-9-]+)\.(?P<shard>[\w-]+)$', d)
        if m and m['sys'] in HEAD: groups[(m['sys'], m['os'])].append(os.path.join(arts, d))
    for (system, osn), dirs in sorted(groups.items()):
        h = HEAD[system]
        recs, metas, dropped, notes = [], [], 0, []
        for d in dirs:
            sd = os.path.join(d, h['step'])
            if not os.path.isdir(sd): notes.append(f'{os.path.basename(d)}: no output'); continue
            if h['step'] == 'hwkb':
                if os.path.exists(os.path.join(sd, 'words.jsonl')):
                    r, dr = hwkb_records(sd, texts); recs += r; dropped += dr
            elif h['step'] == 'edge' and os.path.exists(os.path.join(sd, 'boxes.jsonl')):
                r, dr = box_records(sd, texts); recs += r; dropped += dr
            elif os.path.exists(os.path.join(sd, 'records.jsonl')):
                for l in open(os.path.join(sd, 'records.jsonl'), encoding='utf-8-sig'):
                    if l.strip(): recs.append(json.loads(l))
            if os.path.exists(os.path.join(sd, 'meta.json')): metas.append(json.load(open(os.path.join(sd, 'meta.json'), encoding='utf-8-sig')))
        by = collections.defaultdict(list)
        for r in recs: by[r['id']].append(r)
        out, errors = [], []
        for i in sorted(by, key=lambda i: order.get(i, 1 << 30)):
            rs = [r for r in by[i] if 'error' in r] if not any('n' in r for r in by[i]) else [r for r in by[i] if 'n' in r]   # a text typed again: the good records win
            if any('error' in r for r in rs): out.append({'id': i, 'error': next(r['error'] for r in rs if 'error' in r)}); errors.append(i)
            else: out.extend(sorted(rs, key=lambda r: r['n']))
        m0 = metas[0] if metas else {}
        ver = {'predict': lambda m: 'msTextPrediction.dll ' + str(m.get('msTextPrediction.dll', '')),
               'hwkb': lambda m: str(m.get('text_input_host', '')),
               'edge': lambda m: 'Microsoft Edge ' + str(m.get('edge', ''))}[h['step']](m0)
        if dropped and h['step'] == 'edge': notes.append(f'{dropped} places had grey text in the picture that OCR could not read (recorded as nothing shown)')
        if h['step'] == 'edge': notes.append('records also hold "grey" (the number of grey pixels right of the typed text)')
        acc = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'check', 'accuracy.json'))).get({'windows-hardware-keyboard': 'strip', 'edge-text-prediction': 'edge'}.get(system, ''), None)
        if acc and system == 'windows-hardware-keyboard':
            notes.append(f"reading by OCR is approximate: {acc['after']['misread']} of {acc['after']['crops']} random crops looked at by hand had a word misread or missing ({acc['after']['rate_percent']} %; {acc['before']['rate_percent']} % with the first reader), see evals/windows/NOTES.md")
        if acc and system == 'edge-text-prediction':
            notes.append(f"reading by OCR: {acc['misread']} of {acc['read']} random crops looked at by hand (96 of them not English) had a word misread ({acc['rate_percent']} %), see evals/windows/NOTES.md")
        if system == 'windows-hardware-keyboard': notes.append('auto_space measured: taking the first candidate (Up arrow, Enter; or a click) puts a space after the word (evals/windows/check/autospace.json)')
        osn_full = m0.get('windows', '')
        mb = re.search(r'build (\d+)', osn_full)
        if mb and int(mb[1]) >= 22000 and 'Windows 10' in osn_full: osn_full = osn_full.replace('Windows 10', 'Windows 11') + ' (the registry names it Windows 10; the build is Windows 11 25H2)'
        if dropped and h['step'] == 'hwkb': notes.append(f'{dropped} places showed a strip that was cut by the edge of the picture and could not be read (recorded as nothing shown)')
        if h['step'] == 'hwkb': notes.append('the strip is read from pictures with OCR; candidates are left to right as shown (the left slot is the strip\'s first suggestion, the one Windows takes), the typed word (which the strip shows in the middle) left out; a candidate can be a phrase ("need to"); the text is typed on the 13th line of Notepad (12 empty lines before it) zoomed out to avoid wrapping; a lost key is pressed again')
        if h['step'] == 'predict': notes.append('every call asks for 3; the typed word itself is left out of s; the other languages needed Install-Language and the language in the user language list (the language feature alone gave empty lists)')
        header = {'system': system, 'version': ver, 'device': m0.get('runner', ''), 'os': osn_full, 'settings': h['settings'],
                  'date': date, 'auto_space': h['auto_space'], 'wait_ms': h['wait_ms'], 'notes': '; '.join(notes)}
        os.makedirs(os.path.join(runs, system), exist_ok=True)
        path = os.path.join(runs, system, f'{date}-{osn}.jsonl')
        with open(path, 'w', encoding='utf-8') as f:
            f.write(json.dumps(header, ensure_ascii=False) + '\n')
            for r in out: f.write(json.dumps(r, ensure_ascii=False) + '\n')
        print(path, len(by), 'texts,', sum(1 for r in out if 'n' in r), 'states,', len(errors), 'errors')


if __name__ == '__main__':
    main()
