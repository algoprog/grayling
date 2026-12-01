# Notes: the Linux input method (`apps/ibus`)

For maintainers. [desktop.md](desktop.md) says what the app does on each system; this file keeps what is known about IBus, the toolkits and
the programs that the input method has to live with.

## What it is, and where the code is

`grayling-ibus --ibus` is started by `ibus-daemon` when an input context uses the engine (the component file `apps/ibus/data/grayling.xml`,
installed in `/usr/share/ibus/component`, names `/usr/lib/grayling/grayling-ibus --ibus`). It connects to IBus's bus (`IBUS_ADDRESS`, else
the file in `~/.config/ibus/bus/`, as libibus does), owns `org.freedesktop.IBus.Grayling`, serves the factory and one engine object for each
context the daemon asks for, and runs the loop of `grayling-app` on `IbusSystem`.

- The box is the context that has the focus (`FocusInId`); its text is the surrounding text (`SetSurroundingText`, in characters).
- The grey text is the pre-edit text (caret position 0, mode CLEAR, foreground `#7f7f7f`, the next word `#a8a8a8`, and the prediction hint
  on IBus 1.5.33 and later) **or** the panel's popup (below). The typo chip is the auxiliary text. Inserting is `CommitText`; fixing is
  `DeleteSurroundingText` plus `CommitText`.
- The held keys are Tab, → and Esc (Ctrl+Space if the person chose it). They are taken only while the loop holds them; `ForwardKeyEvent`
  types one into the program when the loop says it was not for the suggestion.

The code is laid out as `wire` (IBus objects as D-Bus values), `keys`/`keysyms`/`keyuni`/`compose` (held keys, dead keys, Compose),
`content` (what a box says it is; `preedit_is_clean`, `fixes_allowed`), `surround`/`ahead`/`typed` (the text, the box that is ahead of it,
the text put together from keys), `hub` (the shared state, `IbusSystem`, `Suggest::popup`), `service`/`bus`/`panel`/`setup`/`a11y` (the
D-Bus objects, the IBus version, the menu, `grayling-ibus setup`, the screen-reader flag and Orca) and `harness` (the fake brain for tests).

## What was learned

### IBus and its clients

1. IBus reads component files only from `<prefix>/share/ibus/component` (the code for a folder in the user's data directory is `#if 0` up to
   1.5.35) and from the folders of `IBUS_COMPONENT_PATH`. A package installs the file. `grayling-ibus setup` asks for the system folder with
   `pkexec`; without it writes the person's own folder and `~/.config/environment.d/60-grayling-ibus.conf` (read at the next login).
2. GTK's IBus module does not compose for an engine that answers false: it types the key as a character (`dead_acute` then `e` gives `e`;
   Compose gives nothing). The engine therefore does dead keys and the Compose key itself (`compose.rs`: the person's X11 locale table, then
   Unicode for dead keys). In the C locale (empty `LANG`, as in a container) X11's table is Latin-1 only (no `œ`), so the engine uses the
   English UTF-8 table for it.
3. GTK sends the surrounding text before it sends a key, not after, so after the last key the engine's text is one key behind. The engine
   emits `RequireSurroundingText` 20 ms after a key that passed (and when the caret rectangle moves, at most once while a request is out),
   which makes the client send it again. GTK sends it on every request, even unchanged, hence the debounce. After its own insert or fix the
   hub applies the edit to its copy of the text at once.
4. GTK's IBus module re-queues a key that the engine let go (`gdk_event_put`) and inserts it later, so signals the engine sends for a key
   can overtake the insertion of the letters before it.
5. Auxiliary text is drawn by the panel, not by GTK (GTK declares no `AUXILIARY_TEXT` capability, so the daemon sends it to the panel). The
   engine sends the chip whatever the capabilities say. Pre-edit text is sent only when the client has the capability.
6. IBus older than 1.5.33 refuses the hint attribute (type 4) when it builds one, so it is sent only when `ibus version` (or the library
   file, or `GRAYLING_IBUS_VERSION`) says 1.5.33 or later.
