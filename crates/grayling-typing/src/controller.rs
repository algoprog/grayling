//! One text box's word suggestions: what shows now, and what it takes to keep it right as the person types. A port of `suggester.ts`.
//!
//! # How it is driven
//!
//! The TypeScript reaches the box through an adapter it can read at any moment, sets timers, and awaits a request. None of that is here:
//! a [`Suggester`] is only a state. The program that owns it does the waiting, the reading of the box and the sending, and tells it what
//! happened; each call answers with a list of [`Effect`]s to carry out, in order.
//!
//! | The program tells it | With |
//! |---|---|
//! | [`Suggester::sync`] | the box as it is, after anything that may have changed it (typing, a caret move, a focus, a blur: `None`) |
//! | [`Suggester::key`] | Tab, → or Esc was pressed (only while something showed); it says whether the key was taken |
//! | [`Suggester::answered`] | the answer (or none) to an [`Effect::Ask`], by its `request_id`, with the box as it is now |
//! | [`Suggester::tick`] | a time it asked for ([`Effect::WakeAt`]) has come, with the box as it is now |
//! | [`Suggester::applied`] | an [`Effect::Insert`] or [`Effect::Replace`] was carried out, with the box as it is then |
//! | [`Suggester::accept`], [`keep`](Suggester::keep), [`tab`](Suggester::tab) | the chip was tapped (or its ×) |
//! | [`Suggester::reset`] | the box is gone, lost the focus, or the program stops |
//! | [`Suggester::takes`] | (asked, not told) whether a key would be taken now: register Tab, Esc and → as hotkeys only while it says so |
//!
//! Every call takes `now` (milliseconds on any clock that only goes forward; the crate never reads one) and the box as it is
//! (`Option<Field>`: `None` when it has no caret). The crate remembers neither beyond the call, as the TypeScript re-read its adapter at
//! each of those places: where the TypeScript reads the box, the field of the call that is running is it.
//!
//! # The order of events
//!
//! Everything the TypeScript did in one synchronous stretch is one call here, so the order of the effects is the order of the TypeScript's
//! side effects. Two things stretch over two calls, because the program has to do something in between:
//!
//! * **Tab, →, and the chip's accept** put text into the box. The call (`key`, `tab`, `accept`) emits what was counted and judged, a
//!   [`Effect::Cancel`] of the request out, and then [`Effect::Insert`] or [`Effect::Replace`]. From then until [`Suggester::applied`]
//!   the suggester is *busy*: `sync`, `answered`, `tick` and `key` do nothing and return no effects (the TypeScript's `inserting`
//!   flag; there, nothing else could run in between). The program applies the effect to the box, reads the box again, and calls
//!   `applied(now, field)` with it; that call emits the rest (the next word shown, the new request's pause, the counts of the fix).
//!   If a replacement could not be done, call [`Suggester::apply_failed`] instead. An insertion cannot fail. Never leave it
//!   unanswered: [`Suggester::reset`] is the only other way out of busy.
//! * **A request** is [`Effect::Ask`] with a `request_id`; the program sends it and calls `answered` with that id when it has the
//!   answer (`None` for no answer: an error, nothing to say, a cancel it could not stop). An answer for a request that was cancelled, or
//!   is not the one out, is dropped. One request is out at a time. [`Effect::Cancel`] says a request is no longer wanted: the program
//!   should stop it, and may or may not answer it.
//!
//! **Timers.** The pauses (30 ms before a request, 30 ms after punctuation, 500 ms of a caret at rest) are the suggester's own times:
//! [`Effect::WakeAt`] says when to call [`Suggester::tick`] next (the earliest of them; it is said again whenever that time changes). A
//! tick before the time does nothing; a tick after it fires every pause that is due, in order of their times. Calling `tick` more often
//! than asked is harmless. The request itself is [`Effect::Ask`] after its pause, in the `tick` that fires it.
//!
//! **Counts, judgements, keeps.** [`Effect::Count`] carries the counts of a call (add them up; they say nothing of text),
//! [`Effect::Judge`] one judged guess, [`Effect::KeepWord`] a word the person kept as typed (Esc on its fix).
//!
//! **What shows.** [`Effect::Show`] is told whenever the [`View`] changes (the first time always); the view is also at
//! [`Suggester::view`]. Its offsets are byte offsets into the box's text before + selected + after, [`crate::logic::text_of`].
//!
//! # Differences from the TypeScript
//!
//! * Offsets are bytes; see [`crate::logic`]. A fix's `back` is converted from UTF-16 units and refused when it falls inside a character.
//! * The TypeScript judged guesses only when a `judge` callback was given; here [`Effect::Judge`] is always emitted (ignore it).
//! * A key press while the box is composing (`Field::composing`) is never taken: it is the input method's.
//! * While busy (see above) the other calls do nothing; in the TypeScript they could not happen.

use crate::logic::*;
use crate::types::{Answer, Counts, Plan, Request, Want};
use std::collections::HashSet;

/// Milliseconds on a clock the program chooses (it only has to go forward).
pub type Millis = u64;

/// How long to wait after typing before a request is sent.
pub const DEBOUNCE_MS: Millis = 30;
/// The caret must rest this long in a word, which it came to by a caret move, before the word is checked.
pub const REST_MS: Millis = 500;
/// A request out this long is given up on at the next keystroke (a connection that hangs must not hold the box).
pub const MAX_FLIGHT_MS: Millis = 3000;
/// The words a caret rested at that are remembered, so that each is asked about once (and the places where a word still being typed was kept).
const ASKED_MAX: usize = 30;
/// The most fixes counted as shown that are remembered (the same word at the same place is counted once).
const SHOWN_MAX: usize = 200;
/// The most guesses at one time waiting for the word to be finished.
const GUESSES_MAX: usize = 24;

/// A key the suggester takes. Only these, without Shift, Ctrl, Alt or Meta; the program leaves other presses alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Tab,
    /// The right arrow: taken only at the end of a text (with text after the caret it moves the caret).
    Right,
    Escape,
}

/// What the program is to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// What shows changed: draw it.
    Show(View),
    /// Send this request; call [`Suggester::answered`] with its id.
    Ask { request_id: u64, request: Request },
    /// The request is no longer wanted.
    Cancel { request_id: u64 },
    /// Put this text at the caret, as typing it would (so that undo works), then call [`Suggester::applied`].
    Insert(String),
    /// Put `word` in place of the bytes `start..end` of the box's text (before + selected + after) as one change that can be undone, keep
    /// the caret where it was in relation to the text after it, then call [`Suggester::applied`] (or [`Suggester::apply_failed`]).
    Replace { start: usize, end: usize, word: String },
    /// What suggestions did: counts only, never any text.
    Count(Counts),
    /// A guess, shown or not, was judged: how sure it was and which plan made it, never the word.
    Judge { plan: Plan, conf: f64, right: bool },
    /// The person kept this word as typed (Esc on its fix): the engine never offers it as a typo again.
    KeepWord(String),
    /// Call [`Suggester::tick`] at this time or after.
    WakeAt(Millis),
}

/// What a call asks the program to do, in order.
pub type Effects = Vec<Effect>;

