//! Updates. The app updates itself (tauri-plugin-updater: the feed is `latest.json` of the latest GitHub release, signed with a key whose
//! public half is in the app) where it can: macOS and Windows installed from the download, and the AppImage. The Microsoft Store's copy and
//! the deb and rpm packages are updated by their own systems, and the page says so (`update_by` of the state).
//!
//! **In a process of its own.** The process that reads text boxes opens no connection (docs/design.md, "Trust"): it starts this program
//! again as `grayling-desktop --updates check`, `--updates download` or `--updates install`. That one has no tray, no window, no loop and no
//! engine host, and is given nothing but that word; it looks (and downloads and installs), says what it did as JSON lines on its standard
//! output, and ends.
//!
//! **By itself** (the setting `check_updates`, on by default): [`start_checking`] looks a minute after the start and then every four hours,
//! downloads at once what it finds (`--updates download`: the package waits in `<data>/update`, and is checked against its signature again
//! when it is installed), and installs it (`--updates install`, and the app starts again, hidden as at sign-in) when nobody has typed for five
//! minutes and no window of the app is in use. The plan is `grayling_app::updating`, which is pure; this file does what it says. What counts
//! as typing is what the loop knows (the text of a box changed: `Engine::last_change`); on Linux, where the input method (another process)
//! has the loop, it is the engine host's count of the suggestions it answered, which moves when a box changes. There is no keyboard hook
//! and no system-wide input listener.

use crate::core::{Core, UpdateOut, UpdatedOut};
use grayling_app::Clock;
use grayling_app::updating::{Job, Plan, Timing};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager, RunEvent};
use tauri_plugin_updater::UpdaterExt;

/// How this copy is brought up to date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// By the app itself.
    App,
    /// By the Microsoft Store.
    Store,
    /// By the package manager (deb, rpm).
    Package,
}

pub fn detect() -> Channel {
    #[cfg(windows)]
    {
        if packaged() {
            return Channel::Store;
        }
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("APPIMAGE").is_none() {
            return Channel::Package;
        }
    }
    Channel::App
}

/// Whether this process runs from an MSIX package (the Microsoft Store's copy).
#[cfg(windows)]
pub fn packaged() -> bool {
    use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
    const APPMODEL_ERROR_NO_PACKAGE: u32 = 15700;
    let mut len = 0u32;
    // SAFETY: a length to fill in and no buffer: the call only says whether there is a package.
    let r = unsafe { GetCurrentPackageFullName(&mut len, None) };
    r.0 != APPMODEL_ERROR_NO_PACKAGE
}

/// Whether Windows started this process as the Store package's startup task (at sign-in: no window should open). The startup task passes
/// no arguments, so the app asks Windows how it was activated.
#[cfg(windows)]
pub fn started_by_startup_task() -> bool {
    use windows::ApplicationModel::Activation::ActivationKind;
    use windows::ApplicationModel::AppInstance;
    AppInstance::GetActivatedEventArgs().and_then(|a| a.Kind()).is_ok_and(|k| k == ActivationKind::StartupTask)
}

#[cfg(not(windows))]
pub fn started_by_startup_task() -> bool {
    false
}

/// A line of the updater's process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Said {
    /// There is a newer version.
    Found { version: String, notes: Option<String> },
    /// This is the newest.
    Newest,
    /// How much of the download is there, 0–1.
    Progress(f64),
    /// Windows: the setup program starts now, and this copy should end (it is started again by the setup program).
    Installing,
    /// The package is downloaded and checked, and waits for its time to be installed.
    Downloaded,
    /// The new version is in place: this copy should start again.
    Done,
    /// It did not work. (Why is not told: no network is the usual cause, and the page's words say what to do.)
    Failed,
}

pub struct UpdateState {
    found: Mutex<Option<UpdateOut>>,
    progress: Mutex<Option<f64>>,
    busy: AtomicBool,
}

impl Default for UpdateState {
    fn default() -> Self {
        UpdateState::new()
    }
}

impl UpdateState {
    pub fn new() -> UpdateState {
        UpdateState { found: Mutex::new(None), progress: Mutex::new(None), busy: AtomicBool::new(false) }
    }

