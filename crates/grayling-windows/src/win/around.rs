//! The text shown around the box (`BoxState::around`), read on a thread of its own so that the box's reads (typing) never wait for it.
//!
//! **What is read.** The text before the box in its window, which the person is answering, the last 100 whole words, the newest last:
//!
//! 1. *Web content* (Chromium, Edge, Electron): the document's text before the box. The nearest ancestor of the box that is a Document
//!    and has a TextPattern gives `RangeFromChild(box)`; a range that ends where the box's starts and begins 1,100 characters before it is the
//!    text. A page that gives no such range (or an empty one) is walked as a tree, but never above its document: the browser's own toolbar
//!    (the address bar's URL) is not the page.
//! 2. *Native programs* (and a page that gave no range): the tree. From the box, its previous siblings (each from its last child backwards), then
//!    its parent's previous siblings, up to the window (never the window's own siblings, which are other programs' windows). Static texts and
//!    links give their name, other text boxes (a subject line) their value; buttons, menus, pictures, passwords and what is off the screen
//!    nothing. One cache request gives an element's properties in one call into the program.
//!
//! **When.** The system's reads ask this thread through [`Side::step`]: at a box's first read after the loop has had its look at it
//! ([`crate::around::Due`]), then at most every 3 seconds while the box keeps the focus; between, the box keeps the last result. A new result
//! that differs from the one before says `Changed` so that the loop reads the box again and has it.
//!
//! **Budget.** A read that takes more than 30 ms is given up: nothing of it is used and the program gets a strike; three in a row and the program
//! is not read for 60 s, then 120 s… up to 10 minutes ([`crate::around::Strikes`]). This thread has a UI Automation object of its own with
//! short time limits, so that a program that hangs holds up nothing but this thread.
//!
//! **Never.** [`Side::step`] reads only for a box that [`crate::around::allowed`] lets in: the loop wants suggestions in the program
//! (`System::wanted`, which is told after the loop's first look at a box: so the box is read from its third read by the loop on), the box is not
//! secure, and the program is not one that is never read. A password element in the tree is skipped with what is below it; masked runs are
//! dropped from a range's text. Facts say counts and times (and a hash of the last 40 characters), never the text.

use crate::around::{
    AROUND_BUDGET_MS, AROUND_NODES, AROUND_WORDS, CT_DOCUMENT, CT_WINDOW, Due, Gate, RANGE_CHARS, Source, Strikes, Wanted, allowed,
    around_text, enabled, on_screen, source_of, tail_hash, word_count,
};
use crate::diag::Diag;
use crate::win::com::{ComGuard, hr};
use crate::win::emit::Emitter;
use crate::win::uia::{Worker, now_ms};
use grayling_app::system::{BoxState, Event};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationElement,
    IUIAutomationTextPattern, IUIAutomationTreeWalker, IUIAutomationValuePattern, TextPatternRangeEndpoint_End,
    TextPatternRangeEndpoint_Start, TextUnit_Character, TreeScope_Element, UIA_ControlTypePropertyId, UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId, UIA_NamePropertyId, UIA_TextPatternId, UIA_ValuePatternId, UIA_ValueValuePropertyId,
};
use windows::core::Interface;

/// An element handed to the reading thread. (UI Automation's elements are proxies in the multithreaded apartment, which both threads are in.)
struct SendEl(IUIAutomationElement);
// SAFETY: both threads (the UI Automation thread and this one) are in the MTA, where a UI Automation element is a free-threaded proxy.
unsafe impl Send for SendEl {}

/// What the thread is asked.
struct Req {
    id: u64,
    pid: u32,
    el: SendEl,
    /// A web page (Chromium): its document's range first, and the tree never above its document.
    web: bool,
}

/// What it answers: the text for the box `id` (`None`: none found).
struct Done {
    id: u64,
    text: Option<String>,
}

struct Shared {
    slot: Mutex<Option<Req>>,
    wake: Condvar,
    done: Mutex<Option<Done>>,
    stop: AtomicBool,
    /// Moves on when what was asked or found is cleared (the box is no longer read): a read that began before is dropped.
    gen_: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// The thread, started with the first request.
struct Reader {
    shared: Arc<Shared>,
}

impl Reader {
    fn start(diag: Diag, emitter: Emitter, wanted: Arc<Wanted>) -> Reader {
        let shared = Arc::new(Shared {
            slot: Mutex::new(None),
            wake: Condvar::new(),
            done: Mutex::new(None),
            stop: AtomicBool::new(false),
            gen_: AtomicU64::new(0),
        });
        let s = shared.clone();
        let _ = std::thread::Builder::new().name("grayling-around".into()).spawn(move || thread_main(s, diag, emitter, wanted));
        Reader { shared }
    }

