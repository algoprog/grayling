# Contributing to Grayling

Thank you for helping. Good first contributions: a program where suggestions look wrong or do not show (say which, on which system),
a program that should be left alone, a language whose suggestions are weak (with examples), a translation of the settings window, a
binding for your favourite language over [the HTTP API](docs/http-api.md).

For anything bigger, open an issue first and say what you would like to change and why.

## Setting up

Rust 1.89 or newer (`rustup` reads `rust-toolchain.toml`), and Node.js 20 or newer for the npm package.

```sh
cargo test --workspace
cargo run -p grayling-host -- try --fake   # a terminal text box, no downloads
cd packages/grayling && npm ci && npm test
```

Tests never need a network, a model or a graphics card. Give a scratch copy its own folder: `GRAYLING_HOME=/tmp/gray cargo run …`.

[docs/design.md](docs/design.md) says how the parts fit, [docs/engine.md](docs/engine.md) how the engine is laid out and checked,
[docs/protocol.md](docs/protocol.md) how programs talk to it, [docs/desktop.md](docs/desktop.md) the app.

## Rules

- **Trust first** (docs/design.md, "Trust"): no keyboard hooks, no key logs, nothing typed in a log, an error or a test fixture, no
  network in the process that sees text. A change that needs an exception needs an issue first.
- `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, and the tests pass.
- Plain words in everything people read.

You sign the [contributor agreement](CLA.md) once, with a comment on your first pull request.
