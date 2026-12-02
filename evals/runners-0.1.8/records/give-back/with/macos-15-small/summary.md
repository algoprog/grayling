### out

Apple M1 (Virtual); 3 logical cores (3 physical); 7168 MB memory; macOS-15.8.2-arm64-arm-64bit. `grayling 0.1.8 (protocol 1)`.

`auto`: language model status `{"detail": "This computer has 7.0 GB of memory; the language model needs at least 8 GB", "need_mb": 8192, "state": "memory", "total_mb": 7168}`, answers by plan `slm` after 0.1 s.

**Latency, small model alone** — 8 texts, 870 requests, `grayling 0.1.8 (protocol 1)`; load seen 23.8 to 31.4; llama-server null; plans {"slm": 870}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 870 | 22.7 | 32.1 | 68.4 | 173.2 | 23.8 | 70.1 |
| word start (0 letters) | 167 | 27.3 | 30.3 | 48.4 | 76.3 | 28.5 | 49.9 |
| 1 letter | 146 | 19.7 | 21.8 | 35.1 | 82.0 | 21.3 | 36.6 |
| 2+ letters | 557 | 20.0 | 35.4 | 86.9 | 186.5 | 21.4 | 89.1 |

**Cold start, small** (first answer ms; with the language model ms): 1372; 995; 1060

**Memory, small** ((resident memory, null) in MB: one number, the process's resident size (macOS) or working set (Windows)): host loaded 526 resident; llama-server —; host unloaded 165 resident.

