//! What the box says about itself (`ContentType`, `FocusInId`'s client name) and what Grayling does about it.
//!
//! * Purposes **password, PIN and terminal** leave the box alone (`secure`), and so does the hint **private** ("no history, no learning, sensitive": what GNOME Shell
//!   makes of a text-input's hidden-text and sensitive-data hints, which is all that Qt 6 sends for a password box on Wayland, with the purpose left at normal; Firefox
//!   sets it in private windows). Seen with Qt 6 on Fedora 43: before this the engine suggested in a Qt password box.
//! * The same hint keeps what is typed out of the bag: the window's title says "Private window", which is what the policy of `grayling-app` reads.
//! * The program is told by the client's name: GTK says `gtk3-im:<program>` or `gtk4-im:<program>`, GNOME Shell `gnome-shell`; others
//!   say nothing a person can use, and the program is unknown (the policy still works: it then goes by the box alone).

use grayling_app::system::App;

pub const PURPOSE_PASSWORD: u32 = 8;
pub const PURPOSE_PIN: u32 = 9;
pub const PURPOSE_TERMINAL: u32 = 10;
pub const HINT_PRIVATE: u32 = 1 << 11;

pub const CAP_PREEDIT_TEXT: u32 = 1 << 0;
pub const CAP_AUXILIARY_TEXT: u32 = 1 << 1;
pub const CAP_SURROUNDING_TEXT: u32 = 1 << 5;

/// The window title that makes the policy treat a box as private.
pub const PRIVATE_TITLE: &str = "Private window";

/// What a box says it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Content {
    pub purpose: u32,
    pub hints: u32,
}

impl Content {
    /// Grayling never reads or draws in it.
    pub fn secure(self) -> bool {
        matches!(self.purpose, PURPOSE_PASSWORD | PURPOSE_PIN | PURPOSE_TERMINAL) || self.private()
    }

    /// What is typed in it is not kept.
    pub fn private(self) -> bool {
        self.hints & HINT_PRIVATE != 0
    }
}

/// The program a client name stands for: `gtk3-im:firefox` is `firefox`; names with no program in them are no program.
pub fn app_of(client: &str) -> App {
    let client = client.trim();
    let exe = match client.split_once(':') {
        // "gtk-im:firefox", "gtk3-im:firefox", "gtk4-im:(1234)": a program name, unless GTK had none and wrote its process id.
        Some((kind, name)) if kind.ends_with("-im") => {
            let name = name.trim();
            if name.is_empty() || name.starts_with('(') || name == "<unknown>" { None } else { Some(name.to_string()) }
        }
        Some(_) => None,
        None => match client {
            "gnome-shell" => Some("gnome-shell".to_string()),
            _ => None,
        },
    };
    match exe {
        Some(e) => App { exe: Some(e.clone()), name: e, ..App::default() },
        None => App::default(),
    }
}

/// WebKitGTK programs: GTK's input module, but a web view inside, whose composition is not known to end cleanly (not measured: `preedit_is_clean` says no to what is not measured).
const WEBKIT_PROGRAMS: &[&str] =
    &["epiphany", "gnome-web", "evolution", "geary", "yelp", "liferea", "devhelp", "gnome-software", "notes", "midori", "falkon"];

/// Whether the pre-edit is a safe way to show a suggestion in the program a client name stands for: it must never become text by itself when the focus leaves, a click or a shortcut comes
/// (`tools/e2e/ibus-apps.sh`, docs/notes-linux.md "The grey word must never become text"). Measured clean: GTK 3 and 4 through IBus's GTK module (`gtk3-im:`, `gtk4-im:`) in every program
/// that was run (GTK entries, Mousepad, gedit, LibreOffice's GTK plugin) and Firefox; **not** clean: Qt's IBus plugin (`QIBusInputContext`: the pre-edit is committed on a focus change or a click),
/// Chromium and Electron (they tell no text, and Chrome commits it), GNOME Shell (no style: it reads as the person's text), XIM, and what is not known (no name, another name: the popup).
pub fn preedit_is_clean(client: &str, blind: bool) -> bool {
    if blind {
        return false;
    }
    let client = client.trim();
    let Some((kind, name)) = client.split_once(':') else { return false };
    if !matches!(kind, "gtk-im" | "gtk2-im" | "gtk3-im" | "gtk4-im") {
        return false;
    }
    let name = name.trim().to_ascii_lowercase();
    !WEBKIT_PROGRAMS.contains(&name.as_str())
}

