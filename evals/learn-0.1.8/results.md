# What learning from the person costs, 0.1.8

Measured on 2 December 2026 with `evals/bench_learn.py`, which runs the trainer as `crates/grayling-learn/src/run.rs` starts it (`nice -n 19`, the same arguments and environment), on the processor only (`CUDA_VISIBLE_DEVICES` empty). Machine: AMD Threadripper PRO 9955WX (16 cores, 32 threads, AVX-512 BF16), 125 GB, Linux 6.8, shared with other jobs: **load averaged 11 to 34 during the runs, so times are rough (the same run can differ by 50%)**. Peak memory and losses repeat closely. Peak memory is `/usr/bin/time -v`'s maximum resident set; GB is 10⁹ bytes. uv 0.13.10, Python 3.12.16, PyTorch 2.15.0+cpu.

"Before" is the trainer of `main` at `ba30e18`; "after" is commit `d462c80` (less memory, the same gradient).

The texts are public messages of [OpenAssistant oasst2](https://huggingface.co/datasets/OpenAssistant/oasst2) (revision `179dd21`; English, Spanish, Russian, German, French, Portuguese; the prompter's messages, with the message they answered as the text replied to). 20,036 / 100,007 / 500,001 words are 27,910 / 138,528 / 694,251 of the person's tokens. `texts.json` has the counts and hashes.

## What a person should expect

With a processor like this one and 4 threads, a run over **100,000 words of kept writing** (a month of heavy typing, about 3,300 words a day) takes **about 4 to 13 minutes, and about 2.2 GB of memory**: 4 minutes for loose sentences, 7 to 9.5 for chat-like messages with what they answered, 13 for sentences kept with the text around them (loads 17 to 26). Every run reads all the kept writing again, so the time grows in proportion: 500,000 words took 41 to 63 minutes (loads 18 and 30), in the same 2.2 GB. On a processor without AVX-512 BF16 or AMX (most laptops), the stand-in below needed 2 to 3 times the processor time and 2.45 GB; a laptop's own cores are fewer and slower than these, and were not measured. The trainer before the fix needed 6.8 GB for 100,000 words; the new one takes about 28% longer. These numbers do not apply to a computer with a usable NVIDIA card or Apple silicon, which learn on that by default (`train_gpu`).

## After the change: time and memory

| writing | threads | run | wall | CPU | peak memory | own tokens/s | words/s | load (mean) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 20,000 words | 4 | 1 | 85 s | 5.1 min | 2.12 GB | 328 | 236 | 11 |
| 20,000 words | 4 | 2 | 84 s | 5.1 min | 2.12 GB | 333 | 239 | 13 |
| 100,000 words | 4 | 1 | 7.3 min | 26.6 min | 2.17 GB | 318 | 229 | 17 |
| 100,000 words | 4 | 2 | 9.5 min | 34.7 min | 2.17 GB | 244 | 176 | 24 |
| 100,000 words | 2 | 1 | 11.4 min | 21.9 min | 2.16 GB | 202 | 146 | 21 |
| 100,000 words | 8 | 1 | 7.0 min | 50.1 min | 2.18 GB | 332 | 240 | 23 |
| 500,000 words | 4 | 1 | 63.0 min | 3.64 h | 2.23 GB | 184 | 132 | 30 |
| 500,000 words | 4 | 2 | 41.1 min | 2.57 h | 2.23 GB | 281 | 203 | 18 |

- Memory is flat: about 1.3 to 1.45 GB resident between steps from the second step to the last, whatever the amount; the peak (inside a step) is reached early. The libraries, model and texts alone are 0.83 GB at the start.
- On this loaded machine 8 threads were hardly faster than 4 and used 1.5 to 2 times the processor time. The app's default is half the logical processors, at most 16 (16 here, which was not measured; 4 on a laptop with 8).
- Written by a run: `model.safetensors` 195.1 MB, `config.json` and `meta.json` under 1 KB. While it runs, the work folder holds up to 0.2 GB for a run under 10 minutes, 0.59 GB after the first saved resume state (every 10 minutes), and 1.19 GB for a longer run, when the old and the new state lie side by side.

## Before and after

The runs in sequence (4 threads, the same seed for each amount):

| writing | trainer | wall | CPU | peak memory | load (mean) |
|---|---|---|---|---|---|
| 20,000 | before | 122 s, 102 s | 6.8, 6.0 min | **4.78, 4.70 GB** | 24, 21 |
| 20,000 | after | 85 s, 84 s | 5.1, 5.1 min | **2.12, 2.12 GB** | 11, 13 |
| 100,000 | before | 7.9, 8.5 min | 28.3, 28.5 min | **6.83, 6.79 GB** | 22, 29 |
| 100,000 | after | 7.3, 9.5 min | 26.6, 34.7 min | **2.17, 2.17 GB** | 17, 24 |

The loads differ, so for time compare the old and the new trainer run **at the same time** (100,000 words, 4 + 4 threads, the order of starting swapped):

| new trainer | old: wall, CPU, peak | new: wall, CPU, peak | new against old | load (mean) |
|---|---|---|---:|---:|
| **as committed** (1024 micro tokens, 256 rows), pair 1 | 359 s, 1318 s, 6.90 GB | 457 s, 1710 s, 2.16 GB | **+27%** wall, +30% CPU | 15 |
| **as committed**, pair 2 | 324 s, 1184 s, 6.86 GB | 415 s, 1539 s, 2.16 GB | **+28%**, +30% | 14 |
| `--micro-tokens 2048` | 327 s, 1188 s, 6.85 GB | 388 s, 1428 s, 2.54 GB | +19%, +20% | 14 |
| `--micro-tokens 4096` | 371 s, 1345 s, 7.02 GB | 421 s, 1541 s, 3.05 GB | +13%, +15% | 17 |
| blocks of 512 rows (254 MB), 1024 micro tokens; **not committed** | 323 s, 1184 s, 6.77 GB | 378 s, 1417 s, 2.30 GB | +17%, +20% | 15 |

**So the fix takes the peak from 6.8 GB to 2.2 GB and costs about 28% in time.** One setting a pair, except the committed one. Where the time goes is in "What costs time" below.

### What costs time

One step's forward and backward on the same four batches, variants interleaved in one process on 4 threads (`steps`, `runs/steps_a.json`, load 12 to 13; times against the old trainer's setting):

