//! Dead keys and the Compose key.
//!
//! GTK's (and Qt's) IBus module does not compose for an engine that answers false to a key: it types the key as a character, so `dead_acute`
//! then `e` would give `e`. An engine that keeps the person's layout therefore has to do what `ibus-engine-simple` does for it: take the
//! dead key (or `Multi_key`), show the sequence so far as pre-edit, and commit what it makes. That is all this does, and nothing more of a
//! key is looked at: a sequence is at most a handful of keys held in memory until it ends, and what it makes is typed into the program.
//!
//! The table is the one the person's locale has for X11 (`/usr/share/X11/locale/<locale>/Compose`, found by `compose.dir`, with
//! `~/.XCompose` over it). A dead key followed by a letter that the table does not list is composed by Unicode (`dead_acute` `e` is `e` plus
//! U+0301 in its composed form `é`), and when that makes nothing the accent itself and the letter are typed, as GTK does.
//!
//! The engine does not do `Ctrl+Shift+U` (Unicode by hex) or other input methods' work.

use crate::keysyms::NAMES;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

pub const KEY_MULTI: u32 = 0xff20;
pub const KEY_ESCAPE: u32 = 0xff1b;
pub const KEY_BACKSPACE: u32 = 0xff08;

/// The keysym `name` is (`apostrophe`, `dead_acute`, `Multi_key`, `U00e9`…).
pub fn keysym_named(name: &str) -> Option<u32> {
    if let Ok(i) = NAMES.binary_search_by(|(n, _)| (*n).cmp(name)) {
        return Some(NAMES[i].1);
    }
    let hex = name.strip_prefix('U').filter(|h| (4..=6).contains(&h.len()))?;
    let cp = u32::from_str_radix(hex, 16).ok()?;
    char::from_u32(cp)?;
    // Latin-1 keysyms are the code points themselves; the rest are Unicode keysyms.
    Some(if (0x20..0x100).contains(&cp) { cp } else { 0x0100_0000 + cp })
}

/// A dead key: `dead_grave` (0xfe50) to `dead_stroke`'s neighbours (0xfe8f).
pub fn is_dead(keyval: u32) -> bool {
    (0xfe50..=0xfe8f).contains(&keyval)
}

/// The combining mark of a dead key, and the spacing character typed when nothing composes with it.
fn dead_marks(keyval: u32) -> Option<(char, char)> {
    Some(match keyval {
        0xfe50 => ('\u{300}', '`'),
        0xfe51 => ('\u{301}', '´'),
        0xfe52 => ('\u{302}', '^'),
        0xfe53 => ('\u{303}', '~'),
        0xfe54 => ('\u{304}', '¯'),
        0xfe55 => ('\u{306}', '˘'),
        0xfe56 => ('\u{307}', '˙'),
        0xfe57 => ('\u{308}', '¨'),
        0xfe58 => ('\u{30a}', '˚'),
        0xfe59 => ('\u{30b}', '˝'),
        0xfe5a => ('\u{30c}', 'ˇ'),
        0xfe5b => ('\u{327}', '¸'),
        0xfe5c => ('\u{328}', '˛'),
        0xfe5d => ('\u{345}', 'ͅ'),
        0xfe5e => ('\u{3099}', '゛'),
        0xfe5f => ('\u{309a}', '゜'),
        0xfe60 => ('\u{323}', '.'),
        0xfe61 => ('\u{309}', '˒'),
        0xfe62 => ('\u{31b}', '\''),
        _ => return None,
    })
}

/// The character a key types, when it types one: Latin-1 and Unicode keysyms as they are, the legacy keysyms of other scripts (Greek, Cyrillic,
/// Arabic, Hebrew, Thai…) by the table of GDK; never a control character.
pub fn char_of(keyval: u32) -> Option<char> {
    let c = match keyval {
        0x20..=0x7e | 0xa0..=0xff => char::from_u32(keyval),
        0x0100_0100..=0x0110_ffff => char::from_u32(keyval - 0x0100_0000),
        _ => {
            let k = u16::try_from(keyval).ok()?;
            let i = crate::keyuni::TABLE.binary_search_by_key(&k, |e| e.0).ok()?;
            char::from_u32(u32::from(crate::keyuni::TABLE[i].1))
        }
    }?;
    (!c.is_control()).then_some(c)
}

