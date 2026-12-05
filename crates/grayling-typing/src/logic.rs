//! Word suggestions, the rules without a state: when to ask, what to send, what typing the grey letters does to what shows, what Tab
//! and → take, which words were typed wrong and where they stand. A port of `logic.ts`: each rule is a plain function a test can run;
//! [`crate::controller::Suggester`] keeps the state of one text box and calls them.
//!
//! **Offsets are bytes.** The TypeScript counts UTF-16 units; here every offset into a text (the length of the text before the caret,
//! a [`Spot`], where a mark stands) is a byte offset into UTF-8 and always on a character boundary. Lengths that the person sees
//! count characters (code points), as the TypeScript's `Array.from` does: [`TYPED_MAX`], the keystrokes saved, [`MAX_CHARS`],
//! [`AFTER_MAX`], [`LEFT_MAX`]. The one place that is still in UTF-16 units is [`Fix::back`], which the engine counts so; the
//! controller converts it ([`back_to_byte`]).
//!
//! **Regular expressions** of the TypeScript became predicates: [`is_word`] is `[\p{L}\p{N}\p{M}'’]` and [`is_space`] is
//! ECMAScript's `\s` (it has U+FEFF and not U+0085, which `char::is_whitespace` has the other way round).

use crate::types::{Answer, BINS, COUNT_KEYS, Counts, Judged, PLANS, Plan, Request, State, Surface, USAGE_CAP, Want, Where};
use std::collections::HashSet;
use unicode_general_category::{GeneralCategory as Gc, get_general_category};

pub use crate::types::Fix;

// ---- characters

/// ECMAScript's `\s`: white space and line terminators (U+FEFF is one, U+0085 is not).
pub fn is_space(c: char) -> bool {
    matches!(c,
        '\u{9}'..='\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// `[\p{L}\p{N}\p{M}]`: a letter, number or mark of any script.
pub fn is_lnm(c: char) -> bool {
    use Gc::*;
    matches!(
        get_general_category(c),
        UppercaseLetter
            | LowercaseLetter
            | TitlecaseLetter
            | ModifierLetter
            | OtherLetter
            | DecimalNumber
            | LetterNumber
            | OtherNumber
            | NonspacingMark
            | SpacingMark
            | EnclosingMark
    )
}

/// A letter, digit or mark of any script, or an apostrophe inside a word.
pub fn is_word(c: char) -> bool {
    is_lnm(c) || c == '\'' || c == '’'
}

fn word_opt(c: Option<char>) -> bool {
    c.is_some_and(is_word)
}

fn last_char(s: &str) -> Option<char> {
    s.chars().next_back()
}

fn first_char(s: &str) -> Option<char> {
    s.chars().next()
}

/// Whether a text ends in white space (`/\s$/`).
fn ends_in_space(s: &str) -> bool {
    last_char(s).is_some_and(is_space)
}

/// The characters of a text, as a person counts them (an emoji or a letter with its accents is one).
pub fn char_count(s: &str) -> usize {
    s.chars().count()
}

/// How much of each text goes to the engine (its last characters).
pub const MAX_CHARS: usize = 2000;

/// The last `n` characters of a text.
pub fn tail(s: &str, n: usize) -> &str {
    if n == 0 {
        return "";
    }
    match s.char_indices().rev().nth(n - 1) {
        Some((i, _)) => &s[i..],
        None => s,
    }
}

/// The first `n` characters of a text.
pub fn head(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

// ---- the box

/// Where a text box is, as the settings name the places: message boxes, documents, notes, other boxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Chat,
    Docs,
    Notes,
    Other,
}

/// What the engine is asked for in each place.
pub fn surface_of(p: Place) -> Surface {
    match p {
        Place::Chat => Surface::Chat,
        Place::Docs => Surface::Doc,
        Place::Notes | Place::Other => Surface::Text,
    }
}

/// What the state of a text box is, as far as asking goes: the text before the caret and after it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Field {
    pub before: String,
    pub after: String,
    /// Some text is selected (there is no caret to suggest at).
    pub selected: bool,
    /// The selected text, when neither `before` nor `after` holds it.
    pub picked: Option<String>,
    /// An input method (Japanese, Chinese, an accent key…) is composing.
    pub composing: bool,
    /// Which box it is, where one editor holds many (Docs: a paragraph): another box is never "typing more".
    pub id: Option<String>,
}

impl Field {
    /// A box with a collapsed caret between `before` and `after`.
    pub fn new(before: impl Into<String>, after: impl Into<String>) -> Field {
        Field { before: before.into(), after: after.into(), ..Field::default() }
    }

    /// The caret: a byte offset into [`text_of`].
    pub fn caret(&self) -> usize {
        self.before.len()
    }
}

/// The whole text of a box: what is before the caret, selected, and after it. Offsets ([`Spot`]) are into this.
pub fn text_of(f: &Field) -> String {
    let mut t = String::with_capacity(f.before.len() + f.picked.as_ref().map_or(0, String::len) + f.after.len());
    t.push_str(&f.before);
    if let Some(p) = &f.picked {
        t.push_str(p);
    }
    t.push_str(&f.after);
    t
}

/// What goes with the text before the caret: the reply being answered, the document before the paragraph, the session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Context {
    pub reply: Option<String>,
    pub prev: Option<String>,
    pub doc: Option<String>,
    pub session: Option<String>,
}

