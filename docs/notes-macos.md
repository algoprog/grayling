# Notes on the macOS system (`crates/grayling-macos`)

Written on Linux against Apple's documented APIs (objc2 0.6, objc2-app-kit 0.3, objc2-application-services, objc2-core-graphics, Carbon through
a small `extern "C"` block), and checked with `cargo clippy --target aarch64-apple-darwin` and `x86_64-apple-darwin`; **nothing here has run on
a Mac yet**. This file says where Apple's API cannot do what docs/desktop.md asks and what was chosen instead, and what to look at first when
`tools/e2e/macos.sh` runs on GitHub's Macs (`.github/workflows/e2e-macos.yml`). Open questions are at the end.

## How it is laid out

| File | What |
|---|---|
| `src/logic.rs` | all the arithmetic and rules, with no Apple API in them (compiles and is tested on every system): UTF-16 windows that never cut a surrogate pair, the `TextMap` from the loop's text back to positions in the program's text (zero-width letters dropped, U+FFFC a space), the replace plan, the 20-unit pieces, caret sanity, the coordinate flip, what a text box is, the browser list, event dedupe |
| `src/mac/ax.rs` | the safe wrapper over `AXUIElement`, `AXValue`, `AXObserver` (0.25 s timeout on every element, every error code named, `multi` = one call for several attributes) |
| `src/mac/reader.rs` | probing the focused element, the three ways to the text (range, value, markers), caret rectangle, font, rectangles of spans, selecting |
| `src/mac/worker.rs` | the Accessibility thread: a run loop of its own, the observer, a queue with a run-loop source, the safety poll, reads, typing, replacing |
| `src/mac/system.rs` | `MacSystem` (the `System` impl), the `NSWorkspace` observers (main thread), the permission watcher |
| `src/mac/hotkeys.rs` | Carbon `RegisterEventHotKey` (main thread) |
| `src/mac/post.rs` | `CGEvent` typing and passing keys on |
| `src/mac/overlay.rs` | the panels (main thread) |
| `src/mac/main_thread.rs` | `MainThread::post` / `run`: the main dispatch queue, never waiting for good |
| `src/mac/report.rs` | `Report`: technical facts as JSON lines for the harness (never a text) |
| `examples/harness.rs` | the harness (real loop, real `MacSystem`, fake brain, a `Tap` that prints what the loop asks) |
| `tests/smoke.rs` | what can be checked without permission |

Threads: the loop's thread calls `System`; the **main thread** (the one running `NSApplication`: the Tauri app's, or the harness's) holds the
overlay, the hotkeys and the workspace observers; the **Accessibility thread** holds the observer and answers through a queue. Work for the
main thread goes through the main dispatch queue and is *never waited for without a limit* (a quit that joins the loop's thread from the main
thread would otherwise deadlock: `MainThread::run` has a time limit, `post` does not wait).

## Where Apple's API cannot do it, and what was chosen

* **Composing (an input method is composing).** `NSTextInputContext` cannot be read from outside the program. The only outside view is
  `AXMarkedTextRange`, which AppKit text views do not publish (and web content does not either); it is read where it exists (one of the four
  attributes of the combined call) and `composing` is `true` when it has a length. In practice, for Japanese/Chinese/Korean input
  **`composing` will mostly be `false` while composing**. What protects the person: composing text is in the box's value as marked text, so the
  loop's growth rules see it as typed text and the suggestions are of little use there, but they would show. If this is seen to be a problem on
  a real Mac, the loop could leave a box alone while the text before the caret ends in a character of a script that is typed with an input
  method and the selected input source is not a plain keyboard layout (`TISCopyCurrentKeyboardInputSource`, kind `TISTypeKeyboardInputMode`
  vs `TISTypeKeyboardLayout`): that is readable from outside, and is the best proxy. **Not done; to decide.**
