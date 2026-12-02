### out

Intel(R) Xeon(R) 6975P-C; 4 logical cores (2 physical); 15702 MB memory; Linux-7.0.0-1018-aws-x86_64-with-glibc2.39. `grayling 0.1.8 (protocol 1)`.

`auto`: language model status `{"state": "ready"}`, answers by plan `mix` after 5.6 s.

**Latency, small model alone** — 8 texts, 870 requests, `grayling 0.1.8 (protocol 1)`; load seen 3.1 to 3.4; llama-server null; plans {"slm": 870}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 870 | 17.8 | 25.0 | 55.4 | 119.6 | 18.7 | 56.5 |
| word start (0 letters) | 167 | 22.4 | 23.5 | 35.0 | 51.4 | 23.2 | 35.8 |
| 1 letter | 146 | 15.8 | 16.8 | 24.1 | 59.3 | 16.7 | 25.1 |
| 2+ letters | 557 | 16.6 | 27.6 | 66.7 | 133.6 | 17.6 | 67.9 |

**Cold start, small** (first answer ms; with the language model ms): 667; 678; 691

**Memory, small** (Linux: (RssAnon, RssFile) in MB): host loaded 196 own, 196 mapped; llama-server —; host unloaded 40 own, 10 mapped.

