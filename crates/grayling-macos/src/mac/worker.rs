//! The Accessibility thread. One thread with a run loop of its own holds the `AXObserver` of the active program and answers requests of
//! the loop's thread (read, insert, replace, rectangles) from a queue; notifications and requests are handled one at a time on this
//! thread, so nothing here needs a lock but the queue.
//!
//! **A hung program.** Every Accessibility call times out after 0.25 s, but a program that hangs makes each one cost that. The thread says
//! when it began its current job (`busy_since`); a request that finds it busy for longer than the read limit gives `None` at once, and a
//! thread that has been busy for 5 s is given up (it ends when its call returns) and replaced by a new one for the same program.
//!
//! **Trust.** What is read is the box with the focus; nothing of it is logged (reports hold counts and codes); keys are not listened to.

use super::around;
use super::ax::{self, AxError, Element, Observer, Value, names};
use super::hotkeys;
use super::input_source;
use super::popup;
use super::post::Typist;
use super::reader::{self, Path};
use super::report::{self, Report};
use crate::logic::{self, BoxKind, Dedup, Note, Probe, ReplacePlan, TextMap};
use grayling_app::system::{App, BoxState, Event, Font, Key, Rect};
use objc2_application_services::{AXObserver, AXUIElement};
use objc2_core_foundation::{CFRetained, CFRunLoop, CFRunLoopSource, CFRunLoopSourceContext, CFString, kCFRunLoopDefaultMode};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A browser's accessibility switch is put on once it has been the active program this long.
pub const SWITCH_AFTER: Duration = Duration::from_secs(2);
/// And taken off again when it has not been the active program for this long (`GRAYLING_SWITCH_IDLE_SECS` shortens it, for the tests).
pub const SWITCH_IDLE_OFF: Duration = Duration::from_secs(600);

fn switch_idle_off() -> Duration {
    std::env::var("GRAYLING_SWITCH_IDLE_SECS").ok().and_then(|s| s.parse::<u64>().ok()).map_or(SWITCH_IDLE_OFF, Duration::from_secs)
}
/// How long the thread may be stuck in one job before it is replaced.
pub const STUCK_REPLACE: Duration = Duration::from_secs(5);
/// How often the safety poll looks at the box with the focus (programs that send few notifications).
pub const POLL_EVERY: Duration = Duration::from_millis(350);
/// The longest a typed word is waited for.
pub const LAND_LIMIT: Duration = Duration::from_millis(150);

/// Milliseconds since this program began (monotonic).
pub fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// The program with the focus, as the main thread learned it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppInfo {
    pub pid: i32,
    pub bundle: Option<String>,
    pub name: String,
    pub bundle_path: Option<String>,
}

impl AppInfo {
    pub fn app(&self) -> App {
        App { pid: self.pid.max(0) as u32, bundle: self.bundle.clone(), exe: None, name: self.name.clone(), wm_class: None }
    }
}

/// What the thread is asked.
pub enum Cmd {
    /// The active program changed (or the permission came): attach to it.
    Activate(AppInfo),
    /// Nobody (the program ended, the session went away): let go.
    Detach,
    /// A notification: what it means, and a hash of its element.
    Note(Note, u64),
    Read(Sender<Option<BoxState>>),
    Insert(String, Sender<bool>),
    Replace {
        id: u64,
        start: usize,
        end: usize,
        word: String,
        tx: Sender<bool>,
    },
    /// Rectangles of spans (bytes of the loop's text) of the box `id`.
    Rects {
        id: u64,
        spans: Vec<(usize, usize)>,
        line_h: f64,
        tx: Sender<Vec<Option<Rect>>>,
    },
    /// The loop wants suggestions (true) or does not (paused, off, the program left out): see `System::wanted`.
    Wanted(bool),
    /// Take every switch we turned on off again, and say when done.
    Release(Sender<()>),
    Stop,
}

struct Waker {
    rl: CFRetained<CFRunLoop>,
    source: CFRetained<CFRunLoopSource>,
}

// SAFETY: `CFRunLoopSourceSignal` and `CFRunLoopWakeUp` may be called from any thread (Apple's documentation of both says so); the
// objects are only used for those two calls from other threads.
unsafe impl Send for Waker {}

/// The commands waiting for the thread, and how to wake it.
#[derive(Default)]
pub struct Queue {
    q: Mutex<VecDeque<Cmd>>,
    waker: Mutex<Option<Waker>>,
}

impl Queue {
    pub fn push(&self, c: Cmd) {
        if let Ok(mut q) = self.q.lock() {
            q.push_back(c);
        }
        if let Ok(w) = self.waker.lock()
            && let Some(w) = w.as_ref()
        {
            w.source.signal();
            w.rl.wake_up();
        }
    }

    fn pop(&self) -> Option<Cmd> {
        self.q.lock().ok().and_then(|mut q| q.pop_front())
    }
}

/// What the loop's thread holds of a worker thread.
pub struct Worker {
    pub queue: Arc<Queue>,
    busy_since: Arc<AtomicU64>,
    abandoned: Arc<AtomicBool>,
}

impl Worker {
    /// Starts a thread. `events` is where events go; `info` the program to attach to first (if any).
    pub fn spawn(events: Sender<Event>, info: Option<AppInfo>) -> Result<Worker, String> {
        let queue = Arc::new(Queue::default());
        let busy_since = Arc::new(AtomicU64::new(0));
        let abandoned = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::channel::<()>();
        let (q2, b2, a2) = (queue.clone(), busy_since.clone(), abandoned.clone());
        std::thread::Builder::new()
            .name("grayling-ax".into())
            .spawn(move || run(q2, b2, a2, events, ready_tx))
            .map_err(|e| e.to_string())?;
        ready_rx.recv_timeout(Duration::from_secs(2)).map_err(|_| "the Accessibility thread did not start".to_string())?;
        if let Some(i) = info {
            queue.push(Cmd::Activate(i));
        }
        Ok(Worker { queue, busy_since, abandoned })
    }

