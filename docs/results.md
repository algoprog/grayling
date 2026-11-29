# Results

## Typing saved

The share of the keys you would press that suggestions press for you, when taking one costs one Tab, decoded exactly as the program
does it, at 40% of shown suggestions right (**Balanced**):

| Test | Qwen3.5-0.8B alone | Grayling: both models | Small model alone |
|---|---|---|---|
| FLORES-200 devtest, 193 languages with spaces, 20 sentences each | 9.0% | **10.3%** | 5.7% |
| Email (Enron) | 33.1% | 33.0% | 23.4% |
| Messages to an assistant (OpenAssistant) | 38.3% | 38.0% | 24.0% |
| One person's chat messages (673), after learning from earlier ones | 30.5% | **31.3%** | 21.8% |

The last row is one person's messages, mostly to coding agents. FLORES is translated news and wiki text. In the 57 languages where
Qwen3.5 is weakest the mix guesses the next token right 8.6% of the time against 6.6%. The whole-word confidence that this engine uses
by default adds about half a point of typing saved on the chat test at 40% right (finding of 27 November 2026). More, with the
confidence intervals, is on [the model's card](https://huggingface.co/algoprog/hydor-suggest-49m).

## Inside a text

2,629 places inside chat messages with one to six words taken out: the first guess was right 49.8% of the time, against 46.9% from the
text before the cursor alone.

## Words typed wrong

7,703 words the fit never saw. Of 1,558 corrections people committed on GitHub, 60% get the right word and 5.5% a wrong one (92% of the
fixes shown are right). Of 692 made-up slips in 20 languages, 64% and 9% (English 85% right, French 80%, German 75%, Greek 57%, Finnish
46%, Swahili 17%). Of 5,453 right words, 11 were marked, and 9 of those were mistakes people had left in. Real words used wrongly (*form*
for *from*) are often missed.

## The same answers as the Python engine

The engine is a port; it is held to the one it was ported from. 991 requests in 40 languages with the real models, in four setups (small
model alone and both models, two ways of measuring confidence): no answer differs, in any field. On tiny random models, 2,680 answers: none.

## Speed and memory

On an AMD Threadripper PRO 9955WX that was busy with other work, 2 threads, the 991 requests above (median / 90th percentile):

| | This engine | The Python engine |
|---|---|---|
| Small model alone | 28.7 / 64.3 ms | 35.1 / 80.2 ms |
| With Qwen3.5-0.8B (8-bit, llama.cpp on the processor) | 171 / 331 ms | 195 / 346 ms |
| Loading the small model | under 1 ms | 130 ms |
| Memory, models loaded | 146 MB of its own + 191 MB mapped from the file | about 600 MB |
| Memory, models unloaded | 35 MB | the process ends |

Most of the time with both models is llama.cpp's: a suggestion takes about five steps of 27 ms. A graphics chip is used on a Mac.
