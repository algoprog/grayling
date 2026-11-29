#!/usr/bin/env python3
"""Is the grey text on the baseline of the text before it? `baseline.py PNG SCALE CX CY CH` (the caret's rectangle in points, from the harness's
`grey_frame` report): the bottom row of the dark letters just left of the caret ("es" of "ques") and of the grey letters just right of it ("ti"
of "tions"), neither with a descender, are measured in the picture and said as JSON. Light appearance only (dark text on a light ground)."""
import json, sys
from PIL import Image

png, sc, cx, cy, ch = sys.argv[1], *map(float, sys.argv[2:6])
im = Image.open(png).convert("RGB")
px = im.load()


def bottom(x0, x1, lo, hi):
    """The lowest row with ink whose lightness is in [lo, hi), in the columns x0..x1 and round the caret's line."""
    rows = []
    for y in range(max(0, int((cy - 4) * sc)), min(im.size[1], int((cy + ch + 8) * sc))):
        for x in range(max(0, int(x0 * sc)), min(im.size[0], int(x1 * sc))):
            r, g, b = px[x, y][:3]
            if lo <= (r + g + b) / 3 < hi:
                rows.append(y)
                break
    return (min(rows), max(rows)) if rows else None


black = bottom(cx - 11, cx - 1.5, 0, 120)
grey = bottom(cx + 2, cx + 14, 140, 215)
out = {"black_rows": black, "grey_rows": grey}
if black and grey:
    out["diff_px"] = grey[1] - black[1]
    out["scale"] = sc
print(json.dumps(out))
