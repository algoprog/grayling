//! The connection to the engine host, behind a trait ([`Link`]) so that the loop is tested with a fake one ([`crate::fake::FakeLink`]).
//!
//! Every method of [`Link`] returns at once: the loop never waits for the host. What comes back (an answer, the engine's state, the
//! programs claimed, a request for texts, the host going or coming) is told through the [`LinkSink`] given to [`Link::start`], from any
//! thread. [`HostLink`] is the real one, over `grayling_protocol::client` as the client `desktop`: it connects (starting the host when
//! none answers), asks to watch `state`, `claims` and `texts`, and after the host was replaced or died connects again with a growing
//! pause between tries, without losing the counts and kept words waiting for it.

use grayling_protocol::client::{Client, Options};
use grayling_protocol::messages as wire;
use grayling_typing::logic;
use grayling_typing::types as typing;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use grayling_protocol::messages::{App as ClaimedApp, TextsEvent, TextsReply};

/// Why the host has no answer, as it says (`none` of a `suggest`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoAnswer {
    /// Loading or setting up: it starts now.
    Starting,
    /// A newer request of the box, a cancel, or it waited 2 s.
    Dropped,
    Memory,
    Failed,
    Off,
    /// Another client asked about the same text in the last two seconds: the box is left alone until the focus moves.
    Elsewhere,
}

/// What the host said to a request.
#[derive(Clone, PartialEq)]
pub enum Reply {
    Answer(Box<typing::Answer>),
    None(NoAnswer),
}

/// Never shows the words: an answer holds the word typed wrong.
impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reply::Answer(a) => write!(f, "Answer(show: {}, fix: {})", a.show, a.fix.is_some()),
            Reply::None(w) => write!(f, "None({w:?})"),
        }
    }
}

/// What a correction is asked to be (`mode` of the protocol's `correct`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CorrectMode {
    /// Correct the sentence: only what the gate keeps, as edits.
    Fix,
    /// Rewrite it as a whole (Improve, on request only).
    Improve,
}

/// The protocol's `CorrectRequest` (docs/protocol.md, "Whole sentences"), as the app sends it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorrectAsk {
    /// The sentence: from the sentence before's end, or the box's start, to the mark that ends it. At most 400 characters.
    pub text: String,
    /// What the box holds before it (at most 300 characters), when something does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    pub mode: CorrectMode,
    /// The language of the text, when the app knows it (it does not: the engine finds it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
}

/// Never shows the text.
impl std::fmt::Debug for CorrectAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CorrectAsk({:?}, {} characters)", self.mode, self.text.chars().count())
    }
}

/// One change of a correction: the characters `start..end` of the sentence (counted in characters, not bytes) become `replacement`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorrectEdit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
    /// What kind of change it is (spelling, case, grammar…), as the engine says.
    #[serde(default)]
    pub kind: String,
}

impl std::fmt::Debug for CorrectEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CorrectEdit({}..{}, {} characters, {})", self.start, self.end, self.replacement.chars().count(), self.kind)
    }
}

/// The protocol's `Correction`: the sentence with the shown edits applied (Fix) or the rewrite (Improve).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Correction {
    pub text: String,
    #[serde(default)]
    pub edits: Vec<CorrectEdit>,
    /// What it took, in milliseconds (the protocol's `Millis`: `total` is read when it is an object).
    #[serde(default, deserialize_with = "millis")]
    pub ms: f64,
}

fn millis<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_f64().or_else(|| v.get("total").and_then(serde_json::Value::as_f64)).unwrap_or(0.0))
}

impl std::fmt::Debug for Correction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Correction({} characters, {} edits)", self.text.chars().count(), self.edits.len())
    }
}

/// Why the host has no correction (`none` of a `correct`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoCorrection {
    /// Corrections are off in the engine.
    Off,
    /// The larger language model does not run.
    NoModel,
    /// The gate kept no change.
    NothingToFix,
    /// Another correction is under way, or a suggestion goes first.
    Busy,
    /// An error, or a host that does not know the method.
    Failed,
}

