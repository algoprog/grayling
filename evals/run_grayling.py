#!/usr/bin/env python3
"""Grayling's runs for evals/SPEC.md: the real `grayling` program (release build) through its local HTTP API.

    python3 evals/run_grayling.py --system grayling        # both models (the small one and Qwen3.5-0.8B-Base)
    python3 evals/run_grayling.py --system grayling-small  # the small model alone (setting llm off)

Environment (all optional):
  GRAYLING_BIN            the `grayling` program (default: <repository>/target/release/grayling; `cargo build --release -p grayling-host`)
  GRAYLING_EVALS_WORK     the scratch folder (default: <temp folder>/grayling-evals): the program's data folder, a HOME of its own, its log
  GRAYLING_EVALS_MODELS   a folder holding the model folders under the names crates/grayling-pins gives them (suggest-49m-<12 digits of the
                          revision>, qwen3.5-0.8b-base-<12 digits>): they are `cp -al` hard-linked into the scratch folder (never symlinked;
                          the few files a program writes into are real copies; nothing is written to the originals). Unset: the host sets
                          itself up and downloads what it needs (the small model about 0.3 GB; with llama.cpp and Qwen3.5 about 1.2 GB), and
                          the runner waits until the host says it is ready (--ready-timeout seconds, default 3600) before the first text.
  GRAYLING_LLAMA_SERVER   llama.cpp's `llama-server` (unset: the host's own, downloaded at set-up)

What it does (Python 3.11, standard library only): CUDA_VISIBLE_DEVICES empty; nice 10; settings: learning off (personalise false),
threads 8, the language model auto or off; nothing personal is read or used; the host's HTTP API (`grayling http`, a token of its own) is
asked for each text at every n (0 .. len-1) with the text before only, surface "text", no earlier context, no text after the caret, no fix
of typed words, next word on (the engine's default); the processes it starts are stopped at the end.

Each position is asked at precision 0.2 first (the default of the engine and of the desktop app's "More": its time is the one that is
recorded), then at 0.3, 0.4 and 0.5. The precision changes the thresholds and, as the engine works, how much it computes (the next word
only when the word clears the threshold; the word's confidence over its spellings with a budget that depends on it), so every precision
is asked on its own and its answer is recorded (`p`).
"""
import argparse, datetime, json, os, platform, re, shutil, signal, subprocess, sys, tempfile, time, urllib.error, urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
WORK = os.environ.get("GRAYLING_EVALS_WORK") or os.path.join(tempfile.gettempdir(), "grayling-evals")
HOME = os.path.join(WORK, "home")
MODELS = os.environ.get("GRAYLING_EVALS_MODELS") or ""
LLAMA_SERVER = os.environ.get("GRAYLING_LLAMA_SERVER") or ""
BIN = os.environ.get("GRAYLING_BIN") or os.path.join(ROOT, "target", "release", "grayling")
# the names crates/grayling-pins gives the folders of the cache, and the files that a program writes into (real copies, not links)
FOLDERS = (("suggest-49m-db7f41395e51", (".complete", ".used", "README.md", "calibration.json")), ("qwen3.5-0.8b-base-12458f0e52ed", (".complete",)))
PRECISIONS = ["0.2", "0.3", "0.4", "0.5"]
DEFAULT_PRECISION = 0.2
SYSTEMS = {
    "grayling": {"llm": "auto", "what": "both models"},
    "grayling-small": {"llm": "off", "what": "the small model alone"},
}


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, file=sys.stderr, flush=True)


def prepare_home():
    """The scratch home; with GRAYLING_EVALS_MODELS, hard-linked copies of the model folders (never symlinks)."""
    os.makedirs(os.path.join(HOME, "cache"), exist_ok=True)
    os.makedirs(os.path.join(WORK, "fakehome"), exist_ok=True)
    if not MODELS:
        return
    for name, plain in FOLDERS:
        src, d = os.path.join(MODELS, name), os.path.join(HOME, "cache", name)
        if os.path.isdir(d):
            continue
        if os.path.islink(src) or not os.path.isdir(src):
            raise SystemExit("GRAYLING_EVALS_MODELS=%s holds no folder %s (a real folder: a symlink is refused)" % (MODELS, name))
        subprocess.run(["cp", "-al", src, d], check=True)
        for f in plain:
            if os.path.exists(os.path.join(src, f)):
                subprocess.run(["cp", "--remove-destination", os.path.join(src, f), os.path.join(d, f)], check=True)


def env():
    e = {k: v for k, v in os.environ.items() if not k.startswith(("XDG_", "GRAYLING"))}
    e.update(GRAYLING_HOME=HOME, HOME=os.path.join(WORK, "fakehome"), CUDA_VISIBLE_DEVICES="", OMP_NUM_THREADS="8", RAYON_NUM_THREADS="8")
    if LLAMA_SERVER:
        e["GRAYLING_LLAMA_SERVER"] = LLAMA_SERVER
    return e


