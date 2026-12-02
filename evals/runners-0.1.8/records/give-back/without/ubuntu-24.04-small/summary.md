### out

Intel(R) Xeon(R) 6975P-C; 4 logical cores (2 physical); 15702 MB memory; Linux-7.0.0-1018-aws-x86_64-with-glibc2.39. `grayling 0.1.8 (protocol 1)`.

`auto`: language model status `{"state": "ready"}`, answers by plan `mix` after 11.7 s.

**Latency, small model alone** — 8 texts, 870 requests, `grayling 0.1.8 (protocol 1)`; load seen 2.6 to 2.9; llama-server null; plans {"slm": 870}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 870 | 16.1 | 23.6 | 54.5 | 116.1 | 17.1 | 55.6 |
| word start (0 letters) | 167 | 21.4 | 22.1 | 33.6 | 55.8 | 22.3 | 34.5 |
| 1 letter | 146 | 15.1 | 16.1 | 24.3 | 57.8 | 16.0 | 25.4 |
| 2+ letters | 557 | 15.4 | 26.1 | 63.3 | 122.6 | 16.2 | 64.5 |

**Cold start, small** (first answer ms; with the language model ms): 628; 622; 635

**Memory, small** (Linux: (RssAnon, RssFile) in MB): host loaded 191 own, 196 mapped; llama-server —; host unloaded 158 own, 10 mapped.

