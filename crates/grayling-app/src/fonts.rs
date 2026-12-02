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

/// Web apps whose editor is drawn in a font the browser does not say (Chrome on macOS names none), found by the window's title (the title
/// ends with the app's name, as `policy::title_kind` finds Google Docs; compared, never kept): the app's names and the font its editor uses.
/// Gmail's compose box is `font-family: Arial, Helvetica, sans-serif` ("Sans Serif" is its default font; a message typed in another font is
/// the person's own choice, which the page says in the text's own font). The system has the fonts, as macOS and Windows both carry Arial.
const WEB_APPS: &[(&[&str], &str)] = &[
    // "Google Mail": the name Gmail goes by in Germany and some other countries, in the title as in the page.
    (&["Gmail", "Google Mail"], "Arial"),
];

/// Names that mean the system's interface font (CSS's generic and system families): the system's own font is drawn then.
const SYSTEM_NAMES: &[&str] = &["system-ui", "-apple-system", "BlinkMacSystemFont", "ui-sans-serif", "sans-serif"];

/// The font a known web app's editor is drawn in, from the title of the window it is in (`Inbox - me@example.com - Gmail`); `None` for any
/// other title. The title is only compared.
pub fn web_app_font(title: &str) -> Option<&'static str> {
    WEB_APPS.iter().find(|(names, _)| crate::policy::title_names_app(title, names)).map(|(_, font)| *font)
}

/// The families (or PostScript names) to try for a box of `app` in a window titled `title` whose font is said to be `reported` (a family or
/// PostScript name, or a CSS list of them), best first and without repeats: each name as given, followed by the font it is when it is a known
/// web font; then the font the web app of the title draws its editor in; then the font `app` is known to draw with. A name that means the
/// system's interface font ends the list there; empty when nothing else is known.
pub fn candidates(reported: Option<&str>, app: &App, title: &str) -> Vec<String> {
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
    if let Some(font) = web_app_font(title) {
        push(font, &mut out);
    }
    let ids = [app.bundle.as_deref(), app.exe.as_deref(), app.wm_class.as_deref()];
    if let Some((_, font)) = PROGRAM_FONTS.iter().find(|(p, _)| ids.iter().flatten().any(|id| id.eq_ignore_ascii_case(p))) {
        push(font, &mut out);
    }
    out
}

// ---- a font found by the width of the text before the caret

/// The kinds of font told apart when a font is found by width: a serif face is never taken for a sans one by a width that does not tell them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Serif,
    Sans,
    Mono,
}

/// The kind of each font a width is compared with (any other is sans).
const KINDS: &[(&str, Kind)] = &[
    ("Georgia", Kind::Serif),
    ("Times New Roman", Kind::Serif),
    ("Menlo", Kind::Mono),
    ("Consolas", Kind::Mono),
    ("Courier New", Kind::Mono),
];

/// The kind of a font (compared without case).
pub fn kind_of(name: &str) -> Kind {
    KINDS.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map_or(Kind::Sans, |(_, k)| *k)
}

/// The text must have this many characters in all before a width says anything.
pub const FIT_MIN_CHARS: usize = 8;
/// The best font's width must be within this much of the program's (a share), or within the noise if that is more.
pub const FIT_TOLERANCE: f64 = 0.015;
/// The best must beat the system font by this much (a share: one point of percent), or by the noise if that is more.
pub const FIT_MARGIN: f64 = 0.01;
/// What measuring costs for each line measured, in the unit the program's rectangles are in. A rectangle's width is a whole number (half a unit off at
/// each end), and the font's width at the zoom its height says is a little off. On macOS (points) the Georgia and Lato pages' own fonts were within
/// 0.1 to 0.3 % of the program's width in 18 measurements of 236 to 300 pt (at most 0.6 pt), so 1 pt a line is twice what was seen. On Windows (pixels) the
/// page's own Inter was 0.4 to 0.6 % off beyond the size's rounding (1.2 to 1.7 px of 250 to 290 px): 2 px a line.
pub const NOISE_PX_MAC: f64 = 1.0;
pub const NOISE_PX_WINDOWS: f64 = 2.0;

