# The engine host (crates/grayling-host)

The `grayling` program. A port of Hydor's `server/suggest/*.ts` (service, setup, train, gpu, llm, procs, fit, usage, kept, settings),
which stays the reference for how things behave: the limits, the waiting times, the texts of the states. What differs: it is a
process of its own for all clients (protocol.md), the small model runs inside it (no Python worker), and everything from the network
comes through a child process, `grayling fetch`, so that the host itself opens nothing but loopback addresses.

| Module | What |
|---|---|
| `paths.rs` (grayling-protocol) | folders, the socket |
| `messages.rs`, `client.rs` (grayling-protocol) | the types of protocol.md; a client: `connect_or_start` (starts the host in a session of its own: it does not end with the client's terminal) |
| `lock.rs`, `ipc.rs`, `conn.rs` | the lock, the socket, the connections (tokio) |
| `service.rs` | the state: wanted or not, set up or not, retries, the status, who is connected, ending when idle |
| `worker.rs` | the engine's thread: loading, the queue (one at a time, the newest of each tab), cancelling, unloading after 10 idle minutes |
| `real.rs` | the brain: `grayling::Engine` behind the `Brain` trait (cargo feature `engine`, on by default) |
| `llama.rs` | llama-server: start, health, idle stop, restart |
| `store.rs` | the `Store` over `grayling-store` (settings, counts and judged guesses of each client, kept words, the day it was first used), behind one mutex; the thresholds fitted to a client, kept until what was judged changes |
| `setup.rs` | the `Setup` over `grayling-fetch` (what is downloaded: sizes and SHA-256 are in its `pins.rs`; the child `grayling fetch` does the network; `uv` makes the Python for learning), and `Pythons` for learning |
| `learn.rs` | `grayling-learn` behind the `Learn` seam: its process ids kept in the host's `Procs`, its request clock moved by every suggestion and warm |
| `adopt.rs` | what an earlier Hydor kept (protocol.md, "Bringing things in") |
| `fake.rs` | `GRAYLING_FAKE=1`: a brain and a set-up for tests of whatever talks to the host (below) |
| `parts.rs` | `Parts::standard(paths)`: the real parts, or the fake ones |
| `procs.rs`, `memory.rs`, `log.rs` | processes left behind, memory, `host.log` |
| `cli.rs`, `tryit.rs`, `http.rs` | `grayling status`, `stop`, `suggest`, `setup`, `settings`, `learn`, `keep`, `uninstall-data`; `try` (a text box in the terminal); `http` (a local HTTP API: docs/http-api.md) |

## How the parts are joined

`Parts::standard(paths)` (parts.rs) is what the program runs on; every part is behind a trait of `seams.rs`, so a test can put a fake in
the place of any one of them (`testing.rs` has them).

| Trait | Real | Notes |
|---|---|---|
| `Brain` (worker.rs): `load`, `set_llm`, `set_llm_adapter`, `suggest`, `correct`, `session`, `unload` | `real.rs` (`grayling::Engine`) | the word list `words.bin` beside the release is given to the engine (`Engine::load_word_list`) and every request that is not inside a text asks for it (`words`, unless the request says `false`); a list that cannot be read is left out; calibrations for the pinned release (`pins::calibration()` and `calibration_marg()`, word confidence `marg`); none for a folder of one's own (`GRAYLING_MODEL_DIR`: `greedy`); fix on; llama-server's client times out after 2 s (a correction has 20 s and its own connection); the gate and `vocab.bin` of the sentence-correction release are read at every load (`LoadSpec.correct`; unreadable: no correction, the reason in the log) and `LoadSpec.llm_adapter` says the server has the adapter, so every request carries the adapter's scale; `Engine::load` replaces the language model, so every load gives it the one that runs; the memory goes back to the system at unload |
| `Setup` | `setup.rs` | `ready()` is the small model whole in the cache (or `GRAYLING_MODEL_DIR`), with the personal model of `<data>/personal` and what it is learnt from (`base`); `prepare` runs the child (`Prepare::Words` fetches the word list: a help, not a need: the model is whole without it, a failure is only logged; `Prepare::Correct` fetches the sentence-correction adapter, gate and word list the same way, before the language model starts with them (the adapter is passed as `--lora … --lora-init-without-apply -np 2 -c 4096`; when the server does not start with it, it is started again without), tried again after 30 minutes; an install that has the model gets it once the engine is up and is tried again after 30 minutes, and the engine then loads again, `load_key` naming the file); the waiting text says what will be downloaded (computed from the pins and what is there: about 1.1 GB, or about 0.3 GB without the language model: off, no llama.cpp for this system, or a computer under 8 GB with `auto`) |
| `Store` | `store.rs` | the judged guesses are kept under `<published or personal>:<release revision or "local">:<SCORE_VERSION>`; the thresholds fitted for a client are those of the key in use, held to the release's own table plus the app's points |
| `Learn` | `learn.rs` | `grayling-learn`'s `Learner`; `Learn::attach_procs` (the service's `Procs`) and `Learn::requested` (a request or a warm: the person is typing) are how the host tells it |
| `Adopter` | `adopt.rs` | once each, only where the host has none: models and the personal model and llama.cpp first (linked or copied, never moved), then the counts, then the Python environments in the background (moved, real folders only); every copy is made whole beside its place and renamed in; `<data>/adopted.json` says what was brought in |
| `MemoryProbe` | `memory::System` | |

