### out

**Latency, both models** — 8 texts, 870 requests, `grayling 0.1.8 (protocol 1)`; load seen 2.1 to 2.6; llama-server {"model": "Qwen3.5-0.8B-Base-Q8_0.gguf", "threads": 2}; plans {"llm": 552, "mix": 318}

| keys | n | median | mean | p90 | p99 | client median | client p90 |
|---|---:|---:|---:|---:|---:|---:|---:|
| all keys | 870 | 53.3 | 85.6 | 224.0 | 608.7 | 54.5 | 225.0 |
| word start (0 letters) | 167 | 84.5 | 97.1 | 201.0 | 320.6 | 85.3 | 202.0 |
| 1 letter | 146 | 103.8 | 89.6 | 164.5 | 312.1 | 105.1 | 165.7 |
| 2+ letters | 557 | 10.9 | 81.1 | 255.7 | 613.9 | 11.7 | 256.8 |

Answered by the small model after a language-model timeout: 0 of 870.


**Cold start, both** (first answer ms; with the language model ms): 827 / 1508; 792 / 1533; 807 / 1510

**Memory, both** (Linux: (RssAnon, RssFile) in MB): host loaded 205 own, 196 mapped; llama-server 1211 own, 783 mapped; host unloaded 47 own, 10 mapped.

