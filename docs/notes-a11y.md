# Notes: accessibility (what was built for docs/accessibility.md, what was chosen, what is open)

## What is in

- `grayling-app`: `with_screen_reader` (settings), `System::screen_reader` / `announce`, the loop's quiet state (as paused), `Config::speech`,
  `Handle::screen_reader()`; fake system and property test with the state "a screen reader runs" (never a key held, never a read, never an ask).
- macOS: `NSWorkspace.isVoiceOverEnabled` (cached once a second from the main thread), announcement by
  `NSAccessibilityAnnouncementRequestedNotification` (priority medium), Increase contrast and Reduce motion in the overlay.
- Windows: `SPI_GETSCREENREADER` or Narrator's `RunningState`, announcement by `UiaRaiseNotificationEvent` on the host provider of the grey window,
  contrast themes in the overlay (`SPI_GETHIGHCONTRAST`, system colours), `SPI_GETCLIENTAREAANIMATION` read (the overlay never animates).
- Linux (`grayling-ibus`): `org.a11y.Status` `ScreenReaderEnabled` on the session bus; quiet while it is true and the setting off; speaking through
  Orca's remote controller. `grayling-ibus status --json` has `screen_reader`.
- The app: `AppState.screen_reader`, the tray's line and look, the switch under Suggestions, the line on General, eight languages, the words of
  what is spoken (`words.rs`).
- `grayling/web` and `grayling/react`: the live region (`announce`), labels `suggestion` and `correction`, `Announcer` for `makeSuggester` users; the
  chips are `aria-hidden` (the grey text was).

## What was chosen where the page was silent

- **Spoken text.** `Spoken::Word { word, key }` and `Spoken::Fix { word, typed, key }` carry the key as the setting `accept` (the shell gives its
  label in the person's language: Tab, "Right arrow", "Control Space"). A chip that no key takes (`tab: false`) has `key: None` and is said without one.
  The whole word is the letters typed (the end of the text before the caret) plus the grey rest; the next word is not said.
- **"Nothing twice".** A suggestion is not said again while it stands. When it is hidden, it is forgotten: the same word shown again later is said again.
  Typing the letters of the grey word keeps the whole word the same, so it is not said again.
- **Contrast.** Under Increase contrast / a contrast theme the next word (otherwise 0.6 of the strength) is also drawn at no less than 0.85, and the chip's dim
  parts too: the hierarchy is given up for legibility.
- **Web.** Only what a key takes is announced: a fix whose Tab is the grey word's is not (the grey word is). The region is emptied when the suggestion
  goes, so that a screen reader does not read it later. Composition (`compositionstart`/`end` on the box) holds everything back.
- **Linux dead keys and Compose.** With a screen reader and the setting off "every key is passed on untouched" holds for Tab, → and Esc and for what
  is shown; dead keys and Compose are still done by the engine, because the toolkits leave them to the input method (without it they would stop working
  for the whole session).
- **How soon the shell knows.** macOS and Windows: the loop asks at every focus and every 2 s, the tray follows within a second more. Linux: the app asks
  `grayling-ibus status --json` every 30 s (3 s with a window open), so the app's line can lag; the engine itself hears the bus at once.

## What was tested where

| | |
|---|---|
| Rust | `cargo test` of grayling-app (loop tests, property test with 2,500 quiet steps), grayling-ibus (a hub with a screen reader, the property's parsing), macOS and Windows logic |
| Desktop | `cargo test` in the container (tray lines, words, status json), `npm test` in `apps/desktop/ui` (logic, mock, axe in both themes and all languages), `npm test` in `packages/grayling` (fake clock) |
| Linux, GitHub | `e2e-ibus.yml`: a fake `org.a11y.Bus` (`tools/e2e/a11y_bus.py`) on the test's session bus: nothing shows and Tab stays Tab; with the setting on it shows; the sign goes: as before. Passed |
| macOS, GitHub | `e2e-macos.yml`: `defaults write com.apple.universalaccess voiceOverOnOffKey -bool true` **does** make `isVoiceOverEnabled` true on the runners (VoiceOver itself is not started). Nothing shows, no key is held, Tab stays Tab; with the setting on it shows and an announcement is posted |
| Windows, GitHub | `e2e-windows.yml`: `SystemParametersInfo(SPI_SETSCREENREADER)` is accepted on the runners; the same checks, and that the UI Automation notification was raised without an error |
| Linux, shell | `docs/e2e-shell` is the shell's own run (not changed here) |

## What cannot be tested here, and is open

1. **Does anyone hear it?** No runner has a screen reader running with sound. That the calls are made and do not fail is checked; that VoiceOver, Narrator, NVDA
   and Orca say the words, and say them *after* what they are saying, is not. Particular doubts:
   - macOS: an announcement posted on `NSApp` of an accessory app that is not frontmost may be dropped by VoiceOver. If it is, the notification needs an element
     of the focused program (not reachable from here) or a panel of ours made accessible for the moment.
   - Windows: `UiaRaiseNotificationEvent` on the *host provider* of a window that answers no `WM_GETOBJECT` itself. NVDA and Narrator listen to notification events
     of any element, but whether they accept one from a window that is not focused and has no provider of its own is to be tried. The alternative is a small
     provider of our own (`IRawElementProviderSimple`) returned for `WM_GETOBJECT`.
   - Linux: the Orca remote controller needs Orca 49 or later (`org.gnome.Orca.Service.PresentMessage`, [README-REMOTE-CONTROLLER.md][orca]). With an older
     Orca, or another screen reader, nothing is said (the pre-edit text is still shown). An AT-SPI announcement from the input method is the alternative.
2. **NVDA and JAWS on Windows** say so with `SPI_SETSCREENREADER`; Narrator's `RunningState` is a registry value that Microsoft does not document. Both are read.
3. **Switch Control, Voice Control and Braille displays** are not "a screen reader" for the page; they are not looked at.
4. **Narrator and Increase contrast pictures.** The overlay under a contrast theme and under Increase contrast has no picture in the e2e runs (the runners'
   desktops are in the default theme). The colours are the system's own, by their names; looking at it on a real machine is open.
5. **The quiet screen on a first start.** Before the welcome is finished the loop is not started, so `screen_reader.running` is false on macOS and Windows then.
6. **`announce` on the web is on by default.** A page that has its own live regions for the box may find the extra one noisy: `announce: false`.

[orca]: https://github.com/pop-os/orca/blob/master_noble/README-REMOTE-CONTROLLER.md
