# Notes: the macOS system (`crates/grayling-macos`)

For maintainers. [desktop.md](desktop.md) says what the app does on macOS; this file keeps what Apple's accessibility and event APIs do and
do not allow,
what was chosen where they cannot do what the loop asks, and what the real runs on GitHub's Macs showed (macOS 15.8.2 and 26.7.2, arm64,
November 2026).

## What it is, and where the code is

`MacSystem` is the `System` of `grayling-app` on macOS (objc2 0.6, objc2-app-kit 0.3, Carbon through a small `extern "C"` block). `x86_64`
is only
checked with clippy; the end-to-end runs are arm64.

- `src/logic.rs` holds all the arithmetic and rules with no Apple API in them (it compiles and is tested on every system): UTF-16 windows
  that never cut
  a surrogate pair, the `TextMap` from the loop's text back to positions in the program's text, the replace plan, the 20-unit pieces, caret
  sanity,
  the coordinate flip, what a text box is, the browser list, event dedupe.
- `src/mac/`: `ax.rs` (safe wrapper over `AXUIElement`, `AXValue`, `AXObserver`: 0.25 s timeout on every element, every error code named),
  `reader.rs`
  (probing the focused element, the three ways to the text: range, value, markers), `worker.rs` (the Accessibility thread), `system.rs`,
  `hotkeys.rs`
  (Carbon), `post.rs` (`CGEvent` typing and passing keys on), `overlay.rs` (the panels), `announce.rs` (VoiceOver), `predictions.rs`,
  `report.rs` (technical
  facts as JSON lines for the harness, never a text), `main_thread.rs`.
- `examples/harness.rs` (the real loop and `MacSystem` with a fake brain; flags such as `--probe-ax`, `--dump-ax`, `--predictions
  get|on|off`,
  `--no-caret-file`) and `tests/smoke.rs` (what can be checked without permission).

Threads: the loop's thread calls `System`; the **main thread** (the one running `NSApplication`) holds the overlay, the hotkeys and the
`NSWorkspace`
observers; the **Accessibility thread** holds the observer and answers through a queue. Work for the main thread goes through the main
dispatch queue
and is never waited for without a limit (a quit that joins the loop's thread from the main thread would deadlock: `MainThread::run` has a
time limit,
`post` does not wait). If `System::start` runs before the run loop does, the observers are registered when the loop gets to them.

## What was learned

### Accessibility (AX)

- **Chromium and Electron build no page tree for an AX client until told.** A fresh Chrome gives no focused element inside the page
  (`AXFocusedUIElement` = `kAXErrorNoValue`) and **no rectangles** (`AXBoundsForRange` is `[x, y, 0, 0]`), however long it is asked. Setting
  `AXEnhancedUserInterface` on the application element answers `kAXErrorNotImplemented` (-25208) **and works**: the attribute reads back
  `true` at once,
  the page's focused element is there after 1–3 s, and the rectangles are real. `chrome://accessibility` then shows Text metrics, Extended
  properties and
  Screen reader on. `AXManualAccessibility` answers `AttributeUnsupported` (-25205) on Chrome and is not needed there (Electron programs
  take it). Setting
  the attribute off and on again to "repair" a missing rectangle made things worse (off drops the tree). So what counts is what the
  attribute reads back,
  and the setting is retried until it does.
- Firefox builds its tree when an AX client is present. `AXObserverAddNotification` right after an activation answers
  `kAXErrorCannotComplete` (the program
  is still starting): such notifications are pending and tried again four times 100 ms apart, then on every poll.
- **Text markers** (web content without ranges): `AXStartTextMarkerForTextMarkerRange`, `AXTextMarkerRangeForUnorderedTextMarkers`,
  `AXStringForTextMarkerRange`,
  `AXIndexForTextMarker`, `AXNextTextMarkerForTextMarker`, `AXPreviousTextMarkerForTextMarker` are WebKit's names (Chromium implements
  them); none is a
  constant in a public header, so they are string literals (`ax.rs::names`). The marker range is read by the public C functions
  (`AXTextMarkerRangeCopyStartMarker`…) and the parameterized attributes of the element or its web area; Chrome's contenteditable has
  `AXSelectedTextMarkerRange` on the editable element itself and gives the first marker only through the C functions.
