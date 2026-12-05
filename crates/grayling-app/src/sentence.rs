//! Whole sentences (docs/desktop.md, "Whole sentences"): when the person finishes a sentence the engine corrects it, and the changed words are
//! marked with a chip that Tab takes whole; on request (a shortcut, the tray) the last sentence is rewritten instead (Improve).
//!
//! Like [`grayling_typing::Suggester`] this is only a state: no threads, no I/O, no clock. The loop tells it the box as it was read
//! ([`Corrector::observe`]), a request for an Improve ([`Corrector::improve`]), an answer ([`Corrector::answered`]), and a key
//! ([`Corrector::take`], [`Corrector::dismiss`]); it answers with what to send or cancel ([`Act`]) and what shows ([`Corrector::view`]).
//!
//! What a sentence is: from the end of the sentence before (a sentence mark, its closing quotes and brackets, and a space) or a line break, or
//! the beginning of the box, up to its own mark. A request is made only when the person has just typed the mark and the space (or line break)
//! after it, with the caret right after them, and nothing else changed in the box; the answer is shown only while the box is still as it was
//! when asked. Typing on, moving the caret, a change of the text by anything else, hides it.
//!
//! Nothing here logs: the `Debug` of every type that holds text shows counts only.

use crate::link::{CorrectAsk, CorrectMode, CorrectReply, Correction};
use crate::system::{BoxState, SentenceChip, Span};
use grayling_typing::TypoFix;
use std::collections::VecDeque;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// The longest sentence asked about, in characters.
pub const SENTENCE_MAX: usize = 400;
/// The most of what stood before it that goes with it, in characters.
pub const BEFORE_MAX: usize = 300;
/// The most characters a read may have added for it to be taken as typing (a paste is not).
pub const GROWTH_MAX: usize = 24;
/// The most changes of one correction that are shown.
pub const EDITS_MAX: usize = 24;
/// The request ids of corrections begin here, so that they never meet those of suggestions.
pub const ID_BASE: u64 = 1 << 40;
/// The sentences remembered as asked about (by a hash), so that one is not asked about twice.
const DONE_MAX: usize = 64;

/// Marks that end a sentence, in the languages of the settings window and the others the models know.
fn is_mark(c: char) -> bool {
    matches!(
        c,
        '.' | '!'
            | '?'
            | '…'
            | '。'
            | '！'
            | '？'
            | '｡'
            | '।'
            | '॥'
            | '۔'
            | '؟'
            | '።'
            | '៕'
            | '။'
            | '\u{37E}'
            | '‼'
            | '⁇'
            | '⁈'
            | '⁉'
    )
}

/// Marks of languages written without spaces: a sentence ends with them whether or not a space follows.
fn is_wide_mark(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '｡')
}

/// Quotes and brackets that may close a sentence after its mark.
fn is_closer(c: char) -> bool {
    matches!(c, '"' | '\'' | '”' | '’' | '»' | '›' | ')' | ']' | '}' | '」' | '』' | '）' | '】')
}

/// Words whose full stop does not end a sentence (the last word before it, in lower case, with its inner dots).
const ABBREVIATIONS: [&str; 24] = [
    "dr", "mr", "mrs", "ms", "prof", "sr", "jr", "st", "vs", "e.g", "i.e", "eg", "ie", "cf", "fig", "no", "inc", "ltd", "approx", "al",
    "bzw", "ca", "z.b", "d.h",
];

/// Whether `before`, which a full stop follows, ends with an abbreviation.
fn abbreviation(before: &str) -> bool {
    let word: String = before.chars().rev().take_while(|c| c.is_alphabetic() || *c == '.').collect::<Vec<_>>().into_iter().rev().collect();
    ABBREVIATIONS.contains(&word.to_lowercase().as_str())
}

/// A sentence in the text before the caret.
#[derive(Clone, PartialEq, Eq)]
pub struct Sentence {
    /// Bytes of the text before the caret: from its first letter to its last character (its mark and what closes it, or the last word).
    pub start: usize,
    pub end: usize,
    /// It ends with a mark (and a space or a line break after it, the caret being right after that).
    pub ended: bool,
}

impl std::fmt::Debug for Sentence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sentence({}..{}, ended: {})", self.start, self.end, self.ended)
    }
}

/// The sentence that `before` ends with, when `need_mark` is true only one that is finished: its mark, and a space or a line break after it
/// (nothing is needed after a mark of a language written without spaces), and nothing else. With `need_mark` false the last sentence even when it has
/// no mark yet (Improve).
pub fn locate(before: &str, need_mark: bool) -> Option<Sentence> {
    let trimmed = before.trim_end();
    if trimmed.is_empty() {
        return None;
    }
    let ws = &before[trimmed.len()..];
    // The mark, under any quotes and brackets that close the sentence.
    let core = trimmed.trim_end_matches(is_closer);
    let mark = core.chars().next_back().filter(|c| is_mark(*c));
    let ended = match mark {
        Some(m) => !ws.is_empty() || is_wide_mark(m),
        None => false,
    };
    if need_mark {
        let m = mark?;
        if !ended {
            return None;
        }
        // A full stop after an abbreviation ("Dr.", "e.g.") ends nothing.
        if m == '.' && abbreviation(&core[..core.len() - 1]) {
            return None;
        }
    }
    // The start: after the last boundary before the mark: a mark (and closers) followed by a space, a wide mark, or a line break.
    let mut start = 0;
    for (i, c) in trimmed.char_indices() {
        let next = i + c.len_utf8();
        if c == '\n' || c == '\r' {
            start = next;
        } else if is_mark(c) {
            // Further marks and closers belong to it.
            let rest = &trimmed[next..];
            let tail = rest.trim_start_matches(|d: char| is_mark(d) || is_closer(d));
            let at = trimmed.len() - tail.len();
            let boundary = (tail.chars().next().is_some_and(char::is_whitespace) || (is_wide_mark(c) && !tail.is_empty()))
                && !(c == '.' && abbreviation(&trimmed[..i]));
            if boundary {
                start = at;
            }
        }
    }
    let skip = trimmed[start..].len() - trimmed[start..].trim_start().len();
    let start = start + skip;
    if start >= trimmed.len() {
        return None;
    }
    Some(Sentence { start, end: trimmed.len(), ended })
}

/// Whether a sentence is worth asking about: at least three letters, and two words or six letters.
fn worth(text: &str) -> bool {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    let words = text.split_whitespace().filter(|w| w.chars().any(char::is_alphabetic)).count();
    letters >= 3 && (words >= 2 || letters >= 6)
}

