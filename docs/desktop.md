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

## Settings (`<data>/desktop.json`, only what differs)

`enabled` true · `paused_until` 0 · `precision` 0.2 (0.2–0.6) · `next_word` true · `mid_text` true · `fix_typos` true · `space_after` true (a space after a word that Tab or → takes, taken back when punctuation is typed next; not where nothing can be deleted safely) · `learn` true · `text_around` true (read the text shown before the box: the models read it to suggest and the bag keeps it with the sentences learned from; off: neither) · `with_screen_reader` false (suggest while a screen reader runs, and say each suggestion aloud; off: the app is quiet then) ·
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
`AXEnhancedUserInterface`, once. Keys: `RegisterEventHotKey` without modifiers. Typing: `CGEventKeyboardSetUnicodeString` posted to the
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
timeout so that a hung program costs nothing. Keys: `RegisterHotKey` without modifiers on a message-only window. Typing: `SendInput` with
`KEYEVENTF_UNICODE`. Replacing: select the range, then type, else Backspace. Overlay: layered windows (`WS_EX_LAYERED | TRANSPARENT |
TOPMOST | NOACTIVATE | TOOLWINDOW`) drawn with DirectWrite, per-monitor DPI aware. No hook of any kind. Screen reader: `SPI_GETSCREENREADER` (what NVDA and JAWS set with `SPI_SETSCREENREADER`) or Narrator's `RunningState` (`HKCU\Software\Microsoft\Narrator\NoRoam`),
both cheap reads on the loop's thread; an announcement is `UiaRaiseNotificationEvent` (`ActionCompleted`, `ImportantMostRecent`) on the host provider of the overlay's grey window, raised on the
overlay's thread. A contrast theme (`SPI_GETHIGHCONTRAST`): the grey text in `COLOR_WINDOWTEXT` at no less than 0.85, chips in `COLOR_WINDOW` and `COLOR_WINDOWTEXT` with a 2 px border and no shadow,
marks in `COLOR_HOTLIGHT`. Animations off (`SPI_GETCLIENTAREAANIMATION`): the overlay never animates, so nothing changes.

## Linux: an IBus input method

`grayling-ibus` (zbus): factory and engine on IBus's own bus. Keys pass through (`ProcessKeyEvent` answers false) but Tab, Esc and → while
something shows, and the dead keys and the Compose key, which GTK and Qt leave to an engine (`apps/ibus/src/compose.rs`). The text comes
from `SetSurroundingText`; a program that sends none (Chrome, Electron) gets a text put together from the keys that pass (in memory, for
that box only; docs/design.md "Trust"), with grey text only and no fix of a word typed wrong. The content type says password, PIN, terminal
or private (left alone). Where the suggestion shows depends on the program (`hub::Suggest::popup`): in GTK programs and Firefox it is the
pre-edit text with the caret before it (grey foreground, and the prediction hint where IBus knows it); in Qt, in Chromium and Electron, on
GNOME's Wayland session and wherever the pre-edit is not known to stay out of the text, it is the panel's popup (the auxiliary text:
`questions about ⇥ Tab`), because a pre-edit can turn into text without Tab there. The typo chip is the auxiliary text (`Tab: definitely`)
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
