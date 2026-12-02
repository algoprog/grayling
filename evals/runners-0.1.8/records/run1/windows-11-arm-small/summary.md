### out

Cobalt 100; 4 logical cores (4 physical); 16374 MB memory; Windows-11-10.0.26200-SP0. `grayling 0.1.7 (protocol 1)`.

`auto`: language model status `{"state": "ready"}`, answers by plan `mix` after 8.7 s.

**Latency, small model alone** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.0 to 1.1; llama-server null; plans {"slm": 15521}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15521 | 20.4 | 30.2 | 66.3 | 142.7 | 22.6 | 68.7 |
| word start (0 letters) | 2881 | 27.9 | 26.6 | 37.3 | 62.2 | 29.9 | 39.3 |
| 1 letter | 2633 | 19.1 | 18.9 | 29.4 | 62.8 | 21.1 | 31.7 |
| 2+ letters | 10007 | 22.2 | 34.3 | 80.5 | 153.3 | 24.3 | 82.9 |

**Cold start, small** (first answer ms; with the language model ms): 888; 876; 872

**Memory, small** ((resident memory, null) in MB: one number, the process's resident size (macOS) or working set (Windows)): host loaded 300 resident; llama-server —; host unloaded 14 resident.

