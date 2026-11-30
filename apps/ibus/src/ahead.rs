//! The box as it is *now*, which is ahead of what the program last said.
//!
//! The input method sees a key before the program's text changes: `ProcessKeyEvent` comes first, the program handles the key when the
//! answer is false, and its text reaches us later (`SetSurroundingText`, which GTK sends before the next key and on request, other
//! toolkits when they like). An answer made for the text before a key must never be shown or taken after it, so from the moment a key that
//! types is passed on the box is *ahead*: [`Ahead`] keeps the last text the program sent (`confirmed`), the edits made since (`ops`: the
//! keys passed on, and what this engine committed itself), and the text they make (`model`), which is what the loop reads.
//!
//! A text that arrives ([`Ahead::confirm`]) may be older than some of the edits (a snapshot sent before a key: a program that is behind, Firefox
//! on a slow computer many letters), or newer than all of them, or none of the two (the program did something else). The states the edits make one
//! after the other are tried against it **by their text** (the caret of a snapshot lags as well: Firefox sets its text and its caret apart): the
//! latest state with that text is where the program is, the edits up to it are done, and the later ones stay. A text that is the one *before* the
//! edits changes nothing: the edits stand, however long it takes (Firefox sends its text before each key, so its last letter is not confirmed until
//! the next key, which may never come). A text that none of the states has is believed and the edits are forgotten. The model therefore comes to rest
//! on a text the program has said and the engine's own edits after it, never on an older snapshot.
//!
//! The edits stay until the program's text says what became of them. An edit that cannot be worked out (an arrow, Return, a shortcut) makes the model
//! unknown: the box is left alone until the next text.

use crate::surround::Surround;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Edits that stand against a text that is the one from before them: more than this many and the program has not taken them (a box that took no letter, a limit).
pub const MOST_PENDING: usize = 32;
/// Keys that can be kept for the first text to be matched against.
pub const LOST_MAX: usize = 64;
/// Edits kept for texts to be matched against (the first text of a box, then the program's text only when this many have passed).
pub const CHAIN_MAX: usize = 256;
/// For this long after a key the caret of a text that is the text the model has is taken for lagging.
pub const CARET_LAG: Duration = Duration::from_millis(2000);
/// A key that comes this long after the newest edit finds the program caught up: the text that came before it is the text it holds.
pub const QUIET: Duration = Duration::from_millis(400);
/// An edit that cannot be worked out (an arrow, a click) is resolved by the next text, except a text from before it that comes within this long.
pub const LATE: Duration = Duration::from_millis(150);

/// What a key or the engine did to the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// Characters typed or committed at the caret (a selection is replaced).
    Insert(String),
    Backspace,
    DeleteForward,
    /// `DeleteSurroundingText(offset, n)`.
    Delete {
        offset: i32,
        n: u32,
    },
    /// A key whose effect cannot be worked out.
    Unknown,
}

fn apply(s: &Surround, op: &Op) -> Option<Surround> {
    let mut t = s.clone();
    match op {
        Op::Insert(x) => t.commit(x),
        Op::Backspace => t.backspace(),
        Op::DeleteForward => t.delete_forward(),
        Op::Delete { offset, n } => t.delete(*offset, *n),
        Op::Unknown => return None,
    }
    Some(t)
}

#[derive(Debug, Default, Clone)]
pub struct Ahead {
    confirmed: Option<Surround>,
    ops: VecDeque<(Instant, Op)>,
    model: Option<Surround>,
    /// Keys passed on before the program said any text: they are not in the edits, so the first text may be behind by them. `lost_dead`: too many, or one that cannot be worked
    /// out (the first text is then not known to be right).
    lost: Vec<Op>,
    lost_dead: bool,
    /// The text the program said is behind the keys by more than the edits can tell (it matches none of their states, or the first text came after keys): the model is not
    /// known. It becomes known again with a text that comes when no key waits for it (a program that is behind catches up when the keys stop, and says its text before the next key).
    uncertain: bool,
    /// How many of the edits the program's text has said so far (the edits stay: a later text may be from before more of them).
    acked: usize,
    /// When the newest edit was made, and the last text that came while the model was not known with when it came (a text that a key brings comes before it: see [`Ahead::key`]).
    last_op: Option<Instant>,
    last_text: Option<(Instant, Surround)>,
}

impl Ahead {
    /// Whether the program has said anything yet.
    pub fn is_known(&self) -> bool {
        self.confirmed.is_some()
    }

