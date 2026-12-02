#!/usr/bin/env python3
"""Writes results.md from the records of this folder (python3 evals/readme-0.1.6/summarize.py)."""
import gzip, json, os, statistics

HERE = os.path.dirname(os.path.abspath(__file__))
J = lambda p: json.load(open(os.path.join(HERE, p)))


def pct(v, q):
    v = sorted(v)
    return v[min(len(v) - 1, int(q * len(v)))]


def lat(name):
    s = J("latency/latency_%s.summary.json" % name)
    raw = json.load(gzip.open(os.path.join(HERE, "latency/latency_%s.json.gz" % name), "rt"))["raw"]
    raw = [r for r in raw if r[3] != "slm" or name.startswith("small")]  # the language model's answers for the both-models rows
    out = {}
    for lab, pick in (("all keys", lambda r: True), ("word start (0 letters)", lambda r: r[0] == 0), ("1 letter", lambda r: r[0] == 1), ("2+ letters", lambda r: r[0] >= 2)):
        v = [r[2] for r in raw if pick(r)]
        out[lab] = (len(v), statistics.median(v), statistics.mean(v), pct(v, 0.9), pct(v, 0.99))
    return s, out


L = []
w = L.append
w("# Numbers for the README, 0.1.6\n")
w("Made on 1 and 2 December 2026 with `grayling 0.1.6` (release build of `main`), CPU only (`CUDA_VISIBLE_DEVICES` empty), `nice -n 10`, on an AMD Threadripper PRO 9955WX (16 cores, 32 threads) shared with other jobs. "
  "How each number was made is in `evals/bench_host.py`, `evals/run_grayling.py` and `evals/score_public.py`; the records are in this folder. Load average seen is given for each.\n")
w("## Latency (the host at the app's settings)\n")
w("Settings: personal model off, threads left at the host's default (0: **2** for the small model, **4** for llama-server on this computer: the smaller of 4 and half the cores), "
  "the language model `auto` at its 8-bit size (`Qwen3.5-0.8B-Base-Q8_0`, 4 threads), precision 0.2 (More), the word list on. 152 texts of the comparison (60 English messages, 60 English sentences, 4 sentences of each of the 8 other languages) "
  "typed key by key through the host's HTTP API, one request per key, 15,521 requests. Milliseconds of the engine's own time per request (`ms.total`); the client's wall time through HTTP is 1 to 2 ms more. "
  "Both-models rows count the answers the language model gave (`mix` or `llm`); the rest were answered by the small model alone after llama-server did not answer within 2 s (the host then leaves it alone for 30 s; the load was 15 to 31), and are counted in the last column.\n")
w("| setup | load seen | keys | n | median | mean | p90 | p99 | answered by the small model after a language-model timeout |")
w("|---|---|---|---:|---:|---:|---:|---:|---:|")
for name, label in (("small_default", "small model alone, default threads (2)"), ("small_4", "small model alone, 4 threads"), ("both_default", "both models, default threads (2 + 4)"), ("both_4", "both models, threads 4 (4 + 4)")):
    s, out = lat(name)
    slm = s["plans"].get("slm", 0) if name.startswith("both") else 0
    for i, (lab, (n, med, mean, p90, p99)) in enumerate(out.items()):
        w("| %s | %s | %s | %d | %.1f | %.1f | %.1f | %.1f | %s |" % (label if i == 0 else "", "%.0f to %.0f" % tuple(s["load_min_max"]) if i == 0 else "", lab, n, med, mean, p90, p99, ("%d of %d" % (slm, s["requests"])) if i == 0 and name.startswith("both") else ""))
w("")
w("## The first suggestion after the models were let go (cold)\n")
w("The host lets go of its models after idle time; here the waiting times were made short (`GRAYLING_TEST_TIMINGS` worker_idle 4 s, llama_idle 4 s) so that the same path could be run three times. "
  "Time from the request to the first answer (the small model answers while llama-server starts), and to the first answer that has the language model in it. Default threads. Load seen 20 to 21.\n")
w("| setup | run | first answer (ms) | first answer with the language model (ms) |")
w("|---|---|---:|---:|")
for name, label in (("cold_small", "small model alone"), ("cold_both", "both models")):
    c = J(name + ".json")
    for i, r in enumerate(c["runs"]):
        w("| %s | %d | %.0f | %s |" % (label if i == 0 else "", i + 1, r["first_answer_ms"], ("%.0f" % r["first_answer_with_language_model_ms"]) if r.get("first_answer_with_language_model_ms") else ("none in 120 s" if name == "cold_both" else "")))
