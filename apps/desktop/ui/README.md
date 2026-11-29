# The pages of the Grayling desktop app

The welcome and the settings: Vite, TypeScript, Preact, plain CSS. They meet the Rust side (`../src-tauri`) in
[docs/desktop-ui.md](../../../docs/desktop-ui.md); [docs/notes-ui.md](../../../docs/notes-ui.md) has what was decided and what is open.

```sh
npm ci
npm run build          # type check, then dist/ (static files, relative paths, nothing outside)
npm test               # vitest: logic, words, the mock, and the pages in Chromium (axe, keyboard, sizes, CSP)
npm run i18n           # the sentences a language lacks, or has and nobody says
npm run shots          # every screen to shots/ (dark and light, scenarios, languages, sizes)
npm run dev            # http://localhost:5173/?mock=ready&window=settings
```

Outside the app the pages talk to a mock of the whole contract: `?mock=first-mac|first-windows|first-linux|setting-up|ready|paused|learning|failed|host-gone|no-llm|bag|update|problem`,
`&window=welcome|settings`, `&page=learning`, `&theme=light`, `&lang=ja`, `&scale=2`, `&platform=linux`, `&live=1`.

`src/ipc.ts` is every command and event, typed; `src/mock.ts` the mock; `src/logic.ts` what the pages decide; `src/i18n/*.json` the words (the English
sentence is the key, `{name}` a place for a value, `one|other` the forms of a plural).
