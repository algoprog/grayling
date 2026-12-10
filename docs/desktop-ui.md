# The app's windows

`apps/desktop/ui` (the pages: Vite, TypeScript, Preact, plain CSS) and `apps/desktop/src-tauri` (Rust). They meet here.

## Commands (`invoke(name, args)`), each answers the new `AppState` unless it says otherwise

```ts
interface AppState {
  version: string; engine: string; platform: 'macos' | 'windows' | 'linux';
  settings: DesktopSettings;                 // docs/desktop.md "Settings", same names
  host: { connected: boolean; error?: string; settings?: HostSettings; status?: HostStatus };  // protocol.md, snake_case as on the wire
  permission: { needed: boolean; granted: boolean };                       // macOS Accessibility
  input: { needed: boolean; installed: boolean; active: boolean; detail?: string };  // Linux input source
  bag: { sentences: number; months: { month: string; sentences: number }[]; key: 'keychain' | 'file' | 'none' };
  problems: { kind: string; name?: string; text: string }[];  // e.g. { kind: "hotkey", name: "Tab" }: the pages say each kind in words
  update: { version: string; notes?: string; progress?: number } | null;
  updated: { version: string; notes?: string } | null;  // this copy was updated by itself to this version and no page has said so yet: General shows "Updated to {version}" once
  autostart: boolean;
  update_by: 'app' | 'store' | 'package' | 'none';  // who brings new versions: the app itself, the Microsoft Store, a package manager, or nobody (no updater key)
  screen_reader: { running: boolean; quiet: boolean };  // a screen reader runs; quiet: it runs and settings.with_screen_reader is off (the app shows and reads nothing)
  system_predictions: boolean | null;       // macOS shows grey words of its own (true) or not (false); null: this system has none to turn off (not macOS, or before macOS 14)
}
app_state()                                  set_settings({ patch })            set_host_settings({ patch })
pause({ minutes })            // 0 goes on, -1 until turned on again, -2 until tomorrow morning (6 o'clock: the one function the tray uses too)
ask_permission()              open_permission_settings()      set_up_input_source({ remove })
set_system_predictions({ on })  // macOS' own inline predictions on or off (apps/desktop/src-tauri/src/predictions.rs); null state: nothing to do
set_up_models({ small_only }) // starts the downloads (a failed set-up starts again at once)
retry()                       // forgets the failures the engine is waiting out and starts again now
open_models_folder()          // opens the language model's folder in the file manager, making it first; answers nothing
bag_list({ query, month, offset, limit }) -> { items: { id: string; text: string; month: string }[]; total: number }
bag_delete({ ids?, month?, all? })           learn({ action })                  // now | pause | stop | forget
forget_kept()                 reset_counts()                  set_autostart({ on })
programs() -> { id: string; name: string; state: 'on' | 'off' | 'never'; why?: Why; running: boolean }[]   // never: cannot be let in
// Why = terminal | editor | remote | vm | passwords | prompt | lock | own_suggestions | spreadsheet | claimed | left_out | own: a code; the pages say it in words
pick_program() -> { id, name } | null        check_update()   install_update()   updated_seen()  // the page showed `updated`: not again
open_url({ url })             finish_welcome()                quit()
try_suggest({ request }) -> SuggestResponse | null    // not an AppState: the try-it box of the welcome (see below)
```
**Screen reader.** `screen_reader.running` comes from the loop (macOS, Windows: `Handle::screen_reader()`) or from `grayling-ibus status --json` (Linux: looked at every 30 s, every 3 s while a window is open); `quiet` is
`running && !settings.with_screen_reader`. The words a screen reader is told (`words.rs`: "questions, Tab") are made by the app in the language of the windows and given to the loop (`Config::speech`).
Events: `state` (an `AppState`, at most every 150 ms), `show` (`{ page }`: the tray asks the settings for a page: `general`, `suggestions`,
`programs`, `learning`, `model` or `about`).

