# Notes on the macOS system (`crates/grayling-macos`)

Written on Linux against Apple's documented APIs (objc2 0.6, objc2-app-kit 0.3, objc2-application-services, objc2-core-graphics, Carbon through
a small `extern "C"` block), and checked with `cargo clippy --target aarch64-apple-darwin` and `x86_64-apple-darwin`. It has run end to end on
GitHub's macOS 15.8 and 26.7 (arm64): see "What the real runs showed". This file says where Apple's API cannot do what docs/desktop.md asks and what was chosen instead, and what to look at first when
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

## What the real runs showed (GitHub macos-15 = 15.8.2 and macos-26 = 26.7.2, arm64; branch `mac-e2e`)

All 50 checks pass on 15 and 48 on 26 (the two skipped ones are the baseline measure of Safari's page on 26, see below). Facts learned, in the
order they were found:

* **A system dialog took the focus** in the first run: *"hosted-compute-agent wants access to control TextEdit"* (role `AXWindow`, subrole
  `AXSystemDialog`). The process macOS calls responsible for an Apple event was the runner's agent, not `osascript`. The script now grants
  `kTCCServiceAppleEvents` (and Accessibility, PostEvent) for *every client the two databases already know*, to System Events, TextEdit,
  Safari, Finder, Chrome, Notes and Terminal, in both databases, in one SQL file per database; and a background loop clicks *Allow* on any
  `AXSystemDialog` window every 2 s (`dialogs.log` says if it ever did; the AppleScript must not use `whose` on macOS 26).
* **`AXObserverAddNotification` right after activation answers `kAXErrorCannotComplete`** (the program is still starting), for the application's
  focus notifications and for the focused element's; and Chrome's accessibility switches too. They are now *pending* and tried again four times
  100 ms apart, then on every poll (350 ms), until they take (`observe`, `focus_observed` reports).
* **Hotkeys.** `RegisterEventHotKey` accepted Tab, Right, Escape and Control+Space (with no modifiers, Control for the last) on both versions,
  never refused (`armed` lines at start: `ctrl+space,escape,right,tab`). Tab fired as `hotkey` and was passed on correctly when nothing showed (a tab
  character in TextEdit).
* **Times** (the harness's log, `times` at the end of the script): one read takes a median of 1.5–1.8 ms, p95 7.6 ms (26) – 19.6 ms (15),
  worst 139–232 ms (the first read of Chrome after its tree was built). From the Accessibility "value changed" event to the grey text being
  handed to the overlay: median 3–5 ms, p95 98–148 ms (the 100 ms caret refresh and a slow first read). Hotkey to inserted text: 5–40 ms
  (`insert`, `waited_ms`).
* **The grey text is on the baseline**, measured on the pictures (`tools/e2e/baseline.py`: lowest row of the dark "es" before the caret against the
  lowest row of the grey "ti" after it): 0 px difference in TextEdit (15 and 26), Safari (15), Notes (15 and 26), 1 px in Chrome (a thicker
  anti-aliased row). Safari on 26: the page's own content is not in `screencapture` output in this VM (only the overlay and Safari's frame
  are), so the measure is skipped there; the code path is the same as on 15.
* **Dark appearance.** The first dark picture had the grey text and the chip's bold letters black on dark: `labelColor` had been resolved when the
  attributed string was built, outside `drawRect:`. The overlay now keeps text, font and a `Paint` and builds the attributed string inside `drawRect:`
  (`Op::Text`), so the dynamic colours follow the view's appearance. Light and dark pictures are in `pics/*-dark*`.
* **Safari** refused `file://` pages outside its sandbox ("Confirm the file to load" sheet): the test pages are served by `python3 -m http.server`.
  Its correction bubble ("sues" over "ques") is turned off with the `Web…Enabled` defaults. A password field is `AXTextField` with subrole
  `AXSecureTextField` (also in Chrome); a contenteditable is `AXTextArea`; `AXDOMClassList` is read (`grayling-box` found).
* **Chrome.** `AXEnhancedUserInterface` is in the application's attribute names and says it is settable, but setting it (as a boolean, and as the number
  1) answers `kAXErrorNotImplemented` (-25208) and `AXManualAccessibility` `AttributeUnsupported` (-25205), on this Chrome, both macOS versions.
  Without `--force-renderer-accessibility` Chrome's page content answers **zero rectangles** (`AXBoundsForRange` = `[x, y, 0, 0]` or `[0, 768, 0,
  0]`, no text markers), so **no grey text shows in a Chrome that has not been told by a screen reader**; the harness says so (`Chrome WITHOUT
  --force-renderer-accessibility: no grey text`). The same Chrome *with* the flag works: textarea (range path), contenteditable (the caret
  rectangle by text markers, `marker-before`), password (secure), `grayling-box`. The system also switches the mode off and on again when a
  Chromium browser gives no caret rectangle (`toggle_accessibility`, at most every 4 s): it did not help on this image. **To decide:** tell the person
  once (in the app's settings) that Chrome needs *chrome://accessibility → Native accessibility API support*, or find what turns the mode on
  (VoiceOver does it).
* **Text markers** are answered by the public C functions on the marker range (`AXTextMarkerRangeCopyStartMarker`…) and the parameterized
  attribute names *of the element or its web area*; Chrome's contenteditable has `AXSelectedTextMarkerRange` on the editable element itself
  and gives the first only through the C functions (the parameterized `AXStartTextMarkerForTextMarkerRange` failed there).
* **Notes** (a native rich text view, "On My Mac" without an account after *Continue* and *Cancel* of the iCloud sheet): grey text on the baseline, Tab
  takes the word. The *Welcome* and *Turn On iCloud* sheets are clicked away by name (`click_named`).
* **An empty TextEdit document** has no caret rectangle (`AXBoundsForRange` of the zero-length range is 14 pt above the box): there is nothing to
  suggest in an empty box anyway.
* **A hang of the whole step** was the dismisser loop holding the step's output open: its output goes to /dev/null and each step has a time limit.

## Round 2: a chip at the box, Hydor's chip, Chrome without the flag, the packed app (branch `mac-e2e`)

* **A chip at the box when the caret has no rectangle.** `System::draws_without_caret()` (default `false`; `true` for `MacSystem`) lets the loop hand over `Shown { caret:
  None, bounds: Some(..) }` (`crates/grayling-app/src/run.rs`, documented in `system.rs` and `docs/desktop.md`). The overlay draws the suggestion as a chip
  (the letters typed so far, the rest of the word in grey, the next word dimmer, the Tab key cap), anchored just under the box's bottom-left corner or, with no
  room below, just above its top-left, inside the screen; a typo chip whose word has no rectangle is anchored the same way (else over the caret). The keys are held
  exactly while something is drawn (the loop's `reconcile`, unchanged). Windows (`draws_without_caret` is its default `false`) shows nothing for such a box as
  before; `crates/grayling-windows` was not touched. Tested in the loop (`tests/loop.rs`: a grey word, a typo chip, and a typo typed letter by letter after a
  chip at the box was taken) and end to end: the harness drops the caret of every box read while `$OUT/no-caret` exists (`--no-caret-file`), and the script checks
  that the chip is under the box's bottom edge, at its left edge, that Tab is held and takes the word, and that the typo chip's fix goes in.
* **Hydor's look for the chips** (`overlay.rs`, `Op::Chip`): opaque ground (#1c2128 in the dark appearance, white in the light), 8 pt corners, a hairline border,
  the system's soft window shadow; a 3 pt amber (#f0b429) bar at the left for a word typed wrong (none for a suggested word); then 13 pt text, the changed letters
  semibold; then the Tab key cap (dim when Tab is not the chip's). Dark or light is read from the view's effective appearance when it draws. Pictures:
  `textedit-chip-zoom`, `textedit-chip-dark-zoom`, `textedit-box-chip`, `chrome-plain-chip` in /tmp/gray-mac-shots/round2. Compared with
  `packages/grayling/demo/screenshots/dark-3-typo.png`: same bar, word, key cap and ground; ours has no ×, and the corner and shadow are the system's.
* **Chrome without `--force-renderer-accessibility`, looked at with real runs** (`--probe-ax` of the harness, a fresh Chrome that nothing else asks, and
  `chrome://accessibility` photographed before and after):
  * A fresh Chrome gives **no focused element inside the page** (`AXFocusedUIElement` = `kAXErrorNoValue`) and **no rectangles** however long and however often
    it is asked (20 s, once a second: no change). `chrome://accessibility` says: *Native accessibility API support* and *Web accessibility* on, *Text metrics*
    ("the bounding box of arbitrary character ranges"), *Extended properties* and *Screen reader* off.
  * **Setting `AXEnhancedUserInterface` on the application element answers `kAXErrorNotImplemented` (-25208) and works** (Electron's switch does the same): the attribute
    reads back `true` at once; the page's focused element is there after 1–3 s, and the rectangle of the last character before the caret is a real one. After
    it `chrome://accessibility` shows *Text metrics*, *Extended properties* and *Screen reader* on ("Active assistive technology: None"). `AXManualAccessibility`
    answers `AttributeUnsupported` and is not needed; walking the tree (`AXRole`, `AXChildren`) before or after changes nothing.
  * So the system sets the switch once Chrome is the active program (retried until it reads back true, with the page's first seconds covered by the chip at the
    box), and **no longer toggles it off and on** (an earlier attempt at that "repair" made it worse: off dropped the tree again). Result in Chrome without the flag:
    textarea and contenteditable show a suggestion (at the caret, or as the chip at the box in the first seconds), Tab inserts, nothing shows in a password
    field (`AXTextField` with subrole `AXSecureTextField`), `grayling-box` is read. A contenteditable's rectangles come through text markers (`marker-before`), the
    ranges of the element answer zero rectangles.
* **The packed app** (`.github/workflows/e2e-app-macos.yml`, `tools/e2e/macos-app.sh`, shared helpers in `tools/e2e/macos-lib.sh`). It builds the pages, stages the
  engine host, builds `Grayling.app` with the pinned Tauri CLI as `release.yml` does (unsigned: ad hoc), grants Accessibility and PostEvent by the bundle identifier
  `com.algoprog.grayling` (client_type 0, with the code requirement of the ad hoc signature, `csreq -r=`) in both TCC databases, starts it with `open --env
  GRAYLING_FAKE=1 --env GRAYLING_HOME=… --env GRAYLING_E2E_REPORT=…` and repeats the main checks of `macos.sh` against it. `GRAYLING_E2E_REPORT` (added to
  `apps/desktop/src-tauri/src/engine.rs`) makes the app write what its macOS system reports as JSON lines (technical facts only), which is how the script sees what
  the app did. Checks: the real pages and host are in the bundle; first start without `desktop.json` shows the welcome window; a start by a person with `welcomed`
  opens Settings, `--hidden` shows no window; the host is started and lists `desktop`; grey text, baseline, Tab, a typo chip and Tab, Esc, no key held with
  nothing showing, Tab with nothing showing reaches TextEdit; nothing in Terminal; a password field is secure; `grayling-box`; pause by editing `desktop.json`
  (`paused_until`: nothing shows, no key held; edited back: it shows again); `--settings general`; quit ends the app, and a Tab right after goes to the program
  (no hotkey held). Costs and pictures below.
* **What the app costs** (hidden, welcomed, 20 s after the start; `ps` RSS and `footprint`; CPU from `top -l`, first sample left out): macOS 15.8: app process
  47 MB RSS (footprint about 10 MB), engine host 6 MB; CPU 0.24 % idle for 60 s (max 0.5), 0.29 % while typing (max 1.5); macOS 26.7: 68 MB RSS (footprint
  11 MB), host 8.7 MB; idle 0.23 % (max 1.0), typing 0.26 % (max 0.8). With the Settings window open the app process is about 67 MB (15) and 90 MB (26).
  The engine host is the fake brain here.
* **Quit leaves the engine host running** (by design, docs/design.md: it ends after ten idle minutes, and it is shared); the app itself ends at `--quit`, nothing
  of the app's bundle is left, and no hotkey is held. The script stops the host with `grayling stop`.
* **A left click on the tray item** opens the menu on macOS (a real mouse event; System Events' `click at` and `AXShowMenu` do not open it: the tray's click handler
  opens Settings then). The script posts one with `cliclick` (brew).
* **The welcome window on macOS 15.8 is blank in the first step** (the heading, the picture and the try-it box are missing; the dots and *Next* are there), also
  15 s after the start and with the app activated; macOS 26.7 draws it. Settings draws on both. The only thing in `welcome.css` that hides the content until
  something runs is `.welcome-inner { animation: step-in 220ms ease-out both }` with `from { opacity: 0 }`: if the animation does not start in a window that is not the
  active one, the content stays at `opacity: 0` (a fill mode of `forwards` or none would not). The same built pages (`?window=welcome&mock=ready`) served to Safari 18 on the same macOS 15 draw the first step (`welcome-in-safari.png`), which fits: it is the window that is never
  active (the app is started behind the test) that does not run the animation. Not changed here (the pages are another author's); look at it.
* **A fix is shown once per word and place in a session** (`shown_fixes` of the controller): the e2e tests use a word of their own for each place (definately,
  teh, seperate, recieve); typing the same typo in the same context again shows no chip, by design.
* **Replacing in Chrome's textarea.** `AXSelectedTextRange` is applied after a round trip to the page's process: the readback right after the set shows the old range.
  `reader::select` now waits for it (up to 150 ms); the earlier version called that a failure and fell back to Backspaces while the selection was still arriving, which
  deleted "I " as well. When it really does not take, the selection is put back where it was and checked before any Backspace is sent.
* **Typing speed.** The loop reads a box at most every 8 ms, and text that grows by several letters between two reads counts as pasted (never checked for a typo):
  `System Events keystroke "text"` is faster than that, so the typo tests type a key at a time (`type_slow`, 60 ms).

## Round 3: boxes that complete by themselves, macOS's own words, screens, Chrome's switch (branch `mac-e2e`)

* **`AXAutocompleteValue`** (`aria-autocomplete`) is read and fills `BoxState::own_suggestions` with the other attributes of the focused element (`reader::probe`, `Probe::autocomplete`;
  `logic::own_suggestions`: "inline" or "both"). It is in the `focus` and `read` reports (`autocomplete`, `own_suggestions`). `BoxState::own_suggestions` is not
  in main yet: when it is, the one line is in `worker.rs` (`read`): `b.own_suggestions = own_suggestions;` (there is a comment with it). What the three
  browsers give for `<textarea aria-autocomplete=…>` and `<input aria-autocomplete="inline">` (test pages `acinline`, `acboth`, `aclist`, `acnone`, `acinput`
  in `macos-lib.sh`; checked on 15.8 and 26.7):
  * **Chrome**: "inline", "both", "list" and "" (none) come through, for the textarea and the input: `own_suggestions` is right. Its first page after the switch
    needs a moment (the tree is built then), so the script wakes it with a page first.
  * **Safari**: the attribute is **not there** (not in the element's attribute names, 376–411 names; `AXDOMClassList` is): `own_suggestions` is always false
    for WebKit. Nothing in AX tells that a Safari page completes by itself.
  * **Firefox 14x** (brew cask, first-run page kept away by preferences): AX works (a focus event on the page's `AXTextArea`, ranges, text) but the textarea has
    **neither `AXDOMClassList` nor `AXAutocompleteValue`** in its attribute names, so `grayling-box` is not seen in Firefox and `own_suggestions` is false there.
    (Only the last page's focus event arrived in the script; the others were not re-announced by Firefox when the page changed. A Gatekeeper dialog for the
    downloaded app, "Open", is now clicked by the dismisser.)
* **Firefox's textarea, all attributes** (a textarea with `id`, `aria-label`, `aria-description`, `title`, `placeholder`, `aria-roledescription`, `data-*`, `name`, `class`,
  `lang`; the harness's `--dump-ax`, macOS 26.7, Firefox's content found by walking down from the focused window; `firefox-dump.json` in the artifacts):
  `AXDOMIdentifier` = "gbx-id" (the `id`), `AXDescription` = "gbx label" (the `aria-label`), `AXRoleDescription` = "gbx roledescription", `AXPlaceholderValue` = "gbx
  placeholder", `AXLanguage` = "en", `AXCustomContent` = a 632-byte property list (not decoded; probably `aria-description`/`title`), `AXHelp` = no value, and **no**
  `AXDOMClassList`, `AXAutocompleteValue`, `title`, `name` or `data-*`. The only mark that reaches an AX client silently is the **`id`** (`AXDOMIdentifier`); `aria-label`,
  `aria-roledescription` and the placeholder are what VoiceOver would read out.
* **macOS's own grey words** (`grayling_macos::predictions`, `mac/predictions.rs`): `state() -> Option<bool>` (`None` before macOS 14; else
  `NSAutomaticInlinePredictionEnabled` of the global domain through CFPreferences, not set: `true`), `set(on) -> bool` (writes it for the current user, any
  host, synchronizes, and checks it reads back). The harness has `--predictions get|on|off`; the script does `off, on, off` and compares with `defaults read
  -g` (both versions: took). The packed app's welcome (`app-welcome-allow*.png`): with the preference not set the Allow page, with the permission given, shows the
  card, and its button "Turn macOS's off" makes `defaults read -g NSAutomaticInlinePredictionEnabled` 0; the General row has the switch (`app-settings-start.png`). **The runner's macOS shows no inline predictions** with the switch on (`textedit-macos-predictions.png`: TextEdit with a long
  sentence typed, nothing grey): the feature needs the on-device language model, which a VM without Apple Intelligence does not have.
* **`screens()`** is `System::screens()` of `MacSystem` now: the visible frames (visible frames of all screens, in the rectangles' coordinates: points, origin top left of the main
  screen; `overlay::visible_frames`, `logic::from_appkit`). `System::screens()` is not in main yet: when it is, this is its body (move the method into the
  `impl System`). The harness prints it in its first line (`screens`).
* **Chrome's switch** (`worker.rs`: `maybe_switch`, `expire_switches`, `release_switches`; `System::wanted`, default no-op, told by the loop when it changes and
  with `true` first). Nothing about the keyboard or the mouse is looked at (an earlier version asked the session for the seconds since the last key-down and
  click; that is gone, no `CGEventSource` query is left; `post.rs` still uses an event source to *type*):
  * Put on (`AXEnhancedUserInterface`, and `AXManualAccessibility`) when the loop wants suggestions, the active program is a Chromium browser or an Electron program,
    and it has been the active program for 2 s (`SWITCH_AFTER`; passing through it does nothing).
  * Taken off when the loop does not want suggestions (paused, off, no permission, quiet for a screen reader, **the program left out**: the person's list, the
    built-in list, claimed), when the app ends (`MacSystem::stop` waits up to 1.5 s for it), and when the program has not been the active program for ten minutes
    (`SWITCH_IDLE_OFF`; `GRAYLING_SWITCH_IDLE_SECS` shortens it for the tests). After "off" `chrome://accessibility` shows **every mode off**: Chrome is as it was.
  * Tested in the packed app on 15.8 and 26.7: a visit to Chrome of 0.7 s puts nothing on; 2 s in front: on (the attribute reads true); pause: off; unpause: on
    again; Chrome left (40 s in the test): off; quit: off. (On macOS 26 Chrome takes the front by itself when its window comes up, even started with `open -g`;
    the script waits for that switch to expire first.)
