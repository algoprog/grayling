//! Which font draws the grey text. A program's text box is matched best by the font it says it uses, but web content (Electron apps such as
//! Slack, and browsers) often names a font the system does not have (a page's own web font: Slack's "Slack-Lato" is Lato), and Chromium on
//! macOS gives the size of its text and no family at all. So a few web fonts are mapped to the font they are, a few programs to the font they
//! draw their boxes with, and the app carries those fonts ([`BUNDLED`], under the SIL Open Font License). A system tries [`candidates`] in
//! turn and draws with its own interface font when none of them is there.

use crate::system::App;

/// The fonts the app carries, by family, with their files: `apps/desktop/src-tauri/fonts`, in the macOS and Windows apps' resources under
/// `fonts/`.
pub const BUNDLED: &[(&str, &[&str])] = &[("Lato", &["Lato-Regular.ttf", "Lato-Bold.ttf"]), ("Inter", &["Inter-Variable.ttf"])];

/// Web fonts by the font they are (names compared without case).
const WEB_FONTS: &[(&str, &str)] = &[("Slack-Lato", "Lato")];

/// Programs whose text boxes are drawn in a font they do not name, by bundle id, exe name or wm_class (compared without case), as their
/// pages' styles say.
const PROGRAM_FONTS: &[(&str, &str)] = &[("com.tinyspeck.slackmacgap", "Lato"), ("slack", "Lato")];

/// Names that mean the system's interface font (CSS's generic and system families): the system's own font is drawn then.
const SYSTEM_NAMES: &[&str] = &["system-ui", "-apple-system", "BlinkMacSystemFont", "ui-sans-serif", "sans-serif"];

/// The families (or PostScript names) to try for a box of `app` whose font is said to be `reported` (a family or PostScript name, or a CSS
/// list of them), best first and without repeats: each name as given, followed by the font it is when it is a known web font; then the
/// font `app` is known to draw with. A name that means the system's interface font ends the list there; empty when nothing else is known.
pub fn candidates(reported: Option<&str>, app: &App) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let push = |name: &str, out: &mut Vec<String>| {
        if !name.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(name)) {
            out.push(name.to_string());
        }
    };
    for raw in reported.unwrap_or("").split(',') {
        let name = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        if name.is_empty() {
            continue;
        }
        if SYSTEM_NAMES.iter().any(|s| s.eq_ignore_ascii_case(name)) {
            return out;
        }
        push(name, &mut out);
        if let Some((_, real)) = WEB_FONTS.iter().find(|(w, _)| w.eq_ignore_ascii_case(name)) {
            push(real, &mut out);
        }
    }
    let ids = [app.bundle.as_deref(), app.exe.as_deref(), app.wm_class.as_deref()];
    if let Some((_, font)) = PROGRAM_FONTS.iter().find(|(p, _)| ids.iter().flatten().any(|id| id.eq_ignore_ascii_case(p))) {
        push(font, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_program_says_then_what_its_web_font_is_then_what_it_is_known_to_use() {
        let slack_mac = App::bundle("com.tinyspeck.slackmacgap", "Slack");
        let slack_win = App::exe("slack");
        // Chromium on macOS says no family: Slack's own font.
        assert_eq!(candidates(None, &slack_mac), ["Lato"]);
        // Chromium on Windows names the page's first family, a web font the system does not have.
        assert_eq!(candidates(Some("Slack-Lato"), &slack_win), ["Slack-Lato", "Lato"]);
        assert_eq!(candidates(Some("slack-lato"), &App::exe("Slack")), ["slack-lato", "Lato"]);
        // A whole CSS list: each name in turn, up to a generic family.
        assert_eq!(
            candidates(Some("\"Slack-Lato\", 'Helvetica Neue', sans-serif, Arial"), &App::default()),
            ["Slack-Lato", "Lato", "Helvetica Neue"]
        );
        // A font the program names comes first; another program's is not used.
        assert_eq!(candidates(Some("HelveticaNeue"), &App::bundle("com.apple.TextEdit", "TextEdit")), ["HelveticaNeue"]);
        assert_eq!(candidates(Some("Segoe UI"), &slack_win), ["Segoe UI", "Lato"]);
        // The system's interface font is meant: nothing else is tried, not even the program's.
        assert!(candidates(Some("system-ui"), &slack_mac).is_empty());
        assert!(candidates(Some("-apple-system, Lato"), &App::default()).is_empty());
        // Nothing known.
        assert!(candidates(None, &App::bundle("com.example.app", "Example")).is_empty());
        assert!(candidates(Some(" , "), &App::default()).is_empty());
    }

    #[test]
    fn every_font_a_name_or_program_leads_to_is_carried() {
        for (_, f) in WEB_FONTS.iter().chain(PROGRAM_FONTS) {
            assert!(BUNDLED.iter().any(|(b, _)| b == f), "{f} is not among the fonts the app carries");
        }
    }
}