| rows in a block of logits | micro tokens | `malloc_trim` after the step | step time |
|---:|---:|---|---:|
| 1024 (old) | 4096 (old) | no | 1.00 |
| 512 | 4096 | no | 1.06 |
| 256 | 4096 | no | 1.18 |
| 1024 | 2048 | no | 1.05 |
| 1024 | 1024 | no | 1.18 |
| 512 | 1024 | no | 1.25 |
| 256 | 1024 | no | 1.32 |
| 512 | 1024 | yes | 1.32 |
| **256** | **1024** | **yes** (as committed) | **1.40** |

Two things cost time, about equally: blocks of 256 rows instead of 1024, and micro-batches of 1024 tokens instead of 4096 (both probably because the output table's gradient, 248,326 × 128, is added up once for every block and every micro-batch). A repeated batch makes `malloc_trim` look dearer than it is in a run: side by side in whole runs it cost about 1% (below). **If time matters more than 0.1 to 0.9 GB:** 512 rows gets back about 8 to 11 points for 0.14 GB (the better bargain), and 2048 or 4096 micro tokens get back 9 or 15 points for 0.4 or 0.9 GB. The commit keeps blocks of at most 128 MB, as asked.

500,000 words were not measured with the old trainer. Its memory rose all through a run (at 100,000 words from 0.8 to 6.2 GB resident between steps).

### On a processor without AVX-512 BF16 (a stand-in)

`--plain-cpu` turns bf16 off (as the trainer itself does on such a processor) and holds PyTorch and oneDNN to AVX2. It is not a laptop: same clock, same cores.

| writing | run | wall | CPU | peak memory | load (mean) |
|---|---:|---:|---:|---:|---:|
| 20,000 | 1 | 5.3 min | 16.2 min | 2.39 GB | 34 |
| 20,000 | 2 | 3.8 min | 13.0 min | 2.39 GB | 22 |
| 100,000 | 1 | 18.7 min | 64.1 min | 2.44 GB | 23 |

### Writing as the desktop app keeps it

The same 100,012 words cut into sentences of three words or more, as `bag.rs` keeps them (4 threads, one run each):

| shape | wall | CPU | peak memory | steps | load (mean) |
|---|---:|---:|---:|---:|---:|
| sentences with the text around them (user lines with a reply) | 12.8 min | 45.5 min | 2.17 GB | 184 | 26 |
| sentences alone (document lines) | 3.9 min | 14.1 min | 2.16 GB | 43 | 22 |

The desktop's own bag (200 × 64 KB) holds at most about 0.62 million words of the first shape and 1.9 million of the second.

## When memory is short

20,000 words, 4 threads, in a cgroup with a hard limit and no swap:

| processor path | limit | what happened |
|---|---|---|
| bf16 | 1536 MiB | killed by the system (out of memory) within seconds |
| bf16 | 2048 MiB | finished; the limit was never touched |
| bf16 | 2300 MiB | finished |
| float32 stand-in | 2048 MiB | killed (out of memory) after 16 s |

With swap it would presumably crawl instead; not measured. The scheduled check starts a run only with at least 2048 MiB available (`min_free_mb`, `learner.rs`); "Learn now" does not check. At its peak the trainer's own (not file-backed) memory is about 2.0 GB with bf16 and 2.25 GB without, so **2048 MiB is barely enough with bf16 and not enough without it**; 2.5 to 3 GB would leave a margin, and the rest of the computer needs its own.

## Does it learn the same?

The gradient is meant to be the same; what differs is the order of floating-point sums (bf16).

**Loss at each step**, same seed, 100,000 words, 4 threads:

| step | before | after | difference |
|---:|---:|---:|---:|
| 1 | 4.36571 | 4.36655 | +0.00084 |
| 2 | 4.13486 | 4.13480 | −0.00006 |
| 5 | 3.97507 | 3.97476 | −0.00031 |
| 10 | 3.98001 | 3.98294 | +0.00293 |
| 20 | 4.81486 | 4.81237 | −0.00249 |
| 40 | 4.57174 | 4.57289 | +0.00115 |
| 60 | 4.67679 | 4.67712 | +0.00033 |
| 80 | 5.19033 | 5.19200 | +0.00167 |
| 100 | 4.70438 | 4.70436 | −0.00002 |
| 120 | 4.39058 | 4.39025 | −0.00033 |
| 130 | 4.37569 | 4.38144 | +0.00575 |
| 132 (final) | 4.79739 | 4.79756 | +0.00017 |

| pair compared (all steps) | largest difference | mean difference | final loss |
|---|---:|---:|---:|
| 100k: before → after | 0.0139 | 0.0025 | +0.0002 |
| 100k: before → before with only `--micro-tokens 1024` | 0.0134 | 0.0026 | −0.0032 |
| 20k: before → after | 0.0280 | 0.0055 | +0.0017 |
| 20k: before → before with only `--micro-tokens 1024` | 0.0265 | 0.0054 | +0.0017 |
| 20k: before with `--micro-tokens 1024` → after | 0.0046 | 0.0016 | −0.00005 |
| 20k: after, bf16 → float32 stand-in | 0.0631 | 0.0085 | +0.0019 |

The same trainer and seed give identical losses run after run (before, 100k; after, 500k, all 685 steps); 8 threads give the same as 4, 2 threads differ by at most 0.0045.

**Learned weights** (20k, `runs/weights.json`): after and before differ by 4.1% of the size of what learning changed (cosine of the two changes 0.9992); the old trainer at 1024 differs from itself at 4096 by 4.0%.

**One batch's gradient** (three batches from the release's weights, `runs/gradient.json`): new against old, the norm of the difference is 0.24%, 0.24% and 0.56% of the gradient's (loss differs by at most 0.0001). With micro tokens held at 4096 in both (`runs/gradient_micro4096.json`) it is 0.14%, 0.13%, 0.10%. For scale, the old bf16 gradient differs from float32 by 4 to 6%.

