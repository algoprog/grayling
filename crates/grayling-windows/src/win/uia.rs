//! The UI Automation thread and what the loop's thread says to it.
//!
//! One thread in the MTA owns `IUIAutomation` and the event handlers. The loop's thread (through [`Uia`]) sends it commands with a
//! deadline and waits for the answer for at most the limit; a command whose deadline has passed when the thread gets to it is dropped,
//! so that a program that hung does not make a queue of old work. A thread that is stuck inside a program for more than 5 s is
//! abandoned and a new one made ([`STUCK_AFTER`]); the old one ends when it returns, seeing that it is not the current one.

use crate::around::Wanted;
use crate::diag::{Diag, Problem};
use crate::win::com::{ComGuard, hr};
use crate::win::emit::Emitter;
use crate::win::proc::AppCache;
use grayling_app::system::{BoxState, Event, Rect};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationElement,
    IUIAutomationEventHandler, IUIAutomationEventHandler_Impl, IUIAutomationFocusChangedEventHandler,
    IUIAutomationFocusChangedEventHandler_Impl, IUIAutomationStructureChangedEventHandler, IUIAutomationStructureChangedEventHandler_Impl,
    IUIAutomationTreeWalker, StructureChangeType, TreeScope_Element, UIA_EVENT_ID, UIA_Text_TextChangedEventId,
    UIA_Text_TextSelectionChangedEventId,
};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::core::{Ref, Result as WinResult, implement};

/// A thread stuck in a program for this long is left and replaced.
pub const STUCK_AFTER: Duration = Duration::from_secs(5);
/// A command waits this much longer than its limit for the thread to answer, so that a limit that was kept is not mistaken for a miss.
const SLACK: Duration = Duration::from_millis(5);

fn epoch() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

pub(crate) fn now_ms() -> u64 {
    epoch().elapsed().as_millis() as u64 + 1
}

/// What a read gave: the box, or why there is none.
pub struct ReadOut {
    pub state: Option<BoxState>,
    /// There is no state only because the program did not answer in time.
    pub unanswered: bool,
}

pub enum Cmd {
    Read {
        reply: Sender<ReadOut>,
        deadline: Instant,
        /// The loop's own read (false: the system's, while it waits for a program to take what it typed).
        looked: bool,
    },
    /// The bounding rectangles of stretches of the last box read (byte spans of its text).
    Rects {
        id: u64,
        digest: u64,
        spans: Vec<(usize, usize)>,
        reply: Sender<Vec<Vec<Rect>>>,
        deadline: Instant,
    },
    Replace {
        id: u64,
        start: usize,
        end: usize,
        word: String,
        expect: String,
        reply: Sender<bool>,
        deadline: Instant,
    },
    FocusChanged,
    Stop,
}

// ---- the handlers (COM objects UI Automation calls on its own threads: they only post)

#[implement(IUIAutomationFocusChangedEventHandler)]
struct FocusHandler {
    tx: Sender<Cmd>,
}

impl IUIAutomationFocusChangedEventHandler_Impl for FocusHandler_Impl {
    fn HandleFocusChangedEvent(&self, _sender: Ref<'_, IUIAutomationElement>) -> WinResult<()> {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = self.tx.send(Cmd::FocusChanged);
        }));
        Ok(())
    }
}

#[implement(IUIAutomationEventHandler)]
struct TextHandler {
    emitter: Emitter,
}

impl IUIAutomationEventHandler_Impl for TextHandler_Impl {
    fn HandleAutomationEvent(&self, _sender: Ref<'_, IUIAutomationElement>, _eventid: UIA_EVENT_ID) -> WinResult<()> {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.emitter.post(Event::Changed)));
        Ok(())
    }
}

#[implement(IUIAutomationStructureChangedEventHandler)]
struct StructHandler {
    emitter: Emitter,
}