**Grey words of other programs, and of macOS.** Never twice in a box (docs/design.md, "Shown once"). A program that has predictions of its own
(Edge, Word, Outlook: `own_suggestions`) or is a spreadsheet (Excel, Numbers, Gnumeric, LibreOffice Calc: `spreadsheet`, where Tab moves to the next cell) is
left alone, and the person may let it in (its switch on Programs). Under an `own_suggestions` program the page says "Has grey words of its own" and, under it, "Turn them
off there before you let Grayling in.", and for Edge where: Settings → Languages → Use text prediction, in Edge's own names of those menus in each language
(`ui/src/hostwords.ts`, `turnOffThere`). macOS (14 and later) shows grey words of its own, on unless `NSAutomaticInlinePredictionEnabled` says otherwise:
`system_predictions` says so (`predictions::state()`, `null` where there are none) and `set_system_predictions({ on })` changes it (`predictions::set`);
programs that are open follow when they are started again. The welcome's "Allow" step (macOS only, only once the permission is given, and only while `system_predictions` is true; the numbered steps and the two buttons are gone by then, so that the page fits the 720 × 560 window in every language: a test measures it) asks once:
"macOS shows grey words of its own. Two sets get in each other's way." with [Turn macOS's off] and [Keep both] (after the first it says "Off. Programs
that are open follow when you start them again."); General has a row with a switch for it where the state is not null. The mock has `system_predictions: true`
on macOS and `null` elsewhere. On the other systems both functions of `predictions.rs` answer `None` and `false`.

**`try_suggest`.** The box in the last step of the welcome is `attach()` of `grayling/web` with `send: (req) => invoke('try_suggest',
{ request: req })`. `request` is the JSON of a `SuggestRequest` (packages/grayling/src/index.ts) and the answer is the JSON of a
`SuggestResponse`, or `null` for nothing to show (the engine is not ready, `none` in protocol.md). It asks the engine host as a client of its
own (`tab`: the box's `client`) and shows through the box itself, so it works without the app's overlay. The page sends no `fix`, precision or
next word: the app adds them from the person's settings, as the Node client's `optionsFor` does for an app's page (`link::page_request`), so a
word typed wrong is looked for only there, and the box suggests as the app does elsewhere. A failure is not shown to the person: the box
just has no word. The pages open no address themselves: `open_url` is told a `https://github.com/algoprog/grayling…` address and the app opens it
in the system's browser.

**Which window.** One `dist/index.html` serves both windows. The settings window is `index.html?window=settings`, the welcome
`index.html?window=welcome` (the pages fall back to the window's label, `settings` or `welcome`, and else to `welcomed`). `finish_welcome()`
answers, the pages say "You are all set" and the app closes the window when it likes. `?page=<page>` opens a settings page.

**The Dock (macOS).** The app is a menu bar app at sign-in and when it runs with no window: no Dock icon, no entry in Cmd+Tab (`LSUIElement`,
and the `Accessory` policy set in `setup`). While its welcome or Settings window is open it is a Dock app (`Regular`, set in `panes::bring_front`):
the Dock icon and Cmd+Tab, the window comes to the front. When the last window is destroyed (`on_window_event` in `lib.rs`, `panes::window_destroyed`)
it goes back to `Accessory`. A click on the Dock icon opens Settings (`RunEvent::Reopen`). Windows and Linux do not change.

**Numbers of the set-up and of memory** come from the host's status (protocol.md): `host.status.setup` is `{ what: "small" | "llm" | "llama", done, total }` in
bytes while something is downloaded (beside the `detail` text), `host.status.memory` is `{ host_mb, llm_mb }` (refreshed at most every 5 s). The host tells no
time left: the pages work it out from the pace of the download after 8 seconds of the same one, and show none before. For learning it is worked out from
`training.started_at` and `progress` after a minute and 5 %.

**Words from the app and the host.** What reaches the pages in English is put in the window's language where it is a known sentence, by pattern
(`ui/src/hostwords.ts`): the host's progress ("Downloading the small model: {a} of {b} MB"…), `host.error`, `host.status.detail`, the language
model's `detail`. Anything else shows as it comes. Problems are said by `kind` (`hotkey`, `elevated`, `secure-desktop`, `accessibility`, `hung`,
`overlay`, `loop`, `autostart`; `permission`, `input` and `host` have banners of their own) with `name`; `text` is the app's own sentence (in the
person's language, as the tray says it) for a kind the pages do not know. A program's `why` is a code (above).

**`check_updates`** (a setting of `desktop.json`, true): **Update automatically**, only where `update_by` is `app`: the app looks every four hours, downloads at once and
installs while nobody is typing (docs/desktop.md, "Updates"); General → Updates has the switch, hint "Looks a few times a day on github.com and installs new versions while
you are not typing." Off: nothing by itself; the person's own "Check for updates" works either way. After an update that the app made by itself, `updated` has the
version and its notes until the page has shown them once: General shows a banner "Updated to {version}" (the notes under it) and calls `updated_seen()`.

**Words kept as typed, today's numbers.** "Words taken" is `taken + mid_taken + fix_taken` of `usage.today`, "keystrokes saved" is `saved + mid_saved`,
"right of shown" is `(taken + typed_through + mid_taken + mid_through + fix_taken) / (shown + mid_shown + fix_shown)` (not shown until 5 were shown).
The tray's "Keystrokes saved today" is the same sum.

**The mock.** Outside the app (a browser, a test) the pages talk to a mock of everything above: `?mock=<scenario>` with `first-mac`, `first-windows`,
`first-linux`, `setting-up`, `ready`, `paused`, `learning`, `failed`, `host-gone`, `no-llm`, `bag`, `update`, `problem`, `screen-reader`; `&platform=macos|windows|linux`,
`&theme=dark|light`, `&lang=de`, `&scale=2` (text size), `&status=setting-up|ready|failed`, `&live=1` (set-up and learning move on by themselves).
`npm run dev` in `apps/desktop/ui` and open `http://localhost:5173/?mock=ready`.

## The tray (menu bar)

The fish; on macOS the app is in the Dock only while a window of it is open (see "The Dock" above); hollow while paused or off, with a dot while setting up or learning. Menu: what it is doing now (one line, not clickable) ·
Suggestions on · **Improve the last sentence** (grey until "Fix whole sentences" is on and Grayling is not paused; it sends `Control::Improve` to the loop, docs/desktop.md "Whole sentences") · Pause for an hour / until tomorrow (6 in the morning) · Leave out <the program in front> · Keystrokes saved today · Settings… · Quit Grayling (the engine host ends with it when no other client uses it: `stop` with `if_alone`, docs/protocol.md).
A left click opens Settings on Windows and Linux, the menu on macOS. While `screen_reader.quiet` the fish is hollow (as paused) and the line says "Quiet while a screen reader is on".

## Welcome (first start; a window of 720 × 560)

1. **Hello.** The fish; "Small grey words that swim ahead of your cursor."; a line of text typing itself as the program really does: the rest of the
   word in grey and ONE next word, dimmer ("co" → "me" and " to"); Tab takes "me", then Tab takes "to" and the next one comes, a word at a time, never
   several at once (the same in the live preview of the Suggestions page, in every language; stands still with reduced motion); Next.
2. **Your words stay yours.** Four short lines with icons: It reads the box you are typing in, never the keyboard (on Linux, where the program is the input method: "It is your input method: keys pass straight through, and none is kept.") · Never in password
   fields, terminals or password managers · Nothing you type leaves this computer · One switch leaves out any program. Then a card with the
   learning switch, **on**: "**Learn how I write** Grayling keeps sentences you finish, encrypted and shuffled, on this computer, and
   learns your words from them at night. You can read and delete them any time." and a link "What exactly is kept". Next.
3. **Allow it to help** (macOS: Accessibility, with a picture of the switch, noticed as it is given; Linux: the input source; Windows: skipped).
4. **Getting ready.** What is downloaded and how big, with progress; a choice "Smaller download (0.3 GB): the small model alone"; meanwhile
   and after: a box to try it in, with three things to try (a word, inside a text, a typo). Done.

## Settings (a window of 860 × 640; a list of pages at the left, narrow: at the top)

- **General**: on/off; paused; start when I sign in; the state (one line and a bar while something is under way; "Quiet while a screen reader is on" with a button that opens the switch on Suggestions and focuses it); today's numbers (words taken,
  keystrokes saved, right of shown); updates.
- **Suggestions**: how sure before showing (More · Balanced · Surer, with a line on what each means); the next word; inside a text; words
  typed wrong; **"Text around the box"** (`text_around`, on): "The text before the box (a message you answer, a question above a field) helps the suggestions, and is learned with what you write. It stays on this computer."; "Space after a word Tab takes" (`space_after`, on) with its one line; the key that takes a word (Tab · → · Ctrl+Space); **Whole sentences**: the switch "Fix whole sentences (preview)" (`fix_sentences`, off): "When you finish a sentence, each mistake gets a dotted line and a label shows the corrected sentence. Tab takes every change at once and Esc dismisses it. It runs on this computer." (The same set also takes the words typed wrong that wait in the sentence, with the switch off too: two or more of them when it ends are one label, one Tab, one Esc, as long as "Fix typos" is on; no new words on the page.) It cannot be switched on while the language model is not running (the host's `status.correct` is not `ready`): the switch is off and its line says "Needs the larger language model, which is not running on this computer." (or "The language model is getting ready." while it starts); one that is on can always be switched off. While it is on a row **Improve the last sentence** shows the shortcut as the system writes it (⌃⇧⌘G, Shift+Win+G, Shift+Super+G) with **Change** (press the new keys; Esc cancels; a shortcut with no Ctrl or Command, Windows or Super key, or Ctrl+Alt without one of those, is refused with the reason) and **Reset**; **Screen reader**: the switch "Suggest while a screen reader is on" (`with_screen_reader`, off) with its one line; size and opacity of the grey words with a live preview; words I kept
  (how many, Forget).
- **Programs**: the programs running and those left out, each with a switch and why it is off; Add a program…; what is always left alone.
- **Learning**: the switch; what is kept (how many sentences, where the key is), **Show the sentences** (a list with search and delete, by
  month; a sentence kept with the text it answered shows it in two muted lines under it, and the search finds either; a line under the list says that the text is kept
  with each sentence when "Text around the box" is on, and that deleting a sentence deletes it too), Delete all; when it last learned and when next, Learn now / Pause / Stop, on the graphics card or not; Forget what it learned.
- **Model**: the language model (Automatic · On · Off, and why it is not running; when it did not start, **Try again** and **Open the models
  folder**), its size (8-bit · 4-bit), threads; **Download from** (the setting `mirror`: a field that takes an `https://` address, sent on
  Enter or on leaving it, Esc puts back); memory in use. A set-up that failed has **Try again** on General and in the welcome.
- **About**: version, what is new, licences, Privacy, the website, Reset the numbers.

## Pages that are served

Nothing is fetched from outside: `default-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self'; object-src 'none'; base-uri 'none';
form-action 'none'; frame-ancestors 'none'` (the same in the page's `<meta>` and in `tauri.conf.json`), fonts the system's, no inline script, style or
style attribute (the styles are set through the CSSOM). The web view freezes `Object.prototype` (`freezePrototype`): the build rewrites two assignments
of `@preact/signals-core` that a frozen prototype refuses (`vite.config.ts`), and a test draws every window with it frozen.

## Look and words

Dark first (#12181d ground, #1a2229 cards, #e6edf2 text, #8fa0ad quiet text, turquoise #2dd4bf for what is on or chosen, amber #f0b429 for
typos and warnings), a light theme of the same shape, the system's theme by default. The system's font. Calm: one column of cards, plenty of
space, no gradients on controls, small motions (150 ms) that stop with reduced motion. Everything works with the keyboard and a screen
reader: real buttons and switches with labels, visible focus, live regions for progress, 4.5:1 contrast. Right-to-left safe.

Plain words, second person, short sentences; no jargon ("model" only on the Model page, and where the downloads are named). English, German, Spanish, French, Brazilian
Portuguese, Greek, Japanese, Chinese (`ui/src/i18n/*.json`, keys are the English sentences; Hydor's dictionaries have many of them).
