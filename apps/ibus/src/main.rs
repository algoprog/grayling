//! `grayling-ibus`: Grayling's suggestions on Linux, as an IBus input method (docs/desktop.md). `ibus-daemon` starts it with `--ibus` when
//! an input context uses the engine; the other commands are for the person:
//!
//! ```text
//! grayling-ibus --ibus            run as the engine (what the component file says)
//! grayling-ibus --xml             print the component file
//! grayling-ibus setup [--remove] [--user] [--no-sources]
//! grayling-ibus status [--json]
//! ```
//!
//! `GRAYLING_FAKE_LINK=1` replaces the engine host with a small brain that knows a few words (tests, tools/e2e/ibus.sh).

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("grayling-ibus is the Linux input method; this system has its own app.");
    std::process::exit(1);
}

#[cfg(target_os = "linux")]
fn main() {
    std::process::exit(linux::main());
}

#[cfg(target_os = "linux")]
mod linux {
    use grayling_app::link::Link;
    use grayling_app::{Config, SettingsFile, SystemClock, spawn};
    use grayling_ibus::hub::{self, Hub, IbusSystem};
    use grayling_ibus::{bus, harness, service, setup};
    use std::path::PathBuf;
    use std::sync::Arc;

    const USAGE: &str = "grayling-ibus: Grayling's suggestions as an IBus input method.

  grayling-ibus setup [--remove] [--user] [--no-sources]   install the component and add the input source (--remove undoes it)
  grayling-ibus status [--json]                            what is ready and what is not
  grayling-ibus --xml                                      print the component file
  grayling-ibus --ibus                                     run as the engine (IBus starts this itself)
";

    /// With `GRAYLING_IBUS_TRACE`: what is asked of the host and what comes back, as counts (never the text), into the trace file.
    struct TraceLink {
        inner: Box<dyn Link>,
        hub: Arc<Hub>,
    }

    impl Link for TraceLink {
        fn start(&mut self, sink: grayling_app::link::LinkSink) {
            let hub = self.hub.clone();
            self.inner.start(Arc::new(move |e| {
                hub.trace(|| match &e {
                    grayling_app::link::LinkEvent::Answer { id, reply } => format!("host answer {id}: {reply:?}"),
                    other => format!("host event {:?}", std::mem::discriminant(other)),
                });
                sink(e)
            }));
        }

        fn ask(&mut self, id: u64, tab: u64, request: &grayling_typing::types::Request, opts: &grayling_app::link::AskOptions) {
            self.hub.trace(|| format!("host ask {id} for box {tab}: {} chars", request.text.chars().count()));
            self.inner.ask(id, tab, request, opts);
        }

        fn cancel(&mut self, id: u64) {
            self.hub.trace(|| format!("host cancel {id}"));
            self.inner.cancel(id);
        }

        fn correct(&mut self, id: u64, tab: u64, ask: &grayling_app::link::CorrectAsk) {
            self.hub.trace(|| format!("host correct {id} for box {tab}: {} chars", ask.text.chars().count()));
            self.inner.correct(id, tab, ask);
        }

        fn warm(&mut self) {
            self.hub.trace(|| "host warm".to_string());
            self.inner.warm();
        }

        fn count(&mut self, counts: grayling_typing::types::Counts) {
            self.inner.count(counts);
        }

        fn judge(&mut self, judged: grayling_typing::types::Judged) {
            self.inner.judge(judged);
        }

        fn keep(&mut self, word: &str) {
            self.inner.keep(word);
        }

        fn provide(&mut self, on: bool, typed_at: u64) {
            self.inner.provide(on, typed_at);
        }

        fn texts_reply(&mut self, reply: grayling_app::link::TextsReply) {
            self.inner.texts_reply(reply);
        }

        fn stop(&mut self) {
            self.inner.stop();
        }
    }

    pub fn main() -> i32 {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let has = |a: &str| args.iter().any(|x| x == a);
        match args.first().map(String::as_str) {
            Some("--xml") => {
                print!("{}", setup::component_xml(&setup::this_program()));
                0
            }
            Some("--version" | "-V") => {
                println!("grayling-ibus {}", env!("CARGO_PKG_VERSION"));
                0
            }
            Some("--help" | "-h" | "help") | None => {
                print!("{USAGE}");
                i32::from(args.is_empty())
            }
            Some("setup") => {
                let r = setup::setup(
                    &setup::Here,
                    setup::SetupOptions { remove: has("--remove"), user_only: has("--user"), no_sources: has("--no-sources") },
                );
                for l in &r.lines {
                    println!("{l}");
                }
                // Not finished (a log-out is left, or a click) is not a failure: what is left is in the lines above.
                i32::from(r.failed)
            }
            Some("status") if has("--json") => {
                println!("{}", setup::status_json(&setup::Here));
                0
            }
            Some("status") => {
                let (text, ok) = setup::status(&setup::Here);
                print!("{text}");
                i32::from(!ok)
            }
            Some("--ibus") => match run() {
                Ok(()) => 0,
                Err(e) => {
                    // Nothing typed is in an error: these are about the bus and the files.
                    eprintln!("grayling-ibus: {e}");
                    1
                }
            },
            Some(other) => {
                eprintln!("grayling-ibus: unknown argument {other}\n\n{USAGE}");
                2
            }
        }
    }

