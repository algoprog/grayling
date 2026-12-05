//! [`MacSystem`]: the [`System`] of docs/desktop.md for macOS.
//!
//! Threads: the loop's thread calls the `System` methods; the **main thread** runs `NSApplication` (the app's, or the harness's) and holds
//! the overlay, the Carbon hotkeys and the `NSWorkspace` observers, reached with [`MainThread`]; the **Accessibility thread**
//! ([`worker`](super::worker)) holds the `AXObserver` of the active program and answers reads, typing and rectangles through a queue.
//! Requests wait at most the read limit; a thread that is stuck in a hung program gives `None` at once and is replaced after 5 s.

use super::announce;
use super::ax;
use super::hotkeys;
use super::input_source;
use super::main_thread::MainThread;
use super::overlay::{self, ChipDraw, DrawSpec, GreyDraw, SENTENCE_CHIP_CHARS, SentenceDraw};
use super::post::Typist;
use super::report::{self, Report};
use super::worker::{AppInfo, Cmd, LAND_LIMIT, Queue, STUCK_REPLACE, Worker};
use grayling_app::system::{BoxState, Event, Key, Rect, Shown, System};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_app_kit::{
    NSRunningApplication, NSWorkspace, NSWorkspaceApplicationKey, NSWorkspaceDidActivateApplicationNotification,
    NSWorkspaceDidTerminateApplicationNotification, NSWorkspaceDidWakeNotification, NSWorkspaceScreensDidSleepNotification,
    NSWorkspaceScreensDidWakeNotification, NSWorkspaceSessionDidBecomeActiveNotification, NSWorkspaceSessionDidResignActiveNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{NSNotification, NSObjectProtocol};
use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Where the workspace observers (on the main thread) find the current worker's queue.
type Slot = Arc<Mutex<Option<Arc<Queue>>>>;

thread_local! {
    /// The `NSWorkspace` observers; main thread only.
    static TOKENS: RefCell<Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>> = const { RefCell::new(Vec::new()) };
}

fn info_of(app: &NSRunningApplication) -> AppInfo {
    AppInfo {
        pid: app.processIdentifier(),
        bundle: app.bundleIdentifier().map(|s| s.to_string()),
        name: app.localizedName().map(|s| s.to_string()).unwrap_or_default(),
        bundle_path: app.bundleURL().and_then(|u| u.path()).map(|p| p.to_string()),
    }
}

fn app_in(note: &NSNotification) -> Option<Retained<NSRunningApplication>> {
    let info = note.userInfo()?;
    // SAFETY: `NSWorkspaceApplicationKey` is an NSString constant.
    let v = info.objectForKey(unsafe { NSWorkspaceApplicationKey })?;
    let obj: Retained<AnyObject> = v;
    obj.downcast::<NSRunningApplication>().ok()
}

fn push(slot: &Slot, c: Cmd) {
    if let Ok(s) = slot.lock()
        && let Some(q) = s.as_ref()
    {
        q.push(c);
    }
}

/// Registers the `NSWorkspace` notifications (main thread) and returns the program with the focus now.
fn observe_workspace(slot: Slot, current: Arc<Mutex<AppInfo>>, events: Sender<Event>) -> AppInfo {
    let ws = NSWorkspace::sharedWorkspace();
    let center = ws.notificationCenter();
    let mut tokens = Vec::new();
    // SAFETY (all below): the names are AppKit's notification-name constants; the blocks only read the notification and use thread-safe
    // handles (a mutex, a queue, a channel).
    let mut add = |name: &'static objc2_foundation::NSNotificationName, f: Box<dyn Fn(&NSNotification) + 'static>| {
        let block = block2::RcBlock::new(move |n: NonNull<NSNotification>| {
            // SAFETY: the notification is live for the call.
            f(unsafe { n.as_ref() });
        });
        // SAFETY: a block that takes the notification, as the method says.
        let t = unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block) };
        tokens.push(t);
    };
    unsafe {
        let (s, c) = (slot.clone(), current.clone());
        add(
            NSWorkspaceDidActivateApplicationNotification,
            Box::new(move |n| {
                if let Some(app) = app_in(n) {
                    let info = info_of(&app);
                    if let Ok(mut cur) = c.lock() {
                        *cur = info.clone();
                    }
                    report::emit_with(|| Report::new("workspace").name("what", "activate").int("pid", info.pid as i64));
                    push(&s, Cmd::Activate(info));
                }
            }),
        );
        let (s, c) = (slot.clone(), current.clone());
        add(
            NSWorkspaceDidTerminateApplicationNotification,
            Box::new(move |n| {
                if let Some(app) = app_in(n) {
                    let pid = app.processIdentifier();
                    let is_current = c.lock().map(|c| c.pid == pid).unwrap_or(false);
                    if is_current {
                        if let Ok(mut cur) = c.lock() {
                            *cur = AppInfo::default();
                        }
                        report::emit_with(|| Report::new("workspace").name("what", "terminate").int("pid", pid as i64));
                        push(&s, Cmd::Detach);
                    }
                }
            }),
        );
        for name in
            [NSWorkspaceSessionDidResignActiveNotification, NSWorkspaceScreensDidSleepNotification, NSWorkspaceWillSleepNotification]
        {
            let e = events.clone();
            add(
                name,
                Box::new(move |_| {
                    report::emit_with(|| Report::new("workspace").name("what", "sleep"));
                    let _ = e.send(Event::Sleep);
                }),
            );
        }
        for name in [NSWorkspaceSessionDidBecomeActiveNotification, NSWorkspaceScreensDidWakeNotification, NSWorkspaceDidWakeNotification] {
            let (s, c) = (slot.clone(), current.clone());
            add(
                name,
                Box::new(move |_| {
                    report::emit_with(|| Report::new("workspace").name("what", "wake"));
                    let info = c.lock().map(|c| c.clone()).unwrap_or_default();
                    push(&s, Cmd::Activate(info));
                }),
            );
        }
    }
    TOKENS.with(|t| t.borrow_mut().extend(tokens));
    let now = ws.frontmostApplication().map(|a| info_of(&a)).unwrap_or_default();
    if let Ok(mut cur) = current.lock() {
        *cur = now.clone();
    }
    now
}

