# Results

## Beside phone keyboards

The same 279 texts, typed key by key into each program, each with its own way of adding spaces: 60 English messages that people typed
to an assistant, and 219 sentences of FLORES-200 (59 in English, 160 in Spanish, German, French, Portuguese, Italian, Greek, Polish and
Turkish). Keys saved by the first suggestion, with Grayling at its default (**More**):

| | English messages | English sentences | 8 other languages |
|---|---|---|---|
| **Grayling** (small model and Qwen3.5-0.8B) | **43.4%** | **45.3%** | **35.0%** |
| Grayling, small model alone | 34.2% | 31.0% | 20.2% |
| iPhone keyboard (QuickType) | 34.1% | 34.8% | 30.6% |
| macOS text candidates | 35.0% | 34.2% | 3.6% |
| Gboard (Android) | 35.0% | 28.3% | 26.9% |
| macOS word completions | 25.0% | 25.0% | 3.4% |
| Windows text suggestions, physical keyboard (read from screenshots, English only) | 31.9% | 25.3% | |
| Windows touch-keyboard predictions (its API) | 26.1% | 19.5% | 15.0% |
| iPhone inline predictions (grey text) | 14.1% | 16.4% | |
| Microsoft Edge text prediction (grey text) | 10.5% | 9.7% | 0.1% |

- With both models, Grayling's one grey word saves more keys than any other program's first suggestion in every group, and against
  both phone keyboards every 95% paired interval is above zero.
- The messages flatter it: its small model read most of the OpenAssistant conversations while it was trained (the FLORES-200
  sentences were kept out).
- Phone keyboards also show a strip of three words. Counting a tap on any of the three, Gboard saves 43.6%, 37.9% and 36.6%: level
  with Grayling on English messages, behind it on English sentences and a little ahead in the other languages. The iPhone keyboard saves
  46.5%, 47.4% and 39.1%, 2 to 4 points ahead in all three.
- The small model alone trails both keyboards outside English.

Every program's numbers with their intervals (also macOS, Windows and Edge, other Android keyboards and Linux input methods), and how
each was driven: [evals/report.md](../evals/report.md).

## Typing saved

### Grayling as it works

`grayling 0.1.6` through its HTTP API (`evals/run_grayling.py`): texts typed key by key, learning off, the word list on, the language
model at 8 bits, and the Tab key scored as the app takes it, with the space it adds (`evals/score_public.py`). In brackets, 95%
intervals from 10,000 bootstrap draws over the texts.

| Test | Precision | Both models | Small model alone |
|---|---|---|---|
| FLORES-200 devtest, 193 languages with spaces, 5 sentences each, first 16 words | More (default) | | 10.7% [10.2, 11.3] |
| | Balanced | | 5.3% [4.9, 5.6] |
| The same, every second language (97) | More (default) | **13.4%** [12.4, 14.4] | 10.5% [9.7, 11.3] |
| | Balanced | 7.5% [6.7, 8.3] | 5.1% [4.6, 5.7] |
| Email (Enron), 200 of the model card's 700 test emails, first 12 words | More (default) | **34.9%** [33.4, 36.5] | 32.5% [30.8, 34.1] |
| | Balanced | 28.4% [26.9, 29.9] | 24.2% [22.7, 25.8] |

The language model adds to the small one in every row, paired on the same texts: on FLORES +2.9 points [+2.3, +3.5] at More and +2.4
[+1.8, +2.9] at Balanced, on email +2.5 [+1.4, +3.6] and +4.2 [+3.2, +5.2]. Grayling beside phone keyboards and the suggestions of
other programs, on longer texts: [evals/report.md](../evals/report.md). The records, and how each number was made:
[evals/readme-0.1.6](../evals/readme-0.1.6/results.md).

### The models' own test

From the models' training: the research scorer, decoded as the engine does it, on whole texts (20 FLORES sentences per language), at a
threshold set on each test so that 40% of the suggestions shown are right. The app's thresholds are set once, on other texts; on the
texts above they turned out stricter (at Balanced, 46% to 59% of the words shown were right), so the app shows fewer words there and
saves fewer keys. The two tables do not compare.