    fn ask(&self, r: Req) {
        *lock(&self.shared.slot) = Some(r);
        self.shared.wake.notify_one();
    }

    /// Forgets what was asked and found, and has a read that is under way dropped when it ends.
    fn clear(&self) {
        self.shared.gen_.fetch_add(1, Ordering::SeqCst);
        *lock(&self.shared.slot) = None;
        *lock(&self.shared.done) = None;
    }

    fn take(&self, id: u64) -> Option<Done> {
        let mut d = lock(&self.shared.done);
        match d.take() {
            Some(x) if x.id == id => Some(x),
            // (A result for a box that has lost the focus is dropped.)
            _ => None,
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.wake.notify_one();
    }
}

/// What the UI Automation thread keeps of the text around the box it is reading.
#[derive(Default)]
pub struct Side {
    reader: Option<Reader>,
    kept: Option<Kept>,
}

struct Kept {
    id: u64,
    due: Due,
    text: Option<String>,
}

impl Side {
    /// Ends the thread (the system stops).
    pub fn stop(&mut self) {
        self.reader = None;
        self.kept = None;
    }
}

impl Worker {
    /// The text around the box `b` for the loop, now: what the thread last found, and a request to it when one is due. `None` for a box that is
    /// not to be read (see the module docs) and while nothing was found. `looked`: the read is the loop's own (`false` for the system's reads
    /// while it waits for a program to take typed text: they do not count towards the loop's first look).
    pub fn around_for(&mut self, el: &IUIAutomationElement, b: &BoxState, web: bool, looked: bool) -> Option<String> {
        let on = enabled();
        if !allowed(&Gate { on, wanted: self.wanted.get(), b }) {
            // What was kept for the box, asked for it or found for it is forgotten at once (a read under way is dropped when it ends); the thread
            // stays, asleep, for the next box.
            self.around.kept = None;
            if let Some(r) = &self.around.reader {
                r.clear();
            }
            return None;
        }
        let kept = match &mut self.around.kept {
            Some(k) if k.id == b.id => k,
            slot => slot.insert(Kept { id: b.id, due: Due::default(), text: None }),
        };
        if self.around.reader.is_none() {
            self.around.reader = Some(Reader::start(self.diag.clone(), self.emitter.clone(), self.wanted.clone()));
        }
        let reader = self.around.reader.as_ref()?;
        if let Some(d) = reader.take(b.id) {
            kept.text = d.text;
        }
        if looked && kept.due.read(now_ms()) {
            reader.ask(Req { id: b.id, pid: b.app.pid, el: SendEl(el.clone()), web });
        }
        kept.text.clone()
    }
}

// ---- the thread

/// The properties of an element that the walk asks, in one call into the program.
fn cache_request(auto: &IUIAutomation) -> Option<IUIAutomationCacheRequest> {
    // SAFETY: COM calls on the automation object this thread owns.
    unsafe {
        let c = auto.CreateCacheRequest().ok()?;
        for p in
            [UIA_ControlTypePropertyId, UIA_NamePropertyId, UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_ValueValuePropertyId]
        {
            c.AddProperty(p).ok()?;
        }
        c.AddPattern(UIA_ValuePatternId).ok()?;
        c.SetTreeScope(TreeScope_Element).ok()?;
        Some(c)
    }
}

struct Ctx {
    walker: IUIAutomationTreeWalker,
    cache: IUIAutomationCacheRequest,
    began: Instant,
}

impl Ctx {
    fn over(&self) -> bool {
        self.began.elapsed() > Duration::from_millis(AROUND_BUDGET_MS)
    }
}

/// What a read gave.
struct Got {
    text: Option<String>,
    /// `range`, `tree` or `none`.
    path: &'static str,
    nodes: usize,
}

fn thread_main(shared: Arc<Shared>, diag: Diag, emitter: Emitter, wanted: Arc<Wanted>) {
    crate::win::perf::register("around");
    let _com = ComGuard::mta();
    // SAFETY: COM object creation with a class id and no aggregation, and calls on the object we just made.
    let auto = unsafe {
        match CoCreateInstance::<_, IUIAutomation>(&CUIAutomation8, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) {
            Ok(a) => a,
            Err(_) => match CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) {
                Ok(a) => a,
                Err(e) => {
                    diag.fact(&format!("around: UI Automation unavailable {}", hr(&e)));
                    return;
                }
            },
        }
    };
    // Short limits: a program that is slow to answer costs this thread 100 ms a call, not the reads of the box.
    // SAFETY: COM calls on the object we made.
    let limits = unsafe {
        auto.cast::<IUIAutomation2>().and_then(|a2| {
            a2.SetConnectionTimeout(100)?;
            a2.SetTransactionTimeout(100)
        })
    };
    // SAFETY: COM call on the object we made.
    let (Some(walker), Some(cache)) = (unsafe { auto.RawViewWalker().ok() }, cache_request(&auto)) else {
        diag.fact("around: no tree walker");
        return;
    };
    diag.fact(&format!("around thread started limits={}", limits.as_ref().map_or_else(hr, |_| "100ms".to_string())));
    let only = std::env::var("GRAYLING_AROUND_ONLY").ok();
    let mut strikes: HashMap<u32, Strikes> = HashMap::new();
    // The last text said to the loop, for the box: a new one that differs says `Changed`.
    let mut last: (u64, Option<String>) = (0, None);
    loop {
        let req = {
            let mut slot = lock(&shared.slot);
            loop {
                if shared.stop.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(r) = slot.take() {
                    break r;
                }
                slot = shared.wake.wait_timeout(slot, Duration::from_millis(500)).unwrap_or_else(|p| p.into_inner()).0;
            }
        };
        let st = strikes.entry(req.pid).or_default();
        if st.blocked(now_ms()) {
            continue;
        }
        // The loop is asked now, not when the read was scheduled: it may have left the program out since.
        let g0 = shared.gen_.load(Ordering::SeqCst);
        let Some(epoch) = wanted.begin_read(enabled()) else { continue };
        let ctx = Ctx { walker: walker.clone(), cache: cache.clone(), began: Instant::now() };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&ctx, &req.el.0, req.web, only.as_deref())));
        let took = ctx.began.elapsed();
        // (A read that the walk cut short at the budget took longer than it, and is given up whole.)
        let over = took > Duration::from_millis(AROUND_BUDGET_MS);
        let given_up = st.note(took, now_ms());
        let got = r.unwrap_or(Got { text: None, path: "panic", nodes: 0 });
        // A read over the budget is given up: nothing of it is used.
        let shown = if over { None } else { got.text.as_deref() };
        diag.fact(&format!(
            "around path={} chars={} words={} tail={} nodes={} over={over} given_up={given_up} ms={:.1}",
            got.path,
            shown.map_or(0, |t| t.chars().count()),
            shown.map_or(0, word_count),
            shown.map_or_else(String::new, |t| tail_hash(t, 40)),
            got.nodes,
            took.as_secs_f64() * 1000.0
        ));
        if over || shared.stop.load(Ordering::SeqCst) {
            continue;
        }
        // A read under way when the loop stopped wanting the program (or the switch went off, or the box was cleared) is dropped whole: its text is
        // neither handed to the box nor kept, and the loop is not told.
        if !wanted.holds(epoch, enabled()) || shared.gen_.load(Ordering::SeqCst) != g0 {
            diag.fact("around: a read dropped (the loop no longer wants it)");
            continue;
        }
        let changed = last.0 != req.id || last.1 != got.text;
        last = (req.id, got.text.clone());
        *lock(&shared.done) = Some(Done { id: req.id, text: got.text });
        if changed {
            emitter.post(Event::Changed);
        }
    }
}

