# Notes: the Windows system (`crates/grayling-windows`)

For maintainers. [desktop.md](desktop.md) says what the app does on Windows; this file keeps what Windows' accessibility, input and window
APIs do and do not allow, what was chosen where they cannot do what the loop asks, and what real runs on GitHub's Windows computers showed
(Windows Server 2022 and 2025, x64; Windows 11 on arm64 for the new Notepad; November 2026).

## What it is, and where the code is

`WinSystem` is the `System` of `grayling-app` on Windows (the `windows` crate 0.62). The crate was written against Microsoft's documented
APIs and is checked with `cargo check` and `clippy -D warnings` for `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc`; the end-to-end
runs are x64 Server images and the arm64 Windows 11 image.

- `src/` without `win/` is pure Rust, compiled and tested on every system: `text.rs` (text cleanup, UTF-16 windows, the step mode, ARIA and
  the composition decisions), `geom.rs` (caret sanity, where a chip goes, merging events), `layout.rs` (where the grey text, the dots and
  the chips go: the baseline rule, `Spread`, `LineFont`, the dotted line), `keys.rs`, `diag.rs` (facts and problems).
- `src/win/`: `uia.rs` (the UI Automation thread), `read.rs` (probing the focused element, the ways to the text, the caret, the font, the
  composition), `classic.rs` (Edit and RichEdit by messages), `edit.rs` (replacing), `gdi.rs` (a classic control's line as GDI measures it),
  `hub.rs` (hotkeys, WinEvent hooks, session and display notices), `emit.rs` (merging events), `input.rs` (`SendInput`), `overlay.rs` (the
  three layered windows, Direct2D and DirectWrite), `a11y.rs` (contrast theme, a screen reader), `proc.rs` (programs, elevation),
  `system.rs`, `perf.rs` (counters), `com.rs`.
- `examples/harness.rs`: the real loop and `WinSystem` with a fake brain, printing a JSON line for every event, read, show, hotkey change and
  fact (texts only with `GRAYLING_E2E=1`).
- Elsewhere: `crates/grayling-protocol` (`paths.rs`: the folders and the pipe's name; `winproc.rs`: programs by the folder their file is in),
  `crates/grayling-host/src/cli.rs` (`grayling stop --wait --folder`), `apps/desktop/src-tauri` (the app; `windows/hooks.nsh` the installer's
  hooks; `tauri.windows.conf.json`), `packaging/msix` (the Store package), `packages/grayling/src/node` (the Node client's Windows parts).

Threads:

| Thread | Owns | Talks to the loop through |
|---|---|---|
| the loop's (`grayling_app::run`) | calls `System`; `insert` runs here (`SendInput` only queues keys) | |
| UI Automation (`uia.rs`, MTA) | `IUIAutomation` (CUIAutomation8, else CUIAutomation; connection and transaction timeouts 250 ms through `IUIAutomation2`), the event handlers, the last box's ranges | commands with a deadline on a channel; a command that is late is not carried out |
| hub (`hub.rs`) | a message-only window with the hotkeys, the WinEvent hooks, a hidden top-level window for session, power and display notices | `Emitter`: events merged in `geom::Pending`, flushed by a 6 ms timer |
| overlay (`overlay.rs`) | three layered windows (grey text, chip, underlines), Direct2D and DirectWrite | the newest `Frame` wins; a thread message wakes it |

## What was learned

### UI Automation: reading a box

- **A text box** is control type Edit (50004) or ComboBox (50003) that is enabled, with a ValuePattern that is not read-only (else a
  TextPattern); Document (50030), Custom (50025), Group (50026) or anything with a TextEditPattern, with a TextEditPattern, a writable
  ValuePattern or a class `Edit`/`RichEdit*` without the read-only style (read from the window's style: no message is sent). `IsPassword`
  on anything is `secure` and the text is not read. A Chromium page itself is a Document without those, so it is not a box.
- **Firefox** (UI Automation switched on in the program): a `contenteditable` is a focusable Group with a TextPattern and nothing that says
  it can be edited, so a focused one is taken as editable (for the Gecko framework only). The first read after Firefox starts takes up to
  1.6 s while its tree is built (reads time out at 250 ms meanwhile).
- **Chromium** builds its tree when a UI Automation client is present; the first grey text in Edge or Chrome appears 1.5–15 s after the
  click. A `contenteditable` is a Document with a TextPattern. Its ranges **run on into the rest of the page** (an empty textarea reads as
  ` \n \n \n `): ranges are cut at the element's own `DocumentRange`.
- **Windows 11's Notepad** has a `Document` of class `RichEditD2DPT` (inside `NotepadTextBox`) with a TextPattern and a caret range; its
  caret rectangle is 34 px tall for a 14.7 px font and its text stands at the bottom of that line. It has autocorrect of its own: it
  corrects a typo before Tab or Esc can act.
- **Windows Forms' `WindowsForms10.EDIT.app…` edits** have a ValuePattern and no TextPattern: they are read like an `Edit` (`EM_GETSEL`),
  replaced with `EM_REPLACESEL`, and their words' rectangles come from `EM_POSFROMCHAR`.
- **Torn reads.** Notepad's provider updates the selection a moment after the text: a read could show the caret one character behind the
  text, which the loop took for a caret inside a text. `read_uia` asks the selection again at the end and reads again when it moved (three
  tries; a fact says when it stayed torn).
- **"Characters" differ between providers.** `TextUnit_Character` may count a surrogate pair as one or two, and `\r\n` as one or two. The
  step mode (`text::StepMode`) is found from how far `MoveEndpointByUnit(-2000)` moved against the text it returned; every range built from it
  is verified against the text it should hold and not used when it differs (marks go undrawn, `replace` falls to the next way).
- **The text window** is 2,000 characters before and 300 after, by moving ranges, with `GetText(max)` so that a huge document costs little. A
  selection is read up to 400 characters (`picked_cut`: what stands after it cannot be placed, so `replace` there is refused).
- **Text cleanup** (`text.rs`): `\r\n`, `\r`, U+2028/2029, U+000B/000C, U+0085 become `\n`; U+FFFC becomes a space and is remembered (a
  replacement never swallows an object); U+200B, U+2060, U+FEFF, direction marks and NUL are dropped; U+200C/200D stay. Offsets in the raw
  text are kept for each character.
- **The caret's rectangle** is the first of these that `geom::caret_ok` accepts (finite, 6–200 px tall, touching the box, not wider than
  40 px: a degenerate range can give the box's rectangle): the caret range's rectangles; the range expanded one character to the right (its
  left edge) or the left (its right edge); `IAccessible` `OBJID_CARET`; `GetGUIThreadInfo.rcCaret` mapped to the screen. The fact says which.
- **The font** is from TextPattern attributes of the character before the caret (else after): `FontName`, `FontSize` (points × the window's
  DPI / 72), `FontWeight` (600 and over is bold), `IsItalic`, `ForegroundColor` (a COLORREF, `0x00BBGGRR`). A mixed value is an `IUnknown`
  variant and gives nothing. **Chromium** (Edge, Chrome, Electron: framework `Chrome`) says the name inside the font file of the font it
  drew with ("Lato" for a page's `@font-face` "Slack-Lato" made of Lato's file), the size as the page's CSS size rounded up to half a point
  (15 px comes as 15.33) **without the page's zoom**, and weight and italic as the page has them.
- **Which font draws the grey text** (`win/fonts.rs`). A family DirectWrite does not have is drawn as some other font, so the grey text is
  never asked for one: the families to try come from `grayling_app::fonts::candidates` (what the program says, the font a known web font
  is, the font the web app of the window's title draws its editor in (Gmail: Arial; found by the title as Google Docs is, compared and never
  kept, and the cache key holds the font, not the title), the font a known program draws with), and the first that exists wins, in the system's fonts or among the fonts the app carries
  (Lato, Inter: `apps/desktop/src-tauri/fonts`, the Windows app's resources under `fonts/`, loaded once into a collection of their own by
  `grayling_windows::use_fonts(dir)`: `IDWriteFactory5` font set, which needs Windows 10 1703); else Segoe UI. A classic control's font
  (GDI's face) is not looked up: it is the control's own. The harness is told the folder with `--fonts`. Bold and italic go to
  `CreateTextFormat` as `DWRITE_FONT_WEIGHT_BOLD` and `DWRITE_FONT_STYLE_ITALIC` (a face without an italic file is slanted by DirectWrite).
- **A page's zoom** is found, for Chromium, from the height of the program's character (its rectangle) against ascent + descent of the font
  found, at the size the program says (`layout::zoom_ratio`): more than 4 % apart, the size is scaled by the ratio (0.5 to 3). It is done only
  when a font was found; against Segoe UI in place of a page's font the height says nothing.
- **A web font no table knows** (a name that leads to no font here) is found by the text already before the caret: from the line's start to the
  caret (`ExpandToEnclosingUnit(Line)`, its range's rectangle: a line that wraps gives nothing) and the lines before it in the box (`Move` by a
  line, each one's own rectangle; a blank line is passed, a line that ends in a space or wraps ends it), 40 characters in all at most and 8 at
  least (so `Hi,` and `So my` on two lines are enough), the texts' widths added, against the same text in Segoe UI, Arial, Calibri, Georgia, Times New Roman, Verdana, Tahoma, Consolas, Courier New, Lato and
  Inter where they exist, each at the zoom its height says (`layout::snap_zoom`, the levels browsers offer). The best is taken only when the width
  can tell (`grayling_app::fonts::choose_by_width`, the same rule as on macOS): the noise of measuring is 2 px a line measured as a share of the summed
  width (`fonts::NOISE_PX_WINDOWS`: the page's own Inter was 0.4 to 0.6 % off beyond the size's rounding, 1.2 to 1.7 px of 250 to 290 px; 9 characters on 2
  lines are 67 px wide: 6 %), and the best must be within max(1.5 %, noise) of the program's width (after the rounding of the size), nearer than every
  font of another kind (serif Georgia and Times New Roman, mono Consolas and Courier New, the rest sans) by more than the noise, and nearer than Segoe UI
  by max(1 point, noise); else Segoe UI, and the line is looked at again as it grows (every 3 characters, up to 40). Windows 11 ARM took Times New Roman
  for an Inter page on 9 characters (Times -1.4 %, Inter +2.6 %), which no longer decides; Inter and Georgia on the e2e page's 39 characters are 0.6 %
  apart against a noise of 0.7 %, so at 100 % Segoe UI is drawn there (at 125 % Georgia fits at no zoom and Inter is chosen). A font chosen for the line
  stays when a later look cannot tell. It is kept for the box and the line, and made again when the line has grown by 8 characters.
- **The program** is the file name without `.exe` (`QueryFullProcessImageNameW`); for `ApplicationFrameHost` the pid is that of the
  `Windows.UI.Core.CoreWindow` child of the foreground window. `classes` is the element's `ClassName` split on spaces plus those of up to
  three ancestors (stopping at a Document or Window), so that a wrapper carrying `grayling-box` is found.
- **Elevated programs and the secure desktop**: an elevated program that cannot be read is found from its token or from `E_ACCESSDENIED`; the
  lock screen, UAC prompt and Ctrl+Alt+Del screen from `OpenInputDesktop` failing. `read` is `None` then and `Diag` reports
  `Problem::Elevated { exe }` or `Problem::SecureDesktop` once.
- **A box that completes by itself.** UI Automation's `AriaProperties` of Chromium is a list of its own (`expanded`, `multiline`,
  `multiselectable`, `required`, `haspopup` for a combobox, …) **without `autocomplete`**; no other property of Chromium carries
  `aria-autocomplete` (IAccessible2's attributes and states were looked at: its attributes are `tag`, `name-from`, `explicit-name`,
  `text-align`, its states `0x400`). Firefox gives an empty `AriaProperties` and an empty `ClassName` for web content, but its
  **AutomationId is the element's `id`**: `grayling/web` gives a box without an `id` one that starts with `grayling-box`, which
  `class_list` turns into the class `grayling-box`. So a Chromium box is told by its class (UI Automation's `ClassName`), a Firefox box by
  its id, and `own_suggestions` is set from `AriaProperties` where a program does give `autocomplete=inline|both`. A Firefox textarea with
  an `id` of its own and a class cannot be told.

### UI Automation: the cost of a read, and bugs of the bindings

- **`windows-rs` 0.62 and a by-value `VARIANT`.** An implemented `IUIAutomationPropertyChangedEventHandler` takes its `VARIANT` as an owned
  value and drops it, which frees what UI Automation still owns: heap corruption (`0xC0000374`) on Server 2025 about a second after the
  first Notepad read. There is no property handler; value and location changes come from WinEvents. The remaining handlers take no by-value
  `VARIANT` (`HandleAutomationEvent`, `HandleFocusChangedEvent`, `HandleStructureChangedEvent`). Do not add one.
- **A null interface out of a call is an `Err` with the code 0** in the bindings (`TextEditPattern.GetActiveComposition` with no
  composition, `LegacyIAccessiblePattern.GetIAccessible` of Chromium): an answer, not a failure.
- **The TextPattern of an Edit control is a proxy in our own process** that sends dozens of `EM_` messages for a read, and its event
  handlers (text changed, selection changed, structure changed) cost several percent of a core on Server 2025 for a person typing at speed.
  So a plain `Edit` (Notepad, Win32 and WinForms boxes) is read by `WM_GETTEXTLENGTH`, `WM_GETTEXT` and `EM_GETSEL`, its caret comes from
  `GetGUIThreadInfo`, its element is kept for the class cache's second while the window with the focus is the same (`GetFocusedElement` is
  over a millisecond on Server 2025), and UI Automation's handlers are taken off it (the WinEvent hooks tell of its changes). A RichEdit and
  everything else go through the TextPattern.
- **Only messages below `WM_USER` are marshalled between programs.** `EM_EXGETSEL`, `EM_GETCHARFORMAT` and `EM_GETZOOM` carry pointers that the
  other program would read in its own address space, so a RichEdit is read through `EM_GETSEL` and `WM_GETTEXT`, and its zoom is not read.
  A RichEdit counts a line end as one character while its text may be given with `\r\n`: a RichEdit whose text holds a line end before the
  caret is not read by messages. `WM_GETFONT` is below `WM_USER`, and Windows lets `GetObject` read the returned font handle of another
  program.
- **The read limit is 800 ms**, not the loop's 250 ms default (`WinSystem::read_limit`): a read that takes longer is taken for a hung program, which hides
  what shows, releases the keys and **passes the Tab that was pressed on to the program** (focus moves in a page). On a busy or emulated computer a
  Firefox read took up to 650 ms (63 ms on average while typing), and a WPF box answered slowly once; at 400 ms both lost a Tab. The UI Automation
  calls keep their own 250 ms. **A box that was read a moment ago and gives no text** is tried twice more, 12 ms apart, before it is believed: one
  failed read of a WPF box (no text source, once, 340 ms after the grey text showed) hid the suggestion and released Tab. `GetFocusedElement` answering with the
  timeout `0x80131505` (Edge, once, when Tab was pressed) is asked again once.

### The text around the box

`BoxState::around` is the text shown before the box in its window, which the person is answering (the messages above a composer, the mail and its
subject, the question above a field): the last 100 whole words (at most 1 500 characters; a line break between blocks stays one `\n`), newest
last, `None` when there is nothing. Code: `src/win/around.rs` (the reading), `src/around.rs` (the rules that are pure, tested on every system:
the cut, `source_of`, the gate `allowed`, `Due`, `Strikes`).

- **How it is read.** On a thread of its own (`grayling-around`, its own `IUIAutomation` with 100 ms limits), so that the box's reads never wait for
  it. *Web content* (the framework is `Chrome`: Chrome, Edge, Electron): the nearest ancestor of the box that is a Document with a TextPattern gives
  `RangeFromChild(box)`; a clone of it collapsed at its start and moved 1 100 characters back (`MoveEndpointByUnit`) is the text, whatever is
  scrolled out of the window. A page with no Document above the box is not read (the walk would reach the browser's own toolbar, the address).
  *Native programs*, and a page whose range gave nothing: the raw tree from the box: its previous siblings (each from its last child backwards),
  then the parent's previous siblings, up to the window or the Document, never their siblings; `Text` and `Hyperlink` give their name, `Edit`
  and `ComboBox` (a subject line) their value, a list item its children (else its name); buttons, menus, pictures, tabs and tool bars nothing;
  an element that is off the screen or a password (`IsPassword`) is skipped with what is below it. One cache request fetches the properties in
  one call into the program. On the runners the page's range gave all 100 words of the chat page, the mail with its subject (the input's value is
  in the range) and the form with its question; a WinForms window's tree gave its labels (not the password box's text).
- **When.** The system asks the thread from the box's *third* read by the loop on, at least 150 ms after the first (`Due`), and again when the
  last request is 3 s old; the box keeps the last result between (never on each key: 80 keys in 4.5 s asked for it at most 3 times). A result that
  differs from the one before says `Changed`, so that the loop reads the box again and has it. The system's own reads while it waits for a program
  to take typed text (`insert`, `replace`) do not count.
- **Budget (what was chosen).** A read of more than 30 ms is given up (nothing of it is used, the box keeps the previous text) and the program gets a
  strike; three in a row and the program is not read for 60 s, then 120 s… up to 10 minutes; one read within the budget forgives. On the runners
  a range read took 11–17 ms (the chat page, 100 words; 4–5 ms for the shorter pages) and a native tree 9 ms; the first read of a WinForms window's
  tree went over 30 ms twice (its provider answers each property with a call of its own, so the cache request asks only for four, and a text box's
  value for that box alone) and was asked again 3 s later, within the budget. A walk that the budget stopped is given up whole: a first version used its
  partial text (the first label only), which the e2e caught.
- **Never, and how it is made sure.** The reading follows the loop's own decision, not a copy of it: `System::wanted` says whether the loop
  wants suggestions in the program with the focus (false while paused, and for a program the person left out, one that comes with the app's list
  and is not let in, or one a client of the host claims), and the loop says it only **after its first look at a box** (`Policy::decide` runs on
  the box it has read; `wanted` is told at the end of the same step). So nothing is read before `wanted(true)` was told, and a box is not read
  before the loop has read it twice more (and 150 ms have passed): a program the person has just left out is never read, whatever the focus
  came from. On top of that (`around::allowed`): not for a secure box, one that cannot be edited, is composing, completes by itself or is
  Grayling's own; never in a program that cannot be let in (password managers, password prompts, the lock screen) or a private window (by its
  title), whatever the person lets in. Masked runs (two or more `•`, `●`, `*`) are dropped from a range's text. The e2e shows it: a program the person
  left out and one named `KeePass` are read by the system (the loop gets their boxes) and get no text around and not one read of it
  (`around_reads` does not move); a password box with the focus gets none. **A program left out while it is typed in:** the loop says `wanted(false)` in the
  same step as the settings change (`Looper::recheck` sets `program_left_out`; it did so only at the next read of the box before), and the reading
  asks it itself, not only when a read is scheduled: `Wanted::begin_read` (one lock with the count of reads) lets a read begin only while it is true, so
  once `set(false)` has returned no read begins and `around_reads` does not move; a read under way then (or when the switch goes off, or the box
  is cleared) is **dropped whole** when it ends (`Wanted::holds`: the epoch moves at each change): its text is neither handed to the box nor
  kept, the loop is not told `Changed`, and the next read of the box clears what was kept and what was asked or found for it. The e2e leaves the
  program out in the middle of typing and checks that the count is frozen and no later read of the box has text around it.
- **The switch.** `grayling_windows::set_text_around(bool)` (the setting `text_around`) and `GRAYLING_NO_AROUND=1` turn the reading off, for every
  box from the next read; the harness's `--no-around-file FILE` turns it off while the file exists (the cost test below).
- **Reports.** A fact for each read: `around path=range|tree|no-document chars=… words=… tail=<hash of the last 40 characters> nodes=… over=…
  given_up=… ms=…`; never the text. The harness's `read` line has `around` (characters), `around_tail` and `around_reads` (reads so far), and
  with `GRAYLING_E2E=1` the text. `GRAYLING_AROUND_ONLY=tree|range` forces one way (for trials).
- **Cost** (the e2e's around phase, `-Only around`, and again inside the full run: the same typing, one key every 60 ms for 17 s, with the reading
  off and on, twice each, in Chrome on the chat page; the harness process holds the loop and the system; "off" is the same build with the
  reading switched off by `--no-around-file`). Server 2022: reads of the box, median 32.7 and 32.0 ms off, 32.5 and 32.3 ms on, 95th percentile 47.7
  and 35.2 off, 36.6 and 35.5 on; CPU 3.9 and 2.5 % of one core off, 2.4 and 1.3 % on. Server 2025: median 19.7 and 19.7 off, 19.8 and 20.2 on, 95th
  percentile 24.5 and 21.2 off, 21.6 and 22.2 on; CPU 10.2 and 12.4 % off, 10.7 and 10.8 % on. The reads of the text around, 6 in 17 s: 10 ms
  median (2025) and 16 ms (2022) on the chat page with its 100 words, 3–6 ms on the shorter pages; a WinForms window's tree 24–30 ms (close to the budget;
  twice over it, then asked again 3 s later). A runner's numbers vary by a few points of CPU and the box's reads by a half from run to run (an earlier
  run: 25 ms median on 2022 and 40 on 2025, the CPU of one pair 7.7 and 16.4 %): **no change is seen** in the reads' median or tail, and the CPU of the
  reading is below the noise (6 reads of 10–16 ms in 17 s is about 0.5 % of a core). The e2e fails only a reading that runs away (8 points).
- **Not covered.** Firefox: **no text is read around a Firefox box** (its UI Automation is slow, and with a second client asking, the e2e's Firefox reads of the box
  slowed down and its grey text failed; it is left out until that is looked into); a page inside an `iframe` with its own Document (the
  nearest Document is the frame's: the text of the page around the frame is not read); programs that give no tree text (a canvas, a game, a
  terminal) or text drawn as pictures; a native window whose controls the tree gives in another order than the screen's (the tree order is what
  is read, not the geometry); a RichEdit above the box (an `Edit` is read by its ValuePattern, a RichEdit's text by no pattern the walk asks);
  a Windows 11 x64 desktop and arm64 (the runs were Server 2022 and 2025).

### Keys, typing and replacing

- **`RegisterHotKey` has no pass-through.** `pass(key)` releases that hotkey, types the key with `SendInput`, and the hub registers it again
  60 ms later (the system handles the injected key in its input thread, so registering at once would catch our own key). While `replace`
  types, all hotkeys are released. A bare Tab, →, Esc and Ctrl+Space can be registered on every supported version.
- **No keyboard hook of any kind**: the app never sees a key but the hotkeys it holds while a suggestion shows. WinEvents report objects,
  never keys.
- **`SendInput` is asynchronous**, so `insert` and `replace` wait (up to 200 ms, reading every 6 ms) until the box's text is not what it was.
  A hung program lets the wait run out (`seen=false`). Everything sent carries `dwExtraInfo = 0x47524159` ("GRAY"). A modifier held (Ctrl+Space
  was how the word was taken) is waited for up to 150 ms, else lifted in the same `SendInput` and pressed again after.
- **Replacing**, in this order: a native `Edit`/`RichEdit` by `EM_SETSEL` + `EM_REPLACESEL` (undo on) after checking that the control's text at
  the place is what the loop saw; a TextPattern range selected, **checked** (up to 150 ms) that the selection holds the old word, then the
  word and the arrow keys that put the caret back in one `SendInput`; Backspaces over the word and the few characters between it and the
  caret, the word, those characters again, only when the stretch ends at or just before the caret (at most 8 characters), the text is plain
  and nothing is an object; else `false`. Nothing is typed after the command's deadline, and never when what stands there is not what the loop
  thinks.
- **`SendKeys` is not a keyboard** for a test: its playback waits for the program to process each key, a key that a hotkey swallowed is never
  processed, and meanwhile the system drops other injected input. The tests type with `SendInput` and virtual keys.
- **A word kept with Esc is never offered again** (the loop's `keep`): the tests use a new misspelling each time.

### Input methods

A Japanese, Chinese or Korean input method uses Tab, Space, Enter and the arrows itself while it is composing. Where the program does not say
whether a composition runs (no `TextEditPattern.GetActiveComposition`: the classic controls, and programs without the pattern), a suggestion
shown in the middle of one would take that Tab. So `composing` (nothing shows, no key is held, nothing is asked) is true when
`TextEditPattern.GetActiveComposition` says so, or the input context's composition string is not empty (`ImmGetCompositionStringW`; it answers
only for windows of this process in practice), or — **where the box does not say** — the keyboard of the focused window's thread is an input
method (`ImmIsIME` of its layout) that is open (`WM_IME_CONTROL`/`IMC_GETOPENSTATUS` to `ImmGetDefaultIMEWnd`, sent with a 50 ms limit) in a
native mode (`IMC_GETCONVERSIONMODE` has `IME_CMODE_NATIVE`). A box whose TextEditPattern answers "nothing is being composed" is believed, except Chromium's (Edge, Chrome, Electron): its provider answers "no composition" whatever the input method does, so it does not say.
Plain layouts, dead keys, a closed input method and one in its ASCII mode are not touched. The decision is `text::ime_native_open` and
`text::composing`.

### Programs started, hotkeys, windows

- **Events.** Besides foreground, minimize start, desktop switch and the location of the caret and of the window, the hub hooks
  `EVENT_OBJECT_VALUECHANGE` and `EVENT_OBJECT_TEXTSELECTIONCHANGED` (out of context, filtered to the foreground window's family): some
  programs raise no UI Automation text events. A caret location change is told as `Changed`, a window's as `Moved`. `Event::Blur` is sent
  only when the focus goes to something that is not a text box.
- **A hidden top-level window** receives `WTSRegisterSessionNotification`, `RegisterSuspendResumeNotification` and `WM_DISPLAYCHANGE`:
  message-only windows get no broadcasts. The hotkeys stay on the message-only window.
- **Edge has text prediction of its own** (a grey word with a Tab key cap in text areas): the policy leaves Edge, Word and Outlook alone
  until the person lets them in (`let_in`); the tests that use Edge write `let_in: ["msedge"]` and also set the Edge policy
  `HKLM\SOFTWARE\Policies\Microsoft\Edge\TextPredictionEnabled = 0`.
- **The monitors** (`System::screens()`): `EnumDisplayMonitors`, physical pixels of the virtual screen as the boxes' rectangles are (the
  process is per-monitor-v2 aware), read again after `WM_DISPLAYCHANGE`.
- **`SetWindowDisplayAffinity` is not used**: nothing here hides from a screen recorder.

### The overlay

- **Three layered windows** (`WS_EX_LAYERED | TRANSPARENT | TOPMOST | NOACTIVATE | TOOLWINDOW`), named `grayling-grey`, `grayling-chip`,
  `grayling-marks` (class `GraylingOverlay`), each drawn with Direct2D and DirectWrite into a 32-bit premultiplied DIB (a DC render
  target) and put on the screen by `UpdateLayeredWindow`. Text is anti-aliased in grey scale (a layered window has no ClearType). The mouse
  goes through them, so **a chip cannot be tapped**. A frame equal to the one on the screen is not drawn again (the loop says the same
  thing every 100 ms).
- **The baseline.** The grey text stands on the line the program's own text stands on, and the baseline is a whole pixel row (the layout is
  drawn so that its own baseline is on it). A **classic control** (Edit, WinForms' boxes, RichEdit up to 5.0) is asked for its font
  (`WM_GETFONT`, `GetObject`): the em is a whole number of pixels, as GDI makes it (14.67 px against GDI's 15 was why the grey text looked
  "a little too small"), and the baseline is the top of the caret's rectangle plus `tmAscent`, which is not the ascent DirectWrite finds in
  the same font. A RichEdit that gives no handle (WordPad) and a box with no font give none: UI Automation's family and size are made into
  a GDI font at whole pixels. **Everywhere else** (browsers, WPF, the new Notepad) the caret's rectangle holds ascent + descent of our font
  at the size drawn and what is left over or short of it is spread half above and half below; in the new Notepad's RichEdit (34 px lines for
  a 19.5 px font) the text stands at the bottom (`Spread::Above`).