| Test | Qwen3.5-0.8B alone | Grayling: both models | Small model alone |
|---|---|---|---|
| FLORES-200 devtest, 193 languages with spaces, 20 sentences each | 9.0% | **10.3%** | 5.7% |
| Email (Enron) | 33.1% | 33.0% | 23.4% |
| Messages to an assistant (OpenAssistant) | 38.3% | 38.0% | 24.0% |
| One person's chat messages (673), after learning from earlier ones | 30.5% | **31.3%** | 21.8% |

The last row is one person's messages, mostly to coding agents. FLORES is translated news and wiki text. In the 57 languages where
Qwen3.5 is weakest the mix guesses the next token right 8.6% of the time against 6.6%. The whole-word confidence that this engine uses
by default adds about half a point of typing saved on the chat test at 40% right (finding of 27 November 2026). More, with the
confidence intervals, is in [docs/model.md](model.md).

### After learning from the person

One person's chat messages to AI agents (99.9% English), split by time: the model learned from the 3,994 messages written up to
10 November 2026, the way the apps learn now (each message with the text it answered as its prefix, the typed text weighted 4× and
that text 1×, public text replayed beside them), and was tested on 500 pieces of 100 words (a fixed sample) from 17 November to
1 December. Both models, with the last 100 words of the message being answered given at suggestion time, as the apps give it. Keys
saved, at the best threshold with at least 20% / 50% of the words shown right, 95% paired intervals from 2,000 bootstrap draws
over the pieces:

| Model | At least 20% right | At least 50% right |
|---|---|---|
| grayling-49m as published | 28.2% [26.6, 29.8] | 21.0% [19.0, 22.9] |
| Learned from the typed text, with what it answered | **32.2%** [30.7, 33.7] | **25.0%** [23.1, 26.9] |
| Difference | **+3.9** [+3.3, +4.7] | **+4.0** [+3.1, +5.0] |

Learning without the answered text as prefix gains less (+2.6 [+2.0, +3.2] and +2.8 [+2.1, +3.7]); learning from the typed text
alone, with no context at suggestion time, saves 27.3% and 19.0%. The trainer the engine host runs gives the same result (32.0% and
25.0%). Measured with version 2 of grayling-49m; version 3 saves the same after learning (−0.01 points mixed, −0.59 to +0.50).
Learning costs general text little where the apps use it: FLORES-200 English with both models, −0.7 to −0.2 points (every interval
includes zero). The small model alone loses much on languages the person does not write, which is why the apps use the person's
model only for languages with at least 2,000 of their tokens. More in [docs/model.md](model.md#what-personalising-adds).

## Inside a text

2,629 places inside chat messages with one to six words taken out: the first guess was right 49.8% of the time, against 46.9% from the
text before the cursor alone.

## Words typed wrong

7,703 words the fit never saw. Of 1,558 corrections people committed on GitHub, 60% get the right word and 5.5% a wrong one (92% of the
fixes shown are right). Of 692 made-up slips in 20 languages, 64% and 9% (English 85% right, French 80%, German 75%, Greek 57%, Finnish
46%, Swahili 17%). Of 5,453 right words, 15 were marked with both models (11 with the small model's version 2), and 10 of those were mistakes people had left in. Real words used wrongly (*form*
for *from*) are often missed.

The list of common misspellings grew from 1,547 to 4,950 words (Wikipedia's list and shorter ones such as *teh*, without words of the other
languages). On the same held-out words: GitHub corrections fixed 59.8 -> 60.4% with both models [+0.3, +1.1 points] and 47.8 -> 48.7% with
the small model alone [+0.5, +1.4]; wrong words 5.46 -> 5.52% [0.0, +0.2] and 3.53 -> 3.53%; the made-up slips and the right words
marked unchanged (15 and 10, none new).

## The same answers as the Python engine

The engine is a port; it is held to the one it was ported from. 991 requests in 40 languages with the real models, in four setups (small
model alone and both models, two ways of measuring confidence): no answer differs, in any field. On tiny random models, 2,680 answers: none.

## Speed and memory

### On GitHub's computers

The small model alone at the app's default settings, the 152 texts of the comparison typed key by key, two runs on each of GitHub's
own virtual machines (`.github/workflows/bench.yml`, records in [evals/runners-0.1.8](../evals/runners-0.1.8/results.md)). Milliseconds
of the engine's own time per key, median / 90th percentile; the x64 machines got a different processor in each run, so their numbers
are a range:

| Computer | Small model alone | With Qwen3.5-0.8B | Memory, small model alone |
|---|---|---|---|
| macOS, Apple M1, 3 cores, 7 GB | 24 / 70 ms | not used below 8 GB | 70 MB physical footprint (Activity Monitor), 0.5 GB resident with the model's file |
| Windows, 4 cores, x64 | 20 to 24 / 66 to 74 ms | 72 to 95 / 299 to 383 ms | 0.3 GB working set |
| Windows, 4 cores, Arm (Cobalt 100) | 19 to 20 / 62 to 66 ms | 51 / 212 to 214 ms | 0.3 GB working set |
| Linux, 4 cores, x64 | 15 to 19 / 45 to 55 ms | 47 to 52 / 200 to 215 ms | 0.16 to 0.20 GB own, 0.2 GB mapped |
| Linux, 4 cores, Arm (Neoverse-N2) | 18 to 19 / 60 ms | 51 to 52 / 215 to 221 ms | 0.2 GB own, 0.2 GB mapped |

With both models `llama-server` adds 0.34 to 1.2 GB of its own, depending on the processor (llama.cpp keeps a second copy of the
weights on some), and maps 0.8 GB of the model's file. The first suggestion after the models were let go takes 0.6 to 1.3 s. When the
host lets go of its models it gives their memory back (6 to 46 MB on Linux and Windows, a 4 MB footprint on a Mac from 0.1.9).

### On a workstation

`grayling 0.1.6` at the app's settings (2 threads for the small model, 4 for llama-server, the language model at 8 bits, More, the word
list on), on an AMD Threadripper PRO 9955WX that was busy with other work (load 13 to 31 on 32 threads): the 152 texts of the comparison
typed key by key through the HTTP API, 15,521 requests. Milliseconds of the engine's own time per key, median / 90th / 99th percentile
(`evals/bench_host.py`):

