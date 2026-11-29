//! The text around the caret, as IBus gives it, and what the loop wants of it.
//!
//! `SetSurroundingText` gives the text (the whole of a one-line box, a paragraph of a text view) and the caret and the other end of
//! the selection **in characters** (Unicode scalar values, as GLib counts them: an emoji is one, an `e` with a combining accent is two).
//! The loop wants `before`, `picked` and `after` as strings and edits as byte offsets into them; the signals want characters again.
//! Everything that moves between the two is here, and tested with emoji and combining letters.

/// At most this many characters before the caret, and after it, are given to the loop (docs/desktop.md).
pub const BEFORE_MAX: usize = 2000;
pub const AFTER_MAX: usize = 300;

/// What the client said about the text around the caret.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Surround {
    pub text: String,
    /// Characters from the start of `text`.
    pub cursor: usize,
    pub anchor: usize,
}

/// `text` split at the selection: what the loop reads.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Split {
    pub before: String,
    pub picked: String,
    pub after: String,
    /// Characters of the text before `before` (cut off by [`BEFORE_MAX`]).
    pub skipped: usize,
}

/// The byte offset of the `n`th character (the length of `s` when there are fewer).
pub fn byte_of(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)
}

impl Surround {
    pub fn new(text: &str, cursor: usize, anchor: usize) -> Surround {
        Surround { text: text.to_string(), cursor, anchor }
    }

    /// The number of characters.
    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Whether the caret and the anchor are inside the text. A client that counts in other units (UTF-16) or sends them out of date
    /// is not believed: the box is left alone until it sends sensible ones.
    pub fn is_sane(&self) -> bool {
        let n = self.len();
        self.cursor <= n && self.anchor <= n
    }

    /// What the program holds after `CommitText(text)`: a selection is replaced, the caret ends after the text.
    pub fn commit(&mut self, text: &str) {
        let (a, b) = (self.cursor.min(self.anchor), self.cursor.max(self.anchor));
        if !self.is_sane() {
            return;
        }
        let (ba, bb) = (byte_of(&self.text, a), byte_of(&self.text, b));
        self.text.replace_range(ba..bb, text);
        self.cursor = a + text.chars().count();
        self.anchor = self.cursor;
    }

    /// What the program holds after `DeleteSurroundingText(offset, n)`: the characters from `cursor + offset` on, `n` of them.
    pub fn delete(&mut self, offset: i32, n: u32) {
        if !self.is_sane() {
            return;
        }
        let from = (self.cursor as i64 + i64::from(offset)).clamp(0, self.len() as i64) as usize;
        let to = (from + n as usize).min(self.len());
        let (bf, bt) = (byte_of(&self.text, from), byte_of(&self.text, to));
        self.text.replace_range(bf..bt, "");
        // The caret moves back by the characters that were before it.
        let before_caret = self.cursor.min(to).saturating_sub(from);
        self.cursor -= before_caret;
        self.anchor = self.cursor;
    }

    /// Takes out of the text what a program that puts the pre-edit in its own text says of it: one of `preedits` standing right after the caret
    /// (no selection). The longest that fits is taken out.
    pub fn without_preedit<'a>(&mut self, preedits: impl Iterator<Item = &'a str>) {
        if self.cursor != self.anchor || !self.is_sane() {
            return;
        }
        let at = byte_of(&self.text, self.cursor);
        let best = preedits.filter(|p| !p.is_empty() && self.text[at..].starts_with(p)).max_by_key(|p| p.len());
        if let Some(p) = best {
            self.text.replace_range(at..at + p.len(), "");
        }
    }

    /// What the program holds after BackSpace: the selection, or the character before the caret, is gone.
    pub fn backspace(&mut self) {
        if !self.is_sane() {
            return;
        }
        if self.cursor == self.anchor {
            if self.cursor > 0 {
                self.delete(-1, 1);
            }
        } else {
            self.commit("");
        }
    }

    /// What the program holds after Delete: the selection, or the character after the caret, is gone.
    pub fn delete_forward(&mut self) {
        if !self.is_sane() {
            return;
        }
        if self.cursor == self.anchor {
            self.delete(0, 1);
        } else {
            self.commit("");
        }
    }

    /// The text split at the selection (the caret alone when there is none), cut to what the loop wants.
    pub fn split(&self) -> Split {
        let (a, b) = (self.cursor.min(self.anchor), self.cursor.max(self.anchor));
        let (ba, bb) = (byte_of(&self.text, a), byte_of(&self.text, b));
        let skipped = a.saturating_sub(BEFORE_MAX);
        let from = byte_of(&self.text, skipped);
        let after_end = bb + self.text[bb..].char_indices().nth(AFTER_MAX).map_or(self.text.len() - bb, |(i, _)| i);
        Split {
            before: self.text[from..ba].to_string(),
            picked: self.text[ba..bb].to_string(),
            after: self.text[bb..after_end].to_string(),
            skipped,
        }
    }
}

