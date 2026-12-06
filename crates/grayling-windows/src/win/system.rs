//! [`WinSystem`]: the Windows implementation of the loop's `System`.
//!
//! Threads: the loop's (which calls this), the UI Automation thread ([`Uia`]), the hub ([`Hub`]: hotkeys, WinEvents, session) and the
//! overlay ([`Overlay`]). Everything the loop asks goes to the thread that owns the thing, with a time limit.

use crate::around::Wanted;
use crate::diag::{Diag, Problem};
use crate::geom::union;
use crate::layout::{LineFont, Spread};
use crate::text::digest_parts;
use crate::win::emit::Emitter;
use crate::win::hub::Hub;
use crate::win::input;
use crate::win::overlay::{ChipDraw, Frame, GreyDraw, MarksFont, Overlay, Placed, Where};
use crate::win::uia::Uia;
use crate::win::{classic, gdi, perf};
use grayling_app::system::{App, BoxState, Event, Key, Rect, Shown, System};
use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};

/// How long a replacement may take (selecting, checking, typing): more than a read, which is only reading.
const REPLACE_LIMIT: Duration = Duration::from_millis(400);
/// How long a program is given to take what was typed into it, before the loop reads the box.
const CHANGE_WAIT: Duration = Duration::from_millis(200);
/// How long the rectangles of marks are waited for when something is drawn.
const RECTS_LIMIT: Duration = Duration::from_millis(80);
/// A classic control's line is asked for again after this long (its font may have been changed).
const NATIVE_TTL: Duration = Duration::from_millis(1500);
/// Rectangles of marks are asked for again after this long (a window may have moved or scrolled).
const RECTS_TTL: Duration = Duration::from_millis(250);

/// Bumped when Windows says the display changed (`WM_DISPLAYCHANGE`, on the hub's session window).
pub static DISPLAY_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The monitors' rectangles (`EnumDisplayMonitors`), in physical pixels of the virtual screen as this process is per-monitor aware.
fn monitor_rects() -> Vec<Rect> {
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    unsafe extern "system" fn each(_m: HMONITOR, _dc: HDC, r: *mut RECT, data: LPARAM) -> windows::core::BOOL {
        // SAFETY: `data` is the address of the Vec made below, which outlives the enumeration; `r` is the monitor's rectangle.
        unsafe {
            let v = &mut *(data.0 as *mut Vec<Rect>);
            let r = &*r;
            v.push(Rect::new(f64::from(r.left), f64::from(r.top), f64::from(r.right - r.left), f64::from(r.bottom - r.top)));
        }
        true.into()
    }
    let mut v: Vec<Rect> = Vec::new();
    // SAFETY: EnumDisplayMonitors with no clip and a callback that only pushes into `v`.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut Vec<Rect> as isize));
    }
    v
}

type LogFn = Box<dyn Fn(&str) + Send + Sync>;
type ProblemFn = Box<dyn Fn(&Problem) + Send + Sync>;
/// The rectangles asked for: the box, its text, the stretches.
type RectsKey = (u64, u64, Vec<(usize, usize)>);

/// What can be set before the system starts.
#[derive(Default)]
pub struct Options {
    /// Facts (never typed text) go here as lines; the harness prints them.
    pub log: Option<LogFn>,
    /// Told of each new problem once (for the tray).
    pub problems: Option<ProblemFn>,
}

/// What the loop last read, to place what is drawn.
struct Last {
    id: u64,
    digest: u64,
    /// The letters of the word at the caret, up to the caret (a suggestion without a caret's place is shown with them).
    typed_tail: String,
    /// The program the box is in (which font its grey text is drawn in depends on it).
    app: App,
}

pub struct WinSystem {
    diag: Diag,
    emitter: Emitter,
    hub: Option<Hub>,
    uia: Option<Uia>,
    overlay: Option<Overlay>,
    last: Option<Last>,
    cache: HashMap<RectsKey, (Instant, Vec<Vec<Rect>>)>,
    /// The line of the classic control last asked (its window, when, the line), and the fact last said about it.
    native: Option<(isize, Instant, Option<LineFont>, Spread)>,
    native_fact: String,
    /// What was last said of a sentence that shows (the changed stretches, whether it is an Improve), so that a fact is said when it changes.
    sentence_fact: Option<(usize, bool)>,
    marks_fact: (usize, bool),
    /// The monitors' rectangles and the display generation they were read at.
    screens: Mutex<Option<(u64, Vec<Rect>)>>,
    cap: Arc<Mutex<String>>,
    limit: Duration,
    /// What the loop said last of wanting suggestions in the program with the focus (the text around a box is read only while it does).
    wanted: Arc<Wanted>,
}

