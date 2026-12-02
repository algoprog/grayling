# evals: Grayling beside other programs that suggest words

`SPEC.md` says what is compared and how it is scored. This folder holds everything needed to repeat it.

| | |
|---|---|
| `data/texts.jsonl`, `make_texts.py`, `data/README.md` | the 280 texts, how they were made from public data |
| `run_grayling.py` | Grayling's runs: the real `grayling` program (release build) through its HTTP API; systems `grayling` and `grayling-small` |
| `android/`, `apple/`, `windows/` | the other platforms' drivers, checks and their own README.md / NOTES.md (what each did and could not measure) |
| `linux/` | the Linux programs, each in a Debian container: `drive_itb.py` (ibus-typing-booster), `drive_presage.py` + `drive_presage.cpp` (Presage), `run_linux.sh` |
| `runs/<system>/<date>.jsonl` | the raw suggestions of each system (a header, then one line per text and n); other platforms' runs are dropped in here |
| `score.py`, `tests/` | checks the runs and writes `results.json` and `report.md`; `python3 -m pytest evals/tests` |
| `about.json` | the text parts of the report (what each system is, what could not be measured, where it is unfair) |
| `NOTES.md` | what was odd, and open questions |

```sh
cargo build --release -p grayling-host                      # the `grayling` program: target/release/grayling (or GRAYLING_BIN=path)
export GRAYLING_EVALS_WORK=/some/scratch                    # optional: scratch folder (default: <temp folder>/grayling-evals)
export GRAYLING_EVALS_MODELS=/some/models                   # optional: a folder holding suggest-49m-db7f41395e51 and qwen3.5-0.8b-base-12458f0e52ed
                                                            #   (the names of crates/grayling-pins); they are hard-linked into the scratch folder.
                                                            #   Unset: the host downloads what it needs (about 0.3 GB, 1.2 GB with the large model)
                                                            #   and the runner waits until it is ready (--ready-timeout, default 3600 s)
export GRAYLING_LLAMA_SERVER=/path/to/llama-server          # optional (unset: the host's own, downloaded at set-up)
python3 evals/run_grayling.py --system grayling-small       # about 30 min on 8 threads; --system grayling: both models, about 70 min; --limit 3: a trial
evals/linux/run_linux.sh                                    # docker; about 20 min; [date] [limit] [presage|ibus-typing-booster]
python3 -I evals/make_texts.py --src DIR                    # only to remake texts.jsonl: DIR holds the two public data sets (top of the file)
python3 evals/score.py                                      # needs numpy; strict: a missing text or n is an error (--lenient to see a run in progress)
```

`score.py` uses the newest file of each folder in `runs/`; a system that has `word`/`next`/`theta` in its records (Grayling's) is scored by
the Tab key, the others by their lists of suggestions (`s`).

## Numbers for Grayling's README (0.1.6)

`bench_host.py` (latency, the first suggestion after the models were let go, memory of the host and of llama-server, at the app's settings),
`make_public_texts.py` and `score_public.py` (typing saved on FLORES-200's 193 spaced languages and on Enron email, with `run_grayling.py`'s runs and
`score.py`'s own functions, as it works: the space after Tab, at More 0.2 and Balanced 0.4). What was measured, how, and the records: `readme-0.1.6/`.
`python3 evals/run_grayling.py --system grayling --texts FILE --out DIR --threads 4` runs any file of texts (`id`, `text`, `lang`).

## Numbers on GitHub's runners (0.1.8 branch, release 0.1.7 program)

`.github/workflows/bench.yml` (started by hand) runs `bench_host.py` on macos-15 (Apple M1, 7 GB), ubuntu-24.04, windows-2025, ubuntu-24.04-arm and
windows-11-arm: the small model alone everywhere, both models where there are 8 GB or more; `bench_host.py` and `run_grayling.py` work on Linux, macOS
and Windows (psutil on the last two). Two runs, the records and the tables: `runners-0.1.8/` (`results.md`, `summarize.py`, `records/`).