- **The dotted line under a word typed wrong** is square dots on whole pixels (no anti-aliasing), a dot's size apart, the dot 1.5 DIP rounded
  (2 px at 100 % and 150 %), its middle 2 DIP under the baseline (`layout::dots_row`). It was a dashed stroke with round caps through the
  feet of the letters. Where a letter has a descender the line crosses its tail, as a spell checker's own does.
- **The chips** look like Hydor's: an opaque body, 8 DIP corners, a one-pixel hairline, a soft shadow (eight faint rounded layers 2 DIP
  lower: Direct2D has no blur here), the word at 13 DIP in Segoe UI, the Tab key cap (dim when Tab is not the chip's), for a word typed
  wrong a 3 DIP amber (`#f0b429`) bar that follows the body's corners. In a fix the letters that did not change are in the muted colour
  (`#4b5260` light, `#c4c8cf` dark) and the ones that changed semibold in the full one (`#14161a`, `#f3f4f6`); under a contrast theme the
  weight alone says it. The pictures' close button and tinted background are not drawn.
- **No caret** (`Shown.caret: None`, `bounds: Some`): the suggestion is a chip under the box's bottom-left corner, above its top-left corner
  when there is no room, always inside the monitor's work area (`geom::chip_origin_box`). A typo chip with no word rectangle is placed the same
  way; with neither caret nor bounds nothing is drawn.
- **Theme.** The apps theme is `AppsUseLightTheme` (HKCU `…\Themes\Personalize`), read every 2 s: it decides the chip's colours and the grey
  text's colour when the program does not say. With a **contrast theme** the grey text is in the system's text colour at no less than 0.85 and
  chips use the system's window and text colours with a 2 px border and no shadow. A screen reader's notification is a UI Automation
  notification of the grey window.
- **Display scale.** A window of the overlay is laid out at the DPI of its monitor (`GetDpiForMonitor`); dots, chips and the key cap scale
  with it.

### The folders, the installer, the Store package, the Node client

- **The data folder is `%USERPROFILE%\.grayling`, models in `.grayling\cache`** (`GRAYLING_HOME` overrides). Not AppData: a packaged app's
  writes there may be redirected into its package, and `%LOCALAPPDATA%\Grayling` is the setup program's install folder, which the
  uninstaller empties. The pipe's name is the first 16 hex digits of the SHA-256 of `<SID>\n<data folder>`, computed the same way in
  `paths.rs` and in `paths.ts` (`cc8fb76aecf5cc5e` for `S-1-5-21-1-2-3-1001` and `C:\Users\a\.grayling`).
- **Tauri's NSIS template** runs `NSIS_HOOK_PREINSTALL` and `NSIS_HOOK_PREUNINSTALL` **before** its own `CheckIfAppIsRunning`. The hooks start no
  shell and no script (see "What the installer and the app start", below): `grayling-desktop.exe --quit`, which comes back only when the first
  copy has ended (up to 5 s; the second copy that the single-instance plugin makes ends as soon as it has said the word, so a marked helper
  copy says it and the first process waits on the handles of the copies that ran), then `grayling.exe stop --wait --folder`, which asks the
  host to end, waits up to 10 s until its process has ended and then, as a last resort, ends the processes whose program file is in its own
  folder (`CreateToolhelp32Snapshot`, `QueryFullProcessImageNameW`, `TerminateProcess`; never by name alone, never itself, never
  `uninstall.exe`). The template removes `HKCU\…\Run\Grayling` itself on an uninstall that is not an update.
- **"Delete the application data"** removes only the web view's folders (`%APPDATA%\com.algoprog.grayling`, the same under `%LOCALAPPDATA%`),
  only when ticked (or `/DELETEAPPDATA`) and not on an update. `NSIS_HOOK_POSTUNINSTALL` makes the same box remove `%USERPROFILE%\.grayling`
  too, and only then, and not when that folder is a junction or a link (`GetFileAttributesW`, `FILE_ATTRIBUTE_REPARSE_POINT`). A silent
  uninstall keeps it.
- **After a silent update the app is not running**: the template does not restart it for `/S`; whether Tauri's updater starts it after
  `/P /UPDATE` was not observed (the tests run the installer by hand). The passive `/P /UPDATE` shows a "Grayling Setup" progress window
  (class `#32770`) that closes by itself, and no dialog.
- **Quit leaves the engine host running, by design** (one engine per person and computer, shared with Hydor and the command line; it ends by
  itself after ten idle minutes). A running `grayling.exe` cannot be replaced or deleted, hence the hooks.
- **A first `grayling-desktop.exe --settings …` with no copy running** starts the first instance and does not return.
- **The Store package** (`packaging/msix`; the identity values come from the environment and are placeholders without them): the manifest asks
  for `runFullTrust` and for no other capability that is restricted. A full-trust package shares the named objects with the setup
  program's copy, so a second start of either shows the first one's window and ends. A packaged program cannot be started from outside
  the package (access denied), so `grayling stop` and `--quit` are not used on it. The package's writes under `%LOCALAPPDATA%\Grayling` were
  not redirected on Server 2022 or 2025.
- **The Node client** copies the package's program to `<data>\bin\<version>\grayling.exe` (a temporary file renamed; used as it is when size and
  SHA-256 are equal; a running copy that cannot be replaced is fine when equal) and starts it from there, so that nothing runs out of
  `node_modules`; older versions' folders are removed when nothing holds them. `findProgram()` keeps reporting the package's own path. The
  SID comes from Windows' own `whoami.exe` by its System32 path (Git's bash has another `whoami` first on the PATH).