class Host:
    """`grayling http` on a free port with a token of its own."""

    def __init__(self):
        self.token = os.urandom(12).hex()
        self.log = open(os.path.join(WORK, "http.log"), "w")
        # nice 10 where there is a nice (not on Windows); a session of its own where there are sessions
        cmd = ([] if os.name == "nt" or not shutil.which("nice") else ["nice", "-n", "10"]) + [BIN, "http", "--port", "0", "--token", self.token]
        self.p = subprocess.Popen(cmd, env=env(), stdout=self.log, stderr=subprocess.STDOUT, **({} if os.name == "nt" else {"start_new_session": True}))
        with open(os.path.join(WORK, "http.pid"), "w") as f:
            f.write(str(self.p.pid))
        for _ in range(600):
            m = re.search(r"listening on (http://127\.0\.0\.1:\d+)", open(os.path.join(WORK, "http.log")).read())
            if m:
                self.url = m.group(1)
                return
            time.sleep(0.1)
        raise RuntimeError("grayling http did not start")

    def call(self, method, path, body=None, timeout=60):
        data = None if body is None else json.dumps(body).encode()
        r = urllib.request.Request(self.url + path, data, {"Authorization": "Bearer " + self.token}, method=method)
        with urllib.request.urlopen(r, timeout=timeout) as x:
            raw = x.read()
            return x.status, x.headers.get("Grayling-None"), (json.loads(raw) if raw else None)

    def suggest(self, text, precision, tab):
        req = {"surface": "text", "text": text, "precision": precision, "fix": False, "tab": tab}
        for attempt in range(600):
            st, none, a = self.call("POST", "/v1/suggest", req)
            if st == 200:
                return a
            if none in ("starting", "dropped"):
                time.sleep(0.5)
                continue
            raise RuntimeError("no answer: %s %s" % (st, none))
        raise RuntimeError("no answer after 5 minutes")

    def stop(self):
        """Ends the host (and with it llama-server) politely, then the http server by pid."""
        try:
            subprocess.run([BIN, "stop", "--wait"], env=env(), timeout=30, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        except Exception as e:  # noqa: BLE001
            log("stop:", e)
        for pid in (self.p.pid,):
            try:
                os.kill(pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
        try:
            self.p.wait(10)
        except subprocess.TimeoutExpired:
            self.p.kill()


def versions():
    v = subprocess.run([BIN, "version"], capture_output=True, text=True, env=env()).stdout.strip()
    return v


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--system", required=True, choices=sorted(SYSTEMS))
    ap.add_argument("--texts", default=os.path.join(HERE, "data", "texts.jsonl"))
    ap.add_argument("--out", default=os.path.join(HERE, "runs"))
    ap.add_argument("--limit", type=int, default=0, help="the first N texts only (a trial)")
    ap.add_argument("--threads", type=int, default=8, help="the host's `threads` setting (the engine takes at most 4 of them, llama-server all)")
    ap.add_argument("--resume", action="store_true")
    ap.add_argument("--ready-timeout", type=int, default=3600, help="seconds to wait for the host to be set up and ready")
    ap.add_argument("--date", default=datetime.date.today().isoformat())
    a = ap.parse_args()
    sysdef = SYSTEMS[a.system]
    texts = [json.loads(l) for l in open(a.texts, encoding="utf-8")]
    if a.limit:
        texts = texts[:a.limit]
    out_dir = os.path.join(a.out, a.system)
    os.makedirs(out_dir, exist_ok=True)
    path = os.path.join(out_dir, a.date + ".jsonl")
    done = set()
    if a.resume and os.path.exists(path):
        counts, lens = {}, {t["id"]: len(t["text"]) for t in texts}
        for l in open(path, encoding="utf-8"):
            r = json.loads(l)
            if "n" in r and "id" in r:
                counts[r["id"]] = counts.get(r["id"], 0) + 1
        done = {i for i, c in counts.items() if c == lens.get(i)}
    prepare_home()
    host = Host()
    try:
        log("host at", host.url)
        host.call("PUT", "/v1/settings", {"personalise": False, "threads": a.threads, "llm": sysdef["llm"], "quant": "q8"})
        host.call("POST", "/v1/warm")
        t0, last, last_t = time.time(), None, 0.0
        while True:
            st = host.call("GET", "/v1/state")[2]["status"]
            if st["state"] == "ready" and (sysdef["llm"] == "off" or st.get("llm", {}).get("state") == "ready"):
                break
            if st["state"] == "failed":
                raise SystemExit("the host failed to set up: %s" % st.get("detail"))
            if time.time() - t0 > a.ready_timeout:
                raise SystemExit("the host was not ready after %d s (state %s: %s; llm: %s)" % (a.ready_timeout, st["state"], st.get("detail"), st.get("llm")))
            msg = "%s: %s" % (st["state"], st.get("detail") or st.get("llm", {}).get("detail") or "")
            if last is None or (msg != last and (time.time() - last_t >= 10 or msg.split(":")[0] != last.split(":")[0])):
                log("waiting for the host:", msg)
                last, last_t = msg, time.time()
            if st["state"] == "ready":
                host.suggest("Hello", DEFAULT_PRECISION, "eval")  # starts the language model
            time.sleep(1)
        state = host.call("GET", "/v1/state")[2]
        log("ready; llm:", state["status"].get("llm"), "model:", state["status"].get("model"))
        for w in ("Please let me know if you have any ques", "The weather is nice today and ", "Hello"):  # warm up (not recorded)
            host.suggest(w, DEFAULT_PRECISION, "eval")
        if sysdef["llm"] != "off" and host.suggest("The weather is nice today and ", DEFAULT_PRECISION, "eval")["plan"] == "slm":
            # the host can leave the engine without the language model when llama-server came up while the engine was loading: a run of both
            # models must not go on as a run of the small model (the exit code says so; run it again)
            raise SystemExit("the language model is not connected to the engine (plan slm): not a run of both models")
        mode = "a" if (a.resume and os.path.exists(path)) else "w"
        cpu = next((l.split(":", 1)[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), platform.processor()) if os.path.exists("/proc/cpuinfo") else platform.processor()
        header = {
            "system": a.system, "version": versions() + "; grayling-49m@db7f41395e51 (small model, marg word confidence); word list words.bin@bc27b489a638 (183 languages, 23 MB) ON"
            + ("; Qwen3.5-0.8B-Base Q8_0@12458f0e52ed through llama.cpp b12498 llama-server" if sysdef["llm"] != "off" else ""),
            "device": cpu + ", CPU only (CUDA_VISIBLE_DEVICES empty), %d threads (the engine takes at most 4, llama-server the number), nice 10" % a.threads,
            "os": platform.platform(), "date": a.date, "auto_space": False, "wait_ms": 0,
            "settings": {"surface": "text", "context": "none (no earlier text, nothing after the caret)", "learning": "off (personalise false)",
                         "personal_model": "none", "llm": sysdef["llm"], "threads": a.threads, "fix": False, "next_word": True,
                         "word_list": "on: the host loads words.bin from the release folder and asks for it in every request that is not inside a text "
                                      "(min_prefix 2, m 20, lam 0.25, weigh 4, budget 3, time guard 25 ms; docs/suggestions.md); the rows after a path are kept "
                                      "from one request to the next of the same context",
                         "default_precision": DEFAULT_PRECISION, "precisions": [float(p) for p in PRECISIONS],
                         "show": "at the default precision 0.2: the engine's default (Request.precision) and the desktop app's More (grayling-app "
                                 "settings.rs precision 0.2); the app's Surer is 0.5, Balanced 0.4 (apps/desktop/ui/src/logic.ts)",
                         "accept": "Tab (the desktop app's default); -> is not used", "http": "grayling http (docs/http-api.md)",
                         "thresholds": "crates/grayling-pins calibration_marg per plan (no judged guesses: none fitted to a person)"},
            "notes": "Every n is asked at precision 0.2 (the record's own fields: word, next, conf, conf_next, theta, show, show_next), then at "
                     "0.3, 0.4 and 0.5 (`p`: the same fields of each; `theta` holds the threshold of each precision). `ms` is the client's wall "
                     "time of the 0.2 request in ms (HTTP on this computer included), `engine_ms` the engine's own.",
        }
        f = open(path, mode, encoding="utf-8")
        if mode == "w":
            f.write(json.dumps(header, ensure_ascii=False) + "\n")
        t_start = time.time()
        total = sum(len(t["text"]) for t in texts if t["id"] not in done)
        n_done = 0
        for ti, t in enumerate(texts):
            if t["id"] in done:
                continue
            text = t["text"]
            lines = []
            for n in range(len(text)):
                t1 = time.perf_counter()
                ans = host.suggest(text[:n], DEFAULT_PRECISION, "eval-" + a.system)
                ms = (time.perf_counter() - t1) * 1000
                theta = {"0.2": ans["theta"]}
                by_p = {}
                for p in PRECISIONS[1:]:
                    b = host.suggest(text[:n], float(p), "eval-" + a.system)
                    theta[p] = b["theta"]
                    by_p[p] = {k: b[k] for k in ("word", "next", "conf", "conf_next", "show", "show_next")}
                rec = {"id": t["id"], "n": n, "word": ans["word"], "next": ans["next"], "conf": ans["conf"], "conf_next": ans["conf_next"],
                       "theta": theta, "show": ans["show"], "show_next": ans["show_next"], "p": by_p, "plan": ans.get("plan"),
                       "lang": ans.get("lang"), "ms": round(ms, 1), "engine_ms": ans.get("ms", {}).get("total")}
                lines.append(json.dumps(rec, ensure_ascii=False))
            f.write("\n".join(lines) + "\n")
            f.flush()
            n_done += len(text)
            el = time.time() - t_start
            log("text %d/%d %s done; %.0f%% of the characters, %.0f s, left about %.0f min" % (ti + 1, len(texts), t["id"], 100 * n_done / total, el, (total - n_done) * el / max(n_done, 1) / 60))
        f.close()
    finally:
        host.stop()


if __name__ == "__main__":
    main()