/// What the host said to a correction.
#[derive(Clone, PartialEq)]
pub enum CorrectReply {
    Correction(Box<Correction>),
    None(NoCorrection),
}

impl std::fmt::Debug for CorrectReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CorrectReply::Correction(c) => write!(f, "{c:?}"),
            CorrectReply::None(w) => write!(f, "None({w:?})"),
        }
    }
}

/// What the host says when it has no correction.
pub fn no_correction_of(why: &str) -> NoCorrection {
    match why {
        "off" => NoCorrection::Off,
        "no language model" => NoCorrection::NoModel,
        "nothing to fix" => NoCorrection::NothingToFix,
        "busy" => NoCorrection::Busy,
        _ => NoCorrection::Failed,
    }
}

/// The host's answer to a `correct`: `{"none": "<why>"}`, or the correction. An answer that is neither is a failure.
pub fn correct_reply_of(v: &serde_json::Value) -> CorrectReply {
    if let Some(why) = v.get("none").and_then(serde_json::Value::as_str) {
        return CorrectReply::None(no_correction_of(why));
    }
    match serde_json::from_value::<Correction>(v.clone()) {
        Ok(c) => CorrectReply::Correction(Box::new(c)),
        Err(_) => CorrectReply::None(NoCorrection::Failed),
    }
}

/// What the link tells the loop.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkEvent {
    /// The host is connected (true) or gone (false). Asks are not sent while it is gone.
    Host(bool),
    /// The engine's state changed (or was learned on connecting).
    State(typing::State),
    /// The answer to a request the loop sent (its `id`).
    Answer { id: u64, reply: Reply },
    /// The answer to a correction the loop asked for (its `id`).
    Corrected { id: u64, reply: CorrectReply },
    /// The programs that clients of the host show suggestions in.
    Claims(Vec<ClaimedApp>),
    /// The host asks for texts for a learning run (answer with [`Link::texts_reply`]).
    Texts(TextsEvent),
}

/// Where a link tells the loop what happened.
pub type LinkSink = Arc<dyn Fn(LinkEvent) + Send + Sync>;

/// What goes with a request besides its text (the person's settings).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AskOptions {
    pub precision: f64,
    pub next_word: bool,
    pub fix_typos: bool,
    /// The text is partial (see `System::partial`): the host matches it with another client's text by its end.
    pub partial: bool,
}

/// The host, as the loop sees it. No method waits.
pub trait Link: Send {
    /// Begins to connect (and to reconnect, for as long as the link lives). May be called once.
    fn start(&mut self, sink: LinkSink);
    /// A request for a suggestion; its answer comes as [`LinkEvent::Answer`] with `id`. `tab` is the box's id: a newer request of a
    /// box drops the one before it.
    fn ask(&mut self, id: u64, tab: u64, request: &typing::Request, opts: &AskOptions);
    /// The request `id` is no longer wanted.
    fn cancel(&mut self, id: u64);
    /// A sentence to correct or improve (the protocol's `correct`); the answer comes as [`LinkEvent::Corrected`] with `id`. Cancelled by [`Link::cancel`].
    /// Added: a link that has no host to ask (the default) never answers.
    fn correct(&mut self, _id: u64, _tab: u64, _ask: &CorrectAsk) {}
    /// A text box has the focus: load what is set up (never starts the set-up of a first run).
    fn warm(&mut self);
    /// What suggestions did (counts only, each at most 5000: the loop splits them).
    fn count(&mut self, counts: typing::Counts);
    /// Guesses judged against what was typed (counts only).
    fn judge(&mut self, judged: typing::Judged);
    /// A word the person kept as typed: never offered as a typo again.
    fn keep(&mut self, word: &str);
    /// This client has texts to learn from (`on`), or not; `typed_at` is when the person last typed (ms since 1970, 0: unknown).
    fn provide(&mut self, on: bool, typed_at: u64);
    /// The answer to [`LinkEvent::Texts`].
    fn texts_reply(&mut self, reply: TextsReply);
    /// Ends the connection and whatever the link runs.
    fn stop(&mut self);
}

