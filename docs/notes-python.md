# Notes: the Python package (`bindings/python`)

For maintainers. The package's own documentation is `bindings/python/README.md`; this file keeps why it is built as it is and what is not
done.

## What it is, and where the code is

`grayling` on PyPI: a PyO3 extension (`grayling._grayling`, abi3, Python 3.9+) over `crates/grayling` (the engine) and
`crates/grayling-protocol` (the
client of the engine host), and a small Python layer in `bindings/python/python/grayling` (errors, `download()`, the command line, the type
stubs and
`types.py`).

- The wheel has **no TLS and no HTTP client**: `download()` is `urllib`. The extension depends on `grayling`, `grayling-pins`,
  `grayling-protocol`,
  `pyo3`, `serde_json` and `sha2`; `cargo tree -i ring` finds nothing.
- The crate is outside the workspace (`exclude` in the root `Cargo.toml`: it needs Python's headers) with a `Cargo.lock` of its own, like
  `apps/desktop/src-tauri`.
- The version is the crate's (`bindings/python/Cargo.toml`, which maturin reads); `release.yml` refuses a release whose tag, workspace,
  desktop app, npm
  package and Python crate disagree.

## Why it is done this way

- **The pins are a crate of their own** (`crates/grayling-pins`), re-exported by `grayling-fetch` as `pins`. The thresholds (`calibration`,
  `calibration_marg`), the file list with sizes and SHA-256, the revisions and the two cache-folder-name prefixes (`suggest-49m-`,
  `qwen3.5-0.8b-base-`,
  `folder_name()`) live there so that Rust and Python name the cache folders from one place, and reach Python as `grayling.pins()` (JSON
  from Rust),
  never copied. A `build.rs` reading `pins.rs` from outside the crate would break the sdist.
- **JSON through Python's own `json` module**, in both directions: a dict is dumped, parsed by serde into the engine's `Request`, and the
  `Answer` goes
  back the same way. A few microseconds against a 30 ms suggestion, and nothing to keep in step with `api.rs`.
- **A misspelled field is an error** (`presicion=`, `RequestError`, also a `ValueError`), unlike the engine, which ignores unknown fields on
  purpose so that
  old and new programs talk. A request is a developer's code here, not a message from another program.
- **"The pinned release" is told by its `calibration.json`'s SHA-256**, not by the folder's name: a copy anywhere (the Hydor cache, a
  mirror, a folder under
  another name) gets its thresholds. Another folder gets none of the app's thresholds (the host does the same with `GRAYLING_MODEL_DIR` and
  measures such a
  folder as `greedy`). `word_conf` stays `"marg"` by default, so for another folder `calibration_marg=` or `word_conf="greedy"` is needed
  for `theta` to
  mean what it says (the README says so).
- **Exceptions are Python classes** (`_errors.py`), raised from Rust by name: `RequestError`; `HostError` with the protocol's `code`;
  `HostUnavailable` (a
  `HostError` with no code: no host, closed, or no answer); `DownloadError`.
- **`Client.connect` finds the program itself** (`program=`, `GRAYLING_BIN`, `<data>/bin/<version>/`, the PATH), asks it its version
  (`grayling version`)
  and hands an older host over to it, as the Node client does. The wheel does not carry the program (about 10 MB a system, and the apps and
  `npm`
  already do); with no program and no host the error says where to get one. `Client` and `grayling try` connect again by themselves when the
  host is
  replaced or killed (`grayling_protocol::Kept`).
- **`download()` takes the host's cache folder** (`Paths::resolve().cache`, through `grayling.paths()`), writes `.complete` with the
  revision as the host
  does, and fetches all 14 files (the replay files too: the host counts them as needed). It follows the fetch child's rules: https only
  (http to loopback
  for tests), every redirect checked, `.part` files resumed with `Range`, size and SHA-256 checked before the rename, three tries, 200 MB of
  disk kept
  free, `User-Agent: grayling` and nothing else about the caller.
- **No cancel** in `Engine.suggest`: a request takes about 30 ms (the engine's `Cancel` is there if a use turns up). No async API:
  `asyncio.to_thread`
  (README); an `AsyncClient` would be the same calls on the thread pool.

## How it is tested

`pytest` in `bindings/python` (README: "Building and testing"; `.github/workflows/python.yml` on Linux, macOS and Windows): the tiny golden
models against
the Python engine's answers, two threads at once, errors, the client against a fake host, the real program with `GRAYLING_FAKE=1`
(`GRAYLING_TEST_PROGRAM`), and `download()` against a local server. The fake host listens on a Unix socket, so those tests are skipped on
Windows; the
real program covers the named pipe there. With the real release (`GRAYLING_REAL_RELEASE`, `GRAYLING_REAL_JSON`) they also check the model
card's seven
texts and the answers on real requests.

## Publishing

`publish.yml` downloads the wheels and the sdist from the GitHub release and uploads them with `pypa/gh-action-pypi-publish` (`id-token:
write`,
environment `pypi`). It runs when the repository variable `PYPI_TRUSTED_PUBLISHING` is `true` or the secret `PYPI_API_TOKEN` is set (the
token is used
when there is one).

## Known limits and open questions

- **PyPI side, once**: the project `grayling` did not exist on PyPI on 29 November 2026. A trusted publisher has to be registered for it
  (owner `algoprog`,
  repository `grayling`, workflow `publish.yml`, environment `pypi`; a "pending publisher" makes the project on its first upload), the
  GitHub environment
  `pypi` created, and `PYPI_TRUSTED_PUBLISHING` set to `true`.
- `pip install grayling` gives the engine in the process, not the host. Shipping the program as a second wheel (`grayling-host`, a
  `py3-none-<platform>`
  wheel holding the executable) so that `Client.connect()` works after `pip install grayling[host]` is a product question; the finder
  already looks at
  `GRAYLING_BIN` and `<data>/bin/<version>/`.
- Two processes downloading at once into one cache write the same `.part`; the Node client takes a lock file for that, this one does not.
- Free-threaded Python (3.13t, 3.14t) is not covered by the `abi3-py39` wheel; a build for it would be a second set of wheels, not tried.
