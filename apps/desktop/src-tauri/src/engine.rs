//! The loop of `grayling-app` on macOS and Windows (on Linux the input method, `grayling-ibus`, has it: this module does nothing there).
//!
//! It is started once the welcome is finished (not before: the loop's first request of the engine would start the downloads, and those are
//! the person's to start, with the choice of the smaller one), and watched once a second: a loop that ended by a fault (a panic, a system that could not start) is started again, after a pause that
//! grows, at most five times in ten minutes; then it is given up and the person is told (a problem, and the tray's line).

use crate::core::Core;
use crate::problems::Fact;
use grayling_app::{Config, Handle, HostLink};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How many faults in how long are borne.
pub const FAULTS_MAX: usize = 5;
pub const FAULTS_WINDOW: Duration = Duration::from_secs(600);

/// The pause before the loop is started again after its `n`th fault in a row.
pub fn backoff(n: usize) -> Duration {
    Duration::from_secs(2u64.saturating_pow(n.min(6) as u32).min(60))
}

/// What the faults say: start again after `Some(pause)`, or give up.
pub fn after_fault(faults: &mut VecDeque<Instant>, now: Instant) -> Option<Duration> {
    faults.push_back(now);
    while faults.front().is_some_and(|t| now.duration_since(*t) > FAULTS_WINDOW) {
        faults.pop_front();
    }
    (faults.len() <= FAULTS_MAX).then(|| backoff(faults.len()))
}

/// A loop that was started, and (Windows) the cell with the label of the chip's key cap.
type Started = (Handle, Option<Arc<Mutex<String>>>);

#[derive(Default)]
struct Inner {
    handle: Option<Handle>,
    faults: VecDeque<Instant>,
    gave_up: bool,
    next_try: Option<Instant>,
    /// Windows: the label on the chip's key cap, which the app keeps in step with the setting `accept`.
    #[cfg(windows)]
    cap: Option<Arc<Mutex<String>>>,
}

#[derive(Default)]
pub struct Engine {
    inner: Mutex<Inner>,
}

/// The label of the key that takes a word, as the chip says it.
pub fn cap_label(accept: grayling_app::settings::Accept) -> &'static str {
    match accept {
        grayling_app::settings::Accept::Tab => "Tab",
        grayling_app::settings::Accept::Right => "→",
        grayling_app::settings::Accept::CtrlSpace => "Ctrl+Space",
    }
}

impl Engine {
    pub fn new() -> Engine {
        Engine::default()
    }

    /// Whether this system has a loop of its own in the app.
    pub const fn supported() -> bool {
        cfg!(any(target_os = "macos", windows))
    }

    pub fn running(&self) -> bool {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).handle.as_ref().is_some_and(Handle::is_running)
    }

    /// `desktop.json` was changed here.
    pub fn settings_changed(&self, core: &Core) {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(h) = &g.handle {
            h.settings_changed();
        }
        #[cfg(windows)]
        if let Some(c) = &g.cap
            && let Ok(mut l) = c.lock()
        {
            *l = cap_label(core.settings_value().accept).to_string();
        }
        #[cfg(not(windows))]
        let _ = core;
    }

    /// When the text of a box last changed, on the loop's clock (`Core::clock`): None when no loop runs or no text has changed since it began.
    /// The app waits for a quiet moment with it before it installs an update (updates.rs).
    pub fn last_change(&self) -> Option<grayling_app::clock::Millis> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).handle.as_ref().and_then(Handle::last_change)
    }

    /// Whether a screen reader runs, and whether the loop is quiet for that reason (nothing runs without a loop: nothing is said then).
    pub fn screen_reader(&self) -> grayling_app::ScreenReader {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).handle.as_ref().map(Handle::screen_reader).unwrap_or_default()
    }

    /// Asks the system for the permission to read text boxes (macOS). Works with no loop running, too.
    pub fn ask_permission(&self) {
        #[cfg(target_os = "macos")]
        {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            match &g.handle {
                Some(h) => h.ask_permission(),
                None => {
                    drop(g);
                    let _ = grayling_macos::ax::trusted_with_prompt();
                }
            }
        }
    }

    /// "Improve the last sentence" (the tray item): the loop asks for the sentence before the caret of the box in front. Nothing without a loop.
    pub fn improve(&self) {
        if let Some(h) = self.inner.lock().unwrap_or_else(|e| e.into_inner()).handle.as_ref() {
            h.improve();
        }
    }

    /// Ends the loop: hidden, hotkeys released, what waits sent, the bag written. Waits for it.
    pub fn stop(&self) {
        let h = self.inner.lock().unwrap_or_else(|e| e.into_inner()).handle.take();
        if let Some(h) = h {
            h.quit();
        }
    }

    /// Called once a second: starts the loop when it is wanted, and again after a fault.
    pub fn tick(&self, core: &Arc<Core>) {
        if !Engine::supported() || core.quitting.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let s = core.settings_value();
        let wanted = s.welcomed;
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !wanted {
            return;
        }
        let now = Instant::now();
        if let Some(h) = &g.handle {
            if h.is_running() {
                return;
            }
            // It ended and nobody asked it to.
            g.handle = None;
            crate::crashlog::line("loop", "ended by a fault");
            match after_fault(&mut g.faults, now) {
                Some(pause) => g.next_try = Some(now + pause),
                None => {
                    g.gave_up = true;
                    drop(g);
                    core.report(Fact::LoopGaveUp);
                    return;
                }
            }
        }
        if g.gave_up || g.next_try.is_some_and(|t| now < t) {
            return;
        }
        match start(core) {
            Ok((h, cap)) => {
                g.handle = Some(h);
                #[cfg(windows)]
                {
                    g.cap = cap;
                }
                #[cfg(not(windows))]
                let _ = cap;
                g.next_try = None;
                drop(g);
                core.problems.clear_kind("loop");
                core.notify();
            }
            Err(e) => {
                crate::crashlog::line("loop", &format!("did not start: {}", e.chars().take(120).collect::<String>()));
                match after_fault(&mut g.faults, now) {
                    Some(pause) => g.next_try = Some(now + pause),
                    None => {
                        g.gave_up = true;
                        drop(g);
                        core.report(Fact::LoopGaveUp);
                    }
                }
            }
        }
    }
}

