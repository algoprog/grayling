//! Reading the box with the focus through Accessibility: what it is (`probe`, `classes`), its text and caret (`read_text`), where the caret
//! is on the screen (`caret_rect`), how the text looks (`font_at`) and where spans of it are (`span_rects`).
//!
//! Three ways to the text, in this order, and the one taken is reported by name (never the text):
//!
//! 1. **range**: `AXNumberOfCharacters` and `AXSelectedTextRange` (UTF-16), then `AXStringForRange` for `[caret-2000, caret)` and
//!    `[caret, caret+300)`: cheap, however long the text is;
//! 2. **value**: `AXSelectedTextRange` and the whole `AXValue`, cut at the range (programs without `AXStringForRange`);
//! 3. **markers**: web content that has text markers and no ranges (`AXSelectedTextMarkerRange`, `AXTextMarkerRangeForUnorderedTextMarkers`,
//!    `AXStringForTextMarkerRange`…): the text before and after are those of the marker ranges from the start and to the end of the element.
//!
//! Coordinates are Accessibility's: points, origin at the top left of the main screen (the overlay flips them).

use super::ax::{self, AxError, Element, Value, names};
use super::face;
use super::report::{self, Report};
use crate::logic::{self, Probe, TextMap, Texts};
use grayling_app::system::{App, Font, Rect};
use objc2_app_kit::NSFont;
use objc2_core_foundation::{CFArray, CFAttributedString, CFDictionary, CFNumber, CFRange, CFRetained, CFString, CFType};
use objc2_core_graphics::CGColor;
use std::time::{Duration, Instant};

/// How the text was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Path {
    Range,
    Value,
    Markers,
}

impl Path {
    pub fn name(self) -> &'static str {
        match self {
            Path::Range => "range",
            Path::Value => "value",
            Path::Markers => "markers",
        }
    }
}

/// What is known of the markers of a text read through them (they are opaque CF objects of the program).
pub struct Markers {
    /// The selection as a marker range, and its start and end.
    pub selection: Value,
    pub start: Value,
    pub end: Value,
}

/// The text of a box as the loop sees it, and what is needed to find places in it.
pub struct Text {
    pub texts: Texts,
    pub map: TextMap,
    /// Where the caret (the selection's start) is, in UTF-16 units of the program's text.
    pub caret: usize,
    pub sel_len: usize,
    pub total: Option<usize>,
    pub path: Path,
    pub markers: Option<Markers>,
}

/// Why a text could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fail {
    /// The program did not answer in time.
    Hung(AxError),
    /// No way to the text works.
    Unreadable(AxError),
}

fn hung_or(e: AxError) -> Fail {
    if e.is_hung() { Fail::Hung(e) } else { Fail::Unreadable(e) }
}

// ---- what the element is

/// What the element with the focus is: role, subrole, and whether its value or selection can be set (a text box can be typed in).
pub fn probe(el: &Element) -> Result<Probe, AxError> {
    let v = el.multi(&[names::ROLE, names::SUBROLE, names::EDITABLE, names::AUTOCOMPLETE_VALUE])?;
    let role = v.first().and_then(|x| x.as_deref().and_then(ax::as_string)).unwrap_or_default();
    let subrole = v.get(1).and_then(|x| x.as_deref().and_then(ax::as_string)).unwrap_or_default();
    let editable_attr = v.get(2).and_then(|x| x.as_deref().and_then(ax::as_bool));
    let autocomplete = v.get(3).and_then(|x| x.as_deref().and_then(ax::as_string)).unwrap_or_default();
    let mut p = Probe { role, subrole, editable_attr, autocomplete, ..Probe::default() };
    p.value_settable = el.is_settable(names::VALUE).unwrap_or(false);
    p.range_settable = el.is_settable(names::SELECTED_TEXT_RANGE).unwrap_or(false);
    // Web content: only worth asking when the element is not an ordinary text box.
    let known = matches!(p.role.as_str(), "AXTextField" | "AXTextArea" | "AXComboBox") || p.subrole == "AXSearchField";
    if !known {
        p.marker_range_settable = el.is_settable(names::SELECTED_TEXT_MARKER_RANGE).unwrap_or(false);
        if p.range_settable || p.marker_range_settable {
            p.editable_ancestor = el.element(names::EDITABLE_ANCESTOR).is_ok() || el.element(names::HIGHEST_EDITABLE_ANCESTOR).is_ok();
        }
    }
    Ok(p)
}

