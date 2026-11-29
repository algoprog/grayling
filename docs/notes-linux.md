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
* `tests/stale.rs`: the property test of "no stale word" (below): the real loop on `IbusSystem` with a manual clock, a program that types, deletes and
  sends its text before each key (as GTK does) and on request, snapshots in any number and late, and the host's answers in any order and late; after every
  step what shows is a continuation of the word the program's text really ends with, and everything the engine types (Tab) completes the word as it is.
  300 seeds of 160 steps. Checked by breaking the code twice: without the serial hook, and without the advance, it fails.
* `tools/e2e/ibus.sh` (and `.github/workflows/e2e-ibus.yml`): a real `ibus-daemon` (1.5.29 and 1.5.35 were run), a real GTK 3 entry and text view
  with IBus's own input module, Xvfb, `xdotool`, bursts of 8, 4 and 0 ms between keys (`check_events.py` reads the box's own log of every change: nothing doubled
  or stale in any moment, three rounds each), pictures in the dark theme (`docs/e2e-ibus/ibus-1.5.29` and `ibus-1.5.35`, each with its
  `result.txt`). Run on this machine from unpacked Ubuntu (1.5.29) and Debian (1.5.35) packages, without root; on GitHub's Ubuntu with `apt-get install`.

* `tools/e2e/once-ibus.mjs` (Firefox, the real host with its stand-in engine, docs/notes-once.md): the plain textarea at 25, 8, 4 and 0 ms between keys: the text is
  only ever what was typed, the grey text shows after the burst, Tab puts the word in once; and `elsewhere`: the plain box after a `grayling/web` box of the same page.
  The host is warmed up before the first scenario (its first answers are `starting`).
* `tools/e2e/ibus-apps.sh`: the table of programs below (the image `ibus-apps.Dockerfile`).

## No stale word (the box is ahead of the program)

The input method sees a key *before* the program's text changes: `ProcessKeyEvent` first, the program handles the key when the answer is false, and the text
reaches the engine later (`SetSurroundingText`: GTK sends it before the next key, Firefox only so, not on request, other toolkits when they like). An answer
made for the text before a key must never be shown or taken after it (measured before this: at 8 ms between keys `stion` showed for `que` after `ques`, and Tab
put it in). What was done, in `apps/ibus/src/ahead.rs` and `hub.rs`, with a hook in the loop:

* From the moment a key that types is passed on, the box is *ahead*: `Ahead` keeps the last text the program sent, the edits since (a letter, BackSpace,
  Delete, what this engine committed or deleted; Return, Tab, arrows and shortcuts are an edit that cannot be worked out: the box is left alone until the next
  text) and the text they make, which is what `read()` gives the loop. A text that arrives is matched against the states the edits make one after the
  other: one of them (even an old one: a snapshot sent before a key) keeps the later edits; none of them, and the program's text is believed. The edits stay
  until the program's text says what became of them (Firefox does not answer `RequireSurroundingText`; after a burst nothing confirms them while the person does
  not type); a text from before the edits is taken for late for 150 ms, after that the edit was not made.
* What shows is advanced by the letter (it is the next one of the word: the grey text shortens before the key is answered) or hidden at once, and Tab, → and Esc
  are held only while something is shown, so a key after the grey text was hidden is the program's.
* `System::key_serial` (`crates/grayling-app`, 12 lines in `run.rs`): a counter of the keys passed on. The loop notes it before each read and drops an answer
  whose request was made at an older number (the answer is for text from before a key; the box is read again). Tab takes a word only when it fits the text as it
  is after the last key: the loop reads the advanced text first, as before.
* A pre-edit that a program puts in its own text (LibreOffice) is in its surrounding text, right after the caret: the engine takes the pre-edits of the last second
  out of the text it is told (`Surround::without_preedit`). Without it Tab never took a word in Writer.
* **`elsewhere` per box, not per context.** A browser has one input context for all the boxes of a page. A text with no beginning in common with the last
  one (or the same text with the caret more than 200 characters away) is another box: the hub gives it a new id, so the loop forgets `elsewhere` and asks again.
  A plain textarea next to a `grayling/web` box now gets the input method's grey text without the window losing the focus (`once-ibus.mjs`, scenario `elsewhere`;
  not measured before the change).
* **Firefox ends its composition when it handles a letter typed through the grey text** (the page sees `compositionupdate` with the rest of the word, then the letter
  as a composition, then `compositionend`): the grey text was gone while Tab was still held for it, and Tab took a word nobody saw. The engine sends the cut grey text
  again 40 ms after the letter (`Out::Again`, only if it is still wanted then) and again after a `Reset` (Firefox calls it on almost every key); GTK is sent the same
  text twice and shows it once.