/// What to tell the client to put `word` in place of the bytes `start..end` of `before + picked + after`, with the caret where this
/// [`Split`] has it (after `before`): delete some characters around the caret, then commit text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// Characters from the caret (negative: before it) where the deletion begins.
    pub offset: i32,
    /// Characters deleted.
    pub delete: u32,
    /// What is committed after the deletion: the word, and the text between the word and the caret that the deletion took too.
    pub commit: String,
}

/// Works out the edit, or `None` when it cannot be done by deleting around the caret and committing: a selection (deleting around it is
/// not defined), a word that begins after the caret, or offsets that are not inside the text or not on a character.
///
/// * The word ends before the caret (the usual fix: `definately |`): the characters from the word's start to the caret are deleted
///   and `word` + what stood between its end and the caret is committed, so the text after the caret is untouched.
/// * The word is under the caret: its characters are deleted on both sides and `word` is committed; the caret ends after it.
pub fn plan_replace(before: &str, picked: &str, after: &str, start: usize, end: usize, word: &str) -> Option<Edit> {
    if !picked.is_empty() || start > end {
        return None;
    }
    let all = format!("{before}{after}");
    if end > all.len() || !all.is_char_boundary(start) || !all.is_char_boundary(end) {
        return None;
    }
    let caret = before.len();
    if start > caret {
        return None;
    }
    let chars = |a: usize, b: usize| all[a..b].chars().count();
    if end <= caret {
        let tail = &all[end..caret];
        Some(Edit { offset: -(chars(start, caret) as i32), delete: chars(start, caret) as u32, commit: format!("{word}{tail}") })
    } else {
        Some(Edit { offset: -(chars(start, caret) as i32), delete: chars(start, end) as u32, commit: word.to_string() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_are_not_bytes() {
        let s = Surround::new("héllo 😀 wörld", 8, 8);
        let p = s.split();
        assert_eq!(p.before, "héllo 😀 ");
        assert_eq!(p.after, "wörld");
        assert_eq!(p.picked, "");
        assert_eq!(s.len(), 13);
        assert!(s.is_sane());
        // Combining letters count as the characters they are: e + U+0301 is two.
        let s = Surround::new("cafe\u{301} ok", 5, 5);
        assert_eq!(s.split().before, "cafe\u{301}");
        assert_eq!(s.split().after, " ok");
    }

    #[test]
    fn the_programs_text_after_what_the_engine_sent() {
        // "I definately |" fixed: delete 11 before the caret, commit "definitely ".
        let mut s = Surround::new("I 😀 definately ", 15, 15);
        s.delete(-11, 11);
        assert_eq!((s.text.as_str(), s.cursor), ("I 😀 ", 4));
        s.commit("definitely ");
        assert_eq!((s.text.as_str(), s.cursor, s.anchor), ("I 😀 definitely ", 15, 15));
        // Text after the caret stays after it.
        let mut s = Surround::new("ab cd", 2, 2);
        s.commit("XY");
        assert_eq!((s.text.as_str(), s.cursor), ("abXY cd", 4));
        // A deletion that spans the caret.
        let mut s = Surround::new("definat|ely go".replace('|', "").as_str(), 7, 7);
        s.delete(-7, 10);
        assert_eq!((s.text.as_str(), s.cursor), (" go", 0));
        // A selection is replaced by what is committed.
        let mut s = Surround::new("one two", 0, 3);
        s.commit("1");
        assert_eq!((s.text.as_str(), s.cursor), ("1 two", 1));
    }

    #[test]
    fn a_pre_edit_in_the_programs_own_text_is_taken_out() {
        let mut s = Surround::new("Hello questions about", 10, 10);
        s.without_preedit(["ions about", "tions about"].into_iter());
        assert_eq!((s.text.as_str(), s.cursor), ("Hello ques", 10));
        // Not after the caret, or no pre-edit: nothing changes. A selection is left as it is.
        let mut s = Surround::new("Hello tions about", 4, 4);
        s.without_preedit(["tions about"].into_iter());
        assert_eq!(s.text, "Hello tions about");
        let mut s = Surround::new("Hello tions", 6, 3);
        s.without_preedit(["tions"].into_iter());
        assert_eq!(s.text, "Hello tions");
        let mut s = Surround::new("abc", 3, 3);
        s.without_preedit(["".to_string().as_str()].into_iter());
        assert_eq!(s.text, "abc");
    }

    #[test]
    fn a_selection_is_split_from_either_end() {
        for (cursor, anchor) in [(3, 6), (6, 3)] {
            let p = Surround::new("one two three", cursor, anchor).split();
            assert_eq!((p.before.as_str(), p.picked.as_str(), p.after.as_str()), ("one", " tw", "o three"));
        }
    }

    #[test]
    fn it_is_cut_to_what_the_loop_wants() {
        let text = "a".repeat(2500) + &"b".repeat(400);
        let p = Surround::new(&text, 2500, 2500).split();
        assert_eq!(p.before.chars().count(), BEFORE_MAX);
        assert_eq!(p.after.chars().count(), AFTER_MAX);
        assert_eq!(p.skipped, 500);
    }

    #[test]
    fn senseless_positions_are_not_believed() {
        assert!(!Surround::new("abc", 4, 4).is_sane());
        assert!(!Surround::new("abc", 1, 9).is_sane());
        assert!(Surround::new("abc", 3, 3).is_sane());
        assert!(Surround::new("", 0, 0).is_sane());
    }

    #[test]
    fn a_fix_before_the_caret() {
        // "I definately " with the caret at the end: the word is bytes 2..12, the space is after it.
        let e = plan_replace("I definately ", "", "", 2, 12, "definitely").unwrap();
        assert_eq!(e, Edit { offset: -11, delete: 11, commit: "definitely ".into() });
        // Text after the caret is not touched.
        let e = plan_replace("I definately ", "", "more", 2, 12, "definitely").unwrap();
        assert_eq!((e.offset, e.delete, e.commit.as_str()), (-11, 11, "definitely "));
        // The caret right after the word.
        let e = plan_replace("I definately", "", "", 2, 12, "definitely").unwrap();
        assert_eq!((e.offset, e.delete, e.commit.as_str()), (-10, 10, "definitely"));
    }

    #[test]
    fn a_fix_counts_characters_with_emoji_and_combining_letters_before_it() {
        let before = "😀 cafe\u{301} wrold ";
        let start = before.find("wrold").unwrap();
        let e = plan_replace(before, "", "", start, start + 5, "world").unwrap();
        assert_eq!((e.offset, e.delete, e.commit.as_str()), (-6, 6, "world "));
        // The word itself holds an emoji and an accent.
        let before = "x 😀e\u{301}z ";
        let start = 2;
        let e = plan_replace(before, "", "", start, before.len() - 1, "ok").unwrap();
        assert_eq!((e.offset, e.delete, e.commit.as_str()), (-5, 5, "ok "));
    }

    #[test]
    fn a_fix_under_the_caret() {
        // "definat|ely": the word spans the caret.
        let e = plan_replace("I definat", "", "ely go", 2, 12, "definitely").unwrap();
        assert_eq!((e.offset, e.delete, e.commit.as_str()), (-7, 10, "definitely"));
    }

    #[test]
    fn what_cannot_be_done_is_none() {
        assert_eq!(plan_replace("ab", "c", "d", 0, 1, "x"), None); // a selection
        assert_eq!(plan_replace("ab", "", "cd", 3, 4, "x"), None); // after the caret
        assert_eq!(plan_replace("ab", "", "", 1, 9, "x"), None); // out of the text
        assert_eq!(plan_replace("é", "", "", 1, 2, "x"), None); // inside a character
        assert_eq!(plan_replace("ab", "", "", 2, 1, "x"), None);
    }
}
