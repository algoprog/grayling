//! The bag of sentences (docs/desktop.md, "Learning: the bag").
//!
//! Two parts:
//!
//! * [`Follower`] follows what the person typed in the box with the focus, as a stretch of the box's text: what the loop sees of the box
//!   after each read goes in, and when a stretch ends (the focus moves, the box empties, the caret jumps, a paste, ten idle seconds) it comes
//!   out as a [`Finished`] stretch. Only growth that counts as typing is followed ([`grayling_typing::logic::TYPED_MAX`] characters at a
//!   time, as `Suggester` counts it) and the words the suggestion put in; never what was there, pasted or dictated.
//! * [`Bag`] takes finished stretches: the sentences of three words or more that are still in the box, through [`crate::sentences::clean`],
//!   wait in memory, and from 40 on are shuffled and written as one encrypted bag: `<data>/bag/<number>.bag`, XChaCha20-Poly1305, a
//!   version byte, a random nonce, the file's times set to the first of its month. At most 200 bags of 64 KB: the oldest go. Nothing of a
//!   bag says when, where or in what order a sentence was typed.
//!
//!   With the setting `text_around` on, a sentence is kept with the text that was shown around its box when it was typed (the message it
//!   answered), cut to the last [`CONTEXT_WORDS`] words and with its own sentences that [`sentences::clean`] refuses left out; the same text
//!   for many sentences is kept once, in memory and in the file. The file's plain text is a JSON list of the sentences (as ever) when none
//!   has one, else `{"sentences", "contexts", "around"}`: the sentences, the texts, and for each sentence the number of its text or `null`.
//!   A copy of the app that knows only the list does not open the second kind; this one opens both.
//!
//! **Nothing typed is ever in a log, an error or a panic message.** The errors here are fixed words, the `Debug` of every type that holds
//! a sentence shows counts only, and nothing is written but the encrypted file. `tests` puts a secret word through every path and looks at
//! everything written.

use crate::clock::{Clock, Millis, Month};
use crate::keys::{KeyKind, KeyStore, SecretKey};
use crate::sentences;
use crate::settings::{create_private_dir, write_private};
use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng, Payload, rand_core::RngCore};
use chacha20poly1305::{Key as AeadKey, XChaCha20Poly1305, XNonce};
use grayling_typing::logic::{TYPED_MAX, char_count};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

/// Sentences wait in memory until there are this many; then they are written as one bag.
pub const WRITE_AT: usize = 40;
/// At exit, the waiting sentences are written when there are at least this many (fewer are forgotten).
pub const EXIT_AT: usize = 10;
/// The most bags, and the most bytes of one.
pub const MAX_BAGS: usize = 200;
pub const MAX_BAG_BYTES: usize = 64 * 1024;
/// The first byte of a bag file.
pub const VERSION: u8 = 1;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const HEADER: usize = 1 + NONCE_LEN;
/// What a bag's plain text takes besides its sentences and texts around: the braces, the names, a number for each sentence.
const BAG_JSON_SLACK: usize = 96;
const AROUND_SLACK: usize = 8;
const AAD: &[u8] = b"grayling-bag-1";
/// How long a stretch may rest with nothing typed before it ends.
pub const IDLE_MS: Millis = 10_000;
/// A stretch longer than this many characters is finished (up to its last full sentence) and goes on.
pub const STRETCH_MAX: usize = 1000;

/// What went wrong, in words that never hold anything that was typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BagError {
    /// A file or folder could not be read or written (the kind of the error only).
    Io(io::ErrorKind),
    /// The key cannot be read or kept.
    Key(String),
    /// The file is not a bag of this version (too short, or an unknown first byte).
    Damaged,
    /// The file does not open with this key (a wrong key, or a file that was changed).
    Undecryptable,
}

impl std::fmt::Display for BagError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BagError::Io(k) => write!(f, "the bag's files cannot be used ({k})"),
            BagError::Key(why) => write!(f, "{why}"),
            BagError::Damaged => write!(f, "a bag file is damaged"),
            BagError::Undecryptable => write!(f, "a bag file does not open with this key"),
        }
    }
}

impl std::error::Error for BagError {}

impl From<io::Error> for BagError {
    fn from(e: io::Error) -> Self {
        BagError::Io(e.kind())
    }
}

impl From<crate::keys::KeyError> for BagError {
    fn from(e: crate::keys::KeyError) -> Self {
        BagError::Key(e.to_string())
    }
}

// ---- following what is typed ----

/// How many of the last words of the text around a box are kept with a sentence: what the engine reads of a request's `reply`, and what
/// the trainer reads in front of a typed text.
pub const CONTEXT_WORDS: usize = grayling_protocol::CONTEXT_WORDS as usize;

/// A stretch of typing that has ended: its text, the text of the box it was typed in (its last state before the stretch ended), and the text
/// shown around the box then (what the person was answering), when it is to be kept.
#[derive(Clone, PartialEq, Eq)]
pub struct Finished {
    pub stretch: String,
    pub in_box: String,
    pub around: Option<String>,
}

impl Finished {
    /// A stretch with no text around it.
    pub fn new(stretch: impl Into<String>, in_box: impl Into<String>) -> Finished {
        Finished { stretch: stretch.into(), in_box: in_box.into(), around: None }
    }
}

impl std::fmt::Debug for Finished {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Finished({} characters)", char_count(&self.stretch))
    }
}

/// What the loop did to the box since the last look: what is told with the next one, so that the follower can tell it from typing.
#[derive(Clone, PartialEq, Eq)]
pub enum Own {
    /// Nothing but the person's typing.
    Nothing,
    /// The suggestion's word was typed in at the caret (Tab, →): counts as typed.
    Inserted(String),
    /// The bytes `start..end` of the box's text were replaced by a word (a fix).
    Replaced { start: usize, end: usize, word: String },
}

impl std::fmt::Debug for Own {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Own::Nothing => write!(f, "Nothing"),
            Own::Inserted(t) => write!(f, "Inserted({} characters)", char_count(t)),
            Own::Replaced { start, end, word } => write!(f, "Replaced({start}..{end}, {} characters)", char_count(word)),
        }
    }
}

struct Stretch {
    id: u64,
    typed: String,
    before: String,
    after: String,
    /// The text shown around the box at the last look.
    around: Option<String>,
    changed_at: Millis,
}

/// Follows the typed stretch of the box with the focus.
#[derive(Default)]
pub struct Follower {
    stretch: Option<Stretch>,
}

impl std::fmt::Debug for Follower {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.stretch.as_ref().map_or(0, |s| char_count(&s.typed));
        write!(f, "Follower({n} characters)")
    }
}

/// The part of `cur` after `prev`, when `cur` is `prev` with characters typed at its end (the window of the text before the caret slides
/// when it is full, so a `prev` whose end is `cur`'s beginning also counts).
fn grown<'a>(prev: &str, cur: &'a str) -> Option<&'a str> {
    if let Some(g) = cur.strip_prefix(prev) {
        return Some(g);
    }
    // A full window: the oldest characters went as new ones came.
    let (pn, cn) = (char_count(prev), char_count(cur));
    if cn < 1000 || pn < 1000 {
        return None;
    }
    for k in 1..=cn.min(STRETCH_MAX).min(64) {
        let cut = cur.char_indices().rev().nth(k - 1).map(|(i, _)| i)?;
        let (head, tail) = cur.split_at(cut);
        if head.len() >= prev.len() / 2 && prev.ends_with(head) {
            return Some(tail);
        }
    }
    None
}

impl Follower {
    pub fn new() -> Follower {
        Follower::default()
    }

    /// Whether a stretch is being followed (something typed in it or not).
    pub fn active(&self) -> bool {
        self.stretch.is_some()
    }

    /// Whether anything has been typed in the stretch.
    pub fn has_typed(&self) -> bool {
        self.stretch.as_ref().is_some_and(|s| !s.typed.is_empty())
    }

