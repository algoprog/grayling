# Notes on the desktop app's shell (`apps/desktop/src-tauri`)

What was run, and where. The shell has been built and run on Linux (the container of docs/e2e-shell, with the real pages, and on GitHub's
computers), and on macOS and Windows in the workflows of `.github/workflows` (release, e2e-windows, e2e-macos, e2e-update). `cargo clippy` for the
five targets is `apps/desktop/scripts/check-cross.sh`. What each workflow proves is in its header; this file keeps what was chosen and what is open.

## What is where

[apps/desktop/README.md](../apps/desktop/README.md) has the table of files and how to build. The shape: `core.rs` holds the state and makes the
`AppState`; `host.rs` is the app's own connection to the engine host; `engine.rs` runs the loop of `grayling-app` (macOS, Windows) and
watches it; `tray.rs`, `panes.rs` (the windows), `commands.rs` are the parts the person meets; `lib.rs` wires them (plugins, the single
instance, the supervisor thread that looks after everything once a second).

## Choices

* **The contract with the pages** ([desktop-ui.md](desktop-ui.md)) is kept as written. Additions, for the pages to use or ignore:
  * `AppState.update_by`: `app` (the app updates itself), `store` (the Microsoft Store does), `package` (deb, rpm: the package manager does),
    `none` (a build without the updater's key). The page says how the copy is updated from it.
  * Windows are labelled `welcome` and `settings` and load `index.html?window=<label>[&page=<page>]` (pages: `general`, `suggestions`,
    `programs`, `learning`, `model`, `about`); `show { page }` goes to an open Settings window. The pages under `apps/desktop/ui` already read both.
  * `bag_list` ids are `<bag>:<index>:<hash>` strings; `bag_delete` looks the sentence up again by bag and hash (a deletion shuffles a bag).
  * `try_suggest` answers `null` while the host loads (its `starting`) and when it has nothing; a failure is an error string.
  * `open_url` allows `https://github.com/algoprog…`, `huggingface.co` and `algoprog.com` (with `www.`) and nothing else (`urls.rs`, tested
    against look-alike hosts, userinfo, ports, other schemes).
  * Every command takes snake_case argument names (`small_only`, as the contract writes them).
* **The app's connection to the host** is client `desktop` with the instance of the program that counts: `""` on macOS and Windows (the loop's
  own), `ibus` on Linux (the input method's), because the host keeps counts for each client and instance and Settings shows "this client's".
  The brief suggested an instance `app`; that would have shown zeros. It watches `state` and `claims` and **claims its own windows**
  (`com.algoprog.grayling`, `grayling-desktop`), so that the loop leaves the try-it box and the settings alone.
* **The loop starts when the welcome is finished** (`welcomed`), not when the permission is given: the loop's first request of the engine
  would start the downloads, which belong to `set_up_models` (with the person's choice of the small download) or to what follows the
  welcome. On macOS the permission can be asked for before the loop runs (`ask_permission` calls the system's prompt itself).
* **`set_up_models({ small_only })`** turns the host's `llm` setting `off` (about 0.3 GB, the small model alone), then `warm`s the host, which
  starts the set-up. A later `set_up_models({ small_only: false })` in the same run turns it back to `auto`. There is no other way in the protocol
  to ask for the small download; the Model page shows it as "Off" and the person can turn it on.
* **Autostart**: on at the first start (the first run before the welcome is finished), then the person's choice in `desktop.json` and the system
  (a Login Item through a LaunchAgent, the Run key, an XDG entry; the Store's copy: the manifest's startup task through
  `Windows.ApplicationModel.StartupTask`). The Linux packages carry `/etc/xdg/autostart/grayling-desktop.desktop`; turning it off writes the person's
  own entry with `Hidden=true`, turning it on removes that. The AppImage uses the plugin's entry. A start at sign-in is `--hidden` (the Store's
  startup task passes no arguments: the app asks Windows how it was activated). A start by hand with nothing running opens the welcome, or Settings.
* **The tray**: macOS a black template icon, Windows a white or black fish by the taskbar's theme (`SystemUsesLightTheme`, read every 3 s), Linux the
  coloured mark; normal, hollow (paused or off) and with a dot (setting up or learning). The menu is as docs/desktop-ui.md says. "Pause until
  tomorrow" is until 6 in the morning, local time (`tray::tomorrow_ms`, the one function the pages' `pause({ minutes: -2 })` uses too). "Leave out <program>" needs the program in front, which only macOS and Windows tell (a thread reads
  its name once a second, never anything else); on Linux the item is not in the menu. The words are in eight languages (`words.rs`; keys are the English
  sentences, as in the pages' dictionaries; a test checks every sentence has every language and the same `{n}`/`{name}`).
* **Problems** (once each, in plain words, in the person's language): a hotkey another program holds (Windows `Problem::HotkeyTaken`, macOS
  `hotkey_refused`), an elevated program, UI Automation unavailable, the overlay, the lock screen (kept in `problems` but not shown in the tray:
  it is by design), a hung program (same), the loop given up after five faults in ten minutes, autostart that could not be set; and, made from the
  state: the permission missing, the input source missing, the host not running.
* **Crash safety** (`crashlog.rs`): a panic writes one line to `<data>/app.log` (256 KB, one older copy): the time, the version, the system, the thread's
  name and `file:line:column` of the place in the source, never the message. Nothing is uploaded.
* **Capabilities** give the pages: `core:event:allow-listen`, `allow-unlisten`, `core:window:allow-close` and `allow-<command>` for each of the
  22 commands (the build script lists them, so that a command not on the list cannot be called at all). No plugin permission is given: the opener,
  the autostart plugin and the updater are used from Rust only.
* **CSP**: `default-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none';
  frame-ancestors 'none'`, the pages' own. No inline script or `<style>`, and no `style` attribute either: the pages set styles through the CSSOM. No fonts,
  images or anything else from outside. `freezePrototype` stays on; the pages are built to work with it (docs/notes-ui.md).
* **What the pages get beyond the contract** (round two): a program's `why` is a code (`programs.rs`), a problem has `name` beside `kind` and `text`, the host's status
  carries `setup` and `memory` as it is, `check_updates` is a setting (the updater looks once a day only when it is on), `pause` takes -2 for "until tomorrow".
  The settings window is at least 480 wide. `GRAYLING_WEB_CONSOLE=1` (Linux) writes the web view's console to the terminal. `--version` says `(pages: real)`.
* **The real pages in the real window** (Linux): `tools/e2e/shell-linux.sh` drives the app's web view with WebKitWebDriver (`TAURI_WEBVIEW_AUTOMATION=true`; wry
  lets the driver attach) under Xvfb, with the fake brain, through the welcome and all six pages, and reads back `desktop.json` and the host's settings. The container is
  `tools/e2e/shell.Dockerfile` (the host's Rust toolchain mounted). Pictures and result: `docs/e2e-shell`.
* **The Windows installer** (NSIS, per user, `asInvoker`) offers English, German, Spanish, French, Brazilian Portuguese, Japanese and Chinese: Tauri's NSIS has no Greek, so the installer is English there (the app is Greek).
* **The file dialog** of "Add a program…" is `rfd` directly: `tauri-plugin-dialog` 2.8 needs an `rfd` whose `gtk-sys` conflicts with Tauri 2.13's gtk 0.19.
* **Linux**: no loop in the app. `input` of the state comes from `grayling-ibus status --json` (added for this: `apps/ibus/src/setup.rs::status_json`),
  `set_up_input_source` runs `grayling-ibus setup` (`--remove` with `remove`). The AppImage cannot be found by IBus at a path that changes at each
  start, so for it the two programs are copied to `~/.local/lib/grayling` first and `setup --user` runs from there (not run).
* **The Linux packages** carry `/usr/lib/grayling/{grayling,grayling-ibus}`, `/usr/share/ibus/component/grayling.xml` (the file of `apps/ibus/data`),
  the desktop file (its `Exec` is `grayling-desktop --settings`), icons in `hicolor` (the IBus component's icon is `grayling`), and the autostart entry; the
  deb recommends `ibus`. Tauri also puts a small gstreamer plugin in the deb (`usr/lib/Grayling/gstreamer-1.0`); there is no switch for that.
* **Release** (`.github/workflows/release.yml`, `publish.yml`): see the header of each. The updater's files are signed **last**, with `tauri signer sign` on the
  final file (a signature is over the bytes, and SignPath changes the installer): the build runs with `createUpdaterArtifacts` off. macOS: the certificate is
  imported into a keychain of the job by `.github/actions/macos-keychain` and the identity found in it, so that no variable of Tauri's for the identity is
  needed; Tauri is given `APPLE_ID`, `APPLE_PASSWORD` (our `APPLE_APP_SPECIFIC_PASSWORD`) and `APPLE_TEAM_ID` and notarizes and staples.

## Open

1. **The updater's key pair** does not exist. `npx @tauri-apps/cli@2.13.0 signer generate -w grayling-updater.key`; the private key and its password go
   to the secrets `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, the public key to the repository variable `TAURI_UPDATER_PUBKEY`.
   Until then the app is built without an updater and there is no `latest.json`.
2. **SignPath** (Windows): the step needs the variables `SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_SIGNING_POLICY_SLUG`, and an
   artifact configuration on SignPath's side that signs the one `.exe` inside the uploaded artifact. Only the **setup program** is signed, not the
   `grayling-desktop.exe` and `grayling.exe` inside it (the bundler packs them before anything can sign them; Tauri's `signCommand` could do it per
   file). SmartScreen and Defender judge the installer first.
3. **The windows-11-arm runner** is used to build and smoke-test the arm64 app natively. If NSIS under emulation or the runner's image misses something,
   build it on `windows-2025` with `--target aarch64-pc-windows-msvc` instead (the smoke test then cannot run it).
4. **The packaged smoke tests on macOS and Windows** (`desktop-smoke.sh`, `desktop-smoke.ps1`) are untested outside Linux. Likely trouble: Tauri's NSIS
   installation folder (`%LOCALAPPDATA%\Grayling` is assumed), a first start that shows a window although `--hidden` is given (it should not), the host's
   socket path on macOS in a runner's temporary folder.
5. **The tray** was not seen on any system (no status notifier under Xvfb). Unsure: whether the template icon's size is right on macOS (64 px, drawn
   at the menu bar's height), the Windows icon's crispness at 150% scaling, GNOME needing an AppIndicator extension, and Linux delivering no click
   events (the menu opens on any click, so the left click that opens Settings on Windows is the menu's "Settings…" there).
6. **The macOS reporter** (`grayling_macos::set_reporter`) makes every system report be built and passed to a closure that looks at its kind and drops
   it: the cost is one allocation per report, on each read. If the profile shows it, the system could report only `hotkey_refused` and `armed` when asked.
7. **MSIX**: `build-msix.ps1` was not run. The package has no `resources.pri`, so the manifest's strings are literal; the Store takes the languages from the
   `Resources` list. The icon tiles are made from `brand/icon.svg` (full tile; Store tiles usually want transparent padding).
8. **Homebrew and winget**: the tap repository and the first winget submission have to be made by hand once. The cask's `zap` list names
   `~/Library/LaunchAgents/Grayling.plist`, which is what `auto-launch` writes for the app name; check it on a Mac.
9. The **ibus input method** is not started by the app; on a computer that has IBus but not the packages' component file, `set_up_input_source` can only
    explain (`grayling-ibus setup` asks `pkexec` for the system folder, else writes the person's own and wants a log-out).

## Updates, and how they were proved

`.github/workflows/e2e-update.yml` (dispatch, and pushes to the branch `e2e-update`), `tools/e2e/update.sh` (Linux AppImage, macOS `.app`) and
`tools/e2e/update.ps1` (Windows). The app is built as 0.1.0 and 0.1.1 (`tools/e2e/update-build.sh|ps1`: the version set in both Cargo.toml files, so that the
engine host says it too), unsigned, with the real pages, a throwaway key made in the job and an overlay for the updater (`pubkey`,
`http://127.0.0.1:8899/latest.json`, `dangerousInsecureTransportProtocol`). `latest.json` is made by `tools/release/latest-json.mjs --base-url`, and served by
`tools/e2e/update-server.mjs`, which can send everything, a wrong signature, a file cut at 60 %, or a file that stops at 30 % (the mode is read from a file at each
request). A second client (`tools/e2e/update-holder.mjs`, the Node client as `other`) holds the engine host; `tools/e2e/update-probe.mjs` asks it about itself.

* **The test hooks** (`updates::test_hook`, `stall_limit`) are honoured only with `GRAYLING_FAKE=1`: `GRAYLING_TEST_UPDATE=install` (look, and install, three seconds
  after the start; what happens is written to `app.log` as `update-test …` lines with the words the page would show) and `GRAYLING_TEST_UPDATE_STALL=<s>`
  (how long a download may stand still; 180 s in the product).
* **What is checked** is in the header of `update.sh`. Refused (a wrong signature, a truncated file, a stalled download, no server): 0.1.0 goes on, the engine
  host is the same one, the installed copy, `desktop.json` and the data are unchanged by hash, nothing is left over. The update: 0.1.1 (app and engine host) within
  two minutes, one app, one `grayling serve`, the other client connected again by itself, data kept, a second start answered by the running app. The network:
  the process that reads text boxes has no TCP or UDP socket at any time (sampled every 0.2 s: `ss -tunapa` on Linux, `lsof -iTCP -iUDP -c grayling-desktop` on macOS,
  `Get-NetTCPConnection` and `Get-NetUDPEndpoint` on Windows, each socket tagged app or updater by its process's command line) and the updater's has.
* **Quit** (`Core::quit`): the tray's Quit and `--quit` ask the host `stop` with `if_alone` (limit 1 s, asked again within it while the host says it is not alone: the loop's
  own connection may not have been seen to close yet) and end either way; an update's restart does not (`Core::shutdown`). The host decides, so another client keeps it.
* **A host that is older than the app's program** after an update says `busy` for its first ten seconds: the app's connection (`HostConn`) closes and asks again every
  five seconds, six times, so that the engine is replaced and every other client connects again by itself.
* **Windows**: the passive setup program (`/P /R /ARGS --hidden`) starts the new app through the shell, which does not hand on the environment of the process
  that ran the setup program: the test sets `GRAYLING_HOME` and `GRAYLING_FAKE` as the *user's* variables for the length of the run. The setup program is kept
  by the updater in `%TEMP%\Grayling-<version>-updater-<random>` and nobody removes it (the process that downloaded it has ended): the new app removes such folders
  at its start (`updates::clean_leftovers`, a minute of tries). `windows/hooks.nsh` (win-e2e) stops the engine host before files are replaced; nothing more was
  needed for the passive update. The `.exe` of the NSIS folder of the build before is still there when the next version is built: take the one of the version.
* **`bye`** (protocol): a client that is done says so (`Client::close`, and on drop), and the host forgets it at once. Without it a client on Windows keeps its named pipe
  open until its process ends (`close` cannot cancel the thread that waits for a line), the host counted it, and `stop` with `if_alone` found the app not alone.
* **What the macOS run taught the script**: macOS has no `timeout`; a `ps | awk` whose command line holds the name it looks for finds itself (the marks go in through the
  environment); `com.apple.*` folders in the temporary folder are the system's. The runs on Linux and Windows are the same script's.
* **The AppImage's launcher** (AppRun) starts the program as `grayling-desktop --settings`, so `Grayling.AppImage --hidden` arrives as `--settings --hidden`:
  `--hidden` wins when no page is named (`Args::settings_window`).
* **"Leave out …"** in the tray names the program in front of Grayling's own menu, and never a system dialog: Windows, not programs under `%WINDIR%` but Notepad and
  WordPad (`write.exe`); macOS, only programs with the regular activation policy; Linux has no such item. The program before stays the one named.