    pub fn out(&self) -> Option<UpdateOut> {
        let p = *self.progress.lock().unwrap_or_else(|e| e.into_inner());
        self.found.lock().unwrap_or_else(|e| e.into_inner()).clone().map(|f| UpdateOut { progress: p, ..f })
    }

    fn set_found(&self, f: Option<UpdateOut>) {
        *self.found.lock().unwrap_or_else(|e| e.into_inner()) = f;
    }

    fn set_progress(&self, p: Option<f64>) {
        *self.progress.lock().unwrap_or_else(|e| e.into_inner()) = p;
    }
}

/// How long a look may take, and how long a download may stand still.
const CHECK_LIMIT: Duration = Duration::from_secs(60);
const STALL_LIMIT: Duration = Duration::from_secs(180);

/// The tests of the update (tools/e2e/update.sh and update.ps1) set these variables; they are honoured **only together with
/// `GRAYLING_FAKE=1`**, which is the engine host's fake brain and is never set by a person.
fn fake() -> bool {
    std::env::var("GRAYLING_FAKE").is_ok_and(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "0" | "off" | "false" | "no"))
}

/// A technical line in `<data>/app.log` for the tests of the update, and only for them (with `GRAYLING_FAKE=1`): what the schedule did, and how the
/// app started. The log is for what a crash leaves behind, and nothing else.
pub fn note(kind: &str, text: &str) {
    if fake() {
        crate::crashlog::line(kind, text);
    }
}

/// A number of seconds a test asked for (`name`), honoured only with `GRAYLING_FAKE=1`.
fn test_secs(name: &str) -> Option<u64> {
    if fake() { std::env::var(name).ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|s| *s > 0) } else { None }
}

/// The times of the schedule: a minute after the start, every four hours, five quiet minutes (`grayling_app::updating`); the tests of the
/// update (tools/e2e/update.sh and update.ps1) shorten them with `GRAYLING_TEST_UPDATE_FIRST`, `_EVERY` and `_QUIET` (seconds).
fn timing() -> Timing {
    let t = Timing::default();
    let ms = |name: &str, d: u64| test_secs(name).map_or(d, |s| s * 1000);
    Timing {
        first: ms("GRAYLING_TEST_UPDATE_FIRST", t.first),
        every: ms("GRAYLING_TEST_UPDATE_EVERY", t.every),
        quiet: ms("GRAYLING_TEST_UPDATE_QUIET", t.quiet),
    }
}

/// How long a download may stand still: shorter when a test says so (`GRAYLING_TEST_UPDATE_STALL`, seconds).
fn stall_limit() -> Duration {
    if fake()
        && let Some(s) = std::env::var("GRAYLING_TEST_UPDATE_STALL").ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|s| *s > 0)
    {
        return Duration::from_secs(s);
    }
    STALL_LIMIT
}

/// Whether a name in the temporary folder is what the updater's process leaves after an installation: Windows keeps the setup program it
/// downloaded in a folder `Grayling-<version>-updater-<random>` (the setup program runs after the process that made it has ended, so
/// nobody is left to remove it).
pub fn is_updater_leftover(name: &str) -> bool {
    name.starts_with("Grayling-") && name.contains("-updater-")
}

