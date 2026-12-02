# Grayling: how it is built

Grayling shows the rest of the word you are typing, and the next one, in grey; Tab takes it (with a space after it, as a phone's keyboard puts one). It also suggests inside a text
and marks words typed wrong. Everything runs on the person's own computer. It is used in three ways:

- **The desktop app** (macOS, Windows, Linux): suggestions in the text boxes of any program.
- **Inside other apps**: npm (`grayling`: a Node client, plain-JavaScript and React text-box code), PyPI (`grayling`),
  crates.io (`grayling`), and a local HTTP API for everything else. [Hydor](https://github.com/algoprog/hydor) is built
  on it.
- **The command line**: `grayling`.

## Decisions (29 November 2026)

| What | Decision |
|---|---|
| Name, home | Grayling, github.com/algoprog/grayling, public |
| Licence | AGPL-3.0-only, all of it, with a contributor agreement for open-source licences |
| Engine | Rust (no Python for suggesting; PyTorch, fetched on first use, only for learning) |
| Desktop app | suggests in every program; a tray app |
| Learning in the app | on from the start, and the welcome screen says so with the switch beside it |
| Published on | GitHub releases, npm, PyPI, crates.io, a Homebrew tap, winget, the Microsoft Store |
| One copy | one engine per person and computer: the app, Hydor and everything else share it; suggestions show once |
| Not a keylogger | no keyboard hook, no key log, and nothing that hides from scanners (see "Trust") |

## The parts

```
crates/grayling            the engine: library (crates.io)
crates/grayling-protocol   what is said between a client and the engine host: types, where the socket is, the client
crates/grayling-host       the engine host and the command line: the `grayling` program
crates/grayling-store      what the host keeps: settings, counts, thresholds, kept words
crates/grayling-pins       which models and programs are downloaded: their addresses, sizes and checksums
crates/grayling-fetch      downloads: `grayling fetch` (the child that touches the network) and the host's set-up of models, llama.cpp, uv and Python
crates/grayling-learn      learning: the schedule, the texts from the clients, the run of python/grayling_train, the device, the swap
crates/grayling-typing     one text box's suggestions: the rules of when to ask, what shows, what keys do (a port of packages/grayling/src/web)
crates/grayling-app        the desktop app's loop: which boxes, what shows, the bag of sentences; the same on every system
crates/grayling-macos      text boxes, overlay and hotkeys on macOS
crates/grayling-windows    the same on Windows
apps/desktop               the desktop app (Tauri): tray, welcome and settings, updates
apps/ibus                  the Linux input method
bindings/python            PyPI `grayling`
packages/grayling          npm `grayling`: node (client), web (plain JavaScript), react
packaging                  Homebrew, winget, the Microsoft Store
python/grayling_train      learning (PyTorch), run by the engine host
training                   how the model was trained
```

## One engine per person and computer

`grayling serve` is the engine host. It holds an exclusive lock on `<data>/engine.lock` for as long as it lives, so a second
one ends at once, and answers on a local socket only that person may open (a Unix socket in a 0700 folder; on Windows a
named pipe with an access list of one, remote clients refused).

A client (Hydor, the desktop app, the CLI) connects; when nothing answers it starts `grayling serve` detached from itself and
connects again. Whoever comes second finds it running. The host unloads the models after ten idle minutes, and ends itself
when no client has been connected for ten minutes and nothing is being learned.

**Versions.** Each client carries a `grayling` program of its own (npm: a package per system; the app: inside it). The hello
says both versions. A client whose program is newer asks the host to hand over: the host finishes what it is doing, lets go
of the lock and ends, and the client starts its own. Clients that were connected connect again. An older client uses the
newer host. The protocol has a number; a host serves clients of its own and the one before.

**Shown once.** An app with suggestions of its own must not get the desktop app's on top:

1. An app that embeds Grayling *claims* itself while its suggestions are on: the host keeps the claims of connected clients
   (`{apps: [{bundle, exe}]}`) and tells the desktop app, which leaves those programs alone. Hydor's desktop app claims
   `com.hydor.app` / `Hydor`.
2. A text box drawn by `grayling/web` or `grayling/react` carries the class `grayling-box` while suggestions are on in it,
   and says it completes inline by itself: `aria-autocomplete` is `inline` when the page gave none or `none`, `both` when it
   gave `list` (what the page gave is put back when suggestions are off or the box is detached, and a page that changes it
   meanwhile is followed). Browsers show a box's class list and ARIA properties to accessibility clients (macOS `AXDOMClassList` and
   `AXAutocompleteValue`, UI Automation `ClassName`), so the desktop app leaves it alone on macOS and Windows, in
   any browser, wherever its server runs. On macOS the same rule holds for any box that says `aria-autocomplete` `inline` or `both`
   (`BoxState::own_suggestions`): the page has predictions of its own there. The Linux input method cannot see a page's markup:
   there rule 3 does the work (and a claim, for a program that claims its own windows). Firefox shows accessibility clients neither of the
   two on macOS, but a box's `id`: a box that has none gets `grayling-box-…`; and there a page of a web app that is known to have
   Grayling in it (Hydor) is found by its window's title.
3. When a client asked about the same text in the last two seconds (the same last 40 characters before the caret), the
   desktop app leaves that box alone until the focus moves.

**Folders.** `GRAYLING_HOME` sets both. Else data is in `$XDG_DATA_HOME/grayling` (`~/.local/share/grayling`),
`~/Library/Application Support/Grayling`, `%USERPROFILE%\.grayling` (not AppData: a Store app's writes there are redirected into its package, and the
setup program installs to `%LOCALAPPDATA%\Grayling`); downloaded models in the user's cache
(`~/.cache/grayling`, `~/Library/Caches/Grayling`, `%USERPROFILE%\.grayling\cache`; in a container inside the data folder).
All private (0700, files 0600). `GRAYLING=off` turns everything off (tests, demos).

## Trust

Reading what people type, everywhere, is what a keylogger does, so the app is built not to be one, and to be seen not to be:

- **No keyboard hook.** The app never sees the keys pressed. It reads the text box that has the focus through the system's
  accessibility interface (macOS, Windows). The only keys it takes are Tab, Esc and → and only while a suggestion shows: they are
  registered as hotkeys when it appears (`RegisterEventHotKey`, `RegisterHotKey`) and released when it goes. On Linux it is the input
  method of the box, which is how Linux lets a program help with typing: every key passes through it and on to the program, and it
  looks only at those same keys, at dead keys and Compose, which an input method has to put together (´ and e make é), and at the
  letters of a box whose program tells it no text. It keeps none of them. It knows the text of the box you are in and nothing else: what the program tells it, or, from programs that tell it
  no text (Chrome and what is built on it, Electron), the text it puts together from the letters that pass, starting from nothing
  when you enter the box. That text is in memory only, for that one box, at most 2,000 characters; it is dropped when you leave the
  box, at a click, an arrow key, a shortcut, a paste, Return or a pause, and the engine suggests nothing from it before a word is typed
  from its first letter. Never in password boxes, where the program uses no input method at all.
- **No key log.** Nothing is kept of when, where or in which order things were typed. For learning, the sentences a person
  finished (what they typed, not what was in the box or pasted) are kept in a bag: encrypted with a key in the system's
  keychain, in no order, with no time, program, window or address. Sentences with digits in runs of four or more, mail
  addresses, links, or a token that looks like a key or a password are dropped. At most two million tokens; the oldest
  bags go.
- **The text around the box is the box's own kind of reading.** With the setting `text_around` (on by default) the text shown before
  the box (the message being answered, the question above a field: `BoxState::around`, at most the last 100 words) is read as the
  box is, through the same interface, and only from boxes that are read at all (never a password box, a terminal, a program left
  out, or a private window's for keeping). The models read it to suggest, as the text the typed words answer (a request's `reply`);
  and it is kept, encrypted in the same bag with the sentence it was around, cut to the same words and with the same filters (a
  number, an address, a link or a password-like word is left out of it), the same text once for many sentences. It is read,
  listed and deleted with its sentence. It never leaves the computer, and with the setting off it is not read, not sent, and not
  kept.
- **Never** in password fields or while the system says input is secure, in terminals, password managers, or programs the person
  leaves out. In private browser windows suggestions still work, but nothing typed there is kept (on Linux the browser tells the
  input method that the box is private, and there nothing is suggested either).
- **No network where the text is.** The engine host and the app open no connection but to the language model on this
  computer (a loopback address). Downloads run in a process of their own (`grayling fetch`), which never sees text; so does the app's look
  for a newer version (`grayling-desktop --updates`).
- **Visible.** The tray icon always shows, with a pause switch; the settings show what is kept, word for word, and delete it.
- **Signed and checked.** No packers, no obfuscation. macOS: Developer ID, hardened runtime, notarized. Every release is
  built in public CI with a build attestation and checksums, and scanned; false alarms are reported to the vendors.

## What the engine does

The same as the Python engine it was ported from (Hydor's `server/suggest/py`, whose spec is in
[suggestions.md](suggestions.md)): two models read the text before the caret (the 49M small model, and Qwen3.5-0.8B through
llama.cpp when the computer has the memory), their chances are mixed, the word is decoded inside the letters already typed, and
it shows when it is sure enough. [engine.md](engine.md) says how the code is laid out and how it is checked against the Python
one.
