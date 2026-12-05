# The desktop app

Suggestions in the text boxes of any program, on macOS, Windows and Linux. design.md says what it must never do ("Trust").

## The parts

| Where | What |
|---|---|
| `crates/grayling-app` | everything that is the same on each system: the loop, settings, which boxes, the bag of sentences, the provider of texts, counts. Pure Rust, tested with a fake system |
| `apps/desktop` | the Tauri app (tray, welcome and settings windows, updates) |
| `crates/grayling-macos`, `crates/grayling-windows` | the systems of macOS and Windows (reading boxes, overlay, hotkeys, typing); the app runs the loop on them |
| `apps/ibus` | the Linux input method (`grayling-ibus`), on the same loop |
| `grayling` beside it | the engine host, started when wanted (design.md, "One engine") |

```
 the program you type in
      │  accessibility events, the box's text and caret        ▲ text typed in, as the system types it
      ▼                                                        │
   System (macos, windows, ibus) ──events──▶ the loop (grayling-app) ──effects──▶ System
                                               │  Suggester (grayling-typing)      overlay, hotkeys, insert
                                               ▼
                                     the engine host (socket)
```

## The seam between the loop and a system

```rust
/// What the box with the focus is and holds, as far as it can be read.
pub struct BoxState {
    pub app: App,                  // { pid, bundle (macOS), exe (file name without .exe), name, wm_class }
    pub id: u64,                   // the same for the same box while it has the focus
    pub before: String,            // at most the 2,000 characters before the caret (or the selection)
    pub picked: String,            // the selected text ("" for none; only its first 200 characters matter)
    pub after: String,             // at most the 300 characters after it
    pub composing: bool,           // an input method is composing
    pub secure: bool,              // a password box, or the system says input is secure
    pub classes: Vec<String>,      // a web box's class list (grayling-box: it has suggestions of its own)
    pub title: String,             // the window's title: looked at for private windows, never kept
    pub caret: Option<Rect>,       // on the screen, in points or physical pixels as the system's overlay takes them
    pub bounds: Option<Rect>,      // the box: the grey text is cut at its right edge
    pub font: Option<Font>,        // family, size, colour, when the program says
    pub rtl: bool,
    pub editable: bool,            // a box that cannot be typed in is left alone
    pub own_suggestions: bool,     // the box says it completes inline by itself (ARIA autocomplete inline or both): left alone
}
pub enum Key { Tab, Right, Escape, CtrlSpace }   // CtrlSpace: the setting `accept` may name it
pub enum Event { Focus, Changed, Blur, Moved, Key(Key), Permission(bool), Sleep, Quit }
pub trait System: Send {
    fn start(&mut self, events: Sender<Event>) -> Result<(), String>;   // Changed and Moved may come often: the loop merges them
    fn read(&mut self) -> Option<BoxState>;                             // the box with the focus, now; None when there is none to read
    fn read_limit(&self) -> Duration { 250 ms }                         // a read takes at most this; longer is a hung program
    fn draws_without_caret(&self) -> bool { false }                     // may Shown carry `caret: None` with `bounds`? (macOS: a chip at the box)
    fn key_serial(&self) -> u64 { 0 }                                   // keys passed on so far, for a system that sees keys before the text changes (Linux)
    fn partial(&self) -> bool { false }                                 // `read` gives only the text the system could put together (Linux, blind boxes)
    fn fixes(&self) -> bool { true }                                    // may a word typed wrong be put right in this box? (LibreOffice: no)
    fn insert(&mut self, text: &str) -> bool;                           // at the caret, as typing would (so that Undo takes it out)
    fn replace(&mut self, b: &BoxState, start: usize, end: usize, word: &str) -> bool;   // byte offsets in before+picked+after
    fn show(&mut self, v: &Shown);                                      // grey text, chip, marks; Shown::default() hides it all
    fn arm(&mut self, keys: &[Key]);                                    // the hotkeys held now: [] releases them
    fn pass(&mut self, key: Key);                                       // types a swallowed hotkey into the program after all
    fn permission(&self) -> bool;
    fn ask_permission(&mut self);
    fn wanted(&mut self, on: bool) {}                                   // does the loop want suggestions in the program in front? (macOS undoes what it switched on in a program on `false`)
    fn stop(&mut self) {}                                               // release everything (hidden and disarmed already)
    fn screens(&self) -> Vec<Rect> { vec![] }                           // the screens' rectangles; a box outside every one is hidden (left alone)
    fn screen_reader(&self) -> bool { false }                           // a screen reader runs; cheap, asked every 2 s at most
    fn announce(&mut self, text: &str) {}                               // the screen reader says it, after what it is saying
}
```

