### out

Cobalt 100; 4 logical cores (4 physical); 16374 MB memory; Windows-11-10.0.26200-SP0. `grayling 0.1.7 (protocol 1)`.

`auto`: language model status `{"state": "ready"}`, answers by plan `mix` after 7.7 s.

**Latency, small model alone** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.0 to 0.5; llama-server null; plans {"slm": 15521}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15521 | 19.1 | 28.5 | 62.1 | 133.4 | 21.2 | 64.2 |
| word start (0 letters) | 2881 | 26.4 | 24.9 | 35.1 | 59.0 | 28.3 | 37.1 |
| 1 letter | 2633 | 18.1 | 17.7 | 27.2 | 54.4 | 20.0 | 29.3 |
| 2+ letters | 10007 | 21.1 | 32.4 | 75.5 | 143.5 | 23.1 | 77.6 |

**Cold start, small** (first answer ms; with the language model ms): 852; 852; 856

**Memory, small** ((resident memory, null) in MB: one number, the process's resident size (macOS) or working set (Windows)): host loaded 341 resident; llama-server —; host unloaded 33 resident.

