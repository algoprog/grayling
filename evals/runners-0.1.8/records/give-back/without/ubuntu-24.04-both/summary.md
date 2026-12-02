### out

**Latency, both models** — 8 texts, 870 requests, `grayling 0.1.8 (protocol 1)`; load seen 2.2 to 3.1; llama-server {"model": "Qwen3.5-0.8B-Base-Q8_0.gguf", "threads": 2}; plans {"llm": 552, "mix": 318}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 870 | 55.1 | 88.6 | 238.4 | 610.7 | 56.3 | 239.6 |
| word start (0 letters) | 167 | 88.4 | 100.9 | 212.7 | 305.2 | 89.2 | 214.0 |
| 1 letter | 146 | 107.5 | 92.3 | 166.0 | 312.6 | 108.7 | 167.3 |
| 2+ letters | 557 | 11.6 | 83.9 | 266.1 | 624.2 | 12.7 | 267.2 |

Answered by the small model after a language-model timeout: 0 of 870.


**Cold start, both** (first answer ms; with the language model ms): 856 / 1526; 805 / 1531; 794 / 1509

**Memory, both** (Linux: (RssAnon, RssFile) in MB): host loaded 195 own, 196 mapped; llama-server 1211 own, 784 mapped; host unloaded 128 own, 10 mapped.

