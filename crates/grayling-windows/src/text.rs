//! The text of a box as the loop wants it, from the raw text a Windows program gives: line ends normalised, characters that are not
//! text handled, and the offsets kept so that a stretch of the normalised text can be found in the raw one again (to select it).
//!
//! Pure Rust (it is tested on every system). Offsets of the raw text are in **characters** (Unicode scalar values, an astral
//! character is one: how UI Automation's `TextUnit_Character` and `Move*ByUnit` count) counted from where the text we read begins.
//! The raw UTF-16 is kept as well, for the classic controls (`EM_SETSEL` counts UTF-16 units).
//!
//! * `\r\n`, a lone `\r`, U+2028, U+2029, U+000B, U+000C and U+0085 become one `\n`.
//! * U+FFFC (an embedded object: an image, an emoji picture, a control) becomes a space and is remembered, so that a replacement
//!   never swallows one.
//! * Zero-width characters that are not part of a letter (U+200B, U+2060, U+FEFF, the direction marks U+200E, U+200F, U+202A–U+202E,
//!   U+2066–U+2069) and NUL are dropped; U+200C and U+200D stay (they make scripts and emoji).

/// At most this many characters before the caret, after it, and of the selection are read.
pub const BEFORE_MAX: usize = 2000;
pub const AFTER_MAX: usize = 300;
pub const PICKED_MAX: usize = 400;

/// One stretch of text, normalised, with where each character stood in the raw text.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Norm {
    /// The text as the loop sees it.
    pub text: String,
    /// For each character of `text`: its index (in characters) in the raw text. `raw[i]` is where the *first* raw character of it stood.
    raw: Vec<u32>,
    /// The raw text's length in characters.
    pub raw_len: u32,
    /// The raw text, as the program gave it.
    pub units: Vec<u16>,
    /// Indices (in characters of `text`) of the objects that became a space.
    objects: Vec<u32>,
}

/// Never shows the text.
impl std::fmt::Debug for Norm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Norm({} characters, raw {})", self.raw.len(), self.raw_len)
    }
}