/// The switches that decide whether to ask in a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gate {
    pub enabled: bool,
    /// The engine's state (`None`: not known yet).
    pub state: Option<State>,
    pub places: Where,
    /// A switch of the host: Settings → Show in this program (the browser's one in the TypeScript).
    pub browser: bool,
    /// Suggest inside a text too (more text after the caret on its line).
    pub mid_text: bool,
    /// Mark a word typed wrong and show the right one.
    pub fix_typos: bool,
    /// Put a space after a word that Tab or → takes, as a phone's keyboard does, and take it back when punctuation is typed next.
    pub space_after: bool,
}

impl Gate {
    /// Everything on, the engine ready.
    pub const ON: Gate = Gate {
        enabled: true,
        state: Some(State::Ready),
        places: Where::ALL,
        browser: true,
        mid_text: true,
        fix_typos: true,
        space_after: true,
    };
}

/// Whether suggestions show in `place` at all: on, set up (or loading), the place on in the settings, and the host's switch on.
pub fn allowed(g: &Gate, place: Place) -> bool {
    if !g.enabled || !g.browser {
        return false;
    }
    if g.state != Some(State::Ready) && g.state != Some(State::Starting) {
        return false;
    }
    match place {
        Place::Chat => g.places.chat,
        Place::Docs => g.places.docs,
        Place::Notes => g.places.notes,
        Place::Other => g.places.other,
    }
}

/// The rest of a line after the caret is only whitespace (or nothing): the grey text would sit on no other text.
fn line_ends(after: &str) -> bool {
    // /^[ \t]*(\r?\n|$)/
    let rest = after.trim_start_matches([' ', '\t']);
    rest.is_empty() || rest.starts_with('\n') || rest.starts_with("\r\n")
}

/// Whether the caret is where a word could be suggested, whatever stands after it: collapsed, not mid-composition, some text before it,
/// right after a letter (the end of a word) or after whitespace (a new word), and not in an @file, a /command or an address.
fn word_place(f: &Field) -> bool {
    if f.selected || f.composing || !f.before.chars().any(|c| !is_space(c)) {
        return false;
    }
    let Some(c) = last_char(&f.before) else { return false };
    // A file or command being picked from the box's @ and / menus, or an address, is not a word to complete.
    let token = f.before.rsplit(is_space).next().unwrap_or("");
    if !token.is_empty() && (token.starts_with('@') || token.starts_with('/') || token.contains("://")) {
        return false;
    }
    is_space(c) || is_word(c)
}

/// Whether the caret is where a suggestion makes sense: collapsed, not mid-composition, nothing more on its line (the grey text would
/// sit on top of it), and right after a letter (the end of a word) or after whitespace (a new word). After punctuation or nothing at
/// all there is no word to suggest, nor in an @file, a /command or an address.
pub fn at_word_end(f: &Field) -> bool {
    word_place(f) && line_ends(&f.after)
}

/// Where a suggestion goes at the caret: `End` (grey text after it: nothing more on the line) or `Mid` (a chip over the caret).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    End,
    Mid,
}

/// Where a suggestion goes at the caret, or `None`. Inside a text only after typing there (`typed`), and never before a letter of the
/// same word, unless the caret was put right before that word to put a new one in (`seam`).
pub fn spot_of(f: &Field, typed: bool, seam: bool) -> Option<Slot> {
    if at_word_end(f) {
        return Some(Slot::End);
    }
    if !typed || line_ends(&f.after) || !word_place(f) {
        return None;
    }
    if word_opt(first_char(&f.after)) && !seam {
        return None;
    }
    Some(Slot::Mid)
}

/// What the caret's place is, inside a text: the text before and after it when it came there, whether a new word is being put in before
/// the word that follows (`seam`: whitespace or nothing before the caret, a letter after it), and whether something was typed there (or
/// Tab took a suggestion) since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceState {
    pub before: String,
    pub after: String,
    pub id: Option<String>,
    pub seam: bool,
    pub typed: bool,
}

/// Whether a new word is about to be put in before the word that follows the caret.
pub fn seam_of(f: &Field) -> bool {
    (f.before.is_empty() || ends_in_space(&f.before)) && word_opt(first_char(&f.after))
}

fn place_at(f: &Field, typed: bool) -> PlaceState {
    PlaceState { before: f.before.clone(), after: f.after.clone(), id: f.id.clone(), seam: seam_of(f), typed }
}

/// The caret's place after a change from `prev` to `cur`: the same while the text after the caret and the id stay, and the text before
/// still begins as it did when the caret came there; typing there (`grown`: 1 to [`TYPED_MAX`] characters) or Tab makes it typed. Any
/// other change (a caret move, Backspace, another box) starts over.
pub fn place_of(p: Option<&PlaceState>, prev: Option<&Field>, cur: &Field, grown: bool, tab: bool) -> PlaceState {
    match p {
        Some(p) if p.after == cur.after && p.id == cur.id && cur.before.starts_with(&p.before) && !backspaced(prev, cur) => {
            if p.typed || !(grown || tab) { p.clone() } else { PlaceState { typed: true, ..p.clone() } }
        }
        _ => place_at(cur, false),
    }
}

// ---- what is sent

