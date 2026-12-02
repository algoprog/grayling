### out

**Latency, both models** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.8 to 1.9; llama-server {"model": "Qwen3.5-0.8B-Base-Q8_0.gguf", "threads": 2}; plans {"llm": 9485, "mix": 6035, "slm": 1}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15520 | 51.7 | 83.8 | 215.1 | 535.4 | 52.7 | 216.4 |
| word start (0 letters) | 2881 | 78.9 | 88.0 | 183.6 | 270.9 | 79.8 | 184.7 |
| 1 letter | 2633 | 96.4 | 86.4 | 161.6 | 315.6 | 97.4 | 162.7 |
| 2+ letters | 10006 | 13.3 | 81.9 | 249.1 | 570.7 | 14.1 | 250.2 |

Answered by the small model after a language-model timeout: 1 of 15521.


**Cold start, both** (first answer ms; with the language model ms): 717 / 1497; 793 / 1185; 690 / 1501

**Memory, both** (Linux: (RssAnon, RssFile) in MB): host loaded 199 own, 196 mapped; llama-server 1211 own, 784 mapped; host unloaded 22 own, 10 mapped.

