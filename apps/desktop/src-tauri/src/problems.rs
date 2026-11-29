//! What is wrong, in plain words, once each (docs/desktop-ui.md `problems`, and the tray's line).
//!
//! The systems tell their facts (a hotkey another program holds, an elevated program, the secure desktop, a program that hangs…): they are
//! kept here under a key, so that the same thing is told once however often it is found, and put in words when the state is made. The
//! words come from [`crate::words`], in the person's language.

use crate::words::{fill, t};
use serde::Serialize;
use std::sync::Mutex;

/// A thing that is wrong, as the pages get it: the `kind` (the pages say each kind in their own words, in their language), `name` (the key or
/// the program it is about, where there is one) and `text`, the tray's sentence in the person's language, for a kind the pages do not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub text: String,
}

/// What a system found, before it is put in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// Another program holds the key (its name as the person knows it: Tab, →, Esc, Ctrl+Space).
    HotkeyTaken { key: String },
    /// The program in front runs with more rights than Grayling (Windows).
    Elevated { exe: String },
    /// The lock screen, the permission prompt (Windows' secure desktop): by design nothing is read there.
    SecureDesktop,
    /// UI Automation could not start.
    AccessibilityUnavailable,
    /// A program does not answer.
    Hung { exe: String },
    /// The grey words cannot be drawn.
    Overlay,
    /// The loop fell over too often and was given up.
    LoopGaveUp,
    /// The start at sign-in could not be set.
    Autostart,
}

impl Fact {
    /// What makes two facts the same one.
    fn key(&self) -> String {
        match self {
            Fact::HotkeyTaken { key } => format!("hotkey:{key}"),
            Fact::Elevated { exe } => format!("elevated:{}", exe.to_ascii_lowercase()),
            Fact::SecureDesktop => "secure-desktop".into(),
            Fact::AccessibilityUnavailable => "accessibility".into(),
            Fact::Hung { exe } => format!("hung:{}", exe.to_ascii_lowercase()),
            Fact::Overlay => "overlay".into(),
            Fact::LoopGaveUp => "loop".into(),
            Fact::Autostart => "autostart".into(),
        }
    }

    /// The kind the pages get.
    pub fn kind(&self) -> &'static str {
        match self {
            Fact::HotkeyTaken { .. } => "hotkey",
            Fact::Elevated { .. } => "elevated",
            Fact::SecureDesktop => "secure-desktop",
            Fact::AccessibilityUnavailable => "accessibility",
            Fact::Hung { .. } => "hung",
            Fact::Overlay => "overlay",
            Fact::LoopGaveUp => "loop",
            Fact::Autostart => "autostart",
        }
    }

    /// Whether the person can do something about it (the tray's line shows only these).
    pub fn actionable(&self) -> bool {
        !matches!(self, Fact::SecureDesktop | Fact::Hung { .. })
    }

    /// The key or program it is about.
    pub fn name(&self) -> Option<&str> {
        match self {
            Fact::HotkeyTaken { key } => Some(key),
            Fact::Elevated { exe } | Fact::Hung { exe } => Some(exe),
            _ => None,
        }
    }

    pub fn text(&self, lang: &str) -> String {
        match self {
            Fact::HotkeyTaken { key } => fill(
                &t(
                    lang,
                    "Another program is using the {name} key, so Grayling cannot take suggestions with it. Close that program, or choose another key in Settings.",
                ),
                key,
                0,
            ),
            Fact::Elevated { exe } => fill(
                &t(
                    lang,
                    "{name} runs as administrator, so Windows does not let Grayling read it. Leave it out, or run Grayling as administrator too.",
                ),
                exe,
                0,
            ),
            Fact::SecureDesktop => t(lang, "Grayling cannot read the sign-in, permission and lock screens. That is on purpose."),
            Fact::AccessibilityUnavailable => t(
                lang,
                "Windows' accessibility service did not start, so Grayling cannot read text boxes. Restarting the computer usually fixes it.",
            ),
            Fact::Hung { exe } => fill(&t(lang, "{name} is not answering, so Grayling waits for it."), exe, 0),
            Fact::Overlay => t(lang, "Grayling cannot draw its grey words on this computer."),
            Fact::LoopGaveUp => t(lang, "Suggestions stopped and could not start again. Quit Grayling and open it again."),
            Fact::Autostart => t(lang, "Grayling could not be set up to start at sign-in."),
        }
    }
}

/// The facts found so far, each once.
#[derive(Debug, Default)]
pub struct Problems {
    list: Mutex<Vec<(String, Fact)>>,
}

impl Problems {
    pub fn new() -> Problems {
        Problems::default()
    }

    /// Takes a fact in. Returns true when it is new (the state changes).
    pub fn report(&self, f: Fact) -> bool {
        let mut l = self.list.lock().unwrap_or_else(|e| e.into_inner());
        let k = f.key();
        if l.iter().any(|(x, _)| *x == k) {
            return false;
        }
        // A list that cannot grow without end: programs that hang or run elevated are found one by one.
        if l.len() >= 20 {
            l.remove(0);
        }
        l.push((k, f));
        true
    }

    /// Takes away what was said of a kind (the hotkey works now, the loop was started again…). True when something went.
    pub fn clear_kind(&self, kind: &str) -> bool {
        let mut l = self.list.lock().unwrap_or_else(|e| e.into_inner());
        let n = l.len();
        l.retain(|(_, f)| f.kind() != kind);
        l.len() != n
    }

    pub fn facts(&self) -> Vec<Fact> {
        self.list.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(_, f)| f.clone()).collect()
    }
}

/// The names of the keys, as the person sees them.
pub fn key_name(k: grayling_app::Key) -> &'static str {
    match k {
        grayling_app::Key::Tab => "Tab",
        grayling_app::Key::Right => "→",
        grayling_app::Key::Escape => "Esc",
        grayling_app::Key::CtrlSpace => "Ctrl+Space",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_thing_is_told_once() {
        let p = Problems::new();
        assert!(p.report(Fact::HotkeyTaken { key: "Tab".into() }));
        assert!(!p.report(Fact::HotkeyTaken { key: "Tab".into() }));
        assert!(p.report(Fact::HotkeyTaken { key: "Esc".into() }));
        assert!(p.report(Fact::Elevated { exe: "Taskmgr".into() }));
        assert!(!p.report(Fact::Elevated { exe: "taskmgr".into() }));
        assert_eq!(p.facts().len(), 3);
        assert!(p.clear_kind("hotkey"));
        assert!(!p.clear_kind("hotkey"));
        assert_eq!(p.facts().len(), 1);
    }

    #[test]
    fn the_words_are_plain_and_in_the_language() {
        let f = Fact::HotkeyTaken { key: "Tab".into() };
        assert!(f.text("").contains("Tab key"));
        assert!(f.text("de").contains("Taste Tab"));
        assert!(Fact::Elevated { exe: "Taskmgr".into() }.text("").starts_with("Taskmgr runs as administrator"));
        assert_eq!(f.name(), Some("Tab"));
        assert_eq!(Fact::Overlay.name(), None);
        assert!(!Fact::SecureDesktop.actionable());
        assert!(Fact::Overlay.actionable());
    }
}
