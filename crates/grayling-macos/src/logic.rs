//! The parts of the macOS system that are plain arithmetic and rules, with no Apple API in them, so that they compile and are tested on every
//! system: UTF-16 ranges that never cut a surrogate pair, the map from the text the loop sees back to positions in the program's text,
//! which letters are dropped, the plan of a replacement, the pieces typed, the sanity of a caret rectangle, the coordinates of the screen,
//! what makes a text box, and which programs get Accessibility switched on.
//!
//! Everything here is about *positions and kinds*. Text passes through it, but nothing in this module logs or formats a text.

use grayling_app::system::Rect;
use unicode_segmentation::UnicodeSegmentation;

/// The most characters before the caret that are read (docs/desktop.md: `BoxState::before`).
pub const BEFORE_MAX: usize = 2_000;
/// The most characters after the caret (or the selection) that are read.
pub const AFTER_MAX: usize = 300;
/// The most of a selection that is read (the loop looks at its first 200 characters only).
pub const PICKED_MAX: usize = 400;
/// The longest piece typed with one key event, in UTF-16 units.
pub const CHUNK_UNITS: usize = 20;
/// A caret rectangle is as high as this, at least and at most (points).
pub const CARET_HEIGHT: (f64, f64) = (6.0, 200.0);
/// The tag on every key event this program posts (`kCGEventSourceUserData`): "GRAY".
pub const EVENT_TAG: i64 = 0x4752_4159;

// ---------------------------------------------------------------------------------------------------------------------------------
// UTF-16

pub fn is_high(u: u16) -> bool {
    (0xD800..0xDC00).contains(&u)
}

pub fn is_low(u: u16) -> bool {
    (0xDC00..0xE000).contains(&u)
}

/// The number of UTF-16 units of `s`.
pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Cuts `chars` to a window that holds whole characters: a pair of surrogates is never cut in two. `units` is the text read for the
/// window `[start, end)` of the program's text; the first `skip` units are dropped when the window was read with a margin, then a low
/// surrogate left at the beginning, and a high surrogate left at the end, are dropped. Returns the units kept and how many were dropped
/// from the beginning.
pub fn whole_chars(units: &[u16], keep_from_start: usize) -> (&[u16], usize) {
    let mut a = keep_from_start.min(units.len());
    let mut b = units.len();
    if a < b && is_low(units[a]) {
        a += 1;
    }
    if b > a && is_high(units[b - 1]) {
        b -= 1;
    }
    (&units[a..b], a)
}

/// The window of the text before the caret to ask the program for: `(location, length)`. One unit more than [`BEFORE_MAX`] is asked, so
/// that a pair of surrogates at the edge can be seen and dropped.
pub fn before_window(caret: usize) -> (usize, usize) {
    let start = caret.saturating_sub(BEFORE_MAX + 1);
    (start, caret - start)
}

/// The window after the selection's end: one unit more than [`AFTER_MAX`]; clamped to `total` when the program says how long its text is.
pub fn after_window(end: usize, total: Option<usize>) -> (usize, usize) {
    let mut len = AFTER_MAX + 1;
    if let Some(t) = total {
        len = len.min(t.saturating_sub(end));
    }
    (end, len)
}

/// The window of the selection to read (at most [`PICKED_MAX`] units).
pub fn picked_window(caret: usize, sel_len: usize) -> (usize, usize) {
    (caret, sel_len.min(PICKED_MAX))
}

/// The last [`BEFORE_MAX`] characters of `units` (whole characters), as the units to keep.
pub fn trim_before(units: &[u16]) -> &[u16] {
    // The window was asked with one unit too many: drop what exceeds BEFORE_MAX characters from the front.
    let mut chars = 0usize;
    let mut i = units.len();
    while i > 0 && chars < BEFORE_MAX {
        i -= 1;
        if is_low(units[i]) && i > 0 && is_high(units[i - 1]) {
            i -= 1;
        }
        chars += 1;
    }
    whole_chars(&units[i..], 0).0
}

/// The first [`AFTER_MAX`] characters of `units`.
pub fn trim_after(units: &[u16]) -> &[u16] {
    let mut chars = 0usize;
    let mut i = 0usize;
    while i < units.len() && chars < AFTER_MAX {
        if is_high(units[i]) && i + 1 < units.len() && is_low(units[i + 1]) {
            i += 1;
        }
        i += 1;
        chars += 1;
    }
    whole_chars(&units[..i], 0).0
}

// ---------------------------------------------------------------------------------------------------------------------------------
// What the loop sees of a text, and the way back

/// Letters that are not part of what a person typed: the object replacement character (an image or another attachment in the text) is a
/// space to the loop; the zero-width space, word joiner and byte-order mark (web boxes put them in empty lines) are left out. The
/// zero-width joiner and non-joiner stay: they belong to emoji and to several scripts.
pub fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}' | '\u{2060}' | '\u{FEFF}')
}

pub fn is_attachment(c: char) -> bool {
    c == '\u{FFFC}'
}

/// One character the loop sees, and where it stands in the program's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Entry {
    /// Byte offset in the loop's text (`before + picked + after`).
    byte: usize,
    /// UTF-16 position in the program's text, and the units it takes there.
    unit: usize,
    len: usize,
}

/// The loop's `before`, `picked` and `after` of a box, and the way back from byte offsets in their concatenation to UTF-16 positions in
/// the program's text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextMap {
    entries: Vec<Entry>,
    /// Bytes of the loop's text in all.
    bytes: usize,
    /// Bytes of `before` (where `picked` begins).
    before_bytes: usize,
    picked_bytes: usize,
    /// Where the program's text ends, as far as it was read: position after the last character read.
    end_unit: usize,
    /// The program's text before the caret as read (raw units, with `before_origin` the position of the first).
    raw_before: Vec<u16>,
    before_origin: usize,
    /// Whether anything dropped or changed was in what was read: a replacement then does not trust the map for Backspaces.
    pub altered: bool,
}

/// What a box holds, as the loop sees it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Texts {
    pub before: String,
    pub picked: String,
    pub after: String,
}

impl TextMap {
    /// Builds the loop's texts and the map from the three stretches read: each is `(position of its first unit, its units)`.
    pub fn build(before: (usize, &[u16]), picked: (usize, &[u16]), after: (usize, &[u16])) -> (Texts, TextMap) {
        let mut map = TextMap { before_origin: before.0, raw_before: before.1.to_vec(), ..TextMap::default() };
        let mut out = Texts::default();
        let mut bytes = 0usize;
        for (k, (origin, units)) in [before, picked, after].into_iter().enumerate() {
            let target = match k {
                0 => &mut out.before,
                1 => &mut out.picked,
                _ => &mut out.after,
            };
            let mut at = origin;
            for r in char::decode_utf16(units.iter().copied()) {
                let (c, n) = match r {
                    Ok(c) => (c, c.len_utf16()),
                    Err(_) => {
                        // A lone surrogate: nothing to show.
                        map.altered = true;
                        at += 1;
                        continue;
                    }
                };
                if is_invisible(c) {
                    map.altered = true;
                    at += n;
                    continue;
                }
                let c2 = if is_attachment(c) {
                    map.altered = true;
                    ' '
                } else {
                    c
                };
                map.entries.push(Entry { byte: bytes, unit: at, len: n });
                target.push(c2);
                bytes += c2.len_utf8();
                at += n;
            }
            match k {
                0 => map.before_bytes = bytes,
                1 => map.picked_bytes = bytes - map.before_bytes,
                _ => {}
            }
            map.end_unit = at;
        }
        map.bytes = bytes;
        (out, map)
    }

    /// The UTF-16 position of the byte offset `b` in the loop's text (`None` when it is not on a character).
    fn unit_at(&self, b: usize) -> Option<usize> {
        if b == self.bytes {
            return Some(self.end_unit);
        }
        self.entries.binary_search_by(|e| e.byte.cmp(&b)).ok().map(|i| self.entries[i].unit)
    }

    /// The stretch `start..end` of the loop's text (bytes) as UTF-16 positions in the program's text.
    pub fn units(&self, start: usize, end: usize) -> Option<(usize, usize)> {
        if start > end || end > self.bytes {
            return None;
        }
        let a = self.unit_at(start)?;
        let z = self.unit_at(end)?;
        Some((a, z))
    }

    /// Where the caret (or the selection) begins: the position after `before`.
    pub fn caret(&self) -> usize {
        self.unit_at(self.before_bytes).unwrap_or(self.end_unit)
    }

    pub fn before_bytes(&self) -> usize {
        self.before_bytes
    }

    pub fn picked_bytes(&self) -> usize {
        self.picked_bytes
    }

    pub fn total_bytes(&self) -> usize {
        self.bytes
    }

