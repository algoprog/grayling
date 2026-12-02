# Grayling desktop app

The tray app: `src-tauri` is the shell (Rust, Tauri 2.13), `ui` the pages of its two windows (Vite, TypeScript, Preact), `scripts` what builds
and checks them. They meet in [docs/desktop-ui.md](../../docs/desktop-ui.md); [docs/notes-shell.md](../../docs/notes-shell.md) says what the
shell does, why, and what is not known.

| Folder | What |
|---|---|
| `src-tauri/src` | the shell: `core` (the state), `host` (the connection to the engine host), `engine` (the loop on macOS and Windows), `tray`, `panes` (the windows), `commands` (what the pages call), `updates`, `autostart`, `programs`, `bagview`, `input` (Linux's input source), `predictions` (macOS' own grey words), `problems`, `crashlog`, `urls`, `args`, `words` (the tray's words in eight languages) |
| `src-tauri/tauri.conf.json` | the app: identifier `com.algoprog.grayling`, product name Grayling, program `grayling-desktop`, the CSP; `tauri.{macos,windows,linux}.conf.json` add what each system packages |
| `src-tauri/capabilities` | what the pages may call: their own commands, listening to events, closing their window; nothing else |
| `src-tauri/icons` | the app's icons and the tray's, made from `brand/*.svg` by `tools/icons` (committed) |
| `scripts/stage-program.mjs` | puts the `grayling` program (and on Linux `grayling-ibus`) where the bundler looks for it |
| `scripts/check-cross.sh` | `cargo clippy` of the app for macOS and Windows from any computer |
| `../../packaging` | the Microsoft Store package (`msix`), the Homebrew cask and the winget manifests (templates filled at release) |
| `../../tools/smoke` | the smoke test of the packaged app, run by the release workflow on each system |

The app is **not** a member of the root Cargo workspace (`exclude` there): it needs WebKitGTK on Linux, and `cargo test --workspace` must run
without it. It has a workspace and a `Cargo.lock` of its own.

## Building it

Everything is run in `apps/desktop/src-tauri` unless it says otherwise.

```sh
# 1. the pages (a debug build of the shell makes a stand-in page when there are none: it checks the commands, the events and the CSP)
(cd ../ui && npm ci && npm run build)

# 2. the engine host and the input method, where the bundler looks for them (macOS, Windows: binaries/grayling-<target>[.exe];
#    Linux: binaries/linux/grayling and grayling-ibus)
node ../scripts/stage-program.mjs --target "$(rustc -vV | sed -n 's/^host: //p')"

# 3. a package: .app and .dmg on macOS, a setup program on Windows, AppImage, deb and rpm on Linux
npx @tauri-apps/cli@2.13.0 build --target "$(rustc -vV | sed -n 's/^host: //p')"
```

For work on the shell itself `cargo run` is enough (`GRAYLING_WEB_CONSOLE=1` on Linux writes the pages' console to the terminal; `grayling-desktop --version` says whether the pages are the real ones) (it finds `grayling` beside itself if you built `cargo build -p grayling-host` into the same
target folder, else on the PATH, else `GRAYLING_PROGRAM`). `GRAYLING_FAKE=1` gives the engine host a brain that needs no models;
`GRAYLING_HOME` moves the data folder (and the socket) away from the person's own.

On **Linux** the build needs the WebKitGTK headers: `sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev
librsvg2-dev libxdo-dev`. Without root, `apt-get download` the same `-dev` packages and what they need, `dpkg -x` them into a folder, and
point `PKG_CONFIG_PATH`, `LIBRARY_PATH` and `LD_LIBRARY_PATH` at it.

## Checking it

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test       # this system
./scripts/check-cross.sh                                                           # macOS (both) and Windows (gnu, msvc x64 and arm64), clippy only
tools/smoke/desktop-smoke.sh <grayling-desktop> <grayling>                          # a packaged app (repository root)
```

## Updates

The app updates itself (`tauri-plugin-updater`, from `latest.json` of the latest GitHub release) where it can: macOS and Windows installed from
the download, and the AppImage. The updater is **built in only when the build has a key to check what it downloads**: the public half is
`plugins.updater.pubkey` of `tauri.conf.json`, empty in the repository; the release workflow puts in the repository variable
`TAURI_UPDATER_PUBKEY` and signs the files with the secret `TAURI_SIGNING_PRIVATE_KEY`. Make the pair once with
`npx @tauri-apps/cli@2.13.0 signer generate -w grayling-updater.key`. The Microsoft Store's copy and the deb and rpm packages are updated by their
own systems, and the page says so (`update_by` of the state).

**Automatically, by default** (the setting `check_updates`, "Update automatically"): a look a minute after the start and then every four hours, the download at
once (`--updates download`; the package waits in `<data>/update`), and the installation (`--updates install`, then the app starts again hidden, as at sign-in) when
nobody has typed for five minutes and no window of the app is in use. The plan is `crates/grayling-app/src/updating.rs` (pure, tested with the times passed in);
docs/desktop.md, "Updates", says it all. The tests of it are `tools/e2e/update.sh` and `update.ps1` (the last part of each).