* **What the switch costs Chrome** (five pages from a local server: an article, a table of 1,500 rows, a large page of 14,000 blocks (about 6 MB), a form of 500
  inputs and the textarea page; 11–13 processes; `ps` RSS of all of them, `top` CPU of all of them, 30 s idle then 30 s of one key every 0.3 s; the harness's loop
  stopped; `chrome-cost.json`). With the switch on, `chrome://accessibility` says Native, Web, Text metrics, Extended properties and Screen reader are on and
  "Active assistive technology: VoiceOver, a screen reader: Yes". Results (15.8 | 26.7), before | on | off again:
  * memory idle: 1780 | 1565 | 1632 MB and 1714 | 1687 | 1763 MB; after typing 1561 | 1576 | 1635 and 1685 | 1736 | 1766 MB;
  * CPU % (sum of all processes), idle: 4.1 | 1.9 | 1.7 and 3.8 | 2.5 | 5.6; typing: 7.8 | 5.3 | 7.3 and 11.9 | 6.4 | 5.4.
  **No cost can be told from the noise here**: the figures vary by ±150 MB and a few CPU points between runs, in both directions (the first phase is the loudest:
  the pages are still settling), and a run in which the same pages are measured before, on, off had "on" at or below "before". The mode flags are what costs when
  something reads the tree (a client asking, a real screen reader); with no client and one text box typed in, nothing measurable. Not measured: a client reading
  the tree of the large page. The policy above is for that, and for the person who has not asked for anything.
