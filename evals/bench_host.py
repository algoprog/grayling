#!/usr/bin/env python3
"""Latency and memory of the real `grayling` program at the desktop app's settings (Python 3.11, standard library only).

    python3 evals/bench_host.py latency --plan small|both [--threads N] [--out FILE]   texts typed key by key; ms of every suggestion
    python3 evals/bench_host.py cold    --plan small|both [--threads N] [--times 3]    the first suggestion after the models were let go
    python3 evals/bench_host.py memory  [--quant q4]                                   resident memory of the host and of llama-server

Environment: as run_grayling.py (GRAYLING_BIN, GRAYLING_EVALS_WORK, GRAYLING_EVALS_MODELS, GRAYLING_LLAMA_SERVER).

The settings are the app's: personal model off (nothing learnt, as in the comparison), threads left at the host's default (0: two for the small model,
the smaller of 4 and half the cores for llama-server) unless --threads says, the language model "auto" at its 8-bit size (--plan small turns it off),
precision 0.2 (More), the request the app sends for the word at the caret (no fix of a word typed wrong: the app asks that apart). `cold` lets the host
let go of its models by the same way it does after ten idle minutes, with the waiting times made short (GRAYLING_TEST_TIMINGS, 4 s).
"""
import argparse, json, os, statistics, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import run_grayling as R  # noqa: E402


def load_avg():
    return open("/proc/loadavg").read().split()[0]


def pids():
    """(the engine host's pid, llama-server's pid or None) of the host this script started: found by the data folder in their environment / command line."""
    host = llama = None
    for d in os.listdir("/proc"):
        if not d.isdigit():
            continue
        try:
            cmd = open("/proc/%s/cmdline" % d, "rb").read().split(b"\0")
            env = open("/proc/%s/environ" % d, "rb").read()
        except OSError:
            continue
        mine = R.WORK.encode() in env or any(R.WORK.encode() in c for c in cmd)
        if not mine:
            continue
        if cmd and cmd[0].endswith(b"grayling") and b"serve" in cmd:
            host = int(d)
        if cmd and cmd[0].endswith(b"llama-server"):
            llama = int(d)
    return host, llama


def rss(pid):
    """(anonymous, file-backed) MB of a process: its own, and what is mapped from the model files and the system can take back."""
    if pid is None:
        return None
    try:
        s = open("/proc/%d/status" % pid).read()
    except OSError:
        return None
    kb = lambda k: next(int(l.split()[1]) for l in s.splitlines() if l.startswith(k)) / 1024
    return round(kb("RssAnon:"), 1), round(kb("RssFile:"), 1)


def llama_model(pid):
    """The model file llama-server was started with, and its thread count (from its command line)."""
    if pid is None:
        return None
    try:
        c = open("/proc/%d/cmdline" % pid, "rb").read().decode().split("\0")
    except OSError:
        return None
    return {"model": os.path.basename(c[c.index("-m") + 1]), "threads": int(c[c.index("-t") + 1])}


def start(llm, threads, quant=None, timings=None):
    """A host with the settings of the app (all put explicitly: the host keeps them in its data folder). With the language model on, the host is
    started again until the engine answers with it (the host can leave the engine without the language model when llama-server came up while
    the engine was loading: that is not what is measured here)."""
    for attempt in range(4):
        host = start_once(llm, threads, quant, timings)
        if llm == "off" or host.suggest("The weather is nice today and ", 0.2, "bench")["plan"] != "slm":
            return host
        print("the engine has no language model (plan slm): the host is started again", file=sys.stderr)
        host.stop()
    raise SystemExit("the language model never connected")


def start_once(llm, threads, quant=None, timings=None):
    R.prepare_home()
    if timings:
        old = R.env
        R.env = lambda: dict(old(), GRAYLING_TEST_TIMINGS=timings)
    host = R.Host()
    # every setting that matters is put explicitly: the host keeps its settings in the data folder between runs
    host.call("PUT", "/v1/settings", {"personalise": False, "llm": llm, "threads": threads or 0, "quant": quant or "q8"})
    host.call("POST", "/v1/warm")
    ready(host, llm)
    return host


