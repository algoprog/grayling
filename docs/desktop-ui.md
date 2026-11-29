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
```
Events: `state` (an `AppState`, at most every 150 ms), `show` (`{ page }`: the tray asks for a page).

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

## Look and words

Dark first (#12181d ground, #1a2229 cards, #e6edf2 text, #8fa0ad quiet text, turquoise #2dd4bf for what is on or chosen, amber #f0b429 for
typos and warnings), a light theme of the same shape, the system's theme by default. The system's font. Calm: one column of cards, plenty of
space, no gradients on controls, small motions (150 ms) that stop with reduced motion. Everything works with the keyboard and a screen
reader: real buttons and switches with labels, visible focus, live regions for progress, 4.5:1 contrast. Right-to-left safe.

Plain words, second person, short sentences; no jargon ("model" only on the Model page). English, German, Spanish, French, Brazilian
Portuguese, Greek, Japanese, Chinese (`ui/src/i18n/*.json`, keys are the English sentences; Hydor's dictionaries have many of them).