    /// The text now: what the program said and the edits since. `None` before it said anything, and while an edit that cannot be worked
    /// out stands.
    pub fn model(&self) -> Option<&Surround> {
        self.model.as_ref()
    }

    /// An edit that cannot be worked out stands.
    pub fn is_unknown(&self) -> bool {
        self.is_known() && self.model.is_none()
    }

    /// Edits the program's text has not said yet.
    pub fn pending(&self) -> usize {
        self.ops.len().saturating_sub(self.acked)
    }

    /// A key that types is about to pass. A program that is behind catches up when the keys stop: Firefox sends its text just before a key, so a text that came after the
    /// newest edit and this key long after it is the text the program holds, and the model is known again (`true`). Before that the model rests on the text it had.
    pub fn key(&mut self, now: Instant) -> bool {
        if !self.uncertain {
            return false;
        }
        let quiet = self.last_op.is_none_or(|t| now.duration_since(t) >= QUIET);
        let Some((at, s)) = self.last_text.clone().filter(|(at, _)| self.last_op.is_none_or(|t| *at >= t)) else { return false };
        if !quiet || now.duration_since(at) > QUIET * 4 {
            return false;
        }
        self.confirmed = Some(s);
        self.ops.clear();
        self.acked = 0;
        self.uncertain = false;
        self.last_text = None;
        self.rebuild();
        true
    }

    /// The engine knows from something else that the text just said is the text the program holds (the letters it put together end it).
    pub fn trust(&mut self) {
        self.uncertain = false;
        self.last_text = None;
        self.rebuild();
    }

    /// For the trace: counts and flags, never a text.
    pub fn flags(&self) -> String {
        format!("uncertain={} lost={} lost_dead={} pending={}", self.uncertain, self.lost.len(), self.lost_dead, self.ops.len())
    }

    pub fn clear(&mut self) {
        *self = Ahead::default();
    }

    fn rebuild(&mut self) {
        self.model = if self.uncertain {
            None
        } else {
            self.confirmed.clone().and_then(|c| self.ops.iter().try_fold(c, |s, (_, op)| apply(&s, op)))
        };
    }

    /// An edit was made (a key was passed on, or the engine committed). Without a text to work on there is nothing to keep.
    pub fn push(&mut self, now: Instant, op: Op) {
        self.last_op = Some(now);
        if self.confirmed.is_none() {
            match op {
                Op::Insert(_) | Op::Backspace if self.lost.len() < LOST_MAX => self.lost.push(op),
                _ => self.lost_dead = true,
            }
            return;
        }
        self.ops.push_back((now, op));
        self.rebuild();
    }

