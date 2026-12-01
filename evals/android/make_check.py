"""Check sheets: for random states, the typed text and the suggestion strip as the screen showed them, with what was recorded under them.
usage: python3 make_check.py SHOTS_DIR SHOTS.json ORIG_RECORDS.json OUT_PREFIX [--per 5]
SHOTS.json: what RunTest's shots mode wrote (state, screenshot name, the strip read on the replay); ORIG: the records of the real run for the same states."""
import json, os, sys
from PIL import Image, ImageDraw, ImageFont

shots_dir, shots_json, orig_json, prefix = sys.argv[1:5]
per = int(sys.argv[sys.argv.index("--per") + 1]) if "--per" in sys.argv else 5
shots = json.load(open(shots_json, encoding="utf-8"))
orig = {(r["id"], r["n"]): r for r in json.load(open(orig_json, encoding="utf-8"))}
try:
    font = ImageFont.truetype("DejaVuSans.ttf", 26)
except OSError:
    font = ImageFont.load_default()
sheets = []
diff = 0
for pg in range(0, len(shots), per):
    items = shots[pg:pg + per]
    W, H = 1080, 140 + 190 + 90
    m = Image.new("RGB", (W, H * len(items)), (20, 20, 20))
    d = ImageDraw.Draw(m)
    for i, s in enumerate(items):
        y = i * H
        im = Image.open(os.path.join(shots_dir, s["shot"] + ".png")).convert("RGB")
        m.paste(im.crop((0, 100, W, 240)), (0, y))                 # the box with the typed text
        m.paste(im.crop((0, 1490, W, 1680)), (0, y + 140))         # the strip
        o = orig.get((s["id"], s["n"]))
        if "crop" in s:   # a strip read from pixels (FUTO): the replay holds the picture, not words
            d.text((8, y + 335), f"#{pg+i}  typed {s['n']} chars | recorded (OCR of the first run): {o['s'] if o else '?'}", font=font, fill=(255, 200, 0))
            continue
        same = o is not None and o["s"] == s["s"]
        diff += 0 if same else 1
        d.text((8, y + 335), f"#{pg+i}  typed {s['n']} chars | replay: {s['s']} | first run: {o['s'] if o else '?'}  {'same' if same else 'DIFFERENT'}", font=font, fill=(255, 200, 0))
    m.save(f"{prefix}_{pg // per:02d}.png")
    sheets.append(f"{prefix}_{pg // per:02d}.png")
print("\n".join(sheets)); print("replay differs from the first run in", diff, "of", len(shots), "states")