/// What a key looks like in the pre-edit of a sequence.
fn shown(keyval: u32) -> String {
    if keyval == KEY_MULTI {
        return "·".to_string();
    }
    if let Some((_, spacing)) = dead_marks(keyval) {
        return spacing.to_string();
    }
    char_of(keyval).map(String::from).unwrap_or_default()
}

fn unquote(s: &str) -> Option<String> {
    let s = s.trim();
    let mut chars = s.strip_prefix('"')?.chars().peekable();
    let mut out = String::new();
    loop {
        match chars.next()? {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                c @ ('"' | '\\') => out.push(c),
                'n' => out.push('\n'),
                'x' | 'X' => {
                    let mut v = 0u32;
                    while let Some(&d) = chars.peek() {
                        let Some(x) = d.to_digit(16) else { break };
                        v = v * 16 + x;
                        chars.next();
                    }
                    out.push(char::from_u32(v)?);
                }
                d @ '0'..='7' => {
                    let mut v = d.to_digit(8)?;
                    for _ in 0..2 {
                        let Some(&n) = chars.peek() else { break };
                        let Some(x) = n.to_digit(8) else { break };
                        v = v * 8 + x;
                        chars.next();
                    }
                    out.push(char::from_u32(v)?);
                }
                _ => return None,
            },
            c => out.push(c),
        }
    }
}

/// The sequences of a Compose table.
#[derive(Debug, Default, Clone)]
pub struct Table {
    seqs: HashMap<Vec<u32>, String>,
    prefixes: HashSet<Vec<u32>>,
}

/// What a table says about a sequence of keys.
#[derive(Debug, PartialEq, Eq)]
pub enum Look<'a> {
    /// A sequence that makes this text (and no longer sequence begins with it).
    Done(&'a str),
    /// The start of longer sequences (and maybe itself a sequence).
    More,
    No,
}

impl Table {
    pub fn is_empty(&self) -> bool {
        self.seqs.is_empty()
    }

    pub fn len(&self) -> usize {
        self.seqs.len()
    }

    /// Adds the lines of Compose file text (`<Multi_key> <apostrophe> <a> : "á" aacute # …`). Lines that name a keysym that is not known,
    /// or have no quoted text, are left out. `include` lines are `read` through `include` (None: not followed).
    pub fn add_text(&mut self, text: &str, include: &mut dyn FnMut(&str) -> Option<String>, depth: u32) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("include") {
                if depth < 3
                    && let Some(path) = unquote(rest)
                    && let Some(t) = include(&path)
                {
                    self.add_text(&t, include, depth + 1);
                }
                continue;
            }
            let Some((keys, result)) = line.split_once(':') else { continue };
            let mut seq = Vec::new();
            let mut ok = true;
            for part in keys.split_whitespace() {
                // `<name>`; modifiers (`Shift`, `~Ctrl`) are not supported: such a line is skipped.
                match part.strip_prefix('<').and_then(|p| p.strip_suffix('>')).and_then(keysym_named) {
                    Some(k) => seq.push(k),
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok || seq.is_empty() {
                continue;
            }
            let Some(text) = unquote(result) else { continue };
            for n in 1..seq.len() {
                self.prefixes.insert(seq[..n].to_vec());
            }
            self.seqs.insert(seq, text);
        }
    }

