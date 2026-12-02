### out

AMD EPYC 9V45 96-Core Processor; 4 logical cores (2 physical); 15984 MB memory; Linux-7.0.0-1020-azure-x86_64-with-glibc2.39. `grayling 0.1.7 (protocol 1)`.

`auto`: language model status `{"state": "ready"}`, answers by plan `mix` after 8.7 s.

**Latency, small model alone** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.7 to 2.0; llama-server null; plans {"slm": 15521}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15521 | 14.7 | 20.7 | 45.3 | 90.0 | 15.8 | 46.4 |
| word start (0 letters) | 2881 | 17.5 | 17.4 | 23.8 | 42.3 | 18.5 | 24.8 |
| 1 letter | 2633 | 12.3 | 13.0 | 21.6 | 41.8 | 13.4 | 22.6 |
| 2+ letters | 10007 | 16.3 | 23.6 | 54.1 | 95.5 | 17.4 | 55.2 |

**Cold start, small** (first answer ms; with the language model ms): 702; 709; 706

**Memory, small** (Linux: (RssAnon, RssFile) in MB): host loaded 193 own, 196 mapped; llama-server —; host unloaded 6 own, 10 mapped.

