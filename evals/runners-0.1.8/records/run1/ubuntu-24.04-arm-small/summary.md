### out

Neoverse-N2; 4 logical cores (4 physical); 15941 MB memory; Linux-7.0.0-1020-azure-aarch64-with-glibc2.39. `grayling 0.1.7 (protocol 1)`.

`auto`: language model status `{"state": "ready"}`, answers by plan `mix` after 9.7 s.

**Latency, small model alone** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.8 to 1.9; llama-server null; plans {"slm": 15521}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15521 | 18.7 | 27.6 | 60.0 | 129.3 | 19.9 | 61.2 |
| word start (0 letters) | 2881 | 24.9 | 24.0 | 33.8 | 55.6 | 25.9 | 34.9 |
| 1 letter | 2633 | 17.5 | 17.3 | 27.4 | 57.2 | 18.6 | 28.6 |
| 2+ letters | 10007 | 20.6 | 31.4 | 73.2 | 138.0 | 21.7 | 74.4 |

**Cold start, small** (first answer ms; with the language model ms): 813; 790; 779

**Memory, small** (Linux: (RssAnon, RssFile) in MB): host loaded 195 own, 194 mapped; llama-server —; host unloaded 32 own, 8 mapped.