`Shown` (`system.rs`) carries what to draw: the grey word and the next one (`mid`: a chip over the caret), the underlined marks and the
chip of a word typed wrong (as byte spans of `before + picked + after`), the caret, the box, the font, `size` and `opacity`. A system that
`draws_without_caret` (macOS) is handed a suggestion for a box whose caret cannot be read as `Shown { caret: None, bounds: Some(..) }` and draws a
chip just under the box's bottom-left corner (above its top-left when there is no room below); the keys are held while that shows. For any other
system such a box shows nothing and holds no key. A system
whose program does not answer a read within `read_limit` returns `None`; the loop also times each read, hides everything after a slow one
and waits (0.25 s, doubling to 4 s) before it reads again; a focus change ends that wait. A `None` for which the system says `unanswered`
(Windows: UI Automation gave up on the program, or it did not say what the box is, or gave no text for a box just read) counts the same,
except that a look at the caret's place keeps what shows for up to 1 s. A box that was being read and gives nothing at all is looked for
again after 0.3, 1, 3 and 7 s. A hotkey press is swallowed by the system; when the loop finds that the
suggestion is gone it calls `pass`, and the system types the key into the program (releasing its own hotkey meanwhile, so it does not
come back as an event). `grayling-app`'s `fake` module (feature `fake`) has a system and a link for tests, and a `Rig` that drives the
loop on a manual clock.

The loop runs on a thread of its own. Events are merged (at most one read every 8 ms); after a read it calls `Suggester::sync` and carries
out the effects: `Show` becomes `show` and `arm` (Tab when there is something to take, Esc and → as `Suggester` says), `Ask` a request to
the host with `tab` = the box's id, and so on. While something shows, the caret's place is read again every 100 ms (scrolling, a window
that moves): what shows follows it, or is hidden when the place cannot be read.

**A screen reader** (accessibility.md). The loop asks `screen_reader` at its start, at every `Focus` and every 2 s while anything could show (`SCREEN_READER_EVERY_MS`). While one runs and
`with_screen_reader` is off, the loop is as paused: it hides and releases every key in the same call, reads nothing, and tells the bag's follower nothing; `Handle::screen_reader()`
(`{ running, quiet }`, an atomic) tells the shell, which shows "Quiet while a screen reader is on". With the setting on, a suggestion that has stood unchanged for 0.7 s (`SPEAK_AFTER_MS`) is
said once through `announce`: the whole word (the letters typed and the grey rest of it) and the key that takes it ("questions, Tab"), or for a word typed wrong the right word, the typed one
and the key ("definitely, for definately, Tab"). Nothing is said while the typing goes on or twice for the same suggestion; hiding forgets it. The words are made by `Config::speech`
(`Box<dyn Fn(Spoken) -> String + Send>`, `Spoken::Word { word, key }` and `Spoken::Fix { word, typed, key }`; `key` is the `accept` setting, `None` for a chip that no key takes): the shell
gives them in the person's language (`plain_speech()` is English).

