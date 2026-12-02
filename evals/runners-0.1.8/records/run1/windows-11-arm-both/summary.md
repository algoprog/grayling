### out

**Latency, both models** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.7 to 1.9; llama-server {"model": "Qwen3.5-0.8B-Base-Q8_0.gguf", "threads": 2}; plans {"llm": 9485, "mix": 6035, "slm": 1}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15520 | 51.4 | 84.5 | 213.6 | 566.4 | 53.4 | 215.6 |
| word start (0 letters) | 2881 | 74.7 | 83.5 | 168.5 | 246.6 | 76.7 | 170.8 |
| 1 letter | 2633 | 91.7 | 81.4 | 149.8 | 296.1 | 93.7 | 151.9 |
| 2+ letters | 10006 | 21.5 | 85.6 | 267.0 | 622.9 | 23.7 | 269.1 |

Answered by the small model after a language-model timeout: 1 of 15521.


**Cold start, both** (first answer ms; with the language model ms): 884 / 1715; 867 / 1715; 882 / 1730

**Memory, both** ((resident memory, null) in MB: one number, the process's resident size (macOS) or working set (Windows)): host loaded 252 resident; llama-server 1241 resident; host unloaded 13 resident.