    /// The program says its text. Returns whether the text the loop reads changed, and whether the text is not what the box held (no
    /// beginning in common: another box of the same input context).
    pub fn confirm(&mut self, now: Instant, s: Surround) -> (bool, bool) {
        let was = self.model.clone();
        let jumped = self.confirmed.as_ref().is_some_and(|old| is_another_box(old, &s));
        let said = s.clone();
        if jumped {
            // Another box of the same input context (nothing of the old text in common): the keys that passed since the old text are in the new box, and the new text is a first text.
            let ops: Vec<Op> = self.ops.drain(..).map(|(_, op)| op).collect();
            self.lost_dead = ops.len() > LOST_MAX || ops.iter().any(|op| !matches!(op, Op::Insert(_) | Op::Backspace));
            self.lost = if self.lost_dead { Vec::new() } else { ops };
            self.confirmed = None;
            self.acked = 0;
            self.uncertain = false;
        }
        // While the model is not known the keys that pass are still counted (the edits stay), and the text the program says is not believed (it may be behind by them), unless it comes
        // when no key has passed for a good while: then the program has caught up.
        if self.uncertain && self.confirmed.is_some() && self.last_op.is_some_and(|t| now.duration_since(t) < QUIET) {
            self.last_text = Some((now, said));
            return (false, jumped);
        }
        let mut base = s;
        let mut uncertain = self.uncertain;
        if uncertain {
            // Caught up: it says what it holds.
            self.ops.clear();
            self.acked = 0;
            uncertain = false;
        }
        if self.confirmed.is_none() {
            // The first text, after keys that passed before it: it holds what the letters they typed made, or only the first of them (a program that is behind). Its end says how
            // many: the letters typed make the end of the text, up to the ones the program has not taken yet; if that is one way only, the rest of them are edits waiting.
            if self.lost_dead {
                uncertain = true;
            } else if !self.lost.is_empty() {
                match lost_position(&base, &self.lost) {
                    Some((k, at_end)) => {
                        if at_end {
                            // The letters typed end the text: the caret is at its end (the snapshot's lags).
                            let n = base.text.chars().count();
                            base.cursor = n;
                            base.anchor = n;
                        }
                        for op in self.lost.drain(..).skip(k) {
                            self.ops.push_back((now, op));
                        }
                    }
                    None => uncertain = true,
                }
            }
        } else if self.ops.is_empty() {
            // No key waits for it: the program says what it holds. Its caret, though, lags for a while after keys (a program sets its text and its caret apart): the same text with
            // another caret soon after a key is the text with the caret it had.
            if let Some(old) = self.confirmed.as_ref()
                && old.text == base.text
                && self.last_op.is_some_and(|t| now.duration_since(t) < CARET_LAG)
            {
                base = old.clone();
            }
        } else if let Some(old) = self.confirmed.clone() {
            // The states the edits make, one after the other (the first is the text before them); the last that has the text just said.
            let mut states = vec![Some(old)];
            for (_, op) in &self.ops {
                let next = states.last().and_then(|c| c.as_ref()).and_then(|c| apply(c, op));
                states.push(next);
            }
            let hit = states.iter().rposition(|st| st.as_ref().is_some_and(|st| same_text(st, &base)));
            match hit {
                // None of them: the program did something else (or an edit that cannot be worked out is waiting for its text): what it says is what it holds.
                None => {
                    self.ops.clear();
                    self.acked = 0;
                }
                // A text while an edit that cannot be worked out (an arrow, a click) is waiting. One that says more of the edits than the last did, or less (a lagging one), changes
                // nothing about it; one that says the same as the last did is the text the program holds after it (the edit did not change the text), unless the edit is young: the
                // program has not handled it yet.
                Some(i) if states.iter().any(Option::is_none) => {
                    let first = self.ops.front().map(|(t, _)| *t);
                    if i != self.acked || first.is_some_and(|t| now.duration_since(t) < LATE) {
                        base = states[0].clone().expect("the first state is the confirmed text");
                        self.acked = self.acked.max(i);
                    } else {
                        self.ops.clear();
                        self.acked = 0;
                    }
                }
                // The text from before every edit since the first text, when there are very many: a box that took none of them.
                Some(0) if self.ops.len() > MOST_PENDING => {
                    self.ops.clear();
                    self.acked = 0;
                }
                // One of the states: that is where the program is. The edits stay (a text that comes later may be from before more of them: the program is behind by as many letters
                // as it is, however many), the caret is the state's (the caret of a snapshot lags: a program sets its text and its caret apart), and the model is the last state.
                // A caret that moved without a key the engine saw is told by a Reset with no key before it (`Op::Unknown`).
                Some(i) => {
                    base = states[0].clone().expect("the first state is the confirmed text");
                    self.acked = i;
                    if self.ops.len() > CHAIN_MAX {
                        // Long enough: the state the program is at is the new start.
                        self.ops.drain(..i);
                        self.acked = 0;
                        base = states[i].clone().expect("a state that matched");
                    }
                }
            }
        }
        self.lost.clear();
        self.lost_dead = false;
        self.uncertain = uncertain;
        self.last_text = if uncertain { Some((now, said)) } else { None };
        self.confirmed = Some(base);
        self.rebuild();
        (self.model != was, jumped)
    }
}

/// The text up to the caret.
fn head(s: &Surround) -> String {
    s.text.chars().take(s.cursor).collect()
}

/// Whether a snapshot says the text of a state of the edits: the same text, or the same text before the caret (a program sends what it holds with its own pre-edit after the caret, and sets its
/// text and its caret apart, so the caret of a snapshot may be a letter or more behind its text).
fn same_text(state: &Surround, snap: &Surround) -> bool {
    state.text == snap.text || head(state) == head(snap)
}

/// How many of the keys that passed before the first text (`ops`: typed letters and Backspaces, from an empty start) the text already holds: the letters they made end the text up to the
/// ones not taken yet. `None` when that is not one way only (no end matches, or ends of different letters do).
fn lost_position(s: &Surround, ops: &[Op]) -> Option<(usize, bool)> {
    let mut typed = String::new();
    let mut seen: Vec<(usize, String, bool)> = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        match op {
            Op::Insert(t) => typed.push_str(t),
            Op::Backspace => {
                typed.pop()?;
            }
            _ => return None,
        }
        if !typed.is_empty() && (s.text.ends_with(&typed) || head(s).ends_with(&typed)) {
            seen.push((i + 1, typed.clone(), s.text.ends_with(&typed)));
        }
    }
    // The text that holds none of them is not told by this (it ends with nothing of what was typed): not known.
    let mut texts: Vec<&String> = seen.iter().map(|(_, t, _)| t).collect();
    texts.sort();
    texts.dedup();
    if texts.len() != 1 {
        return None;
    }
    seen.last().map(|(i, _, at_end)| (*i, *at_end))
}