fn read(c: &Ctx, el: &IUIAutomationElement, web: bool, only: Option<&str>) -> Got {
    // A page is read within its document only: with no document above the box, nothing (the browser's toolbar, with the address, is above it).
    let doc = if web { document_of(c, el) } else { None };
    if web && doc.is_none() {
        return Got { text: None, path: "no-document", nodes: 0 };
    }
    if let Some(d) = &doc
        && only != Some("tree")
    {
        let text = by_range(c, el, d);
        if text.is_some() || only == Some("range") {
            return Got { text, path: "range", nodes: 0 };
        }
    }
    if only == Some("range") {
        return Got { text: None, path: "none", nodes: 0 };
    }
    let (text, nodes) = by_tree(c, el);
    Got { text, path: "tree", nodes }
}

// ---- web content: the document's range before the box

/// The nearest ancestor of `el` that is a Document, and its TextPattern.
fn document_of(c: &Ctx, el: &IUIAutomationElement) -> Option<IUIAutomationTextPattern> {
    let mut cur = el.clone();
    for _ in 0..40 {
        if c.over() {
            return None;
        }
        // SAFETY: COM calls on elements we hold.
        unsafe {
            cur = c.walker.GetParentElementBuildCache(&cur, &c.cache).ok()?;
            if cur.CachedControlType().ok()?.0 == CT_DOCUMENT
                && let Ok(tp) = cur.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            {
                return Some(tp);
            }
        }
    }
    None
}

