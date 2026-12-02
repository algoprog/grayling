### out

Neoverse-N2; 4 logical cores (4 physical); 15941 MB memory; Linux-7.0.0-1020-azure-aarch64-with-glibc2.39. `grayling 0.1.7 (protocol 1)`.

`auto`: language model status `{"state": "ready"}`, answers by plan `mix` after 9.6 s.

**Latency, small model alone** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.6 to 1.9; llama-server null; plans {"slm": 15521}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15521 | 18.3 | 27.2 | 59.5 | 128.5 | 19.4 | 60.7 |
| word start (0 letters) | 2881 | 24.8 | 23.5 | 33.2 | 54.7 | 25.9 | 34.2 |
| 1 letter | 2633 | 17.2 | 17.0 | 26.3 | 54.9 | 18.3 | 27.5 |
| 2+ letters | 10007 | 20.3 | 30.9 | 72.2 | 137.0 | 21.4 | 73.5 |

**Cold start, small** (first answer ms; with the language model ms): 834; 836; 770

**Memory, small** (Linux: (RssAnon, RssFile) in MB): host loaded 196 own, 194 mapped; llama-server —; host unloaded 42 own, 8 mapped.