fn base_request(place: Place, f: &Field, ctx: &Context, client: &str) -> Request {
    let mut r = Request {
        surface: surface_of(place),
        text: tail(&f.before, MAX_CHARS).to_string(),
        client: Some(client.to_string()),
        ..Request::default()
    };
    let some = |s: &Option<String>| s.as_ref().filter(|s| !s.is_empty()).map(|s| tail(s, MAX_CHARS).to_string());
    if place == Place::Chat {
        r.reply = some(&ctx.reply);
        r.prev = some(&ctx.prev);
        r.session = ctx.session.clone().filter(|s| !s.is_empty());
    } else if place == Place::Docs {
        r.doc = some(&ctx.doc);
    }
    r
}

/// What goes to the engine for a text box in `place` (chat: with the reply it answers and the earlier message).
pub fn request_of(place: Place, f: &Field, ctx: &Context, client: &str) -> Request {
    base_request(place, f, ctx, client)
}

/// The most characters after the caret that go to the engine.
pub const AFTER_MAX: usize = 300;

/// What goes to the engine for a suggestion inside a text: the same, with the text after the caret (and `apart` when a new word is put
/// in before the next one).
pub fn mid_request_of(place: Place, f: &Field, ctx: &Context, client: &str, seam: bool) -> Request {
    let mut r = request_of(place, f, ctx, client);
    r.after = Some(head(&f.after, AFTER_MAX).to_string());
    if seam {
        r.apart = true;
    }
    r
}

/// What goes to the engine to check a word alone: the text before the caret, and what follows when a word goes on after it or more
/// text stands on the line.
pub fn fix_request_of(place: Place, f: &Field, ctx: &Context, client: &str) -> Request {
    let mut r = request_of(place, f, ctx, client);
    r.want = Some(Want::Fix);
    if !f.after.is_empty() && (word_opt(first_char(&f.after)) || !line_ends(&f.after)) {
        r.after = Some(head(&f.after, AFTER_MAX).to_string());
    }
    r
}

// ---- what shows

/// What shows after the caret: the rest of the word being typed (or a whole next word), and the word after it, dimmer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grey {
    pub word: String,
    pub next: String,
}

impl Grey {
    pub fn new(word: impl Into<String>, next: impl Into<String>) -> Grey {
        Grey { word: word.into(), next: next.into() }
    }
}

/// What an answer shows: nothing when it says not to (or has nothing), `word` when `show`, `next` also when `show_next`.
pub fn grey_of(r: Option<&Answer>) -> Option<Grey> {
    let r = r.filter(|r| r.show)?;
    let word = r.word.clone();
    let next = if r.show_next { r.next.clone() } else { String::new() };
    if word.is_empty() && next.is_empty() { None } else { Some(Grey { word, next }) }
}

/// What shows right after whitespace that was typed: never more whitespace (a second space). The grey text loses the whitespace it
/// begins with, and when the word itself is empty the next word becomes the word.
pub fn after_space(g: Option<Grey>, before: &str) -> Option<Grey> {
    let g = g?;
    if !ends_in_space(before) {
        return Some(g);
    }
    let mut word = g.word.trim_start_matches(is_space).to_string();
    let mut next = g.next;
    if word.is_empty() {
        word = next.trim_start_matches(is_space).to_string();
        next = String::new();
    }
    if word.is_empty() && next.is_empty() { None } else { Some(Grey { word, next }) }
}

/// Whether two things to show read the same (an answer that only repeats what is on screen changes nothing).
pub fn same_grey(a: Option<&Grey>, b: Option<&Grey>) -> bool {
    let k = |g: Option<&Grey>| g.map(|g| format!("{}{}", g.word, g.next)).unwrap_or_default();
    k(a) == k(b)
}

/// What typing leaves of what shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Consumed {
    /// The letters differ (a new request, then).
    Mismatch,
    /// All of it has been typed.
    All,
    /// What is left. Once the rest of the word is typed the next word shows as it is; once its first letters are typed it is the word
    /// being typed, in the word's grey.
    Rest(Grey),
}

/// What typing `typed` leaves of what shows: the letters it shows are used up, with no new request.
pub fn consume(g: &Grey, typed: &str) -> Consumed {
    if typed.is_empty() {
        return Consumed::Rest(g.clone());
    }
    let all = format!("{}{}", g.word, g.next);
    if !all.starts_with(typed) {
        return Consumed::Mismatch;
    }
    let rest = &all[typed.len()..];
    if rest.is_empty() {
        return Consumed::All;
    }
    if typed.len() > g.word.len() {
        return Consumed::Rest(Grey { word: rest.to_string(), next: String::new() });
    }
    let w = g.word.len() - typed.len();
    Consumed::Rest(Grey { word: rest[..w].to_string(), next: rest[w..].to_string() })
}

/// What Tab takes: the text to put in, and what shows after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taken {
    /// The text to put in, with the space after it when `space`.
    pub insert: String,
    pub grey: Option<Grey>,
    /// The last character of `insert` is the space added after the word.
    pub space: bool,
}

/// What Tab takes: the word, and the next word becomes the one shown (the word's grey); with no word left, the next word.
pub fn take_word(g: &Grey) -> Taken {
    if !g.word.is_empty() {
        return Taken {
            insert: g.word.clone(),
            grey: if g.next.is_empty() { None } else { Some(Grey { word: g.next.clone(), next: String::new() }) },
            space: false,
        };
    }
    Taken { insert: g.next.clone(), grey: None, space: false }
}

/// What → at the end of the text takes: the word, a single space, the next word.
pub fn take_all(g: &Grey) -> String {
    if g.next.starts_with(is_space) {
        format!("{} {}", g.word, g.next.trim_start_matches(is_space))
    } else {
        format!("{}{}", g.word, g.next)
    }
}