    pub fn look(&self, seq: &[u32]) -> Look<'_> {
        let more = self.prefixes.contains(seq);
        match (self.seqs.get(seq), more) {
            (Some(t), false) => Look::Done(t),
            (_, true) => Look::More,
            (None, false) => Look::No,
        }
    }

    /// The table of this person: their locale's Compose file for X11, then `~/.XCompose`.
    pub fn load(env: &dyn Fn(&str) -> Option<String>) -> Table {
        let mut t = Table::default();
        let home = env("HOME").map(PathBuf::from);
        let locale = locale_of(env);
        let system = system_compose_file(&locale);
        let mut read = |p: &str| -> Option<String> {
            let p = p
                .replace("%L", system.as_deref().and_then(Path::to_str).unwrap_or(""))
                .replace("%H", home.as_deref().and_then(Path::to_str).unwrap_or(""))
                .replace("%S", "/usr/share/X11/locale");
            std::fs::read_to_string(p).ok()
        };
        if let Some(f) = &system
            && let Some(text) = read(f.to_str().unwrap_or(""))
        {
            t.add_text(&text, &mut read, 0);
        }
        if let Some(h) = &home
            && let Some(text) = read(&h.join(".XCompose").to_string_lossy())
        {
            t.add_text(&text, &mut read, 0);
        }
        t
    }
}

/// The locale as the C library reads it: `LC_ALL`, `LC_CTYPE`, `LANG`.
pub fn locale_of(env: &dyn Fn(&str) -> Option<String>) -> String {
    ["LC_ALL", "LC_CTYPE", "LANG"].iter().filter_map(|k| env(k)).find(|v| !v.is_empty()).unwrap_or_else(|| "C".to_string())
}