impl IUIAutomationStructureChangedEventHandler_Impl for StructHandler_Impl {
    fn HandleStructureChangedEvent(
        &self,
        _sender: Ref<'_, IUIAutomationElement>,
        _change: StructureChangeType,
        _runtimeid: *const SAFEARRAY,
    ) -> WinResult<()> {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.emitter.post(Event::Changed)));
        Ok(())
    }
}

/// The handlers on the box that has the focus.
pub struct Bound {
    pub id: u64,
    pub element: IUIAutomationElement,
    /// Whether UI Automation's event handlers are on the element.
    pub handlers: bool,
}

/// What the worker thread holds.
pub struct Worker {
    pub auto: IUIAutomation,
    pub walker: Option<IUIAutomationTreeWalker>,
    pub diag: Diag,
    pub emitter: Emitter,
    pub apps: AppCache,
    pub ours_elevated: bool,
    pub bound: Option<Bound>,
    pub text_handler: IUIAutomationEventHandler,
    pub struct_handler: IUIAutomationStructureChangedEventHandler,
    pub focus_handler: IUIAutomationFocusChangedEventHandler,
    pub ctx: Option<crate::win::read::Ctx>,
    pub last_exe: Arc<Mutex<String>>,
    pub last_fact: Option<String>,
    /// The input method state last said in a fact.
    pub last_ime_fact: String,
    pub cls_cache: Option<crate::win::read::ClsCache>,
    /// What a read asks of the program that changes rarely, kept for a moment: the font at the caret's line, the box's bounds.
    pub look_cache: Option<crate::win::read::LookCache>,
    /// The font chosen by the width of the text on a line, for the line of a box (`read::guess_font`).
    pub guess_cache: Option<crate::win::read::GuessCache>,
    /// When the command being done must be done: a replacement that is late is not typed (the loop has been told it failed).
    pub deadline: Option<Instant>,
    /// Whether the loop wants suggestions in the program with the focus (`System::wanted`): the text around a box is read only while it does.
    pub wanted: Arc<Wanted>,
    /// The text around the box: its thread, and what it last found for the box.
    pub around: crate::win::around::Side,
    /// Whether the read being done is the loop's own (see [`Cmd::Read`]).
    pub looked: bool,
    /// Set by a read that gives no box because the program did not answer in time.
    pub unanswered: bool,
    /// Since when a box that was read before has given no text.
    pub no_text_since: Option<Instant>,
}

impl Worker {
    /// Moves the event handlers to the box `el` (id `id`); the old box's are removed. Handlers that cannot be added are a fact, not an
    /// error: the WinEvents and the loop's own reads of the caret still say when something changed.
    pub fn bind(&mut self, el: &IUIAutomationElement, id: u64) {
        if self.bound.as_ref().is_some_and(|b| b.id == id) {
            return;
        }
        self.unbind();
        // SAFETY: COM calls on interfaces this thread owns; `None` is "no cache request".
        unsafe {
            let none = None::<&IUIAutomationCacheRequest>;
            let mut failed = Vec::new();
            for ev in [UIA_Text_TextChangedEventId, UIA_Text_TextSelectionChangedEventId] {
                if let Err(e) = self.auto.AddAutomationEventHandler(ev, el, TreeScope_Element, none, &self.text_handler) {
                    failed.push(format!("event{}={}", ev.0, hr(&e)));
                }
            }
            if let Err(e) = self.auto.AddStructureChangedEventHandler(el, TreeScope_Element, none, &self.struct_handler) {
                failed.push(format!("structure={}", hr(&e)));
            }
            if !failed.is_empty() {
                self.diag.fact(&format!("handlers not added: {}", failed.join(" ")));
            }
        }
        self.bound = Some(Bound { id, element: el.clone(), handlers: true });
    }

