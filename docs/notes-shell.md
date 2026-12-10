# Notes: the desktop app's shell (`apps/desktop/src-tauri`)

For maintainers. [apps/desktop/README.md](../apps/desktop/README.md) has the table of files and how to build it;
[desktop-ui.md](desktop-ui.md) is the contract with the pages; what each workflow proves is in its header. This file keeps what the shell
does where that is not obvious, and why.

## What it is, and where the code is

A Tauri 2.13 app: `core.rs` holds the state and makes the `AppState`; `host.rs` is the app's connection to the engine host; `engine.rs` runs
the loop of `grayling-app` on macOS and Windows and watches it; `tray.rs`, `panes.rs` (windows) and `commands.rs` are what the person meets;
`lib.rs` wires them (plugins, the single instance, a supervisor thread that looks after everything once a second). It is built and run on
Linux (the container of docs/e2e-shell, and CI), and on macOS and Windows in the workflows `release`, `e2e-windows`, `e2e-macos`,
`e2e-app-*` and `e2e-update`. `apps/desktop/scripts/check-cross.sh` runs `cargo clippy` for the five targets.

## What was learned

- **Tauri's NSIS has no Greek**, so the Windows installer (per user, `asInvoker`) offers English, German, Spanish, French, Brazilian
  Portuguese, Japanese and Chinese; the app itself is in eight languages.
- **`tauri-plugin-dialog` 2.8 needs an `rfd` whose `gtk-sys` conflicts with Tauri 2.13's gtk 0.19**, so the file dialog of "Add a program…"
  uses `rfd` directly.
- **Tauri puts a small gstreamer plugin in the deb** (`usr/lib/Grayling/gstreamer-1.0`); there is no switch for that.
- **The AppImage's launcher (AppRun) starts the program as `grayling-desktop --settings`**, so `Grayling.AppImage --hidden` arrives as
  `--settings --hidden`: `--hidden` wins when no page is named (`Args::settings_window`). IBus cannot find an AppImage at a path that
  changes at each start, so for it the two programs are copied to `~/.local/lib/grayling` and `grayling-ibus setup --user` runs from there.
- **Windows signs a setup program, not what is inside it**: the bundler packs `grayling-desktop.exe` and `grayling.exe` before anything can
  sign them (Tauri's `signCommand` could do it per file). Updater files are signed **last**, with `tauri signer sign` on the final file (a
  signature is over the bytes and SignPath changes the installer), so the build runs with `createUpdaterArtifacts` off.
- **A running Windows program locks its file**, and the passive setup program (`/P /R /ARGS --hidden`) starts the new app through the shell,
  which does not hand on the environment of the process that ran the setup program. The updater keeps the setup program in
  `%TEMP%\Grayling-<version>-updater-<random>` and nobody removes it (the process that downloaded it has ended): the new app removes such
  folders at its start (`updates::clean_leftovers`, a minute of tries). `windows/hooks.nsh` stops the engine host before files are replaced.
- **A client on Windows keeps its named pipe open until its process ends** (`close` cannot cancel the thread that waits for a line), so the
  host counted it and `stop` with `if_alone` found the app not alone. Hence `bye` (docs/protocol.md): a client that is done says so, and the
  host forgets it at once.
- **A host older than the app's program** answers `busy` for its first ten seconds after an update: the app's connection (`HostConn`) closes
  and asks again every five seconds, six times, so that the engine is replaced and every other client connects again by itself.
- **macOS**: the certificate is imported into a keychain of the job by `.github/actions/macos-keychain` and the identity found in it, so
  that no variable of Tauri's for the identity is needed; Tauri is given `APPLE_ID`, `APPLE_PASSWORD` and `APPLE_TEAM_ID` and notarizes and
  staples.
- **WebKitGTK**: the web view's console is not visible by default (`GRAYLING_WEB_CONSOLE=1` writes it to the terminal); dark or light
  follows the GTK theme (`GTK_THEME=Adwaita:dark` for pictures). `freezePrototype` broke the pages (docs/notes-ui.md).

