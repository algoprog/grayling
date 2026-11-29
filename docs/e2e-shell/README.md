# The desktop app's real windows on Linux

`tools/e2e/shell-linux.sh` runs the app (a debug build with the real pages) the way a person meets it and drives its own web view through
WebKitWebDriver: Xvfb 1100 × 800, a session bus, `GRAYLING_FAKE=1` (the engine host's fake brain: it knows a few words), `GRAYLING_HOME` and the
XDG folders in a temporary place, `TAURI_WEBVIEW_AUTOMATION=true` (wry then lets the driver attach). It goes through the welcome and the six pages of Settings
(opened as the tray does it: a second start tells the first), uses each control, and reads back what the app wrote to `desktop.json` and what the host says
(`grayling settings --json`, `grayling status --json`). Every picture is the web view as it drew itself.

```sh
# the pages, the image (Ubuntu 24.04 with WebKitGTK headers, Xvfb, webkit2gtk-driver, fonts), then the build and the run in it
(cd apps/desktop/ui && npm ci && npm run build)
docker build -t gray-shell -f tools/e2e/shell.Dockerfile tools/e2e
docker run --rm --init -u "$(id -u):$(id -g)" -v "$HOME:$HOME" -v /tmp:/tmp -v /usr/local:/usr/local:ro \
  -e HOME -e CARGO_TARGET_DIR=/tmp/gray-target -e RUSTUP_HOME="$HOME/.rustup" -e CARGO_HOME="$HOME/.cargo" \
  -e PATH="$HOME/.cargo/bin:/usr/local/bin:/usr/bin:/bin" -w "$PWD" gray-shell sh -c '
    cargo build -p grayling-host && (cd apps/desktop/src-tauri && cargo build) &&
    tools/e2e/shell-linux.sh /tmp/gray-target/debug/grayling-desktop /tmp/gray-target/debug/grayling docs/e2e-shell/dark dark &&
    tools/e2e/shell-linux.sh /tmp/gray-target/debug/grayling-desktop /tmp/gray-target/debug/grayling docs/e2e-shell/light light'
```
(The Rust toolchain and the cargo cache are the computer's own, mounted; node 22 too. A second run with `light` makes the light pictures.)

`dark/` and `light/` hold the pictures, and each a `result.txt` of what was checked.
