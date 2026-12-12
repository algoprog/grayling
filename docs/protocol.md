# The protocol between a client and the engine host

Newline-delimited JSON (UTF-8, at most 8 MB a line) over a local socket. A client sends requests, `{"id", "op", …}`, with an id of
its own (a number or a string); each gets one answer with that id, in any order: `{"id", …}`, or `{"id", "error": {"code",
"message"}}`. The host also sends events, `{"event", …}`, to clients that asked for them. Unknown fields are ignored on both sides,
unknown ops get the error `op`. Names are in snake_case. Times are milliseconds since 1970.

## Where

| System | Socket |
|---|---|
| Linux | `$XDG_RUNTIME_DIR/grayling/engine.sock`, else `<data>/run/engine.sock` |
| macOS | `<data>/run/engine.sock` |
| Windows | `\\.\pipe\grayling-<first 16 hex digits of SHA-256 of the user's SID and the data folder>` |

`<data>` is `GRAYLING_HOME`, else `$XDG_DATA_HOME/grayling` (`~/.local/share/grayling`), `~/Library/Application Support/Grayling`,
`%USERPROFILE%\.grayling` (not `%LOCALAPPDATA%`: a packaged Store app's writes under AppData are redirected into its package, so the Store copy and every
other client would have two data folders and two engines; and the setup program installs to `%LOCALAPPDATA%\Grayling`). With `GRAYLING_HOME` set the socket is `<data>/run/engine.sock` on every Unix, and the cache is
`<data>/cache`. A Unix socket path over 100 bytes is replaced by `/tmp/grayling-<uid>-<first 12 hex digits of SHA-256 of the data
folder>/engine.sock` (the folder 0700, refused when it is not the person's). The host writes `<data>/engine.json`
`{"pid", "engine", "protocol", "socket"}` once it listens, and removes it when it ends.

**Where a client looks.** First at the socket the rules above give it. Two clients of one person and one data folder can get different
ones: on Linux `XDG_RUNTIME_DIR` is set in a terminal and not in a service, so a host that a service started listens in `<data>/run` and a
client of the terminal computes `$XDG_RUNTIME_DIR/grayling`. So when that socket does not answer, before it starts a host and again while
it waits for one it started (that one may have ended on the lock), a client reads `engine.json` and, when its `socket` is another than
the computed one, connects there and says hello as on any socket. What `engine.json` names is used only when it is an absolute path to
a socket file that is the person's own (Unix), or the name of one of Grayling's pipes (`\\.\pipe\grayling-` and 16 hex digits,
Windows); a file that is damaged or names anything else is ignored, as one that names a socket nothing answers on. A client starts a host only when
nothing answers at either.

The host holds an exclusive lock on `<data>/engine.lock` for as long as it lives. A `grayling serve` that does not get the lock
ends at once with exit code 0 (3 when it was asked to say so: `--or-fail`). Holding the lock, it removes a socket file that was
left over and binds.

A client connects; when that fails it starts `grayling serve` (detached, in its own process group or session, stdio to null, its
environment only what it needs) and tries again every 50 ms for 15 s.

## hello

First on every connection (anything else before it is refused and the connection closed):

`{"id": 1, "op": "hello", "protocol": 1, "client": "hydor", "instance": "", "version": "0.124.0", "engine": "0.1.0"}`
→ `{"id": 1, "protocol": 1, "engine": "0.1.0", "pid": 4711}`

`client`: who it is (`hydor`, `desktop`, `cli`, or a name of one's own: letters, digits, `.`, `_`, `-`, at most 40). `instance`:
tells two copies of one client apart (empty for one). `version`: the client's own. `engine`: the version of the `grayling` program
it would start. A protocol the host does not speak is the error `protocol`, with `"protocols": [1]` beside it.

A client that brought a newer program than the host's (by the version numbers) sends `{"id", "op": "replace", "engine": "0.2.0"}`.
The host answers `{"id", "ok": true}`, stops taking requests (the error `replaced`), finishes what it is decoding, stops its
processes (a learning run saves its place), lets go of the lock and ends, within 5 s. Every client then connects again as above; the
one that asked starts its own program. A host that was started less than 10 s ago refuses (`busy`), so two clients cannot play
ping-pong.

**Where a client starts the program from (Windows).** A running program locks its file, and a host may be kept alive by another client. A client
therefore does not start the `grayling.exe` of a package folder (`node_modules`, a wheel, the app's install folder when it can be updated): it
starts a copy at `<data>\bin\<version>\grayling.exe` (made with a temporary file and a rename; one whose size and SHA-256 are the same is used as it
is, and one that runs and is the same is fine), and removes the folders of older versions there that nothing holds. The Node client does this
(`startableProgram`; `findProgram()` still says where the package's own program is). The setup program's own host runs from its install folder and is
stopped by the installer's hooks (`grayling.exe stop`) before the files are replaced or removed.

## Suggestions

- `retry` → the state. Try again now: the host forgets the failures it is waiting out (set-up's, the language model's download and
  start, the engine's crashes) and starts what is missing at once; a download goes on from the part that is there. By itself the host
  tries again after 10 minutes, then twice as long after each failure in a row (a day at most).
- `warm` → the state. A text box got the focus: what is set up is loaded. The first `warm` or `suggest` ever starts the set-up
  (about 1.1 GB of downloads, 0.3 GB without the language model).
- `suggest`: the fields of `Request` (crates/grayling/src/api.rs), and `"tab"` (a text box or browser tab: a newer request of the
  tab drops the one before). The host adds `theta`, fitted for this client, and gives the client's sessions names of their own. It also
  finishes the word from its word list (docs/suggestions.md, "Finishing the word from a word list") when it has one and the request is not
  inside a text; `"words": false` leaves that out for a request (the engine's own `words` holds the settings, and is not a field here).
  → `Answer`, or `{"id", "none": "<why>"}`: `starting` (loading or setting up: it starts now), `dropped` (a newer request of the
  tab, a cancel, or it waited 2 s), `memory`, `failed`, `off` (`GRAYLING=off`), `elsewhere` (to `desktop` only: another client asked
  about the same text in the last 2 s: the last 40 characters before the caret are the same, or one is the other with up to six letters
  more, as an input method hears of a box a key behind it; a short text has to be the same). The input method asks at the key and a page's
  box 30 ms later, so while a box of another client (not `desktop`, not `cli`) is in use (it asked, or got the focus with `warm`, in the
  last 5 s), the `desktop` request waits up to 120 ms for that client's request about the same text: the box is the page's before the input
  method has shown anything in it (the first letters of a box too). A box that was answered `elsewhere` is left alone until the focus moves.
  A request may carry `"partial": true` (omitted when false; an older host ignores it): the text is only what the client could put
  together from the keys since it began (an input method in a program that tells it no text), not the start of the box. The host then
  also answers `elsewhere` when the other client's text *ends with* it (at least 3 letters, or the same tab within 1 s), and the client
  asks for no fix of a word typed wrong and keeps no sentence that does not begin after a sentence mark.
- `cancel` `{"target": <id>}` → `{"id", "ok": true}`.
- `session` `{"session", "texts": [..], "own"?: [..]}` → `{"id", "ok": true}`.

## Whole sentences (a preview)

`correct`: the sentence the person has just finished, fixed or improved by the language model with its sentence-correction adapter
(docs/suggestions.md, "Whole sentences"). It needs the language model (a computer with 8 GB or more, `llm` not `off`).

```
{"id", "op": "correct", "text": "i went to teh store yesterday.", "mode": "fix", "before"?: "…", "lang"?: "en", "tab"?: "box-1"}
→ {"id", "text": "I went to the store yesterday.",
   "edits": [{"start": 0, "end": 1, "replacement": "I", "kind": "case"}, {"start": 10, "end": 13, "replacement": "the", "kind": "slip_nonword"}],
   "ms": {"total": 612.0, "llm": 598.0, "slm": 0.0}}
or {"id", "none": "<why>"}
```

- `text` (at most 400 characters; more is the error `bad`): the sentence, from the previous sentence's end or the start of the box.
  `before`: the text before it, as context (accepted, not used yet). `lang`: the sentence's language when the client knows it (`en`, `el`,
  `de-AT`; the part before the first `-` or `_`); a language the adapter was not trained on is answered `nothing to fix`, and without
  it any language is tried. `tab`: as for `suggest`, a newer `correct` or `suggest` of the box drops the one before (`dropped`).
- `mode`: `fix` (the default) corrects every mistake with the fewest changes, and **a change is kept only when the model is sure of it and
  no part of the sentence is left half fixed** (the sentence gate, at the 5 % setting: the whole answer, the sure changes when nothing held
  back depends on them, or nothing); `improve` is a clearer, more natural rewrite, on request only, with no per-change gate (it is
  checked as a whole: same language, a length within reason, else `nothing to fix`).
- The answer's `text` is the sentence with the shown edits applied (`fix`) or the rewrite (`improve`).
- **`edits` are for the request's `text`** (not the answer's): `start`/`end` count **characters** (Unicode scalar values, not bytes, not
  UTF-16 units) of the request's `text`, `end` excluded; `replacement` is what takes their place (empty: deleted; `start == end`: inserted).
  They are in order and never overlap, and applying them to the request's `text` gives the answer's `text` exactly. To place an edit in
  the answer's text, add what the edits before it changed in length: `start + Σ(len(replacement) − (end − start))` over them. `kind`:
  `case`, `punct`, `slip_nonword`, `slip_word`, `word_ins`, `word_del` or `other` (in `improve` every one is a word-level change of the
  rewrite). A client that marks the changed words in the box marks `start..end` of the text it sent.
- `none`: `off` (`GRAYLING=off`), `no language model` (it does not run: off, too little memory, still not downloaded, or the adapter
  is not there), `nothing to fix` (the sentence stays as it is, or empty, or a language the model does not know), `busy` (corrections
  give way to suggestions: a suggestion of another box came while it decoded, or it waited 2 s behind them; ask again after the next
  sentence), and as for `suggest` `starting`, `dropped`, `memory`, `failed`.
- A correction (about 0.6 s) never delays a suggestion: in the engine's queue suggestions go first, a decoding correction is stopped when
  a suggestion comes, and one that waits more than 2 s is `busy`. `cancel` `{"target": <id>}` works as for `suggest`.
- `status.correct` (`{state, detail?}` as `llm`): `ready` when a correction can be answered now.

## The state

- `state` → `{"id", "settings", "status"}`.
- `set` `{"settings": {…part…}}` → the state. Every field is checked; a bad one is the error `bad` and changes nothing.
- `watch` `{"events": ["state", "claims", "texts"]}` → `{"id", "ok": true}`; replaces what was watched. `{"event": "state",
  "settings", "status"}` comes at most every 150 ms while something changes.

`settings` (shared by every client, in `<data>/settings.json`, only what differs from the default): `llm` `auto`|`on`|`off` (auto),
`quant` `q8`|`q4` (q8), `threads` 0–32 (0), `personalise` (true), `schedule` `nightly`|`weekly`|`manual` (nightly), `user_weight`
1–16 (4), `train_threads` 0–64 (0), `train_gpu` (true), `mirror` (empty): where downloads come from, empty or an `https://` address of
at most 200 characters without spaces (a mirror of huggingface.co; it wins over the `HF_ENDPOINT` variable). Every downloaded file is
checked against its pinned size and SHA-256, so a mirror cannot change what is run. The next download uses it, and a change tries a
failed one again at once.

`status`:
```
state        "waiting" (never used: nothing downloaded yet) | "setting-up" | "starting" | "ready" | "failed" | "off" (GRAYLING=off)
detail       text: progress, or why. A progress text is, for instance: "Downloading the small model: {a} of {b} MB", "Downloading the language model: {a} of {b} MB", "Downloading llama.cpp: {a} of {b} MB", "Checking …", "Unpacking …", "Looking for …", "Getting ready"
setup        {what: "small"|"llm"|"llama", done, total}: while something is downloaded, the bytes of that download (the numbers beside the text; `done` ≤ `total`); else absent
memory       {host_mb, llm_mb}: resident memory of the host and of llama-server (0 when it does not run), MB, looked at most every 5 s while someone watches
llm          {state: "off"|"starting"|"ready"|"memory"|"failed", detail?, free_mb?, total_mb?, need_mb?}
model        {kind: "base"|"personal", trained_at?, tokens?, languages?}
training     {state: "idle"|"waiting"|"running"|"paused"|"failed", progress?: {done, total}, started_at?, last_at?, next?, detail?, device?: {kind: "cpu"|"cuda"|"mps", name?}, no_gpu?}
stats        {requests, p50_ms?, p90_ms?}
usage        this client's: {since, total, today, week, month, year} (each with the counts of api "usage"): total since `since` (ms); today the local day; week, month and year the last 7, 30 and 365 local days, today included. A host older than the one that added `month` and `year` leaves them out: read them as no counts
thresholds   this client's: {judged, needed, fitted}
kept         how many words are kept as typed
engine       the version
```

## Counts, judged guesses, kept words (never any text but the kept words)

- `usage` `{"counts": {…}, "judged"?: {plan: {"right": [40], "total": [40]}}}` → `{"id", "usage", "thresholds"}`. Counts (whole
  numbers, 0–5000 each): `shown taken typed_through wrong saved typed_chars mid_shown mid_taken mid_through mid_wrong mid_saved
  fix_shown fix_taken fix_kept`. Kept per client and instance, as totals and one bucket for each of the last 366 local days.
- `usage.reset` → the state.
- `keep` `{"word"}` → `{"id", "kept"}`: never offered as a typo again, to any client. `kept.forget` → the state.

## Learning

- `learn` `{"action": "now"|"pause"|"stop"|"forget"}` → the state. `now` goes on with a paused run. Errors `cannot` with the reason.
- `provide` `{"on": true, "typed_at": <ms, 0: unknown>}` → `{"id", "ok": true}`: this client has texts to learn from. Sent again when
  the person has typed (at most once a minute). When a run begins the host sends each provider
  `{"event": "texts", "ref", "file", "since", "until", "fresh_since"}`: it writes its texts as JSON lines (`{"kind": "user"|"agent"|
  "doc", "text", "ts", "session"?, "reply"?}`, later than `since`, not later than `until`) to `file` (an empty private file that
  exists), and sends `texts` `{"ref", "user", "agent", "doc", "fresh"}` (how many of each, and how many of the person's own are newer
  than `fresh_since`), or `{"ref", "error"}`. Ten minutes at most. The files are deleted when the run ends.
  The kinds: `user` is what the person typed (learnt at the `user_weight`), `doc` more of their own writing (the same weight; sentences of a
  program that has no reply to give), `agent` text that others wrote and the person read (weight 1: it teaches the small model what the
  person reads, never their own words). A `user` line may carry `reply`: the text it answered, as the client shows it to the engine in a
  request's `reply` when it suggests in that box (the engine reads a `reply` on every surface, not only in a chat). The trainer then learns the
  line as the engine will read it: `<bos> <agent> the last 100 words of reply <user> text` (100 is the engine's `context_words`, which the
  host loads it with; the learning run is given the same number as `--ctx-words`), no loss on what comes before the text, the `user_weight` on the text. So send `reply` exactly as a request
  would (the text shown right before the box, in full: only its last 100 words are read, at most 256 tokens), and leave it out when
  there is none; a provider that sends none (every older one) learns as before, from `<bos> <user> text`. `reply` on a `doc` or an
  `agent` line is ignored.
- A run asks connected providers. If one fails, disconnects or times out, the others can still contribute. If all requests fail,
  learning reports the error and can retry at the next check. Each model is rebuilt from the history available to that run. When
  an absent provider reconnects, its older history can count as new for the next run. The model records which providers contributed.
  Exported text files are temporary. Older models without a provider record use their existing global cutoff.

## Claims

- `claim` `{"apps": [{"bundle"?: "com.hydor.app", "exe"?: "Hydor", "wm_class"?: "hydor"}]}` → `{"id", "ok": true}`: these programs show
  suggestions of their own. They are this connection's until it sends others or closes. `{"event": "claims", "apps": [..]}` goes to
  who watches `claims`, with everyone's.

## Bringing things in

- `adopt` `{"usage"?, "judged"?, "kept"?, "settings"?, "personal"?: dir, "llama"?: dir, "venv"?: dir, "venv_gpu"?: dir,
  "models"?: [dir]}` → `{"id", "adopted": [..]}`: what an earlier Hydor kept for itself, once, each only where the host has none.
  In the order of need, and **the answer comes after the first two steps**:
  1. `models` (the folder that holds the earlier cache's model folders): the pinned files are hard-linked (else copied) in; the small
     model is checked at once (a few files at a time, and what was hashed before is remembered by size, time and inode in
     `<cache>/.verified.json`); the language model's file is checked and linked in a thread of its own, and a request for it waits
     for that instead of downloading. `personal`: copied (the weights as a second name, the rest copied) beside `<data>/personal`
     and renamed in. `llama`: the pinned build is copied (hard links, symbolic links made again) beside its place and renamed in.
  2. `usage`, `judged`, `kept`, `settings`: merged.
  3. `venv`, `venv_gpu`, in the background, last: each is **moved** (renamed into place) when its Python still runs, and only when it is a
     real folder, not a symbolic link, whose real path is inside the folder it sits in two levels up (`<data>/suggest/venv`). They are not
     in the answer; `<data>/adopted.json` says when they are in.

  Nothing else is ever taken out of the folders given: they are only read, whatever they are reached through, so that an older
  Hydor that still runs from them goes on, and a crash in the middle leaves both sides whole (a copy is made under a temporary name
  and renamed; the marker of a moved environment is made inside it before the rename).

## The host itself

- `bye` → `{"id", "ok": true}`, and the host closes the connection and forgets the client at once. A client that is done says it (best effort); an older host answers the error `op`.

- `info` → `{"id", "pid", "engine", "data", "cache", "clients": [{client, instance, version, since}], "worker_mb", "llama_pid", "log"}`.
- `stop` → `{"id", "ok": true}`: it ends (a client that still wants it starts it again). `stop` `{"if_alone": true}` → `{"id", "ok": true,
  "stopping": true|false}`: the host ends only when the asking connection is the only one it has, and says `false` (and goes on) when another
  is open. The host decides, so that two clients that ask at once cannot each take the other for a reason to stay. It is what the desktop
  app asks when it quits: an engine that Hydor or the command line uses goes on.

Errors: `op`, `bad`, `protocol`, `replaced`, `busy`, `cannot`, `failed`, `hello`.