w("")
w("## Memory\n")
w("`/proc/<pid>/status` of the engine host (`grayling serve`) and of llama-server: `RssAnon` is the process's own memory, `RssFile` what is mapped from the model files (the system can take it back when it needs the room; this is the split `grayling status` and docs/results.md use). "
  "After 30 texts typed (every second key). Default threads. Unloaded: after the host let go of its models (idle time made 6 s). Load seen 20 to 22.\n")
w("| | own (MB) | mapped (MB) |")
w("|---|---:|---:|")
m8, m4 = J("memory_q8.json"), J("memory_q4.json")
w("| host, small model alone, models loaded (word list loaded) | %.0f | %.0f |" % tuple(m8["small"]["host_loaded"]))
w("| host, small model alone, second measurement, in the 4-bit run | %.0f | %.0f |" % tuple(m4["small"]["host_loaded"]))
w("| host, both models loaded | %.0f | %.0f |" % tuple(m8["both"]["host_loaded"]))
w("| llama-server, 8-bit (`Qwen3.5-0.8B-Base-Q8_0`) | %.0f | %.0f |" % tuple(m8["both"]["llama"]))
w("| llama-server, 4-bit (`Qwen3.5-0.8B-Base-Q4_0`) | %.0f | %.0f |" % tuple(m4["both"]["llama"]))
w("| host, models let go | %.0f | %.0f |" % tuple(m8["both"]["host_unloaded"]))
w("")
w("## Typing saved\n")
w("Run by `evals/run_grayling.py` (the real `grayling 0.1.6` through its HTTP API, `--threads 4`, learning off, the word list on, 8-bit language model) and scored by `evals/score_public.py` with `evals/score.py`'s own functions: "
  "the Tab key as the app handles it, **with the space after Tab** (as it works), at **More (0.2)** and **Balanced (0.4)**. 95% intervals from 10,000 bootstrap draws over the texts (seed 0). "
  "`pooled` is keys saved over all characters; `mean of languages` the mean of each language's own value (interval from resampling the texts of each language).\n")
for f, title, texts in (("typing/flores_all_small.json", "FLORES-200 devtest, 193 languages written with spaces, 5 sentences each, the first 16 words (965 texts, 92,480 characters): the small model alone", None),
                        ("typing/flores_half.json", "FLORES-200 devtest, the same texts for the fixed half of the languages (every second language of the sorted list, 97 languages, 485 texts, 45,672 characters): both models and the small model", None),
                        ("typing/enron.json", "Enron email, 200 of the 700 test emails of the model card, the first 12 words (13,277 characters)", None)):
    r = J(f)
    w("**%s**\n" % title)
    w("| system | precision | pooled | mean of languages | right@1 | shown |")
    w("|---|---|---:|---:|---:|---:|")
    for sysname, s in r["systems"].items():
        for p, c in s["precisions"].items():
            q, mq = c["pooled"]["saved@1"], c["macro"]
            w("| %s | %s | %.1f%% [%.1f, %.1f] | %.1f%% [%.1f, %.1f] | %.1f%% | %.1f%% |" % ({"grayling": "both models", "grayling-small": "small model alone"}[sysname], "More 0.2" if p == "0.2" else "Balanced 0.4", 100 * q["value"], 100 * q["lo"], 100 * q["hi"], 100 * mq["value"], 100 * mq["lo"], 100 * mq["hi"], 100 * c["pooled"]["right@1"]["value"], 100 * c["pooled"]["shown"]["value"]))
    for d, byp in r.get("diffs", {}).items():
        for p, q in byp.items():
            w("| paired difference, both models minus small | %s | %+.1f points [%+.1f, %+.1f] | | | |" % ("More 0.2" if p == "0.2" else "Balanced 0.4", 100 * q["value"], 100 * q["lo"], 100 * q["hi"]))
    plans = {n: s["plans"] for n, s in r["systems"].items()}
    w("\nPlans of the records: %s.\n" % json.dumps(plans))
open(os.path.join(HERE, "results.md"), "w").write("\n".join(L) + "\n")
print("results.md written")
