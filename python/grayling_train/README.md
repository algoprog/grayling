# grayling_train: learning

Personalises the small model on what the person writes (PyTorch). The engine host starts it as `python -I -B -u <this folder>/train.py`
(`crates/grayling-learn` embeds these files and writes them to `<data>/learn/py-<hash>/`); the recipe is at the top of
`grayling_train/train.py`, the command line and the JSON lines it prints are what the host reads.

| File | What |
|---|---|
| `train.py` | the launcher (puts its own folder on the path, so the current directory does not matter) |
| `grayling_train/train.py` | the run: sequences, replay, batches, the loop, the resume state, the files it writes |
| `grayling_train/model.py`, `fused_ce.py`, `config.py` | the small model in PyTorch, its loss, its configuration |
| `grayling_train/vocab.py`, `lid.py` | the specials and the cut of a text; the language guess for counting the person's tokens by language |

File formats: a release's `config.json` says `grayling/1` (or, for a release made before the rename, `hydor-suggest/1`); `lid.json`
and `replay/index.json` are read under both names; the `meta.json` it writes keeps the release's family (`grayling-personal/1`,
`hydor-suggest-personal/1`). Environment: `GRAYLING_RESUME_SECONDS` (seconds between saves of the resume state, 600),
`GRAYLING_FUSED_CE=0` (no fused loss on the processor). The package sets `LRU_CACHE_CAPACITY=1` and
`ONEDNN_PRIMITIVE_CACHE_CAPACITY=8` before PyTorch loads (a value from outside is kept): without them the processor's memory creeps up
with every new shape of batch. On the processor a run peaks at about 2.3 GB ([evals/learn-0.1.8](../../evals/learn-0.1.8/results.md)).

Tests (need torch, tokenizers, numpy, safetensors; never a GPU):

```bash
cd python/grayling_train && CUDA_VISIBLE_DEVICES= OMP_NUM_THREADS=2 python -m unittest discover -s tests
```