impl Default for WinSystem {
    fn default() -> Self {
        WinSystem::new()
    }
}

impl WinSystem {
    pub fn new() -> WinSystem {
        WinSystem::with_options(Options::default())
    }

    pub fn with_options(o: Options) -> WinSystem {
        let diag = Diag::new();
        if let Some(f) = o.log {
            diag.set_sink(f);
        }
        if let Some(f) = o.problems {
            diag.set_reporter(f);
        }
        WinSystem {
            diag,
            emitter: Emitter::new(),
            hub: None,
            uia: None,
            overlay: None,
            last: None,
            cache: HashMap::new(),
            native: None,
            native_fact: String::new(),
            sentence_fact: None,
            marks_fact: (0, false),
            screens: Mutex::new(None),
            cap: Arc::new(Mutex::new("Tab".to_string())),
            limit: Duration::from_millis(800),
            wanted: Arc::new(Wanted::default()),
        }
    }

    /// Facts and problems, for the tray and the harness.
    pub fn diag(&self) -> Diag {
        self.diag.clone()
    }

    /// The label of the key cap on a chip ("Tab"; the app sets it to what the setting `accept` says: "→", "Ctrl+Space").
    pub fn cap_label(&self) -> Arc<Mutex<String>> {
        self.cap.clone()
    }

    /// Where the overlay's windows are now (the harness prints it; `None` before start).
    pub fn placed(&self) -> Option<Placed> {
        self.overlay.as_ref().map(|o| o.placed())
    }

    /// Draws a frame as it is (the harness's gallery draws states the loop does not make).
    pub fn draw(&mut self, frame: Frame) {
        if let Some(o) = &self.overlay {
            o.show(frame);
        }
    }

    /// The cell that holds where the overlay's windows are (the harness watches it).
    pub fn placed_cell(&self) -> Option<Arc<Mutex<Placed>>> {
        self.overlay.as_ref().map(|o| o.placed_cell())
    }

    fn cap_text(&self) -> String {
        self.cap.lock().map(|c| c.clone()).unwrap_or_else(|_| "Tab".into())
    }

    /// The rectangles of stretches of the box last read (a list for each: a rectangle for each line).
    fn rects(&mut self, id: u64, spans: &[(usize, usize)]) -> Vec<Vec<Rect>> {
        let none = || spans.iter().map(|_| Vec::new()).collect::<Vec<_>>();
        let Some(digest) = self.last.as_ref().filter(|l| l.id == id).map(|l| l.digest) else { return none() };
        let key = (id, digest, spans.to_vec());
        if let Some((t, v)) = self.cache.get(&key)
            && t.elapsed() < RECTS_TTL
        {
            return v.clone();
        }
        let Some(uia) = self.uia.as_mut() else { return none() };
        let v = uia.rects(id, digest, spans.to_vec(), RECTS_LIMIT).unwrap_or_else(none);
        if self.cache.len() > 32 {
            self.cache.clear();
        }
        self.cache.insert(key, (Instant::now(), v.clone()));
        v
    }

    /// Reads the box. `looked`: the loop's own read, which counts towards the loop's first look at the box (`around::Due`); the system's reads while
    /// it waits for a program to take what it typed do not.
    fn read_as(&mut self, looked: bool) -> Option<BoxState> {
        let uia = self.uia.as_mut()?;
        let b = perf::READS.time(|| uia.read(self.limit, looked))?;
        if let Some(line) = perf::report() {
            self.diag.fact(&line);
        }
        self.last = Some(Last {
            id: b.id,
            digest: digest_parts(&b.before, &b.picked, &b.after),
            typed_tail: word_tail(&b.before),
            app: b.app.clone(),
        });
        Some(b)
    }

    /// Reads the box until its text is not what it was (`before`: the digest of the last read), for at most [`CHANGE_WAIT`]: typing is
    /// done by the program a moment after `SendInput` returns. True when a change was seen.
    fn wait_changed(&mut self, before: Option<u64>) -> bool {
        let t0 = Instant::now();
        while t0.elapsed() < CHANGE_WAIT {
            std::thread::sleep(Duration::from_millis(6));
            if self.read_as(false).is_none() {
                return false;
            }
            if self.last.as_ref().map(|l| l.digest) != before {
                return true;
            }
        }
        false
    }

