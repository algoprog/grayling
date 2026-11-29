# Never twice: what was proved, what was found, what is open

The wish: one engine per person and computer, also when the standalone app and Hydor's desktop apps (or any other client) are used at the
same time. This round made it a test that runs on Linux, macOS and Windows (`.github/workflows/e2e-once.yml`) and fixed what it found.

## The tests

- `tools/e2e/once.mjs` (Node 22, no packages; `GRAYLING_FAKE=1`, a scratch `GRAYLING_HOME` and scratch XDG/`HOME` folders for everything it starts).
  Clients: the real desktop app (`--hidden`), `grayling/node` called as Hydor calls it (client `hydor`, with its claim), `grayling suggest`,
  `grayling try` (a terminal from `script`; macOS: Python's `pty`; Windows: none, left out with a notice), the Python `Client`, `grayling http`.
  The host's `llama-server` is a stand-in (a copy of the program named `llama-server`, started by the host as it starts the real one:
  `GRAYLING_LLAMA_SERVER` and `GRAYLING_GGUF` with `GRAYLING_FAKE`, docs/host.md). Processes are counted by program and arguments, never by a pid file.
  1. each client alone and in pairs, triples and all five at once, 20 rounds, in shuffled orders: exactly one `grayling serve`, the same pid
     in everyone's hello and `info`, one llama-server, every suggestion answered;
  2. three long-lived clients end in each of the six orders, clean and killed: the host stays while one is left, goes after its idle time, its llama-server with it;
  3. the host killed (SIGKILL / TerminateProcess) while all are connected: within 10 s exactly one new host and one llama-server, everyone connected
     again, the claims and the watch back, the old llama-server gone;
  4. versions (`GRAYLING_TEST_VERSION`): a newer client of each kind takes an older host over (one host afterwards), older clients use a newer host,
     two newer clients at once leave one host;
  5. the host killed with nobody to start it again: its llama-server goes with it;
  6. a second copy of the desktop app ends and the first one stays (Linux: its window is on the display).
- `tools/e2e/once-ibus.mjs` (+ `once-ibus.html`, image `tools/e2e/once.Dockerfile`): Firefox, IBus 1.5.29, a plain textarea and a `grayling/web` box
  (`grayling-box`) served with `grayling http` behind a small proxy; xdotool types; the page reports every composition (the input method's grey text is
  the browser's composition), its own grey text and every insertion. Plain box: the input method's grey text, Tab inserts once. `grayling/web` box: only the
  page's, Tab inserts once, at 160, 70, 25 and 8 ms between keys, the first letters before the page's first answer, the focus lost and back. A window of a
  program that claimed its boxes (WM_CLASS `hydor`): nothing from the input method.
- `tools/e2e/once-real.mjs` (this computer only): the real models (linked, never a symlink into live data), one scratch Hydor, the desktop app in a container, the command line.

## What was broken, and is fixed

1. **The Python `Client` and `grayling try` never connected again after the host was killed or replaced** (found by check 3). `grayling_protocol::Kept`
   keeps a client up (backoff 200 ms to 5 s); both use it. `try` is now a real client of the host also under `GRAYLING_FAKE` (`try --fake` is its own brain).
2. **A killed host left its `llama-server` running**, for ever when no client came back (check 5). Linux: `PR_SET_PDEATHSIG` (forked from a thread that lives as long as the process, since the kernel signals when the forking *thread* ends; tested 30 s on an idle runtime); Windows: a job object that
   ends it with the host; macOS (no equivalent): a small guard process, `grayling __llama-guard HOST LLAMA`, in a group of its own, that ends the llama-server
   when the host has gone and itself when the llama-server has (`procs.rs`; tested on Linux too, `tests/lifecycle.rs`).
3. **The input method and a page both showed their grey text, or the input method's stale word was put in by Tab.** The input method asks at the key, the page's
   box 30 ms later, so the host's `elsewhere` rule (the desktop app's request is refused when another client asked the same text first) came too late: both showed, and
   once the input method had a composition the page stopped asking (a composition holds a `grayling/web` box back). With the old host: at 160 ms between keys both showed
   for a moment, at 70 ms the input method's showed and the page's did not, at 8 ms the input method's stale `stion` was put after `ques` (`quesstion`).
   Now (service.rs `elsewhere`): while a box of another client (not `desktop`, not `cli`) is in use (it asked, or got the focus with `warm`, in the last 5 s), a `desktop`
   request waits up to 120 ms for that client's request about the same text; a match is `elsewhere` and the input method leaves the box until the focus moves. The match is by
   the last 40 characters, tolerant of the input method hearing of the text up to six letters behind (or ahead of) the page, and short texts count when they are the same
   (the first letters of a box; they were left out below eight characters). Timings: `elsewhere_wait`, `box_active`.