def ready(host, llm, timeout=600):
    t0 = time.time()
    while True:
        st = host.call("GET", "/v1/state")[2]["status"]
        if st["state"] == "ready" and (llm == "off" or st.get("llm", {}).get("state") == "ready"):
            return
        if st["state"] == "failed" or time.time() - t0 > timeout:
            raise SystemExit("the host is not ready: %s" % json.dumps(st)[:300])
        if st["state"] == "ready":
            host.suggest("Hello", 0.2, "bench")
        time.sleep(0.5)


def letters(prefix):
    i = len(prefix)
    while i > 0 and (prefix[i - 1].isalpha() or prefix[i - 1] in "'-’"):
        i -= 1
    return len(prefix) - i


def pct(v, q):
    v = sorted(v)
    return v[min(len(v) - 1, int(q * len(v)))]


def summary(rows, key):
    out = {}
    for name, pick in (("all keys", lambda r: True), ("2+ letters typed", lambda r: r["letters"] >= 2)):
        v = [r[key] for r in rows if pick(r)]
        out[name] = {"n": len(v), "median": round(statistics.median(v), 1), "mean": round(statistics.mean(v), 1), "p90": round(pct(v, 0.9), 1), "p99": round(pct(v, 0.99), 1)}
    return out


def pick_texts(path):
    """The comparison's texts: 60 messages, 60 English sentences and 4 sentences of each of the 8 other languages."""
    texts = [json.loads(l) for l in open(path, encoding="utf-8")]
    out, seen = [], {}
    for t in texts:
        if t["set"] == "messages" or (t["set"] == "sentences" and t["lang"] == "en"):
            out.append(t)
        else:
            seen[t["lang"]] = seen.get(t["lang"], 0) + 1
            if seen[t["lang"]] <= 4:
                out.append(t)
    return out


