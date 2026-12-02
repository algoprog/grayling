### out

Apple M1 (Virtual); 3 logical cores (3 physical); 7168 MB memory; macOS-15.8.2-arm64-arm-64bit. `grayling 0.1.8 (protocol 1)`.

`auto`: language model status `{"detail": "This computer has 7.0 GB of memory; the language model needs at least 8 GB", "need_mb": 8192, "state": "memory", "total_mb": 7168}`, answers by plan `slm` after 0.1 s.

**Latency, small model alone** — 8 texts, 870 requests, `grayling 0.1.8 (protocol 1)`; load seen 21.3 to 29.0; llama-server null; plans {"slm": 870}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 870 | 23.6 | 33.3 | 74.7 | 168.2 | 24.8 | 76.5 |
| word start (0 letters) | 167 | 30.2 | 31.1 | 45.0 | 78.9 | 31.4 | 48.4 |
| 1 letter | 146 | 19.6 | 21.4 | 35.0 | 75.4 | 21.4 | 36.7 |
| 2+ letters | 557 | 20.9 | 37.0 | 89.8 | 200.1 | 22.1 | 91.2 |

**Cold start, small** (first answer ms; with the language model ms): 1225; 974; 1141

**Memory, small** ((resident memory, null) in MB: one number, the process's resident size (macOS) or working set (Windows)): host loaded 473 resident; llama-server —; host unloaded 287 resident.

