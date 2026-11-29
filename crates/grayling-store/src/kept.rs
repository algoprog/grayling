//! The words the person kept as they typed them (Esc on a fix): never offered as a typo again, to any client. A port of Hydor's
//! `server/suggest/kept.ts`. One list, in one file (`<data>/kept.json`), shared by every client: a JSON list of lower-case words,
//! newest last, at most [`MAX`].

use crate::jsonfile;
use serde_json::Value;
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use unicode_general_category::{GeneralCategory as G, get_general_category};
use unicode_normalization::UnicodeNormalization;

/// The most words kept: the oldest go past it.
pub const MAX: usize = 500;

/// The longest word, in characters.
const WORD_MAX: usize = 64;

/// The word as it is compared and kept: NFC, lower case.
pub fn kept_form(word: &str) -> String {
    word.nfc().collect::<String>().to_lowercase()
}

/// A word to keep, checked: a string of letters, marks and apostrophes only (`'`, `’`, `ʼ`), 1 to 64 characters once trimmed. The result
/// is in [`kept_form`]. Anything else is the error `word: one word`.
pub fn clean_word(v: &Value) -> Result<String, String> {
    let w = v.as_str().map(|s| s.trim().nfc().collect::<String>()).unwrap_or_default();
    if w.is_empty() || w.chars().count() > WORD_MAX || !w.chars().all(is_word_char) {
        return Err("word: one word".into());
    }
    Ok(kept_form(&w))
}

/// A letter, a mark, or one of the apostrophes a word may have.
fn is_word_char(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '\u{02BC}')
        || matches!(
            get_general_category(c),
            G::UppercaseLetter
                | G::LowercaseLetter
                | G::TitlecaseLetter
                | G::ModifierLetter
                | G::OtherLetter
                | G::NonspacingMark
                | G::SpacingMark
                | G::EnclosingMark
        )
}

/// The words kept, as they are in the file: each is a string in [`kept_form`], once, the first time it appears.
fn read_list(path: &Path) -> Vec<String> {
    let Some(v) = jsonfile::read(path) else { return Vec::new() };
    let Some(items) = v.as_array() else { return Vec::new() };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for word in items.iter().filter_map(Value::as_str).filter(|w| !w.is_empty()) {
        let w = kept_form(word);
        if seen.insert(w.clone()) {
            out.push(w);
        }
    }
    keep_newest(out)
}

/// The last [`MAX`] of a list.
fn keep_newest(mut list: Vec<String>) -> Vec<String> {
    let drop = list.len().saturating_sub(MAX);
    list.drain(..drop);
    list
}

/// The kept words, oldest first. A missing or damaged file is none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptStore {
    path: PathBuf,
}

impl KeptStore {
    /// The store of the file at `path` (see [`crate::kept_file`] for the usual one).
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The words kept, oldest first.
    pub fn read(&self) -> Vec<String> {
        read_list(&self.path)
    }

    /// Whether `word` is kept (compared in [`kept_form`]).
    pub fn contains(&self, word: &str) -> bool {
        let w = kept_form(word);
        self.read().contains(&w)
    }

    /// Keeps a word (already checked by [`clean_word`]) at the end of the list, once: a word kept again moves to the end. Returns how many
    /// words are kept now.
    pub fn add(&mut self, word: &str) -> io::Result<usize> {
        let w = kept_form(word);
        let mut list: Vec<String> = self.read().into_iter().filter(|x| *x != w).collect();
        list.push(w);
        let list = keep_newest(list);
        self.save(&list)?;
        Ok(list.len())
    }

    /// Forgets every word.
    pub fn forget(&mut self) -> io::Result<()> {
        self.save(&[])
    }

    /// Takes an earlier Hydor's list of kept words (its `suggest.kept`, a JSON list). The words are merged with those kept: a word in both
    /// is kept once, at the place of its newest appearance, the imported words counting as the older ones. So importing twice changes
    /// nothing. A value that is not a list adds nothing. Returns how many words are kept now.
    pub fn import(&mut self, v: &Value) -> io::Result<usize> {
        let Some(items) = v.as_array() else { return Ok(self.read().len()) };
        let incoming = items.iter().filter_map(Value::as_str).filter(|w| !w.is_empty()).map(kept_form);
        let mut list: Vec<String> = incoming.chain(self.read()).collect();
        list.reverse();
        let mut seen = HashSet::new();
        list.retain(|w| seen.insert(w.clone()));
        list.reverse();
        let list = keep_newest(list);
        self.save(&list)?;
        Ok(list.len())
    }

    fn save(&self, list: &[String]) -> io::Result<()> {
        jsonfile::write(&self.path, &Value::Array(list.iter().map(|w| Value::String(w.clone())).collect()))
    }
}
