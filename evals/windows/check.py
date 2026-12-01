#!/usr/bin/env python3
"""The check of how Edge's grey text is read.

The run records (evals/runs/edge-text-prediction/...) come from typing the texts as a person does and reading the grey text in a picture of the box
(OCR). The first method was different: at each place press Tab (the page prevents its default, so the focus stays), read what was added to the
textarea, put the text back with Ctrl+Z. This compares the two on the ten sentences that both typed (`edge-text-prediction-probe`), place by place:

  check.py <records of the picture method .jsonl> <records of the Tab method .jsonl> [out.json]   (the Tab records of the ten: check/probe-ten-sentences.jsonl)

It prints how often the two agree on whether something is shown, and, where both show something, how often it is the same text. A difference is not
only noise: after a Tab and a Ctrl+Z, Edge does not show the continuation of the same grey text at the next letter, as it does when a person
types on (the grey text shrinks by the typed letter), so the Tab method misses those places.
"""
import json, re, sys

def load(path):
    out = {}
    for l in open(path, encoding='utf-8'):
        j = json.loads(l)
        if 'n' in j: out[(j['id'], j['n'])] = j
    return out

def main():
    pic, tab = load(sys.argv[1]), load(sys.argv[2])
    keys = sorted(set(pic) & set(tab))
    c = {'places': len(keys), 'agree_shown': 0, 'both': 0, 'same_text': 0, 'only_picture': 0, 'only_tab': 0}
    cont = {'after_tab_hit': 0, 'picture_shows': 0}
    rows = []
    for k in keys:
        a, b = bool(pic[k]['s']), bool(tab[k]['s'])
        c['agree_shown'] += a == b
        if a and b:
            c['both'] += 1
            c['same_text'] += pic[k]['s'][0].strip() == tab[k]['s'][0].strip()
        c['only_picture'] += a and not b
        c['only_tab'] += b and not a
        if a != b or (a and b and pic[k]['s'][0] != tab[k]['s'][0]): rows.append({'id': k[0], 'n': k[1], 'picture': pic[k]['s'], 'tab': tab[k]['s']})
    print(json.dumps(c))
    if len(sys.argv) > 3: json.dump({**c, 'differences': rows}, open(sys.argv[3], 'w'), indent=1, ensure_ascii=False)

main()
