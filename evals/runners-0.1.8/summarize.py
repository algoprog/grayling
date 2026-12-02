#!/usr/bin/env python3
"""Tables from the records of evals/bench_host.py (Python 3.11, standard library only).

    python3 evals/runners-0.1.8/summarize.py job FOLDER      one job's records (machine.json, latency_<plan>.json.gz, cold_<plan>.json, memory_<plan>.json) as Markdown
    python3 evals/runners-0.1.8/summarize.py all             writes results.md of this folder from records/<run>/<runner>-<plan>/
"""
import gzip, json, os, statistics, sys

HERE = os.path.dirname(os.path.abspath(__file__))


def pct(v, q):
    v = sorted(v)
    return v[min(len(v) - 1, int(q * len(v)))]


def load(folder, name):
    for n in (name, name + ".gz"):
        p = os.path.join(folder, n)
        if os.path.exists(p):
            return json.load(gzip.open(p, "rt") if n.endswith(".gz") else open(p, encoding="utf-8"))
    return None


def lat_stats(raw, plan, col=2):
    """Per kind of key: n, median, mean, p90, p99 of column `col` (2: the engine's own ms, 1: the client's wall ms). Both models: the answers the language model gave
    (mix or llm); the rest, answered by the small model alone after a language-model timeout, are counted apart."""
    rows = [r for r in raw if r[col] is not None]
    out = {}
    for lab, pick in (("all keys", lambda r: True), ("word start (0 letters)", lambda r: r[0] == 0), ("1 letter", lambda r: r[0] == 1), ("2+ letters", lambda r: r[0] >= 2)):
        v = [r[col] for r in rows if pick(r) and (plan == "small" or r[3] != "slm")]
        out[lab] = (len(v), statistics.median(v), statistics.mean(v), pct(v, 0.9), pct(v, 0.99)) if v else (0, 0, 0, 0, 0)
    return out


def mem_text(m):
    return "—" if not m else ("%.0f own, %.0f mapped" % tuple(m) if m[1] is not None else "%.0f resident" % m[0])


def job_md(folder, title=None):
    L = []
    w = L.append
    mach = load(folder, "machine.json")
    ver = open(os.path.join(folder, "version.txt")).read().strip() if os.path.exists(os.path.join(folder, "version.txt")) else ""
    w("### %s\n" % (title or os.path.basename(folder.rstrip("/\\"))))
    if mach:
        w("%s; %s logical cores (%s physical); %d MB memory; %s. `%s`.\n" % (mach["cpu"], mach.get("logical_cores"), mach.get("physical_cores"), mach.get("memory_total_mb", 0), mach["os"], ver))
        a = mach.get("auto", {})
        w("`auto`: language model status `%s`, answers by plan `%s` after %s s.\n" % (json.dumps(a.get("llm_status")), a.get("plan_of_an_answer"), a.get("waited_s")))
    for plan in ("small", "both"):
        lat = load(folder, "latency_%s.json" % plan)
        if lat:
            s = load(folder, "latency_%s.summary.json" % plan) or lat
            w("**Latency, %s** — %d texts, %d requests, `%s`; load seen %s; llama-server %s; plans %s\n" % (
                {"small": "small model alone", "both": "both models"}[plan], s["texts"], s["requests"], s["binary"], ("%.1f to %.1f" % tuple(s["load_min_max"])) if max(s["load_min_max"]) > 0 else "n/a (Windows)", json.dumps(s.get("llama_server")), json.dumps(s["plans"])))
            w("| keys | n | median | mean | p90 | p99 | client median | client p90 |")
            w("|---|---:|---:|---:|---:|---:|---:|---:|")
            e, c = lat_stats(lat["raw"], plan), lat_stats(lat["raw"], plan, 1)
            for k, (n, med, mean, p90, p99) in e.items():
                w("| %s | %d | %.1f | %.1f | %.1f | %.1f | %.1f | %.1f |" % (k, n, med, mean, p90, p99, c[k][1], c[k][3]))
            slm = s["plans"].get("slm", 0) if plan == "both" else 0
            if plan == "both":
                w("\nAnswered by the small model after a language-model timeout: %d of %d.\n" % (slm, s["requests"]))
            w("")
        cold = load(folder, "cold_%s.json" % plan)
        if cold:
            w("**Cold start, %s** (first answer ms; with the language model ms): %s\n" % (plan, "; ".join(
                "%s%s" % (("%.0f" % r["first_answer_ms"]) if r["first_answer_ms"] else "none",
                          (" / %.0f" % r["first_answer_with_language_model_ms"]) if r.get("first_answer_with_language_model_ms") else (" / none in 120 s" if plan == "both" else "")) for r in cold["runs"])))
        mem = load(folder, "memory_%s.json" % plan)
        if mem and plan in mem:
            m = mem[plan]
            w("**Memory, %s** (%s): host loaded %s; llama-server %s; host unloaded %s.\n" % (plan, mem["note"], mem_text(m["host_loaded"]), mem_text(m["llama"]), mem_text(m["host_unloaded"])))
    return "\n".join(L)


if __name__ == "__main__":
    if sys.argv[1] == "job":
        print(job_md(sys.argv[2]))
    else:
        raise SystemExit("`all` is written once there are records")
