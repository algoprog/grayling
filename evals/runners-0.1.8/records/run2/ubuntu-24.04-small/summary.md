### out

Intel(R) Xeon(R) 6975P-C; 4 logical cores (2 physical); 15702 MB memory; Linux-7.0.0-1018-aws-x86_64-with-glibc2.39. `grayling 0.1.7 (protocol 1)`.

`auto`: language model status `{"state": "ready"}`, answers by plan `mix` after 8.6 s.

**Latency, small model alone** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.2 to 1.8; llama-server null; plans {"slm": 15521}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15521 | 19.3 | 25.1 | 55.0 | 110.1 | 20.3 | 56.1 |
| word start (0 letters) | 2881 | 21.3 | 22.1 | 30.9 | 51.1 | 22.2 | 32.0 |
| 1 letter | 2633 | 15.0 | 16.1 | 28.4 | 53.2 | 15.9 | 29.4 |
| 2+ letters | 10007 | 19.4 | 28.3 | 65.5 | 117.2 | 20.5 | 66.6 |

**Cold start, small** (first answer ms; with the language model ms): 640; 639; 620

**Memory, small** (Linux: (RssAnon, RssFile) in MB): host loaded 160 own, 196 mapped; llama-server —; host unloaded 6 own, 10 mapped.

