### out

**Latency, both models** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.6 to 1.3; llama-server {"model": "Qwen3.5-0.8B-Base-Q8_0.gguf", "threads": 2}; plans {"llm": 9485, "mix": 6035, "slm": 1}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15520 | 71.5 | 118.8 | 298.9 | 811.2 | 77.2 | 306.9 |
| word start (0 letters) | 2881 | 109.6 | 120.4 | 241.9 | 362.5 | 118.3 | 248.9 |
| 1 letter | 2633 | 129.9 | 113.8 | 210.3 | 414.5 | 134.4 | 219.4 |
| 2+ letters | 10006 | 16.9 | 119.6 | 380.8 | 897.9 | 32.0 | 386.1 |

Answered by the small model after a language-model timeout: 1 of 15521.


**Cold start, both** (first answer ms; with the language model ms): 1223 / 2193; 1232 / 2201; 1240 / 2254

**Memory, both** ((resident memory, null) in MB: one number, the process's resident size (macOS) or working set (Windows)): host loaded 288 resident; llama-server 1093 resident; host unloaded 14 resident.