### Runner facts that matter to the tests

- The display is 1024×768, where Windows offers up to 125 %; `ChangeDisplaySettings` to 1920×1080 (the Hyper-V video driver offers it) lifts it
  to 175 %, and `DisplayConfigSetDeviceInfo` with the packet type −4 (the one the Settings page uses, relative to the recommended step; not
  in the headers) sets 150 %. Programs are told (`WM_DPICHANGED`). .NET's `Screen` keeps the size it had when the script began.
- Server 2025 has no WordPad; Server images have no Consolas or Calibri (GDI and DirectWrite each substitute their own). On Server 2022 and 2025
  `LoadKeyboardLayout("00000411")` loads the Japanese layout (`0x4110411`) and `ImmIsIME` is true, so a real input method can be tested; the test puts
  it on the window with `WM_INPUTLANGCHANGEREQUEST` and opens or closes it with `WM_IME_CONTROL` (`IMC_SETOPENSTATUS`, `IMC_SETCONVERSIONMODE`).
- A runner's clock ticks every 15.6 ms (thread times are coarse). A runner's CPU numbers vary by a point from run to run.
- The arm64 Windows 11 runner has a toast, Search and a Microsoft-account window that take the focus, and a console that says "Windows
  Subsystem for Linux must be updated"; it runs x64 programs emulated.