/// What a request under way is.
#[derive(Debug, Clone)]
struct Flight {
    /// The box when it was sent.
    field: Field,
    /// The box as it was asked about: the same, but for a caret that rests at the beginning of a word (asked about as from inside it).
    asked: Field,
    id: u64,
    at: Millis,
    kind: Want,
    /// The word asked for is inside a text.
    mid: bool,
    /// The word the caret rests at, as it is remembered: forgotten again when the request has no answer.
    key: Option<String>,
}

/// Why a fix is asked for alone: a word was just ended, or the caret rests at one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FixWhy {
    Ended,
    Rest,
}

/// The pause before the word at the caret is asked for.
#[derive(Debug, Clone)]
struct AskTimer {
    due: Millis,
    seq: u64,
    field: Field,
    mid: bool,
}

/// The pause before a fix of its own is asked for.
#[derive(Debug, Clone)]
struct FixTimer {
    due: Millis,
    seq: u64,
    why: FixWhy,
}

/// A guess waiting for the word to be finished.
#[derive(Debug, Clone)]
struct Held {
    id: u64,
    g: Guess,
}

/// What an effect that changes the box waits for.
#[derive(Debug, Clone)]
enum Pending {
    /// Tab or →: the box before, what shows after the insertion, and whether a space was added after the word (the language it was in,
    /// and whether the suggestion was inside a text).
    Insert { prev: Option<Field>, grey: Option<Grey>, space: Option<(Option<String>, bool, String)> },
    /// Punctuation was typed right after an added space, which is being taken back: the box as it was before and as it was read, and the
    /// box before as if only the word had stood there, and whether the suggestion was inside a text.
    TakeBack { prev: Option<Field>, read: Field, word_only: Field, mid: bool },
    /// The chip's accept: the mark replaced (by its `at`).
    Replace { mark_at: u64 },
}

/// A space added after a word that Tab or → took, with nothing done since: the next punctuation typed takes it back.
#[derive(Debug, Clone)]
struct Added {
    /// The box after the insertion.
    field: Field,
    lang: Option<String>,
    mid: bool,
}

#[derive(Debug, Clone)]
struct KeptAt {
    id: Option<String>,
    left: String,
    typed: String,
}

/// Whether two states of a box are the same (both there, and nothing differs).
fn same(a: Option<&Field>, b: Option<&Field>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            a.before == b.before
                && a.after == b.after
                && a.picked.as_deref().unwrap_or("") == b.picked.as_deref().unwrap_or("")
                && a.id == b.id
                && a.selected == b.selected
                && a.composing == b.composing
        }
        _ => false,
    }
}

/// One text box's suggestions.
pub struct Suggester {
    place_kind: Place,
    client: String,
    ctx: Context,
    gate: Gate,
    /// How long the caret rests before its word is checked (ms; [`REST_MS`]).
    rest: Millis,

    grey: Option<Grey>,
    /// The grey word showing is a suggestion inside a text.
    mid: bool,
    /// What was last told (the view).
    view: View,
    /// The text its places are in: the box's when it was last read.
    text: String,
    /// The words typed wrong that were found.
    marks: Vec<Mark>,
    /// Esc hid what shows: nothing shows until the next word begins.
    hidden: bool,
    last: Option<Field>,
    /// An ask for the word at the caret is waiting for its pause to end.
    timer: Option<AskTimer>,
    waiting: bool,
    fix_timer: Option<FixTimer>,
    /// That pause is for a word just ended.
    ended_due: bool,
    /// The box as it was when the word at the caret was last asked for (its answer may hold a fix: no other is needed there).
    all_at: Option<Field>,
    /// A fix of its own is wanted but a request is out: it is asked for when that answers.
    fix_wait: Option<FixWhy>,
    /// The request under way.
    flight: Option<Flight>,
    /// The box as it was when it lost the focus.
    away: Option<Field>,
    pending: Option<Pending>,
    /// The grey word showing is a suggestion that has been counted as shown and has no outcome yet.
    live: bool,
    /// The person typed letters of what shows: an answer with nothing to show leaves it.
    confirmed: bool,
    /// The guesses waiting for the word to be finished, and the one of them whose letters show.
    guesses: Vec<Held>,
    shown_guess: Option<u64>,
    /// The caret's place: whether a word is put in before another, and whether something was typed there.
    place: Option<PlaceState>,
    /// The marks (by `at`) the caret has left: their chip shows again only when the caret is in them.
    passed: HashSet<u64>,
    /// The words kept as typed in this box (lower case): never marked again.
    kept: HashSet<String>,
    /// Where a word still being typed was kept: however it goes on there, it is not marked again.
    kept_at: Vec<KeptAt>,
    /// The fixes counted as shown (typed, word and what stood before it).
    shown_fixes: Vec<String>,
    /// The words the caret rested at (the 16 characters before and the word) that were asked about.
    asked: Vec<String>,
    seq: u64,
    told: Option<View>,
    /// The language the engine answered with, for the grey word showing (it says how words are spaced).
    lang: Option<String>,
    added: Option<Added>,

    // The call that is running.
    now: Millis,
    cur: Option<Field>,
    out: Effects,
    next_request: u64,
    next_guess: u64,
    next_timer: u64,
    announced: Option<Millis>,
}

impl Suggester {
    /// The suggestions of one text box in `place`; `client` names it to the engine (a new request of a client cancels its one before).
    /// Everything is off until [`Suggester::set_gate`].
    pub fn new(place: Place, client: impl Into<String>) -> Suggester {
        Suggester {
            place_kind: place,
            client: client.into(),
            ctx: Context::default(),
            gate: Gate {
                enabled: false,
                state: None,
                places: crate::types::Where::ALL,
                browser: true,
                mid_text: false,
                fix_typos: false,
                space_after: false,
            },
            rest: REST_MS,
            grey: None,
            mid: false,
            view: View::default(),
            text: String::new(),
            marks: Vec::new(),
            hidden: false,
            last: None,
            timer: None,
            waiting: false,
            fix_timer: None,
            ended_due: false,
            all_at: None,
            fix_wait: None,
            flight: None,
            away: None,
            pending: None,
            live: false,
            confirmed: false,
            guesses: Vec::new(),
            shown_guess: None,
            place: None,
            passed: HashSet::new(),
            kept: HashSet::new(),
            kept_at: Vec::new(),
            shown_fixes: Vec::new(),
            asked: Vec::new(),
            seq: 0,
            told: None,
            lang: None,
            added: None,
            now: 0,
            cur: None,
            out: Vec::new(),
            next_request: 0,
            next_guess: 0,
            next_timer: 0,
            announced: None,
        }
    }

    // ---- what the program sets

    /// The switches. They take effect at the next call; call [`Suggester::sync`] after turning one off so that what it hid goes at once
    /// (or use [`Suggester::gate_changed`]).
    pub fn set_gate(&mut self, gate: Gate) {
        self.gate = gate;
    }

    /// The switches, and the box read again at once.
    pub fn gate_changed(&mut self, now: Millis, gate: Gate, field: Option<Field>) -> Effects {
        self.gate = gate;
        self.sync(now, field)
    }

    /// What goes with the text before the caret: the reply being answered, the document before the paragraph, the session. It goes
    /// with the next request.
    pub fn set_context(&mut self, ctx: Context) {
        self.ctx = ctx;
    }