    fn finish(s: Stretch) -> Option<Finished> {
        if s.typed.trim().is_empty() {
            return None;
        }
        Some(Finished { stretch: s.typed, in_box: format!("{}{}", s.before, s.after), around: s.around })
    }

    fn begin(&mut self, now: Millis, id: u64, before: &str, after: &str, around: Option<&str>) {
        self.stretch = Some(Stretch {
            id,
            typed: String::new(),
            before: before.to_string(),
            after: after.to_string(),
            around: around.map(str::to_string),
            changed_at: now,
        });
    }

    /// The box as it is now (`id`, the text before the caret, the text after it, the text shown around it when it is to be kept; `own`: what
    /// the loop itself did since the last look). Returns the stretches that ended because of it.
    pub fn observe(&mut self, now: Millis, id: u64, before: &str, after: &str, around: Option<&str>, own: &Own) -> Vec<Finished> {
        let mut out = Vec::new();
        let Some(s) = self.stretch.as_mut() else {
            self.begin(now, id, before, after, around);
            return out;
        };
        if s.id != id {
            out.extend(Follower::finish(self.stretch.take().expect("there is a stretch")));
            self.begin(now, id, before, after, around);
            return out;
        }
        // The text around the box as it was at the last look: what the sentence answered when it ended.
        if s.around.as_deref() != around {
            s.around = around.map(str::to_string);
        }
        if s.before == before && s.after == after {
            return out;
        }
        let mut restart = false;
        if let Own::Replaced { start, end, word } = own {
            // A fix: the word that was typed wrong goes out of the stretch and the right one in.
            let region = s.before.len() - s.typed.len().min(s.before.len());
            if *end <= s.before.len() && *end >= *start && s.after == after && *start >= region && s.typed.len() == s.before.len() - region
            {
                let (a, b) = (start - region, end - region);
                if s.typed.is_char_boundary(a) && s.typed.is_char_boundary(b) {
                    s.typed.replace_range(a..b, word);
                    s.changed_at = now;
                } else {
                    restart = true;
                }
            } else if *end <= region && s.after == after {
                // Outside the stretch: it stays as it was.
            } else {
                restart = true;
            }
            if !restart && !before.ends_with(&s.typed) {
                restart = true;
            }
        } else if s.after == after
            && let Some(g) = grown(&s.before, before)
        {
            let own_ins = matches!(own, Own::Inserted(t) if t == g);
            let n = char_count(g);
            if own_ins || (1..=TYPED_MAX).contains(&n) {
                s.typed.push_str(g);
                s.changed_at = now;
            } else {
                restart = true;
            }
        } else if s.after == after && before.len() < s.before.len() && s.before.starts_with(before) {
            // Backspace: the characters it took out leave the stretch (or all of it, when it took out more than was typed).
            let removed = &s.before[before.len()..];
            if s.typed.ends_with(removed) {
                s.typed.truncate(s.typed.len() - removed.len());
            } else {
                s.typed.clear();
            }
            s.changed_at = now;
        } else {
            restart = true;
        }
        if !restart && !before.ends_with(&s.typed) {
            restart = true;
        }
        let (old_before, old_after) =
            (std::mem::replace(&mut s.before, before.to_string()), std::mem::replace(&mut s.after, after.to_string()));
        if restart {
            let mut old = self.stretch.take().expect("there is a stretch");
            old.before = old_before;
            old.after = old_after;
            out.extend(Follower::finish(old));
            self.begin(now, id, before, after, around);
        } else if let Some(s) = self.stretch.as_mut()
            && char_count(&s.typed) > STRETCH_MAX
        {
            // Too long to wait for: what is finished goes, the sentence in the making stays.
            let cut = sentences::boundaries(&s.typed).last().copied().unwrap_or(0);
            if cut > 0 {
                let head: String = s.typed[..cut].to_string();
                s.typed.drain(..cut);
                out.push(Finished { stretch: head, in_box: format!("{}{}", s.before, s.after), around: s.around.clone() });
            } else {
                s.typed.clear();
            }
        }
        out
    }

    /// The stretch ends now (the focus left, the box may not be kept from, the app ends).
    pub fn end(&mut self) -> Option<Finished> {
        self.stretch.take().and_then(Follower::finish)
    }

    /// The text around the box is forgotten (the setting `text_around` was turned off): what is typed goes on without it.
    pub fn forget_around(&mut self) {
        if let Some(s) = self.stretch.as_mut() {
            s.around = None;
        }
    }

    /// The stretch is thrown away, unsaved (the learning switch was turned off).
    pub fn discard(&mut self) {
        self.stretch = None;
    }

    /// Time has passed: a stretch that nothing was typed in for ten seconds ends (and a new, empty one goes on in the same box).
    pub fn tick(&mut self, now: Millis) -> Option<Finished> {
        let s = self.stretch.as_mut()?;
        if s.typed.is_empty() || now.saturating_sub(s.changed_at) < IDLE_MS {
            return None;
        }
        let done = Finished { stretch: std::mem::take(&mut s.typed), in_box: format!("{}{}", s.before, s.after), around: s.around.clone() };
        s.changed_at = now;
        Some(done)
    }

    /// When the stretch next needs a [`Follower::tick`].
    pub fn due(&self) -> Option<Millis> {
        let s = self.stretch.as_ref()?;
        (!s.typed.is_empty()).then(|| s.changed_at + IDLE_MS)
    }
}

// ---- the bag ----

/// Where a sentence is: in a bag file, or still waiting in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SentenceRef {
    /// The bag's number; `None`: waiting in memory.
    pub bag: Option<u64>,
    /// Its place in the bag as it was listed (list again after deleting).
    pub index: usize,
}

/// A sentence as the settings list it. Bags carry no times: the month is that of the file (the first of it).
#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    pub at: SentenceRef,
    pub month: Month,
    pub text: String,
    /// The text it answered, kept with it (see the module's text).
    pub around: Option<String>,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Entry({:?}, {})", self.at, self.month)
    }
}

/// Everything that is kept, and what could not be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// Bag files that do not open (a key that is not theirs, or damage).
    pub unreadable: usize,
}

/// A sentence that is kept, with the text it answered when there is one. The same text is one allocation for all the sentences that
/// answered it.
#[derive(Clone, PartialEq, Eq)]
pub struct Sentence {
    pub text: String,
    pub around: Option<Arc<str>>,
}

impl Sentence {
    pub fn new(text: impl Into<String>) -> Sentence {
        Sentence { text: text.into(), around: None }
    }
}

impl std::fmt::Debug for Sentence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sentence({} characters, around: {})", char_count(&self.text), self.around.as_ref().map_or(0, |a| char_count(a)))
    }
}

/// What a bag file holds, as JSON, when some sentence has a text around it (else the file holds the list of the sentences, as it always did).
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct WithAround {
    sentences: Vec<String>,
    contexts: Vec<String>,
    /// For each sentence the number of its text in `contexts`, or none.
    #[serde(default)]
    around: Vec<Option<usize>>,
}

/// The bag of sentences.
pub struct Bag {
    dir: PathBuf,
    keys: Box<dyn KeyStore>,
    clock: Arc<dyn Clock>,
    key: Option<SecretKey>,
    waiting: Vec<Sentence>,
    /// The texts around that waiting sentences share: each is kept once.
    contexts: HashSet<Arc<str>>,
    /// The last sentence added: a longer one that begins with it takes its place.
    last: Option<String>,
    fresh: u64,
}

/// A bag shared between the loop, the settings window and the provider.
pub type SharedBag = Arc<Mutex<Bag>>;

impl std::fmt::Debug for Bag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bag").field("waiting", &self.waiting.len()).field("fresh", &self.fresh).finish_non_exhaustive()
    }
}

fn random_u64() -> u64 {
    OsRng.next_u64()
}

/// A uniform number below `n`.
fn below(n: usize) -> usize {
    let n = n as u64;
    let zone = u64::MAX - u64::MAX % n;
    loop {
        let r = random_u64();
        if r < zone {
            return (r % n) as usize;
        }
    }
}

