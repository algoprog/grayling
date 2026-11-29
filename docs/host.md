# The engine host (crates/grayling-host)

The `grayling` program. A port of Hydor's `server/suggest/*.ts` (service, setup, train, gpu, llm, procs, fit, usage, kept, settings),
which stays the reference for how things behave: the limits, the waiting times, the texts of the states. What differs: it is a
process of its own for all clients (protocol.md), the small model runs inside it (no Python worker), and everything from the network
comes through a child process, `grayling fetch`, so that the host itself opens nothing but loopback addresses.

| Module | What |
|---|---|
| `paths.rs` (grayling-protocol) | folders, the socket |
| `messages.rs`, `client.rs` (grayling-protocol) | the types of protocol.md; a client: `connect_or_start` |
| `lock.rs`, `ipc.rs`, `conn.rs` | the lock, the socket, the connections (tokio) |
| `service.rs` | the state: wanted or not, set up or not, retries, the status, who is connected, ending when idle |
| `worker.rs` | the engine's thread: loading, the queue (one at a time, the newest of each tab), cancelling, unloading after 10 idle minutes |
| `llama.rs` | llama-server: start, health, idle stop, restart |
| `store/` | JSON files written whole (a temporary file, then a rename; 0600): settings, usage, judged (fit), kept, state |
| `pins.rs`, `fetch.rs`, `setup.rs` | in `crates/grayling-fetch` (the host calls `grayling_fetch::run_fetch` for `grayling fetch` and `Setup` for the rest): what is downloaded (sizes and SHA-256); the child, a plan of files on stdin and progress on stdout, which resumes, checks and unpacks; the small model's release, the GGUF, llama.cpp, uv and the Python environments for learning (`python.rs`) |
| `learn.rs`, `gpu.rs`, `procs.rs` | learning runs: texts from the providers, train.py, the device, the swap; processes left behind |
| `adopt.rs` | what an earlier Hydor kept |
| `cli.rs`, `tryit.rs`, `http.rs` | `grayling status`, `stop`, `suggest`, `try`, `http`, `setup`, `learn` |

Rules: no text a person typed is ever logged or written, but for the learning files, which are private and deleted. `host.log` holds
starts, stops and errors (256 KB, one older). Python and uv are fetched by the host (`uv venv --managed-python`), never looked for on
the computer. Environment for tests: `GRAYLING_HOME`, `GRAYLING=off`, `GRAYLING_MODEL_DIR`, `GRAYLING_GGUF`, `GRAYLING_LLAMA_SERVER`,
`GRAYLING_PYTHON`, `GRAYLING_GPUS`, `GRAYLING_NVIDIA_SMI`, `HF_ENDPOINT`.
