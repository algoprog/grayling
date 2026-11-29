//! The text of a box whose program tells the engine none, put together from the keys the engine passes on.
//!
//! Chrome and the programs built on it (Slack, Obsidian, Discord…) say they have no surrounding text, or have it and never send it. The engine
//! then knows what it sees go by: the letters typed, BackSpace, what it commits itself. [`Typed`] is that, and only that:
//!
//! * it starts empty at a **start**: the focus came, or something moved the caret or changed the text in a way the engine cannot know
//!   (`Reset`, which the toolkit sends on a click; an arrow, Home, End, Page keys, Delete, a shortcut, a paste, Return, Escape, Tab passed on). What stood before is
//!   unknown from then on, and what is known begins with the next letter;
//! * it is **safe** only once it holds a space or a sentence mark: the first letters after a start may stand inside a word, and a word that
//!   begins before the model does cannot be completed. Until then nothing is suggested (a box that has just got the focus is no exception: it may be full of text);
//! * nothing after the caret is known and nothing before the start: the text goes to the host as *partial*, words typed wrong are not fixed (nothing can
//!   be deleted safely) and → is passed on (it would move a caret that cannot be seen).
//!
//! It lives in memory, for the box with the focus, at most [`MAX`] characters.

use crate::surround::Surround;

/// The most characters kept (the oldest go).
pub const MAX: usize = 2000;

/// What ends a word for the model: a space (any white space) or a sentence mark.
pub fn is_boundary(c: char) -> bool {
    c.is_whitespace() || matches!(c, '.' | '!' | '?' | ';' | ':')
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Typed {
    text: String,
    chars: usize,
}

impl Typed {
    /// A start: what stood before is unknown.
    pub fn restart(&mut self) {
        self.text.clear();
        self.chars = 0;
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Characters typed (or committed) at the caret.
    pub fn insert(&mut self, s: &str) {
        if s.contains(['\n', '\r']) {
            // A line break changes what is around the caret in ways the engine cannot tell (a list continues, a form submits).
            self.restart();
            return;
        }
        self.text.push_str(s);
        self.chars += s.chars().count();
        while self.chars > MAX {
            let first = self.text.chars().next().map_or(0, char::len_utf8);
            self.text.drain(..first);
            self.chars -= 1;
        }
    }

    /// BackSpace: the character before the caret is gone; with nothing known before it, it is a start.
    pub fn backspace(&mut self) {
        if self.text.pop().is_some() {
            self.chars -= 1;
        } else {
            self.restart();
        }
    }

    /// Whether a word that ends at the caret is known from its first letter.
    pub fn safe(&self) -> bool {
        self.text.chars().any(is_boundary)
    }

    /// The text as the loop reads it: all of it is before the caret.
    pub fn surround(&self) -> Surround {
        Surround { text: self.text.clone(), cursor: self.chars, anchor: self.chars }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_begins_with_the_next_letter_and_is_safe_after_the_first_space() {
        let mut t = Typed::default();
        assert!(!t.safe());
        t.insert("th");
        assert!(!t.safe(), "the first letters may stand inside a word");
        t.insert("e");
        t.insert(" ");
        assert!(t.safe());
        t.insert("ques");
        assert_eq!((t.text(), t.surround().cursor), ("the ques", 8));
        // The space typed away: the word is no longer known from its beginning.
        t.backspace();
        t.backspace();
        t.backspace();
        t.backspace();
        t.backspace();
        assert!(!t.safe());
        // Sentence marks count.
        let mut t = Typed::default();
        t.insert("ok.");
        assert!(t.safe());
    }

    #[test]
    fn a_start_forgets_and_backspace_past_the_start_is_one() {
        let mut t = Typed::default();
        t.insert("one two");
        t.restart();
        assert!(t.is_empty() && !t.safe());
        t.insert("a");
        t.backspace();
        t.backspace();
        assert!(t.is_empty());
        t.insert("a\nb");
        assert!(t.is_empty(), "a line break is a start");
    }

    #[test]
    fn it_keeps_at_most_two_thousand_characters_and_counts_characters() {
        let mut t = Typed::default();
        t.insert(&"é ".repeat(1500));
        assert_eq!(t.surround().cursor, MAX);
        assert_eq!(t.text().chars().count(), MAX);
        let mut t = Typed::default();
        t.insert("😀 ab");
        assert_eq!(t.surround().cursor, 4);
    }
}
