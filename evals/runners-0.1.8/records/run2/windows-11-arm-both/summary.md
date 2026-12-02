### out

**Latency, both models** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.7 to 1.1; llama-server {"model": "Qwen3.5-0.8B-Base-Q8_0.gguf", "threads": 2}; plans {"llm": 9485, "mix": 6035, "slm": 1}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15520 | 50.9 | 84.0 | 212.4 | 558.0 | 52.9 | 214.7 |
| word start (0 letters) | 2881 | 73.9 | 83.0 | 167.2 | 245.8 | 75.8 | 169.2 |
| 1 letter | 2633 | 91.6 | 80.7 | 148.4 | 289.4 | 93.6 | 150.6 |
| 2+ letters | 10006 | 21.6 | 85.1 | 265.6 | 620.6 | 23.6 | 267.6 |

Answered by the small model after a language-model timeout: 1 of 15521.


**Cold start, both** (first answer ms; with the language model ms): 872 / 1724; 866 / 1718; 872 / 1735

**Memory, both** ((resident memory, null) in MB: one number, the process's resident size (macOS) or working set (Windows)): host loaded 256 resident; llama-server 1244 resident; host unloaded 14 resident.

