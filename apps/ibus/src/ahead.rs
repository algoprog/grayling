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

    pub fn pending(&self) -> usize {
        self.ops.len()
    }

    pub fn clear(&mut self) {
        *self = Ahead::default();
    }

    fn rebuild(&mut self) {
        self.model = self.confirmed.clone().and_then(|c| self.ops.iter().try_fold(c, |s, (_, op)| apply(&s, op)));
    }

    /// An edit was made (a key was passed on, or the engine committed). Without a text to work on there is nothing to keep.
    pub fn push(&mut self, now: Instant, op: Op) {
        if self.confirmed.is_none() {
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
        let mut base = s;
        if !self.ops.is_empty()
            && let Some(old) = self.confirmed.clone()
        {
            // The states the edits make, one after the other (the first is the text before them); the last that has the text just said.
            let mut states = vec![Some(old)];
            for (_, op) in &self.ops {
                let next = states.last().and_then(|c| c.as_ref()).and_then(|c| apply(c, op));
                states.push(next);
            }
            let hit = states.iter().rposition(|st| st.as_ref().is_some_and(|st| st.text == base.text));
            match hit {
                // None of them: the program did something else.
                None => self.ops.clear(),
                // The text from before an edit that cannot be worked out: late while that edit is young (the program is behind); else the text it left.
                Some(0) if states.iter().any(Option::is_none) => {
                    if self.ops.front().is_some_and(|(t, _)| now.duration_since(*t) < LATE) {
                        base = states[0].clone().expect("the first state is the confirmed text");
                    } else {
                        self.ops.clear();
                    }
                }
                // The text from before the edits (late: the program has not taken them yet): they stand.
                Some(0) if self.ops.len() <= MOST_PENDING => {
                    base = states[0].clone().expect("the first state is the confirmed text");
                }
                Some(0) => self.ops.clear(),
                Some(i) => {
                    self.ops.drain(..i);
                    // The caret of the state, not the snapshot's (it lags: a program sets its text and its caret apart). A caret that moved without a key the engine saw
                    // is told by a Reset with no key before it (a click, `Op::Unknown`), and the next text with no edits waiting is believed whole.
                    base = states[i].clone().expect("a state that matched");
                }
            }
        } else {
            self.ops.clear();
        }
        self.confirmed = Some(base);
        self.rebuild();
        (self.model != was, jumped)
    }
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
        a.confirm(t0, s("quest"));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (0, "quest"));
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
        a.confirm(t0, s("something else"));
        assert_eq!((a.pending(), a.model().unwrap().text.as_str()), (0, "something else"));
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