- A PowerShell parameter name is not case sensitive (`$out` is `$Out`).

## Why it is done this way

- **The space after a word Tab takes** (`space_after`, docs/suggestions.md) is part of what the loop inserts, and the punctuation typed next takes it
  back through `replace` (the typo fix's path). `tools/e2e/windows.ps1` `Test-SpaceAfter` types `x` after Tab (`any questions x`), `,` (`any questions,`)
  and, with the setting off in `desktop.json`, `x` (`any questionsx`): the space is read in the middle of the text, because a browser page's
  title drops a trailing one. It runs for Notepad (UI Automation) and the textarea of each browser (the title).

- **The grey text is placed by the program's baseline, not by the middle of its line**, because the lines' own heights differ between fonts
  and between programs: GDI's ascent is not DirectWrite's, and the room a program leaves in a tall line goes above, below or both.
- **Reads are made cheap by not using UI Automation where a message does.** The draws were never the cost (Direct2D into a DIB, 0.6 ms).
- **The installer calls the program's own files, not a script**, because a setup program that writes a script into `%TEMP%` and runs it with
  `-ExecutionPolicy Bypass` is what malware does and scanners score it.
- **A composing input method is taken as a composition where the box does not say**, because a Tab taken from it, or a grey word inside a
  composition, breaks typing Japanese, Chinese or Korean; showing nothing while it is open in a native mode costs only the suggestions.
- **One hub, one overlay thread, one UI Automation thread**, because UI Automation calls block and are made with time limits, the overlay
  must not wait for them, and hotkeys need a message loop.

## What was measured

(Windows Server 2022 and 2025, November 2026; the app is the packed one with the fake brain.)

- **A read of the box** (harness, about 1,190 reads): median 8–9 ms, p95 14–17 ms, longest about 400–470 ms (the first read in a program that
  builds its accessibility tree). From the box's last change to the overlay being told: median 41–47 ms (31–54 over the tests; Firefox's
  first one 940 ms); 30 ms of it is the loop's own pause.