fn hash_of(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// The last `n` characters of `s`.
fn tail_chars(s: &str, n: usize) -> &str {
    let count = s.chars().count();
    if count <= n { s } else { &s[s.char_indices().nth(count - n).map_or(0, |(i, _)| i)..] }
}

/// What the loop is to do.
#[derive(Clone, PartialEq)]
pub enum Act {
    /// Send this to the host; its answer comes to [`Corrector::answered`] with the `id`.
    Ask { id: u64, ask: CorrectAsk },
    /// The request is no longer wanted.
    Cancel { id: u64 },
}

/// Never shows the sentence.
impl std::fmt::Debug for Act {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Act::Ask { id, ask } => write!(f, "Ask({id}, {} characters, {:?})", ask.text.chars().count(), ask.mode),
            Act::Cancel { id } => write!(f, "Cancel({id})"),
        }
    }
}

/// A request under way.
struct Out {
    id: u64,
    box_id: u64,
    /// The box as it was asked about (a space or a line break typed since is no change).
    before: String,
    after: String,
    sentence: Sentence,
    mode: CorrectMode,
}

/// Whether the box is still as it was when `before` and `after` of box `id` were seen: nothing but spaces and line breaks (a few) typed since.
/// Then `before` is brought up to date.
fn still(before: &mut String, after: &str, id: u64, b: &BoxState) -> bool {
    if id != b.id || after != b.after || !b.picked.is_empty() || b.composing || !b.before.starts_with(before.as_str()) {
        return false;
    }
    let grown = &b.before[before.len()..];
    if grown.chars().count() > 8 || !grown.chars().all(char::is_whitespace) {
        return false;
    }
    before.clone_from(&b.before);
    true
}

/// What shows: the chip and the marks, for the box as it was.
pub struct Showing {
    box_id: u64,
    before: String,
    after: String,
    /// The hash of the sentence as it was typed.
    hash: u64,
    pub chip: SentenceChip,
    /// The words that change, as bytes of the box's text (before + picked + after), without overlap and in order.
    pub marks: Vec<Span>,
    /// The words typed wrong (by the name of their marks) that Tab puts right with the rest, and Esc dismisses with it.
    pub typos: Vec<u64>,
    /// The marks of words the engine changed too: not joined, but dropped with the set on Esc, so no chip of that word comes back.
    covered: Vec<u64>,
}

/// One change of a sentence: bytes of the sentence, and what takes the place of them.
type Edit = (usize, usize, String);

/// A finished sentence, waiting for what the engine says and for the words typed wrong in it: what shows is worked out from it and from them
/// ([`Corrector::sync_typos`]).
struct Armed {
    box_id: u64,
    before: String,
    after: String,
    hash: u64,
    sentence: Sentence,
    /// The changes the engine's correction made (checked): none when it had nothing, or was not asked.
    edits: Vec<Edit>,
}

impl std::fmt::Debug for Showing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Showing({:?}, {} marks)", self.chip, self.marks.len())
    }
}

/// What Tab does: the bytes of the box's text to replace, and what goes in their place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Apply {
    pub start: usize,
    pub end: usize,
    pub with: String,
    /// An Improve: what goes in is the rewrite of the model, not the person's own words, and learning does not take it as typed.
    pub improve: bool,
}

/// The box as it was read last (to see that something was typed).
struct Seen {
    box_id: u64,
    before: String,
    after: String,
}

/// The sentences of one app, and what is done about them.
#[derive(Default)]
pub struct Corrector {
    counter: u64,
    seen: Option<Seen>,
    out: Option<Out>,
    showing: Option<Showing>,
    armed: Option<Armed>,
    /// A finished sentence with two or more words typed wrong is offered as one set, with no correction asked for.
    typo_sets: bool,
    /// The box `done` is about: another box starts it again.
    home: Option<u64>,
    /// Sentences (hashes) of that box asked about (never asked twice there), and those dismissed with Esc anywhere (never asked or shown again).
    done: VecDeque<u64>,
    dismissed: VecDeque<u64>,
}

impl std::fmt::Debug for Corrector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Corrector(out: {}, showing: {})", self.out.is_some(), self.showing.is_some())
    }
}

impl Corrector {
    pub fn new() -> Corrector {
        Corrector::default()
    }

    /// What shows now, if anything.
    pub fn view(&self) -> Option<&Showing> {
        self.showing.as_ref()
    }

    /// Whether a request is out.
    pub fn asking(&self) -> bool {
        self.out.is_some()
    }

    /// Forgets everything (the focus left, the setting went off, the host went): what is out is cancelled.
    pub fn reset(&mut self) -> Vec<Act> {
        self.seen = None;
        self.showing = None;
        self.armed = None;
        self.out.take().map(|o| Act::Cancel { id: o.id }).into_iter().collect()
    }

    fn next_id(&mut self) -> u64 {
        self.counter += 1;
        ID_BASE + self.counter
    }

    fn remember(list: &mut VecDeque<u64>, h: u64) {
        if !list.contains(&h) {
            if list.len() >= DONE_MAX {
                list.pop_front();
            }
            list.push_back(h);
        }
    }

    /// The box as it was read now. `on`: whole sentences are on and the loop reads; `can`: a sentence may be replaced in this box (not a text put
    /// together from keys, not a program where deleting around the caret fails). Returns what to send or cancel.
    pub fn observe(&mut self, b: &BoxState, on: bool, can: bool) -> Vec<Act> {
        let mut acts = Vec::new();
        let prev = self.seen.take();
        if !can || !(on || self.typo_sets) {
            return self.reset();
        }
        self.seen = Some(Seen { box_id: b.id, before: b.before.clone(), after: b.after.clone() });
        if self.home != Some(b.id) {
            self.home = Some(b.id);
            self.done.clear();
        }
        // What shows, or is asked for, is for the box as it was: any change ends it (but a space or a line break more).
        if let Some(s) = &mut self.showing
            && !still(&mut s.before, &s.after, s.box_id, b)
        {
            self.showing = None;
        }
        if let Some(a) = &mut self.armed
            && !still(&mut a.before, &a.after, a.box_id, b)
        {
            self.armed = None;
        }
        if let Some(o) = &mut self.out
            && !still(&mut o.before, &o.after, o.box_id, b)
        {
            acts.push(Act::Cancel { id: o.id });
            self.out = None;
        }
        // A sentence was just finished: typing (a few characters at the caret) that ends with a mark and a space, where the text did not.
        let typed = prev.as_ref().is_some_and(|p| {
            p.box_id == b.id
                && p.after == b.after
                && b.before.len() > p.before.len()
                && b.before.starts_with(&p.before)
                && b.before[p.before.len()..].chars().count() <= GROWTH_MAX
        });
        if typed
            && b.picked.is_empty()
            && !b.composing
            && let (Some(p), Some(s)) = (prev.as_ref(), locate(&b.before, true))
            && locate(&p.before, true).is_none()
        {
            if on {
                acts.extend(self.ask(b, s, CorrectMode::Fix));
            } else {
                acts.extend(self.out.take().map(|o| Act::Cancel { id: o.id }));
                self.armed = None;
                self.arm(b.id, &b.before, &b.after, s, Vec::new());
            }
        }
        acts
    }