    /// Takes UI Automation's event handlers off the box that is bound, keeping it bound: a plain Edit control tells when its text or caret changes
    /// through WinEvents (the hub has those hooks on the program with the focus), and UI Automation's own machinery for its events costs, on
    /// Windows 11 and Server 2025, several percent of a core for the keys of a person typing at speed.
    pub fn drop_handlers(&mut self) {
        let Some(b) = self.bound.as_mut().filter(|b| b.handlers) else { return };
        // SAFETY: COM calls on interfaces this thread owns; a box that is gone makes them fail, which is fine.
        unsafe {
            for ev in [UIA_Text_TextChangedEventId, UIA_Text_TextSelectionChangedEventId] {
                let _ = self.auto.RemoveAutomationEventHandler(ev, &b.element, &self.text_handler);
            }
            let _ = self.auto.RemoveStructureChangedEventHandler(&b.element, &self.struct_handler);
        }
        b.handlers = false;
        self.diag.fact("a plain Edit control: UI Automation's event handlers taken off (WinEvents tell of its changes)");
    }

    pub fn unbind(&mut self) {
        let Some(b) = self.bound.take().filter(|b| b.handlers) else { return };
        // SAFETY: COM calls on interfaces this thread owns; a box that is gone makes them fail, which is fine.
        unsafe {
            for ev in [UIA_Text_TextChangedEventId, UIA_Text_TextSelectionChangedEventId] {
                let _ = self.auto.RemoveAutomationEventHandler(ev, &b.element, &self.text_handler);
            }
            let _ = self.auto.RemoveStructureChangedEventHandler(&b.element, &self.struct_handler);
        }
    }
}

/// What a UI Automation thread is given.
struct ThreadArgs {
    my_gen: u64,
    current: Arc<AtomicU64>,
    rx: Receiver<Cmd>,
    tx: Sender<Cmd>,
    busy: Arc<AtomicU64>,
    alive: Arc<AtomicBool>,
    diag: Diag,
    emitter: Emitter,
    last_exe: Arc<Mutex<String>>,
    wanted: Arc<Wanted>,
}

fn thread_main(args: ThreadArgs) {
    let ThreadArgs { my_gen, current, rx, tx, busy, alive, diag, emitter, last_exe, wanted } = args;
    crate::win::perf::register("uia");
    let _com = ComGuard::mta();
    // SAFETY: sets this thread's DPI awareness; no pointers.
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    // CUIAutomation8 where there (Windows 8 and later; it has IUIAutomation2 and 3), else the first one.
    // SAFETY: COM object creation with a class id and no aggregation.
    let (auto, which) = unsafe {
        match CoCreateInstance::<_, IUIAutomation>(&CUIAutomation8, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) {
            Ok(a) => (a, "CUIAutomation8"),
            Err(_) => match CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) {
                Ok(a) => (a, "CUIAutomation"),
                Err(e) => {
                    diag.problem(Problem::UiaUnavailable { hresult: e.code().0 });
                    alive.store(false, Ordering::SeqCst);
                    return;
                }
            },
        }
    };
    // SAFETY: COM calls on the interface we just made.
    let timeouts = unsafe {
        use windows::core::Interface;
        auto.cast::<IUIAutomation2>().and_then(|a2| {
            a2.SetConnectionTimeout(250)?;
            a2.SetTransactionTimeout(250)
        })
    };
    diag.fact(&format!("uia started class={which} gen={my_gen} timeouts={}", timeouts.as_ref().map_or_else(hr, |_| "250ms".to_string())));
    // SAFETY: COM calls on the interface we made.
    let walker = unsafe { auto.RawViewWalker().ok() };
    let focus_handler: IUIAutomationFocusChangedEventHandler = FocusHandler { tx: tx.clone() }.into();
    let text_handler: IUIAutomationEventHandler = TextHandler { emitter: emitter.clone() }.into();
    let struct_handler: IUIAutomationStructureChangedEventHandler = StructHandler { emitter: emitter.clone() }.into();
    // SAFETY: COM call; `None` is "no cache request".
    if let Err(e) = unsafe { auto.AddFocusChangedEventHandler(None::<&IUIAutomationCacheRequest>, &focus_handler) } {
        diag.fact(&format!("focus handler not added: {}", hr(&e)));
    }
    let mut w = Worker {
        auto,
        walker,
        diag: diag.clone(),
        emitter,
        apps: AppCache::default(),
        ours_elevated: crate::win::proc::ours_elevated(),
        bound: None,
        text_handler,
        struct_handler,
        focus_handler,
        ctx: None,
        last_exe,
        last_fact: None,
        last_ime_fact: String::new(),
        cls_cache: None,
        look_cache: None,
        guess_cache: None,
        deadline: None,
        wanted,
        around: Default::default(),
        looked: true,
        unanswered: false,
        no_text_since: None,
    };
    drop(tx);
    loop {
        if current.load(Ordering::SeqCst) != my_gen {
            break;
        }
        let cmd = match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(c) => c,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        busy.store(now_ms(), Ordering::SeqCst);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.handle(cmd)));
        busy.store(0, Ordering::SeqCst);
        match r {
            Ok(true) => break,
            Ok(false) => {}
            Err(_) => diag.fact("uia command panicked (ignored)"),
        }
    }
    if current.load(Ordering::SeqCst) == my_gen {
        // SAFETY: COM calls on interfaces this thread owns.
        unsafe {
            w.unbind();
            w.around.stop();
            let _ = w.auto.RemoveFocusChangedEventHandler(&w.focus_handler);
        }
    }
    alive.store(false, Ordering::SeqCst);
}

