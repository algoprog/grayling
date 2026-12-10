//! The app's own connection to the engine host (docs/design.md, "One engine"): client `desktop`, which watches `state` and `claims`, claims
//! the app's own windows (so that the loop leaves its text boxes alone), answers `try_suggest`, and carries the person's changes of the
//! host's settings, learning, counts and downloads.
//!
//! One thread owns the connection and the pauses: it connects (starting the host when none answers), and when the connection ends
//! connects again with a growing pause. The loop (macOS, Windows) has a connection of its own (`grayling_app::HostLink`); on Linux the
//! input method has one. The host ends by itself when no connection is left.

use grayling_protocol::client::{Client, ClientError, Options};
use grayling_protocol::messages::{App, Event, LearnAction, StateAnswer, Suggestion};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// What the pages know of the host.
#[derive(Debug, Clone, Default)]
pub struct View {
    pub connected: bool,
    pub error: Option<String>,
    pub state: Option<StateAnswer>,
    pub claims: Vec<App>,
}

pub struct HostConn {
    options: Options,
    view: Mutex<View>,
    client: Mutex<Option<Arc<Client>>>,
    stop: AtomicBool,
    wake: (Mutex<bool>, Condvar),
    on_change: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

/// Who the app claims for its own windows: no suggestions of the loop inside them.
pub fn own_claim() -> App {
    App { bundle: Some("com.algoprog.grayling".into()), exe: Some("grayling-desktop".into()), wm_class: Some("grayling-desktop".into()) }
}

/// The instance name of the app's connection. The host keeps counts for each client and instance, and the settings show this client's:
/// on Linux they are the input method's, whose instance is `ibus`; elsewhere the loop's, which has none.
pub fn instance() -> &'static str {
    if cfg!(target_os = "linux") { "ibus" } else { "" }
}

impl HostConn {
    pub fn new(program: Option<PathBuf>, version: &str, engine: &str) -> Arc<HostConn> {
        let mut o = Options::new("desktop", version);
        o.instance = instance().to_string();
        o.program = program;
        o.engine = engine.to_string();
        Arc::new(HostConn {
            options: o,
            view: Mutex::new(View::default()),
            client: Mutex::new(None),
            stop: AtomicBool::new(false),
            wake: (Mutex::new(false), Condvar::new()),
            on_change: Mutex::new(None),
        })
    }

