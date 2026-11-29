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
  problems: { kind: string; text: string }[];  // e.g. a hotkey another program holds
  update: { version: string; notes?: string; progress?: number } | null;
  autostart: boolean;
}
app_state()                                  set_settings({ patch })            set_host_settings({ patch })
pause({ minutes })            // 0 goes on, -1 until turned on again
ask_permission()              open_permission_settings()      set_up_input_source({ remove })
set_up_models({ small_only }) // starts the downloads
bag_list({ query, month, offset, limit }) -> { items: { id: string; text: string; month: string }[]; total: number }
bag_delete({ ids?, month?, all? })           learn({ action })                  // now | pause | stop | forget
forget_kept()                 reset_counts()                  set_autostart({ on })
programs() -> { id: string; name: string; state: 'on' | 'off' | 'never'; why?: string; running: boolean }[]   // never: cannot be let in
pick_program() -> { id, name } | null        check_update()   install_update()
open_url({ url })             finish_welcome()                quit()
try_suggest({ request }) -> SuggestResponse | null    // not an AppState: the try-it box of the welcome (see below)
```
Events: `state` (an `AppState`, at most every 150 ms), `show` (`{ page }`: the tray asks the settings for a page: `general`, `suggestions`,
`programs`, `learning`, `model` or `about`).

**`try_suggest`.** The box in the last step of the welcome is `attach()` of `grayling/web` with `send: (req) => invoke('try_suggest',
{ request: req })`. `request` is the JSON of a `SuggestRequest` (packages/grayling/src/index.ts) and the answer is the JSON of a
`SuggestResponse`, or `null` for nothing to show (the engine is not ready, `none` in protocol.md). It asks the engine host as a client of its
own (`tab: "try"`) and shows through the box itself, so it works without the app's overlay. A failure is not shown to the person: the box
just has no word. The pages open no address themselves: `open_url` is told a `https://github.com/algoprog/grayling…` address and the app opens it
in the system's browser.

**Which window.** One `dist/index.html` serves both windows. The settings window is `index.html?window=settings`, the welcome
`index.html?window=welcome` (the pages fall back to the window's label, `settings` or `welcome`, and else to `welcomed`). `finish_welcome()`
answers, the pages say "You are all set" and the app closes the window when it likes. `?page=<page>` opens a settings page.

**Added to `AppState`** (optional: the pages hide what is missing):
```ts
setup?: { done: number; total: number; label?: string; eta_seconds?: number } | null;   // the set-up in numbers (done/total 0..1); label: "Downloading the small model" in English
memory?: { engine_mb?: number; llm_mb?: number } | null;                                  // memory in use, for the Model page
```
Without `setup`, a set-up shows a bar of unknown length and the host's `detail`. The time left is shown only when `eta_seconds` is given
(set-up) or can be worked out (learning: `training.started_at` and `progress`, after a minute and 5 %).

**What a program's `why` says** (`programs()`): when it is one of these English sentences the pages say it in the window's language, else as it
comes: "Terminals are left alone", "Code editors complete code by themselves", "Remote desktops are left alone", "Virtual machines are left
alone", "Password managers are always left alone", "Shows suggestions of its own", "Left out by you".

**Words kept as typed, today's numbers.** "Words taken" is `taken + mid_taken + fix_taken` of `usage.today`, "keystrokes saved" is `saved + mid_saved`,
"right of shown" is `(taken + typed_through + mid_taken + mid_through + fix_taken) / (shown + mid_shown + fix_shown)` (not shown until 5 were shown).
The tray's "Keystrokes saved today" is the same sum.

**The mock.** Outside the app (a browser, a test) the pages talk to a mock of everything above: `?mock=<scenario>` with `first-mac`, `first-windows`,
`first-linux`, `setting-up`, `ready`, `paused`, `learning`, `failed`, `host-gone`, `no-llm`, `bag`, `update`, `problem`; `&platform=macos|windows|linux`,
`&theme=dark|light`, `&lang=de`, `&scale=2` (text size), `&status=setting-up|ready|failed`, `&live=1` (set-up and learning move on by themselves).
`npm run dev` in `apps/desktop/ui` and open `http://localhost:5173/?mock=ready`.

## The tray (menu bar)

The fish; hollow while paused or off, with a dot while setting up or learning. Menu: what it is doing now (one line, not clickable) ·
Suggestions on · Pause for an hour / until tomorrow · Leave out <the program in front> · Keystrokes saved today · Settings… · Quit Grayling.
A left click opens Settings on Windows and Linux, the menu on macOS.

## Welcome (first start; a window of 720 × 560)

1. **Hello.** The fish; "Small grey words that swim ahead of your cursor."; a line of text typing itself with the grey word and Tab
   (respecting reduced motion); Next.
2. **Your words stay yours.** Four short lines with icons: It reads the box you are typing in, never the keyboard · Never in password
   fields, terminals or password managers · Nothing you type leaves this computer · One switch leaves out any program. Then a card with the
   learning switch, **on**: "**Learn how I write** Grayling keeps sentences you finish, encrypted and shuffled, on this computer, and
   learns your words from them at night. You can read and delete them any time." and a link "What exactly is kept". Next.
3. **Allow it to help** (macOS: Accessibility, with a picture of the switch, noticed as it is given; Linux: the input source; Windows: skipped).
4. **Getting ready.** What is downloaded and how big, with progress; a choice "Smaller download (0.3 GB): the small model alone"; meanwhile
   and after: a box to try it in, with three things to try (a word, inside a text, a typo). Done.

## Settings (a window of 860 × 640; a list of pages at the left, narrow: at the top)

- **General**: on/off; paused; start when I sign in; the state (one line and a bar while something is under way); today's numbers (words taken,
  keystrokes saved, right of shown); updates.
- **Suggestions**: how sure before showing (More · Balanced · Surer, with a line on what each means); the next word; inside a text; words
  typed wrong; the key that takes a word (Tab · → · Ctrl+Space); size and opacity of the grey words with a live preview; words I kept
  (how many, Forget).
- **Programs**: the programs running and those left out, each with a switch and why it is off; Add a program…; what is always left alone.
- **Learning**: the switch; what is kept (how many sentences, where the key is), **Show the sentences** (a list with search and delete, by
  month), Delete all; when it last learned and when next, Learn now / Pause / Stop, on the graphics card or not; Forget what it learned.
- **Model**: the language model (Automatic · On · Off, and why it is not running), its size (8-bit · 4-bit), threads; memory in use.
- **About**: version, what is new, licences, Privacy, the website, Reset the numbers.

## Pages that are served

`default-src 'self'` holds: static files with relative paths, no font (the system's), no request but the app's own `ipc:` / `http://ipc.localhost`
(`connect-src`). The same policy goes into `tauri.conf.json`'s `app.security.csp` (styles are set through the CSSOM, never inline).

## Look and words

Dark first (#12181d ground, #1a2229 cards, #e6edf2 text, #8fa0ad quiet text, turquoise #2dd4bf for what is on or chosen, amber #f0b429 for
typos and warnings), a light theme of the same shape, the system's theme by default. The system's font. Calm: one column of cards, plenty of
space, no gradients on controls, small motions (150 ms) that stop with reduced motion. Everything works with the keyboard and a screen
reader: real buttons and switches with labels, visible focus, live regions for progress, 4.5:1 contrast. Right-to-left safe.

Plain words, second person, short sentences; no jargon ("model" only on the Model page, and where the downloads are named). English, German, Spanish, French, Brazilian
Portuguese, Greek, Japanese, Chinese (`ui/src/i18n/*.json`, keys are the English sentences; Hydor's dictionaries have many of them).