- **The grey text is on the baseline** (`Check-Baseline`: the lowest row of the dark "es" before the caret against the grey "tions" after it,
  and their x-heights, from the screen): 0 px in Notepad, WordPad (2022), Edge, Chrome, Firefox (textarea and contenteditable), a WPF
  box, a Windows Forms box and the packaged Notepad of Windows 11, at 100 %; in Notepad, a Windows Forms box and Edge at 150 % (the x-height
  of the small Windows Forms font 1 px; the new Notepad 1 px at 150 %). Notepad was 3 px off and a little small before the classic control's
  own font was used.
- **The grey text in a page with web fonts** (`tools/e2e/windows.ps1 -Only fonts`, Edge and Chrome on Server 2022 and 2025; a page with boxes in
  `@font-face` "Slack-Lato" (Lato's file), "Page-Inter" (Inter's file with its name made unknown), and Georgia, `15px/22px`): Chromium's `FontName`
  is the name inside the font file ("Lato", "Inter", "Georgia"), `FontSize` 15.333 px for 15 px at 100 % **and at 125 % zoom** (so the zoom is
  not in it), weight and italic as the page has them. With the zoom found from the character's height the size drawn is 20.0, 19.8 and 19.4 px at
  125 % (1.31, 1.29, 1.27 times the 15.3 px; the height comes in whole pixels). The grey text's baseline is the typed text's to 0 px in all of them,
  the x-height to 0 px (1 px for Inter at 125 %); before, 1 to 2 px high and 1 to 2 px short at 125 % (in the system's fallback font). The
  name made unknown was found as Inter by the text's width (Inter 2.9 % wide at the size said, which is within the rounding of half points; Segoe UI
  14 % narrow) at 100 % and 125 %.
