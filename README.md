<p align="center"><img src="brand/icon.svg" width="104" alt="Grayling: a text cursor with a small grey fish ahead of it"></p>

<h1 align="center">Grayling</h1>

<p align="center"><b>Small grey words that swim ahead of your cursor.</b><br>
Free, open source, about 200 languages, and nothing you type leaves your computer.</p>

<p align="center">About <b>20 ms</b> a key on an ordinary 4-core processor · under <b>0.5 GB</b> of memory · <b>no graphics card</b> · learns from you while you are away</p>

<p align="center"><a href="#get-it">Get it</a> · <a href="#what-it-does">What it does</a> · <a href="#light-enough-to-leave-on">Speed and memory</a> · <a href="#how-good-is-it">How good is it?</a> · <a href="#use-it-in-your-own-app">For developers</a> · <a href="PRIVACY.md">Privacy</a> · <a href="docs/accessibility.md">Accessibility</a> · <a href="docs/suggestions.md">How it works</a></p>

Type `any ques` in any text box and `tions` appears in grey after the cursor. Press **Tab** and it is yours. Grayling finishes the
word you are typing and shows the next one, in the programs you already use, on macOS, Windows and Linux. On a computer with 8 GB of
memory it saves about 4 in every 10 keys you would press in English, more than a phone keyboard's first suggestion ([how it compares](#how-good-is-it)). It runs on your
own computer, and it can be built into your own app.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/demo-dark.gif">
    <img src="docs/images/demo-light.gif" width="800" alt="A mail being written: the rest of each word shows in grey and Tab takes it. A word typed wrong gets a dotted line and the right word on a label. Then the same in Japanese and Greek, and a word put inside a finished sentence.">
  </picture>
</p>

## Get it