| | All keys | Start of a word | After 1 letter | After 2 letters or more |
|---|---|---|---|---|
| Small model alone | 21.8 / 68.6 / 155 | 24.9 / 41.6 / 66 | 17.8 / 35.0 / 70 | 22.2 / 84.6 / 167 |
| …with 4 threads | 14.7 / 44.8 / 91 | 16.2 / 25.0 / 40 | 12.0 / 21.8 / 42 | 15.8 / 53.6 / 97 |
| With Qwen3.5-0.8B | 54.2 / 233 / 668 | 83.0 / 186 / 293 | 92.6 / 169 / 344 | 12.1 / 289 / 745 |
| …with 4 threads for the small model | 44.3 / 187 / 499 | 66.8 / 149 / 236 | 75.6 / 138 / 263 | 10.6 / 234 / 553 |

With both models most of the time is llama.cpp's, at the start of a word and after its first letter; from the second letter on, what
was worked out for the word is kept, and half the keys take about 12 ms. When llama-server does not answer within 2 seconds the small
model answers alone: on this busy computer that was 926 of the 15,521 keys at the default threads, and 1 with 4. A graphics chip is
used on a Mac.

The first suggestion after the models were let go takes about a second (957 to 1,212 ms in three runs), from the small model; the
first with the language model in it came 1.7 and 2.6 seconds after the request in two of three runs. In the third the engine was never
given the language model, which had come up while the small model loaded: fixed in 0.1.8.

Memory, from `/proc/<pid>/status`: the process's own (`RssAnon`) and what is mapped from the model files (`RssFile`, which the system
can take back when it needs the room):

| | Own | Mapped from the files |
|---|---|---|
| The engine, models loaded (the small model and the word list) | 193 to 221 MB | 196 MB |
| llama-server, Qwen3.5-0.8B at 8 bits | 370 MB | 782 MB |
| llama-server, Qwen3.5-0.8B at 4 bits | 678 MB | 545 MB |
| The engine, models let go | 25 MB | 10 MB |

Against the Python engine it was ported from (0.1.0, the 991 requests above, 2 threads): the small model took 28.7 / 64.3 ms against
35.1 / 80.2 ms, both models 171 / 331 ms against 195 / 346 ms, and loading the small model under 1 ms against 130 ms.
