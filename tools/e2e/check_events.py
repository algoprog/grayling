"""Checks the events of tools/e2e/gtk_box.py (`events.log`) for a burst of typing: nothing is ever doubled or stale.

  python3 check_events.py <events.log> <typed text> [<word the grey text completes>]

* every text the box held is the beginning of the typed text (or, after Tab, of the typed text and the word, and the space that Tab adds after it):
  no letter twice, none lost;
* every pre-edit that showed is the rest of the word for the text of that moment, or for a text that is further on in what was typed: the input
  method knows the keys it passed on before the program has put them in the box (GTK inserts them later, and on a slow computer many letters later), so
  a pre-edit may be ahead of the box, never behind it (a grey word for a text that the box already left is stale).
Prints the first thing that is wrong and exits 1, or `ok` and exits 0.
"""
import json
import sys

log = [json.loads(l) for l in open(sys.argv[1], encoding='utf-8') if l.strip()]
typed = sys.argv[2]
word = sys.argv[3] if len(sys.argv) > 3 else 'questions'
STEMS = [word]


def completes(text, pre):
    if pre == '':
        return True
    # After the space Tab added, the next word shows without the space it begins with.
    if any(text.endswith(w + ' ') for w in STEMS) and pre.strip() == pre and pre != '':
        return True
    for w in STEMS:
        for k in range(1, len(w) + 1):
            if text.endswith(w[:k]) and (pre == w[k:] or pre.startswith(w[k:] + ' ')):
                return True
    return False


full = typed + word[len(typed.split(' ')[-1]):] if STEMS else typed
texts = [e for e in log if e['k'] == 'T']
for e in texts:
    v = e['v']
    if v and not (typed.startswith(v) or (full + ' ').startswith(v)):
        print(f"the box held {v!r}, which is not the beginning of {typed!r} or {full!r}")
        sys.exit(1)
cur = ''
for i, e in enumerate(log):
    if e['k'] == 'T':
        cur = e['v']
    elif e['k'] == 'P':
        nxt = next((x['v'] for x in log[i + 1:] if x['k'] == 'T'), cur)
        ahead = [t for t in (typed[:k] for k in range(len(typed) + 1)) if t.startswith(cur)] + [full]
        if not (completes(cur, e['v']) or completes(nxt, e['v']) or any(completes(t, e['v']) for t in ahead)):
            print(f"the pre-edit {e['v']!r} showed over {cur!r} (next text {nxt!r})")
            sys.exit(1)
print('ok')