- **`AXSelectedTextRange` set on Chrome's textarea is applied after a round trip to the page's process**: reading it back right after the
  set shows the
  old range. `reader::select` waits up to 150 ms; an earlier version called that a failure and fell back to Backspaces while the selection
  was still
  arriving, which deleted "I " too. When it really does not take, the selection is put back and checked before any Backspace.
- **`AXAutocompleteValue`** (`aria-autocomplete`) comes through in Chrome for textarea and input ("inline", "both", "list", none), and fills
  `BoxState::own_suggestions`. **Safari does not have the attribute at all** (not among the 376–411 names; `AXDOMClassList` is there), so
  for WebKit
  `own_suggestions` is always false. **Firefox's textarea has neither `AXDOMClassList` nor `AXAutocompleteValue`**; what reaches an AX
  client is the
  `id` (`AXDOMIdentifier`), `aria-label` (`AXDescription`), `aria-roledescription`, the placeholder and the language. So `grayling-box` is
  not seen in
  Firefox, and a page's own client has to claim the program (`Why::Claimed`).
- Safari: a password field is `AXTextField` with subrole `AXSecureTextField` (also in Chrome); a contenteditable is `AXTextArea`. An empty
  TextEdit
  document has no caret rectangle (the zero-length range is 14 pt above the box); nothing to suggest there anyway.
- **Composing.** `NSTextInputContext` cannot be read from outside the program. The only outside view is `AXMarkedTextRange`, which AppKit
  text views
  do not publish (nor does web content). `composing` is true where it has a length, so for Japanese, Chinese and Korean input it is mostly
  false while
  composing. The marked text is in the box's value, so suggestions there are of little use but would show. A proxy exists
  (`TISCopyCurrentKeyboardInputSource`, `TISTypeKeyboardInputMode` against `TISTypeKeyboardLayout`) and is not used.
- **Which element is secure.** `AXSecureTextField` (subrole or role) and `IsSecureEventInputEnabled`: in both the box is reported `secure`
  with no text
  read at all.
- **Observing.** `AXFocusedUIElementChanged`, `AXFocusedWindowChanged`, `AXMainWindowChanged` on the application; `AXValueChanged`,
  `AXSelectedTextChanged`,
  `AXUIElementDestroyed` on the focused element; `AXWindowMoved`/`AXWindowResized` on the focused window. Web content that sends few of
  these is caught by
  the safety poll every 350 ms (focused element, selection and length; it reads no text). Scrolling has no notification: the loop's own 100
  ms caret
  refresh follows it.
- **Coordinates** are points with the origin at the top left of the main screen (the one with the menu bar); AppKit's are bottom left.
  `logic::to_appkit`
  flips with the height of `NSScreen.screens[0]`. Retina and several displays are points throughout.
- **The caret's rectangle** is that of the character after the caret (zero width at its left edge), else the one before (right edge), else
  the
  zero-length range, else the insertion-point line's frame. A caret at the end of a soft-wrapped line after a space is ambiguous; the
  character after the
  caret wins. Sanity: height 6–200, not at (0, 0), inside the box's frame ±4 pt. AX gives a character's frame, not its baseline: the overlay
  puts its own
  baseline at the same share of the frame's height as the font's ascent has of its line height (`logic::grey_top`): exact for the same font,
  a point or
  two off for another.
- **Font**: `AXAttributedStringForRange` of the character after the caret (else before) gives `AXFont` and `AXForegroundColor`. Safari and
  Chrome web content
  mostly give nothing; the grey text then uses the system font at 0.75 of the caret's height in the label colour. `AXFontName` (the
  PostScript name) is
  what `NSFont(name:size:)` takes.

### Events, keys and the overlay

- **`RegisterEventHotKey`** with no modifiers accepted Tab, Right, Escape and Control+Space on both versions and never refused. Keys are not
  delivered
  while secure event input is on; macOS 15 stopped honouring hotkeys that use only Option or Option+Shift (not ours); another program may
  hold a key
  (`hotkey_refused` with the OSStatus, reported once per key until it works). A swallowed key is typed to the program with
  `CGEventPostToPid` (Right with
  the arrow flags real arrow keys carry).
