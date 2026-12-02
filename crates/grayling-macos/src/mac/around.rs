//! The text shown around the box (`BoxState::around`): what is before the box in the window, which the person is answering (the messages
//! above a composer, the mail being answered and its subject, the question above a field), the last 100 whole words of it, the newest last.
//!
//! Two ways to it, and the one taken is reported by name (never the text):
//!
//! 1. **tree**, first, for every program: the elements before the box in reading order: its previous siblings (each from its last child
//!    backwards), then its parent's previous siblings, up to the window (or the web area). Static texts give their value, other non-secure text
//!    boxes (a subject line) their value; buttons, menus, pictures and password boxes nothing, and nothing that is not on the screen (no size,
//!    or outside the window). It has the blocks of a page apart and the values of the boxes before the box;
//! 2. **markers**, for web content (Chromium, Electron, Safari) where the tree gave fewer than 100 words (a chat scrolled so that its older
//!    messages are above the window, a page with more elements than the budget looks at): the text of the document from about 1 800
//!    characters before the box to its start, as text markers give it (`AXTextMarkerRangeForUIElement` of the box, `AXTextMarkerForIndex`,
//!    else the start of the document, else lines stepped back from the box, then `AXStringForTextMarkerRange`), kept when it has more words.
//!    Its gaps: Chrome gives no break between some blocks (`club` and `Password` of a paragraph and a label), and Safari gives a form control
//!    (a subject line, a password box) as U+FFFC, one character, without its value.
//!
//! **Budget.** A read that takes more than 30 ms is given up (nothing of it is used), and looks at 150 elements at most; the program whose
//! reads keep going over it is not read again for a while (`logic::Strikes`: 3 in a row, 60 s, doubling to 10 minutes). The box keeps its last
//! result for 3 s (the worker asks again no sooner), never on each key.
//!
//! **Never**: a password box (the tree skips it; masked runs of bullets are dropped from marker text, where a page's password field has been
//! read as text), anything when the box is secure or the program or window is one the policy never lets in (`worker::around_allowed`).

use super::ax::{self, Element, names};
use super::reader;
use crate::logic::{self, Source};
use grayling_app::system::Rect;
use objc2_core_foundation::CFNumber;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// 0: not looked at yet, 1: on, 2: off.
static STATE: AtomicU8 = AtomicU8::new(0);

/// Whether the text around the box is read at all (on; `GRAYLING_NO_AROUND=1` in the environment, or [`set_enabled`], turn it off: the setting
/// `text_around` of the app, and the test of what it costs).
pub fn enabled() -> bool {
    match STATE.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let off = std::env::var("GRAYLING_NO_AROUND").is_ok_and(|v| v == "1");
            STATE.store(if off { 2 } else { 1 }, Ordering::Relaxed);
            !off
        }
    }
}

/// Turns the reading of the text around the box on or off, for every box from now on.
pub fn set_enabled(on: bool) {
    STATE.store(if on { 1 } else { 2 }, Ordering::Relaxed);
}

/// How many reads of the text around there have been since the program began (for the tests: a program the loop does not want has none).
static READS: AtomicU64 = AtomicU64::new(0);

pub fn reads() -> u64 {
    READS.load(Ordering::Relaxed)
}

/// What a read gave.
pub struct Got {
    pub text: Option<String>,
    /// How it was reached: `markers`, `tree` or `none`.
    pub path: &'static str,
    /// The elements of a program's tree looked at.
    pub nodes: usize,
    /// Web content: where the markers stopped (`ok`, or the step that gave nothing), `-` for a native element.
    pub markers: &'static str,
}

/// The limits of one read.
struct Budget {
    began: Instant,
    /// How long the walk of the tree may take (web content leaves the rest of the budget for the markers).
    walk_ms: u64,
    nodes: usize,
    words: usize,
}

impl Budget {
    fn new() -> Budget {
        Budget { began: Instant::now(), walk_ms: logic::AROUND_BUDGET_MS, nodes: 0, words: 0 }
    }