    /// Whether finished sentences with two or more words typed wrong are offered as one set (the setting for words typed wrong).
    pub fn set_typo_sets(&mut self, on: bool) {
        self.typo_sets = on;
        if !on {
            self.armed = None;
        }
    }

    /// A finished sentence is waited on, for the words typed wrong in it to be joined with its changes (none, or the engine's). Not one that was dismissed.
    fn arm(&mut self, box_id: u64, before: &str, after: &str, sentence: Sentence, edits: Vec<Edit>) {
        let hash = hash_of(&before[sentence.start..sentence.end]);
        if self.dismissed.contains(&hash) {
            return;
        }
        self.armed = Some(Armed { box_id, before: before.to_string(), after: after.to_string(), hash, sentence, edits });
    }

    /// The words typed wrong that stand in the box now (`Suggester::typo_fixes`): they join the changes of the sentence that waits, and what shows is
    /// worked out again. The engine's changes win where a word is changed by both; the rest are added in order. With none from the engine the
    /// words typed wrong alone are a set when there are two or more. Returns whether what shows changed.
    pub fn sync_typos(&mut self, typos: &[TypoFix]) -> bool {
        let Some(a) = &self.armed else { return false };
        let base = a.sentence.start;
        let text = &a.before[a.sentence.start..a.sentence.end];
        let mut edits = a.edits.clone();
        let own = edits.len();
        let mut joined: Vec<u64> = Vec::new();
        let mut covered: Vec<u64> = Vec::new();
        let mut typos = typos.to_vec();
        typos.sort_by_key(|t| t.start);
        for t in &typos {
            if t.open || t.word.is_empty() || t.word == t.typed || t.start < base || t.end > base + text.len() || t.start >= t.end {
                continue;
            }
            let (s, z) = (t.start - base, t.end - base);
            if text.get(s..z) != Some(t.typed.as_str()) || t.word.chars().any(char::is_control) || t.word.chars().count() > 200 {
                continue;
            }
            // (A change that touches the word, or an insertion inside it, is the engine's or another word's.)
            if edits.iter().any(|(es, ez, _)| s < *ez && *es < z || (*es == *ez && s < *es && *es < z)) {
                covered.push(t.at);
                continue;
            }
            edits.push((s, z, t.word.clone()));
            joined.push(t.at);
        }
        edits.sort_by_key(|e| (e.0, e.1));
        let show = own > 0 || joined.len() >= 2;
        let new = if show {
            build(base, text, &edits).map(|(chip, marks)| Showing {
                box_id: a.box_id,
                before: a.before.clone(),
                after: a.after.clone(),
                hash: a.hash,
                chip,
                marks,
                typos: joined,
                covered,
            })
        } else {
            None
        };
        let same = match (&self.showing, &new) {
            (None, None) => true,
            (Some(x), Some(y)) => x.chip == y.chip && x.marks == y.marks && x.typos == y.typos && x.covered == y.covered,
            _ => false,
        };
        if same {
            // (What shows keeps the box as it was last seen.)
            if let (Some(x), Some(y)) = (&mut self.showing, new) {
                x.before = y.before;
            }
            return false;
        }
        self.showing = new;
        true
    }

    /// Asks for the last sentence before the caret to be rewritten (Improve): the sentence that ends there, or the one being written.
    pub fn improve(&mut self, b: &BoxState, on: bool, can: bool) -> Vec<Act> {
        if !on || !can || !b.picked.is_empty() || b.composing {
            return Vec::new();
        }
        let Some(s) = locate(&b.before, false) else { return Vec::new() };
        let mut acts: Vec<Act> = self.out.take().map(|o| Act::Cancel { id: o.id }).into_iter().collect();
        self.showing = None;
        self.armed = None;
        acts.extend(self.ask(b, s, CorrectMode::Improve));
        acts
    }

    fn ask(&mut self, b: &BoxState, s: Sentence, mode: CorrectMode) -> Vec<Act> {
        let text = &b.before[s.start..s.end];
        let mut acts: Vec<Act> = self.out.take().map(|o| Act::Cancel { id: o.id }).into_iter().collect();
        let h = hash_of(text);
        if text.chars().count() > SENTENCE_MAX || !worth(text) {
            return acts;
        }
        if mode == CorrectMode::Fix && (self.done.contains(&h) || self.dismissed.contains(&h)) {
            return acts;
        }
        Corrector::remember(&mut self.done, h);
        let before = b.before[..s.start].trim_end();
        let before = tail_chars(before, BEFORE_MAX);
        let ask =
            CorrectAsk { text: text.to_string(), before: (!before.is_empty()).then(|| before.to_string()), mode, lang: None, tab: None };
        let id = self.next_id();
        self.out = Some(Out { id, box_id: b.id, before: b.before.clone(), after: b.after.clone(), sentence: s, mode });
        acts.push(Act::Ask { id, ask });
        acts
    }

    /// The host answered request `id`; `b` is the box as it is now (None: there is none). Returns whether what shows changed.
    pub fn answered(&mut self, id: u64, reply: CorrectReply, b: Option<&BoxState>) -> bool {
        let Some(mut o) = self.out.take_if(|o| o.id == id) else { return false };
        let Some(b) = b else { return false };
        if !still(&mut o.before, &o.after.clone(), o.box_id, b) {
            return false;
        }
        let text = &o.before[o.sentence.start..o.sentence.end];
        if o.mode == CorrectMode::Fix {
            // Whatever the engine said, the sentence waits for the words typed wrong in it (with its changes, or alone).
            let edits = match &reply {
                CorrectReply::Correction(c) => checked(text, c).unwrap_or_default(),
                CorrectReply::None(_) => Vec::new(),
            };
            if !edits.is_empty() || self.typo_sets {
                self.arm(o.box_id, &o.before, &o.after, o.sentence.clone(), edits);
            }
            return self.armed.is_some();
        }
        let CorrectReply::Correction(c) = reply else { return false };
        match improve_view(&o, text, &c) {
            Some(s) => {
                self.armed = None;
                self.showing = Some(Showing {
                    box_id: o.box_id,
                    before: o.before.clone(),
                    after: o.after.clone(),
                    hash: hash_of(text),
                    chip: s.0,
                    marks: s.1,
                    typos: Vec::new(),
                    covered: Vec::new(),
                });
                true
            }
            None => false,
        }
    }

