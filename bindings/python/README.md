# grayling (Python)

Word suggestions as you type, in about 200 languages, on your own computer: the rest of the word being typed, the next one, and the
right word for one typed wrong. This is the Python package of [Grayling](https://github.com/algoprog/grayling): the Rust engine
in your process (PyO3, one wheel for every Python from 3.9 on), and a client of the engine host that the apps share.

```sh
pip install grayling
python -m grayling download          # the small model, about 314 MB, once
python -m grayling try "Please let me know if you have any ques"
```

```text
'Please let me know if you have any ques'
   word='tions.'  confidence=0.48  needed=0.24  show=True
   next word=' Thanks.'  show=False
```

Nothing you type leaves your computer. The wheel has no network code at all; `download()` is a few lines of Python's `urllib`, and
it is the only thing in the package that opens a connection (to huggingface.co, once, for the model).

## The engine, in your process

```python
from grayling import Engine, download

engine = Engine.load(download())          # a release folder; download() makes (or finds) the pinned one
a = engine.suggest({"surface": "text", "text": "Please let me know if you have any ques", "precision": 0.3})
a["word"], a["show"]                      # ('tions.', True)

# the same, with keyword arguments; None leaves a field out
a = engine.suggest(text="I will definately ", fix=True, after=None, precision=0.2)
a["fix"]                                  # {'back': 11, 'typed': 'definately', 'word': 'definitely', 'conf': 0.95}
```

A request and its answer are dicts of the engine's own JSON ([`api.rs`](https://github.com/algoprog/grayling/blob/main/crates/grayling/src/api.rs), typed in
`grayling.types`). `word` is what to add after the cursor (the rest of the word being typed; when the text ends in a space, the next
word); `next` is the word after it; `conf` is the chance that `word` is right and `theta` the chance it needs; `show` says whether it
is sure enough. `precision` is the share of shown suggestions meant to be right (0.2 shows more, 0.5 fewer and surer ones). A
field that does not exist (`presicion`) is an error, not ignored.

| | |
|---|---|
| `Engine.load(path, personal=None, llm_url=None, threads=0, fix=True, word_conf="marg")` | loads a release folder. `personal`: a personal model's folder, loaded beside it. `llm_url`: llama.cpp's `llama-server` with Qwen3.5-0.8B-Base (`http://127.0.0.1:8080`), mixed in word piece by word piece; without it the small model answers alone (about 30 ms). `threads=0`: from the computer's cores. `words=FILE`: a word list (`training/scripts/build_wordlist.py`); a request with `words={}` then chooses the word among the listed words that begin with the letters typed (`min_prefix`, `m`, `lam`, `weigh`, `budget`; docs/suggestions.md) |
| `engine.suggest(request=None, /, **fields)` | the suggestion |
| `engine.session("chat-1", ["earlier text", …], own=[True, …])` | the earlier texts of a chat, for requests with `"session": "chat-1"` (`surface="chat"`) |
| `engine.encode(text)`, `engine.percentile(0.5)`, `engine.set_llm(url)` | Qwen token ids; the median request time in ms; another language model |
| `engine.model`, `.loaded`, `.pinned`, `.requests`, `.llm_error`, `.calibration` | what is loaded and how it went |

`Engine.load` lets go of Python's lock while it loads, and so does `suggest`: threads can use one engine, and a second thread waits its
turn. The engine answers one request at a time.