7. zbus 6: an object server started after the connection misses calls that arrive before it listens (a peer's first call hung), so the
   factory is put in the builder (`Service::install`). Method calls are handled in order (`spawn = false` on the engine):
   `SetSurroundingText` and `ProcessKeyEvent` follow each other. A `v` argument that holds an IBus object is the structure itself inside a
   tuple (found by `tests/wire.rs`).
8. `ibus engine NAME` answers before the engine has started and exits 1: ask, then wait for `ibus engine` to name it. `ibus-daemon` runs
   `/usr/libexec/ibus-x11 --kill-daemon` and, with `--xim`, the XIM server from compiled-in paths; it dies when its registry holds a
   component it cannot start (use `--emoji-extension disable` and an own `IBUS_COMPONENT_PATH` in tests).
9. The hint `IBUS_INPUT_HINT_PRIVATE` ("no history, no learning, sensitive") makes the box secure, so it is left alone
   (`Content::secure()`), and it is passed on as the window title "Private window", which keeps the bag off. Firefox sets it in private
   windows (so there is no suggestion there on Linux, unlike macOS and Windows, where the policy goes by the window's title). GNOME Shell
   turns a text-input's hidden-text and sensitive-data hints into it, and that is all Qt 6 on Wayland sends for a password box (`purpose=0
   hints=0x800`); before the hint made a box secure, the engine suggested in a Qt password box on Fedora 43. GTK 4, Firefox and Chrome send
   the password purpose.
10. The program is known from `FocusInId`'s client name (`gtk3-im:firefox`, `gtk4-im:…`, `QIBusInputContext`, `gnome-shell`, `xim`);
    anything else is unknown (an empty `App`). On GNOME Wayland the client is `gnome-shell`, so the policy by program name does not apply
    there.

### What each toolkit and program does

- **GTK 3 and 4**: send the text before each key (not on request); the pre-edit is clean in every case measured below.
- **Firefox**: sends its text before each key, not on request, and does not answer `RequireSurroundingText`; it calls `Reset` on almost
  every key. It ends its composition when it handles a letter typed through the grey text (the page sees `compositionupdate` with the rest
  of the word, then the letter as a composition, then `compositionend`). Firefox sends the keys of a password field with purpose 8, and a
  private-window hint. On a slow computer its first text comes seconds after its first letters, and is the text of a moment long gone.
- **Chrome and Electron** (client `gtk3-im:google-chrome`, `gtk3-im:electron`): no surrounding-text capability, so no text at all. `Reset`
  comes on a click. For `<input type=password>` they take a context **without IBus**: no key reaches the engine. They commit the pre-edit on
  a focus change or a click (below). Chrome's popup comes at the top left of the window, not at the caret (its cursor rectangle is not in
  the window coordinates the panel expects). Chromium draws no pre-edit style: the grey is the page's own composition underline.
- **Qt 5 and 6** (`QIBusInputContext`): the pre-edit is committed on a focus change or a click. No password purpose is sent, yet nothing
  shows in a password box (not looked into: probably no surrounding text for a hidden-text box). Qt may count the surrounding text in UTF-16
  units. It does not tell a click that does not move the caret (a click below the last line of a text edit): the popup stays until a key,
  and Tab then inserts at the unmoved caret.
- **LibreOffice Writer**: its handler of `DeleteSurroundingText` deletes one character too many (`-6, 6` for `wrold ` took the space before
  it too), so for a client named `soffice`/`libreoffice…`/`oosplash` (`content::fixes_allowed`) no fix is offered at all: no auxiliary text,
  Tab passes, the grey suggestions stay. A pre-edit that Writer puts in its own text is in its surrounding text right after the caret: the
  engine takes the pre-edits of the last second out of the text it is told (`Surround::without_preedit`); without that Tab never took a word
  in Writer. The X11 plugin uses XIM: no surrounding text; the pre-edit is sent but not drawn; with the popup the word shows but **Tab is
  not taken** (a GTK program on XIM does take Tab).
- **GNOME Shell** (Wayland): text-input-v3 carries the surrounding text, the caret rectangle, the content type and a pre-edit with **no
  style**. The Shell hands the pre-edit string to the toolkit, which underlines it in the colour of the text (GTK 3 and 4, Firefox, Chrome,
  Qt on Fedora, the Shell's own entries). IBus 1.5.33's prediction hint changes nothing. So on GNOME the grey word reads as the person's own
  text. Ubuntu's Qt 6.4 has no text-input-v3, so the client there is `QIBusInputContext`.
- **GNOME 50 and older** drop the pre-edit styles (measured on 46 and 49: no colour, no dimming from the hint).

### Recipes for tests

- `xdotool search --name` does not find windows whose title has a character beyond ASCII (an em dash in Firefox's and LibreOffice's): search
  by class.
- `setxkbmap -variant intl` does not take effect under Xvfb: the dead-key tests send the keysyms (`xdotool key dead_acute`).
- The popup on X11: `ibus-ui-gtk3` aborts at start (`panel_switch_engine` assertion) when the engines it preloads are not in GSettings. The
  test sets `org.freedesktop.ibus.general preload-engines` (keyfile backend), runs the daemon on `ibus-memconf`, starts the panel itself,
  and adds `/usr/share/ibus/component` to `IBUS_COMPONENT_PATH` (so `xkb:us::eng` exists).
- GNOME Shell on Wayland, headless with a virtual monitor of 1280×800: IBus names its address file after `WAYLAND_DISPLAY`, so the daemon
  and the Shell must see the same name; the Shell needs a D-Bus *system* bus (a private `dbus-daemon` will do) and `--unsafe-mode` for
  `Eval`; keys are real events through `org.gnome.Mutter.RemoteDesktop` (one session for the whole run: when it ends the Shell moves the
  focus); screenshots come from `org.gnome.Shell.Screenshot`. `meta_window.delete()` on Chrome's window crashes the Ubuntu 46 Shell ("Tried
  to ping window W0 with a bad serial"), so programs are killed by pid. Chrome needs `--password-store=basic` (else GNOME's keyring dialog
  blocks it). Fedora's image needs a user of id 1000. Two windows of one GTK application are one process: use a program of the other toolkit
  for "the focus leaves". GNOME 46's `--nested --wayland` made no window under Xvfb, and 49 has no nested mode.

## Why it is done this way

### No stale word: the box is ahead of the program

The input method sees a key *before* the program's text changes (`ProcessKeyEvent` first; the program handles the key when the answer is
false; the text reaches the engine later). An answer made for the text before a key must never be shown or taken after it: with a naive
engine, at 8 ms between keys `stion` showed for `que` after `ques`, and Tab put it in (`quesstion`). So (`ahead.rs`, `hub.rs`, and a hook in
the loop):

- From the moment a key that types is passed on, the box is *ahead*. `Ahead` keeps the last text the program sent, the edits since (a
  letter, BackSpace, Delete, what this engine committed or deleted; Return, Tab, arrows and shortcuts are edits that cannot be worked out,
  so the box is left alone until the next text), and the text they make, which is what `read()` gives the loop. A text that arrives is
  matched against the states the edits make one after the other, **by its text** (the caret of a snapshot lags too: Firefox sets its text and
  its caret apart): the latest state with that text is where the program is, the edits up to it are done, the later ones stay, and the caret
  is the state's. A text from before the edits changes nothing: **the edits stand, however long it takes** (Firefox sends its text before the
  next key only, so its last letter is not confirmed until a next key, which may never come), except when more than 32 are waiting (a box
  that took none of them) or an edit that cannot be worked out is older than 150 ms (`LATE`). After an edit that cannot be worked out (an
  arrow, a click) the next text is what the program holds.
- **The model is known, or it is not.** A text that is none of the states of the edits, or a first text after keys that passed before it and
  whose end does not say how far it is (`lost_position`: the letters typed end the text up to those not taken yet, one way only), means the
  program is behind by more than the edits can tell (Firefox on a slow computer is, by many letters, and its caret too): the model is **not
  known** (`Ahead::uncertain`: the box is left alone, nothing shows, Tab is the program's). The edits keep counting. It is known again with a
  text that comes when no key has passed for 400 ms (`QUIET`: a program catches up when the keys stop), or with the text that came just
  before a key that comes after 400 ms of quiet (`Ahead::key`: Firefox says its text just before a key, and by then has handled all the
  earlier ones). So after the last key the model rests on a text the program has said and the engine's own edits after it, or it does not
  stand at all, never on an older snapshot: believing one left the box a letter behind (`que` for `ques`) for good, and Tab put in `stion`
  (`quesstion`). The property test `a_program_that_stays_behind_after_its_last_key_…` (old and late texts with a caret of their own, a first
  text after many keys, a wait, Tab) fails without this.
- **Tab is the last guard, twice.** The loop reads the box and brings the suggestion in line with it (`sync`) before it takes the key: a text that
  came since the last read, with the letter typed through the grey word or none of it, cuts the grey word or hides it. The hub keeps the text
  around the caret that the suggestion shown was worked out for, and the letters typed through it (`grey_basis`); `insert` puts a word in only
  against that same text now, from the program's text and the engine's own edits, and if the engine does not know the text (a key it could not
  work out passed) nothing goes in: what shows goes, `insert` says false, and the loop gives the key to the program (`System::insert`).
- What shows is advanced by the letter (the next one of the word: the grey text shortens before the key is answered) or hidden at once. Tab,
  → and Esc are held only while something is shown, so a key after the grey text was hidden is the program's.
- `System::key_serial` (`crates/grayling-app`): a counter of the keys passed on. The loop notes it before each read and drops an answer
  whose request was made at an older number. Tab takes a word only when it fits the text as it is after the last key.
- **The loop and the keys are different threads**, so a suggestion worked out before a key could be drawn after it. `System::show_for(v, serial)`
  is checked under the hub's lock (the keys are passed on with it held): a suggestion for an older serial is not drawn (`false`), and the loop
  looks again.
- **Firefox's composition end**: the engine sends the cut grey text again 40 ms after the letter (`Out::Again`, only if still wanted) and
  after a `Reset`, and twice more (250 ms, 800 ms: `REPEAT_LATER_MS`), because a slow toolkit handles the letter later and ends its composition
  after the first one; GTK is sent the same text twice and shows it once. Without it the grey text was gone while Tab was still held for it.
- **`elsewhere` per box, not per context.** A browser has one input context for all the boxes of a page. A text with no beginning in common
  with the last one (or the same text with the caret more than 200 characters away) is another box: the hub gives it a new id, so the loop
  forgets `elsewhere` and asks again. A plain textarea next to a `grayling/web` box gets the input method's grey text without the window
  losing the focus.
- The cost of the host's `elsewhere` wait (docs/protocol.md): while a page's or Hydor's box was in use in the last 5 s, the input method's
  suggestion in any other program comes up to 120 ms later. `GRAYLING_TEST_TIMINGS=elsewhere_wait=0` turns it off (tests only).
- With the engine slowed down by `GRAYLING_IBUS_TRACE` (every event written to a file), GTK at 4 ms between keys once showed the grey text
  over text that GTK had not yet inserted, and once lost typed letters. The trace is for looking, not for runs.

### A box whose program tells no text (Chrome, Electron): the text is put together from the keys

A box is **blind** when the program has no `IBUS_CAP_SURROUNDING_TEXT`, or has it and sent no `SetSurroundingText` although four letters
were passed on (`SILENT_LETTERS`) and 1.5 s have passed since the first of them (`SILENT_AFTER`: Firefox on a slow computer sends its first
text long after its first letters, and must not be taken for a program that tells none: it would get the popup). The engine then puts the text
together from the keys it passes on (`typed.rs`):

- The model, `Typed`: the letters, spaces and Backspaces that passed, in memory only, at most 2,000 characters (older ones fall off the
  front), for the box that has the focus. It starts from nothing at `FocusIn`, and starts again after everything that changes the text or
  the caret unseen: `Reset`, arrows, Home/End/Page keys, Delete with nothing known after the caret, any Ctrl/Alt/Super shortcut, a paste,
  Return or Escape that passed. It is dropped at `FocusOut`, at a start and when Grayling is paused. It is never written to the trace (the
  trace has counts: `blind=`, `keys_passed=`).
- Nothing is suggested before the model holds the beginning of a word it can be sure of: only after a space or a sentence mark was typed in
  it. The first word of a box, and any word after a click, shows nothing. Dead keys and Compose count as letters.
- No `after` is known: grey text only, no chip inside a text, no fix of a word typed wrong (the loop asks with `fix_typos` off), and → is
  passed on (it ends the model).
- Requests carry `"partial": true` (docs/protocol.md). The host's `elsewhere` rule then matches when the other client's text *ends with* the
  partial one, so a `grayling/web` box in Chrome still shows once. The bag takes from a partial box only sentences typed from their first
  letter.
- A box is "left alone" (not editable) when the engine cannot know its text: a blind box until a word is known from its first letter; counts
  that do not fit the text (a client counting UTF-16 units); after a key whose effect is unknown until the program says its text; and when
  no text came within 300 ms of a key (`DEAF_AFTER`).

### Pre-edit or popup: the grey word must never become text by itself

A suggestion that turns into the person's text without Tab is the worst thing the input method can do, so for each program (X11, Docker,
IBus 1.5.29) the text was read back after the grey word was showing for `Hello ques` and: **a** the window lost the focus, **b** another box
of the window was clicked, **c** the same text was clicked, **d** Left, Home, Escape, **e** a tab was switched and back or the window
closed, **f** the input source was switched, **h** Ctrl+S, Ctrl+A, Ctrl+Return, **g** the engine was killed. The text must be `Hello ques`
every time. With the pre-edit forced (`GRAYLING_IBUS_SUGGEST=preedit`):

| Program | Result |
|---|---|
| GTK 3 (entry), Mousepad, gedit, Writer (GTK 3 plugin), GTK 4, Firefox | clean in every case (GTK 4 keeps the grey word drawn after Ctrl+S, Firefox after a tab switch) |
| Qt 5 and 6 | the grey word becomes text on a focus change (a) and a click (b, c); on closing the window |
| Chrome 158, Electron | the grey word becomes text on a focus change and a click; clean when the window is closed |

Left, Home and Escape are clean everywhere because the engine hides the pre-edit before it lets such a key through.

**The rule** (`hub::Suggest::popup`, `content::preedit_is_clean`): the pre-edit only where every case above is clean, that is when the
client is named by IBus's GTK module (`gtk-im:`, `gtk2-im:`, `gtk3-im:`, `gtk4-im:`), the program tells its text (blind boxes are not), and
it is not a WebKitGTK program (a short list of names, not measured, so not trusted). Everything else gets the popup: Qt, Chrome, Electron,
GNOME Shell, XIM, a client with no name or an unknown one, a program whose capabilities have no pre-edit. With this rule every case is clean
in every program. The popup is the auxiliary text: the whole word and the next one, then the key (`questions about ⇥ Tab`), under the caret
like the typo chip. Letters typed through the suggestion keep it while the whole word does not change; Esc hides it; Tab takes it once.
`GRAYLING_IBUS_SUGGEST=preedit|aux` forces one way (tests; not a setting).

Why the popup is better wherever the pre-edit is not known clean: on GNOME a pre-edit reads as the person's own text (underlined, no grey),
which makes Tab a surprise; Chrome on Wayland loses a letter typed through the pre-edit (`Hello que` + `s`,`t`,`i` gave `Hello quesi`) and
keeps the word as text when the window loses the focus; Qt 6.10 on Fedora keeps the pre-edit drawn after the focus left. The popup is not in
the text at all.

**A click with no key before it.** A toolkit's `Reset` right after a key is its own (Firefox sends one on almost every key, also while the
engine takes it for blind: it does not restart the text put together); one with no key in the last 250 ms (`RESET_IDLE`) is a click or another
move of the caret that nobody tells. The engine then hides what shows and does not
know the box until the program says its text again. It cannot rescue Qt's or Chrome's pre-edit (they commit it on the mouse press, before
the engine hears of it), which is why those use the popup.

**The first text after the engine went blind** (a program that does send text, only late) is believed only if it ends with the letters put
together since; an older one is ignored (`surrounding text ignored` in the trace) until one that has them comes. Believing it put the box back
to the text of five letters in, and a word was shown for that.

### Trust

- **Dead keys.** docs/design.md says keys pass through and the engine knows only the text of the box. Compose is the one place where the
  engine reads more: a dead key or `Multi_key` starts a sequence (a few keys, in memory), the next keys are taken until it ends, and what it
  makes is typed into the program. Nothing else about a key is kept. A secure box still composes (typing é in a password is typing). The
  alternative, an engine that never composes, would take dead keys away from GTK users.
- **Blind boxes.** The text put together from keys is the text the program would have told the engine, so what is read is unchanged. It is
  in memory only, for that box, bounded and forgotten as above, never in the trace, never in a password input (Chromium gives none to the
  engine). docs/design.md "Trust" and PRIVACY.md say it. The alternative is leaving Chromium boxes alone.
- Purposes password, PIN and terminal, and the private hint, are `secure`: nothing is read or drawn there. No logging anywhere in the crate.

### Other decisions

- Mid-text suggestions are shown the same way (pre-edit or popup); marks cannot be drawn; the chip is shown only where Tab takes it.
- The grey of the next word is lighter (`#a8a8a8`); on a dark theme that is brighter, not dimmer. The person's `opacity` and `size` settings
  cannot reach a pre-edit.
- Letters typed through the pre-edit are matched by keysym → character (GDK's table for non-Latin layouts).
- **The space after a word Tab takes** (`space_after`, docs/suggestions.md) is added by the loop as part of the commit (`Out::Commit("tions ")`) and
  taken back by the input method itself as it sees the key: the loop tells the system which characters take the space back while nothing has happened
  since (`System::take_back`, from `Suggester::take_back_chars`), and `Hub::process_key` swallows such a key pressed against exactly that text and
  sends `DeleteSurroundingText(-1, 1)` and `CommitText(",")` in that order (its release is swallowed too); the loop then reads `questions,` and takes it
  for the space gone. Done after the key had passed (the loop's own `replace`, as for a typo) it lost the race in Firefox: the deletion reached the
  program before it had put the comma in (`questio,,`, found by `tools/e2e/once-ibus.mjs`; `tools/e2e/ibus.sh` step 1b: comma, period, a letter,
  Backspace, the setting off). **Where nothing can be deleted safely there is no space** (`Settings::space_after && !partial && fixes()` in the
  loop's gate): a blind box (the text is put together from keys) and LibreOffice's, whose `DeleteSurroundingText` takes one character too many; a space
  that could not be taken back would stay in front of every comma. The harness brain answers `about` after `questions ` (the next word, with
  the space of the first) and ` about` after `questions`.

## What was measured

**Which programs it works in** (`tools/e2e/ibus-apps.sh`: Ubuntu 24.04 in Docker, IBus 1.5.29, Xvfb, openbox, the harness brain
`GRAYLING_FAKE_LINK=1`; the engine's own trace says what it sent: counts and places, never a text or a key; November 2026). Pictures and the
generated tables are in `docs/e2e-ibus/apps/`. Tab takes the word once in every row but the last.

| Program | Shows as | A typo's word | Password field |
|---|---|---|---|
| GTK 3.24 (entry), Mousepad, gedit | pre-edit | sent, Tab puts it right | nothing (GTK entry) |
| GTK 4 | pre-edit | sent, Tab puts it right | nothing |
| Qt 5 (PyQt5), Qt 6 (PyQt6) | popup | sent, Tab puts it right | nothing (no purpose sent) |
| Firefox (textarea) | pre-edit | sent, Tab puts it right | nothing (10 keys reach the engine, purpose password) |
| Chrome 158, Electron | popup | none: no fix without the text | nothing: no key reaches the engine |
| LibreOffice Writer, GTK 3 plugin | pre-edit | none: no fix offered, suggestions stay | – |
| LibreOffice Writer, X11 plugin (XIM) | popup, **Tab not taken** | none | – |

The cursor's place is the rectangle the program sends with `SetCursorLocation`, in the window's own coordinates (only "there is one" is
used). A typo that the program corrects itself (Writer's autocorrect) cannot be told from the engine's.

**GNOME Shell on Wayland** (`tools/e2e/ibus-wayland.sh`: Ubuntu 24.04 with GNOME Shell 46, IBus 1.5.29, GTK 4.14, Firefox 161, Chrome 158,
PyQt6 6.6, gedit 46; Fedora 43 with GNOME Shell 49.10, IBus 1.5.33, GTK 4.20, Qt 6.10; pictures in `docs/e2e-ibus/wayland/`). With the rule
above every program gets the popup under the caret (Qt 6 on Ubuntu at the top edge of the window, the plugin's rectangle); Esc, Tab once,
typed through, the typo's word, passwords and the cursor's place are right. The cases that need a pointer (b, c) were not made there. gedit
46 and 49 draw a white current line under the dark theme in this headless session: gedit's look, not ours.

**Cost** (`tools/e2e/ibus-apps.sh --programs cost`, GTK 3 entry, the harness link): at rest 10 MB RSS (8 MB PSS), 7 threads; one key every
61 ms for 64 s (1,050 keys): 1.15 % of one core (the D-Bus thread 41 clock ticks, the loop 25, the timer of delayed requests 6). Blind boxes
were not measured separately: the extra work is an append to a string of at most 2,000 characters for each key.

**Chrome and Electron through the real host** (`tools/e2e/once-ibus.mjs --browser google-chrome|electron`, `GRAYLING_FAKE=1`): at 160, 70,
25, 8, 4 and 0 ms between keys the text is only ever what was typed, the grey text shows after the burst, Tab takes the word once; after
Backspaces it shows right; after Return, a paste or a click the first letters get none, and after a space it shows. A dead key then `e` is
`é` once. At 160 and 70 ms Chromium applied the engine's cut grey text about a millisecond before it handled the key passed on, so the
page's text was briefly `…que` + `tion` and settled right at once (GTK orders the same way); the checker counts only a wrong state that
stays more than 10 ms.

## How it is tested

- Unit tests in each module; `hub.rs` has the ones that need no bus (a manual clock).
- `tests/wire.rs`: **byte for byte** against what the real libibus and GDBus put on the wire. `tools/golden/ibus_wire.py` builds the objects
  with libibus (through `ctypes`, no C compiler) and writes `tests/golden/wire.json` (libibus 1.5.35; 1.5.29 gives the same bytes but for
  the hint attribute, which it refuses to build).
- `tests/bus.rs`: a fake IBus daemon on a peer-to-peer `zbus` connection and a text box that does what GTK does (answers
  `RequireSurroundingText`, applies commits and deletions), with the real loop and the harness brain: grey text, Tab, Esc, other keys,
  letters typed through, password/PIN/terminal, fixes after emoji and combining letters, focus moves, two engines, dead keys, the menu.
  `tests/blind.rs` is the same for blind boxes.
- `tests/stale.rs`: the property test of "no stale word": the real loop on `IbusSystem` with a manual clock, a program that types, deletes
  and sends its text before each key (as GTK does) and on request, snapshots in any number and late, and the host's answers in any order and
  late. After every step what shows is a continuation of the word the program's text really ends with, and everything the engine types
  completes the word as it is. 300 seeds of 160 steps; it fails if the serial hook or the advance is removed.
- `tools/e2e/ibus.sh` (`.github/workflows/e2e-ibus.yml`): a real `ibus-daemon` (1.5.29 and 1.5.35), a real GTK 3 entry and text view, Xvfb,
  `xdotool`, bursts of 8, 4 and 0 ms between keys (`check_events.py` reads the box's own log of every change: nothing doubled or stale at
  any moment); the grey word never becomes text on a click, Left, Home, another window taking the focus, Ctrl+A and Ctrl+Return; a fake
  `org.a11y.Bus` (`tools/e2e/a11y_bus.py`) for the screen-reader checks. Pictures in the dark theme: `docs/e2e-ibus/ibus-1.5.29` and
  `ibus-1.5.35`.
- `tools/e2e/ibus-apps.sh`: the table above and all cases a–h for every program (`leave.md`); `tools/e2e/ibus-wayland.sh`: GNOME Shell on
  Wayland on Ubuntu 24.04 and Fedora 43 (the images `ibus-wayland.Dockerfile`, `ibus-wayland-fedora.Dockerfile`).
- `tools/e2e/once-ibus.mjs` (Firefox, Chrome, Electron; the real host with its stand-in engine, docs/notes-once.md): plain textarea at 25,
  8, 4 and 0 ms between keys, `elsewhere`, and the scenario `leave` (a new window, another box, a click, Left, Home, Escape, a tab switch,
  Ctrl+A, Ctrl+Return: the page's text after a second). The host is warmed up before the first scenario (its first answers are `starting`),
  and a test that presses Tab for a `grayling/web` box waits for the page's word (up to 3 s) instead of pressing after a fixed time: the
  page asks after the burst, and a slow answer leaves nothing to take. Every other wait for what a test checks is in the page's or the box's
  own report, never a fixed time: the grey word after a burst (up to 15 s), the paste in the page's value and the clipboard in `xclip -o`
  (xclip is installed in the job), the box's text before its pre-edit in `ibus.sh`; `check_events.py` allows a pre-edit that is ahead of the
  box (GTK inserts the letters later, on a slow computer many later), never one behind it. The slow runner is reproduced with
  `docker run --cpus 0.5` (six at once); the job passes `--trace` and keeps the engine's trace (counts and places, no text) in its logs.

## Plasma (not run)

From Plasma's and IBus's own pages ([Plasma 6 and IBus](https://discuss.kde.org/t/ibus-issue-with-wayland/3680), [KDE bug
482055](https://bugs.kde.org/show_bug.cgi?id=482055)). This is an IBus engine, not an fcitx5 one; a person on Fcitx 5 has to change to IBus.
On Wayland: System Settings ▸ Keyboard ▸ Virtual Keyboard ▸ **IBus Wayland**, with `GTK_IM_MODULE` and `QT_IM_MODULE` unset. On X11:
`GTK_IM_MODULE=ibus`, `QT_IM_MODULE=ibus`, `XMODIFIERS=@im=ibus` and `ibus-daemon -drx` at login. Then `ibus-setup`: Input Method ▸ Add ▸
Other ▸ Grayling (keep the keyboard layout in the list), log out and in, and choose Grayling with IBus's shortcut or tray icon (Plasma's own
layout switcher does not switch IBus engines). `grayling-ibus setup` only prints these steps on Plasma, Cinnamon, MATE and others; GNOME is
done with `gsettings`. The settings page adds one line for Plasma.

## Known limits and open questions

- **The popup needs a panel.** It is drawn by GNOME Shell and by `ibus-ui-gtk3`. On KDE Plasma and desktops with no IBus panel it may not be
  drawn, and then Qt and Chromium show no suggestion at all (nothing wrong in the text). Whether Plasma draws the auxiliary text (kimpanel
  does, as a list), and which client name KWin gives the engine, is not known. A fallback (a candidate list, or the pre-edit where it is
  known clean there) is not built.
- Clicks in Qt and Chrome on Wayland (cases b, c) are not tested; X11 has them.
- The typo chip's delivery is tested (the engine sends it, the daemon routes it to the panel) and Tab applying the fix is tested in every
  program, but `ibus-ui-gtk3` drew no window for it under Xvfb, so there is no picture of the chip. GNOME Shell shows it in its input-source
  popup.
- Blind boxes lose the beginning of a text on a click, an arrow or a paste, so a person who clicks into the middle of a word gets no grey
  text for it. Chrome's accessibility tree could give the text (the desktop app does that on Windows and macOS) but it is off in Chromium on
  Linux unless a screen reader asks for it.
- Layouts with a variant (`us+intl`, …) and GNOME Shell: the engine's layout is `default`; whether the Shell keeps the person's variant when
  it switches to an IBus source is the Shell's.
- `Ctrl+Shift+U` (Unicode by hex) and emoji entry are not done by the engine; toolkits that do them themselves are not affected.
- A client counting the surrounding text in UTF-16 units leaves the box alone when the cursor does not fit the text; one that fits but is
  wrong (text with emoji) would misplace a fix. The fix is checked against the text the loop read, not against the unit.
- A layout whose keys type several characters, or an engine on top of another (Japanese, Chinese), is not supported: IBus runs one engine at
  a time.
- `grayling-desktop --settings [page]` (the menu's and the IBus setup button's) is the desktop app's (docs/notes-shell.md); the app reads
  this program's `status --json` and runs its `setup`.