    /// Tab: what to put in the box, when something shows. What shows goes (the box changes under it).
    pub fn take(&mut self) -> Option<Apply> {
        let s = self.showing.take()?;
        self.armed = None;
        Some(Apply { start: s.chip.span.start, end: s.chip.span.end, with: s.chip.with.clone(), improve: s.chip.improve })
    }

    /// Esc: what shows goes, and the sentence is not offered again. The words typed wrong that were in the set (by the name of their marks) are to be
    /// dropped by the caller; `None` when nothing showed.
    pub fn dismiss(&mut self) -> Option<Vec<u64>> {
        let s = self.showing.take()?;
        self.armed = None;
        Corrector::remember(&mut self.dismissed, s.hash);
        let mut all = s.typos;
        all.extend(s.covered);
        Some(all)
    }

    /// Hides what shows without a word of it being dismissed (the box was changed by the loop itself).
    pub fn hide(&mut self) {
        self.showing = None;
        self.armed = None;
    }
}

/// The engine's correction of a sentence as edits, checked: in order, in bounds, none empty or without effect, and the sentence with them made is the
/// answer's `text`. `None` when anything is wrong with it (it is never shown then).
fn checked(text: &str, c: &Correction) -> Option<Vec<Edit>> {
    if c.edits.is_empty() || c.edits.len() > EDITS_MAX {
        return None;
    }
    // The characters of the answer as bytes of the sentence.
    let offsets: Vec<usize> = text.char_indices().map(|(i, _)| i).chain(std::iter::once(text.len())).collect();
    let mut edits: Vec<Edit> = Vec::new();
    let mut last_end = 0;
    for e in &c.edits {
        if e.start > e.end || e.end >= offsets.len() || offsets[e.start] < last_end || e.replacement.chars().count() > 200 {
            return None;
        }
        if e.replacement.chars().any(char::is_control) {
            return None;
        }
        let (s, z) = (offsets[e.start], offsets[e.end]);
        if text[s..z] == e.replacement {
            return None;
        }
        last_end = z;
        edits.push((s, z, e.replacement.clone()));
    }
    let (corrected, _) = apply(text, &edits);
    (corrected == c.text && corrected != text).then_some(edits)
}

/// The sentence with the edits made, and the stretches of it that changed (bytes of the result).
fn apply(text: &str, edits: &[Edit]) -> (String, Vec<Span>) {
    let mut corrected = String::new();
    let mut at = 0;
    let mut changed = Vec::new();
    for (s, z, r) in edits {
        corrected.push_str(&text[at..*s]);
        if !r.is_empty() {
            changed.push(Span { start: corrected.len(), end: corrected.len() + r.len() });
        }
        corrected.push_str(r);
        at = *z;
    }
    corrected.push_str(&text[at..]);
    (corrected, changed)
}

/// The chip and the marks of a sentence with these changes (in order, not overlapping): `base` is where the sentence begins in the box's text.
fn build(base: usize, text: &str, edits: &[Edit]) -> Option<(SentenceChip, Vec<Span>)> {
    let (corrected, changed) = apply(text, edits);
    if corrected == text {
        return None;
    }
    // The words of the box that change: what each edit takes out, or for an insertion the word beside it.
    let mut marks: Vec<Span> = Vec::new();
    for (s, z, _) in edits {
        let span = if s == z { word_beside(text, *s) } else { Some((*s, *z)) };
        if let Some((a, z)) = span {
            let m = Span { start: base + a, end: base + z };
            match marks.last_mut() {
                Some(l) if m.start <= l.end => l.end = l.end.max(m.end),
                _ => marks.push(m),
            }
        }
    }
    // Tab replaces from the first change to the last.
    let (first, last) = (edits.first()?, edits.last()?);
    let last_new_end = changed_end(edits, text.len(), last);
    let with = corrected[first.0..last_new_end].to_string();
    let chip = SentenceChip { text: corrected, changed, span: Span { start: base + first.0, end: base + last.1 }, with, improve: false };
    Some((chip, marks))
}

/// Where the last edit's replacement ends in the corrected sentence.
fn changed_end(edits: &[Edit], _len: usize, last: &Edit) -> usize {
    let delta: isize = edits.iter().map(|(s, z, r)| r.len() as isize - (*z - *s) as isize).sum();
    ((last.1 as isize) + delta) as usize
}

/// The word (a run of letters and digits) that ends at `at`, else the one that begins there: bytes of `text`.
fn word_beside(text: &str, at: usize) -> Option<(usize, usize)> {
    let is_w = |c: char| c.is_alphanumeric() || c == '\'' || c == '’';
    let before = &text[..at];
    let from = before.char_indices().rev().take_while(|(_, c)| is_w(*c)).last().map(|(i, _)| i);
    if let Some(f) = from {
        return Some((f, at));
    }
    let rest = &text[at..];
    let n: usize = rest.chars().take_while(|c| is_w(*c)).map(char::len_utf8).sum();
    (n > 0).then_some((at, at + n))
}