- **The dotted line**: first dot row 1 px under the letters' bottom row (2 DIP to the middle), dots and gaps all the same size (2 px), in all
  of those programs. **The chip's letters**: the strongest column of the changed letters 235 against 180 for the unchanged ones.
- **Processor time while typing** into Notepad for 20 s, one key every 60 ms (the app's processes together; the host is 0.1–0.5 %):

  | | reads | a read | draws | Server 2025 | Server 2022 |
  |---|---|---|---|---|---|
  | everything through UI Automation | 28/s | 10 ms (2025), 5 ms (2022) | 9/s at 0.8 ms | 13.9 % | 0.3–4 % (noisy) |
  | a plain Edit read by its messages | 28/s | 2.0 ms | 9/s at 0.6 ms | 5.9 % | 0.9 % |
  | and `GetFocusedElement` not asked again | 28/s | 0.7 ms | 9/s at 0.6 ms | 5.5 % | 0.3 % |
  | and no UI Automation handlers on it | 17/s | 1.0 ms | 9/s at 0.8 ms | 4.0 % | 0 % |
  | and no composition question to UI Automation | 17/s | 0.9 ms | 9/s at 0.8 ms | 2.9–3.5 % | 0–0.1 % |

  Through UI Automation (Edge, the new Notepad) a read is still about 10 ms of wall time on Server 2025, reduced only by keeping the font (1 s,
  same line) and the box's bounds (0.3 s) instead of asking at each key. The facts of a run say the counts and milliseconds (`perf.rs`: reads
  and the parts of a read, events, WinEvents, frames, draws and their parts, thread times).