* **Which way to type (insert).** Key events with a Unicode string (`CGEventKeyboardSetUnicodeString`, key code 0, no flags, pieces of ≤20 UTF-16
  units, down and up), from a private event source tagged with `kCGEventSourceUserData` = `'GRAY'` (and the same tag on each event), posted
  with `CGEventPostToPid`. Reason: to the program this *is* typing, so Undo takes it out as typing, a page gets `beforeinput`/`input`, and an
  input method or autocorrect sees ordinary characters. Setting `AXSelectedText` also puts text in native boxes, but several programs record it as
  a programmatic change (no Undo step, no events a page's script can see), so it is used only when a key event cannot be made at all.
  After posting, the thread waits (≤150 ms, polling `AXSelectedTextRange` every 4 ms) until the caret has moved by the text's length, so
  that the loop's read right after `insert` sees the new text. Where there is no range to look at (web content with markers only) it waits 30 ms.
* **Replace.** `AXSelectedTextRange` is set to the stretch and read back (must be the same); the word is typed over the selection (one Undo
  step, like selecting and typing); then the caret goes to the same place in relation to the text after (`caret_after_replace`). If the range
  cannot be set (or on the marker path) and the stretch ends at the caret or ≤8 characters before it: Backspaces (one per grapheme cluster
  of the stretch up to the caret), then the word and the characters that stood between the stretch and the caret, typed again. Else `false`.
  Before either, the selection and length are read again and must be those of the last read, else `false` (the person typed meanwhile).
* **Web content with text markers only.** Text, caret rectangle and the rectangle of a word *before the caret* (walking back with
  `AXPreviousTextMarkerForTextMarker`, at most 80 characters) are supported; `replace` there is the Backspace way only; the text before the caret
  is the text from the start of the element (a very long contenteditable is read whole each time: expensive, only where there is no range).
  `AXStartTextMarkerForTextMarkerRange`/`AXEndTextMarkerForTextMarkerRange`/`AXTextMarkerRangeForUnorderedTextMarkers`/`AXStringForTextMarkerRange`/
  `AXIndexForTextMarker`/`AXNextTextMarkerForTextMarker` are WebKit's names (Chromium implements the same); none is in a public header as a
  constant, so they are string literals in `ax.rs::names`.
* **The caret's rectangle** is that of the character after the caret (zero width at its left edge), else the one before (its right edge), else
  the zero-length range at the caret, else the insertion-point line's frame. Ambiguity AX cannot resolve: a caret at the end of a soft-wrapped
  line, after a space, belongs visually to either the end of the line or the start of the next; the character after the caret wins, so it is the
  next line's start when there is a character, else the end of this one. Sanity: height 6–200, not at (0, 0), inside the box's frame ±4 pt.
* **Font.** `AXAttributedStringForRange` of the character after the caret (else before): `AXFont` (`AXFontName`, `AXFontFamily`, `AXFontSize`) and
  `AXForegroundColor`. Safari and Chrome web content mostly give nothing: the grey text then uses the system font at 0.75 of the caret's height
  in the label colour. The family field carries `AXFontName` (the PostScript name, which `NSFont(name:size:)` takes), else the family.
* **Baseline.** AX gives a character's frame (the line box of the program's font), not its baseline. The overlay puts its own baseline at the same
  *share* of the frame's height as our font's ascent has of its line height (`logic::grey_top`). Exact for the same font, a point or two off for
  another. **Look at `pics/textedit-grey.png`.**
* **Coordinates.** AX is points, origin top left of the main screen (the one with the menu bar); AppKit bottom left. `logic::to_appkit` flips with
  the height of `NSScreen.screens[0]`. Several displays and Retina are points throughout (no scale factor needed).
* **Hotkeys.** `RegisterEventHotKey` with no modifiers for Tab, → and Esc, and Control for Ctrl+Space. Known limits: keys are not delivered while
  secure event input is on (`IsSecureEventInputEnabled`, reported in `hotkey` lines); macOS 15 stopped honouring hotkeys that use *only* Option
  or Option+Shift, which are not ours; another program may hold the key (`hotkey_refused` with the OSStatus, reported once per key until it works).
  A swallowed key is typed to the program with `CGEventPostToPid` (Right gets the arrow flags real arrow keys carry). Whether every program takes
  a posted Tab as it takes a real one is to be seen (TextEdit and Safari are in the e2e test).
* **Observing.** `AXFocusedUIElementChanged`, `AXFocusedWindowChanged`, `AXMainWindowChanged` on the application; `AXValueChanged`,
  `AXSelectedTextChanged`, `AXUIElementDestroyed` on the focused element; `AXWindowMoved`/`AXWindowResized` on the focused window. Web content
  that sends few of these (Chromium before it is switched on; some Electron programs) is caught by the **safety poll** every 350 ms: it asks
  for the focused element, and for the selection and length of the box, and calls a difference a change. It reads no text.
  Scrolling has no notification: the loop's own 100 ms caret refresh while something shows follows it.
* **Chromium and Electron.** `AXEnhancedUserInterface` is set once per pid on the browsers in `logic::CHROMIUM_BROWSERS` (Chrome with its beta, dev
  and canary, Chromium, Edge, Brave, Vivaldi, Opera, Arc, Dia) and on nothing else (it makes other programs animate windows differently);
  `AXManualAccessibility` once per pid on programs that carry `Contents/Frameworks/Electron Framework.framework`. The result of each (an
  `AXError`) is reported as `enable`. Firefox is not on the list: it builds its tree when an AX client is present.
