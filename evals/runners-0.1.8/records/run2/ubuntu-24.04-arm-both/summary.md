### out

**Latency, both models** — 152 texts, 15521 requests, `grayling 0.1.7 (protocol 1)`; load seen 0.6 to 2.1; llama-server {"model": "Qwen3.5-0.8B-Base-Q8_0.gguf", "threads": 2}; plans {"llm": 9485, "mix": 6035, "slm": 1}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 15520 | 50.8 | 86.1 | 215.1 | 574.0 | 51.9 | 216.3 |
| word start (0 letters) | 2881 | 77.2 | 86.6 | 174.2 | 260.5 | 78.3 | 175.4 |
| 1 letter | 2633 | 97.2 | 84.5 | 156.6 | 308.8 | 98.3 | 157.8 |
| 2+ letters | 10006 | 21.6 | 86.3 | 266.1 | 622.5 | 22.7 | 267.3 |

Answered by the small model after a language-model timeout: 1 of 15521.


**Cold start, both** (first answer ms; with the language model ms): 898 / 1834; 939 / 1805; 929 / 1831

**Memory, both** (Linux: (RssAnon, RssFile) in MB): host loaded 203 own, 194 mapped; llama-server 1103 own, 780 mapped; host unloaded 46 own, 8 mapped.