Tests on the final code: the trainer's own (`python/grayling_train/tests`) 65 run, all pass, 1 skipped; `cargo test -p grayling-learn` 41 pass, 1 ignored, and that one (the real trainer, 40 texts, on the processor) passes when run.

## What each change saved

### Where the memory was (the old trainer, `memory`, 100k, 4 threads)

Libraries 0.24 GB; with the tokenizer 0.36; with the model 0.72; texts tokenized 0.76. The first micro-batch of 4096 tokens through the body: 1.95 GB (about 1.1 GB of activations kept for the backward pass). The output layer allocated a 509 MB block of logits anew each time, the old one still alive: peaks of 3.0 to 3.6 GB. AdamW's moments: 0.39 GB more after the first step. Then it crept up step by step to 6.8 GB.

### One change after another (100k, 4 threads, micro tokens 4096)

Run one after another under unlike loads: read the memory column; for time see "What costs time".

| trainer | wall | CPU | peak memory | load (mean) |
|---|---|---|---|---|
| before | 472, 508 s | 1699, 1708 s | 6.83, 6.79 GB | 22, 29 |
| + output blocks of at most 128 MB, buffers made once | 567¹, 403 s | 2082¹, 1482 s | 6.45, 6.46 GB | 28, 24 |
| + `malloc_trim(0)` after each step | 376 s | 1380 s | 5.15 GB | 21 |
| + oneDNN's and PyTorch's primitive caches kept small | 365 s | 1351 s | 3.20 GB | 19 |
| + tokenizer freed after tokenizing | 360 s | 1327 s | 3.00 GB | 17 |

