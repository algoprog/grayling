### out

AMD EPYC 9V74 80-Core Processor; 4 logical cores (2 physical); 16379 MB memory; Windows-2025Server-10.0.26100-SP0. `grayling 0.1.7 (protocol 1)`.

`auto`: language model status `{"state": "ready"}`, answers by plan `mix` after 5.2 s.

**Latency, small model alone** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.0 to 0.7; llama-server null; plans {"slm": 15521}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15521 | 20.4 | 29.7 | 66.2 | 150.0 | 24.5 | 69.6 |
| word start (0 letters) | 2881 | 28.0 | 27.2 | 37.8 | 64.8 | 30.3 | 44.3 |
| 1 letter | 2633 | 19.0 | 19.0 | 31.9 | 63.9 | 21.1 | 39.0 |
| 2+ letters | 10007 | 20.8 | 33.3 | 81.1 | 160.2 | 25.4 | 84.5 |

**Cold start, small** (first answer ms; with the language model ms): 1060; 1045; 1126

**Memory, small** ((resident memory, null) in MB: one number, the process's resident size (macOS) or working set (Windows)): host loaded 345 resident; llama-server —; host unloaded 17 resident.