/// The Compose file of a locale: `compose.dir` says which (`en_US.UTF-8/Compose: en_US.UTF-8`), and any other UTF-8 or unknown locale
/// has the English one.
pub fn system_compose_file(locale: &str) -> Option<PathBuf> {
    let dir = Path::new("/usr/share/X11/locale");
    let norm = |s: &str| s.to_ascii_lowercase().replace("utf8", "utf-8");
    let want = norm(locale.split('@').next().unwrap_or(locale));
    // The C locale's table holds Latin-1 only (no œ, no €, no Greek): what is typed here is UTF-8, so it gets the English one.
    let plain_c = matches!(want.as_str(), "" | "c" | "posix");
    if !plain_c && let Ok(list) = std::fs::read_to_string(dir.join("compose.dir")) {
        for line in list.lines() {
            if line.starts_with('#') {
                continue;
            }
            if let Some((file, name)) = line.split_once(':')
                && norm(name.trim()) == want
            {
                let p = dir.join(file.trim());
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    let fallback = dir.join("en_US.UTF-8/Compose");
    fallback.is_file().then_some(fallback)
}

/// What a key did to a sequence.
#[derive(Debug, PartialEq, Eq)]
pub enum Feed {
    /// Not part of a sequence: the engine goes on with the key as it does for any other.
    Pass,
    /// The key was taken. `pre` is the sequence so far (`None` when there is none left), `commit` what it made.
    Taken { pre: Option<String>, commit: Option<String> },
    /// The sequence ended without taking the key: `commit` is typed, and the engine goes on with the key.
    Ended { commit: Option<String> },
}

/// One sequence in the making.
#[derive(Debug, Default, Clone)]
pub struct Composer {
    seq: Vec<u32>,
}

fn is_modifier(keyval: u32) -> bool {
    matches!(keyval, 0xffe1..=0xffee | 0xff7f | 0xfe01..=0xfe13)
}

/// Modifiers that make a key a shortcut, not a letter: Control, Alt, Super, Hyper, Meta.
const SHORTCUT: u32 = (1 << 2) | (1 << 3) | (1 << 26) | (1 << 27) | (1 << 28);

impl Composer {
    pub fn active(&self) -> bool {
        !self.seq.is_empty()
    }

    pub fn cancel(&mut self) {
        self.seq.clear();
    }

    fn pre(&self) -> Option<String> {
        (!self.seq.is_empty()).then(|| self.seq.iter().map(|k| shown(*k)).collect())
    }

    /// A key press (`state` has its modifiers).
    pub fn feed(&mut self, table: &Table, keyval: u32, state: u32) -> Feed {
        if self.seq.is_empty() {
            if (is_dead(keyval) || keyval == KEY_MULTI) && state & SHORTCUT == 0 {
                self.seq.push(keyval);
                return Feed::Taken { pre: self.pre(), commit: None };
            }
            return Feed::Pass;
        }
        if is_modifier(keyval) {
            return Feed::Pass;
        }
        if state & SHORTCUT != 0 {
            self.seq.clear();
            return Feed::Ended { commit: None };
        }
        match keyval {
            KEY_ESCAPE => {
                self.seq.clear();
                return Feed::Taken { pre: None, commit: None };
            }
            KEY_BACKSPACE => {
                self.seq.pop();
                return Feed::Taken { pre: self.pre(), commit: None };
            }
            _ => {}
        }
        self.seq.push(keyval);
        match table.look(&self.seq) {
            Look::Done(text) => {
                let text = text.to_string();
                self.seq.clear();
                return Feed::Taken { pre: None, commit: Some(text) };
            }
            Look::More => return Feed::Taken { pre: self.pre(), commit: None },
            Look::No => {}
        }
        // The table has nothing: a dead key is composed by Unicode with the letter that follows.
        let first = self.seq[0];
        if self.seq.len() == 2
            && let Some((mark, spacing)) = dead_marks(first)
        {
            self.seq.clear();
            return match char_of(keyval) {
                Some(c) => {
                    let composed: String = [c, mark].iter().collect::<String>().nfc().collect();
                    if composed.chars().count() == 1 {
                        Feed::Taken { pre: None, commit: Some(composed) }
                    } else if c == ' ' {
                        Feed::Taken { pre: None, commit: Some(spacing.to_string()) }
                    } else {
                        // Nothing composes: the accent and the letter, each as it is.
                        Feed::Taken { pre: None, commit: Some(format!("{spacing}{c}")) }
                    }
                }
                // Another dead key: the first one's accent, and the second begins a sequence.
                None if is_dead(keyval) || keyval == KEY_MULTI => {
                    self.seq.push(keyval);
                    Feed::Taken { pre: self.pre(), commit: Some(spacing.to_string()) }
                }
                None => Feed::Ended { commit: Some(spacing.to_string()) },
            };
        }
        // A Compose sequence that is not in the table is dropped, as GTK does.
        self.seq.clear();
        Feed::Taken { pre: None, commit: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        let mut t = Table::default();
        t.add_text(
            "# a table\n\
             <Multi_key> <apostrophe> <a>\t: \"á\" aacute # LATIN SMALL LETTER A WITH ACUTE\n\
             <Multi_key> <s> <s>\t\t: \"ß\" ssharp\n\
             <Multi_key> <o> <e>\t\t: \"œ\" oe\n\
             <Multi_key> <less> <3>\t\t: \"♥\" U2665\n\
             <dead_acute> <space>\t\t: \"'\" apostrophe\n\
             <dead_acute> <dead_acute>\t: \"´\" acute\n\
             <dead_circumflex> <U0041> : \"Â\"\n\
             <Multi_key> <Shift_L> <x> : \"no\"\n\
             <Multi_key> <nosuchkey> <x> : \"no\"\n\
             <Multi_key> <q> <q> : bad\n\
             include \"%L\"\n",
            &mut |_| None,
            0,
        );
        t
    }

    #[test]
    fn keysyms_by_name() {
        assert_eq!(keysym_named("apostrophe"), Some(0x27));
        assert_eq!(keysym_named("a"), Some(0x61));
        assert_eq!(keysym_named("dead_acute"), Some(0xfe51));
        assert_eq!(keysym_named("Multi_key"), Some(0xff20));
        assert_eq!(keysym_named("eacute"), Some(0xe9));
        assert_eq!(keysym_named("U2665"), Some(0x0100_2665));
        assert_eq!(keysym_named("U00e9"), Some(0xe9));
        assert_eq!(keysym_named("U0105"), Some(0x0100_0105));
        assert_eq!(keysym_named("nosuchkey"), None);
        assert_eq!(keysym_named("Uzzzz"), None);
    }

    #[test]
    fn the_file_is_read_as_x_reads_it() {
        let t = table();
        assert_eq!(t.len(), 7);
        assert_eq!(t.look(&[KEY_MULTI, 0x27, 0x61]), Look::Done("á"));
        assert_eq!(t.look(&[KEY_MULTI, 0x27]), Look::More);
        assert_eq!(t.look(&[KEY_MULTI, 0x71]), Look::No);
        assert_eq!(unquote(r#""\"" apostrophe"#).as_deref(), Some("\""));
        assert_eq!(unquote(r#""\101\x42" x"#).as_deref(), Some("AB"));
        assert_eq!(unquote("nothing"), None);
        // `include` is followed through the reader.
        let mut u = Table::default();
        u.add_text("include \"%L\"\n", &mut |p| (p == "%L").then(|| "<Multi_key> <a> <b> : \"c\"\n".to_string()), 0);
        assert_eq!(u.look(&[KEY_MULTI, 0x61, 0x62]), Look::Done("c"));
    }

    #[test]
    fn a_dead_key_then_a_letter() {
        let t = table();
        let mut c = Composer::default();
        assert_eq!(c.feed(&t, 0xfe51, 0), Feed::Taken { pre: Some("´".into()), commit: None });
        assert!(c.active());
        assert_eq!(c.feed(&t, 'e' as u32, 0), Feed::Taken { pre: None, commit: Some("é".into()) });
        assert!(!c.active());
        // Shift makes it a capital.
        c.feed(&t, 0xfe51, 0);
        assert_eq!(c.feed(&t, 'E' as u32, 1), Feed::Taken { pre: None, commit: Some("É".into()) });
        // From the table (and not Unicode).
        c.feed(&t, 0xfe52, 0);
        assert_eq!(c.feed(&t, 'A' as u32, 1), Feed::Taken { pre: None, commit: Some("Â".into()) });
        // Space: the accent itself, as the table says.
        c.feed(&t, 0xfe51, 0);
        assert_eq!(c.feed(&t, ' ' as u32, 0), Feed::Taken { pre: None, commit: Some("'".into()) });
        // Nothing composes: the accent and the letter.
        c.feed(&t, 0xfe51, 0);
        assert_eq!(c.feed(&t, 'x' as u32, 0), Feed::Taken { pre: None, commit: Some("´x".into()) });
        // Twice the same: the accent (from the table).
        c.feed(&t, 0xfe51, 0);
        assert_eq!(c.feed(&t, 0xfe51, 0), Feed::Taken { pre: None, commit: Some("´".into()) });
        // Other dead keys by Unicode: grave, tilde, diaeresis, cedilla, caron.
        for (dead, base, want) in [(0xfe50, 'a', "à"), (0xfe53, 'n', "ñ"), (0xfe57, 'u', "ü"), (0xfe5b, 'c', "ç"), (0xfe5a, 's', "š")]
        {
            c.feed(&t, dead, 0);
            assert_eq!(c.feed(&t, base as u32, 0), Feed::Taken { pre: None, commit: Some(want.into()) }, "{want}");
        }
    }

    #[test]
    fn the_character_a_key_types() {
        assert_eq!(char_of('a' as u32), Some('a'));
        assert_eq!(char_of(0xe9), Some('é'));
        assert_eq!(char_of(0x0100_20ac), Some('€'));
        // Greek, Cyrillic and Hebrew layouts send legacy keysyms.
        assert_eq!(char_of(0x7e1), Some('α'));
        assert_eq!(char_of(0x6c1), Some('а'));
        assert_eq!(char_of(0xce0), Some('א'));
        // Not letters: controls, arrows, dead keys, modifiers.
        for k in [0xff08u32, 0xff0d, 0xff09, 0xff51, 0xfe51, 0xffe1, 0x0] {
            assert_eq!(char_of(k), None, "{k:#x}");
        }
    }

    #[test]
    fn a_dead_key_before_a_greek_letter() {
        let t = Table::default();
        let mut c = Composer::default();
        c.feed(&t, 0xfe51, 0);
        assert_eq!(c.feed(&t, 0x7e1, 0), Feed::Taken { pre: None, commit: Some("ά".into()) });
    }

    #[test]
    fn a_compose_sequence() {
        let t = table();
        let mut c = Composer::default();
        assert_eq!(c.feed(&t, KEY_MULTI, 0), Feed::Taken { pre: Some("·".into()), commit: None });
        assert_eq!(c.feed(&t, 0x27, 0), Feed::Taken { pre: Some("·'".into()), commit: None });
        assert_eq!(c.feed(&t, 'a' as u32, 0), Feed::Taken { pre: None, commit: Some("á".into()) });
        c.feed(&t, KEY_MULTI, 0);
        c.feed(&t, 's' as u32, 0);
        assert_eq!(c.feed(&t, 's' as u32, 0), Feed::Taken { pre: None, commit: Some("ß".into()) });
        // A sequence the table does not have is dropped.
        c.feed(&t, KEY_MULTI, 0);
        c.feed(&t, 'z' as u32, 0);
        assert!(!c.active());
        // Escape cancels, BackSpace takes one back.
        c.feed(&t, KEY_MULTI, 0);
        assert_eq!(c.feed(&t, KEY_ESCAPE, 0), Feed::Taken { pre: None, commit: None });
        c.feed(&t, KEY_MULTI, 0);
        c.feed(&t, 0x27, 0);
        assert_eq!(c.feed(&t, KEY_BACKSPACE, 0), Feed::Taken { pre: Some("·".into()), commit: None });
    }

    #[test]
    fn other_keys_are_not_for_it() {
        let t = table();
        let mut c = Composer::default();
        for k in ['a' as u32, 0xff0d, 0xff09, 0xff51, 0xffe1] {
            assert_eq!(c.feed(&t, k, 0), Feed::Pass);
        }
        assert!(!c.active());
        // Ctrl+dead key is a shortcut.
        assert_eq!(c.feed(&t, 0xfe51, 4), Feed::Pass);
        // A modifier in the middle of a sequence goes through and the sequence stays.
        c.feed(&t, 0xfe51, 0);
        assert_eq!(c.feed(&t, 0xffe1, 0), Feed::Pass);
        assert!(c.active());
        // A shortcut ends it.
        assert_eq!(c.feed(&t, 'e' as u32, 4), Feed::Ended { commit: None });
        assert!(!c.active());
        // A key that is no letter ends a dead key, typing its accent.
        c.feed(&t, 0xfe51, 0);
        assert_eq!(c.feed(&t, 0xff0d, 0), Feed::Ended { commit: Some("´".into()) });
        assert!(!c.active());
    }

    #[test]
    fn the_locale_picks_the_file() {
        let env = |k: &str| match k {
            "LANG" => Some("de_DE.utf8".to_string()),
            _ => None,
        };
        assert_eq!(locale_of(&env), "de_DE.utf8");
        assert_eq!(locale_of(&|_| None), "C");
        // Whatever the machine has, a file is found for a UTF-8 locale when X11's locale data is installed.
        if Path::new("/usr/share/X11/locale/compose.dir").exists() {
            assert!(system_compose_file("en_US.UTF-8").is_some());
            assert!(system_compose_file("xx_XX.UTF-8").is_some());
            // No locale, or the C locale, is not the Latin-1 table of X11 but the English UTF-8 one.
            assert_eq!(system_compose_file("C"), system_compose_file("en_US.UTF-8"));
            assert_eq!(system_compose_file("POSIX"), system_compose_file("en_US.UTF-8"));
        }
    }

    #[test]
    fn the_real_table_of_this_machine_has_the_usual_sequences() {
        let t = Table::load(&|k| (k == "LANG").then(|| "en_US.UTF-8".to_string()));
        if t.is_empty() {
            return; // no X11 locale data here
        }
        let mut c = Composer::default();
        c.feed(&t, KEY_MULTI, 0);
        c.feed(&t, 0x27, 0);
        assert_eq!(c.feed(&t, 'a' as u32, 0), Feed::Taken { pre: None, commit: Some("á".into()) });
        c.feed(&t, KEY_MULTI, 0);
        c.feed(&t, 'o' as u32, 0);
        assert_eq!(c.feed(&t, 'e' as u32, 0), Feed::Taken { pre: None, commit: Some("œ".into()) });
    }
}
