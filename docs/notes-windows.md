# Windows: notes, choices and what to look at on a real computer

`crates/grayling-windows` was written on Linux against Microsoft's documented APIs (the `windows` crate 0.62) and checked with
`cargo check` and `clippy -D warnings` for `x86_64-pc-windows-gnu`, `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc`. No line of it has
run on Windows yet: `.github/workflows/e2e-windows.yml` is the first run (`tools/e2e/windows.ps1`, windows-2022 and windows-2025). This file
says where the API cannot do what docs/desktop.md asks and what was chosen instead, and lists what is unsure, so that the first CI log can be
read against it. The harness prints a `fact` line for each decision below (grep its `harness.log` for `focus `, `replace`, `hotkey`, `uia`).

## The threads

| Thread | Owns | Talks to the loop through |
|---|---|---|
| the loop's (`grayling_app::run`) | calls `System`; **`insert` runs here**: `SendInput` only queues keys and never waits for the program, so it needs no channel; the wait for the program to take them is the 200 ms read loop of point 2 | |
| UI Automation (`win/uia.rs`, MTA) | `IUIAutomation` (CUIAutomation8, else CUIAutomation; connection and transaction timeouts 250 ms through `IUIAutomation2`), the event handlers, the last box's ranges | commands with a deadline on a channel; a command that is late is dropped; stuck for 5 s: abandoned and replaced (`Problem::Hung`) |
| hub (`win/hub.rs`) | message-only window with the hotkeys; WinEvent hooks; a hidden top-level window for session and power notices | `Emitter` (events merged in `geom::Pending`, flushed by a 6 ms timer) |
| overlay (`win/overlay.rs`) | three layered windows (grey text, chip, underlines), Direct2D and DirectWrite | newest `Frame` wins; a thread message wakes it |

The reasons for a few choices:

* **A second, hidden top-level window** for `WTSRegisterSessionNotification` and `RegisterSuspendResumeNotification`: message-only windows do not
  get broadcasts, and the power notices are one. The hotkeys stay on the message-only window as asked.
