# grayling (npm)

Word suggestions for text boxes. The rest of the word you are typing shows in grey after the caret, and the next word
a little dimmer. **Tab** takes it (with a space after it, as a phone's keyboard puts one: a comma or period typed next takes the space back),
**→** at the end takes it and the next word, **Esc** hides it. Inside a text, the
word shows on a small chip over the caret. A word typed wrong gets a mark and a chip with the right one.

This package is the text-box part: the code that draws and handles the keys. It asks an engine for the words
(the [Grayling](https://github.com/algoprog/grayling) engine, or a server of your own).

- `grayling`: the types and limits (`SuggestRequest`, `SuggestResponse`, `SuggestSettings`, …).
- `grayling/web`: plain JavaScript: `attach(box, options)`, the rules (`Suggester`, `logic`), `UsageBatch`.
- `grayling/react`: `createSuggest(options)` with `useTextareaSuggest`, and the pieces it draws.
- `grayling/node`: for a Node server: `connect()` to the Grayling engine on this computer, `handler()` for the text box's POSTs, `findProgram()` and `installProgram()`.
- `grayling/web/style.css`: the default look.

No runtime dependencies. React is optional (18 or newer). `grayling` and `grayling/web` load in Node without a DOM; `grayling/node` needs Node 20 or newer.

## Install

```sh
npm install grayling
```

## Plain JavaScript

```js
import { attach } from 'grayling/web';
import 'grayling/web/style.css'; // or import it with a <link>

const textarea = document.querySelector('textarea');
const { detach } = attach(textarea, { url: '/api/suggest' });
// later: detach();
```

`attach` works on a `<textarea>` and on an `<input type="text">`. It draws a layer over the box that has the box's own font
and wrapping, so the grey words sit exactly after the caret. Chips are added to the page's `<body>`.
`detach()` takes everything away again: the listeners, the layers, the chips and the class.

Options (all optional, but you need `url` or `send`):

| Option | What it does |
|---|---|
| `url` | A POST endpoint. It takes a `SuggestRequest` as JSON and answers a `SuggestResponse`, or `204` for nothing. `headers` and `credentials` go with it. |
| `send(req, signal)` | Your own way to get an answer (instead of `url`). Return a `SuggestResponse` or `null`. `signal` aborts when the answer is no longer wanted. |
| `place` | `'other'` (default), `'chat'`, `'docs'` or `'notes'`. Decides what is sent and which switch of `gate` counts. |
| `context()` | What goes with the text: `{ reply, prev, doc, session }`. Read when a request goes out. |
| `midText`, `fixTypos`, `spaceAfter`, `enabled` | Simple switches (all on by default): words inside a text, words typed wrong, the space after a word that Tab or → takes (taken back when punctuation is typed next), on or off (a boolean or a function). |
| `gate()` | Instead of the simple switches: a function that returns a `Gate` (enabled, state, where, midText, fixTypos, and `spaceAfter`, true when left out). `subscribe(cb)` tells the box the switches changed; `refresh()` on the result does the same by hand. |
| `warm()` | Called when the box gets the focus (start your engine here). |
| `announce` | Tell a screen reader about a suggestion that has stood for 1.2 s, in a polite live region (default `true`; `false` turns it off). See "Labels and theming". |
| `labels`, `classes`, `attributes`, `kbd` | Words, class names, extra attributes, and the key element. See "Labels and theming". |
| `onCount`, `onJudge`, `onKeep` | Counts of what suggestions did, guesses judged by how sure they were, and words kept as typed. Never any text except the kept word. |

## React

```jsx
import { useRef, useState } from 'react';
import { createSuggest, newClientId } from 'grayling/react';
import 'grayling/web/style.css';

const { useTextareaSuggest } = createSuggest({
  send: (req, signal) => fetch('/api/suggest', { method: 'POST', body: JSON.stringify(req), signal, headers: { 'content-type': 'application/json' } })
    .then((r) => (r.status === 204 ? null : r.json())),
  gate: () => ({ enabled: true, state: 'ready', where: { chat: true, docs: true, notes: true, other: true }, browser: true, midText: true, fixTypos: true }),
  client: newClientId(),
});

function Note() {
  const ref = useRef(null);
  const [value, setValue] = useState('');
  const sg = useTextareaSuggest(ref, { place: 'notes', value });
  return (
    <div style={{ position: 'relative' }}> {/* the layers are positioned in this box */}
      <textarea ref={ref} value={value} onChange={(e) => setValue(e.target.value)} onKeyDown={(e) => sg.onKeyDown(e)} />
      {sg.overlay}
    </div>
  );
}
```

`onKeyDown` returns `true` when it took the key (Tab, → or Esc), so your own handling can skip it. The `gate` may carry `spaceAfter: false` to leave out the space that Tab and → put after a word (it is on when left out). `createSuggest` also takes
`subscribe(cb)` (your switches changed; return what unsubscribes), `warm()`, `count`, `judge` and `keep`, and gives back
`makeSuggester(adapter, onView)` for a box that is not a plain textarea (an editor: write the adapter, draw the view) and the chips with
your look already on them (`FixChip`, `MidChip`, for the editor's own view). `icons: { close }` draws the × that keeps a word with
your icon set instead of the package's. `announce: false` turns the screen reader live region off (below); a box you draw yourself with
`makeSuggester` can use `Announcer` (`new Announcer(document, { labels })`, `announcer.show(spokenOf(view, before))` whenever the view
changes, `announcer.listen(box)` for an input method composing, `announcer.destroy()` when the box goes). The pieces `GreyMirror`, `FixChip`, `MidChip` and `Layer` are exported on their own, as are
`keepBoxClass` and `isOn` in `grayling/web` (the class `grayling-box` for an editor that is not a textarea).

## A server of your own

`attach` and `createSuggest` POST a `SuggestRequest` and want a `SuggestResponse` back (both are typed in `grayling`):

```ts
import type { SuggestRequest, SuggestResponse } from 'grayling';
// request:  { surface: 'text', text: 'Hello wor', client: 't-3fa9…' }
// response: { word: 'ld', next: ' is', conf: 0.9, confNext: 0.6, show: true, showNext: true, plan: 'mix' }
```

`text` is what stands before the caret (the last 2,000 characters), `after` is what stands after it on the same line. A response
with `show: false` shows nothing, but its `conf` still lets `onJudge` learn how often a guess that sure is right. A word typed wrong
comes back as `fix: { back, typed, word, conf }`. The Grayling engine speaks this too, and `grayling/node` is the shortest way
to put it behind a route.

### With the Grayling engine (`grayling/node`)

One engine runs for each person and computer (it holds a lock, and answers on a local socket only that person may open). Your
server connects to it; when none runs it starts the `grayling` program, detached, and any other program that uses Grayling on this
computer shares it.

```js
import { createServer } from 'node:http';
import { connect, handler } from 'grayling/node';

const grayling = await connect({ client: 'my-app' }); // finds the engine, or starts it
const suggest = handler(grayling, { allowedHosts: ['localhost:4775'] });

createServer((req, res) => (req.url === '/api/suggest' ? suggest(req, res) : res.writeHead(404).end())).listen(4775, '127.0.0.1');
```

```js
// the page
import { attach } from 'grayling/web';
attach(document.querySelector('textarea'), { url: '/api/suggest', warm: () => fetch('/api/warm', { method: 'POST' }) });
```

`node examples/server.mjs` (after `npm run build`) is this, whole: a page with a textarea that has suggestions, at
http://localhost:4775. The first suggestion asked for sets the engine up (about 1.1 GB of downloads); until then the answer is
`204`, and `grayling.state()` says how far it is.

**`handler(grayling, options)`** is a `(req, res) => Promise<void>` for `node:http` and for frameworks (Express: `app.post(path,
express.json(), handler(g))`; it uses the `req.body` that was parsed; Fastify: `handler(g)(request.raw, reply.raw, request.body)`). A POST of a
`SuggestRequest` is answered `200` with the `SuggestResponse`, or `204` with nothing to suggest (off, still starting, the engine
not there). The request is checked as Hydor's server does (`cleanRequest`: at most 4,000 characters a field, the first 600 after the
caret) and the body is limited (`maxBytes`, 256 KB). When the connection closes before the answer (the person typed on), the
suggestion is cancelled on the engine. **Only the same origin may ask by default**: a request from another site, one that is not
`application/json`, or (with `allowedHosts`) one for a name the server does not answer to, is refused with 403/415; `origins` adds
sites that may ask (with CORS), `sameOrigin: false` turns the check off when something else checks who asks. A server that listens on
a local address should give `allowedHosts`, or a page of another site that points a name at it could ask.

The app's own settings go in `options.settings` (your `SuggestSettings`, or a function that gives them): whether to suggest at all
(`enabled`, `where`, `midText`, `fixTypos`) and how (`precision`, `nextWord`, `sessionCache`, `switchByLanguage`, `typedWords`,
`contextWords`) are the app's to say, and go with each request. `options.options(request, http)` does the same at a lower level.

**`connect(options)`** rejects (`GraylingError`, its `code` says what) when there is no engine and none can be started. Once
connected it stays connected: when the engine was replaced, stopped or died it connects again by itself (after 0.2 s, then longer, up to
5 s), starting the program if need be, and puts back what it watched, claimed and provided. Requests made while it is away wait up to
3 s; then `suggest()` and `warm()` answer `null`, `state()` answers the last state it knew with `status.state: 'failed'`, and the
others reject with the code `unavailable`.

| | |
|---|---|
| `suggest(request, { signal, tab })` | a `SuggestResponse`, or `null`. `suggestRaw` gives `{ response, why }` (`starting`, `dropped`, `memory`, `failed`, `off`, `elsewhere`, `unavailable`, `aborted`, `timeout`). `tab` (default `request.client`): a newer request of a tab drops the one before. Aborting `signal` cancels it on the engine. |
| `warm()`, `state()`, `set(patch)` | the `{ settings, status }`; `set` changes the settings that every program shares (a bad one is the error `bad`, and changes nothing) |
| `watch(fn)`, `on('state' \| 'claims' \| 'connect' \| 'disconnect', fn)` | events (a `state` that says `failed` comes the moment the engine goes, and the real one when it is back); they return what stops listening. The engine is asked for `state` and `claims` only while someone listens. |
| `usage(counts, judged)`, `resetUsage()` | add counts of what suggestions did (never any text) to this client's; the usage and thresholds |
| `retry()` | try again now after a failed download or a language model that did not start (the host does it by itself later; a download goes on from what is there); the state |
| `keep(word)`, `forgetKept()` | words kept as typed: never offered as a typo again, to any program |
| `learn('now' \| 'pause' \| 'stop' \| 'forget')` | the learning of the personal model |
| `session(id, texts, own)` | the earlier text of a chat session, for the session cache |
| `provide(fn \| null, typedAt)` | says this client has texts to learn from; `fn({ file, since, until, freshSince, signal })` writes them to `file` itself and returns the counts, or returns lines (`{ kind: 'user' \| 'agent' \| 'doc', text, ts, session?, reply? }`, `reply` on a `user` line being the text it answered, as a request's `reply`: an array, an iterable or an async iterable) that the client writes and counts |
| `claim(apps)` | programs of yours that show suggestions of their own (`{ bundle, exe, wmClass }`): the desktop app leaves them alone |
| `adopt(what)`, `info()`, `stopHost()`, `close()` | bring in what an earlier version of your app kept (it is copied from, never moved, but for the Python environments, which are moved in the background when they are real folders: docs/protocol.md; `models` is the folder that holds the model folders); the engine's process, folders and clients; ask the engine to end (`stopHost({ ifAlone: true })`: only when no other connection uses it; either way this client ends); end this client (the engine goes on) |

Names are camelCase here and snake_case on the wire (one table, in `src/node/wire.ts`). `status` has the shape of `SuggestStatus` and
`settings` the part of `SuggestSettings` that belongs to the engine (`GRAYLING_SETTING_KEYS`: `llm`, `quant`, `threads`, `personalise`,
`schedule`, `userWeight`, `trainThreads`, `trainGpu`). What differs: the status has the engine's version too (`engine`); `enabled`,
`where`, `precision`, `nextWord`, `midText`, `fixTypos`, `typedWords`, `contextWords`, `switchByLanguage`, `sessionCache` and `sources`
are the app's own and are not in the engine's settings; `suggestState(state, ownSettings)` puts the two together as a `SuggestState`.

**The program.** `findProgram()` looks for it in the option, `GRAYLING_BIN`, the platform package (`@algoprog/grayling-linux-x64`,
`…-darwin-arm64`, `…-win32-x64`, installed with this package where the system fits), and
`<data>/bin/<version>/grayling`; it gives `null` when it is nowhere. `installProgram({ signal, progress })` downloads it for this
version from the [GitHub release](https://github.com/algoprog/grayling/releases) (resuming, checking its size and SHA-256 against the
`program.json` that ships in this package, unpacking atomically into `<data>/bin/<version>`) and gives its path; where no program is
published (musl, 32-bit) it says so, and you can build one and point `GRAYLING_BIN` at it.

**On Windows the program is not run out of `node_modules`**: a running program locks its file, so `npm install` (and an app's own installer) would
fail while the engine host runs. `findProgram()` keeps saying where the package's own program is, but `connect()` starts a copy of it:
`startableProgram(path)` copies it to `<data>\bin\<version>\grayling.exe` (a temporary file, then a rename; the copy there is used as it is when its
size and SHA-256 are the same, and one that cannot be replaced because it runs is fine when it is the same), starts that one, and removes the folders of
older versions that nothing holds. A program that is not in a package (`GRAYLING_BIN`, the `program` option, what `installProgram()` made) is started where it is,
and on the other systems nothing is copied.

```js
const program = findProgram() ?? (await installProgram({ progress: (p) => console.log(p.phase, p.received, p.total) }));
const grayling = await connect({ client: 'my-app', clientVersion: '1.4.0', program });
```

`connect` options: `client` (who you are: letters, digits, `.`, `_`, `-`), `instance` (two copies of one client), `clientVersion`, `program`,
`install` (no program of your own: connect to an engine that already runs, and get the program in the background so that this client can
start one when that engine ends; with none running, get it first, then start it; `install: { progress }` hears the download;
`grayling.hasProgram`, `setProgram(path)` and `programError` say how it went),
`start: false` (never start an engine: connect to the one that runs), `home` (`GRAYLING_HOME`: keep everything in one folder),
`env`, `engine` and `timeouts` (for tests). `paths()` says where the data, the cache and the socket are. An engine that is older
than your program is asked to hand over and your program takes its place (the other programs connect again by themselves); a newer
one is used as it is.

### Counting what suggestions did

Give the boxes one `UsageBatch`; with `grayling/node` the route adds the counts to this client's (the engine fits how sure a
suggestion must be to show from them, for each client):

```js
import { UsageBatch } from 'grayling/web';
const usage = new UsageBatch({
  // Return true to try again later (the network failed); false when it got there or was refused.
  send: (piece, leaving) => fetch('/api/suggest/usage', { method: 'POST', body: JSON.stringify(piece), keepalive: true })
    .then((r) => r.status >= 500, () => true),
});
attach(box, { url: '/api/suggest', onCount: usage.record, onJudge: usage.recordJudged });
```

It sends every 15 seconds while there is something to send, and when the page is hidden. On the server (`piece` is the counts, and
`judged` when there are some):

```js
app.post('/api/suggest/usage', async (req) => {
  const { judged, ...counts } = req.body;
  return grayling.usage(counts, judged); // { usage, thresholds }; a count that is not one is the error `bad`
});
```

## The class `grayling-box` and `aria-autocomplete`

While suggestions are on in a box (the switches allow its place), the box carries the class `grayling-box` and says that it completes
inline by itself with `aria-autocomplete`, in `attach` and in the React hook alike, focused or not. It is `inline` when the page gave
none or `none`, `both` when it gave `list`, and what the page gave when that already says inline (`inline`, `both`). Both are taken
away when suggestions are off or the box is detached (what the page set is put back), put back if something rewrites the box's class
or the attribute, and a page that changes `aria-autocomplete` meanwhile is followed. Browsers show a box's class list and its
`aria-autocomplete` to accessibility tools, so the Grayling desktop app leaves that box alone and suggestions show once, not twice.
Firefox on macOS shows neither, but a box's `id`: a box without one has `grayling-box-…` while suggestions are on.

## Labels and theming

**Look.** Import `grayling/web/style.css`. Everything is a CSS custom property: `--grayling-grey`, `--grayling-grey-next`,
`--grayling-warn`, `--grayling-chip-bg`, `--grayling-chip-line`, `--grayling-chip-fg`, `--grayling-chip-fg-strong`,
`--grayling-chip-muted`, `--grayling-chip-hover`, `--grayling-chip-shadow`, `--grayling-chip-radius`, `--grayling-kbd-bg`,
`--grayling-kbd-line`. It is light by default, dark with `prefers-color-scheme: dark`; set `data-grayling-theme="dark"` (or
`"light"`) on `<html>` to force one. The chip's fade is off with `prefers-reduced-motion`.

**Words.** Every visible string and aria-label comes from `labels`, as functions, so you can translate them:

```js
attach(box, { url, labels: { replace: (w) => `Ersetzen durch ${w}`, keep: () => 'So lassen', complete: (w) => `Mit ${w} beenden`, tab: () => 'Tab' } });
```

Two of the labels are what a screen reader hears, not what is drawn: `suggestion(word, key)` ("Suggestion: questions. Tab takes it.") and
`correction(word, typed, key)` ("Correction: definitely for definately. Tab takes it."); `key` is what `tab()` says.

**Screen readers.** A web page cannot tell whether a screen reader runs, so a suggestion that has stood for 1.2 s is put in a polite live
region for everyone: one element for the page, visually hidden the way assistive text is (a clipped 1 px box, not `display: none`, which a
screen reader would skip), emptied when the suggestion goes, never twice for the same suggestion and not while an input method composes. It
goes away with the last `detach` (or the last box that unmounts). The grey text and the chips are hidden from screen readers, since the
box's own text is what is being read. `announce: false` turns it all off: `attach(box, { url, announce: false })`, or
`createSuggest({ ..., announce: false })`.

**Classes.** `classes` gives your own class names for every element (`mirror`, `grey`, `greyNext`, `marks`, `mark`, `layer`,
`chip`, `chipBox`, `chipBar`, `chipPart`, `chipStrong`, `chipTyped`, `chipRest`, `chipDim`, `kbd`, `chipClose`), for example
Tailwind classes. `kbd` draws the key beside a word with your own element (a function returning a DOM node in `attach`, a React
node in `grayling/react`), and `attributes` adds attributes to the grey layer, the marks layer and the chip's wrapper.

## Try it

`npm run build`, serve this folder with any static server and open `demo/index.html`: a textarea, a text input and a fake `send`
that knows a few words. Press the button to switch between the dark and the light look.

## Licence

AGPL-3.0-only. See `LICENSE`. Contributions need the contributor agreement (`CLA.md` in the repository).