fn unobserve_workspace() {
    let ws = NSWorkspace::sharedWorkspace();
    let center = ws.notificationCenter();
    TOKENS.with(|t| {
        for tok in t.borrow_mut().drain(..) {
            // SAFETY: `tok` is a token returned by `addObserverForName…`, removed once.
            unsafe { center.removeObserver(AsRef::<AnyObject>::as_ref(&*tok)) };
        }
    });
}

/// What the rectangles of spans were asked for: the box, the spans, the caret and the box's frame.
type MarksKey = (u64, Vec<(usize, usize)>, Option<Rect>, Option<Rect>);

/// What `show` last drew, and the rectangles it asked for, so that nothing is asked or drawn twice.
#[derive(Default)]
struct Drawn {
    spec: Option<DrawSpec>,
    marks_key: Option<MarksKey>,
    marks_val: Vec<Option<Rect>>,
}

/// Checks the permission once a second and tells the loop when it changes.
struct PermWatch {
    stop: Arc<AtomicBool>,
}

impl PermWatch {
    fn start(events: Sender<Event>, slot: Slot, current: Arc<Mutex<AppInfo>>) -> PermWatch {
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let _ = std::thread::Builder::new().name("grayling-permission".into()).spawn(move || {
            let mut last = ax::trusted();
            'outer: loop {
                for _ in 0..10 {
                    if s2.load(Ordering::SeqCst) {
                        break 'outer;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                // VoiceOver is looked at on the main thread; `screen_reader` reads what it found.
                MainThread::post(announce::look);
                let now = ax::trusted();
                if now != last {
                    last = now;
                    report::emit_with(|| Report::new("permission").flag("trusted", now));
                    let _ = events.send(Event::Permission(now));
                    if now {
                        let info = current.lock().map(|c| c.clone()).unwrap_or_default();
                        push(&slot, Cmd::Activate(info));
                    }
                }
            }
        });
        PermWatch { stop }
    }
}

impl Drop for PermWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// The macOS system.
pub struct MacSystem {
    events: Option<Sender<Event>>,
    worker: Option<Worker>,
    slot: Slot,
    current: Arc<Mutex<AppInfo>>,
    armed: Vec<Key>,
    limit: Duration,
    drawn: Drawn,
    /// The letters of the word being typed, from the last read (shown as typed letters on a chip).
    typed: String,
    perm: Option<PermWatch>,
    stopped: bool,
}

impl Default for MacSystem {
    fn default() -> Self {
        MacSystem::new()
    }
}

impl MacSystem {
    pub fn new() -> MacSystem {
        MacSystem {
            events: None,
            worker: None,
            slot: Arc::new(Mutex::new(None)),
            current: Arc::new(Mutex::new(AppInfo::default())),
            armed: Vec::new(),
            limit: Duration::from_millis(250),
            drawn: Drawn::default(),
            typed: String::new(),
            perm: None,
            stopped: false,
        }
    }

    fn pid(&self) -> i32 {
        self.current.lock().map(|c| c.pid).unwrap_or(0)
    }