/// Removes those folders: after an update the new copy tries for a minute (the setup program may still be ending). Only the temporary folder
/// is looked at, and only for folders of that name.
pub fn clean_leftovers() {
    let _ = std::thread::Builder::new().name("grayling-update-clean".into()).spawn(|| {
        for _ in 0..12 {
            let mut left = 0;
            if let Ok(rd) = std::fs::read_dir(std::env::temp_dir()) {
                for e in rd.flatten() {
                    if is_updater_leftover(&e.file_name().to_string_lossy())
                        && e.path().is_dir()
                        && std::fs::remove_dir_all(e.path()).is_err()
                    {
                        left += 1;
                    }
                }
            }
            if left == 0 {
                return;
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

/// `GRAYLING_TEST_UPDATE=install` (with `GRAYLING_FAKE=1`): the app looks for a newer version and installs it three seconds after its
/// start, as a person's click on "Check for updates" and "Install" would. What happens is told to `<data>/app.log` as technical lines
/// (`update-test …`), with the words the page would show for a failure.
pub fn test_hook(app: &AppHandle, core: &Arc<Core>) {
    if !fake() || std::env::var("GRAYLING_TEST_UPDATE").ok().as_deref() != Some("install") {
        return;
    }
    let (app, core) = (app.clone(), core.clone());
    let _ = std::thread::Builder::new().name("grayling-update-test".into()).spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        if !core.updater_on.load(Ordering::SeqCst) {
            crate::crashlog::line("update-test", "the updater is off in this copy");
            return;
        }
        crate::crashlog::line("update-test", "looking");
        if let Err(e) = check(&core) {
            return crate::crashlog::line("update-test", &format!("check failed: {e}"));
        }
        let Some(found) = core.update.out() else { return crate::crashlog::line("update-test", "newest") };
        crate::crashlog::line("update-test", &format!("found {}", found.version));
        match install(&app, &core, How::Asked) {
            Err(e) => crate::crashlog::line("update-test", &format!("install failed: {e}")),
            Ok(()) => crate::crashlog::line("update-test", "install ended"),
        }
    });
}

/// The updater's process for a job (`check`, `install`).
fn updater_process(job: &str) -> std::io::Result<Command> {
    let mut c = Command::new(std::env::current_exe()?);
    c.args(["--updates", job]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(c)
}

/// Runs the updater's process and gives each line it says to `on`, until it ends, says nothing for `quiet` (then it is ended), or `stop`
/// says so. The last thing it said.
fn listen(mut command: Command, quiet: Duration, stop: &dyn Fn() -> bool, mut on: impl FnMut(&Said)) -> Option<Said> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let out = child.stdout.take()?;
    let (tx, rx) = channel();
    let reader = std::thread::Builder::new().name("grayling-updater-lines".into()).spawn(move || {
        for line in BufReader::new(out).lines() {
            let Ok(line) = line else { break };
            // (Anything else a library prints is passed over.)
            if let Ok(said) = serde_json::from_str::<Said>(&line)
                && tx.send(said).is_err()
            {
                break;
            }
        }
    });
    let mut last = None;
    let mut waited = Duration::ZERO;
    let step = Duration::from_millis(250);
    loop {
        match rx.recv_timeout(step) {
            Ok(said) => {
                waited = Duration::ZERO;
                on(&said);
                last = Some(said);
            }
            Err(RecvTimeoutError::Timeout) => {
                waited += step;
                if waited >= quiet || stop() {
                    let _ = child.kill();
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = child.wait();
    if let Ok(r) = reader {
        let _ = r.join();
    }
    last
}

/// Looks for a newer version. A failure is not an error the person needs to see: no network is the usual cause. Blocks.
pub fn check(core: &Arc<Core>) -> Result<(), String> {
    if !core.updater_on.load(Ordering::SeqCst) {
        return Ok(());
    }
    let failed = || "Grayling could not look for updates. Check your internet connection.".to_string();
    let c = core.clone();
    match listen(updater_process("check").map_err(|_| failed())?, CHECK_LIMIT, &move || c.quitting.load(Ordering::SeqCst), |_| {}) {
        Some(Said::Found { version, notes }) => core.update.set_found(Some(UpdateOut { version, notes, progress: None })),
        Some(Said::Newest) => core.update.set_found(None),
        _ => return Err(failed()),
    }
    core.notify();
    Ok(())
}

/// Downloads the newest version and keeps it for its time to be installed (the person is not told: nothing is shown until it is installed).
/// Blocks.
pub fn download(core: &Arc<Core>) -> Result<(), String> {
    let failed = || "The update could not be downloaded.".to_string();
    let (stop, seen) = (core.clone(), core.clone());
    let end = listen(
        updater_process("download").map_err(|_| failed())?,
        stall_limit(),
        &move || stop.quitting.load(Ordering::SeqCst),
        move |said| {
            if let Said::Found { version, notes } = said {
                seen.update.set_found(Some(UpdateOut { version: version.clone(), notes: notes.clone(), progress: None }));
            }
        },
    );
    match end {
        Some(Said::Downloaded) => {
            core.notify();
            Ok(())
        }
        _ => Err(failed()),
    }
}

/// How an installation came about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// The person pressed "Install and restart": the app starts again as it was started.
    Asked,
    /// The app did it by itself, in a quiet moment: it starts again hidden, as at sign-in, and Settings says once what was installed.
    ByItself,
}

/// Downloads (unless it was downloaded already) and installs the newest version, then starts it. Blocks.
pub fn install(app: &AppHandle, core: &Arc<Core>, how: How) -> Result<(), String> {
    if core.update.busy.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let busy = core.clone();
    let failed = move || {
        busy.update.busy.store(false, Ordering::SeqCst);
        busy.update.set_progress(None);
        busy.notify();
        "The update could not be installed. Try again later, or download it from the website.".to_string()
    };
    let Some(found) = core.update.out() else {
        core.update.busy.store(false, Ordering::SeqCst);
        return Err("There is no update to install.".to_string());
    };
    core.update.set_progress(Some(0.0));
    core.notify();
    let Ok(process) = updater_process("install") else { return Err(failed()) };
    let c = core.clone();
    let (stop, seen) = (core.clone(), core.clone());
    let mut last = 0.0;
    let end = listen(process, stall_limit(), &move || stop.quitting.load(Ordering::SeqCst), move |said| match said {
        // (Told on every hundredth, not on every piece of the download.)
        Said::Progress(p) if p - last >= 0.01 => {
            last = *p;
            c.update.set_progress(Some(p.clamp(0.0, 1.0)));
            c.notify();
        }
        Said::Found { version, notes } => {
            seen.update.set_found(Some(UpdateOut { version: version.clone(), notes: notes.clone(), progress: None }));
        }
        _ => {}
    });
    if matches!(end, Some(Said::Done | Said::Installing)) && how == How::ByItself {
        // Before the new copy starts: it looks for this when it begins.
        remember_updated(&core.data, &UpdatedOut { version: found.version.clone(), notes: found.notes.clone() });
    }
    match end {
        Some(Said::Done) => {
            // The loop is stopped and the hotkeys released before the new copy starts.
            core.shutdown();
            match how {
                How::Asked => app.restart(),
                How::ByItself => restart_hidden(app),
            }
        }
        Some(Said::Installing) => {
            // The setup program waits for this copy to end, and starts the new one (hidden: its arguments say so).
            core.shutdown();
            crate::end(app);
            Ok(())
        }
        _ => Err(failed()),
    }
}

/// Starts the app again with `--hidden` only, as it starts at sign-in: in the menu bar or the tray, no window. (`AppHandle::restart` would start
/// it with the arguments it has now, and a copy that was started by hand has none: it would open Settings in the middle of the person's work.)
fn restart_hidden(app: &AppHandle) -> ! {
    let mut env = app.env();
    let program = env.args_os.first().cloned().unwrap_or_default();
    env.args_os = vec![program, "--hidden".into()];
    app.cleanup_before_exit();
    tauri::process::restart(&env)
}

/// Checks now and then, for as long as the app runs: a minute after the start, then every four hours; downloads what it finds; installs it
/// when nobody has typed for five minutes and no window of the app is in use. Only while `check_updates` is on (the setting is looked at each
/// time); the person's own "Check for updates" works either way.
pub fn start_checking(app: AppHandle, core: Arc<Core>) {
    let _ = std::thread::Builder::new().name("grayling-updates".into()).spawn(move || {
        let mut plan = Plan::new(timing(), core.clock.mono());
        // Linux: the engine host's count of the suggestions it answered, looked at every ten seconds, and the last one seen.
        let mut host_due = 0;
        let mut answered: Option<u64> = None;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if core.quitting.load(Ordering::SeqCst) {
                return;
            }
            let now = core.clock.mono();
            if let Some(t) = core.engine.last_change() {
                plan.active(t);
            }
            if (cfg!(target_os = "linux") || fake()) && now >= host_due {
                host_due = now + 10_000;
                if let Some(n) = core.host.answered() {
                    if answered.is_some_and(|before| before != n) {
                        plan.active(now);
                    }
                    answered = Some(n);
                }
            }
            let on = core.settings_value().check_updates;
            match plan.next(now, on, crate::panes::in_use(&app)) {
                Job::Nothing => {}
                Job::Check => {
                    note("update-auto", "looking");
                    match check(&core) {
                        Ok(()) => {
                            let found = core.update.out();
                            note("update-auto", &found.as_ref().map_or("newest".to_string(), |f| format!("found {}", f.version)));
                            plan.checked(core.clock.mono(), found.is_some());
                        }
                        Err(_) => {
                            note("update-auto", "look failed");
                            plan.check_failed(core.clock.mono());
                        }
                    }
                }
                Job::Download => {
                    let ok = download(&core).is_ok();
                    note("update-auto", if ok { "downloaded" } else { "download failed" });
                    plan.downloaded(core.clock.mono(), ok);
                }
                Job::Install => {
                    note("update-auto", "installing");
                    // (When it works this copy ends here.)
                    let _ = install(&app, &core, How::ByItself);
                    note("update-auto", "install failed");
                    plan.install_failed(core.clock.mono());
                }
            }
        }
    });
}

// ---- what an update that was installed by itself leaves for the new copy ----------------------------------------------------------------------

/// `<data>/updated.json`: the version that was installed by itself and its notes. The new copy reads it when it starts; Settings shows it once.
fn updated_path(data: &std::path::Path) -> PathBuf {
    data.join("updated.json")
}

fn remember_updated(data: &std::path::Path, u: &UpdatedOut) {
    let json = serde_json::json!({ "version": u.version, "notes": u.notes });
    let _ = std::fs::write(updated_path(data), json.to_string());
}

/// What the file says, when it is about the version that runs (a file about another version is out of date: it is removed).
pub fn load_updated(core: &Core) {
    let path = updated_path(&core.data);
    let Ok(text) = std::fs::read_to_string(&path) else { return };
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    match v.get("version").and_then(|x| x.as_str()) {
        Some(version) if version == crate::core::VERSION => {
            let notes = v.get("notes").and_then(|x| x.as_str()).map(str::to_string).filter(|n| !n.trim().is_empty());
            *core.updated.lock().unwrap_or_else(|e| e.into_inner()) = Some(UpdatedOut { version: version.to_string(), notes });
        }
        _ => {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// A page showed it: it is not shown again.
pub fn forget_updated(core: &Core) {
    *core.updated.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let _ = std::fs::remove_file(updated_path(&core.data));
    core.notify();
}

// ---- the downloaded package -----------------------------------------------------------------------------------------------------------------

/// `<data>/update`: where a downloaded package waits for its time. Both processes (the app's updater and its own) find it from the environment, as
/// the app does.
fn cache_dir() -> Option<PathBuf> {
    grayling_protocol::paths::Paths::resolve().ok().map(|p| p.data.join("update"))
}

/// The file of a version's package (the version is the feed's, so only plain characters of it are kept).
fn cache_file(version: &str) -> Option<PathBuf> {
    let v: String = version.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')).collect();
    (!v.is_empty()).then(|| cache_dir().map(|d| d.join(format!("Grayling-{v}.package")))).flatten()
}

/// Whether `bytes` are what the feed's signature says, by the app's own key (the same check as the updater's own, made again: the file has
/// lain in a folder since it was downloaded).
fn signed(bytes: &[u8], signature: &str, pubkey: &str) -> bool {
    use base64::Engine;
    let text = |s: &str| base64::engine::general_purpose::STANDARD.decode(s.trim()).ok().and_then(|b| String::from_utf8(b).ok());
    let (Some(key), Some(sig)) = (text(pubkey), text(signature)) else { return false };
    let (Ok(key), Ok(sig)) = (minisign_verify::PublicKey::decode(&key), minisign_verify::Signature::decode(&sig)) else { return false };
    key.verify(bytes, &sig, true).is_ok()
}

/// The downloaded package of this version, when it is there and is signed.
fn cached(update: &tauri_plugin_updater::Update, pubkey: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(cache_file(&update.version)?).ok()?;
    signed(&bytes, &update.signature, pubkey).then_some(bytes)
}

/// Keeps a downloaded package (and only it: older ones are removed), written whole or not at all.
fn keep(update: &tauri_plugin_updater::Update, bytes: &[u8]) -> bool {
    let (Some(dir), Some(file)) = (cache_dir(), cache_file(&update.version)) else { return false };
    let _ = std::fs::remove_dir_all(&dir);
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let part = file.with_extension("part");
    std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, &file)).is_ok()
}

/// Removes what was downloaded (it is installed, or not wanted any more).
fn drop_cache() {
    if let Some(dir) = cache_dir() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The new copy: a package that is of this version or an older one is of no use any more.
pub fn clean_cache() {
    let Some(dir) = cache_dir() else { return };
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    let mut keep_any = false;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let newer = name
            .strip_prefix("Grayling-")
            .and_then(|n| n.strip_suffix(".package"))
            .is_some_and(|v| grayling_protocol::messages::version_cmp(v, crate::core::VERSION) == std::cmp::Ordering::Greater);
        if newer {
            keep_any = true;
        } else {
            let _ = std::fs::remove_file(e.path());
        }
    }
    if !keep_any {
        let _ = std::fs::remove_dir(&dir);
    }
}

// ---- the updater's own process ----------------------------------------------------------------------------------------------------------

fn say(said: &Said) {
    if let Ok(line) = serde_json::to_string(said) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
}

/// The app's key for the updates, from its configuration.
fn pubkey_of(app: &AppHandle) -> String {
    app.config().plugins.0.get("updater").and_then(|u| u.get("pubkey")).and_then(|k| k.as_str()).unwrap_or_default().to_string()
}

/// Downloads a package (and the updater checks its signature), telling how far it is.
async fn fetch(update: &tauri_plugin_updater::Update) -> Option<Vec<u8>> {
    let mut got: u64 = 0;
    let mut told = 0.0;
    update
        .download(
            move |chunk, total| {
                got += chunk as u64;
                if let Some(t) = total.filter(|t| *t > 0) {
                    let p = (got as f64 / t as f64).min(1.0);
                    if p - told >= 0.005 {
                        told = p;
                        say(&Said::Progress(p));
                    }
                }
            },
            || {},
        )
        .await
        .ok()
}

async fn work(app: &AppHandle, job: &str) -> Said {
    let builder = app.updater_builder();
    // Windows: the setup program starts the app again by itself; without this it would be with this process's own arguments.
    #[cfg(windows)]
    let builder =
        builder.restart_after_install(false).installer_args(["/R", "/ARGS", "--hidden"]).on_before_exit(|| say(&Said::Installing));
    let Ok(updater) = builder.build() else { return Said::Failed };
    let update = match updater.check().await {
        Ok(Some(u)) => u,
        Ok(None) => return Said::Newest,
        Err(_) => return Said::Failed,
    };
    let found = Said::Found { version: update.version.clone(), notes: update.body.clone().filter(|b| !b.trim().is_empty()) };
    if job == "check" {
        return found;
    }
    say(&found);
    let pubkey = pubkey_of(app);
    if job == "download" {
        if cached(&update, &pubkey).is_some() {
            return Said::Downloaded;
        }
        return match fetch(&update).await {
            Some(bytes) if keep(&update, &bytes) => Said::Downloaded,
            _ => Said::Failed,
        };
    }
    let bytes = match cached(&update, &pubkey) {
        Some(b) => b,
        None => match fetch(&update).await {
            Some(b) => b,
            None => return Said::Failed,
        },
    };
    // (Windows: the installation ends this process, so what was kept goes first.)
    drop_cache();
    if update.install(&bytes).is_ok() { Said::Done } else { Said::Failed }
}

/// `grayling-desktop --updates <job>`: the updater's own process. It starts nothing of the app's, and ends when the job is done.
pub fn run_process(job: String, context: tauri::Context<tauri::Wry>) {
    let built = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
            let app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                say(&work(&app, &job).await);
                app.exit(0);
            });
            Ok(())
        })
        .build(context);
    let Ok(app) = built else {
        say(&Said::Failed);
        std::process::exit(1);
    };
    app.run(|_, event| {
        // It has no window whose closing would end it: only the job's end does.
        if let RunEvent::ExitRequested { api, code: None, .. } = event {
            api.prevent_exit();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines() {
        for said in [
            Said::Found { version: "0.2.0".into(), notes: Some("New".into()) },
            Said::Found { version: "0.2.0".into(), notes: None },
            Said::Newest,
            Said::Progress(0.25),
            Said::Installing,
            Said::Downloaded,
            Said::Done,
            Said::Failed,
        ] {
            let line = serde_json::to_string(&said).unwrap();
            assert_eq!(serde_json::from_str::<Said>(&line).unwrap(), said, "{line}");
        }
        assert_eq!(serde_json::to_string(&Said::Newest).unwrap(), "\"newest\"");
        assert_eq!(serde_json::to_string(&Said::Downloaded).unwrap(), "\"downloaded\"");
        assert_eq!(serde_json::to_string(&Said::Progress(0.5)).unwrap(), "{\"progress\":0.5}");
    }

    #[test]
    fn what_the_updater_leaves_behind_is_known_by_its_name() {
        assert!(is_updater_leftover("Grayling-0.1.1-updater-Mk801n"));
        assert!(!is_updater_leftover("Grayling"));
        assert!(!is_updater_leftover("Grayling-notes"));
        assert!(!is_updater_leftover("Other-0.1.1-updater-x"));
    }

    #[cfg(unix)]
    fn sh(script: &str) -> Command {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", script]);
        c
    }

    #[cfg(unix)]
    #[test]
    fn what_the_process_says_is_heard_and_the_last_word_counts() {
        let mut heard = Vec::new();
        let last = listen(sh("echo noise; echo '{\"progress\":0.5}'; echo '\"done\"'"), Duration::from_secs(20), &|| false, |s| {
            heard.push(s.clone())
        });
        assert_eq!(last, Some(Said::Done));
        assert_eq!(heard, [Said::Progress(0.5), Said::Done]);
        assert_eq!(listen(sh("exit 3"), Duration::from_secs(20), &|| false, |_| {}), None);
        assert_eq!(listen(Command::new("/no/such/program"), Duration::from_secs(1), &|| false, |_| {}), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_process_that_says_nothing_is_ended_and_so_is_one_that_is_not_wanted_any_more() {
        let began = std::time::Instant::now();
        assert_eq!(listen(sh("exec sleep 60"), Duration::from_millis(500), &|| false, |_| {}), None);
        assert_eq!(listen(sh("echo '\"newest\"'; exec sleep 60"), Duration::from_secs(60), &|| true, |_| {}), Some(Said::Newest));
        assert!(began.elapsed() < Duration::from_secs(20));
    }

    /// What was downloaded and kept is checked again when it is installed: the same signature, the app's own key (the test vector is the one of the
    /// `minisign-verify` crate: the key, a signature of the bytes "test").
    #[test]
    fn a_kept_package_is_trusted_only_when_its_signature_holds() {
        use base64::Engine;
        let b64 = |t: &str| base64::engine::general_purpose::STANDARD.encode(t);
        let key =
            b64("untrusted comment: minisign public key E7620F1842B4E81F\nRWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3\n");
        let sig = b64(
            "untrusted comment: signature from minisign secret key\nRWQf6LRCGA9i59SLOFxz6NxvASXDJeRtuZykwQepbDEGt87ig1BNpWaVWuNrm73YiIiJbq71Wi+dP9eKL8OC351vwIasSSbXxwA=\ntrusted comment: timestamp:1555779966\tfile:test\nQtKMXWyYcwdpZAlPF7tE2ENJkRd1ujvKjlj1m9RtHTBnZPa5WKU5uWRs5GoP5M/VqE81QFuMKI5k/SfNQUaOAA==\n",
        );
        assert!(signed(b"test", &sig, &key));
        assert!(!signed(b"tests", &sig, &key), "other bytes");
        assert!(!signed(b"", &sig, &key));
        assert!(
            !signed(
                b"test",
                &sig,
                &b64("untrusted comment: minisign public key 0000000000000000\nRWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO4\n")
            ),
            "another key"
        );
        assert!(!signed(b"test", "not base64 at all", &key));
        assert!(!signed(b"test", &sig, ""), "an updater with no key trusts nothing");
    }

    /// The process that reads text boxes has no updater in it: only the updater's own process makes one.
    #[test]
    fn the_app_itself_has_no_updater() {
        let lib = include_str!("lib.rs");
        assert!(!lib.contains("tauri_plugin_updater"), "the updater belongs to its own process (updates::run_process)");
    }
}
