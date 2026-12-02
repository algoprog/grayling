# Grayling and other autocomplete

What else suggests words as you type, on a computer or a phone, and the models behind it, as of December 2026. Prices and features come
from each program's own pages (or, where they say so, from [one tester's comparison](https://brisktype.com/blog/best-ai-autocomplete-mac/),
written by the maker of one of the apps). The typing saved was measured by us, the same way for every program: [results](results.md#beside-phone-keyboards).

## In short

- **Every program, on every system.** Grayling is the only app here that suggests in every program on macOS, Windows and Linux. The
  others are for one system, most of them for the Mac, and we found nothing else that does it on Linux.
- **Light.** Grayling's own model has 49 million parameters: a 0.3 GB download, about 20 ms a key on an ordinary processor, no graphics
  card. Pretype's models are a 1.5 to 5.3 GB download, and Cotypist recommends 16 GB of memory.
- **Free and open.** Grayling is free, open source, about 200 languages, and its engine is a library other apps can use. Most of the
  others are paid; a few are open source.
- **What some others do that Grayling does not, yet:** finish whole sentences with a larger model, check grammar, expand snippets,
  take dictation.

## Apps that suggest in every program

| App | Systems | Price | Open source | On your computer | Languages | What it suggests | Model |
|---|---|---|---|---|---|---|---|
| **[Grayling](https://github.com/algoprog/grayling)** | macOS, Windows, Linux | Free | Yes | Yes | about 200 | The word and the next one; fixes typos | [grayling-49m](https://huggingface.co/algoprog/grayling-49m) (0.3 GB), and [Qwen3.5-0.8B](https://huggingface.co/Qwen/Qwen3.5-0.8B-Base) with 8 GB of memory or more |
| [Cotypist](https://cotypist.app/) | macOS | Free tier (about 100 completions a day), then about $72–108 a year | No | Yes | | Phrases, readily mid-line | A local language model; 16 GB of memory recommended |
| [Typeahead](https://www.typeahead.ai/) | macOS | $96 a year or $149 once | No | Yes | 16 | The rest of the sentence | A local model |
| [Brisktype](https://brisktype.com/#features) | macOS | $39 once | No | Yes | | Sentences; grammar and snippets | On-device; about 330 ms a suggestion on its better model (its maker's figure) |
| [MacAutocomplete](https://macautocomplete.com/) | macOS | $125 once | No | Yes | | A grey hint at the cursor | A local model |
| [Lightkey](https://www.lightkey.io/) | Windows | Free and paid editions | No | Yes | 85 | Words and phrases; spelling fixes | On-device |
| [Pretype](https://github.com/nikiomori/Pretype) | macOS | Free | Yes | Yes, unless you connect a hosted model | | A completion taken word by word; also fixes, replies and dictation | Gemma-based, a 1.5–5.3 GB download |
| [Cotabby](https://github.com/FuJacob/cotabby) | macOS | Free | Yes | Yes | | Grey text beside the cursor | Base models through llama.cpp |
| [KeyType](https://awesome.ecosyste.ms/projects/github.com%2Fjohnbean393%2FKeyType) | macOS | Free | Yes | Yes | | A short continuation at the cursor | A local language model |
| [StenoTab](https://github.com/mia-cx/stenotab) | macOS, experimental | Free | Yes | | | Completion text at the caret in supported apps | |
| [AtAt TabTab](https://atatapp.com/blog/tabtab-ai-autocomplete-mac) | macOS | | | | | Tab completion in any app | A model you bring |

An empty cell is one their pages did not say. Typing saved has not been measured for these apps yet: they will be driven on the same
texts as the programs below.

## Built into systems and keyboards

Keys saved by the first suggestion (in brackets, by any of a strip's three words), on FLORES-200 sentences Grayling never saw in
training, each program typed into key by key as it comes:

| Program | Where | What it shows | English | 8 other languages |
|---|---|---|---:|---:|
| **Grayling**, both models | macOS, Windows, Linux | One grey suggestion | **45%** | **35%** |
| Grayling, small model alone | | | 31% | 20% |
| [iPhone keyboard](https://support.apple.com/guide/iphone/use-predictive-text-iphd4ea90231/26/ios) | iPhone | A strip of three words | 35% (47%) | 31% (39%) |
| [macOS text candidates](https://support.apple.com/en-qa/guide/mac-help/mchlp2299/mac) | Mac | Candidate words | 34% (47%) | 4% (8%) |
| [FUTO Keyboard](https://docs.keyboard.futo.org/print) | Android | A strip of three words | 31% (42%) | |
| [Gboard](https://www.wikipedia.org/wiki/Gboard) | Android | A strip of three words | 28% (38%) | 27% (37%) |
| [Windows text suggestions](https://support.microsoft.com/windows/enable-text-suggestions-in-windows-0bf313ca-c992-4173-aa5f-8341d3953498), physical keyboard | Windows | A strip of three words | 25% (39%) | |
| macOS word completions | Mac | A list (F5 or Option-Esc) | 25% (35%) | 3% (8%) |
| Windows touch-keyboard predictions | Windows | A strip of three words | 20% | 15% |
| [HeliBoard](https://github.com/HeliBorg/HeliBoard) | Android | A strip of three words | 18% (32%) | |
| [iPhone inline predictions](https://support.apple.com/guide/iphone/use-predictive-text-iphd4ea90231/26/ios) | iPhone | Grey text | 16% | |
| [Presage](https://presage.sourceforge.io/about/) | Linux and others | A list | 10% (19%) | 2% (4%) |
| [Microsoft Edge text prediction](https://microsoft.com/en-gb/edge/features/text-prediction) | Edge | Grey text | 10% | 0% |
| [ibus-typing-booster](https://github.com/mike-fabian/ibus-typing-booster) | Linux (IBus) | A list | 5% (10%) | 3% (7%) |

- **Grey text against grey text**, the closest kind to Grayling: it saves nearly 3 times what the iPhone's inline predictions save in
  English, and about 4.7 times Edge's.
- **One word against a strip of three:** Grayling's one word saves more than any program's first word. Counting a tap on any of a strip's
  three, the iPhone keyboard and macOS candidates come out 1 to 2 points ahead in English and Gboard behind; in the other languages the
  iPhone keyboard (39%) and Gboard (37%) come out ahead of Grayling's 35%.
- FUTO Keyboard and the Windows strip were read from screenshots, in English only. The other languages are Spanish, German, French,
  Portuguese, Italian, Greek, Polish and Turkish. All the numbers, with intervals and how each program was driven:
  [evals/report.md](../evals/report.md).

## Models

Models made for suggesting the next word are few, and most keyboards do not publish theirs:

- **[grayling-49m](https://huggingface.co/algoprog/grayling-49m)**: Grayling's own, 49 million parameters, about 200 languages, made to
  be mixed with a larger model and to keep learning from one person on their computer.
- **[FUTO Keyboard](https://docs.keyboard.futo.org/print)'s transformer** for the next word on Android. A community version for
  Brazilian Portuguese is [a 42M model in GGUF](https://huggingface.co/barddoo/futo-keyboard-ptbr).
- **[Keyboard-LM](https://huggingface.co/getonit/Keyboard-LM)** by Onit: 40 million parameters, English only, for an iPhone keyboard.
- **Apple and Google** do not publish their keyboards' models. Apple's documented on-device model is a general one of about 3 billion
  parameters ([Apple Intelligence foundation models](https://arxiv.org/html/2507.13575v1)).
- **The Mac apps above** run general language models, such as Gemma in Pretype or any base model in GGUF through llama.cpp in Cotabby.
  Grayling's larger model is one of these too: [Qwen3.5-0.8B](https://huggingface.co/Qwen/Qwen3.5-0.8B-Base), through
  [llama.cpp](https://github.com/ggml-org/llama.cpp).

## Narrower tools

- **[Nighthawk](https://docs.rs/crate/nighthawk/0.4.0)**: grey-text completion in terminals only, on any system, with a local model.
- **Text expanders** (snippets you type a short code for) and **grammar checkers** do another job, and work beside Grayling.
