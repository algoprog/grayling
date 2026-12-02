### out

Apple M1 (Virtual); 3 logical cores (3 physical); 7168 MB memory; macOS-15.8.2-arm64-arm-64bit. `grayling 0.1.7 (protocol 1)`.

`auto`: language model status `{"detail": "This computer has 7.0 GB of memory; the language model needs at least 8 GB", "need_mb": 8192, "state": "memory", "total_mb": 7168}`, answers by plan `slm` after 0.2 s.

**Latency, small model alone** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 2.2 to 76.8; llama-server null; plans {"slm": 15521}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15521 | 24.4 | 33.2 | 71.3 | 152.0 | 25.8 | 72.8 |
| word start (0 letters) | 2881 | 27.6 | 29.2 | 43.6 | 74.8 | 29.1 | 45.2 |
| 1 letter | 2633 | 19.6 | 21.4 | 36.9 | 73.6 | 21.1 | 38.6 |
| 2+ letters | 10007 | 25.0 | 37.4 | 86.6 | 168.4 | 26.5 | 88.3 |

**Cold start, small** (first answer ms; with the language model ms): 1223; 768; 1041

**Memory, small** ((resident memory, null) in MB: one number, the process's resident size (macOS) or working set (Windows)): host loaded 530 resident; llama-server —; host unloaded 344 resident.