- **Posting events to another pid** needs the PostEvent permission for the test harness; in the app, Accessibility is said to be enough (not
  tested apart). If `insert` says `ok: true`
  and `landed: false`, the events were posted and not taken.
- **The overlay's level** is `NSModalPanelWindowLevel` (8): above normal and floating windows, below the menu bar (24). A box in a window of
  a higher level
  (a system sheet, Spotlight) has its suggestion behind it. The panels are `canJoinAllSpaces | stationary | fullScreenAuxiliary |
  ignoresCycle`,
  `ignoresMouseEvents`, not `hidesOnDeactivate`, excluded from the Window menu and Cmd-` cycling, `accessibilityElement = false`; the
  sharing type is left
  alone so that `screencapture` and a screen recording see them.
- **Dynamic colours resolve under the view's appearance only inside `drawRect:`.** Building the attributed string earlier drew black text on
  the dark
  chip. The overlay keeps text, font and a `Paint` and builds the string while drawing (`Op::Text`).
- One panel per kind, updated in place (`setFrame:display:` and a repaint); `orderFrontRegardless` only for a panel that was hidden; `show`
  of an
  identical `DrawSpec` is dropped (flicker).
- A web view in a window that is not the active one may never start a CSS animation (seen in the welcome window on macOS 15.8): never
  animate from
  `opacity: 0`.
- macOS 14 and later show inline predictions of their own (`NSAutomaticInlinePredictionEnabled` in the global domain; on when not set).
  `predictions::state()` is `None` before macOS 14; `set(on)` writes the preference for the current user and checks it reads back. Open
  programs follow
  when they are started again. The runners show no inline predictions even with it on: the feature needs the on-device language model, which
  a VM
  without Apple Intelligence lacks.
- The tray's left click opens the menu on macOS (a real mouse event; System Events' `click at` and `AXShowMenu` do not open it).

## Why it is done this way

- **Insert** is key events with a Unicode string (`CGEventKeyboardSetUnicodeString`, key code 0, no flags, pieces of ≤20 UTF-16 units, down
  and up) from a
  private event source tagged `kCGEventSourceUserData` = `'GRAY'`, posted with `CGEventPostToPid`. To the program this *is* typing: Undo
  takes it out as
  typing, a page gets `beforeinput`/`input`, an input method or autocorrect sees ordinary characters. Setting `AXSelectedText` also works in
  native
  boxes, but several programs record it as a programmatic change (no Undo step, no events for a page's script), so it is used only when a
  key event
  cannot be made. After posting, the thread waits (≤150 ms, polling `AXSelectedTextRange` every 4 ms) until the caret has moved by the
  text's length,
  so that the loop's next read sees the new text; where there is no range to look at it waits 30 ms.
- **Replace**: set `AXSelectedTextRange` to the stretch and read it back (it must be the same); type the word over the selection (one Undo
  step); put the
  caret in the same place relative to the text after (`caret_after_replace`). If the range cannot be set (or on the marker path) and the
  stretch ends at
  or ≤8 characters before the caret: Backspaces (one per grapheme cluster), then the word and what stood between, typed again. Else `false`.
  Before
  either, the selection and length are read again and must equal the last read (the person typed meanwhile). On the marker path only the
  Backspace way
  exists, and the text before the caret is the text from the start of the element (a very long contenteditable is read whole each time).
- **Rectangles of a word** on the marker path: only *before the caret*, walking back at most 80 characters.
- **A chip at the box when the caret has no rectangle.** `System::draws_without_caret()` (true for `MacSystem`) lets the loop hand over
  `Shown { caret:
  None, bounds: Some(..) }`. The overlay draws the suggestion as a chip just under the box's bottom-left corner (above its top-left when
  there is no
  room), inside the screen; a typo chip whose word has no rectangle is anchored the same way. It covers the first seconds of Chrome before
  the tree
  exists. Windows shows nothing for such a box.
- **The chips** look like Hydor's: an opaque ground (#1c2128 dark, white light), 8 pt corners, a hairline border, the system's soft shadow,
  a 3 pt amber
  (#f0b429) bar for a word typed wrong (none for a suggestion), 13 pt text with the changed letters semibold, then the Tab key cap (dim when
  Tab is not
  the chip's). Dark or light is read from the view's effective appearance when it draws.
- **Chrome's switch** (`worker.rs`: `maybe_switch`, `expire_switches`, `release_switches`; the loop tells `System::wanted`).
  `AXEnhancedUserInterface` is set
  once per pid on the browsers of `logic::CHROMIUM_BROWSERS` (Chrome with beta, dev and canary, Chromium, Edge, Brave, Vivaldi, Opera, Arc,
  Dia) and on
  nothing else (it makes other programs animate windows differently), and `AXManualAccessibility` on programs that carry
  `Contents/Frameworks/Electron Framework.framework`. It goes on when the loop wants suggestions, the active program is such a one and has
  been active for
  2 s (`SWITCH_AFTER`; passing through does nothing). It goes off when the loop does not want suggestions (paused, off, no permission, quiet
  for a screen
  reader, the program left out), when the app ends (`MacSystem::stop` waits up to 1.5 s), and when the program has not been the active
  program for ten
  minutes (`SWITCH_IDLE_OFF`; `GRAYLING_SWITCH_IDLE_SECS` shortens it for tests). After "off" `chrome://accessibility` shows every mode off.
  Nothing about
  the keyboard or the mouse is looked at.