// ---- a space after a word that Tab takes

/// Whether `lang` (the engine's, as ISO 639-3 or 639-1) is one of the languages written without spaces between words: `zho`, `cmn`,
/// `yue`, `jpn`, `tha`, `lao`, `khm`, `mya` and their two-letter forms.
fn lang_is(lang: &str, codes: &[&str]) -> bool {
    let l = lang.to_ascii_lowercase();
    codes.iter().any(|c| l.strip_prefix(c).is_some_and(|rest| !rest.starts_with(|x: char| x.is_ascii_lowercase())))
}

/// Whether text in the language the engine answered with (`lang`, when it gave one) is written with spaces between words.
pub fn spaced_lang(lang: Option<&str>) -> bool {
    !lang.is_some_and(|l| lang_is(l, &["zho", "cmn", "yue", "jpn", "tha", "lao", "khm", "mya", "zh", "ja", "th", "lo", "km", "my"]))
}

/// French puts a space before `; : ! ?`.
pub fn is_french(lang: Option<&str>) -> bool {
    lang.is_some_and(|l| lang_is(l, &["fra", "fr"]))
}

/// Whether a character belongs to a script written without spaces (Han, kana, Thai, Lao, Khmer, Burmese).
fn unspaced_script(c: char) -> bool {
    matches!(c as u32,
        0x1000..=0x109f | 0x0e00..=0x0eff | 0x1780..=0x17ff | 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x2fa1f)
}

/// What is known where Tab or → takes text: the box (the text before and after the caret), the language of the answer, and the setting.
#[derive(Debug, Clone, Copy)]
pub struct TakeCtx<'a> {
    pub before: &'a str,
    pub after: &'a str,
    pub lang: Option<&'a str>,
    pub space_after: bool,
}

/// The characters that end a text a space was added after: typing one of them takes the space back.
const TAKE_BACK: [char; 14] = ['.', ',', ';', ':', '!', '?', ')', ']', '}', '…', '%', '\'', '’', '-'];

/// Whether a character after the caret is one that closes or ends a word, so that no space goes before it.
fn closes_word(c: char) -> bool {
    is_space(c) || TAKE_BACK.contains(&c)
}

/// Whether one space goes after the text `inserted` that Tab or → puts in at the caret: the setting is on; it ends in a letter, a digit
/// or one of `. , ! ? ; :`; what follows the caret on its line is not whitespace or a closing character; the text is written with
/// spaces (the language, and a space before the caret once the word is in, unless it is the first word of the box).
pub fn wants_space(inserted: &str, c: &TakeCtx) -> bool {
    let Some(last) = last_char(inserted).filter(|_| c.space_after) else { return false };
    if !(is_lnm(last) || ".,!?;:".contains(last)) || unspaced_script(last) {
        return false;
    }
    if let Some(next) = first_char(c.after)
        && !matches!(next, '\r' | '\n')
        && closes_word(next)
    {
        return false;
    }
    if !spaced_lang(c.lang) {
        return false;
    }
    // The word being typed (letters of a script written with spaces) is the first of the box when only whitespace stands before it.
    let stem = c.before.len() - c.before.trim_end_matches(|x| is_word(x) && !unspaced_script(x)).len();
    let first = !c.before[..c.before.len() - stem].chars().any(|x| !is_space(x));
    first || c.before.chars().chain(inserted.chars()).any(is_space)
}

/// What Tab (`all` false: the word, and the next word becomes the one shown) or → at the end of the text (`all`: the word, the next
/// word, nothing left to show) takes, with a space after it when `c` says so; the next word then shows without the space it begins
/// with, as it does after a space that was typed. Without `c`, no space is added.
pub fn take(g: &Grey, all: bool, c: Option<&TakeCtx>) -> Taken {
    let t = if all { Taken { insert: take_all(g), grey: None, space: false } } else { take_word(g) };
    match c {
        Some(c) if wants_space(&t.insert, c) => Taken { grey: after_space(t.grey, " "), insert: format!("{} ", t.insert), space: true },
        _ => t,
    }
}

/// The characters that take an added space back now, for text in the language `lang` (all of [`TAKE_BACK`], but `; : ! ?` in French).
pub fn take_back_chars(lang: Option<&str>) -> String {
    TAKE_BACK.iter().filter(|c| !(is_french(lang) && ";:!?".contains(**c))).collect()
}

/// Whether the characters typed right after an added space take it back (`;`, `:`, `!` and `?` do not in French, which puts a space
/// before them).
pub fn takes_back(typed: &str, lang: Option<&str>) -> bool {
    let mut it = typed.chars();
    let (Some(c), None) = (it.next(), it.next()) else { return false };
    TAKE_BACK.contains(&c) && !(is_french(lang) && ";:!?".contains(c))
}

/// What was typed between two states of a box, when the text after the caret did not change and the text before it only grew: that
/// growth ("" when nothing changed). `None` when it is anything else (Backspace, a paste over a selection, a caret move, a different
/// text).
pub fn typed_between<'a>(prev: Option<&Field>, cur: &'a Field) -> Option<&'a str> {
    let prev = prev?;
    if prev.after != cur.after || prev.id != cur.id {
        return None;
    }
    if !cur.before.starts_with(&prev.before) {
        return None;
    }
    Some(&cur.before[prev.before.len()..])
}

