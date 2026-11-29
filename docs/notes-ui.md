# Notes: the app's pages (`apps/desktop/ui`)

What was decided while the pages were built, and what is open. The contract is [desktop-ui.md](desktop-ui.md).

## Decided

- **One build, two windows**: `?window=welcome|settings` (else the window's label). The welcome has 4 steps; step 3 is left out where nothing is asked
  (Windows). After `finish_welcome()` the page says "You are all set" and does nothing else: closing is the app's.
- **How sure** is three choices that map to the precisions the engine has thresholds for (docs/suggestions.md): More 0.2, Balanced 0.4, Surer 0.5.
  The default `precision` of desktop.md (0.2) therefore shows as **More**.
- **The learning switch** writes `learn` only. It does not touch the host's `personalise` (that is shared with Hydor and every other client).
- **Programs.** Switching on writes the id into `let_in` and out of `left_out`; switching off the other way round. "Add a program…" leaves the picked
  program out. A program the app says is `never` has no switch.
- **Pause** has three buttons: an hour, until 6 in the morning (the next one, when it is less than an hour away), and until turned on.
- **The language** is a select on General (not named in the contract): "Same as the system" is `language: ""`.
- **Layout** follows the window's width in text sizes (JavaScript sets `data-narrow` under 44 text sizes and `data-tiny` under 34), because a
  container query does not follow a change of the text size. At 200 % the 860 px window uses the narrow layout (pages at the top).
- **Time left** is shown only where known: the host's `setup.eta_seconds`, or the learning run's own progress after a minute and 5 %.
- Icons are one hand-drawn family (24 × 24, line 1.75). No font, no image file but the fish, which is inline.

## Decided in the second round (with both sides in hand)

1. **`setup` and `memory`** are in the protocol, on the host's status: `status.setup { what: "small" | "llm" | "llama", done, total }` in bytes while something
   is downloaded (grayling-fetch notes the bytes where it writes its text; the host asks for them with each status), `status.memory { host_mb, llm_mb }`
   (resident memory of the host and of llama-server, looked at most every 5 s). The app passes the status on as it is, so the pages read `host.status.setup` and
   `host.status.memory`. The AppState additions of the first round are gone.
2. **`check_updates`** (true) is a setting of `desktop.json`: the updater looks once a day, only while it is on and only where the app updates itself
   (`update_by: "app"`); General → Updates has the switch, and says who brings new versions where it is not the app. PRIVACY.md says so.
3. **Codes, not English**: a program's `why` is `terminal`, `editor`, `remote`, `vm`, `passwords`, `prompt`, `lock`, `claimed`, `left_out` or `own`; a problem is
   `{ kind, name?, text }` and the pages say each kind in words. The host's progress sentences, `host.error` and the `detail`s are put in the language by pattern
   (`ui/src/hostwords.ts`); anything else shows as it comes.
4. **"Until tomorrow" is 6 in the morning**, one function in Rust (`tray::tomorrow_ms`) for the tray and for the pages (`pause({ minutes: -2 })`).
5. **The CSP of `tauri.conf.json`** is the pages' own (`default-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self'; object-src 'none'; …`).
6. **Precision**: 0.2 ("More") stays the default; the line under the choice says what each level means.
7. **The line that types itself** shows what the program really does: the rest of the word in grey and one next word, dimmer; Tab takes a word at a time. The same in the
   preview of the Suggestions page (the demo sentence is five parts in every language, `typed|rest|word|word|word`). On Linux the first promise of the welcome says
   "It is your input method: keys pass straight through, and none is kept."

## Found in the real window (WebKitGTK, Linux)

* **`freezePrototype`** (tauri.conf.json) made the pages draw nothing: `@preact/signals-core` assigns `Signal.prototype.valueOf`, which a frozen `Object.prototype`
  refuses. The build now rewrites those two assignments (`vite.config.ts`, and it fails if the library changes), and a browser test draws every window with the prototype frozen.
* The web view's console is not visible by default: `GRAYLING_WEB_CONSOLE=1` (Linux) writes it to the terminal. A page that cannot be drawn says so in its window.
* The window's dark or light follows the web view (`prefers-color-scheme`: under WebKitGTK the GTK theme, `GTK_THEME=Adwaita:dark` for the pictures).
* A toast covered the welcome's buttons; it is above the footer there now. The settings window's smallest width is 480 now (the shell had 360).
* `grayling-desktop --version` says `(pages: real)` or `(pages: stand-in)`; the smoke tests refuse the second, and a release build refuses a `dist` that is the stand-in.

## Open

1. **The downloads in the real app** could not be seen: with `GRAYLING_FAKE=1` the host is ready at once, so the welcome's last step says "Everything is ready" and the
   progress, the size choice and the failure are looked at with the mock only. The first run on a computer with the real set-up is the test of the numbers (`setup`, the pace).
2. **macOS (WKWebView) and Windows (WebView2)** have not drawn the pages. Chromium and WebKit (Playwright's) did, and WebKitGTK in the real app; the CSP and the frozen
   prototype are the things most likely to differ.
3. **Very fast typing in the try-it box** (a burst of letters within a few milliseconds, as a driver or a paste does it) shows no grey word: it is how
   `grayling/web`'s suggester behaves; a person's typing, a letter in about 70 ms, shows it. Not changed.
4. **Programs** shows nothing in the Xvfb run (no program reports itself); the list, the switches and the file dialog of "Add a program…" were seen only with the mock and by
   the shell's own tests.
5. **Translations** were written by Claude (informal du/tú/vous/você, polite plural in Greek, です・ます, 简体中文) from Hydor's wording where the sentence is the same; a native
   reader should look at Greek, Japanese and Chinese first, and at the sentences of the engine host and the problems (added in round two).
6. **The demo texts** of the try-it box and the typing line are translated sentences whose completions the real engine must be able to make; not run against it.
7. **`vm`** is a code of `why` that the app does not send yet (the policy has one kind for remote desktops and virtual machines); the pages have its words.
8. **Right to left** is handled (logical properties, mirrored arrows, `dir` from the language) but none of the eight languages needs it, so it is only tested by reading.

## Never twice in a box: what was decided, and what is open

Decided (policy.rs, `grayling/web`, the pages):

- **Titles of web apps** are matched as a part of the title between separators (` - `, ` – `, ` — `, ` | `, ` · `, ` • `), folded and without spaces: the app's name must be
  the last part before the browser's own (a part with a browser's name in it: Chrome, Firefox, Edge, Safari…) or the last part. "How to use Google Docs - Wikipedia -
  Firefox" and "Google Docs - Wikipedia" are not left alone. The names are Google's own as its help pages write them in each language (checked on the web: German
  "Google Tabellen", "Google Präsentationen"; Spanish "Documentos/Hojas de cálculo/Presentaciones de Google"; Portuguese "Documentos/Planilhas/Apresentações Google";
  Greek "Έγγραφα/Υπολογιστικά φύλλα/Παρουσιάσεις Google"; Japanese "Google ドキュメント/スプレッドシート/スライド"; Chinese "Google 文档/表格/幻灯片", traditional
  "Google 文件/試算表/簡報"; French and English keep "Google Docs/Sheets/Slides").
- **The person lets the browser in** to let Google Docs, Sheets and Slides in (`let_in` of the browser's id works for the title kinds too, as they can be let in).
- **A box under 40 × 10, or outside every screen** (`is_hidden`, `Policy::set_screens`, `System::screens`): the loop asks the system for the screens when the focus
  moves to another box (`run.rs`, `prepare`, one line). No system gives the screens yet, so only the size rule is in force until one does.
- **`aria-autocomplete`** on the box (`keepBoxClass`): `inline` when the page gave none or `none`, `both` for `list`, the page's own `inline` and `both` left as they are;
  what the page set is put back when suggestions are off, and a page that changes the attribute meanwhile is followed (one `MutationObserver` for the class and the attribute).
- **macOS' own grey words**: the welcome's Allow card (after the permission) stays while it shows its answer ("Off. …") although the state turned false; "Keep both" dismisses the card (General has
  the switch). `set_system_predictions` on a system with none (`null`) does nothing.

Open:

1. **Excel on the web's title** could not be looked at (it needs a Microsoft sign-in). The list has "Excel", "Excel Online", "Microsoft Excel Online" and "Excel for the web" as a
   part of the title (so "Book1 - Excel" and "Book1.xlsx - Excel Online - Mozilla Firefox" are left alone); the first start with Excel on the web is the test.
2. **Portuguese of Portugal** names Sheets "Folhas de cálculo Google" (listed, but not checked against a page), the other two as in Brazil.
3. **Edge's menu names** in the page text are the ones Microsoft's own support pages use for the setting in each language (Settings → Languages → Use text prediction: "Einstellungen →
   Sprachen → Textvorhersage verwenden", "Configuración → Idiomas → Usar predicción de texto", "Paramètres → Langues → Utiliser la prédiction de texte", "Configurações → Idiomas →
   Usar previsão de texto", "Ρυθμίσεις → Γλώσσες → Χρήση πρόβλεψης κειμένου", "設定 → 言語 → テキスト予測の使用", "设置 → 语言 → 使用文本预测"); the words of "Settings" and "Languages" are
   Edge's own as far as the support pages show them, not seen in a running Edge.
4. **macOS' name of the setting** is taken from Apple's Mac User Guide (macOS 27 pages; System Settings → Keyboard → Text Input → Edit): "Show inline predictive text" / "Inline-Textvorschläge
   einblenden" / "Mostrar texto predictivo integrado" (Spain; Latin America has "Mostrar texto predictivo entre líneas" and "Configuración del Sistema") / "Afficher les prédictions
   incorporées" / "Exibir texto preditivo" / "Εμφάνιση εμβόλιμου προβλεπτικού κειμένου" / 「インライン予測テキストを表示」/ “显示文内预测文本”. The brief said "Input Sources → Edit"; the guide says Text Input.
   Not checked on a Mac.
5. **`words.rs`** has nothing new: the codes are said by the pages (`hostwords.ts`); the tray says nothing about them.
6. **The welcome's Allow page** shows the question about macOS' own grey words only once the permission is given; the steps and the two buttons are gone then (picture with the switch on, "Allowed. Thank you.", the note and the card stay), and its spacing is tighter (`welcome.css`, `.step-allow`) so that neither state scrolls in the eight languages (browser test; Greek was 23 px too tall before the spacing).
7. **`predictions.rs`** answers `None` and `false` until `grayling_macos::predictions::{state, set}` exists; then only that file changes.
8. **The loop's use of `own_suggestions`**: no system fills it yet (the Mac, Windows and the Linux input method do, as the brief says), so only the web package and the policy's tests exercise it.

## How it is checked

`npm test` (vitest): logic, words (`npm run i18n` lists what is missing or unused), the mock of the contract, the IPC wrappers, and 110 tests in a
real Chromium (the one in `~/.cache/ms-playwright`, through playwright-core): axe-core on every screen in both themes and the seven languages,
the Content-Security-Policy, no request outside, the two window sizes and text at 200 %, the keyboard, each control, the welcome from end to end, the typing
line with and without reduced motion. Without a Chromium they are skipped (`GRAYLING_REQUIRE_BROWSER=1` makes that a failure).
`npm run shots` writes every screen to `ui/shots` (git-ignored); `npm run shots -- --docs` copies the chosen ones to `docs/shots`.

**In the real window**: `tools/e2e/shell-linux.sh` (docs/e2e-shell) drives the app's own web view through WebKitWebDriver under Xvfb, with the engine host's fake brain, through
the welcome and every page, uses each control, and reads back what the app and the host kept. Its pictures are in `docs/e2e-shell`.