    /// How long the thread has been in its current job, in ms (0: idle).
    pub fn busy_for(&self) -> u64 {
        match self.busy_since.load(Ordering::SeqCst) {
            0 => 0,
            t => now_ms().saturating_sub(t).max(1),
        }
    }

    /// Gives the thread up: it ends when it can.
    pub fn abandon(&self) {
        self.abandoned.store(true, Ordering::SeqCst);
        self.queue.push(Cmd::Stop);
    }

    pub fn stop(&self) {
        self.queue.push(Cmd::Stop);
    }
}

// ---- the thread

struct Cell {
    core: std::cell::RefCell<Core>,
    queue: Arc<Queue>,
}

/// What the observer's callback gets (it lives as long as the core).
struct CbCtx {
    queue: Arc<Queue>,
}

unsafe extern "C-unwind" fn observer_callback(
    _obs: NonNull<AXObserver>,
    element: NonNull<AXUIElement>,
    notification: NonNull<CFString>,
    refcon: *mut c_void,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `refcon` is the `CbCtx` of the core, which outlives its observer (see `Core`'s field order); it is only read.
        let ctx = unsafe { &*(refcon as *const CbCtx) };
        // SAFETY: the notification name is a live CFString for the call.
        let name = unsafe { notification.as_ref() }.to_string();
        if let Some(n) = logic::note_of(&name) {
            // SAFETY: the element is live for the call; `retained` takes its own reference.
            let token = unsafe { Element::retained(element) }.token();
            ctx.queue.push(Cmd::Note(n, token));
        }
    }));
}

unsafe extern "C-unwind" fn perform(info: *mut c_void) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `info` is the `Cell` of this thread (see `run`), alive until the thread ends.
        let cell = unsafe { &*(info as *const Cell) };
        drain(cell);
    }));
}

fn drain(cell: &Cell) {
    // A job that makes the run loop run again (it does not) would find the core borrowed: it is then left for the next signal.
    let Ok(mut core) = cell.core.try_borrow_mut() else {
        return;
    };
    while let Some(c) = cell.queue.pop() {
        core.busy.store(now_ms(), Ordering::SeqCst);
        let stop = core.handle(c);
        core.busy.store(0, Ordering::SeqCst);
        if stop {
            return;
        }
    }
}

fn run(queue: Arc<Queue>, busy: Arc<AtomicU64>, abandoned: Arc<AtomicBool>, events: Sender<Event>, ready: Sender<()>) {
    let Some(rl) = CFRunLoop::current() else {
        return;
    };
    let cb = Arc::new(CbCtx { queue: queue.clone() });
    let cell = Box::new(Cell { core: std::cell::RefCell::new(Core::new(events, busy, abandoned.clone(), cb)), queue: queue.clone() });
    let info = &*cell as *const Cell as *mut c_void;
    let mut ctx = CFRunLoopSourceContext {
        version: 0,
        info,
        retain: None,
        release: None,
        copyDescription: None,
        equal: None,
        hash: None,
        schedule: None,
        cancel: None,
        perform: Some(perform),
    };
    // SAFETY: `ctx` is a valid context for the call (CF copies it); `info` stays valid until the thread ends, after the source is removed.
    let Some(source) = (unsafe { CFRunLoopSource::new(None, 0, &mut ctx) }) else {
        return;
    };
    rl.add_source(Some(&source), unsafe { kCFRunLoopDefaultMode });
    if let Ok(mut w) = queue.waker.lock() {
        *w = Some(Waker { rl: rl.clone(), source: source.clone() });
    }
    let _ = ready.send(());
    // The first poll is a poll's wait away; whatever was queued before the source existed is taken now.
    drain(&cell);
    loop {
        // Runs until the poll interval is over (sources are handled meanwhile); a timeout is what drives the safety poll.
        let began = Instant::now();
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, POLL_EVERY.as_secs_f64(), false);
        // A run loop with nothing to wait for returns at once: never spin.
        if began.elapsed() < Duration::from_millis(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        if abandoned.load(Ordering::SeqCst) {
            break;
        }
        // A stop that came through the queue.
        drain(&cell);
        if cell.core.try_borrow().map(|c| c.stopped).unwrap_or(false) {
            break;
        }
        if let Ok(mut core) = cell.core.try_borrow_mut() {
            core.busy.store(now_ms(), Ordering::SeqCst);
            core.poll();
            core.busy.store(0, Ordering::SeqCst);
        }
    }
    rl.remove_source(Some(&source), unsafe { kCFRunLoopDefaultMode });
    source.invalidate();
    if let Ok(mut w) = queue.waker.lock() {
        *w = None;
    }
    // The core (and its observer) go before the callback context.
    drop(cell);
}

// ---- the core

/// What is known of the element with the focus.
struct Focus {
    el: Element,
    /// The names of the element's attributes (for the harness's report only).
    attrs: String,
    probe: Probe,
    kind: BoxKind,
    id: u64,
    classes: Vec<String>,
    classes_at: Instant,
    title: String,
    title_at: Option<Instant>,
    observed: bool,
    /// Notifications of the element not yet registered (the program answered `CannotComplete`: it is still starting); tried again by `poll`.
    pending: Vec<&'static str>,
    /// The window's move/resize notifications are registered.
    window_done: bool,
    /// Selection and length as the last read or poll saw them.
    sig: Option<(isize, isize, i64)>,
    /// The font of the caret's line, read from web content at most once a second.
    font_memo: reader::FontMemo,
    /// How many times this focus has been read (the text around is read only after the first: the loop has said by then whether it wants the program).
    reads: u32,
    /// The text around the box as it was last read (kept for the box between reads: it is read again after 3 s at the soonest).
    around: Option<AroundKept>,
}

/// The text around a box, and when it was read.
struct AroundKept {
    at: Instant,
    text: Option<String>,
}

/// What a read left for a replacement to use.
struct Last {
    id: u64,
    map: TextMap,
    caret: usize,
    total: Option<usize>,
    path: Path,
    sel_len: usize,
}