/// How far a width may be off for measuring alone, as a share of `program_w`: `px_per_line` (`NOISE_PX_MAC`, `NOISE_PX_WINDOWS`) for each line measured
/// (`lines`), however long the line. On Windows 9 characters on 2 lines are 67 px wide: 6 %; 37 characters on one line 270 px: 0.7 %.
pub fn fit_noise(lines: usize, program_w: f64, px_per_line: f64) -> f64 {
    if program_w > 0.0 { px_per_line * lines.max(1) as f64 / program_w } else { f64::INFINITY }
}

/// The font a program draws in, when it names none, from the width of the text before the caret: `program_w` is the width the program gives it (the
/// rectangles of the `lines` lines added), `chars` its length, `slack` what the size's rounding allows (taken off each distance first), `system_w` its
/// width in the system's font and `fonts` its width in each font tried (name, width), `px_per_line` what measuring costs for a line (`fit_noise`). The
/// best of them is taken only when
/// - the text has 8 or more characters,
/// - it is within max(1.5 %, noise) of the program's width (`fit_noise`),
/// - it is nearer than every font of another kind (serif, sans, mono) by more than the noise, and
/// - it is nearer than the system font by max(1 point of percent, noise).
///
/// `None` means that no font is chosen now (the system font is drawn, and the line is looked at again as it grows).
pub fn choose_by_width<'a>(
    program_w: f64,
    chars: usize,
    lines: usize,
    slack: f64,
    px_per_line: f64,
    system_w: f64,
    fonts: &[(&'a str, f64)],
) -> Option<&'a str> {
    if chars < FIT_MIN_CHARS || !(program_w.is_finite() && program_w > 0.0) {
        return None;
    }
    let noise = fit_noise(lines, program_w, px_per_line);
    let err = |w: f64| ((w - program_w).abs() / program_w - slack.max(0.0)).max(0.0);
    let (name, best) =
        fonts.iter().filter(|(_, w)| w.is_finite() && *w > 0.0).map(|(n, w)| (*n, err(*w))).min_by(|a, b| a.1.total_cmp(&b.1))?;
    let others_apart =
        fonts.iter().filter(|(n, w)| w.is_finite() && *w > 0.0 && kind_of(n) != kind_of(name)).all(|(_, w)| err(*w) - best > noise);
    let system = if system_w.is_finite() && system_w > 0.0 { err(system_w) } else { f64::INFINITY };
    (best <= FIT_TOLERANCE.max(noise) && others_apart && system - best >= FIT_MARGIN.max(noise)).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_program_says_then_what_its_web_font_is_then_what_it_is_known_to_use() {
        let slack_mac = App::bundle("com.tinyspeck.slackmacgap", "Slack");
        let slack_win = App::exe("slack");
        // Chromium on macOS says no family: Slack's own font.
        assert_eq!(candidates(None, &slack_mac, ""), ["Lato"]);
        // Chromium on Windows names the page's first family, a web font the system does not have.
        assert_eq!(candidates(Some("Slack-Lato"), &slack_win, ""), ["Slack-Lato", "Lato"]);
        assert_eq!(candidates(Some("slack-lato"), &App::exe("Slack"), ""), ["slack-lato", "Lato"]);
        // A whole CSS list: each name in turn, up to a generic family.
        assert_eq!(
            candidates(Some("\"Slack-Lato\", 'Helvetica Neue', sans-serif, Arial"), &App::default(), ""),
            ["Slack-Lato", "Lato", "Helvetica Neue"]
        );
        // A font the program names comes first; another program's is not used.
        assert_eq!(candidates(Some("HelveticaNeue"), &App::bundle("com.apple.TextEdit", "TextEdit"), ""), ["HelveticaNeue"]);
        assert_eq!(candidates(Some("Segoe UI"), &slack_win, ""), ["Segoe UI", "Lato"]);
        // The system's interface font is meant: nothing else is tried, not even the program's.
        assert!(candidates(Some("system-ui"), &slack_mac, "").is_empty());
        assert!(candidates(Some("-apple-system, Lato"), &App::default(), "").is_empty());
        // Nothing known.
        assert!(candidates(None, &App::bundle("com.example.app", "Example"), "").is_empty());
        assert!(candidates(Some(" , "), &App::default(), "").is_empty());
    }

    #[test]
    fn a_web_app_found_by_the_title_comes_after_what_the_program_says_and_before_what_it_is_known_to_use() {
        let chrome = App::bundle("com.google.Chrome", "Google Chrome");
        for t in [
            "Inbox - me@example.com - Gmail",
            "Inbox (3) - me@example.com - Gmail - Google Chrome",
            "Posteingang (1) - me@example.com - Google Mail",
            "受信トレイ - me@example.com - Gmail - Microsoft Edge",
            "GMAIL",
        ] {
            assert_eq!(candidates(None, &chrome, t), ["Arial"], "{t}");
        }
        // What the program says comes first; its web font's real font; then the web app's; then the program's own.
        assert_eq!(candidates(Some("Roboto"), &chrome, "Inbox - Gmail"), ["Roboto", "Arial"]);
        assert_eq!(candidates(Some("Arial"), &chrome, "Inbox - Gmail"), ["Arial"]);
        assert_eq!(candidates(Some("Slack-Lato"), &chrome, "Inbox - Gmail"), ["Slack-Lato", "Lato", "Arial"]);
        assert_eq!(candidates(None, &App::bundle("com.tinyspeck.slackmacgap", "Slack"), "Inbox - Gmail"), ["Arial", "Lato"]);
        // The system's interface font is meant: nothing else, not the web app's either.
        assert!(candidates(Some("system-ui"), &chrome, "Inbox - Gmail").is_empty());
        // A page that only mentions the name, another app, no title: nothing.
        for t in
            ["How to use Gmail - Wikipedia - Google Chrome", "Gmail login problems - Stack Overflow", "Untitled document - Google Docs", ""]
        {
            assert!(candidates(None, &chrome, t).is_empty(), "{t}");
        }
    }

    #[test]
    fn every_font_a_name_or_program_leads_to_is_carried() {
        for (_, f) in WEB_FONTS.iter().chain(PROGRAM_FONTS) {
            assert!(BUNDLED.iter().any(|(b, _)| b == f), "{f} is not among the fonts the app carries");
        }
    }

    /// A fit from percent distances to the program's width, as the runs said them (`w` is the program's width in px).
    fn fonts_at(w: f64, pct: &[(&'static str, f64)]) -> Vec<(&'static str, f64)> {
        pct.iter().map(|(n, p)| (*n, w * (1.0 + p / 100.0))).collect()
    }

    #[test]
    fn a_font_is_found_by_width_only_when_the_width_can_tell_it_from_the_others() {
        // The Windows 11 ARM run: 9 characters on 2 lines, 67 px (noise 6 %), Times New Roman -1.4 % and Inter +2.6 % (slack 2.2 %): no decision.
        let arm = fonts_at(
            67.0,
            &[
                ("Arial", 6.4),
                ("Calibri", -11.1),
                ("Georgia", 8.2),
                ("Times New Roman", -1.4),
                ("Verdana", 7.6),
                ("Tahoma", -5.2),
                ("Consolas", 24.6),
                ("Courier New", 36.0),
                ("Lato", -4.2),
                ("Inter", 2.6),
            ],
        );
        assert_eq!(choose_by_width(67.0, 9, 2, 0.022, NOISE_PX_WINDOWS, 67.0 * 0.865, &arm), None);
        // The same text on one line of 9 characters (67 px: noise 3 %) tells no more.
        assert_eq!(choose_by_width(67.0, 9, 1, 0.022, NOISE_PX_WINDOWS, 67.0 * 0.865, &arm), None);
        // Inter found on a longer line (Windows, 37 characters, 270 px, one line; Times -3.5 %, Georgia +3.8 %, Tahoma -3.2 %).
        let inter = fonts_at(
            270.0,
            &[
                ("Arial", 6.6),
                ("Calibri", -12.3),
                ("Georgia", 3.8),
                ("Times New Roman", -3.5),
                ("Verdana", 10.2),
                ("Tahoma", -3.2),
                ("Consolas", 27.1),
                ("Courier New", 38.7),
                ("Lato", -5.6),
                ("Inter", 2.6),
            ],
        );
        assert_eq!(choose_by_width(270.0, 37, 1, 0.022, NOISE_PX_WINDOWS, 270.0 * 0.859, &inter), Some("Inter"));
        // A line of Georgia of 20 characters (150 px, noise 1.3 %): Georgia is within 0.3 %, the sans fonts and Times are 2 % or more away.
        let georgia = fonts_at(
            150.0,
            &[
                ("Helvetica Neue", 3.5),
                ("Arial", 3.0),
                ("Georgia", 0.3),
                ("Times New Roman", -5.5),
                ("Verdana", 6.0),
                ("Menlo", 14.0),
                ("Courier New", 20.0),
                ("Lato", -2.8),
                ("Inter", 2.8),
            ],
        );
        assert_eq!(choose_by_width(150.0, 20, 1, 0.0, NOISE_PX_MAC, 150.0 * 1.035, &georgia), Some("Georgia"));
        // The macOS run: 8 characters on one line (62 px, noise 3.2 %): Georgia -0.6 % but Helvetica Neue +1.3 % is a sans font in reach: none.
        let mac = [
            ("Helvetica Neue", 62.8),
            ("Arial", 60.9),
            ("Georgia", 61.6),
            ("Times New Roman", 58.0),
            ("Verdana", 63.9),
            ("Menlo", 70.3),
            ("Lato", 58.7),
            ("Inter", 60.8),
        ];
        assert_eq!(choose_by_width(62.0, 8, 1, 0.0, NOISE_PX_MAC, 60.5, &mac), None);
        // The macOS runs (Chrome; 40 characters on one line, noise 0.4 % at a point a line): the page's own Lato and Georgia, which the width tells from the other
        // kinds and from the system font.
        let lato = [
            ("Helvetica Neue", 288.6),
            ("Arial", 305.5),
            ("Georgia", 288.0),
            ("Times New Roman", 274.0),
            ("Verdana", 324.7),
            ("Menlo", 361.2),
            ("Courier New", 381.4),
            ("Lato", 284.0),
            ("Inter", 291.4),
        ];
        assert_eq!(choose_by_width(284.0, 40, 1, 0.0, NOISE_PX_MAC, 290.79, &lato), Some("Lato"));
        let geo = [
            ("Helvetica Neue", 285.2),
            ("Arial", 282.7),
            ("Georgia", 274.9),
            ("Times New Roman", 262.2),
            ("Verdana", 297.2),
            ("Menlo", 351.7),
            ("Courier New", 360.1),
            ("Lato", 273.1),
            ("Inter", 277.5),
        ];
        assert_eq!(choose_by_width(275.0, 40, 1, 0.0, NOISE_PX_MAC, 282.88, &geo), Some("Georgia"));
        // (The same Georgia line with Windows' noise, 2 px a line: Lato's 0.7 % is too near.)
        assert_eq!(choose_by_width(275.0, 40, 1, 0.0, NOISE_PX_WINDOWS, 282.88, &geo), None);
        // Too few characters, no width, the system font as near, nothing in reach.
        assert_eq!(choose_by_width(150.0, 7, 1, 0.0, NOISE_PX_MAC, 150.0 * 1.035, &georgia), None);
        assert_eq!(choose_by_width(0.0, 20, 1, 0.0, NOISE_PX_MAC, 10.0, &georgia), None);
        assert_eq!(choose_by_width(150.0, 20, 1, 0.0, NOISE_PX_MAC, 150.5, &georgia), None);
        assert_eq!(
            choose_by_width(150.0, 20, 1, 0.0, NOISE_PX_MAC, 150.0 * 1.035, &fonts_at(150.0, &[("Georgia", 4.0), ("Lato", 6.0)])),
            None
        );
        // The noise is 2 px for each line.
        assert!((fit_noise(2, 67.0, NOISE_PX_WINDOWS) - 0.0597).abs() < 0.001);
        assert!((fit_noise(1, 270.0, NOISE_PX_WINDOWS) - 0.0074).abs() < 0.001);
        assert!((fit_noise(1, 270.0, NOISE_PX_MAC) - 0.0037).abs() < 0.001);
        assert_eq!(kind_of("georgia"), Kind::Serif);
        assert_eq!(kind_of("Consolas"), Kind::Mono);
        assert_eq!(kind_of("Inter"), Kind::Sans);
    }
}