fn dropped(c: char) -> bool {
    matches!(c, '\u{0}' | '\u{200B}' | '\u{2060}' | '\u{FEFF}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Normalises raw UTF-16 (a lone surrogate becomes U+FFFD).
pub fn normalize_units(units: &[u16]) -> Norm {
    let chars: Vec<char> = char::decode_utf16(units.iter().copied()).map(|r| r.unwrap_or('\u{FFFD}')).collect();
    let mut n = Norm { units: units.to_vec(), raw_len: chars.len() as u32, ..Norm::default() };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let at = i as u32;
        i += 1;
        let out = match c {
            '\r' => {
                if chars.get(i) == Some(&'\n') {
                    i += 1;
                }
                '\n'
            }
            '\u{2028}' | '\u{2029}' | '\u{B}' | '\u{C}' | '\u{85}' => '\n',
            '\u{FFFC}' => {
                n.objects.push(n.raw.len() as u32);
                ' '
            }
            c if dropped(c) => continue,
            c => c,
        };
        n.text.push(out);
        n.raw.push(at);
    }
    n
}

pub fn normalize_str(s: &str) -> Norm {
    let u: Vec<u16> = s.encode_utf16().collect();
    normalize_units(&u)
}

impl Norm {
    pub fn chars(&self) -> usize {
        self.raw.len()
    }

    /// The raw index of the `i`th character of `text` (the raw length for `i` at or past the end).
    pub fn raw_of(&self, i: usize) -> u32 {
        self.raw.get(i).copied().unwrap_or(self.raw_len)
    }

    /// Whether an object stands among the characters `a..b` (indices of `text`).
    pub fn has_object(&self, a: usize, b: usize) -> bool {
        self.objects.iter().any(|&o| (o as usize) >= a && (o as usize) < b)
    }

    /// The UTF-16 index of the raw character index `cp`.
    pub fn units_at(&self, cp: u32) -> usize {
        char::decode_utf16(self.units.iter().copied()).take(cp as usize).map(|r| r.map_or(1, char::len_utf16)).sum()
    }
}

/// The text before, in and after the selection, each normalised; with `before` ending where `picked` begins in the raw text, and `picked`
/// where `after` begins (unless `picked_cut`: the selection was longer than what was read).
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Window {
    pub before: Norm,
    pub picked: Norm,
    pub after: Norm,
    /// `picked` is only the start of the selection: what stands after it cannot be placed.
    pub picked_cut: bool,
}

/// A stretch of the raw text, in characters from where `before` begins.
pub type RawRange = (u32, u32);

impl Window {
    pub fn text(&self) -> String {
        format!("{}{}{}", self.before.text, self.picked.text, self.after.text)
    }

    /// Where the selection (or the caret) begins, in raw characters from the beginning of `before`.
    pub fn caret_raw(&self) -> u32 {
        self.before.raw_len
    }

    /// Where the selection ends (the caret again when there is none); `None` when `picked` was cut short.
    pub fn sel_end_raw(&self) -> Option<u32> {
        (!self.picked_cut).then(|| self.before.raw_len + self.picked.raw_len)
    }

    /// The character index in the whole normalised text of the byte offset `byte` of it (`None` inside a character or past the end).
    pub fn char_of_byte(&self, byte: usize) -> Option<usize> {
        let t = self.text();
        if byte > t.len() || !t.is_char_boundary(byte) {
            return None;
        }
        Some(t[..byte].chars().count())
    }

    fn raw_at(&self, ch: usize) -> Option<u32> {
        let (b, p) = (self.before.chars(), self.picked.chars());
        if ch < b {
            Some(self.before.raw_of(ch))
        } else if ch == b {
            Some(self.before.raw_len)
        } else if ch < b + p {
            Some(self.before.raw_len + self.picked.raw_of(ch - b))
        } else if ch == b + p {
            self.sel_end_raw()
        } else {
            Some(self.sel_end_raw()? + self.after.raw_of(ch - b - p))
        }
    }

    /// The raw stretch of the bytes `start..end` of the whole normalised text; `None` when they are not on characters, or reach into a
    /// part that cannot be placed, or hold an embedded object.
    pub fn raw_range(&self, start: usize, end: usize) -> Option<RawRange> {
        if start > end {
            return None;
        }
        let (a, b) = (self.char_of_byte(start)?, self.char_of_byte(end)?);
        if self.has_object(a, b) {
            return None;
        }
        Some((self.raw_at(a)?, self.raw_at(b)?))
    }

    /// Whether an object stands among the characters `a..b` of the whole text.
    fn has_object(&self, a: usize, b: usize) -> bool {
        let (nb, np) = (self.before.chars(), self.picked.chars());
        let part = |n: &Norm, off: usize| n.has_object(a.saturating_sub(off), b.saturating_sub(off).min(n.chars()));
        part(&self.before, 0) || (b > nb && part(&self.picked, nb)) || (b > nb + np && part(&self.after, nb + np))
    }

    /// The normalised text between two byte offsets.
    pub fn slice(&self, start: usize, end: usize) -> Option<String> {
        let t = self.text();
        t.get(start..end).map(str::to_string)
    }

    /// A number that is the same for the same text (to tell whether a box changed; not kept).
    pub fn digest(&self) -> u64 {
        digest_parts(&self.before.text, &self.picked.text, &self.after.text)
    }
}

/// [`Window::digest`] of three strings.
pub fn digest_parts(before: &str, picked: &str, after: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in [before, picked, after] {
        for b in part.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        h = (h ^ 0xff).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Cuts the three parts out of a whole text given as UTF-16 with the selection `sel_start..sel_end` (UTF-16 units): the last
/// [`BEFORE_MAX`] characters before it, the first [`PICKED_MAX`] in it, the first [`AFTER_MAX`] after it.
pub fn window_of_full(full: &[u16], sel_start: usize, sel_end: usize) -> Window {
    let s = sel_start.min(full.len());
    let e = sel_end.clamp(s, full.len());
    let s = fix_back(full, s);
    let e = fix_back(full, e).max(s);
    // before: back up BEFORE_MAX characters.
    let mut b = s;
    let mut n = 0;
    while b > 0 && n < BEFORE_MAX {
        b -= 1;
        if is_low(full[b]) && b > 0 && is_high(full[b - 1]) {
            b -= 1;
        }
        n += 1;
    }
    let (p_end, picked_cut) = forward(full, s, e, PICKED_MAX);
    let (a_end, _) = forward(full, e, full.len(), AFTER_MAX);
    Window {
        before: normalize_units(&full[b..s]),
        picked: normalize_units(&full[s..p_end]),
        after: normalize_units(&full[e..a_end]),
        picked_cut,
    }
}

fn is_high(u: u16) -> bool {
    (0xD800..0xDC00).contains(&u)
}

fn is_low(u: u16) -> bool {
    (0xDC00..0xE000).contains(&u)
}

/// A position in the middle of a surrogate pair moves back to its start.
fn fix_back(full: &[u16], at: usize) -> usize {
    if at > 0 && at < full.len() && is_low(full[at]) && is_high(full[at - 1]) { at - 1 } else { at }
}

/// Moves forward from `from` by at most `max` characters and not past `to`; says whether it stopped short of `to`.
fn forward(full: &[u16], from: usize, to: usize, max: usize) -> (usize, bool) {
    let mut i = from;
    let mut n = 0;
    while i < to && n < max {
        i += if is_high(full[i]) && i + 1 < full.len() && is_low(full[i + 1]) { 2 } else { 1 };
        n += 1;
    }
    let i = i.min(full.len());
    (i, i < to)
}

/// How a provider counts "characters" when ranges are moved by `TextUnit_Character`: by Unicode scalar values or by UTF-16 units, and
/// whether a `\r\n` is one character or two. It is found from how far a move went ([`StepMode::detect`]), since providers differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepMode {
    CodePoint,
    Unit,
    CodePointCrlfOne,
    UnitCrlfOne,
}

impl StepMode {
    pub const ALL: [StepMode; 4] = [StepMode::CodePoint, StepMode::Unit, StepMode::CodePointCrlfOne, StepMode::UnitCrlfOne];

    /// How many characters `units` is.
    pub fn count(self, units: &[u16]) -> i32 {
        let cp = || char::decode_utf16(units.iter().copied()).count() as i32;
        let pairs = || units.windows(2).filter(|w| w[0] == 0x0D && w[1] == 0x0A).count() as i32;
        match self {
            StepMode::CodePoint => cp(),
            StepMode::Unit => units.len() as i32,
            StepMode::CodePointCrlfOne => cp() - pairs(),
            StepMode::UnitCrlfOne => units.len() as i32 - pairs(),
        }
    }

    /// The first mode in which `units` is `moved` characters (the code point count when none is, or when they all agree).
    pub fn detect(units: &[u16], moved: i32) -> StepMode {
        StepMode::ALL.into_iter().find(|m| m.count(units) == moved).unwrap_or(StepMode::CodePoint)
    }
}

impl Window {
    /// The raw UTF-16 of the whole window (before, picked and after) when it is one piece (`picked` was not cut short).
    pub fn all_units(&self) -> Vec<u16> {
        let mut v = self.before.units.clone();
        v.extend_from_slice(&self.picked.units);
        v.extend_from_slice(&self.after.units);
        v
    }

    /// The raw UTF-16 of the raw characters `a..b` (counted from where `before` begins). `None` when they reach into what was cut.
    pub fn raw_units(&self, a: u32, b: u32) -> Option<Vec<u16>> {
        if a > b {
            return None;
        }
        let all = self.all_units();
        let known = if self.picked_cut {
            self.before.raw_len + self.picked.raw_len
        } else {
            self.before.raw_len + self.picked.raw_len + self.after.raw_len
        };
        if b > known {
            return None;
        }
        let at = |cp: u32| {
            let mut u = 0;
            for (seen, r) in char::decode_utf16(all.iter().copied()).enumerate() {
                if seen as u32 >= cp {
                    break;
                }
                u += r.map_or(1, char::len_utf16);
            }
            u
        };
        let (ua, ub) = (at(a), at(b));
        Some(all[ua..ub].to_vec())
    }

    /// How many characters (in `mode`) one must move from the raw position `from` to reach `to`; negative when `to` is before `from`.
    pub fn steps(&self, mode: StepMode, from: u32, to: u32) -> Option<i32> {
        if to >= from { Some(mode.count(&self.raw_units(from, to)?)) } else { Some(-mode.count(&self.raw_units(to, from)?)) }
    }
}

/// Whether the text has a right-to-left letter in its last word-ish stretch: what decides the grey text goes to the left of the caret.
pub fn is_rtl_text(before: &str) -> bool {
    if let Some(c) = before.chars().rev().filter(|c| c.is_alphabetic()).take(8).next() {
        let u = c as u32;
        return matches!(u, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF);
    }
    false
}

pub fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub fn from_units(u: &[u16]) -> String {
    String::from_utf16_lossy(u)
}

/// UI Automation's `AriaProperties` of an element is its ARIA attributes as `name=value` pairs, `;` between them (Chromium: `autocomplete=inline;haspopup=false`).
/// Whether the box completes inline by itself (`autocomplete` `inline` or `both`): it is then left alone, so that suggestions never show twice in it.
pub fn aria_own_suggestions(aria: &str) -> bool {
    aria.split(';')
        .filter_map(|kv| kv.split_once('='))
        .any(|(k, v)| k.trim().eq_ignore_ascii_case("autocomplete") && matches!(v.trim().to_ascii_lowercase().as_str(), "inline" | "both"))
}

/// `IMC_GETCONVERSIONMODE`'s bit for a native mode (Japanese kana, Chinese, Hangul): an input method in its ASCII ("direct input", "half-width alphanumeric") mode has it clear.
pub const IME_CMODE_NATIVE: u32 = 0x0001;

/// Whether the keyboard of the focused window is an input method that is open **in a native mode**: it will take Tab, Space, the arrows and the letters itself, and what is typed is
/// a composition. A plain layout, a dead key and an input method that is closed or in its ASCII mode are not.
pub fn ime_native_open(is_ime: bool, open: bool, conversion: u32) -> bool {
    is_ime && open && conversion & IME_CMODE_NATIVE != 0
}

/// Whether a composition may be running, for a box: what the program says (UI Automation's `TextEditPattern.GetActiveComposition`, when it has the pattern), or else the input
/// method's own composition string, or else, **where the program does not say**, that an input method is open in a native mode (a suggestion shown in the middle of a composition
/// would take the Tab that the input method uses). `box_says` is whether the program answers at all; what it answers is `uia`.
pub fn composing(box_says: bool, uia: bool, imm_string: bool, ime_native: bool) -> bool {
    uia || imm_string || (!box_says && ime_native)
}

/// The names of the pairs of `AriaProperties`, without their values (a value may be a label that was typed or written: facts never say text).
pub fn aria_names(aria: &str) -> String {
    aria.split(';').filter_map(|kv| kv.split_once('=').map(|(k, _)| k.trim())).filter(|k| !k.is_empty()).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_input_method_open_in_a_native_mode_is_a_composition_unless_the_box_says_otherwise() {
        // Plain layouts, dead keys, a closed input method and one in its ASCII mode: not.
        assert!(!ime_native_open(false, true, IME_CMODE_NATIVE));
        assert!(!ime_native_open(true, false, IME_CMODE_NATIVE));
        assert!(!ime_native_open(true, true, 0));
        assert!(!ime_native_open(true, true, 0x8)); // full shape, not native
        assert!(ime_native_open(true, true, IME_CMODE_NATIVE | 0x8));
        // The box that cannot say is taken to be composing while the input method is native and open.
        assert!(composing(false, false, false, true));
        // One that answers "nothing is being composed" is believed.
        assert!(!composing(true, false, false, true));
        // One that answers "a composition" is, whatever the input method says.
        assert!(composing(true, true, false, false));
        assert!(composing(false, false, true, false));
        assert!(!composing(false, false, false, false));
    }

    #[test]
    fn aria_autocomplete_says_whether_a_box_completes_by_itself() {
        assert!(aria_own_suggestions("autocomplete=inline"));
        assert!(aria_own_suggestions("haspopup=false;autocomplete=both;required=true"));
        assert!(aria_own_suggestions(" Autocomplete = Inline "));
        assert!(!aria_own_suggestions("autocomplete=list"));
        assert!(!aria_own_suggestions("autocomplete=none;placeholder=inline"));
        assert!(!aria_own_suggestions(""));
        assert_eq!(aria_names("autocomplete=inline;label=My secret;required=true"), "autocomplete,label,required");
    }

    #[test]
    fn line_ends_are_one_newline_and_offsets_are_kept() {
        let n = normalize_str("a\r\nb\rc\nd");
        assert_eq!(n.text, "a\nb\nc\nd");
        assert_eq!(n.raw_len, 8);
        let raws: Vec<u32> = (0..n.chars()).map(|i| n.raw_of(i)).collect();
        assert_eq!(raws, vec![0, 1, 3, 4, 5, 6, 7]);
        assert_eq!(n.raw_of(7), 8);
    }

    #[test]
    fn objects_and_zero_width_characters() {
        let n = normalize_str("a\u{FFFC}b\u{200B}c\u{200D}d\u{FEFF}");
        assert_eq!(n.text, "a bc\u{200D}d");
        assert!(n.has_object(1, 2));
        assert!(!n.has_object(2, 4));
        assert_eq!(n.raw_of(2), 2);
        assert_eq!(n.raw_of(2), 2);
        assert_eq!(n.raw_of(3), 4); // c, after the dropped zero-width space
    }

    #[test]
    fn astral_characters_are_one_raw_character_and_two_units() {
        let n = normalize_str("a😀b");
        assert_eq!(n.text, "a😀b");
        assert_eq!(n.raw_len, 3);
        assert_eq!(n.units_at(0), 0);
        assert_eq!(n.units_at(2), 3);
        assert_eq!(n.units_at(3), 4);
    }

    #[test]
    fn lone_surrogates_do_not_break() {
        let n = normalize_units(&[0x61, 0xD800, 0x62]);
        assert_eq!(n.text, "a\u{FFFD}b");
    }

    fn win(before: &str, picked: &str, after: &str) -> Window {
        Window { before: normalize_str(before), picked: normalize_str(picked), after: normalize_str(after), picked_cut: false }
    }

    #[test]
    fn raw_ranges_across_the_three_parts() {
        let w = win("Hi\r\nthere definately ", "", "ok");
        let t = w.text();
        assert_eq!(t, "Hi\nthere definately ok");
        let s = t.find("definately").unwrap();
        let e = s + "definately".len();
        // raw: "Hi\r\nthere " is 10 characters
        assert_eq!(w.raw_range(s, e), Some((10, 20)));
        assert_eq!(w.caret_raw(), 21);
        // a stretch in the after part
        let s2 = t.find("ok").unwrap();
        assert_eq!(w.raw_range(s2, s2 + 2), Some((21, 23)));
        // the whole text
        assert_eq!(w.raw_range(0, t.len()), Some((0, 23)));
        // not on a character boundary
        assert_eq!(win("é", "", "").raw_range(1, 2), None);
    }

    #[test]
    fn a_range_with_an_object_is_refused() {
        let w = win("see \u{FFFC} here ", "", "");
        assert_eq!(w.raw_range(0, 3), Some((0, 3)));
        assert_eq!(w.raw_range(2, 7), None);
    }

    #[test]
    fn the_selection_sits_between() {
        let w = win("ab ", "cd", " ef");
        assert_eq!(w.raw_range(3, 5), Some((3, 5)));
        assert_eq!(w.raw_range(5, 8), Some((5, 8)));
        assert_eq!(w.sel_end_raw(), Some(5));
        let mut cut = w.clone();
        cut.picked_cut = true;
        assert_eq!(cut.raw_range(5, 8), None);
        assert_eq!(cut.raw_range(0, 3), Some((0, 3)));
    }

    #[test]
    fn full_text_is_cut_to_the_limits() {
        let full: Vec<u16> = std::iter::repeat_n('x', 5000)
            .chain("😀".chars())
            .chain(std::iter::repeat_n('y', 1000))
            .map(|c| c as u32)
            .flat_map(|c| char::from_u32(c).unwrap().encode_utf16(&mut [0; 2]).to_vec())
            .collect();
        let at = 5000 + 2;
        let w = window_of_full(&full, at, at);
        assert_eq!(w.before.chars(), BEFORE_MAX);
        assert!(w.before.text.contains('😀'));
        assert_eq!(w.picked.chars(), 0);
        assert_eq!(w.after.chars(), AFTER_MAX);
        let sel = window_of_full(&full, 10, 4000);
        assert_eq!(sel.picked.chars(), PICKED_MAX);
        assert!(sel.picked_cut);
        // A caret in the middle of a surrogate pair moves to its start.
        let mid = window_of_full(&full, 5001, 5001);
        assert!(!mid.before.text.contains('😀'));
    }

    #[test]
    fn rtl_is_read_from_the_last_letters() {
        assert!(is_rtl_text("hello שלום"));
        assert!(!is_rtl_text("שלום hello"));
        assert!(!is_rtl_text("123 "));
    }

    #[test]
    fn digest_tells_texts_apart_and_never_shows_them() {
        assert_ne!(win("a", "", "b").digest(), win("ab", "", "").digest());
        assert!(!format!("{:?}", win("secret", "", "")).contains("secret"));
    }

    #[test]
    fn step_modes_are_found_from_a_move() {
        let u = units("a\r\n😀b");
        assert_eq!(StepMode::CodePoint.count(&u), 5);
        assert_eq!(StepMode::Unit.count(&u), 6);
        assert_eq!(StepMode::CodePointCrlfOne.count(&u), 4);
        assert_eq!(StepMode::UnitCrlfOne.count(&u), 5);
        assert_eq!(StepMode::detect(&u, 6), StepMode::Unit);
        assert_eq!(StepMode::detect(&u, 4), StepMode::CodePointCrlfOne);
        assert_eq!(StepMode::detect(&units("plain"), 5), StepMode::CodePoint);
        assert_eq!(StepMode::detect(&units("plain"), 99), StepMode::CodePoint);
    }

    #[test]
    fn steps_from_the_caret() {
        let w = win("ab\r\ncd ", "", "ef");
        let caret = w.caret_raw();
        assert_eq!(caret, 7);
        assert_eq!(w.steps(StepMode::CodePoint, caret, 4), Some(-3));
        assert_eq!(w.steps(StepMode::CodePointCrlfOne, caret, 0), Some(-6));
        assert_eq!(w.steps(StepMode::CodePoint, caret, 9), Some(2));
        assert_eq!(w.steps(StepMode::CodePoint, caret, 10), None);
        assert_eq!(w.raw_units(2, 4), Some(units("\r\n")));
    }
}