    /// The line of the classic control (Edit, RichEdit) that has the focus, as GDI draws its text: its font from the control or, when Windows does
    /// not give a program's font handle to another, made from what the program told UI Automation at the same whole pixels. `None` for any other box.
    fn native_line(&mut self, v: &Shown) -> (Option<LineFont>, Spread) {
        let hwnd = crate::win::read::gui_thread_info().map(|g| g.hwndFocus).filter(|h| !h.is_invalid());
        let Some(hwnd) = hwnd else { return (None, Spread::Half) };
        let key = hwnd.0 as isize;
        if let Some((k, t, l, sp)) = &self.native
            && *k == key
            && t.elapsed() < NATIVE_TTL
        {
            return (*l, *sp);
        }
        let class = classic::class_of(hwnd);
        // The new Notepad's RichEdit (drawn by DirectWrite) puts its text at the bottom of its tall lines.
        let spread = if class.to_ascii_lowercase().contains("richeditd2d") { Spread::Above } else { Spread::Half };
        let (line, how) = if classic::draws_with_gdi(&class) {
            match gdi::control_logfont(hwnd) {
                (Some(lf), _) => (gdi::line_of(&lf), format!("the control's font ({} {})", gdi::face(&lf), lf.lfHeight)),
                (None, why) => {
                    let f = v.font.as_ref();
                    let line = f.and_then(|f| Some((f.family.as_deref()?, f.size?))).and_then(|(fam, px)| gdi::line_from_family(fam, px));
                    (line, format!("UI Automation's font ({}; {why})", f.and_then(|f| f.family.clone()).unwrap_or_default()))
                }
            }
        } else {
            (None, String::new())
        };
        let fact = match &line {
            Some(l) => format!("classic line: class {class}, from {how}: em {} ascent {} height {}", l.em, l.ascent, l.height),
            None if how.is_empty() => String::new(),
            None => format!("classic line: class {class}, no font from {how}"),
        };
        if fact != self.native_fact {
            if !fact.is_empty() {
                self.diag.fact(&fact);
            }
            self.native_fact = fact;
        }
        self.native = Some((key, Instant::now(), line, spread));
        (line, spread)
    }

    fn frame_of(&mut self, v: &Shown) -> Frame {
        let mut f = Frame { opacity: v.opacity, ..Frame::default() };
        let (line, spread) = self.native_line(v);
        let app = self.last.as_ref().filter(|l| l.id == v.box_id).map(|l| l.app.clone()).unwrap_or_default();
        f.marks_font = MarksFont { font: v.font.clone(), line, spread, app: app.clone() };
        let cap = self.cap_text();
        let caret = v.caret;
        // Where a chip goes when it has no word or caret to stand over: under the box's corner.
        let chip_at = |near: Option<Rect>| near.map(Where::Over).or(v.bounds.map(Where::Box));
        let tail = self.last.as_ref().filter(|l| l.id == v.box_id).map(|l| l.typed_tail.clone()).unwrap_or_default();
        if let Some(g) = &v.grey {
            if g.mid {
                // A suggestion inside a text: a chip over the caret.
                if let Some(at) = chip_at(caret) {
                    f.chip = Some(chip(false, &g.word, "", "", &g.next, Some(cap.clone()), false, at));
                }
            } else if let Some(caret) = caret {
                f.grey = Some(GreyDraw {
                    word: g.word.clone(),
                    next: g.next.clone(),
                    caret,
                    bounds: v.bounds,
                    font: v.font.clone(),
                    size: if v.size > 0.0 { v.size } else { 1.0 },
                    rtl: v.rtl,
                    line,
                    spread,
                    app,
                });
            } else if let Some(b) = v.bounds {
                // The program did not say where the caret is: the letters typed, the rest dim, the key, under the box.
                f.chip = Some(chip(false, &tail, "", "", &format!("{}{}", g.word, g.next), Some(cap.clone()), false, Where::Box(b)));
            }
        }
        // A corrected sentence: its chip over the caret (the changed words are the marks, underlined below).
        if let Some(sc) = &v.sentence
            && let Some(at) = chip_at(caret)
        {
            let parts = sc.excerpt(SENTENCE_CHIP_CHARS);
            let (mut text, mut changed, mut at_u) = (String::new(), Vec::new(), 0usize);
            for (t, is_changed) in &parts {
                let n = t.encode_utf16().count();
                if *is_changed {
                    changed.push((at_u, at_u + n));
                }
                text.push_str(t);
                at_u += n;
            }
            let mut c = chip(!sc.improve, &text, "", "", "", Some(cap.clone()), false, at);
            c.changed = changed;
            f.chip = Some(c);
        }
        // The words typed wrong: underlined, and the chip stands over the first of them (the one to fix).
        let mut spans: Vec<(usize, usize)> = v.marks.iter().map(|s| (s.start, s.end)).collect();
        if let Some(c) = &v.chip {
            spans.push((c.span.start, c.span.end));
        }
        if !spans.is_empty() {
            let rects = self.rects(v.box_id, &spans);
            let mark_count = v.marks.len();
            f.marks = rects.iter().take(mark_count).flatten().copied().collect();
            if let Some(c) = &v.chip {
                let own = rects.get(mark_count).map(|v| v.as_slice()).and_then(union_all);
                if let Some(at) = chip_at(own.or(caret)) {
                    let (pre, strong, post) = crate::layout::diff_parts(&c.typed, &c.word);
                    f.chip = Some(chip(true, &pre, &strong, &post, "", Some(cap), !c.tab, at));
                }
            }
        }
        f
    }
}