A box is left alone (policy.rs) when it is secure; when its program is left out (the person's list, and what comes with the app:
terminals, password managers, remote desktops and virtual machines, editors that complete code by themselves, programs with predictions of
their own (Edge, Word, Outlook: `Kind::OwnSuggestions`), spreadsheets (Excel, Numbers, Gnumeric, LibreOffice Calc: `Kind::Spreadsheet`, where
Tab moves to the next cell), the lock screen; the person may let terminals, remote desktops, code editors, programs with predictions of their own and spreadsheets in
again, never a password manager, a prompt or a lock screen); when its program is claimed, or it has the class `grayling-box`, or says it completes inline by itself
(`own_suggestions`: `Why::OwnSuggestions`); when its window's title says it is Google Docs, Sheets or Slides, Excel on the web or LibreOffice
Calc (`title_kind`: the app's name, in the eight languages, is a part of the title between separators and the last one before the browser's
own, so a page that only mentions it is not left alone; the title is compared and never kept); when it cannot be seen (`is_hidden`: its bounds
are under 40 × 10, or, where the system gives `screens()`, outside every screen: web editors such as Google Docs type into a hidden box
somewhere else, `Why::Hidden`); when it holds less than one character or is not editable; while paused.
Suggestions still work in private browser windows, but nothing typed there is kept.

## Learning: the bag

`bag.rs`. What the person typed in a box (the growth `Suggester` counts as typing, and the words it put in; never what was there,
pasted or dictated) is followed as a stretch of the box's text. When the stretch ends (the focus moves, the box empties, the caret
jumps, ten idle seconds), its sentences that have three words or more and are still in the box go through `clean`: dropped when they
hold a run of four digits, an `@`, `://`, `www.`, a word over 24 characters, a word that mixes letters and digits, or more than a third of
characters that are neither letters nor spaces. The rest wait in memory; from 40 on they are shuffled and written as one bag:
`<data>/bag/<number>.bag`, XChaCha20-Poly1305 with a key that the system's keychain keeps (`keyring`; a file only the person can read
where there is none, and the settings say so). No times, programs, windows or order within a bag; the file's time is set to the first
of its month. At most 200 bags of 64 KB; the oldest go. The settings show the sentences and delete one, all, or a month's.

**The text around the box** (the setting `text_around`, on). A system that can read what is shown before the box (a message answered, a question
above a field) says it in `BoxState::around`, at most its last 100 words. With the setting on, the loop sends the last `context_words`
(`grayling_protocol::CONTEXT_WORDS`, 100: what the engine host loads the engine with, and what the trainer is given as `--ctx-words`) of
it, and at most 2,000 characters, as the `reply` of every request, whatever the place of the box (`logic::request_of` gives a reply only in
a message box; the loop puts it in at the `Ask`); the engine reads a `reply` on every surface and frames it as the trainer does
(`<bos> <agent> reply <user> text`; a document that is given is read as before). With it off `around` is not used: no `reply`, nothing kept.