- **A fix is shown once per word and place in a session** (`shown_fixes` of the typing controller): the e2e tests use a different typo for
  each place.
- **Typing speed.** The loop reads a box at most every 8 ms, and text that grows by several letters between two reads counts as pasted
  (never checked for a
  typo). `System Events keystroke "text"` is faster than that, so the tests type a key at a time (25 to 60 ms).

## What was measured

- **Reads** (harness, both versions): one read takes a median of 1.5–1.8 ms, p95 7.6 ms (26) to 19.6 ms (15), worst 139–232 ms (the first
  read of Chrome
  after its tree was built). From the AX "value changed" event to the grey text handed to the overlay: median 3–5 ms, p95 98–148 ms (the 100
  ms caret
  refresh and a slow first read). Hotkey to inserted text: 5–40 ms.
- **The grey text is on the baseline** (`tools/e2e/baseline.py`: lowest row of the dark "es" before the caret against the grey "ti" after
  it): 0 px
  difference in TextEdit (15 and 26), Safari (15) and Notes (15 and 26); 1 px in Chrome (a thicker anti-aliased row). Safari on 26: the
  page's own
  content is not in `screencapture` output in the VM, so the measure is skipped there.
- **What the packed app costs** (hidden, welcomed, 20 s after the start; `ps` RSS and `footprint`; `top -l`): macOS 15.8: 47 MB RSS
  (footprint about
  10 MB), engine host 6 MB, CPU 0.24 % idle (max 0.5) and 0.29 % while typing (max 1.5). macOS 26.7: 68 MB RSS (footprint 11 MB), host 8.7
  MB, 0.23 % idle
  and 0.26 % typing. With Settings open about 67 MB (15) and 90 MB (26). The host is the fake brain.
- **What Chrome's switch costs Chrome** (five local pages up to 14,000 blocks, 11–13 processes, 30 s idle and 30 s typing): no cost can be
  told from the
  noise (memory varies by ±150 MB and CPU by a few points between runs, in both directions). The mode flags cost when something reads the
  tree; with no
  client and one text box, nothing measurable. A client reading the tree of a large page was not measured; the 2 s and ten-minute policy
  above is for it.

## How it is tested

`tools/e2e/macos.sh` (`.github/workflows/e2e-macos.yml`; `macos-15` and `macos-26`, the variable `MACOS_26=false` leaves the second out)
drives the harness
with TextEdit, Safari, Chrome, Notes, Terminal and (optionally) Firefox through System Events. `tools/e2e/macos-app.sh`
(`e2e-app-macos.yml`, helpers in
`macos-lib.sh`) does the main checks against the packed `Grayling.app` built as `release.yml` builds it (ad hoc signed), started with `open
--env
GRAYLING_FAKE=1 --env GRAYLING_HOME=… --env GRAYLING_E2E_REPORT=…`; `GRAYLING_E2E_REPORT` makes the app write what its macOS system reports
as JSON lines
(technical facts only). It checks the welcome on a first start, Settings on a start by a person, `--hidden`, the host listing `desktop`,
grey text,
baseline, Tab, a typo chip, Esc, no key held with nothing showing, a password field, `grayling-box`, pause (`paused_until` in
`desktop.json`),
`--settings general`, Chrome's switch (not on when merely switched to, on after 2 s, off when paused or left or at quit) and Quit. Facts
about the scripts:

