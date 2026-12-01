# Notes: one engine per person and computer, and one suggestion per box

For maintainers. The promise (docs/design.md, "One engine per person and computer", "Shown once"): the standalone app, Hydor's desktop apps,
the command line and any other client use one engine host, also when they run at the same time, and a text box shows one suggestion, not
two. This file keeps how that is tested, what the tests found that the code now depends on, and what is not covered.

## How it is tested

The workflow `.github/workflows/e2e-once.yml` runs on Linux (ubuntu-24.04), macOS (macos-15, arm64) and Windows (windows-2025), and a second
Linux job with Firefox and IBus.

- **`tools/e2e/once.mjs`** (Node 22, no packages; `GRAYLING_FAKE=1`, a scratch `GRAYLING_HOME` and scratch XDG/`HOME` folders for everything
  it starts). Clients: the real desktop app (`--hidden`), `grayling/node` called as Hydor calls it (client `hydor`, with its claim),
  `grayling suggest`, `grayling try` (a terminal from `script`; macOS: Python's `pty`, because `script` refuses a socket for stdin; Windows:
  none, left out with a notice), the Python `Client`, `grayling http`. The host's `llama-server` is a stand-in (a copy of the program named
  `llama-server`, started as the real one is: `GRAYLING_LLAMA_SERVER` and `GRAYLING_GGUF` with `GRAYLING_FAKE`, docs/host.md). Processes are
  counted by program and arguments, never by a pid file.
  1. each client alone and in pairs, triples and all five at once, 20 rounds, in shuffled orders: exactly one `grayling serve`, the same pid
     in everyone's hello and `info`, one llama-server, every suggestion answered;
  2. three long-lived clients end in each of the six orders, clean and killed: the host stays while one is left, goes after its idle time,
     and its llama-server with it;
  3. the host killed (SIGKILL / TerminateProcess) while all are connected: within 10 s exactly one new host and one llama-server, everyone
     connected again, the claims and the watch back, the old llama-server gone;
  4. versions (`GRAYLING_TEST_VERSION`): a newer client of each kind takes an older host over (one host afterwards), older clients use a
     newer host, two newer clients at once leave one host;
  5. the host killed with nobody to start it again: its llama-server goes with it;
  6. a second copy of the desktop app ends and the first stays (Linux: its window is on the display).
- **`tools/e2e/once-ibus.mjs`** (with `once-ibus.html`, image `tools/e2e/once.Dockerfile`; `--browser firefox|google-chrome|electron`): a
  real browser, IBus, a plain textarea and a `grayling/web` box served with `grayling http` behind a small proxy; xdotool types; the page
  reports every composition (the input method's grey text is the browser's composition), its own grey text and every insertion. Plain box:
  the input method's grey text, Tab inserts once (with the space after the word, which a comma typed next takes back; in a blind box (Chromium, Electron) there is none, and in a `grayling/web` box the page's own code adds it). `grayling/web` box: only the page's, Tab inserts once, at 160, 70, 25 and 8 ms between
  keys, with the first letters typed before the page's first answer, and with the focus lost and back. A window of a program that claimed
  its boxes (WM_CLASS `hydor`): nothing from the input method.
- **`tools/e2e/once-real.mjs`** needs the real models and runs on a developer's computer only: one scratch Hydor, the desktop app in a
  container, the command line.

## What was learned

- **A client that is killed or replaced must connect again.** The Python `Client` and `grayling try` once never did;
  `grayling_protocol::Kept` keeps a client up (backoff 200 ms to 5 s) and both use it. `grayling http` connects per request by design.
- **A killed host must not leave its `llama-server` running**, for ever when no client comes back. Linux: `PR_SET_PDEATHSIG`, forked from a
  thread that lives as long as the process (the kernel signals when the forking *thread* ends; tested for 30 s on an idle runtime). Windows:
  a job object that ends it with the host. macOS has no equivalent: a guard process, `grayling __llama-guard HOST LLAMA`, in a group of its
  own, ends the llama-server when the host has gone and itself when the llama-server has (`procs.rs`, tested on Linux too,
  `tests/lifecycle.rs`).