The follower holds the text around the box as of its last look (`Stretch::around`), and a finished stretch has it (`Finished::around`).
`Bag::add` cuts it again (`sentences::around_to_keep`: the last 100 words, then every sentence that `clean` refuses is dropped, one space
between the rest) and keeps it with each sentence of the stretch; the same text is one allocation in memory and one entry in the file
(`Sentence::around` is an `Arc<str>` of one set). A bag file's plain text is still the JSON list of the sentences when none has a text, else
`{"sentences": [...], "contexts": [...], "around": [index or null for each sentence]}`; both kinds open, so bags written before are read as
before (the file's first byte, the version, is the same). Deleting a sentence rewrites its bag with the texts that sentences still have;
the settings list a sentence with its text (`around`). Turning the setting off drops the text from what is followed and from what waits in
memory; the texts already in bag files stay until deleted, and are not used to learn from while it is off.

The app is a provider (protocol.md): asked for texts it decrypts the bags and writes `{"kind": "user", "text", "reply"}` lines for the
sentences kept with a text (the text as `reply`), and `{"kind": "doc", "text"}` lines for the others (with the setting off, all of them).

## Whole sentences (a preview)

Off when installed (`fix_sentences`, Settings → Suggestions → **Fix whole sentences (preview)**, offered only while the language model runs: the page
reads `status.correct` of the host). When the person finishes a sentence the engine corrects it (the protocol's `correct`, docs/protocol.md), and the
changed words are marked as a typo's are, with one chip that shows the corrected sentence. **Tab puts every change in at once, Esc dismisses it**, and typing
on hides it. The code is `crates/grayling-app/src/sentence.rs` (the `Corrector`, a pure state machine like the `Suggester`: no thread, no clock, no I/O) and
the loop's few lines in `run.rs` (`fix_observe`, `run_acts`, `refresh_shown`, `take_sentence`); `tests/sentences.rs` has its behaviour with a scripted answer.

- **A sentence is finished** when the text before the caret ends with a mark of a sentence (`. ! ? …` and those of other scripts: `。！？｡ । ۔ ؟ ። ៕ ။`, the Greek
  question mark U+037E, `‼ ⁇ ⁈ ⁉`), its closing quotes and brackets, and then a space or a line break, just typed (a few characters, never a paste) with the caret right after
  them and nothing after it changed. A sentence runs from the end of the one before (or a line break, or the start of the box) to its mark, at most 400 characters;
  what stood before it goes along (`before`, at most 300). A full stop after a short list of abbreviations (`Dr.`, `e.g.`, `vs.`, `z.B.` …, `sentence::ABBREVIATIONS`) ends nothing, nor does a mark with no space after it (`3.14`, `a.b`), and a sentence is asked about only when it has at least three letters and two words (or six letters). The full-width marks
  of Chinese and Japanese end a sentence without a space after them, as those languages are written. A sentence is asked about once per box
  (a hash is remembered, and one dismissed with Esc is not offered again anywhere), and a request for a sentence the person types into again is cancelled
  (`Link::cancel`; the engine drops it too).
- **What shows.** The marks are the answer's changed spans in the sentence as typed (`Shown.marks`, drawn as a typo's dotted line); the chip is
  `Shown.sentence: Option<SentenceChip>`: the corrected sentence, the stretches of it that changed, and the span of the box that Tab replaces (from the first change to the
  last, so that a long sentence with one change in it still replaces only that part). A correction is checked before it shows: edits in order, in bounds, no overlap, at most 24,
  no control character, a replacement of at most 200 characters, and the replaced text equals the answer's `text`; anything else shows nothing. The answer is shown only while the box is still as it was when asked (a space
  or a line break more is allowed, up to 8 characters).