    /// How long the caret rests in a word, which it came to by a caret move, before the word is checked (default [`REST_MS`]).
    pub fn set_rest(&mut self, ms: Millis) {
        self.rest = ms;
    }

    // ---- what it says

    /// What shows after the caret now.
    pub fn grey(&self) -> Option<&Grey> {
        self.grey.as_ref()
    }

    /// Whether the grey word showing is a suggestion inside a text.
    pub fn is_mid(&self) -> bool {
        self.mid && self.grey.is_some()
    }

    /// What was last told with [`Effect::Show`].
    pub fn view(&self) -> &View {
        &self.view
    }

    /// The text the offsets of the view are in: the box's as it was last read.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The words typed wrong that were found, oldest first.
    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    /// The words typed wrong that stand in the box now, with where each stands (bytes of the box's text before + picked + after) and the word that
    /// goes in its place; none while a word is selected, an input method composes, or words typed wrong are not looked for. A word still being typed
    /// (`open`) is told as such. The app joins these into one set with a corrected sentence's changes (docs/desktop.md, "Whole sentences").
    pub fn typo_fixes(&self) -> Vec<TypoFix> {
        let Some(f) = &self.last else { return Vec::new() };
        if f.selected || f.composing || !self.fix_on() {
            return Vec::new();
        }
        let text = text_of(f);
        let mut v: Vec<TypoFix> = place_marks(&text, self.marks.iter().filter(|m| m.id == f.id))
            .into_iter()
            .map(|p| TypoFix {
                at: p.mark.at,
                start: p.spot.start,
                end: p.spot.end,
                typed: text[p.spot.start..p.spot.end].to_string(),
                word: p.mark.word.clone(),
                open: p.mark.open,
            })
            .collect();
        v.sort_by_key(|t| t.start);
        v
    }

    /// The person dismissed these marks (by `at`) together with a corrected sentence: they go, and are not marked again in this box. Unlike Esc on a
    /// chip, nothing is told to the engine or counted: the words are not said to be right.
    pub fn drop_typos(&mut self, ats: &[u64]) -> Effects {
        for &at in ats {
            if let Some(m) = self.marks.iter().find(|m| m.at == at) {
                self.kept.insert(m.typed.to_lowercase());
            }
            self.remove_mark(at);
        }
        self.publish();
        std::mem::take(&mut self.out)
    }