    fn spawn_worker(&mut self) -> Result<(), String> {
        let tx = self.events.clone().ok_or("not started")?;
        let info = self.current.lock().ok().map(|c| c.clone()).filter(|i| i.pid > 0);
        let w = Worker::spawn(tx, info)?;
        if let Ok(mut s) = self.slot.lock() {
            *s = Some(w.queue.clone());
        }
        self.worker = Some(w);
        Ok(())
    }

    /// The worker to ask, or `None` when it is busy in a hung program (and a new one when it was stuck for too long).
    fn ready(&mut self, limit: Duration) -> Option<&Worker> {
        let busy = self.worker.as_ref()?.busy_for();
        if busy >= STUCK_REPLACE.as_millis() as u64 {
            report::emit_with(|| Report::new("worker_replaced").int("stuck_ms", busy as i64));
            if let Some(w) = self.worker.take() {
                w.abandon();
            }
            let _ = self.spawn_worker();
            return None;
        }
        if busy >= limit.as_millis() as u64 {
            return None;
        }
        self.worker.as_ref()
    }

    fn ask<R>(&mut self, limit: Duration, make: impl FnOnce(Sender<R>) -> Cmd) -> Option<R> {
        let (tx, rx) = mpsc::channel();
        let w = self.ready(limit)?;
        w.queue.push(make(tx));
        rx.recv_timeout(limit).ok()
    }

    /// The rectangles of the spans (asked of the Accessibility thread, remembered while nothing changes).
    fn rects(&mut self, v: &Shown, spans: &[(usize, usize)]) -> Vec<Option<Rect>> {
        if spans.is_empty() {
            return Vec::new();
        }
        let key = (v.box_id, spans.to_vec(), v.caret, v.bounds);
        if self.drawn.marks_key.as_ref() == Some(&key) {
            return self.drawn.marks_val.clone();
        }
        let line_h = v.caret.map_or(16.0, |c| c.h);
        let spans_v = spans.to_vec();
        let id = v.box_id;
        let got = self.ask(Duration::from_millis(120), |tx| Cmd::Rects { id, spans: spans_v, line_h, tx });
        let val = got.unwrap_or_else(|| vec![None; spans.len()]);
        self.drawn.marks_key = Some(key);
        self.drawn.marks_val = val.clone();
        val
    }
}

impl System for MacSystem {
    fn start(&mut self, events: Sender<Event>) -> Result<(), String> {
        if self.events.is_some() {
            return Err("already started".into());
        }
        self.events = Some(events.clone());
        hotkeys::set_sender(Some(events.clone()));
        let (slot, current, ev) = (self.slot.clone(), self.current.clone(), events.clone());
        // The main thread registers the observers and says which program has the focus. When it does not answer in time (its run loop is not
        // running yet) the observers are still made when it gets to them, and the first activation tells the worker.
        let info = MainThread::run(Duration::from_secs(1), move |mtm| {
            announce::look(mtm);
            input_source::observe(mtm);
            observe_workspace(slot, current, ev)
        });
        report::emit_with(|| {
            Report::new("start")
                .flag("main_thread_answered", info.is_some())
                .flag("trusted", ax::trusted())
                .flag("secure_input", hotkeys::secure_input())
        });
        self.spawn_worker()?;
        self.perm = Some(PermWatch::start(events, self.slot.clone(), self.current.clone()));
        Ok(())
    }

    fn read(&mut self) -> Option<BoxState> {
        let limit = self.limit;
        let b = self.ask(limit, Cmd::Read).flatten();
        if let Some(b) = &b {
            self.typed = crate::logic::typed_tail(&b.before);
        }
        b
    }

    fn read_limit(&self) -> Duration {
        self.limit
    }

    fn draws_without_caret(&self) -> bool {
        true
    }

    /// The visible frames of all screens (without the menu bar and the Dock), in the coordinates of the rectangles of `BoxState` (points, origin at the
    /// top left of the main screen). Empty when the main thread does not answer within 200 ms.
    fn screens(&self) -> Vec<Rect> {
        MainThread::run(Duration::from_millis(200), overlay::visible_frames).unwrap_or_default()
    }

    fn wanted(&mut self, on: bool) {
        if let Some(w) = &self.worker {
            w.queue.push(Cmd::Wanted(on));
        }
    }

    fn text_around(&mut self, on: bool) {
        super::around::set_enabled(on);
    }

    fn insert(&mut self, text: &str) -> bool {
        let text = text.to_string();
        let limit = self.limit + LAND_LIMIT + Duration::from_millis(100);
        self.ask(limit, |tx| Cmd::Insert(text, tx)).unwrap_or(false)
    }

    fn replace(&mut self, b: &BoxState, start: usize, end: usize, word: &str) -> bool {
        let word = word.to_string();
        let id = b.id;
        let limit = self.limit + LAND_LIMIT + Duration::from_millis(100);
        self.ask(limit, |tx| Cmd::Replace { id, start, end, word, tx }).unwrap_or(false)
    }