Rules: no text a person typed is ever logged or written, but for the learning files, which are private and deleted. `host.log` holds
starts, stops and errors (256 KB, one older). Python and uv are fetched by the host (`uv venv --managed-python`), never looked for on
the computer. Environment for tests: `GRAYLING_HOME`, `GRAYLING=off`, `GRAYLING_FAKE=1`, `GRAYLING_MODEL_DIR`, `GRAYLING_GGUF`, `GRAYLING_LLAMA_SERVER`,
`GRAYLING_CORRECT_DIR`, `GRAYLING_PYTHON`, `GRAYLING_GPUS`, `GRAYLING_NVIDIA_SMI`, `HF_ENDPOINT` (the setting `mirror` wins over it).
A transfer that fails for a reason that passes (cut off, no connection, a stall, HTTP 408, 429 or 5xx) is tried five more times inside
the child, 2, 5, 15, 30 and 60 s apart, from where the part ends (`GRAYLING_RETRY_MS`, for tests, gives other waits). A file at the
language model's place that was never checked is checked once before it is used.

## The fake brain (`GRAYLING_FAKE=1`)

For end-to-end tests of whatever talks to the host (the Node client, a page with a text box, an app): no models, no set-up (the status
is `ready` at once, the language model `off` with the reason), no learning (`learn` is refused). Everything else is the real host: the
protocol, the queue, the stores (in `GRAYLING_HOME`), settings, counts, kept words, adopting. The answers are deterministic:

- the word being typed is completed by the **longest word of a list that begins with the letters typed**, at least 3 letters (about 60
  common English words, and a few Spanish, French, German and Greek ones, each with its language);
- a **next word** follows some (`thank` → ` you`, `looking` → ` forward`, `good` → ` morning`…): as `next` when the word is being
  completed or is whole, as the word itself when the text ends with a space after it;
- with `fix`, a dozen misspellings are fixed, the word at the caret or the one just before it (`definately`, `recieve`, `teh`,
  `seperate`, `occured`, `untill`, `tommorow`, `wich`, `adress`, `goverment`, `beleive`, `accomodate`), a capital letter kept;
- a word with letters after the caret is left alone (unless `apart`);
- `correct` (whole sentences, docs/protocol.md) answers from the same lists: the dozen misspellings fixed in the sentence (kind
  `slip_nonword`), a lone `i` made `I` and a first letter made a capital (kind `case`); with `mode: "improve"` also `very good` → `great`,
  `a lot of` → `many`, `really big` → `huge`, `kind of` → `somewhat` (kind `other`; a phrase that overlaps a fix is left). A sentence
  with none of these has no edits (`nothing to fix`). It needs no language model and no adapter: it answers whatever `status.llm` says.

For tests of the language model's process as well (the engine host never runs twice, nor its llama-server): with `GRAYLING_LLAMA_SERVER` and
`GRAYLING_GGUF` both set to files, the status says the language model is on and the host starts the program named `llama-server` as it
would start llama-server (`--port`, health): a copy of the `grayling` program under that name answers `{"status":"ok"}` on the port and
does nothing else (`fake.rs`, `cli.rs`). tools/e2e/once.mjs counts these.

The first request starts the load (answered `starting`, as ever); `grayling setup` says there is nothing to set up.

## The command line