- **One set per sentence** (`Corrector::sync_typos`, `Suggester::typo_fixes` / `drop_typos`). Once a finished sentence is waited on (`armed`: asked about, or, with the setting off, with
  `fix_typos` on, only waiting for typos), the words typed wrong that stand in it are joined with the engine's changes, whatever the order they came in (a mark can arrive after the answer,
  and the set is worked out again each time). The engine's change wins where it touches a word that has a mark of its own (an overlap, or an insertion inside it); the other fixes are added, in order
  of position, as edits of the same sentence, so the chip's text, its changed stretches and the span Tab replaces follow from all of them at once (offsets after an earlier edit are of the sentence as typed). A word still
  being typed (`open`), one outside the sentence, one whose text is not what the mark says and a replacement with a control character are left out. With no change from the engine (none, or `NothingToFix`) or with the setting off,
  the sentence shows as a set only when **two or more** words typed wrong are joined; with one the chip of the word is as before. Tab replaces it all as one change and the marks go with the text; Esc dismisses the sentence and drops every mark of it
  (the joined ones and those the engine's changes cover: `Showing.typos`, `covered`) so that no chip of a single word comes back, and what is dropped is not marked again in the session (`kept`, nothing is saved as a kept word).
- **Precedence.** While a sentence shows it has Tab and Esc (`sentence_keys`: the key `accept` names, whichever it is, and Escape; → stays the program's); the next-word suggestion and the chip of a single
  word wait, and come back when it is gone. A chip of a single word that was waiting under it comes back after Esc, with its own Esc.
- **Taking it.** Tab replaces the span with the system's own `replace` (the same call as the fix of a word: macOS selects the range through accessibility and types; Windows selects and types
  with `SendInput`; Linux's IBus engine deletes with `DeleteSurroundingText` and commits), as one change that Undo takes back; if it cannot, Tab goes to the program. What follows the sentence (the space, more text) stays.
- **Learning.** A correction taken is what the person accepted, so learning treats it as the fix of a word is (`Own::Replaced`): the words they typed in its place go out of what is followed and the corrected
  ones come in, as typed by them; nothing they did not type (the changes of the model) is learned as theirs apart from that. An Improve is the model's rewrite, not their words: the stretch ends and
  nothing of it is learned (`word: ""`). Dismissing teaches nothing (a typo's Esc keeps the word; a sentence's Esc does not).
- **The same exclusions as suggestions:** a password box, a program left out, a screen reader without `with_screen_reader`, composition in an input method, and a box whose text is only put together from keys or where
  deleting around the caret fails (`System::fixes`, `System::partial`). The setting off hides what shows, cancels what is out and releases the shortcut.
- **A screen reader** (with `with_screen_reader`) hears the corrected sentence once, after 0.7 s, and the key (`Spoken::Sentence`: "Corrected: …, Tab" and "Reworded: …, Tab").

### Improve

On request only: the shortcut `improve_shortcut` (and the tray item **Improve the last sentence**, `Control::Improve`) asks for the sentence that ends at the caret, or the one being written, to be rewritten
(`mode: "improve"`); the chip shows the rewrite as it is (nothing marked: it is not a fix of words), Tab puts it in, Esc dismisses it. With nothing to improve (no sentence, too long, the engine has none) nothing
happens and nothing is said. The shortcut is held (`System::improve_chord`) only while a box is read, the setting is on and the program is not left out; the tray item is enabled while the setting is on.

The setting is a chord written `ctrl+shift+meta+g` (modifiers in the order ctrl, alt, shift, meta; `meta` is the Command key, the Windows key, the Super key; one key: a letter, a digit, `f1`–`f12` or `space`), `""` for the
system's own (`crates/grayling-app/src/chord.rs`). One is refused when it would take a key that people type with or that a program is certain to want: no Ctrl and no meta key (Alt or Shift with a letter types a character
on many layouts), and Ctrl with Alt but without the meta key (that is AltGr on Windows and Linux layouts, and types letters there). The defaults:

| | default | why |
|---|---|---|
| macOS | Control+Shift+Command+G | Command+Shift+G is "Go to the folder" and "Find previous"; a third modifier is free |
| Windows | Windows+Shift+G | Windows+G is the Game Bar; with Shift it is nothing |
| Linux | Super+Shift+G | nothing on GNOME or KDE |

Settings shows the keys as the system writes them (⌃⇧⌘G, Shift+Win+G, Shift+Super+G) and changes them by pressing the new ones (the page names a key by its position, so Shift and Option do not change the letter).
macOS holds it with `RegisterEventHotKey` (id 5), Windows with `RegisterHotKey` (id 0x4710, no repeat), both released with the other hotkeys when the box goes; where another program has it the system's problem is `hotkey_refused`
and Settings says so, as for Tab. On Linux the input method has no hotkeys: `process_key` compares each key to the held chord (and only to it, keeping nothing of any key; docs/design.md "Trust"), swallows exactly that chord,
and sends `Event::Improve`.

### How each system shows it

- **macOS:** the overlay's chip (`place_chip`) with the sentence cut around its changes on whole words ("…", about 90 characters, `SentenceChip::excerpt`), the changed words bold, the amber bar of a typo (none for Improve) and the Tab key cap; the dotted lines are the typo's.
- **Windows:** the Direct2D chip (`ChipDraw`) over the caret with the changed words in semibold, and the dotted lines of the marks window. The system says `show sentence marks=N improve=…` when one shows (counts only; the e2e test reads it).
- **Linux (IBus):** the panel's auxiliary text `corrected sentence  ⇥ Tab` with styled stretches (the changed words in the colour of a typo's, underlined: `UpdateAuxiliaryText` with attributes); IBus cannot underline text that is already
  in the box, so there are no dotted lines there. Programs that send no surrounding text get none of this (as for a word typed wrong).

### How it is tested