| | |
|---|---|
| **macOS** 12 or later | `brew install --cask algoprog/grayling/grayling`, or the download for [Apple silicon](https://github.com/algoprog/grayling/releases/latest/download/Grayling-macos-arm64.dmg) or [Intel](https://github.com/algoprog/grayling/releases/latest/download/Grayling-macos-x64.dmg) |
| **Windows** 10 and 11 | The setup program for [x64](https://github.com/algoprog/grayling/releases/latest/download/Grayling-windows-x64-setup.exe) or [Arm](https://github.com/algoprog/grayling/releases/latest/download/Grayling-windows-arm64-setup.exe). It needs no administrator. It is not signed yet, so Windows asks before it runs it: More info → Run anyway |
| **Linux** with IBus (GNOME, Cinnamon, Xfce…) | For x64: [deb](https://github.com/algoprog/grayling/releases/latest/download/Grayling-linux-x64.deb), [rpm](https://github.com/algoprog/grayling/releases/latest/download/Grayling-linux-x64.rpm) or [AppImage](https://github.com/algoprog/grayling/releases/latest/download/Grayling-linux-x64.AppImage). For Arm: [deb](https://github.com/algoprog/grayling/releases/latest/download/Grayling-linux-arm64.deb), [rpm](https://github.com/algoprog/grayling/releases/latest/download/Grayling-linux-arm64.rpm) or [AppImage](https://github.com/algoprog/grayling/releases/latest/download/Grayling-linux-arm64.AppImage) |

The first start says what Grayling reads and keeps, and downloads the models once: about 0.3 GB, or 1.1 GB with the larger one, which
suggests better and needs 8 GB of memory. After that it keeps itself up to date: a new version installs while you are not typing (the
deb and rpm packages are updated by your system instead).

## Light enough to leave on

It runs on the processor, needs no graphics card, and answers before your next key. With the small model alone, at its default
settings, typing 152 texts key by key, on GitHub's own computers, two runs each ([all the numbers](docs/results.md#speed-and-memory)):

| Computer | Time for a suggestion: half of the keys within | 9 keys in 10 within | Memory while you type |
|---|---|---|---|
| Apple M1, 3 cores, 7 GB (the chip of a 2020 MacBook Air) | 24 ms | 70 ms | 70 MB in Activity Monitor, 0.5 GB with the model's file |
| Windows, 4 cores (x64 or Arm) | 19 to 24 ms | 62 to 74 ms | 0.3 GB |
| Linux, 4 cores (x64 or Arm) | 15 to 19 ms | 45 to 60 ms | 0.4 GB, half of it the model's file |

**With Qwen3.5-0.8B beside it** (on computers with 8 GB of memory or more): about 50 ms per key on 4 cores, 9 keys in 10 within
about 220 ms (on Windows x64, 70 to 95 ms), and 1.1 to 2.0 GB more memory depending on the processor, 0.8 GB of it the model's file,
which the system can take back when it needs the room.

**When you stop typing** it lets go of the models after 10 minutes (the language model after 30) and holds a few tens of MB; the
first suggestion after that takes about a second.

**Learning from you** runs about once a day, after 10 minutes without typing, at the lowest priority on half of the processor's
cores. The first time, it downloads PyTorch for it: 150 to 300 MB, depending on the system (Intel Macs do not learn). One switch
turns it off.

## What it does

- **The rest of the word, and the next one.** Tab takes the word, → takes the next one too, Esc hides it.
- **A space after the word**, as a phone keyboard does. Punctuation typed next takes it back. One switch turns it off.
- **Inside a text as well.** In the middle of a sentence the word shows on a small label over the cursor. Your text does not move.
- **Words typed wrong.** `definately` gets a dotted line and the right word on a label: Tab puts it in, Esc keeps yours for good. No
  spelling dictionary: the same models judge from the context, in any language they know.
- **It fits what you are answering.** On macOS and Windows it also reads the text shown before the box, such as the message you are
  replying to or the question above a field. One switch turns that off.
- **Words finished from a list** of each language's common words, once you have typed two letters.
- **The program's own font and size** for the grey text.
- **Quiet.** It shows a word only when it is sure enough, and you choose how sure.
- **It learns how you write**, on your computer: your names, terms and phrases. You can read and delete what it keeps, or turn learning off.
- **One engine** for every program that uses Grayling on your computer, so it never runs twice and a box shows one set of suggestions.

## Where it works

Most text boxes of most programs. Every version is tried in:

| | |
|---|---|
| **macOS** | TextEdit, Notes, Safari, Chrome |
| **Windows** | Notepad, WordPad, Chrome, Firefox, .NET programs |
| **Linux** (with IBus, on X11 and on GNOME with Wayland) | GTK and Qt programs, Firefox, Chrome, Electron programs, GNOME's editors |

**Left alone, always:** password fields, password managers, system password prompts and the lock screen.

**Left alone until you let them in:** terminals, code editors, remote desktops, virtual machines, spreadsheets, and programs that
suggest words themselves (Edge, Word, Outlook, Google Docs).

**Not yet:** Japanese, Chinese and Korean input methods on macOS and Windows while they are on, and fcitx5 on Linux.

## Your words stay yours

Reading what you type is what a keylogger does, so Grayling is built not to be one:

- **No keyboard hook, no key log.** It reads the text box you are in through the system's accessibility interface (on Linux it is the
  input method), and takes Tab, Esc and → only while a suggestion shows.
- **Offline.** Models are downloaded once, by a separate process. The part that sees your text opens no connection outside your computer.
- **What it learns from** are sentences you finished, with the text they answered: shuffled, encrypted, with no time, program or
  window, and without anything that looks like a number, an address, a link or a password.
- **The text before the box** (the message you are answering, the question above a field) is read the way the box is, helps the
  suggestions, and is kept with the sentence you wrote, in the same encrypted bag, without anything that looks like a number, an
  address, a link or a password. It never leaves your computer. One switch turns it off: Settings → Suggestions → Text around the box.

[PRIVACY.md](PRIVACY.md) says all of it, with where to look in the code. How the downloads are signed, and by whom:
[code signing policy](docs/code-signing.md). While a screen reader is on, Grayling stays quiet unless you ask it to speak:
[accessibility](docs/accessibility.md).

## How good is it?

### Beside phone keyboards

The same 279 texts, typed key by key into each program, each with its own way of adding spaces: 60 English messages that people typed
to an assistant, and 219 sentences of FLORES-200 (59 in English, 160 in Spanish, German, French, Portuguese, Italian, Greek, Polish and
Turkish). Keys saved by the first suggestion, with Grayling at its default (**More**):

| | English messages | English sentences | 8 other languages |
|---|---|---|---|
| **Grayling** (small model and Qwen3.5-0.8B) | **43.4%** | **45.3%** | **35.0%** |
| Grayling, small model alone | 34.2% | 31.0% | 20.2% |
| Gboard (Android) | 35.0% | 28.3% | 26.9% |
| iPhone keyboard (QuickType) | 34.1% | 34.8% | 30.6% |

- With both models, Grayling's one grey word saves more keys than either keyboard's first suggestion in every group, and every 95%
  paired interval is above zero.
- The messages flatter it: its small model read most of the OpenAssistant conversations while it was trained (the FLORES-200
  sentences were kept out).
- Phone keyboards also show a strip of three words. Counting a tap on any of the three, Gboard saves 43.6%, 37.9% and 36.6%: level
  with Grayling on English messages, behind it on English sentences and a little ahead in the other languages. The iPhone keyboard saves
  46.5%, 47.4% and 39.1%, 2 to 4 points ahead in all three.
- The small model alone trails both keyboards outside English.

Every program's numbers with their intervals (also macOS, Windows and Edge, other Android keyboards and Linux input methods), and how
each was driven: [evals/report.md](evals/report.md).

### Typing saved and mistakes caught

Grayling as it works, at its default (**More**). The FLORES-200 and email texts are their first 16 and 12 words, and most of the 193
languages have far less text on the web than English:

| | |
|---|---|
| Typing saved, sentences in 193 languages (FLORES-200) | 10.7% of the keys with the small model alone; with both models, 13.4% on half of the languages (10.5% there with the small one alone) |
| Typing saved, email (Enron) | 34.9% with both models, 32.5% with the small model alone |
| Typing mistakes people corrected on GitHub (1,558) | 60% get the right word; 92% of the fixes shown are right |
| Right words wrongly marked | 11 of 5,453 (9 of them were mistakes after all) |

How these were measured, and where it is weak, is in [docs/results.md](docs/results.md).

## Use it in your own app

| | |
|---|---|
| A web page | `npm install grayling`: `attach(textarea, { url })`, plain JavaScript, or `useTextareaSuggest` for React: [how](packages/grayling/README.md) |
| Node.js | `import { connect, handler } from 'grayling/node'`: [how](packages/grayling/README.md#with-the-grayling-engine-graylingnode) |
| Python | `pip install grayling`: the engine in your process, and a client of the shared one: [how](bindings/python/README.md) |
| Rust | `cargo add grayling`: [how](crates/grayling/README.md) |
| Anything else | `grayling http`: a small HTTP API on your own computer: [how](docs/http-api.md) |
| A terminal | `grayling try` |

```js
import { attach } from 'grayling/web';
import 'grayling/web/style.css';

attach(document.querySelector('textarea'), { url: '/api/suggest' });
```

```python
from grayling import Engine, download

engine = Engine.load(download())
engine.suggest(text="Please let me know if you have any ques")["word"]   # 'tions.'
```

[Hydor](https://github.com/algoprog/hydor) is built on it.

## How it works

Two models read the text before the cursor: a small one of our own,
[grayling-49m](https://huggingface.co/algoprog/grayling-49m) (49 million parameters, trained on about 200 languages, and
kept learning from you; its card has the results and how it was trained), and, when the computer has the memory,
[Qwen3.5-0.8B-Base](https://huggingface.co/Qwen/Qwen3.5-0.8B-Base) ([the GGUF files](https://huggingface.co/ggml-org/Qwen3.5-0.8B-Base-GGUF))
through [llama.cpp](https://github.com/ggml-org/llama.cpp). Their guesses are mixed word piece by word piece, decoded inside the letters
you have typed, and shown when the chance of the whole word is high enough. From the second letter of a word on, the commonest words of
the language that begin with the letters typed (a word list counted in the pretraining text, 23 MB for 183 languages) are weighed too.
On macOS and Windows the text shown before the box (up to 100 words) goes before what you typed, as the message you are answering.
The engine is written in Rust and runs on an ordinary processor. [docs/suggestions.md](docs/suggestions.md) is the whole story;
[docs/design.md](docs/design.md) is how the parts fit.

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
