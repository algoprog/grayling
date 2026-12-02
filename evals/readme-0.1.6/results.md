# Numbers for the README, 0.1.6

Made on 1 and 2 December 2026 with `grayling 0.1.6` (release build of `main`), CPU only (`CUDA_VISIBLE_DEVICES` empty), `nice -n 10`, on an AMD Threadripper PRO 9955WX (16 cores, 32 threads) shared with other jobs. How each number was made is in `evals/bench_host.py`, `evals/run_grayling.py` and `evals/score_public.py`; the records are in this folder. Load average seen is given for each.

## Latency (the host at the app's settings)

Settings: personal model off, threads left at the host's default (0: **2** for the small model, **4** for llama-server on this computer: the smaller of 4 and half the cores), the language model `auto` at its 8-bit size (`Qwen3.5-0.8B-Base-Q8_0`, 4 threads), precision 0.2 (More), the word list on. 152 texts of the comparison (60 English messages, 60 English sentences, 4 sentences of each of the 8 other languages) typed key by key through the host's HTTP API, one request per key, 15,521 requests. Milliseconds of the engine's own time per request (`ms.total`); the client's wall time through HTTP is 1 to 2 ms more. Both-models rows count the answers the language model gave (`mix` or `llm`); the rest were answered by the small model alone after llama-server did not answer within 2 s (the host then leaves it alone for 30 s; the load was 15 to 31), and are counted in the last column.

| setup | load seen | keys | n | median | mean | p90 | p99 | answered by the small model after a language-model timeout |
|---|---|---|---:|---:|---:|---:|---:|---:|
| small model alone, default threads (2) | 13 to 25 | all keys | 15521 | 21.8 | 31.0 | 68.6 | 155.3 |  |
|  |  | word start (0 letters) | 2881 | 24.9 | 27.0 | 41.6 | 65.9 |  |
|  |  | 1 letter | 2633 | 17.8 | 19.4 | 35.0 | 69.5 |  |
|  |  | 2+ letters | 10007 | 22.2 | 35.2 | 84.6 | 167.2 |  |
| small model alone, 4 threads | 13 to 19 | all keys | 15521 | 14.7 | 20.4 | 44.8 | 91.4 |  |
|  |  | word start (0 letters) | 2881 | 16.2 | 17.1 | 25.0 | 40.1 |  |
|  |  | 1 letter | 2633 | 12.0 | 12.7 | 21.8 | 42.2 |  |
|  |  | 2+ letters | 10007 | 15.8 | 23.4 | 53.6 | 97.3 |  |
| both models, default threads (2 + 4) | 15 to 31 | all keys | 14595 | 54.2 | 93.4 | 233.0 | 668.3 | 926 of 15521 |
|  |  | word start (0 letters) | 2696 | 83.0 | 93.5 | 185.8 | 292.7 |  |
|  |  | 1 letter | 2478 | 92.6 | 89.3 | 168.9 | 343.5 |  |
|  |  | 2+ letters | 9421 | 12.1 | 94.4 | 289.0 | 745.4 |  |
| both models, threads 4 (4 + 4) | 11 to 24 | all keys | 15520 | 44.3 | 74.6 | 187.4 | 499.1 | 1 of 15521 |
|  |  | word start (0 letters) | 2881 | 66.8 | 75.0 | 148.8 | 236.0 |  |
|  |  | 1 letter | 2633 | 75.6 | 71.9 | 137.5 | 263.3 |  |
|  |  | 2+ letters | 10006 | 10.6 | 75.3 | 233.7 | 553.1 |  |

## The first suggestion after the models were let go (cold)

The host lets go of its models after idle time; here the waiting times were made short (`GRAYLING_TEST_TIMINGS` worker_idle 4 s, llama_idle 4 s) so that the same path could be run three times. Time from the request to the first answer (the small model answers while llama-server starts), and to the first answer that has the language model in it. Default threads. Load seen 20 to 21.

| setup | run | first answer (ms) | first answer with the language model (ms) |
|---|---|---:|---:|
| small model alone | 1 | 1155 |  |
|  | 2 | 1212 |  |
|  | 3 | 957 |  |
| both models | 1 | 1036 | 1658 |
|  | 2 | 1389 | none in 120 s |
|  | 3 | 1014 | 2616 |

## Memory