The loop with a scripted answer (`tests/sentences.rs`, 23 tests: off by default, ask once, marks and one chip, Tab at the end and in the middle, Esc, typing on, a late answer, precedence, the exclusions, the setting off, Improve by the shortcut and the tray, learning,
the screen reader; and the set: words typed wrong joined with the engine's changes, Tab, Esc, two typos alone with the setting off or when the engine has nothing, one typo alone left as it is; the merge itself in `sentence.rs`'s unit tests: overlap, order, offsets after earlier edits, a mark that comes late), the real `HostLink` against an in-process host with the fake brain (`tests/host.rs`), the IBus hub (`apps/ibus`, the chip, the chord) and the shortcuts' codes on each system. On GitHub's computers, with the packed app and the host's fake brain
(`GRAYLING_FAKE=1`: it fixes a dozen misspellings, makes a lone `i` an `I` and the first letter a capital; Improve also rewrites `very good` as `great`): `tools/e2e/macos-app.sh`, `tools/e2e/app-windows.ps1` and, with the harness brain of `apps/ibus`, `tools/e2e/ibus.sh` type a sentence with errors and check that
the marks and the chip show, that Tab leaves the corrected sentence in the box, that Esc dismisses it and gives Tab back to the program, that Improve works on its shortcut, that nothing shows with the setting off (it is off when installed), that a sentence with a grammar slip and three typos is fixed completely by one Tab (macOS, Windows, Linux), that two typos alone are one chip and one Tab with the setting off, and that a password box never shows or asks anything. (On Linux the harness brain leaves `definately` and `teh` to the word check, so the chip joins the engine's changes with them.)

## Settings (`<data>/desktop.json`, only what differs)

`enabled` true · `paused_until` 0 · `precision` 0.2 (0.2–0.6) · `next_word` true · `mid_text` true · `fix_typos` true · `fix_sentences` false (a finished sentence is corrected, every change at once: a preview, off when installed; see Whole sentences) · `improve_shortcut` "" (the shortcut of "Improve the last sentence" as `ctrl+shift+meta+g`; "": the system's own) · `space_after` true (a space after a word that Tab or → takes, taken back when punctuation is typed next; not where nothing can be deleted safely) · `learn` true · `text_around` true (read the text shown before the box: the models read it to suggest and the bag keeps it with the sentences learned from; off: neither) · `with_screen_reader` false (suggest while a screen reader runs, and say each suggestion aloud; off: the app is quiet then) ·
`accept` "tab" ("tab", "right", "ctrl+space": which key takes the word) · `left_out` [] and `let_in` [] (programs by bundle or exe, over
the list that comes with the app) · `size` 1.0 and `opacity` 0.55 (the grey text) · `autostart` true · `check_updates` true (update automatically: look a few times a day, download at once, install while nobody is typing; only where the app updates itself; see Updates) · `language` "" (the settings
window's) · `welcomed` false. The host's own settings (model, learning schedule…) go through the host.

## Updates

Where the app updates itself (macOS and Windows installed from the download, and the AppImage; the Microsoft Store's copy and the deb and rpm packages are
updated by their own systems, and Settings says so), **it does so by default**, while the setting `check_updates` ("Update automatically", on) is on:

1. It looks at github.com (the latest release's `latest.json`) a minute after it starts, and then every four hours (`grayling_app::updating::CHECK_EVERY_MS`).
2. What it finds it downloads at once, and keeps in `<data>/update` (the updater's own signature check is made again when it is installed).
3. It installs it, and starts again, when **nobody has typed for five minutes** (`QUIET_MS`) and **no window of the app is in use** (the welcome while it is open;
   Settings while it has the focus). "Typed" is what the loop knows: the text of the box it read last changed (`Handle::last_change`; it keeps a hash of the
   text for that, nothing else). The app's own start counts as a moment of use. There is no keyboard hook and no system-wide input listener. On Linux, where the
   input method is another process, the app asks the engine host how many suggestions it has answered every ten seconds, and a count that moved is typing. Where the
   loop does not read (paused, a screen reader with the setting off, no permission) there is no typing to see, and an installation is not held back.
4. The app comes back as it was at sign-in (`--hidden`: in the menu bar or the tray, no window), and Settings → General says **"Updated to {version}"** with the version's
   notes (from `latest.json`) the first time it is opened (`updated` of the state, `<data>/updated.json`, `updated_seen`).

The plan is `crates/grayling-app/src/updating.rs` (pure; its tests give the times), what it asks for is done by `apps/desktop/src-tauri/src/updates.rs`, in the updater's
process (`grayling-desktop --updates check|download|install`). A failed look, download or installation is tried again after 15 minutes. With the setting off nothing
is looked at by itself; **Check for updates** still works and offers what it finds (Install and restart installs it, from the download kept or a new one).

## macOS

Accessibility permission (`AXIsProcessTrustedWithOptions`), nothing else: no Input Monitoring, no Screen Recording. A thread with a run
loop of its own holds an `AXObserver` on the active program (`NSWorkspace` says which): focused element, value, selected text, window moved,
element destroyed. Reading: `AXSelectedTextRange`, `AXStringForRange` around it (else `AXValue`), `AXBoundsForRange` (else the text-marker
versions for web content), `AXAttributedStringForRange` for the font; `AXSubrole` secure, `IsSecureEventInputEnabled`; `AXDOMClassList`. A
messaging timeout of 0.25 s, so a hung program costs nothing. Electron programs get `AXManualAccessibility`, Chromium browsers
`AXEnhancedUserInterface`, once. Keys: `RegisterEventHotKey` without modifiers (and, with whole sentences on, one with modifiers for Improve: id 5, `logic::chord_hotkey`). Typing: `CGEventKeyboardSetUnicodeString` posted to the
program; replacing: `AXSelectedTextRange`, then typing, else Backspace. Overlay: a borderless non-activating `NSPanel` per thing shown,
over all spaces and full-screen programs, mouse ignored. Chromium browsers and Electron programs only give their page content a tree (and rectangles) after
`AXEnhancedUserInterface` is set on the application: it answers `NotImplemented` and works, so the app asks until the attribute reads back true; meanwhile a
box whose caret has no rectangle gets the chip at the box. The chips (Hydor's look: opaque, 8 pt corners, hairline, soft shadow, an amber bar for a word
typed wrong, the Tab key cap) are drawn by the overlay; see [notes-macos.md](notes-macos.md).
Screen reader: `NSWorkspace.isVoiceOverEnabled`, looked at on the main thread once a second and kept in an atomic (the loop's
`screen_reader` never waits for it); an announcement is `NSAccessibilityAnnouncementRequestedNotification` posted on the application with priority medium, on the main thread. Increase contrast
(`accessibilityDisplayShouldIncreaseContrast`, read at each draw): the grey text at no less than 0.85, chips in the system's own colours with a 1 pt border; Reduce motion
(`accessibilityDisplayShouldReduceMotion`): the panels' animation is off.

## Windows

UI Automation (`IUIAutomation`): focus-changed handler; text-changed and selection-changed handlers on the box; TextPattern2 caret range,
else TextPattern selection; bounding rectangles (a range of one character when the caret's is empty; else the accessible caret `OBJID_CARET`,
else `GetGUIThreadInfo`); `IsPassword`; `ClassName` (a web box's class list), `AutomationId`. All on a thread of its own (MTA), reads with a
timeout so that a hung program costs nothing. Keys: `RegisterHotKey` without modifiers on a message-only window (and, with whole sentences on, one with modifiers for Improve: id 0x4710, `MOD_NOREPEAT`). Typing: `SendInput` with
`KEYEVENTF_UNICODE`. Replacing: select the range, then type, else Backspace. Overlay: layered windows (`WS_EX_LAYERED | TRANSPARENT |
TOPMOST | NOACTIVATE | TOOLWINDOW`) drawn with DirectWrite, per-monitor DPI aware. No hook of any kind. Screen reader: `SPI_GETSCREENREADER` (what NVDA and JAWS set with `SPI_SETSCREENREADER`) or Narrator's `RunningState` (`HKCU\Software\Microsoft\Narrator\NoRoam`),
both cheap reads on the loop's thread; an announcement is `UiaRaiseNotificationEvent` (`ActionCompleted`, `ImportantMostRecent`) on the host provider of the overlay's grey window, raised on the
overlay's thread. A contrast theme (`SPI_GETHIGHCONTRAST`): the grey text in `COLOR_WINDOWTEXT` at no less than 0.85, chips in `COLOR_WINDOW` and `COLOR_WINDOWTEXT` with a 2 px border and no shadow,
marks in `COLOR_HOTLIGHT`. Animations off (`SPI_GETCLIENTAREAANIMATION`): the overlay never animates, so nothing changes.

## Linux: an IBus input method

`grayling-ibus` (zbus): factory and engine on IBus's own bus. Keys pass through (`ProcessKeyEvent` answers false) but Tab, Esc and → while
something shows, the chord of Improve while whole sentences are on (compared only to it; nothing of any other key is kept), and the dead keys and the Compose key, which GTK and Qt leave to an engine (`apps/ibus/src/compose.rs`). The text comes
from `SetSurroundingText`; a program that sends none (Chrome, Electron) gets a text put together from the keys that pass (in memory, for
that box only; docs/design.md "Trust"), with grey text only and no fix of a word typed wrong. The content type says password, PIN, terminal
or private (left alone). Where the suggestion shows depends on the program (`hub::Suggest::popup`): in GTK programs and Firefox it is the
pre-edit text with the caret before it (grey foreground, and the prediction hint where IBus knows it); in Qt, in Chromium and Electron, on
GNOME's Wayland session and wherever the pre-edit is not known to stay out of the text, it is the panel's popup (the auxiliary text:
`questions about ⇥ Tab`), because a pre-edit can turn into text without Tab there. The typo chip is the auxiliary text (`Tab: definitely`), a corrected sentence the same with styled stretches,
and the fix replaces with `DeleteSurroundingText` and `CommitText`. The engine is listed as an input source; `grayling-ibus setup` puts the
component file where IBus looks (the system folder; the person's own folder and `IBUS_COMPONENT_PATH` without root), adds the source on
GNOME (gsettings), explains KDE, and keeps the person's layout. X11 and Wayland alike. Screen reader: `org.a11y.Status`
`ScreenReaderEnabled` on `org.a11y.Bus` (`/org/a11y/bus`, the *session* bus), asked once when the engine starts and then heard by
`PropertiesChanged` and `NameOwnerChanged`, in a thread of its own (`apps/ibus/src/a11y.rs`; `Hub::screen_reader` is an atomic). No session
bus, nobody owning the name, no property: false, with no wait (the name is never started to be asked). While it is true and
`with_screen_reader` is off the hub passes every key (but dead keys and Compose, which are the input method's job whatever happens) and
shows nothing. With the setting on a suggestion is said through Orca's remote controller (`org.gnome.Orca.Service.PresentMessage`, Orca 49
and later). `grayling-ibus status --json` has `screen_reader`, which the app's state uses. The panel's menu has Suggestions, Pause, Learning
and Settings: it is what always shows. [notes-linux.md](notes-linux.md) has what is known about IBus and the toolkits, and what is open.

## Windows of the app

Welcome (first start): what it does and what it never does, with the learning switch on and said plainly; the permission (macOS) or the
input source (Linux), noticed as it is given; the set-up with its progress, and a box to try it in. Settings: General, Suggestions, Programs,
Learning, Model, About. Dark and light; keyboard and screen reader first (labels, focus order, live regions for progress); in English,
German, Spanish, French, Portuguese, Greek, Japanese and Chinese.

The shell of the app (what it does, what was chosen, what is open) is described in [notes-shell.md](notes-shell.md) and [notes-ui.md](notes-ui.md); how to build it, in [apps/desktop/README.md](../apps/desktop/README.md).

## How it is tested

`grayling-app` with a fake system. On GitHub's computers, the packed app itself: TextEdit and Safari on macOS, Notepad and Edge on
Windows, a GTK text box under Xvfb with a real `ibus-daemon` on Linux: text is typed, a picture is taken with the grey text showing, Tab
is pressed, and what the program holds is read back. The engine host runs with `GRAYLING_FAKE=1` there (a brain that knows a few words).