/// Whether a word typed wrong can be put right in the program: LibreOffice's way of deleting around the caret (`DeleteSurroundingText`) deletes one
/// character too many (measured, docs/notes-linux.md), so there no fix is offered: no auxiliary text, Tab passes, suggestions stay.
pub fn fixes_allowed(client: &str) -> bool {
    let exe = app_of(client).exe.unwrap_or_default().to_ascii_lowercase();
    !(exe.starts_with("soffice") || exe.starts_with("libreoffice") || exe.starts_with("oosplash"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_policy() {
        for purpose in [PURPOSE_PASSWORD, PURPOSE_PIN, PURPOSE_TERMINAL] {
            assert!(Content { purpose, hints: 0 }.secure());
        }
        for purpose in [0, 1, 2, 3, 4, 5, 6, 7, 11, 99] {
            assert!(!Content { purpose, hints: 0 }.secure(), "{purpose}");
        }
        assert!(Content { purpose: 0, hints: HINT_PRIVATE | 1 }.private());
        assert!(Content { purpose: 0, hints: HINT_PRIVATE }.secure(), "a hidden-text box that says only `private` (Qt 6 on Wayland)");
        assert!(!Content { purpose: 0, hints: 0x7ff }.secure());
        assert!(!Content { purpose: 0, hints: 0x7ff }.private());
        assert!(!Content { purpose: 8, hints: 0 }.private());
    }

    #[test]
    fn the_pre_edit_is_only_for_what_was_measured_clean() {
        for yes in ["gtk3-im:firefox", "gtk4-im:gedit", "gtk3-im:mousepad", "gtk3-im:soffice", "gtk4-im:(1234)", "gtk-im:thunderbird"] {
            assert!(preedit_is_clean(yes, false), "{yes}");
            assert!(!preedit_is_clean(yes, true), "{yes}: a box that tells no text is not");
        }
        for no in ["", "gnome-shell", "QIBusInputContext", "xim", "fake", "gtk3-im:epiphany", "gtk3-im:Evolution", "ibus", "something-im:x"]
        {
            assert!(!preedit_is_clean(no, false), "{no:?}");
        }
    }

    #[test]
    fn libreoffice_is_known_by_its_name() {
        for no in ["gtk3-im:soffice", "gtk3-im:soffice.bin", "gtk3-im:libreoffice-writer", "gtk4-im:oosplash"] {
            assert!(!fixes_allowed(no), "{no}");
        }
        for yes in ["gtk3-im:gedit", "gtk3-im:firefox", "gnome-shell", "", "gtk3-im:google-chrome"] {
            assert!(fixes_allowed(yes), "{yes}");
        }
    }

    #[test]
    fn the_program_from_the_client_name() {
        assert_eq!(app_of("gtk3-im:firefox").exe.as_deref(), Some("firefox"));
        assert_eq!(app_of("gtk4-im:org.gnome.TextEditor").exe.as_deref(), Some("org.gnome.TextEditor"));
        assert_eq!(app_of("gtk-im:gedit").name, "gedit");
        assert_eq!(app_of("gnome-shell").exe.as_deref(), Some("gnome-shell"));
        for none in ["", "xim", "fake", "gtk3-im:", "gtk3-im:(4242)", "gtk3-im:<unknown>", "QIBusInputContext", "x:y"] {
            assert_eq!(app_of(none), App::default(), "{none:?}");
        }
    }
}