/// Where the `grayling` program is: beside the app (macOS: in the bundle's own folder; Windows: next to the exe; Linux: where the
/// packages put it, or next to the app), else on the PATH.
pub fn find_program() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("GRAYLING_PROGRAM") {
        return Some(p.into());
    }
    let exe = if cfg!(windows) { "grayling.exe" } else { "grayling" };
    let me = std::env::current_exe().ok();
    let dir = me.as_ref().and_then(|m| m.parent()).map(std::path::Path::to_path_buf);
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if cfg!(target_os = "linux") {
        candidates.push("/usr/lib/grayling/grayling".into());
    }
    if let Some(d) = &dir {
        candidates.push(d.join(exe));
        // macOS: Contents/MacOS/grayling (a sidecar), or Contents/Resources/grayling.
        candidates.push(d.join("../Resources").join(exe));
        candidates.push(d.join("../lib/grayling").join(exe));
    }
    if let Some(found) = candidates.into_iter().find(|p| p.is_file()) {
        return Some(found);
    }
    std::env::var_os("PATH").and_then(|path| std::env::split_paths(&path).map(|d| d.join(exe)).find(|p| p.is_file()))
}

#[cfg(target_os = "macos")]
fn start(core: &Arc<Core>) -> Result<Started, String> {
    use grayling_macos::{MacSystem, set_reporter};
    let weak = Arc::downgrade(core);
    // Facts of the system, put in words once each. Only the kinds that mean a problem are looked at.
    // For the end-to-end test of the packed app (tools/e2e/macos-app.sh): `GRAYLING_E2E_REPORT=<file>` also writes every report of the system as a JSON
    // line (technical facts only: error codes, roles, counts, rectangles; never a text), with the milliseconds since the app began.
    let log = std::env::var_os("GRAYLING_E2E_REPORT")
        .and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok())
        .map(std::sync::Mutex::new);
    let t0 = std::time::Instant::now();
    set_reporter(Some(Arc::new(move |r| {
        if let Some(f) = &log {
            use std::io::Write;
            let mut j = r.json();
            if let Some(m) = j.as_object_mut() {
                m.insert("t".into(), serde_json::json!(t0.elapsed().as_millis() as u64));
            }
            if let Ok(mut f) = f.lock() {
                let _ = writeln!(f, "{j}");
            }
        }
        let Some(core) = weak.upgrade() else { return };
        match r.kind {
            "hotkey_refused" => {
                let j = r.json();
                let key = match j.get("key").and_then(|k| k.as_str()) {
                    Some("tab") => "Tab",
                    Some("right") => "→",
                    Some("escape") => "Esc",
                    Some("ctrl+space") => "Ctrl+Space",
                    _ => "a key",
                };
                core.report(Fact::HotkeyTaken { key: key.to_string() });
            }
            "armed" => {
                if r.json().get("count").and_then(|c| c.as_i64()).unwrap_or(0) > 0 && core.problems.clear_kind("hotkey") {
                    core.notify();
                }
            }
            _ => {}
        }
    })));
    let config = config(core, Box::new(MacSystem::new()))?;
    Ok((grayling_app::spawn(config)?, None))
}

