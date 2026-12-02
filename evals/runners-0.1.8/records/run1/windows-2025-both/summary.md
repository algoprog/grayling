### out

**Latency, both models** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.5 to 1.8; llama-server {"model": "Qwen3.5-0.8B-Base-Q8_0.gguf", "threads": 2}; plans {"llm": 9485, "mix": 6035, "slm": 1}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15520 | 94.5 | 151.5 | 382.8 | 1025.5 | 104.9 | 394.5 |
| word start (0 letters) | 2881 | 147.7 | 155.0 | 312.4 | 478.0 | 152.9 | 325.6 |
| 1 letter | 2633 | 178.0 | 151.4 | 279.0 | 556.6 | 184.0 | 292.3 |
| 2+ letters | 10006 | 19.0 | 150.5 | 473.4 | 1129.7 | 35.0 | 484.3 |

Answered by the small model after a language-model timeout: 1 of 15521.


**Cold start, both** (first answer ms; with the language model ms): 1253 / 2358; 1204 / 2338; 1231 / 2298

**Memory, both** ((resident memory, null) in MB: one number, the process's resident size (macOS) or working set (Windows)): host loaded 246 resident; llama-server 1016 resident; host unloaded 14 resident.

