### out

**Latency, both models** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.6 to 1.9; llama-server {"model": "Qwen3.5-0.8B-Base-Q8_0.gguf", "threads": 2}; plans {"llm": 9485, "mix": 6035, "slm": 1}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15520 | 51.8 | 88.2 | 221.4 | 585.3 | 53.2 | 222.8 |
| word start (0 letters) | 2881 | 80.3 | 89.2 | 181.5 | 266.7 | 81.7 | 182.8 |
| 1 letter | 2633 | 99.5 | 86.8 | 158.9 | 311.2 | 100.9 | 160.1 |
| 2+ letters | 10006 | 21.9 | 88.3 | 270.9 | 643.4 | 23.3 | 272.4 |

Answered by the small model after a language-model timeout: 1 of 15521.


**Cold start, both** (first answer ms; with the language model ms): 909 / 1810; 912 / 1816; 926 / 1509

**Memory, both** (Linux: (RssAnon, RssFile) in MB): host loaded 200 own, 194 mapped; llama-server 1103 own, 780 mapped; host unloaded 34 own, 8 mapped.

