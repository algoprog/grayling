# grayling (npm)

Word suggestions for text boxes. The rest of the word you are typing shows in grey after the caret, and the next word
a little dimmer. **Tab** takes it, **→** at the end takes it and the next word, **Esc** hides it. Inside a text, the
word shows on a small chip over the caret. A word typed wrong gets a mark and a chip with the right one.

This package is the text-box part: the code that draws and handles the keys. It asks an engine for the words
(the [Grayling](https://github.com/algoprog/grayling) engine, or a server of your own).

- `grayling`: the types and limits (`SuggestRequest`, `SuggestResponse`, `SuggestSettings`, …).
- `grayling/web`: plain JavaScript: `attach(box, options)`, the rules (`Suggester`, `logic`), `UsageBatch`.
- `grayling/react`: `createSuggest(options)` with `useTextareaSuggest`, and the pieces it draws.
- `grayling/web/style.css`: the default look.

No runtime dependencies. React is optional (18 or newer). `grayling` and `grayling/web` load in Node without a DOM.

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
| `midText`, `fixTypos`, `enabled` | Simple switches (all on by default): words inside a text, words typed wrong, on or off (a boolean or a function). |
| `gate()` | Instead of the simple switches: a function that returns a `Gate` (enabled, state, where, midText, fixTypos). `subscribe(cb)` tells the box the switches changed; `refresh()` on the result does the same by hand. |
| `warm()` | Called when the box gets the focus (start your engine here). |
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

`onKeyDown` returns `true` when it took the key (Tab, → or Esc), so your own handling can skip it. `createSuggest` also takes
`subscribe(cb)` (your switches changed; return what unsubscribes), `warm()`, `count`, `judge` and `keep`, and gives back
`makeSuggester(adapter, onView)` for a box that is not a plain textarea (an editor: write the adapter, draw the view). The pieces
`GreyMirror`, `FixChip`, `MidChip` and `Layer` are exported on their own.

## A server of your own

`attach` and `createSuggest` POST a `SuggestRequest` and want a `SuggestResponse` back (both are typed in `grayling`):

```ts
import type { SuggestRequest, SuggestResponse } from 'grayling';
// request:  { surface: 'text', text: 'Hello wor', client: 't-3fa9…' }
// response: { word: 'ld', next: ' is', conf: 0.9, confNext: 0.6, show: true, showNext: true, plan: 'mix' }
```

`text` is what stands before the caret (the last 2,000 characters), `after` is what stands after it on the same line. A response
with `show: false` shows nothing, but its `conf` still lets `onJudge` learn how often a guess that sure is right. A word typed wrong
comes back as `fix: { back, typed, word, conf }`. The Grayling engine speaks this too.

To count what suggestions did, give the boxes one `UsageBatch`:

```js
import { UsageBatch } from 'grayling/web';
const usage = new UsageBatch({
  // Return true to try again later (the network failed); false when it got there or was refused.
  send: (piece, leaving) => fetch('/api/suggest/usage', { method: 'POST', body: JSON.stringify(piece), keepalive: true })
    .then((r) => r.status >= 500, () => true),
});
attach(box, { url: '/api/suggest', onCount: usage.record, onJudge: usage.recordJudged });
```

It sends every 15 seconds while there is something to send, and when the page is hidden.

## The class `grayling-box`

While suggestions are on in a box (the switches allow its place), the box carries the class `grayling-box`, in `attach` and in
the React hook alike, focused or not. It is taken off when they are off, and put back if something rewrites the box's class.
Browsers show a box's class list to accessibility tools, so the Grayling desktop app leaves that box alone and suggestions
show once, not twice.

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

**Classes.** `classes` gives your own class names for every element (`mirror`, `grey`, `greyNext`, `marks`, `mark`, `layer`,
`chip`, `chipBox`, `chipBar`, `chipPart`, `chipStrong`, `chipTyped`, `chipRest`, `chipDim`, `kbd`, `chipClose`), for example
Tailwind classes. `kbd` draws the key beside a word with your own element (a function returning a DOM node in `attach`, a React
node in `grayling/react`), and `attributes` adds attributes to the grey layer, the marks layer and the chip's wrapper.

## Try it

`npm run build`, serve this folder with any static server and open `demo/index.html`: a textarea, a text input and a fake `send`
that knows a few words. Press the button to switch between the dark and the light look.

## Licence

AGPL-3.0-only. See `LICENSE`. Contributions need the contributor agreement (`CLA.md` in the repository).