- **Killing a client's process tree on Windows takes detached children too**, the host a client started among them: the test kills only the
  client when it means to leave the host.
- **Clients of one person whose environments differ computed different sockets (Linux).** A host that Hydor's server (a systemd service, no
  `XDG_RUNTIME_DIR`) started listened on `<data>/run/engine.sock`; a Node client started from a terminal (`XDG_RUNTIME_DIR=/run/user/1000`)
  looked for `/run/user/1000/grayling/engine.sock`, found nothing, started a host that ended at once on the lock (as designed), and failed
  after 15 s with "connect ENOENT /run/user/1000/…". Nothing ran twice, but that client never got a suggestion; the desktop app in a session
  beside a host that a service started had the same. Every other check here set `GRAYLING_HOME`, which fixes the data folder and the
  socket together and so hid it; the tests that show it take the data folder from `HOME`
  (`crates/grayling-host/tests/environments.rs`, `packages/grayling/test/node-environments.test.ts`, check 7 of `once.mjs`). Now a client
  whose socket does not answer reads `<data>/engine.json`, where the host says where it listens, and goes there (docs/protocol.md, "Where a
  client looks"); it starts a host only when nothing answers at either.
- **The Node client asked the first `whoami` of the PATH for the Windows SID**; in a Git Bash that is Git's `whoami`, which takes other
  arguments. It uses `%SystemRoot%\System32\whoami.exe`.
- **The input method and a page both showed grey text, or the input method's stale word was put in by Tab.** The input method asks at the
  key, a page's box 30 ms later, so the host's `elsewhere` rule (a `desktop` request is refused when another client asked the same text
  first) came too late, and once the input method had a composition the page stopped asking (a composition holds a `grayling/web` box back).
  Without a wait, at 160 ms between keys both showed for a moment, at 70 ms the input method's showed and the page's did not, at 8 ms the
  input method's stale `stion` was put after `ques`. Now (service.rs `elsewhere`): while a box of another client (not `desktop`, not `cli`)
  is in use (it asked, or got the focus with `warm`, in the last 5 s: `box_active`), a `desktop` request waits up to 120 ms
  (`elsewhere_wait`) for that client's request about the same text; a match is `elsewhere` and the input method leaves the box until the
  focus moves. The match is by the last 40 characters, tolerant of the input method hearing of the text up to six letters behind (or ahead
  of) the page; short texts count when they are the same. `elsewhere` holds per box, not per input context (a browser has one context for
  every box of a page; docs/notes-linux.md).

## What was measured

CI, November 2026, 20 rounds of check 1 (60 runs each): all six checks pass on ubuntu-24.04 (about 3 minutes), macos-15 arm64 (about 4
minutes) and windows-2025 (about 31 minutes; `grayling try` skipped, no pseudo-terminal). The Firefox and IBus job (IBus 1.5.29) passes 19
scenarios.

With the real models (`once-real.mjs`, one Linux computer, PSS in MB): the engine alone (host + llama-server) 342 + 998; with Hydor, the
desktop app (in a container) and the command line against it, still one `grayling serve` and one `llama-server` (the same pids), 344 + 1000.
Hydor's node server adds 162 and the desktop app 138. A second engine would have added about 1,340.

## Known limits and open questions

- The input method knows a program only by its GTK client name (`gtk3-im:firefox`), never by WM_CLASS. The WM_CLASS `hydor` check passes
  because Firefox started with `--name hydor` is `gtk3-im:hydor`, and the claim has `exe: Hydor`. Hydor's own desktop window may name itself
  differently (Electron's IBus client); not tested.
- `grayling http` is connected to the host only for a minute after a request; a box that has not asked or got a `warm` in 5 s is not known
  to the host, and its first key is not delayed.
- Windows: `grayling try` is not tested (no pseudo-terminal); the desktop app's `--hidden` start is slow (WebView2).
- A burst of keys faster than about 10 ms apart: the input method's view of the text is behind the box. docs/notes-linux.md ("No stale
  word") says what the input method does about it.
