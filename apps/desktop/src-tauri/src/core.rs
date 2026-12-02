//! The state of the app, shared by the tray, the windows' commands and the threads: the settings, the bag, the connection to the host, the
//! loop, the problems, the update. [`Core::state`] makes the `AppState` of docs/desktop-ui.md; [`Core::notify`] says that something changed
//! (the pages get the `state` event at most every 150 ms, and the tray follows).

use crate::engine::Engine;
use crate::host::HostConn;
use crate::problems::{Fact, Problem, Problems};
use crate::updates::{Channel, UpdateState};
use crate::words::{language, t};
use grayling_app::bag::SharedBag;
use grayling_app::keys::KeyKind;
use grayling_app::{Clock, SettingsFile, SystemClock};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Wry};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The state event is sent at most this often.
pub const EVENT_EVERY: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Serialize)]
pub struct HostOut {
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Permission {
    pub needed: bool,
    pub granted: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct InputOut {
    pub needed: bool,
    pub installed: bool,
    pub active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Month {
    pub month: String,
    pub sentences: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct BagOut {
    pub sentences: usize,
    pub months: Vec<Month>,
    pub key: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateOut {
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<f64>,
}

/// docs/desktop-ui.md, `updated`: this copy was installed by an automatic update, and the page has not said so yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdatedOut {
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// docs/desktop-ui.md, `screen_reader`: whether a screen reader runs, and whether the app is quiet for that reason (it runs and the setting
/// `with_screen_reader` is off).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ScreenReaderOut {
    pub running: bool,
    pub quiet: bool,
}

/// docs/desktop-ui.md, `AppState`, and `update_by` (how this copy is brought up to date: `app`, `store`, `package`, or `none` for a build
/// that has no signing key for it).
#[derive(Debug, Clone, Serialize)]
pub struct AppState {
    pub version: String,
    pub engine: String,
    pub platform: &'static str,
    pub settings: Value,
    pub host: HostOut,
    pub permission: Permission,
    pub input: InputOut,
    pub bag: BagOut,
    pub problems: Vec<Problem>,
    pub update: Option<UpdateOut>,
    /// The version this copy was updated to by itself (with the version's notes), until a page has shown it once.
    pub updated: Option<UpdatedOut>,
    pub autostart: bool,
    pub update_by: &'static str,
    pub screen_reader: ScreenReaderOut,
    /// Whether macOS shows grey words of its own (`Some(true)`), or not (`Some(false)`); `None`: this system has none to turn off.
    pub system_predictions: Option<bool>,
}

pub fn platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

/// What is known of the bag without reading it: the summary is made again only when the files or what waits changed.
#[derive(Default)]
struct BagCache {
    signature: Option<u64>,
    sentences: usize,
    months: Vec<Month>,
}

pub struct Core {
    pub data: PathBuf,
    pub clock: Arc<SystemClock>,
    pub settings: Mutex<SettingsFile>,
    pub bag: SharedBag,
    bag_cache: Mutex<BagCache>,
    pub host: Arc<HostConn>,
    pub engine: Engine,
    pub problems: Problems,
    pub update: UpdateState,
    pub updated: Mutex<Option<UpdatedOut>>,
    pub input: Mutex<InputOut>,
    /// The `grayling` program that comes with the app.
    pub program: Option<PathBuf>,
    pub program_version: Mutex<String>,
    pub channel: Channel,
    /// The updater has a key to check what it downloads.
    pub updater_on: AtomicBool,
    /// Whether the start at sign-in is on, as the system has it.
    pub autostart: AtomicBool,
    /// This run has set the host's language model off for the smaller download (so that the full one can turn it on again).
    pub chose_small: AtomicBool,
    pub quitting: AtomicBool,
    /// Linux: whether the accessibility bus said that a screen reader runs when `grayling-ibus status` was last asked (input.rs). On macOS
    /// and Windows the loop says it.
    pub screen_reader_linux: AtomicBool,
    /// The program in front of the one asked about (the tray's "Leave out …"): macOS and Windows.
    pub front: Mutex<Option<crate::programs::Program>>,
    app: OnceLock<AppHandle<Wry>>,
    wake: (Mutex<bool>, Condvar),
}

impl Core {
    pub fn new(data: PathBuf, program: Option<PathBuf>, channel: Channel) -> Arc<Core> {
        let clock = Arc::new(SystemClock::new());
        let bag = grayling_app::open_bag(&data, clock.clone());
        let settings = SettingsFile::open(grayling_app::settings_path(&data));
        let engine_version = VERSION.to_string();
        let host = HostConn::new(program.clone(), VERSION, &engine_version);
        Arc::new(Core {
            data,
            clock,
            settings: Mutex::new(settings),
            bag,
            bag_cache: Mutex::new(BagCache::default()),
            host,
            engine: Engine::new(),
            problems: Problems::new(),
            update: UpdateState::new(),
            updated: Mutex::new(None),
            input: Mutex::new(InputOut {
                needed: cfg!(target_os = "linux"),
                installed: !cfg!(target_os = "linux"),
                active: !cfg!(target_os = "linux"),
                detail: None,
            }),
            program,
            program_version: Mutex::new(engine_version),
            channel,
            updater_on: AtomicBool::new(false),
            autostart: AtomicBool::new(false),
            chose_small: AtomicBool::new(false),
            quitting: AtomicBool::new(false),
            screen_reader_linux: AtomicBool::new(false),
            front: Mutex::new(None),
            app: OnceLock::new(),
            wake: (Mutex::new(false), Condvar::new()),
        })
    }

    pub fn attach(&self, app: AppHandle<Wry>) {
        let _ = self.app.set(app);
    }

    pub fn app(&self) -> Option<&AppHandle<Wry>> {
        self.app.get()
    }

    /// Something changed: the windows and the tray will be told soon.
    pub fn notify(&self) {
        let (m, cv) = &self.wake;
        *m.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cv.notify_all();
    }

    /// The thread that sends the `state` event (at most every 150 ms) and refreshes the tray.
    pub fn start_notifier(self: &Arc<Self>) {
        let me = self.clone();
        let _ = std::thread::Builder::new().name("grayling-notify".into()).spawn(move || {
            loop {
                {
                    let (m, cv) = &me.wake;
                    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
                    while !*g {
                        g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
                    }
                    *g = false;
                }
                if me.quitting.load(Ordering::SeqCst) {
                    break;
                }
                let state = me.state();
                if let Some(app) = me.app() {
                    // Only windows that exist hear it.
                    let _ = app.emit("state", &state);
                    crate::tray::refresh(app, &me, &state);
                }
                std::thread::sleep(EVENT_EVERY);
            }
        });
    }

    pub fn lang(&self) -> String {
        language(&self.settings.lock().unwrap_or_else(|e| e.into_inner()).get().language)
    }

    pub fn settings_value(&self) -> grayling_app::Settings {
        self.settings.lock().unwrap_or_else(|e| e.into_inner()).get().clone()
    }

    /// Applies a change to `desktop.json` (checked), tells the loop, and notifies.
    pub fn update_settings(&self, patch: &Value) -> Result<(), String> {
        {
            let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
            s.update(patch)?;
        }
        self.engine.settings_changed(self);
        self.notify();
        Ok(())
    }

    /// The bag's summary: how many sentences, in which months.
    fn bag_out(&self) -> BagOut {
        let (key, dir, waiting) = {
            let b = self.bag.lock().unwrap_or_else(|e| e.into_inner());
            (b.key_kind(), b.dir().to_path_buf(), b.waiting())
        };
        let mut h = DefaultHasher::new();
        waiting.hash(&mut h);
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let mut files: Vec<(String, u64, Option<std::time::SystemTime>)> = rd
                .flatten()
                .filter_map(|e| {
                    let m = e.metadata().ok()?;
                    Some((e.file_name().to_string_lossy().into_owned(), m.len(), m.modified().ok()))
                })
                .collect();
            files.sort();
            files.hash(&mut h);
        }
        let sig = h.finish();
        let mut c = self.bag_cache.lock().unwrap_or_else(|e| e.into_inner());
        if c.signature != Some(sig) {
            let listing = self.bag.lock().unwrap_or_else(|e| e.into_inner()).list();
            let mut months: Vec<Month> = Vec::new();
            let mut n = 0;
            if let Ok(l) = listing {
                n = l.entries.len();
                let mut by: std::collections::BTreeMap<String, usize> = Default::default();
                for e in &l.entries {
                    *by.entry(e.month.to_string()).or_default() += 1;
                }
                months = by.into_iter().rev().map(|(month, sentences)| Month { month, sentences }).collect();
            }
            c.signature = Some(sig);
            c.sentences = n;
            c.months = months;
        }
        BagOut {
            sentences: c.sentences,
            months: c.months.clone(),
            key: match key {
                KeyKind::Keychain => "keychain",
                KeyKind::File => "file",
                KeyKind::Memory => "none",
            },
        }
    }

    /// Forces the bag's summary to be made again (after a deletion).
    pub fn bag_changed(&self) {
        self.bag_cache.lock().unwrap_or_else(|e| e.into_inner()).signature = None;
        self.notify();
    }

    pub fn permission(&self) -> Permission {
        #[cfg(target_os = "macos")]
        {
            Permission { needed: true, granted: grayling_macos::ax::trusted() }
        }
        #[cfg(not(target_os = "macos"))]
        {
            Permission { needed: false, granted: true }
        }
    }

    /// The problems: those the systems found, and those that follow from the state.
    pub fn problem_list(
        &self,
        welcomed: bool,
        permission: &Permission,
        input: &InputOut,
        host_error: Option<&str>,
        lang: &str,
    ) -> Vec<Problem> {
        let mut v: Vec<Problem> = self
            .problems
            .facts()
            .iter()
            .map(|f| Problem { kind: f.kind().to_string(), name: f.name().map(str::to_string), text: f.text(lang) })
            .collect();
        if welcomed && permission.needed && !permission.granted {
            v.insert(
                0,
                Problem {
                    kind: "permission".into(),
                    name: None,
                    text: t(lang, "Grayling needs your permission to read the text box you type in. Open Settings to give it."),
                },
            );
        }
        if welcomed && input.needed && !input.installed {
            v.insert(
                0,
                Problem {
                    kind: "input".into(),
                    name: None,
                    text: t(lang, "Grayling's input source is not set up yet. Open Settings to set it up."),
                },
            );
        }
        if let Some(_e) = host_error {
            v.push(Problem { kind: "host".into(), name: None, text: t(lang, "Grayling's engine is not running.") });
        }
        v
    }

    /// The `AppState` of docs/desktop-ui.md.
    pub fn state(&self) -> AppState {
        let s = self.settings_value();
        let view = self.host.view();
        let permission = self.permission();
        let input = self.input.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let lang = language(&s.language);
        let engine = view
            .state
            .as_ref()
            .map(|st| st.status.engine.clone())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| self.program_version.lock().unwrap_or_else(|e| e.into_inner()).clone());
        let problems = self.problem_list(s.welcomed, &permission, &input, if view.connected { None } else { view.error.as_deref() }, &lang);
        AppState {
            version: VERSION.to_string(),
            engine,
            platform: platform(),
            settings: s.to_value(),
            host: HostOut {
                connected: view.connected,
                error: if view.connected { None } else { view.error.clone() },
                settings: view.state.as_ref().and_then(|st| serde_json::to_value(&st.settings).ok()),
                status: view.state.as_ref().and_then(|st| serde_json::to_value(&st.status).ok()),
            },
            permission,
            input,
            bag: self.bag_out(),
            problems,
            update: self.update.out(),
            updated: self.updated.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            autostart: self.autostart.load(Ordering::SeqCst),
            update_by: self.update_by(),
            screen_reader: self.screen_reader(&s),
            system_predictions: crate::predictions::state(),
        }
    }

    pub fn update_by(&self) -> &'static str {
        match self.channel {
            Channel::Store => "store",
            Channel::Package => "package",
            Channel::App => {
                if self.updater_on.load(Ordering::SeqCst) {
                    "app"
                } else {
                    "none"
                }
            }
        }
    }

    /// Whether a screen reader runs: the loop knows (macOS, Windows), or `grayling-ibus` said (Linux).
    pub fn screen_reader_running(&self) -> bool {
        if cfg!(target_os = "linux") { self.screen_reader_linux.load(Ordering::SeqCst) } else { self.engine.screen_reader().running }
    }

    /// What the pages and the tray are told about a screen reader.
    pub fn screen_reader(&self, settings: &grayling_app::Settings) -> ScreenReaderOut {
        let running = self.screen_reader_running();
        ScreenReaderOut { running, quiet: running && !settings.with_screen_reader }
    }

    pub fn is_paused(&self) -> bool {
        self.settings_value().paused(self.clock.wall())
    }

    pub fn report(&self, f: Fact) {
        crate::crashlog::line("problem", f.kind());
        if self.problems.report(f) {
            self.notify();
        }
    }

    /// The state as JSON text for the tests and the logs of facts that hold no text.
    pub fn brief(&self) -> Value {
        let v = self.host.view();
        json!({ "connected": v.connected, "paused": self.is_paused() })
    }
}

impl Core {
    /// Ends what runs for the app: the loop (hidden, hotkeys released, the bag written), the connection to the host (which ends by itself
    /// when no one is left). Can be called more than once.
    pub fn shutdown(&self) {
        if self.quitting.swap(true, Ordering::SeqCst) {
            return;
        }
        self.engine.stop();
        self.host.shutdown();
        self.notify();
    }

    /// The person quits: as [`Core::shutdown`], and the engine host ends too when nobody else uses it (protocol `stop` with `if_alone`).
    pub fn quit(&self) {
        if self.quitting.swap(true, Ordering::SeqCst) {
            return;
        }
        // The loop first: its connection is one of those the host counts.
        self.engine.stop();
        self.host.stop_engine_if_alone();
        self.notify();
    }
}