¹ another of my own probes ran beside it.

### The creep: the primitive caches

20,000 words, 4 threads, memory counted after every step (`--census`, `runs/creep/`). "In use" is what malloc says is allocated, between steps, at step 2 and at the last step. The tensors Python can see stayed constant (1,035 MB in 580 tensors) in every run, so nothing held on to tensors.

| micro | setting | in use, step 2 → last | peak | wall | load |
|---:|---|---:|---:|---:|---:|
| 4096 | as it was | 1214 → 2096 MB | 3.74 GB | 142 s | 26 |
| 4096 | `ONEDNN_PRIMITIVE_CACHE_CAPACITY=8` | 1196 → 1759 | 3.71 | 135 | 27 |
| 4096 | `ONEDNN_PRIMITIVE_CACHE_CAPACITY=0` | 1195 → 1764 | 3.68 | 173 | 28 |
| 4096 | `LRU_CACHE_CAPACITY=1` | 1186 → 1521 | 3.46 | 140 | 31 |
| 4096 | `MKL_DISABLE_FAST_MM=1` (no use) | 1215 → 2090 | 3.78 | 112 | 21 |
| 4096 | batches padded to multiples of 64 tokens (worse peak) | 1208 → 1898 | 4.86 | 119 | 23 |
| 4096 | **both caches (1 and 8)** | **1168 → 1170** | 2.96 | 116 | 20 |
| 1024 | as it was | 1311 → 2473 | 3.56 | 134 | 25 |
| 1024 | `LRU_CACHE_CAPACITY=1` | 1228 → 1520 | 2.72 | 126 | 22 |
| 1024 | **both caches** | **1168 → 1170** | **2.12** | 133 | 22 |

Each new batch shape left a primitive in PyTorch's (`LRU_CACHE_CAPACITY`) and oneDNN's (`ONEDNN_PRIMITIVE_CACHE_CAPACITY`) caches. Both are set in `grayling_train/__init__.py` before torch is imported (a value set outside wins). The losses are identical with and without.

### Giving memory back (20k, 4 threads, micro 1024, before the cache fix)

| allocator | wall | peak memory | page faults |
|---|---:|---:|---:|
| nothing | 128 s | 3.92 GB | 27 M |
| `malloc_trim(0)` after each step (28 calls, 1.2 s in all, median 43 ms, longest 76 ms) | 132 s | 3.58 GB | 30 M |
| mmap threshold held at 128 KiB | 204 s | 3.36 GB | 116 M |
| one arena | 152 s | 3.92 GB | 27 M |
| two arenas | 132 s | 3.83 GB | 27 M |

**With the caches fixed, `malloc_trim` no longer lowers the peak** (100k side by side, micro 1024: 482 s without, 488 s with, both 2.16 GB). It still lowers what stays resident between steps (about 1.3 to 1.36 GB against 1.42 to 1.78, and 1.6 against 2.0 at the end), for about 1% of the time, so it stays.

### Micro tokens (final code, 100k, 4 threads)

| `CPU_MICRO_TOKENS` | wall (two runs) | peak memory | load (mean) |
|---:|---|---:|---|
| 4096 | 360 s | 3.00 GB | 17 |
| 2048 | 319, 488 s | 2.55 GB | 14, 20 |
| **1024** | 344, 557 s | 2.16 GB | 12, 21 |
| 512 | 567, 615 s | 1.98 GB | 18, 21 |