fn shuffle<T>(v: &mut [T]) {
    for i in (1..v.len()).rev() {
        v.swap(i, below(i + 1));
    }
}

fn seal(key: &SecretKey, plain: &[u8]) -> Vec<u8> {
    let cipher = XChaCha20Poly1305::new(AeadKey::from_slice(&key.0));
    let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
    let ct = cipher.encrypt(&nonce, Payload { msg: plain, aad: AAD }).expect("encrypting in memory cannot fail");
    let mut out = Vec::with_capacity(HEADER + ct.len());
    out.push(VERSION);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

fn open(key: &SecretKey, file: &[u8]) -> Result<Vec<u8>, BagError> {
    if file.len() < HEADER + TAG_LEN || file[0] != VERSION {
        return Err(BagError::Damaged);
    }
    let cipher = XChaCha20Poly1305::new(AeadKey::from_slice(&key.0));
    cipher.decrypt(XNonce::from_slice(&file[1..HEADER]), Payload { msg: &file[HEADER..], aad: AAD }).map_err(|_| BagError::Undecryptable)
}

impl Bag {
    /// A bag in the folder `dir` (`<data>/bag`), with its key in `keys`. Nothing is touched until a bag is written or read.
    pub fn new(dir: impl Into<PathBuf>, keys: Box<dyn KeyStore>, clock: Arc<dyn Clock>) -> Bag {
        Bag { dir: dir.into(), keys, clock, key: None, waiting: Vec::new(), contexts: HashSet::new(), last: None, fresh: 0 }
    }

    pub fn shared(self) -> SharedBag {
        Arc::new(Mutex::new(self))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where the key is kept, for the settings to say.
    pub fn key_kind(&self) -> KeyKind {
        self.keys.kind()
    }

    /// How many sentences wait in memory.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// The sentences added since the last [`Bag::take_fresh`]: a counter, no times.
    pub fn fresh(&self) -> u64 {
        self.fresh
    }

    /// What waits in memory is forgotten (the learning switch was turned off).
    pub fn forget_waiting(&mut self) {
        self.waiting.clear();
        self.contexts.clear();
        self.last = None;
        self.fresh = 0;
    }

    /// The waiting sentences keep no text around them any more (the setting `text_around` was turned off).
    pub fn forget_waiting_around(&mut self) {
        for s in &mut self.waiting {
            s.around = None;
        }
        self.contexts.clear();
    }

    /// The texts around that waiting sentences share are the ones some waiting sentence has.
    fn tidy_contexts(&mut self) {
        self.contexts.retain(|c| Arc::strong_count(c) > 1);
    }

    /// How many different texts around the waiting sentences have between them (the same text kept once).
    pub fn waiting_contexts(&self) -> usize {
        self.contexts.len()
    }

    fn intern(&mut self, around: &str) -> Arc<str> {
        if let Some(a) = self.contexts.get(around) {
            return a.clone();
        }
        let a: Arc<str> = Arc::from(around);
        self.contexts.insert(a.clone());
        a
    }

    /// The count of fresh sentences, and starts it again (a learning run has them).
    pub fn take_fresh(&mut self) -> u64 {
        std::mem::take(&mut self.fresh)
    }

    fn key(&mut self, create: bool) -> Result<Option<SecretKey>, BagError> {
        if self.key.is_none() {
            self.key = self.keys.get()?;
        }
        if self.key.is_none() && create {
            self.key = Some(self.keys.create()?);
        }
        Ok(self.key.clone())
    }

    // ---- taking sentences in

    /// A finished stretch: its sentences that are still in the box (`in_box`) go through `clean` and wait, each with the text that was around
    /// the box (`around`: cut to the last [`CONTEXT_WORDS`] words, and what `clean` refuses left out of it). Returns how many were taken.
    /// Written as a bag when 40 wait.
    pub fn add(&mut self, f: &Finished) -> Result<usize, BagError> {
        let mut taken = 0;
        let mut first = true;
        let around = f.around.as_deref().and_then(|a| sentences::around_to_keep(a, CONTEXT_WORDS));
        for s in sentences::split(&f.stretch) {
            if !f.in_box.contains(&s) {
                continue;
            }
            let Some(s) = sentences::clean(&s) else { continue };
            let was_first = std::mem::replace(&mut first, false);
            if self.push(s, around.as_deref(), was_first) {
                taken += 1;
            }
        }
        self.tidy_contexts();
        self.flush(WRITE_AT)?;
        Ok(taken)
    }

    /// Whether `s` was new. A sentence already waiting is dropped. The first sentence of a stretch that is the last one of the stretch
    /// before it, grown longer, takes its place; one that is that sentence's beginning is dropped.
    fn push(&mut self, s: String, around: Option<&str>, first_of_stretch: bool) -> bool {
        if first_of_stretch && let Some(last) = &self.last {
            if s != *last && last.starts_with(&s) {
                return false;
            }
            if s.len() > last.len()
                && s.starts_with(last.as_str())
                && let Some(at) = self.waiting.iter().rposition(|w| w.text == *last)
            {
                let around = around.map(|a| self.intern(a));
                self.waiting[at] = Sentence { text: s.clone(), around };
                self.last = Some(s);
                return true;
            }
        }
        if self.waiting.iter().any(|w| w.text == s) {
            self.last = Some(s);
            return false;
        }
        let around = around.map(|a| self.intern(a));
        self.waiting.push(Sentence { text: s.clone(), around });
        self.last = Some(s);
        self.fresh += 1;
        true
    }

    /// Writes bags while at least `at` sentences wait.
    fn flush(&mut self, at: usize) -> Result<(), BagError> {
        while self.waiting.len() >= at.max(1) {
            let mut batch = std::mem::take(&mut self.waiting);
            shuffle(&mut batch);
            // As many as fit in one bag (the room a text around takes counted once for all the sentences of the bag that share it); the
            // rest wait.
            let json_len = |t: &str| serde_json::to_string(t).map_or(usize::MAX / 4, |j| j.len() + 1);
            let mut size = BAG_JSON_SLACK;
            let mut n = 0;
            let mut seen: HashSet<&str> = HashSet::new();
            for s in &batch {
                let mut add = json_len(&s.text);
                if let Some(a) = &s.around {
                    add += AROUND_SLACK;
                    if !seen.contains(&**a) {
                        add += json_len(a);
                    }
                }
                if size + add > MAX_BAG_BYTES - HEADER - TAG_LEN {
                    break;
                }
                size += add;
                if let Some(a) = &s.around {
                    seen.insert(a);
                }
                n += 1;
            }
            let rest = batch.split_off(n.max(1).min(batch.len()));
            let written = self.write_new(&batch);
            if let Err(e) = written {
                batch.extend(rest);
                self.waiting = batch;
                return Err(e);
            }
            self.waiting = rest;
            self.tidy_contexts();
            if self.waiting.len() < at {
                break;
            }
        }
        Ok(())
    }

    /// The app ends: what waits is written when it is at least [`EXIT_AT`] sentences, else forgotten.
    pub fn finish(&mut self) -> Result<(), BagError> {
        let r = if self.waiting.len() >= EXIT_AT { self.flush(1) } else { Ok(()) };
        self.waiting.clear();
        self.contexts.clear();
        self.last = None;
        r
    }

    // ---- the files

    fn files(&self) -> Vec<(u64, PathBuf)> {
        let Ok(rd) = fs::read_dir(&self.dir) else { return Vec::new() };
        let mut v: Vec<(u64, PathBuf)> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let p = e.path();
                let n = p.file_name()?.to_str()?.strip_suffix(".bag")?.parse::<u64>().ok()?;
                Some((n, p))
            })
            .collect();
        v.sort_by_key(|(n, _)| *n);
        v
    }

    /// What a bag file holds, as the plain bytes: the list of the sentences when none has a text around it, else the sentences with the
    /// texts, each kept once.
    fn plain_of(sentences: &[Sentence]) -> Result<Vec<u8>, BagError> {
        let json = if sentences.iter().any(|s| s.around.is_some()) {
            let mut w = WithAround::default();
            let mut at: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
            for s in sentences {
                w.sentences.push(s.text.clone());
                w.around.push(s.around.as_deref().map(|a| {
                    *at.entry(a).or_insert_with(|| {
                        w.contexts.push(a.to_string());
                        w.contexts.len() - 1
                    })
                }));
            }
            serde_json::to_vec(&w)
        } else {
            serde_json::to_vec(&sentences.iter().map(|s| s.text.as_str()).collect::<Vec<_>>())
        };
        json.map_err(|_| BagError::Damaged)
    }

    fn write_file(&self, path: &Path, key: &SecretKey, sentences: &[Sentence], month: Month) -> Result<(), BagError> {
        let plain = Bag::plain_of(sentences)?;
        let bytes = seal(key, &plain);
        if bytes.len() > MAX_BAG_BYTES {
            return Err(BagError::Damaged);
        }
        create_private_dir(&self.dir)?;
        let tmp = path.with_extension("tmp");
        let result = (|| -> io::Result<()> {
            write_private(&tmp, &bytes)?;
            let t = UNIX_EPOCH + Duration::from_millis(month.start_ms());
            let f = fs::OpenOptions::new().write(true).open(&tmp)?;
            f.set_times(fs::FileTimes::new().set_accessed(t).set_modified(t))?;
            drop(f);
            fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        Ok(result?)
    }

    fn write_new(&mut self, sentences: &[Sentence]) -> Result<(), BagError> {
        let key = self.key(true)?.ok_or_else(|| BagError::Key("no key".into()))?;
        let files = self.files();
        let next = files.last().map_or(1, |(n, _)| n + 1);
        let path = self.dir.join(format!("{next}.bag"));
        self.write_file(&path, &key, sentences, Month::of(self.clock.wall()))?;
        // The oldest go.
        let files = self.files();
        if files.len() > MAX_BAGS {
            for (_, p) in &files[..files.len() - MAX_BAGS] {
                let _ = fs::remove_file(p);
            }
        }
        Ok(())
    }

    fn month_of(path: &Path) -> Month {
        let ms = fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis() as u64);
        Month::of(ms)
    }

    /// The sentences of a bag file, of either kind (see the module's text); a text around that is not there is none.
    fn read_file(path: &Path, key: &SecretKey) -> Result<Vec<Sentence>, BagError> {
        let meta = fs::metadata(path)?;
        if meta.len() as usize > MAX_BAG_BYTES {
            return Err(BagError::Damaged);
        }
        let plain = open(key, &fs::read(path)?)?;
        if let Ok(list) = serde_json::from_slice::<Vec<String>>(&plain) {
            return Ok(list.into_iter().map(Sentence::new).collect());
        }
        let w = serde_json::from_slice::<WithAround>(&plain).map_err(|_| BagError::Damaged)?;
        let contexts: Vec<Arc<str>> = w.contexts.iter().map(|c| Arc::from(c.as_str())).collect();
        Ok(w.sentences
            .into_iter()
            .enumerate()
            .map(|(i, text)| Sentence { text, around: w.around.get(i).copied().flatten().and_then(|c| contexts.get(c).cloned()) })
            .collect())
    }

    // ---- looking and deleting (the settings window)

    /// Everything that is kept, word for word: the bags (decrypted) and what waits. Unreadable files are counted.
    pub fn list(&mut self) -> Result<Listing, BagError> {
        let mut l = Listing::default();
        let files = self.files();
        if !files.is_empty() {
            match self.key(false)? {
                Some(key) => {
                    for (n, p) in &files {
                        match Bag::read_file(p, &key) {
                            Ok(v) => {
                                let month = Bag::month_of(p);
                                for (i, s) in v.into_iter().enumerate() {
                                    let around = s.around.map(|a| a.to_string());
                                    l.entries.push(Entry { at: SentenceRef { bag: Some(*n), index: i }, month, text: s.text, around });
                                }
                            }
                            Err(_) => l.unreadable += 1,
                        }
                    }
                }
                None => l.unreadable = files.len(),
            }
        }
        let month = Month::of(self.clock.wall());
        for (i, s) in self.waiting.iter().enumerate() {
            let around = s.around.as_ref().map(|a| a.to_string());
            l.entries.push(Entry { at: SentenceRef { bag: None, index: i }, month, text: s.text.clone(), around });
        }
        Ok(l)
    }

    /// Deletes one sentence. `Ok(false)` when it is not there any more (list again).
    pub fn delete_sentence(&mut self, at: SentenceRef) -> Result<bool, BagError> {
        let Some(n) = at.bag else {
            if at.index < self.waiting.len() {
                let gone = self.waiting.remove(at.index);
                if self.last.as_ref() == Some(&gone.text) {
                    self.last = None;
                }
                // (Its text around goes with it, unless another waiting sentence answered the same.)
                drop(gone);
                self.tidy_contexts();
                return Ok(true);
            }
            return Ok(false);
        };
        let path = self.dir.join(format!("{n}.bag"));
        if !path.exists() {
            return Ok(false);
        }
        let Some(key) = self.key(false)? else { return Ok(false) };
        let mut v = Bag::read_file(&path, &key)?;
        if at.index >= v.len() {
            return Ok(false);
        }
        v.remove(at.index);
        if v.is_empty() {
            fs::remove_file(&path)?;
        } else {
            shuffle(&mut v);
            let month = Bag::month_of(&path);
            self.write_file(&path, &key, &v, month)?;
        }
        Ok(true)
    }

    /// Deletes the bags of a month (and what waits, when it is the month now). Returns how many sentences went.
    pub fn delete_month(&mut self, month: Month) -> Result<usize, BagError> {
        let mut gone = 0;
        let key = self.key(false).ok().flatten();
        for (_, p) in self.files() {
            if Bag::month_of(&p) == month {
                if let Some(k) = &key {
                    gone += Bag::read_file(&p, k).map_or(0, |v| v.len());
                }
                fs::remove_file(&p)?;
            }
        }
        if month == Month::of(self.clock.wall()) {
            gone += self.waiting.len();
            self.waiting.clear();
            self.contexts.clear();
            self.last = None;
        }
        Ok(gone)
    }

    /// Deletes everything: the bags, what waits, and the key.
    pub fn delete_all(&mut self) -> Result<(), BagError> {
        for (_, p) in self.files() {
            fs::remove_file(&p)?;
        }
        self.waiting.clear();
        self.contexts.clear();
        self.last = None;
        self.fresh = 0;
        self.key = None;
        self.keys.delete()?;
        Ok(())
    }

    /// Every sentence kept with the text it answered, for a learning run: the bags and what waits. The second number is how many bag
    /// files did not open.
    pub fn texts(&mut self) -> Result<(Vec<Sentence>, usize), BagError> {
        let l = self.list()?;
        Ok((
            l.entries.into_iter().map(|e| Sentence { text: e.text, around: e.around.map(|a| Arc::from(a.as_str())) }).collect(),
            l.unreadable,
        ))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::fake::ManualClock;
    use crate::keys::MemoryKeyStore;

    pub(crate) fn bag_in(dir: &Path, clock: &Arc<ManualClock>) -> Bag {
        Bag::new(dir.join("bag"), Box::new(MemoryKeyStore::new()), clock.clone())
    }

    fn fin(stretch: &str) -> Finished {
        Finished::new(stretch, stretch)
    }

    /// A number in letters (no digits: four in a row are dropped).
    fn letters(mut i: usize) -> String {
        let mut s = String::new();
        loop {
            s.push((b'a' + (i % 26) as u8) as char);
            i /= 26;
            if i == 0 {
                return s;
            }
        }
    }

    fn sentence(i: usize) -> String {
        format!("This is test sentence number {} for the bag.", letters(i))
    }

    #[test]
    fn follower_counts_typing_only() {
        let mut f = Follower::new();
        let n = &Own::Nothing;
        assert!(f.observe(0, 1, "", "", None, n).is_empty());
        let mut before = String::new();
        for c in "I went to the shop. ".chars() {
            before.push(c);
            assert!(f.observe(10, 1, &before, "", None, n).is_empty());
        }
        // A paste of many characters ends the stretch, and is not in it.
        let pasted = format!("{before}this was pasted from somewhere else");
        let done = f.observe(20, 1, &pasted, "", None, n);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].stretch, "I went to the shop. ");
        assert!(!f.has_typed());
        // Typing goes on after it.
        let more = format!("{pasted}ok");
        f.observe(30, 1, &more, "", None, n);
        assert_eq!(f.end().unwrap().stretch, "ok");
    }

    #[test]
    fn follower_backspace_and_caret_jumps_and_focus() {
        let mut f = Follower::new();
        let n = &Own::Nothing;
        f.observe(0, 1, "", "", None, n);
        f.observe(1, 1, "hel", "", None, n);
        f.observe(2, 1, "hell", "", None, n);
        f.observe(3, 1, "hel", "", None, n);
        f.observe(4, 1, "help", "", None, n);
        // The caret jumps: the text before it is another one.
        let done = f.observe(5, 1, "he", "lp", None, n);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].stretch, "help");
        assert_eq!(done[0].in_box, "help");
        // Another box.
        f.observe(6, 1, "hex", "lp", None, n);
        let done = f.observe(7, 2, "abc", "", None, n);
        assert_eq!(done[0].stretch, "x");
        // Backspacing over what was not typed here.
        f.observe(8, 2, "abcd", "", None, n);
        f.observe(9, 2, "ab", "", None, n);
        assert!(!f.has_typed());
    }

    fn type_into(f: &mut Follower, before: &mut String, text: &str) {
        for c in text.chars() {
            before.push(c);
            assert!(f.observe(1, 1, before, "", None, &Own::Nothing).is_empty());
        }
    }

    #[test]
    fn follower_takes_the_words_put_in_and_the_fixes() {
        let mut f = Follower::new();
        f.observe(0, 1, "", "", None, &Own::Nothing);
        let mut before = String::new();
        type_into(&mut f, &mut before, "I like b");
        // Tab put the rest of the word in: more than four characters.
        before.push_str("ananas ");
        assert!(f.observe(3, 1, &before, "", None, &Own::Inserted("ananas ".into())).is_empty());
        type_into(&mut f, &mut before, "and ");
        // A fix replaced a word typed wrong.
        let (start, end) = ("I like ".len(), "I like bananas".len());
        before.replace_range(start..end, "Bananas");
        assert!(f.observe(6, 1, &before, "", None, &Own::Replaced { start, end, word: "Bananas".into() }).is_empty());
        assert_eq!(f.end().unwrap().stretch, "I like Bananas and ");
        // Without telling it, the same change is a stranger's: the stretch ends.
        let mut f = Follower::new();
        f.observe(0, 1, "", "", None, &Own::Nothing);
        let mut before = String::new();
        type_into(&mut f, &mut before, "I like b");
        before.push_str("ananas ");
        let done = f.observe(3, 1, &before, "", None, &Own::Nothing);
        assert_eq!(done[0].stretch, "I like b");
    }

    #[test]
    fn follower_ends_after_ten_idle_seconds() {
        let mut f = Follower::new();
        f.observe(0, 1, "", "", None, &Own::Nothing);
        f.observe(100, 1, "abc", "", None, &Own::Nothing);
        assert_eq!(f.due(), Some(10_100));
        assert!(f.tick(10_099).is_none());
        let d = f.tick(10_100).unwrap();
        assert_eq!(d.stretch, "abc");
        assert!(f.tick(30_000).is_none());
        f.observe(30_001, 1, "abcd", "", None, &Own::Nothing);
        assert_eq!(f.end().unwrap().stretch, "d");
    }

    #[test]
    fn follower_with_a_sliding_window() {
        let mut f = Follower::new();
        let base = "x".repeat(2000);
        f.observe(0, 1, &base, "", None, &Own::Nothing);
        let b1 = format!("{}a", &base[1..]);
        f.observe(1, 1, &b1, "", None, &Own::Nothing);
        let b2 = format!("{}b", &b1[1..]);
        f.observe(2, 1, &b2, "", None, &Own::Nothing);
        assert_eq!(f.end().unwrap().stretch, "ab");
    }

    #[test]
    fn a_long_stretch_is_cut_at_its_last_sentence() {
        let mut f = Follower::new();
        f.observe(0, 1, "", "", None, &Own::Nothing);
        let mut before = String::new();
        let mut done = Vec::new();
        for i in 0..40 {
            for c in format!("This is sentence {i} of a very long text. ").chars() {
                before.push(c);
                done.extend(f.observe(1, 1, &before, "", None, &Own::Nothing));
            }
        }
        assert!(!done.is_empty());
        assert!(done.iter().all(|d| d.stretch.trim_end().ends_with('.')));
    }

    #[test]
    fn what_is_kept_and_what_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = bag_in(dir.path(), &clock);
        // Two sentences with a secret in them go; one that is no longer in the box goes; short ones go.
        let f = Finished {
            stretch: "Meet me at noon today. My code is 123456 ok. Mail me at a@b.com now. Yes. I deleted this sentence later.".into(),
            in_box: "Meet me at noon today. My code is 123456 ok. Mail me at a@b.com now. Yes. ".into(),
            around: None,
        };
        assert_eq!(bag.add(&f).unwrap(), 1);
        assert_eq!(bag.waiting(), 1);
        assert_eq!(bag.fresh(), 1);
    }

    #[test]
    fn duplicates_and_grown_sentences() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = bag_in(dir.path(), &clock);
        bag.add(&fin("I went to the sh")).unwrap();
        // The same sentence, grown longer, in the next stretch: the longest only.
        bag.add(&fin("I went to the shop today.")).unwrap();
        assert_eq!(bag.waiting(), 1);
        assert_eq!(bag.list().unwrap().entries[0].text, "I went to the shop today.");
        // Its beginning again, shorter: dropped.
        bag.add(&fin("I went to the")).unwrap();
        assert_eq!(bag.waiting(), 1);
        // A sentence already waiting is dropped.
        bag.add(&fin("Something else entirely here. I went to the shop today.")).unwrap();
        assert_eq!(bag.waiting(), 2);
        bag.add(&fin("Something else entirely here.")).unwrap();
        assert_eq!(bag.waiting(), 2);
        assert_eq!(bag.fresh(), 2);
    }

    fn fill(bag: &mut Bag, from: usize, n: usize) {
        for i in from..from + n {
            bag.add(&fin(&sentence(i))).unwrap();
        }
    }

    #[test]
    fn written_from_forty_encrypted_and_dated_the_first_of_the_month() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        // 2026-11-29 12:34:56 UTC
        clock.set_wall(1_796_042_096_000);
        let mut bag = bag_in(dir.path(), &clock);
        fill(&mut bag, 0, 39);
        assert_eq!(bag.waiting(), 39);
        assert!(bag.files().is_empty());
        fill(&mut bag, 39, 1);
        assert_eq!(bag.waiting(), 0);
        let files = bag.files();
        assert_eq!(files.len(), 1);
        let bytes = fs::read(&files[0].1).unwrap();
        assert_eq!(bytes[0], VERSION);
        assert!(!String::from_utf8_lossy(&bytes).contains("sentence number"));
        assert!(bytes.len() < MAX_BAG_BYTES);
        let l = bag.list().unwrap();
        assert_eq!(l.entries.len(), 40);
        assert!(l.entries.iter().all(|e| e.month == Month { year: 2026, month: 11 }));
        let mtime = fs::metadata(&files[0].1).unwrap().modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
        assert_eq!(mtime, Month { year: 2026, month: 11 }.start_ms());
        // In no order: shuffled (40! orders; the same as the typed one is all but impossible).
        let order: Vec<String> = l.entries.iter().map(|e| e.text.clone()).collect();
        let typed: Vec<String> = (0..40).map(sentence).collect();
        assert_ne!(order, typed);
        let mut sorted = order.clone();
        sorted.sort();
        let mut want = typed.clone();
        want.sort();
        assert_eq!(sorted, want);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&files[0].1).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(fs::metadata(bag.dir()).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }

    #[test]
    fn nonces_are_random_and_bags_differ() {
        let key = SecretKey::random();
        let a = seal(&key, b"same");
        let b = seal(&key, b"same");
        assert_ne!(a[1..HEADER], b[1..HEADER]);
        assert_ne!(a, b);
        assert_eq!(open(&key, &a).unwrap(), b"same");
    }

    #[test]
    fn round_trip_wrong_key_and_damage() {
        let key = SecretKey::random();
        let sealed = seal(&key, b"[\"hello there my friend\"]");
        assert_eq!(open(&key, &sealed).unwrap(), b"[\"hello there my friend\"]");
        assert_eq!(open(&SecretKey::random(), &sealed), Err(BagError::Undecryptable));
        let mut bad = sealed.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert_eq!(open(&key, &bad), Err(BagError::Undecryptable));
        let mut bad = sealed.clone();
        bad[HEADER + 2] ^= 1;
        assert_eq!(open(&key, &bad), Err(BagError::Undecryptable));
        let mut bad = sealed.clone();
        bad[0] = 9;
        assert_eq!(open(&key, &bad), Err(BagError::Damaged));
        assert_eq!(open(&key, &sealed[..10]), Err(BagError::Damaged));
        assert_eq!(open(&key, &[]), Err(BagError::Damaged));
    }

    #[test]
    fn files_that_do_not_open_are_counted_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = bag_in(dir.path(), &clock);
        fill(&mut bag, 0, 40);
        fill(&mut bag, 40, 40);
        let files = bag.files();
        assert_eq!(files.len(), 2);
        // Damage one.
        let mut b = fs::read(&files[0].1).unwrap();
        let n = b.len() / 2;
        b[n] ^= 0xff;
        fs::write(&files[0].1, b).unwrap();
        // And one that is not a bag at all, and an oversized one.
        fs::write(bag.dir().join("7.bag"), b"nothing").unwrap();
        fs::write(bag.dir().join("8.bag"), vec![0u8; MAX_BAG_BYTES + 10]).unwrap();
        fs::write(bag.dir().join("notes.txt"), b"x").unwrap();
        let l = bag.list().unwrap();
        assert_eq!(l.entries.len(), 40);
        assert_eq!(l.unreadable, 3);
        // A bag written with another key does not open either.
        let mut other = Bag::new(bag.dir().to_path_buf(), Box::new(MemoryKeyStore::new()), clock.clone());
        let l = other.list().unwrap();
        assert!(l.entries.is_empty());
        assert_eq!(l.unreadable, 4);
    }

    #[test]
    fn months_and_deleting() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = bag_in(dir.path(), &clock);
        clock.set_wall(1_790_000_000_000); // 2026-09-21
        fill(&mut bag, 0, 40);
        clock.set_wall(1_796_042_096_000); // 2026-11-29
        fill(&mut bag, 40, 40);
        fill(&mut bag, 80, 5);
        let l = bag.list().unwrap();
        assert_eq!(l.entries.len(), 85);
        let months: std::collections::BTreeSet<Month> = l.entries.iter().map(|e| e.month).collect();
        assert_eq!(months.len(), 2);
        // One sentence of a bag, one that waits.
        let e = l.entries.iter().find(|e| e.at.bag.is_some()).unwrap().clone();
        assert!(bag.delete_sentence(e.at).unwrap());
        let e2 = l.entries.iter().find(|e| e.at.bag.is_none()).unwrap().clone();
        assert!(bag.delete_sentence(e2.at).unwrap());
        assert_eq!(bag.list().unwrap().entries.len(), 83);
        assert!(!bag.delete_sentence(SentenceRef { bag: Some(99), index: 0 }).unwrap());
        assert!(!bag.delete_sentence(SentenceRef { bag: Some(1), index: 500 }).unwrap());
        // The rewritten bag keeps its month.
        let l = bag.list().unwrap();
        assert_eq!(l.entries.iter().filter(|e| e.month == Month { year: 2026, month: 9 }).count(), 39);
        // A month: its bags go, and (the month now) what waits.
        let gone = bag.delete_month(Month { year: 2026, month: 9 }).unwrap();
        assert_eq!(gone, 39);
        assert_eq!(bag.list().unwrap().entries.len(), 44);
        let gone = bag.delete_month(Month { year: 2026, month: 11 }).unwrap();
        assert_eq!(gone, 44);
        assert_eq!(bag.list().unwrap().entries.len(), 0);
        assert!(bag.files().is_empty());
    }

    #[test]
    fn delete_all_takes_the_key_too() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let keyfile = dir.path().join("key");
        let mut bag = Bag::new(dir.path().join("bag"), Box::new(crate::keys::FileKeyStore::new(&keyfile)), clock.clone());
        fill(&mut bag, 0, 45);
        assert!(keyfile.exists());
        assert_eq!(bag.key_kind(), KeyKind::File);
        bag.delete_all().unwrap();
        assert!(!keyfile.exists());
        assert!(bag.files().is_empty());
        assert_eq!(bag.waiting(), 0);
        assert!(bag.list().unwrap().entries.is_empty());
        // New sentences get a new key.
        fill(&mut bag, 0, 40);
        assert!(keyfile.exists());
        assert_eq!(bag.list().unwrap().entries.len(), 40);
    }

    #[test]
    fn at_exit_from_ten() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = bag_in(dir.path(), &clock);
        fill(&mut bag, 0, 9);
        bag.finish().unwrap();
        assert!(bag.files().is_empty());
        assert_eq!(bag.waiting(), 0);
        fill(&mut bag, 0, 10);
        bag.finish().unwrap();
        assert_eq!(bag.files().len(), 1);
        assert_eq!(bag.waiting(), 0);
    }

    #[test]
    fn limits_two_hundred_bags_of_64k() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = bag_in(dir.path(), &clock);
        for round in 0..MAX_BAGS + 3 {
            fill(&mut bag, round * 40, 40);
        }
        let files = bag.files();
        assert_eq!(files.len(), MAX_BAGS);
        assert_eq!(files[0].0, 4, "the oldest went");
        // One bag never goes over 64 KB: a lot of long sentences are split over bags.
        let dir2 = tempfile::tempdir().unwrap();
        let mut big = bag_in(dir2.path(), &clock);
        let mut kept = 0;
        for i in 0..2000 {
            // About 300 characters each, all different.
            let s = format!("This is a long sentence {} number {}.", "abc ".repeat(70), letters(i));
            kept += big.add(&fin(&s)).unwrap_or(0);
        }
        assert!(kept > 100);
        for (_, p) in big.files() {
            assert!(fs::metadata(p).unwrap().len() as usize <= MAX_BAG_BYTES);
        }
        assert!(big.files().len() > 1);
        let listed = big.list().unwrap();
        assert_eq!(listed.unreadable, 0);
        assert_eq!(listed.entries.len(), kept);
    }

    /// A word that is never to be seen anywhere.
    const SECRET: &str = "xyzzyplugh";

    fn everything_in(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        fn walk(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else {
                    out.push((p.clone(), fs::read(&p).unwrap_or_default()));
                }
            }
        }
        walk(dir, &mut out);
        out
    }

    #[test]
    fn nothing_typed_is_in_a_file_an_error_or_a_debug() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let keyfile = dir.path().join("key");
        let mut bag = Bag::new(dir.path().join("bag"), Box::new(crate::keys::FileKeyStore::new(&keyfile)), clock.clone());
        let mut said: Vec<String> = Vec::new();
        let secret_sentence = |i: usize| format!("My secret word {SECRET} appears here in sentence {i}.");
        let mut f = Follower::new();
        for i in 0..45 {
            let s = secret_sentence(i);
            let mut before = String::new();
            f.observe(0, 1, "", "", None, &Own::Nothing);
            for c in s.chars() {
                before.push(c);
                f.observe(1, 1, &before, "", None, &Own::Nothing);
                said.push(format!("{f:?}"));
            }
            for done in f.observe(2, 2, "", "", None, &Own::Nothing) {
                said.push(format!("{done:?}"));
                match bag.add(&done) {
                    Ok(n) => said.push(format!("{n}")),
                    Err(e) => said.push(format!("{e} {e:?}")),
                }
                said.push(format!("{bag:?}"));
            }
        }
        // 'x' in "xyzzy" is no digit: the sentences were kept.
        assert!(bag.list().unwrap().entries.iter().any(|e| e.text.contains(SECRET)));
        // The failure paths: a damaged file, a wrong key, a folder that cannot be written.
        let l = bag.list().unwrap();
        said.push(format!("{l:?}"));
        for e in &l.entries {
            said.push(format!("{e:?}"));
        }
        let file = bag.files()[0].1.clone();
        let mut b = fs::read(&file).unwrap();
        b[40] ^= 1;
        fs::write(&file, &b).unwrap();
        let mut other = Bag::new(bag.dir().to_path_buf(), Box::new(crate::keys::MemoryKeyStore::new()), clock.clone());
        said.push(format!("{:?}", other.list()));
        said.push(format!("{:?}", bag.list().map(|l| l.unreadable)));
        let blocked = dir.path().join("blocked");
        fs::write(&blocked, b"a file where the folder should be").unwrap();
        let mut broken = Bag::new(blocked.join("bag"), Box::new(crate::keys::MemoryKeyStore::new()), clock.clone());
        for i in 0..40 {
            if let Err(e) = broken.add(&fin(&secret_sentence(i))) {
                said.push(format!("{e} {e:?}"));
            }
        }
        said.push(format!("{broken:?} {:?}", broken.finish().map_err(|e| format!("{e} {e:?}"))));
        said.push(format!("{:?} {:?}", open(&SecretKey::random(), &b), open(&SecretKey::random(), b"x")));
        for e in [BagError::Damaged, BagError::Undecryptable, BagError::Io(io::ErrorKind::NotFound), BagError::Key("x".into())] {
            said.push(format!("{e} {e:?}"));
        }
        bag.delete_all().unwrap();
        for s in &said {
            assert!(!s.contains(SECRET), "a secret word was said: {s}");
        }
        // And nothing in any file, nor in a file's name.
        for (p, bytes) in everything_in(dir.path()) {
            assert!(!String::from_utf8_lossy(&bytes).contains(SECRET), "{}", p.display());
            assert!(!p.to_string_lossy().contains(SECRET));
        }
        // Files written before delete_all (the bag) held it only encrypted.
        let mut bag2 = bag_in(dir.path(), &clock);
        fill(&mut bag2, 0, 40);
        let mut b3 = bag_in(&dir.path().join("two"), &clock);
        for i in 0..40 {
            b3.add(&fin(&secret_sentence(i))).unwrap();
        }
        for (p, bytes) in everything_in(&dir.path().join("two")) {
            assert!(!String::from_utf8_lossy(&bytes).contains(SECRET), "{}", p.display());
        }
        assert!(!everything_in(&dir.path().join("two")).is_empty());
    }

    // ---- the text around the box

    fn fin_around(stretch: &str, around: &str) -> Finished {
        Finished { stretch: stretch.into(), in_box: stretch.into(), around: Some(around.into()) }
    }

    /// The plain bytes of the first bag file (decrypted with the bag's key).
    fn plain_of_file(bag: &mut Bag, n: u64) -> Vec<u8> {
        let key = bag.key(false).unwrap().unwrap();
        open(&key, &fs::read(bag.dir().join(format!("{n}.bag"))).unwrap()).unwrap()
    }

    #[test]
    fn a_sentence_keeps_the_text_it_answered_cut_and_cleaned_and_a_shared_text_is_kept_once() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = bag_in(dir.path(), &clock);
        let around = "Thanks for the note. My number is 5551234 so call me. Are you free on Friday?";
        for i in 0..3 {
            assert_eq!(bag.add(&fin_around(&sentence(i), around)).unwrap(), 1);
        }
        assert_eq!(bag.waiting(), 3);
        assert_eq!(bag.waiting_contexts(), 1, "the same text for all three is one");
        let l = bag.list().unwrap();
        assert!(l.entries.iter().all(|e| e.around.as_deref() == Some("Thanks for the note. Are you free on Friday?")));
        // All refused, or none: no text around.
        bag.add(&fin_around(&sentence(10), "Write to me at a@b.com or see https://x.org/y")).unwrap();
        bag.add(&Finished::new(sentence(11), sentence(11))).unwrap();
        let l = bag.list().unwrap();
        assert_eq!(l.entries.iter().filter(|e| e.around.is_none()).count(), 2);
        assert_eq!(bag.waiting_contexts(), 1);
    }

    #[test]
    fn a_bag_file_with_texts_around_keeps_each_once_and_one_without_is_the_list_of_old() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = bag_in(dir.path(), &clock);
        // 40 sentences without: the plain text of the file is a list of strings, as it always was.
        for i in 0..WRITE_AT {
            bag.add(&Finished::new(sentence(i), sentence(i))).unwrap();
        }
        assert_eq!(bag.waiting(), 0);
        let plain = plain_of_file(&mut bag, 1);
        let list: Vec<String> = serde_json::from_slice(&plain).expect("a list of strings");
        assert_eq!(list.len(), WRITE_AT);
        // 40 with: 30 answer one text, 10 another. The file holds each text once.
        for i in 0..WRITE_AT {
            let around = if i < 30 { "Where shall we meet tomorrow?" } else { "What did you think of the film?" };
            bag.add(&fin_around(&sentence(100 + i), around)).unwrap();
        }
        let plain = plain_of_file(&mut bag, 2);
        let v: serde_json::Value = serde_json::from_slice(&plain).unwrap();
        assert_eq!(v["sentences"].as_array().unwrap().len(), WRITE_AT);
        assert_eq!(v["contexts"].as_array().unwrap().len(), 2);
        assert_eq!(v["around"].as_array().unwrap().len(), WRITE_AT);
        // Listed again, each sentence has its own text, in whatever order the file shuffled them.
        let l = bag.list().unwrap();
        assert_eq!(l.entries.len(), 2 * WRITE_AT);
        for e in l.entries.iter().filter(|e| e.at.bag == Some(2)) {
            let i = (0..WRITE_AT).find(|i| sentence(100 + i) == e.text).unwrap();
            let want = if i < 30 { "Where shall we meet tomorrow?" } else { "What did you think of the film?" };
            assert_eq!(e.around.as_deref(), Some(want));
        }
        assert!(l.entries.iter().filter(|e| e.at.bag == Some(1)).all(|e| e.around.is_none()));
        // A mixed bag: some with, some without.
        let mut batch = Vec::new();
        for i in 0..6 {
            batch.push(Sentence { text: sentence(i), around: (i % 2 == 0).then(|| Arc::from("A text.")) });
        }
        let plain = Bag::plain_of(&batch).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&plain).unwrap();
        assert_eq!(v["contexts"], serde_json::json!(["A text."]));
        assert_eq!(v["around"], serde_json::json!([0, null, 0, null, 0, null]));
    }

    #[test]
    fn bags_of_before_and_odd_ones_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = bag_in(dir.path(), &clock);
        let key = bag.key(true).unwrap().unwrap();
        let write = |n: u64, plain: &str| {
            create_private_dir(&dir.path().join("bag")).unwrap();
            fs::write(dir.path().join("bag").join(format!("{n}.bag")), seal(&key, plain.as_bytes())).unwrap();
        };
        // The list of strings a copy of the app that knew no texts around wrote.
        write(1, r#"["The first old sentence here.", "The second old sentence here."]"#);
        // An object whose list of numbers is short, has a number that is not there, or is not there at all: those sentences have none.
        write(
            2,
            r#"{"sentences": ["One of three words.", "Two of three words.", "Three of three words."], "contexts": ["The text."], "around": [0, 7]}"#,
        );
        write(3, r#"{"sentences": ["Only the sentence stands here."], "contexts": []}"#);
        let l = bag.list().unwrap();
        assert_eq!(l.unreadable, 0);
        let got: Vec<(u64, String, Option<String>)> =
            l.entries.iter().map(|e| (e.at.bag.unwrap(), e.text.clone(), e.around.clone())).collect();
        assert_eq!(got.len(), 6);
        assert!(got.iter().filter(|g| g.0 == 1).all(|g| g.2.is_none()));
        assert_eq!(got.iter().find(|g| g.1 == "One of three words.").unwrap().2.as_deref(), Some("The text."));
        assert_eq!(got.iter().filter(|g| g.0 == 2 && g.2.is_none()).count(), 2);
        assert_eq!(got.iter().find(|g| g.0 == 3).unwrap().2, None);
        // Not JSON of either kind: damaged, counted, the rest still read.
        write(4, r#"{"nothing": 1}"#);
        write(5, "not json at all");
        let l = bag.list().unwrap();
        assert_eq!((l.entries.len(), l.unreadable), (6, 2));
        // The texts for a learning run have the sentences with their texts.
        let (texts, unreadable) = bag.texts().unwrap();
        assert_eq!((texts.len(), unreadable), (6, 2));
        assert_eq!(texts.iter().filter(|t| t.around.is_some()).count(), 1);
    }

    #[test]
    fn deleting_a_sentence_takes_its_text_with_it_and_keeps_the_text_others_answered() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = bag_in(dir.path(), &clock);
        for i in 0..WRITE_AT {
            let around = if i < 20 { "The first text around." } else { "The second text around." };
            bag.add(&fin_around(&sentence(i), around)).unwrap();
        }
        let find = |bag: &mut Bag, text: &str| bag.list().unwrap().entries.into_iter().find(|e| e.text == text).map(|e| e.at);
        // One of the two that answered the second text: the text stays, for the 19 others.
        let at = find(&mut bag, &sentence(30)).unwrap();
        assert!(bag.delete_sentence(at).unwrap());
        let plain = String::from_utf8(plain_of_file(&mut bag, 1)).unwrap();
        assert!(plain.contains("The second text around.") && plain.contains("The first text around."));
        // Deleted every sentence that answered the second: the text is gone from the file.
        for i in 20..WRITE_AT {
            if let Some(at) = find(&mut bag, &sentence(i)) {
                assert!(bag.delete_sentence(at).unwrap());
            }
        }
        let plain = String::from_utf8(plain_of_file(&mut bag, 1)).unwrap();
        assert!(!plain.contains("The second text around."), "{plain}");
        assert!(plain.contains("The first text around."));
        assert_eq!(bag.list().unwrap().entries.len(), 20);
        // A month, then everything: no file is left.
        let month = Month::of(clock.wall());
        assert_eq!(bag.delete_month(month).unwrap(), 20);
        assert!(bag.files().is_empty());
    }

    #[test]
    fn what_waits_with_a_text_around_is_deleted_and_forgotten_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = bag_in(dir.path(), &clock);
        bag.add(&fin_around(&sentence(1), "Where shall we meet tomorrow?")).unwrap();
        bag.add(&fin_around(&sentence(2), "Where shall we meet tomorrow?")).unwrap();
        assert_eq!(bag.waiting_contexts(), 1);
        let at = bag.list().unwrap().entries[0].at;
        assert!(bag.delete_sentence(at).unwrap());
        assert_eq!(bag.waiting_contexts(), 1, "the other sentence still answers it");
        let at = bag.list().unwrap().entries[0].at;
        assert!(bag.delete_sentence(at).unwrap());
        assert_eq!(bag.waiting_contexts(), 0);
        // Turned off: what waits keeps none, and the sentences stay.
        bag.add(&fin_around(&sentence(3), "Another text around.")).unwrap();
        bag.forget_waiting_around();
        assert_eq!((bag.waiting(), bag.waiting_contexts()), (1, 0));
        assert!(bag.list().unwrap().entries[0].around.is_none());
        // Learning off: all of it.
        bag.add(&fin_around(&sentence(4), "Another text around.")).unwrap();
        bag.forget_waiting();
        assert_eq!((bag.waiting(), bag.waiting_contexts()), (0, 0));
    }

    #[test]
    fn a_sentence_that_grew_takes_the_text_it_answers_now() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = bag_in(dir.path(), &clock);
        bag.add(&fin_around("We could meet at the old cafe", "Where shall we meet?")).unwrap();
        bag.add(&fin_around("We could meet at the old cafe on Friday.", "Where shall we meet?")).unwrap();
        let l = bag.list().unwrap();
        assert_eq!(l.entries.len(), 1);
        assert_eq!(l.entries[0].text, "We could meet at the old cafe on Friday.");
        assert_eq!(l.entries[0].around.as_deref(), Some("Where shall we meet?"));
        assert_eq!(bag.waiting_contexts(), 1);
    }

    #[test]
    fn texts_around_that_are_long_make_bags_that_fit() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = bag_in(dir.path(), &clock);
        // 300 sentences, each with its own text around of 1,500 characters of a script with no spaces (6 KB each): a bag of 40 would be
        // over its limit, so the bags hold fewer. No file is over it, and nothing is lost.
        for i in 0..300 {
            let around = format!("{}{}。", "字".repeat(1500), "文".repeat(1 + i));
            assert_eq!(bag.add(&fin_around(&sentence(i), &around)).unwrap(), 1);
        }
        bag.finish().unwrap();
        let files = bag.files();
        assert!(files.len() > 300 / WRITE_AT, "{} files", files.len());
        for (_, p) in &files {
            assert!(fs::metadata(p).unwrap().len() as usize <= MAX_BAG_BYTES);
        }
        let l = bag.list().unwrap();
        assert_eq!((l.entries.len(), l.unreadable), (300, 0));
        assert!(l.entries.iter().all(|e| e.around.as_ref().is_some_and(|a| a.chars().count() <= sentences::AROUND_MAX_CHARS)));
    }

    #[test]
    fn the_follower_gives_each_stretch_the_text_around_the_box_as_it_was_last_looked_at() {
        let mut f = Follower::new();
        let n = &Own::Nothing;
        f.observe(0, 1, "", "", Some("First text."), n);
        f.observe(1, 1, "Yes", "", Some("First text."), n);
        f.observe(2, 1, "Yes I", "", Some("A newer text."), n);
        // A pause: the stretch ends with the text around as it stands then.
        let done = f.tick(20_000).unwrap();
        assert_eq!(done.stretch, "Yes I");
        assert_eq!(done.around.as_deref(), Some("A newer text."));
        // The focus moves: the stretch that ends has its own box's, the next one has the new box's.
        f.observe(20_001, 1, "Yes I do", "", Some("A newer text."), n);
        let done = f.observe(20_002, 2, "", "", Some("Another box."), n);
        assert_eq!((done.len(), done[0].around.as_deref()), (1, Some("A newer text.")));
        f.observe(20_003, 2, "ok", "", Some("Another box."), n);
        let done = f.end().unwrap();
        assert_eq!(done.around.as_deref(), Some("Another box."));
        // No text around: none. And forgetting it (the setting turned off) leaves the typed text.
        f.observe(30_000, 3, "", "", None, n);
        f.observe(30_001, 3, "abc", "", None, n);
        assert_eq!(f.end().unwrap().around, None);
        f.observe(40_000, 4, "", "", Some("Text."), n);
        f.observe(40_001, 4, "abc", "", Some("Text."), n);
        f.forget_around();
        let done = f.end().unwrap();
        assert_eq!((done.stretch.as_str(), done.around), ("abc", None));
    }
}