    /// Whether [`Suggester::key`] would take `key` now, by the box as it was last read: Tab and Esc while a grey word or a chip whose Tab
    /// it is shows, → while a grey word shows and nothing follows the caret. The app registers these keys as hotkeys only while this is
    /// true (and releases them when it is not): it never sees a key that is not for the suggestion. Ask again after every call that
    /// returned [`Effect::Show`], and after any other call.
    pub fn takes(&self, key: Key) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let Some(f) = &self.last else { return false };
        if f.composing {
            return false;
        }
        if matches!(key, Key::Tab | Key::Escape) && self.view.fix.as_ref().is_some_and(|x| x.tab) && self.current(f).is_some() {
            return true;
        }
        match key {
            Key::Tab | Key::Escape => self.grey.is_some(),
            Key::Right => self.grey.is_some() && f.after.is_empty(),
        }
    }

    /// The characters that would take back the space just added after a word (empty when no space was added, or anything has happened since):
    /// the program that sees the keys first (the Linux input method) may do the taking back itself as it commits the key, and then tells the
    /// box as it is ([`Suggester::sync`]), which is read as the space gone.
    pub fn take_back_chars(&self) -> String {
        match (&self.added, &self.last) {
            (Some(a), Some(l)) if self.pending.is_none() && same(Some(&a.field), Some(l)) => {
                crate::logic::take_back_chars(a.lang.as_deref())
            }
            _ => String::new(),
        }
    }

    /// Whether a request is out.
    pub fn in_flight(&self) -> bool {
        self.flight.is_some()
    }

    /// Whether an effect that changes the box waits for [`Suggester::applied`].
    pub fn is_busy(&self) -> bool {
        self.pending.is_some()
    }

    // ---- the calls

    fn enter(&mut self, now: Millis, field: Option<Field>) {
        self.now = now;
        self.cur = field;
    }

    /// The end of a call: when the next pause is due (said when it changed), and the effects.
    fn leave(&mut self) -> Effects {
        let due = [self.timer.as_ref().map(|t| t.due), self.fix_timer.as_ref().map(|t| t.due)].into_iter().flatten().min();
        if let Some(d) = due.filter(|&d| self.announced != Some(d)) {
            self.announced = Some(d);
            self.out.push(Effect::WakeAt(d));
        }
        std::mem::take(&mut self.out)
    }

    /// Stop what is under way and show nothing (a blur, a switch turned off, the box gone). The marks stay: they show again when the box
    /// has the focus.
    pub fn reset(&mut self, now: Millis) -> Effects {
        self.enter(now, None);
        self.pending = None;
        self.reset_inner();
        self.leave()
    }

    /// The box may have changed: keep what shows if the person typed exactly its letters, else ask again. `None`: the box has no caret.
    pub fn sync(&mut self, now: Millis, field: Option<Field>) -> Effects {
        self.enter(now, field);
        self.sync_inner();
        self.leave()
    }

    /// A key press, before the box's own handling. The `bool` is true when it was taken (Tab, → at the end of a text, Esc, while
    /// something showed); then the program must not pass the key on.
    pub fn key(&mut self, now: Millis, key: Key, field: Option<Field>) -> (bool, Effects) {
        self.enter(now, field);
        let taken = self.pending.is_none() && self.key_inner(key);
        (taken, self.leave())
    }

    /// The answer to the request `request_id` (`None`: there is none), with the box as it is now.
    pub fn answered(&mut self, now: Millis, request_id: u64, answer: Option<Answer>, field: Option<Field>) -> Effects {
        self.enter(now, field);
        if self.pending.is_none()
            && let Some(fl) = self.flight.take_if(|fl| fl.id == request_id)
        {
            if answer.is_none() {
                self.unasked(&fl);
            }
            self.answered_inner(&fl, answer);
            self.after_flight();
        }
        self.leave()
    }

    /// A time asked for with [`Effect::WakeAt`] has come (or any time: what is not due is left), with the box as it is now.
    pub fn tick(&mut self, now: Millis, field: Option<Field>) -> Effects {
        self.enter(now, field);
        if self.pending.is_none() {
            if self.announced.is_some_and(|a| a <= now) {
                self.announced = None;
            }
            loop {
                let a = self.timer.as_ref().filter(|t| t.due <= now).map(|t| (t.due, t.seq));
                let b = self.fix_timer.as_ref().filter(|t| t.due <= now).map(|t| (t.due, t.seq));
                match (a, b) {
                    (None, None) => break,
                    (Some(a), Some(b)) if b < a => self.fire_fix(),
                    (Some(_), _) => self.fire_ask(),
                    (None, Some(_)) => self.fire_fix(),
                }
            }
        }
        self.leave()
    }

    /// An [`Effect::Insert`] or [`Effect::Replace`] was carried out: the box as it is then.
    pub fn applied(&mut self, now: Millis, field: Option<Field>) -> Effects {
        self.enter(now, field);
        self.finish(true);
        self.leave()
    }

    /// An [`Effect::Replace`] could not be carried out (the box is as it was).
    pub fn apply_failed(&mut self, now: Millis, field: Option<Field>) -> Effects {
        self.enter(now, field);
        self.finish(false);
        self.leave()
    }

    /// The right word goes in the place of the word at the caret (the chip's tap; Tab does it too when the chip owns it).
    pub fn accept(&mut self, now: Millis, field: Option<Field>) -> Effects {
        self.enter(now, field);
        if self.pending.is_none() {
            self.accept_inner();
        }
        self.leave()
    }

    /// The word is kept as it stands (the chip's ×, or Esc): its mark goes, and it is never marked again in this box, nor by the engine.
    pub fn keep(&mut self, now: Millis, field: Option<Field>) -> Effects {
        self.enter(now, field);
        if self.pending.is_none() {
            self.keep_inner();
        }
        self.leave()
    }

    /// What Tab does with the grey word (also a tap on the chip of one inside a text): takes the word, and the next one becomes the one
    /// shown.
    pub fn tab(&mut self, now: Millis, field: Option<Field>) -> Effects {
        self.enter(now, field);
        if self.pending.is_none() {
            self.tab_inner();
        }
        self.leave()
    }

    // ---- what is told: the grey word, the marks, and the chip

    /// Whether words typed wrong are looked for here now.
    fn fix_on(&self) -> bool {
        self.gate.fix_typos && allowed(&self.gate, self.place_kind)
    }

    /// The mark whose chip shows now, if any.
    fn current(&self, f: &Field) -> Option<Placed<'_>> {
        if f.selected || f.composing || !self.fix_on() {
            return None;
        }
        let text = text_of(f);
        let placed = place_marks(&text, self.marks.iter().filter(|m| m.id == f.id));
        current_mark(&placed, &text, f.before.len(), Some(&self.passed))
    }

    /// A fix's chip shows for the word the caret is in or right after: Tab is its, and no word is suggested inside a text there.
    fn fix_here(&self, f: &Field) -> bool {
        self.current(f).is_some_and(|c| caret_at_word(&text_of(f), c.spot, f.before.len()))
    }

    /// What the box shows now, told to whoever draws it when any of it changed.
    fn publish(&mut self) {
        let f = self.last.clone();
        let text = f.as_ref().map(text_of).unwrap_or_default();
        self.text.clone_from(&text);
        let fix_on = self.fix_on();
        let v = {
            let placed = match &f {
                Some(f) if fix_on => place_marks(&text, self.marks.iter().filter(|m| m.id == f.id)),
                _ => Vec::new(),
            };
            let cur = match &f {
                Some(f) if !placed.is_empty() && !f.selected && !f.composing && fix_on => {
                    current_mark(&placed, &text, f.before.len(), Some(&self.passed))
                }
                _ => None,
            };
            let mut marks: Vec<Spot> = placed.iter().map(|x| x.spot).collect();
            marks.sort_by_key(|s| s.start);
            View {
                grey: self.grey.clone(),
                mid: self.grey.is_some() && self.mid,
                marks,
                fix: cur.map(|c| FixView {
                    start: c.spot.start,
                    end: c.spot.end,
                    typed: text[c.spot.start..c.spot.end].to_string(),
                    word: c.mark.word.clone(),
                    tab: fix_owns_tab(&text, c.spot, f.as_ref().map_or(0, |f| f.before.len()), self.grey.is_some()),
                }),
            }
        };
        if self.told.as_ref() == Some(&v) {
            return;
        }
        self.told = Some(v.clone());
        self.view = v.clone();
        self.out.push(Effect::Show(v));
    }

    /// Count what suggestions did; a suggestion inside a text counts in the keys of its own.
    fn count(&mut self, c: Counts) {
        self.out.push(Effect::Count(if self.mid { to_mid(&c) } else { c }));
    }

    fn show(&mut self, g: Option<Grey>, mid: bool) {
        if g == self.grey && (g.is_none() || mid == self.mid) {
            return self.publish();
        }
        // Hidden with no verdict (Esc, a blur, a caret move, sending): neither right nor wrong.
        if g.is_none() {
            self.live = false;
            self.shown_guess = None;
            self.confirmed = false;
        }
        self.mid = g.is_some() && mid;
        self.grey = g;
        self.publish();
    }

    /// A new suggestion is showing (inside a text, or at its end): counted as shown, and waiting for what the person does with it.
    fn began(&mut self, mid: bool) {
        self.live = true;
        self.shown_guess = None;
        self.confirmed = false;
        self.mid = mid;
        self.count(Counts { shown: 1, ..Counts::default() });
    }

    /// The suggestion showing has an outcome (taken, typed through, or something else typed): its guess is judged so.
    fn verdict(&mut self, right: bool) {
        let Some(id) = self.shown_guess.take() else { return };
        if let Some(at) = self.guesses.iter().position(|h| h.id == id) {
            let h = self.guesses.remove(at);
            self.out.push(Effect::Judge { plan: h.g.plan, conf: h.g.conf, right });
        }
    }

    /// Keep the guess an answer about `asked` holds, to be judged (one per place in the word: a later one replaces it).
    fn note(&mut self, asked: &Field, r: Option<&Answer>) -> Option<u64> {
        let g = guess_of(asked, r)?;
        let shown = self.shown_guess;
        self.guesses
            .retain(|x| Some(x.id) == shown || x.g.base.before != asked.before || x.g.base.after != asked.after || x.g.base.id != asked.id);
        let id = self.next_guess;
        self.next_guess += 1;
        self.guesses.push(Held { id, g });
        while self.guesses.len() > GUESSES_MAX {
            self.guesses.remove(0);
        }
        Some(id)
    }

    /// The letters showing are the rest of `g`'s word (`typed` bytes of it typed already): their outcome judges it.
    fn link(&mut self, g: Option<u64>, typed: usize) {
        let (Some(id), Some(grey)) = (g, &self.grey) else { return };
        if grey.word.is_empty() {
            return;
        }
        if self.guesses.iter().any(|h| h.id == id && h.g.word.get(typed..) == Some(grey.word.as_str())) {
            self.shown_guess = Some(id);
        }
    }

    /// Judge the guesses whose word the person has finished by now.
    fn judge_guesses(&mut self, now: &Field) {
        let shown = self.shown_guess;
        let mut keep = Vec::new();
        for h in std::mem::take(&mut self.guesses) {
            // (What shows is judged by what is done with it.)
            if Some(h.id) == shown {
                keep.push(h);
                continue;
            }
            let Some(typed) = typed_between(Some(&h.g.base), now) else { continue };
            // A second space or a new line where the word would begin: no word was typed there.
            if h.g.base.before.chars().next_back().is_some_and(is_space) && typed.chars().next().is_some_and(is_space) {
                continue;
            }
            match verdict_of(&h.g.word, typed) {
                None => keep.push(h),
                Some(right) => self.out.push(Effect::Judge { plan: h.g.plan, conf: h.g.conf, right }),
            }
        }
        self.guesses = keep;
    }

    /// No verdict for the guesses waiting (a deletion, a caret move, a paste, the box gone).
    fn forget(&mut self) {
        self.guesses.clear();
        self.shown_guess = None;
    }

    /// The request under way is no longer wanted: its answer is not waited for, and the engine stops working on it.
    fn cancel(&mut self) {
        if let Some(fl) = self.flight.take() {
            self.out.push(Effect::Cancel { request_id: fl.id });
            self.unasked(&fl);
        }
    }

    /// A request that had no answer: the word the caret rested at may be asked about again.
    fn unasked(&mut self, fl: &Flight) {
        if let Some(k) = &fl.key {
            self.asked.retain(|x| x != k);
        }
    }

    /// Every mark goes (the switch was turned off).
    fn drop_marks(&mut self) {
        self.marks.clear();
        self.passed.clear();
    }

    /// The space added after a word has stayed (anything but a taking back came next): it counts as a character a suggestion put in. A
    /// space taken back is never counted.
    fn settle(&mut self) {
        if let Some(a) = self.added.take() {
            self.out.push(Effect::Count(Self::added_count(a.mid)));
        }
    }

    fn added_count(mid: bool) -> Counts {
        let c = Counts { saved: 1, ..Counts::default() };
        if mid { to_mid(&c) } else { c }
    }

    fn reset_inner(&mut self) {
        self.settle();
        self.timer = None;
        self.fix_timer = None;
        self.waiting = false;
        self.ended_due = false;
        self.fix_wait = None;
        self.cancel();
        if self.last.is_some() {
            self.away = self.last.clone();
        }
        self.last = None;
        self.place = None;
        self.all_at = None;
        self.forget();
        self.show(None, false);
    }

    fn sync_inner(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let gate = self.gate;
        let ok = allowed(&gate, self.place_kind);
        if !ok || !gate.fix_typos {
            self.drop_marks();
        }
        let f = match self.cur.clone() {
            Some(f) if ok => f,
            _ => return self.reset_inner(),
        };
        // Suggest inside a text turned off while one shows.
        if self.mid && self.grey.is_some() && !gate.mid_text {
            self.show(None, false);
        }
        let prev = self.last.clone();
        if same(prev.as_ref(), Some(&f)) {
            return self.publish();
        }
        let caught_up = self.added.as_ref().is_some_and(|a| {
            !prev.as_ref().is_some_and(|p| same(Some(p), Some(&a.field)))
                && !f.selected
                && !f.composing
                && f.before == a.field.before
                && f.after == a.field.after
                && f.id == a.field.id
        });
        // (When the box only now shows the insertion, the space is there and may be taken back: `added` stays.)
        if !caught_up && let Some(a) = self.added.take() {
            // Punctuation typed right after the added space, with the caret after it and nothing else changed: the space goes, as a
            // typo's fix goes in (the box is read again when it is done, and the rest of this call is done then).
            let typed = typed_between(prev.as_ref(), &f)
                .filter(|_| {
                    let p = prev.as_ref();
                    !f.selected && !f.composing && p.is_some_and(|p| !p.selected && !p.composing && same(Some(p), Some(&a.field)))
                })
                .filter(|t| takes_back(t, a.lang.as_deref()))
                .map(str::to_string);
            // The box did it already (the input method, as it committed the key): the space is gone and the mark stands in its place.
            let done = prev.as_ref().filter(|p| {
                same(Some(p), Some(&a.field))
                    && !f.selected
                    && !f.composing
                    && f.after == p.after
                    && f.id == p.id
                    && f.before.strip_prefix(&p.before[..p.before.len() - 1]).is_some_and(|t| takes_back(t, a.lang.as_deref()))
            });
            if let Some(p) = done {
                let word_only = Field { before: p.before[..p.before.len() - 1].to_string(), ..p.clone() };
                return self.sync_body(Some(word_only), f);
            }
            match (typed, &prev) {
                (Some(typed), Some(p)) => {
                    let start = p.before.len() - 1;
                    let word_only = Field { before: p.before[..start].to_string(), ..p.clone() };
                    self.pending = Some(Pending::TakeBack { prev: prev.clone(), read: f.clone(), word_only, mid: a.mid });
                    self.out.push(Effect::Replace { start, end: start + 1 + typed.len(), word: typed });
                    return;
                }
                _ => self.out.push(Effect::Count(Self::added_count(a.mid))),
            }
        }
        self.sync_body(prev, f);
    }

    /// The rest of `sync_inner`: the box changed from `prev` to `f`.
    fn sync_body(&mut self, prev: Option<Field>, f: Field) {
        let gate = self.gate;
        self.last = Some(f.clone());
        if self.hidden && starts_word(&f) {
            self.hidden = false;
        }
        // The request under way stays while the box only grows from what it was asked about.
        let stale = self
            .flight
            .as_ref()
            .is_some_and(|fl| f.selected || typed_between(Some(&fl.field), &f).is_none() || self.now.saturating_sub(fl.at) > MAX_FLIGHT_MS);
        if stale {
            self.cancel();
        }
        let typed: Option<String> = typed_between(prev.as_ref(), &f).map(str::to_string);
        // What was typed here (not what Tab inserted, which `finish` has already read; not a paste or dictation, nor an input method's text).
        let grown = if prev.as_ref().is_some_and(|p| p.composing) || f.composing { 0 } else { typed_chars(typed.as_deref()) };
        if grown > 0 {
            self.out.push(Effect::Count(Counts { typed_chars: grown, ..Counts::default() }));
        }
        self.place = Some(place_of(self.place.as_ref(), prev.as_ref(), &f, grown > 0, false));
        let moved_from = prev.clone().or_else(|| self.away.clone());
        self.marks_moved(moved_from.as_ref(), &f);
        self.away = None;
        let typed_now = typed.as_deref().filter(|t| !t.is_empty());
        if self.live
            && let Some(g) = self.grey.clone()
        {
            if let Some(t) = typed_now {
                let v = judge_typed(&g, t);
                if v.through > 0 || v.wrong || v.fresh {
                    self.count(Counts {
                        typed_through: v.through,
                        wrong: u64::from(v.wrong),
                        shown: u64::from(v.fresh),
                        ..Counts::default()
                    });
                }
                if v.wrong {
                    self.live = false;
                }
                // Judged as a hidden guess is (the whole word, then what ends it), so both count alike: a word typed through and
                // then made longer was not the word. Another letter is wrong at once.
                if v.wrong {
                    self.verdict(false);
                } else if v.through > 0 && !g.word.is_empty() {
                    self.shown_guess = None;
                }
            } else if backspaced(prev.as_ref(), &f) {
                self.count(Counts { wrong: 1, ..Counts::default() });
                self.live = false;
                // No verdict, as for a hidden guess: Backspace often mends a typo, not the guess (the deletion forgets the guesses below).
            }
        }
        // A deletion, a caret move, a paste or dictation: what the word was meant to be is no longer clear.
        if prev.is_some() && typed.as_deref().is_none_or(|t| char_count(t) > TYPED_MAX) {
            self.forget();
        }
        self.judge_guesses(&f);
        self.fix_schedule(prev.as_ref(), &f, typed.as_deref(), grown, &gate);
        if let (Some(g), Some(t)) = (self.grey.clone(), typed_now) {
            let rest = match consume(&g, t) {
                Consumed::Mismatch => None,
                Consumed::All => Some(None),
                Consumed::Rest(r) => Some(Some(r)),
            };
            if let Some(rest) = rest {
                // Typed what shows: the rest stays, and no new request, until all of it is typed.
                self.timer = None;
                self.waiting = false;
                let mid = self.mid;
                let more = rest.is_some();
                self.show(rest, mid);
                if more {
                    self.confirmed = true;
                    return;
                }
            }
        }
        self.ask(&f, false);
    }

    /// After a change of the box: the marks that no longer stand in it are gone (a box that was emptied has none), and the ones the caret
    /// has left (moved away from, or gone on from by more than 6 words or a line) are passed: their chip shows again only when the caret
    /// is in them.
    fn marks_moved(&mut self, prev: Option<&Field>, f: &Field) {
        let text = text_of(f);
        self.marks.retain(|m| m.id != f.id || (!text.is_empty() && find_mark(&text, m).is_some()));
        let moved = prev.is_some_and(|p| p.id == f.id && text_of(p) == text && p.before.len() != f.before.len());
        let caret = f.before.len();
        let mut inside = Vec::new();
        let mut left = Vec::new();
        for x in place_marks(&text, self.marks.iter().filter(|m| m.id == f.id)) {
            if x.spot.start <= caret && caret <= x.spot.end {
                inside.push(x.mark.at);
            } else if moved || left_behind(&text, x.spot, caret) {
                left.push(x.mark.at);
            }
        }
        for at in inside {
            self.passed.remove(&at);
        }
        self.passed.extend(left);
        let marks = &self.marks;
        self.passed.retain(|at| marks.iter().any(|m| m.at == *at));
    }

    // ---- when to ask

    /// Where a word may be suggested now: at the end of a text, inside it, or nowhere.
    fn spot(&self, f: &Field) -> Option<Slot> {
        let where_ = if self.hidden {
            None
        } else {
            spot_of(f, self.place.as_ref().is_some_and(|p| p.typed), self.place.as_ref().is_some_and(|p| p.seam))
        };
        if where_ == Some(Slot::Mid) && !self.gate.mid_text { None } else { where_ }
    }

    fn timer_seq(&mut self) -> u64 {
        self.next_timer += 1;
        self.next_timer
    }

    /// Ask for a suggestion at the caret, after a pause of 30 ms. `keep`: what shows stays until the answer. While a request is under
    /// way none is sent: its answer asks about the box as it is then.
    fn ask(&mut self, f: &Field, keep: bool) {
        self.timer = None;
        self.waiting = false;
        if !keep {
            self.show(None, false);
        }
        let Some(where_) = self.spot(f) else { return self.show(None, false) };
        if self.flight.is_some() {
            return;
        }
        self.waiting = true;
        let seq = self.timer_seq();
        self.timer = Some(AskTimer { due: self.now + DEBOUNCE_MS, seq, field: f.clone(), mid: where_ == Slot::Mid });
    }

    fn fire_ask(&mut self) {
        let Some(t) = self.timer.take() else { return };
        self.waiting = false;
        self.fly(t.field, Want::All, t.mid, None);
    }

    fn fire_fix(&mut self) {
        let Some(t) = self.fix_timer.take() else { return };
        self.fix_fire(t.why);
    }

    /// Ask for a fix of its own after punctuation was typed right after a word (at the usual pause; a space too, where the word at the
    /// caret is not asked for, whose answer would hold the fix), or once the caret has rested (REST_MS) in or at the end of a word that it
    /// came to by a caret move.
    fn fix_schedule(&mut self, prev: Option<&Field>, f: &Field, typed: Option<&str>, grown: u64, gate: &Gate) {
        self.fix_timer = None;
        // (More punctuation in the pause after the first: still to be asked for.)
        let due = self.ended_due && word_ended(&f.before);
        self.ended_due = false;
        if typed.is_none() {
            self.fix_wait = None;
        }
        if !gate.fix_typos || f.selected || f.composing {
            return;
        }
        if typed.is_some_and(|t| !t.is_empty())
            && grown > 0
            && (due || punct_after_word(&f.before) || (space_after_word(&f.before) && self.spot(f).is_none()))
        {
            self.ended_due = true;
            let seq = self.timer_seq();
            self.fix_timer = Some(FixTimer { due: self.now + DEBOUNCE_MS, seq, why: FixWhy::Ended });
            return;
        }
        let arrived = prev.is_none_or(|p| p.id != f.id || (text_of(p) == text_of(f) && (p.before.len() != f.before.len() || p.selected)));
        if arrived && word_around(&text_of(f), f.before.len()).is_some() {
            let seq = self.timer_seq();
            self.fix_timer = Some(FixTimer { due: self.now + self.rest, seq, why: FixWhy::Rest });
        }
    }

    fn fix_fire(&mut self, why: FixWhy) {
        self.ended_due = false;
        let Some(f) = self.cur.clone() else { return };
        // (A change not read yet is asked about once it is.)
        if f.selected || f.composing || !self.fix_on() || !same(self.last.as_ref(), Some(&f)) {
            return;
        }
        let mut key = None;
        match why {
            FixWhy::Ended => {
                if !word_ended(&f.before) && !space_after_word(&f.before) {
                    return;
                }
            }
            FixWhy::Rest => {
                // The word at the caret was asked for as it is: its answer has the fix too.
                if same(self.all_at.as_ref(), Some(&f)) {
                    return;
                }
                let text = text_of(&f);
                let Some(w) = word_around(&text, f.before.len()) else { return };
                let k = asked_key(&text, w);
                if self.asked.contains(&k) {
                    return;
                }
                key = Some(k);
            }
        }
        // Never two requests at once: it is asked for when the one out has answered.
        if self.flight.is_some() || self.waiting {
            self.fix_wait = Some(why);
            return;
        }
        if let Some(k) = &key {
            self.asked.push(k.clone());
            if self.asked.len() > ASKED_MAX {
                self.asked.remove(0);
            }
        }
        self.fly(f, Want::Fix, false, key);
    }

    /// A request has answered: a fix of its own that waited for it goes now, unless the word at the caret is asked for (its answer has
    /// the fix too).
    fn after_flight(&mut self) {
        let Some(why) = self.fix_wait else { return };
        if self.flight.is_some() || self.waiting {
            return;
        }
        self.fix_wait = None;
        self.fix_fire(why);
    }

    /// Send a request for the box as it is: the word at the caret (and a fix), or a fix alone (`key`: of the word the caret rests at).
    fn fly(&mut self, f: Field, kind: Want, mid: bool, key: Option<String>) {
        let id = self.next_request;
        self.next_request += 1;
        let asked = if key.is_some() { into_word(&f) } else { f.clone() };
        if kind == Want::All {
            self.all_at = Some(f.clone());
            self.fix_wait = None;
        }
        let request = match kind {
            Want::Fix => fix_request_of(self.place_kind, &asked, &self.ctx, &self.client),
            Want::All if mid => mid_request_of(self.place_kind, &f, &self.ctx, &self.client, self.place.as_ref().is_some_and(|p| p.seam)),
            Want::All => request_of(self.place_kind, &f, &self.ctx, &self.client),
        };
        self.flight = Some(Flight { field: f, asked, id, at: self.now, kind, mid, key });
        self.out.push(Effect::Ask { request_id: id, request });
    }

    /// An answer about the box as it was (`fl.field`): shown if the box is still so; what is left of it if the person has since typed
    /// letters of its grey word; else dropped. A box that has moved on is asked about again. A fix in it is taken when the word still
    /// stands where it was found.
    fn answered_inner(&mut self, fl: &Flight, r: Option<Answer>) {
        let asked = &fl.field;
        // A change not read yet (its event is still to be handled) is read first, so no letter is used up twice.
        if !same(self.last.as_ref(), self.cur.as_ref()) {
            self.sync_inner();
        }
        let Some(now) = self.cur.clone() else { return };
        if !allowed(&self.gate, self.place_kind) {
            return;
        }
        if let Some(typed) = typed_between(Some(asked), &now).map(str::to_string)
            && !now.selected
            && !now.composing
        {
            self.take_fix(&fl.asked, &now, r.as_ref(), typed.is_empty());
            if fl.kind == Want::All {
                // A guess inside a text is never judged: the thresholds are fitted to the words at the end of a text.
                let guess = if fl.mid { None } else { self.note(asked, r.as_ref()) };
                let mut g = after_space(grey_of(r.as_ref()), &asked.before);
                if g.is_some() {
                    self.lang = r.as_ref().and_then(|r| r.lang.clone());
                }
                // Inside a text one chip shows at a time, and a word typed wrong comes first.
                if fl.mid {
                    g = match g {
                        Some(g) if !g.word.is_empty() && !self.fix_here(&now) => Some(Grey { word: g.word, next: String::new() }),
                        _ => None,
                    };
                }
                if typed.is_empty() {
                    self.apply(g, guess, fl.mid);
                } else if let Some(g) = g.filter(|_| self.grey.is_none() && !self.hidden) {
                    let left = match consume(&g, &typed) {
                        Consumed::Rest(rest) => after_space(Some(rest), &now.before),
                        _ => None,
                    };
                    if let Some(left) = left {
                        self.began(fl.mid);
                        self.show(Some(left), fl.mid);
                        self.confirmed = true;
                        self.link(guess, typed.len());
                    }
                }
            }
            if self.mid && self.grey.is_some() && self.fix_here(&now) {
                self.show(None, false);
            }
            self.judge_guesses(&now);
        }
        if !same(Some(&now), Some(asked)) {
            let keep = self.grey.is_some();
            self.ask(&now, keep);
        }
        self.publish();
    }

    /// An answer for the box as it is now.
    fn apply(&mut self, g: Option<Grey>, guess: Option<u64>, mid: bool) {
        let Some(g) = g else {
            if !self.confirmed {
                self.show(None, false);
            }
            return;
        };
        if same_grey(Some(&g), self.grey.as_ref()) && mid == self.mid {
            return;
        }
        // The same grey word with another next word is the same suggestion.
        if self.live && !g.word.is_empty() && self.grey.as_ref().is_some_and(|c| c.word == g.word) && mid == self.mid {
            return self.show(Some(g), mid);
        }
        self.began(mid);
        self.show(Some(g), mid);
        self.link(guess, 0);
    }

    // ---- words typed wrong

    /// The fix an answer holds becomes a mark when, in the text as it was asked about, the word stands where it says and it still stands
    /// in the box now; an answer for the same place with no fix takes away the open mark there (a closed one stays). No answer at all (the
    /// models are loading, the request was dropped) changes nothing.
    fn take_fix(&mut self, asked: &Field, now: &Field, r: Option<&Answer>, unchanged: bool) {
        let Some(r) = r else { return };
        if !self.fix_on() {
            return;
        }
        let text = format!("{}{}", asked.before, asked.after);
        let caret = asked.before.len();
        let fx = r.fix.as_ref();
        // Where the word begins, when the engine's count lands on a character.
        let from = fx.and_then(|fx| back_to_byte(&asked.before, fx.back));
        // An answer about the box as it is, with nothing about the word at the caret: the open mark there (found earlier in it) is no
        // longer one.
        if unchanged {
            self.marks.retain(|m| {
                if !m.open || m.id != asked.id {
                    return true;
                }
                let Some(s) = find_mark(&text, m) else { return true };
                if !caret_at_word(&text, s, caret) {
                    return true;
                }
                match (fx, from) {
                    (Some(fx), Some(from)) if !fx.typed.is_empty() && !fx.word.is_empty() => {
                        s.start < from + fx.typed.len() && from < s.end
                    }
                    _ => false,
                }
            });
        }
        let Some(fx) = fx.filter(|fx| !fx.typed.is_empty() && !fx.word.is_empty()) else { return };
        let Some(from) = from else { return };
        if !text[from..].starts_with(&fx.typed) || self.kept.contains(&fx.typed.to_lowercase()) {
            return;
        }
        let mut m = Mark {
            typed: fx.typed.clone(),
            word: fx.word.clone(),
            conf: fx.conf,
            open: fx.open,
            left: left_of(&text, from),
            at: 0,
            id: asked.id.clone(),
        };
        if self.kept_at.iter().any(|k| k.id == m.id && k.left == m.left && m.typed.starts_with(&k.typed)) {
            return;
        }
        let now_text = text_of(now);
        let Some(spot) = find_mark(&now_text, &m) else { return };
        // The word before the one being typed is told again with each answer: a mark that is there already stays as it is.
        if !m.open && self.marks.iter().any(|x| !x.open && x.id == m.id && x.left == m.left && x.typed == m.typed && x.word == m.word) {
            return;
        }
        // A mark at this place is the same word, judged again (an open one as it has gone on since): this one takes its place, and is not
        // counted as another.
        let n = self.marks.len();
        self.marks.retain(|x| {
            if x.id != m.id {
                return true;
            }
            if x.left == m.left && x.typed == m.typed {
                return false;
            }
            let s = if x.open { find_mark(&now_text, x) } else { None };
            !s.is_some_and(|s| s.start < spot.end && spot.start < s.end)
        });
        let again = self.marks.len() < n;
        self.seq += 1;
        m.at = self.seq;
        let key = format!("{}\u{0}{}\u{0}{}", m.typed, m.word, m.left);
        self.marks.push(m);
        while self.marks.len() > MARKS_MAX {
            self.marks.remove(0);
        }
        if self.shown_fixes.contains(&key) {
            return;
        }
        self.shown_fixes.push(key);
        if self.shown_fixes.len() > SHOWN_MAX {
            self.shown_fixes.remove(0);
        }
        if !again {
            self.out.push(Effect::Count(Counts { fix_shown: 1, ..Counts::default() }));
        }
    }

    fn remove_mark(&mut self, at: u64) {
        self.marks.retain(|x| x.at != at);
        self.passed.remove(&at);
    }

    fn accept_inner(&mut self) {
        let Some(f) = self.cur.clone() else { return };
        let Some((mark_at, spot, open, word)) = self.current(&f).map(|c| (c.mark.at, c.spot, c.mark.open, c.mark.word.clone())) else {
            return;
        };
        self.settle();
        let caret = f.before.len();
        // An open mark's word was still being typed: it is replaced from its start to the caret.
        let end = if open && caret >= spot.start && caret <= spot.end { caret } else { spot.end };
        self.timer = None;
        self.fix_timer = None;
        self.waiting = false;
        self.cancel();
        self.pending = Some(Pending::Replace { mark_at });
        self.out.push(Effect::Replace { start: spot.start, end, word });
    }

    fn keep_inner(&mut self) {
        let Some(f) = self.cur.clone().or_else(|| self.last.clone()) else { return };
        let Some((at, spot, open, id, left, typed)) =
            self.current(&f).map(|c| (c.mark.at, c.spot, c.mark.open, c.mark.id.clone(), c.mark.left.clone(), c.mark.typed.clone()))
        else {
            return;
        };
        let word = text_of(&f)[spot.start..spot.end].to_string();
        self.remove_mark(at);
        self.kept.insert(word.to_lowercase());
        if open {
            self.kept_at.push(KeptAt { id, left, typed });
            if self.kept_at.len() > ASKED_MAX {
                self.kept_at.remove(0);
            }
        }
        self.out.push(Effect::KeepWord(word));
        self.out.push(Effect::Count(Counts { fix_kept: 1, ..Counts::default() }));
        self.publish();
    }

    // ---- keys

    fn key_inner(&mut self, key: Key) -> bool {
        // An input method's key is its own.
        if self.cur.as_ref().is_some_and(|f| f.composing) {
            return false;
        }
        // A word typed wrong, with Tab to put the right one in: the chip's keys, while its Tab is not the grey word's.
        if self.view.fix.as_ref().is_some_and(|f| f.tab) && matches!(key, Key::Tab | Key::Escape) {
            // (Not for a chip about to go: the box has changed since it was drawn.)
            if let Some(f) = self.cur.clone()
                && self.current(&f).is_some()
            {
                if key == Key::Tab {
                    self.accept_inner();
                } else {
                    self.keep_inner();
                }
                return true;
            }
        }
        let Some(g) = self.grey.clone() else { return false };
        match key {
            Key::Escape => {
                self.hidden = true;
                self.cancel();
                self.timer = None;
                self.waiting = false;
                self.show(None, false);
                true
            }
            Key::Tab => {
                self.tab_inner();
                true
            }
            Key::Right => {
                // Inside a text → is the box's own: the caret moves.
                match &self.cur {
                    Some(f) if f.after.is_empty() => {}
                    _ => return false,
                }
                self.take_with(&g, true);
                true
            }
        }
    }

    fn tab_inner(&mut self) {
        let Some(g) = self.grey.clone() else { return };
        self.take_with(&g, false);
    }

    /// Tab (`all` false) or → (`all`: the word and the next one) takes the grey word, with a space after it when the rules say so.
    fn take_with(&mut self, g: &Grey, all: bool) {
        self.settle();
        let ctx = self.cur.as_ref().map(|f| TakeCtx {
            before: &f.before,
            after: &f.after,
            lang: self.lang.as_deref(),
            space_after: self.gate.space_after,
        });
        let t = take(g, all, ctx.as_ref());
        // The added space counts once it has stayed (`settle`).
        let plain = if t.space { &t.insert[..t.insert.len() - 1] } else { &t.insert[..] };
        let counts = taken_counts(g, plain, all);
        self.take(t, counts);
    }

    /// Put what was taken in the box (the program does it), and show what follows it (`finish`).
    fn take(&mut self, t: Taken, counts: Counts) {
        // Right, and the keystrokes it saved; what it inserts is read as the box's state now, so it is never counted as typed.
        let mid = self.mid;
        self.count(counts);
        if self.grey.as_ref().is_some_and(|g| !g.word.is_empty()) {
            self.verdict(true);
        }
        self.live = false;
        self.shown_guess = None;
        self.confirmed = false;
        self.cancel();
        self.fix_timer = None;
        let space = t.space.then(|| (self.lang.clone(), mid, t.insert.clone()));
        self.pending = Some(Pending::Insert { prev: self.last.clone(), grey: t.grey, space });
        self.out.push(Effect::Insert(t.insert));
    }

    /// The box as it is after an insertion or a replacement.
    fn finish(&mut self, done: bool) {
        match self.pending.take() {
            None => {}
            Some(Pending::Insert { prev, grey, space }) => {
                let f = self.cur.clone();
                self.last = f.clone();
                if let Some((lang, mid, insert)) = space {
                    // The box as the insertion makes it: a program that is slow to say its text (a browser) may still read as before, and the loop
                    // finds it so when the box catches up (`sync_inner`).
                    let field = match (&prev, &f) {
                        (Some(p), _) if !p.selected && !p.composing => Some(Field {
                            before: format!("{}{insert}", p.before),
                            after: p.after.clone(),
                            id: p.id.clone(),
                            ..Field::default()
                        }),
                        (_, Some(f)) if f.before.ends_with(' ') => Some(f.clone()),
                        _ => None,
                    };
                    self.added = field.map(|field| Added { field, lang, mid });
                }
                if let Some(f) = &f {
                    // Taking a suggestion is typing there: a word may be suggested inside a text from here on.
                    self.place = Some(place_of(self.place.as_ref(), prev.as_ref(), f, false, true));
                    self.marks_moved(None, f);
                }
                // The next word is now the grey word: a new suggestion.
                let some = grey.is_some();
                if some {
                    self.began(false);
                }
                self.show(grey, false);
                if let Some(f) = &f {
                    self.ask(f, some);
                }
            }
            Some(Pending::TakeBack { prev, read, word_only, mid }) => {
                let f2 = self.cur.clone();
                let typed = &read.before[word_only.before.len() + 1..];
                let expected = format!("{}{}", word_only.before, typed);
                match f2 {
                    // Done: as if the punctuation had been typed right after the word.
                    Some(f2)
                        if done && f2.before == expected && f2.after == read.after && f2.id == read.id && !f2.selected && !f2.composing =>
                    {
                        self.sync_body(Some(word_only), f2)
                    }
                    // It could not be done: the space stays.
                    f2 => {
                        self.out.push(Effect::Count(Self::added_count(mid)));
                        match f2.filter(|_| done) {
                            Some(f2) => self.sync_body(prev, f2),
                            None => self.sync_body(prev, read),
                        }
                    }
                }
            }
            Some(Pending::Replace { mark_at }) => {
                self.remove_mark(mark_at);
                let f2 = self.cur.clone();
                let seam = self.place.as_ref().is_some_and(|p| {
                    p.seam && Some(&p.after) == f2.as_ref().map(|f| &f.after) && Some(&p.id) == f2.as_ref().map(|f| &f.id)
                });
                self.last = f2.clone();
                if !done {
                    return self.publish();
                }
                self.out.push(Effect::Count(Counts { fix_taken: 1, ..Counts::default() }));
                self.forget();
                if let Some(f2) = &f2 {
                    // As after typing there: the word at the caret may be asked for again.
                    self.place =
                        Some(PlaceState { before: f2.before.clone(), after: f2.after.clone(), id: f2.id.clone(), seam, typed: true });
                    self.marks_moved(None, f2);
                }
                self.show(None, false);
                if let Some(f2) = &f2 {
                    self.ask(f2, false);
                }
                self.publish();
            }
        }
    }
}