- **Memory** (private bytes): the hidden app at rest 4.7–5.1 MB, its host 1.6–1.7 MB, 10–11 MB after typing for 20 s; with the settings
  window open 107–110 MB in 8 processes (six `msedgewebview2` processes carry 95 MB of that). **CPU at rest**: 0–0.1 % of one core.
- **The installer** is 7 MB; the installed folder 26.5 MB.
- **Windows Defender** (`MpCmdRun -Scan -ScanType 3` on the harness, the host, the app's release builds, the installer and the installed
  folder; `Get-MpThreatDetection` over a whole run): no detection.
- **Update and uninstall while it runs**: a silent install of the next version over a running copy with `/S` and with `/P /UPDATE` ends with
  exit code 0, the new files, Add/Remove Programs at the new version, the old host's process gone and the new one starting one host; an
  uninstall while the app and the host run removes the folder and the Run entry and keeps `.grayling`.

## How it is tested

- **Unit tests** (every system, `cargo test -p grayling-windows`): text cleanup and windows, step modes, ARIA and composition decisions,
  caret sanity, chip placement, the baseline rules, the dots, event merging. `grayling-protocol` tests `winproc::in_folder`; the host's
  `joined.rs` tests `grayling stop --wait` (Unix); `npm test` runs on Windows too (the fake host listens on the named pipe; tests that need
  a Unix socket, a shell-script stand-in or a file mode are skipped there).
