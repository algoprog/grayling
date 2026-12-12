# grayling-49m: the model, its results and how it was made

[grayling-49m](https://huggingface.co/algoprog/grayling-49m) is the small model of Grayling's word suggestions: 49 million
parameters, about 200 languages, small enough to run at every key on an ordinary processor. Its
[model card on Hugging Face](https://huggingface.co/algoprog/grayling-49m) is short. This page has the rest: every version's results with
their intervals, the data and where it comes from, the training stages, the mixing gate, the language switch and the
thresholds, how the suggestions were decoded, what personalising adds, and the limits in full. How the engine uses the model is in
[How suggestions are made](suggestions.md); the numbers of the whole program, beside other keyboards, are in [Results](results.md).

It was called `hydor-suggest-49m` until 30 November 2026; that address leads to the new one.

**The versions.** Version 3 (3 December 2026) has read text with what comes before it: a chat's previous message and the text around
the cursor, the longer inputs the engine sends since Grayling 0.1.8. On its own it uses that text about twice as well as version 2
and saves a little more typing everywhere else: see [What changed in version 3](#what-changed-in-version-3). Version 2 (24 November 2026; its last
stage read text that people typed) is [revision `db7f4139`](https://huggingface.co/algoprog/grayling-49m/tree/db7f4139) of the repository, and version 1 (23 November 2026) is
[revision `f4408ab5`](https://huggingface.co/algoprog/grayling-49m/tree/f4408ab53c77a960df1c68d629acab56d7a0de56).
The tables of each version say which one they are about.

**What it does.** Real answers of this model alone (no larger model), each one shown at the apps' default setting:

| You type | It suggests | Language |
|---|---|---|
| `Please let me know if you have any ques` | `tions.` | English |
| `Buenos días, quería preguntarte si podrías enviarme el docu` | `mento` | Spanish |
| `Können Sie mir bitte die Unterla` | `gen` | German |
| `Je vous remercie pour votre réponse rapi` | `de.` | French |
| `Hvala vam na pomoći, javit ću vam se uskoro s više informa` | `cija` | Croatian |
| `Dziękuję bardzo za pomo` | `cą` | Polish |

These are picked from texts where it was sure enough to show something; on many texts it stays quiet, as it should. The
example below prints them.

## Quick facts

| | |
|---|---|
| Parameters | 48.8 million |
| Languages | about 200 |
| Weights | 195 MB |
| Whole repository | about 337 MB |
| Speed on a CPU | about 20 ms a key with this model alone, at the app's default of 2 threads ([Grayling's measurements](results.md#speed-and-memory)) |
| Made for | suggesting the rest of the word you are typing, and the next one, inside a typing box |
| Not made for | chatting, answering questions, or writing long text. It is small and makes plain mistakes |
| Licence | AGPL-3.0-only |

- **Languages:** the 204 language variants of FLORES-200 are tested, and 197 of them had text to train on.
- **Download:** 80 MB of the repository is `replay/replay.u32`. You only need it to personalise the model.
- **Speed:** the app's own numbers (this model has the same size and layers as versions 1 and 2, so their speed is the same). With this model alone at
  the app's default settings (2 threads), the engine takes about 20 ms of its own time per key (median) on GitHub's 4-core
  machines (Windows 19 to 24 ms, Linux 15 to 19 ms) and 24 ms on an Apple M1, and 90% of keys take under 75 ms. They are in
  [Grayling's results](results.md#speed-and-memory).
- **Licence:** the tokenizer and the sample text keep their own licences: see the end.

## What changed in version 3

Version 3 is version 2 with a fifth training stage for the longer inputs Grayling sends since 0.1.8: up to 100 words of the text shown before
the box (the chat's previous message, the document around the cursor) and up to 100 typed words.

**What was done.** Version 2's weights were trained on for 1 billion more tokens, in steps of 262,144 tokens (the step size of version 2's last stage) at a learning rate of 4e-5
falling to 4e-6, on three kinds of text in the engine's own input layout: chat messages that answer a previous message (OpenAssistant oasst2 train, Aya, WildChat,
Chatbot Arena, Anthropic hh-rlhf), with that message in front and the loss on the typed words only; passages of the public web corpus in about 200 languages with the
100 words before them as context; and, so nothing is forgotten, 768-token pieces of the same web corpus and typed email. Every sentence of the test sets was removed from the training text first.
(A first attempt with steps four times smaller moved the weights off version 2's optimum and lost on every test; with the larger steps nothing is lost.)
The mixing gate, the per-language switch and the thresholds in `calibration.json` were fitted again for the new weights, on FLORES-200 dev and devtest as for version 2.

**What it does.** The small model alone gets about twice as much from the text before the box: on a public chat test it never trained on (Anthropic hh-rlhf, test split) the gain from the
previous message is 3.7 points of keys saved at the 40% setting (version 2: 1.9), and it saves 32.4% of keys with it against 28.1%. Sentences in 193 languages (FLORES-200): the small model alone
saves 0.33 points more (95% interval +0.10 to +0.37); mixed with Qwen3.5 as the app does it, 0.20 more (-0.02 to +0.25), 0.19 more on average per language (+0.14 to +0.24), better in 133 languages and worse in 28.
OpenAssistant messages: +0.9 points alone (+0.4 to +1.5). Mixed with Qwen3.5 through the gate on the English chat tests: +1.3 and +1.1 points (hh-rlhf without and with the previous message), +0.3 to +0.7 on OpenAssistant validation.
Emails (Enron) alone +0.2 (-0.04 to +0.6); chat after personalising on your own messages: unchanged.

**What did not change.** Size and speed (the same 48.8 million parameters, same architecture and tokenizer); what Qwen3.5 does alone; English, Spanish, French, German, Russian and the other languages the switch gives
to Qwen3.5 alone (the switch changed for 17 of 204 languages: Esperanto, Armenian, Igbo, Kyrgyz, Maltese, Somali, Tajik, Tagalog and Uyghur now use the mix, Afrikaans, Azerbaijani, Banjar (Arabic script), Mongolian, Korean, Limburgish, Macedonian and Norwegian Nynorsk now Qwen3.5 alone).

**Honest limits.** For most people, who run it mixed with Qwen3.5 in a language the switch gives to Qwen3.5 alone, nothing changes. The gain is for the small model alone, for the 105 languages on the mix, and for the people whose own typing the personalising has
not taught the context. Mixed through the gate on e-mails the score is 0.4 points lower than version 2 (-0.54 to +0.06), in a setting the app does not use for English. The OpenAssistant test was read by version 2 in pretraining, so it favours version 2, not version 3.

Version 3 against version 2, typing saved at **Balanced** (40% right), both decoded the same way in the same run (the app's allowed word sets). Each difference has a
95% interval from a paired comparison on the same texts:

| Test | Version 2 | Version 3 | Difference |
|---|---|---|---|
| This model alone, sentences in 193 languages (FLORES) | 7.0% | **7.3%** | +0.33 (+0.10 to +0.37) |
| This model alone, messages (OpenAssistant) | 27.2% | **28.1%** | +0.93 (+0.44 to +1.53) |
| This model alone, emails (Enron) | 28.1% | 28.3% | +0.17 (−0.04 to +0.64) |
| This model alone, public chat (hh-rlhf test) with the previous message | 28.1% | **32.4%** | +4.27 (+3.31 to +4.66) |
| This model alone, public messages (OpenAssistant validation) with the previous message | 26.0% | **28.1%** | +2.09 (+1.46 to +2.69) |
| This model alone, one person's chat after personalising, with the previous message | 23.0% | 23.0% | −0.04 (−0.45 to +0.28) |
| Mixed with Qwen3.5, sentences in 193 languages (FLORES), the per-language switch | 11.0% | 11.2% | +0.20 (−0.02 to +0.25); per language +0.19 (+0.14 to +0.24) |
| Mixed through the gate, public chat (hh-rlhf test) without / with the previous message | 31.4% / 39.6% | **32.7%** / **40.7%** | +1.29 (+0.97 to +2.26) / +1.10 (+0.36 to +2.04) |
| Mixed through the gate, public messages (OpenAssistant validation) with the previous message | 39.0% | 39.7% | +0.74 (−0.01 to +1.55) |
| Mixed through the gate, messages (OpenAssistant) / emails (Enron) | 39.9% / 35.8% | 40.0% / 35.4% | +0.09 (−0.39 to +0.71) / −0.43 (−0.54 to +0.06) |
| Mixed through the gate, one person's chat after personalising | 27.65% | 27.64% | −0.01 (−0.59 to +0.50) |

Bold is beyond the noise. "Through the gate" mixes the two models at every step in every language, which the apps do only for the languages the
switch gives to the mix, so these rows test the model in English and the other large languages, where the apps use Qwen3.5 alone. The decoding that gives these
figures is more careful than the one the older tables of this page (version 2's) were made with, so their figures are higher than the same model's there (version 2 alone on FLORES:
7.0% here, 5.7% below): compare versions within this table, not with the older tables.

## What changed in version 2

Version 2's own measurements, made when it was released (with the decoding of that time), against version 1. Version 2 is version 1 trained on 1 billion more tokens, a third of them text that people typed (see
[How it was trained](#how-it-was-trained)). Typing saved at **Balanced** (40% right), on the tests described below:

| Test | Version 1 | Version 2 |
|---|---|---|
| This model alone, emails (Enron) | 17.0% | **23.4%** |
| This model alone, messages (OpenAssistant) | 23.0% | **24.0%** |
| This model alone, one person's chat | 13.2% | **16.1%** |
| This model alone, the same chat after personalising | 20.4% | **21.8%** |
| Mixed with Qwen3.5, emails | 31.5% | **33.0%** |
| Mixed with Qwen3.5, the same chat after personalising | 30.6% | **31.3%** |
| Mixed with Qwen3.5, sentences in 193 languages (FLORES) | 10.5% | 10.3% |
| This model alone, sentences in 193 languages (FLORES) | 5.7% | 5.7% |

Each gain in bold is beyond the noise: its 95% interval stays above zero. Mixed with Qwen3.5 on FLORES, version 2 saves
0.2 points less than version 1, at the edge of the noise (its 95% interval is −0.21 to +0.01); alone on FLORES, and mixed on
messages (38.1% and 38.0%), the two are the same. Both versions were personalised the way the apps
do it now (every run starts again from the published model), so version 1's personalised figures here differ a little
from the ones its model card showed.

## How to use it

### In Grayling and Hydor

Nothing to do. [Grayling](https://github.com/algoprog/grayling) suggests words in the text boxes of any program on macOS,
Windows and Linux, and [Hydor](https://github.com/algoprog/hydor) in its own message boxes and documents. Both use the same
engine, which downloads this model the first time it is needed. The setting **How sure before showing** (**More**,
**Balanced** or **Surer**) decides how careful it is: see the results below.

### From Python

This is **not a `transformers` model**. It has its own small architecture (short convolutions mixed with attention), so
`AutoModel.from_pretrained` will not load it, and there is no `pipeline`. Grayling's Python package loads these files and
does what a bare network cannot: it keeps the suggestion to the letters you have already typed, finishes the word, and
decides whether the guess is sure enough to show. The engine is written in Rust and runs on an ordinary processor: no
PyTorch, no ONNX Runtime and no GPU. (PyTorch is needed only to train the model.)

```bash
pip install grayling
```

The model card shows this with four of the texts. All seven, saved as `try_it.py` (run `python try_it.py`):

```python
from grayling import Engine, download

engine = Engine.load(download(), threads=4)      # about 314 MB, once; the small model alone

texts = [
    "Please let me know if you have any ques",                      # English, a word half typed
    "Buenos días, quería preguntarte si podrías enviarme el docu",  # Spanish
    "Können Sie mir bitte die Unterla",                              # German
    "Je vous remercie pour votre réponse rapi",                      # French
    "Hvala vam na pomoći, javit ću vam se uskoro s više informa",   # Croatian
    "Dziękuję bardzo za pomo",                                      # Polish
    "Thank you for your ",                                          # ends with a space: the next word
]
for text in texts:
    r = engine.suggest(text=text, precision=0.3)
    print(repr(text))
    print(f"   word={r['word']!r}  confidence={r['conf']:.2f}  needed={r['theta']:.2f}  show={r['show']}")
    print(f"   next word={r['next']!r}  show={r['show_next']}")
```

Its output (version 3):

```
'Please let me know if you have any ques'
   word='tions.'  confidence=0.49  needed=0.25  show=True
   next word=' Thanks.'  show=True
'Buenos días, quería preguntarte si podrías enviarme el docu'
   word='mento'  confidence=0.77  needed=0.25  show=True
   next word=' de'  show=False
'Können Sie mir bitte die Unterla'
   word='gen'  confidence=0.88  needed=0.25  show=True
   next word=' für'  show=False
'Je vous remercie pour votre réponse rapi'
   word='de.'  confidence=0.55  needed=0.25  show=True
   next word=' Je'  show=False
'Hvala vam na pomoći, javit ću vam se uskoro s više informa'
   word='cija'  confidence=0.44  needed=0.25  show=True
   next word=' o'  show=False
'Dziękuję bardzo za pomo'
   word='cą'  confidence=0.51  needed=0.25  show=True
   next word=' tego'  show=False
'Thank you for your '
   word='help.'  confidence=0.05  needed=0.25  show=False
   next word=''  show=False
```

How to read it:

- `word` is what to add after the text: the rest of the word you are typing, or, when the text ends in a space, the next
  word. `next` is the word after that.
- `confidence` is how sure the model is. `needed` is the lowest confidence at which a suggestion is shown. The apps show a
  suggestion only when `show` is `True`. The last text shows why: the model is only 5% sure of `help.`, so it stays quiet.
- `precision` is the share of shown suggestions meant to be right, the apps' **How sure before showing**: `0.2` is **More** (the
  default), `0.4` is **Balanced** and `0.5` is **Surer**. A higher number gives a higher `needed`, so fewer, safer suggestions.
- The text can be in any of the languages; the model works out which one it is. When it can tell, the answer also has `lang`
  (for example `spa_Latn`).

The other fields of a request (`after`, `surface`, `fix`, `session` and more) are in
[the package's README](../bindings/python/README.md). There are packages for
[npm](../packages/grayling/README.md) and
[Rust](../crates/grayling/README.md) as well, and a local HTTP API.

### Mixed with Qwen3.5-0.8B-Base (what the apps do)

On its own this model is weaker than a larger one, so the engine can run it beside
[Qwen3.5-0.8B-Base](https://huggingface.co/Qwen/Qwen3.5-0.8B-Base) and mix the two guesses, word piece by word piece. The
apps start llama.cpp's `llama-server` on the 8-bit file
[`Qwen3.5-0.8B-Base-Q8_0.gguf`](https://huggingface.co/ggml-org/Qwen3.5-0.8B-Base-GGUF) (or the 4-bit `Q4_0`, which needs
less memory), as `llama-server -m <file> -t <threads> -np 1 -c 2048 --host 127.0.0.1 --port <port> --no-webui` (with the sentence-correction adapter: `-np 2 -c 4096 --lora <adapter> --lora-init-without-apply`, and every request then says the adapter's scale, [how](suggestions.md)), and give
its address to the engine: `Engine.load(path, llm_url="http://127.0.0.1:<port>")`. The engine asks the server for its top
guesses and mixes them with this model's ([how](suggestions.md)). Both
models share the same tokenizer, which is why they can be mixed.

### Where the code is

- **Running the model:** [the engine](../crates/grayling) (the model, the
  language guess, the mixing).
- **Training it:** [`training`](../training), with the recipe in its README.

## How good it is

Three measures are used. All are about *suggestions that are shown*.

- **Typing saved** (keystrokes saved) is, out of all the keys you would press without help, the share that suggestions press
  for you. Taking a suggestion costs one Tab, so a suggestion that adds 6 letters saves 5 keys. *Example:* a message takes
  40 keys to type. The app shows three suggestions. Two are right and you Tab them: they add 6 and 9 letters, so they save
  5 + 8 = 13 keys. The third is wrong and you ignore it. Typing saved: 13 out of 40, or 32%.
- **How often it is right** is, of the suggestions shown, the share that are right. In the example, 2 of 3 shown are right:
  67%.
- **How often it suggests** is, of all the moments where a suggestion could appear (after each letter you type in a word),
  the share where one is shown. If there were 30 such moments and the app showed 3 suggestions, it suggests 10% of the time.

**Why models are compared at the same "how sure".** A model that shows a guess at every key always saves more typing, but most
of its guesses are wrong, and wrong guesses get in your way. So each model is set to show only the guesses it is sure enough
about, until the same share of them is right. That is the apps' setting **How sure before showing**, and the results below are
at these three aims:

| Setting | Aim: shown suggestions that are right |
|---|---|
| **More** (the default until 25 November 2026; it now aims at 20%, for more suggestions) | 30% |
| **Balanced** | 40% |
| **Surer** | 50% |

Then the typing saved can be compared fairly. The results are in the next two parts.

### On sentences in 193 languages (FLORES-200)

[FLORES-200](https://github.com/facebookresearch/flores) is a set of the same sentences translated into many languages. The
mixing settings were chosen on its **dev** half. Every number below is on its **devtest** half. The model never saw these
sentences in training. FLORES is translated news, travel and wiki text, not chat or documents.

The suggestions are decoded exactly as the app does it, with its allowed word sets. The test uses 193 languages that use spaces, 20 sentences each, and
the first 16 words of each. "Qwen3.5" is Qwen3.5-0.8B-Base. "Mixed" is Qwen3.5 plus this model, using the per-language
switch described under *How it was trained*. These are **version 3's** figures; version 2 is shown beside it where it was decoded the same way, and the
other tables of this part are version 3's alone. (Version 2's own tables, with the earlier decoding, are in [What changed in version 2](#what-changed-in-version-2).)

**Typing saved**

| How sure before showing | Qwen3.5 alone | Mixed with this model | Mixed, version 2 | This model alone | Alone, version 2 |
|---|---|---|---|---|---|
| More | 11.5% | 13.7% | 13.7% | 9.1% | 9.0% |
| Balanced | 9.0% | **11.2%** | 11.0% | 7.3% | 7.0% |
| Surer | 6.1% | 8.3% | 8.0% | 5.0% | 4.8% |

At **Balanced**, mixing in this model saves 11.2% of the keys, against 9.0% for Qwen3.5 alone: 2.2 points more. The
small model alone saves less than Qwen3.5. Its job is to add to the larger one.

**How often it suggests**

| How sure before showing | Qwen3.5 alone | Mixed with this model | This model alone |
|---|---|---|---|
| More | 20.7% | 25.6% | 19.7% |
| Balanced | 12.4% | 16.2% | 12.6% |
| Surer | 6.8% | 9.9% | 7.2% |

At every setting, the mixed setup suggests more often than Qwen3.5 alone. At **Balanced** it is 16.2% of the moments, against 12.4%.

**How often it is right**

| How sure before showing | Qwen3.5 alone | Mixed with this model | This model alone |
|---|---|---|---|
| More | 30.3% | 30.3% | 30.5% |
| Balanced | 40.3% | 40.1% | 40.0% |
| Surer | 50.3% | 50.0% | 50.4% |

Every system is set to be right about 30%, 40% or 50% of the time. So the typing saved above is a fair comparison.

**Typing saved, averaged per language**

At **Balanced**, instead of per sentence:

| | Qwen3.5 alone | Mixed with this model | Mixed, version 2 |
|---|---|---|---|
| Average language | 9.1% | **11.3%** | 11.1% |
| Median language | 6.7% | **10.6%** | 10.2% |

Averaged per language, the mixed setup also saves more: in 190 of the 193 languages. The gain is larger for the median language.

**The biggest gains.** Most are in languages that Qwen3.5 handles poorly. With only 20 sentences each, these numbers are noisy.
Typing saved at **Balanced**:

| Language | Qwen3.5 alone | Mixed with this model |
|---|---|---|
| Kachin | 3.6% | **14.1%** |
| Tsonga | 5.8% | **14.6%** |
| Tok Pisin | 14.6% | **26.0%** |
| Fijian | 7.5% | **15.4%** |

In all four, mixing saves far more typing.

**How often the single best guess is right** (version 2's measurement; not repeated for version 3). *acc@1* is how often the model's top guess for the next token is the real one.
A token is a piece of text, usually a word or part of one. It is measured with the real earlier text as the context, not the
model's own guesses. It uses 204 languages × 40 sentences, and is averaged over languages.

| | Qwen3.5 alone | This model alone | Mixed |
|---|---|---|---|
| All 204 languages | 21.3% | 17.9% | **23.0%** |
| The 57 languages where Qwen3.5 is weakest | 6.6% | 8.0% | **8.6%** |

Here "weakest" means under 10% for Qwen3.5. This model alone beats Qwen3.5 in 75 languages. Mixing is better in 84 languages
and worse in 10 (by more than half a point).

<details>
<summary>Guessing the language (how the engine decides whether to mix)</summary>

To decide how to mix, the engine guesses the language of the text from its tokens (193 languages, 997 sentences each).
"Sure" below means the guess had a posterior probability of 0.9 or more, which is when the engine trusts it.

| Text read | Guess correct | Share of guesses that were sure | Correct among the sure ones |
|---|---|---|---|
| first 8 tokens | 80.3% | 71.3% | 95.0% |
| first 16 tokens | 88.7% | 87.5% | 95.3% |
| first 32 tokens | 92.8% | 94.4% | 95.7% |
| whole sentence | 93.2% | 96.1% | 95.4% |

*What it means:* a few words are enough for most guesses. English, Greek, German, Spanish, French, Italian, Russian, Chinese,
Japanese, Korean, Hindi and Turkish are right 99 to 100% of the time on whole sentences. Mistakes are mostly between close
varieties (Arabic dialects, Bosnian and Croatian, Malay and Indonesian, Xhosa and Zulu), and these rarely matter: the guessed
language has the same mixing choice as the true one for 99.3% of whole sentences.

</details>

<details>
<summary>Exact differences and confidence intervals</summary>

A confidence interval is the range that the true difference very likely lies in. Here it is a 95% interval. If the whole
range stays above zero, the gain is real. If it stays below zero, the loss is real.

| Comparison, typing saved at Balanced | Difference | 95% interval |
|---|---|---|
| Mixed with this model, against Qwen3.5 alone | +2.2 points | +1.9 to +2.3 |
| Mixed with this model, against mixed with version 2 | +0.20 points | −0.02 to +0.25 |

The mixed setup's gain over Qwen3.5 alone is real; its gain over version 2 is at the edge of the noise (per language, the gain is real: +0.19, +0.14 to +0.24).
These are the only comparisons with an interval in this section. The other differences in the text are plain gaps between the
numbers in the tables.

</details>

## What personalising adds

The tables of this part are **version 2's**, measured when it was released, on one person's 673 messages. For version 3, the same person's chat was
tested again with the previous message as context (1,180 messages for this model alone, 500 mixed), personalising as the apps do it now: version 3 saves the same as version 2 after
personalising (alone 23.0% against 23.0%, −0.04 points, −0.45 to +0.28; mixed 27.64% against 27.65%, −0.01, −0.59 to +0.50): learning from your own typing already teaches it the context.

Grayling can keep training a private copy of this model on **your own writing**. This happens on your computer: your text never
leaves it. While it trains, public text is replayed beside yours (`replay/`), so the copy does not forget the other languages. Each run
starts again from this model and reads all of your writing, so the copy never drifts.

**Learning with the text you answered (the apps since Grayling 0.1.8).** The apps now learn each typed message with the text it
answered (the message or reply shown before the box) as its prefix, and give that text to both models while you type. On the same
person's chat (test 17 November to 1 December 2026, 500 pieces of 100 words, both models, version 2), against the published model
given the same text: 28.2% → **32.2%** of keys saved at 20% right (+3.9 points, +3.3 to +4.7) and 21.0% → **25.0%** at 50% right
(+4.0, +3.1 to +5.0). Without the prefix in training the gain is +2.6 and +2.8; learning the typed text alone with no text at
suggestion time saves 27.3% and 19.0%. The tables below are the older measurement, of typed text alone.

**How it was measured.** On one person's own chat messages to AI agents, mostly to coding agents. The model learned from the
messages they wrote before 28 October 2026. It was then tested on 673 messages from their last two weeks, which it had never
seen. Each suggestion was decoded as the app does it, 12 words per message. The numbers are typing saved. Message contents
are not shown here. The exact differences are in the fold at the end of this section.

At **Balanced** (40% right), typing saved:

| System | Before personalising | After personalising |
|---|---|---|
| Qwen3.5 alone | 30.5% | 30.5% |
| Qwen3.5 mixed with this model | 28.4% | **31.3%** |
| This model alone | 16.1% | 21.8% |

Qwen3.5 is never personalised, so its figure is the same in both columns. After personalising, mixing this model in saves
0.8 points more than Qwen3.5 alone (31.3% against 30.5%). Before personalising, mixing
it in saved 2.1 points less (28.4% against 30.5%). Personalising lifts the mixed setup by 2.9 points, and the small model
alone by 5.7 points.

With the other settings, typing saved:

| System | More | Balanced | Surer |
|---|---|---|---|
| Qwen3.5 alone | 32.8% | 30.5% | 27.2% |
| Mixed, before personalising | 30.7% | 28.4% | 25.6% |
| Mixed, after personalising | 33.6% | **31.3%** | 28.4% |
| This model alone, before | 17.7% | 16.1% | 14.1% |
| This model alone, after | 23.7% | 21.8% | 19.3% |

At every setting, the personalised mixed setup saves more than Qwen3.5 alone.

After personalising, this model alone shows a suggestion at 33% of the moments where one could appear, instead of 25%.

*What it means in the apps:*

- **Before it has learned your writing**, the engine uses Qwen3.5 alone for languages like English, Spanish, German and French
  (its per-language switch says so). On chat, the model as published would cost 2.1 points (28.4% against 30.5%).
- **Once it has learned enough of your writing in a language** (at least 2,000 tokens of it), the engine mixes the personalised
  model in for that language. That beats Qwen3.5 alone (31.3% against 30.5%).
- **On a computer without the memory for Qwen3.5**, the small model works alone. Personalising lifts it by about a third
  (16.1% to 21.8%).

This is **one person's messages**, mostly to coding agents. Take it as a guide, not a promise: yours may differ.

<details>
<summary>Exact differences and confidence intervals</summary>

The intervals are read as in the fold under the FLORES results (the 95% range the true difference very likely lies in). The
two systems in each comparison were tested on the same 673 messages, so each interval is for the difference between them on
those messages.

| Comparison, typing saved at Balanced | Difference | 95% interval |
|---|---|---|
| Mixed before personalising, against Qwen3.5 alone | −2.1 points | −2.5 to −1.4 |
| Mixed after personalising, against Qwen3.5 alone | +0.8 points | +0.1 to +1.4 |
| Mixed after personalising, against mixed before | +2.9 points | +2.0 to +3.4 |
| This model alone after personalising, against before | +5.7 points | +4.8 to +6.8 |

The interval for mixed before personalising stays below zero: the loss is real. The other three stay above zero: those gains are
real.

</details>

## Public tests on messages and email

Besides FLORES sentences, the model was tested on two public collections of real writing.

- **Messages:** what people wrote to an assistant in [OpenAssistant oasst2](https://huggingface.co/datasets/OpenAssistant/oasst2)
  (its validation split, the "prompter" side). There are 779 messages in 14 languages, half of them English.
- **Email:** [Enron emails](https://huggingface.co/datasets/corbt/enron-emails). There are 700 emails, each from a different
  writer, in English.

Each suggestion was decoded as the app does it, with its allowed word sets, 12 words per message. Typing saved (version 3, and version 2 decoded the same way):

| Messages (OpenAssistant) | More | Balanced | Surer |
|---|---|---|---|
| Qwen3.5 alone (what the apps do here) | 43.2% | 40.0% | 35.9% |
| This model alone | 30.8% | **28.1%** | 24.8% |
| This model alone, version 2 | 29.8% | 27.2% | 24.2% |

| Emails (Enron) | More | Balanced | Surer |
|---|---|---|---|
| Qwen3.5 alone (what the apps do here) | 37.4% | 35.1% | 31.8% |
| This model alone | 30.6% | 28.3% | 25.6% |
| This model alone, version 2 | 30.4% | 28.1% | 25.0% |

At **Balanced**, on messages this model alone saves 0.9 points more than version 2 (+0.93, +0.44 to +1.53), and on email 0.2 more (+0.17, −0.04 to +0.64).

**Mixed.** With the per-language switch, the engine gives every language of these tests to Qwen3.5 alone, except Esperanto (3 of the 779 messages), so
what the apps save here is the Qwen3.5 row, for this version and version 2 alike (measured for version 2: identical). Mixed through the gate instead, in every language (a test of the model, not of the app),
messages: 39.9% for version 2 and 40.0% for version 3 at **Balanced**; emails: 35.8% and 35.4% (differences in the first table of this page).
The figures of version 2's release, with its earlier decoding, were 38.3%, 38.0% and 24.0% on messages and 33.1%, 33.0% and 23.4% on email, for Qwen3.5 alone, mixed and this model alone.

*What it means:* on everyday writing in English and the other large languages, Qwen3.5 is strong. Mixing in this model as
published adds nothing there (the measurements are above). That is why the engine's language switch uses Qwen3.5 alone for these languages until the model has
learned your own writing ([above](#what-personalising-adds)). This model's own gains are in the languages Qwen3.5 handles
poorly (the FLORES results), and on your writing once it is personalised.

At **More**, Qwen3.5 offers a suggestion at 80% of the moments one could appear in these messages, and at 71% in the emails.

*A caveat:* this model saw most of the OpenAssistant conversations in its pretraining (only about 1% were held out), so
its numbers on the messages flatter it, both versions alike (version 3's fifth stage read the training part of oasst2 and none of the test messages). Qwen3.5 may have seen both collections. Version 2's last stage read Enron emails by other
writers (the 700 writers of this test were kept out), so these emails are new to it, but their kind of writing is not.

## In Grayling, beside phone keyboards

Grayling runs this model on your computer, alone or mixed with Qwen3.5-0.8B-Base, and since
version 0.1.6 finishes words from a list of each language's common words too. The same 279 texts were typed key by key into Grayling and
into phone keyboards, each with its own way of adding spaces: 60 English messages that people typed to an assistant (OpenAssistant
oasst2) and 219 sentences of FLORES-200 devtest (59 in English, 160 in Spanish, German, French, Portuguese, Italian, Greek, Polish and
Turkish). Keys saved by the first suggestion, with Grayling at the apps' default (**More**, 20% right; measured with version 2 of this model, the one Grayling 0.1.8 downloads):

| | English messages | English sentences | 8 other languages |
|---|---|---|---|
| Grayling with this model and Qwen3.5-0.8B-Base | **43.4%** | **45.3%** | **35.0%** |
| Grayling with this model alone | 34.2% | 31.0% | 20.2% |
| Gboard (Android) | 35.0% | 28.3% | 26.9% |
| iPhone keyboard (QuickType) | 34.1% | 34.8% | 30.6% |

With both models, the one grey word saves more keys than either keyboard's first suggestion in every group (every 95% paired interval
above zero); the messages flatter it, since this model saw most of the OpenAssistant conversations in its pretraining (the FLORES-200
sentences were kept out). The keyboards also show a strip of three words. Counting a tap on any of the three, Gboard saves 43.6%, 37.9% and 36.6%:
level with Grayling on English messages, behind it on English sentences and a little ahead in the other languages; the iPhone keyboard
saves 46.5%, 47.4% and 39.1%, 2 to 4 points ahead in all three. This model alone trails both keyboards outside English. The method,
every program's numbers and their intervals are in Grayling's
[evals/report.md](../evals/report.md).

## Decoding, thresholds and the gate

**How the suggestions are decoded.** A suggestion is the rest of the word you are typing, found by walking the model's token
probabilities with the engine's own rules (its "allowed word sets": for instance, no token that is only whitespace where the tokenizer would not write one).
The tables of this page that say *decoded as the app does it* were made by
[`real_chances.py --app-allowed`](../training/scripts/real_chances.py), which follows those rules, for version 3 and for the version 2 numbers beside it.
That decoding is more careful than the one version 2's first tables were made with, so every figure here is a little higher than the same model's
in the older tables (version 2 alone on FLORES: 7.0% here, 5.7% in version 2's own table). Compare versions within one table.

**How sure before showing.** Each suggestion has a confidence, and the engine shows it only when it reaches a threshold θ. The apps'
settings **More**, **Balanced** and **Surer** ask for 20%, 40% and 50% of the shown suggestions to be right. (More aimed at 30% until
25 November 2026; the tables on this page are measured at 30%, 40% and 50%.) The engine
takes the confidence to be the word's whole probability, summed over the different ways of spelling it in tokens (`word_conf = "marg"`), which ranks
suggestions better than the probability along the decoded tokens alone: it saves 0.1 to 0.9 points more at the same share right on FLORES, and up to 1.4 points more on one person's chat (version 2's measurements). The thresholds are those of FLORES-200 devtest, as fitted on real decoding (193
languages that use spaces, 20 sentences each, 16 words: 3,860 sentences and 276,524 moments where a suggestion could appear), for each mode: `llm` is Qwen3.5-0.8B-Base alone, `slm` is this model alone,
`mix` is both under the per-language switch. The threshold at each setting is the one that saves most keys among those that reach the share asked for.

Thresholds of the whole-word confidence, **version 3** (Grayling's `calibration_marg`):

| Mode | 20% | 25% | 30% | 40% | 50% | 55% | 60% |
|---|---|---|---|---|---|---|---|
| mix (both models, the per-language switch) | 0.0826 | 0.1364 | 0.1998 | 0.3405 | 0.4875 | 0.5797 | 0.6877 |
| llm (Qwen3.5 alone) | 0.0915 | 0.1554 | 0.2314 | 0.3749 | 0.5478 | 0.6451 | 0.7618 |
| slm (this model alone) | 0.1117 | 0.1739 | 0.2410 | 0.3906 | 0.5441 | 0.6350 | 0.7504 |

The thresholds of the confidence along the decoded tokens, for the settings the release's `calibration.json` does not list (20%, 25%, 55% and 60%), **version 3**:

| Mode | 20% | 25% | 55% | 60% |
|---|---|---|---|---|
| mix (both models, the per-language switch) | 0.0798 | 0.1374 | 0.5963 | 0.6958 |
| llm (Qwen3.5 alone) | 0.0937 | 0.1550 | 0.6674 | 0.8004 |
| slm (this model alone) | 0.1135 | 0.1742 | 0.6533 | 0.7938 |

`calibration.json` of the release lists 30%, 40% and 50% of that confidence:

| Mode | 30% | 40% | 50% |
|---|---|---|---|
| mix (both models, the per-language switch) | 0.2078 | 0.3390 | 0.5010 |
| llm (Qwen3.5 alone) | 0.2303 | 0.3808 | 0.5684 |
| slm (this model alone) | 0.2485 | 0.3773 | 0.5545 |

The Qwen3.5 rows (`llm`) are the same for every version, since Qwen3.5 is the same: refitting them for version 3 gave the same numbers as for version 2 (a check of
the procedure). The `mix` and `slm` rows moved a little with the new weights and the refit gate and switch.

**Do they hit their targets?** Thresholds fitted on one half of the sentences were read on the other half, both ways round. Halves by sentence (every other
sentence of each language): the share of shown suggestions that are right was within 0.1 below and 0.6 above the aim at every setting from 20% to 60%, for all three modes and both confidences. Halves by
language (every other language, the stricter test): within 0.7 points of the aim everywhere except the small model alone at 55% and 60% (54.4% to 54.8% and 58.4% to 59.0%; few suggestions are
that sure, 3 to 6% of the moments). On other kinds of text the same threshold gives a different share right (see the limits).

**The gate and the switch.** The gate (`gate.json`) is a logistic rule over seven features of the two models' guesses at a step (their entropy and top
probability, how often the small model's token is unknown to it, the position in the word, whether a word starts); it gives the weight λ of the small model in
`(1 − λ) · Qwen3.5 + λ · this model`. The switch (`switch.json`) says per language whether to mix at all, from the more accurate of the two on FLORES-200 dev (15 sentences
per language). Version 3's fit: the gate lowers the loss on FLORES dev from −3.0536 (the best single weight, 0.5) to −3.0086 nats per token (Qwen3.5 alone: −3.4438); the
switch mixes in 105 of 204 languages. Both are fitted on FLORES dev, and every number above is on devtest.

## How it was trained

In short: public web text in about 200 languages (49.4 billion tokens in 202 languages, with any document containing a
FLORES-200 sentence removed first), three training stages on GPUs, extra weight on the languages Qwen3.5-0.8B is weakest in,
a **per-language switch** (mix with Qwen3.5 or use Qwen3.5 alone) and a small learned **gate** (how much to trust each
model at a step), then, for version 2, a fourth stage on text that people typed, and for version 3 a fifth on text with what comes before it. Only public datasets were used. The full recipe is in
[`training`](../training).

<details>
<summary>Training details</summary>

- **Data.** Public web text in about 200 languages, mostly [FineWeb-2](https://huggingface.co/datasets/HuggingFaceFW/fineweb-2)
  and [FineWeb-Edu](https://huggingface.co/datasets/HuggingFaceFW/fineweb-edu), plus a little Wikipedia and MADLAD-400 for
  languages with little web text, and some conversations (oasst2, Aya). That is a corpus of 49.4 billion tokens in 202
  languages. Any document containing a FLORES-200 sentence was removed first. Only public datasets were used.
- **Three stages.** About 2 billion tokens, then 7.5 billion, then 10 billion, each starting from the one before, on GPUs
  (RTX 4090s for the first two, A100s for the last).
- **More text for the weakest languages.** The last stage gives 70% of its text to the 141 languages where Qwen3.5-0.8B is
  weakest (some are read up to 10 times), 27% to the other languages and 3% to chats. Reading the whole corpus once gave a
  model that was better on average but worse exactly where Qwen3.5 needs help, because the small languages got a tenth of
  their share.
- **Typed text (version 2).** A fourth stage of 1 billion tokens, on one A100 for about 2 hours: two thirds the third stage's
  mix of web text, 30% messages that people typed to an assistant
  ([WildChat-1M](https://huggingface.co/datasets/allenai/WildChat-1M), in 68 languages, half English: what the person typed is
  learned, and the assistant's message before it is only context), and 4% email (Enron email by writers other than the 700
  of the public email test, and Sinabis, synthetic business email in English, German, French and Italian). Any text holding a
  FLORES-200 sentence or a public test message was dropped first. A control run of the same length on the web-text mix
  alone gained nothing on messages, email or chat, so the gains come from the typed text.
- **Longer inputs (version 3).** A fifth stage of 1 billion tokens, on one GPU for about 1.7 hours, in steps of 262,144 tokens at a learning rate of 4e-5 falling to 4e-6: 30% chat messages that
  answer a previous message, with that message in front and the loss on the typed words only (1.19 million sequences, 147.6 million tokens, in 195 languages, from
  [OpenAssistant oasst2](https://huggingface.co/datasets/OpenAssistant/oasst2) (train split),
  [Aya](https://huggingface.co/datasets/CohereLabs/aya_dataset), [WildChat-1M](https://huggingface.co/datasets/allenai/WildChat-1M),
  [Chatbot Arena](https://huggingface.co/datasets/lmarena-ai/arena-human-preference-140k) and
  [Anthropic hh-rlhf](https://huggingface.co/datasets/Anthropic/hh-rlhf) (helpful, train split)); 20% passages of the web corpus with the 100 words before them as context (797,000
  sequences, 284 million tokens); 45% 768-token pieces of the web corpus, so that nothing is forgotten; 5% typed email. The inputs are built exactly as the app builds them (checked on 403 examples against
  the engine's code, with no difference). Any text holding a FLORES-200 sentence or a public test message was dropped first. A first attempt, in steps four times smaller, moved the weights off
  version 2's optimum and lost on every test: the step size was the cause, not the data.
- **The language switch.** After training version 1, each language got a setting in `switch.json`: *mix* with Qwen3.5 (104 of 204
  languages) or use Qwen3.5 *alone*, whichever was more accurate on FLORES-200's dev half. Version 3 fits it again on its weights: 105 of 204 languages mix, and 17 languages changed.
- **The gate.** A tiny learned rule (`gate.json`) decides, at every step, how much to trust each model:
  `(1 − λ) · Qwen3.5 + λ · this model`. Version 2 kept version 1's switch and gate: fitting them again on typed text did
  not help. Version 3 fits them again on its weights (FLORES-200 dev), which saves 0.2 points more on FLORES than keeping them.
- **Personalising (in the apps).** Grayling can keep training a private copy on your own writing, on your computer, replaying
  `replay/` so that it does not forget the other languages. The copy never leaves your computer.

</details>

<details>
<summary>Files</summary>

| File | What it is for |
|---|---|
| `model.safetensors` | the weights (float32, 195 MB) |
| `config.json` | the model's shape and settings; its `format` is `hydor-suggest/1` |
| `tokenizer.json` | Qwen3.5's tokenizer, unchanged: it cuts text into tokens |
| `gate.json` | the mixing rule (how much to trust each model at a step) |
| `switch.json` | for each language, whether to mix with Qwen3.5 or use Qwen3.5 alone |
| `lid.json`, `lid.bin` | the language guess: for each language, its 20,000 most used tokens and how likely each is (23 MB) |
| `words.bin` | the commonest words of each language and how often they are used (23 MB): Grayling finishes words from it as well, and it is fetched with the model. Not read by the model itself |
| `calibration.json` | for each mode (`mix`, `llm`, `slm`), the confidence needed to get 30%, 40% or 50% right. The engine adds the thresholds for the other settings: see *Decoding, thresholds and the gate* |
| `replay/replay.u32`, `replay/index.json` | 20 million tokens of public text (80 MB), mixed in when personalising. Not needed to get suggestions |
| `LICENSE`, `LICENSE.Apache-2.0`, `NOTICE` | the licences and notices |
| `README.md`, `manifest.json` | the model card, and every file's size and SHA-256 |

</details>

## Limitations

- **It is small, and works best beside a larger model.** Alone it saves 7.3% of keystrokes where Qwen3.5 saves 9.0% (at 40%
  right, on FLORES). The gain comes from mixing, and from personalising on your own text (see *What personalising adds*).
- **Tested on FLORES-200 sentences**, public collections of messages, email and chat, and one person's chat messages, not on
  a wide range of chat or documents.
  `calibration.json` comes from FLORES, so on other text the same threshold gives a different share of right suggestions.
- **Low-resource languages.** For about a third of the languages there is little public text (some under 1 million tokens),
  and accuracy is low even with this model (8.6% in the weakest 57, version 2's measurement). The switch mixes in 105 of 204 languages and uses
  Qwen3.5 alone in the rest.
- **Some languages cannot be guessed reliably.** No guess profile exists for: Dari, Jordanian (South Levantine) Arabic,
  Ta'izzi-Adeni Arabic, Minangkabau (Arabic script) and Central Kanuri (Arabic script) (no text at all); Acehnese (Arabic
  script), Kashmiri (Devanagari), Chokwe and Tamasheq (Tifinagh) (under 100,000 tokens). Traditional Chinese shares the
  Simplified Chinese profile (`zho_Hans`) and Akan shares Twi's (`twi_Latn`). Their text is guessed as a close language, or not
  confidently, and the engine then uses that language's setting or mixes.
- **Code, paths and URLs** can be guessed as a rare Latin-script language with high confidence. Use the language guess on
  text only: a check that letters are at least 80% of the non-space characters removed all of these in tests.
- **Web text carries the web's biases**, and offensive or private text may appear in suggestions (versions 2 and 3 also learned
  from real people's messages and email). Nothing is filtered beyond
  what the sources do. Suggestions are one word, shown to the person typing, who decides whether to take it.
- English and the larger languages are covered best. A model this size makes plain mistakes: wrong agreement, rare words,
  names.

## Licence and notices

Copyright 2026 Chris Samarinas and the Hydor contributors.

The model (its weights, `config.json`, `gate.json`, `switch.json`, `calibration.json`, `lid.json` and `lid.bin`) is licensed
under the GNU Affero General Public License, version 3 only (AGPL-3.0-only), as Grayling and Hydor are: see `LICENSE` and `NOTICE`. The
tokenizer and the replay text keep their own licences (below).

- The tokenizer, `tokenizer.json`, is Qwen3.5's, from [`Qwen/Qwen3.5-0.8B-Base`](https://huggingface.co/Qwen/Qwen3.5-0.8B-Base)
  at commit `dc7cdfe2ee4154fa7e30f5b51ca41bfa40174e68`, unmodified (SHA-256
  `fe000e3ed39ed12b8d2481d527d44f93c65d37e87645d2dcc80d1bf9d50d2927`). Copyright 2026 Alibaba Cloud. Licensed under the
  Apache License, Version 2.0, a copy of which is in `LICENSE.Apache-2.0`.

<details>
<summary>The training text and its licences (datasets)</summary>

- The training text, and its licences:

  | Source | Used for | Licence |
  |---|---|---|
  | [FineWeb-2](https://huggingface.co/datasets/HuggingFaceFW/fineweb-2), one configuration per language | web text | ODC-By 1.0 (and the Common Crawl terms of use) |
  | [FineWeb-Edu](https://huggingface.co/datasets/HuggingFaceFW/fineweb-edu) (`sample-10BT`) | English web text | ODC-By 1.0 |
  | [OpenAssistant oasst2](https://huggingface.co/datasets/OpenAssistant/oasst2) | conversations, all languages | Apache-2.0 |
  | [CohereLabs/aya_dataset](https://huggingface.co/datasets/CohereLabs/aya_dataset) | prompt and answer pairs, 70 languages | Apache-2.0 |
  | [Wikipedia](https://huggingface.co/datasets/wikimedia/wikipedia) (20231101 dumps), 0.75% of the corpus | top-up for languages with little web text | CC BY-SA 3.0 and GFDL |
  | [MADLAD-400](https://huggingface.co/datasets/allenai/MADLAD-400) (clean), 0.5% of the corpus | top-up for languages with little web text | ODC-By 1.0 |
  | [WildChat-1M](https://huggingface.co/datasets/allenai/WildChat-1M) | messages people typed to an assistant (versions 2 and 3) | ODC-By 1.0 |
  | [Chatbot Arena](https://huggingface.co/datasets/lmarena-ai/arena-human-preference-140k) (arena-human-preference-140k) | messages with the model's answer before them (version 3) | CC BY 4.0 |
  | [Anthropic hh-rlhf](https://huggingface.co/datasets/Anthropic/hh-rlhf) (helpful, train split) | messages with the assistant's turn before them (version 3) | MIT |
  | [Enron emails](https://huggingface.co/datasets/corbt/enron-emails) | email (version 2), not by the writers of the public test | no licence stated: mail the US Federal Energy Regulatory Commission made public |
  | [Sinabis synthetic emails](https://huggingface.co/datasets/sinabis-group/sinabis-100k-synthetic-emails) | email in four languages (version 2) | CC BY 4.0 (written by language models) |

- FineWeb-2 and FineWeb-Edu: © Hugging Face, ODC-By 1.0; MADLAD-400: © Google, ODC-By 1.0; the data they hold comes from
  Common Crawl and is subject to its terms of use. Wikipedia: text by its contributors, CC BY-SA 3.0 and GFDL. OpenAssistant
  oasst2 and Aya: Apache-2.0. WildChat-1M: Allen Institute for AI, ODC-By 1.0 (Zhao et al., *WildChat: 1M ChatGPT Interaction
  Logs in the Wild*, ICLR 2024). Chatbot Arena human preference data: LMArena, CC BY 4.0. Anthropic hh-rlhf (Bai et al., 2022): MIT. Sinabis Oil synthetic emails: sinabis-group, CC BY 4.0.
- The replay files (`replay/`) hold text from FineWeb-2 and FineWeb-Edu (ODC-By 1.0, with the Common Crawl terms of use) and
  from OpenAssistant oasst2 and Aya (Apache-2.0), under those licences. None of the Wikipedia or MADLAD-400 text is in them.
  The language guess's statistics (token counts) were counted over the whole pretraining text, including its Wikipedia and
  MADLAD-400 top-ups.
- FLORES-200 (Meta, CC BY-SA 4.0) is used to evaluate and to fit the gate, the switch and the thresholds. None of its
  sentences is in the training text.

</details>