    /// The raw units of the program's text between two positions, when both lie in what was read before the caret.
    pub fn raw_before(&self, from: usize, to: usize) -> Option<&[u16]> {
        if from < self.before_origin || to < from {
            return None;
        }
        let (a, z) = (from - self.before_origin, to - self.before_origin);
        self.raw_before.get(a..z)
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Replacing

/// How a word is put in place of a stretch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplacePlan {
    /// Select the stretch `[start, end)` (UTF-16, program's text), type the word, put the caret where it was in relation to the text after.
    Select { start: usize, end: usize },
    /// Backspace `count` times, then type `word + tail` (the characters after the stretch up to the caret, typed again).
    Backspace { count: usize, tail: String },
}

/// The most characters between the end of the stretch and the caret that the Backspace way retypes.
pub const BACKSPACE_TAIL_MAX: usize = 8;

/// What to do to put `word` over `start..end` (bytes in the loop's text) when the caret (a collapsed selection) is where `map` says.
/// `can_select`: whether the program lets the selection be set. `None`: it cannot be done.
pub fn plan_replace(map: &TextMap, start: usize, end: usize, can_select: bool) -> Option<ReplacePlan> {
    let (s, e) = map.units(start, end)?;
    if can_select {
        return Some(ReplacePlan::Select { start: s, end: e });
    }
    // Backspaces: only a stretch that is in `before` and ends at the caret or a few characters before it; no selection.
    if map.picked_bytes() != 0 || end > map.before_bytes() {
        return None;
    }
    let caret = map.caret();
    let raw_stretch = map.raw_before(s, caret)?;
    // The characters after the stretch (raw) may hold nothing that cannot be typed again.
    let raw_tail = map.raw_before(e, caret)?;
    if raw_tail.iter().any(|&u| u == 0xFFFC || u == 0xFFFD) {
        return None;
    }
    let tail = String::from_utf16(raw_tail).ok()?;
    if tail.chars().count() > BACKSPACE_TAIL_MAX || tail.chars().any(|c| is_invisible(c) || c.is_control()) {
        return None;
    }
    let stretch = String::from_utf16(raw_stretch).ok()?;
    let count = stretch.graphemes(true).count();
    if count == 0 {
        return None;
    }
    Some(ReplacePlan::Backspace { count, tail })
}

/// Where the caret should be after a word of `word_units` took the place of `[start, end)` while the caret was at `caret`: the same
/// place in relation to the text after the stretch; a caret inside the stretch goes to the end of the word.
pub fn caret_after_replace(caret: usize, start: usize, end: usize, word_units: usize) -> usize {
    if caret >= end {
        caret - (end - start) + word_units
    } else if caret > start {
        start + word_units
    } else {
        caret
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Typing

/// `text` in pieces of at most [`CHUNK_UNITS`] UTF-16 units, never cutting a surrogate pair.
pub fn chunks(text: &str) -> Vec<Vec<u16>> {
    let mut out: Vec<Vec<u16>> = Vec::new();
    let mut cur: Vec<u16> = Vec::new();
    let mut buf = [0u16; 2];
    for c in text.chars() {
        let u = c.encode_utf16(&mut buf);
        if cur.len() + u.len() > CHUNK_UNITS {
            out.push(std::mem::take(&mut cur));
        }
        cur.extend_from_slice(u);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The virtual key codes of the keys the app holds or types (ANSI layout; these are positions, not letters).
pub mod keycode {
    pub const TAB: u16 = 48;
    pub const SPACE: u16 = 49;
    pub const DELETE: u16 = 51;
    pub const ESCAPE: u16 = 53;
    pub const RIGHT: u16 = 124;
    /// A key to carry a typed string (any key will do: the string is what is typed).
    pub const CARRIER: u16 = 0;
}

/// Carbon's modifier masks for `RegisterEventHotKey`.
pub mod carbon {
    pub const CMD_KEY: u32 = 1 << 8;
    pub const SHIFT_KEY: u32 = 1 << 9;
    pub const OPTION_KEY: u32 = 1 << 11;
    pub const CONTROL_KEY: u32 = 1 << 12;
}

/// The hotkey id of the shortcut of Improve (the ids 1 to 4 are the keys).
pub const IMPROVE_HOTKEY_ID: u32 = 5;

/// The virtual key code of a chord's key (ANSI positions, as the codes of `keycode`): a letter, a digit, F1 to F12, Space.
pub fn chord_keycode(key: &str) -> Option<u16> {
    const LETTERS: [(char, u16); 26] = [
        ('a', 0),
        ('b', 11),
        ('c', 8),
        ('d', 2),
        ('e', 14),
        ('f', 3),
        ('g', 5),
        ('h', 4),
        ('i', 34),
        ('j', 38),
        ('k', 40),
        ('l', 37),
        ('m', 46),
        ('n', 45),
        ('o', 31),
        ('p', 35),
        ('q', 12),
        ('r', 15),
        ('s', 1),
        ('t', 17),
        ('u', 32),
        ('v', 9),
        ('w', 13),
        ('x', 7),
        ('y', 16),
        ('z', 6),
    ];
    const DIGITS: [u16; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];
    const FUNCTION: [u16; 12] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111];
    if key == "space" {
        return Some(keycode::SPACE);
    }
    let mut cs = key.chars();
    match (cs.next(), cs.next()) {
        (Some(c), None) if c.is_ascii_digit() => DIGITS.get(c as usize - '0' as usize).copied(),
        (Some(c), None) => LETTERS.iter().find(|(l, _)| *l == c).map(|(_, k)| *k),
        _ => key.strip_prefix('f').and_then(|n| n.parse::<usize>().ok()).filter(|n| (1..=12).contains(n)).map(|n| FUNCTION[n - 1]),
    }
}

/// The key code and the Carbon modifiers of the shortcut of Improve (Command is the meta key).
pub fn chord_hotkey(c: &grayling_app::chord::Chord) -> Option<(u16, u32)> {
    let code = chord_keycode(&c.key)?;
    let mods = [(c.meta, carbon::CMD_KEY), (c.shift, carbon::SHIFT_KEY), (c.alt, carbon::OPTION_KEY), (c.ctrl, carbon::CONTROL_KEY)]
        .iter()
        .filter(|(on, _)| *on)
        .fold(0, |a, (_, m)| a | m);
    Some((code, mods))
}

/// The key code and the Carbon modifiers of a hotkey.
pub fn hotkey_of(k: grayling_app::system::Key) -> (u16, u32) {
    use grayling_app::system::Key;
    match k {
        Key::Tab => (keycode::TAB, 0),
        Key::Right => (keycode::RIGHT, 0),
        Key::Escape => (keycode::ESCAPE, 0),
        Key::CtrlSpace => (keycode::SPACE, carbon::CONTROL_KEY),
    }
}

/// The id a hotkey is registered with, and back.
pub fn hotkey_id(k: grayling_app::system::Key) -> u32 {
    use grayling_app::system::Key;
    match k {
        Key::Tab => 1,
        Key::Right => 2,
        Key::Escape => 3,
        Key::CtrlSpace => 4,
    }
}

pub fn key_of_hotkey_id(id: u32) -> Option<grayling_app::system::Key> {
    use grayling_app::system::Key;
    match id {
        1 => Some(Key::Tab),
        2 => Some(Key::Right),
        3 => Some(Key::Escape),
        4 => Some(Key::CtrlSpace),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Rectangles and screens

/// Whether a rectangle the program gave for the caret is believable: not empty, a line high, and inside the box (a few points of slack).
pub fn caret_ok(r: &Rect, bounds: Option<&Rect>) -> bool {
    if !(r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite()) {
        return false;
    }
    if r.h < CARET_HEIGHT.0 || r.h > CARET_HEIGHT.1 || r.w < 0.0 {
        return false;
    }
    if r.x == 0.0 && r.y == 0.0 {
        return false;
    }
    match bounds {
        Some(b) => {
            let slack = 4.0;
            r.x >= b.x - slack && r.x <= b.x + b.w + slack && r.y >= b.y - slack && r.y + r.h <= b.y + b.h + slack
        }
        None => true,
    }
}

/// A rectangle from the screen's top-left origin (Accessibility) to AppKit's bottom-left one: `primary_height` is the height of the main
/// screen, which has its origin at (0, 0) in both.
pub fn to_appkit(r: Rect, primary_height: f64) -> Rect {
    Rect { x: r.x, y: primary_height - (r.y + r.h), w: r.w, h: r.h }
}

/// The rectangle of the first line of a rectangle that may span lines (a word that wraps): a caller that has only the whole is told the
/// bounds of the character it asked for; this is for rectangles of a word, whose first line is as high as `line_h`.
pub fn first_line(r: Rect, line_h: f64) -> Rect {
    if line_h > 0.0 && r.h > line_h * 1.5 { Rect { h: line_h, ..r } } else { r }
}

/// The least strength the grey text is drawn at with Increase contrast on (docs/accessibility.md): 0.85 of the text's own.
pub const CONTRAST_MIN_OPACITY: f64 = 0.85;

/// The strength the grey text is drawn at: the person's setting, and with Increase contrast on no less than [`CONTRAST_MIN_OPACITY`]
/// (the next word too, which is otherwise dimmer).
pub fn grey_strength(opacity: f64, increase_contrast: bool) -> f64 {
    if increase_contrast { opacity.max(CONTRAST_MIN_OPACITY) } else { opacity }
}

/// Where the grey text goes, and how wide it may be: left edge `x` (AX coordinates), the width it is cut to. `text_w`: the text's width.
/// LTR: from the caret to the box's right edge; RTL: from the box's left edge to the caret.
pub fn grey_span(caret_x: f64, bounds: Option<&Rect>, text_w: f64, rtl: bool) -> (f64, f64) {
    if rtl {
        let left = bounds.map_or(caret_x - text_w, |b| b.x);
        let w = (caret_x - left).clamp(0.0, text_w);
        (caret_x - w, w)
    } else {
        let right = bounds.map_or(caret_x + text_w, |b| b.x + b.w);
        let w = (right - caret_x).clamp(0.0, text_w);
        (caret_x, w)
    }
}

/// The top of a text line of height `line_h` (ascent `ascent`) whose baseline is the baseline of the caret's line: the caret rectangle
/// is the line of the program's font, and the baseline is taken at the same share of its height as our font has (the best that can be
/// said without the program's metrics).
pub fn grey_top(caret: &Rect, ascent: f64, line_h: f64) -> f64 {
    let share = if line_h > 0.0 { ascent / line_h } else { 0.8 };
    let baseline = caret.y + caret.h * share;
    baseline - ascent
}

/// The zoom levels of a browser page (Chromium's: each step is 1.1 to 1.25 times the one before).
pub const ZOOM_STOPS: &[f64] = &[0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];

/// The page zoom at which a font whose line has `ascent` and `descent` at `size` has a character rectangle `rect_h` high, as Chromium makes it
/// (the ascent and the descent each rounded to whole points at the size on the screen); `None` when no zoom level does within half a point.
pub fn zoom_for_height(rect_h: f64, ascent: f64, descent: f64, size: f64) -> Option<f64> {
    if [rect_h, ascent, descent, size].iter().any(|v| v.is_nan() || *v <= 0.0) {
        return None;
    }
    let at = |z: f64| (ascent * size * z).round() + (descent * size * z).round();
    let want = rect_h / ((ascent + descent) * size);
    ZOOM_STOPS
        .iter()
        .map(|&z| (z, (at(z) - rect_h).abs()))
        .filter(|(_, d)| *d <= 0.5)
        .min_by(|a, b| (a.0 - want).abs().partial_cmp(&(b.0 - want).abs()).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(z, _)| z)
}

/// The size to draw at when a program's text is bigger or smaller on the screen than the size it names (Chromium names the page's size in
/// CSS pixels, without the page's zoom, while its rectangles are in screen points). `size` is what the program names, `rect_h` the height of
/// a character's rectangle (the line box of the font, ascent plus descent, at the size drawn) and `line_h` the same height in the font we
/// draw with at `size`. Within 4% of each other the size stands; otherwise it is scaled by their ratio, between 0.5 and 3 times, and the
/// ratio is taken for the page zoom level that is within 3.5% of it (a program rounds its line boxes, and our font is not always its font).
pub fn zoomed_size(size: f64, rect_h: f64, line_h: f64) -> f64 {
    if size.is_nan() || size <= 0.0 || rect_h.is_nan() || rect_h <= 0.0 || line_h.is_nan() || line_h <= 0.0 {
        return size;
    }
    let ratio = rect_h / line_h;
    if (ratio - 1.0).abs() <= 0.04 {
        return size;
    }
    let snapped = ZOOM_STOPS.iter().copied().find(|z| (ratio / z - 1.0).abs() <= 0.035).unwrap_or(ratio);
    size * snapped.clamp(0.5, 3.0)
}

/// A font by width is looked at again when the text has grown by this many characters while none is chosen yet (the width could not tell the fonts
/// apart), else by 8.
pub const FIT_RETRY: usize = 3;

/// Whether the font of a line is chosen again: a line not seen before, one that has grown by `step` characters or more (`FIT_RETRY` while no font is
/// chosen and there is room for more text, else 8) or shrunk by 8 or more since it was chosen. `seen` is the line (as the caller identifies it) and its
/// length when it was last measured.
pub fn measure_again<L: PartialEq>(seen: Option<(L, usize)>, line: L, chars: usize, step: usize) -> bool {
    match seen {
        Some((l, n)) if l == line => chars >= n + step || chars + 8 <= n,
        _ => true,
    }
}

/// The most characters of the text before the caret that the width of a line is measured for (across the lines).
pub const FIT_CHARS: usize = 40;

/// A stretch of one line of the text before the caret, for measuring a font by its width.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinePiece {
    /// Its characters, with no line break.
    pub text: String,
    /// The UTF-16 units from its end to the caret (the line breaks between are counted).
    pub end_units: usize,
    /// Whether it starts where its line starts (a stretch cut by the character limit does not, and nothing comes before it then).
    pub whole: bool,
}

fn is_break(c: char) -> bool {
    c == '\n' || c == '\r' || c == '\u{2028}' || c == '\u{2029}'
}

/// The stretches of the lines at the end of `before` (the text before the caret), in reading order and not more than `max` characters in
/// all, the caret's line last: a line is taken whole while the characters allow it, then its last characters; empty lines give none.
pub fn line_pieces(before: &str, max: usize) -> Vec<LinePiece> {
    let chars: Vec<char> = before.chars().collect();
    let mut out = Vec::new();
    let (mut end, mut left) = (chars.len(), max);
    loop {
        let start = chars[..end].iter().rposition(|c| is_break(*c)).map_or(0, |i| i + 1);
        let len = end - start;
        let take = len.min(left);
        if take > 0 {
            let from = end - take;
            out.push(LinePiece {
                text: chars[from..end].iter().collect(),
                end_units: chars[end..].iter().map(|c| c.len_utf16()).sum(),
                whole: take == len,
            });
            left -= take;
            if take < len || left == 0 {
                break;
            }
        }
        if start == 0 {
            break;
        }
        end = start - 1;
    }
    out.reverse();
    out
}

/// The letters of the word being typed: the end of `before` back to the last character that is not part of a word (at most 40).
pub fn typed_tail(before: &str) -> String {
    let tail: Vec<char> =
        before.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '\'' || *c == '’' || *c == '-').take(40).collect();
    tail.into_iter().rev().collect()
}

/// Whether the text ends in a right-to-left script (the last letter says).
pub fn is_rtl(text: &str) -> bool {
    // The last letter says: a text that ends in Hebrew or Arabic letters runs right to left at its end.
    text.chars()
        .rev()
        .find(|c| c.is_alphabetic())
        .is_some_and(|c| matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// What is a text box

/// What was found out about the element with the focus (attribute names as the Accessibility API has them).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Probe {
    pub role: String,
    pub subrole: String,
    pub value_settable: bool,
    pub range_settable: bool,
    pub marker_range_settable: bool,
    /// An ancestor (or the element) is an editable part of a web page.
    pub editable_ancestor: bool,
    /// The element says it is editable (`AXEditable`).
    pub editable_attr: Option<bool>,
    /// `AXAutocompleteValue` of a web box (`aria-autocomplete`: "none", "inline", "list", "both"), "" when the program does not say.
    pub autocomplete: String,
}

/// Whether the box completes inline by itself (`aria-autocomplete` "inline" or "both"): the page shows its own grey words, and Grayling's would be a second
/// set on top of them.
pub fn own_suggestions(p: &Probe) -> bool {
    matches!(p.autocomplete.to_ascii_lowercase().as_str(), "inline" | "both")
}

/// What a keyboard input source is (Text Input Sources' `kTISType…`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// A plain layout (US, Greek, Cyrillic, US International with its dead keys…): keys make characters, nothing is composed.
    Layout,
    /// One mode of an input method (Japanese Hiragana, Pinyin, Korean…).
    Mode,
    /// An input method (without modes, or whose modes are enabled).
    Method,
    /// Anything else (the character palette, a handwriting source…) or unknown.
    Other,
}

impl SourceKind {
    pub fn name(self) -> &'static str {
        match self {
            SourceKind::Layout => "layout",
            SourceKind::Mode => "mode",
            SourceKind::Method => "method",
            SourceKind::Other => "other",
        }
    }
}

/// Whether an input source composes: an input mode or an input method that cannot type ASCII (Japanese's Roman mode and the U.S. layout can,
/// so they do not; a plain layout never does, with or without dead keys).
pub fn source_composes(kind: SourceKind, ascii_capable: bool) -> bool {
    matches!(kind, SourceKind::Mode | SourceKind::Method) && !ascii_capable
}

/// Whether a box is composing. The box's own marked text (`AXTextInputMarkedRange` with a length) says so. When an input method that composes
/// is the input source, the box is composing too, unless the program is one in which marked text has been seen (`marked_real`: it publishes the
/// attribute truly), where no marked text means that nothing is being composed.
pub fn composing(marked_len: Option<usize>, method_composes: bool, marked_real: bool) -> bool {
    match marked_len {
        Some(n) if n > 0 => true,
        _ if marked_real => false,
        _ => method_composes,
    }
}

/// A rectangle from AppKit's bottom-left origin to Accessibility's top-left one (the same flip as [`to_appkit`], which is its own inverse).
pub fn from_appkit(r: Rect, primary_height: f64) -> Rect {
    to_appkit(r, primary_height)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxKind {
    /// A text box; `editable` says whether it can be typed in.
    Text { editable: bool },
    /// A password box.
    Secure,
    /// Not a text box: the app leaves it.
    Other,
}

/// The rules of docs/desktop.md ("macOS"): the roles `AXTextField`, `AXTextArea`, `AXComboBox` and the subrole `AXSearchField`; or any
/// element whose selection can be set and that sits in an editable part of a web page; `AXSecureTextField` is secure.
pub fn classify(p: &Probe) -> BoxKind {
    if p.subrole == "AXSecureTextField" || p.role == "AXSecureTextField" {
        return BoxKind::Secure;
    }
    let editable = p.value_settable || p.range_settable || p.marker_range_settable || p.editable_attr == Some(true);
    if matches!(p.role.as_str(), "AXTextField" | "AXTextArea" | "AXComboBox") || p.subrole == "AXSearchField" {
        return BoxKind::Text { editable };
    }
    if (p.range_settable || p.marker_range_settable) && p.editable_ancestor {
        return BoxKind::Text { editable: true };
    }
    BoxKind::Other
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Programs

/// Chromium browsers: `AXEnhancedUserInterface` is set on them once per process, and on nothing else (it has side effects on window
/// animations of other programs). Bundle identifiers, with their beta, dev and canary builds.
pub const CHROMIUM_BROWSERS: &[&str] = &[
    "com.google.Chrome",
    "com.google.Chrome.beta",
    "com.google.Chrome.dev",
    "com.google.Chrome.canary",
    "org.chromium.Chromium",
    "com.microsoft.edgemac",
    "com.microsoft.edgemac.Beta",
    "com.microsoft.edgemac.Dev",
    "com.microsoft.edgemac.Canary",
    "com.brave.Browser",
    "com.brave.Browser.beta",
    "com.brave.Browser.dev",
    "com.brave.Browser.nightly",
    "com.vivaldi.Vivaldi",
    "com.operasoftware.Opera",
    "com.operasoftware.OperaDeveloper",
    "com.operasoftware.OperaGX",
    "company.thebrowser.Browser",
    "company.thebrowser.dia",
];

pub fn is_chromium_browser(bundle: &str) -> bool {
    CHROMIUM_BROWSERS.contains(&bundle)
}

/// Electron programs carry their framework inside the bundle: `AXManualAccessibility` is set on them once per process.
pub const ELECTRON_FRAMEWORK: &str = "Contents/Frameworks/Electron Framework.framework";

// ---------------------------------------------------------------------------------------------------------------------------------
// Events

/// What an Accessibility notification means to the loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Note {
    /// The focused element, window or main window changed: look again at what has the focus.
    Focus,
    /// The value or the selection changed.
    Changed,
    /// The window moved or was resized.
    Moved,
    /// The element with the focus is gone.
    Destroyed,
}

pub fn note_of(notification: &str) -> Option<Note> {
    match notification {
        "AXFocusedUIElementChanged" | "AXFocusedWindowChanged" | "AXMainWindowChanged" => Some(Note::Focus),
        "AXValueChanged" | "AXSelectedTextChanged" => Some(Note::Changed),
        "AXWindowMoved" | "AXWindowResized" | "AXMoved" | "AXResized" => Some(Note::Moved),
        "AXUIElementDestroyed" => Some(Note::Destroyed),
        _ => None,
    }
}

/// Drops the notifications that say what was just said: the same kind about the same element within a few milliseconds (a program often
/// sends `AXValueChanged` and `AXSelectedTextChanged` for one keystroke), and a focus change to the element that already has it.
#[derive(Debug, Default)]
pub struct Dedup {
    last: Option<(Note, u64, u64)>,
    focus: Option<u64>,
}

/// Notifications of the same kind and element closer than this are one.
pub const DEDUP_MS: u64 = 4;

impl Dedup {
    /// Whether the notification is new. `token`: a hash of the element it is about (0 when unknown); `now`: milliseconds.
    pub fn accept(&mut self, note: Note, token: u64, now: u64) -> bool {
        match note {
            Note::Focus => {
                // A focus notification is also sent for the window (token 0): it always re-reads, but not twice at once.
                if token != 0
                    && self.focus == Some(token)
                    && self.last.is_some_and(|(n, t, at)| n == Note::Focus && t == token && now.saturating_sub(at) < 50)
                {
                    return false;
                }
                if token != 0 {
                    self.focus = Some(token);
                }
            }
            Note::Destroyed => {
                self.focus = None;
            }
            _ => {}
        }
        // Changed and Moved of one keystroke: Changed first, a Moved right after it is not dropped (different kind).
        let key = (note, token, now);
        if let Some((n, t, at)) = self.last
            && n == note
            && t == token
            && now.saturating_sub(at) < DEDUP_MS
        {
            self.last = Some(key);
            return false;
        }
        self.last = Some(key);
        true
    }

    /// Forgets which element has the focus (the program changed).
    pub fn reset(&mut self) {
        *self = Dedup::default();
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// The text around the box (`BoxState::around`)

/// The most words of the text shown before the box that are kept (whole words, the newest last).
pub const AROUND_WORDS: usize = 100;
/// And the most characters (whole words are dropped from the start until it fits: a "word" of a page can be a whole URL or a data string).
pub const AROUND_CHARS: usize = 1_500;
/// A read of it that takes longer than this is given up (milliseconds).
pub const AROUND_BUDGET_MS: u64 = 30;
/// The box keeps its last result at least this long before the text is read again (milliseconds).
pub const AROUND_EVERY_MS: u64 = 3_000;
/// Whether the text around a box may be read now: only for a program the loop has said it wants (`System::wanted` true: not left out by the
/// person, not claimed by a client of the host, not paused), and the loop says so about a program only after it has read a box of it, so the first
/// read of a new focus never has it (`reads_before`: the reads of this focus until now).
pub fn around_gate(loop_wants: bool, reads_before: u32) -> bool {
    loop_wants && reads_before >= 1
}

/// The most elements of a program's tree one read looks at.
pub const AROUND_NODES: usize = 150;

/// The characters a password box shows for its letters.
pub fn is_mask(c: char) -> bool {
    matches!(c, '\u{2022}' | '\u{25CF}' | '\u{26AB}' | '\u{2219}' | '\u{25CB}' | '\u{25E6}')
}

/// The text without runs of two or more mask characters: where a page's password field, which shows bullets for what it holds, has been read as
/// text, no trace of it is left (a bullet alone, as a list's, stays).
pub fn drop_masked(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut run = String::new();
    let mut n = 0usize;
    for c in s.chars() {
        if is_mask(c) {
            run.push(c);
            n += 1;
        } else {
            if n == 1 {
                out.push_str(&run);
            }
            run.clear();
            n = 0;
            out.push(c);
        }
    }
    if n == 1 {
        out.push_str(&run);
    }
    out
}

/// The last `max_words` whole words of a text (a word is what is between white space), at most `max_chars` characters long: words are dropped from
/// the start until it fits. A line break between words stays one `\n` (messages stay apart), other white space is one space. `None` when there is
/// no word.
pub fn last_words(text: &str, max_words: usize, max_chars: usize) -> Option<String> {
    let mut words: Vec<(&str, bool)> = Vec::new();
    let mut newline = false;
    let mut start: Option<usize> = None;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            if let Some(s) = start.take() {
                words.push((&text[s..i], newline));
                newline = false;
            }
            if c == '\n' || c == '\r' || c == '\u{2028}' || c == '\u{2029}' {
                newline = true;
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        words.push((&text[s..], newline));
    }
    if words.is_empty() || max_words == 0 {
        return None;
    }
    let mut from = words.len().saturating_sub(max_words);
    // Characters in all: the words and a separator before each but the first.
    let size = |from: usize| words[from..].iter().map(|(w, _)| w.chars().count() + 1).sum::<usize>() - 1;
    while from < words.len() && size(from) > max_chars {
        from += 1;
    }
    if from >= words.len() {
        return None;
    }
    let mut out = String::new();
    for (k, (w, nl)) in words[from..].iter().enumerate() {
        if k > 0 {
            out.push(if *nl { '\n' } else { ' ' });
        }
        out.push_str(w);
    }
    Some(out)
}

/// The text around a box from the pieces read (in reading order, the newest last): each trimmed, the empty ones and a piece that says what the one
/// before it did dropped, masked runs gone, the last 100 words. `None` when nothing is left.
pub fn around_text(pieces: &[String]) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for p in pieces {
        // (An embedded control, which web content gives as U+FFFC, is a gap between words.)
        let p = drop_masked(p).replace('\u{FFFC}', " ");
        let p = p.trim();
        if p.is_empty() || parts.last().is_some_and(|l| l == p) {
            continue;
        }
        parts.push(p.to_string());
    }
    last_words(&parts.join("\n"), AROUND_WORDS, AROUND_CHARS)
}

/// How many words a piece has (the walk stops when it has enough).
pub fn word_count(s: &str) -> usize {
    s.split_whitespace().count()
}

/// A hash of the last `n` characters of a text, its white space taken as single spaces and its ends trimmed (FNV-1a over their UTF-8 bytes, as
/// 16 hex digits): what the test harness says of the text around, to be compared with the page's, without the text.
pub fn tail_hash(s: &str, n: usize) -> String {
    let flat: Vec<char> = s.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    let tail: String = flat[flat.len().saturating_sub(n)..].iter().collect();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in tail.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// What an element of a program's tree gives to the text around a box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Nothing, and nothing below it is looked at (buttons, menus, scroll bars, pictures, a password box).
    Skip,
    /// A container: its children are looked at.
    Descend,
    /// A static text or label: its value (else its title or description).
    Label,
    /// Another text box (a subject line): its value.
    Field,
}

/// What an element gives, by its role and subrole.
pub fn source_of(role: &str, subrole: &str) -> Source {
    if role == "AXSecureTextField" || subrole == "AXSecureTextField" {
        return Source::Skip;
    }
    match role {
        "AXStaticText" => Source::Label,
        "AXTextField" | "AXTextArea" | "AXComboBox" => Source::Field,
        "AXButton"
        | "AXPopUpButton"
        | "AXMenuButton"
        | "AXMenuBar"
        | "AXMenuBarItem"
        | "AXMenu"
        | "AXMenuItem"
        | "AXToolbar"
        | "AXScrollBar"
        | "AXImage"
        | "AXSlider"
        | "AXIncrementor"
        | "AXBusyIndicator"
        | "AXProgressIndicator"
        | "AXLevelIndicator"
        | "AXValueIndicator"
        | "AXSplitter"
        | "AXCheckBox"
        | "AXRadioButton"
        | "AXColorWell"
        | "AXDisclosureTriangle"
        | "AXSystemWide" => Source::Skip,
        _ => Source::Descend,
    }
}

/// Whether an element can be seen in its window: it has a size (a frame it does not have is taken as seen) and the frame meets the window's.
pub fn on_screen(frame: Option<Rect>, window: Option<Rect>) -> bool {
    let Some(f) = frame else { return true };
    if f.w <= 0.0 || f.h <= 0.0 {
        return false;
    }
    match window {
        Some(w) if w.w > 0.0 && w.h > 0.0 => f.x < w.x + w.w && f.x + f.w > w.x && f.y < w.y + w.h && f.y + f.h > w.y,
        _ => true,
    }
}

/// How long a program that keeps going over the budget is left alone: after `STRIKES` reads in a row over it, 60 s, then twice as long each
/// time it happens again, 10 minutes at most; one read within the budget forgives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Strikes {
    over: u32,
    wait_ms: u64,
    until_ms: u64,
}

pub const STRIKES: u32 = 3;
pub const STRIKE_WAIT_MS: u64 = 60_000;
pub const STRIKE_WAIT_MAX_MS: u64 = 600_000;

impl Default for Strikes {
    fn default() -> Strikes {
        Strikes { over: 0, wait_ms: STRIKE_WAIT_MS, until_ms: 0 }
    }
}

impl Strikes {
    /// Whether the program is left alone now.
    pub fn blocked(&self, now_ms: u64) -> bool {
        now_ms < self.until_ms
    }

    /// A read took `took_ms`. Returns whether the program has just been given up for a while.
    pub fn note(&mut self, took_ms: u64, now_ms: u64) -> bool {
        if took_ms <= AROUND_BUDGET_MS {
            self.over = 0;
            // (The wait goes back to the first only after a read within the budget that came after the block.)
            if now_ms >= self.until_ms {
                self.wait_ms = STRIKE_WAIT_MS;
            }
            return false;
        }
        self.over += 1;
        if self.over >= STRIKES {
            self.over = 0;
            self.until_ms = now_ms + self.wait_ms;
            self.wait_ms = (self.wait_ms * 2).min(STRIKE_WAIT_MAX_MS);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use grayling_app::chord::{Chord, Os};

    #[test]
    fn the_shortcut_of_improve_is_a_key_code_and_carbon_modifiers() {
        let d = chord_hotkey(&Chord::default_for(Os::Mac)).unwrap();
        // Control, Shift and Command with G (code 5).
        assert_eq!(d, (5, carbon::CONTROL_KEY | carbon::SHIFT_KEY | carbon::CMD_KEY));
        assert_eq!(
            chord_hotkey(&Chord::parse("ctrl+alt+meta+space").unwrap()),
            Some((keycode::SPACE, carbon::CONTROL_KEY | carbon::OPTION_KEY | carbon::CMD_KEY))
        );
        // Digits and function keys are the codes of their positions.
        assert_eq!(chord_keycode("0"), Some(29));
        assert_eq!(chord_keycode("1"), Some(18));
        assert_eq!(chord_keycode("5"), Some(23));
        assert_eq!(chord_keycode("9"), Some(25));
        assert_eq!(chord_keycode("f1"), Some(122));
        assert_eq!(chord_keycode("f12"), Some(111));
        assert_eq!(chord_keycode("f13"), None);
        assert_eq!(chord_keycode("ä"), None);
        // Every letter has a code, and no two keys share one.
        let mut seen = std::collections::HashSet::new();
        for k in ('a'..='z')
            .map(|c| c.to_string())
            .chain(('0'..='9').map(|c| c.to_string()))
            .chain((1..=12).map(|n| format!("f{n}")))
            .chain(["space".to_string()])
        {
            assert!(seen.insert(chord_keycode(&k).unwrap_or_else(|| panic!("{k}"))), "{k}");
        }
    }
    use super::*;

    #[test]
    fn input_sources_that_compose() {
        // Japanese Hiragana, Pinyin, Korean: a mode or a method that cannot type ASCII.
        assert!(source_composes(SourceKind::Mode, false));
        assert!(source_composes(SourceKind::Method, false));
        // Japanese's Roman mode types ASCII.
        assert!(!source_composes(SourceKind::Mode, true));
        // Layouts, with or without dead keys, never compose; nor does an unknown source.
        assert!(!source_composes(SourceKind::Layout, true));
        assert!(!source_composes(SourceKind::Layout, false));
        assert!(!source_composes(SourceKind::Other, false));
    }

    #[test]
    fn a_box_composes_by_its_marked_text_or_by_the_input_source() {
        // Marked text there: composing, whatever the source.
        assert!(composing(Some(2), false, false));
        assert!(composing(Some(2), true, true));
        // No attribute: the input source decides.
        assert!(composing(None, true, false));
        assert!(!composing(None, false, false));
        // Nothing marked counts only in a program where marked text has been seen (the attribute is real there).
        assert!(composing(Some(0), true, false));
        assert!(!composing(Some(0), true, true));
        assert!(!composing(None, true, true));
        assert!(!composing(Some(0), false, false));
    }

    #[test]
    fn increase_contrast_lifts_the_grey_text_to_at_least_0_85() {
        assert_eq!(grey_strength(0.55, false), 0.55);
        assert_eq!(grey_strength(0.55, true), 0.85);
        assert_eq!(grey_strength(0.55 * 0.6, true), 0.85);
        assert_eq!(grey_strength(0.95, true), 0.95);
        assert_eq!(grey_strength(1.0, true), 1.0);
    }

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn windows_ask_one_unit_more() {
        assert_eq!(before_window(5), (0, 5));
        assert_eq!(before_window(5_000), (2_999, 2_001));
        assert_eq!(after_window(10, Some(100)), (10, 90));
        assert_eq!(after_window(10, None), (10, 301));
        assert_eq!(after_window(100, Some(100)), (100, 0));
        assert_eq!(picked_window(3, 1_000), (3, PICKED_MAX));
    }

    #[test]
    fn whole_chars_never_cut_a_pair() {
        let x = u("a😀b");
        assert_eq!(x.len(), 4);
        // A window that starts in the middle of the pair.
        assert_eq!(whole_chars(&x[2..], 0).0, &x[3..]);
        // One that ends in the middle.
        assert_eq!(whole_chars(&x[..2], 0).0, &x[..1]);
        // A margin of one unit dropped, then a low surrogate that is left.
        let (k, dropped) = whole_chars(&x, 2);
        assert_eq!((k, dropped), (&x[3..], 3));
    }

    #[test]
    fn trims_keep_whole_characters() {
        let s: String = "😀".repeat(1_500);
        let x = u(&s);
        let t = trim_before(&x);
        assert_eq!(String::from_utf16(t).unwrap().chars().count(), BEFORE_MAX.min(1_500));
        let s2 = "é".repeat(2_500);
        let x2 = u(&s2);
        assert_eq!(trim_before(&x2).len(), BEFORE_MAX);
        // A text that begins with a half pair.
        let x3 = [&u("😀")[1..], &u("abc")[..]].concat();
        assert_eq!(trim_before(&x3), &u("abc")[..]);
        let s4 = format!("{}😀", "x".repeat(299));
        let x4 = u(&s4);
        // 299 units and a pair: 300 characters fit.
        assert_eq!(trim_after(&x4).len(), 301);
        let s5 = format!("{}😀", "x".repeat(300));
        assert_eq!(trim_after(&u(&s5)).len(), 300);
        // A trailing half is dropped.
        let x6 = &u("ab😀")[..3];
        assert_eq!(trim_after(x6), &u("ab")[..]);
    }

    #[test]
    fn the_map_goes_back_to_units() {
        let before = u("héllo 😀 wor");
        let after = u("ld");
        let (t, m) = TextMap::build((10, &before), (10 + before.len(), &[]), (10 + before.len(), &after));
        assert_eq!(t.before, "héllo 😀 wor");
        assert_eq!(t.after, "ld");
        // "wor" starts at byte "héllo 😀 ".len()
        let start = "héllo 😀 ".len();
        let end = t.before.len();
        assert_eq!(m.units(start, end), Some((10 + 9, 10 + 12)));
        assert_eq!(m.caret(), 10 + before.len());
        // A byte inside a character is not a position.
        assert_eq!(m.units(2, end), None);
        assert_eq!(m.units(0, 0), Some((10, 10)));
        assert_eq!(m.units(end, end + 2), Some((10 + 12, 10 + 14)));
    }

    #[test]
    fn invisible_letters_leave_and_attachments_are_spaces() {
        let before = u("ab\u{200B}c\u{FFFC}d");
        let (t, m) = TextMap::build((0, &before), (before.len(), &[]), (before.len(), &[]));
        assert_eq!(t.before, "abc d");
        assert!(m.altered);
        // "c" is at unit 3 in the program's text, the space stands on the attachment at unit 4.
        assert_eq!(m.units(2, 3), Some((3, 4)));
        assert_eq!(m.units(3, 4), Some((4, 5)));
    }

    #[test]
    fn replacing_selects_or_backspaces() {
        let before = u("I definately ");
        let (t, m) = TextMap::build((0, &before), (before.len(), &[]), (before.len(), &[]));
        let (s, e) = (2, 2 + "definately".len());
        assert_eq!(t.before.len(), 13);
        assert_eq!(plan_replace(&m, s, e, true), Some(ReplacePlan::Select { start: 2, end: 12 }));
        assert_eq!(plan_replace(&m, s, e, false), Some(ReplacePlan::Backspace { count: 11, tail: " ".into() }));
        // Too far from the caret.
        let long = u("definately and then some more words");
        let (_, m2) = TextMap::build((0, &long), (long.len(), &[]), (long.len(), &[]));
        assert_eq!(plan_replace(&m2, 0, 10, false), None);
        // A selection: no Backspaces.
        let b = u("ab ");
        let p = u("cd");
        let (_, m3) = TextMap::build((0, &b), (3, &p), (5, &[]));
        assert_eq!(plan_replace(&m3, 0, 2, false), None);
        assert!(plan_replace(&m3, 0, 2, true).is_some());
    }

    #[test]
    fn backspaces_count_clusters() {
        let before = u("e\u{301}x");
        let (_, m) = TextMap::build((0, &before), (before.len(), &[]), (before.len(), &[]));
        assert_eq!(plan_replace(&m, 0, 3, false), Some(ReplacePlan::Backspace { count: 2, tail: "x".into() }));
    }

    #[test]
    fn the_caret_stays_in_relation_to_the_text_after() {
        // "teh |" -> "the": stretch 0..3, caret 4.
        assert_eq!(caret_after_replace(4, 0, 3, 3), 4);
        assert_eq!(caret_after_replace(11, 2, 12, 10), 12, "inside the stretch: the end of the word");
        assert_eq!(caret_after_replace(12, 2, 12, 10), 12);
        // A longer word moves the caret on.
        assert_eq!(caret_after_replace(5, 0, 3, 5), 7);
        // A caret inside goes to the end of the word.
        assert_eq!(caret_after_replace(2, 0, 4, 6), 6);
        // Before the stretch: unchanged.
        assert_eq!(caret_after_replace(1, 3, 6, 9), 1);
    }

    #[test]
    fn pieces_have_at_most_20_units() {
        let text = format!("{}😀{}", "a".repeat(19), "b".repeat(5));
        let c = chunks(&text);
        assert!(c.iter().all(|p| p.len() <= CHUNK_UNITS));
        // The pair did not fit after 19 units: it starts the second piece.
        assert_eq!(c[0].len(), 19);
        assert_eq!(c[1].len(), 7);
        assert_eq!(c.concat(), u(&text));
        assert!(chunks("").is_empty());
        for p in &c {
            assert!(String::from_utf16(p).is_ok());
        }
    }

    #[test]
    fn hotkey_ids_go_round() {
        use grayling_app::system::Key;
        for k in [Key::Tab, Key::Right, Key::Escape, Key::CtrlSpace] {
            assert_eq!(key_of_hotkey_id(hotkey_id(k)), Some(k));
        }
        assert_eq!(hotkey_of(Key::Tab), (48, 0));
        assert_eq!(hotkey_of(Key::CtrlSpace), (49, carbon::CONTROL_KEY));
        assert_eq!(key_of_hotkey_id(9), None);
    }

    #[test]
    fn a_caret_must_be_believable() {
        let b = Rect::new(100.0, 100.0, 400.0, 200.0);
        assert!(caret_ok(&Rect::new(150.0, 120.0, 0.0, 16.0), Some(&b)));
        assert!(!caret_ok(&Rect::new(150.0, 120.0, 0.0, 3.0), Some(&b)), "too low");
        assert!(!caret_ok(&Rect::new(150.0, 120.0, 0.0, 300.0), Some(&b)), "too high");
        assert!(!caret_ok(&Rect::new(0.0, 0.0, 0.0, 16.0), Some(&b)), "the origin");
        assert!(!caret_ok(&Rect::new(900.0, 120.0, 0.0, 16.0), Some(&b)), "outside the box");
        assert!(!caret_ok(&Rect::new(f64::NAN, 120.0, 0.0, 16.0), None));
        assert!(caret_ok(&Rect::new(900.0, 120.0, 0.0, 16.0), None));
    }

    #[test]
    fn coordinates_flip() {
        let r = to_appkit(Rect::new(10.0, 100.0, 5.0, 20.0), 1_000.0);
        assert_eq!(r, Rect::new(10.0, 880.0, 5.0, 20.0));
        assert_eq!(to_appkit(r, 1_000.0), Rect::new(10.0, 100.0, 5.0, 20.0));
    }

    #[test]
    fn grey_text_is_cut_at_the_box() {
        let b = Rect::new(0.0, 0.0, 200.0, 40.0);
        assert_eq!(grey_span(150.0, Some(&b), 80.0, false), (150.0, 50.0));
        assert_eq!(grey_span(10.0, Some(&b), 80.0, false), (10.0, 80.0));
        assert_eq!(grey_span(250.0, Some(&b), 80.0, false).1, 0.0);
        // Right to left: to the left of the caret.
        assert_eq!(grey_span(150.0, Some(&b), 80.0, true), (70.0, 80.0));
        assert_eq!(grey_span(30.0, Some(&b), 80.0, true), (0.0, 30.0));
        assert_eq!(grey_span(150.0, None, 80.0, false), (150.0, 80.0));
    }

    #[test]
    fn the_baseline_is_the_carets() {
        let c = Rect::new(0.0, 100.0, 0.0, 20.0);
        // A font whose ascent is 80% of its line: the same baseline for any line height.
        assert!((grey_top(&c, 12.0, 15.0) - (100.0 + 16.0 - 12.0)).abs() < 1e-9);
    }

    #[test]
    fn a_page_zoom_scales_the_size_only_when_the_rectangles_say_so() {
        // 15 px text, a line box of 18 points for a font of 18: no zoom.
        assert_eq!(zoomed_size(15.0, 18.0, 18.0), 15.0);
        // Within 4%: rounding of the program's line box, not a zoom.
        assert_eq!(zoomed_size(15.0, 18.0, 18.6), 15.0);
        assert_eq!(zoomed_size(15.0, 19.0, 18.4), 15.0);
        // 125%: the rectangle is 22.5 high for a font whose line is 18 at 15; 23 (rounded, and another font's line) is the same zoom level.
        assert!((zoomed_size(15.0, 22.5, 18.0) - 18.75).abs() < 1e-9);
        assert!((zoomed_size(15.0, 23.0, 17.9) - 18.75).abs() < 1e-9);
        // A zoom that is no level (an app's own): the ratio as it is.
        assert!((zoomed_size(15.0, 21.6, 18.0) - 18.0).abs() < 1e-9);
        // Zoomed out, and the limits.
        assert!((zoomed_size(15.0, 9.0, 18.0) - 7.5).abs() < 1e-9);
        assert!((zoomed_size(10.0, 400.0, 18.0) - 30.0).abs() < 1e-9);
        assert!((zoomed_size(10.0, 2.0, 18.0) - 5.0).abs() < 1e-9);
        // Nothing to go by.
        assert_eq!(zoomed_size(15.0, 0.0, 18.0), 15.0);
        assert_eq!(zoomed_size(15.0, 18.0, 0.0), 15.0);
    }

    #[test]
    fn the_zoom_is_found_from_the_height_of_a_rounded_line_box() {
        // Lato at 15: ascent 0.987, descent 0.213 em. Chrome's rectangles: 18 at 100%, 23 at 125% (19 + 4).
        assert_eq!(zoom_for_height(18.0, 0.987, 0.213, 15.0), Some(1.0));
        assert_eq!(zoom_for_height(23.0, 0.987, 0.213, 15.0), Some(1.25));
        // Georgia: 0.917 and 0.219: 14 + 3 = 17; at 125%: 17 + 4 = 21.
        assert_eq!(zoom_for_height(17.0, 0.917, 0.219, 15.0), Some(1.0));
        assert_eq!(zoom_for_height(21.0, 0.917, 0.219, 15.0), Some(1.25));
        // A height no level makes: none.
        assert_eq!(zoom_for_height(1000.0, 0.987, 0.213, 15.0), None);
        assert_eq!(zoom_for_height(0.0, 0.987, 0.213, 15.0), None);
    }

    #[test]
    fn the_lines_before_the_caret_are_taken_for_the_width_up_to_forty_characters() {
        let piece = |text: &str, end_units: usize, whole: bool| LinePiece { text: text.into(), end_units, whole };
        // The caret's line alone.
        assert_eq!(line_pieces("Hello there", 40), [piece("Hello there", 0, true)]);
        // Two short lines: both, the caret's last; the break is counted in the distance.
        assert_eq!(line_pieces("Hi,\nm", 40), [piece("Hi,", 2, true), piece("m", 0, true)]);
        assert_eq!(line_pieces("Hi,\nSo", 40), [piece("Hi,", 3, true), piece("So", 0, true)]);
        // Empty lines are skipped but their breaks are counted; \r\n is two breaks.
        assert_eq!(line_pieces("Hi,\r\n\r\nSo", 40), [piece("Hi,", 6, true), piece("So", 0, true)]);
        assert_eq!(line_pieces("Hi,\n", 40), [piece("Hi,", 1, true)]);
        // The limit cuts the earliest line to its last characters; nothing comes before it.
        assert_eq!(line_pieces("one two three\nfour", 10), [piece(" three", 5, false), piece("four", 0, true)]);
        assert_eq!(line_pieces("aaaa\nbbbb\ncccc", 8), [piece("bbbb", 5, true), piece("cccc", 0, true)]);
        assert_eq!(line_pieces("aaaa\nbbbb\ncccc", 6), [piece("bb", 5, false), piece("cccc", 0, true)]);
        assert_eq!(line_pieces("a very long line indeed", 10), [piece("ine indeed", 0, false)]);
        // Characters of more than one UTF-16 unit are counted in units.
        assert_eq!(line_pieces("😀a\nb", 40), [piece("😀a", 2, true), piece("b", 0, true)]);
        assert_eq!(line_pieces("a😀\n😀", 40), [piece("a😀", 3, true), piece("😀", 0, true)]);
        assert!(line_pieces("", 40).is_empty());
        assert!(line_pieces("\n\n", 40).is_empty());
    }

    #[test]
    fn a_line_is_measured_again_when_it_is_new_or_has_grown() {
        assert!(measure_again(None, 5, 10, 8));
        assert!(measure_again(Some((4, 10)), 5, 10, 8));
        assert!(!measure_again(Some((5, 10)), 5, 17, 8));
        assert!(measure_again(Some((5, 10)), 5, 18, 8));
        // No font chosen yet: again at 3 more characters.
        assert!(!measure_again(Some((5, 10)), 5, 12, FIT_RETRY));
        assert!(measure_again(Some((5, 10)), 5, 13, FIT_RETRY));
        // The line got much shorter (a new text in its place): measured again; a Backspace or two is not.
        assert!(measure_again(Some((5, 30)), 5, 12, 8));
        assert!(!measure_again(Some((5, 30)), 5, 28, 8));
        assert!(!measure_again(Some((5, 10)), 5, 10, 8));
    }

    #[test]
    fn the_typed_word_is_the_tail_of_the_text() {
        assert_eq!(typed_tail("any ques"), "ques");
        assert_eq!(typed_tail("any "), "");
        assert_eq!(typed_tail("don't"), "don't");
        assert_eq!(typed_tail(""), "");
    }

    #[test]
    fn right_to_left_is_found_in_the_last_letters() {
        assert!(is_rtl("hello שלום"));
        assert!(is_rtl("مرحبا "));
        assert!(!is_rtl("שלום hello"));
        assert!(!is_rtl(""));
        assert!(!is_rtl("123 "));
    }

    fn probe(role: &str, subrole: &str) -> Probe {
        Probe { role: role.into(), subrole: subrole.into(), ..Probe::default() }
    }

    #[test]
    fn which_elements_are_text_boxes() {
        let mut p = probe("AXTextArea", "");
        p.value_settable = true;
        assert_eq!(classify(&p), BoxKind::Text { editable: true });
        p.value_settable = false;
        assert_eq!(classify(&p), BoxKind::Text { editable: false });
        assert_eq!(classify(&probe("AXTextField", "AXSecureTextField")), BoxKind::Secure);
        assert_eq!(classify(&probe("AXSecureTextField", "")), BoxKind::Secure);
        let mut s = probe("AXTextField", "AXSearchField");
        s.value_settable = true;
        assert_eq!(classify(&s), BoxKind::Text { editable: true });
        assert_eq!(classify(&probe("AXComboBox", "")), BoxKind::Text { editable: false });
        // A web editable: a group with a settable selection inside an editable ancestor.
        let mut w = probe("AXGroup", "");
        w.range_settable = true;
        assert_eq!(classify(&w), BoxKind::Other);
        w.editable_ancestor = true;
        assert_eq!(classify(&w), BoxKind::Text { editable: true });
        let mut m = probe("AXWebArea", "");
        m.marker_range_settable = true;
        m.editable_ancestor = true;
        assert_eq!(classify(&m), BoxKind::Text { editable: true });
        assert_eq!(classify(&probe("AXButton", "")), BoxKind::Other);
    }

    #[test]
    fn a_box_that_completes_by_itself_is_known_by_aria_autocomplete() {
        let p = |v: &str| Probe { autocomplete: v.into(), ..Probe::default() };
        assert!(own_suggestions(&p("inline")));
        assert!(own_suggestions(&p("both")));
        assert!(own_suggestions(&p("Inline")));
        assert!(!own_suggestions(&p("list")));
        assert!(!own_suggestions(&p("none")));
        assert!(!own_suggestions(&p("")));
    }

    #[test]
    fn browsers_are_known_by_bundle() {
        assert!(is_chromium_browser("com.google.Chrome"));
        assert!(!is_chromium_browser("com.apple.Safari"));
        assert!(!is_chromium_browser("com.apple.TextEdit"));
    }

    #[test]
    fn notifications_mean_events() {
        assert_eq!(note_of("AXFocusedUIElementChanged"), Some(Note::Focus));
        assert_eq!(note_of("AXValueChanged"), Some(Note::Changed));
        assert_eq!(note_of("AXWindowMoved"), Some(Note::Moved));
        assert_eq!(note_of("AXUIElementDestroyed"), Some(Note::Destroyed));
        assert_eq!(note_of("AXTitleChanged"), None);
    }

    #[test]
    fn the_same_notification_twice_is_one() {
        let mut d = Dedup::default();
        assert!(d.accept(Note::Changed, 7, 100));
        assert!(!d.accept(Note::Changed, 7, 102));
        assert!(d.accept(Note::Changed, 7, 200));
        assert!(d.accept(Note::Moved, 7, 200));
        assert!(d.accept(Note::Changed, 8, 201));
        // A focus on the element that has it, again at once: dropped; later: let through.
        assert!(d.accept(Note::Focus, 9, 300));
        assert!(!d.accept(Note::Focus, 9, 310));
        assert!(d.accept(Note::Focus, 9, 400));
        assert!(d.accept(Note::Focus, 10, 401));
        assert!(d.accept(Note::Destroyed, 10, 402));
        assert!(d.accept(Note::Focus, 0, 403));
    }

    #[test]
    fn the_text_around_is_cut_to_whole_words() {
        assert_eq!(last_words("one two three", 2, 100).as_deref(), Some("two three"));
        assert_eq!(last_words("one two three", 5, 100).as_deref(), Some("one two three"));
        assert_eq!(last_words("  \n ", 5, 100), None);
        assert_eq!(last_words("", 5, 100), None);
        assert_eq!(last_words("a b", 0, 100), None);
        // Line breaks between words stay one; other white space is one space.
        assert_eq!(last_words("Hi Sam,\r\n\n  are you  coming\tnow?", 100, 100).as_deref(), Some("Hi Sam,\nare you coming now?"));
        // The 100 words are the last 100, none cut.
        let long: Vec<String> = (0..250).map(|i| format!("w{i}")).collect();
        let got = last_words(&long.join(" "), AROUND_WORDS, 10_000).unwrap();
        assert_eq!(got.split(' ').count(), 100);
        assert!(got.starts_with("w150 ") && got.ends_with(" w249"));
        // The character cap drops whole words from the start.
        let got = last_words("alpha beta gamma delta", 100, 11).unwrap();
        assert_eq!(got, "gamma delta");
        assert!(last_words("supercalifragilistic", 100, 5).is_none());
        // Never cuts inside a character.
        assert_eq!(last_words("héllo wörld ünï", 2, 100).as_deref(), Some("wörld ünï"));
    }

    #[test]
    fn the_text_around_is_read_only_after_the_loop_has_said_it_wants_the_program() {
        // A new focus: the first read has none, whatever the loop said about the program before.
        assert!(!around_gate(true, 0));
        // Later reads, the loop wanting the program: read.
        assert!(around_gate(true, 1));
        assert!(around_gate(true, 40));
        // A program the loop does not want (left out, claimed, paused): never, however many reads.
        assert!(!around_gate(false, 0));
        assert!(!around_gate(false, 1));
        assert!(!around_gate(false, 1_000));
    }

    #[test]
    fn masked_runs_are_dropped() {
        assert_eq!(drop_masked("Password \u{2022}\u{2022}\u{2022}\u{2022}\u{2022} next"), "Password  next");
        assert_eq!(drop_masked("\u{25CF}\u{25CF}\u{25CF}"), "");
        // One bullet, as a list's, stays.
        assert_eq!(drop_masked("\u{2022} milk \u{2022} eggs"), "\u{2022} milk \u{2022} eggs");
        assert_eq!(drop_masked("plain"), "plain");
    }

    #[test]
    fn pieces_are_joined_in_reading_order() {
        let p = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            around_text(&p(&["Subject: Lunch?", "", "  Are you free ", "Are you free", "on Friday"])).as_deref(),
            Some("Subject: Lunch?\nAre you free\non Friday")
        );
        assert_eq!(around_text(&p(&["", "  "])), None);
        assert_eq!(around_text(&[]), None);
        // An embedded control (the object replacement character) is a space.
        assert_eq!(around_text(&p(&["Subject\u{FFFC}\u{FFFC}", "\u{FFFC}Hello there"])).as_deref(), Some("Subject\nHello there"));
        // A password's bullets are not in it.
        assert_eq!(around_text(&p(&["Name", "\u{2022}\u{2022}\u{2022}\u{2022}", "Why?"])).as_deref(), Some("Name\nWhy?"));
        // More than 100 words: the last.
        let many = p(&[&(0..120).map(|i| format!("a{i}")).collect::<Vec<_>>().join(" "), "z"]);
        let got = around_text(&many).unwrap();
        assert_eq!(word_count(&got), 100);
        assert!(got.ends_with("\nz") && got.starts_with("a21 "));
    }

    #[test]
    fn the_hash_of_the_tail_says_a_text_without_the_text() {
        let a = tail_hash("xxxx the quick brown fox", 9);
        assert_eq!(a, tail_hash("yy the quick brown fox", 9));
        assert_ne!(a, tail_hash("the quick brown fax", 9));
        assert_eq!(a.len(), 16);
        // White space is one space, and the ends are trimmed: a line break and a space are the same.
        assert_eq!(tail_hash("one\ntwo  three \n", 9), tail_hash("one two three", 9));
        // Characters, not bytes: 3 of them.
        assert_eq!(tail_hash("abc\u{1F600}\u{e9}z", 3), tail_hash("\u{1F600}\u{e9}z", 3));
        // FNV-1a of "a".
        assert_eq!(tail_hash("a", 40), "af63dc4c8601ec8c");
    }

    #[test]
    fn what_a_tree_gives_to_the_text_around() {
        assert_eq!(source_of("AXStaticText", ""), Source::Label);
        assert_eq!(source_of("AXTextField", ""), Source::Field);
        assert_eq!(source_of("AXTextArea", ""), Source::Field);
        assert_eq!(source_of("AXTextField", "AXSecureTextField"), Source::Skip);
        assert_eq!(source_of("AXSecureTextField", ""), Source::Skip);
        assert_eq!(source_of("AXButton", ""), Source::Skip);
        assert_eq!(source_of("AXMenuBar", ""), Source::Skip);
        assert_eq!(source_of("AXGroup", ""), Source::Descend);
        assert_eq!(source_of("AXScrollArea", ""), Source::Descend);
        assert_eq!(source_of("AXWebArea", ""), Source::Descend);
    }

    #[test]
    fn what_is_on_the_screen() {
        let w = Rect::new(100.0, 100.0, 400.0, 300.0);
        assert!(on_screen(Some(Rect::new(110.0, 120.0, 80.0, 16.0)), Some(w)));
        assert!(!on_screen(Some(Rect::new(110.0, -500.0, 80.0, 16.0)), Some(w)));
        assert!(!on_screen(Some(Rect::new(110.0, 600.0, 80.0, 16.0)), Some(w)));
        assert!(!on_screen(Some(Rect::new(110.0, 120.0, 0.0, 16.0)), Some(w)));
        assert!(on_screen(None, Some(w)));
        assert!(on_screen(Some(Rect::new(110.0, 120.0, 80.0, 16.0)), None));
        // Half out of the window is still seen.
        assert!(on_screen(Some(Rect::new(480.0, 120.0, 80.0, 16.0)), Some(w)));
    }

    #[test]
    fn a_program_that_keeps_going_over_the_budget_is_left_alone_for_a_while() {
        let mut s = Strikes::default();
        assert!(!s.blocked(0));
        assert!(!s.note(31, 1_000));
        assert!(!s.note(80, 2_000));
        // A read within the budget forgives.
        assert!(!s.note(10, 3_000));
        assert!(!s.note(40, 4_000));
        assert!(!s.note(40, 5_000));
        assert!(s.note(40, 6_000));
        assert!(s.blocked(6_001));
        assert!(s.blocked(65_999));
        assert!(!s.blocked(66_000));
        // The next block is twice as long.
        assert!(!s.note(40, 70_000));
        assert!(!s.note(40, 71_000));
        assert!(s.note(40, 72_000));
        assert!(s.blocked(191_999));
        assert!(!s.blocked(192_000));
        // A read within the budget after it ends the escalation.
        assert!(!s.note(5, 200_000));
        assert!(!s.note(40, 201_000));
        assert!(!s.note(40, 202_000));
        assert!(s.note(40, 203_000));
        assert!(!s.blocked(263_000));
    }
}