Side by side (4 + 4 threads): 2048 took 489 s, 1787 s of CPU, 2.53 GB; 1024 took 536 s, 1972 s, 2.16 GB: **9.6% longer, 0.37 GB less, so 1024**. At 20,000 words the gap was wider: four pairs run one after the other gave 1024 13 to 17% longer where the two loads were alike (one pair, with unlike loads, 40%). 512 saves another 0.18 GB and costs roughly a quarter more time than 2048.

## First-time set-up: what is downloaded

From the indexes' and the servers' own sizes (`downloads.json`, `downloads`; MB is 10⁶ bytes). Only Linux x64 was installed for real; the others are from metadata.

| system | uv | Python | PyTorch | other packages | **total** | unpacked packages |
|---|---:|---:|---:|---:|---:|---:|
| Linux x64 | 17.1 | 34.8 | 209.5 | 37.3 (24) | **298.7** | 882 |
| Linux arm64 | 16.3 | 29.5 | 170.7 | 36.7 (24) | **253.2** | 753 |
| macOS arm64 (macOS 14 or newer for this PyTorch) | 14.7 | 25.3 | 138.6 | 25.1 (24) | **203.6** | 653 |
| macOS x64 | – | – | – | – | **nothing: learning is not offered** | – |
| Windows x64 | 15.6 | 22.4 | 126.6 | 32.4 (25) | **197.0** | 594 |
| Windows arm64 (MarkupSafe is built from source) | 15.8 | 21.4 | 77.8 | 30.0 (25) | **145.0** | 415 |

Installed on Linux x64: 1.09 GB in the data folder (uv 39 MB, Python 109 MB, the environment 929 MB, of which PyTorch 783 MB; uv's cache shares the environment's files). The set-up asks for 2 GB of free disk.

The app says "Installing PyTorch (CPU) for learning, about 200 MB" (`grayling-fetch/src/python.rs`, and "Getting PyTorch for learning (about 200 MB, the first time)" in `run.rs`). PyTorch alone is 78 to 210 MB; **everything is about 200 MB on macOS and Windows x64, 300 MB on Linux x64, 250 on Linux arm64, 145 on Windows arm64.** "About 200 to 300 MB, about 1 GB on disk" would be right everywhere but Windows arm64, which is less.

The files come from `github.com` (uv), `releases.astral.sh` (Python), `files.pythonhosted.org`, `download.pytorch.org` and `download-r2.pytorch.org`. `PRIVACY.md` names only `github.com`, `pypi.org` and `download.pytorch.org`.

## What the README could say about learning

- No graphics card is needed. A usable NVIDIA card or Apple silicon is used when there is one (it can be turned off). Not on a Mac with an Intel processor.
- The first time, about 200 to 300 MB is downloaded; it takes about 1 GB of disk, and the set-up asks for 2 GB free.
- Learning needs about 2.5 GB of free memory. The nightly run waits for 2 GB (see above: that is too little on most laptops); with too little, and no swap to fall back on, the system stops the run.
- It runs at the lowest priority on half the processor's threads. A month of heavy typing takes minutes; the time grows with all that is kept, since each run reads all of it.
- Nothing in the code looks at the battery, and typing during a run does not stop it.

## Not measured

Windows and macOS (and ARM Linux) runs; a real laptop processor; a graphics card or Apple GPU; the old trainer on 500,000 words; a machine that swaps; the app's default of 16 threads on this machine.

## Records and how to run again

`runs/*.json`: one record a run (command, environment, losses and memory at every step, load, `/usr/bin/time -v`); the name says which: `before_`, `after_`, `side-`; `a_`, `ab_`, `abe_` (one change after another); `sweep_`, `pair_`, `cpair_` (micro tokens); `side2048-`, `side4096-`, `side512-` (old and new side by side at other settings; `side512-after` is the trainer with `ROWS = 512`); `steps_a.json`; `control_` (the old trainer at 1024); `alloc_`; `before_memory_`; `gradient*.json`; `weights.json`; `creep/`; `limit/`. `env.json`: what was installed and its size on disk. The commands are at the top of `evals/bench_learn.py`; `report --records evals/learn-0.1.8/runs` prints every run as a table.
