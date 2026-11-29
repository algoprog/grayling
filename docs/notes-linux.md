# Notes on the Linux input method (`apps/ibus`)

What was found while building it, what was decided, and what is open. [desktop.md](desktop.md) says what it is.

## How it works, in one page

`grayling-ibus --ibus` is started by `ibus-daemon` when an input context uses the engine (the component file `data/grayling.xml`, installed in
`/usr/share/ibus/component`, names `/usr/lib/grayling/grayling-ibus --ibus`). It connects to IBus's bus (address from `IBUS_ADDRESS`, else the
file in `~/.config/ibus/bus/`, as libibus does), owns `org.freedesktop.IBus.Grayling`, serves the factory and one engine object for each context
the daemon asks for, and runs the loop of `grayling-app` on `IbusSystem`. The box is the context that has the focus (`FocusInId`); its text is
the surrounding text (`SetSurroundingText`, in characters); the grey text is the pre-edit text (caret position 0, mode CLEAR, foreground
`#7f7f7f` and a lighter grey for the next word, and the prediction hint on IBus 1.5.33 and later); the typo chip is the auxiliary text; inserting
is `CommitText`, fixing is `DeleteSurroundingText` and `CommitText`; held keys are Tab, → and Esc (Ctrl+Space if the person chose it), taken only
while the loop holds them, and `ForwardKeyEvent` types one into the program when the loop says it was not for the suggestion.

Layout of the code: `wire` (IBus objects as D-Bus values), `keys` (the held keys), `content` (what a box says it is), `surround` (characters and
edits), `compose` (dead keys), `hub` (the shared state and `IbusSystem`), `service` (the D-Bus objects), `panel` (the menu), `bus`, `setup`,
`harness` (the fake brain), `main`.

## Tests

* Unit tests in each module; `hub.rs` has the ones that need no bus (a manual clock, a fake bus-less program).
* `tests/wire.rs`: **byte for byte** against what the real libibus and GDBus put on the wire. `tools/golden/ibus_wire.py` builds the objects with
  libibus itself (through `ctypes`, no C compiler) and writes `tests/golden/wire.json` (made with libibus 1.5.35; 1.5.29 gives the same bytes for
  all but the hint attribute, which it refuses to build). This test found that a `v` inside a tuple must not be wrapped twice.
* `tests/bus.rs`: a fake IBus daemon on a peer-to-peer `zbus` connection and a text box that does what GTK does (answers
  `RequireSurroundingText`, applies commits and deletions), with the real loop and the harness brain: grey text, Tab, Esc, other keys, letters typed
  through, password/PIN/terminal, fixes after emoji and combining letters, focus moves, two engines, dead keys, the menu.
* `tools/e2e/ibus.sh` (and `.github/workflows/e2e-ibus.yml`): a real `ibus-daemon` (1.5.29 and 1.5.35 were run), a real GTK 3 entry and text view
  with IBus's own input module, Xvfb, `xdotool`, pictures in the dark theme (`docs/e2e-ibus/ibus-1.5.29` and `ibus-1.5.35`, each with its
  `result.txt`). Run on this machine from unpacked Ubuntu (1.5.29) and Debian (1.5.35) packages, without root; on GitHub's Ubuntu with `apt-get install`.

## Facts found in IBus's source and by running it

1. **IBus reads component files only from `<prefix>/share/ibus/component`** (the code for a folder in the user's data directory is `#if 0`, up
   to 1.5.35) or from the folders of `IBUS_COMPONENT_PATH`. So a package installs the file; `grayling-ibus setup` asks for the system folder with
   `pkexec`, and without that writes the person's own folder plus `~/.config/environment.d/60-grayling-ibus.conf` (read at the next login).
2. **GTK's IBus module does not compose for an engine that answers false.** It types the key as a character, so `dead_acute` then `e` gave `e`, and
   Compose gave nothing. The engine therefore does dead keys and the Compose key itself (`compose.rs`: the person's locale table of X11, then
   Unicode for dead keys). See "Trust" below.
3. **GTK sends the surrounding text before it sends a key, not after**, so after the last key the engine's text is one key behind. The engine
   emits `RequireSurroundingText` 20 ms after a key that passed (and when the caret rectangle moves, at most once while a request is out), which
   makes the client send it again. GTK sends it on every request, even when unchanged, hence the debounce. After its own insert or fix the hub
   applies the edit to its copy of the text at once, so the loop reads the new text without waiting for the program.
4. **Auxiliary text is drawn by the panel, not by GTK** (GTK declares no `AUXILIARY_TEXT` capability; the daemon then sends it to the panel).
   The engine sends the chip whatever the capabilities say. Pre-edit text is sent only when the client has the capability.
