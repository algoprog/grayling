<p align="center"><img src="brand/icon.svg" width="104" alt="Grayling: a text cursor with a small grey fish ahead of it"></p>

<h1 align="center">Grayling</h1>

<p align="center"><b>Autocomplete for every app on your computer.</b><br>
As you type, the rest of the word and the next one appear in grey. Press <b>Tab</b> to take them.</p>

<p align="center">macOS · Windows · Linux · about 200 languages · runs offline · free and open source</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/demo-dark.gif">
    <img src="docs/images/demo-light.gif" width="800" alt="A mail being written: the rest of each word shows in grey and Tab takes it. A word typed wrong gets a dotted line and the right word on a label. Then the same in Japanese and Greek, and a word put inside a finished sentence.">
  </picture>
</p>

## Why Grayling

- **One app, every text box.** Gmail, Slack, Chrome, Safari, Notes, Notepad: the suggestions follow you, in each program's own font.
- **Less typing.** Its one grey word saves 45% of the keys in English, more than the first suggestion of any keyboard or system we
  tested ([see below](#saves-more-typing)).
- **Typos caught as you go.** A word typed wrong gets a dotted line, and Tab puts the right one in; a preview can correct a whole sentence at once, once you switch it on.
- **Private.** It runs on your computer and nothing you type is sent anywhere. No keyboard hook, no key log ([privacy](PRIVACY.md)).
- **Light.** About 20 ms a key and under 0.5 GB of memory on an ordinary laptop processor, with no graphics card
  ([speed and memory](docs/results.md#speed-and-memory)).
- **It learns how you write**: your names, terms and phrases, on your computer only. You can read and delete what it keeps, or turn
  learning off.

## Saves more typing

The same sentences typed key by key into each program, as it comes. The share of the keys that its first suggestion saves:

| | English | 8 other languages |
|---|---:|---:|
| **Grayling** | **45%** | **35%** |
| iPhone keyboard (QuickType bar) | 35% | 31% |
| macOS text candidates | 34% | 4% |
| Gboard (Android) | 28% | 27% |
| macOS word completions | 25% | 3% |
| Windows text suggestions | 25% | |
| iPhone inline predictions (grey text) | 16% | |
| Microsoft Edge text prediction (grey text) | 10% | 0% |

Sentences of FLORES-200 that Grayling never saw in training, in English and in Spanish, German, French, Portuguese, Italian, Greek,
Polish and Turkish; Grayling with both its models (computers with 8 GB of memory or more; the small model alone saves 31% and 20%).
Phone keyboards also show a strip of three words: counting a tap on any of them, the iPhone keyboard saves 47% and 39%, Gboard 38% and
37%. Windows' strip was read from screenshots, in English only. [Every program, with intervals and how each was driven](docs/results.md#beside-phone-keyboards);
[Grayling beside other autocomplete apps](docs/alternatives.md).

## Better once it knows how you write

Grayling learns from what you type, on your computer, while it is idle. It learns each message with the text you were answering
(an email, a chat message, an agent's reply), and it reads that text as you type. Tested on one person's chat messages to AI agents:
the model learned from their earlier messages, then was tested on 500 pieces of the two weeks after, which it had never seen.
Both models, given the message being answered:

| Words shown that are right | As installed | After learning | Gain |
|---|---:|---:|---:|
| At least 20% | 28.2% | **32.2%** | +3.9 points (95% interval +3.3 to +4.7) |
| At least 50% | 21.0% | **25.0%** | +4.0 points (+3.1 to +5.0) |

The share of keys saved. On a computer without the memory for the larger model, the small model alone went from 16.1% to 21.8% of keys
saved after learning in an earlier test of the same kind (typed text only, 40% right; +5.7, +4.8 to +6.8). This is one person, mostly writing to coding agents: yours may differ.
[How it was measured](docs/model.md#what-personalising-adds).

## Get it

| | |
|---|---|
| **macOS** 12 or later | `brew install --cask algoprog/grayling/grayling`, or the download for [Apple silicon](https://github.com/algoprog/grayling/releases/latest/download/Grayling-macos-arm64.dmg) or [Intel](https://github.com/algoprog/grayling/releases/latest/download/Grayling-macos-x64.dmg) |
| **Windows** 10 and 11 | The setup program for [x64](https://github.com/algoprog/grayling/releases/latest/download/Grayling-windows-x64-setup.exe) or [Arm](https://github.com/algoprog/grayling/releases/latest/download/Grayling-windows-arm64-setup.exe). It is not signed yet, so Windows asks first: More info → Run anyway |
| **Linux** with IBus | x64: [deb](https://github.com/algoprog/grayling/releases/latest/download/Grayling-linux-x64.deb), [rpm](https://github.com/algoprog/grayling/releases/latest/download/Grayling-linux-x64.rpm) or [AppImage](https://github.com/algoprog/grayling/releases/latest/download/Grayling-linux-x64.AppImage). Arm: [deb](https://github.com/algoprog/grayling/releases/latest/download/Grayling-linux-arm64.deb), [rpm](https://github.com/algoprog/grayling/releases/latest/download/Grayling-linux-arm64.rpm) or [AppImage](https://github.com/algoprog/grayling/releases/latest/download/Grayling-linux-arm64.AppImage) |

The first start downloads its models once: 0.3 GB, or 1.1 GB with the larger one on computers with 8 GB of memory or more. After that
it keeps itself up to date. If the download fails, [Using Grayling](docs/using.md#when-a-download-fails) says how to try again, use a
mirror or bring the file yourself.

## For developers

The engine behind the app is a library too, and every program on a computer that uses it shares one engine:

| | |
|---|---|
| Web pages and Node.js | `npm install grayling` · [guide](packages/grayling/README.md) |
| Python | `pip install grayling` · [guide](bindings/python/README.md) |
| Rust | `cargo add grayling` · [guide](crates/grayling/README.md) |
| Anything else | `grayling http`, a small HTTP API on your own computer · [guide](docs/http-api.md) |

```python
from grayling import Engine, download

engine = Engine.load(download())
engine.suggest(text="Please let me know if you have any ques")["word"]   # 'tions.'
```

[Hydor](https://github.com/algoprog/hydor) is built on it.

## Learn more

- [Using Grayling](docs/using.md): the keys, where it works, what it needs
- [Results](docs/results.md): typing saved, typos caught, speed and memory, and the comparison with phone keyboards
- [Other autocomplete](docs/alternatives.md): the other apps, keyboards and models, and how Grayling differs
- [Privacy](PRIVACY.md): what it reads and keeps, and where to look in the code
- [How suggestions are made](docs/suggestions.md): a small model of our own, [grayling-49m](https://huggingface.co/algoprog/grayling-49m),
  and [Qwen3.5-0.8B](https://huggingface.co/Qwen/Qwen3.5-0.8B-Base) through [llama.cpp](https://github.com/ggml-org/llama.cpp)
- [Accessibility](docs/accessibility.md) · [Code signing](docs/code-signing.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

## Licence

[AGPL-3.0-only](LICENSE), with the additional terms in its [NOTICE](NOTICE); contributions come in under the
[contributor agreement](CLA.md).
