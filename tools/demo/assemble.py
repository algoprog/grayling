#!/usr/bin/env python3
"""Pictures of film.mjs (<dir>/timeline.json, f*.png) -> animated GIF (1600x900, what the README shows at half size, sharp on dense screens), animated WebP
(the same, lossless), and a still PNG.

python3 assemble.py <film dir> <docs/images dir> <dark|light> [--still-take N]

Every picture is kept as long as it was shown, in whole centiseconds (a GIF has no finer), and times are rounded so that the
film is as long as the sum, not a sum of rounding errors. The still is the picture on the screen just before the Nth word was taken."""
import json, sys, os, io
from PIL import Image

film, out, theme = sys.argv[1], sys.argv[2], sys.argv[3]
take = int(sys.argv[sys.argv.index('--still-take') + 1]) if '--still-take' in sys.argv else 3
GIF_COLORS = int(os.environ.get('GIF_COLORS', '256'))

t = json.load(open(f'{film}/timeline.json'))
takes = json.load(open(f'{film}/takes.json'))
frames = t['frames']

# durations in 10 ms, rounded on the running total
total = 0.0
ends = []
for f in frames:
    total += f['ms']
    ends.append(round(total / 10) * 10)
durs, prev = [], 0
for e in ends:
    durs.append(max(10, e - prev))
    prev = e
# a GIF player shows anything under 20 ms as 100 ms: give such a picture to the one before
merged, files = [], []
for f, d in zip(frames, durs):
    if d < 20 and merged:
        merged[-1] += d
    else:
        merged.append(d)
        files.append(f['file'])
durs = merged
print(f'{len(files)} pictures, {sum(durs) / 1000:.2f} s')

def load(name):
    return Image.open(f'{film}/{name}').convert('RGB')

# the still: what was on the screen just before Tab of the Nth take
t_still = takes[take]['at'] - 20
acc, still = 0, files[0]
for f, d in zip(files, durs):
    if acc <= t_still < acc + d:
        still = f
        break
    acc += d
load(still).save(f'{out}/demo-{theme}.png', optimize=True)
print('still', still, 'at', t_still / 1000)

# WebP, 1600x900
imgs = [load(f) for f in files]
imgs[0].save(f'{out}/demo-{theme}.webp', save_all=True, append_images=imgs[1:], duration=durs, loop=0, lossless=True, quality=100, method=4)
print('webp', os.path.getsize(f'{out}/demo-{theme}.webp') / 1e6, 'MB')

# GIF, 1600x900, one palette for the whole film (the pictures are few colours: about 1 MB)
small = imgs
w, h = small[0].size
sample = Image.new('RGB', (w, h * min(len(small), 24)))
step = max(1, len(small) // 24)
for k, im in enumerate(small[::step][:24]):
    sample.paste(im, (0, h * k))
pal = sample.quantize(colors=GIF_COLORS, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE)
q = [im.quantize(palette=pal, dither=Image.Dither.NONE) for im in small]
q[0].save(f'{out}/demo-{theme}.gif', save_all=True, append_images=q[1:], duration=durs, loop=0, optimize=False, disposal=1)
print('gif', os.path.getsize(f'{out}/demo-{theme}.gif') / 1e6, 'MB')
