# Speed and memory on GitHub's own computers, 0.1.8 branch, 2 December 2026

What a reader's computer does, as far as GitHub's runners stand for it: **macos-15** (Apple M1, 3 cores, 7 GB: the chip of a 2020 MacBook Air), **ubuntu-24.04** and **windows-2025** (4 cores, 16 GB, x86-64), **ubuntu-24.04-arm** and **windows-11-arm** (4 cores, 16 GB, aarch64). The same `evals/bench_host.py` as the workstation numbers of `evals/readme-0.1.6/results.md`, made to run on macOS and Windows too, started by hand through `.github/workflows/bench.yml`, twice (runs 46864811227 and 46864847081 of branch `agent/bench-runners`, commit `7137584`). The records are in `records/<run>/<runner>-<small|both>/`; `summarize.py all` writes this file from them (`summarize.py job FOLDER` writes one job's summary, which each job also kept as `summary.md`).

**What was measured.** The `grayling` program of the **newest published release, 0.1.7** (the plain command-line binary of each system from the GitHub release, `grayling-0.1.7-<target>`, not a build of the branch; the branch is 0.1.8, which is not released: what changed since, suggestions that use the text around the box and the engine being handed a language model that came up while it loaded, is not in these numbers, and the benchmark sends no text around the box). The models were set up by the host itself in a scratch data folder (downloaded in each job). The settings are the app's, all put explicitly: personal model off, **threads left at the host's default** (0: 2 for the small model; for llama-server the smaller of 4 and half the cores, which is 2 on these 4-core computers), precision 0.2 (More), the word list on. 152 texts of the comparison (60 English messages, 60 English sentences, 4 sentences of each of 8 other languages) typed key by key through the host's HTTP API, one request per key: 15,521 requests. The milliseconds are the engine's own time per request (`ms.total`); the client's wall time (Python `urllib`, localhost) is given beside it. CPU only (`CUDA_VISIBLE_DEVICES` empty). One job per runner and setup, so the small model alone and both models ran on different virtual machines.

**The small model alone** ran on every runner. **Both models** (Qwen3.5-0.8B-Base, 8-bit, through llama.cpp's `llama-server`, as the host sets it up) ran on the 16 GB runners. On the **7 GB Mac** the host's own setting `auto` keeps the language model off: it does so below 7,680 MB of memory, and the host says "This computer has 7.0 GB of memory; the language model needs at least 8 GB" (the job's `machine.json` has what it answered: plan `slm`). The app would not use the language model there either, so it was not run there.

**Reading the tables.** GitHub gives each job a virtual machine from whatever the pool has, so the same runner name had different processors in the two runs (see the table of computers); where the two runs differ, that is the first thing to look at. Nothing else of ours runs on a runner, so the load seen is Grayling's own; it is the one-minute load average (Windows has none, so n/a there; macOS showed 2 to 86 on 3 cores). Both-model rows count the answers the language model gave (`mix` or `llm`); one request in each run (1 of 15,521) was answered by the small model alone.

## The computers

What each job reported (`bench_host.py machine`; the processor of the both-models jobs, which are other virtual machines, from their own records). GitHub gives each job a virtual machine of whatever the pool has: the same runner name got different processors in the two runs.

| runner | run | job | processor | logical cores (physical) | memory (MB) | `auto` for the language model |
|---|---|---|---|---:|---:|---|
| ubuntu-24.04 (x86-64) | 1 | small | AMD EPYC 9V45 96-Core Processor | 4 (2) | 15984 | on (ready; answers `mix`) |
| | 1 | both | Intel(R) Xeon(R) 6975P-C | | | |
| ubuntu-24.04 (x86-64) | 2 | small | Intel(R) Xeon(R) 6975P-C | 4 (2) | 15702 | on (ready; answers `mix`) |
| | 2 | both | AMD EPYC 9V45 96-Core Processor | | | |
| ubuntu-24.04-arm (aarch64) | 1 | small | Neoverse-N2 | 4 (4) | 15941 | on (ready; answers `mix`) |
| | 1 | both | Neoverse-N2 | | | |
| ubuntu-24.04-arm (aarch64) | 2 | small | Neoverse-N2 | 4 (4) | 15941 | on (ready; answers `mix`) |
| | 2 | both | Neoverse-N2 | | | |
| windows-2025 (x86-64) | 1 | small | Intel(R) Xeon(R) Platinum 8370C CPU @ 2.80GHz | 4 (2) | 16379 | on (ready; answers `mix`) |
| | 1 | both | INTEL(R) XEON(R) PLATINUM 8573C | | | |
| windows-2025 (x86-64) | 2 | small | AMD EPYC 9V74 80-Core Processor | 4 (2) | 16379 | on (ready; answers `mix`) |
| | 2 | both | AMD EPYC 7763 64-Core Processor | | | |
| windows-11-arm (aarch64) | 1 | small | Cobalt 100 | 4 (4) | 16374 | on (ready; answers `mix`) |
| | 1 | both | Cobalt 100 | | | |
| windows-11-arm (aarch64) | 2 | small | Cobalt 100 | 4 (4) | 16374 | on (ready; answers `mix`) |
| | 2 | both | Cobalt 100 | | | |
| macos-15 (Apple M1) | 1 | small | Apple M1 (Virtual) | 3 (3) | 7168 | off: This computer has 7.0 GB of memory; the language model needs at least 8 GB |
| macos-15 (Apple M1) | 2 | small | Apple M1 (Virtual) | 3 (3) | 7168 | off: This computer has 7.0 GB of memory; the language model needs at least 8 GB |

## Latency per key, in short

Milliseconds of the engine's own time per request (`ms.total`), all keys; the other kinds of key are under each computer. Both models: the answers the language model gave (`mix` or `llm`); the host answered **1 of 15,521** with the small model alone after a language-model timeout in every run of every computer (the first request of the language model, which the host starts on demand).

| runner | setup | run | n | median | p90 | p99 | median, 2+ letters | median, word start |
|---|---|---|---:|---:|---:|---:|---:|---:|
| ubuntu-24.04 (x86-64) | small model alone | 1 | 15521 | 14.7 | 45.3 | 90.0 | 16.3 | 17.5 |
| ubuntu-24.04 (x86-64) | small model alone | 2 | 15521 | 19.3 | 55.0 | 110.1 | 19.4 | 21.3 |
| ubuntu-24.04 (x86-64) | both models | 1 | 15520 | 51.7 | 215.1 | 535.4 | 13.3 | 78.9 |
| ubuntu-24.04 (x86-64) | both models | 2 | 15520 | 46.9 | 199.6 | 551.9 | 10.8 | 73.7 |
| ubuntu-24.04-arm (aarch64) | small model alone | 1 | 15521 | 18.7 | 60.0 | 129.3 | 20.6 | 24.9 |
| ubuntu-24.04-arm (aarch64) | small model alone | 2 | 15521 | 18.3 | 59.5 | 128.5 | 20.3 | 24.8 |
| ubuntu-24.04-arm (aarch64) | both models | 1 | 15520 | 51.8 | 221.4 | 585.3 | 21.9 | 80.3 |
| ubuntu-24.04-arm (aarch64) | both models | 2 | 15520 | 50.8 | 215.1 | 574.0 | 21.6 | 77.2 |
| windows-2025 (x86-64) | small model alone | 1 | 15521 | 24.2 | 74.1 | 164.5 | 24.7 | 30.2 |
| windows-2025 (x86-64) | small model alone | 2 | 15521 | 20.4 | 66.2 | 150.0 | 20.8 | 28.0 |
| windows-2025 (x86-64) | both models | 1 | 15520 | 94.5 | 382.8 | 1025.5 | 19.0 | 147.7 |
| windows-2025 (x86-64) | both models | 2 | 15520 | 71.5 | 298.9 | 811.2 | 16.9 | 109.6 |
| windows-11-arm (aarch64) | small model alone | 1 | 15521 | 20.4 | 66.3 | 142.7 | 22.2 | 27.9 |
| windows-11-arm (aarch64) | small model alone | 2 | 15521 | 19.1 | 62.1 | 133.4 | 21.1 | 26.4 |
| windows-11-arm (aarch64) | both models | 1 | 15520 | 51.4 | 213.6 | 566.4 | 21.5 | 74.7 |
| windows-11-arm (aarch64) | both models | 2 | 15520 | 50.9 | 212.4 | 558.0 | 21.6 | 73.9 |
| macos-15 (Apple M1) | small model alone | 1 | 15521 | 24.4 | 71.3 | 152.0 | 25.0 | 27.6 |
| macos-15 (Apple M1) | small model alone | 2 | 15521 | 23.7 | 68.3 | 150.0 | 24.6 | 27.8 |

## ubuntu-24.04 (x86-64)

| setup | run | processor | load seen | keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| small model alone | 1 | AMD EPYC 9V45 96-Core Processor | 0.7 to 2.0 | all keys | 15521 | 14.7 | 20.7 | 45.3 | 90.0 | 15.8 | 46.4 |
|  |  |  |  | word start (0 letters) | 2881 | 17.5 | 17.4 | 23.8 | 42.3 | 18.5 | 24.8 |
|  |  |  |  | 1 letter | 2633 | 12.3 | 13.0 | 21.6 | 41.8 | 13.4 | 22.6 |
|  |  |  |  | 2+ letters | 10007 | 16.3 | 23.6 | 54.1 | 95.5 | 17.4 | 55.2 |
|  | 2 | Intel(R) Xeon(R) 6975P-C | 0.2 to 1.8 | all keys | 15521 | 19.3 | 25.1 | 55.0 | 110.1 | 20.3 | 56.1 |
|  |  |  |  | word start (0 letters) | 2881 | 21.3 | 22.1 | 30.9 | 51.1 | 22.2 | 32.0 |
|  |  |  |  | 1 letter | 2633 | 15.0 | 16.1 | 28.4 | 53.2 | 15.9 | 29.4 |
|  |  |  |  | 2+ letters | 10007 | 19.4 | 28.3 | 65.5 | 117.2 | 20.5 | 66.6 |
| both models | 1 | Intel(R) Xeon(R) 6975P-C | 0.8 to 1.9 | all keys | 15520 | 51.7 | 83.8 | 215.1 | 535.4 | 52.7 | 216.4 |
|  |  |  |  | word start (0 letters) | 2881 | 78.9 | 88.0 | 183.6 | 270.9 | 79.8 | 184.7 |
|  |  |  |  | 1 letter | 2633 | 96.4 | 86.4 | 161.6 | 315.6 | 97.4 | 162.7 |
|  |  |  |  | 2+ letters | 10006 | 13.3 | 81.9 | 249.1 | 570.7 | 14.1 | 250.2 |
|  | 2 | AMD EPYC 9V45 96-Core Processor | 0.8 to 2.2 | all keys | 15520 | 46.9 | 81.4 | 199.6 | 551.9 | 47.9 | 200.7 |
|  |  |  |  | word start (0 letters) | 2881 | 73.7 | 80.6 | 161.9 | 236.0 | 74.7 | 162.7 |
|  |  |  |  | 1 letter | 2633 | 82.3 | 76.8 | 142.9 | 277.8 | 83.4 | 143.9 |
|  |  |  |  | 2+ letters | 10006 | 10.8 | 82.8 | 260.2 | 612.9 | 11.7 | 261.3 |

## ubuntu-24.04-arm (aarch64)

| setup | run | processor | load seen | keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| small model alone | 1 | Neoverse-N2 | 0.8 to 1.9 | all keys | 15521 | 18.7 | 27.6 | 60.0 | 129.3 | 19.9 | 61.2 |
|  |  |  |  | word start (0 letters) | 2881 | 24.9 | 24.0 | 33.8 | 55.6 | 25.9 | 34.9 |
|  |  |  |  | 1 letter | 2633 | 17.5 | 17.3 | 27.4 | 57.2 | 18.6 | 28.6 |
|  |  |  |  | 2+ letters | 10007 | 20.6 | 31.4 | 73.2 | 138.0 | 21.7 | 74.4 |
|  | 2 | Neoverse-N2 | 0.6 to 1.9 | all keys | 15521 | 18.3 | 27.2 | 59.5 | 128.5 | 19.4 | 60.7 |
|  |  |  |  | word start (0 letters) | 2881 | 24.8 | 23.5 | 33.2 | 54.7 | 25.9 | 34.2 |
|  |  |  |  | 1 letter | 2633 | 17.2 | 17.0 | 26.3 | 54.9 | 18.3 | 27.5 |
|  |  |  |  | 2+ letters | 10007 | 20.3 | 30.9 | 72.2 | 137.0 | 21.4 | 73.5 |
| both models | 1 | Neoverse-N2 | 0.6 to 1.9 | all keys | 15520 | 51.8 | 88.2 | 221.4 | 585.3 | 53.2 | 222.8 |
|  |  |  |  | word start (0 letters) | 2881 | 80.3 | 89.2 | 181.5 | 266.7 | 81.7 | 182.8 |
|  |  |  |  | 1 letter | 2633 | 99.5 | 86.8 | 158.9 | 311.2 | 100.9 | 160.1 |
|  |  |  |  | 2+ letters | 10006 | 21.9 | 88.3 | 270.9 | 643.4 | 23.3 | 272.4 |
|  | 2 | Neoverse-N2 | 0.6 to 2.1 | all keys | 15520 | 50.8 | 86.1 | 215.1 | 574.0 | 51.9 | 216.3 |
|  |  |  |  | word start (0 letters) | 2881 | 77.2 | 86.6 | 174.2 | 260.5 | 78.3 | 175.4 |
|  |  |  |  | 1 letter | 2633 | 97.2 | 84.5 | 156.6 | 308.8 | 98.3 | 157.8 |
|  |  |  |  | 2+ letters | 10006 | 21.6 | 86.3 | 266.1 | 622.5 | 22.7 | 267.3 |

## windows-2025 (x86-64)

| setup | run | processor | load seen | keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| small model alone | 1 | Intel(R) Xeon(R) Platinum 8370C CPU @ 2.80GHz | n/a | all keys | 15521 | 24.2 | 34.0 | 74.1 | 164.5 | 33.9 | 84.1 |
|  |  |  |  | word start (0 letters) | 2881 | 30.2 | 30.3 | 42.3 | 71.8 | 36.7 | 58.1 |
|  |  |  |  | 1 letter | 2633 | 20.9 | 21.6 | 37.5 | 69.9 | 27.7 | 50.4 |
|  |  |  |  | 2+ letters | 10007 | 24.7 | 38.3 | 91.6 | 175.9 | 34.8 | 99.6 |
|  | 2 | AMD EPYC 9V74 80-Core Processor | n/a | all keys | 15521 | 20.4 | 29.7 | 66.2 | 150.0 | 24.5 | 69.6 |
|  |  |  |  | word start (0 letters) | 2881 | 28.0 | 27.2 | 37.8 | 64.8 | 30.3 | 44.3 |
|  |  |  |  | 1 letter | 2633 | 19.0 | 19.0 | 31.9 | 63.9 | 21.1 | 39.0 |
|  |  |  |  | 2+ letters | 10007 | 20.8 | 33.3 | 81.1 | 160.2 | 25.4 | 84.5 |
| both models | 1 | INTEL(R) XEON(R) PLATINUM 8573C | n/a | all keys | 15520 | 94.5 | 151.5 | 382.8 | 1025.5 | 104.9 | 394.5 |
|  |  |  |  | word start (0 letters) | 2881 | 147.7 | 155.0 | 312.4 | 478.0 | 152.9 | 325.6 |
|  |  |  |  | 1 letter | 2633 | 178.0 | 151.4 | 279.0 | 556.6 | 184.0 | 292.3 |
|  |  |  |  | 2+ letters | 10006 | 19.0 | 150.5 | 473.4 | 1129.7 | 35.0 | 484.3 |
|  | 2 | AMD EPYC 7763 64-Core Processor | n/a | all keys | 15520 | 71.5 | 118.8 | 298.9 | 811.2 | 77.2 | 306.9 |
|  |  |  |  | word start (0 letters) | 2881 | 109.6 | 120.4 | 241.9 | 362.5 | 118.3 | 248.9 |
|  |  |  |  | 1 letter | 2633 | 129.9 | 113.8 | 210.3 | 414.5 | 134.4 | 219.4 |
|  |  |  |  | 2+ letters | 10006 | 16.9 | 119.6 | 380.8 | 897.9 | 32.0 | 386.1 |

## windows-11-arm (aarch64)

| setup | run | processor | load seen | keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| small model alone | 1 | Cobalt 100 | n/a | all keys | 15521 | 20.4 | 30.2 | 66.3 | 142.7 | 22.6 | 68.7 |
|  |  |  |  | word start (0 letters) | 2881 | 27.9 | 26.6 | 37.3 | 62.2 | 29.9 | 39.3 |
|  |  |  |  | 1 letter | 2633 | 19.1 | 18.9 | 29.4 | 62.8 | 21.1 | 31.7 |
|  |  |  |  | 2+ letters | 10007 | 22.2 | 34.3 | 80.5 | 153.3 | 24.3 | 82.9 |
|  | 2 | Cobalt 100 | n/a | all keys | 15521 | 19.1 | 28.5 | 62.1 | 133.4 | 21.2 | 64.2 |
|  |  |  |  | word start (0 letters) | 2881 | 26.4 | 24.9 | 35.1 | 59.0 | 28.3 | 37.1 |
|  |  |  |  | 1 letter | 2633 | 18.1 | 17.7 | 27.2 | 54.4 | 20.0 | 29.3 |
|  |  |  |  | 2+ letters | 10007 | 21.1 | 32.4 | 75.5 | 143.5 | 23.1 | 77.6 |
| both models | 1 | Cobalt 100 | n/a | all keys | 15520 | 51.4 | 84.5 | 213.6 | 566.4 | 53.4 | 215.6 |
|  |  |  |  | word start (0 letters) | 2881 | 74.7 | 83.5 | 168.5 | 246.6 | 76.7 | 170.8 |
|  |  |  |  | 1 letter | 2633 | 91.7 | 81.4 | 149.8 | 296.1 | 93.7 | 151.9 |
|  |  |  |  | 2+ letters | 10006 | 21.5 | 85.6 | 267.0 | 622.9 | 23.7 | 269.1 |
|  | 2 | Cobalt 100 | n/a | all keys | 15520 | 50.9 | 84.0 | 212.4 | 558.0 | 52.9 | 214.7 |
|  |  |  |  | word start (0 letters) | 2881 | 73.9 | 83.0 | 167.2 | 245.8 | 75.8 | 169.2 |
|  |  |  |  | 1 letter | 2633 | 91.6 | 80.7 | 148.4 | 289.4 | 93.6 | 150.6 |
|  |  |  |  | 2+ letters | 10006 | 21.6 | 85.1 | 265.6 | 620.6 | 23.6 | 267.6 |

## macos-15 (Apple M1)

| setup | run | processor | load seen | keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| small model alone | 1 | Apple M1 (Virtual) | 2.2 to 76.8 | all keys | 15521 | 24.4 | 33.2 | 71.3 | 152.0 | 25.8 | 72.8 |
|  |  |  |  | word start (0 letters) | 2881 | 27.6 | 29.2 | 43.6 | 74.8 | 29.1 | 45.2 |
|  |  |  |  | 1 letter | 2633 | 19.6 | 21.4 | 36.9 | 73.6 | 21.1 | 38.6 |
|  |  |  |  | 2+ letters | 10007 | 25.0 | 37.4 | 86.6 | 168.4 | 26.5 | 88.3 |
|  | 2 | Apple M1 (Virtual) | 3.1 to 86.2 | all keys | 15521 | 23.7 | 32.2 | 68.3 | 150.0 | 25.2 | 69.9 |
|  |  |  |  | word start (0 letters) | 2881 | 27.8 | 29.0 | 43.0 | 71.9 | 29.3 | 44.7 |
|  |  |  |  | 1 letter | 2633 | 19.9 | 21.0 | 35.9 | 68.3 | 21.3 | 37.4 |
|  |  |  |  | 2+ letters | 10007 | 24.6 | 36.0 | 82.8 | 163.2 | 26.1 | 84.3 |

## The first suggestion after the models were let go (cold)

As in 0.1.6: the host's idle times made short (`GRAYLING_TEST_TIMINGS`: worker_idle 4 s, llama_idle 4 s), three times in a row, default threads. Milliseconds from the request to the first answer (the small model answers while llama-server starts), and to the first answer with the language model in it.

| runner | setup | run | first answer, three times (ms) | first answer with the language model (ms) |
|---|---|---|---|---|
| ubuntu-24.04 (x86-64) | small model alone | 1 | 702, 709, 706 |  |
| ubuntu-24.04 (x86-64) | small model alone | 2 | 640, 639, 620 |  |
| ubuntu-24.04 (x86-64) | both models | 1 | 717, 793, 690 | 1497, 1185, 1501 |
| ubuntu-24.04 (x86-64) | both models | 2 | 632, 612, 614 | 1223, 1222, 1220 |
| ubuntu-24.04-arm (aarch64) | small model alone | 1 | 813, 790, 779 |  |
| ubuntu-24.04-arm (aarch64) | small model alone | 2 | 834, 836, 770 |  |
| ubuntu-24.04-arm (aarch64) | both models | 1 | 909, 912, 926 | 1810, 1816, 1509 |
| ubuntu-24.04-arm (aarch64) | both models | 2 | 898, 939, 929 | 1834, 1805, 1831 |
| windows-2025 (x86-64) | small model alone | 1 | 1126, 1130, 1119 |  |
| windows-2025 (x86-64) | small model alone | 2 | 1060, 1045, 1126 |  |
| windows-2025 (x86-64) | both models | 1 | 1253, 1204, 1231 | 2358, 2338, 2298 |
| windows-2025 (x86-64) | both models | 2 | 1223, 1232, 1240 | 2193, 2201, 2254 |
| windows-11-arm (aarch64) | small model alone | 1 | 888, 876, 872 |  |
| windows-11-arm (aarch64) | small model alone | 2 | 852, 852, 856 |  |
| windows-11-arm (aarch64) | both models | 1 | 884, 867, 882 | 1715, 1715, 1730 |
| windows-11-arm (aarch64) | both models | 2 | 872, 866, 872 | 1724, 1718, 1735 |
| macos-15 (Apple M1) | small model alone | 1 | 1223, 768, 1041 |  |
| macos-15 (Apple M1) | small model alone | 2 | 875, 692, 707 |  |

## Memory

After 30 texts typed (every second key), default threads, 8-bit language model. **Linux**: `/proc/<pid>/status`, `RssAnon` (own) and `RssFile` (mapped from the model files; the system can take it back), as in 0.1.6. **macOS and Windows have one number**: the process's resident memory (macOS: the resident size `ps` and Activity Monitor show, which counts the mapped model files; Windows: the working set, which is what the host's own `grayling info` reports as `worker_mb`). The Linux sum of own and mapped is the number to put beside them. Unloaded: after the host let go of its models (idle time made 6 s); on macOS the process keeps its pages and the number stays high.

| runner | setup | run | host, loaded | llama-server | host, models let go |
|---|---|---|---|---|---|
| ubuntu-24.04 (x86-64) | small model alone | 1 | 193 own, 196 mapped | — | 6 own, 10 mapped |
| ubuntu-24.04 (x86-64) | small model alone | 2 | 160 own, 196 mapped | — | 6 own, 10 mapped |
| ubuntu-24.04 (x86-64) | both models | 1 | 199 own, 196 mapped | 1211 own, 784 mapped | 22 own, 10 mapped |
| ubuntu-24.04 (x86-64) | both models | 2 | 165 own, 196 mapped | 341 own, 783 mapped | 6 own, 10 mapped |
| ubuntu-24.04-arm (aarch64) | small model alone | 1 | 195 own, 194 mapped | — | 32 own, 8 mapped |
| ubuntu-24.04-arm (aarch64) | small model alone | 2 | 196 own, 194 mapped | — | 42 own, 8 mapped |
| ubuntu-24.04-arm (aarch64) | both models | 1 | 200 own, 194 mapped | 1103 own, 780 mapped | 34 own, 8 mapped |
| ubuntu-24.04-arm (aarch64) | both models | 2 | 203 own, 194 mapped | 1103 own, 780 mapped | 46 own, 8 mapped |
| windows-2025 (x86-64) | small model alone | 1 | 339 resident | — | 17 resident |
| windows-2025 (x86-64) | small model alone | 2 | 345 resident | — | 17 resident |
| windows-2025 (x86-64) | both models | 1 | 246 resident | 1016 resident | 14 resident |
| windows-2025 (x86-64) | both models | 2 | 288 resident | 1093 resident | 14 resident |
| windows-11-arm (aarch64) | small model alone | 1 | 300 resident | — | 14 resident |
| windows-11-arm (aarch64) | small model alone | 2 | 341 resident | — | 33 resident |
| windows-11-arm (aarch64) | both models | 1 | 252 resident | 1241 resident | 13 resident |
| windows-11-arm (aarch64) | both models | 2 | 256 resident | 1244 resident | 14 resident |
| macos-15 (Apple M1) | small model alone | 1 | 530 resident | — | 344 resident |
| macos-15 (Apple M1) | small model alone | 2 | 524 resident | — | 338 resident |

## What differed between the two runs

* **The computer more than the run.** Where the two runs got the same processor the numbers are within a few per cent (median, small model alone unless said): macOS (Apple M1) 24.4 and 23.7 ms, p90 71.3 and 68.3 ms; ubuntu-24.04-arm (Neoverse-N2) 18.7 and 18.3 ms, and 51.8 and 50.8 ms with both models; windows-11-arm (Cobalt 100) 20.4 and 19.1 ms, and 51.4 and 50.9 ms with both models. The x86-64 runners got different processors, and the numbers moved with them: ubuntu-24.04, small model alone, 14.7 ms on an AMD EPYC 9V45 (run 1) against 19.3 ms on an Intel Xeon 6975P-C (run 2), and with both models 51.7 ms on the Xeon (run 1) against 46.9 ms on the EPYC (run 2); windows-2025, small model alone, 24.2 ms (Xeon Platinum 8370C) against 20.4 ms (EPYC 9V74), and with both models 94.5 ms (Xeon Platinum 8573C) against 71.5 ms (EPYC 7763). So one run of an x86-64 runner is a sample of the pool: the spread between samples (up to 1.3 times) is as large as the differences between the systems.
* **The tail with both models is wide everywhere**: p90 200 to 380 ms and p99 540 to 1,030 ms over all keys, with the median at the start of a word 74 to 148 ms (a request that waits for the language model), while from the second letter on the median is 11 to 22 ms. The small model alone has a p99 of 90 to 165 ms.
* **windows-2025 (x86-64): the client's wall time is 4 to 10 ms above the engine's** (33.9 against 24.2 ms median in run 1, 24.5 against 20.4 in run 2); on the other systems it is 1 to 2 ms above. The round trip through localhost seems to cost more there; the engine's own time does not.
* **Memory.** Linux has the 0.1.6 split: the host holds 160 to 203 MB of its own and 194 to 196 MB mapped (the files of the small model). The language model's `llama-server` maps 780 MB, and in memory of its own holds **341 MB on the AMD EPYC 9V45 but 1,211 MB on the Intel Xeon 6975P-C and 1,103 MB on the Neoverse-N2 (the same in both runs)**; the 0.1.6 workstation (an AMD processor, 370 MB) is like the first. That is a difference of the processor, not of the run. It could be llama.cpp repacking the weights into a layout of its own on processors with certain matrix instructions and holding a second copy in ordinary memory; this was not checked. On those runners the language model takes about 1.9 to 2.0 GB, not 1.1 GB. macOS and Windows have one number each (the process's resident memory): the host 524 to 530 MB on macOS (small model alone), 300 to 345 MB on Windows (small model alone) and 246 to 288 MB with both models (the working set varies), `llama-server` 1.0 to 1.25 GB on Windows. After the host let go of its models Linux and Windows are at 6 to 46 MB; **macOS stays at 340 MB**: the process keeps its pages, and the number Activity Monitor shows does not go down.
* **The first suggestion after the models were let go** took 0.6 to 1.2 s for the small model and 1.2 to 2.4 s until the language model was in the answer; the Windows x86-64 runner is the slowest (1.0 to 1.25 s and 2.2 to 2.4 s), the x86-64 Linux runner the quickest.

## What did not work, and what to know

* Both-model rows exist only for the 16 GB runners (the Mac's `auto` keeps the model off, as the app would). A 7 GB Mac with the language model forced on was not measured.
* These are virtual machines of a shared pool, not the same hardware held to itself, and two runs are two samples.
* macOS's resident memory counts the pages of the mapped model files, and the Linux split cannot be had there: the macOS and Windows numbers are to be put beside the **sum** of own and mapped on Linux (small model alone about 390 MB), not beside its own part.
* `windows-2025` with both models took 43 min of its latency step in run 1 (49 min for the job) and 33 min in run 2 (37 min), more than the other jobs (7 to 28 min), and close to the step's old limit of 45 min (55 in the workflow now). The jobs' time was otherwise within 40 minutes.
* Python 3.12 on every runner, `psutil` installed from PyPI (its version was not recorded), `grayling 0.1.7 (protocol 1)`; `llama-server` as the host downloads it (its version was not read from the runners).