## Why it is done this way

- **The app's connection to the host** is client `desktop`, instance `""` on macOS and Windows (the loop's own) and `ibus` on Linux (the
  input method's), because the host keeps counts per client and instance and Settings shows "this client's": another instance name would
  show zeros. It watches `state` and `claims` and **claims its own windows** (`com.algoprog.grayling`, `grayling-desktop`) so that the loop
  leaves the try-it box and Settings alone.
- **The loop starts when the welcome is finished** (`welcomed`), not when the permission is given: the loop's first request would start the
  downloads, which belong to `set_up_models` (with the person's choice of the small download). On macOS the permission can be asked for
  before the loop runs.
- **`set_up_models({ small_only })`** turns the host's `llm` setting `off` (about 0.3 GB, the small model alone), then sends `retry` to the
  host, which starts the set-up (also when one failed a moment ago and is being waited out); `small_only: false` in the same run turns it back to `auto`. The protocol has no other way to ask for the small
  download; the Model page shows it as "Off".
- **Additions to the contract** (desktop-ui.md): `update_by` (`app`, `store`, `package`, `none` for a build without the updater's key);
  windows are labelled `welcome` and `settings` and load `index.html?window=<label>[&page=<page>]`; `show { page }` goes to an open Settings
  window; `bag_list` ids are `<bag>:<index>:<hash>` and `bag_delete` looks the sentence up again by bag and hash (a deletion shuffles a
  bag); `try_suggest` answers `null` while the host loads; every command takes snake_case argument names; a program's `why` is a code
  (`programs.rs`) and a problem has `name` beside `kind` and `text`; the host's status is passed on as it is (`setup`, `memory`).
- **`open_url`** allows `https://github.com/algoprog…`, `huggingface.co` and `algoprog.com` (with `www.`) and nothing else (`urls.rs`,
  tested against look-alike hosts, userinfo, ports, other schemes).
- **Capabilities** give the pages `core:event:allow-listen`, `allow-unlisten`, `core:window:allow-close` and `allow-<command>` for each of
  the 23 commands (`build.rs` lists them: a command not on the list cannot be called). No plugin permission is given: the opener, autostart
  and updater are used from Rust only. The CSP is the pages' own (docs/desktop-ui.md); no inline script, style or style attribute.
- **Autostart**: on at the first start (before the welcome is finished), then the person's choice in `desktop.json` and the system (a Login
  Item through a LaunchAgent, the Run key, an XDG entry; the Store's copy: the manifest's startup task through
  `Windows.ApplicationModel.StartupTask`). The Linux packages carry `/etc/xdg/autostart/grayling-desktop.desktop`; turning it off writes the
  person's own entry with `Hidden=true`, turning it on removes that; the AppImage uses the plugin's entry. A start at sign-in is `--hidden`
  (the Store's startup task passes no arguments: the app asks Windows how it was activated). A start by hand with nothing running opens the
  welcome, or Settings.
- **The tray**: macOS a black template icon, Windows a white or black fish by the taskbar's theme (`SystemUsesLightTheme`, read every 3 s),
  Linux the coloured mark; normal, hollow (paused or off) and with a dot (setting up or learning). "Pause until tomorrow" is until 6 in the
  morning, local time (`tray::tomorrow_ms`, which the pages' `pause({ minutes: -2 })` uses too). "Leave out <program>" needs the program in
  front, which only macOS and Windows tell (a thread reads its name once a second, nothing else; never a system dialog: on Windows not
  programs under `%WINDIR%` but Notepad and WordPad, on macOS only programs with the regular activation policy); on Linux the item is not in
  the menu. The words are in eight languages (`words.rs`; keys are the English sentences; a test checks every sentence has every language
  and the same `{n}`/`{name}`).
- **Problems** are shown once each, in plain words, in the person's language: a hotkey another program holds, an elevated program, UI
  Automation unavailable, the overlay, the loop given up after five faults in ten minutes, autostart that could not be set; and, made from
  the state: the permission missing, the input source missing, the host not running. The lock screen and a hung program are kept in
  `problems` but not shown in the tray (by design).
- **Crash safety** (`crashlog.rs`): a panic writes one line to `<data>/app.log` (256 KB, one older copy): the time, the version, the system,
  the thread's name and `file:line:column`, never the message. Nothing is uploaded.
- **The updater** runs in a process of its own (`grayling-desktop --updates check|download|install`), so the process that reads text boxes never
  opens a network connection. It is built in only when the build has the public key (`plugins.updater.pubkey`, empty in the repository).
- **Quit** (`Core::quit`): the tray's Quit and `--quit` ask the host `stop` with `if_alone` (limit 1 s, asked again within it while the host
  says it is not alone: the loop's own connection may not have been seen to close yet) and end either way. An update's restart does not stop
  the host (`Core::shutdown`). The host decides, so another client keeps it.
- **Linux has no loop in the app.** `input` of the state comes from `grayling-ibus status --json` (looked at every 30 s, every 3 s while a
  window is open), and `set_up_input_source` runs `grayling-ibus setup` (`--remove` with `remove`). The packages carry
  `/usr/lib/grayling/{grayling,grayling-ibus}`, `/usr/share/ibus/component/grayling.xml`, the desktop file (its `Exec` is `grayling-desktop
  --settings`), icons in `hicolor` and the autostart entry; the deb recommends `ibus`. The input method is not started by the app.

## How it is tested

- **The pages in the real window** (Linux): `tools/e2e/shell-linux.sh` (docs/e2e-shell) drives the app's web view with WebKitWebDriver
  (`TAURI_WEBVIEW_AUTOMATION=true`; wry then lets the driver attach) under Xvfb, with the fake brain, through the welcome and all six pages,
  and reads back `desktop.json` and the host's settings.
- **Updates** (`.github/workflows/e2e-update.yml`, `tools/e2e/update.sh` for the Linux AppImage and the macOS `.app`, `update.ps1` for
  Windows): the app is built as 0.1.0 and 0.1.1 (the version set in both Cargo.toml files, so that the engine host says it too), unsigned,
  with a throwaway key made in the job and an overlay for the updater (`pubkey`, `http://127.0.0.1:8899/latest.json`,
  `dangerousInsecureTransportProtocol`). `latest.json` is made by `tools/release/latest-json.mjs --base-url` and served by
  `tools/e2e/update-server.mjs`, which can send everything, a wrong signature, a file cut at 60 %, or a file that stops at 30 % (read from a
  file at each request). A second client (`update-holder.mjs`, the Node client as `other`) holds the engine host; `update-probe.mjs` asks it
  about itself. The test hooks (`updates::test_hook`, `stall_limit`) work only with `GRAYLING_FAKE=1`: `GRAYLING_TEST_UPDATE=install` (look
  and install three seconds after the start; what happens goes to `app.log` as `update-test …` lines) and `GRAYLING_TEST_UPDATE_STALL=<s>`
  (how long a download may stand still; 180 s in the product). Refused updates (a wrong signature, a truncated file, a stalled download, no
  server): 0.1.0 goes on, the engine host is the same one, the installed copy, `desktop.json` and the data are unchanged by hash. The
  update: 0.1.1 (app and host) within two minutes, one app, one `grayling serve`, the other client connected again by itself, data kept, a
  second start answered by the running app. The process that reads text boxes has no TCP or UDP socket at any time (sampled every 0.2 s with
  `ss`, `lsof` or `Get-NetTCPConnection`); the updater's has. Script facts: macOS has no `timeout`; a `ps | awk` whose command line holds
  the name it looks for finds itself; `com.apple.*` folders in the temporary folder are the system's; on Windows the test sets
  `GRAYLING_HOME` and `GRAYLING_FAKE` as the *user's* variables for the run, and the `.exe` of the NSIS folder of an earlier build is still
  there when the next version is built: take the one of the version. **The update by itself** is the last part of both scripts: with `check_updates` off the app
  does not look and the server is not asked; on, it looks (`GRAYLING_TEST_UPDATE_FIRST=3`, `_EVERY=10`), downloads at once (`update-auto downloaded` in `app.log`; the
  package is in `<data>/update`), and, while the second client "types" (`update-holder.mjs` asks the host for a suggestion every second while the file
  `<log>.type` exists; in these tests the app takes a moved count of the host's answers for typing on every system, as it does on Linux, because there is no
  box to type in), installs nothing for longer than the quiet time (`GRAYLING_TEST_UPDATE_QUIET=15`); after the typing ends, 0.1.1 comes no sooner than the quiet
  time after the last typing, one app runs, its log says `start hidden`, `<data>/updated.json` names 0.1.1, and the kept package is gone. These variables, like
  the others, are honoured only with `GRAYLING_FAKE=1`, which also makes the app write `update-auto …` and `start …` lines to `app.log`. What the unit tests
  cover: the schedule and the wait (`updating.rs`, times passed in), the loop's sign of a changed box (`tests/loop.rs`), the signature check of a kept package.
- **The packed app**: `tools/smoke/desktop-smoke.sh` and `.ps1` run in the release workflow on each system; the macOS and Windows ones have
  only run in CI. The Windows one assumes Tauri's NSIS folder `%LOCALAPPDATA%\Grayling`.

## Known limits and open questions

- **Release secrets and variables that must exist once**: the updater's key pair (`npx @tauri-apps/cli@2.13.0 signer generate -w
  grayling-updater.key`; the private key and its password in the secrets `TAURI_SIGNING_PRIVATE_KEY` and
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, the public key in the variable `TAURI_UPDATER_PUBKEY`); without it the app is built without an
  updater and there is no `latest.json`. SignPath for Windows needs the variables `SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`,
  `SIGNPATH_SIGNING_POLICY_SLUG` and an artifact configuration on SignPath's side that signs the one `.exe` inside the uploaded artifact.
  SmartScreen and Defender judge the installer first. The Homebrew tap (`algoprog/homebrew-grayling`) and the first winget submission
  (`wingetcreate new`) are made by hand once.
- The arm64 Windows app is built and smoke-tested natively on `windows-11-arm`. If NSIS or the image there misses something, build it on
  `windows-2025` with `--target aarch64-pc-windows-msvc` (the smoke test then cannot run it).
- **The tray** was not seen on any system (no status notifier under Xvfb). Unsure: whether the macOS template icon's size is right (64 px,
  drawn at the menu bar's height), the Windows icon's crispness at 150 % scaling, GNOME needing an AppIndicator extension. Linux delivers no
  click events, so the menu opens on any click and Settings is the menu's "Settings…" there.
- **MSIX**: `build-msix.ps1` was not run. The package has no `resources.pri`, so the manifest's strings are literal (the Store takes the
  languages from the `Resources` list), and the tiles are made from `brand/icon.svg` as full tiles (Store tiles usually want transparent
  padding).
- The Homebrew cask's `zap` list names `~/Library/LaunchAgents/Grayling.plist`, which is what `auto-launch` writes for the app name; not
  checked on a Mac.
- On a computer with IBus but without the packages' component file, `set_up_input_source` can only explain (`grayling-ibus setup` asks
  `pkexec` for the system folder, else writes the person's own and wants a log-out). The AppImage's copy to `~/.local/lib/grayling` has not
  been run.
- The macOS reporter makes every system report be built and passed to a closure that drops most of them: one allocation per report on each
  read. If a profile shows it, the system could report only `hotkey_refused` and `armed` when asked.