    fn show(&mut self, v: &Shown) {
        if v.is_empty() {
            if self.drawn.spec.take().is_some() {
                self.drawn.marks_key = None;
                report::emit(Report::new("hidden"));
                MainThread::post(|_| overlay::hide());
            }
            return;
        }
        let mut spans: Vec<(usize, usize)> = v.marks.iter().map(|m| (m.start, m.end)).collect();
        let chip_at = v.chip.as_ref().map(|c| {
            spans.push((c.span.start, c.span.end));
            spans.len() - 1
        });
        let rects = self.rects(v, &spans);
        let marks: Vec<Rect> = rects.iter().take(v.marks.len()).flatten().copied().collect();
        let chip_target = chip_at.and_then(|i| rects.get(i).copied().flatten());
        let spec = DrawSpec {
            grey: v.grey.as_ref().map(|g| GreyDraw { word: g.word.clone(), next: g.next.clone(), mid: g.mid }),
            chip: v.chip.as_ref().map(|c| ChipDraw { typed: c.typed.clone(), word: c.word.clone(), tab: c.tab }),
            sentence: v.sentence.as_ref().map(|c| SentenceDraw { parts: c.excerpt(SENTENCE_CHIP_CHARS), improve: c.improve }),
            caret: v.caret,
            bounds: v.bounds,
            font: v.font.clone(),
            app: self.current.lock().map(|c| c.app()).unwrap_or_default(),
            rtl: v.rtl,
            size: v.size,
            opacity: v.opacity,
            marks,
            chip_target,
            typed: self.typed.clone(),
        };
        if self.drawn.spec.as_ref() == Some(&spec) {
            return;
        }
        self.drawn.spec = Some(spec.clone());
        report::emit_with(|| {
            Report::new("shown")
                .flag("grey", spec.grey.is_some())
                .flag("mid", spec.grey.as_ref().is_some_and(|g| g.mid))
                .flag("chip", spec.chip.is_some())
                .flag("sentence", spec.sentence.is_some())
                .int("marks", spec.marks.len() as i64)
                .int("grey_chars", spec.grey.as_ref().map_or(0, |g| g.word.chars().count() + g.next.chars().count()) as i64)
                .rect("caret", spec.caret)
                .rect("bounds", spec.bounds)
                .rect("chip_target", spec.chip_target)
        });
        MainThread::post(move |mtm| overlay::draw(mtm, &spec));
    }

    fn improve_chord(&mut self, chord: Option<&grayling_app::chord::Chord>) {
        let code = chord.and_then(crate::logic::chord_hotkey);
        MainThread::post(move |_| hotkeys::arm_improve(code));
    }

    fn arm(&mut self, keys: &[Key]) {
        self.armed = keys.to_vec();
        let k = keys.to_vec();
        MainThread::post(move |_| hotkeys::arm(&k));
    }

    fn pass(&mut self, key: Key) {
        let pid = self.pid();
        // Our own hotkey is let go while the key is typed, and held again after.
        MainThread::post(move |_| {
            hotkeys::release_one(key);
        });
        let ok = pid > 0 && Typist::new().is_some_and(|t| t.pass(pid, key));
        report::emit_with(|| Report::new("pass").name("key", hotkeys::key_name(key)).flag("ok", ok));
        let k = self.armed.clone();
        MainThread::post(move |_| hotkeys::arm(&k));
    }

    fn permission(&self) -> bool {
        ax::trusted()
    }

    fn screen_reader(&self) -> bool {
        announce::voice_over()
    }

    fn announce(&mut self, text: &str) {
        let text = text.to_string();
        report::emit_with(|| Report::new("announce").int("chars", text.chars().count() as i64));
        MainThread::post(move |mtm| announce::say(mtm, &text));
    }

    fn ask_permission(&mut self) {
        let t = ax::trusted_with_prompt();
        report::emit_with(|| Report::new("ask_permission").flag("trusted", t));
    }

    fn stop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.perm = None;
        hotkeys::set_sender(None);
        if let Some(w) = self.worker.take() {
            // What was switched on in a browser is taken off again before we go (the worker answers when it is done; at most a second).
            let (tx, rx) = mpsc::channel();
            w.queue.push(Cmd::Release(tx));
            let _ = rx.recv_timeout(Duration::from_millis(1_500));
            w.stop();
        }
        if let Ok(mut s) = self.slot.lock() {
            *s = None;
        }
        MainThread::post(|_| {
            hotkeys::release_all();
            overlay::close();
            unobserve_workspace();
            input_source::unobserve();
        });
    }
}

impl Drop for MacSystem {
    fn drop(&mut self) {
        System::stop(self);
    }
}