/// The rewrite of a sentence as a chip: the whole sentence, replaced whole. Refused when it is empty, the same, or far from the length of the
/// sentence, or holds a line break.
fn improve_view(o: &Out, text: &str, c: &Correction) -> Option<(SentenceChip, Vec<Span>)> {
    let r = c.text.trim();
    let (n, m) = (text.chars().count(), r.chars().count());
    if r.is_empty() || r == text || r.chars().any(char::is_control) || m > n * 3 + 40 || m * 4 < n {
        return None;
    }
    let chip = SentenceChip {
        text: r.to_string(),
        changed: Vec::new(),
        span: Span { start: o.sentence.start, end: o.sentence.end },
        with: r.to_string(),
        improve: true,
    };
    Some((chip, Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::{CorrectEdit, NoCorrection};
    use crate::system::App;

    fn bx(before: &str, after: &str) -> BoxState {
        BoxState::new(App::exe("notepad"), 1, before, after)
    }

    fn sentence(before: &str, need: bool) -> Option<&str> {
        locate(before, need).map(|s| &before[s.start..s.end])
    }

    fn fix(_text: &str, edits: &[(usize, usize, &str)], corrected: &str) -> Correction {
        Correction {
            text: corrected.into(),
            edits: edits
                .iter()
                .map(|(s, e, r)| CorrectEdit { start: *s, end: *e, replacement: (*r).into(), kind: "spelling".into() })
                .collect(),
            ms: Default::default(),
        }
    }

    #[test]
    fn a_finished_sentence_is_found_with_its_mark_and_the_space_after_it() {
        assert_eq!(sentence("I will definately go. ", true), Some("I will definately go."));
        assert_eq!(sentence("First one. Second one is here! ", true), Some("Second one is here!"));
        assert_eq!(sentence("First one.\nSecond one\n", true), None);
        assert_eq!(sentence("First one.\nSecond one.\n", true), Some("Second one."));
        // No space yet, or a mark that is not the last: nothing.
        assert_eq!(sentence("I will go.", true), None);
        assert_eq!(sentence("I will go. Then", true), None);
        // Quotes and brackets close it.
        assert_eq!(sentence("He said \"go away.\" ", true), Some("He said \"go away.\""));
        assert_eq!(sentence("It is true (I think.) ", true), Some("It is true (I think.)"));
        // Marks of other languages, and one that needs no space.
        assert_eq!(sentence("Τι κάνεις\u{37E} Καλά είμαι. ", true), Some("Καλά είμαι."));
        assert_eq!(sentence("今日は天気がいいです。", true), Some("今日は天気がいいです。"));
        assert_eq!(sentence("これは本です。それはペンです。", true), Some("それはペンです。"));
        assert_eq!(sentence("Wait… what? ", true), Some("what?"));
    }

    #[test]
    fn an_abbreviation_does_not_end_a_sentence() {
        assert_eq!(sentence("I met Dr. ", true), None);
        assert_eq!(sentence("We use tools, e.g. ", true), None);
        assert_eq!(sentence("I met Dr. Smith today. ", true), Some("I met Dr. Smith today."));
    }

    #[test]
    fn the_last_sentence_is_found_without_a_mark_for_improve() {
        assert_eq!(sentence("Hello there. This is the sentnce I wrote ", false), Some("This is the sentnce I wrote"));
        assert_eq!(sentence("Hello there. ", false), Some("Hello there."));
        assert_eq!(sentence("   ", false), None);
        assert_eq!(sentence("Line one\nline two here", false), Some("line two here"));
    }

    #[test]
    fn a_sentence_is_worth_asking_about_when_it_has_words() {
        assert!(worth("I will go."));
        assert!(worth("Thnaks."));
        assert!(!worth("Hi."));
        assert!(!worth("1."));
        assert!(!worth("A B."));
        assert!(worth("今日は天気がいいです。"));
    }

    fn typed(c: &mut Corrector, was: &str, now: &str) -> Vec<Act> {
        c.observe(&bx(was, ""), true, true);
        c.observe(&bx(now, ""), true, true)
    }

    #[test]
    fn typing_the_mark_and_the_space_asks_once() {
        let mut c = Corrector::new();
        let acts = typed(&mut c, "I will definately go.", "I will definately go. ");
        let [Act::Ask { id, ask }] = acts.as_slice() else { panic!("one ask: {acts:?}") };
        assert!(*id > ID_BASE);
        assert_eq!((ask.text.as_str(), ask.mode, ask.before.as_deref()), ("I will definately go.", CorrectMode::Fix, None));
        // Reading the box again, or a second space, asks nothing.
        assert!(c.observe(&bx("I will definately go. ", ""), true, true).is_empty());
        // A second space (some people type two) is no change: the request stays out.
        assert!(c.observe(&bx("I will definately go.  ", ""), true, true).is_empty());
        assert!(c.asking());
        // The text before goes along with it, cut at a limit.
        let mut c = Corrector::new();
        let acts = typed(&mut c, "One thing. Two things here. I will definately go.", "One thing. Two things here. I will definately go. ");
        let [Act::Ask { ask, .. }] = acts.as_slice() else { panic!() };
        assert_eq!((ask.text.as_str(), ask.before.as_deref()), ("I will definately go.", Some("One thing. Two things here.")));
    }

    #[test]
    fn nothing_is_asked_for_a_paste_a_first_read_or_text_changed_after_the_caret() {
        let mut c = Corrector::new();
        // First read of a box that holds a finished sentence: it was not typed.
        assert!(c.observe(&bx("I will definately go. ", ""), true, true).is_empty());
        // A paste (more than a few characters at once).
        let mut c = Corrector::new();
        let pasted = format!("Start {}.", "word ".repeat(10));
        assert!(typed(&mut c, "Start ", &format!("{pasted} ")).is_empty());
        // The text after the caret changed with it.
        let mut c = Corrector::new();
        c.observe(&bx("I will definately go.", " later"), true, true);
        assert!(c.observe(&bx("I will definately go. ", " later more"), true, true).is_empty());
        // Another box.
        let mut c = Corrector::new();
        c.observe(&bx("I will definately go.", ""), true, true);
        let mut other = bx("I will definately go. ", "");
        other.id = 2;
        assert!(c.observe(&other, true, true).is_empty());
        // Off, or not allowed in the box.
        let mut c = Corrector::new();
        assert!(typed(&mut c, "I will definately go.", "I will definately go. ").len() == 1);
        let mut c = Corrector::new();
        c.observe(&bx("I will definately go.", ""), false, true);
        assert!(c.observe(&bx("I will definately go. ", ""), false, true).is_empty());
        let mut c = Corrector::new();
        c.observe(&bx("I will definately go.", ""), true, false);
        assert!(c.observe(&bx("I will definately go. ", ""), true, false).is_empty());
    }

    #[test]
    fn a_sentence_is_asked_about_once() {
        let mut c = Corrector::new();
        assert_eq!(typed(&mut c, "I will definately go.", "I will definately go. ").len(), 1);
        // Backspace over the space and type it again: the same sentence, not asked again.
        c.observe(&bx("I will definately go.", ""), true, true);
        assert!(c.observe(&bx("I will definately go. ", ""), true, true).is_empty());
        // Improve asks again whenever it is asked for.
        assert_eq!(c.improve(&bx("I will definately go. ", ""), true, true).len(), 1);
    }

    #[test]
    fn the_answer_shows_marks_and_one_chip_and_tab_replaces_from_the_first_change_to_the_last() {
        let mut c = Corrector::new();
        let text = "I definately recieved teh letter.";
        let acts = typed(&mut c, text, &format!("{text} "));
        let [Act::Ask { id, .. }] = acts.as_slice() else { panic!() };
        let corrected = "I definitely received the letter.";
        let reply =
            CorrectReply::Correction(Box::new(fix(text, &[(2, 12, "definitely"), (13, 21, "received"), (22, 25, "the")], corrected)));
        let b = bx(&format!("{text} "), "");
        assert!(c.answered(*id, reply, Some(&b)));
        c.sync_typos(&[]);
        let v = c.view().expect("shows");
        assert_eq!(v.marks, vec![Span { start: 2, end: 12 }, Span { start: 13, end: 21 }, Span { start: 22, end: 25 }]);
        assert_eq!(v.chip.text, corrected);
        assert_eq!(v.chip.changed.iter().map(|s| &corrected[s.start..s.end]).collect::<Vec<_>>(), ["definitely", "received", "the"]);
        let a = c.take().expect("tab");
        assert_eq!((a.start, a.end, a.with.as_str(), a.improve), (2, 25, "definitely received the", false));
        // What replaces it makes the corrected sentence.
        let mut t = format!("{text} ");
        t.replace_range(a.start..a.end, &a.with);
        assert_eq!(t, format!("{corrected} "));
        assert!(c.view().is_none());
    }

    #[test]
    fn an_insertion_marks_the_word_beside_it_and_a_deletion_changes_nothing_in_the_chip() {
        let mut c = Corrector::new();
        let text = "We went to the the shop.";
        let acts = typed(&mut c, text, &format!("{text} "));
        let [Act::Ask { id, .. }] = acts.as_slice() else { panic!() };
        // "the the" -> "the": delete characters 16..20 ("the ").
        let reply = CorrectReply::Correction(Box::new(fix(text, &[(15, 19, "")], "We went to the shop.")));
        assert!(c.answered(*id, reply, Some(&bx(&format!("{text} "), ""))));
        c.sync_typos(&[]);
        let v = c.view().unwrap();
        assert_eq!(v.marks, vec![Span { start: 15, end: 19 }]);
        assert!(v.chip.changed.is_empty());
        assert_eq!(c.take().unwrap().with, "");
        // An insertion of a comma: the word before it is marked.
        let mut c = Corrector::new();
        let text = "However we left.";
        let acts = typed(&mut c, text, &format!("{text} "));
        let [Act::Ask { id, .. }] = acts.as_slice() else { panic!() };
        let reply = CorrectReply::Correction(Box::new(fix(text, &[(7, 7, ",")], "However, we left.")));
        assert!(c.answered(*id, reply, Some(&bx(&format!("{text} "), ""))));
        c.sync_typos(&[]);
        assert_eq!(c.view().unwrap().marks, vec![Span { start: 0, end: 7 }]);
        assert_eq!(c.take().unwrap().with, ",");
    }

    #[test]
    fn edits_in_characters_are_read_in_text_with_wide_characters() {
        let mut c = Corrector::new();
        let text = "Ich habe einen Fehler gemacht, schön.";
        let acts = typed(&mut c, text, &format!("{text} "));
        let [Act::Ask { id, .. }] = acts.as_slice() else { panic!() };
        // "schön" is the five characters 31..36; replaced by "schon".
        let reply = CorrectReply::Correction(Box::new(fix(text, &[(31, 36, "schon")], "Ich habe einen Fehler gemacht, schon.")));
        assert!(c.answered(*id, reply, Some(&bx(&format!("{text} "), ""))));
        c.sync_typos(&[]);
        let a = c.take().unwrap();
        assert_eq!(&text[a.start..a.end], "schön");
        assert_eq!(a.with, "schon");
    }

    #[test]
    fn an_answer_that_does_not_fit_is_not_shown() {
        let text = "I definately recieved teh letter.";
        let b = bx(&format!("{text} "), "");
        let cases = [
            // The answer's text is not the sentence with the edits.
            fix(text, &[(2, 12, "definitely")], "I definitely recieved the letter."),
            // Out of bounds, backwards, overlapping, a no-op, no edits.
            fix(text, &[(2, 99, "x")], "x"),
            fix(text, &[(12, 2, "x")], "x"),
            fix(text, &[(2, 12, "definitely"), (5, 8, "x")], "I definitely recieved teh letter."),
            fix(text, &[(0, 1, "I")], text),
            fix(text, &[], text),
            // A line break in a replacement.
            fix(text, &[(2, 12, "defi\nnitely")], "I defi\nnitely recieved teh letter."),
        ];
        for r in cases {
            let mut c = Corrector::new();
            let acts = typed(&mut c, text, &format!("{text} "));
            let [Act::Ask { id, .. }] = acts.as_slice() else { panic!() };
            assert!(!c.answered(*id, CorrectReply::Correction(Box::new(r.clone())), Some(&b)), "{r:?}");
            assert!(c.view().is_none());
        }
    }

    #[test]
    fn typing_on_moving_or_another_answer_hides_it() {
        let text = "I definately recieved teh letter.";
        let reply = || CorrectReply::Correction(Box::new(fix(text, &[(2, 12, "definitely")], "I definitely recieved teh letter.")));
        let shows = |c: &mut Corrector| {
            let acts = typed(c, text, &format!("{text} "));
            let [Act::Ask { id, .. }] = acts.as_slice() else { panic!() };
            assert!(c.answered(*id, reply(), Some(&bx(&format!("{text} "), ""))));
            c.sync_typos(&[]);
        };
        let mut c = Corrector::new();
        shows(&mut c);
        // The person types the next word's letter.
        c.observe(&bx(&format!("{text} T"), ""), true, true);
        assert!(c.view().is_none());
        // The caret moves (the text before it is shorter).
        let mut c = Corrector::new();
        shows(&mut c);
        c.observe(&bx(&format!("{} ", &text[..10]), &text[10..]), true, true);
        assert!(c.view().is_none());
        // Another box.
        let mut c = Corrector::new();
        shows(&mut c);
        let mut other = bx(&format!("{text} "), "");
        other.id = 7;
        c.observe(&other, true, true);
        assert!(c.view().is_none());
        // A selection, composition.
        let mut c = Corrector::new();
        shows(&mut c);
        let mut sel = bx(&format!("{text} "), "");
        sel.picked = "x".into();
        c.observe(&sel, true, true);
        assert!(c.view().is_none());
        // Off: gone, and what was out is cancelled.
        let mut c = Corrector::new();
        let acts = typed(&mut c, text, &format!("{text} "));
        let [Act::Ask { id, .. }] = acts.as_slice() else { panic!() };
        assert_eq!(c.observe(&bx(&format!("{text} "), ""), false, true), vec![Act::Cancel { id: *id }]);
        assert!(!c.asking());
    }

    #[test]
    fn typing_while_a_request_is_out_cancels_it_and_its_answer_is_dropped() {
        let mut c = Corrector::new();
        let text = "I definately recieved teh letter.";
        let acts = typed(&mut c, text, &format!("{text} "));
        let [Act::Ask { id, .. }] = acts.as_slice() else { panic!() };
        let acts = c.observe(&bx(&format!("{text} T"), ""), true, true);
        assert_eq!(acts, vec![Act::Cancel { id: *id }]);
        let reply = CorrectReply::Correction(Box::new(fix(text, &[(2, 12, "definitely")], "I definitely recieved teh letter.")));
        assert!(!c.answered(*id, reply, Some(&bx(&format!("{text} T"), ""))));
        assert!(c.view().is_none());
    }

    #[test]
    fn esc_dismisses_and_the_sentence_is_not_offered_again() {
        let mut c = Corrector::new();
        let text = "I definately recieved teh letter.";
        let acts = typed(&mut c, text, &format!("{text} "));
        let [Act::Ask { id, .. }] = acts.as_slice() else { panic!() };
        let reply = CorrectReply::Correction(Box::new(fix(text, &[(2, 12, "definitely")], "I definitely recieved teh letter.")));
        assert!(c.answered(*id, reply, Some(&bx(&format!("{text} "), ""))));
        c.sync_typos(&[]);
        assert!(c.dismiss().is_some());
        assert!(c.dismiss().is_none(), "nothing left to dismiss");
        // The same sentence typed again, in another place.
        c.reset();
        assert!(typed(&mut c, &format!("Hello. {text}"), &format!("Hello. {text} ")).is_empty());
    }

    #[test]
    fn improve_shows_the_rewrite_whole_and_tab_replaces_the_sentence() {
        let mut c = Corrector::new();
        let before = "Thanks for the mail. I will send the docs tomorow ";
        let acts = c.improve(&bx(before, ""), true, true);
        let [Act::Ask { id, ask }] = acts.as_slice() else { panic!("{acts:?}") };
        assert_eq!(
            (ask.text.as_str(), ask.mode, ask.before.as_deref()),
            ("I will send the docs tomorow", CorrectMode::Improve, Some("Thanks for the mail."))
        );
        let r = CorrectReply::Correction(Box::new(Correction {
            text: "I will send the documents tomorrow.".into(),
            edits: vec![],
            ms: Default::default(),
        }));
        assert!(c.answered(*id, r, Some(&bx(before, ""))));
        let v = c.view().unwrap();
        assert!(v.chip.improve && v.marks.is_empty() && v.chip.changed.is_empty());
        let a = c.take().unwrap();
        assert_eq!(&before[a.start..a.end], "I will send the docs tomorow");
        assert_eq!((a.with.as_str(), a.improve), ("I will send the documents tomorrow.", true));
    }

    #[test]
    fn a_rewrite_that_is_empty_the_same_or_far_off_in_length_is_not_shown() {
        let before = "I will send the docs tomorow ";
        for r in ["", "I will send the docs tomorow", "Ok", &"word ".repeat(80), "line\nbreak here"] {
            let mut c = Corrector::new();
            let acts = c.improve(&bx(before, ""), true, true);
            let [Act::Ask { id, .. }] = acts.as_slice() else { panic!() };
            let reply = CorrectReply::Correction(Box::new(Correction { text: r.into(), edits: vec![], ms: Default::default() }));
            assert!(!c.answered(*id, reply, Some(&bx(before, ""))), "{r:?}");
        }
    }

    #[test]
    fn a_long_sentence_and_nothing_to_improve_are_not_asked() {
        let mut c = Corrector::new();
        let long = format!("{}.", "word ".repeat(100));
        assert!(typed(&mut c, &long, &format!("{long} ")).is_empty());
        assert!(c.improve(&bx("", ""), true, true).is_empty());
        assert!(c.improve(&bx("Hello there. ", ""), false, true).is_empty());
        let mut sel = bx("Hello there. ", "");
        sel.picked = "x".into();
        assert!(c.improve(&sel, true, true).is_empty());
    }

    // ---- words typed wrong join the sentence: one set, one Tab

    fn typo(at: u64, start: usize, typed: &str, word: &str) -> TypoFix {
        TypoFix { at, start, end: start + typed.len(), typed: typed.into(), word: word.into(), open: false }
    }

    /// The sentence typed, asked about and answered with `edits`; the words typed wrong are then told.
    fn answered_with(text: &str, edits: &[(usize, usize, &str)], corrected: &str, typos: &[TypoFix]) -> Corrector {
        let mut c = Corrector::new();
        c.set_typo_sets(true);
        let acts = typed(&mut c, text, &format!("{text} "));
        let [Act::Ask { id, .. }] = acts.as_slice() else { panic!("{acts:?}") };
        let r = CorrectReply::Correction(Box::new(fix(text, edits, corrected)));
        assert!(c.answered(*id, r, Some(&bx(&format!("{text} "), ""))));
        c.sync_typos(typos);
        c
    }

    #[test]
    fn the_words_typed_wrong_in_the_sentence_join_the_changes_in_order() {
        let text = "I definately recieved teh letter.";
        // The engine changed one word; the other two were marked by the words' own check.
        let typos = [typo(7, 22, "teh", "the"), typo(5, 13, "recieved", "received")];
        let mut c = answered_with(text, &[(2, 12, "definitely")], "I definitely recieved teh letter.", &typos);
        let v = c.view().expect("one set");
        assert_eq!(v.chip.text, "I definitely received the letter.");
        assert_eq!(v.marks, vec![Span { start: 2, end: 12 }, Span { start: 13, end: 21 }, Span { start: 22, end: 25 }]);
        assert_eq!(v.chip.changed.iter().map(|s| &v.chip.text[s.start..s.end]).collect::<Vec<_>>(), ["definitely", "received", "the"]);
        assert_eq!(v.typos, vec![5, 7]);
        let a = c.take().unwrap();
        assert_eq!((a.start, a.end, a.with.as_str()), (2, 25, "definitely received the"));
        let mut t = format!("{text} ");
        t.replace_range(a.start..a.end, &a.with);
        assert_eq!(t, "I definitely received the letter. ");
    }

    #[test]
    fn where_the_engine_changed_a_word_its_change_wins_and_a_word_inside_the_text_keeps_its_place() {
        let text = "Teh cat sat on teh mat, however it left.";
        // The engine: "Teh" -> "The" (0..3) and a comma after "however" (inserted, 31..31); the words' check also marked "Teh" (another word for it)
        // and the second "teh" (which the engine left).
        let typos = [typo(1, 0, "Teh", "Thee"), typo(2, 15, "teh", "the")];
        let c = answered_with(text, &[(0, 3, "The"), (31, 31, ",")], "The cat sat on teh mat, however, it left.", &typos);
        let v = c.view().unwrap();
        assert_eq!(v.chip.text, "The cat sat on the mat, however, it left.", "the engine's word, the added one, the comma");
        assert_eq!(v.typos, vec![2], "only the word the engine left is joined");
        // Offsets of the replaced stretch follow the changes before it (here from the first change to the last).
        let mut c = c;
        let a = c.take().unwrap();
        let mut t = format!("{text} ");
        t.replace_range(a.start..a.end, &a.with);
        assert_eq!(t, "The cat sat on the mat, however, it left. ");
    }

    #[test]
    fn a_word_typed_wrong_in_another_sentence_or_still_being_typed_is_not_joined() {
        let text = "I definately go.";
        let mut c = Corrector::new();
        let before = format!("Teh first. {text} ");
        c.observe(&bx(&format!("Teh first. {text}"), ""), true, true);
        let acts = c.observe(&bx(&before, ""), true, true);
        let [Act::Ask { id, .. }] = acts.as_slice() else { panic!("{acts:?}") };
        let r = CorrectReply::Correction(Box::new(fix(text, &[(2, 12, "definitely")], "I definitely go.")));
        assert!(c.answered(*id, r, Some(&bx(&before, ""))));
        let mut open = typo(2, 15, "defi", "definitely");
        open.open = true;
        let same = TypoFix { word: "teh".into(), ..typo(3, 11, "teh", "teh") };
        c.sync_typos(&[typo(1, 0, "Teh", "The"), open, same]);
        assert_eq!(c.view().unwrap().typos, Vec::<u64>::new());
        assert_eq!(c.view().unwrap().chip.text, "I definitely go.");
    }

    #[test]
    fn two_words_typed_wrong_alone_are_one_set_and_one_is_not() {
        let text = "I definately recieved the letter.";
        let mut c = Corrector::new();
        c.set_typo_sets(true);
        // The preview is off: nothing is asked.
        c.observe(&bx(text, ""), false, true);
        let acts = c.observe(&bx(&format!("{text} "), ""), false, true);
        assert!(acts.is_empty());
        c.sync_typos(&[typo(1, 2, "definately", "definitely")]);
        assert!(c.view().is_none(), "one word: its own chip stays");
        // The second one is found a moment later: the set shows, the marks stay where the words are.
        assert!(c.sync_typos(&[typo(1, 2, "definately", "definitely"), typo(2, 13, "recieved", "received")]));
        let v = c.view().unwrap();
        assert_eq!(v.chip.text, "I definitely received the letter.");
        assert_eq!(v.marks, vec![Span { start: 2, end: 12 }, Span { start: 13, end: 21 }]);
        assert_eq!(v.typos, vec![1, 2]);
        assert!(!v.chip.improve);
        let a = c.take().unwrap();
        assert_eq!((a.start, a.end, a.with.as_str()), (2, 21, "definitely received"));
        // Switched off, or the words' check off: no set.
        let mut c = Corrector::new();
        c.observe(&bx(text, ""), false, true);
        assert!(c.observe(&bx(&format!("{text} "), ""), false, true).is_empty());
        c.sync_typos(&[typo(1, 2, "definately", "definitely"), typo(2, 13, "recieved", "received")]);
        assert!(c.view().is_none());
    }

    #[test]
    fn when_the_engine_has_nothing_the_words_typed_wrong_are_a_set_if_there_are_two() {
        let text = "I definately recieved the letter.";
        for (reply, n, shows) in [
            (CorrectReply::None(NoCorrection::NothingToFix), 2, true),
            (CorrectReply::None(NoCorrection::Busy), 2, true),
            (CorrectReply::None(NoCorrection::Failed), 1, false),
            (CorrectReply::Correction(Box::new(fix(text, &[], text))), 2, true),
        ] {
            let mut c = Corrector::new();
            c.set_typo_sets(true);
            let acts = typed(&mut c, text, &format!("{text} "));
            let [Act::Ask { id, .. }] = acts.as_slice() else { panic!() };
            c.answered(*id, reply, Some(&bx(&format!("{text} "), "")));
            let all = [typo(1, 2, "definately", "definitely"), typo(2, 13, "recieved", "received")];
            c.sync_typos(&all[..n]);
            assert_eq!(c.view().is_some(), shows);
        }
        // With the words' check off, nothing waits for them.
        let mut c = Corrector::new();
        let acts = typed(&mut c, text, &format!("{text} "));
        let [Act::Ask { id, .. }] = acts.as_slice() else { panic!() };
        c.answered(*id, CorrectReply::None(NoCorrection::NothingToFix), Some(&bx(&format!("{text} "), "")));
        c.sync_typos(&[typo(1, 2, "definately", "definitely"), typo(2, 13, "recieved", "received")]);
        assert!(c.view().is_none());
    }

    #[test]
    fn esc_dismisses_the_whole_set_and_it_is_not_offered_again() {
        let text = "I definately recieved teh letter.";
        let typos = [typo(5, 13, "recieved", "received"), typo(7, 22, "teh", "the")];
        let mut c = answered_with(text, &[(2, 12, "definitely")], "I definitely recieved teh letter.", &typos);
        assert_eq!(c.dismiss(), Some(vec![5, 7]), "the marks that went with it are named, to be dropped");
        assert!(c.view().is_none());
        // Nothing comes back for the same words: the sentence waits for nothing, and the typed-again sentence is not armed.
        assert!(!c.sync_typos(&typos));
        assert!(c.view().is_none());
        c.reset();
        c.set_typo_sets(true);
        c.observe(&bx(text, ""), false, true);
        c.observe(&bx(&format!("{text} "), ""), false, true);
        c.sync_typos(&typos);
        assert!(c.view().is_none(), "dismissed for good");
        // The same for a set of words alone.
        let mut c = Corrector::new();
        c.set_typo_sets(true);
        c.observe(&bx(text, ""), false, true);
        c.observe(&bx(&format!("{text} "), ""), false, true);
        c.sync_typos(&typos);
        assert_eq!(c.dismiss(), Some(vec![5, 7]));
        c.reset();
        c.observe(&bx(text, ""), false, true);
        c.observe(&bx(&format!("{text} "), ""), false, true);
        c.sync_typos(&typos);
        assert!(c.view().is_none());
    }

    #[test]
    fn typing_on_ends_the_set_and_what_it_waits_for() {
        let text = "I definately recieved the letter.";
        let typos = [typo(1, 2, "definately", "definitely"), typo(2, 13, "recieved", "received")];
        let mut c = Corrector::new();
        c.set_typo_sets(true);
        c.observe(&bx(text, ""), false, true);
        c.observe(&bx(&format!("{text} "), ""), false, true);
        c.sync_typos(&typos);
        assert!(c.view().is_some());
        c.observe(&bx(&format!("{text} T"), ""), false, true);
        assert!(c.view().is_none());
        assert!(!c.sync_typos(&typos), "nothing waits any more");
        assert!(c.view().is_none());
    }
}