    /// The `grayling` program that starts the engine host: next to this one, or where a package puts it, or on the PATH.
    fn host_program() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("GRAYLING_PROGRAM") {
            return Some(PathBuf::from(p));
        }
        let me = std::env::current_exe().ok();
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(d) = me.as_ref().and_then(|m| m.parent()) {
            candidates.push(d.join("grayling"));
        }
        candidates.extend(["/usr/lib/grayling/grayling", "/usr/bin/grayling"].map(PathBuf::from));
        if let Some(path) = std::env::var_os("PATH") {
            candidates.extend(std::env::split_paths(&path).map(|d| d.join("grayling")));
        }
        candidates.into_iter().find(|p| p.is_file())
    }

    /// The settings window's program, if it is installed.
    fn desktop_program() -> Option<PathBuf> {
        let me = std::env::current_exe().ok();
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(d) = me.as_ref().and_then(|m| m.parent()) {
            candidates.push(d.join("grayling-desktop"));
        }
        candidates.extend(["/usr/bin/grayling-desktop", "/usr/lib/grayling/grayling-desktop"].map(PathBuf::from));
        if let Some(path) = std::env::var_os("PATH") {
            candidates.extend(std::env::split_paths(&path).map(|d| d.join("grayling-desktop")));
        }
        candidates.into_iter().find(|p| p.is_file())
    }

    #[allow(unsafe_code)]
    fn signal_set() -> libc::sigset_t {
        // SAFETY: plain libc calls on a signal set that is ours.
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                libc::sigaddset(&mut set, s);
            }
            set
        }
    }

    /// Blocks the signals that end the program in this thread, before any other thread is started (they inherit it): they are waited for by
    /// [`end_on_signals`], so that the loop can write the bag and the host's connection is closed properly.
    #[allow(unsafe_code)]
    fn block_signals() {
        let set = signal_set();
        // SAFETY: blocking signals of the calling thread only.
        unsafe {
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        }
    }

    /// Waits for one of them in a thread of its own, which then tells the hub to stop.
    #[allow(unsafe_code)]
    fn end_on_signals(hub: Arc<Hub>) {
        let set = signal_set();
        let _ = std::thread::Builder::new().name("grayling-signals".into()).spawn(move || {
            let mut got = 0;
            // SAFETY: waits on the set that was blocked in every thread.
            unsafe {
                libc::sigwait(&set, &mut got);
            }
            hub.shutdown();
        });
    }

    fn run() -> Result<(), String> {
        block_signals();
        let paths = grayling_protocol::paths::Paths::resolve().map_err(|e| format!("no data folder: {e}"))?;
        grayling_app::settings::create_private_dir(&paths.data).map_err(|e| format!("cannot make the data folder: {e}"))?;
        let settings_file = grayling_app::settings_path(&paths.data);

        let version = bus::version();
        let hint = version.is_some_and(bus::has_hint);
        let mut config = hub::Config::new(&settings_file);
        config.hint = hint;
        config.suggest = hub::Suggest::from_env(std::env::var("GRAYLING_IBUS_SUGGEST").ok().as_deref());
        config.settings_program = desktop_program();
        let hub = Hub::new(config);
        if let Some(p) = std::env::var_os("GRAYLING_IBUS_TRACE").filter(|p| !p.is_empty()) {
            hub.set_trace(std::path::Path::new(&p));
        }
        end_on_signals(hub.clone());
        // Whether a screen reader runs: asked of the accessibility bus in a thread of its own, never waited for.
        grayling_ibus::a11y::start(&hub);

        let link: Box<dyn Link> = if std::env::var_os("GRAYLING_FAKE_LINK").is_some_and(|v| v == "1") {
            Box::new(harness::link())
        } else {
            let v = env!("CARGO_PKG_VERSION");
            let mut o = grayling_protocol::client::Options::new("desktop", v);
            o.instance = "ibus".to_string();
            o.program = host_program();
            o.engine = v.to_string();
            Box::new(grayling_app::HostLink::new(o))
        };
        let link: Box<dyn Link> = if std::env::var_os("GRAYLING_IBUS_TRACE").is_some_and(|v| !v.is_empty()) {
            Box::new(TraceLink { inner: link, hub: hub.clone() })
        } else {
            link
        };
        let clock = Arc::new(SystemClock::new());
        let bag = grayling_app::open_bag(&paths.data, clock.clone());
        let handle = spawn(Config {
            system: Box::new(IbusSystem::new(hub.clone())),
            link,
            clock,
            settings: SettingsFile::open(&settings_file),
            bag,
            speech: grayling_app::plain_speech(),
        })?;

        // The menu follows the settings when the settings window (or another copy) changes them.
        let h = hub.clone();
        let _ = std::thread::Builder::new().name("grayling-menu".into()).spawn(move || {
            while !h.is_down() {
                std::thread::sleep(std::time::Duration::from_secs(1));
                h.poll_settings();
            }
        });

        let result = zbus::block_on(async {
            let address = bus::find_here()?;
            let mut svc = service::Service::new(&hub);
            let builder = svc.install(zbus::connection::Builder::address(address.as_str()));
            let conn = builder.build().await.map_err(|e| format!("cannot connect to IBus: {e}"))?;
            svc.attach(&conn);
            let pump = svc.pump.clone();
            conn.request_name(service::BUS_NAME).await.map_err(|e| format!("cannot own {}: {e}", service::BUS_NAME))?;
            // Until the signals end, or IBus goes away.
            futures_lite::future::or(async { pump.run().await }, async { conn.closed().await }).await;
            Ok::<(), String>(())
        });
        hub.shutdown();
        handle.quit();
        result
    }
}