/// Whether the caret is just after whitespace: a new word begins here (Esc's hiding lasts until it does).
pub fn starts_word(f: &Field) -> bool {
    ends_in_space(&f.before)
}

// ---- what suggestions did: counts only, never any text

/// No counts.
pub fn no_counts() -> Counts {
    Counts::default()
}

/// The counts of a suggestion shown inside a text, in the keys of its own (the characters typed are the box's, not the suggestion's).
pub fn to_mid(c: &Counts) -> Counts {
    Counts {
        shown: 0,
        taken: 0,
        typed_through: 0,
        wrong: 0,
        saved: 0,
        mid_shown: c.mid_shown + c.shown,
        mid_taken: c.mid_taken + c.taken,
        mid_through: c.mid_through + c.typed_through,
        mid_wrong: c.mid_wrong + c.wrong,
        mid_saved: c.mid_saved + c.saved,
        ..*c
    }
}

/// `a` and `b` added up.
pub fn add_counts(a: &Counts, b: &Counts) -> Counts {
    let (x, y) = (a.to_array(), b.to_array());
    let mut out = [0; COUNT_KEYS];
    for i in 0..COUNT_KEYS {
        out[i] = x[i] + y[i];
    }
    Counts::from_array(out)
}

/// Whether any count is more than 0.
pub fn has_counts(c: &Counts) -> bool {
    c.to_array().iter().any(|&n| n > 0)
}

/// `c` cut into pieces the engine accepts: no count above `cap` in any one (the rest goes in the next piece). Nothing for no counts.
pub fn split_counts(c: &Counts, cap: u64) -> Vec<Counts> {
    let mut out = Vec::new();
    let mut left = c.to_array();
    while left.iter().any(|&n| n > 0) {
        let mut piece = [0; COUNT_KEYS];
        for k in 0..COUNT_KEYS {
            piece[k] = left[k].min(cap);
            left[k] -= piece[k];
        }
        out.push(Counts::from_array(piece));
    }
    out
}

/// [`split_counts`] with the cap one batch may hold ([`USAGE_CAP`]).
pub fn split_counts_default(c: &Counts) -> Vec<Counts> {
    split_counts(c, USAGE_CAP)
}

/// The most characters one change of a box may add and still be counted as typing (more is a paste or dictation).
pub const TYPED_MAX: usize = 4;

/// What a change that grew the text before the caret by `typed` (`None` or "": not a growth) adds to the characters typed: 1 to 4, else 0.
pub fn typed_chars(typed: Option<&str>) -> u64 {
    let Some(t) = typed.filter(|t| !t.is_empty()) else { return 0 };
    let n = char_count(t);
    if n <= TYPED_MAX { n as u64 } else { 0 }
}

/// The keystrokes one Tab or → saved: the characters it inserted, minus the key pressed (never below 0).
pub fn saved_by(inserted: &str) -> u64 {
    char_count(inserted).saturating_sub(1) as u64
}

/// What Tab or → did to the counts: the words taken (→ takes the word and the next: two), and the keystrokes saved by what it inserted.
pub fn taken_counts(g: &Grey, insert: &str, all: bool) -> Counts {
    let words = if all && !g.word.is_empty() && !g.next.is_empty() { 2 } else { 1 };
    // A second word taken without ever being the grey word was shown too (dimmer), so right is never more than shown.
    Counts { taken: words, shown: words - 1, saved: saved_by(insert), ..Counts::default() }
}

/// What typing did to the suggestion showing: nothing, its words typed through, or something else typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Typed {
    /// The words of what showed that the typing completed (0 to 2: the word, and the next one).
    pub through: u64,
    /// The next word became the grey word because of it: a new suggestion (so `shown` goes up).
    pub fresh: bool,
    /// Something other than what showed was typed.
    pub wrong: bool,
}

/// The verdict on typing `typed` (a growth of the text before the caret) while `g` showed: the letters it shows used up are right once
/// a whole word is typed (its last letter, or the space after it, typed in the same change); a letter that differs is wrong. The unit
/// is the word, or the next word when the word is empty (it is all that shows).
pub fn judge_typed(g: &Grey, typed: &str) -> Typed {
    if consume(g, typed) == Consumed::Mismatch {
        return Typed { through: 0, fresh: false, wrong: true };
    }
    let n = char_count(typed);
    let w = char_count(&g.word);
    let all = w + char_count(&g.next);
    if w == 0 {
        return Typed { through: u64::from(n >= all), fresh: false, wrong: false };
    }
    if n < w {
        return Typed { through: 0, fresh: false, wrong: false };
    }
    if g.next.is_empty() {
        return Typed { through: 1, fresh: false, wrong: false };
    }
    // The word is done and the next one is now the word being typed (or is typed too).
    Typed { through: if n >= all { 2 } else { 1 }, fresh: true, wrong: false }
}

/// Whether `cur` is `prev` with some characters just before the caret deleted (Backspace, or Ctrl+Backspace), nothing else changed.
pub fn backspaced(prev: Option<&Field>, cur: &Field) -> bool {
    prev.is_some_and(|p| p.after == cur.after && p.id == cur.id && cur.before.len() < p.before.len() && p.before.starts_with(&cur.before))
}

// ---- judging guesses, shown or not: counts by how sure they were (never any text)

/// A guess at the word being typed: what the box was when it was asked, the letters guessed after the caret, and how sure.
#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    pub base: Field,
    pub word: String,
    pub plan: Plan,
    pub conf: f64,
}

