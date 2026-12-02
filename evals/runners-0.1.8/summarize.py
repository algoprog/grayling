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


RUNNERS = [("ubuntu-24.04", "ubuntu-24.04 (x86-64)"), ("ubuntu-24.04-arm", "ubuntu-24.04-arm (aarch64)"), ("windows-2025", "windows-2025 (x86-64)"),
           ("windows-11-arm", "windows-11-arm (aarch64)"), ("macos-15", "macos-15 (Apple M1)")]
RUNS = [("run1", "1"), ("run2", "2")]
PLAN = {"small": "small model alone", "both": "both models"}


def rec(run, runner, plan):
    d = os.path.join(HERE, "records", run, "%s-%s" % (runner, plan))
    return d if os.path.isdir(d) else None


def cpu_of(d, plan):
    s = load(d, "latency_%s.summary.json" % plan)
    return s["cpu"] if s else "?"


def all_md():
    L = []
    w = L.append
    intro = open(os.path.join(HERE, "intro.md"), encoding="utf-8").read().rstrip("\n")
    w(intro + "\n")
    w("## The computers\n")
    w("What each job reported (`bench_host.py machine`; the processor of the both-models jobs, which are other virtual machines, from their own records). GitHub gives each job a virtual machine of whatever the pool has: the same runner name got different processors in the two runs.\n")
    w("| runner | run | job | processor | logical cores (physical) | memory (MB) | `auto` for the language model |")
    w("|---|---|---|---|---:|---:|---|")
    for rn, rl in RUNNERS:
        for run, rno in RUNS:
            d = rec(run, rn, "small")
            m = load(d, "machine.json") if d else None
            if not m:
                continue
            a = m["auto"]["llm_status"]
            auto = "on (%s; answers `%s`)" % (a.get("state"), m["auto"]["plan_of_an_answer"]) if a.get("state") == "ready" else "off: %s" % a.get("detail", a.get("state"))
            w("| %s | %s | small | %s | %d (%s) | %d | %s |" % (rl, rno, m["cpu"], m["logical_cores"], m["physical_cores"], m["memory_total_mb"], auto))
            if rec(run, rn, "both"):
                w("| | %s | both | %s | | | |" % (rno, cpu_of(rec(run, rn, "both"), "both")))
    w("")
    w("## Latency per key, in short\n")
    w("Milliseconds of the engine's own time per request (`ms.total`), all keys; the other kinds of key are under each computer. Both models: the answers the language model gave (`mix` or `llm`); the host answered **1 of 15,521** with the small model alone after a language-model timeout in every run of every computer (the first request of the language model, which the host starts on demand).\n")
    w("| runner | setup | run | n | median | p90 | p99 | median, 2+ letters | median, word start |")
    w("|---|---|---|---:|---:|---:|---:|---:|---:|")
    for rn, rl in RUNNERS:
        for plan in ("small", "both"):
            for run, rno in RUNS:
                d = rec(run, rn, plan)
                lat = load(d, "latency_%s.json" % plan) if d else None
                if not lat:
                    continue
                e = lat_stats(lat["raw"], plan)
                a, b, c = e["all keys"], e["2+ letters"], e["word start (0 letters)"]
                w("| %s | %s | %s | %d | %.1f | %.1f | %.1f | %.1f | %.1f |" % (rl, PLAN[plan], rno, a[0], a[1], a[3], a[4], b[1], c[1]))
    w("")
    for rn, rl in RUNNERS:
        w("## %s\n" % rl)
        w("| setup | run | processor | load seen | keys | n | median | mean | p90 | p99 | client median | client p90 |")
        w("|---|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|")
        for plan in ("small", "both"):
            for run, rno in RUNS:
                d = rec(run, rn, plan)
                lat = load(d, "latency_%s.json" % plan) if d else None
                if not lat:
                    continue
                s = load(d, "latency_%s.summary.json" % plan)
                e, c = lat_stats(lat["raw"], plan), lat_stats(lat["raw"], plan, 1)
                load_s = ("%.1f to %.1f" % tuple(s["load_min_max"])) if max(s["load_min_max"]) > 0 and not rn.startswith("windows") else "n/a"
                for i, (k, (n, med, mean, p90, p99)) in enumerate(e.items()):
                    w("| %s | %s | %s | %s | %s | %d | %.1f | %.1f | %.1f | %.1f | %.1f | %.1f |" % (PLAN[plan] if i == 0 and run == "run1" else "", rno if i == 0 else "", s["cpu"] if i == 0 else "", load_s if i == 0 else "", k, n, med, mean, p90, p99, c[k][1], c[k][3]))
        w("")
    w("## The first suggestion after the models were let go (cold)\n")
    w("As in 0.1.6: the host's idle times made short (`GRAYLING_TEST_TIMINGS`: worker_idle 4 s, llama_idle 4 s), three times in a row, default threads. Milliseconds from the request to the first answer (the small model answers while llama-server starts), and to the first answer with the language model in it.\n")
    w("| runner | setup | run | first answer, three times (ms) | first answer with the language model (ms) |")
    w("|---|---|---|---|---|")
    for rn, rl in RUNNERS:
        for plan in ("small", "both"):
            for run, rno in RUNS:
                d = rec(run, rn, plan)
                c = load(d, "cold_%s.json" % plan) if d else None
                if not c:
                    continue
                w("| %s | %s | %s | %s | %s |" % (rl, PLAN[plan], rno, ", ".join("%.0f" % r["first_answer_ms"] for r in c["runs"]),
                                                  ", ".join(("%.0f" % r["first_answer_with_language_model_ms"]) if r.get("first_answer_with_language_model_ms") else "none in 120 s" for r in c["runs"]) if plan == "both" else ""))
    w("")
    w("## Memory\n")
    w("After 30 texts typed (every second key), default threads, 8-bit language model. **Linux**: `/proc/<pid>/status`, `RssAnon` (own) and `RssFile` (mapped from the model files; the system can take it back), as in 0.1.6. **macOS and Windows have one number**: the process's resident memory (macOS: the resident size `ps` and Activity Monitor show, which counts the mapped model files; Windows: the working set, which is what the host's own `grayling info` reports as `worker_mb`). The Linux sum of own and mapped is the number to put beside them. Unloaded: after the host let go of its models (idle time made 6 s); on macOS the process keeps its pages and the number stays high.\n")
    w("| runner | setup | run | host, loaded | llama-server | host, models let go |")
    w("|---|---|---|---|---|---|")
    for rn, rl in RUNNERS:
        for plan in ("small", "both"):
            for run, rno in RUNS:
                d = rec(run, rn, plan)
                m = load(d, "memory_%s.json" % plan) if d else None
                if not m:
                    continue
                m = m[plan]
                w("| %s | %s | %s | %s | %s | %s |" % (rl, PLAN[plan], rno, mem_text(m["host_loaded"]), mem_text(m["llama"]), mem_text(m["host_unloaded"])))
    w("")
    outro = os.path.join(HERE, "outro.md")
    if os.path.exists(outro):
        w(open(outro, encoding="utf-8").read().rstrip("\n") + "\n")
    return "\n".join(L)


if __name__ == "__main__":
    if sys.argv[1] == "job":
        print(job_md(sys.argv[2]))
    else:
        open(os.path.join(HERE, "results.md"), "w", encoding="utf-8").write(all_md())
        print("results.md written")