- **`tools/e2e/windows.ps1`** (`e2e-windows.yml`; Server 2022, 2025 and Windows 11 arm64) starts the harness
  and drives Notepad, WordPad (where there is one), Edge, Chrome, Firefox (a local page of several kinds of box), a WPF box and a Windows Forms
  box, a console window, and a gallery of chips in both themes; it is Windows PowerShell 5.1 (C# 5 for `Add-Type`). It checks grey text,
  Tab, typos and chips, Esc, hotkeys released, passwords, `grayling-box`, the baseline, the dots and the chip's letters from the screen, the
  monitors, a screen reader, the themes, the input-method decision where the image has an input method, and everything again at 150 %.
  It waits for conditions in the harness's log, never for a fixed time (except "nothing may show": 1.2–2 s, then look).
  Facts about the script: windows are brought to the front with the foreground-lock tricks (`SPI_SETFOREGROUNDLOCKTIMEOUT`, the Alt tap,
  `AttachThreadInput`); keys are typed with `SendInput`; Edge's text prediction is turned off by policy and Edge is let in; Edge and the WPF
  and Win32 boxes' text is read back from the window's title.
  **On the Windows 11 arm64 runner** (a virtual machine; what was found on it): the harness waits twice as long for each condition (`-Patience`), and reads the text
  around the box with a budget of 150 ms (`GRAYLING_AROUND_BUDGET_MS`, at least the 30 ms default and at most 1000; a call to another program costs about 9 ms there, so a
  walk of four nodes went over 30 ms and the program was left alone for a minute). The image's `hosted-compute-agent` runs `wsl.exe --update --confirm` every 30 s and its
  console window takes the focus from the program under test, so the script makes `wsl.exe` fail to start for the run (an Image File Execution Options entry, put back after;
  only when `GITHUB_ACTIONS` is `true`) and a watcher thread makes a terminal that comes in front small again (`Start-Watcher`, and what it did is in the log). `notepad.exe`
  starts either the classic Notepad or the packaged one (RichEditD2DPT) depending on how far the account's set-up has got, so `Open-Notepad` starts the packaged one through
  `shell:AppsFolder` and says which it got. The packaged Notepad corrects typos itself a moment after the space, which leaves nothing for Grayling to offer: its Spell check and
  Autocorrect are turned off in its Settings page through UI Automation (`Set-NotepadAutocorrectOff`); a program that still corrects a word has the try dropped and the next
  word tried (`Test-Typo`). The input method is set on the window of the thread that has the focus (`Ime::FocusOf`), not the top-level one: for the packaged Notepad they differ.
  Notepad answers `GetActiveComposition` itself, and the Japanese layout there makes no composition from keys sent by `SendInput` (the keys `k`, `a` stay Latin), so a
  composition cannot be made on the runner and that check is skipped there; the decision is the unit test in `text.rs`.
- **`tools/e2e/app-windows.ps1`** (`e2e-app-windows.yml`; Server 2022 and 2025) builds the pages, the host and the app (`tauri build`, NSIS,
  unsigned), installs per user and silently and starts the app with `GRAYLING_FAKE=1`. It checks the welcome window, the host the app
  starts, grey text, Tab, typos, Esc, the dark theme, pause by editing `desktop.json`, a console, Edge and Chrome, the settings window, the tray
  menu, quit (and that `--quit` and `stop --wait` come back when the programs have gone), the hotkeys free after it, the memory and the CPU
  (under 4 % of a core while typing: the better 10 s of 20), the baseline, the dots and the chip's letters, an update over a running copy
  (`/S` and `/P /UPDATE`), the Store package (signed with a self-signed certificate made on the runner and trusted there only;
  installed with `Add-AppxPackage`), the host and the Node client finding each other with the package, both copies installed, an uninstall
  while it runs and the delete-data box. `GRAYLING_E2E_REPORT=<file>` makes the app write the system's facts as JSON lines; `-Quick` stops
  after the CPU numbers. Windows Defender scans the installer, the installed folder and the whole run.
- **Shared helpers** are in `tools/e2e/win-lib.ps1`: the Win32 helpers in C#, screenshots, `SendInput` typing, window finding, the
  measurements from the screen (`Ink`), the display's resolution and scale (`Resolution`, `DpiScale`), input methods (`Ime`).
- **The input method** is tested with the real Japanese one on the Server images, in Notepad and Chrome: open in a native mode, the box is read as
  composing, nothing shows and no key is held; closed, the grey text shows. (`Ime-Available` loads the Japanese, Chinese or Korean layout and
  asks `ImmIsIME`; where an image has none the test says so and the decision is tested with fake answers in `text.rs`.)

## Known limits and open questions

- **UI Automation reads of browsers and of the new Notepad** cost about 10 ms of wall time each on Server 2025. A cache request
  (`IUIAutomationCacheRequest`) or fewer calls per read are the next thing to try. About two of the three percent of the app's CPU while
  typing is not in the loop's, the reader's, the overlay's or the hub's thread: the engine link, the Tauri side and the callbacks of the
  WinEvent hooks (86 a second) were not told apart.
- **Firefox is slow to read on a busy computer** (63–170 ms a read while typing on Server 2025 and the arm runner; `GetFocusedElement` alone up to 106 ms). Letters typed faster than a read
  arrive together, which the loop takes for text that was pasted: nothing shows until the next letter. The element of a web box is not kept between reads as a classic control's is.
- **A RichEdit's zoom** is not read (`EM_GETZOOM` cannot cross programs): at a zoom other than 100 % the grey text is the unzoomed size.
- **A WPF box at 150 %** was not measured: the test box wraps its text while Windows tells it the scale, and what it reports then is not where
  its text is. A real WPF program that follows the scale should be tried.
- **Chromium gives `aria-autocomplete` through no property**, so only the class `grayling-box` tells a Chromium box; a Firefox textarea with
  an `id` of its own cannot be told. IAccessible2 can carry it in Firefox (its attributes list `autocomplete`), but reaching it takes a call
  through the interface's table by index, which is neither simple nor sure, and it was left out.
- **The new Notepad** (arm64 runner, packaged): the baseline is within 1 px at 100 % and 150 %. Its autocorrect corrects a typo before Tab or Esc
  can act, and other windows take the focus there, so its checks of the dots, the chip's letters and replacing are not shown to hold; an
  x64 Windows 11 desktop was not on a runner.
- **A silent update leaves the app not running**; if it should relaunch, `NSIS_HOOK_POSTINSTALL` could start it when it ran before (a marker).
- **Tauri's uninstall box** "Delete the application data" now also removes `.grayling` (settings, sentences, the personal model, models), and
  its label says nothing of that folder: a line on the page (a custom page) would help.
- **A Store update while a copy runs** is the Store's to do (it ends the app itself); the hooks only concern the setup program's copy. Not
  tested (it needs a second signed package). The Store's own identity and a signed bundle need the Partner Center values.
- **Two accounts on one computer** have two `.grayling` folders and two hosts, as designed; fast user switching and Remote Desktop were not
  tried. A `%USERPROFILE%` on a network or redirected folder was not tried (`GRAYLING_HOME` moves it).
- **The Node client** leaves the current version's `<data>\bin\<version>` folder behind on purpose (`grayling uninstall-data` removes it with
  the rest). Its `whoami.exe` is the one program the product starts that it does not make; no native way to the SID without a dependency
  was found, and `grayling paths --json` would need the data folder to find the program that asks it.
- **The installed `grayling-desktop.exe` is not byte-equal to the build it came from** (the host is); its version resource says the same and
  the update test accepts that. Probably Tauri embeds the pages in a second link; not looked into.
- **Narrator and other UI Automation clients** running at the same time were not tried; Sleep (`WM_WTSSESSION_CHANGE`,
  `PBT_APMSUSPEND`) is not exercised by a test; the overlay over full-screen and UWP windows was not looked at.

## What the installer and the app start on Windows

None of it is a shell (`cmd`, `powershell`), a script, `schtasks`, `reg`, `taskkill` or `wmic`: each is a program started by its own file with
arguments, and nothing is written out to be run.

| Who | What | Why |
|---|---|---|
| the installer (hooks) | `grayling-desktop.exe --quit`, `grayling.exe stop --wait --folder` (of the folder being replaced or removed) | a running program cannot be replaced |
| the installer (Tauri's template) | the WebView2 bootstrapper (downloaded, silent) | the app's web view |
| the uninstaller | `RMDir /r` of `%USERPROFILE%\.grayling` when "Delete the application data" is ticked and the folder is not a link | NSIS itself, no program |
| the app | `grayling.exe serve` (the engine host, by its file beside the app), `grayling.exe version`, `grayling.exe fetch` (downloads), `grayling-desktop.exe --updates` (the update check, itself) | the engine, its version, models, updates |
| the app (autostart) | nothing: the registry value `HKCU\…\Run\Grayling` is written with the registry API; the Store package has a startup task in its manifest | start at sign-in |
| the host | `llama-server` (llama.cpp, downloaded from github.com), `nvidia-smi.exe` by its System32 path (is there a GPU), `uv` and the Python it makes, which runs the learning script of the personal model **only when learning is on** (the one case of an interpreter with a file of ours as its argument; the installer never starts it) | suggestions, learning |
| the app's links | the default browser through `ShellExecute` of an address (the opener plugin) | opening a page |
| the Node client | `grayling.exe` (a copy under `<data>\bin\<version>`), `whoami.exe` by its System32 path (the user's SID, for the pipe's name) | the client's program; the SID |