// ---- the conversions between the rules' types and the protocol's ----

fn plan_of(p: wire::Plan) -> typing::Plan {
    match p {
        wire::Plan::Mix => typing::Plan::Mix,
        wire::Plan::Llm => typing::Plan::Llm,
        wire::Plan::Slm => typing::Plan::Slm,
    }
}

/// The host's answer, as the rules read it.
pub fn answer_of(a: wire::Answer) -> typing::Answer {
    typing::Answer {
        word: a.word,
        next: a.next,
        conf: a.conf,
        conf_next: a.conf_next,
        show: a.show,
        show_next: a.show_next,
        plan: Some(plan_of(a.plan)),
        lang: a.lang,
        model: a.model,
        ms: Some(a.ms.total),
        fix: a.fix.map(|f| typing::Fix { back: f.back as i64, typed: f.typed, word: f.word, conf: f.conf, open: f.open }),
    }
}

/// What the host says when it has no answer.
pub fn no_answer_of(why: &str) -> NoAnswer {
    match why {
        "starting" => NoAnswer::Starting,
        "dropped" => NoAnswer::Dropped,
        "memory" => NoAnswer::Memory,
        "off" => NoAnswer::Off,
        "elsewhere" => NoAnswer::Elsewhere,
        _ => NoAnswer::Failed,
    }
}

pub fn state_of(s: wire::State) -> typing::State {
    match s {
        wire::State::Waiting => typing::State::Waiting,
        wire::State::SettingUp => typing::State::SettingUp,
        wire::State::Starting => typing::State::Starting,
        wire::State::Ready => typing::State::Ready,
        wire::State::Failed => typing::State::Failed,
        wire::State::Off => typing::State::Off,
    }
}

/// The request the rules made, as the host reads it, with the person's settings and the box's id as the tab.
pub fn request_of(r: &typing::Request, tab: u64, o: &AskOptions) -> wire::SuggestRequest {
    wire::SuggestRequest {
        surface: match r.surface {
            typing::Surface::Chat => wire::Surface::Chat,
            typing::Surface::Doc => wire::Surface::Doc,
            typing::Surface::Text => wire::Surface::Text,
        },
        text: r.text.clone(),
        reply: r.reply.clone(),
        prev: r.prev.clone(),
        doc: r.doc.clone(),
        session: r.session.clone(),
        after: r.after.clone(),
        apart: r.apart,
        want: match r.want {
            Some(typing::Want::Fix) => wire::Want::Fix,
            _ => wire::Want::All,
        },
        fix: o.fix_typos,
        partial: o.partial,
        precision: Some(o.precision),
        next: Some(o.next_word),
        tab: Some(tab.to_string()),
        ..wire::SuggestRequest::default()
    }
}

/// A request from a text box of the app's own pages (the try-it box of the welcome), as `grayling/web` sends it, with what the
/// person's settings make of it, as the Node client's `optionsFor` does for an app's page: the page sends no `fix`, precision or next
/// word, which are the settings' to say (left out, the host would never look for a word typed wrong). `client` (one id for each box)
/// is the host's `tab`; the surface is plain text. `None`: nothing to ask for (the fix alone, or the word inside a text, is off).
pub fn page_request(request: &serde_json::Value, s: &crate::Settings) -> Result<Option<wire::SuggestRequest>, String> {
    let mut r: wire::SuggestRequest =
        serde_json::from_value(request.clone()).map_err(|_| "That is not a request for a suggestion.".to_string())?;
    let fix_alone = r.want == wire::Want::Fix;
    // Inside a text (with the word to fit before what follows): no next word.
    let inside = r.after.is_some() && !fix_alone;
    let off = if fix_alone { !s.fix_typos } else { inside && !s.mid_text };
    if off {
        return Ok(None);
    }
    r.tab = Some(request.get("client").and_then(serde_json::Value::as_str).unwrap_or("app").chars().take(60).collect());
    r.surface = wire::Surface::Text;
    r.fix = s.fix_typos;
    r.precision = Some(s.precision);
    r.next = Some(s.next_word && !inside);
    Ok(Some(r))
}