#[allow(clippy::too_many_arguments)]
fn chip(bar: bool, pre: &str, strong: &str, post: &str, rest: &str, cap: Option<String>, cap_dim: bool, at: Where) -> ChipDraw {
    ChipDraw { bar, pre: pre.into(), strong: strong.into(), post: post.into(), rest: rest.into(), changed: Vec::new(), cap, cap_dim, at }
}

/// The longest a sentence chip is, in characters (a line of the chip: a long sentence is shown around its changes).
const SENTENCE_CHIP_CHARS: usize = 90;

/// The letters at the end of `before`: the word being typed, up to the caret.
fn word_tail(before: &str) -> String {
    let rev: String = before.chars().rev().take_while(|c| c.is_alphabetic() || *c == '\'' || *c == '\u{2019}').take(40).collect();
    rev.chars().rev().collect()
}

fn union_all(r: &[Rect]) -> Option<Rect> {
    r.iter().copied().reduce(|a, b| union(&a, &b))
}

impl System for WinSystem {
    fn start(&mut self, events: Sender<Event>) -> Result<(), String> {
        // The process is per-monitor-v2 DPI aware, so that every rectangle is in physical pixels (the harness and the app set it first;
        // this fails then, which is fine).
        // SAFETY: sets the process's DPI awareness; no pointers.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        self.emitter.set_sender(events);
        let hub = Hub::start(self.emitter.clone(), self.diag.clone()).map_err(|e| format!("the hotkey and event thread: {e}"))?;
        let overlay = Overlay::start(self.diag.clone()).map_err(|e| format!("the overlay: {e}"))?;
        let mut uia = Uia::new(self.diag.clone(), self.emitter.clone(), self.wanted.clone());
        // Start the UI Automation thread now, so that its handlers are there before the first read.
        let _ = uia.read(Duration::from_millis(1), false);
        self.hub = Some(hub);
        self.overlay = Some(overlay);
        self.uia = Some(uia);
        self.diag.fact("windows system started");
        // Whatever has the focus now is read.
        self.emitter.post(Event::Focus);
        Ok(())
    }

    fn read(&mut self) -> Option<BoxState> {
        self.read_as(true)
    }

    /// The monitors' rectangles in the units of the boxes' (physical pixels of the virtual screen): a box outside every one of them is one nobody sees.
    fn screens(&self) -> Vec<Rect> {
        let gen_now = DISPLAY_GEN.load(std::sync::atomic::Ordering::SeqCst);
        let mut cache = self.screens.lock().unwrap_or_else(|p| p.into_inner());
        match cache.as_ref() {
            Some((g, v)) if *g == gen_now => v.clone(),
            _ => {
                let v = monitor_rects();
                *cache = Some((gen_now, v.clone()));
                v
            }
        }
    }

    fn read_limit(&self) -> Duration {
        self.limit
    }

    fn unanswered(&self) -> bool {
        self.uia.as_ref().is_some_and(Uia::unanswered)
    }

