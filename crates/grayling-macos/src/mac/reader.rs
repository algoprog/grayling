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
use super::report::{self, Report};
use crate::logic::{self, Probe, TextMap, Texts};
use grayling_app::system::{Font, Rect};
use objc2_core_foundation::{CFArray, CFAttributedString, CFDictionary, CFNumber, CFRange, CFRetained, CFString, CFType};
use objc2_core_graphics::CGColor;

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

fn marker_string(el: &Element, a: &Value, b: &Value) -> Result<Vec<u16>, AxError> {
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
fn web_area(el: &Element) -> Option<Element> {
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

/// The font and colour of the character after the caret (else the one before), from `AXAttributedStringForRange`; `None` when the program
/// does not say (web content mostly).
pub fn font_at(el: &Element, t: &Text) -> Option<Font> {
    if t.markers.is_some() {
        return None;
    }
    let after = if t.sel_len == 0 { t.texts.after.chars().next() } else { t.texts.picked.chars().next() };
    let (loc, len) = match (after, first_char_len(&t.texts.before, true)) {
        (Some(c), _) if !c.is_control() => (t.caret, c.len_utf16()),
        (_, Some((n, c))) if !c.is_control() && t.caret >= n => (t.caret - n, n),
        _ => return None,
    };
    let r = ax::range_value(CFRange { location: loc as isize, length: len as isize });
    let v = el.param(names::ATTRIBUTED_STRING_FOR_RANGE, &r).ok()?;
    let s = v.downcast_ref::<CFAttributedString>()?;
    let mut eff = CFRange { location: 0, length: 0 };
    // SAFETY: `eff` is a valid slot; index 0 is inside a string that has at least the one character asked for (checked by the length).
    let attrs = unsafe { if s.length() < 1 { return None } else { s.attributes(0, &mut eff) } }?;
    let mut font = Font::default();
    if let Some(fd) = dict_get(&attrs, names::A_FONT)
        && let Some(fd) = fd.downcast_ref::<CFDictionary>()
    {
        font.family = dict_get(fd, names::A_FONT_NAME)
            .and_then(|v| ax::as_string(&v))
            .or_else(|| dict_get(fd, names::A_FONT_FAMILY).and_then(|v| ax::as_string(&v)));
        font.size = dict_get(fd, names::A_FONT_SIZE).and_then(|v| ax::as_f64(&v)).filter(|s| *s > 1.0 && *s < 500.0);
    }
    font.color = dict_get(&attrs, names::A_FOREGROUND).and_then(|v| color_of(&v));
    (font.family.is_some() || font.size.is_some() || font.color.is_some()).then_some(font)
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