fn by_range(c: &Ctx, el: &IUIAutomationElement, doc: &IUIAutomationTextPattern) -> Option<String> {
    // SAFETY: COM calls on the pattern and ranges we hold; the BSTR is copied and freed by its wrapper.
    unsafe {
        let own = doc.RangeFromChild(el).ok()?;
        let r = own.Clone().ok()?;
        // Ends where the box begins (the clone began there too: it is collapsed), then begins up to 1,100 characters before it.
        r.MoveEndpointByRange(TextPatternRangeEndpoint_End, &own, TextPatternRangeEndpoint_Start).ok()?;
        r.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -RANGE_CHARS).ok()?;
        if c.over() {
            return None;
        }
        let t = r.GetText(RANGE_CHARS + 200).ok()?.to_string();
        around_text(&[t])
    }
}

// ---- the tree

struct Walk<'a> {
    c: &'a Ctx,
    /// What was found, the nearest to the box first (turned round at the end).
    pieces: Vec<String>,
    words: usize,
    nodes: usize,
}

impl Walk<'_> {
    fn done(&self) -> bool {
        self.words >= AROUND_WORDS || self.nodes >= AROUND_NODES || self.c.over()
    }

    fn push(&mut self, s: String) {
        let s = s.trim().to_string();
        if !s.is_empty() {
            self.words += word_count(&s);
            self.pieces.push(s);
        }
    }

    /// An element, and what is below it from its last child backwards (the nearest to the box first).
    fn visit(&mut self, e: &IUIAutomationElement, depth: usize) {
        self.nodes += 1;
        // SAFETY: COM calls on an element we hold, with the properties its cache request asked for.
        unsafe {
            if e.CachedIsPassword().is_ok_and(|b| b.as_bool()) {
                return;
            }
            let offscreen = e.CachedIsOffscreen().is_ok_and(|b| b.as_bool());
            if !on_screen(offscreen, false) {
                return;
            }
            let ct = e.CachedControlType().map_or(0, |c| c.0);
            let name = || e.CachedName().map(|n| n.to_string()).unwrap_or_default();
            match source_of(ct) {
                Source::Skip => {}
                Source::Label => self.push(name()),
                Source::Field => {
                    if let Ok(v) = e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                        && let Ok(v) = v.CurrentValue()
                    {
                        self.push(v.to_string());
                    }
                }
                Source::Descend | Source::Item => {
                    let before = self.pieces.len();
                    if depth < 12 {
                        let mut child = self.c.walker.GetLastChildElementBuildCache(e, &self.c.cache).ok();
                        while let Some(ch) = child {
                            if self.done() {
                                return;
                            }
                            self.visit(&ch, depth + 1);
                            child = self.c.walker.GetPreviousSiblingElementBuildCache(&ch, &self.c.cache).ok();
                        }
                    }
                    if source_of(ct) == Source::Item && self.pieces.len() == before {
                        self.push(name());
                    }
                }
            }
        }
    }
}

fn by_tree(c: &Ctx, el: &IUIAutomationElement) -> (Option<String>, usize) {
    let mut w = Walk { c, pieces: Vec::new(), words: 0, nodes: 0 };
    let mut cur = el.clone();
    for _ in 0..40 {
        // SAFETY: COM calls on elements we hold.
        unsafe {
            let mut sib = c.walker.GetPreviousSiblingElementBuildCache(&cur, &c.cache).ok();
            while let Some(s) = sib {
                if w.done() {
                    break;
                }
                w.visit(&s, 0);
                sib = c.walker.GetPreviousSiblingElementBuildCache(&s, &c.cache).ok();
            }
            if w.done() {
                break;
            }
            let Some(parent) = c.walker.GetParentElementBuildCache(&cur, &c.cache).ok() else { break };
            // The window's own siblings are other windows; a document's are the browser's: the walk ends inside them.
            if matches!(parent.CachedControlType().map_or(0, |c| c.0), CT_DOCUMENT | CT_WINDOW) {
                break;
            }
            cur = parent;
        }
    }
    w.pieces.reverse();
    (around_text(&w.pieces), w.nodes)
}