    /// What to do when the view changed (the state is sent to the windows).
    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.on_change.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    }

    fn changed(&self) {
        if let Some(f) = self.on_change.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            f();
        }
    }

    pub fn view(&self) -> View {
        self.view.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_view(&self, f: impl FnOnce(&mut View)) {
        f(&mut self.view.lock().unwrap_or_else(|e| e.into_inner()));
        self.changed();
    }

    pub fn client(&self) -> Option<Arc<Client>> {
        self.client.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The connection, or what to tell the person.
    pub fn need(&self) -> Result<Arc<Client>, String> {
        self.client().filter(|c| !c.is_closed()).ok_or_else(|| "Grayling's engine is not running yet. Try again in a moment.".to_string())
    }

    /// How many suggestions the engine host has answered since it started, for all its clients (the input method's among them), or None when
    /// there is no connection. Linux: the app has no loop of its own, and the input method (another process) asks the host for a suggestion
    /// when a box changes, so a count that moved says that somebody typed.
    pub fn answered(&self) -> Option<u64> {
        let st = self.client().filter(|c| !c.is_closed())?.state().ok()?;
        Some(st.status.stats.map_or(0, |s| s.requests))
    }

    /// Starts the thread that keeps the connection.
    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        let _ = std::thread::Builder::new().name("grayling-host".into()).spawn(move || me.run());
    }

    /// The app is quitting: asks the engine host to end when this is the only connection it has (Hydor, the command line or the input
    /// method may be using it: then it goes on), waiting at most a second, and then ends the connection and the thread. Not for an update's
    /// restart (that is [`HostConn::shutdown`]: the new copy finds the engine as it was).
    pub fn stop_engine_if_alone(&self) {
        // The thread must not connect again (and so start the host again) when the host ends.
        self.stop.store(true, Ordering::SeqCst);
        if let Some(c) = self.client().filter(|c| !c.is_closed()) {
            let began = std::time::Instant::now();
            let budget = Duration::from_secs(1);
            // The loop's own connection was closed a moment ago, and the host may not have seen it end yet (a named pipe on Windows is slower
            // to tell than a socket): ask again while the host says it is not alone, within the second.
            while let Ok(false) = c.stop_if_alone(budget.saturating_sub(began.elapsed()).max(Duration::from_millis(100))) {
                if began.elapsed() + Duration::from_millis(200) >= budget {
                    break;
                }
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        self.shutdown();
    }

    /// Ends the connection and the thread.
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(c) = self.client() {
            c.close();
        }
        let (m, cv) = &self.wake;
        *m.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cv.notify_all();
    }

    /// Wakes the thread from its pause (a connection was asked for).
    pub fn retry_now(&self) {
        let (m, cv) = &self.wake;
        *m.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cv.notify_all();
    }

    fn pause(&self, d: Duration) {
        let (m, cv) = &self.wake;
        let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
        if !*g {
            g = cv.wait_timeout(g, d).unwrap_or_else(|e| e.into_inner()).0;
        }
        *g = false;
    }

    fn connect(self: &Arc<Self>) -> Result<Arc<Client>, ClientError> {
        let me = self.clone();
        let client = Client::connect_or_start(&self.options, move |e| me.event(e))?;
        client.watch(&["state", "claims"])?;
        client.claim(&[own_claim()])?;
        let st = client.state()?;
        let client = Arc::new(client);
        let me = self.clone();
        client.on_close(move || {
            me.set_view(|v| v.connected = false);
            me.retry_now();
        });
        self.set_view(|v| {
            v.connected = true;
            v.error = None;
            v.state = Some(st);
        });
        Ok(client)
    }

    fn event(&self, e: Event) {
        match e {
            Event::State(s) => self.set_view(|v| v.state = Some(*s)),
            Event::Claims(a) => self.set_view(|v| v.claims = a),
            _ => {}
        }
    }

    fn run(self: Arc<Self>) {
        let mut wait = Duration::from_millis(500);
        let mut tries = 0;
        while !self.stop.load(Ordering::SeqCst) {
            match self.connect() {
                Ok(c) => {
                    *self.client.lock().unwrap_or_else(|e| e.into_inner()) = Some(c.clone());
                    wait = Duration::from_millis(500);
                    // Until it ends. A host that is older than this app's program was too young to be replaced when the connection was made
                    // (the host says `busy` for ten seconds: an app that was just updated meets it): ask again, a few times.
                    if !host_is_older(&self.options.engine, &c.host().engine) {
                        tries = 0;
                    }
                    while !self.stop.load(Ordering::SeqCst) && !c.is_closed() {
                        self.pause(Duration::from_secs(5));
                        if tries < 6 && host_is_older(&self.options.engine, &c.host().engine) {
                            tries += 1;
                            c.close();
                        }
                    }
                    *self.client.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    self.set_view(|v| v.connected = false);
                }
                Err(e) => {
                    crate::crashlog::line("host", &format!("connect failed: {}", short(&e)));
                    self.set_view(|v| {
                        v.connected = false;
                        v.error = Some(plain(&e));
                    });
                    self.pause(wait);
                    wait = (wait * 2).min(Duration::from_secs(15));
                }
            }
        }
    }

    // ---- what the pages ask of it

    pub fn set_settings(&self, patch: Value) -> Result<StateAnswer, String> {
        let s = self.need()?.set(patch).map_err(|e| plain(&e))?;
        self.set_view(|v| v.state = Some(s.clone()));
        Ok(s)
    }

    pub fn learn(&self, action: LearnAction) -> Result<StateAnswer, String> {
        let s = self.need()?.learn(action).map_err(|e| plain(&e))?;
        self.set_view(|v| v.state = Some(s.clone()));
        Ok(s)
    }

    pub fn forget_kept(&self) -> Result<(), String> {
        let v = self.need()?.request("kept.forget", Value::Null).map_err(|e| plain(&e))?;
        if let Ok(s) = serde_json::from_value::<StateAnswer>(v) {
            self.set_view(|x| x.state = Some(s));
        }
        Ok(())
    }

    pub fn reset_counts(&self) -> Result<(), String> {
        let v = self.need()?.request("usage.reset", Value::Null).map_err(|e| plain(&e))?;
        if let Ok(s) = serde_json::from_value::<StateAnswer>(v) {
            self.set_view(|x| x.state = Some(s));
        }
        Ok(())
    }

    /// Asks the host to load what is set up (and, the first time, to set it up: the downloads).
    pub fn warm(&self) -> Result<(), String> {
        let s = self.need()?.warm().map_err(|e| plain(&e))?;
        self.set_view(|v| v.state = Some(s));
        Ok(())
    }

    /// Asks the host to forget what failed and to start again now (a download goes on from where it stopped).
    pub fn retry(&self) -> Result<(), String> {
        let s = self.need()?.retry().map_err(|e| plain(&e))?;
        self.set_view(|v| v.state = Some(s));
        Ok(())
    }

    /// The folder the engine keeps its models in (it says where: it may have been told by `GRAYLING_HOME`).
    pub fn cache_dir(&self) -> Result<PathBuf, String> {
        Ok(PathBuf::from(self.need()?.info().map_err(|e| plain(&e))?.cache))
    }

    /// A suggestion for a text box of the app's own pages (the try-it box of the welcome), asked for with the person's `settings` (a fix
    /// of a word typed wrong, the word inside a text, the precision and the next word): the answer as the web package's `SuggestResponse`
    /// (camelCase), or `null` when the host has none yet or the settings leave nothing to ask.
    pub fn suggest(&self, request: Value, settings: &grayling_app::Settings) -> Result<Value, String> {
        let Some(r) = grayling_app::link::page_request(&request, settings)? else {
            return Ok(Value::Null);
        };
        let c = self.need()?;
        match c.suggest(&r) {
            Ok(Suggestion::Answer(a)) => Ok(response(&a)),
            Ok(Suggestion::None(_)) => Ok(Value::Null),
            Err(e) => Err(plain(&e)),
        }
    }
}

/// Whether the host that answered is older than the program this app carries (so that the host should hand over).
pub fn host_is_older(program: &str, host: &str) -> bool {
    grayling_protocol::messages::version_cmp(program, host) == std::cmp::Ordering::Greater
}

/// An answer as the web package's `SuggestResponse`.
pub fn response(a: &grayling_protocol::messages::Answer) -> Value {
    let mut v = json!({
        "word": a.word,
        "next": a.next,
        "conf": a.conf,
        "confNext": a.conf_next,
        "show": a.show,
        "showNext": a.show_next,
        "plan": a.plan,
        "ms": a.ms.total,
    });
    if let Some(l) = &a.lang {
        v["lang"] = json!(l);
    }
    if let Some(m) = &a.model {
        v["model"] = json!(m);
    }
    if let Some(f) = &a.fix {
        v["fix"] = json!({ "back": f.back, "typed": f.typed, "word": f.word, "conf": f.conf, "open": f.open });
    }
    v
}

/// A technical line for the log: never any text (an error of the client holds paths and codes only).
fn short(e: &ClientError) -> String {
    e.to_string().chars().take(160).collect()
}

/// What the person is told of an error of the host.
pub fn plain(e: &ClientError) -> String {
    match e {
        ClientError::Remote(w) => w.message.clone(),
        ClientError::Closed => "Grayling's engine stopped. It will start again.".into(),
        ClientError::Timeout => "Grayling's engine did not answer in time.".into(),
        ClientError::Start(_) | ClientError::Io(_) => "Grayling's engine could not be started.".into(),
        ClientError::Protocol(_) => "Grayling's engine said something that was not understood. Update Grayling.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grayling_protocol::messages::{Answer, Millis, Plan};

    #[test]
    fn an_answer_in_the_shape_of_the_web_packages_response() {
        let a = Answer {
            word: "tions".into(),
            next: " and".into(),
            conf: 0.9,
            conf_next: 0.4,
            theta: 0.3,
            show: true,
            show_next: false,
            plan: Plan::Slm,
            lang: Some("eng_Latn".into()),
            model: None,
            fix: None,
            rows: 0,
            ms: Millis { total: 12.0, llm: 0.0, slm: 12.0 },
            extra: Default::default(),
        };
        let v = response(&a);
        assert_eq!(v["word"], "tions");
        assert_eq!(v["confNext"], 0.4);
        assert_eq!(v["showNext"], false);
        assert_eq!(v["plan"], "slm");
        assert_eq!(v["lang"], "eng_Latn");
        assert!(v.get("model").is_none() && v.get("fix").is_none());
    }

    #[test]
    fn an_older_host_is_one_to_hand_over() {
        assert!(host_is_older("0.1.1", "0.1.0"));
        assert!(!host_is_older("0.1.0", "0.1.0"));
        assert!(!host_is_older("0.1.0", "0.1.1"));
    }

    #[test]
    fn errors_are_plain() {
        assert!(plain(&ClientError::Closed).contains("stopped"));
        assert!(!plain(&ClientError::Start("cannot start /home/someone/x".into())).contains("someone"));
    }
}