/// The guess an answer about `base` holds, shown or not: the letters of the word (without the space already typed) and how sure. `None`
/// when it has no word, no plan or no confidence (there is nothing to judge).
pub fn guess_of(base: &Field, r: Option<&Answer>) -> Option<Guess> {
    let r = r?;
    let plan = r.plan?;
    // (A number that is no number is no confidence.)
    if r.conf.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return None;
    }
    let mut word = r.word.as_str();
    if ends_in_space(&base.before) {
        word = word.trim_start_matches(is_space);
    }
    if word.trim_matches(is_space).is_empty() {
        return None;
    }
    Some(Guess { base: base.clone(), word: word.to_string(), plan, conf: r.conf })
}

/// Whether the guess `word` was right, from what was typed since it was asked (`typed`): `Some(true)` once the word is typed and
/// something that ends it (a space, punctuation) follows; `Some(false)` once the person finished another word; `None` while they are
/// still typing it.
pub fn verdict_of(word: &str, typed: &str) -> Option<bool> {
    if let Some(rest) = typed.strip_prefix(word) {
        let c = first_char(rest)?;
        // (A guess that ends in punctuation has ended the word itself.)
        return Some(!is_word(c) || !word_opt(last_char(word)));
    }
    // The first character that differs (by characters, where the TypeScript compared UTF-16 units).
    let mut i = typed.len();
    let mut w = word.chars();
    for (k, c) in typed.char_indices() {
        if w.next() != Some(c) {
            i = k;
            break;
        }
    }
    if i == typed.len() {
        return None;
    }
    if typed[i..].chars().any(|c| !is_word(c)) { Some(false) } else { None }
}

/// The bin a confidence falls in (0..1 cut in [`BINS`] equal parts).
pub fn bin_of(conf: f64) -> usize {
    let i = (conf * BINS as f64).floor();
    if i.is_nan() { 0 } else { i.max(0.0).min((BINS - 1) as f64) as usize }
}

/// One judged guess added to the counts (a bin never past what one request may send).
pub fn add_verdict(j: &mut Judged, plan: Plan, conf: f64, right: bool) {
    let b = j.bins_mut(plan);
    let i = bin_of(conf);
    if b.total[i] >= USAGE_CAP {
        return;
    }
    b.total[i] += 1;
    if right {
        b.right[i] += 1;
    }
}

/// `add` put into `into` (a batch that could not be sent, joining the next).
pub fn merge_judged(into: &mut Judged, add: &Judged) {
    for plan in PLANS {
        let Some(a) = add.get(plan) else { continue };
        let b = into.bins_mut(plan);
        for i in 0..BINS {
            let n = a.total[i].min(USAGE_CAP.saturating_sub(b.total[i]));
            b.total[i] += n;
            b.right[i] += a.right[i].min(n);
        }
    }
}

/// Whether any guess was judged.
pub fn has_judged(j: &Judged) -> bool {
    PLANS.iter().any(|&p| j.get(p).is_some_and(|b| b.total.iter().any(|&n| n > 0)))
}

/// A share as a whole percent (0 when there is nothing to divide by).
fn percent(part: u64, whole: u64) -> u64 {
    if whole > 0 { (100.0 * part as f64 / whole as f64).round() as u64 } else { 0 }
}

/// The numbers a settings page shows for a set of counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub saved: u64,
    pub saved_share: u64,
    pub right: u64,
    pub judged: u64,
    pub right_share: u64,
    pub taken: u64,
}

/// The numbers a settings page shows for a set of counts: keystrokes saved and their share of the typing, suggestions right of those
/// judged (at the end of a text and inside it together).
pub fn summarise(c: &Counts) -> Summary {
    let taken = c.taken + c.mid_taken;
    let right = taken + c.typed_through + c.mid_through;
    let judged = right + c.wrong + c.mid_wrong;
    let saved = c.saved + c.mid_saved;
    Summary { saved, saved_share: percent(saved, c.typed_chars + saved), right, judged, right_share: percent(right, judged), taken }
}

// ---- words typed wrong

/// A word typed wrong that was found, and the right one.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub typed: String,
    pub word: String,
    pub conf: f64,
    /// The word was still being typed when it was found: it may have gone on since by a few letters.
    pub open: bool,
    /// The up to [`LEFT_MAX`] characters before the word where it was found: a mark is kept by its words, not by its place.
    pub left: String,
    /// A counter: later marks are newer. It is also what names a mark (the controller gives each its own).
    pub at: u64,
    /// Which box of an editor it was found in (Docs: a paragraph).
    pub id: Option<String>,
}

/// A word typed wrong that stands in the box, for whoever joins such words into a set ([`crate::Suggester::typo_fixes`]).
#[derive(Debug, Clone, PartialEq)]
pub struct TypoFix {
    /// The mark's name ([`Mark::at`]).
    pub at: u64,
    /// Where it stands, as bytes of the box's text (before + picked + after).
    pub start: usize,
    pub end: usize,
    /// The word as typed, and the word to put in its place.
    pub typed: String,
    pub word: String,
    /// The word was still being typed when it was found.
    pub open: bool,
}

/// A stretch of the text (before + after the caret): byte offsets of its characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    pub start: usize,
    pub end: usize,
}