5. **`ibus engine NAME` answers before the engine has started and exits 1**: ask, then wait for `ibus engine` to name it.
6. `ibus-daemon` runs `/usr/libexec/ibus-x11 --kill-daemon` and, with `--xim`, the XIM server from compiled-in paths; the e2e script run from
   unpacked packages leaves `--xim` out (nothing in the engine depends on it). It also dies when its registry has a component it cannot start
   (`--emoji-extension disable` and an own `IBUS_COMPONENT_PATH`).
7. An IBus older than 1.5.33 refuses the hint attribute (type 4) when it builds one, so it is sent only when `ibus version` (or the library file,
   or `GRAYLING_IBUS_VERSION`) says 1.5.33 or later.
8. zbus 6: an object server that is started after the connection misses calls that arrive before it listens (a peer's first call hung), so the
   factory is put in the builder (`Service::install`). Method calls are handled in order (`spawn = false` on the engine), which matters because
   `SetSurroundingText` and `ProcessKeyEvent` follow each other. A `v` argument that holds an IBus object is the structure itself inside a tuple.
9. `setxkbmap -variant intl` does not take effect under Xvfb here, so the dead-key tests send the keysyms (`xdotool key dead_acute`).

## Decisions

* **Trust, and the dead keys.** docs/design.md says keys pass through but Tab, Esc and →. Compose is the one place where the engine reads more: a
  dead key or `Multi_key` starts a sequence (at most a few keys, in memory), the next keys are taken until it ends, and what it makes is typed into
  the program. Nothing else about a key is kept, and a box that is secure still composes (typing é in a password is typing). If this is not
  acceptable, the alternative is an engine that never composes and a layout whose dead keys the person must do without on GTK.
* The box is "left alone" (not editable) when the program says it has no surrounding-text capability, when it has sent none within 300 ms of
  a key, and when the cursor or anchor does not fit the text (a client counting UTF-16 units).
* A private hint (`IBUS_INPUT_HINT_PRIVATE`) is passed to the policy as the window title "Private window", the one thing the policy reads to keep
  the bag off. Purposes password, PIN and terminal are `secure`.
* The program is known from `FocusInId`'s client name (`gtk3-im:firefox`, `gtk4-im:…`, `gnome-shell`); anything else is unknown (an empty `App`).
* Mid-text suggestions are shown the same way (pre-edit), marks cannot be drawn (none), and the chip is shown only where Tab takes it.
* The grey of the next word is lighter (`#a8a8a8`), as asked; on a dark theme that is brighter, not dimmer. The person's `opacity` and `size`
  settings cannot reach a pre-edit.
* No logging anywhere in the crate.

## Open

* **GNOME Shell (Wayland and X11), KDE Plasma, Qt, Firefox, Chrome and Electron were not run.** Only GTK 3 is (headless). By
  [ibus-llm-assist's table](https://github.com/maximeallanic/ibus-llm-assist), GNOME Shell 50 and older drop the pre-edit styles, so the grey text
  is plain underlined pre-edit there; Chromium ignores the prediction hint. Whether the underline is acceptable is a product decision.
* The typo chip is the panel's auxiliary text: its delivery is tested (the engine sends it, the daemon routes it to the panel) and Tab applying
  the fix is tested in GTK, but `ibus-ui-gtk3` drew no window for it under Xvfb, so there is no picture of the chip (the script still takes one,
  `04-typo-chip.png`, which shows the typed word only; it is not kept in `docs/e2e-ibus/`). GNOME Shell shows it in its input-source popup.
* **The real engine host was not run behind it.** `HostLink` is the loop's own and is tested in `grayling-app`; in this repository the host has no
  brain yet (`GRAYLING_FAKE` is not in `grayling-host`), so the end to end test uses the harness brain (`GRAYLING_FAKE_LINK=1`). When the host has
  one, the script can drop that variable and start `grayling serve` with its fake brain.
* Layouts with a variant (`us+intl`, …) and GNOME Shell: the engine's layout is `default`; whether the Shell keeps the person's variant when it
  switches to an IBus source is the Shell's (see ibus-llm-assist's "Shell patch").
* `Ctrl+Shift+U` (Unicode by hex) and emoji entry are not done by the engine; toolkits that do them themselves are not affected.
* Qt's IBus plugin may count the surrounding text in UTF-16 units; a cursor that does not fit the text leaves the box alone, and one that fits
  but is wrong (text with emoji) would misplace a fix. The fix is checked against the text the loop read, but not against the unit.
* Typed-through letters in the pre-edit are matched by keysym → character (the table of GDK for non-Latin layouts). A layout whose keys type
  several characters, or an engine on top of another (Japanese, Chinese), is not supported: IBus runs one engine at a time.
* `grayling-ibus setup` on KDE, Cinnamon, MATE and others only prints what to click; GNOME is done with `gsettings`.
* `grayling-desktop --settings [page]` (the menu's and the IBus setup button's) is the desktop app's (`apps/desktop`, docs/notes-shell.md); the app reads this program's `status --json` and runs its `setup`.