    /// The time or the elements are used up.
    fn out(&self) -> bool {
        self.nodes >= logic::AROUND_NODES || self.began.elapsed() > Duration::from_millis(self.walk_ms)
    }

    /// The time is used up (the markers do not look at elements).
    fn late(&self) -> bool {
        self.began.elapsed() > Duration::from_millis(logic::AROUND_BUDGET_MS)
    }

    fn enough(&self) -> bool {
        self.words >= logic::AROUND_WORDS
    }
}

/// The text before the box `el`, within the budget. The tree first (it has the blocks apart and the values of the boxes before the box, and the
/// program's own words for what is on the screen); web content that gives fewer than 100 words that way (a page whose text is above the
/// window, or in more elements than the budget looks at) is read by text markers too, and what has more words is kept.
pub fn read(el: &Element) -> Got {
    READS.fetch_add(1, Ordering::Relaxed);
    let mut b = Budget::new();
    let web = is_web(el);
    if web {
        // Two fifths of the time (12 ms) for the walk; the rest for the markers, which a page with too many elements for the walk needs.
        b.walk_ms = logic::AROUND_BUDGET_MS * 2 / 5;
    }
    let pieces = by_tree(el, &mut b);
    let nodes = b.nodes;
    let tree = logic::around_text(&pieces);
    let have = tree.as_deref().map_or(0, logic::word_count);
    if have >= logic::AROUND_WORDS || !web {
        return Got { text: tree, path: "tree", nodes, markers: "-" };
    }
    match by_markers(el, &b) {
        Ok(t) => {
            let text = logic::around_text(&[t]);
            if text.as_deref().map_or(0, logic::word_count) > have {
                Got { text, path: "markers", nodes, markers: "ok" }
            } else {
                Got { text: tree, path: "tree", nodes, markers: "fewer" }
            }
        }
        Err(step) => Got { text: tree, path: "tree", nodes, markers: step },
    }
}

/// Web content: the element has a class list, an `id` or text markers of its own.
fn is_web(el: &Element) -> bool {
    el.strings(names::DOM_CLASS_LIST).is_ok()
        || el.attr(names::DOM_IDENTIFIER).is_ok()
        || el.attr(names::SELECTED_TEXT_MARKER_RANGE).is_ok()
}

// ---- text markers

/// How many characters before the box the marker range reaches (100 words are about 600; room for the line breaks and the spaces).
const REACH: i64 = 1_800;
/// The most lines stepped back when the program does not give a marker for an index.
const LINE_STEPS: usize = 40;

fn by_markers(el: &Element, b: &Budget) -> Result<String, &'static str> {
    let area = reader::web_area(el).ok_or("web-area")?;
    let own = area.param(names::MARKER_RANGE_FOR_ELEMENT, el.raw().as_ref()).map_err(|_| "range-of-box")?;
    let start = start_marker(&area, &own).ok_or("start-of-box")?;
    if b.late() {
        return Err("budget");
    }
    let index = area.param(names::INDEX_FOR_MARKER, &start).ok().and_then(|v| ax::as_i64(&v));
    let from = match index {
        // Near the top of the document: from its start.
        Some(n) if n <= REACH => document_start(&area),
        Some(n) => area.param(names::MARKER_FOR_INDEX, &CFNumber::new_i64(n - REACH)).ok(),
        None => None,
    };
    let from = match from {
        Some(m) => m,
        None => {
            // Lines stepped back from the box.
            let mut m = start.clone();
            for _ in 0..LINE_STEPS {
                if b.late() {
                    return Err("budget");
                }
                match area.param(names::PREVIOUS_LINE_START_MARKER, &m) {
                    Ok(p) => m = p,
                    Err(_) => break,
                }
            }
            m
        }
    };
    let units = reader::marker_string(&area, &from, &start).map_err(|_| "string")?;
    Ok(String::from_utf16_lossy(&units))
}