    fn insert(&mut self, text: &str) -> bool {
        let before = self.last.as_ref().map(|l| l.digest);
        let ok = input::type_text(text);
        // SendInput only queues the keys: the loop reads the box right after, so wait until the program has taken them.
        let seen = ok && !text.is_empty() && self.wait_changed(before);
        self.diag.fact(&format!("insert {} characters ok={ok} seen={seen}; {}", text.chars().count(), input::last_send()));
        ok
    }

    fn replace(&mut self, b: &BoxState, start: usize, end: usize, word: &str) -> bool {
        let text = b.text();
        let Some(expect) = text.get(start..end).map(str::to_string) else {
            self.diag.fact("replace: not a stretch of the text");
            return false;
        };
        let (Some(uia), Some(hub)) = (self.uia.as_mut(), self.hub.as_ref()) else { return false };
        // Our own hotkeys would catch the arrow keys and Tabs we type.
        hub.suspend();
        let before = self.last.as_ref().map(|l| l.digest);
        let ok = uia.replace(b.id, start, end, word, &expect, REPLACE_LIMIT);
        let changed = ok && expect != word && self.wait_changed(before);
        if let Some(hub) = self.hub.as_ref() {
            hub.resume();
        }
        self.diag.fact(&format!("replace ok={ok} seen={changed}; {}", input::last_send()));
        ok
    }

    fn show(&mut self, v: &Shown) {
        // (Counts only, as every fact: tools/e2e/app-windows.ps1 reads this one to see that a corrected sentence is on its chip.)
        let sentence = v.sentence.as_ref().map(|c| (c.changed.len(), c.improve));
        if sentence != self.sentence_fact {
            if let Some((marks, improve)) = sentence {
                self.diag.fact(&format!("show sentence marks={marks} improve={improve}"));
            } else {
                self.diag.fact("show sentence none");
            }
            self.sentence_fact = sentence;
        }
        // (Counts only: the dotted lines and whether a chip of a word is on; tools/e2e/app-windows.ps1 reads it when a set does not show.)
        let marks = (v.marks.len(), v.chip.is_some());
        if marks != self.marks_fact {
            self.diag.fact(&format!("show marks={} chip={}", marks.0, marks.1));
            self.marks_fact = marks;
        }
        let frame = if v.is_empty() { Frame::default() } else { self.frame_of(v) };
        if let Some(o) = &self.overlay {
            o.show(frame);
        }
    }

    fn improve_chord(&mut self, chord: Option<&grayling_app::chord::Chord>) {
        if let Some(h) = &self.hub
            && !h.improve(chord.and_then(crate::keys::chord_hotkey))
        {
            self.diag.fact("improve: the hotkey thread did not answer in time");
        }
    }

    fn arm(&mut self, keys: &[Key]) {
        if let Some(h) = &self.hub
            && !h.arm(keys)
        {
            self.diag.fact("arm: the hotkey thread did not answer in time");
        }
    }

    fn pass(&mut self, key: Key) {
        // Release the hotkey, then type the key (it is held again a moment later, when the system has dealt with the key).
        if let Some(h) = &self.hub {
            h.release_for_pass(key);
        }
        let ok = input::type_key(key);
        self.diag.fact(&format!("pass key={} ok={ok}", crate::keys::name(key)));
    }

    fn permission(&self) -> bool {
        true
    }

    fn ask_permission(&mut self) {}

    fn screen_reader(&self) -> bool {
        crate::win::a11y::screen_reader()
    }

    fn announce(&mut self, text: &str) {
        if let Some(o) = &self.overlay {
            o.announce(text);
        }
    }

    /// Whether the loop wants suggestions in the program with the focus: the text around a box is read only while it does (and never before it has said so).
    fn wanted(&mut self, on: bool) {
        self.wanted.set(on);
    }

    fn text_around(&mut self, on: bool) {
        crate::around::set_enabled(on);
    }

    fn stop(&mut self) {
        self.wanted.set(false);
        if let Some(o) = &self.overlay {
            o.show(Frame::default());
        }
        if let Some(h) = &self.hub {
            h.arm(&[]);
        }
        if let Some(mut u) = self.uia.take() {
            u.stop();
        }
        if let Some(mut o) = self.overlay.take() {
            o.stop();
        }
        if let Some(mut h) = self.hub.take() {
            h.stop();
        }
    }
}

impl Drop for WinSystem {
    fn drop(&mut self) {
        System::stop(self);
    }
}
