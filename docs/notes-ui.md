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

## Open (for the Rust side and for Chris)

1. **`AppState.setup` and `.memory`** are not in protocol.md's status. Without them the set-up bar has no length and the Model page shows no memory.
   Proposed: the app fills `setup` from the host's set-up events and `memory` from `info`.
2. **The default `precision` 0.2 is "More"**, the loudest setting, while the README and results.md speak of Balanced (40 % right) as the usual one.
   Is that intended for new people? (The pages follow desktop.md.)
3. **Update check** can be turned off, says PRIVACY.md, but the contract has no setting for it, so the pages say only that it looks on github.com now
   and then. A switch needs a setting (`check_updates`?).
4. **`why` of a program** is English text from Rust. A code (`terminal`, `editor`, `remote`, `vm`, `passwords`, `claimed`, `left_out`) would let the pages
   translate every case; now they translate the seven sentences in desktop-ui.md and show anything else as it comes. The same goes for `problems[].text`,
   `host.error`, `status.detail`, `update.notes` and `setup.label`.
5. **"Until tomorrow"** is 6 in the morning here, and the tray (Rust) must say the same.
6. **Window sizes**: the welcome is 720 × 560 and not resizable; the settings 860 × 640, minimum 480 wide. At 200 % text the welcome's steps scroll
   inside the window (the buttons stay in view).
7. **CSP in `tauri.conf.json`** should be `default-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self'; object-src 'none'`, the same as
   the meta tag of `index.html`.
8. **Right to left** is handled (logical properties, mirrored arrows, `dir` from the language) but none of the eight languages needs it, so it is only tested
   by reading.
9. **Translations** were written by Claude (informal du/tú/vous/você, polite plural in Greek, です・ます, 简体中文) from Hydor's wording where the sentence is
   the same; a native reader should look at Greek, Japanese and Chinese first.
10. **Demo texts** of the try-it box and the typing line (`Thanks for the invitation…|…`, `I will definately`) are translated sentences whose
    completions the real engine must be able to make; they were not run against it.

## How it is checked

`npm test` (vitest): logic, words (`npm run i18n` lists what is missing or unused), the mock of the contract, the IPC wrappers, and 100 tests in a
real Chromium (the one in `~/.cache/ms-playwright`, through playwright-core): axe-core on every screen in both themes and the seven languages,
the Content-Security-Policy, no request outside, the two window sizes and text at 200 %, the keyboard, each control, the welcome from end to end, the typing
line with and without reduced motion. Without a Chromium they are skipped (`GRAYLING_REQUIRE_BROWSER=1` makes that a failure).
`npm run shots` writes every screen to `ui/shots` (git-ignored); `npm run shots -- --docs` copies the chosen ones to `docs/shots`.