* **The welcome window on macOS 15.8** draws its first step now (the fix in the pages; `15-app-welcome-after-fix.png`).
* **Test script changes** worth knowing: `type_text` types a key at a time (25 ms), because a whole string arrives in one or two bursts that the loop reads as a
  paste (never asked about; it made the first web test flaky after the VoiceOver section); the dismisser also clicks *Open*; `E2E_SKIP=cost,firefox,probe` (the
  workflow's `skip` input) leaves the long phases out; the app's e2e checks Chrome's switch (not on when merely switched to, on after a key, off when paused, on
  again after a key, off at the quit) and waits for Terminal to be in front.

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
2. (answered: both read by range) **`AXSelectedTextRange` on Safari's contenteditable** is element-relative and fine in WebKit; on Chrome it is relative to the editable root. Both are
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
8. **Chrome without the flag** shows nothing (above): how does the app get Chrome's complete accessibility mode on? (VoiceOver does; `AXEnhancedUserInterface`
   answers NotImplemented here; a launch flag is not ours to set.)
9. **Safari on macOS 26 in the VM** does not put web content in screenshots: a way to see it (`screencapture -l <window>` was not tried) would let the
   baseline be measured there too.
10. **The dark Chrome/Safari/Notes pictures** were not taken (TextEdit only).
11. **Chrome without the flag, the first seconds.** Chrome's page content has no tree until the switch has been set 1–3 s earlier; for those seconds the chip at the box
    is what shows (if the box's frame is known). A person who types in Chrome in the first second after switching to it sees nothing yet.
12. **The tray's left click** is the menu on macOS (checked with a real mouse event); the welcome window on 15 (above) is for the pages' author.
13. **Should the app stop the engine host it started when it quits** and nobody else is connected? Today it stays for ten idle minutes (design.md).
14. **Safari tells nothing about `aria-autocomplete`** (above): is there another way to know a page completes by itself (the grey text is in the DOM, the value
    has a selected tail…)? Not looked for.
15. **Firefox** gives no class list and no autocomplete value: `grayling-box` cannot be honoured there, so a Grayling box in Firefox gets two sets of grey words
    unless the page's own client claims the program (`Why::Claimed`). To decide with the web author.
16. **Chrome's switch cost with a client that reads the tree** (and with a real screen reader's usage) was not measured; the idle figures here say nothing against it.
17. (answered: the keyboard is not looked at at all; the switch goes on after 2 s as the active program.)
