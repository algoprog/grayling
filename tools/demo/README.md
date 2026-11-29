# The pictures of the GitHub page

`docs/images/demo-*.{webp,gif,png}` (the film, 16 s, dark and light), `docs/images/{grey,middle,typo,greek,japanese,spanish}-*.png` and `brand/social.png` come from here.
Nothing in them is drawn by hand: `index.html` + `demo.js` hold the real `grayling/web` text box, and what it shows is what the real engine answered for that very text.
1. Build the engine and the web package: `cargo build --release -p grayling-host`; `cd packages/grayling && npm ci && npm run build`. Learning off (`grayling settings personalise false`).
2. Start `grayling http --port 8831 --no-token --origin http://127.0.0.1:8832` (docs/host.md has the environment: models, llama-server; check with `grayling suggest "Please let me know if you have any ques"`).
3. `tools/demo/make.sh` (needs Node 20+, Python with Pillow, and a Chromium from Playwright, or `CHROMIUM=/path`). Ports: `DEMO_PAGE_PORT` (8832), `DEMO_ENGINE_PORT` (8831).
4. `film.json` is the script (the lines, where Tab is pressed); `film.mjs` types it into the page on a virtual clock (the engine's answer is held back for the picture before, then let in for the picture after, so no picture depends on a race); `assemble.py` makes the WebP (lossless), GIF and still; `stills.mjs` the stills and the social picture; `shown.json` says what was shown, with the engine's confidence.
5. Fonts are Inter and Noto Sans JP (npm, OFL), so the Greek and Japanese glyphs come from the same fonts on every computer.

## Open questions
- `grayling http --origin X` answers a CORS preflight with `Access-Control-Allow-Origin` twice, which browsers refuse; the page therefore asks through `serve.mjs`, which forwards `/engine/` to the port. (Fix in crates/grayling-host/src/http.rs, not here.)
- The web box's own requests (`want: 'fix'`) get no word typed wrong from `grayling http` unless the request carries `fix: true` (the Node client adds it, the HTTP API defaults to false): `demo.js` adds it. A page using `attach(el, { url })` against `grayling http` directly would never show a chip for a typo.
- In the film an answer shows when it came, but at most 100 ms after the key (a real engine with Qwen3.5 beside it needs 150–400 ms here); the words and their confidence are real, the speed is a little kind.
- "Keys saved" counts the letters a taken word put in, minus the Tab; a fix counts 0.