#[cfg(windows)]
fn start(core: &Arc<Core>) -> Result<Started, String> {
    use grayling_windows::diag::Problem;
    use grayling_windows::{Options, WinSystem};
    let weak = Arc::downgrade(core);
    let problems = move |p: &Problem| {
        let Some(core) = weak.upgrade() else { return };
        let fact = match p {
            Problem::SecureDesktop => Fact::SecureDesktop,
            Problem::Elevated { exe } => Fact::Elevated { exe: exe.clone() },
            Problem::HotkeyTaken { key, .. } => Fact::HotkeyTaken { key: crate::problems::key_name(*key).to_string() },
            Problem::UiaUnavailable { .. } => Fact::AccessibilityUnavailable,
            Problem::Hung { exe } => Fact::Hung { exe: exe.clone() },
            Problem::Overlay { .. } => Fact::Overlay,
        };
        core.report(fact);
    };
    // For the end-to-end test of the packed app (tools/e2e/app-windows.ps1): `GRAYLING_E2E_REPORT=<file>` has the facts of the system written as JSON lines
    // (technical facts only: error codes, class names, counts, times; never a text), with the milliseconds since the app began.
    type FactLog = Box<dyn Fn(&str) + Send + Sync>;
    let log: Option<FactLog> =
        std::env::var_os("GRAYLING_E2E_REPORT").and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok()).map(|f| {
            let (f, t0) = (std::sync::Mutex::new(f), std::time::Instant::now());
            Box::new(move |m: &str| {
                use std::io::Write;
                if let Ok(mut f) = f.lock() {
                    let _ = writeln!(f, "{}", serde_json::json!({ "t": t0.elapsed().as_millis() as u64, "fact": m }));
                }
            }) as FactLog
        });
    let system = WinSystem::with_options(Options { log, problems: Some(Box::new(problems)) });
    let cap = system.cap_label();
    if let Ok(mut l) = cap.lock() {
        *l = cap_label(core.settings_value().accept).to_string();
    }
    let config = config(core, Box::new(system))?;
    Ok((grayling_app::spawn(config)?, Some(cap)))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn start(_core: &Arc<Core>) -> Result<Started, String> {
    Err("this system has no loop in the app".into())
}

/// What a screen reader is told, in the language of the app (words.rs; the language is looked at each time: the person may change it).
#[allow(dead_code)]
fn speech(core: &Arc<Core>) -> grayling_app::Speech {
    let weak = Arc::downgrade(core);
    Box::new(move |s| {
        let lang = weak.upgrade().map(|c| c.lang()).unwrap_or_default();
        crate::words::spoken(&lang, &s)
    })
}

#[allow(dead_code)]
fn config(core: &Arc<Core>, system: Box<dyn grayling_app::System>) -> Result<Config, String> {
    let program = core.program.clone().unwrap_or_else(|| std::path::PathBuf::from(if cfg!(windows) { "grayling.exe" } else { "grayling" }));
    let version = core.program_version.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let link = HostLink::for_app(program, crate::core::VERSION, &version);
    Ok(Config {
        system,
        link: Box::new(link),
        clock: core.clock.clone(),
        settings: grayling_app::SettingsFile::open(grayling_app::settings_path(&core.data)),
        bag: core.bag.clone(),
        speech: speech(core),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loop_is_started_again_a_few_times_then_given_up() {
        let mut f = VecDeque::new();
        let t0 = Instant::now();
        let mut pauses = Vec::new();
        for i in 0..FAULTS_MAX {
            pauses.push(after_fault(&mut f, t0 + Duration::from_secs(i as u64)).unwrap());
        }
        assert!(pauses.windows(2).all(|w| w[1] >= w[0]), "{pauses:?}");
        assert!(after_fault(&mut f, t0 + Duration::from_secs(10)).is_none());
    }

    #[test]
    fn old_faults_are_forgotten() {
        let mut f = VecDeque::new();
        let t0 = Instant::now();
        for i in 0..FAULTS_MAX {
            after_fault(&mut f, t0 + Duration::from_secs(i as u64));
        }
        let later = t0 + FAULTS_WINDOW + Duration::from_secs(60);
        assert!(after_fault(&mut f, later).is_some());
        assert_eq!(f.len(), 1);
    }

    #[test]
    fn key_caps() {
        assert_eq!(cap_label(grayling_app::settings::Accept::Right), "→");
    }
}
