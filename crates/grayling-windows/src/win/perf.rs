//! What the system costs, counted: how often the box was read and how long that took, the events that woke the loop, the frames that reached
//! the overlay and the draws it made, with the time of each step. Numbers only (never text). Said as one fact every few seconds while there is
//! activity, so that a run's report (the harness's log, the app's `app.log`) shows where the processor time goes.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// A count and the time spent, in microseconds.
pub struct Counter {
    n: AtomicU64,
    us: AtomicU64,
}

impl Counter {
    const fn new() -> Counter {
        Counter { n: AtomicU64::new(0), us: AtomicU64::new(0) }
    }

    pub fn add(&self, d: Duration) {
        self.n.fetch_add(1, Relaxed);
        self.us.fetch_add(d.as_micros() as u64, Relaxed);
    }

    /// Counts without time.
    pub fn hit(&self) {
        self.n.fetch_add(1, Relaxed);
    }

    /// Runs `f` and counts it with its time.
    pub fn time<T>(&self, f: impl FnOnce() -> T) -> T {
        let t = Instant::now();
        let r = f();
        self.add(t.elapsed());
        r
    }

    fn get(&self) -> (u64, u64) {
        (self.n.load(Relaxed), self.us.load(Relaxed))
    }
}

/// The box was read (UI Automation, on the worker thread, as the loop waits for it).
pub static READS: Counter = Counter::new();
/// Events that reached the emitter from UI Automation, the WinEvent hooks and the session.
pub static EVENTS: Counter = Counter::new();
/// WinEvent callbacks (every one, also those that are dropped).
pub static WINEVENTS: Counter = Counter::new();
/// Frames the overlay thread was handed, and those it drew (the others were the picture already on the screen).
pub static FRAMES: Counter = Counter::new();
pub static DRAWS: Counter = Counter::new();
/// Inside a draw: the text laid out, Direct2D's pass, and `UpdateLayeredWindow`.
pub static LAYOUT: Counter = Counter::new();
pub static PAINT: Counter = Counter::new();
pub static PRESENT: Counter = Counter::new();

/// Inside a read: the focused element and its process, the class and the text, the box's bounds, the caret's rectangle, the font, the composition.
pub static R_FOCUS: Counter = Counter::new();
/// Inside the focus part: `GetFocusedElement`, then what is asked of the element (process, id, window, program), then its class and patterns.
pub static R_GFE: Counter = Counter::new();
pub static R_PROPS: Counter = Counter::new();
pub static R_CLS: Counter = Counter::new();
pub static R_TEXT: Counter = Counter::new();
pub static R_BOUNDS: Counter = Counter::new();
pub static R_CARET: Counter = Counter::new();
pub static R_FONT: Counter = Counter::new();
pub static R_COMPOSING: Counter = Counter::new();

const N: usize = 17;
const ALL: [&Counter; N] = [
    &READS,
    &EVENTS,
    &WINEVENTS,
    &FRAMES,
    &DRAWS,
    &LAYOUT,
    &PAINT,
    &PRESENT,
    &R_FOCUS,
    &R_TEXT,
    &R_BOUNDS,
    &R_CARET,
    &R_FONT,
    &R_COMPOSING,
    &R_GFE,
    &R_PROPS,
    &R_CLS,
];

struct Last {
    at: Instant,
    seen: [(u64, u64); N],
}

static LAST: Mutex<Option<Last>> = Mutex::new(None);

/// How long between two reports.
const EVERY: Duration = Duration::from_secs(5);

fn avg(d: (u64, u64)) -> f64 {
    if d.0 == 0 { 0.0 } else { d.1 as f64 / d.0 as f64 / 1000.0 }
}

/// One line about what happened since the last one, when `EVERY` has passed and something did; `None` otherwise.
pub fn report() -> Option<String> {
    let mut last = LAST.lock().unwrap_or_else(|p| p.into_inner());
    let now = Instant::now();
    let l = last.get_or_insert_with(|| Last { at: now, seen: ALL.map(|c| c.get()) });
    if now.duration_since(l.at) < EVERY {
        return None;
    }
    let cur = ALL.map(|c| c.get());
    let mut d = [(0u64, 0u64); N];
    for i in 0..N {
        d[i] = (cur[i].0 - l.seen[i].0, cur[i].1.saturating_sub(l.seen[i].1));
    }
    let secs = now.duration_since(l.at).as_secs_f64();
    l.at = now;
    l.seen = cur;
    if d[0].0 + d[1].0 + d[3].0 == 0 {
        return None;
    }
    let ms = |x: (u64, u64)| x.1 as f64 / 1000.0;
    Some(format!(
        "perf over {secs:.1} s: reads {} ({:.2} ms each, {:.0} ms in all); events {}; winevents {}; frames {}; draws {} ({:.2} ms each, {:.0} ms in all: layout {:.2}, paint {:.2}, present {:.2} ms each); a read's parts, ms each: focus {:.2} (element {:.2}, its properties {:.2}, class {:.2}), text {:.2}, bounds {:.2}, caret {:.2}, font {:.2}, composing {:.2}",
        d[0].0,
        avg(d[0]),
        ms(d[0]),
        d[1].0,
        d[2].0,
        d[3].0,
        d[4].0,
        avg(d[4]),
        ms(d[4]),
        avg(d[5]),
        avg(d[6]),
        avg(d[7]),
        avg(d[8]),
        avg(d[14]),
        avg(d[15]),
        avg(d[16]),
        avg(d[9]),
        avg(d[10]),
        avg(d[11]),
        avg(d[12]),
        avg(d[13]),
    ))
}
