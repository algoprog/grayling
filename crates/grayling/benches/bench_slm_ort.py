"""The Python engine's small model (ONNX Runtime + NumPy) timed as examples/bench_slm.rs times the Rust one, for a side-by-side table.

    GRAY_REF=<server/suggest/py> REPS=15 python bench_slm_ort.py <release folder> [threads...]
"""
import sys, time, json, os, statistics
sys.path.insert(0, os.environ.get('GRAY_REF', '/tmp/gray-ref/server/suggest/py'))
import numpy as np
from hydor_suggest.config import config_from_dict
from hydor_suggest.ort_slm import OrtSlm, last_logits, log_softmax
folder = sys.argv[1]
threads = [int(x) for x in sys.argv[2:]] or [1, 2, 4]
cfg = config_from_dict(json.load(open(os.path.join(folder, 'config.json')))['slm'])
w = os.path.join(folder, 'model.safetensors')
def status():
    d = {}
    for l in open('/proc/self/status'):
        k, _, v = l.partition(':')
        d[k] = v.split()[0] if v.split() else '0'
    return f"RSS {int(d['VmRSS'])//1024} MB (anon {int(d['RssAnon'])//1024} MB, file {int(d['RssFile'])//1024} MB)"
s = 12345
ids = []
for _ in range(250):
    s = (s * 6364136223846793005 + 1442695040888963407) % 2**64
    ids.append(6 + ((s >> 33) % (min(cfg.vocab, 50000) - 6)))
def med(v): return statistics.median(v) * 1e3
reps = int(os.environ.get('REPS', 15))
print(status())
for th in threads:
    t = time.perf_counter()
    m = OrtSlm(cfg, w, threads=th, folders=[folder])
    load = (time.perf_counter() - t) * 1e3
    last_logits(m, [1, 5])
    after = status()
    pt = []
    for _ in range(reps):
        t = time.perf_counter(); row, st = last_logits(m, ids); pt.append(time.perf_counter() - t)
    body, out, tot = [], [], []
    for i in range(reps * 4):
        t0 = time.perf_counter()
        z, _ = m.body([6 + i], st)
        t1 = time.perf_counter()
        m.logits(z)
        t2 = time.perf_counter()
        body.append(t1 - t0); out.append(t2 - t1); tot.append(t2 - t0)
    t = time.perf_counter(); r, _ = last_logits(m, [7], st); log_softmax(r); lp = (time.perf_counter() - t) * 1e3
    print(f"threads {th}: load {load:8.2f} ms | prompt 250: {med(pt):8.2f} ms | one token after 250: {med(tot):8.2f} ms (body {med(body):8.2f}, output {med(out):8.2f}) | with log-softmax {lp:8.2f} ms | {after}")
    m.close()
