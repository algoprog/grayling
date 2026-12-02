### out

Apple M1 (Virtual); 3 logical cores (3 physical); 7168 MB memory; macOS-15.8.2-arm64-arm-64bit. `grayling 0.1.7 (protocol 1)`.

`auto`: language model status `{"detail": "This computer has 7.0 GB of memory; the language model needs at least 8 GB", "need_mb": 8192, "state": "memory", "total_mb": 7168}`, answers by plan `slm` after 0.1 s.

**Latency, small model alone** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 3.1 to 86.2; llama-server null; plans {"slm": 15521}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15521 | 23.7 | 32.2 | 68.3 | 150.0 | 25.2 | 69.9 |
| word start (0 letters) | 2881 | 27.8 | 29.0 | 43.0 | 71.9 | 29.3 | 44.7 |
| 1 letter | 2633 | 19.9 | 21.0 | 35.9 | 68.3 | 21.3 | 37.4 |
| 2+ letters | 10007 | 24.6 | 36.0 | 82.8 | 163.2 | 26.1 | 84.3 |

**Cold start, small** (first answer ms; with the language model ms): 875; 692; 707

**Memory, small** ((resident memory, null) in MB: one number, the process's resident size (macOS) or working set (Windows)): host loaded 524 resident; llama-server —; host unloaded 338 resident.

