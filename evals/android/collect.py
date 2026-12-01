"""Pull the records of finished instrumentation runs off the phone and write evals/runs/<system>/<date>.jsonl (+ .raw.jsonl.gz, side file).
usage: python3 collect.py CONTAINER SYSTEM OUT[,OUT2,...] --pkg PACKAGE --wait-ms N --auto-space true|false --settings "a; b; c" [--notes "..."] [--date YYYY-MM-DD]
OUT are the names the runs wrote (files/<OUT>.jsonl on the phone); several are merged into one file."""
import argparse, datetime, gzip, json, os, re, subprocess, sys

ap = argparse.ArgumentParser()
ap.add_argument("container"); ap.add_argument("system"); ap.add_argument("outs")
ap.add_argument("--pkg", required=True); ap.add_argument("--wait-ms", type=int, required=True)
ap.add_argument("--auto-space", required=True); ap.add_argument("--settings", required=True)
ap.add_argument("--notes", default=""); ap.add_argument("--date", default=datetime.date.today().isoformat())
ap.add_argument("--records", default=None, help="records file to use instead of the phone's (FUTO: the OCR'd one)")
ap.add_argument("--texts", required=True, help="texts.jsonl: states after the last character (n = length) are left out, as the spec asks (n = 0 .. length-1)")
ap.add_argument("--version", default=None); ap.add_argument("--os", dest="osdesc", default=None); ap.add_argument("--device", default=None)
ap.add_argument("--dest", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "runs"))
a = ap.parse_args()

def adb(*args):
    return subprocess.run(["docker", "exec", a.container, "/work/sdk/platform-tools/adb", *args], capture_output=True, text=True, check=True).stdout

def pull(name):
    return adb("shell", "run-as org.grayling.evals.app cat files/" + name)

pk = adb("shell", "dumpsys package " + a.pkg)
vn = re.search(r"versionName=(\S+)", pk).group(1); vc = re.search(r"versionCode=(\d+)", pk).group(1)
version = a.version or f"{vn} (versionCode {vc})"
props = {k: adb("shell", "getprop " + k).strip() for k in ("ro.build.version.release", "ro.build.version.sdk", "ro.build.fingerprint", "ro.product.cpu.abi")}
osdesc = a.osdesc or f"Android {props['ro.build.version.release']} (API {props['ro.build.version.sdk']}), {props['ro.build.fingerprint']}"
device = a.device or "Android emulator (Pixel 6 profile, 1080x2400 at 420 dpi, 4 cores, 4 GB, KVM, swiftshader_indirect), headless, in Docker"
stats = {}
recs, raws = [], []
for o in a.outs.split(","):
    if a.records:
        recs += [l for l in open(a.records, encoding="utf-8").read().splitlines() if l.strip()]
    else:
        recs += [l for l in pull(o + ".jsonl").splitlines() if l.strip()]
    raws += [l for l in pull(o + ".raw.jsonl").splitlines() if l.strip()]
    try: stats[o] = json.loads(pull(o + ".stats.json"))
    except Exception: stats[o] = None
notes = a.notes
tlen = {}
for l in open(a.texts, encoding="utf-8"):
    if l.strip():
        t = json.loads(l); tlen[t["id"]] = len(t["text"])
recs = [l for l in recs if "error" in json.loads(l) or json.loads(l)["n"] < tlen[json.loads(l)["id"]]]
raws = [l for l in raws if json.loads(l)["n"] < tlen[json.loads(l)["id"]]]
# a text that had to be typed again leaves lines of its failed try in the side file: keep the last line of every (id, n) of a typed text
typed = {json.loads(l)["id"] for l in recs if "error" not in json.loads(l)}
last = {}
for l in raws:
    r = json.loads(l)
    if r["id"] in typed: last[(r["id"], r["n"])] = l
raws = list(last.values())
# the same for records: one line per (id, n)
seen = {}
for l in recs:
    r = json.loads(l)
    if "error" in r: seen[(r["id"], -1)] = l
    elif (r["id"], r["n"]) not in seen: seen[(r["id"], r["n"])] = l
recs = list(seen.values())
errs = [json.loads(l) for l in recs if "error" in json.loads(l)]
head = {"system": a.system, "version": version, "device": device, "os": osdesc, "settings": [s.strip() for s in a.settings.split(";") if s.strip()],
        "date": a.date, "auto_space": a.auto_space == "true", "wait_ms": a.wait_ms,
        "notes": notes + f" typed exactly: {len(typed)} texts, errors: {len(errs)}. run stats: {json.dumps(stats)}"}
d = os.path.join(a.dest, a.system); os.makedirs(d, exist_ok=True)
base = os.path.join(d, a.date)
body = "\n".join(recs) + "\n"
data = json.dumps(head, ensure_ascii=False) + "\n" + body
if len(data) > 2_000_000:
    with gzip.open(base + ".jsonl.gz", "wt", encoding="utf-8") as f: f.write(data)
    print("wrote", base + ".jsonl.gz")
else:
    open(base + ".jsonl", "w", encoding="utf-8").write(data)
    print("wrote", base + ".jsonl")
os.makedirs(os.path.join(d, "raw"), exist_ok=True)   # the side file (what the strip showed before the filter, and the time to the last change) is kept apart, so that no reader of runs/<system>/ takes it for a run
with gzip.open(os.path.join(d, "raw", a.date + ".jsonl.gz"), "wt", encoding="utf-8") as f: f.write("\n".join(raws) + "\n")
print(len(typed), "typed,", len(errs), "errors", [e["id"] + ": " + e["error"][:60] for e in errs][:5])