* **WinEvents beyond the list**: besides foreground, minimize start, desktop switch and the location of the caret and of the window, the hub
  hooks `EVENT_OBJECT_VALUECHANGE` and `EVENT_OBJECT_TEXTSELECTIONCHANGED` (all out of context, filtered to the foreground window's family). Some
  programs raise no UI Automation text events; their caret and value events still say that the text changed. A caret location change is told as
  `Changed` (a read is cheap and tells everything), a window's as `Moved`. They report objects, never keys.
* `Event::Blur` is sent only when the UI Automation thread sees the focus go to something that is not a text box; every focus change sends
  `Focus`, and a read that finds no box is the loop's `no_box` anyway.

## What was chosen where the API cannot do it

1. **Hotkeys swallow the key.** `RegisterHotKey` has no pass-through. `pass(key)` releases that hotkey, types the key with `SendInput`, and the hub
   registers it again 60 ms later (the system handles the injected key in its input thread, so registering at once would catch our own key).
   While `replace` types, all hotkeys are released (our arrow keys would be caught otherwise).
2. **`SendInput` is asynchronous.** The loop reads the box right after `insert`/`replace` (`read_after_change`), so both wait (up to 200 ms, reading
   every 6 ms) until the box's text is not what it was. A program that does not change (a hung one) simply lets the wait run out; the facts say
   `seen=false`.
3. **A modifier held** (Ctrl+Space was how the word was taken): `insert` waits up to 150 ms for it to be let go, else lifts it in the same `SendInput`
   and presses it again after. Everything we send carries `dwExtraInfo = 0x47524159` ("GRAY").
4. **Replacing**, in this order: (a) a native `Edit`/`RichEdit` window: `EM_SETSEL` + `EM_REPLACESEL` (undo on), after checking that the control's
   text at the place is what the loop saw; synchronous, so nothing is asynchronous about it; (b) a TextPattern range from the caret range moved by
   characters, selected, **checked** that the selection holds the old word (waits up to 150 ms), then the word and the arrow keys that put the caret
   back are sent in one `SendInput`; (c) Backspaces over the word and the few characters between it and the caret, the word, those characters
   again, only when the stretch ends at or just before the caret (at most 8 characters), the text is plain (no newline, no combining marks, no
   objects); (d) `false`. Nothing is typed after the command's deadline, and never when what stands there is not what the loop thinks.
5. **No `EM_EXGETSEL`.** Only messages below `WM_USER` are marshalled between processes; `EM_EXGETSEL` carries a pointer that the other program would
   read in its own address space. RichEdit is read through `EM_GETSEL` and `WM_GETTEXT`. A RichEdit counts a line end as one character while its
   text may be given with `\r\n`, so a RichEdit whose text holds a line end before the caret is **not** read by messages (UI Automation is
   tried first anyway).
6. **"Characters" differ between providers.** `TextUnit_Character` may count a surrogate pair as one or two, and `\r\n` as one or two. The step mode
   (`text::StepMode`) is found from how far `MoveEndpointByUnit(-2000)` moved against the text it returned; every range that is then built is
   **verified** against the text it should hold, and not used when it differs (marks go undrawn, `replace` falls to the next way). Facts:
   `span rectangles missed N of M`, `replace: the range was not found`.
7. **The text window.** 2,000 characters before and 300 after by moving ranges, `GetText(max)` so that a huge document costs little. A selection is
   read up to 400 characters (`picked_cut`: what stands after it cannot be placed, so `replace` there is refused).
8. **Text cleanup** (`text.rs`, tested on every system): `\r\n`, `\r`, U+2028/2029, U+000B/000C, U+0085 become `\n`; U+FFFC becomes a space and is
   remembered (a replacement never swallows an object); U+200B, U+2060, U+FEFF, direction marks and NUL are dropped; U+200C/200D stay. Offsets in the
   raw text are kept for each character.
9. **The caret's rectangle**, each tried one checked by `geom::caret_ok` (finite, 6–200 px tall, touching the box): the caret range's rectangles;
   the range expanded one character to the right (its left edge) or to the left (its right edge; not when that character is a newline);
   `IAccessible` `OBJID_CARET` `accLocation`; `GetGUIThreadInfo.rcCaret` mapped to the screen. The fact says which (`caret=range|next-character|
   previous-character|accessible|guithreadinfo|none`).
10. **Font.** TextPattern attributes of the character before the caret (else after it): `FontName`, `FontSize` (points × the window's DPI / 72),
    `ForegroundColor` (a COLORREF: `0x00BBGGRR`). Mixed values are `IUnknown` variants and give `None`.
11. **Baseline.** The grey text stands on the line the program's own text stands on (round four, below): a classic control (Edit, RichEdit up to 5.0) is asked
    for its font and the line is the top of the caret's rectangle plus GDI's `tmAscent`; elsewhere the caret's rectangle holds ascent + descent of the font and
    what is left is spread as that program does (half above, half below; all above in the new Notepad's RichEdit). The baseline is a whole pixel row. Checked
    from the screen in the e2e (within one pixel, in eight programs, at 100 % and at 150 %).
12. **Chips cannot be tapped.** The overlay is click-through (`WS_EX_TRANSPARENT`), as asked, and the seam has no event for a click. A chip whose
    `tab` is false (it says nothing of a key) can then not be taken with the mouse; the loop decides what such a chip is for. The key cap says "Tab"
    by default: `WinSystem::cap_label()` is a shared cell that the app sets to `→` or `Ctrl+Space` from its setting `accept` (the seam's `Shown` does not carry it).
13. **Theme.** "The apps theme setting" is Windows' `AppsUseLightTheme` (HKCU `...\Themes\Personalize`), read every 2 s. It decides the chip's colours and
    the colour of the grey text when the program does not say (white on dark, black on light, at the person's opacity).
14. **Elevated programs and the secure desktop.** An elevated program that this process cannot read is found from its token (opening it is refused
    for a higher integrity level) or from `E_ACCESSDENIED`; the lock screen, UAC prompt and Ctrl+Alt+Del screen from `OpenInputDesktop` failing.
    `read` is `None` then and `Diag` reports `Problem::Elevated { exe }` / `Problem::SecureDesktop` once, for the tray to explain.
    `WinSystem::diag().problems()` lists them; `Options::problems` is told of each new one.
15. **Text boxes**: control type Edit (50004) or ComboBox (50003) that is enabled, with a ValuePattern that is not read-only (else a TextPattern);
    Document (50030), Custom (50025), Group (50026) or anything with a TextEditPattern, with a TextEditPattern, a writable ValuePattern, or a class
    `Edit`/`RichEdit*` without the read-only style (read from the window's style, without sending it a message). `IsPassword` on anything is
    `secure` (the text is not read). The Chromium page itself is a Document without those, so it is not a box.
16. **Programs.** `exe` is the file name without `.exe` (`QueryFullProcessImageNameW`); for `ApplicationFrameHost` the pid is that of the
    `Windows.UI.Core.CoreWindow` child of the foreground window. `classes` is the element's `ClassName` split on spaces plus those of up to three
    ancestors (raw view), stopping at a Document or Window, so that a wrapper carrying `grayling-box` is found.
17. **Composition.** `TextEditPattern.GetActiveComposition` non-empty, else `ImmGetCompositionStringW(GCS_COMPSTR)` through the focus window's
    input context (only answers for windows of this process in practice; no failure without it).
18. **`SetWindowDisplayAffinity` is not used**; text is anti-aliased in grey scale (a layered window has no ClearType).
19. **Logging.** `diag.rs`: facts are HRESULTs, control types, class names, framework ids, which path was taken, counts. The harness prints them
    as JSON; texts appear in its log only with `GRAYLING_E2E=1`, and only the harness writes them.

## Unsure: look at these on the first real run

* **Chromium** (Edge): does adding UI Automation event handlers make it build its accessibility tree without `--force-renderer-accessibility`,
  and how long does that take (the script waits 1.5 s after the click, then up to 15 s for the first grey text)? Control type, `ClassName` (the class
  list?), `framework` (`Chrome`) and the path in the `focus ...` facts of `summary.txt`. Does a `contenteditable` come as Edit or Document, and is its
  ValuePattern writable? Is `TextPattern2.GetCaretRange` active; does a degenerate range have rectangles?
* **Notepad on windows-2022 (Edit) and windows-2025 (the new Notepad, a RichEditD2DPT)**: `caret=` in the facts, `path=`, whether `replace` went by
  messages or by range; whether `StepMode` was `CodePoint` for text with line ends.
* **WordPad** (windows-2022 only): RichEdit's `\r` / `\r\n` positions (point 5), editable detection by class.
* **The grey text's place**: the screenshots (`*-grey.png`, `*-chip.png`) against the program's text; the `placed` lines give the rectangles.
* **`RegisterHotKey` for a bare Tab/Right/Escape** is allowed on all supported versions; with a suggestion showing, the Tab of a dialog's own
  navigation is taken by us by design.
* **Is the overlay on top** of full-screen and UWP windows (`HWND_TOPMOST` plus `SWP_NOACTIVATE`); does anything take the focus (the foreground
  window must not change when it appears)?
* **`GetWindowTextW`** of another program's window for `title`: documented not to send a message; check it never blocks.
* **Sleep**: `WM_WTSSESSION_CHANGE` on a hidden top-level window and `PBT_APMSUSPEND` through `RegisterSuspendResumeNotification` (the `session change=`
  and `power suspend` facts; not exercised by the e2e test).
* **Event volume**: how many `Changed` events come from `EVENT_OBJECT_LOCATIONCHANGE`/`VALUECHANGE` while typing (count the `event` lines).
* **Narrator and other UI Automation clients**: handlers on the focused element should not disturb them.
* **ARM64**: only `cargo check` was done for `aarch64-pc-windows-msvc`.

## The e2e test

`tools/e2e/windows.ps1` (Windows PowerShell 5.1: C# 5 for `Add-Type`, the .NET Framework's `System.Windows.Automation`) starts the harness, opens each
program, brings it to the front (the foreground-lock tricks: `SPI_SETFOREGROUNDLOCKTIMEOUT`, the Alt tap, `AttachThreadInput`), clicks into it, types
key by key with `SendKeys`, and waits for conditions in the harness's log, never for a fixed time (except for "nothing may show", which waits 1.2–2 s
and then looks). Checked in Notepad: the grey text (`show` event, `placed` rectangle, a visible `GraylingOverlay` window), Tab armed, Tab takes
"questions"; a typo's chip and underline, Tab puts "definitely"; Esc keeps the typo and releases the keys; Tab with nothing showing reaches the
program. Edge: the same in a textarea and a contenteditable; nothing in a password field; nothing in a `grayling-box` textarea (and its class list
reaches the loop). WordPad where there is one; a WPF `TextBox` made by `powershell -STA`. The text of Edge and WPF is read back from the window's
title (the page and the window set it to their text); Notepad and WordPad through UI Automation. Pictures, `harness.log`, `harness.err` and
`summary.txt` (the pass count and the `focus ...` facts of the programs) are the artifacts.

## What the first runs on real Windows showed (windows-2022 and windows-2025)

Found, fixed, and why:

* **Heap corruption on windows-2025 (`0xC0000374`, the harness died about a second after the first Notepad read).** `windows-rs` 0.62 turns
  the by-value `VARIANT` of an implemented `IUIAutomationPropertyChangedEventHandler` into an owned value and drops it, which clears (frees) what
  UI Automation still owns: a double free whenever the property is a BSTR or a SAFEARRAY (the bounding rectangle). The property handler was
  removed: value and location changes come from the WinEvents (`EVENT_OBJECT_VALUECHANGE`, `EVENT_OBJECT_LOCATIONCHANGE`). The handlers that
  remain take no by-value `VARIANT` (`HandleAutomationEvent`, `HandleFocusChangedEvent`, `HandleStructureChangedEvent`). Do not add one.
* **`SendKeys` is not a keyboard.** Its playback waits for the program to process each key; a key that a hotkey swallowed is never processed, and
  while it waits the system drops other injected input: Grayling's `SendInput` right after the hotkey typed nothing (`seen=false`). The test now
  types with `SendInput` and virtual keys (`Win.Press`/`Win.TypeChar` in `windows.ps1`). With real hardware there is no such wait.
* **Torn reads.** Notepad's UI Automation provider updates the selection a moment after the text: a read could show the caret one character behind
  the text (`after=1`), which the loop took for a caret inside a text and hid the grey word. `read_uia` asks the selection again at the end and reads
  again when it moved (three tries; a fact says when it stayed torn).
* **Chromium's ranges run on into the rest of the page** (an empty textarea read as ` \n \n \n `, the other fields' object characters): the
  ranges are cut at the element's own `DocumentRange`.
* **A degenerate range can give the box's rectangle** (a "caret" 640 px wide): a caret wider than 40 px is refused.
* **WinForms' `WindowsForms10.EDIT.app...` edits** have a ValuePattern and no TextPattern: they are read by `EM_GETSEL` like an `Edit`, replaced with
  `EM_REPLACESEL`, and their words' rectangles come from `EM_POSFROMCHAR` (`EM_POSFROMCHAR` is below `WM_USER`: marshalled).
* **Firefox** (UI Automation on, `accessibility.uia.enable`): reading, the caret, grey text, chips and replacing work. A contenteditable is a
  focusable Group with a TextPattern and nothing that says it is editable: a focused one is taken as editable (only for the Gecko framework).
  **Firefox gives no class list through UI Automation** (`ClassName` is empty for web content), so a box of `grayling-box` cannot be told from
  another in Firefox: both suggest. Open: another marker the web code can set (an ARIA attribute Firefox does expose, `aria-description`?).
  The first read after Firefox starts takes up to 1.6 s (reads time out at 250 ms while its accessibility tree is built).
* **Edge has text predictions of its own** (a grey word with a Tab key cap in text areas): the test turns them off with the policy
  `HKLM\SOFTWARE\Policies\Microsoft\Edge\TextPredictionEnabled = 0`. A person who has them on gets two suggestions and Tab is ours while ours
  shows; the app could say so in its settings.
* **A word kept with Esc is never offered again** (the loop's `keep`): the test uses a new misspelling each time (`TYPOS` in the harness).
* **The grey text's baseline.** (Rewritten in round four, below.) Before, the bottom of the caret's rectangle less 0.24 em was aligned: right for browsers, WPF, and Win32
  controls on a good day, 3 px off in Notepad where GDI's ascent is not DirectWrite's.
* **Windows Defender** (`MpCmdRun -Scan -ScanType 3`): the harness, the engine host and the desktop app, release builds: see the `defender` job.

### Measured (the e2e run, windows-2022 / windows-2025)

| | 2022 | 2025 |
|---|---|---|
| a read of the box (median / 95th percentile / longest), about 1,190 reads, last run | 8 ms / 17 ms / 413 ms | 9 ms / 14 ms / 469 ms |
| from the box's last change to the overlay being told, median (min–max over the tests, Firefox's first one apart) | 47 ms (31–54; Firefox's first one 940 ms) | 41 ms (27–51) |
| `RegisterHotKey` for Tab, →, Esc, Ctrl+Space (the `--probe-keys` run: each press arrives) | all four | all four |

The 30–48 ms is mostly the loop's own pause (30 ms before it asks), the read (6–12 ms) and the drawing; the longest reads are the first one
in a program that builds its accessibility tree (Chromium, Firefox) or a window that was just opened.

### Still open

* The server images have no Consolas or Calibri, so the grey text in Notepad/WordPad cannot be judged against the real fonts there.
* Packaged (Store) Notepad: windows-2025's Notepad is the classic `Edit` one; the XAML/RichEdit Notepad of Windows 11 desktops was not on a runner.
* Narrator and other UI Automation clients running at the same time.
* **The read limit is 400 ms, not the loop's 250 ms default** (`WinSystem::read_limit`): on windows-2025 a WPF text box that answered slowly once
  (`read timed out`, then `no focused element hresult=0x80131505`, a .NET timeout) made the loop treat the program as hung at the moment Tab was
  pressed, and Tab was passed to the program. The UI Automation calls keep their own 250 ms timeouts.

## Round two: Hydor's chips, no caret, the packed app, the Store package, Windows 11's Notepad

**The chips** (`overlay.rs`, pictures in the gallery of `windows.ps1`, light and dark): an opaque body (no alpha: nothing shows through), 8 DIP
corners, a one-pixel hairline, a soft shadow (eight faint rounded layers 2 DIP lower; Direct2D has no blur here), the word at 13 DIP in Segoe UI
(the letters that changed semibold), the Tab key cap (dim when Tab is not the chip's); for a word typed wrong a 3 DIP amber (`#f0b429`) bar at the
left, which follows the body's rounded corners (a polygon along the arcs), and none for a suggested word. The mark under a word typed wrong is an amber
dotted line of square dots on whole pixels, just under the baseline (round four, below), so that it does not look like the program's own spell checker. A chip stands with its
left edge on the word's (above it, under it when there is no room), as in `packages/grayling/demo/screenshots/dark-3-typo.png`; that picture has a close
button and a tinted background behind the word, which are not drawn (the seam has no click, and the chip is the loop's).

**No caret** (`Shown.caret: None`, `bounds: Some`): the suggestion is a chip (the letters typed, the rest dim, Tab) just under the box's bottom-left
corner, above its top-left corner when there is no room under it, inside the box at the bottom when it fills the screen's height, always inside the
monitor's work area (`geom::chip_origin_box`, tested). A typo chip whose word has no rectangle is placed the same way (`typo-no-word-rect` in the
gallery); with neither caret nor bounds nothing is drawn. The letters typed come from the last read (`typed_tail`).

**Overlay windows are named** `grayling-grey`, `grayling-chip` and `grayling-marks` (class `GraylingOverlay`), so that a test of the packed app, which
has no log, can tell what shows. The overlay does not draw a frame that is the one on the screen again (the loop repeats `show` every 100 ms).

**The packed app** (`.github/workflows/e2e-app-windows.yml`, `tools/e2e/app-windows.ps1`, shared helpers in `tools/e2e/win-lib.ps1`): builds the pages, the
engine host and the app (`tauri build`, NSIS, unsigned), installs per user and silently, starts the app with `GRAYLING_FAKE=1`, and checks: the welcome
window when `welcomed` is not set (it rendered in WebView2 after a few seconds); with `welcomed` true: the host started by the app, grey text, Tab, a typo and its
chip, Esc, Tab with nothing showing, the dark theme, pause by editing `desktop.json`, a console window (nothing shows), Edge and Chrome (grey text, Tab,
a password field shows nothing), the settings window, quit, hotkeys (Tab, →, Esc, Ctrl+Space can be registered by another program afterwards, and Tab
could not while a suggestion showed), uninstall; Defender on the installer, the installed folder and (`Get-MpThreatDetection`) the whole run.
What the runs showed:

* **Quit leaves the engine host running, by design** (one engine per person and computer, shared with Hydor and the command line; it ends by
  itself after ten idle minutes). The test accepts that and asks it to stop. **A running `grayling.exe` cannot be replaced or deleted**, so the NSIS
  uninstaller left it behind: `apps/desktop/src-tauri/windows/hooks.nsh` (`installerHooks` in `tauri.windows.conf.json`) runs `grayling.exe stop` before
  installing and before uninstalling. Open for the person who owns the shell: whether quitting the app should also stop the host when no other client is
  connected (the tray's "Quit Grayling" and "nothing left running" read as if it would).
* **The silent uninstaller keeps the person's data** (`desktop.json`, bags, the host's files: they are in the install folder, `%LOCALAPPDATA%\Grayling`, which is
  also the data folder) and removes the programs. There is no switch for the data in the silent path; the installer's own page was not tried.
* **The tray icon's menu** was photographed (found with UI Automation in the notification area, opened with a right click): it works on both systems.
  It offers "Leave out <program>" for whatever was in front (on the runner `SystemPropertiesPerformance`).
* **Memory** (private bytes; the fake host has no model): the hidden app at rest 4.7–5.1 MB, its host 1.6–1.7 MB, 10–11 MB after typing for 20 s; with the
  settings window open 107–110 MB in 8 processes (six `msedgewebview2` processes carry 95 MB of that, as WebView2 does). **CPU**: 0 to 0.08 % of one
  core idle for 60 s; typing a key every 60 ms: the app 0.2–4 % (windows-2022; it varied between runs) and 10–13 % (windows-2025) of a core, the host 0.1–0.4 %. Open: why 2025 costs more per key (its reads are the cheaper ones, 5 ms; the Direct2D device-context target draws in software, and each draw makes text formats, layouts and brushes anew: to be profiled). Each key costs a read
  (5–9 ms on 2025) and a draw; the read's UI Automation calls about the box (control type, class, patterns, the classes round it) are now asked once a
  second and not for every read, and an unchanged frame is not drawn twice.
* **Windows 11's Notepad has autocorrect**: it corrected the typo itself before Tab or Esc could act. The test reports that as skipped for that program.

**The Store package** (`packaging/msix`, placeholder identity `Grayling.Unconfigured`, `CN=Grayling contributors`): `build-msix.ps1` had a bug that stopped it
on every run (`$out` is `$Out`: PowerShell names are not case sensitive, so the folder's `DirectoryInfo` replaced the string parameter): fixed. The test signs the
bundle with a self-signed certificate that is made on the runner and put in `LocalMachine\TrustedPeople` there only (and removed), installs it with
`Add-AppxPackage`, and finds: it starts (`shell:AppsFolder\<family>!Grayling`; the user's `GRAYLING_FAKE` reaches it), runs from `C:\Program Files\WindowsApps\...`, the
engine host starts from the package's folder, the data (`engine.json`, `host.log`, `desktop.json`) is in the user's own `%LOCALAPPDATA%\Grayling` and the package's redirected folder is empty
(no virtualization of these writes), the startup task `GraylingStartup` is `State=2` and there is no Run-key entry, and grey text and Tab work in Notepad. A packaged program cannot be
started from outside the package (access denied), so `grayling stop` and `--quit` are not used there. Open: the Store's real identity and a signed bundle (needs the Partner Center values).

**Windows 11's Notepad** is on the **`windows-11-arm` runner** (Windows 11, build 26200; `Microsoft.WindowsNotepad` 11.2605, packaged), not on the Server images (their Notepad is the classic
`Edit`). It is now one of the three systems of `e2e-windows.yml` (it does not fail the workflow yet: it is an ARM runner with a toast, Search and a Microsoft-account window that
take the focus; the script closes them and checks the focus before each test). Its text box is a `Document` of class **`RichEditD2DPT`** (inside `NotepadTextBox`) with a TextPattern and a caret range; it is
read as a RichEdit: `caret=range`, the font Calibri/Segoe, and `edit_kind("RichEditD2DPT")` is a RichEdit (Microsoft documents the Rich Edit control's UI Automation provider and its D2D
variant `RichEditD2DPT`; messages such as `EM_GETSEL` are used only where the text has no line end before the caret, UI Automation first). The caret rectangle is 34 px tall for a 14.7 px font (the paragraph spacing is
below the line), which the baseline rule handles as for WordPad. Grey text, chips, Tab and replacing worked there (164–175 of 170–176 checks in three runs; the failures were the program's autocorrect and focus taken by other windows during Edge's and Notepad's tests, not the same ones twice).
Open: x64 Windows 11 desktop (the arm runner runs x64 programs emulated; the harness was built for aarch64).

## Round three: the folders, update and uninstall while it runs, the Node client, the Store package

**Folders (decided before the first release: no migration).** Windows data is `%USERPROFILE%\.grayling`, models `%USERPROFILE%\.grayling\cache`
(`GRAYLING_HOME` still overrides): `crates/grayling-protocol/src/paths.rs`, `packages/grayling/src/node/paths.ts` and their tests (the pipe's digest is
now of the SID and `...\.grayling`: `cc8fb76aecf5cc5e` in both), design.md, protocol.md, PRIVACY.md, the Python README. Why: a packaged app's writes under AppData are
redirected into its package, and `%LOCALAPPDATA%\Grayling` is the setup program's install folder (the uninstaller would have taken the data with the
programs). What the Store package showed *before* the change (round two): writes by the packaged app and its host to `%LOCALAPPDATA%\Grayling` were **not** redirected
on windows-2022 and windows-2025 (no virtualization of those writes was seen), so the redirect is a documented rule of the platform that did not bite
there; the move to the person's own folder makes the point moot.

**The three proofs with the package installed** (`app-windows.ps1`, windows-2022 and 2025, passing): (a) the packaged app starts the host from the package's
folder; `engine.json` is at the real `%USERPROFILE%\.grayling` and names that very process; an unpackaged `grayling status` and the Node client
(`tools/e2e/node-client.mjs`) find the same pid; still one host. (b) An unpackaged `grayling serve` first, then the packaged app: one host, the same pid,
the app is its client. (c) The setup program's copy and the Store copy both installed, in either order: the second one ends, the first shows its window (the
single-instance rule holds across the two: the named objects are shared by a full-trust package), one host, and a suggestion shows once (one `grayling-grey` window).

**Update and uninstall while it runs** (`apps/desktop/src-tauri/windows/hooks.nsh`). Tauri's NSIS template runs
`NSIS_HOOK_PREINSTALL` and `NSIS_HOOK_PREUNINSTALL` **before** its own `CheckIfAppIsRunning` (which looks for the app's exe by path in `$INSTDIR`, and
asks or kills), so the hook can be gentle first. **It starts no shell and no script** (an installer that writes a script into `%TEMP%` and runs it with
`-ExecutionPolicy Bypass` is what malware does, and scanners score it): two plain `nsExec::Exec` calls of the program's own files. `grayling-desktop.exe --quit` (when
it exists) ends the copy that runs and **comes back only when that has happened**, up to 5 s (the second copy that the single-instance plugin makes ends as soon as it
has said the word, so the copies that run are noted first, a marked helper says it, and the waiting is done on their handles); `grayling.exe stop --wait --folder` asks
the host to end, waits up to 10 s until its process has ended, and then, as a last resort, ends every process whose program file is **in the install folder** (found with
`CreateToolhelp32Snapshot`, its file with `QueryFullProcessImageNameW`, ended with `TerminateProcess`; never by name alone, never itself, never `uninstall.exe`).
Tested: 0.1.0 installed and running with its host,
0.1.1 (another host: 4 KB appended to the program) installed over it with `/S` and with `/P /UPDATE`: exit 0; no window for `/S`, only the passive "Grayling Setup" progress
window (class `#32770`, closes by itself) for `/P /UPDATE`; the new app and host are the installed files, Add/Remove Programs says 0.1.1, the old host process is gone, the new
version starts and starts one host. After the installer **the app is not running** (the template does not restart it for `/S`; the updater's code starts it), which the test notes.
Uninstall while the app and host run: the folder is gone, the Run entry is gone (the template removes `HKCU\...\Run\Grayling` itself, except on an update), `.grayling` is kept.
**What "Delete the application data" does**: Tauri's template removes `%APPDATA%\com.algoprog.grayling` and `%LOCALAPPDATA%\com.algoprog.grayling` (the web view's folders), and only
when the box is ticked (or `/DELETEAPPDATA`) and not on an update. `NSIS_HOOK_POSTUNINSTALL` makes the same box delete `%USERPROFILE%\.grayling` too (settings, sentences, models), and only then;
tested both ways. A silent uninstall keeps it.

**The Node client** starts a copy of the package's program from `<data>\bin\<version>\grayling.exe` on Windows (`startableProgram`, unit-tested with `platform: 'win32'` on every
system; README and docs/protocol.md say so); `npm test` now also runs on windows-2025 in `ci.yml`.

**The manifest asks for `runFullTrust` and nothing else** (checked by the test, which reads `AppxManifest.xml`); the app, its settings (pause by editing `desktop.json` in `.grayling`) and the startup
task (`State=2`) work with the new folder.

### Round three: what else the runs showed, and what is open

**Found by the runs**
- *Git's bash has another `whoami`.* On GitHub's Windows computers `whoami` in a bash step is GNU's (no `/user`), so the Node client's SID lookup failed and fell back. The client now
  runs `%SystemRoot%\System32\whoami.exe`. (The Rust side asks the system itself and is not affected.)
- *Node tests on Windows.* The fake host of the test suite listens on the named pipe there, so the client's tests run on windows-2025 (`ci.yml`, `npm (windows-2025)`). Two assertions
  need Unix: the executable bit of the platform package's program and the `0600` mode of the texts file; both are skipped on Windows. Still skipped there, by design: the tests that
  start a *real* program or a shell-script stand-in over a Unix socket (`node-real`, `node-real-models`, `node-fake`, `node-example`, `node-install`, `node-spawn`); the real thing on
  Windows is covered by `tools/e2e/node-client.mjs` inside `e2e-app-windows`.
- *The installed `grayling-desktop.exe` is not byte-equal to the 0.1.1 build copied from `target/release`* (the host is). The version resource says 0.1.1 and the update test accepts
  that (it prints all three hashes). Probably Tauri embeds the frontend/bundle in a second link; not looked into.
- *A first `grayling-desktop.exe --settings general` with no app running starts the first instance* and does not return: the test starts the app first, and every call that may block has a time limit.
- *Ending a process takes a moment* (packaged ones sometimes two tries): `Kill-All` waits until the processes are gone.

**Open (for the person to decide or check)**
1. `/S` and `/P /UPDATE` leave the app **not running** after an update (the template does not start it; whether Tauri's updater starts the app after `/P /UPDATE` was not observed: the test runs the installer by hand). If a silent update should relaunch the app, the hook's `NSIS_HOOK_POSTINSTALL` could start it (only when it ran before: the script could leave a marker).
2. Tauri's own uninstall page: the box "Delete the application data" now also deletes `%USERPROFILE%\.grayling` (settings, sentences, personal model, models). Its label is Tauri's and says nothing
   about that folder: worth a line on the page (a custom page in the installer) before the first release.
3. Updating while a *Store copy* runs is the Store's to do (it ends the app itself); the hook only concerns the setup program's copy. Not tested with a Store update (needs a second signed package).
4. A person with two accounts on one computer has two `.grayling` folders (one per profile) and two hosts, as designed; Remote Desktop / fast user switching were not tried.
5. If `%USERPROFILE%` is on a network or redirected folder (company computers), a named pipe is still local but the data folder is not: not tried; `GRAYLING_HOME` moves it.
6. The Node client leaves `<data>\bin\<version>` folders of the *current* version behind on purpose; older ones are removed only when nothing holds them. Whether a person should get a way to remove
   them (`grayling uninstall-data` does, with the rest) was left as is.
7. windows-11-arm: `e2e-windows` ran there in earlier rounds; `e2e-app-windows` is on windows-2022 and windows-2025 only (the app build for arm64 is not in the workflow).
8. windows-11-arm (`e2e-windows`, which does not fail the workflow there): the last run had four failures, all in Notepad's screen-reader and replace checks, with a console window
   saying "Windows Subsystem for Linux must be updated" holding the focus; windows-2022 and windows-2025 pass. Not looked into further.
9. Edge: since main's policy leaves programs with suggestions of their own alone (`OwnSuggestions`: Edge, Word, Outlook), both e2e scripts let Edge in with `let_in` for their Edge section; the default
   (nothing shows in Edge) is the policy's unit tests', not e2e's.

## Round four: the baseline, the dotted line, the chip's letters, the processor time

**Measured from the screen, in the e2e** (`Check-Baseline`, `Check-Dots`, `Check-ChipLetters` in `tools/e2e/win-lib.ps1`; the picture is of the screen, not
of what the overlay thinks): the lowest row of the dark letters just before the caret ("es" of "ques", no descender) and of the grey letters after it ("tions":
none either) must be within 1 px, and so must the x-heights (the median of the letters' tops); rows that are ink from side to side (a box's border) are not
letters. At 100 % in Notepad, WordPad (2022 only: Server 2025 has none), Edge, Chrome, Firefox, a WPF box, a Windows Forms box, and the packaged Notepad of
Windows 11 (the arm runner); at 150 % in Notepad, the Windows Forms box and Edge. Windows 2022 and 2025: every one is 0 px (the x-height of the small
Windows Forms font 1 px). Notepad before this round was 3 px off on both.

* **Classic controls (Edit, RichEdit 3.0/5.0, WinForms' boxes) stand on GDI's line.** The font is the control's own (`WM_GETFONT`, then `GetObject` on the handle:
  Windows gives another program's font handle here: Notepad's `Consolas -15` came out, em 15 ascent 14 height 18). A RichEdit that does not say (WordPad) and a
  box with no font at all give no handle: the family and size of UI Automation are made into a GDI font at **whole pixels**, as a control makes its own
  (that is why the grey text was "a little too small": 14.67 px against GDI's 15). The baseline is the top of the caret's rectangle plus `tmAscent`. `EM_GETCHARFORMAT`
  and `EM_GETZOOM` are `WM_USER` messages with pointers, which Windows does not carry between programs, so a RichEdit's **zoom** is not read (the size is the unzoomed
  one: open). The grey text's size is the control's em in pixels times the person's `size`.
* **Everything else** (browsers, WPF, the new Notepad): the caret's rectangle holds ascent + descent of our font at the size drawn, and what is left over (or short of it) is
  spread **half above and half below**, except in the new Notepad's RichEdit (`RichEditD2DPT`), where the line is 34 px for a 19.5 px font and the text stands at the
  **bottom** of it (the `Spread` of `layout.rs`). The earlier rule for a rectangle "much taller than the line" (the top) was for WordPad and is now the classic
  controls' own.
* **The baseline is a whole pixel row** and the layout is drawn so that its own baseline is on it (GDI text stands on one; fractional placement blurred the letters
  and made a half pixel of error).
* **The dotted line** (`layout::dots_row`): square dots on whole pixels (Direct2D, no anti-aliasing: `FillRectangle`), a dot's size apart, the dot 1.5 DIP rounded
  (2 px at 100 % and at 150 %), the first row where the middle of the line is 2 DIP under the baseline. It was a dashed stroke with round caps through the feet of
  the letters. Checked on the screen: the first dot row is under the letters' bottom row, within 6 px of it, and every dot and every gap has the same size.
  Where a letter has a descender ("g", "y") the line crosses its tail, as the program's own spell-check line does.
* **The chip's letters** (`draw_chip`): in a fix, the letters that did not change are in the muted colour (`#4b5260` light, `#c4c8cf` dark: the web chip's
  `--grayling-chip-fg`) and the ones that changed semibold in the full one (`#14161a`, `#f3f4f6`: `--grayling-chip-fg-strong`); under a contrast theme the weight alone says it. The e2e
  checks that the strongest column of the word is clearly stronger (12 %) than the strongest of its first quarter, for a fix that has changed letters (not for a letter taken out).

**150 % on a runner.** The display is 1024×768, where Windows offers up to 125 %. `ChangeDisplaySettings` to 1920×1080 (offered by the Hyper-V video driver) lifts it to
175 %, and `DisplayConfigSetDeviceInfo` with the packet type −4 that the Settings page uses (relative to the recommended step; it is not in the headers) sets 150 %:
programs are told (`WM_DPICHANGED`) as when a person does it. The test boxes are built with a per-monitor-v2 manifest. **Not tried at 150 %: a WPF box** made in the test
(it wraps while Windows tells it the scale, and what it reports then is not where its text is: the grey text lands on the wrong line; a WPF program that follows the
scale correctly is another matter, and a real one should be tried).

**Where the processor time went** (`perf.rs`, a fact every five seconds with the counts and milliseconds; `GRAYLING_E2E_REPORT=<file>` has the app write its facts as JSON
lines, as on macOS; the app's e2e prints the lines made while typing, and `-Quick` stops there). Typing into Notepad for 20 s, one key every 60 ms, Server 2025 / 2022 (the app's processes together; a runner's numbers vary by a point from run to run, so the e2e
checks the better 10 s of the 20 against the goal of 4 %):

| | reads | read | draws | CPU (2025) | CPU (2022) |
|---|---|---|---|---|---|
| before | 28/s | 10 ms (2025), 5 ms (2022) | 9/s at 0.8 ms | 13.9 % | 0.3–4 % (noisy) |
| Edit read by its messages | 28/s | 2.0 ms | 9/s at 0.6 ms | 5.9 % | 0.9 % |
| and no `GetFocusedElement` for it | 28/s | 0.7 ms | 9/s at 0.6 ms | 5.5 % | 0.3 % |
| and no UI Automation handlers on it | 17/s | 1.0 ms | 9/s at 0.8 ms | 4.0 % | 0 % |
| and no composition question | 17/s | 0.9 ms | 9/s at 0.8 ms | 3.2 %, then 2.9 % (halves 3.6 and 2.0) | 0–0.1 % |

The draws were never the cost (Direct2D into a DIB, 0.6 ms, under 1 %). The cost was **UI Automation**: the TextPattern of an Edit control is a proxy in our own
process that sends dozens of `EM_` messages for one read, `GetFocusedElement` is over a millisecond on Server 2025, and its event handlers (text changed, selection
changed, structure changed) cost several percent of a core for a person typing at speed. So a plain Edit control (Notepad, the text boxes of Win32 and WinForms) is read by its
three messages (`WM_GETTEXTLENGTH`, `WM_GETTEXT`, `EM_GETSEL`), its caret comes from `GetGUIThreadInfo`, its element is kept until the class cache runs out (1 s) while the window with
the focus is the same, and UI Automation's handlers are taken off it (the WinEvent hooks tell of its changes); its font is the control's own. For everything
else the cost per read is the same as before (about 10 ms of wall time on Server 2025 in Edge or the new Notepad), reduced by keeping the font (1 s, same line) and the
bounds (0.3 s) of a box instead of asking at each key. Open: a UI Automation read of a browser's box or of the new Notepad is still ten milliseconds; a cache request
(`IUIAutomationCacheRequest`) or fewer calls per read are the next thing to try.

**Open** (round four)
1. A RichEdit's zoom is not read (see above); at a zoom other than 100 % the grey text is the unzoomed size.
2. A WPF box at 150 % was not measured (see above).
3. The new Notepad (arm runner, packaged): the baseline is within 1 px at 100 % and 150 %; its checks of the dotted line, the chip's letters, and replacing fail on that runner
   (its own autocorrect and the focus taken by other windows, as in round three), so those are not shown to hold there.
5. What the other processor time of the app is (about 2 of the 3 %: the engine link, the Tauri side, the WinEvent hooks' callbacks, 86 a second while typing). `perf.rs`
   says the loop's, the UI Automation worker's, the overlay's and the hub's thread times in each line (a runner's clock ticks every 15.6 ms, so they are coarse);
   the link thread and the rest were not registered.
4. The chip's letters check measures contrast by columns, not by letter; a fix that changes a thin letter ("l", "i") can pass or fail by a column. It uses the first typo
   that has a changed letter.

## What the installer and the app start on Windows (and why)

None of it is a shell (`cmd`, `powershell`), a script, `schtasks`, `reg`, `taskkill` or `wmic`. Everything below is a program started by its own file, with arguments, and nothing
is written out to be run.

| Who | What | Why |
|---|---|---|
| the installer (hooks) | `grayling-desktop.exe --quit`, `grayling.exe stop --wait --folder` (of the folder being replaced or removed) | the running program cannot be replaced; see above |
| the installer (Tauri's template) | `WebView2` bootstrapper (downloaded, silent), nothing else | the app's web view |
| the uninstaller | `RMDir /r` of `%USERPROFILE%\.grayling`, only when "Delete the application data" is ticked and the folder is not a junction or a link (`GetFileAttributesW`, `FILE_ATTRIBUTE_REPARSE_POINT`) | NSIS itself, no program |
| the app | `grayling.exe serve` (the engine host, by its file beside the app), `grayling.exe version`, `grayling.exe fetch` (downloads), `grayling-desktop.exe --updates` (the update check, itself) | the engine, its version, models, updates |
| the app (autostart) | nothing: the registry value `HKCU\...\Run\Grayling` is written with the registry API (the autostart plugin); the Store package has a startup task in its manifest | start at sign-in |
| the host | `llama-server` (llama.cpp, a program downloaded from github.com), `nvidia-smi.exe` by its System32 path (is there a GPU), `uv` and the Python it makes, which runs the learning script `train.py` of the personal model **only when learning is on** (the one case that is an interpreter with a file of ours as its argument; it is never started by the installer) | suggestions, learning |
| the app's links | the system's default browser through `ShellExecute` of the address (the opener plugin), for the privacy page and the like | opening a page |
| the Node client | `grayling.exe` (a copy under `<data>\bin\<version>`), `whoami.exe` by its System32 path (the user's SID, for the pipe's name) | the client's program; the SID |

`whoami.exe` is the one left that the product starts and does not make: a program of Windows, by an absolute path, with fixed arguments, run by the Node client only when the
package is used from Node on Windows. A native way without a dependency was looked for (the SID is in no environment variable and Node has no call for it); `grayling paths --json` would
give the pipe's name, but the client needs the data folder (which finds the program) before it can start one, so it stays.

## Round five: no PowerShell, boxes that complete by themselves, the monitors

* **The installer starts no shell** (see "What the installer and the app start", above): `grayling stop --wait --folder` and `grayling-desktop --quit` (which now come back only when the
  process has ended) are the whole of the hooks; the data folder is not removed through a junction or a link. Proved in `e2e-app-windows`: the update over a running copy with `/S` and with
  `/P /UPDATE`, the uninstall while it runs, and `--quit` and `stop --wait` coming back when the programs are gone.
* **`BoxState::own_suggestions`** (a box that completes inline by itself: ARIA `autocomplete` `inline` or `both`; policy.rs leaves it alone). Found on the runners (windows-2022 and 2025, Edge,
  Chrome and Firefox of the images), with a page that has `<textarea class="grayling-box" aria-autocomplete="inline">`, a `div role=textbox aria-autocomplete=both` and an
  `input role=combobox aria-autocomplete=inline`:
  - **Firefox**: UI Automation's `AriaProperties` is **empty** (`aria=[]`) and so is its class list (`ClassName` empty): both were holes. **IAccessible2's attributes carry them**: `text-model,display,tag,autocomplete,id,class`
    with `autocomplete:inline`, and the class. The element's IAccessible comes from the LegacyIAccessible pattern (Firefox's bridge gives it), `QueryService` gives IAccessible2, and `get_attributes` is called by
    its place in the interface (index 45: IAccessible2 is not in the headers the bindings are made from). All three boxes are read as `own_suggestions` and nothing shows in them. "Firefox gives no class list" is no longer a hole for `grayling/web`'s boxes.
  - **Chromium (Edge, Chrome)**: `AriaProperties` has a short list of its own (`expanded,multiline,multiselectable,required,hasactions`, `haspopup` for a combobox) **without `autocomplete`**; the
    LegacyIAccessible pattern gives no IAccessible, the window's client object does (`AccessibleObjectFromWindow`, `accFocus`), and its IAccessible2 attributes are `tag,name-from,explicit-name,text-align`,
    its states `0x400`: **`aria-autocomplete` is in none of them**, for a textarea, a `role=textbox` or a `role=combobox`. So a Chromium box is told by its **class** (`grayling-box`, which UI Automation's
    `ClassName` gives), as before; the e2e checks that a `grayling-box` textarea is known by its class or its ARIA and that nothing shows in it, and **skips** the ARIA-only boxes in Edge and Chrome, saying so.
    Chromium is not asked for IAccessible2 (asking turns more of its accessibility on, for nothing).
  - The fact of each read says what was found (`aria=[names | ia2 names states=0x..]`, `own_suggestions=`): names, never values.
* **`System::screens()`**: the monitors' rectangles (`EnumDisplayMonitors`, physical pixels of the virtual screen: the same units as the boxes'), read again after `WM_DISPLAYCHANGE` (the hub's session window
  bumps a counter). Checked in the harness: the loop was told the primary screen's rectangle, and after the resolution changed (the 150 % run) the new one.
* **Edge** is left alone until let in (`OwnSuggestions`): the e2e scripts write `let_in: ["msedge"]` for their Edge parts (round four, item 9).