/// The marker at the start of the web area's text.
fn document_start(area: &Element) -> Option<ax::Value> {
    let whole = area.param(names::MARKER_RANGE_FOR_ELEMENT, area.raw().as_ref()).ok()?;
    start_marker(area, &whole).or_else(|| area.attr(names::START_TEXT_MARKER).ok())
}

/// The first marker of a marker range: the parameterized attribute, else the public C function on the range (Chromium does not answer the
/// attribute for a range of its own).
fn start_marker(owner: &Element, range: &ax::Value) -> Option<ax::Value> {
    if let Ok(m) = owner.param(names::START_MARKER_FOR_RANGE, range) {
        return Some(m);
    }
    let r = range.downcast_ref::<objc2_application_services::AXTextMarkerRange>()?;
    // SAFETY: a plain accessor of a live marker range; it returns a retained marker, read as the generic CF type the API passes around.
    unsafe { Some(objc2_core_foundation::CFRetained::cast_unchecked::<objc2_core_foundation::CFType>(r.start_marker())) }
}

// ---- the tree

/// The pieces of text of the elements before `el`, in reading order.
fn by_tree(el: &Element, b: &mut Budget) -> Vec<String> {
    let window = el.element(names::WINDOW).ok().and_then(|w| w.rect(names::FRAME).ok());
    // Nearest first while walking: the nearest elements before the box are what is read, and the walk stops when it has enough.
    let mut rev: Vec<String> = Vec::new();
    let mut cur = el.clone();
    for _ in 0..40 {
        if b.out() || b.enough() {
            break;
        }
        let Ok(parent) = cur.element(names::PARENT) else { break };
        let role = parent.string(names::ROLE).unwrap_or_default();
        if let Ok(kids) = parent.elements(names::CHILDREN)
            && let Some(at) = kids.iter().position(|k| *k == cur)
        {
            for k in kids[..at].iter().rev() {
                if b.out() || b.enough() {
                    break;
                }
                collect_back(k, window, b, &mut rev);
            }
        }
        // The window (or the page) is the end of what is "in the window".
        if role == "AXWindow" || role == "AXWebArea" || role == "AXApplication" {
            break;
        }
        cur = parent;
    }
    rev.reverse();
    rev
}

/// The text of an element and what is below it, last child first, pushed in reverse reading order.
fn collect_back(el: &Element, window: Option<Rect>, b: &mut Budget, out: &mut Vec<String>) {
    if b.out() || b.enough() {
        return;
    }
    b.nodes += 1;
    let Ok(v) = el.multi(&[names::ROLE, names::SUBROLE, names::VALUE, names::TITLE, names::DESCRIPTION, names::FRAME]) else { return };
    let s = |i: usize| v.get(i).and_then(|x| x.as_deref().and_then(ax::as_string)).unwrap_or_default();
    let (role, subrole) = (s(0), s(1));
    let source = logic::source_of(&role, &subrole);
    if source == Source::Skip {
        return;
    }
    let frame = v.get(5).and_then(|x| x.as_deref().and_then(ax::as_rect)).map(ax::rect_of);
    if !logic::on_screen(frame, window) {
        return;
    }
    match source {
        Source::Skip => {}
        Source::Label => {
            let t = [s(2), s(3), s(4)].into_iter().find(|t| !t.trim().is_empty()).unwrap_or_default();
            push(out, b, t);
        }
        Source::Field => push(out, b, s(2)),
        Source::Descend => {
            let Ok(kids) = el.elements(names::CHILDREN) else { return };
            for k in kids.iter().rev() {
                if b.out() || b.enough() {
                    break;
                }
                collect_back(k, window, b, out);
            }
        }
    }
}

fn push(out: &mut Vec<String>, b: &mut Budget, t: String) {
    let t = t.trim();
    if t.is_empty() {
        return;
    }
    // A text box can hold a whole document: only its end counts.
    let chars = t.chars().count();
    let t: String = if chars > 3 * logic::AROUND_CHARS { t.chars().skip(chars - 3 * logic::AROUND_CHARS).collect() } else { t.to_string() };
    b.words += logic::word_count(&t);
    out.push(t);
}