`grayling help` lists them; each takes `--help`. Exit codes: 0 done, 1 it did not work (no host, the host refused, nothing to show, a
download failed), 2 not understood, 3 `serve --or-fail` found another host.

| Command | |
|---|---|
| `serve [--idle-exit S] [--or-fail]` | the host (clients start it themselves) |
| `status [--json]` | state, whether it is set up, the models, the memory of the host and of llama-server (own and mapped), who is connected, learning |
| `suggest TEXT [--after T] [--json]` | the rest of the word; starts a host |
| `retry` | try a failed download or start again now (`retry` of the protocol); starts a host |
| `setup [--small-only]` | downloads now (links what an earlier Hydor left), with a progress line; it needs no host |
| `settings [NAME VALUE] [--json]`, `learn now\|pause\|stop\|forget\|status`, `keep WORD`, `forget-kept` | what the protocol has |
| `try [--fake]` | a one-line text box in the terminal driven by `grayling-typing`'s `Suggester` |
| `http [--port 4774] [--token T\|--no-token] [--origin URL]` | docs/http-api.md |
| `uninstall-data [--yes]` | stops the host, removes the data and the cache (only a folder that looks like Grayling's) |
| `info`, `stop`, `version` | |
| `fetch` (hidden) | the child of the host's downloads: a plan on stdin, progress on stdout |

## Choices

- A change of the language model's address is `Brain::set_llm` (cheap), not a full `load`; a new personal model or other threads load again.
- `grayling stop --wait` comes back only when the host's process has ended (up to 10 s; exit code 1 when it has not). On Windows `--folder` then ends, as a last resort, the programs whose
  file is in the folder of `grayling` itself (found with `CreateToolhelp32Snapshot` and `QueryFullProcessImageNameW`, ended with `TerminateProcess`; never itself, never the
  uninstaller, never a program of the same name in another folder): the installer's hooks call it, so that the folder can be replaced or removed.
- `grayling status`, `info` and `stop` only connect; `suggest` starts a host. A new host answers `starting` until loaded; `suggest` asks again.
- `set` refuses settings it does not know (a misspelling must not look kept); `usage` refuses counts it does not know (as server/suggest/usage.ts).
- `watch` with `claims` sends the claims of everyone at once; `texts` events go to every connection that sent `provide`, watching or not.
- The pipe's name hashes the SID, a line feed and the data folder. A client given paths that the environment would not give starts its program
  with `GRAYLING_HOME` set to them.
- `grayling serve` ignores SIGHUP (a host started by hand in a terminal survives it closing), and a client starts it in a session of its own
  (`setsid`; Windows: detached, no console window).
- The llama-server ends with the host, however the host ends. Linux asks the kernel to kill it with its parent (`PR_SET_PDEATHSIG`; the kernel
  sends that when the *thread* that forked ends, so it is forked by a thread of its own that lives as long as the process: `spawn_with_host`,
  tested for 30 s on an idle runtime). Windows puts it in a job that ends it when the host's last handle closes. macOS has neither (and
  llama-server has no parent-pipe or idle-exit option): a guard process, `grayling __llama-guard HOST LLAMA` (a group of its own, so that it
  stays when the host is killed), ends it when the host has gone and itself when it has; a host that comes back also ends what is left (`pids.json`).
- `grayling try` is a client of the host like any other (a command line `cli`; it connects again by itself when the host is replaced or
  killed, as the Python client does: `grayling_protocol::Kept`); `try --fake` is its own small brain.
- Tests only: `GRAYLING_TEST_VERSION` replaces the version in hello; `GRAYLING_TEST_TIMINGS=name=ms,…` shortens the waits (`timings` in service.rs; among them `elsewhere_wait` (120 ms) and `box_active` (5 s) of the input method's wait for a box in use).

## Tests

`cargo test -p grayling-host` (a host on a thread of its own with fakes; the program itself with `GRAYLING_FAKE`). With the real models,
not in the normal run: `tests/real.rs` (its header says how: `GRAYLING_REAL_HOME`, a scratch folder, `GRAYLING_REAL_JSON`, `GRAYLING_LLAMA_SERVER`; what it measured is in [notes-host.md](notes-host.md)). Clients of the host are tested together in [notes-once.md](notes-once.md).
The Node client against the program: `GRAYLING_TEST_PROGRAM=<program> npm test` in packages/grayling.
