#!/usr/bin/env python3
"""What learning from the person costs: one run of the trainer as the app starts it, on the processor, and the first-time download
(Python 3.11 or newer, standard library only; Linux, with /usr/bin/time and nice). Results: evals/learn-0.1.8/results.md.

    python3 -I evals/bench_learn.py env       --work DIR                 uv, Python and the libraries, as crates/grayling-fetch makes them
    python3 -I evals/bench_learn.py model     --work DIR [--from DIR]    the published small model (copied from --from, else downloaded)
    python3 -I evals/bench_learn.py texts     --work DIR                 public texts as the person's writing (OpenAssistant oasst2)
    python3 -I evals/bench_learn.py run       --work DIR --records DIR --texts NAME --threads N [--rep K] [--tag T] [--trainer DIR] [--seed N]
                                              [--micro-tokens N] [--alloc MODE] [--plain-cpu] [--keep DIR]
    python3 -I evals/bench_learn.py all       --work DIR --records DIR --plan FILE [--trainer DIR]   the runs of FILE that have no record yet
    python3 -I evals/bench_learn.py memory    --work DIR --records DIR [--texts NAME] [--micro-tokens N] [--steps K] [--trainer DIR]
                                                                         where the memory goes in the first steps of a run
    python3 -I evals/bench_learn.py gradient  --work DIR --records DIR --before DIR [--trainer DIR]   one batch's loss and gradient, old trainer and new
    python3 -I evals/bench_learn.py steps     --work DIR --records DIR --name N VARIANT... [--rounds K] [--trainer DIR]   a step's time, variant against variant
    python3 -I evals/bench_learn.py downloads --work DIR --out FILE      sizes of what the first set-up downloads, on every system
    python3 -I evals/bench_learn.py report    --records DIR              the records as Markdown tables

`memory` runs the same trainer through a small wrapper that notes the process's memory (and its peak since the last note) around
its stages, and stops after a few steps. train.py is not changed.

DIR (--work) is a scratch folder of its own; nothing is written outside it and --records / --out. No graphics card is ever used.

A run is what crates/grayling-learn/src/run.rs does: `nice -n 19 <venv python> -I train.py` with the command line of `args()` and the
environment of `env_for()` (mirrored in `run_once` below: keep the two alike), the scripts of python/grayling_train copied out as
scripts.rs writes them, in a work folder of its own. The seed is run.rs's (from the time the run starts).

`--trainer DIR` takes the trainer of another folder laid out as python/grayling_train (an earlier commit's, to measure before a change).

`--micro-tokens N` is not the app either (it passes that only to a roomy graphics card): train.py then runs a batch N padded tokens
at a time, the same gradient with less memory. `--alloc MODE` is not the app: a wrapper changes how freed memory is given back
(`keep`: never; `trim`: after every step, timed; `arena1`, `arena2`: glibc held to so many arenas, no trim; `mmap`: glibc's mmap
threshold held at 128 KiB, no trim). Nor are `--env NAME=VALUE` (added to the run's environment), `--pad-to N` (each batch padded to
a multiple of N tokens, the padding of weight 0) and `--census` (after every step: resident memory, what glibc says is in use and
free, the tensors Python can see; it collects garbage and trims first).

`--plain-cpu` is not the app: it stands in for a processor without AVX-512 BF16 (most laptops) by turning bf16 off and holding
PyTorch's own kernels and oneDNN to AVX2. It says nothing about such a processor's clock or cores.
"""
import argparse, gzip, hashlib, io, json, os, platform, re, shutil, signal, subprocess, sys, tarfile, threading, time, urllib.parse, urllib.request, zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
AGENT = "grayling-bench-learn"

OASST_REV = "179dd21fc55192153d94adb0e0ce8f69e222bf75"
OASST_FILE = "2023-11-05_oasst2_ready.messages.jsonl.gz"
OASST_URL = "https://huggingface.co/datasets/OpenAssistant/oasst2/resolve/%s/%s" % (OASST_REV, OASST_FILE)
LANGS = ("en", "es", "ru", "de", "fr", "pt-BR")
AMOUNTS = (("words20k", 20_000), ("words100k", 100_000), ("words500k", 500_000))
SENTENCE_WORDS = 100_000
CONTEXT_WORDS = 100  # grayling_protocol::CONTEXT_WORDS

SYSTEMS = {  # grayling-pins' key -> uv's --python-platform, and the name of uv's Python build
    "linux-x64": ("x86_64-unknown-linux-gnu", "linux-x86_64-gnu"),
    "linux-arm64": ("aarch64-unknown-linux-gnu", "linux-aarch64-gnu"),
    "darwin-arm64": ("aarch64-apple-darwin", "macos-aarch64-none"),
    "darwin-x64": ("x86_64-apple-darwin", "macos-x86_64-none"),
    "win32-x64": ("x86_64-pc-windows-msvc", "windows-x86_64-none"),
    "win32-arm64": ("aarch64-pc-windows-msvc", "windows-aarch64-none"),
}


# ---- the pins of the repository ----------------------------------------------------------------------------------------------

def read(*p):
    with open(os.path.join(REPO, *p), encoding="utf-8") as f:
        return f.read()


def pins():
    s = read("crates", "grayling-pins", "src", "lib.rs")
    one = lambda name: re.search(r'pub const %s: &str =\s*"([^"]*)"' % name, s).group(1)
    uv = {m.group(1): {"name": m.group(2), "bytes": int(m.group(3).replace("_", "")), "sha256": m.group(4)} for m in re.finditer(
        r'"([a-z0-9]+-[a-z0-9]+)",\s*UvAsset \{\s*name: "([^"]+)",\s*bytes: ([\d_]+),\s*sha256: "([0-9a-f]+)"', s)}
    block = s[s.index("pub const SMALL_MODEL_FILES"):s.index("pub const WORDS_REVISION")]
    files = [(m.group(1), int(m.group(2).replace("_", "")), m.group(3)) for m in re.finditer(
        r'from:\s*"([^"]+)",\s*name:\s*"[^"]+",\s*bytes:\s*([\d_]+),\s*sha256:\s*"([0-9a-f]+)"', block)]
    py = read("crates", "grayling-fetch", "src", "python.rs")
    return {"uv_version": one("UV_VERSION"), "uv": uv, "uv_base": one("UV_URL_BASE"), "python": one("PYTHON_VERSION"),
            "repo": one("SMALL_MODEL_REPO"), "revision": one("SMALL_MODEL_REVISION"), "files": files,
            "torch": re.search(r'const TORCH: &str = "([^"]+)"', py).group(1),
            "others": re.findall(r'"([^"]+)"', re.search(r"const OTHERS: \[&str; \d+\] = \[([^\]]*)\]", py).group(1)),
            "index": re.search(r'const PYTORCH_CPU: &str = "([^"]+)"', py).group(1)}


# ---- small helpers -----------------------------------------------------------------------------------------------------------

def request(url, headers=None, method="GET"):
    return urllib.request.urlopen(urllib.request.Request(url, headers=dict({"User-Agent": AGENT}, **(headers or {})), method=method), timeout=120)


def download(url, to, size=None, sha=None):
    if not (os.path.exists(to) and (sha is None or sha256(to) == sha)):
        os.makedirs(os.path.dirname(to), exist_ok=True)
        with request(url) as r, open(to + ".part", "wb") as f:
            shutil.copyfileobj(r, f, 1 << 20)
        os.replace(to + ".part", to)
    if size is not None and os.path.getsize(to) != size:
        raise SystemExit("%s: %d bytes, %d expected" % (to, os.path.getsize(to), size))
    if sha is not None and sha256(to) != sha:
        raise SystemExit("%s: another SHA-256" % to)


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for c in iter(lambda: f.read(1 << 20), b""):
            h.update(c)
    return h.hexdigest()


