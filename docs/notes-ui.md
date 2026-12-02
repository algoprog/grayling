# Notes: the app's pages (`apps/desktop/ui`)

For maintainers. The contract between the pages and the shell is [desktop-ui.md](desktop-ui.md); this file keeps what is decided, what was
found in the real windows, and what is not known.

## What it is, and where the code is

`apps/desktop/ui` is Vite, TypeScript, Preact and plain CSS. One build serves two windows, chosen by `?window=welcome|settings` (else the
window's label). `src/welcome` and `src/settings` hold the pages, `src/i18n/*.json` the eight dictionaries (keys are the English sentences),
`src/hostwords.ts` puts the host's and the shell's English sentences into the window's language, `src/mock.ts` is the mock of the whole
contract.

## What was learned

- **`freezePrototype`** (`tauri.conf.json`) made the pages draw nothing: `@preact/signals-core` assigns `Signal.prototype.valueOf`, which a
  frozen `Object.prototype` refuses. The build rewrites those two assignments (`vite.config.ts`, and it fails if the library changes), and a
  browser test draws every window with the prototype frozen.
- **A web view in a window that is not the active one may never start a CSS animation** (macOS 15.8's WKWebView: the welcome's first step
  stayed at `opacity: 0`). Animations here only move, never from an opacity of 0 (`welcome.css`).
- **WebKitGTK**: its console is invisible by default (`GRAYLING_WEB_CONSOLE=1`, Linux, writes it to the terminal; a page that cannot be
  drawn says so in its window); dark or light follows the web view's `prefers-color-scheme`, which is the GTK theme
  (`GTK_THEME=Adwaita:dark` for pictures).
- A container query does not follow a change of the text size, so the layout follows the window's width **in text sizes**: JavaScript sets
  `data-narrow` under 44 and `data-tiny` under 34 (at 200 % the 860 px window uses the narrow layout, pages at the top). The settings
  window's smallest size is 480 wide.
- `grayling-desktop --version` says `(pages: real)` or `(pages: stand-in)`; the smoke tests refuse the second, and a release build refuses a
  `dist` that is the stand-in.
- Browsers' and Microsoft's own names for settings are written from their support pages, per language: Google's app names (German "Google
  Tabellen", "Google Präsentationen"; Spanish "Documentos/Hojas de cálculo/Presentaciones de Google"; Portuguese
  "Documentos/Planilhas/Apresentações Google"; Greek "Έγγραφα/Υπολογιστικά φύλλα/Παρουσιάσεις Google"; Japanese "Google
  ドキュメント/スプレッドシート/スライド"; Chinese "Google 文档/表格/幻灯片", traditional "Google 文件/試算表/簡報"; French and English keep "Google Docs/Sheets/Slides");
  Edge's Settings → Languages → Use text prediction (in `hostwords.ts`); macOS' Settings → Keyboard → Text Input → Edit → "Show inline
  predictive text" (macOS 27 pages; "Mostrar texto predictivo integrado" in Spain, "…entre líneas" in Latin America; Greek "Εμφάνιση
  εμβόλιμου προβλεπτικού κειμένου"; Japanese 「インライン予測テキストを表示」; Chinese “显示文内预测文本”).

## Why it is done this way

- **Welcome**: four steps; step 3 ("Allow it to help") is left out where nothing is asked (Windows). After `finish_welcome()` the page says
  "You are all set" and does nothing else: closing is the app's.
- **How sure** is three choices that map to the precisions the engine has thresholds for (docs/suggestions.md): More 0.2, Balanced 0.4,
  Surer 0.5. The default `precision` of docs/desktop.md (0.2) therefore shows as **More**; the line under the choice says what each level
  means.
- **The learning switch** writes `learn` only. It does not touch the host's `personalise` (shared with Hydor and every other client).
- **Programs**: switching on writes the id into `let_in` and out of `left_out`, switching off the other way round; "Add a program…" leaves
  the picked program out; a program the app says is `never` has no switch. The `why` is a code (`terminal`, `editor`, `remote`, `vm`,
  `passwords`, `prompt`, `lock`, `own_suggestions`, `spreadsheet`, `claimed`, `left_out`, `own`) and the pages say each in words; the app
  does not send `vm` (the policy has one kind for remote desktops and virtual machines); the pages have its words.
- **Pause** has three buttons: an hour, until 6 in the morning (the next one, when it is less than an hour away), and until turned on.
- **Language** is a select on General: "Same as the system" is `language: ""`.
- **`setup` and `memory`** are on the host's status (docs/protocol.md) and passed on by the app as they are. The host tells no time left:
  the pages work it out from the pace of the download after 8 s of the same one, or, for learning, from `training.started_at` and `progress`
  after a minute and 5 %.
- **`check_updates`** (true) is a setting of `desktop.json`, shown as **Update automatically**: the app looks every four hours, downloads at once and installs
  while nobody is typing, only while it is on and only where the app updates itself (`update_by: "app"`); General → Updates has the switch and says who brings
  new versions where it is not the app. `updated` (the version an automatic update installed, with its notes) is shown once as a banner at the top of General: the
  page keeps it for its own window and calls `updated_seen` at once, so that no later window shows it again.
- **The typing line** (welcome and Suggestions preview) shows what the program really does: the rest of the word in grey and one next word,
  dimmer; Tab takes a word at a time. The demo sentence is five parts in every language (`typed|rest|word|word|word`). On Linux the first
  promise of the welcome says "It is your input method: keys pass straight through, and none is kept."
- **Dark first**, system font, icons one hand-drawn family (24 × 24, line 1.75), no font and no image file but the fish, which is inline.
  Right to left is handled (logical properties, mirrored arrows, `dir` from the language) though none of the eight languages needs it.
- **Titles of web apps** are matched (policy.rs) as a part of the title between separators (` - `, ` – `, ` — `, ` | `, ` · `, ` • `),
  folded and without spaces: the app's name must be the last part before the browser's own (Chrome, Firefox, Edge, Safari…) or the last
  part. "How to use Google Docs - Wikipedia - Firefox" and "Google Docs - Wikipedia" are not left alone. The person lets the browser in to
  let Google Docs, Sheets and Slides in (`let_in` of the browser's id works for the title kinds too).
- **A box under 40 × 10, or outside every screen** (`is_hidden`, `Policy::set_screens`, `System::screens`) is left alone: the loop asks the
  system for the screens when the focus moves to another box. Only macOS gives them so far.
- **`aria-autocomplete`** on a box (`keepBoxClass` in `grayling/web`): `inline` when the page gave none or `none`, `both` for `list`, the
  page's own `inline` and `both` left as they are; what the page set is put back when suggestions are off, and a page that changes the
  attribute meanwhile is followed (one `MutationObserver` for the class and the attribute).
- **macOS' own grey words**: the welcome's Allow card (after the permission) stays while it shows its answer ("Off. …") although the state
  turned false; "Keep both" dismisses the card (General has the switch); it shows only once the permission is given, and the steps and the
  two buttons are gone then (tighter spacing in `welcome.css`, `.step-allow`, so that neither state scrolls in the eight languages; Greek
  was 23 px too tall before). `set_system_predictions` on a system with none (`null`) does nothing.
- **Translations** were written by an AI model from Hydor's wording where the sentence is the same (informal du/tú/vous/você, polite plural
  in Greek, です・ます, 简体中文); a native reader should look at Greek, Japanese and Chinese first, and at the sentences of the engine host and the
  problems.

## How it is tested

- `npm test` (vitest): logic, words (`npm run i18n` lists what is missing or unused), the mock of the contract, the IPC wrappers, and tests
  in a real Chromium (Playwright's, through playwright-core): axe-core on every screen in both themes and every language, the
  Content-Security-Policy, no request outside, the two window sizes and text at 200 %, the keyboard, each control, the welcome end to end,
  the typing line with and without reduced motion. Without a Chromium they are skipped (`GRAYLING_REQUIRE_BROWSER=1` makes that a failure).
  `npm run shots` writes every screen to `ui/shots` (git-ignored); `npm run shots -- --docs` copies the chosen ones to `docs/shots`.
- In the real window: `tools/e2e/shell-linux.sh` (docs/e2e-shell) goes through the welcome and every page under WebKitGTK and uses each
  control.

## Known limits and open questions

- **The downloads in the real app have not been looked at**: with `GRAYLING_FAKE=1` the host is ready at once, so the progress, the size
  choice and the failure are seen with the mock only. The first run with the real set-up is the test of the numbers (`setup`, the pace).
- **WebView2 (Windows)**: the packed-app run saves screenshots of the windows, but how the pages look there has not been reviewed. Chromium,
  Playwright's WebKit, WebKitGTK in the real app and WKWebView on macOS 15.8 and 26.7 have drawn them. The CSP and the frozen prototype are
  what is most likely to differ.
- **Very fast typing in the try-it box** (a burst within a few milliseconds, as a driver or a paste does it) shows no grey word: it is how
  `grayling/web`'s suggester behaves; a person's typing (a letter in about 70 ms) shows it.
- **Programs** shows nothing in the Xvfb run (no program reports itself); the list, the switches and the file dialog were seen with the mock
  and the shell's own tests only.
- The demo texts of the try-it box and the typing line are translated sentences whose completions the real engine must be able to make; not
  run against it.
- **Excel on the web's title** could not be looked at (it needs a Microsoft sign-in). The list has "Excel", "Excel Online", "Microsoft Excel
  Online" and "Excel for the web" as a part of the title (so "Book1 - Excel" and "Book1.xlsx - Excel Online - Mozilla Firefox" are left
  alone). Portuguese of Portugal names Sheets "Folhas de cálculo Google" (listed, not checked against a page). Edge's and macOS' menu names
  are from support pages, not seen in a running Edge or on a Mac.
