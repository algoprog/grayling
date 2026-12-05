//! The shortcut of "Improve the last sentence" (docs/desktop.md, "Whole sentences"): a key with modifiers that the app holds while it could
//! be used, as the setting `improve_shortcut` says ("" is [`Chord::default_for`] this system).
//!
//! Written as `ctrl+shift+meta+g`: modifiers in the order `ctrl`, `alt`, `shift`, `meta` (the Command key on a Mac, the Windows key, the
//! Super key), then one key: a letter, a digit, `f1`–`f12` or `space`. Reading accepts the other names too (`control`, `option`, `cmd`,
//! `command`, `super`, `win`).
//!
//! A chord is refused when it would take a key that people type with, or that a program is certain to want:
//! * it has neither Ctrl nor the meta key (Alt or Shift alone, with a letter, types a character on many layouts);
//! * it is Ctrl and Alt without the meta key (what Windows and Linux layouts with an AltGr key send for AltGr, so it types letters there).

use std::fmt;

/// A key with modifiers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Command key on a Mac, the Windows key, the Super key.
    pub meta: bool,
    /// `a`–`z`, `0`–`9`, `f1`–`f12` or `space`.
    pub key: String,
}

/// Which system the default is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Linux,
}

impl Os {
    /// The system this was built for.
    pub fn this() -> Os {
        if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        }
    }
}

fn key_ok(k: &str) -> bool {
    match k {
        "space" => true,
        _ if k.len() == 1 => k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()),
        _ => k.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=12).contains(&n)) && !k.starts_with("f0"),
    }
}

impl Chord {
    /// The chord a text names, checked.
    pub fn parse(s: &str) -> Result<Chord, String> {
        let mut c = Chord { ctrl: false, alt: false, shift: false, meta: false, key: String::new() };
        for part in s.split('+') {
            let p = part.trim().to_lowercase();
            match p.as_str() {
                "ctrl" | "control" => c.ctrl = true,
                "alt" | "option" | "opt" => c.alt = true,
                "shift" => c.shift = true,
                "meta" | "cmd" | "command" | "super" | "win" | "windows" => c.meta = true,
                "" => return Err("a key is missing".into()),
                k => {
                    if !c.key.is_empty() {
                        return Err("one key only, after the modifiers".into());
                    }
                    if !key_ok(k) {
                        return Err("the key is a letter, a digit, F1 to F12 or Space".into());
                    }
                    c.key = k.to_string();
                }
            }
        }
        if c.key.is_empty() {
            return Err("a key is missing".into());
        }
        if !c.ctrl && !c.meta {
            return Err("it needs Ctrl or the Command, Windows or Super key".into());
        }
        if c.ctrl && c.alt && !c.meta {
            return Err("Ctrl and Alt together is AltGr on many layouts and types letters".into());
        }
        Ok(c)
    }

    /// The shortcut a system has when the person chose none. It collides with no common shortcut of the system or of a program that I know of,
    /// and is never Ctrl+Alt (AltGr):
    /// * macOS: Control, Shift and Command with G (Command+Shift+G is "Go to the folder" and "Find previous", so a third modifier);
    /// * Windows: the Windows key with Shift and G (Win+G is the Game Bar; Win+Shift+G is nothing);
    /// * Linux: Super with Shift and G (nothing on GNOME or KDE).
    pub fn default_for(os: Os) -> Chord {
        match os {
            Os::Mac => Chord { ctrl: true, alt: false, shift: true, meta: true, key: "g".into() },
            Os::Windows | Os::Linux => Chord { ctrl: false, alt: false, shift: true, meta: true, key: "g".into() },
        }
    }

    /// The chord the setting says (`""`: this system's default); the default when the text is not a valid chord.
    pub fn from_setting(s: &str, os: Os) -> Chord {
        if s.trim().is_empty() { Chord::default_for(os) } else { Chord::parse(s).unwrap_or_else(|_| Chord::default_for(os)) }
    }

    /// The text that names it, as the settings file keeps it.
    pub fn name(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, n) in [(self.ctrl, "ctrl"), (self.alt, "alt"), (self.shift, "shift"), (self.meta, "meta")] {
            if on {
                write!(f, "{n}+")?;
            }
        }
        write!(f, "{}", self.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chord_reads_and_writes_in_one_form() {
        let c = Chord::parse("Command+Shift+Control+G").unwrap();
        assert_eq!(c.name(), "ctrl+shift+meta+g");
        assert_eq!(Chord::parse(&c.name()).unwrap(), c);
        assert_eq!(Chord::parse("win + shift + f9").unwrap().name(), "shift+meta+f9");
        assert_eq!(Chord::parse("ctrl+space").unwrap().key, "space");
    }

    #[test]
    fn chords_that_type_or_that_are_too_common_are_refused() {
        for bad in [
            "g",
            "shift+g",
            "alt+g",
            "alt+shift+g",
            "ctrl+alt+g",
            "ctrl+alt+shift+g",
            "ctrl+",
            "ctrl+g+h",
            "ctrl+f13",
            "ctrl+f0",
            "ctrl+ä",
            "ctrl+enter",
            "",
        ] {
            assert!(Chord::parse(bad).is_err(), "{bad:?}");
        }
        // With the meta key Ctrl+Alt is not AltGr.
        assert!(Chord::parse("ctrl+alt+meta+g").is_ok());
    }

    #[test]
    fn the_defaults_are_valid_and_never_ctrl_alt() {
        for os in [Os::Mac, Os::Windows, Os::Linux] {
            let d = Chord::default_for(os);
            assert_eq!(Chord::parse(&d.name()).unwrap(), d);
            assert!(!(d.ctrl && d.alt));
        }
        assert_eq!(Chord::from_setting("", Os::Linux), Chord::default_for(Os::Linux));
        assert_eq!(Chord::from_setting("nonsense", Os::Mac), Chord::default_for(Os::Mac));
        assert_eq!(Chord::from_setting("ctrl+shift+y", Os::Mac).name(), "ctrl+shift+y");
    }
}