/// The class list (`AXDOMClassList`) of the element and of up to three ancestors, stopping at the web area. Empty for native elements.
pub fn classes(el: &Element) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = el.clone();
    for depth in 0..4 {
        match cur.strings(names::DOM_CLASS_LIST) {
            Ok(mut c) => out.append(&mut c),
            // A native element has no class list: nothing above it has one either. Firefox gives none for web boxes, but their `id`, and
            // `grayling/web` gives a box without an `id` one of its own.
            Err(e) if depth == 0 && e.is_absent() => {
                if cur.string(names::DOM_IDENTIFIER).is_ok_and(|id| id.starts_with("grayling-box")) {
                    out.push("grayling-box".to_string());
                }
                return out;
            }
            Err(_) => {}
        }
        if cur.string(names::ROLE).is_ok_and(|r| r == "AXWebArea") {
            break;
        }
        match cur.element(names::PARENT) {
            Ok(p) => cur = p,
            Err(_) => break,
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The title of the window the element is in.
pub fn window_title(el: &Element) -> String {
    el.element(names::WINDOW).and_then(|w| w.string(names::TITLE)).unwrap_or_default()
}

/// The frame of the element, on the screen.
pub fn frame(el: &Element) -> Option<Rect> {
    if let Ok(r) = el.rect(names::FRAME) {
        return (r.w > 0.0 && r.h > 0.0).then_some(r);
    }
    let (pv, sv) = (el.attr(names::POSITION).ok()?, el.attr(names::SIZE).ok()?);
    let (p, s) = (ax::as_point(&pv)?, ax::as_size(&sv)?);
    Some(Rect { x: p.x, y: p.y, w: s.width, h: s.height })
}

// ---- the text

fn offset_in(parent: &[u16], part: &[u16]) -> usize {
    (part.as_ptr() as usize).saturating_sub(parent.as_ptr() as usize) / 2
}

/// Builds a [`Text`] from what was read around the caret: the units before it (ending at it), the selected ones, those after the selection.
#[allow(clippy::too_many_arguments)]
fn assemble(
    caret: usize,
    sel_len: usize,
    total: Option<usize>,
    before: &[u16],
    before_at: usize,
    picked: &[u16],
    after: &[u16],
    after_at: usize,
    path: Path,
    markers: Option<Markers>,
) -> Text {
    let b = logic::trim_before(before);
    let b_at = before_at + offset_in(before, b);
    let a = logic::trim_after(after);
    let a_at = after_at + offset_in(after, a);
    let (p, _) = logic::whole_chars(picked, 0);
    let (texts, map) = TextMap::build((b_at, b), (caret, p), (a_at, a));
    Text { texts, map, caret, sel_len, total, path, markers }
}

/// Reads the text around the caret by the first way that works.
pub fn read_text(el: &Element, multi: &[Option<Value>]) -> Result<Text, Fail> {
    // `multi`: the answers to [SELECTED_TEXT_RANGE, NUMBER_OF_CHARACTERS], from the one call that read the box's state.
    let sel = multi.first().and_then(|v| v.as_deref().and_then(ax::as_range));
    let total = multi.get(1).and_then(|v| v.as_deref().and_then(ax::as_i64)).filter(|n| *n >= 0).map(|n| n as usize);
    let mut last_err = AxError::NO_VALUE;
    if let Some(sel) = sel
        && sel.location >= 0
        && sel.length >= 0
    {
        let (caret, sel_len) = (sel.location as usize, sel.length as usize);
        if total.is_none_or(|t| caret <= t) {
            match read_by_range(el, caret, sel_len, total) {
                Ok(t) => return Ok(t),
                Err(e) if e.is_hung() => return Err(Fail::Hung(e)),
                Err(_) => {}
            }
            match read_by_value(el, caret, sel_len) {
                Ok(t) => return Ok(t),
                Err(e) if e.is_hung() => return Err(Fail::Hung(e)),
                Err(e) => last_err = e,
            }
        }
    }
    match read_by_markers(el) {
        Ok(t) => Ok(t),
        Err(e) if e.is_hung() => Err(Fail::Hung(e)),
        Err(e) => Err(hung_or(if e.is_absent() { last_err } else { e })),
    }
}

fn read_by_range(el: &Element, caret: usize, sel_len: usize, total: Option<usize>) -> Result<Text, AxError> {
    let (bs, bl) = logic::before_window(caret);
    let before = if bl == 0 { Vec::new() } else { el.string_for_range(bs, bl)? };
    // The program must answer with what was asked for, or less; more is a program that ignores the range.
    if before.len() > bl {
        return Err(AxError::FAILURE);
    }
    // Less than asked while the text is known to be long enough: it is not the text before the caret.
    if let Some(t) = total
        && caret <= t
        && before.len() != bl
    {
        return Err(AxError::FAILURE);
    }
    let (ps, pl) = logic::picked_window(caret, sel_len);
    let picked = if pl == 0 { Vec::new() } else { el.string_for_range(ps, pl)? };
    let (as_, al) = logic::after_window(caret + sel_len, total);
    let after = if al == 0 { Vec::new() } else { el.string_for_range(as_, al).unwrap_or_default() };
    if after.len() > al {
        return Err(AxError::FAILURE);
    }
    Ok(assemble(caret, sel_len, total, &before, bs, &picked, &after, as_, Path::Range, None))
}

fn read_by_value(el: &Element, caret: usize, sel_len: usize) -> Result<Text, AxError> {
    let all = el.units(names::VALUE)?;
    // Whole documents are not copied for a caret: a text this long is read by ranges or not at all.
    if all.len() > 4_000_000 || caret > all.len() {
        return Err(AxError::FAILURE);
    }
    let (bs, bl) = logic::before_window(caret);
    let before = &all[bs..bs + bl];
    let sel_end = (caret + sel_len).min(all.len());
    let picked = &all[caret..sel_end.min(caret + logic::PICKED_MAX)];
    let (as_, al) = logic::after_window(sel_end, Some(all.len()));
    let after = &all[as_..as_ + al];
    Ok(assemble(caret, sel_len, Some(all.len()), before, bs, picked, after, as_, Path::Value, None))
}

fn marker_pair(a: &Value, b: &Value) -> CFRetained<CFArray<CFType>> {
    CFArray::from_objects(&[&**a, &**b])
}

pub fn marker_string(el: &Element, a: &Value, b: &Value) -> Result<Vec<u16>, AxError> {
    let pair = marker_pair(a, b);
    let range = el.param(names::MARKER_RANGE_FOR_UNORDERED, pair.as_ref())?;
    let s = el.param(names::STRING_FOR_MARKER_RANGE, &range)?;
    s.downcast_ref::<CFString>().map(ax::units_of).ok_or(AxError::WRONG_TYPE)
}

fn read_by_markers(el: &Element) -> Result<Text, AxError> {
    let selection = el.attr(names::SELECTED_TEXT_MARKER_RANGE)?;
    let start = el.param(names::START_MARKER_FOR_RANGE, &selection)?;
    let end = el.param(names::END_MARKER_FOR_RANGE, &selection)?;
    let whole = el.param(names::MARKER_RANGE_FOR_ELEMENT, el.raw().as_ref())?;
    let first = el.param(names::START_MARKER_FOR_RANGE, &whole)?;
    let last = el.param(names::END_MARKER_FOR_RANGE, &whole)?;
    let before = marker_string(el, &first, &start)?;
    let after = marker_string(el, &end, &last)?;
    let picked = el
        .param(names::STRING_FOR_MARKER_RANGE, &selection)
        .ok()
        .and_then(|s| s.downcast_ref::<CFString>().map(ax::units_of))
        .unwrap_or_default();
    // Where the caret is in the element, when the program says (positions are only used to line things up with each other).
    let caret = el.param(names::INDEX_FOR_MARKER, &start).ok().and_then(|v| ax::as_i64(&v)).map_or(before.len(), |n| n.max(0) as usize);
    let sel_len = picked.len();
    let before_at = caret.saturating_sub(before.len());
    Ok(assemble(
        caret,
        sel_len,
        None,
        &before,
        before_at,
        &picked,
        &after,
        caret + sel_len,
        Path::Markers,
        Some(Markers { selection, start, end }),
    ))
}

// ---- where the caret is

fn first_char_len(s: &str, last: bool) -> Option<(usize, char)> {
    let c = if last { s.chars().next_back()? } else { s.chars().next()? };
    Some((c.len_utf16(), c))
}

/// The caret's rectangle (zero width, at the left edge of the character after it; else at the right edge of the one before; else the
/// insertion point line's frame), and which of those it was. `None` when nothing believable is found.
pub fn caret_rect(el: &Element, t: &Text, bounds: Option<&Rect>) -> (Option<Rect>, &'static str) {
    if t.markers.is_some() {
        return caret_rect_markers(el, t, bounds);
    }
    // What each step found, for the harness when nothing was believable (codes and shapes, never text).
    let mut why = String::new();
    let mut note = |step: &str, r: &Result<Rect, AxError>, ok: Option<bool>| {
        use std::fmt::Write;
        match r {
            Ok(r) => {
                let _ =
                    write!(why, "{step}:[{:.0},{:.0},{:.0},{:.0}]{} ", r.x, r.y, r.w, r.h, if ok == Some(true) { "" } else { " rejected" });
            }
            Err(e) => {
                let _ = write!(why, "{step}:{} ", e.0);
            }
        }
    };
    let caret = t.caret;
    let line_break = |c: char| c == '\n' || c == '\r' || c == '\u{2028}' || c == '\u{2029}';
    // The character after the caret (at the start of the selection, if there is one).
    let next = if t.sel_len == 0 { t.texts.after.chars().next() } else { t.texts.picked.chars().next() };
    if let Some(c) = next
        && !line_break(c)
    {
        let r = el.bounds_for_range(caret, c.len_utf16());
        let ok = r.as_ref().ok().map(|r| logic::caret_ok(&Rect { w: 0.0, ..*r }, bounds));
        note("after", &r, ok);
        if let (Ok(r), Some(true)) = (r, ok) {
            return (Some(Rect { w: 0.0, ..r }), "after");
        }
    }
    if let Some((n, c)) = first_char_len(&t.texts.before, true)
        && !line_break(c)
        && caret >= n
    {
        let r = el.bounds_for_range(caret - n, n);
        let ok = r.as_ref().ok().map(|r| logic::caret_ok(&Rect { x: r.x + r.w, w: 0.0, ..*r }, bounds));
        note("before", &r, ok);
        if let (Ok(r), Some(true)) = (r, ok) {
            return (Some(Rect { x: r.x + r.w, w: 0.0, ..r }), "before");
        }
    }
    // An empty line, or the start of one: the insertion point itself, then the line's frame.
    let r = el.bounds_for_range(caret, 0);
    let ok = r.as_ref().ok().map(|r| logic::caret_ok(&Rect { w: 0.0, ..*r }, bounds));
    note("point", &r, ok);
    if let (Ok(r), Some(true)) = (r, ok) {
        return (Some(Rect { w: 0.0, ..r }), "point");
    }
    match el.int(names::INSERTION_POINT_LINE) {
        Ok(line) => {
            let n = CFNumber::new_i64(line);
            let arg: &CFType = n.as_ref();
            match el.param(names::RANGE_FOR_LINE, arg) {
                Ok(v) => match ax::as_range(&v) {
                    Some(lr) if lr.length >= 0 => {
                        let r = el.bounds_for_range(lr.location.max(0) as usize, lr.length as usize);
                        let ok = r.as_ref().ok().map(|r| logic::caret_ok(&Rect { w: 0.0, ..*r }, bounds));
                        note("line", &r, ok);
                        // The line's frame: the caret stands at its left edge.
                        if let (Ok(r), Some(true)) = (r, ok) {
                            return (Some(Rect { w: 0.0, ..r }), "line");
                        }
                    }
                    _ => why.push_str("line:no-range "),
                },
                Err(e) => {
                    use std::fmt::Write;
                    let _ = write!(why, "rangeforline:{} ", e.0);
                }
            }
        }
        Err(e) => {
            use std::fmt::Write;
            let _ = write!(why, "linenumber:{} ", e.0);
        }
    }
    // Web content whose ranges have no rectangles (Chrome's contenteditable answers a zero rectangle) may have them for text markers.
    if let Some((owner, m)) = fetch_markers(el) {
        let (r, how) = caret_by_markers(&owner, &m, bounds);
        if r.is_some() {
            return (r, how);
        }
        why.push_str("markers:none ");
    } else {
        why.push_str("markers:absent ");
        why.push_str(&markers_probe(el));
    }
    report::emit_with(|| Report::new("caret_none").name("why", why.trim()).rect("bounds", bounds.copied()));
    (None, "none")
}

fn marker_bounds(el: &Element, a: &Value, b: &Value) -> Option<Rect> {
    let pair = marker_pair(a, b);
    let range = el.param(names::MARKER_RANGE_FOR_UNORDERED, pair.as_ref()).ok()?;
    let v = el.param(names::BOUNDS_FOR_MARKER_RANGE, &range).ok()?;
    ax::as_rect(&v).map(ax::rect_of)
}

/// What the element and its ancestors answer about text markers, for the harness when no caret rectangle is found: role and the error code (0:
/// the attribute is there) of `AXSelectedTextMarkerRange`, from the element up.
fn markers_probe(el: &Element) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let mut cur = el.clone();
    for _ in 0..10 {
        let role = cur.string(names::ROLE).unwrap_or_default();
        let sel = cur.attr(names::SELECTED_TEXT_MARKER_RANGE);
        let e = sel.as_ref().err().map_or(0, |e| e.0);
        let start = sel.as_ref().ok().map(|s| cur.param(names::START_MARKER_FOR_RANGE, s).err().map_or(0, |e| e.0));
        let is_range = sel.as_ref().ok().is_some_and(|s| s.downcast_ref::<objc2_application_services::AXTextMarkerRange>().is_some());
        let _ = write!(out, "{role}:{e}/start={start:?}/range_type={is_range} ");
        match cur.element(names::PARENT) {
            Ok(p) => cur = p,
            Err(_) => break,
        }
    }
    out
}

/// The web area (`AXWebArea`) above an element: text markers belong to it in WebKit and Chromium.
pub fn web_area(el: &Element) -> Option<Element> {
    let mut cur = el.clone();
    for _ in 0..12 {
        cur = cur.element(names::PARENT).ok()?;
        if cur.string(names::ROLE).is_ok_and(|r| r == "AXWebArea") {
            return Some(cur);
        }
    }
    None
}

fn markers_of(el: &Element) -> Option<Markers> {
    let selection = el.attr(names::SELECTED_TEXT_MARKER_RANGE).ok()?;
    let by_name = el.param(names::START_MARKER_FOR_RANGE, &selection).ok().zip(el.param(names::END_MARKER_FOR_RANGE, &selection).ok());
    let (start, end) = match by_name {
        Some(p) => p,
        // The public C functions on the marker range (Chromium does not answer the parameterized attributes for them).
        None => {
            let r = selection.downcast_ref::<objc2_application_services::AXTextMarkerRange>()?;
            // SAFETY: plain accessors of a live marker range; each returns a retained marker.
            let (a, z) = unsafe { (r.start_marker(), r.end_marker()) };
            // SAFETY: an `AXTextMarker` is a CF object, read as the generic CF type the API passes around.
            unsafe { (CFRetained::cast_unchecked::<CFType>(a), CFRetained::cast_unchecked::<CFType>(z)) }
        }
    };
    Some(Markers { selection, start, end })
}

/// The selection as markers, and the element that answers for them: the element itself, else its web area.
fn fetch_markers(el: &Element) -> Option<(Element, Markers)> {
    if let Some(m) = markers_of(el) {
        return Some((el.clone(), m));
    }
    let w = web_area(el)?;
    markers_of(&w).map(|m| (w, m))
}

/// The caret by text markers: the character after it (left edge), else the one before (right edge).
fn caret_by_markers(el: &Element, m: &Markers, bounds: Option<&Rect>) -> (Option<Rect>, &'static str) {
    let next = el.param(names::NEXT_MARKER, &m.start).ok();
    if let Some(n) = &next
        && let Some(r) = marker_bounds(el, &m.start, n)
    {
        let r = Rect { w: 0.0, ..r };
        if logic::caret_ok(&r, bounds) {
            return (Some(r), "marker-after");
        }
    }
    let prev = el.param(names::PREVIOUS_MARKER, &m.start).ok();
    if let Some(p) = &prev
        && let Some(r) = marker_bounds(el, p, &m.start)
    {
        let r = Rect { x: r.x + r.w, w: 0.0, ..r };
        if logic::caret_ok(&r, bounds) {
            return (Some(r), "marker-before");
        }
    }
    (None, "none")
}

fn caret_rect_markers(el: &Element, t: &Text, bounds: Option<&Rect>) -> (Option<Rect>, &'static str) {
    match &t.markers {
        Some(m) => caret_by_markers(el, m, bounds),
        None => (None, "none"),
    }
}

// ---- how the text looks

fn dict_get(d: &CFDictionary, key: &str) -> Option<Value> {
    // SAFETY: the dictionary maps CFStrings to CFTypes (attribute names to values).
    let d: &CFDictionary<CFString, CFType> = unsafe { d.cast_unchecked() };
    d.get(&CFString::from_str(key))
}

fn color_of(v: &CFType) -> Option<[u8; 4]> {
    let c = v.downcast_ref::<CGColor>()?;
    let n = CGColor::number_of_components(Some(c));
    let p = CGColor::components(Some(c));
    if p.is_null() || n == 0 || n > 5 {
        return None;
    }
    // SAFETY: `components` points at `n` values that live as long as the colour.
    let comps = unsafe { std::slice::from_raw_parts(p, n) };
    let b = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    match n {
        1 => Some([b(comps[0]), b(comps[0]), b(comps[0]), 255]),
        2 => Some([b(comps[0]), b(comps[0]), b(comps[0]), b(comps[1])]),
        3 => Some([b(comps[0]), b(comps[1]), b(comps[2]), 255]),
        _ => Some([b(comps[0]), b(comps[1]), b(comps[2]), b(comps[3])]),
    }
}

fn flag_of(v: &CFType) -> Option<bool> {
    ax::as_bool(v).or_else(|| ax::as_i64(v).map(|n| n != 0))
}

/// The keys of a dictionary, comma separated (for the harness's report: names of attributes, never their values).
fn keys_of(d: &CFDictionary) -> String {
    // SAFETY: the dictionary maps CFStrings to CFTypes (attribute names to values).
    let d: &CFDictionary<CFString, CFType> = unsafe { d.cast_unchecked() };
    let (keys, _) = d.to_vecs();
    let mut k: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
    k.sort();
    k.join(",")
}

/// The font, its name, size, bold, italic and colour as a program says them in an attributed string's attributes: the `AXFont` dictionary
/// (Cocoa's text: `AXFontName`, `AXFontFamily`, `AXFontSize`; WebKit: those and more; Chromium: `AXFontSize` and `AXFontBold`/`AXFontItalic`), and
/// the foreground colour.
fn font_of_attrs(attrs: &CFDictionary) -> Font {
    let mut font = Font::default();
    if let Some(fd) = dict_get(attrs, names::A_FONT)
        && let Some(fd) = fd.downcast_ref::<CFDictionary>()
    {
        font.family = dict_get(fd, names::A_FONT_NAME)
            .and_then(|v| ax::as_string(&v))
            .or_else(|| dict_get(fd, names::A_FONT_FAMILY).and_then(|v| ax::as_string(&v)));
        font.size = dict_get(fd, names::A_FONT_SIZE).and_then(|v| ax::as_f64(&v)).filter(|s| *s > 1.0 && *s < 500.0);
        font.bold = dict_get(fd, names::A_FONT_BOLD).and_then(|v| flag_of(&v)).unwrap_or(false);
        font.italic = dict_get(fd, names::A_FONT_ITALIC).and_then(|v| flag_of(&v)).unwrap_or(false);
    }
    // (Some programs put the two flags beside the font.)
    font.bold |= dict_get(attrs, names::A_FONT_BOLD).and_then(|v| flag_of(&v)).unwrap_or(false);
    font.italic |= dict_get(attrs, names::A_FONT_ITALIC).and_then(|v| flag_of(&v)).unwrap_or(false);
    font.color = dict_get(attrs, names::A_FOREGROUND).and_then(|v| color_of(&v));
    font
}

fn font_known(font: &Font) -> bool {
    font.family.is_some() || font.size.is_some() || font.color.is_some()
}

/// What `font_at` keeps for a box between two reads: the font of a line is read once a second at most, and the font chosen by width for a
/// line stays until the line has grown or shrunk by 8 characters.
#[derive(Default)]
pub struct FontMemo {
    last: Option<Remembered>,
    picked: Option<Picked>,
}

/// The box and its caret's line (top and height, rounded) a font was read for, when, and the font.
struct Remembered {
    id: u64,
    line: Line,
    at: Instant,
    font: Font,
}

/// The font chosen by the width of a line's text: its name (`None`: the system's font stays) and the page zoom that goes with it.
struct Picked {
    id: u64,
    line: Line,
    chars: usize,
    name: Option<String>,
    zoom: f64,
    /// No font was chosen and there was room for more text: looked at again as the line grows.
    undecided: bool,
}

type Line = (i64, i64);

/// The font and colour of the character after the caret (else the one before), from `AXAttributedStringForRange`; in web content (text markers)
/// of the character before the caret (else after), from `AXAttributedStringForTextMarkerRange`. `None` when the program does not say.
///
/// A program that names no font (Chromium: only a size) gets its text looked at (`finish`): its size is that of the page's CSS pixels without
/// the page's zoom, while its rectangles are in screen points, and its font is found from the width of the text on the caret's line when
/// nothing else says which it is; that is kept for a second. `app` is the program the box is in (the font a name or program leads to:
/// `grayling_app::fonts::candidates`), `title` its window's title (a web app is found by it; only compared), `id` the box, `caret` its caret's
/// rectangle.
pub fn font_at(el: &Element, t: &Text, app: &App, title: &str, id: u64, caret: Option<&Rect>, memo: &mut FontMemo) -> Option<Font> {
    let line: Line = caret.map_or((0, 0), |c| (c.y.round() as i64, c.h.round() as i64));
    if let Some(r) = &memo.last
        && r.id == id
        && r.line == line
        && r.at.elapsed() < Duration::from_secs(1)
    {
        return Some(r.font.clone());
    }
    let began = Instant::now();
    let (font, rect) = read_font(el, t)?;
    if font.family.is_some() && t.markers.is_none() {
        return font_known(&font).then_some(font);
    }
    let (font, settled) = finish(el, t, app, title, id, line, font, rect, memo);
    report::emit_with(|| Report::new("font_cost").num("ms", began.elapsed().as_secs_f64() * 1000.0));
    // (A font not yet settled, for want of text on the line to go by, is looked at again at the next read.)
    memo.last = settled.then(|| Remembered { id, line, at: Instant::now(), font: font.clone() });
    font_known(&font).then_some(font)
}

/// The font the program says for the character next to the caret, and that character's rectangle.
fn read_font(el: &Element, t: &Text) -> Option<(Font, Option<Rect>)> {
    let (v, rect) = match &t.markers {
        Some(m) => {
            let (a, b) = char_markers(el, t, m)?;
            let pair = marker_pair(&a, &b);
            let range = el.param(names::MARKER_RANGE_FOR_UNORDERED, pair.as_ref()).ok()?;
            (el.param(names::ATTRIBUTED_STRING_FOR_MARKER_RANGE, &range).ok()?, marker_bounds(el, &a, &b))
        }
        None => {
            let after = if t.sel_len == 0 { t.texts.after.chars().next() } else { t.texts.picked.chars().next() };
            let (loc, len) = match (after, first_char_len(&t.texts.before, true)) {
                (Some(c), _) if !c.is_control() => (t.caret, c.len_utf16()),
                (_, Some((n, c))) if !c.is_control() && t.caret >= n => (t.caret - n, n),
                _ => return None,
            };
            let r = ax::range_value(CFRange { location: loc as isize, length: len as isize });
            let rect = el.bounds_for_range(loc, len).ok().filter(|r| r.w > 0.0 && r.h > 0.0);
            // (Chrome's contenteditable has rectangles for text markers only.)
            let rect = rect.or_else(|| {
                let (owner, m) = fetch_markers(el)?;
                let (a, b) = char_markers(&owner, t, &m)?;
                marker_bounds(&owner, &a, &b)
            });
            (el.param(names::ATTRIBUTED_STRING_FOR_RANGE, &r).ok()?, rect)
        }
    };
    let s = v.downcast_ref::<CFAttributedString>()?;
    let mut eff = CFRange { location: 0, length: 0 };
    // SAFETY: `eff` is a valid slot; index 0 is inside a string that has at least the one character asked for (checked by the length).
    let attrs = unsafe { if s.length() < 1 { return None } else { s.attributes(0, &mut eff) } }?;
    let font = font_of_attrs(&attrs);
    report::emit_with(|| {
        let f = dict_get(&attrs, names::A_FONT).and_then(|v| v.downcast_ref::<CFDictionary>().map(keys_of)).unwrap_or_default();
        Report::new("font_read")
            .name("path", if t.markers.is_some() { "markers" } else { "range" })
            .name("attrs", &keys_of(&attrs))
            .name("font_keys", &f)
            .name("family", font.family.as_deref().unwrap_or(""))
            .num("size", font.size.unwrap_or(0.0))
            .num("rect_h", rect.map_or(0.0, |r| r.h))
            .flag("bold", font.bold)
            .flag("italic", font.italic)
    });
    Some((font, rect))
}

/// The two markers that bracket the character before the caret (else the one after it), when it is a character that is drawn.
fn char_markers(el: &Element, t: &Text, m: &Markers) -> Option<(Value, Value)> {
    let after = if t.sel_len == 0 { t.texts.after.chars().next() } else { t.texts.picked.chars().next() };
    if t.texts.before.chars().next_back().is_some_and(|c| !c.is_control()) {
        let p = el.param(names::PREVIOUS_MARKER, &m.start).ok()?;
        return Some((p, m.start.clone()));
    }
    if after.is_some_and(|c| !c.is_control()) {
        let n = el.param(names::NEXT_MARKER, &m.start).ok()?;
        return Some((m.start.clone(), n));
    }
    None
}

/// The ascent and descent of a font, in ems.
fn em_metrics(f: &NSFont) -> (f64, f64) {
    let em = f.pointSize().max(1.0);
    (f.ascender() / em, -f.descender() / em)
}

/// A stretch of one line before the caret that was measured: its text (no line break) and the width of its rectangle.
type Piece = (String, f64);

/// The text before the caret in the box (at most 40 characters in all, the caret's line and the lines before it that are in the same box) and
/// the width of each line's own rectangle, in reading order; empty when no line's can be had. By ranges the last characters of each line of the
/// text before the caret, the caret's line shortened until the rectangle is one line high; by markers (web content that has rectangles for
/// those only) the program's own line (`AXLeftLine…`), and the lines before it by the marker before its start, else for the caret's line the
/// characters walked back to. Only a line that is whole and does not end in a space takes the line before it along (its rectangle is that
/// of its letters, so the text measured is as wide as the rectangle).
fn line_pieces(el: &Element, t: &Text, line_h: f64) -> Vec<Piece> {
    let fit = |r: Option<Rect>, text: &str| r.filter(|r| r.h <= line_h * 1.5 && r.w > 0.0 && !text.chars().any(|c| c.is_control()));
    let pieces = logic::line_pieces(&t.texts.before, logic::FIT_CHARS);
    if t.markers.is_none() {
        let out = pieces_by_ranges(el, t, &pieces, &fit);
        if !out.is_empty() {
            return out;
        }
    }
    let fetched;
    let (owner, m) = match &t.markers {
        Some(m) => (el, m),
        None => {
            let Some(f) = fetch_markers(el) else { return Vec::new() };
            fetched = f;
            (&fetched.0, &fetched.1)
        }
    };
    let by_lines = pieces_by_lines(owner, m, &t.texts.before, &fit);
    if !by_lines.is_empty() {
        return by_lines;
    }
    // Walking back costs a call a character: not more than 24.
    let row = pieces.last().map_or("", |p| p.text.as_str());
    let chars: Vec<char> = row.chars().collect();
    let mut n = chars.len().min(24);
    while n >= 8 {
        let text: String = chars[chars.len() - n..].iter().collect();
        let mut at = m.start.clone();
        for _ in 0..n {
            let Ok(prev) = owner.param(names::PREVIOUS_MARKER, &at) else { return Vec::new() };
            at = prev;
        }
        if let Some(r) = fit(marker_bounds(owner, &at, &m.start), &text) {
            return vec![(text, r.w)];
        }
        n /= 2;
    }
    Vec::new()
}

/// The pieces by the characters' rectangles: from the caret's line backwards, while a line is taken whole.
fn pieces_by_ranges(el: &Element, t: &Text, pieces: &[logic::LinePiece], fit: &dyn Fn(Option<Rect>, &str) -> Option<Rect>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for p in pieces.iter().rev() {
        let first = out.is_empty();
        if !first && p.text.ends_with(char::is_whitespace) {
            break;
        }
        let chars: Vec<char> = p.text.chars().collect();
        let mut n = chars.len();
        let found = loop {
            let text: String = chars[chars.len() - n..].iter().collect();
            let units = text.encode_utf16().count();
            let r = if t.caret >= p.end_units + units { el.bounds_for_range(t.caret - p.end_units - units, units).ok() } else { None };
            if let Some(r) = fit(r, &text) {
                break Some((text, r.w, n == chars.len()));
            }
            // Only the caret's line is shortened (a line that wraps is measured by its last words).
            n /= 2;
            if !first || n < 8 {
                break None;
            }
        };
        let Some((text, w, all)) = found else { break };
        out.push((text, w));
        if !(all && p.whole) {
            break;
        }
    }
    out.reverse();
    out
}

/// `n` characters back from the marker `from`.
fn walk_back(el: &Element, from: &Value, n: usize) -> Option<Value> {
    let mut at = from.clone();
    for _ in 0..n {
        at = el.param(names::PREVIOUS_MARKER, &at).ok()?;
    }
    Some(at)
}

/// The pieces by the program's own lines (`AXLeftLine…` of the caret's marker, then of the markers before each line's start). Chrome's text has no line
/// break between the blocks of a contenteditable (`Hi,` and `m` on two lines are `Hi,m`), so a line before the caret's is the box's only when its
/// text ends what is left of the text before the caret, with breaks or none between.
fn pieces_by_lines(owner: &Element, m: &Markers, before: &str, fit: &dyn Fn(Option<Rect>, &str) -> Option<Rect>) -> Vec<Piece> {
    let is_break = |c: char| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
    let line_of = |at: &Value| -> Option<(Value, String, Rect)> {
        let range = owner.param(names::LEFT_LINE_MARKER_RANGE, at).ok()?;
        let v = owner.param(names::STRING_FOR_MARKER_RANGE, &range).ok()?;
        let text = v.downcast_ref::<CFString>().map(|s| s.to_string())?.trim_matches(is_break).to_string();
        let b = owner.param(names::BOUNDS_FOR_MARKER_RANGE, &range).ok()?;
        let r = fit(ax::as_rect(&b).map(ax::rect_of), &text)?;
        Some((range, text, r))
    };
    let Some((_, text, r)) = line_of(&m.start) else { return Vec::new() };
    let mut out: Vec<Piece> = vec![(text.clone(), r.w)];
    let mut chars_in = text.chars().count();
    let Some(mut rest) = before.strip_suffix(text.as_str()) else {
        report::emit_with(|| Report::new("font_lines").name("stopped", "the line is not the end of the text before the caret"));
        return out;
    };
    // Where the line ends that is looked at, and how long it is.
    let (mut end, mut line_len) = (m.start.clone(), chars_in);
    for round in 0..4 {
        rest = rest.trim_end_matches(is_break);
        if rest.is_empty() || chars_in >= logic::FIT_CHARS {
            break;
        }
        // The start of the line (Chrome gives no start marker of a line's range: walked back from its end).
        let Some(mut at) = walk_back(owner, &end, line_len) else {
            report::emit_with(|| Report::new("font_lines").int("round", round).flag("walked", false));
            break;
        };
        // The marker before a line's start is the end of the line before, or of a break between: up to three steps.
        let mut found = None;
        for step in 0..3 {
            let prev = owner.param(names::PREVIOUS_MARKER, &at);
            let Ok(prev) = prev else {
                report::emit_with(|| {
                    Report::new("font_lines")
                        .int("round", round)
                        .int("step", step)
                        .int("prev_error", prev.as_ref().err().map_or(0, |e| e.0 as i64))
                });
                break;
            };
            let seen = line_of(&prev);
            report::emit_with(|| {
                let r = Report::new("font_lines").int("round", round).int("step", step).flag("line", seen.is_some());
                match &seen {
                    Some((_, s, rc)) => r
                        .int("chars", s.chars().count() as i64)
                        .num("w", rc.w)
                        .flag("ends_the_text", rest.ends_with(s.as_str()))
                        .flag("ends_in_space", s.ends_with(char::is_whitespace)),
                    None => r,
                }
            });
            if let Some((_, s, r)) = seen
                && !s.is_empty()
                && rest.ends_with(s.as_str())
                && !s.ends_with(char::is_whitespace)
                && chars_in + s.chars().count() <= logic::FIT_CHARS
            {
                found = Some((prev.clone(), s, r));
                break;
            }
            at = prev;
        }
        let Some((end_of_it, s, r)) = found else { break };
        chars_in += s.chars().count();
        line_len = s.chars().count();
        rest = &rest[..rest.len() - s.len()];
        out.push((s, r.w));
        end = end_of_it;
    }
    out.reverse();
    out
}

/// The font as a program that names none draws it: the page zoom taken from the character's rectangle, and the font itself found by name (the
/// program's, a known web font's, what the program is known to use) or else from the width of the line.
#[allow(clippy::too_many_arguments)]
fn finish(
    el: &Element,
    t: &Text,
    app: &App,
    title: &str,
    id: u64,
    line: Line,
    mut font: Font,
    rect: Option<Rect>,
    memo: &mut FontMemo,
) -> (Font, bool) {
    let (Some(size), Some(rect)) = (font.size, rect) else { return (font, false) };
    let wanted = grayling_app::fonts::candidates(font.family.as_deref(), app, title);
    let mut how = "system";
    let mut resolved = None;
    if let Some(f) = face::resolve(&wanted, size, font.bold, font.italic) {
        let (asc, desc) = em_metrics(&f);
        let z = logic::zoom_for_height(rect.h, asc, desc, size);
        font.size = Some(z.map_or_else(|| logic::zoomed_size(size, rect.h, face::line_height(&f)), |z| size * z));
        resolved = Some(f.fontName().to_string());
        // The family it is, said outright: the overlay draws in it without the window's title or the program's table.
        font.family = f.familyName().map(|n| n.to_string()).or(font.family);
        how = "named";
    } else {
        // No font of the names exists: the width of the text before the caret says which of a few it is.
        let chars = t.texts.before.chars().count();
        let step = match memo.picked.as_ref() {
            Some(p) if p.id == id && p.line == line && p.undecided => logic::FIT_RETRY,
            _ => 8,
        };
        if logic::measure_again(memo.picked.as_ref().map(|p| ((p.id, p.line), p.chars)), (id, line), chars, step) {
            // A line with too little text to go by (a word or two) is looked at again at the next read; so is one whose width could not tell the
            // fonts apart, as it grows.
            let pk = pick_by_width(el, t, &font, size, rect.h);
            // A font chosen for this line stays when a later look cannot tell (the line grew, and its tail is a text that does not tell the fonts apart).
            let kept = memo
                .picked
                .as_ref()
                .filter(|p| p.id == id && p.line == line && p.name.is_some() && pk.found.is_none())
                .map(|p| (p.name.clone(), p.zoom));
            memo.picked = pk.enough.then(|| Picked {
                id,
                line,
                chars,
                undecided: pk.found.is_none() && kept.is_none() && pk.measured < logic::FIT_CHARS,
                name: pk.found.as_ref().map(|p| p.0.clone()).or_else(|| kept.as_ref().and_then(|k| k.0.clone())),
                zoom: pk.found.as_ref().map(|p| p.1).or_else(|| kept.as_ref().map(|k| k.1)).unwrap_or(1.0),
            });
        }
        match memo.picked.as_ref().filter(|p| p.id == id && p.line == line) {
            Some(Picked { name: Some(n), zoom, .. }) => {
                font.family = Some(n.clone());
                font.size = Some(size * zoom);
                resolved = Some(n.clone());
                how = "width";
            }
            _ => {
                let sys = face::system(size, font.bold, font.italic);
                font.size = Some(logic::zoomed_size(size, rect.h, face::line_height(&sys)));
            }
        }
    }
    report::emit_with(|| {
        Report::new("font_chosen")
            .name("how", how)
            .name("candidates", &wanted.join(","))
            .name("resolved", resolved.as_deref().unwrap_or(""))
            .num("size_given", size)
            .num("size_used", font.size.unwrap_or(0.0))
            .num("rect_h", rect.h)
    });
    (font, how == "named" || memo.picked.as_ref().is_some_and(|p| p.id == id && p.line == line && !p.undecided))
}

/// What the width of the text before the caret says: the font (name and zoom) if one is chosen, whether there was text enough to go by, and how many
/// characters were measured.
struct Pick {
    found: Option<(String, f64)>,
    enough: bool,
    measured: usize,
}

/// The font of `face::TRIED` whose width for the text before the caret (the lines of it that `line_pieces` measures), at the zoom its line box says,
/// is the program's (`grayling_app::fonts::choose_by_width`: it must be told from the fonts of other kinds and from the system font by more than the
/// measuring noise), and that zoom.
fn pick_by_width(el: &Element, t: &Text, font: &Font, size: f64, rect_h: f64) -> Pick {
    let pieces = line_pieces(el, t, rect_h);
    if pieces.is_empty() {
        report::emit_with(|| Report::new("font_widths").name("picked", "no line"));
        return Pick { found: None, enough: false, measured: 0 };
    }
    let program_w: f64 = pieces.iter().map(|p| p.1).sum();
    let chars: usize = pieces.iter().map(|p| p.0.chars().count()).sum();
    let zoom_in = |f: &NSFont| {
        let (asc, desc) = em_metrics(f);
        logic::zoom_for_height(rect_h, asc, desc, size).unwrap_or_else(|| rect_h / face::line_height(f))
    };
    let width_in = |f: &NSFont| pieces.iter().map(|p| face::text_width(f, &p.0)).sum::<f64>() * zoom_in(f);
    let system_w = width_in(&face::system(size, font.bold, font.italic));
    let others: Vec<(&str, f64)> = face::TRIED
        .iter()
        .filter_map(|n| {
            let f = face::resolve(&[n.to_string()], size, font.bold, font.italic)?;
            Some((*n, width_in(&f)))
        })
        .collect();
    let name =
        grayling_app::fonts::choose_by_width(program_w, chars, pieces.len(), 0.0, grayling_app::fonts::NOISE_PX_MAC, system_w, &others);
    report::emit_with(|| {
        let all: Vec<String> = others.iter().map(|(n, w)| format!("{n}={w:.1}")).collect();
        Report::new("font_widths")
            .num("program_w", program_w)
            .num("system_w", system_w)
            .num("noise", grayling_app::fonts::fit_noise(pieces.len(), program_w, grayling_app::fonts::NOISE_PX_MAC))
            .int("chars", chars as i64)
            .int("lines", pieces.len() as i64)
            .name("others", &all.join(","))
            .name("picked", name.unwrap_or(""))
    });
    let found = name.and_then(|name| {
        let f = face::resolve(&[name.to_string()], size, font.bold, font.italic)?;
        Some((name.to_string(), zoom_in(&f)))
    });
    Pick { found, enough: chars >= grayling_app::fonts::FIT_MIN_CHARS, measured: chars }
}

// ---- spans

/// The rectangles of spans of the loop's text (`start..end` bytes of `before + picked + after`): of the first line of each (a word that wraps
/// has two lines; only the first is given). `None` for a span that has no believable rectangle.
pub fn span_rects(el: &Element, t: &Text, spans: &[(usize, usize)], bounds: Option<&Rect>, line_h: f64) -> Vec<Option<Rect>> {
    spans
        .iter()
        .map(|&(a, z)| {
            let (ua, uz) = t.map.units(a, z)?;
            if uz <= ua {
                return None;
            }
            let r = if t.markers.is_some() { marker_span(el, t, a, z)? } else { el.bounds_for_range(ua, uz - ua).ok()? };
            let r = logic::first_line(r, line_h);
            let ok = r.w > 0.0 && logic::caret_ok(&Rect { w: 0.0, ..r }, bounds);
            ok.then_some(r)
        })
        .collect()
}

/// A span in the marker path: walked from the caret marker by characters (only spans that end at or before the caret, and not far).
fn marker_span(el: &Element, t: &Text, a: usize, z: usize) -> Option<Rect> {
    let m = t.markers.as_ref()?;
    let before = t.map.before_bytes();
    if z > before {
        return None;
    }
    let chars_to_end = t.texts.before[z..].chars().count();
    let chars_to_start = t.texts.before[a..].chars().count();
    if chars_to_start > 80 {
        return None;
    }
    let mut at_end = m.start.clone();
    for _ in 0..chars_to_end {
        at_end = el.param(names::PREVIOUS_MARKER, &at_end).ok()?;
    }
    let mut at_start = at_end.clone();
    for _ in 0..(chars_to_start - chars_to_end) {
        at_start = el.param(names::PREVIOUS_MARKER, &at_start).ok()?;
    }
    marker_bounds(el, &at_start, &at_end)
}

/// Sets the selection to `[start, end)` (UTF-16 units) and checks that it took. Chrome applies it after a round trip to the page's process, so
/// the readback is waited for (up to ~150 ms) before it is called a failure.
pub fn select(el: &Element, start: usize, end: usize) -> Result<(), AxError> {
    el.set_range(names::SELECTED_TEXT_RANGE, CFRange { location: start as isize, length: (end - start) as isize })?;
    let t = std::time::Instant::now();
    loop {
        let now = el.range(names::SELECTED_TEXT_RANGE)?;
        if now.location == start as isize && now.length == (end - start) as isize {
            return Ok(());
        }
        if t.elapsed() > std::time::Duration::from_millis(150) {
            return Err(AxError::FAILURE);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
