"""How many pixels differ between two `xwd` files (24/32 bits per pixel), in a region: the way to tell that grey text showed.

  python3 xwd_diff.py a.xwd b.xwd [x y width height]
"""
import struct
import sys


def load(path):
    d = open(path, 'rb').read()
    f = struct.unpack('>25I', d[:100])
    header, w, h, bpl, ncolors = f[0], f[4], f[5], f[12], f[19]
    return d, header + ncolors * 12, w, h, bpl


a, b = load(sys.argv[1]), load(sys.argv[2])
w, h = a[2], a[3]
x0, y0, rw, rh = (list(map(int, sys.argv[3:7])) + [0, 0, w, h])[:4] if len(sys.argv) >= 7 else (0, 0, w, h)
step = a[4] // w
n = 0
for y in range(y0, min(h, y0 + rh)):
    ra = a[0][a[1] + y * a[4] + x0 * step: a[1] + y * a[4] + min(w, x0 + rw) * step]
    rb = b[0][b[1] + y * b[4] + x0 * step: b[1] + y * b[4] + min(w, x0 + rw) * step]
    if ra == rb:
        continue
    for i in range(0, len(ra), step):
        if any(abs(ra[i + k] - rb[i + k]) > 24 for k in range(3)):
            n += 1
print(n)
