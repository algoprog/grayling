//! [`WinSystem`]: the Windows implementation of the loop's `System`.
//!
//! Threads: the loop's (which calls this), the UI Automation thread ([`Uia`]), the hub ([`Hub`]: hotkeys, WinEvents, session) and the
//! overlay ([`Overlay`]). Everything the loop asks goes to the thread that owns the thing, with a time limit.

use crate::diag::{Diag, Problem};
use crate::geom::union;
use crate::text::digest_parts;
use crate::win::emit::Emitter;
use crate::win::hub::Hub;
use crate::win::input;
use crate::win::overlay::{ChipDraw, Frame, GreyDraw, Overlay, Placed};
use crate::win::uia::Uia;
use grayling_app::system::{BoxState, Event, Key, Rect, Shown, System};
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
/// Rectangles of marks are asked for again after this long (a window may have moved or scrolled).
const RECTS_TTL: Duration = Duration::from_millis(250);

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
    caret: Option<Rect>,
}

pub struct WinSystem {
    diag: Diag,
    emitter: Emitter,
    hub: Option<Hub>,
    uia: Option<Uia>,
    overlay: Option<Overlay>,
    last: Option<Last>,
    cache: HashMap<RectsKey, (Instant, Vec<Vec<Rect>>)>,
    cap: Arc<Mutex<String>>,
    limit: Duration,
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
            cap: Arc::new(Mutex::new("Tab".to_string())),
            limit: Duration::from_millis(250),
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

    /// Reads the box until its text is not what it was (`before`: the digest of the last read), for at most [`CHANGE_WAIT`]: typing is
    /// done by the program a moment after `SendInput` returns. True when a change was seen.
    fn wait_changed(&mut self, before: Option<u64>) -> bool {
        let t0 = Instant::now();
        while t0.elapsed() < CHANGE_WAIT {
            std::thread::sleep(Duration::from_millis(6));
            if self.read().is_none() {
                return false;
            }
            if self.last.as_ref().map(|l| l.digest) != before {
                return true;
            }
        }
        false
    }

    fn frame_of(&mut self, v: &Shown) -> Frame {
        let mut f = Frame { opacity: v.opacity, ..Frame::default() };
        let caret = v.caret.or_else(|| self.last.as_ref().filter(|l| l.id == v.box_id).and_then(|l| l.caret));
        if let (Some(g), Some(caret)) = (&v.grey, caret) {
            if g.mid {
                // A suggestion inside a text: a chip over the caret.
                f.chip = Some(ChipDraw {
                    typed: String::new(),
                    word: format!("{}{}", g.word, g.next),
                    cap: Some(self.cap_text()),
                    anchor: caret,
                    plain: true,
                });
            } else {
                f.grey = Some(GreyDraw {
                    word: g.word.clone(),
                    next: g.next.clone(),
                    caret,
                    bounds: v.bounds,
                    font: v.font.clone(),
                    size: if v.size > 0.0 { v.size } else { 1.0 },
                    rtl: v.rtl,
                });
            }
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
                let own = rects.get(mark_count).and_then(|r| r.first().copied());
                if let Some(anchor) = own.or(caret) {
                    f.chip = Some(ChipDraw {
                        typed: c.typed.clone(),
                        word: c.word.clone(),
                        cap: c.tab.then(|| self.cap_text()),
                        anchor: if own.is_some() {
                            union_all(rects.get(mark_count).map(|v| v.as_slice()).unwrap_or(&[])).unwrap_or(anchor)
                        } else {
                            anchor
                        },
                        plain: false,
                    });
                }
            }
        }
        f
    }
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
        let mut uia = Uia::new(self.diag.clone(), self.emitter.clone());
        // Start the UI Automation thread now, so that its handlers are there before the first read.
        let _ = uia.read(Duration::from_millis(1));
        self.hub = Some(hub);
        self.overlay = Some(overlay);
        self.uia = Some(uia);
        self.diag.fact("windows system started");
        // Whatever has the focus now is read.
        self.emitter.post(Event::Focus);
        Ok(())
    }

    fn read(&mut self) -> Option<BoxState> {
        let uia = self.uia.as_mut()?;
        let b = uia.read(self.limit)?;
        self.last = Some(Last { id: b.id, digest: digest_parts(&b.before, &b.picked, &b.after), caret: b.caret });
        Some(b)
    }

    fn read_limit(&self) -> Duration {
        self.limit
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
        let frame = if v.is_empty() { Frame::default() } else { self.frame_of(v) };
        if let Some(o) = &self.overlay {
            o.show(frame);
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

    fn stop(&mut self) {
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
