### out

Intel(R) Xeon(R) Platinum 8370C CPU @ 2.80GHz; 4 logical cores (2 physical); 16379 MB memory; Windows-2025Server-10.0.26100-SP0. `grayling 0.1.7 (protocol 1)`.

`auto`: language model status `{"state": "ready"}`, answers by plan `mix` after 12.2 s.

**Latency, small model alone** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.0 to 1.3; llama-server null; plans {"slm": 15521}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15521 | 24.2 | 34.0 | 74.1 | 164.5 | 33.9 | 84.1 |
| word start (0 letters) | 2881 | 30.2 | 30.3 | 42.3 | 71.8 | 36.7 | 58.1 |
| 1 letter | 2633 | 20.9 | 21.6 | 37.5 | 69.9 | 27.7 | 50.4 |
| 2+ letters | 10007 | 24.7 | 38.3 | 91.6 | 175.9 | 34.8 | 99.6 |

**Cold start, small** (first answer ms; with the language model ms): 1126; 1130; 1119

**Memory, small** ((resident memory, null) in MB: one number, the process's resident size (macOS) or working set (Windows)): host loaded 339 resident; llama-server —; host unloaded 17 resident.