**The thresholds.** On the pinned release (the one `download()` fetches, found by its `calibration.json`) the thresholds are the ones
measured for it, for `word_conf="marg"` (how sure the whole word is, over all its spellings: what the apps use) and for `"greedy"` (along
the decoded tokens: what the model card prints). They live in one place, [`crates/grayling-pins`](https://github.com/algoprog/grayling/tree/main/crates/grayling-pins), and
`grayling.pins()` shows them. For another folder, `"marg"` has no thresholds of its own: give `calibration_marg={plan: {precision:
threshold}}`, or use `word_conf="greedy"` (the folder's own `calibration.json`).

## The engine host

On a computer with the Grayling app (or anything else that uses Grayling) there is one engine host that all of them share, so the model
is in memory once, learns from everything the person writes, and has the person's settings. `Client` talks to it
([`docs/protocol.md`](https://github.com/algoprog/grayling/blob/main/docs/protocol.md)); it needs the `grayling` program (the apps carry it; `npm i grayling`, a release archive,
or `cargo install`; found as `GRAYLING_BIN`, then `<data>/bin/<version>/`, then the PATH, see `grayling.find_program()`).

```python
from grayling import Client

with Client.connect() as c:                # starts the host when it is not running (start=False: only connect)
    a = c.suggest(text="Please let me know if you have any ques", precision=0.3)   # None while the host is starting
    c.state()["status"]["state"]           # 'ready'
    c.set(llm="off", threads=2)            # settings are shared by every program
    c.usage({"shown": 3, "taken": 1})      # counts of what was shown and taken; never any text
```

`correct` is whole-sentence correction (a preview, needs the language model): `c.correct(text="i went to teh store.")` gives
`{"text": "I went to the store.", "edits": [{"start": 0, "end": 1, "replacement": "I", "kind": "case"}, …], "ms": {…}}` with the edits for the
text asked about (offsets in characters); `mode="improve"` asks for a rewrite instead. It gives `None` when there is nothing to
change (`correct_raw` says why).

`suggest` gives `None` when there is nothing to give (the host is starting, or off, or a newer request of the same `tab` replaced
this one); `suggest_raw` says why. Also `warm()`, `state()`, `set()`, `session()`, `usage()`, `keep(word)`, `info()`, `stop()`, and
`request(op, **fields)` for anything else in the protocol. An error answer is a `HostError` with a `code`; no host, a closed
connection or no answer in time is a `HostUnavailable`.

## Downloading

```python
path = download()                          # the pinned small model → the cache folder the host uses
path = download(llm=True, quant="q8",      # and Qwen3.5-0.8B-Base as GGUF (834 MB; "q4": 563 MB) for llama-server
                progress=lambda done, total, name: print(done, total, name))
```

It goes to the same folder as the host's (`GRAYLING_HOME`, `~/.cache/grayling`, `~/Library/Caches/Grayling`,
`%USERPROFILE%\.grayling\cache`), so a host finds what Python fetched and the other way round. Every file's size and SHA-256 are
checked against the pins (which come from the extension, so there is one list), a download that stopped is resumed, and what is there
is not fetched again. Only https is used (and plain http to this computer, for tests); `HF_ENDPOINT` names a mirror. The language model
also needs llama.cpp's `llama-server`, which the `grayling` program fetches (`grayling setup`).

## asyncio

Everything blocks, and the engine and the client let go of the interpreter's lock, so call them in a thread:

```python
answer = await asyncio.to_thread(engine.suggest, text=text, precision=0.3)
path = await asyncio.to_thread(download)
```

## What is not in the wheel

`python/grayling_train` in the repository is how the engine host learns from a person's writing (PyTorch, started by the host in a Python
of its own). It is not part of this package and needs nothing from it.

## Building and testing

```sh
uv venv .venv && . .venv/bin/activate && uv pip install maturin pytest
maturin develop --release                 # needs Rust (rust-toolchain.toml) and nothing else: no C compiler
GRAYLING_TEST_PROGRAM=../../target/debug/grayling pytest        # after `cargo build -p grayling-host` at the top
```

The crate is outside the Cargo workspace (it needs Python's headers), with a `Cargo.lock` of its own. The tests run the tiny golden
models against the Python engine's answers, two threads at once, errors, the client against a fake host and (with
`GRAYLING_TEST_PROGRAM`) the real program with `GRAYLING_FAKE=1`, and `download()` against a local server. Where the real release is on
the computer (`GRAYLING_REAL_RELEASE`, `GRAYLING_REAL_JSON`) they also check the model card's seven texts and the Python engine's answers
on real requests.

Wheels (`.github/workflows/release.yml`): manylinux 2014 and musllinux 1.2 for x86_64 and aarch64, macOS 11+ (arm64, x86_64), Windows
(x64, arm64), and the sdist. Licence: AGPL-3.0-only, as the rest of Grayling.