fn wire_counts(c: &typing::Counts) -> wire::Counts {
    let mut m = serde_json::Map::new();
    for (k, v) in wire::Counts::KEYS.iter().zip(c.to_array()) {
        m.insert((*k).to_string(), json!(v.min(wire::USAGE_CAP)));
    }
    wire::Counts::from_map(&m).unwrap_or_default()
}

fn wire_judged(j: &typing::Judged) -> wire::Judged {
    let mut out = wire::Judged::new();
    for p in typing::PLANS {
        if let Some(b) = j.get(p) {
            let total: Vec<u64> = b.total.iter().map(|t| (*t).min(wire::USAGE_CAP)).collect();
            let right: Vec<u64> = b.right.iter().zip(&total).map(|(r, t)| (*r).min(*t)).collect();
            out.insert(
                match p {
                    typing::Plan::Mix => "mix",
                    typing::Plan::Llm => "llm",
                    typing::Plan::Slm => "slm",
                }
                .to_string(),
                wire::Bins { right, total },
            );
        }
    }
    out
}

// ---- the real link ----

/// What the link's thread is told.
enum Job {
    Ask {
        id: u64,
        request: Box<wire::SuggestRequest>,
    },
    Cancel(u64),
    Correct {
        id: u64,
        ask: Box<CorrectAsk>,
    },
    Warm,
    Count(typing::Counts),
    Judge(typing::Judged),
    Keep(String),
    Provide {
        on: bool,
        typed_at: u64,
    },
    Texts(TextsReply),
    /// The connection with this number ended.
    Closed(u64),
    Stop,
}

/// What waits for a host that is not there.
const KEPT_MAX: usize = 100;
/// How long a correction may take: the language model may have to start first.
const CORRECT_TIMEOUT: Duration = Duration::from_secs(20);
const BACKOFF_FIRST: Duration = Duration::from_millis(250);
const BACKOFF_MAX: Duration = Duration::from_secs(10);

/// The real link: a thread of its own owns the connection and the pauses.
pub struct HostLink {
    options: Options,
    tx: Option<Sender<Job>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl HostLink {
    /// A link that connects as `options.client` (which should be `desktop`); `options.program` is the `grayling` program to start when
    /// none answers.
    pub fn new(options: Options) -> HostLink {
        HostLink { options, tx: None, thread: None }
    }

    /// The link of the desktop app: client `desktop`, starting `program` (the `grayling` that comes inside the app).
    pub fn for_app(program: std::path::PathBuf, app_version: &str, engine_version: &str) -> HostLink {
        let mut o = Options::new("desktop", app_version);
        o.program = Some(program);
        o.engine = engine_version.to_string();
        HostLink::new(o)
    }

    fn send(&self, j: Job) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(j);
        }
    }
}

impl Link for HostLink {
    fn start(&mut self, sink: LinkSink) {
        if self.tx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let worker = Worker::new(self.options.clone(), sink, tx.clone());
        self.tx = Some(tx);
        self.thread = std::thread::Builder::new().name("grayling-link".into()).spawn(move || worker.run(rx)).ok();
    }

    fn ask(&mut self, id: u64, tab: u64, request: &typing::Request, opts: &AskOptions) {
        self.send(Job::Ask { id, request: Box::new(request_of(request, tab, opts)) });
    }