impl Worker {
    /// Does one command; true to end.
    fn handle(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Stop => return true,
            Cmd::FocusChanged => self.on_focus_changed(),
            Cmd::Read { reply, deadline, looked } => {
                if Instant::now() < deadline {
                    self.looked = looked;
                    self.unanswered = false;
                    let state = self.read_box();
                    let _ = reply.send(ReadOut { unanswered: self.unanswered && state.is_none(), state });
                }
            }
            Cmd::Rects { id, digest, spans, reply, deadline } => {
                if Instant::now() < deadline {
                    let _ = reply.send(self.rects_of(id, digest, &spans));
                }
            }
            Cmd::Replace { id, start, end, word, expect, reply, deadline } => {
                if Instant::now() < deadline {
                    self.deadline = Some(deadline);
                    let ok = self.replace_span(id, start, end, &word, &expect);
                    self.deadline = None;
                    let _ = reply.send(ok);
                }
            }
        }
        false
    }
}

struct Handle {
    tx: Sender<Cmd>,
    busy: Arc<AtomicU64>,
    alive: Arc<AtomicBool>,
    exe: Arc<Mutex<String>>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Handle {
    fn busy_for(&self) -> Duration {
        let b = self.busy.load(Ordering::SeqCst);
        if b == 0 { Duration::ZERO } else { Duration::from_millis(now_ms().saturating_sub(b)) }
    }
}

/// What the loop's thread holds of the UI Automation thread.
pub struct Uia {
    diag: Diag,
    emitter: Emitter,
    current: Arc<AtomicU64>,
    handle: Option<Handle>,
    spawned_at: Option<Instant>,
    wanted: Arc<Wanted>,
    unanswered: bool,
}

impl Uia {
    pub fn new(diag: Diag, emitter: Emitter, wanted: Arc<Wanted>) -> Uia {
        Uia { diag, emitter, current: Arc::new(AtomicU64::new(0)), handle: None, spawned_at: None, wanted, unanswered: false }
    }

    /// Whether the last [`Uia::read`] gave nothing only because the program did not answer UI Automation in time.
    pub fn unanswered(&self) -> bool {
        self.unanswered
    }

    fn spawn(&mut self) {
        let my_gen = self.current.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, rx) = channel();
        let busy = Arc::new(AtomicU64::new(0));
        let alive = Arc::new(AtomicBool::new(true));
        let exe = Arc::new(Mutex::new(String::new()));
        let args = ThreadArgs {
            my_gen,
            current: self.current.clone(),
            rx,
            tx: tx.clone(),
            busy: busy.clone(),
            alive: alive.clone(),
            diag: self.diag.clone(),
            emitter: self.emitter.clone(),
            last_exe: exe.clone(),
            wanted: self.wanted.clone(),
        };
        let join = std::thread::Builder::new().name("grayling-uia".into()).spawn(move || thread_main(args)).ok();
        self.spawned_at = Some(Instant::now());
        self.handle = Some(Handle { tx, busy, alive, exe, join });
    }

