#!/usr/bin/env python3
"""Is the grey text the size of the typed text, on its baseline? `fontmetrics.py PNG SCALE CX CY CH SIZE` (the caret's rectangle and the font size in
points, from the harness's `grey_frame` report) for the text "how to m" typed and "ake the" in grey: of the typed "m" and the grey "a" the top row
(the x-height) and the bottom row (the baseline), of the typed "h" (the first letter) and the grey "k" the top row (the ascenders), in rows of the
picture, said as JSON with the differences grey - typed. Dark text on a light ground (light appearance)."""
import json, sys
from PIL import Image

png, sc, cx, cy, ch, size = sys.argv[1], *map(float, sys.argv[2:7])
im = Image.open(png).convert("RGB")
px = im.load()
W, H = im.size
r0, r1 = max(0, int((cy - 4) * sc)), min(H, int((cy + ch + 8) * sc))


def dark(x, y, limit):
    """Ink: darker than `limit` and grey (the blue of a text cursor or of a focus ring is not text)."""
    r, g, b = px[x, y]
    return (r + g + b) / 3 < limit and max(r, g, b) - min(r, g, b) <= 40


def ink(x0, x1):
    """(top, bottom) rows of ink in the columns x0..x1 (points) of the caret's line, or None."""
    rows = []
    for y in range(r0, r1):
        for x in range(max(0, int(x0 * sc)), min(W, int(x1 * sc))):
            if dark(x, y, 200):
                rows.append(y)
                break
    return (min(rows), max(rows)) if rows else None


def first_ink_x(x0, x1):
    for x in range(max(0, int(x0 * sc)), min(W, int(x1 * sc))):
        if any(dark(x, y, 160) for y in range(r0, r1)):
            return x / sc
    return None


m = ink(cx - 0.9 * size, cx - 2.5)
a = ink(cx + 2.5, cx + 0.45 * size)
k = ink(cx + 0.5 * size, cx + 1.0 * size)
left = first_ink_x(cx - 12 * size, cx - 2.5)
h = ink(left, left + 0.5 * size) if left is not None else None
out = {"scale": sc, "typed_m": m, "grey_a": a, "typed_h": h, "grey_k": k}
if m and a:
    out["baseline_diff_px"] = a[1] - m[1]
    out["xheight_diff_px"] = a[0] - m[0]
if h and k:
    out["ascender_diff_px"] = k[0] - h[0]
print(json.dumps(out))