* Seen only with the opt-in trace on: with the engine slowed down by writing every event to a file, GTK at 4 ms between keys once showed the grey text over text
  that GTK had not yet inserted (its re-queued key events come after the engine's signals) and once lost typed letters. `GRAYLING_IBUS_TRACE` is for looking, not for runs.

## A box whose program tells no text (Chrome, Electron): the text put together from the keys

Chromium's IBus client (it says `gtk3-im:google-chrome`; Electron programs are the same) has no surrounding-text capability and sends none, so before this
the engine left those boxes alone. Now (`apps/ibus/src/typed.rs`, `hub.rs`) a box is **blind** when the program has no `IBUS_CAP_SURROUNDING_TEXT`, or has it
and sent no `SetSurroundingText` although four letters were passed on (`SILENT_LETTERS`). The engine then puts the text together from the keys it passes on:

* The model is `Typed`: the letters, spaces and Backspaces that passed, in memory only, at most 2,000 characters (older ones fall off the front), for the box that
  has the focus. It starts from nothing at `FocusIn`, and starts again (the earlier text is unknown, what is known begins with the next letter) after everything
  that changes the text or the caret unseen: `Reset` (Chromium sends it on a click), arrows, Home/End/Page keys, Delete with nothing known after the caret, any
  shortcut (Ctrl/Alt/Super), paste, Return that passed, Escape that passed. It is dropped at `FocusOut`, at a start, and when Grayling is paused. It is never written
  to the trace (the trace has counts: `blind=`, `keys_passed=`).
* **Nothing is suggested before the model holds the beginning of a word it can be sure of:** only after a space or a sentence mark was typed in it. A box that
  was just entered, or restarted by a click, shows nothing for its first word, however many letters are typed; `Backspace` back into the unknown part shows nothing.
  Dead keys and Compose are done by the engine (it knows what they typed), so they count as letters.
* No `after` is known, so: grey text only, no chip inside a text, no fixing of a word typed wrong (the loop asks the host with `fix_typos` off), and `→` takes
  nothing (it is passed on and ends the model: it moves the caret).
* The requests carry `"partial": true` (`SuggestRequest`, docs/protocol.md; skipped when false, older hosts ignore it). The host's `elsewhere` rule matches a partial
  text when the text of the other client's request *ends with it* (at least 3 letters, or the same tab within a second), so a `grayling/web` box in Chrome still shows once.
  The bag of sentences takes from a partial box only whole sentences typed from their first letter (after a sentence mark).
* Secure purposes as before. Chromium (and Electron) take **a context without IBus for a `<input type=password>`**: in the real input not one key reached the engine
  (`keys_passed` stayed, no host request, no content type sent; `tools/e2e/ibus-apps.sh` prints "keys that reached the engine: 0"). Firefox, for comparison, sends the keys
  and `purpose=8`, and the engine leaves them alone.
* LibreOffice Writer (client name `gtk3-im:soffice`/`libreoffice…`, `content::fixes_allowed`): its handler of `DeleteSurroundingText` deletes one character too many,
  so no fix is offered there (no auxiliary text, Tab passes); the grey text stays.

Measured in Chrome 158 and in Electron (npm `electron`, `tools/e2e/electron-app`, a page of one textarea, no build) on X11 with `tools/e2e/once-ibus.mjs`
(`--browser google-chrome|electron`, the real host `GRAYLING_FAKE=1`): the grey text shows after words typed, Tab takes it once, after Backspaces it shows right, after Return
and after a paste the first letters get none and after a space the grey text shows right (Tab once), after a click in the text none for the first letters and after a space
it shows and Tab takes it where the click was and nothing else of the text changes, a dead key then `e` is `é` once; typed at 160, 70, 25, 8, 4 and 0 ms between keys: the text is only ever what was
typed, the grey text shows after the burst, Tab takes the word once. A `grayling/web` box in Chrome shows once (the page's), the plain box next to it shows the engine's
(`elsewhere`). One thing seen: at 160 and 70 ms between keys Chromium applied the engine's cut grey text (`tion`) about a millisecond before it handled the key
passed on (`s`), so the page's text was `…que` + `tion` for that millisecond and settled right (`…ques` + `tion`) at once; the checker counts only a wrong state that stays
more than 10 ms, and says so. It is the same ordering that GTK has (above), and not visible.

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
9. GTK's IBus module re-queues a key that the engine let go (`gdk_event_put`) and inserts it later, so signals the engine sends for a key can overtake the
   insertion of the letters before it (above). Firefox sends its text before each key and not on request; Chrome (X11) sends none at all (see the table).
   In the C locale (`LANG` empty, as in a container) X11's table is Latin-1 only (no `œ`): the engine uses the English UTF-8 table for it.
10. `setxkbmap -variant intl` does not take effect under Xvfb here, so the dead-key tests send the keysyms (`xdotool key dead_acute`).
11. `xdotool search --name` does not find windows whose title has a character beyond ASCII (an em dash in Firefox's and LibreOffice's): search by class.

## Decisions

* **Trust, and the dead keys.** docs/design.md says keys pass through and the engine knows only the text of the box you are in. Compose is a place where the engine reads
  more: a dead key or `Multi_key` starts a sequence (at most a few keys, in memory), the next keys are taken until it ends, and what it makes is typed into
  the program. Nothing else about a key is kept, and a box that is secure still composes (typing é in a password is typing). If this is not
  acceptable, the alternative is an engine that never composes and a layout whose dead keys the person must do without on GTK.
* **Trust, and the blind box.** In a program that tells no text the engine keeps the letters that pass as the box's text: in memory, that box only, at most 2,000 characters,
  forgotten at once when the focus leaves, at a click, an arrow, a shortcut, a paste, Return or a pause; never in the trace, never in a password input (Chromium gives none to the engine).
  It is the text the program would have told the engine, so what is read is unchanged; docs/design.md "Trust" and PRIVACY.md say it. If this is not acceptable, the alternative
  is leaving Chromium boxes alone, as before.
* A box is "left alone" (not editable) when the engine cannot know its text: a blind box until a word is known from its first letter (above); otherwise when the counts do not fit the text
  (a client counting UTF-16 units), after a key whose effect is unknown until the program says its text, and when it has sent no text within 300 ms of a key (`DEAF_AFTER`; with no
  surrounding-text capability and no letters passed the box is blind instead).
* A private hint (`IBUS_INPUT_HINT_PRIVATE`) is passed to the policy as the window title "Private window", the one thing the policy reads to keep
  the bag off. Purposes password, PIN and terminal are `secure`.
* The program is known from `FocusInId`'s client name (`gtk3-im:firefox`, `gtk4-im:…`, `gnome-shell`); anything else is unknown (an empty `App`).
* Mid-text suggestions are shown the same way (pre-edit), marks cannot be drawn (none), and the chip is shown only where Tab takes it.
* The grey of the next word is lighter (`#a8a8a8`), as asked; on a dark theme that is brighter, not dimmer. The person's `opacity` and `size`
  settings cannot reach a pre-edit.
* No logging anywhere in the crate.

## Which programs it works in

Measured in Docker (`tools/e2e/ibus-apps.Dockerfile`, `tools/e2e/ibus-apps.sh`: Ubuntu 24.04, IBus 1.5.29, Xvfb, openbox; the harness brain `GRAYLING_FAKE_LINK=1`;
the engine's own trace says what it sent: counts and places, never a text or a key). "Shows": the program's own report of its pre-edit where it has one, and the
pixels that Esc changes. Pictures: `docs/e2e-ibus/apps/`.

| Program | Grey text | Tab takes it once | A typo's word | Password field | Cursor's place |
|---|---|---|---|---|---|
| GTK 3.24 (an entry) | shows | yes | sent, Tab puts it right | nothing | right |
| GTK 4 | shows | yes | sent, Tab puts it right | nothing | right |
| Qt 5 (PyQt5) | shows | yes | sent, Tab puts it right | nothing¹ | right |
| Qt 6 (PyQt6) | shows | yes | sent, Tab puts it right | nothing¹ | right |
| Firefox (textarea) | shows | yes | sent, Tab puts it right | nothing (10 keys reach the engine, purpose password) | right |
| Google Chrome 158 on X11 (textarea, contenteditable, input) | **shows**² | yes | none: no fix without the text³ | nothing: **no key reaches the engine**⁴ | right |
| Electron (npm `electron`, Chromium inside) | **shows**² | yes | none³ | nothing: no key reaches the engine⁴ | right |
| LibreOffice Writer, GTK 3 plugin | shows | yes | none: no fix offered, suggestions stay⁵ | – | right |
| LibreOffice Writer, X11 plugin (XIM) | **sent, not drawn**⁶ | no | none³ | – | sent |
| Mousepad (Xfce, GTK 3) | shows | yes | sent, Tab puts it right | – | right |
| gedit (GTK 3) | shows | yes | sent, Tab puts it right | – | right |

Pictures (dark page, the grey word underlined as pre-edit): `docs/e2e-ibus/apps/<program>-grey.png`, and the typo's word in `gtk3-typo.png` and `firefox-typo.png`
(the others are the same); the table as printed is `docs/e2e-ibus/apps/apps.md`. Run on this version: `tools/e2e/ibus-apps.sh` (all programs and the cost, 11 rows).

¹ Qt sends no password purpose (the trace has none), yet nothing showed and Tab stayed Tab: the password box is left alone for another reason (it is not
measured why; probably Qt sends no surrounding text for a hidden-text box), not by the purpose. ² Chrome's IBus client (it says `gtk3-im:google-chrome`, `gtk3-im:electron`
for Electron) sends no surrounding text: the box is **blind** and the engine puts the text together from the keys (the section above). The first letters of a box
(and after a click, Return, paste, arrow) get no grey text: the table's run types `Hello ques`, so the word after the space shows. A page's own `grayling/web` box (Chrome
included) is shown once, by the page. ³ A blind box has no `after`: no fix inside a text, no word typed wrong, and → is passed on. ⁴ In a real `<input type=password>` Chromium (and
Electron) take a context without IBus: in the run no key reached the engine (the trace's count of passed keys did not move, no content type, no host request), where Firefox sends the keys with the
purpose and the engine leaves them alone. ⁵ LibreOffice's handler of `DeleteSurroundingText` deletes one character too many (the engine sent `-6, 6` for `wrold `,
and the space before it went too): not ours, and no workaround that would not break the other programs; so for a client named `soffice` (`content::fixes_allowed`) no
fix is offered at all: no auxiliary text, Tab passes, the suggestions stay (the table's Tab is the word of the grey text). Before this, Tab left `Iworld`. ⁶ XIM has no surrounding text and
the engine's pre-edit is sent (`preedit chars=`) but LibreOffice's X11 plugin draws nothing and Tab is the program's: not ours.
A typo that the program corrects itself (Writer's own autocorrect, with `definately`) cannot be told from the engine's: the harness has `wrold ` for it.
The cursor's place is the rectangle the program sends with `SetCursorLocation`: x grows while typing and y stays in the window's height in every program
(coordinates are the window's own); only "there is one" is used.

**Wayland** (tried, not finished; about an hour). Needs a compositor with IBus: Weston 13 (the image has it) has no IBus bridge (`ibus-wayland` is not in the Ubuntu
package) and Mutter alone has none (GNOME's is in gnome-shell's JavaScript). What did run, in a second image (`FROM gray-ibus-apps` plus `mutter gnome-shell` and friends,
about 700 MB more): `ibus-daemon` started with `WAYLAND_DISPLAY=wl-gray` already set (its address file is named after it, else the shell cannot find it), a private `dbus-daemon`
as the *system* bus (`DBUS_SYSTEM_BUS_ADDRESS`; gnome-shell's init fails without one), `gsettings set org.gnome.desktop.input-sources sources "[('ibus','grayling')]"`
(keyfile backend), then `gnome-shell --headless --wayland --no-x11 --virtual-monitor 1024x768 --wayland-display wl-gray`, keys typed through the shell's
`org.gnome.Mutter.RemoteDesktop` (`NotifyKeyboardKeysym`), a GTK 4 entry with `GDK_BACKEND=wayland`. Result: the engine is started by the shell, **its client is `gnome-shell`**
(not the program: `content::app_of` knows no program there, so the policy by program name and the LibreOffice rule do not apply on GNOME Wayland), it gets the focus,
the surrounding text of the entry arrives (`SetSurroundingText`, characters counted as typed), `RequireSurroundingText` and the caret rectangle too, and the engine sent a pre-edit of 11 characters for `Hello ques`
(the harness's `tions about`). **Not established:** whether it is drawn, and what Tab does: the entry's own report of its text stayed empty in that run, which contradicts
the surrounding text the engine was told, and was not looked into. Chrome with `--enable-wayland-ime` and Qt 6 on Wayland were not run. Left for a GNOME session on a real machine.

Not measured: KDE (Wayland and X11), Qt on Wayland, Chrome on Wayland, GNOME Shell with a real session, fcitx5.

**KDE Plasma** (not run; from Plasma's and IBus's own pages, [Plasma 6 and IBus](https://discuss.kde.org/t/ibus-issue-with-wayland/3680)): we have an IBus engine, not an fcitx5 one.

1. Install IBus and Grayling; run `grayling-ibus setup` (it adds the component; on Plasma it only says what to click, the next steps).
2. Wayland session: System Settings ▸ Keyboard ▸ Virtual Keyboard ▸ **IBus Wayland** (not Fcitx 5), and unset `GTK_IM_MODULE` and `QT_IM_MODULE` (IBus Wayland replaces them).
   X11 session: set `GTK_IM_MODULE=ibus`, `QT_IM_MODULE=ibus`, `XMODIFIERS=@im=ibus` (for instance in `~/.config/plasma-workspace/env/ibus.sh`) and start `ibus-daemon -drx` at login.
3. Run `ibus-setup`: Input Method ▸ Add ▸ Other ▸ Grayling, with your keyboard layout still in the list; log out and in again.
4. Choose Grayling with the shortcut of IBus (Super+Space) or the tray icon; Plasma's own layout switcher does not switch IBus engines.
5. A person on Fcitx 5 has to change to IBus: there is no Grayling for Fcitx 5.

## Costs

`tools/e2e/ibus-apps.sh --programs cost`, GTK 3 entry, the harness link (a real host adds its own process, which is not the engine's); on this version: at rest
**10 MB RSS (8 MB PSS), 7 threads**; typing one key every 61 ms for 64 s (1,050 keys, words and spaces): **1.15 % of one core** (74 clock ticks; round 2 measured 0.9–1.06 %, three runs;
this is one run, and the engine now also keeps the typed model for blind boxes and the `partial` flag; not separated), RSS after 10 MB. By thread, this run: D-Bus and the engine's calls
41 ticks, the loop 25, the timer of delayed requests 6, the events thread 1, the menu, signal and accessibility threads 0. Blind boxes (Chrome) were not measured separately: the extra work is
an append to a string of at most 2,000 characters for each key.

## Open

* **GNOME Shell (Wayland and X11) and KDE Plasma were not run with a real session** (Wayland: above). By
  [ibus-llm-assist's table](https://github.com/maximeallanic/ibus-llm-assist), GNOME Shell 50 and older drop the pre-edit styles, so the grey text
  is plain underlined pre-edit there; Chromium ignores the prediction hint. Whether the underline is acceptable is a product decision.
* The typo chip is the panel's auxiliary text: its delivery is tested (the engine sends it, the daemon routes it to the panel) and Tab applying
  the fix is tested in every program of the table, but `ibus-ui-gtk3` drew no window for it under Xvfb, so there is no picture of the chip. GNOME Shell shows it
  in its input-source popup.
* The engine host behind the engine: `once-ibus.mjs` runs the real host (`GRAYLING_FAKE=1`) behind it in Firefox; `ibus.sh` and `ibus-apps.sh` use the harness brain.
* The welcome's Linux step says what the input source knows ("only the text of the box you are in, until you leave it"), in all eight languages, and docs/design.md "Trust" and
  PRIVACY.md say the same with the blind box's text put together from the keys; on Plasma the settings page adds one line (the virtual keyboard's IBus Wayland and `ibus-setup`),
  written from KDE's bug tracker and forums (not run: no Plasma here), e.g. [KDE bug 482055](https://bugs.kde.org/show_bug.cgi?id=482055).
* Blind boxes lose the beginning of a text on a click (Chromium sends `Reset`), an arrow or a paste, so a person who clicks into the middle of a word gets no grey text for that
  word; the unknown text before the caret cannot be read from Chromium's IBus client. Chrome's accessibility tree could give it (the desktop app does that on Windows and macOS)
  but is not on in Chromium on Linux unless a screen reader asks for it: not done.
* Chromium does not draw a pre-edit style: the grey is the page's own composition underline (as in the pictures).
* Layouts with a variant (`us+intl`, …) and GNOME Shell: the engine's layout is `default`; whether the Shell keeps the person's variant when it
  switches to an IBus source is the Shell's (see ibus-llm-assist's "Shell patch").
* `Ctrl+Shift+U` (Unicode by hex) and emoji entry are not done by the engine; toolkits that do them themselves are not affected.
* Qt's IBus plugin may count the surrounding text in UTF-16 units; a cursor that does not fit the text leaves the box alone, and one that fits
  but is wrong (text with emoji) would misplace a fix. The fix is checked against the text the loop read, but not against the unit.
* Typed-through letters in the pre-edit are matched by keysym → character (the table of GDK for non-Latin layouts). A layout whose keys type
  several characters, or an engine on top of another (Japanese, Chinese), is not supported: IBus runs one engine at a time.
* `grayling-ibus setup` on KDE, Cinnamon, MATE and others only prints what to click; GNOME is done with `gsettings`.
* `grayling-desktop --settings [page]` (the menu's and the IBus setup button's) is the desktop app's (`apps/desktop`, docs/notes-shell.md); the app reads this program's `status --json` and runs its `setup`.
