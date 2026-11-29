# Notes: accessibility

For maintainers. [accessibility.md](accessibility.md) says how Grayling behaves for people who use a screen reader, the keyboard, a contrast
theme, larger
text or less motion; [desktop.md](desktop.md) says how each system detects a screen reader and speaks (`System::screen_reader`, `announce`,
the loop's
quiet state, `Config::speech`). This file keeps what was chosen where those pages are silent, what is tested, and what is not known.

## Where the code is

- `crates/grayling-app` (`run.rs`: `SCREEN_READER_EVERY_MS` 2 s, `SPEAK_AFTER_MS` 700 ms, `Handle::screen_reader()`, `plain_speech()`);
  `words.rs` of the
  shell makes the spoken words in the person's language.
- macOS `mac/announce.rs` and `overlay.rs`; Windows `win/a11y.rs`; Linux `apps/ibus/src/a11y.rs`.
- Web: `packages/grayling/src/web/announce.ts` (`Announcer`, `ANNOUNCE_MS` 1,200 ms); the `grayling/react` hook uses it.
- The app's pages: the switch under Suggestions, the line on General, the tray's line and look, all in eight languages.

## Choices

- **Spoken text.** `Spoken::Word { word, key }` and `Spoken::Fix { word, typed, key }` carry the key as the setting `accept`; the shell
  gives its label in
  the person's language (Tab, "Right arrow", "Control Space"). A chip that no key takes (`tab: false`) has `key: None` and is said without
  one. The whole
  word is the letters typed (the end of the text before the caret) plus the grey rest; the next word is not said.
- **Nothing twice.** A suggestion is not said again while it stands. When it is hidden it is forgotten: the same word shown again later is
  said again.
  Typing the letters of the grey word keeps the whole word the same, so it is not said again.
- **Contrast.** Under Increase contrast or a contrast theme the next word (otherwise 0.6 of the strength) is also drawn at no less than
  0.85, and the
  chip's dim parts too: the hierarchy is given up for legibility.
- **Web.** Only what a key takes is announced: a fix whose Tab is the grey word's is not (the grey word is). The region is emptied when the
  suggestion
  goes, so that a screen reader does not read it later. A composition (`compositionstart`/`end` on the box) holds everything back.
  `announce` is on by
  default; a page with live regions of its own for the box may find the extra one noisy (`announce: false`). The chips are `aria-hidden`, as
  the grey
  text was.
- **Linux dead keys and Compose.** With a screen reader running and the setting off, "every key is passed on untouched" holds for Tab, → and
  Esc and for
  what is shown. Dead keys and Compose are still done by the engine, because the toolkits leave them to the input method (without it they
  would stop
  working for the whole session).
- **How soon the shell knows.** macOS and Windows: the loop asks at every focus and every 2 s, and the tray follows within a second more.
  Linux: the app
  asks `grayling-ibus status --json` every 30 s (3 s with a window open), so the app's line can lag; the engine itself hears the bus at
  once.
- **The quiet screen on a first start.** Before the welcome is finished the loop is not started, so `screen_reader.running` is false on
  macOS and Windows
  then.

## How it is tested

- Rust: `cargo test` of `grayling-app` (loop tests; a property test with 2,500 quiet steps: with the state "a screen reader runs" a key is
  never held, a
  box never read, nothing asked), of `grayling-ibus` (a hub with a screen reader, the property's parsing) and of the macOS and Windows
  logic.
- The app: `cargo test` in `apps/desktop/src-tauri` (tray lines, words, status json), `npm test` in `apps/desktop/ui` (logic, mock, axe in
  both themes and all
  languages) and in `packages/grayling` (a fake clock).
- Linux CI (`e2e-ibus.yml`): a fake `org.a11y.Bus` (`tools/e2e/a11y_bus.py`) on the test's session bus. With the screen reader on and the
  setting off,
  nothing shows and Tab stays Tab; with the setting on it shows; when the sign goes, as before.
- macOS CI (`e2e-macos.yml`): `defaults write com.apple.universalaccess voiceOverOnOffKey -bool true` **does** make `isVoiceOverEnabled`
  true on the
  runners (VoiceOver itself is not started). Nothing shows, no key is held, Tab stays Tab; with the setting on it shows and an announcement
  is posted.
- Windows CI (`e2e-windows.yml`): `SystemParametersInfo(SPI_SETSCREENREADER)` is accepted on the runners; the same checks, and that the UI
  Automation
  notification was raised without an error.

## Known limits and open questions

1. **Nobody has heard it.** No runner has a screen reader running with sound. That the calls are made and do not fail is checked; that
   VoiceOver,
   Narrator, NVDA and Orca say the words, and *after* what they are saying, is not. Doubts:
   - macOS: an announcement posted on `NSApp` of an accessory app that is not frontmost may be dropped by VoiceOver. If it is, the
     notification needs an
     element of the focused program or a panel of ours made accessible for the moment.
   - Windows: `UiaRaiseNotificationEvent` is raised on the *host provider* of a window that answers no `WM_GETOBJECT` itself. NVDA and
     Narrator listen to
     notification events of any element, but whether they accept one from a window that is not focused and has no provider of its own is to
     be tried. The
     alternative is a small provider of our own (`IRawElementProviderSimple`) returned for `WM_GETOBJECT`.
   - Linux: the Orca remote controller (`org.gnome.Orca.Service.PresentMessage`, [README-REMOTE-CONTROLLER.md][orca]) needs Orca 49 or
     later. With an
     older Orca, or another screen reader, nothing is said (the pre-edit or popup text is still shown). An AT-SPI announcement from the
     input method is the
     alternative.
2. NVDA and JAWS tell Windows with `SPI_SETSCREENREADER`; Narrator's `RunningState` is a registry value that Microsoft does not document.
   Both are read.
3. Switch Control, Voice Control and Braille displays are not "a screen reader" for these pages and are not looked at.
4. The overlay under a contrast theme or Increase contrast has no picture in the e2e runs (the runners' desktops use the default theme). The
   colours are the
   system's own, by name; looking at it on a real machine is open.

[orca]: https://github.com/pop-os/orca/blob/master_noble/README-REMOTE-CONTROLLER.md