def du(*paths):
    """Bytes on disk below the paths, a file with several names counted once."""
    seen, total = set(), 0
    for top in paths:
        for d, dirs, files in os.walk(top):
            for n in files + dirs + ["."]:
                try:
                    s = os.lstat(os.path.join(d, n))
                except OSError:
                    continue
                if (s.st_dev, s.st_ino) not in seen:
                    seen.add((s.st_dev, s.st_ino))
                    total += s.st_blocks * 512
    return total


def write_json(path, obj):
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(obj, f, indent=1, ensure_ascii=False)
        f.write("\n")


def machine():
    cpu = next((l.split(":", 1)[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), "")
    mem = next(int(l.split()[1]) for l in open("/proc/meminfo") if l.startswith("MemTotal"))
    return {"cpu": cpu, "logical_cpus": os.cpu_count(), "memory_GiB": round(mem / 2**20, 1), "kernel": platform.release()}


# ---- the environment, as crates/grayling-fetch makes it ----------------------------------------------------------------------

def uv_program(work):
    p = pins()
    a = p["uv"]["linux-x64" if platform.machine() == "x86_64" else "linux-arm64"]
    archive = os.path.join(work, "uv-dl", a["name"])
    download("%s/%s/%s" % (p["uv_base"], p["uv_version"], a["name"]), archive, a["bytes"], a["sha256"])
    folder = os.path.join(work, "uv-dl", "x")
    exe = os.path.join(folder, a["name"].replace(".tar.gz", ""), "uv")
    if not os.path.exists(exe):
        with tarfile.open(archive) as t:
            t.extractall(folder, filter="data")
    return exe


def uv_env(work):
    data = os.path.join(work, "data")
    env = {k: v for k, v in os.environ.items() if k not in (
        "VIRTUAL_ENV", "UV_PYTHON", "UV_PROJECT_ENVIRONMENT", "UV_INDEX_URL", "UV_EXTRA_INDEX_URL", "UV_DEFAULT_INDEX")}
    env.update(UV_CACHE_DIR=os.path.join(data, "uv-cache"), UV_PYTHON_INSTALL_DIR=os.path.join(data, "python"), UV_NO_CONFIG="1",
               UV_NO_PROGRESS="1", CUDA_VISIBLE_DEVICES="")
    return env


def venv_python(work):
    return os.path.join(work, "data", "venv", "bin", "python")


def cmd_env(a):
    p, uv, data = pins(), uv_program(a.work), os.path.join(a.work, "data")
    if os.path.exists(data):
        raise SystemExit("%s is there: the sizes and times are of a first set-up, give an empty --work" % data)
    steps, log = {}, []
    venv = os.path.join(data, "venv")
    for name, args in (
            ("venv", ["venv", "--managed-python", "--python", p["python"], venv]),
            ("torch", ["pip", "install", "--python", venv_python(a.work), "--index-url", p["index"], p["torch"]]),
            ("others", ["pip", "install", "--python", venv_python(a.work)] + p["others"])):
        t = time.time()
        r = subprocess.run(["nice", "-n", "10", uv] + args, env=uv_env(a.work), capture_output=True, text=True)
        if r.returncode:
            raise SystemExit(r.stderr)
        steps[name] = round(time.time() - t, 1)
        log.append(r.stderr)
    site = os.path.join(venv, "lib", "python" + p["python"], "site-packages")
    # measured before any Python of ours runs in it: learning writes no bytecode (PYTHONDONTWRITEBYTECODE)
    sizes = {"data_folder": du(data) + du(os.path.join(a.work, "uv-dl", "x")), "uv_program": du(os.path.join(a.work, "uv-dl", "x")),
             "python": du(os.path.join(data, "python")), "venv": du(venv), "uv_cache": du(os.path.join(data, "uv-cache")),
             "python_venv_cache_together": du(data)}
    packages = {n: du(os.path.join(site, n)) for n in os.listdir(site) if os.path.isdir(os.path.join(site, n))}
    installed = [l.strip()[2:] for text in log for l in text.splitlines() if l.strip().startswith("+ ")]
    ver = re.search(r"cpython-(3\.\d+\.\d+)", " ".join(os.listdir(os.path.join(data, "python")))).group(1)
    rec = {"uv": p["uv_version"], "python": ver, "installed": installed, "seconds": steps, "bytes_on_disk": sizes,
           "largest_packages_bytes": dict(sorted(packages.items(), key=lambda x: -x[1])[:12]), "machine": machine()}
    write_json(os.path.join(a.work, "env.json"), rec)
    print(json.dumps(rec, indent=1))


def cmd_model(a):
    p, to = pins(), os.path.join(a.work, "model")
    for name, size, sha in p["files"]:
        dest = os.path.join(to, name)
        if a.src:
            os.makedirs(os.path.dirname(dest), exist_ok=True)
            shutil.copyfile(os.path.join(a.src, name), dest)
        download("https://huggingface.co/%s/resolve/%s/%s" % (p["repo"], p["revision"], name), dest, size, sha)
    print("%d files of %s at %s, as pinned" % (len(p["files"]), p["repo"], p["revision"][:12]))


# ---- the texts ---------------------------------------------------------------------------------------------------------------

def messages(work):
    src = os.path.join(work, "texts-src", OASST_FILE)
    download(OASST_URL, src)
    all_, mine = {}, []
    with gzip.open(src, "rt", encoding="utf-8") as f:
        for line in f:
            r = json.loads(line)
            all_[r["message_id"]] = r
    for r in all_.values():
        if r["role"] == "prompter" and not r.get("deleted") and r["lang"] in LANGS and r["text"].strip():
            mine.append(r)
    mine.sort(key=lambda r: hashlib.sha256(r["message_id"].encode()).hexdigest())
    for r in mine:
        parent = all_.get(r.get("parent_id") or "")
        yield r["lang"], r["text"], parent["text"] if parent and parent["role"] == "assistant" else ""


def kept_sentence(s):
    """Whether the desktop app would keep the sentence (the main rules of crates/grayling-app/src/sentences.rs, nearly)."""
    s = s.strip()
    if not s or len(s) > 1000 or "@" in s or "://" in s or "www." in s.lower() or re.search(r"\d{4}", s):
        return False
    for w in s.split():
        if len(w) > 24 or (any(c.isalpha() for c in w) and any(c.isnumeric() for c in w)):
            return False
    return sum(not (c.isalpha() or c.isspace()) for c in s) * 3 <= len(s)


def sentences(text):
    return [s.strip() for s in re.split(r"(?<=[.!?…])\s+|\n+", text) if s.strip()]


def cmd_texts(a):
    out = os.path.join(a.work, "texts")
    os.makedirs(out, exist_ok=True)
    msgs = list(messages(a.work))
    stats = {}

    def save(name, lines, words, langs, extra):
        path = os.path.join(out, name + ".jsonl")
        with open(path, "w", encoding="utf-8") as f:
            for l in lines:
                f.write(json.dumps(l, ensure_ascii=False) + "\n")
        stats[name] = dict({"records": len(lines), "words": words, "words_by_language": langs, "bytes": os.path.getsize(path),
                            "user_lines": sum(l["kind"] == "user" for l in lines),
                            "with_reply": sum(bool(l.get("reply")) for l in lines), "sha256": sha256(path)}, **extra)

    # whole messages, each with the assistant message before it (as a program that talks to an assistant gives them)
    for name, want in AMOUNTS:
        lines, words, langs = [], 0, {}
        for lang, text, reply in msgs:
            if words >= want:
                break
            n = len(text.split())
            words += n
            langs[lang] = langs.get(lang, 0) + n
            lines.append(dict({"kind": "user", "text": text, "ts": 1_700_000_000_000 + len(lines)}, **({"reply": reply} if reply else {})))
        if words < want:
            raise SystemExit("the data set has too few words for " + name)
        save(name, lines, words, langs, {})
    # the same writing as the desktop app keeps it: sentences of three words or more, one time for all; with the text around the box
    # (a `user` line, the message answered cut to its last 100 words) or without (a `doc` line)
    kept, words, langs, plain_bytes, around_bytes, contexts = [], 0, {}, 0, 0, set()
    for lang, text, reply in msgs:
        around = " ".join(" ".join(s for s in sentences(reply) if kept_sentence(s)).split()[-CONTEXT_WORDS:])
        for s in sentences(text):
            n = len(s.split())
            if words >= SENTENCE_WORDS or n < 3 or not kept_sentence(s):
                continue
            words += n
            langs[lang] = langs.get(lang, 0) + n
            kept.append((s, around))
            plain_bytes += len(json.dumps(s, ensure_ascii=False).encode()) + 1
            if around:
                around_bytes += 8  # the sentence's number of its text
                if around not in contexts:
                    contexts.add(around)
                    around_bytes += len(json.dumps(around, ensure_ascii=False).encode()) + 1
        if words >= SENTENCE_WORDS:
            break
    ts = 1_800_000_000_000
    bag = 200 * 64 * 1024  # bag.rs: at most MAX_BAGS bags of MAX_BAG_BYTES
    save("sent100k-around", [{"kind": "user", "text": s, "ts": ts, "reply": r} if r else {"kind": "doc", "text": s, "ts": ts} for s, r in kept],
         words, langs, {"desktop_bag_words_at_most": int(bag * words / (plain_bytes + around_bytes))})
    save("sent100k-plain", [{"kind": "doc", "text": s, "ts": ts} for s, _ in kept], words, langs,
         {"desktop_bag_words_at_most": int(bag * words / plain_bytes)})
    info = {"source": "OpenAssistant/oasst2", "revision": OASST_REV, "file": OASST_FILE,
            "file_sha256": sha256(os.path.join(a.work, "texts-src", OASST_FILE)), "languages": list(LANGS), "sets": stats}
    write_json(os.path.join(a.work, "texts.json"), info)
    print(json.dumps(info, indent=1))


# ---- one run -----------------------------------------------------------------------------------------------------------------

def scripts(work, trainer=None):
    """The trainer's files as scripts.rs writes them: the ones it names, nothing else; (the launcher, their hash)."""
    source = trainer or os.path.join(REPO, "python", "grayling_train")
    names = re.findall(r'\(\s*"([^"]+\.py)",\s*include_str!', read("crates", "grayling-learn", "src", "scripts.rs"))
    h = hashlib.sha256()
    for n in names:
        with open(os.path.join(source, n), "rb") as f:
            h.update(n.encode() + b"\0" + f.read())
    tag = h.hexdigest()[:12]
    top = os.path.join(work, "py-" + tag)
    for n in names:
        os.makedirs(os.path.dirname(os.path.join(top, n)), exist_ok=True)
        shutil.copyfile(os.path.join(source, n), os.path.join(top, n))
    return os.path.join(top, "train.py"), tag


def tree(root):
    """The process and every one below it."""
    kids = {}
    for d in os.listdir("/proc"):
        if d.isdigit():
            try:
                s = open("/proc/%s/stat" % d).read()
            except OSError:
                continue
            kids.setdefault(int(s.rsplit(")", 1)[1].split()[1]), []).append(int(d))
    out, todo = [], [root]
    while todo:
        p = todo.pop()
        out.append(p)
        todo += kids.get(p, [])
    return out


class Watch(threading.Thread):
    """Looks twice a second at the run's memory (all its processes together), and now and then at the load and the work folder."""

    def __init__(self, pid, folder):
        super().__init__(daemon=True)
        self.pid, self.folder, self.stop = pid, folder, threading.Event()
        self.peak = {"VmRSS": 0, "RssAnon": 0, "RssFile": 0, "VmSwap": 0, "Threads": 0, "processes": 0}
        self.load, self.available, self.disk = [], [], 0

    def run(self):
        k = 0
        while not self.stop.wait(0.5):
            now = dict.fromkeys(self.peak, 0)
            for p in tree(self.pid)[1:]:  # without /usr/bin/time itself
                try:
                    s = open("/proc/%d/status" % p).read()
                except OSError:
                    continue
                got = dict(l.split(":", 1) for l in s.splitlines() if ":" in l)
                if "VmRSS" in got:
                    now["processes"] += 1
                    for key in ("VmRSS", "RssAnon", "RssFile", "VmSwap", "Threads"):
                        now[key] += int(got[key].split()[0])
            self.peak = {key: max(v, now[key]) for key, v in self.peak.items()}
            if k % 10 == 0:
                self.load.append(float(open("/proc/loadavg").read().split()[0]))
                self.available.append(next(int(l.split()[1]) for l in open("/proc/meminfo") if l.startswith("MemAvailable")) // 1024)
            if k % 4 == 0:
                self.disk = max(self.disk, du(self.folder))
            k += 1


def uptime():
    return subprocess.run(["uptime"], capture_output=True, text=True).stdout.strip()


def run_name(texts, threads, rep, plain, micro=0):
    return "%s_t%d%s%s_r%d" % (texts, threads, "_plaincpu" if plain else "", "_micro%d" % micro if micro else "", rep)


VARIANT = r"""
import ctypes, gc, json, os, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
mode, pad, census = os.environ.get('ALLOC_MODE', ''), int(os.environ.get('PAD_TO', '0')), os.environ.get('CENSUS') == '1'
libc = ctypes.CDLL(None)
M_MMAP_THRESHOLD, M_ARENA_MAX = -3, -8      # glibc's malloc.h
if mode.startswith('arena'):
    assert libc.mallopt(M_ARENA_MAX, int(mode[5:])) == 1
if mode == 'mmap':
    assert libc.mallopt(M_MMAP_THRESHOLD, 128 * 1024) == 1
from grayling_train import train      # first: the package sets what torch reads when it is imported
import torch
own = getattr(train, 'memory_returner', None)
real = own() if own else None
libc.malloc_trim.argtypes = [ctypes.c_size_t]
spent, calls = [], [0]


def say(obj):
    sys.stdout.write(json.dumps(obj, separators=(',', ':')) + '\n')
    sys.stdout.flush()


class Mallinfo(ctypes.Structure):
    _fields_ = [(n, ctypes.c_size_t) for n in ('arena', 'ordblks', 'smblks', 'hblks', 'hblkhd', 'usmblks', 'fsmblks', 'uordblks', 'fordblks', 'keepcost')]


def resident():
    got = dict(l.split(':', 1) for l in open('/proc/self/status').read().splitlines() if ':' in l)
    return round(int(got['VmRSS'].split()[0]) * 1024 / 1e6)


def look():
    # what the process holds after a step: resident memory, what glibc says is in use and free, the tensors Python can see
    before = resident()
    gc.collect()
    libc.malloc_trim(0)
    libc.mallinfo2.restype = Mallinfo
    m = libc.mallinfo2()
    seen, big, count = {}, {}, 0
    for o in gc.get_objects():
        try:
            if issubclass(type(o), torch.Tensor):
                count += 1
                st = o.untyped_storage()
                seen[st.data_ptr()] = st.nbytes()
        except Exception:
            pass
    for n in seen.values():
        if n >= 10 ** 7:
            k = str(round(n / 1e6))
            big[k] = big.get(k, 0) + 1
    say({'census': calls[0], 'rss_MB': before, 'rss_after_collect_MB': resident(), 'in_use_MB': round((m.uordblks + m.hblkhd) / 1e6),
         'free_in_arenas_MB': round(m.fordblks / 1e6), 'mapped_blocks_MB': round(m.hblkhd / 1e6), 'tensors': count,
         'tensor_MB': round(sum(seen.values()) / 1e6), 'tensors_over_10MB': big})


def after():
    calls[0] += 1
    t = time.perf_counter()
    if mode == 'trim' or (not mode and real):
        real() if real else libc.malloc_trim(0)
    spent.append(time.perf_counter() - t)
    if census:
        look()


if mode or census:
    train.memory_returner = lambda: after
if pad:
    collate = train.collate

    def padded(seqs):
        # collate, the batch made longer to a multiple of `pad` tokens with padding of weight 0 (after each sequence: the model is causal)
        ids, tg, w = collate(seqs)
        more = -(ids.shape[1] + 1) % pad
        f = torch.nn.functional.pad
        return f(ids, (0, more)), f(tg, (0, more)), f(w, (0, more))
    train.collate = padded
try:
    train.main()
finally:
    if mode == 'trim' and spent:
        t = sorted(spent)
        say({'trim_calls': len(t), 'trim_s_total': round(sum(t), 3), 'trim_ms_median': round(1000 * t[len(t) // 2], 1), 'trim_ms_max': round(1000 * t[-1], 1)})
"""


def wrap(script, name, source):
    """A wrapper beside the launcher, for what is not the app."""
    path = os.path.join(os.path.dirname(script), name)
    with open(path, "w") as f:
        f.write(source)
    return path


def prepare(work, name, texts, threads, plain=False, micro=0, trainer=None, seed=None):
    """A work folder of its own for a run, and train.py's arguments and environment as run.rs makes them."""
    folder = os.path.join(work, "runs", name)
    shutil.rmtree(folder, ignore_errors=True)
    os.makedirs(folder, mode=0o700)
    home = os.path.join(work, "home")
    os.makedirs(home, exist_ok=True)
    release, out, jsonl = os.path.join(work, "model"), os.path.join(folder, "out"), os.path.join(folder, "texts.jsonl")
    shutil.copyfile(os.path.join(work, "texts", texts + ".jsonl"), jsonl)
    (script, code), seed = scripts(work, trainer), seed if seed is not None else int(time.time()) % 2_147_483_647
    # run.rs, args()
    args = ["-I", script, "--texts", jsonl]
    for k, v in (("--base", release), ("--init", release), ("--out", out), ("--replay", os.path.join(release, "replay")),
                 ("--lr", "5e-4"), ("--batch-tokens", "4096"), ("--w-user", "4"), ("--replay-ratio", "0.5"), ("--epochs", "1"),
                 ("--holdout", "0"), ("--max-tokens", "4000000"), ("--ctx-words", str(CONTEXT_WORDS)), ("--threads", str(threads)),
                 ("--device", "cpu")):
        args += [k, v]
    args += ["--resume", "--seed", str(seed)]
    if micro:  # not the app: see the top of this file
        args += ["--micro-tokens", str(micro)]
    # run.rs, env_for() (HOME is a scratch folder: the trainer writes nothing there)
    env = {k: os.environ[k] for k in ("PATH", "USER", "LANG", "LC_ALL", "TMPDIR", "XDG_CACHE_HOME") if k in os.environ}
    env.update(HOME=home, PYTHONDONTWRITEBYTECODE="1", PYTHONUNBUFFERED="1", CUDA_VISIBLE_DEVICES="", TOKENIZERS_PARALLELISM="false",
               OMP_NUM_THREADS=str(threads), MKL_NUM_THREADS=str(threads))
    if plain:  # not the app: see the top of this file
        args[1] = wrap(script, "plain_cpu.py", "import os, sys\nsys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))\n"
                       "from grayling_train import train\ntrain.cpu_bf16_native = lambda: False\ntrain.main()\n")
        env.update(ATEN_CPU_CAPABILITY="avx2", DNNL_MAX_CPU_ISA="AVX2", ONEDNN_MAX_CPU_ISA="AVX2", MKL_ENABLE_INSTRUCTIONS="AVX2")
    return folder, out, args, env, seed, code


def memory_of(pid):
    """(resident MB now, its peak MB) of a process."""
    try:
        got = dict(l.split(":", 1) for l in open("/proc/%d/status" % pid).read().splitlines() if ":" in l)
        return round(int(got["VmRSS"].split()[0]) * 1024 / 1e6), round(int(got["VmHWM"].split()[0]) * 1024 / 1e6)
    except (OSError, KeyError):
        return None, None


def run_name(tag, texts, threads, rep, plain=False, micro=0, alloc=None):
    return "%s_%s_t%d%s%s%s_r%d" % (tag, texts, threads, "_plaincpu" if plain else "", "_micro%d" % micro if micro else "",
                                    "_" + alloc if alloc else "", rep)  # (what else was changed is said in the tag)


def run_once(work, records, texts, threads, rep=1, tag="run", plain=False, micro=0, alloc=None, trainer=None, seed=None, keep=None,
             extra=None, pad=0, census=False, note=lambda f: None):
    name = run_name(tag, texts, threads, rep, plain, micro, alloc)
    folder, out, args, env, seed, code_tag = prepare(work, name, texts, threads, plain, micro, trainer, seed)
    if alloc or pad or census:  # not the app: see the top of this file
        args[1] = wrap(args[1], "variant.py", VARIANT)
        env.update({k: v for k, v in (("ALLOC_MODE", alloc), ("PAD_TO", str(pad) if pad else None), ("CENSUS", "1" if census else None)) if v})
    env.update(extra or {})  # not the app either
    timefile = os.path.join(folder, "time.txt")
    command = ["/usr/bin/time", "-v", "-o", timefile, "nice", "-n", "19", venv_python(work)] + args
    before, t0 = uptime(), time.time()
    proc = subprocess.Popen(command, cwd=folder, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                            stderr=open(os.path.join(folder, "stderr.txt"), "w"), text=True, start_new_session=True)
    watch = Watch(proc.pid, folder)
    watch.start()
    steps, done, said = [], None, []
    try:
        for line in proc.stdout:
            try:
                m = json.loads(line)
            except ValueError:
                continue
            if "progress" in m:
                below = tree(proc.pid)[1:]  # nice becomes the trainer: the one process below /usr/bin/time
                steps.append((round(time.time() - t0, 3), m["progress"]["done"], m["progress"]["total"], m.get("loss"))
                             + memory_of(below[0] if below else -1))
                note(m["progress"]["done"] / max(1, m["progress"]["total"]))
            elif m.get("done"):
                done = m
            else:
                said.append(m)
        code = proc.wait()
    finally:
        if proc.poll() is None:
            os.killpg(proc.pid, 15)  # our own session: /usr/bin/time, nice and the trainer
    wall = time.time() - t0
    watch.stop.set()
    watch.join()
    after = uptime()
    tv = dict(l.strip().rsplit(": ", 1) for l in open(timefile) if ": " in l)
    written = {os.path.relpath(os.path.join(d, n), out): os.path.getsize(os.path.join(d, n)) for d, _, fs in os.walk(out) for n in fs}
    total = steps[-1][2] if steps else 0
    user, system = float(tv["User time (seconds)"]), float(tv["System time (seconds)"])
    peak_kb = int(tv["Maximum resident set size (kbytes)"])
    with open(os.path.join(work, "texts.json")) as f:
        stats = json.load(f)["sets"][texts]
    tokens = done["tokens"] if done else None
    rec = {
        "extra_env": extra, "pad_to": pad, "census": census, "name": name, "tag": tag, "texts": texts, "threads": threads, "rep": rep, "plain_cpu": plain, "micro_tokens": micro, "alloc": alloc,
        "trainer_hash": code_tag, "seed": seed, "exit": code, "minor_page_faults": int(tv["Minor (reclaiming a frame) page faults"]),
        "started": time.strftime("%Y-%m-%dT%H:%M:%S%z", time.localtime(t0)),
        "words": stats["words"], "records": stats["records"], "own_tokens": tokens, "steps": total,
        "wall_s": round(wall, 1), "cpu_s": round(user + system, 1), "user_s": user, "system_s": system,
        "to_first_step_s": steps[0][0] if steps else None,
        "own_tokens_per_s": round(tokens / wall, 1) if tokens else None,
        "words_per_s": round(stats["words"] / wall, 1) if tokens else None,
        "peak_rss_MB": round(peak_kb * 1024 / 1e6), "sampled_peak": {
            "rss_MB": round(watch.peak["VmRSS"] * 1024 / 1e6), "own_MB": round(watch.peak["RssAnon"] * 1024 / 1e6),
            "file_MB": round(watch.peak["RssFile"] * 1024 / 1e6), "swapped_MB": round(watch.peak["VmSwap"] * 1024 / 1e6),
            "threads": watch.peak["Threads"], "processes": watch.peak["processes"]},
        "work_folder_peak_bytes": watch.disk, "written_bytes": written,
        "load": {"before": before, "after": after, "mean_1min": round(sum(watch.load) / max(1, len(watch.load)), 1),
                 "min_1min": min(watch.load, default=None), "max_1min": max(watch.load, default=None)},
        "memory_available_MB_min": min(watch.available, default=None),
        "command": [c.replace(work, "$WORK") for c in command],
        "env": {k: v.replace(work, "$WORK") for k, v in env.items() if k not in ("PATH", "USER")},
        "done": done, "other_lines": said, "time_v": {k: v.replace(work, "$WORK") for k, v in tv.items()},
        "progress_columns": ["seconds", "step", "steps", "loss", "rss_MB", "peak_rss_MB_so_far"],
        "progress": steps, "setup_rss_MB": steps[0][4] if steps else None, "setup_peak_MB": steps[0][5] if steps else None,
        "machine": machine(),
    }
    if code != 0:
        rec["stderr_tail"] = open(os.path.join(folder, "stderr.txt")).read()[-2000:].replace(work, "$WORK")
    if keep and code == 0:
        os.makedirs(keep, exist_ok=True)
        shutil.copyfile(os.path.join(out, "model.safetensors"), os.path.join(keep, name + ".safetensors"))
    write_json(os.path.join(records, name + ".json"), rec)
    shutil.rmtree(folder)
    print("%s: exit %d, %.0f s wall, %.0f s CPU, peak %d MB, %s own tokens, load %.1f" % (
        name, code, wall, rec["cpu_s"], rec["peak_rss_MB"], tokens, rec["load"]["mean_1min"]), flush=True)
    return code


def cmd_run(a):
    sys.exit(run_once(a.work, a.records, a.texts, a.threads, a.rep, a.tag, a.plain_cpu, a.micro_tokens, a.alloc, a.trainer, a.seed, a.keep,
                      dict(x.split("=", 1) for x in a.env or []), a.pad_to, a.census))


def cmd_all(a):
    """The runs of a plan: a JSON list of run_once's arguments ({"tag", "texts", "threads", "rep", …}), in the order they are run."""
    with open(a.plan) as f:
        plan = json.load(f)
    name = lambda x: run_name(x["tag"], x["texts"], x["threads"], x.get("rep", 1), x.get("plain", False), x.get("micro", 0), x.get("alloc"))
    todo = [x for x in plan if not os.path.exists(os.path.join(a.records, name(x) + ".json"))]
    with open(os.path.join(a.work, "texts.json")) as f:
        stats = json.load(f)["sets"]
    # a rough share of the whole, for the time left: words over the threads that help
    weight = [stats[x["texts"]]["words"] / x["threads"] ** 0.7 * (2.5 if x.get("plain") else 1) for x in todo]
    for i, x in enumerate(todo):
        last = [0.0]

        def note(part):
            if time.time() - last[0] > 30:
                last[0] = time.time()
                print("run %d/%d %s: %.1f%%" % (i + 1, len(todo), name(x), 100 * (sum(weight[:i]) + part * weight[i]) / sum(weight)), flush=True)
        run_once(a.work, a.records, note=note, trainer=x.get("trainer", a.trainer), **{k: v for k, v in x.items() if k != "trainer"})


# ---- where the memory goes ---------------------------------------------------------------------------------------------------

PROBE = r"""
import json, os, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
STEPS = int(os.environ['PROBE_STEPS'])
T0 = time.time()


def mem(stage, **more):
    got = dict(l.split(':', 1) for l in open('/proc/self/status').read().splitlines() if ':' in l)
    mb = lambda k: round(int(got[k].split()[0]) * 1024 / 1e6)
    sys.stderr.write('MEM ' + json.dumps(dict(stage=stage, seconds=round(time.time() - T0, 2), rss_MB=mb('VmRSS'), peak_MB=mb('VmHWM'),
                                              own_MB=mb('RssAnon'), file_MB=mb('RssFile'), **more)) + '\n')
    with open('/proc/self/clear_refs', 'w') as f:   # the peak starts again from here
        f.write('5')


mem('python')
import grayling_train                    # first: the package sets what torch reads when it is imported
import numpy, torch, tokenizers, safetensors.torch
mem('libraries imported')
from grayling_train import train, fused_ce, model as M
state = {'step': 0, 'group': 0, 'blocks': 0}
build, optimizer, step, body, buffer, replay = train.build_model, train.make_optimizer, train.train_step, M.SLM.body, fused_ce._buffer, train.Replay


def build_model(*a, **k):
    mem('before the model (tokenizer loaded)')
    m = build(*a, **k)
    mem('model built', parameters=m.n_params(), parameter_bytes=sum(p.numel() * p.element_size() for p in m.parameters()))
    return m


def make_optimizer(*a, **k):
    mem('texts read and tokenized, plan made')
    o = optimizer(*a, **k)
    inner = o.step

    def s(*a, **k):
        mem('step %d: gradients clipped, before AdamW' % state['step'])
        r = inner(*a, **k)
        mem('step %d: AdamW done' % state['step'], moments_bytes=sum(v.numel() * v.element_size() for x in o.state.values() for v in x.values() if hasattr(v, 'numel')))
        if state['step'] >= STEPS:
            raise SystemExit(0)
        return r
    o.step = s
    return o


def train_step(model, batch, micro, bf16, device):
    state['step'] += 1
    state['group'] = 0
    mem('step %d: before' % state['step'], micro_batches=len(train.micro_groups(batch, micro)), sequences=len(batch),
        longest=max(len(s.ids) for s in batch), bf16=bool(bf16))
    r = step(model, batch, micro, bf16, device)
    mem('step %d: forward and backward done' % state['step'])
    return r


def body_(self, ids, s=None):
    state['group'] += 1
    state['blocks'] = 0
    r = body(self, ids, s)
    mem('step %d micro-batch %d: body forward done' % (state['step'], state['group']), shape=list(ids.shape))
    return r


def _buffer(key, shape, dtype):
    state['blocks'] += 1
    was = {id(x) for x in fused_ce._blocks.values()}
    b = buffer(key, shape, dtype)
    if state['step'] == 1 and state['blocks'] <= 6:
        mem('step 1 micro-batch %d: output block %d (%s)' % (state['group'], state['blocks'], key if isinstance(key, str) else key[0]),
            bytes=b.numel() * b.element_size(), made_anew=id(b) not in was)
    return b


fused = fused_ce.FusedCrossEntropy.forward


def forward(ctx, z, W, targets, weights, never):
    mem('step %d micro-batch %d: before the output layer' % (state['step'], state['group']), positions=int(z.shape[0]), rank=int(z.shape[1]))
    r = fused(ctx, z, W, targets, weights, never)
    mem('step %d micro-batch %d: output layer done' % (state['step'], state['group']))
    return r


train.build_model, train.make_optimizer, train.train_step, M.SLM.body, fused_ce._buffer = build_model, make_optimizer, train_step, body_, _buffer
fused_ce.FusedCrossEntropy.forward = staticmethod(forward)
train.main()
"""


def cmd_memory(a):
    name = "%s_memory_%s_t%d_micro%d" % (a.tag, a.texts, a.threads, a.micro_tokens or 0)
    folder, out, args, env, seed, code = prepare(a.work, name, a.texts, a.threads, micro=a.micro_tokens, trainer=a.trainer, seed=a.seed)
    args[1] = wrap(args[1], "probe.py", PROBE)
    env["PROBE_STEPS"] = str(a.steps)
    before = uptime()
    r = subprocess.run(["nice", "-n", "19", venv_python(a.work)] + args, cwd=folder, env=env, capture_output=True, text=True)
    stages = [json.loads(l[4:]) for l in r.stderr.splitlines() if l.startswith("MEM ")]
    if r.returncode:
        raise SystemExit(r.stderr[-3000:])
    write_json(os.path.join(a.records, name + ".json"), {"texts": a.texts, "threads": a.threads, "micro_tokens": a.micro_tokens, "trainer_hash": code, "seed": seed,
                                                         "steps": a.steps, "load_before": before, "load_after": uptime(), "stages": stages})
    shutil.rmtree(folder)
    for s in stages:
        print("%6.1f s  rss %5d  peak since last %5d  %s %s" % (s["seconds"], s["rss_MB"], s["peak_MB"], s["stage"], {
            k: v for k, v in s.items() if k not in ("stage", "seconds", "rss_MB", "peak_MB", "own_MB", "file_MB")} or ""))


# ---- the same gradient? ------------------------------------------------------------------------------------------------------

GRADIENT = r"""
import importlib, json, os, sys
import numpy as np, torch
from tokenizers import Tokenizer
from safetensors.torch import load_file
torch.set_num_threads(4)
release, texts, before, after, micro_before, micro_after = sys.argv[1:7]


def load(folder, name):
    import shutil
    top = os.path.join(os.environ['SCRATCH'], name)
    shutil.copytree(os.path.join(folder, 'grayling_train'), os.path.join(top, 'gt_' + name), dirs_exist_ok=True,
                    ignore=shutil.ignore_patterns('__pycache__'))
    sys.path.insert(0, top)
    return importlib.import_module('gt_%s.train' % name)


old, new = load(before, 'old'), load(after, 'new')
cfg = json.load(open(os.path.join(release, 'config.json')))
tok = Tokenizer.from_file(os.path.join(release, 'tokenizer.json'))
state = load_file(os.path.join(release, 'model.safetensors'))
out = []
for seed in (1, 2, 3):
    got = {}
    for name, T, micro, bf16 in (('old', old, int(micro_before), True), ('new', new, int(micro_after), True),
                                 ('float32', old, int(micro_before), False)):
        tokens = T.Tokens(tok)
        records = T.read_texts(texts)
        seqs = [s for _, s in T.build_sequences(records, tokens, 4.0)]
        rng = np.random.RandomState(seed)
        plan = T.make_plan(np.array([len(s.ids) for s in seqs]), 4096, rng, 1.0)
        batch = [seqs[i] for i in plan[0]]
        replay = T.Replay(os.path.join(release, 'replay'))
        lmax = max(len(s.ids) for s in batch)
        extra = replay.sample(int(0.5 * sum(len(q.ids) - 1 for q in batch)), np.random.RandomState(seed + 7))
        batch = batch + [q._replace(ids=q.ids[:lmax], w=q.w[:lmax]) for q in extra]
        torch.manual_seed(0)
        model = T.build_model(T.config_from_dict(cfg['slm']), state, freeze=False)
        model.train()
        if bf16:
            loss, _ = T.train_step(model, batch, micro, True, 'cpu')
        else:                                   # the reference: float32 throughout, the old code
            loss, _ = T.train_step(model, batch, micro, False, 'cpu')
        got[name] = (loss, torch.cat([p.grad.flatten().double() for p in model.parameters() if p.grad is not None]))
        del model
    ref = got['float32'][1]
    row = {'batch': seed, 'sequences': len(batch)}
    for name in ('old', 'new', 'float32'):
        row['loss_' + name] = got[name][0]
    for a, b in (('old', 'new'), ('float32', 'old'), ('float32', 'new')):
        d = got[b][1] - got[a][1]
        row['%s_vs_%s' % (b, a)] = {'loss_difference': got[b][0] - got[a][0], 'gradient_difference_norm_over_norm': float(d.norm() / got[a][1].norm()),
                                     'largest_element_difference_over_largest_element': float(d.abs().max() / got[a][1].abs().max()),
                                     'cosine': float(torch.nn.functional.cosine_similarity(got[a][1], got[b][1], dim=0))}
    out.append(row)
    print(json.dumps(row), flush=True)
"""


def cmd_gradient(a):
    """The loss and the gradient of three batches of the person's writing and replay, from the release's weights: the trainer before
    (at --micro-before), the one after (at its own micro tokens), and the one before in float32 as the reference."""
    after = a.trainer or os.path.join(REPO, "python", "grayling_train")
    micro_after = int(re.search(r"^CPU_MICRO_TOKENS = (\d+)", open(os.path.join(after, "grayling_train", "train.py")).read(), re.M).group(1))
    folder = os.path.join(a.work, "gradient")
    shutil.rmtree(folder, ignore_errors=True)
    os.makedirs(folder)
    script = os.path.join(folder, "gradient.py")
    with open(script, "w") as f:
        f.write(GRADIENT)
    env = dict(os.environ, CUDA_VISIBLE_DEVICES="", OMP_NUM_THREADS="4", PYTHONDONTWRITEBYTECODE="1", SCRATCH=folder)
    r = subprocess.run(["nice", "-n", "19", venv_python(a.work), "-I", script, os.path.join(a.work, "model"),
                        os.path.join(a.work, "texts", "words20k.jsonl"), a.before, after, "4096", str(micro_after)],
                       env=env, capture_output=True, text=True, cwd=folder)
    if r.returncode:
        raise SystemExit(r.stderr[-3000:])
    rows = [json.loads(l) for l in r.stdout.splitlines()]
    write_json(os.path.join(a.records, "gradient.json"), {"micro_before": 4096, "micro_after": micro_after, "batches": rows, "machine": machine()})
    shutil.rmtree(folder)
    print(r.stdout)


# ---- what a step costs, variant against variant --------------------------------------------------------------------------------

STEPS = r"""
# one training step's forward and backward on the same batches, variants interleaved in one process so that the load is shared
import json, os, random, sys, time, ctypes
sys.path.insert(0, sys.argv[1])
from grayling_train import train as T, fused_ce as F
import numpy as np, torch
from tokenizers import Tokenizer
from safetensors.torch import load_file
torch.set_num_threads(4)
S, rounds, out = sys.argv[2], int(sys.argv[3]), sys.argv[4]
rel = S + '/model'
cfg = json.load(open(rel + '/config.json')); tok = Tokenizer.from_file(rel + '/tokenizer.json')
tokens = T.Tokens(tok); seqs = [s for _, s in T.build_sequences(T.read_texts(S + '/texts/words20k.jsonl'), tokens, 4.0)]
plan = T.make_plan(np.array([len(s.ids) for s in seqs]), 4096, np.random.RandomState(1), 1.0)
replay = T.Replay(rel + '/replay'); batches = []
for k in range(4):
    b = [seqs[i] for i in plan[k]]; lmax = max(len(s.ids) for s in b)
    extra = replay.sample(int(0.5 * sum(len(q.ids) - 1 for q in b)), np.random.RandomState(7 + k))
    batches.append(b + [q._replace(ids=q.ids[:lmax], w=q.w[:lmax]) for q in extra])
model = T.build_model(T.config_from_dict(cfg['slm']), load_file(rel + '/model.safetensors'), freeze=False); model.train()
trim = ctypes.CDLL(None).malloc_trim
configs = [dict(c.split('=') for c in x.split(',')) for x in sys.argv[5:]]
configs = [{k: int(v) for k, v in c.items()} for c in configs]
got = [[] for _ in configs]
for rnd in range(rounds):
    for bi, b in enumerate(batches):
        order = list(range(len(configs))); random.Random(rnd * 10 + bi).shuffle(order)
        for i in order:
            c = configs[i]; F.ROWS = c['rows']
            # twice: the first step of a configuration pays for what the one before left behind, the second is timed
            for n in range(2):
                model.zero_grad(set_to_none=True)
                t, p = time.perf_counter(), time.process_time()
                T.train_step(model, b, c['micro'], True, 'cpu')
                if c['trim']: trim(0)
                dt, dp = time.perf_counter() - t, time.process_time() - p
            got[i].append((dt, dp, bi))
    base = got[0]
    for c, g in zip(configs, got):
        r = np.array([x[0] / y[0] for x, y in zip(g, base)]); rp = np.array([x[1] / y[1] for x, y in zip(g, base)])
        print('round', rnd + 1, c, 'step s median %.3f cpu %.3f | against the first: wall x%.3f cpu x%.3f' % (
            np.median([x[0] for x in g]), np.median([x[1] for x in g]), np.median(r), np.median(rp)), flush=True)
res = []
for c, g in zip(configs, got):
    res.append(dict(c, step_s=round(float(np.median([x[0] for x in g])), 3), cpu_s=round(float(np.median([x[1] for x in g])), 3),
                    wall_against_first=round(float(np.median([x[0] / y[0] for x, y in zip(g, got[0])])), 3),
                    cpu_against_first=round(float(np.median([x[1] / y[1] for x, y in zip(g, got[0])])), 3), steps_timed=len(g)))
json.dump(res, open(out, 'w'))
"""


def cmd_steps(a):
    """The time of one step's forward and backward under variants ("rows=256,micro=1024,trim=1": positions per block of logits,
    padded tokens of a micro-batch, `malloc_trim(0)` after the step), interleaved in one process on the same four batches so that
    they share the machine's load. Each variant runs a batch twice and the second is timed. Times are given against the first
    variant's. A repeated batch makes `trim` look dearer than in a run. Linux with glibc."""
    trainer = a.trainer or os.path.join(REPO, "python", "grayling_train")
    folder = os.path.join(a.work, "steps")
    shutil.rmtree(folder, ignore_errors=True)
    os.makedirs(folder)
    script, out = os.path.join(folder, "steps.py"), os.path.join(folder, "out.json")
    with open(script, "w") as f:
        f.write(STEPS)
    env = dict(os.environ, CUDA_VISIBLE_DEVICES="", OMP_NUM_THREADS="4", MKL_NUM_THREADS="4")
    before = uptime()
    r = subprocess.run(["nice", "-n", "19", venv_python(a.work), "-I", "-B", script, trainer, a.work, str(a.rounds), out] + a.variants,
                       env=env, cwd=folder)
    if r.returncode:
        raise SystemExit(r.returncode)
    with open(out) as f:
        rows = json.load(f)
    write_json(os.path.join(a.records, a.name + ".json"), {"variants": rows, "rounds": a.rounds, "load_before": before,
                                                           "load_after": uptime(), "machine": machine()})
    shutil.rmtree(folder)


# ---- the downloads -----------------------------------------------------------------------------------------------------------

def head_size(url):
    with request(url, method="HEAD") as r:
        return int(r.headers["Content-Length"])


class Ranges(io.RawIOBase):
    """A file over HTTP, read by ranges: enough of a wheel to list what is in it."""

    def __init__(self, url, size):
        self.url, self.size, self.at, self.cache = url, size, 0, None

    def seekable(self):
        return True

    def readable(self):
        return True

    def tell(self):
        return self.at

    def seek(self, n, whence=0):
        self.at = n if whence == 0 else self.at + n if whence == 1 else self.size + n
        return self.at

    def read(self, n=-1):
        n = self.size - self.at if n < 0 else min(n, self.size - self.at)
        if n <= 0:
            return b""
        if self.cache is None or not (self.cache[0] <= self.at and self.at + n <= self.cache[0] + len(self.cache[1])):
            start = max(0, min(self.at, self.size - max(n, 1 << 18)))
            end = min(self.size, max(self.at + n, start + (1 << 18)))
            with request(self.url, {"Range": "bytes=%d-%d" % (start, end - 1)}) as r:
                if r.status != 206:
                    raise OSError("no ranges: " + self.url)
                self.cache = (start, r.read())
        b = self.cache[1][self.at - self.cache[0]:self.at - self.cache[0] + n]
        self.at += len(b)
        return b


def unpacked(url, size):
    return sum(i.file_size for i in zipfile.ZipFile(Ranges(url, size)).infolist())


def suits(filename, system):
    """How well a wheel suits CPython 3.12 on the system (a tuple, greater is better), or None."""
    if not filename.endswith(".whl"):
        return None
    py, abi, plat = filename[:-4].split("-")[-3:]
    pys = py.split(".")
    if "cp312" in pys and abi in ("cp312", "abi3", "none"):
        a = 3
    elif abi == "abi3" and any(re.fullmatch(r"cp3(\d+)", x) and int(x[3:]) <= 12 for x in pys):
        a = 2
    elif abi == "none" and ("py3" in pys or "py312" in pys):
        a = 1
    else:
        return None
    best = None
    for p in plat.split("."):
        s = None
        if p == "any":
            s = (0, 0, 0)
        elif system.startswith("linux"):
            m = re.fullmatch(r"manylinux(?:_(\d+)_(\d+)|2014|2010|1)_(x86_64|aarch64)", p)
            if m and m.group(3) == ("x86_64" if system.endswith("x64") else "aarch64"):
                v = (int(m.group(1) or 2), int(m.group(2) or 17))
                s = (1,) + v if v <= (2, 39) else None
        elif system.startswith("darwin"):
            m = re.fullmatch(r"macosx_(\d+)_(\d+)_(arm64|universal2|x86_64)", p)
            if m and int(m.group(1)) <= 15 and m.group(3) in (("arm64", "universal2") if system.endswith("arm64") else ("x86_64", "universal2")):
                s = (1, int(m.group(1)), int(m.group(2)))
        elif p == ("win_amd64" if system.endswith("x64") else "win_arm64"):
            s = (1, 0, 0)
        if s is not None and (best is None or s > best):
            best = s
    return None if best is None else best + (a,)


def wheel(index, name, version, system):
    """(file name, address, bytes) of the wheel uv would take from the index (None: PyPI); the source archive where there is no wheel."""
    found = []
    if index is None:
        with request("https://pypi.org/pypi/%s/%s/json" % (name, version)) as r:
            for u in json.load(r)["urls"]:
                s = suits(u["filename"], system) or ((-1,) if u["packagetype"] == "sdist" else None)
                if s:
                    found.append((s, u["filename"], u["url"], u["size"]))
    else:
        page = "%s/%s/" % (index, name)
        with request(page) as r:
            html = r.read().decode()
        for href, text in re.findall(r'<a href="([^"]+)"[^>]*>([^<]+)</a>', html):
            parts = text.split("-")
            s = suits(text, system)
            if text.lower().replace("_", "-") == "%s-%s.tar.gz" % (name.lower(), version):
                s = (-1,)
            if s and (s == (-1,) or (len(parts) >= 5 and parts[1] == version)):
                found.append((s, text, urllib.parse.urljoin(page, href.split("#")[0]), None))
    if not found:
        raise SystemExit("nothing of %s %s for %s" % (name, version, system))
    _, filename, url, size = max(found)
    return filename, url, size if size is not None else head_size(url)


def compile_(uv, work, system, requirements, index, constraints=None):
    triple = SYSTEMS[system][0]
    args = [uv, "pip", "compile", "-", "--python-platform", triple, "--python-version", "3.12", "--no-header", "--no-annotate"]
    if index:
        args += ["--index-url", index]
    if constraints:
        path = os.path.join(work, "constraints-%s.txt" % system)
        with open(path, "w") as f:
            f.write("".join("%s==%s\n" % kv for kv in constraints.items()))
        args += ["--constraint", path]
    env = dict(uv_env(work), UV_CACHE_DIR=os.path.join(work, "dl-cache"))
    env["MACOSX_DEPLOYMENT_TARGET"] = "15.0"  # a Mac of today
    r = subprocess.run(args, input="\n".join(requirements) + "\n", env=env, capture_output=True, text=True)
    if r.returncode:
        raise SystemExit("%s: %s" % (system, r.stderr))
    return dict(re.findall(r"^([A-Za-z0-9_.-]+)==([^\s;\\]+)", r.stdout, re.M))


def cmd_downloads(a):
    p, uv = pins(), uv_program(a.work)
    r = subprocess.run([uv, "python", "list", p["python"], "--all-platforms", "--all-arches", "--only-downloads", "--output-format", "json"],
                       env=uv_env(a.work), capture_output=True, text=True, check=True)
    pythons = {}
    for e in json.loads(r.stdout):
        if e["implementation"] == "cpython" and e["variant"] == "default":
            tail = e["key"].split("-", 2)[2]
            pythons.setdefault(tail, e)  # the newest comes first
    out = {"date": time.strftime("%Y-%m-%d"), "uv": p["uv_version"], "systems": {}}
    for system, (_, key) in SYSTEMS.items():
        if system == "darwin-x64":
            out["systems"][system] = {"downloads": None, "why": "learning is not offered (python.rs, learning_unavailable): nothing is downloaded"}
            continue
        asset = p["uv"][system]
        size = head_size("%s/%s/%s" % (p["uv_base"], p["uv_version"], asset["name"]))
        py = pythons[key]
        rec = {"uv": {"file": asset["name"], "bytes": asset["bytes"], "bytes_at_the_server": size},
               "python": {"version": py["version"], "url": py["url"], "bytes": head_size(py["url"])}, "packages": []}
        mac = system.startswith("darwin")
        torch_index = None if mac else p["index"]
        first = compile_(uv, a.work, system, [p["torch"]], torch_index)
        second = compile_(uv, a.work, system, p["others"], None, constraints=first)
        for index, wanted, step in ((torch_index, first, "torch"), (None, {n: v for n, v in second.items() if n not in first}, "others")):
            for n, v in sorted(wanted.items()):
                filename, url, bytes_ = wheel(index, n, v, system)
                rec["packages"].append({"step": step, "name": n, "version": v, "file": urllib.parse.unquote(filename), "url": url.split("#")[0],
                                        "bytes": bytes_, "unpacked_bytes": unpacked(url, bytes_) if filename.endswith(".whl") else None})
                if not filename.endswith(".whl"):
                    rec.setdefault("built_from_source", []).append("%s %s" % (n, v))
                print(system, n, v, bytes_, flush=True)
        wheels = sum(x["bytes"] for x in rec["packages"])
        rec["total_bytes"] = rec["uv"]["bytes"] + rec["python"]["bytes"] + wheels
        rec["wheels_bytes"] = wheels
        rec["wheels_unpacked_bytes"] = sum(x["unpacked_bytes"] or 0 for x in rec["packages"])
        out["systems"][system] = rec
    write_json(a.out, out)


# ---- the tables --------------------------------------------------------------------------------------------------------------

def cmd_report(a):
    recs = [json.load(open(os.path.join(a.records, n))) for n in sorted(os.listdir(a.records)) if n.endswith(".json")]
    recs = [r for r in recs if "wall_s" in r]
    order = ["words20k", "words100k", "words500k", "sent100k-around", "sent100k-plain"]
    recs.sort(key=lambda r: (r["tag"], order.index(r["texts"]), r["threads"], r["micro_tokens"], r["alloc"] or "", r["rep"]))
    print("| set | writing | threads | micro | run | wall | CPU | peak memory | own tokens | tokens/s | words/s | steps | load (mean) | page faults |")
    print("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|")
    for r in recs:
        print("| %s%s | %s | %d | %s | %d | %s | %s | %.2f GB | %s | %.0f | %.0f | %d | %.0f | %.1f M |" % (
            r["tag"], (" " + r["alloc"]) if r["alloc"] else "", r["texts"], r["threads"], r["micro_tokens"] or "default", r["rep"],
            clock(r["wall_s"]), clock(r["cpu_s"]), r["peak_rss_MB"] / 1000, format(r["own_tokens"] or 0, ","),
            r["own_tokens_per_s"] or 0, r["words_per_s"] or 0, r["steps"], r["load"]["mean_1min"], r["minor_page_faults"] / 1e6))


def clock(s):
    return "%d s" % round(s) if s < 100 else "%.1f min" % (s / 60) if s < 6000 else "%.2f h" % (s / 3600)


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name, fn in (("env", cmd_env), ("model", cmd_model), ("texts", cmd_texts), ("run", cmd_run), ("all", cmd_all),
                     ("memory", cmd_memory), ("gradient", cmd_gradient), ("steps", cmd_steps), ("downloads", cmd_downloads), ("report", cmd_report)):
        p = sub.add_parser(name)
        p.set_defaults(fn=fn)
        if name != "report":
            p.add_argument("--work", required=True)
        if name in ("run", "all", "report", "memory", "gradient", "steps"):
            p.add_argument("--records", required=True)
        if name in ("run", "all", "memory", "gradient", "steps"):
            p.add_argument("--trainer")
        if name == "steps":
            p.add_argument("--name", default="steps")
            p.add_argument("--rounds", type=int, default=4)
            p.add_argument("variants", nargs="+", metavar="rows=N,micro=N,trim=0|1")
        if name == "model":
            p.add_argument("--from", dest="src")
        if name in ("run", "memory"):
            p.add_argument("--micro-tokens", type=int, default=0)
            p.add_argument("--tag", default="run")
            p.add_argument("--seed", type=int)
        if name == "run":
            p.add_argument("--texts", required=True)
            p.add_argument("--threads", type=int, required=True)
            p.add_argument("--rep", type=int, default=1)
            p.add_argument("--plain-cpu", action="store_true")
            p.add_argument("--alloc", choices=("keep", "trim", "arena1", "arena2", "mmap"))
            p.add_argument("--keep")
            p.add_argument("--env", action="append", metavar="NAME=VALUE")
            p.add_argument("--pad-to", type=int, default=0)
            p.add_argument("--census", action="store_true")
        if name == "memory":
            p.add_argument("--texts", default="words100k")
            p.add_argument("--threads", type=int, default=4)
            p.add_argument("--steps", type=int, default=3)
        if name == "all":
            p.add_argument("--plan", required=True)
        if name == "gradient":
            p.add_argument("--before", required=True)
        if name == "downloads":
            p.add_argument("--out", required=True)
    a = ap.parse_args()
    for k in ("work", "records", "out", "src", "trainer", "before", "keep", "plan"):
        if getattr(a, k, None):
            setattr(a, k, os.path.abspath(getattr(a, k)))
    os.environ["CUDA_VISIBLE_DEVICES"] = ""
    signal.signal(signal.SIGTERM, signal.default_int_handler)  # stopped: the run it started is stopped with it
    a.fn(a)


if __name__ == "__main__":
    main()
