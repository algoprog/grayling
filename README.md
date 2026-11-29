<p align="center"><img src="brand/icon.svg" width="104" alt="Grayling: a text cursor with a small grey fish ahead of it"></p>

<h1 align="center">Grayling</h1>

<p align="center"><b>Small grey words that swim ahead of your cursor.</b><br>
Free, open source, about 200 languages, and nothing you type leaves your computer.</p>

Grayling finishes the word you are typing, and shows the next one, in grey. **Tab** takes it. It works in the text boxes of
the programs you already use, on macOS, Windows and Linux, and it can be built into your own app.

> **Status:** the engine and the parts for developers work; the apps are being tested. The first release is on its way.

## What it does

- **The rest of the word, and the next one.** Type `any ques` and `tions` appears after the cursor. Tab takes the word, → takes the
  next one too, Esc hides it.
- **Inside a text as well.** In the middle of a sentence the word shows on a small label over the cursor, chosen to fit what
  follows. Your text does not move.
- **Words typed wrong.** `definately` gets a dotted line and the right word on a label: Tab puts it in, Esc keeps yours for good.
  There is no dictionary; the same models judge from the context, in any language they know.
- **Quiet.** It shows a word only when it is sure enough, and you choose how sure.
- **It learns how you write**, on your computer: the names, terms and phrases you use. One switch turns that off, and you can read
  and delete what it keeps.

## Your words stay yours

Reading what you type is what a keylogger does, so Grayling is built not to be one:

- **No keyboard hook, no key log.** It reads the text box you are in through the system's accessibility interface (on Linux it is the
  input method), and takes Tab, Esc and → only while a suggestion shows.
- **Never** in password fields, terminals, password managers or programs you leave out.
- **What it learns from** are sentences you finished: shuffled, encrypted, with no time, program or window, and without anything that
  looks like a number, an address, a link or a password.
- **Offline.** Models are downloaded once, by a separate process. The part that sees your text opens no connection outside your computer.
- **One copy.** Apps that use Grayling share one engine, so it never runs twice.
- **Never twice in a box.** Where a program, a web page or the system already shows grey words of its own (Edge, Word, Outlook, Google
  Docs, a box that says `aria-autocomplete="inline"`…), Grayling stays out of that box; spreadsheets and boxes nobody can see too. You can
  let a program in again from the app's Programs page.

[PRIVACY.md](PRIVACY.md) says all of it, with where to look in the code. How the downloads are signed, and by whom:
[code signing policy](docs/code-signing.md).

## How good is it?

| | |
|---|---|
| Typing saved, sentences in 193 languages (FLORES-200) | 10.3% of the keys, at 40% of suggestions right |
| Typing saved, email (Enron) | 33.0% |
| Typing saved, one person's chat, after learning from it | 31.3% |
| Typing mistakes people corrected on GitHub (1,558) | 60% get the right word; 92% of the fixes shown are right |
| Right words wrongly marked | 11 of 5,453 (9 of them were mistakes after all) |
| Time for a suggestion, small model alone | about 28 ms on an ordinary processor |
| …with Qwen3.5-0.8B beside it | about 160 ms |
| Memory, small model alone | about 150 MB, and 190 MB the system can take back at any time |

How these were measured, and where it is weak, is in [docs/results.md](docs/results.md).

## Use it in your own app

| | |
|---|---|
| A web page | `npm install grayling`: `attach(textarea, { url })`, plain JavaScript, or `useTextareaSuggest` for React |
| Node.js | `import { connect } from 'grayling/node'` |
| Python | `pip install grayling`: [the engine in your process, and a client of the host](bindings/python/README.md) |
| Rust | `cargo add grayling` |
| Anything else | `grayling http`: a small HTTP API on your own computer |
| A terminal | `grayling try` |

```js
import { attach } from 'grayling/web';
import 'grayling/web/style.css';

attach(document.querySelector('textarea'), { url: '/api/suggest' });
```

[Hydor](https://github.com/algoprog/hydor) is built on it.

## How it works

Two models read the text before the cursor: a small one of our own (49 million parameters, trained on about 200 languages, and kept
learning from you) and, when the computer has the memory, [Qwen3.5-0.8B](https://huggingface.co/Qwen/Qwen3.5-0.8B-Base) through
[llama.cpp](https://github.com/ggml-org/llama.cpp). Their guesses are mixed word piece by word piece, decoded inside the letters
you have typed, and shown when the chance of the whole word is high enough. The engine is written in Rust and runs on an ordinary
processor. [docs/suggestions.md](docs/suggestions.md) is the whole story; [docs/design.md](docs/design.md) is how the parts fit.

## Build it

```sh
git clone https://github.com/algoprog/grayling && cd grayling
cargo run --release -p grayling-host -- try      # suggestions in your terminal
cargo test --workspace
cd packages/grayling && npm ci && npm test
```

Contributions are welcome: [CONTRIBUTING.md](CONTRIBUTING.md). Security: [SECURITY.md](SECURITY.md).

## Licence

[AGPL-3.0-only](LICENSE), with the additional terms in its [NOTICE](NOTICE); contributions come in under the
[contributor agreement](CLA.md). The small model is AGPL-3.0-only too; its tokenizer, and Qwen3.5, are Apache-2.0.