def latency(a):
    texts = pick_texts(a.texts)
    host = start("off" if a.plan == "small" else "auto", a.threads)
    try:
        for w in ("Please let me know if you have any ques", "The weather is nice today and ", "Hello"):
            host.suggest(w, 0.2, "bench")  # warm up (not recorded)
        loads = [load_avg()]
        rows = []
        t_start = time.time()
        for ti, t in enumerate(texts):
            for n in range(len(t["text"])):
                t0 = time.perf_counter()
                ans = host.suggest(t["text"][:n], 0.2, "bench")
                ms = (time.perf_counter() - t0) * 1000
                rows.append({"letters": letters(t["text"][:n]), "ms": ms, "engine_ms": ans.get("ms", {}).get("total"), "plan": ans.get("plan")})
            if ti % 10 == 0:
                loads.append(load_avg())
                print("%d/%d texts, %.0f s, load %s" % (ti + 1, len(texts), time.time() - t_start, loads[-1]), file=sys.stderr, flush=True)
        loads.append(load_avg())
        host_pid, llama_pid = pids()
        res = {"what": "latency", "plan": a.plan, "threads_setting": a.threads or "default (0)", "binary": subprocess.run([R.BIN, "version"], env=R.env(), capture_output=True, text=True).stdout.strip(),
               "texts": len(texts), "requests": len(rows), "load_average_seen": [float(x) for x in loads], "load_min_max": [min(map(float, loads)), max(map(float, loads))],
               "client_ms": summary(rows, "ms"), "engine_ms": summary([r for r in rows if r["engine_ms"] is not None], "engine_ms"),
               "plans": {p: sum(1 for r in rows if r["plan"] == p) for p in sorted({str(r["plan"]) for r in rows})}, "memory_mb": {"host": rss(host_pid), "llama": rss(llama_pid)},
               "settings": host.call("GET", "/v1/state")[2]["settings"], "llama_server": llama_model(llama_pid),
               "cpu": next((l.split(":", 1)[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), "")}
        print(json.dumps(res, indent=1))
        if a.out:
            json.dump(dict(res, raw=[[r["letters"], round(r["ms"], 2), r["engine_ms"], r["plan"]] for r in rows]), open(a.out, "w"))
    finally:
        host.stop()


def cold(a):
    llm = "off" if a.plan == "small" else "auto"
    host = start(llm, a.threads, timings="worker_idle=4000,llama_idle=4000")
    try:
        results = []
        text = "Please let me know if you have any ques"
        for k in range(a.times):
            for w in (text, "The weather is nice today and "):
                host.suggest(w, 0.2, "bench")
            # let go: wait until the engine's memory is back and llama-server is gone
            t0 = time.time()
            while time.time() - t0 < 120:
                hp, lp = pids()
                m = rss(hp)
                if (m is None or m[0] < 80) and lp is None:
                    break
                time.sleep(0.5)
            hp, lp = pids()
            before = {"host": rss(hp), "llama": rss(lp), "waited_s": round(time.time() - t0, 1)}
            started = None
            req = {"surface": "text", "text": text, "precision": 0.2, "fix": False, "tab": "cold"}
            t1 = time.perf_counter()
            first = first_llm = None
            plans = []
            while time.perf_counter() - t1 < 120:
                st, none, ans = host.call("POST", "/v1/suggest", req)
                now = (time.perf_counter() - t1) * 1000
                if st == 200:
                    if first is None:
                        first = now
                        plans.append(ans["plan"])
                    if llm == "off" or ans["plan"] in ("mix", "llm"):
                        first_llm = now
                        break
                time.sleep(0.01)
            results.append({"llama_server": llama_model(pids()[1]), "unloaded_before": before, "first_answer_ms": round(first, 1) if first else None, "first_answer_plan": plans[0] if plans else None,
                            "first_answer_with_language_model_ms": round(first_llm, 1) if first_llm and llm != "off" else None})
            print(json.dumps(results[-1]), file=sys.stderr, flush=True)
        print(json.dumps({"what": "cold", "plan": a.plan, "threads_setting": a.threads or "default (0)", "load": load_avg(), "runs": results}, indent=1))
    finally:
        host.stop()


def memory(a):
    out = {"what": "memory", "load": load_avg(), "quant": a.quant or "q8 (default)"}
    texts = pick_texts(a.texts)[:30]
    for plan in ("small", "both"):
        host = start("off" if plan == "small" else "auto", a.threads, quant=a.quant, timings="worker_idle=6000,llama_idle=6000")
        try:
            for t in texts:
                for n in range(0, len(t["text"]), 2):
                    host.suggest(t["text"][:n], 0.2, "bench")
            hp, lp = pids()
            out[plan] = {"host_loaded": rss(hp), "llama": rss(lp), "llama_server": llama_model(lp)}
            time.sleep(0.2)
            t0 = time.time()
            while time.time() - t0 < 60:
                hp, lp = pids()
                m = rss(hp)
                if (m is None or m[0] < 80) and lp is None:
                    break
                time.sleep(0.5)
            hp, lp = pids()
            out[plan]["host_unloaded"] = rss(hp)
            out[plan]["llama_after_unload"] = rss(lp)
        finally:
            host.stop()
    print(json.dumps(out, indent=1))


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=["latency", "cold", "memory"])
    ap.add_argument("--plan", choices=["small", "both"], default="both")
    ap.add_argument("--threads", type=int, default=0, help="the host's `threads` setting; 0: its default")
    ap.add_argument("--texts", default=os.path.join(HERE, "data", "texts.jsonl"))
    ap.add_argument("--out")
    ap.add_argument("--times", type=int, default=3)
    ap.add_argument("--quant", choices=["q8", "q4"])
    a = ap.parse_args()
    {"latency": latency, "cold": cold, "memory": memory}[a.mode](a)