/// Whether a text that came is not the box's text a moment ago but another box's: nothing of the beginning in common (a page's box and a
/// plain one, in one input context), or the caret far from where it was.
pub fn is_another_box(old: &Surround, new: &Surround) -> bool {
    if old.text.is_empty() || new.text.is_empty() {
        return false;
    }
    let common = old.text.chars().zip(new.text.chars()).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return true;
    }
    // The same text but the caret far away: another box of the same words, or a long jump; asking again costs nothing.
    old.text == new.text && old.cursor.abs_diff(new.cursor) > FAR
}

/// A caret this many characters from where it was is taken to be in another box.
pub const FAR: usize = 200;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn s(t: &str) -> Surround {
        let n = t.chars().count();
        Surround::new(t, n, n)
    }

    fn rig() -> (Ahead, Instant) {
        let mut a = Ahead::default();
        let t0 = Instant::now();
        a.confirm(t0, s("ques"));
        (a, t0)
    }

    #[test]
    fn keys_advance_the_text_and_the_programs_text_catches_up() {
        let (mut a, t0) = rig();
        a.push(t0, Op::Insert("t".into()));
        assert_eq!(a.model().unwrap().text, "quest");
        a.push(t0, Op::Insert("i".into()));
        assert_eq!(a.model().unwrap().text, "questi");
        // A snapshot from before the keys does not take the model back.
        let (changed, _) = a.confirm(t0, s("ques"));
        assert!(!changed);
        assert_eq!(a.model().unwrap().text, "questi");
        assert_eq!(a.pending(), 2);
        // One from between them: the first edit is done.
        a.confirm(t0, s("quest"));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (1, "questi"));
        // The text after both.
        a.confirm(t0, s("questi"));
        assert_eq!(a.pending(), 0);
        // A text that is none of the states is believed.
        a.push(t0, Op::Insert("o".into()));
        a.confirm(t0, s("quor"));
        // None of the states: the program did something else, and what it says is what it holds.
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (0, "quor"));
    }

    #[test]
    fn backspace_and_the_engines_own_edits() {
        let (mut a, t0) = rig();
        a.push(t0, Op::Backspace);
        assert_eq!(a.model().unwrap().text, "que");
        a.push(t0, Op::Delete { offset: -1, n: 1 });
        a.push(t0, Op::Insert("ry".into()));
        assert_eq!(a.model().unwrap().text, "qury");
        a.confirm(t0, s("qury"));
        assert_eq!(a.pending(), 0);
    }

    #[test]
    fn what_cannot_be_worked_out_hides_the_model_until_the_next_text() {
        let (mut a, t0) = rig();
        a.push(t0, Op::Unknown);
        assert!(a.is_unknown() && a.model().is_none());
        // An old text (young edit) does not end it; a newer one does.
        a.confirm(t0, s("ques"));
        assert!(a.is_unknown());
        a.confirm(t0, s("ques\n"));
        assert!(!a.is_unknown());
        assert_eq!(a.model().unwrap().text, "ques\n");
        // Time alone changes nothing: edits stay until the program says what became of them.
        a.push(t0, Op::Insert("x".into()));
        a.push(t0, Op::Unknown);
        a.confirm(t0 + Duration::from_secs(5), s("ques\nx"));
        assert_eq!(a.pending(), 1);
        assert!(a.is_unknown());
    }

    #[test]
    fn an_edit_that_the_programs_text_does_not_show_stands_however_long_it_takes() {
        let (mut a, t0) = rig();
        a.push(t0, Op::Insert("x".into()));
        // The text from before the edit, soon after and long after: Firefox sends its text before each key, so its last letter is not confirmed until a next key.
        a.confirm(t0 + Duration::from_millis(50), s("ques"));
        assert_eq!(a.model().unwrap().text, "quesx");
        a.confirm(t0 + Duration::from_secs(600), s("ques"));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (1, "quesx"));
        // A text that has it confirms it.
        a.confirm(t0 + Duration::from_secs(601), s("quesx"));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (0, "quesx"));
        // Without any text, the edits stay however long it takes.
        a.push(t0, Op::Insert("t".into()));
        assert_eq!(a.model().unwrap().text, "quesxt");
        // A box that took none of very many letters is not believed to hold them.
        let (mut a, t0) = rig();
        for _ in 0..=MOST_PENDING {
            a.push(t0, Op::Insert("x".into()));
        }
        a.confirm(t0, s("ques"));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (0, "ques"));
    }

    #[test]
    fn a_snapshot_is_matched_by_its_text_the_caret_of_a_program_that_is_behind_lags_too() {
        let (mut a, t0) = rig();
        for c in ["t", "i", "o", "n"] {
            a.push(t0, Op::Insert(c.into()));
        }
        assert_eq!(a.model().unwrap().text, "question");
        // The text of two letters in, with the caret of one letter in (Firefox sets its text and its caret apart): it is a state of the edits, the later ones stay.
        a.confirm(t0, Surround::new("questi", 4, 4));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str(), a.model().unwrap().cursor), (2, "question", 8));
        // The latest state with that text wins (a letter typed and taken away comes back to the same text).
        let (mut a, t0) = rig();
        a.push(t0, Op::Insert("x".into()));
        a.push(t0, Op::Backspace);
        a.push(t0, Op::Insert("t".into()));
        a.confirm(t0, s("ques"));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (1, "quest"));
        // A text that is none of the states is believed.
        a.confirm(t0, s("quor"));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (0, "quor"));
    }

    #[test]
    fn a_program_behind_by_more_letters_than_a_text_ago_is_still_matched() {
        // The edits stay after a text has said part of them: a later text may be from before more of them (Firefox on a slow computer is behind by many letters).
        let (mut a, t0) = rig();
        for c in ["t", "i", "o", "n", "s"] {
            a.push(t0, Op::Insert(c.into()));
        }
        a.confirm(t0, s("questi"));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (3, "questions"));
        // Then a text from before the first of them again (older than the one before: a program that sends texts out of order, or two boxes' worth of lag).
        a.confirm(t0, s("quest"));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (4, "questions"));
        a.confirm(t0, s("questions"));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (0, "questions"));
    }

    #[test]
    fn the_first_text_after_keys_is_told_by_its_end_how_far_the_program_is() {
        let mut a = Ahead::default();
        let t0 = Instant::now();
        for c in "Please sen".chars() {
            a.push(t0, Op::Insert(c.to_string()));
        }
        assert!(!a.is_known());
        // The program is behind by eight letters: its text ends with the first two. The rest are edits waiting.
        a.confirm(t0, s("Pl"));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (8, "Please sen"));
        // The same text, up to date.
        let mut a = Ahead::default();
        for c in "Please sen".chars() {
            a.push(t0, Op::Insert(c.to_string()));
        }
        a.confirm(t0, s("Hi. Please sen"));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (0, "Hi. Please sen"));
        // A text that ends with none of what was typed is not known to be right.
        let mut a = Ahead::default();
        for c in "Please sen".chars() {
            a.push(t0, Op::Insert(c.to_string()));
        }
        a.confirm(t0, s("something else"));
        assert!(a.model().is_none());
    }

    #[test]
    fn nothing_to_work_on_before_the_program_speaks() {
        let mut a = Ahead::default();
        a.push(Instant::now(), Op::Insert("x".into()));
        assert!(!a.is_known() && a.model().is_none() && !a.is_unknown());
    }

    #[test]
    fn another_box_in_one_input_context() {
        assert!(is_another_box(&s("Hello world"), &s("Something else")));
        assert!(!is_another_box(&s("Hello wor"), &s("Hello worl")));
        assert!(!is_another_box(&s("Hello world"), &s("Hello")));
        assert!(!is_another_box(&s(""), &s("Hi")));
        assert!(!is_another_box(&s("Hi"), &s("")));
        let long = "word ".repeat(100);
        assert!(is_another_box(&Surround::new(&long, 0, 0), &Surround::new(&long, 400, 400)));
        assert!(!is_another_box(&Surround::new(&long, 10, 10), &Surround::new(&long, 20, 20)));
        let (mut a, t0) = rig();
        let (_, jumped) = a.confirm(t0, s("quest"));
        assert!(!jumped);
        let (_, jumped) = a.confirm(t0, s("Other"));
        assert!(jumped);
    }
}