* **Secure.** `AXSecureTextField` (subrole or role) and `IsSecureEventInputEnabled`: in both the box is reported `secure` with **no text read at all**.
* **The overlay's level** is `NSModalPanelWindowLevel` (8): above normal and floating windows, below the menu bar (24). A text box in a window of
  a higher level (a system sheet, Spotlight) would have its suggestion behind it. Panels: `canJoinAllSpaces | stationary | fullScreenAuxiliary |
  ignoresCycle`, `ignoresMouseEvents`, not `hidesOnDeactivate`, excluded from the Window menu, `accessibilityElement = false` for panel and view,
  sharing type left alone (so `screencapture` sees them: the e2e pictures). "Not in the window list" is taken as *the Window menu and
  Cmd-` cycling*; the panels are in `CGWindowListCopyWindowInfo` on purpose (that is how the e2e test finds them and how a screen recording
  shows them).
* **Light and dark.** The chip is drawn in `drawRect:` with dynamic system colours (`controlBackgroundColor`, `separatorColor`, `labelColor`…),
  which resolve under the view's effective appearance; nothing is tested against a dark appearance yet (the e2e runs light).
* **Flicker.** One panel per kind, updated in place (`setFrame:display:` and a repaint); `orderFrontRegardless` only for a panel that was hidden.
  `show` of an identical `DrawSpec` is dropped.

## The e2e test and what is guessed in it

* **TCC.** The script prints `.tables`, `.schema access` and the rows it cares about before and after. Rows are inserted with *named columns*
  (service, client, client_type, auth_value, auth_reason, auth_version, indirect_object_identifier_type, indirect_object_identifier, flags,
  last_modified), so the columns that differ between macOS versions (`boot_uuid`, `last_reminded`, `pid`…) keep their defaults. Guesses: that
  `csreq` may stay NULL for a path client; that `kTCCServiceAppleEvents` rows work without `indirect_object_code_identity`; that `killall tccd`
  is enough for it to re-read. If the harness reports `trusted: false`, the first thing to read is `tcc-after.txt`.
* **Input Monitoring and Screen Recording are not granted to the harness**: if the test passes, nothing the harness does needs them.
* **System Events `keystroke`** needs `osascript` (the process that sends) to be allowed Accessibility and Automation for System Events; the
  script grants both to `osascript`, the shells and the runner's parent processes.
* **Safari** is read back through the page: each test page sets `document.title` to the box's value on every `input` event, and the script reads
  `name of front document`, so *Allow JavaScript from Apple Events* is not needed. `autofocus` puts the focus in the field; if Safari leaves it in
  the address bar the first check says so (the focus line shows the role).
* **Overlay check.** `CGWindowListCopyWindowInfo` through JXA looks for a window of the harness at level 8; where JXA does not run the check
  prints `skipped`.
* The test texts may be printed (`GRAYLING_E2E=1`): "Please let me know if you have any ques…", "definately", "teh". Nothing else is.

## What to look at first on a real Mac

1. `trusted: true` in the harness's first line; else the TCC rows.
2. A `focus` line for TextEdit with `role: AXTextArea`, `text_box: text`, `observed: true`; the `read` lines: `path: range`, `caret_path: before`
   (caret at the end of the text), `font: true`.
3. `tap_show` lines with `yes: true`, `grey: true` and a caret rectangle; the picture `pics/textedit-grey.png`: is the grey word right after "ques"
   and on its baseline?
4. `armed` with `keys: tab,right,escape`; no `hotkey_refused`; a `hotkey` line for the Tab; then `insert` with `ok: true`, `landed: true`.
5. For the typo: a `replace` line with `way: select`, `ok: true`; if `way: backspace` the range could not be set.
6. Safari: the `focus` lines (`role`, `subrole`, `editable_ancestor`), `read` with `path` and `classes`.

## Open questions

1. **IME composing** (above): is `AXMarkedTextRange` ever there? Is the input-source proxy worth doing?
2. **`AXSelectedTextRange` on Safari's contenteditable** is element-relative and fine in WebKit; on Chrome it is relative to the editable root. Both are
   used the same way; the `read` lines will say if `path` falls to `value` or `markers`.
3. **`AXStringForRange` on very long text** in NSTextView is cheap, in some Electron programs it is O(n): the `ms` field of `read` will show.
4. **Sequoia and later: posting events to another pid** needs the PostEvent permission for the harness (granted in the script) and, in the app,
   Accessibility is said to be enough. If `insert` says `ok: true` and `landed: false`, the events were posted and not taken: that is the first
   thing to suspect.
5. **Stage Manager, full-screen Spaces, a second display**: the collection behaviour is set for them but is untested.
6. **The `NSWorkspace` observers need the main run loop**: in the Tauri app they will have it; if `System::start` is called before the run loop runs,
   `MainThread::run` waits at most one second and the observers are registered when the loop gets to them (reported as
   `main_thread_answered: false`).
7. **`x86_64`**: only checked (clippy); the e2e runs on arm64.