`/proc/<pid>/status` of the engine host (`grayling serve`) and of llama-server: `RssAnon` is the process's own memory, `RssFile` what is mapped from the model files (the system can take it back when it needs the room; this is the split `grayling status` and docs/results.md use). After 30 texts typed (every second key). Default threads. Unloaded: after the host let go of its models (idle time made 6 s). Load seen 20 to 22.

| | own (MB) | mapped (MB) |
|---|---:|---:|
| host, small model alone, models loaded (word list loaded) | 221 | 196 |
| host, small model alone, second measurement, in the 4-bit run | 193 | 196 |
| host, both models loaded | 202 | 196 |
| llama-server, 8-bit (`Qwen3.5-0.8B-Base-Q8_0`) | 370 | 782 |
| llama-server, 4-bit (`Qwen3.5-0.8B-Base-Q4_0`) | 678 | 545 |
| host, models let go | 25 | 10 |

## Typing saved

Run by `evals/run_grayling.py` (the real `grayling 0.1.6` through its HTTP API, `--threads 4`, learning off, the word list on, 8-bit language model) and scored by `evals/score_public.py` with `evals/score.py`'s own functions: the Tab key as the app handles it, **with the space after Tab** (as it works), at **More (0.2)** and **Balanced (0.4)**. 95% intervals from 10,000 bootstrap draws over the texts (seed 0). `pooled` is keys saved over all characters; `mean of languages` the mean of each language's own value (interval from resampling the texts of each language).

**FLORES-200 devtest, 193 languages written with spaces, 5 sentences each, the first 16 words (965 texts, 92,480 characters): the small model alone**

| system | precision | pooled | mean of languages | right@1 | shown |
|---|---|---:|---:|---:|---:|
| small model alone | More 0.2 | 10.7% [10.2, 11.3] | 10.6% [10.3, 10.9] | 23.7% | 29.9% |
| small model alone | Balanced 0.4 | 5.3% [4.9, 5.6] | 5.3% [5.0, 5.5] | 52.2% | 8.0% |

Plans of the records: {"grayling-small": {"slm": 92480}}.

**FLORES-200 devtest, the same texts for the fixed half of the languages (every second language of the sorted list, 97 languages, 485 texts, 45,672 characters): both models and the small model**

| system | precision | pooled | mean of languages | right@1 | shown |
|---|---|---:|---:|---:|---:|
| small model alone | More 0.2 | 10.5% [9.7, 11.3] | 10.3% [9.8, 10.8] | 23.2% | 30.1% |
| small model alone | Balanced 0.4 | 5.1% [4.6, 5.7] | 5.1% [4.7, 5.4] | 51.3% | 8.1% |
| both models | More 0.2 | 13.4% [12.4, 14.4] | 13.2% [12.6, 13.7] | 21.9% | 35.3% |
| both models | Balanced 0.4 | 7.5% [6.7, 8.3] | 7.4% [7.0, 7.8] | 45.6% | 10.7% |
| paired difference, both models minus small | More 0.2 | +2.9 points [+2.3, +3.5] | | | |
| paired difference, both models minus small | Balanced 0.4 | +2.4 points [+1.8, +2.9] | | | |

Plans of the records: {"grayling-small": {"slm": 92480}, "grayling": {"mix": 33579, "slm": 1822, "llm": 10271}}.

**Enron email, 200 of the 700 test emails of the model card, the first 12 words (13,277 characters)**

| system | precision | pooled | mean of languages | right@1 | shown |
|---|---|---:|---:|---:|---:|
| small model alone | More 0.2 | 32.5% [30.8, 34.1] | 32.5% [30.8, 34.1] | 29.9% | 58.3% |
| small model alone | Balanced 0.4 | 24.2% [22.7, 25.8] | 24.2% [22.7, 25.8] | 59.1% | 22.1% |
| both models | More 0.2 | 34.9% [33.4, 36.5] | 34.9% [33.4, 36.5] | 25.9% | 70.5% |
| both models | Balanced 0.4 | 28.4% [26.9, 29.9] | 28.4% [26.9, 29.9] | 49.0% | 30.6% |
| paired difference, both models minus small | More 0.2 | +2.5 points [+1.4, +3.6] | | | |
| paired difference, both models minus small | Balanced 0.4 | +4.2 points [+3.2, +5.2] | | | |

Plans of the records: {"grayling-small": {"slm": 13277}, "grayling": {"mix": 7982, "llm": 5290, "slm": 5}}.