    /// The thread to talk to: a new one when there is none, it ended, or it has been stuck in a program for [`STUCK_AFTER`].
    fn ensure(&mut self) -> Option<&Handle> {
        let replace = match &self.handle {
            None => true,
            Some(h) if !h.alive.load(Ordering::SeqCst) => self.spawned_at.is_none_or(|t| t.elapsed() > Duration::from_secs(2)),
            Some(h) if h.busy_for() > STUCK_AFTER => {
                let exe = h.exe.lock().map(|e| e.clone()).unwrap_or_default();
                self.diag.fact(&format!("uia thread abandoned: stuck for {} ms in exe={exe}", h.busy_for().as_millis()));
                self.diag.problem(Problem::Hung { exe });
                true
            }
            Some(_) => false,
        };
        if replace {
            if let Some(mut old) = self.handle.take() {
                // The old thread ends by itself when it gets out (its generation is no longer the current one); it is not waited for.
                let _ = old.tx.send(Cmd::Stop);
                drop(old.join.take());
            }
            self.spawn();
        }
        self.handle.as_ref().filter(|h| h.alive.load(Ordering::SeqCst))
    }

    pub fn read(&mut self, limit: Duration, looked: bool) -> Option<BoxState> {
        self.unanswered = false;
        let h = self.ensure().map(|h| h.tx.clone());
        let Some(tx) = h else {
            std::thread::sleep(limit);
            return None;
        };
        let (rtx, rrx) = channel();
        if tx.send(Cmd::Read { reply: rtx, deadline: Instant::now() + limit, looked }).is_err() {
            return None;
        }
        match rrx.recv_timeout(limit + SLACK) {
            Ok(out) => {
                self.unanswered = out.unanswered;
                out.state
            }
            Err(_) => {
                self.diag.fact(&format!("read timed out after {} ms", limit.as_millis()));
                None
            }
        }
    }

    pub fn rects(&mut self, id: u64, digest: u64, spans: Vec<(usize, usize)>, limit: Duration) -> Option<Vec<Vec<Rect>>> {
        let tx = self.ensure().map(|h| h.tx.clone())?;
        let (rtx, rrx) = channel();
        tx.send(Cmd::Rects { id, digest, spans, reply: rtx, deadline: Instant::now() + limit }).ok()?;
        rrx.recv_timeout(limit + SLACK).ok()
    }

    pub fn replace(&mut self, id: u64, start: usize, end: usize, word: &str, expect: &str, limit: Duration) -> bool {
        let Some(tx) = self.ensure().map(|h| h.tx.clone()) else { return false };
        let (rtx, rrx) = channel();
        let cmd = Cmd::Replace {
            id,
            start,
            end,
            word: word.to_string(),
            expect: expect.to_string(),
            reply: rtx,
            deadline: Instant::now() + limit,
        };
        if tx.send(cmd).is_err() {
            return false;
        }
        rrx.recv_timeout(limit + SLACK).unwrap_or(false)
    }

    pub fn stop(&mut self) {
        // The generation moves on, so that the thread ends even when it is stuck; the handlers are removed when it can.
        if let Some(h) = self.handle.take() {
            let _ = h.tx.send(Cmd::Stop);
        }
    }
}

/// Used by `read.rs`: the raw-view walker's parent of an element.
pub fn parent_of(w: &Worker, el: &IUIAutomationElement) -> Option<IUIAutomationElement> {
    // SAFETY: COM call on interfaces this thread owns.
    unsafe { w.walker.as_ref()?.GetParentElement(el).ok() }
}