    fn cancel(&mut self, id: u64) {
        self.send(Job::Cancel(id));
    }

    fn correct(&mut self, id: u64, _tab: u64, ask: &CorrectAsk) {
        self.send(Job::Correct { id, ask: Box::new(ask.clone()) });
    }

    fn warm(&mut self) {
        self.send(Job::Warm);
    }

    fn count(&mut self, counts: typing::Counts) {
        self.send(Job::Count(counts));
    }

    fn judge(&mut self, judged: typing::Judged) {
        self.send(Job::Judge(judged));
    }

    fn keep(&mut self, word: &str) {
        self.send(Job::Keep(word.to_string()));
    }

    fn provide(&mut self, on: bool, typed_at: u64) {
        self.send(Job::Provide { on, typed_at });
    }

    fn texts_reply(&mut self, reply: TextsReply) {
        self.send(Job::Texts(reply));
    }

    fn stop(&mut self) {
        self.send(Job::Stop);
        self.tx = None;
        // The thread ends when it has dealt with the stop; one that is in the middle of starting the host (up to 15 s) is left to end by
        // itself, so that the app can quit.
        if let Some(t) = self.thread.take() {
            let end = Instant::now() + Duration::from_millis(500);
            while !t.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

impl Drop for HostLink {
    fn drop(&mut self) {
        self.send(Job::Stop);
    }
}

struct Worker {
    options: Options,
    sink: LinkSink,
    jobs: Sender<Job>,
    client: Option<Arc<Client>>,
    /// The last client, kept after it closed: `reconnect` puts back what it watched and provided.
    last: Option<Arc<Client>>,
    generation: u64,
    up: bool,
    /// Our ids of the requests out, and the client's.
    out: Arc<Mutex<HashMap<u64, u64>>>,
    // Waiting for a host:
    counts: typing::Counts,
    judged: typing::Judged,
    kept: VecDeque<String>,
    provide: Option<(bool, u64)>,
}

impl Worker {
    fn new(options: Options, sink: LinkSink, jobs: Sender<Job>) -> Worker {
        Worker {
            options,
            sink,
            jobs,
            client: None,
            last: None,
            generation: 0,
            up: false,
            out: Arc::new(Mutex::new(HashMap::new())),
            counts: typing::Counts::default(),
            judged: typing::Judged::default(),
            kept: VecDeque::new(),
            provide: None,
        }
    }

    fn tell(&self, e: LinkEvent) {
        (self.sink)(e);
    }

    fn run(mut self, rx: Receiver<Job>) {
        let mut backoff = BACKOFF_FIRST;
        let mut next_try = Instant::now();
        loop {
            if self.client.is_none() {
                let now = Instant::now();
                if now >= next_try {
                    match self.connect() {
                        Ok(()) => backoff = BACKOFF_FIRST,
                        Err(()) => {
                            if self.up {
                                self.up = false;
                                self.tell(LinkEvent::Host(false));
                            }
                            next_try = Instant::now() + backoff;
                            backoff = (backoff * 2).min(BACKOFF_MAX);
                        }
                    }
                    continue;
                }
                match rx.recv_timeout(next_try - now) {
                    Ok(job) => {
                        if self.job(job) {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match rx.recv() {
                    Ok(job) => {
                        if self.job(job) {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            }
        }
    }

    /// Connects (or connects again), puts back what the host should know and tells the loop.
    fn connect(&mut self) -> Result<(), ()> {
        let sink = self.sink.clone();
        let on_event = move |e: wire::Event| match e {
            wire::Event::State(s) => sink(LinkEvent::State(state_of(s.status.state))),
            wire::Event::Claims(a) => sink(LinkEvent::Claims(a)),
            wire::Event::Texts(t) => sink(LinkEvent::Texts(t)),
            wire::Event::Other(..) => {}
        };
        let client = match &self.last {
            Some(old) => old.reconnect(),
            None => Client::connect_or_start(&self.options, on_event).and_then(|c| {
                c.watch(&["state", "claims", "texts"])?;
                Ok(c)
            }),
        };
        let Ok(client) = client else { return Err(()) };
        let client = Arc::new(client);
        self.generation += 1;
        let (jobs, generation) = (self.jobs.clone(), self.generation);
        client.on_close(move || {
            let _ = jobs.send(Job::Closed(generation));
        });
        if let Some((on, at)) = self.provide
            && client.provide(on, at).is_err()
        {
            return Err(());
        }
        let state = client.state().map(|s| state_of(s.status.state));
        self.out.lock().expect("lock").clear();
        self.last = Some(client.clone());
        self.client = Some(client);
        self.up = true;
        self.tell(LinkEvent::Host(true));
        if let Ok(s) = state {
            self.tell(LinkEvent::State(s));
        }
        self.send_waiting();
        Ok(())
    }

    /// Sends what waited for a host.
    fn send_waiting(&mut self) {
        let Some(c) = self.client.clone() else { return };
        let counts = std::mem::take(&mut self.counts);
        let judged = std::mem::take(&mut self.judged);
        if counts != typing::Counts::default() || judged != typing::Judged::default() {
            self.usage(&c, counts, judged);
        }
        for w in std::mem::take(&mut self.kept) {
            let c = c.clone();
            std::thread::spawn(move || drop(c.keep(&w)));
        }
    }

    fn usage(&mut self, c: &Arc<Client>, counts: typing::Counts, judged: typing::Judged) {
        let c = c.clone();
        let (wc, wj) = (wire_counts(&counts), wire_judged(&judged));
        std::thread::spawn(move || {
            let j = (!wj.is_empty()).then_some(&wj);
            let _ = c.usage(&wc, j);
        });
    }

    /// Whether the link ends.
    fn job(&mut self, job: Job) -> bool {
        match job {
            Job::Stop => {
                if let Some(c) = self.client.take() {
                    c.close();
                }
                return true;
            }
            Job::Closed(g) => {
                if g == self.generation && self.client.take().is_some() {
                    self.out.lock().expect("lock").clear();
                    self.up = false;
                    self.tell(LinkEvent::Host(false));
                }
            }
            Job::Ask { id, request } => {
                let Some(c) = self.client.clone() else {
                    self.tell(LinkEvent::Answer { id, reply: Reply::None(NoAnswer::Failed) });
                    return false;
                };
                match c.suggest_async(&request) {
                    Ok((cid, rx)) => {
                        self.out.lock().expect("lock").insert(id, cid);
                        let (sink, out) = (self.sink.clone(), self.out.clone());
                        std::thread::spawn(move || {
                            let reply = match rx.recv() {
                                Ok(Ok(wire::Suggestion::Answer(a))) => Reply::Answer(Box::new(answer_of(*a))),
                                Ok(Ok(wire::Suggestion::None(why))) => Reply::None(no_answer_of(&why)),
                                _ => Reply::None(NoAnswer::Failed),
                            };
                            out.lock().expect("lock").remove(&id);
                            sink(LinkEvent::Answer { id, reply });
                        });
                    }
                    Err(_) => self.tell(LinkEvent::Answer { id, reply: Reply::None(NoAnswer::Failed) }),
                }
            }
            Job::Correct { id, ask } => {
                let Some(c) = self.client.clone() else {
                    self.tell(LinkEvent::Corrected { id, reply: CorrectReply::None(NoCorrection::Failed) });
                    return false;
                };
                // The protocol has no cancel for it that this client could name from here: a correction that is no longer wanted is answered and
                // dropped by the loop (the engine ends one it is not working on at once).
                self.out.lock().expect("lock").remove(&id);
                let sink = self.sink.clone();
                std::thread::spawn(move || {
                    let fields = serde_json::to_value(&*ask).unwrap_or_default();
                    let reply = match c.request_with("correct", fields, CORRECT_TIMEOUT) {
                        Ok(v) => correct_reply_of(&v),
                        Err(_) => CorrectReply::None(NoCorrection::Failed),
                    };
                    sink(LinkEvent::Corrected { id, reply });
                });
            }
            Job::Cancel(id) => {
                let cid = self.out.lock().expect("lock").get(&id).copied();
                if let (Some(cid), Some(c)) = (cid, self.client.clone()) {
                    std::thread::spawn(move || drop(c.cancel(cid)));
                }
            }
            Job::Warm => {
                if let Some(c) = self.client.clone() {
                    let sink = self.sink.clone();
                    std::thread::spawn(move || {
                        if let Ok(s) = c.warm() {
                            sink(LinkEvent::State(state_of(s.status.state)));
                        }
                    });
                }
            }
            Job::Count(counts) => match self.client.clone() {
                Some(c) => self.usage(&c, counts, typing::Judged::default()),
                None => self.counts = logic::add_counts(&self.counts, &counts),
            },
            Job::Judge(judged) => match self.client.clone() {
                Some(c) => self.usage(&c, typing::Counts::default(), judged),
                None => logic::merge_judged(&mut self.judged, &judged),
            },
            Job::Keep(w) => match self.client.clone() {
                Some(c) => {
                    std::thread::spawn(move || drop(c.keep(&w)));
                }
                None => {
                    if self.kept.len() >= KEPT_MAX {
                        self.kept.pop_front();
                    }
                    self.kept.push_back(w);
                }
            },
            Job::Provide { on, typed_at } => {
                self.provide = Some((on, typed_at));
                if let Some(c) = self.client.clone() {
                    std::thread::spawn(move || drop(c.provide(on, typed_at)));
                }
            }
            Job::Texts(reply) => {
                if let Some(c) = self.client.clone() {
                    let v = serde_json::to_value(&reply).unwrap_or_default();
                    std::thread::spawn(move || drop(c.request("texts", v)));
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_and_answers_convert() {
        let r = typing::Request {
            text: "Hello w".into(),
            after: Some("!".into()),
            apart: true,
            want: Some(typing::Want::Fix),
            ..typing::Request::default()
        };
        let w = request_of(&r, 7, &AskOptions { precision: 0.3, next_word: false, fix_typos: true, partial: false });
        assert_eq!(w.text, "Hello w");
        assert_eq!(w.tab.as_deref(), Some("7"));
        assert_eq!(w.precision, Some(0.3));
        assert_eq!(w.next, Some(false));
        assert!(w.fix && w.apart);
        assert_eq!(w.want, wire::Want::Fix);
        assert_eq!(no_answer_of("elsewhere"), NoAnswer::Elsewhere);
        assert_eq!(no_answer_of("whatever"), NoAnswer::Failed);
        assert_eq!(state_of(wire::State::SettingUp), typing::State::SettingUp);
    }

    #[test]
    fn a_page_asks_with_the_settings() {
        // As grayling/web sends it after "definately" and a space: no `fix`, which the settings decide (on unless turned off).
        let page = json!({ "surface": "chat", "text": "I will definately ", "client": "c1" });
        let s = crate::Settings::default();
        let r = page_request(&page, &s).unwrap().unwrap();
        assert!(r.fix, "the word at the caret is asked for with a fix of the word before it");
        assert_eq!(
            (r.precision, r.next, r.tab.as_deref(), r.surface, r.want),
            (Some(0.2), Some(true), Some("c1"), wire::Surface::Text, wire::Want::All)
        );
        let fix = json!({ "surface": "text", "text": "I will definately,", "want": "fix" });
        let r = page_request(&fix, &s).unwrap().unwrap();
        assert!(r.fix && r.want == wire::Want::Fix);
        assert_eq!(r.tab.as_deref(), Some("app"), "a box with no id: the app's");

        // Fixing turned off: no fix alone, and the word is asked for without one.
        let mut off = s.clone();
        off.fix_typos = false;
        assert!(page_request(&fix, &off).unwrap().is_none());
        assert!(!page_request(&page, &off).unwrap().unwrap().fix);

        // Inside a text: no next word; turned off, nothing (but a fix alone, which reads what follows the word, still goes).
        let mid = json!({ "surface": "text", "text": "I would like to m", "after": " you tomorrow.", "client": "c1" });
        assert_eq!(page_request(&mid, &s).unwrap().unwrap().next, Some(false));
        let mut no_mid = s.clone();
        no_mid.mid_text = false;
        assert!(page_request(&mid, &no_mid).unwrap().is_none());
        let fix_mid = json!({ "surface": "text", "text": "I saw teh", "after": " cat", "want": "fix" });
        assert_eq!(page_request(&fix_mid, &no_mid).unwrap().unwrap().after.as_deref(), Some(" cat"));

        // The person's precision and next word; a long id cut to 60 characters; not a request: an error.
        let mut sure = s.clone();
        sure.precision = 0.5;
        sure.next_word = false;
        let r = page_request(&json!({ "surface": "text", "text": "Thank you very mu", "client": "x".repeat(80) }), &sure).unwrap().unwrap();
        assert_eq!((r.precision, r.next, r.tab.map(|t| t.len())), (Some(0.5), Some(false), Some(60)));
        assert!(page_request(&json!("definately"), &s).is_err());
    }

    #[test]
    fn a_correction_is_read_as_the_protocol_writes_it() {
        let v = json!({ "text": "I will definitely go.", "edits": [{ "start": 7, "end": 16, "replacement": "definitely", "kind": "spelling" }], "ms": 612.0 });
        let CorrectReply::Correction(c) = correct_reply_of(&v) else { panic!("a correction") };
        assert_eq!((c.text.as_str(), c.edits.len(), c.edits[0].kind.as_str(), c.ms), ("I will definitely go.", 1, "spelling", 612.0));
        // `ms` as the protocol's Millis object, and no edits (an Improve).
        let v = json!({ "text": "Better.", "ms": { "total": 40.0, "llm": 40.0, "slm": 0.0 } });
        let CorrectReply::Correction(c) = correct_reply_of(&v) else { panic!("a correction") };
        assert_eq!((c.edits.len(), c.ms), (0, 40.0));
        for (why, w) in [
            ("off", NoCorrection::Off),
            ("no language model", NoCorrection::NoModel),
            ("nothing to fix", NoCorrection::NothingToFix),
            ("busy", NoCorrection::Busy),
            ("x", NoCorrection::Failed),
        ] {
            assert_eq!(correct_reply_of(&json!({ "none": why })), CorrectReply::None(w));
        }
        assert_eq!(correct_reply_of(&json!({ "edits": 3 })), CorrectReply::None(NoCorrection::Failed));
        // What is sent: only what the protocol has, `mode` in lower case, nothing that is not there.
        let ask = CorrectAsk { text: "Hi there.".into(), before: None, mode: CorrectMode::Improve, lang: None };
        assert_eq!(serde_json::to_value(&ask).unwrap(), json!({ "text": "Hi there.", "mode": "improve" }));
    }

    #[test]
    fn counts_convert_in_the_order_of_the_fields() {
        let c = typing::Counts { shown: 3, fix_kept: 9, mid_saved: 4, ..typing::Counts::default() };
        let w = wire_counts(&c);
        assert_eq!((w.shown, w.fix_kept, w.mid_saved, w.taken), (3, 9, 4, 0));
        let mut j = typing::Judged::default();
        logic::add_verdict(&mut j, typing::Plan::Mix, 0.5, true);
        let wj = wire_judged(&j);
        assert_eq!(wj["mix"].total[20], 1);
        assert_eq!(wj["mix"].right[20], 1);
    }
}