/// The chip over a mark: the stretch it stands on, the word as typed, the right word, and whether Tab puts it in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixView {
    pub start: usize,
    pub end: usize,
    pub typed: String,
    pub word: String,
    pub tab: bool,
}

/// What a text box shows, told to whoever draws it whenever any of it changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct View {
    pub grey: Option<Grey>,
    /// The grey word is a suggestion inside a text: a chip over the caret, not grey text after it.
    pub mid: bool,
    pub marks: Vec<Spot>,
    pub fix: Option<FixView>,
}

/// The most marks a box keeps (the oldest go).
pub const MARKS_MAX: usize = 20;
/// The characters kept before a mark's word.
pub const LEFT_MAX: usize = 16;
/// The letters an open mark's word may have gone on by.
pub const OPEN_MORE: usize = 3;
/// The most words typed after a mark for its chip to still show.
pub const CHIP_WORDS: usize = 6;

/// The `left` a mark found at `start` keeps: the up to [`LEFT_MAX`] characters before it.
pub fn left_of(text: &str, start: usize) -> String {
    let before = &text[..start];
    match before.char_indices().rev().nth(LEFT_MAX - 1) {
        Some((i, _)) => before[i..].to_string(),
        None => before.to_string(),
    }
}

/// Where a mark stands in a text: the first place where its word stands as a whole word (no letter on either side), with the text
/// before it ending as `left`; an open mark's word may go on by up to 3 letters. `None` when it stands nowhere now (the word was
/// changed, or what was before it).
pub fn find_mark(text: &str, m: &Mark) -> Option<Spot> {
    if m.typed.is_empty() {
        return None;
    }
    let mut from = 0;
    while let Some(k) = text.get(from..).and_then(|t| t.find(&m.typed)) {
        let i = from + k;
        // The next place to look from: one character on (matches may overlap).
        from = i + first_char(&text[i..]).map_or(1, char::len_utf8);
        if word_opt(last_char(&text[..i])) || !text[..i].ends_with(&m.left) {
            continue;
        }
        let mut end = i + m.typed.len();
        if m.open {
            for _ in 0..OPEN_MORE {
                match first_char(&text[end..]) {
                    Some(c) if is_word(c) => end += c.len_utf8(),
                    _ => break,
                }
            }
        }
        if !word_opt(first_char(&text[end..])) {
            return Some(Spot { start: i, end });
        }
    }
    None
}

/// A mark and where it stands.
#[derive(Debug, Clone, Copy)]
pub struct Placed<'a> {
    pub mark: &'a Mark,
    pub spot: Spot,
}

/// Where a stretch of `from` stands in `to`, the same text a change later: before the change as it was, after it moved along, and
/// nowhere (`None`) when the change touches it. What is drawn keeps to its words until the marks are looked for again.
pub fn move_spot(s: Spot, from: &str, to: &str) -> Option<Spot> {
    if from == to {
        return Some(s);
    }
    let (a, b) = (from.as_bytes(), to.as_bytes());
    let most = a.len().min(b.len());
    let mut p = 0;
    while p < most && a[p] == b[p] {
        p += 1;
    }
    if s.end <= p {
        return Some(s);
    }
    let mut q = 0;
    while q < most - p && a[a.len() - 1 - q] == b[b.len() - 1 - q] {
        q += 1;
    }
    if s.start >= a.len() - q {
        let move_by = |n: usize| (n + b.len()).checked_sub(a.len());
        Some(Spot { start: move_by(s.start)?, end: move_by(s.end)? })
    } else {
        None
    }
}

/// The marks that stand in a text, with their places (the others are gone).
pub fn place_marks<'a>(text: &str, marks: impl IntoIterator<Item = &'a Mark>) -> Vec<Placed<'a>> {
    marks.into_iter().filter_map(|mark| find_mark(text, mark).map(|spot| Placed { mark, spot })).collect()
}

fn newest<'a, 'b>(list: impl Iterator<Item = &'b Placed<'a>>) -> Option<Placed<'a>>
where
    'a: 'b,
{
    let mut best: Option<Placed<'a>> = None;
    for x in list {
        if best.is_none_or(|a| x.mark.at > a.mark.at) {
            best = Some(*x);
        }
    }
    best
}

/// The number of words in a text.
fn words_in(s: &str) -> usize {
    let mut n = 0;
    let mut inside = false;
    for c in s.chars() {
        let w = is_word(c);
        if w && !inside {
            n += 1;
        }
        inside = w;
    }
    n
}

/// Whether the caret has left a mark behind: a line break, or more than 6 words, stand between its end and the caret.
pub fn left_behind(text: &str, spot: Spot, caret: usize) -> bool {
    if spot.end >= caret {
        return false;
    }
    let gap = &text[spot.end..caret];
    gap.contains(['\r', '\n']) || words_in(gap) > CHIP_WORDS
}

/// The mark whose chip shows: the one the caret is in or at the end of (the newest if several), else the newest one before the caret
/// with at most 6 words after it and no line break between (`passed`: the `at` of the marks the caret has left, which show again only
/// when the caret is in them).
pub fn current_mark<'a>(list: &[Placed<'a>], text: &str, caret: usize, passed: Option<&HashSet<u64>>) -> Option<Placed<'a>> {
    if let Some(inside) = newest(list.iter().filter(|x| x.spot.start <= caret && caret <= x.spot.end)) {
        return Some(inside);
    }
    newest(
        list.iter().filter(|x| x.spot.end < caret && !passed.is_some_and(|p| p.contains(&x.mark.at)) && !left_behind(text, x.spot, caret)),
    )
}

