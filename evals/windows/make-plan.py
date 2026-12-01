#!/usr/bin/env python3
"""Writes plan.json: the jobs of a run (one job each; the artifact of a job is named `<system>.<os>.<shard>`).

  make-plan.py            all of them
  make-plan.py rerun      the strip and Edge again with the pictures kept, and the auto_space check
  make-plan.py edge       Edge only (with the check), and Windows' prediction in the languages as a person adds them (Install-Language)
"""
import json, sys
LANGS = {'en': 'en-US', 'es': 'es-ES', 'de': 'de-DE', 'fr': 'fr-FR', 'pt': 'pt-BR', 'it': 'it-IT', 'el': 'el-GR', 'pl': 'pl-PL', 'tr': 'tr-TR'}
ONLY = sys.argv[1] if len(sys.argv) > 1 else ''
jobs = []


def job(system, os_, shard, kind, lang, sh='0/1', limit='0', caps='', extra=''):
    jobs.append({'name': f'{system}.{os_}.{shard}', 'os': os_, 'kind': kind, 'texts': 'texts', 'lang': lang, 'shard': sh, 'limit': limit, 'caps': caps, 'extra': extra})


if ONLY == 'rerun':
    # the strip and Edge again with the pictures kept, and the auto_space check of the strip
    job('windows-hardware-keyboard-autospace', 'windows-11-arm', 'check', 'autospace', 'en')
    for i in range(8):
        job('windows-hardware-keyboard', 'windows-11-arm', f'en{i}', 'hwkb', 'en', sh=f'{i}/8')
    for i in range(8):
        job('edge-text-prediction', 'windows-2025', f'en{i}', 'edge', 'en', sh=f'{i}/8')
    for l in LANGS:
        if l != 'en': job('edge-text-prediction', 'windows-2025', l, 'edge', l)
elif ONLY != 'edge':
    # 1. Windows' text prediction (the touch keyboard's): every language, on the two images that have it
    # (the other languages need the language added as in Settings: Install-Language and the language list: extra='install-language'; with the
    # language feature alone (Add-WindowsCapability) every call answered with an empty list)
    for os_ in ('windows-2025', 'windows-11-arm'):
        for l, tag in LANGS.items():
            job('windows-text-prediction', os_, l, 'predict', l, caps=tag, extra='' if l == 'en' else 'install-language')
    # 2. the hardware keyboard's suggestion strip: Windows 11, English
    for i in range(8):
        job('windows-hardware-keyboard', 'windows-11-arm', f'en{i}', 'hwkb', 'en', sh=f'{i}/8')
else:
    # the other languages of Windows' prediction, with the language added as in Settings (Install-Language): two texts each, to see whether anything comes
    for os_ in ('windows-2025', 'windows-11-arm'):
        job('windows-text-prediction-install', os_, 'es', 'predict', 'es', sh='0/10', limit='2', caps='es-ES', extra='install-language')
if ONLY != 'rerun':
  # 3. Edge's text prediction: English in 8 shards, the other languages one job each
  for i in range(8):
    job('edge-text-prediction', 'windows-2025', f'en{i}', 'edge', 'en', sh=f'{i}/8')
  for l in LANGS:
    if l != 'en':
        job('edge-text-prediction', 'windows-2025', l, 'edge', l)
  # the check: the same ten English sentences with the Tab method (Tab at every place, then Ctrl+Z), and again with every picture kept
  job('edge-text-prediction-probe', 'windows-2025', 'tab', 'edgeprobe', 'en', sh='0/12', limit='10')
  job('edge-text-prediction-check', 'windows-2025', 'pictures', 'edgecheck', 'en', sh='0/12', limit='10')
json.dump(jobs, open(__file__.replace('make-plan.py', 'plan.json'), 'w'), indent=1)
print(len(jobs), 'jobs')
