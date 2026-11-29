# Notes: the engine host's real parts (`crates/grayling-host`)

For maintainers. [host.md](host.md) says how the host is laid out and [protocol.md](protocol.md) what it speaks; this file keeps why the
real parts are joined as they are, what was measured with the real models, and what is not covered.

## What it is, and where the code is

The `grayling` program: `crates/grayling-host` (service, worker, setup, store, learning, adopting, llama-server) joined to the engine
(`crates/grayling`), the downloads (`crates/grayling-fetch`) and the stores (`crates/grayling-store`). Every part is behind a trait of
`seams.rs`; `Parts::standard` joins the real ones, `GRAYLING_FAKE=1` the fake ones.

## Why it is done this way

- **The waiting text says about 1.1 GB** (about 0.3 GB without the language model: off in the settings, no llama.cpp build for this system,
  or a computer under 8 GB while the setting is `auto`). It is computed from the pinned sizes and what is not on the computer yet (the small
  model 299 MB, the language model's 8-bit file 795 MB, llama.cpp's build for the system), so it follows the pins.
- **`SetupPaths` carries what the personal model is learnt from (`base`) and the whole-word calibration (`calibration_marg`).** `base` is
  the release's revision (or `dir:<path>`), as Hydor's `baseId()` is, so a personal model adopted from Hydor is not learnt again from the
  same release. Greedy confidence is chosen by `calibration_marg` being absent (a folder of one's own, `GRAYLING_MODEL_DIR`).
- **What is adopted is remembered in `<data>/adopted.json`** by name (`usage:<client>:<instance>`, `judged:<client>`, `kept`, `settings`,
  `personal`, `llama`, `venv`, `venv_gpu`, `models`): a setting the person has changed back is not set again; a folder that is not there any
  more is nothing, not an error. Only the pinned llama.cpp build of Hydor's `llama` folder is taken; the personal model's `train/` (a run's
  work) is not. Hydor's `suggest.settings` is its diff (only what differs from its defaults), which is what `adopt` takes in `settings`.
- **`grayling setup` needs no host**: it downloads in its own process (through the same `grayling fetch` child), marks the day word
  suggestions were first wanted, and tells a running host to warm.
- **`grayling try` does not ask the terminal where the cursor is** (it draws with moves relative to where it was), so it works over ssh, in
  a multiplexer and on Windows consoles that do not answer. With `--fake` there is no host at all.
- **`grayling http` takes no `Content-Length` for a body-less POST** (curl sends none); chunked bodies are refused (501). The description
  (`/v1/openapi.json`) needs no token.
- **glibc keeps freed memory**: after an unload the host still held about 150 MB of the models' heap until `malloc_trim(0)` was called at
  unload (`real.rs`).
- **`grayling serve` ignores SIGHUP**, and the client starts it with `setsid`: a process group of its own could still be reached by a closed
  terminal in some shells.
- **The `native` feature of `grayling` uses `tokenizers/fancy-regex`, not `onig`** (C): on the 1,000 texts of `tokens.json` the token ids
  are identical and fancy-regex takes 23–28 ms against 22 ms (1.0–1.3 times; `examples/bench_tokens.rs`). So **the only C in the program is
  `ring`** (rustls).

## What was measured

Release build, Linux x86-64, 32 cores, the real models, llama.cpp b12498 given by `GRAYLING_LLAMA_SERVER`, November 2026 (`tests/real.rs`
through the socket and `packages/grayling/test/node-real-models.test.ts` through the Node client, against the Python engine's answers on the
first 300 requests of `real.json`, word confidence `marg`).

| | Python engine | Rust host, protocol client | Rust host, Node client |
|---|---|---|---|
| requests that differ in some field | – | 0 of 300 | 0 of 300 |
| p50 / p90, both models | 176 / 291 ms (engine only) | 186 / 314 ms (host: 194 / 309 ms) | 205 / 325 ms |

- Set-up from an earlier Hydor's cache (read only; `HF_ENDPOINT` pointed at a closed port so that nothing could download): 0.56 s; fifteen
  files hard-linked (no room used), and only `.complete`, `.used`, `used.json` and the host's own small files written.
- Memory, loaded and used: host 182 MB own + 195 MB mapped files; llama-server 250 MB own + 782 MB mapped. At idle after unloading (6 s
  there, 10 minutes by default): host 35 MB own + 9 MB mapped, llama-server gone (it was 153 MB own before `malloc_trim`).
- Two clients at once, 60 requests each, one engine thread: no word differs, none dropped; p50 about 370 ms, p90 about 575 ms (twice one
  client's).
- `kill -9` of llama-server: a new one is up after 1.2 s, and 36 suggestions were answered meanwhile (the small model alone). Woken at the
  next request after the idle unload: 0.6 s.
- Program size, stripped: 10.55 MB (16.9 MB unstripped). By the symbols' own crate names (generic code is counted under
  `core`/`std`/`alloc`, about 1.9 MB): the host, engine, protocol, learning, fetch, typing and stores together 1.8 MB; the tokenizer with
  its regex engines 1.3 MB; TLS and HTTP for downloads (rustls, ring, ureq, webpki) 0.9 MB; tokio 0.25 MB; serde_json 0.2 MB. The TLS stack
  is the one part that could go if downloads were done by a program of the system (they are not: docs/design.md, "Trust").

## How it is tested

`cargo test -p grayling-host` (a host on a thread of its own with fakes; the program itself with `GRAYLING_FAKE`). The real models are not
in the normal run: `tests/real.rs` (its header says how: `GRAYLING_REAL_HOME`, `GRAYLING_REAL_JSON`, `GRAYLING_LLAMA_SERVER`) and
`node-real-models.test.ts`; `packages/grayling/test/node-real.test.ts` points `HF_ENDPOINT` at a closed port and `XDG_CACHE_HOME` at an
empty folder, because the first suggestion of a test starts a real set-up, which must not download nor link models from the person's own
folders. The end-to-end tests of whole clients are in docs/notes-once.md. A test of a text box that asks again after Tab (`DEBOUNCE_MS`, 30
ms) needs a stub that answers that second text too: an empty answer clears the grey word that Tab had promoted
(`packages/grayling/test/react.test.tsx`).

## Known limits and open questions

- **The 2 s timeout of llama-server's client** (the engine's default) means a first request with a cold prompt cache may fall back to the
  small model alone; the numbers above were taken warm.
- **`grayling http` cancels on a closed connection only while it waits for the answer**; a client that half-closes (sends FIN and still
  reads) is taken for one that left.
- **The split of a process's memory into own and mapped** (`status`, `info`) is Linux only (`/proc/<pid>/status`); macOS (`ps`) and Windows
  (the working set) give one number.
- **Learning with the real parts has no end-to-end run** (it needs PyTorch, a download of about 200 MB and a processor for minutes): the
  adapter, the process ids in `Procs`, the request clock and the Pythons over `uv` are tested with fakes; `grayling-learn` has the real
  trainer's test.
- `grayling try` is not run on Windows in CI (no pseudo-terminal); the host itself runs there and on macOS in the end-to-end tests.
