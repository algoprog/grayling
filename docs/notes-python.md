# The Python package: notes

What `bindings/python` is, the choices made while making it, and what is open. (The package itself: `bindings/python/README.md`.)

## What it is

- `grayling` on PyPI: a PyO3 extension (`grayling._grayling`, abi3, Python 3.9+) over `crates/grayling` (the engine) and
  `crates/grayling-protocol` (the client of the engine host), and a small Python layer (`python/grayling`: errors, `download()`, the
  command line, the type stubs and `types.py`).
- The wheel has **no TLS and no HTTP client**: `download()` is `urllib`. The extension depends on `grayling`, `grayling-pins`,
  `grayling-protocol`, `pyo3`, `serde_json` and `sha2`; `cargo tree -i ring` finds nothing.
- It is outside the workspace members (`exclude` in the root `Cargo.toml`), with a `Cargo.lock` of its own, like `apps/desktop/src-tauri`.

## Choices

- **The pins moved into a crate of their own** (`crates/grayling-pins`, from `crates/grayling-fetch/src/pins.rs`, by `git mv`).
  `grayling-fetch` has `pub use grayling_pins as pins`, so every `grayling_fetch::pins::…` path is as it was; the two folder-name
  prefixes (`suggest-49m-`, `qwen3.5-0.8b-base-`) and `folder_name()` moved there too, so that Rust and Python name the cache folders from
  one place. The thresholds (`calibration`, `calibration_marg`), the file list with sizes and SHA-256, and the revisions reach Python as
  `grayling.pins()` (JSON from Rust); nothing is copied. The alternative, a `build.rs` that reads `pins.rs` from outside the crate, would
  break the sdist (the file is not in the crate's folder).
- **JSON through Python's own `json` module**, in both directions: a dict is dumped, parsed by serde into the engine's `Request`, and the
  `Answer` goes back the same way. A few microseconds against a 30 ms suggestion, and nothing to keep in step with `api.rs`.
- **A misspelled field is an error** (`presicion=`), unlike the engine, which ignores unknown fields on purpose (the protocol does, so that
  old and new programs talk). A request is a developer's code here, not a message from another program.
- **"The pinned release" is told by its `calibration.json`'s SHA-256** (the pinned file's), not by the folder's name: a copy of the release
  anywhere (the Hydor cache, a mirror, a folder under another name) gets its thresholds. Another folder gets none of the app's thresholds
  (the host does the same with `GRAYLING_MODEL_DIR`, and measures such a folder as `greedy`). Here `word_conf` stays `"marg"` by default, as
  asked, so for another folder `calibration_marg=` or `word_conf="greedy"` is needed for `theta` to mean what it says (the README says so).
- **Exceptions are Python classes** (`_errors.py`), raised from Rust by name: `RequestError` is also a `ValueError`; `HostError` has the
  protocol's `code`; `HostUnavailable` (a `HostError` with no code) is "no host, closed, or no answer". `download()` raises `DownloadError`.
- **`Client.connect` finds the program itself** (`program=`, `GRAYLING_BIN`, `<data>/bin/<version>/`, the PATH), asks it its version
  (`grayling version`) and hands an older host over to it, as the Node client does. The wheel does not carry the program (about 10 MB a
  system, and the apps and `npm` already do); with no program and no host the error says where to get one.
- **`download()` takes the host's cache folder** (`Paths::resolve().cache`, through `grayling.paths()`), writes `.complete` with the revision
  as the host does, and fetches all 14 files (the replay files too: the host counts them as needed). It follows the fetch child's rules:
  https only (http to loopback for tests), every redirect checked, `.part` files resumed with `Range`, size and SHA-256 checked before the
  rename, three tries, 200 MB of disk kept free, `User-Agent: grayling` and nothing else about the caller.
- **No cancel** in `Engine.suggest`: a request takes about 30 ms. (The engine's `Cancel` is there if a use turns up.)
- **The fake host in the tests listens on a Unix socket**, so those tests are skipped on Windows; the real program with `GRAYLING_FAKE=1`
  covers the named pipe there (CI builds the program and sets `GRAYLING_TEST_PROGRAM`).
- **The version** is the crate's (`bindings/python/Cargo.toml`, which maturin reads); `release.yml` refuses a release whose tag, workspace,
  desktop app, npm package and Python crate disagree.

## Publishing

- `publish.yml`'s PyPI job did not use trusted publishing (it built from source with `PYPI_API_TOKEN`); it now downloads the wheels and the
  sdist from the release and uploads them with `pypa/gh-action-pypi-publish` (`id-token: write`, environment `pypi`). It runs when the
  repository variable `PYPI_TRUSTED_PUBLISHING` is `true` or the secret `PYPI_API_TOKEN` is set (the token, when there is one, is used).

## Open

- **PyPI side**: the project `grayling` does not exist on PyPI yet (the name was free on 29 November 2026). A trusted publisher has to be
  registered for it (owner `algoprog`, repository `grayling`, workflow `publish.yml`, environment `pypi`; a "pending publisher" makes the
  project on its first upload), the GitHub environment `pypi` created, and the variable `PYPI_TRUSTED_PUBLISHING` set to `true`.
- **A `grayling` program from Python**: `pip install grayling` gives the engine in the process, not the host. Whether to ship the program
  as a second wheel (`grayling-host`, a `py3-none-<platform>` wheel holding the executable) so that `Client.connect()` works after
  `pip install grayling[host]` is a product question; the finder already looks at `GRAYLING_BIN` and `<data>/bin/<version>/`.
- **Two processes downloading at once** into one cache write the same `.part`; the Node client takes a lock file for that, this one does not.
- **Free-threaded Python (3.13t, 3.14t)** is not covered by the `abi3-py39` wheel (it takes the regular GIL builds); a build for it would be
  a second set of wheels, not tried.
- **Async API**: only the note in the README (`asyncio.to_thread`). An `AsyncClient` would be the same calls on the thread pool.
