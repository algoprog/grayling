# Notes on the host's parts joined (open questions and what was decided)

Written when the real parts were joined (docs/host.md). Each item says what was done and what is still open.

## Decided here (say if one is wrong)

- **The waiting text says about 1.1 GB, not 1.2 GB.** It is computed from the pinned sizes and what is not on the computer yet (the small
  model 299 MB, the language model's 8-bit file 795 MB, llama.cpp's build for the system), so it follows the pins; "about 0.3 GB" without
  the language model (off in the settings, no llama.cpp build for this system, or a computer under 8 GB while the setting is `auto`).
- **`SetupPaths` carries what the personal model is learnt from (`base`) and the whole-word calibration (`calibration_marg`).** The learner's
  `Release.base` used to be the release folder's name; it is the revision (or `dir:<path>`), as Hydor's `baseId()` is, so a personal model
  adopted from Hydor is not learnt again from the same release. Greedy confidence is chosen by `calibration_marg` being absent.
- **`Adopter::adopt` gets the calling client** (`Who`): counts and judged guesses belong to a client. `Learn` got `requested()` (the
  request clock) and `attach_procs()`; `Setup` got `llm_absent()` (the fake) and `download_mb()`.
- **What is adopted is remembered in `<data>/adopted.json`** by name (`usage:<client>:<instance>`, `judged:<client>`, `kept`, `settings`,
  `personal`, `llama`, `venv`, `venv_gpu`, `models`): a setting the person has changed back is not set again; a folder that is not there
  any more (adopted before) is nothing, not an error. Only the pinned llama.cpp build of Hydor's `llama` folder is taken; the personal
  model's `train/` (a run's work) is not.
- **Hydor's `suggest.settings` is its diff** (only what differs from its defaults): that is what `adopt` takes in `settings`.
- **`grayling setup` needs no host**: it downloads in its own process (through the same `grayling fetch` child), marks the day word
  suggestions were first wanted, and tells a running host to warm.
- **`grayling try` does not ask the terminal where the cursor is** (it draws with moves relative to where it was), so it works over ssh,
  in a multiplexer and on Windows consoles that do not answer. With `--fake` there is no host at all.
- **`grayling http` takes no `Content-Length` for a body-less POST** (curl sends none); chunked bodies are refused (501). The description
  (`/v1/openapi.json`) needs no token.
- **glibc keeps freed memory**: after an unload the host still held about 150 MB of the models' heap until `malloc_trim(0)` was called at
  unload (real.rs); see the numbers below.
- **`grayling serve` ignores SIGHUP**, and the client starts it with `setsid` (it used to be a process group of its own, which a closed
  terminal could still reach in some shells).

## Other crates: what was changed

- `grayling-fetch`: `Setup::download_bytes` (what is still to download), `Setup::adopt_models` (link the pinned files from an earlier
  Hydor's cache folder, nothing is downloaded), `Platform::exe` public.
- `grayling-protocol`: the client starts the host with `setsid` (Unix).
- `grayling`: the `native` feature uses `tokenizers/fancy-regex` instead of `tokenizers/onig`: the 1,000 texts of tokens.json give the
  same token ids and take 23–28 ms against 22 ms (1.0–1.3 times), so **the only C in the program is `ring`** (rustls). `examples/bench_tokens.rs`
  does the comparison.
- `packages/grayling/test/react.test.tsx`: "Tab takes the word" raced a timer. After Tab the box asks again 30 ms later (`DEBOUNCE_MS`) about
  "Hello world"; the stub answered nothing for that text, which clears the grey word that Tab had promoted, so a test that looked at the box
  more than 30 ms after Tab (the test sleeps 10 ms; on a loaded machine that sleep takes longer) saw an empty box. Not a fault of the hook:
  the stub now answers that text. Checked by looking 150 ms late (it failed at 80 ms before).
- `packages/grayling/test/node-real.test.ts` points `HF_ENDPOINT` at a closed port and `XDG_CACHE_HOME` at an empty folder: the first
  suggestion of a test now starts a real set-up, which must not download, nor link models from the person's own folders.

## Open

- **The Windows and macOS builds are checked (`tools/check-cross.sh grayling-host`: clippy `-D warnings`, all targets) but not run.** `try`
  (crossterm), `memory::rss_mb` for another process (Windows: `OpenProcess`), `setsid` and the pipe are untested there.
- **`status` memory of llama-server on macOS and Windows** comes from `ps` / the working set; the split into own and mapped memory is
  Linux only (`/proc/<pid>/status`).
- **Learning with the real parts has no end-to-end run here** (it needs PyTorch, a download of about 200 MB and a processor for minutes):
  the adapter, the process ids in `Procs`, the request clock, the Pythons over `uv` are tested with fakes (grayling-learn has the real
  trainer's test).
- **`grayling http` cancels on a closed connection only while it waits for the answer**; a client that half-closes (sends FIN and still reads)
  is taken for one that left.
- **The 2 s timeout of llama-server's client** (the engine's default) means a first request with a cold prompt cache may fall back to the
  small model alone; the numbers below were taken warm.

## Measured (release build, Linux x86-64, 32 cores; the real models; `tests/real.rs` and `test/node-real-models.test.ts`)

Set-up from an earlier Hydor's cache (`~/.cache/hydor/suggest`, read only; `HF_ENDPOINT` pointed at a closed port so that a download could
not happen): 0.56 s; fifteen files hard-linked (no room used), and only `.complete`, `.used`, `used.json` and the host's own small files
written. llama.cpp (b12498) given by `GRAYLING_LLAMA_SERVER`.

| | Python engine (`real.json`, first 300) | Rust host, through the socket (protocol client) | Rust host, through the Node client |
|---|---|---|---|
| requests that differ in some field | – | 0 of 300 | 0 of 300 |
| p50 / p90, both models | 176 / 291 ms (engine only) | 186 / 314 ms (host: 194 / 309 ms) | 205 / 325 ms |

- Memory, loaded and used: host 182 MB own + 195 MB mapped files; llama-server 250 MB own + 782 MB mapped. At idle after unloading (6 s
  here, 10 minutes by default): host 35 MB own + 9 MB mapped, llama-server gone (it was 153 MB own before `malloc_trim`).
- Two clients at once, 60 requests each, one engine thread: no word differs, none dropped; p50 about 370 ms, p90 about 575 ms (twice one client's).
- `kill -9` of llama-server: a new one is up after 1.2 s, and 36 suggestions were answered meanwhile (the small model alone).
- Woken at the next request after the idle unload: 0.6 s.
- Program size, stripped: 10.55 MB = 10.06 MiB (16.9 MB unstripped; text 10.1 MB). By the symbols' own crate names (generic code is counted under `core`/`std`/`alloc`,
  about 1.9 MB): the host, engine, protocol, learning, fetch, typing and stores together 1.8 MB; the tokenizer with its regex engines 1.3 MB;
  TLS and HTTP for downloads (rustls, ring, ureq, webpki) 0.9 MB; tokio 0.25 MB; serde_json 0.2 MB. Under 20 MB without trying; the TLS stack
  is the one part that could go if downloads were done by a program of the system (they are not: docs/design.md, "Trust").