struct Core {
    // The observer goes first: it must be dropped before `ctx`, which its callbacks read.
    observer: Option<Observer>,
    ctx: Arc<CbCtx>,
    events: Sender<Event>,
    busy: Arc<AtomicU64>,
    abandoned: Arc<AtomicBool>,
    stopped: bool,
    info: AppInfo,
    app: Option<Element>,
    /// Notifications of the application not yet registered, tried again by `poll`.
    pending_app: Vec<&'static str>,
    window: Option<Element>,
    focus: Option<Focus>,
    next_id: u64,
    last: Option<Last>,
    dedup: Dedup,
    typist: Option<Typist>,
    enabled: HashSet<i32>,
    enable_tries: u32,
    /// The loop wants suggestions now (`System::wanted`); the switch of a browser is only put on while it does.
    loop_wants: bool,
    /// When the active program became active (a switch is put on only for input after that).
    active_since: Instant,
    /// The programs whose accessibility switch we put on (and take off again), with the last moment each was the active program.
    switched: HashMap<i32, Instant>,
    /// Programs in which `AXTextInputMarkedRange` has been seen with a length (so that none there means that nothing is being composed).
    marked_seen: HashSet<i32>,
    /// When the window list was last looked at for the accent menu, for which program, and what it showed (kept for a moment: a read follows every key).
    menu_seen: Option<(Instant, i32, bool)>,
    /// The active program is a Chromium browser or an Electron program (it has a switch).
    has_switch: bool,
    /// Programs whose reads of the text around the box keep going over the budget (left alone for a while).
    around_strikes: HashMap<i32, logic::Strikes>,
}

fn refcon(ctx: &Arc<CbCtx>) -> *mut c_void {
    Arc::as_ptr(ctx) as *mut c_void
}

impl Core {
    fn new(events: Sender<Event>, busy: Arc<AtomicU64>, abandoned: Arc<AtomicBool>, ctx: Arc<CbCtx>) -> Core {
        Core {
            observer: None,
            ctx,
            events,
            busy,
            abandoned,
            stopped: false,
            info: AppInfo::default(),
            app: None,
            pending_app: Vec::new(),
            window: None,
            focus: None,
            next_id: 0,
            last: None,
            dedup: Dedup::default(),
            typist: Typist::new(),
            enabled: HashSet::new(),
            enable_tries: 0,
            loop_wants: true,
            active_since: Instant::now(),
            switched: HashMap::new(),
            marked_seen: HashSet::new(),
            menu_seen: None,
            has_switch: false,
            around_strikes: HashMap::new(),
        }
    }

    fn send(&mut self, e: Event, token: u64) {
        if self.abandoned.load(Ordering::SeqCst) {
            return;
        }
        let note = match e {
            Event::Focus => Note::Focus,
            Event::Changed => Note::Changed,
            Event::Moved => Note::Moved,
            Event::Blur => Note::Destroyed,
            _ => Note::Changed,
        };
        // A focus event of our own making is told whatever was said before it; the others are merged when they say the same.
        let fresh = if matches!(e, Event::Focus | Event::Blur) { true } else { self.dedup.accept(note, token, now_ms()) };
        if fresh {
            report::emit_with(|| Report::new("event").name("event", &format!("{e:?}")).int("pid", self.info.pid as i64));
            let _ = self.events.send(e);
        }
    }

    fn handle(&mut self, c: Cmd) -> bool {
        match c {
            Cmd::Activate(info) => self.activate(info),
            Cmd::Detach => {
                self.detach();
                self.send(Event::Blur, 0);
            }
            Cmd::Note(n, token) => self.on_note(n, token),
            Cmd::Read(tx) => {
                let r = self.read();
                let _ = tx.send(r);
            }
            Cmd::Insert(text, tx) => {
                let r = self.insert(&text);
                let _ = tx.send(r);
            }
            Cmd::Replace { id, start, end, word, tx } => {
                let r = self.replace(id, start, end, &word);
                let _ = tx.send(r);
            }
            Cmd::Rects { id, spans, line_h, tx } => {
                let r = self.rects(id, &spans, line_h);
                let _ = tx.send(r);
            }
            Cmd::Wanted(on) => {
                self.loop_wants = on;
                if !on {
                    self.release_switches();
                }
            }
            Cmd::Release(tx) => {
                self.release_switches();
                let _ = tx.send(());
            }
            Cmd::Stop => {
                self.release_switches();
                self.detach();
                self.stopped = true;
                return true;
            }
        }
        false
    }

    // ---- attaching

    fn detach(&mut self) {
        self.unobserve_focus();
        self.observer = None;
        self.app = None;
        self.window = None;
        self.focus = None;
        self.last = None;
        self.dedup.reset();
    }