/// Whether the caret is in a word or right after it: only characters that are no letters stand between the word's end and the caret.
pub fn caret_at_word(text: &str, spot: Spot, caret: usize) -> bool {
    caret >= spot.start && (caret <= spot.end || !text[spot.end..caret].chars().any(is_word))
}

/// Whether Tab is the chip's: the caret is in its word or right after it, or no grey word shows.
pub fn fix_owns_tab(text: &str, spot: Spot, caret: usize, grey_shows: bool) -> bool {
    !grey_shows || caret_at_word(text, spot, caret)
}

/// The chips a box shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chips {
    pub fix: Option<FixView>,
    pub mid: Option<Grey>,
}

/// The chips a box shows: one at a time, the one Tab is for, so that Tab never does what cannot be seen. A fix whose Tab is the grey
/// word's keeps its chip beside grey text at the end of a text, but gives way to a word suggested inside it.
pub fn chips_of(v: &View) -> Chips {
    let mid = if v.mid { v.grey.clone() } else { None };
    match (&v.fix, &mid) {
        (Some(fix), Some(_)) => {
            if fix.tab {
                Chips { fix: v.fix.clone(), mid: None }
            } else {
                Chips { fix: None, mid }
            }
        }
        _ => Chips { fix: v.fix.clone(), mid },
    }
}

/// The word a caret is in or at the ends of (a letter right before it or right after it): where it stands, or `None`.
pub fn word_around(text: &str, caret: usize) -> Option<Spot> {
    let (mut start, mut end) = (caret, caret);
    while let Some(c) = last_char(&text[..start]).filter(|&c| is_word(c)) {
        start -= c.len_utf8();
    }
    while let Some(c) = first_char(&text[end..]).filter(|&c| is_word(c)) {
        end += c.len_utf8();
    }
    if start == end { None } else { Some(Spot { start, end }) }
}

/// Whether a character that is no letter and no whitespace (punctuation, a closing bracket, a quote) was just typed right after a word.
pub fn punct_after_word(before: &str) -> bool {
    let Some(c) = last_char(before) else { return false };
    if is_space(c) || is_word(c) {
        return false;
    }
    word_opt(last_char(&before[..before.len() - c.len_utf8()]))
}

/// Whether a word has just ended before the caret: at most three characters that are no letters and no spaces stand after it.
pub fn word_ended(before: &str) -> bool {
    // /[\p{L}\p{N}\p{M}'’][^\p{L}\p{N}\p{M}\s]{1,3}$/u (the apostrophes are in the second set too: they are no letters)
    let other = |c: char| !is_lnm(c) && !is_space(c);
    let last: Vec<char> = before.chars().rev().take(4).collect();
    (1..=3).any(|k| last.len() > k && last[..k].iter().all(|&c| other(c)) && is_word(last[k]))
}

/// Whether a word and one space after it are what stands right before the caret.
pub fn space_after_word(before: &str) -> bool {
    let mut it = before.chars().rev();
    it.next().is_some_and(is_space) && it.next().is_some_and(is_word)
}

/// A box as if the caret were one character into the word it stands at the beginning of (so that this word is the one at the caret,
/// not the one before it).
pub fn into_word(f: &Field) -> Field {
    match first_char(&f.after) {
        Some(c) if is_word(c) && !word_opt(last_char(&f.before)) => {
            let mut before = f.before.clone();
            before.push(c);
            Field { before, after: f.after[c.len_utf8()..].to_string(), ..f.clone() }
        }
        _ => f.clone(),
    }
}

/// The words a caret rests at, remembered as the 16 characters before it and the word: the same word at the same place is asked about
/// once.
pub fn asked_key(text: &str, w: Spot) -> String {
    format!("{}\u{0}{}", left_of(text, w.start), &text[w.start..w.end])
}

/// The right word with the letters that differ from the typed word marked: outside the longest common prefix and suffix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    pub pre: String,
    pub mid: String,
    pub post: String,
}

/// The right word with the letters that differ from the typed word marked: outside the longest common prefix and suffix.
pub fn diff_letters(typed: &str, word: &str) -> Diff {
    let a: Vec<char> = typed.chars().collect();
    let b: Vec<char> = word.chars().collect();
    let mut p = 0;
    while p < a.len() && p < b.len() && a[p] == b[p] {
        p += 1;
    }
    let mut q = 0;
    while q < a.len() - p && q < b.len() - p && a[a.len() - 1 - q] == b[b.len() - 1 - q] {
        q += 1;
    }
    let s = |r: &[char]| r.iter().collect::<String>();
    Diff { pre: s(&b[..p]), mid: s(&b[p..b.len() - q]), post: s(&b[b.len() - q..]) }
}

/// Where a fix's word begins in `before`: `back` UTF-16 units before its end (the caret), as a byte offset. `None` when the engine's
/// count reaches back past the start of the text, is negative, or lands inside a character (an astral one is two units).
pub fn back_to_byte(before: &str, back: i64) -> Option<usize> {
    let mut left = usize::try_from(back).ok()?;
    let mut at = before.len();
    for c in before.chars().rev() {
        if left == 0 {
            break;
        }
        let u = c.len_utf16();
        if u > left {
            return None;
        }
        left -= u;
        at -= c.len_utf8();
    }
    if left == 0 { Some(at) } else { None }
}