- **TCC.** Rows are inserted into both TCC databases with *named columns* (service, client, client_type, auth_value, auth_reason,
  auth_version,
  indirect_object_identifier_type, indirect_object_identifier, flags, last_modified), so columns that differ between macOS versions keep
  their defaults;
  `csreq` may stay NULL for a path client; `killall tccd` makes it re-read. If the harness reports `trusted: false`, read `tcc-after.txt`.
  The app is
  granted by bundle identifier (`com.algoprog.grayling`, client_type 0, with the ad hoc code requirement). Input Monitoring and Screen
  Recording are not
  granted: if the test passes, nothing needs them.
- **A system dialog takes the focus** otherwise ("… wants access to control TextEdit", role `AXWindow`, subrole `AXSystemDialog`): the
  process macOS holds
  responsible for an Apple event is the runner's agent, not `osascript`. The script grants `kTCCServiceAppleEvents` (and Accessibility,
  PostEvent) for
  every client the databases know, to System Events, TextEdit, Safari, Finder, Chrome, Notes and Terminal, and a background loop clicks
  *Allow* (and
  *Open*, for Gatekeeper) on any `AXSystemDialog` every 2 s. Its output goes to /dev/null (a dismisser holding a step's output open hung the
  step) and each
  step has a time limit. AppleScript must not use `whose` on macOS 26. macOS has no `timeout`; a `ps | awk` whose command line holds the
  name it looks
  for finds itself.
- Safari refuses `file://` pages outside its sandbox: the test pages are served by `python3 -m http.server`, read back through
  `document.title` set on
  every `input` event (no *Allow JavaScript from Apple Events*). Its correction bubble is turned off with the `Web…Enabled` defaults. Notes
  needs the
  iCloud sheets clicked away by name. On macOS 26 Chrome takes the front by itself when its window comes up, even with `open -g`.
- The overlay is found with `CGWindowListCopyWindowInfo` through JXA (a window of the harness at level 8); where JXA does not run the check
  says
  `skipped`. The left click on the tray item is posted with `cliclick`. `E2E_SKIP=cost,firefox,probe` leaves the long phases out.
- Test texts: "Please let me know if you have any ques…", "definately", "teh", "seperate", "recieve". They are printed only with
  `GRAYLING_E2E=1`.

**If a run fails on a real Mac, look first at**: `trusted: true` in the harness's first line; a `focus` line for TextEdit with `role:
AXTextArea`,
`text_box: text`, `observed: true`; `read` lines with `path: range`, `caret_path: before`, `font: true`; `tap_show` lines with `yes: true`,
`grey: true`
and a caret rectangle; `armed` with `keys: tab,right,escape` and no `hotkey_refused`; a `hotkey` line for Tab, then `insert` with `ok:
true`, `landed:
true`; for a typo a `replace` line with `way: select` (`backspace` means the range could not be set).

## Known limits and open questions

- Composing (IME) is not detected (above): whether the input-source proxy is worth doing is undecided.
- Chrome in the first 1–3 s after it becomes the active program has no tree: the chip at the box covers it if the box's frame is known; a
  person who
  types in the first second sees nothing yet.
- Firefox gives no class list and no autocomplete value, so a `grayling-box` in Firefox gets two sets of grey words unless the page's client
  claims the
  program. Safari tells nothing about `aria-autocomplete`; whether the grey text in the DOM or a selected tail could tell is not looked
  into.
- `AXStringForRange` on very long text is cheap in NSTextView and may be O(n) in some Electron programs (the `ms` field of `read` shows it).
- Stage Manager, full-screen Spaces and a second display: the collection behaviour is set but untested. Programs whose window level is above
  8 hide the
  suggestion.
- Dark pictures exist for TextEdit only. Safari on macOS 26 puts no web content in screenshots in the VM (`screencapture -l <window>` was
  not tried).
- The macOS reporter (`grayling_macos::set_reporter`) builds every report and passes it to a closure that mostly drops it: one allocation
  per read. If a
  profile shows it, report only `hotkey_refused` and `armed` when asked.