4. The Node client asked the first `whoami` of the PATH for the Windows SID; in a Git Bash that is Git's `whoami`, which takes other arguments, so it failed. It uses `%SystemRoot%\System32\whoami.exe`.
5. `grayling try` on macOS: `script` refuses a socket for stdin (what Node gives a child); the test uses Python's `pty`.

## Results

GitHub, branch `once`, commit a652d54, run 46281842101 (`e2e-once`, all four jobs green; checks 1–6 as numbered above; 20 rounds of check 1 = 60 runs each):

| | desktop | python | try | result |
|---|---|---|---|---|
| ubuntu-24.04 | yes | yes | yes | 6 passed, 0 failed, 0 skipped, 199 s |
| macos-15 (arm64) | yes | yes | yes (Python pty) | 6 passed, 0 failed, 0 skipped, 241 s |
| windows-2025 | yes | yes | no (no pty) | 6 passed, 0 failed, 1 skipped (`try`), 1861 s |
| ubuntu-24.04, Firefox + IBus (`once-ibus.mjs`) | | | | 19 passed, 0 failed |

Earlier runs of the same branch found what is listed above (the Windows SID, the macOS llama-server, `try` on macOS, a Windows tree kill that took the host with its client).
With the real models (once-real.mjs, this computer, PSS in MB): the engine alone (host + llama-server) 342 + 998; with Hydor, the desktop app (in a container) and the command line
against it: still one `grayling serve` (the same pid) and one `llama-server` (the same pid), 344 + 1000; Hydor's node server adds 162, the desktop app 138. A second engine would have added about 1340.

## Open questions / things I did not do

- **Fixed by the input method, see docs/notes-linux.md ("No stale word"):** a burst of keys faster than ~10 ms apart (more than 100 a second)**: with the old host the input method showed `stion` for `que` after `ques` was typed, in a plain box too,
  and Tab put it in (`quesstion`): the input method's view of the text (`SetSurroundingText`) is behind the box and an answer is shown on it. The new wait hides it in a box that is
  a page's, and in a plain box nothing showed at 8 ms in my runs, but the cause is in the loop (`crates/grayling-app/src/run.rs`, which others are changing, so I left it): an answer
  should be dropped when a key was pressed after the request, and Tab should not commit a word made for other text.
- **Fixed (docs/notes-linux.md): `elsewhere` now holds per box, not per input context** (a text with nothing of the box's beginning is another box). It was sticky per input context. A browser has one context for every box of a page, so a plain `<textarea>` next to a `grayling/web` box gets no grey text from the
  input method until the window loses the focus. Acceptable? The other way (the page not asking while the input method shows) costs the page its suggestions.
- The cost: while a page's or Hydor's box was in use in the last 5 s, the input method's suggestion in any other program comes up to 120 ms later. `elsewhere_wait=0` turns it off.
- The input method knows a program only by its GTK client name (`gtk3-im:firefox`), never by WM_CLASS. The WM_CLASS `hydor` check passes because Firefox started with `--name hydor` is
  `gtk3-im:hydor`, and the claim has `exe: Hydor`. Hydor's own desktop window may name itself differently (Electron/Chromium's own IBus client); I did not test that.
- `grayling http` is connected to the host only for a minute after a request; a box that has not asked or got a `warm` in 5 s is not known to the host, and the first key after that is not delayed.
- `.github/workflows/e2e-once.yml` starts on pushes to `once` (so that it could run before it was on `main`): take that branch out of its `on.push.branches` after the merge.
- Windows: `grayling try` is not tested (no pseudo terminal); the desktop app's `--hidden` start on Windows is slow (WebView2).
- The Rust `Client::reconnect()` is now used by Python and `try`; `grayling http` still connects per request, as designed.