    fn activate(&mut self, info: AppInfo) {
        self.detach();
        self.info = info.clone();
        // Never ourselves: our own windows are not boxes to suggest in.
        if info.pid <= 0 || info.pid as u32 == std::process::id() || !ax::trusted() {
            report::emit_with(|| {
                Report::new("activate").int("pid", info.pid as i64).flag("attached", false).flag("trusted", ax::trusted())
            });
            self.send(Event::Blur, 0);
            return;
        }
        let app = Element::application(info.pid);
        match Observer::new(info.pid, Some(observer_callback)) {
            Ok(obs) => {
                self.observer = Some(obs);
                self.pending_app = vec![names::N_FOCUSED_ELEMENT, names::N_FOCUSED_WINDOW, names::N_MAIN_WINDOW];
                // A program that has only just started answers `CannotComplete`: a few tries a moment apart, and `poll` goes on trying.
                for i in 0..4 {
                    self.add_app_notes(&app);
                    if self.pending_app.is_empty() {
                        break;
                    }
                    if i < 3 {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
            Err(e) => {
                report::emit_with(|| {
                    Report::new("observer").int("pid", info.pid as i64).int("error", e.0 as i64).name("error_name", e.name())
                });
            }
        }
        self.app = Some(app);
        self.enable_tries = 0;
        self.active_since = Instant::now();
        self.has_switch = info.bundle.as_deref().is_some_and(logic::is_chromium_browser)
            || info.bundle_path.as_deref().is_some_and(|p| std::path::Path::new(p).join(logic::ELECTRON_FRAMEWORK).exists());
        self.refocus(true);
        report::emit_with(|| {
            Report::new("activate")
                .int("pid", info.pid as i64)
                .flag("attached", self.observer.is_some())
                .flag("text_box", self.is_text_box())
        });
    }

    /// Chromium browsers and Electron programs only build their accessibility tree when told a client wants it.
    /// Puts a browser's accessibility switch on: the loop wants suggestions, the program is a Chromium browser or an Electron program, and it has
    /// been the active program for 2 s (not merely passed through). Nothing about the keyboard or the mouse is looked at. Returns whether the switch
    /// was put on just now.
    fn maybe_switch(&mut self) -> bool {
        let pid = self.info.pid;
        if !self.loop_wants || self.app.is_none() || self.enabled.contains(&pid) {
            return false;
        }
        if !self.has_switch {
            self.enabled.insert(pid);
            return false;
        }
        let since = self.active_since.elapsed().as_secs_f64();
        if since < SWITCH_AFTER.as_secs_f64() || self.enable_tries >= 60 {
            return false;
        }
        let on = self.enable_web();
        self.enable_tries += 1;
        if on {
            self.switched.insert(pid, Instant::now());
            report::emit_with(|| Report::new("switch").flag("on", true).int("pid", pid as i64).num("active_s", since));
        }
        on
    }

    /// Takes the switch of programs that have not been the active program for ten minutes off again (Chromium's accessibility mode costs memory
    /// and time, and nobody is typing there).
    fn expire_switches(&mut self) {
        let pid = self.info.pid;
        if let Some(t) = self.switched.get_mut(&pid) {
            *t = Instant::now();
        }
        let stale: Vec<i32> = self.switched.iter().filter(|(_, t)| t.elapsed() > switch_idle_off()).map(|(p, _)| *p).collect();
        for p in stale {
            self.release_pid(p);
        }
    }

    /// Takes off again every switch put on: the loop does not want suggestions, or we end.
    fn release_switches(&mut self) {
        let pids: Vec<i32> = self.switched.keys().copied().collect();
        for pid in pids {
            self.release_pid(pid);
        }
        self.enable_tries = 0;
    }

    fn release_pid(&mut self, pid: i32) {
        if self.switched.remove(&pid).is_none() {
            return;
        }
        let app = Element::application(pid);
        let r = app.set_bool(names::ENHANCED_USER_INTERFACE, false);
        let m = app.set_bool(names::MANUAL_ACCESSIBILITY, false);
        let state = app.bool(names::ENHANCED_USER_INTERFACE).unwrap_or(false);
        self.enabled.remove(&pid);
        report::emit_with(|| {
            Report::new("switch")
                .flag("on", false)
                .int("pid", pid as i64)
                .int("error", r.err().map_or(0, |e| e.0 as i64))
                .int("error_manual", m.err().map_or(0, |e| e.0 as i64))
                .flag("reads_back", state)
        });
    }

    fn enable_web(&mut self) -> bool {
        let Some(app) = self.app.clone() else { return true };
        let info = self.info.clone();
        if self.enabled.contains(&info.pid) {
            return true;
        }
        let mut ok = true;
        if info.bundle.as_deref().is_some_and(logic::is_chromium_browser) {
            // Chromium honours both names. Chrome answers `NotImplemented` (-25208) to the first (and `AttributeUnsupported` to the second) and
            // still takes the switch: its pages have a tree and rectangles 1–3 s later (measured: nothing for 20 s of asking, then the
            // focused element and the rectangle 1–3 s after the set). So what counts is what the attribute reads back.
            let a = app.set_bool(names::ENHANCED_USER_INTERFACE, true);
            let b = app.set_bool(names::MANUAL_ACCESSIBILITY, true);
            let state = app.bool(names::ENHANCED_USER_INTERFACE).unwrap_or(false);
            ok = state || a.is_ok() || b.is_ok();
            // Said on the first try, every twentieth and when it took, not on all sixty.
            if self.enable_tries == 0 || ok || self.enable_tries.is_multiple_of(20) {
                report::emit_with(|| {
                    Report::new("enable")
                        .int("try", self.enable_tries as i64)
                        .name("what", "AXEnhancedUserInterface+AXManualAccessibility")
                        .int("error", a.err().map_or(0, |e| e.0 as i64))
                        .int("error_manual", b.err().map_or(0, |e| e.0 as i64))
                        .flag("reads_back", state)
                });
            }
        }
        let electron = info.bundle_path.as_deref().is_some_and(|p| std::path::Path::new(p).join(logic::ELECTRON_FRAMEWORK).exists());
        if electron {
            let r = app.set_bool(names::MANUAL_ACCESSIBILITY, true);
            report::emit_with(|| {
                Report::new("enable").name("what", "AXManualAccessibility").int("error", r.err().map_or(0, |e| e.0 as i64))
            });
            ok &= r.is_ok();
        }
        // A program that is still starting says `CannotComplete`: it is asked again (`poll`), not given up on.
        if ok {
            self.enabled.insert(info.pid);
        }
        ok
    }

    /// Registers the application's notifications still pending; one that the program is too busy for (`CannotComplete`) stays pending.
    fn add_app_notes(&mut self, app: &Element) {
        let Some(obs) = &self.observer else { return };
        let ctx = refcon(&self.ctx);
        let mut still = Vec::new();
        for n in std::mem::take(&mut self.pending_app) {
            // SAFETY: the context outlives the observer (see `Core`).
            match unsafe { obs.add(app, n, ctx) } {
                Ok(()) => report::emit_with(|| Report::new("observe").name("notification", n).int("error", 0)),
                Err(e) => {
                    report::emit_with(|| {
                        Report::new("observe").name("notification", n).int("error", e.0 as i64).name("error_name", e.name())
                    });
                    if e.is_hung() {
                        still.push(n);
                    }
                }
            }
        }
        self.pending_app = still;
    }

    /// Registers the focused element's notifications (and its window's) that are still pending.
    fn observe_focus(&mut self) {
        let Some(obs) = &self.observer else { return };
        let ctx = refcon(&self.ctx);
        let app = self.app.clone();
        let Some(f) = &mut self.focus else { return };
        if matches!(f.kind, BoxKind::Other) {
            return;
        }
        let mut still = Vec::new();
        for n in std::mem::take(&mut f.pending) {
            // SAFETY: as above.
            match unsafe { obs.add(&f.el, n, ctx) } {
                Ok(()) => f.observed = true,
                Err(e) => {
                    report::emit_with(|| {
                        Report::new("observe").name("notification", n).int("error", e.0 as i64).name("error_name", e.name())
                    });
                    if e.is_hung() {
                        still.push(n);
                    }
                }
            }
        }
        f.pending = still;
        if !f.window_done
            && let Some(app) = app
            && let Ok(w) = app.element(names::FOCUSED_WINDOW)
        {
            let mut all = true;
            for n in [names::N_WINDOW_MOVED, names::N_WINDOW_RESIZED] {
                // SAFETY: as above.
                if unsafe { obs.add(&w, n, ctx) }.is_err() {
                    all = false;
                }
            }
            f.window_done = all;
            self.window = Some(w);
        }
    }

    fn is_text_box(&self) -> bool {
        self.focus.as_ref().is_some_and(|f| matches!(f.kind, BoxKind::Text { .. } | BoxKind::Secure))
    }

    fn unobserve_focus(&mut self) {
        if let (Some(obs), Some(f)) = (&self.observer, &self.focus)
            && f.observed
        {
            for n in [names::N_VALUE, names::N_SELECTED_TEXT, names::N_DESTROYED] {
                obs.remove(&f.el, n);
            }
        }
        if let (Some(obs), Some(w)) = (&self.observer, &self.window) {
            for n in [names::N_WINDOW_MOVED, names::N_WINDOW_RESIZED] {
                obs.remove(w, n);
            }
        }
        self.window = None;
    }

    /// Looks at what has the focus now and observes it. Returns whether it is another element than before.
    fn refocus(&mut self, announce: bool) -> bool {
        let Some(app) = self.app.clone() else { return false };
        let new = match app.element(names::FOCUSED_UI_ELEMENT) {
            Ok(e) => Some(e),
            Err(e) => {
                report::emit_with(|| Report::new("focused").int("error", e.0 as i64).name("error_name", e.name()));
                None
            }
        };
        let same = match (&new, &self.focus) {
            (Some(n), Some(f)) => *n == f.el,
            (None, None) => true,
            _ => false,
        };
        if same {
            return false;
        }
        let was_text = self.is_text_box();
        self.unobserve_focus();
        self.focus = None;
        self.last = None;
        if let Some(el) = new {
            self.next_id += 1;
            let probe = reader::probe(&el).unwrap_or_default();
            let kind = logic::classify(&probe);
            let f = Focus {
                el: el.clone(),
                attrs: if report::listening() { el.attribute_names().unwrap_or_default().join(",") } else { String::new() },
                probe: probe.clone(),
                kind,
                id: self.next_id,
                classes: Vec::new(),
                classes_at: Instant::now() - Duration::from_secs(60),
                title: String::new(),
                title_at: None,
                observed: false,
                pending: vec![names::N_VALUE, names::N_SELECTED_TEXT, names::N_DESTROYED],
                window_done: false,
                sig: None,
                font_memo: reader::FontMemo::default(),
                reads: 0,
                around: None,
            };
            report::emit_with(|| {
                let k = match kind {
                    BoxKind::Text { .. } => "text",
                    BoxKind::Secure => "secure",
                    BoxKind::Other => "other",
                };
                Report::new("focus")
                    .int("pid", self.info.pid as i64)
                    .name("role", &probe.role)
                    .name("subrole", &probe.subrole)
                    .name("autocomplete", &probe.autocomplete)
                    .name("attributes", &f.attrs)
                    .flag("own_suggestions", logic::own_suggestions(&probe))
                    .name("text_box", k)
                    .flag("value_settable", probe.value_settable)
                    .flag("range_settable", probe.range_settable)
                    .flag("marker_range_settable", probe.marker_range_settable)
                    .flag("editable_ancestor", probe.editable_ancestor)
            });
            self.focus = Some(f);
            self.observe_focus();
            if let Some(f) = &self.focus {
                report::emit_with(|| Report::new("focus_observed").flag("observed", f.observed).int("pending", f.pending.len() as i64));
            }
        }
        if announce {
            if self.is_text_box() {
                self.send(Event::Focus, 0);
            } else if was_text {
                self.send(Event::Blur, 0);
            }
        }
        true
    }

    // ---- notifications and the safety poll

    fn on_note(&mut self, n: Note, token: u64) {
        match n {
            Note::Focus => {
                if !self.dedup.accept(Note::Focus, token, now_ms()) {
                    return;
                }
                self.refocus(true);
            }
            Note::Destroyed => {
                if self.dedup.accept(Note::Destroyed, token, now_ms()) {
                    let was = self.is_text_box();
                    self.unobserve_focus();
                    self.focus = None;
                    self.last = None;
                    if was {
                        self.send(Event::Blur, 0);
                    }
                    // Something else may have the focus already.
                    self.refocus(true);
                }
            }
            Note::Changed => {
                if self.is_text_box() {
                    self.send(Event::Changed, token);
                }
            }
            Note::Moved => {
                if self.is_text_box() {
                    self.send(Event::Moved, token);
                }
            }
        }
    }

    /// Programs that send few notifications (web content before it is switched on): the focused element, and the selection and length of the
    /// box, are looked at; a difference is a change.
    fn poll(&mut self) {
        if self.app.is_none() || !ax::trusted() {
            return;
        }
        self.expire_switches();
        if self.maybe_switch() {
            // The tree of the page exists soon: look at what has the focus again.
            self.focus = None;
            self.refocus(true);
        }
        if let Some(app) = self.app.clone()
            && !self.pending_app.is_empty()
        {
            self.add_app_notes(&app);
        }
        if self.refocus(true) {
            return;
        }
        if self.focus.as_ref().is_some_and(|f| !f.pending.is_empty() || !f.window_done) {
            self.observe_focus();
        }
        let Some(f) = &self.focus else { return };
        if !matches!(f.kind, BoxKind::Text { .. }) {
            return;
        }
        // The accent menu opens a moment after a key goes down and the box tells nothing of it: the window list is looked at here, and a
        // difference is a change (the loop reads again, and hides what shows, or shows again when the menu is gone).
        let pid = self.info.pid;
        let open = popup::accent_menu_open(pid);
        let was = self.menu_seen.is_some_and(|(_, p, v)| p == pid && v);
        self.menu_seen = Some((Instant::now(), pid, open));
        if open != was {
            report::emit_with(|| Report::new("poll_change").flag("accent_menu", open));
            self.send(Event::Changed, 0);
            return;
        }
        let Some(f) = &self.focus else { return };
        let sig = signature(&f.el);
        if sig.is_some() && sig != f.sig {
            let first = f.sig.is_none();
            if let Some(f) = &mut self.focus {
                f.sig = sig;
            }
            if !first {
                report::emit_with(|| Report::new("poll_change"));
                self.send(Event::Changed, 0);
            }
        }
    }

    // ---- reading

    fn read(&mut self) -> Option<BoxState> {
        self.app.as_ref()?;
        // The box with the focus *now*: a notification may be on its way.
        self.refocus(false);
        let info = self.info.clone();
        let f = self.focus.as_mut()?;
        let id = f.id;
        let kind = f.kind;
        let mut b = BoxState {
            app: info.app(),
            id,
            before: String::new(),
            picked: String::new(),
            after: String::new(),
            composing: false,
            secure: false,
            classes: Vec::new(),
            title: String::new(),
            caret: None,
            bounds: None,
            font: None,
            rtl: false,
            editable: false,
            own_suggestions: false,
            around: None,
        };
        let editable = match kind {
            BoxKind::Other => return None,
            BoxKind::Secure => {
                // A password box: nothing of it is read.
                b.secure = true;
                report::emit_with(|| Report::new("read").int("box", id as i64).name("path", "secure"));
                return Some(b);
            }
            BoxKind::Text { editable } => editable,
        };
        if hotkeys::secure_input() {
            // The system says input is secure (some program holds a password box): nothing is read.
            b.secure = true;
            b.editable = editable;
            report::emit_with(|| Report::new("read").int("box", id as i64).name("path", "secure-input"));
            return Some(b);
        }
        let el = f.el.clone();
        let started = Instant::now();
        let multi = match el.multi(&[names::SELECTED_TEXT_RANGE, names::NUMBER_OF_CHARACTERS, names::MARKED_TEXT_RANGE, names::FRAME]) {
            Ok(m) => m,
            Err(e) => {
                report::emit_with(|| {
                    Report::new("read").int("box", id as i64).name("path", "failed").int("error", e.0 as i64).name("error_name", e.name())
                });
                return None;
            }
        };
        let text = match reader::read_text(&el, &multi) {
            Ok(t) => t,
            Err(err) => {
                let e = match err {
                    reader::Fail::Hung(e) | reader::Fail::Unreadable(e) => e,
                };
                report::emit_with(|| {
                    Report::new("read").int("box", id as i64).name("path", "failed").int("error", e.0 as i64).name("error_name", e.name())
                });
                return None;
            }
        };
        b.editable = editable;
        // The box completes inline by itself (`aria-autocomplete` inline or both): the page shows its own grey words.
        let own_suggestions = logic::own_suggestions(&f.probe);
        b.own_suggestions = own_suggestions;
        b.bounds = multi.get(3).and_then(|v| v.as_deref().and_then(ax::as_rect)).map(ax::rect_of).filter(|r| r.w > 0.0 && r.h > 0.0);
        // Composing: marked text in the box, or an input method that composes is the input source (the box cannot be trusted to say, except
        // in a program where it has been seen to publish marked text: there none means that nothing is being composed).
        let marked_len = multi.get(2).and_then(|v| v.as_deref().and_then(ax::as_range)).map(|r| r.length.max(0) as usize);
        if marked_len.is_some_and(|n| n > 0) {
            self.marked_seen.insert(info.pid);
        }
        let marked_real = self.marked_seen.contains(&info.pid);
        let method = input_source::method_composes();
        // The accent menu of press-and-hold owns Esc, Tab and the arrows while it is open (looked at only when nothing else says composing, and
        // not more than ten times a second).
        let mut menu = false;
        b.composing = logic::composing(marked_len, method, marked_real);
        if !b.composing {
            menu = match self.menu_seen {
                Some((at, pid, v)) if pid == info.pid && at.elapsed() < Duration::from_millis(100) => v,
                _ => {
                    let v = popup::accent_menu_open(info.pid);
                    self.menu_seen = Some((Instant::now(), info.pid, v));
                    v
                }
            };
            b.composing = menu;
        }
        let (caret, caret_path) = reader::caret_rect(&el, &text, b.bounds.as_ref());
        b.caret = caret;
        // The window's title: a web app is found by it, for its font as for the rules of its kind.
        if f.title_at.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            f.title = reader::window_title(&el);
            f.title_at = Some(Instant::now());
        }
        b.title = f.title.clone();
        b.font = reader::font_at(&el, &text, &b.app, &f.title, id, b.caret.as_ref(), &mut f.font_memo);
        // The text around the box: read when the box is new or its last reading is 3 s old (never on each key), within a budget.
        // Only for a program the loop wants (`System::wanted`: not left out by the person, not claimed, not paused); it says so after the first read of a
        // focus, so that read has none.
        let asked = logic::around_gate(self.loop_wants, f.reads);
        f.reads = f.reads.saturating_add(1);
        b.around = if asked && around_allowed(&b.app, &f.title) {
            let due = f.around.as_ref().is_none_or(|k| k.at.elapsed() >= Duration::from_millis(logic::AROUND_EVERY_MS));
            if due {
                let strikes = self.around_strikes.entry(info.pid).or_default();
                if strikes.blocked(now_ms()) {
                    // Not asked of this program for a while: what it gave before stays, and the box is looked at again after 3 s.
                    let text = f.around.take().and_then(|k| k.text);
                    f.around = Some(AroundKept { at: Instant::now(), text });
                } else {
                    let t0 = Instant::now();
                    let got = around::read(&el);
                    let ms = t0.elapsed().as_millis() as u64;
                    let over = ms > logic::AROUND_BUDGET_MS;
                    let given_up = strikes.note(ms, now_ms());
                    // A read over the budget is given up: nothing of it is used.
                    let text = if over { f.around.take().and_then(|k| k.text) } else { got.text.clone() };
                    report::emit_with(|| {
                        let t = if over { None } else { got.text.as_deref() };
                        Report::new("around")
                            .int("box", id as i64)
                            .name("path", got.path)
                            .name("markers", got.markers)
                            .int("chars", t.map_or(0, |t| t.chars().count()) as i64)
                            .int("words", t.map_or(0, logic::word_count) as i64)
                            .name("tail", &t.map_or(String::new(), |t| logic::tail_hash(t, 40)))
                            .int("nodes", got.nodes as i64)
                            .flag("over", over)
                            .flag("given_up", given_up)
                            .num("ms", t0.elapsed().as_secs_f64() * 1000.0)
                    });
                    f.around = Some(AroundKept { at: Instant::now(), text });
                }
            }
            f.around.as_ref().and_then(|k| k.text.clone())
        } else {
            f.around = None;
            None
        };
        if f.classes_at.elapsed() > Duration::from_secs(1) {
            f.classes = reader::classes(&el);
            f.classes_at = Instant::now();
        }
        b.classes = f.classes.clone();
        b.rtl = logic::is_rtl(&b.after) || logic::is_rtl(&text.texts.before);
        f.sig = Some((text.caret as isize, text.sel_len as isize, text.total.map_or(-1, |t| t as i64)));
        b.before = text.texts.before.clone();
        b.picked = text.texts.picked.clone();
        b.after = text.texts.after.clone();
        report::emit_with(|| {
            Report::new("read")
                .int("box", id as i64)
                .name("path", text.path.name())
                .name("caret_path", caret_path)
                .int("before", b.before.chars().count() as i64)
                .int("picked", b.picked.chars().count() as i64)
                .int("after", b.after.chars().count() as i64)
                .flag("altered", text.map.altered)
                .flag("own_suggestions", own_suggestions)
                .flag("composing", b.composing)
                .int("marked", marked_len.map_or(-1, |n| n as i64))
                .flag("method_composes", method)
                .flag("accent_menu", menu)
                .flag("editable", b.editable)
                .int("classes", b.classes.len() as i64)
                .flag("font", b.font.is_some())
                .rect("caret", b.caret)
                .rect("bounds", b.bounds)
                .num("ms", started.elapsed().as_secs_f64() * 1000.0)
        });
        self.last = Some(Last { id, map: text.map, caret: text.caret, total: text.total, path: text.path, sel_len: text.sel_len });
        Some(b)
    }

    fn rects(&mut self, id: u64, spans: &[(usize, usize)], line_h: f64) -> Vec<Option<Rect>> {
        let none = vec![None; spans.len()];
        let (Some(f), Some(last)) = (&self.focus, &self.last) else { return none };
        if f.id != id || last.id != id {
            return none;
        }
        // The text as it was read, so the spans mean what the loop meant: the map is rebuilt from the same read. A marker text needs its
        // markers, which are not kept; its spans are found only by the caller's next read.
        let text = reader::Text {
            texts: Default::default(),
            map: last.map.clone(),
            caret: last.caret,
            sel_len: last.sel_len,
            total: last.total,
            path: last.path,
            markers: None,
        };
        if last.path == Path::Markers {
            return none;
        }
        let bounds = reader::frame(&f.el);
        reader::span_rects(&f.el, &text, spans, bounds.as_ref(), line_h)
    }

    // ---- typing

    /// Waits (a moment) for the selection to be at `loc` with nothing selected: what has been typed has landed.
    fn wait_landed(&self, el: &Element, loc: usize) -> (bool, u64) {
        let t = Instant::now();
        loop {
            match el.range(names::SELECTED_TEXT_RANGE) {
                Ok(r) if r.location == loc as isize && r.length == 0 => return (true, t.elapsed().as_millis() as u64),
                Ok(_) => {}
                Err(_) => {
                    // No range to look at (web content with markers): a moment is all there is.
                    std::thread::sleep(Duration::from_millis(30));
                    return (false, t.elapsed().as_millis() as u64);
                }
            }
            if t.elapsed() > LAND_LIMIT {
                return (false, t.elapsed().as_millis() as u64);
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    /// Types `text` at the caret.
    ///
    /// **Which way.** Key events with a Unicode string, posted to the program's pid: to the program they are typing, so its Undo takes
    /// them out as one piece of typing, web pages get `beforeinput`/`input` events, and input methods and autocorrect see what they would
    /// see. Setting `AXSelectedText` would also put text in native boxes, but several programs record it as a programmatic change
    /// (no Undo step, no events for a page's script), so it is only the way out when key events cannot be made at all.
    fn insert(&mut self, text: &str) -> bool {
        let pid = self.info.pid;
        let Some(f) = &self.focus else { return false };
        if !matches!(f.kind, BoxKind::Text { editable: true }) || pid <= 0 {
            return false;
        }
        let el = f.el.clone();
        let before = el.range(names::SELECTED_TEXT_RANGE).ok();
        let units = logic::utf16_len(text);
        let (posted, path, chunks) = match self.typist.as_ref().and_then(|t| t.type_str(pid, text)) {
            Some(n) => (true, "keys", n),
            None => (el.set_string(names::SELECTED_TEXT, text).is_ok(), "ax", 0),
        };
        let (landed, waited) = match before {
            Some(r) if posted => self.wait_landed(&el, r.location.max(0) as usize + units),
            _ => (false, 0),
        };
        report::emit_with(|| {
            Report::new("insert")
                .flag("ok", posted)
                .name("path", path)
                .int("units", units as i64)
                .int("chunks", chunks as i64)
                .flag("landed", landed)
                .int("waited_ms", waited as i64)
        });
        posted
    }

    /// Puts `word` over `start..end` (bytes of the loop's text of box `id`).
    ///
    /// **Which way.** The selection is set to the stretch, checked, and the word typed over it (one change for Undo, as when a person selects
    /// and types); then the caret is put back where it was in relation to the text after. Where the selection cannot be set and the stretch
    /// ends at the caret (or a few characters before it): Backspaces, the word, and the characters that stood between the stretch and the
    /// caret, typed again. Else `false`.
    fn replace(&mut self, id: u64, start: usize, end: usize, word: &str) -> bool {
        let pid = self.info.pid;
        let (Some(f), Some(last)) = (&self.focus, &self.last) else { return false };
        if f.id != id || last.id != id || !matches!(f.kind, BoxKind::Text { editable: true }) || pid <= 0 {
            return false;
        }
        let el = f.el.clone();
        let can_select = f.probe.range_settable && last.path != Path::Markers;
        // The box must still be as it was read: the same caret and length.
        if last.path != Path::Markers {
            let now = signature(&el);
            if now != Some((last.caret as isize, last.sel_len as isize, last.total.map_or(-1, |t| t as i64))) {
                report::emit_with(|| Report::new("replace").flag("ok", false).name("why", "box changed since it was read"));
                return false;
            }
        }
        let caret = last.caret;
        let word_units = logic::utf16_len(word);
        let Some(plan) = logic::plan_replace(&last.map, start, end, can_select) else {
            report::emit_with(|| Report::new("replace").flag("ok", false).name("why", "no way to do it"));
            return false;
        };
        let Some(typist) = self.typist.as_ref() else { return false };
        let mut ok = false;
        let mut way = "";
        let mut plan = plan;
        if let ReplacePlan::Select { start: s, end: e } = plan {
            way = "select";
            match reader::select(&el, s, e) {
                Ok(()) => {
                    if typist.type_str(pid, word).is_some() {
                        let landed_at = s + word_units;
                        let (landed, _) = self.wait_landed(&el, landed_at);
                        let want = logic::caret_after_replace(caret, s, e, word_units);
                        if landed && want != landed_at {
                            let _ = reader::select(&el, want, want);
                        }
                        ok = landed;
                    }
                }
                Err(err) => {
                    report::emit_with(|| Report::new("replace_select").int("error", err.0 as i64).name("error_name", err.name()));
                    // The selection did not take (Chrome's textarea answers `Failure`), but it may have moved: the caret is put back where it was and
                    // checked, since Backspaces would take a selection away whole. Then the Backspace way, if the stretch allows it.
                    let _ = reader::select(&el, caret, caret + last.sel_len);
                    let back = el.range(names::SELECTED_TEXT_RANGE).ok();
                    if back.is_none_or(|r| r.location != caret as isize || r.length != last.sel_len as isize) {
                        report::emit_with(|| Report::new("replace").flag("ok", false).name("why", "selection refused and not put back"));
                        return false;
                    }
                    match logic::plan_replace(&last.map, start, end, false) {
                        Some(p) => plan = p,
                        None => {
                            report::emit_with(|| Report::new("replace").flag("ok", false).name("why", "selection refused"));
                            return false;
                        }
                    }
                }
            }
        }
        if let ReplacePlan::Backspace { count, tail } = &plan {
            way = "backspace";
            let typed = format!("{word}{tail}");
            let (s, e) = last.map.units(start, end).unwrap_or((caret, caret));
            let landed_at = s + word_units + logic::utf16_len(tail);
            let _ = e;
            if typist.backspace(pid, *count) && typist.type_str(pid, &typed).is_some() {
                let (landed, _) = self.wait_landed(&el, landed_at);
                ok = landed || last.path == Path::Markers;
            }
        }
        report::emit_with(|| Report::new("replace").flag("ok", ok).name("way", way).int("word_units", word_units as i64));
        ok
    }
}

/// The selection and the length of the text of an element, as a comparable value.
/// Whether the text around a box in this program and window may be read: it is on, and the program is not one of the list that comes with the
/// app (password managers, the lock screen, terminals, remote desktops, editors…), the window is not a private browser window, and not a web
/// app that is one of those kinds. (The person's own left-out list is the loop's: it drops the text of a box it leaves alone.)
fn around_allowed(app: &grayling_app::system::App, title: &str) -> bool {
    around::enabled()
        && grayling_app::policy::kind_of(app).is_none()
        && grayling_app::policy::title_kind(title).is_none()
        && !grayling_app::policy::is_private_title(title)
}

fn signature(el: &Element) -> Option<(isize, isize, i64)> {
    let v: Vec<Option<Value>> = el.multi(&[names::SELECTED_TEXT_RANGE, names::NUMBER_OF_CHARACTERS]).ok()?;
    let r = v.first()?.as_deref().and_then(ax::as_range)?;
    let n = v.get(1).and_then(|x| x.as_deref().and_then(ax::as_i64)).unwrap_or(-1);
    Some((r.location, r.length, n))
}

#[allow(dead_code)]
fn unused(_: Option<AxError>, _: Option<Key>, _: Option<Font>) {}
