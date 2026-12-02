//! Where and how big the grey text, the chips and the underlines are drawn: the decisions of the overlay that need no Windows, so
//! that they are tested everywhere. Rectangles are physical pixels of the virtual screen.

use grayling_app::system::{Font, Rect};

/// Segoe UI's line height is about this many times its size (ascent + descent + gap = 1.33 em).
pub const LINE_PER_EM: f64 = 1.33;
pub const FONT_MIN_PX: f64 = 8.0;
pub const FONT_MAX_PX: f64 = 120.0;
/// The next word is this much dimmer than the rest of the word.
pub const NEXT_DIM: f64 = 0.6;

/// The least strength text is drawn at with a contrast theme on (docs/accessibility.md): 0.85 of the system's text colour.
pub const CONTRAST_MIN: f64 = 0.85;

/// The strength the grey text (and what is dim on a chip) is drawn at: the person's setting, and under a contrast theme no less than
/// [`CONTRAST_MIN`], the next word too (which is otherwise dimmer).
pub fn grey_strength(strength: f64, contrast_theme: bool) -> f64 {
    if contrast_theme { strength.max(CONTRAST_MIN) } else { strength }
}

/// The size of the grey text in pixels: the program's own (times the person's `size`), else what the caret's height says.
pub fn font_px(font: Option<&Font>, caret_h: f64, size_mult: f64) -> f64 {
    let base = font.and_then(|f| f.size).filter(|s| *s >= 4.0).unwrap_or(caret_h / LINE_PER_EM);
    (base * if size_mult > 0.0 { size_mult } else { 1.0 }).clamp(FONT_MIN_PX, FONT_MAX_PX)
}

/// A page's zoom, found when the program's font size does not include it (Chromium's UI Automation `FontName` and `FontSize` are the
/// page's at 100 %, whatever its zoom): the height of the program's character (its rectangle) against ascent + descent of the font that
/// will be drawn, at the size the program gave. Within 4 % the size is right as it is (1.0); else the ratio, between 0.5 and 3.
pub fn zoom_ratio(char_h: f64, font_h: f64) -> f64 {
    if !(char_h.is_finite() && font_h.is_finite() && char_h > 0.0 && font_h > 0.0) {
        return 1.0;
    }
    let r = char_h / font_h;
    if (r - 1.0).abs() <= 0.04 { 1.0 } else { r.clamp(0.5, 3.0) }
}

/// The zoom levels browsers offer (Chrome's and Edge's steps, and the large and small ends).
const ZOOM_STOPS: &[f64] = &[0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];

/// The page zoom a ratio of character height to a font's height stands for: 1.0 within 4 % of it, else the nearest level a browser offers when
/// the ratio is within 6 % of it (heights are whole pixels and rounded up), else `None` (a font that does not fit at any zoom).
pub fn snap_zoom(ratio: f64) -> Option<f64> {
    if !(ratio.is_finite() && ratio > 0.0) {
        return None;
    }
    if (ratio - 1.0).abs() <= 0.04 {
        return Some(1.0);
    }
    ZOOM_STOPS
        .iter()
        .copied()
        .min_by(|a, b| (ratio / a - 1.0).abs().total_cmp(&(ratio / b - 1.0).abs()))
        .filter(|z| (ratio / z - 1.0).abs() <= 0.06)
}

/// The fonts tried for a web font no table knows, by the width of the text already on the line.
pub const GUESS_FONTS: &[&str] =
    &["Segoe UI", "Arial", "Calibri", "Georgia", "Times New Roman", "Verdana", "Tahoma", "Consolas", "Courier New", "Lato", "Inter"];
/// The text must have this many characters (`grayling_app::fonts::choose_by_width` says when a width decides). It is measured again when it has grown by
/// `GUESS_REMEASURE` characters, or by `GUESS_RETRY` while no font is chosen yet (the width could not tell the fonts apart).
pub const GUESS_MIN_CHARS: usize = grayling_app::fonts::FIT_MIN_CHARS;
pub const GUESS_REMEASURE: usize = 8;
pub const GUESS_RETRY: usize = 3;

/// The most characters measured for the width, across the caret's line and the lines before it in the same box.
pub const GUESS_MAX_CHARS: usize = 40;

/// Whether the font by width is chosen again: `measured` characters were measured last time (`decided`: a font was chosen, or all 40 characters were
/// there), `available` are there now (the caret's line and the lines before it, at most 40). Again when too little was measured (under 8) and more text
/// has come since, when no font is chosen yet and the text has grown by 3 characters, and else when it has grown by 8.
pub fn guess_again(measured: usize, available: usize, decided: bool) -> bool {
    if measured < GUESS_MIN_CHARS {
        available > measured
    } else if !decided {
        available >= measured + GUESS_RETRY
    } else {
        available >= measured + GUESS_REMEASURE
    }
}

/// The lines of the text before the caret above the caret's own, nearest first, blank ones left out: what the lines before the caret's in a program's
/// ranges must say for them to be the box's (a range moved up by a line can leave the box for another one on the page).
pub fn lines_above(before: &str) -> Vec<&str> {
    let mut v: Vec<&str> = before.split(['\n', '\r', '\u{2028}', '\u{2029}']).collect();
    v.pop();
    v.reverse();
    v.retain(|l| !l.is_empty());
    v
}

/// A line of the box (as the program's range gives it) as a piece for the width: its trailing line breaks off, `None` when nothing is left, when
/// a break is inside it, or, for a line before the caret's (`earlier`), when it ends in a space (a wrapped row's trailing space has no rectangle
/// of its own, so its width would not be the text's).
pub fn line_piece(text: &str, earlier: bool) -> Option<&str> {
    let t = text.trim_end_matches(['\n', '\r', '\u{2028}', '\u{2029}']);
    let broken = t.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
    if t.is_empty() || broken || (earlier && t.ends_with(char::is_whitespace)) { None } else { Some(t) }
}

/// How far a width may be off for the size alone: Chromium says a font's size in half points (15 px comes as 15.33), so the real size is up to a
/// quarter point (`dpi` / 72 px) either side of the one said, which is that much of `px` as a share of the width.
pub fn size_slack(px: f64, dpi: u32) -> f64 {
    if px > 0.0 { 0.25 * f64::from(dpi.max(48)) / 72.0 / px } else { 0.0 }
}

/// The colour of the grey text: the program's own, else black on a light theme and white on a dark one (the alpha is the person's
/// `opacity`, applied by the drawing).
pub fn text_rgb(font: Option<&Font>, dark_theme: bool) -> [u8; 3] {
    match font.and_then(|f| f.color) {
        Some([r, g, b, _]) => [r, g, b],
        None if dark_theme => [235, 235, 235],
        None => [20, 20, 20],
    }
}

/// The window of the grey text: its left edge and width, cut at the box's right edge (left edge for text that runs right to left,
/// which grows to the left of the caret). `None` when nothing is left to show.
pub fn grey_span(caret_x: f64, text_w: f64, rtl: bool, bounds: Option<&Rect>) -> Option<(f64, f64)> {
    let (left, right) = if rtl { (caret_x - text_w, caret_x) } else { (caret_x, caret_x + text_w) };
    let (left, right) = match bounds {
        Some(b) if b.w > 0.0 => (left.max(b.x), right.min(b.x + b.w)),
        _ => (left, right),
    };
    let w = right - left;
    (w >= 3.0 && w.is_finite()).then_some((left, w))
}

/// Most fonts' descent is about this many ems (Segoe UI 0.25, Calibri 0.25, Consolas 0.26, Arial 0.21, Times 0.22).
pub const DESCENT_EM: f64 = 0.24;

/// A classic (GDI) control's own line, as GDI measures its font: the em in whole pixels (a control's font is made at a whole number of
/// pixels), and the ascent and the height of a line of it (`tmAscent`, `tmHeight`). The control's text stands on `top of the line + ascent`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineFont {
    pub em: f64,
    pub ascent: f64,
    pub height: f64,
}

/// Where the room that a program's line has over the text's own height goes (a line taller than ascent + descent).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Spread {
    /// Half above the text, half below (browsers, WPF, most programs).
    #[default]
    Half,
    /// All above: the text stands at the bottom of the line (the new Notepad's RichEdit: 34 px lines for a 19.5 px font).
    Above,
}

/// The line where the baseline is, in the screen's y: where the program's text stands, so that ours stands on the same line.
///
/// `caret` is the program's line (the caret's rectangle, or a word's), `ascent` and `line_h` are our font's (the layout's baseline and
/// height at the size drawn). A classic control (Edit, RichEdit up to 5.0) gives its own ascent ([`LineFont`]): the text stands on the line's
/// top plus that, whatever the rectangle's height. Elsewhere (browsers, WPF, the new Notepad's RichEdit) the rectangle holds the text's
/// ascent and descent and what is left over, or short of it, is spread half above and half below, as those programs do.
pub fn baseline_y(caret: &Rect, ascent: f64, line_h: f64, native: Option<&LineFont>, spread: Spread) -> f64 {
    match (native, spread) {
        (Some(n), _) => caret.y + n.ascent,
        (None, Spread::Half) => caret.y + (caret.h - line_h) / 2.0 + ascent,
        (None, Spread::Above) => caret.y + (caret.h - line_h) + ascent,
    }
}

/// The parts of a chip's word: the letters shared with the typed word and the ones that differ (shown strong).
pub fn diff_parts(typed: &str, word: &str) -> (String, String, String) {
    let d = grayling_typing::logic::diff_letters(typed, word);
    (d.pre, d.mid, d.post)
}

/// The dotted line under a word typed wrong: square dots on whole pixels (so that every dot is the same), in a row `thickness` high, just
/// below the baseline (its middle about 2 DIP under it, within the line's descent). `r` is the word's rectangle, `baseline` the line the
/// letters stand on (a whole pixel). Returns the row's rectangle: its `x` and `w` are whole pixels, `h` the dot's size.
pub fn dots_row(r: &Rect, baseline: f64, scale: f64) -> Rect {
    let d = (1.5 * scale).round().max(1.0);
    let top = baseline.round() + (2.0 * scale - d / 2.0).round().max(1.0);
    let x0 = r.x.round();
    let x1 = (r.x + r.w.max(2.0)).round().max(x0 + d);
    Rect::new(x0, top, x1 - x0, d)
}

/// The scale of the overlay's parts at a DPI.
pub fn scale_of(dpi: u32) -> f64 {
    f64::from(dpi.max(48)) / 96.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contrast_theme_lifts_the_grey_text_to_at_least_0_85() {
        assert_eq!(grey_strength(0.55, false), 0.55);
        assert_eq!(grey_strength(0.55, true), 0.85);
        assert_eq!(grey_strength(0.55 * NEXT_DIM, true), 0.85);
        assert_eq!(grey_strength(0.5, true), 0.85);
        assert_eq!(grey_strength(1.0, true), 1.0);
    }

    #[test]
    fn size_from_the_program_else_the_caret() {
        let f = Font { family: Some("Calibri".into()), size: Some(16.0), ..Font::default() };
        assert_eq!(font_px(Some(&f), 20.0, 1.0), 16.0);
        assert_eq!(font_px(Some(&f), 20.0, 1.5), 24.0);
        assert!((font_px(None, 19.95, 1.0) - 15.0).abs() < 0.01);
        assert_eq!(font_px(None, 1000.0, 1.0), FONT_MAX_PX);
        assert_eq!(font_px(None, 2.0, 1.0), FONT_MIN_PX);
    }

    #[test]
    fn a_pages_zoom_from_the_height_of_its_characters() {
        // Lato at 15.33 px is 18.4 px high; Chromium's character is 18 px at 100 % and 24 px at 125 %.
        assert_eq!(zoom_ratio(18.0, 18.4), 1.0);
        assert_eq!(zoom_ratio(19.0, 18.4), 1.0);
        assert!((zoom_ratio(24.0, 18.4) - 1.304).abs() < 0.001);
        // Zoomed out, and the limits.
        assert!((zoom_ratio(9.0, 18.4) - 0.5).abs() < 0.001);
        assert_eq!(zoom_ratio(2.0, 18.4), 0.5);
        assert_eq!(zoom_ratio(100.0, 18.4), 3.0);
        // Nothing known.
        assert_eq!(zoom_ratio(0.0, 18.4), 1.0);
        assert_eq!(zoom_ratio(24.0, 0.0), 1.0);
        assert_eq!(zoom_ratio(f64::NAN, 18.4), 1.0);
    }

    #[test]
    fn lines_before_the_caret_help_the_width_and_are_measured_again_when_more_text_comes() {
        // The caret's line: its breaks off, nothing in the middle.
        assert_eq!(line_piece("Hi,\n", false), Some("Hi,"));
        assert_eq!(line_piece("Hi, ", false), Some("Hi, "));
        assert_eq!(line_piece("Hi,\r\n", true), Some("Hi,"));
        assert_eq!(line_piece("Hi,\nthere", false), None);
        assert_eq!(line_piece("\n", false), None);
        assert_eq!(line_piece("", true), None);
        // The lines above the caret's, nearest first, blank ones out.
        assert_eq!(lines_above("a\nb\r\n\r\nc"), ["b", "a"]);
        assert!(lines_above("only").is_empty());
        assert!(lines_above("").is_empty());
        // A line before it ends in a space: the width of that space is not in the rectangle.
        assert_eq!(line_piece("Hi, ", true), None);
        // Measured again: 8 more characters, or too little so far and more text.
        assert!(!guess_again(5, 5, false));
        assert!(guess_again(5, 6, false));
        assert!(!guess_again(12, 19, true));
        assert!(guess_again(12, 20, true));
        // No font chosen yet: again as the line grows.
        assert!(!guess_again(12, 14, false));
        assert!(guess_again(12, 15, false));
        assert!(!guess_again(40, 40, true));
        assert!(!guess_again(9, 9, false));
    }

    #[test]
    fn a_ratio_of_heights_snaps_to_the_zoom_a_browser_offers() {
        assert_eq!(snap_zoom(1.0), Some(1.0));
        assert_eq!(snap_zoom(0.97), Some(1.0));
        // Lato at 125 %: the character is 24 px, the font 18.4 px high.
        assert_eq!(snap_zoom(24.0 / 18.4), Some(1.25));
        assert_eq!(snap_zoom(1.5), Some(1.5));
        assert_eq!(snap_zoom(0.52), Some(0.5));
        // Between levels, or not a number: none.
        assert_eq!(snap_zoom(1.38), None);
        assert_eq!(snap_zoom(f64::NAN), None);
        assert_eq!(snap_zoom(0.0), None);
    }

    #[test]
    fn colour() {
        let f = Font { color: Some([10, 20, 30, 255]), ..Font::default() };
        assert_eq!(text_rgb(Some(&f), true), [10, 20, 30]);
        assert_eq!(text_rgb(None, true), [235, 235, 235]);
        assert_eq!(text_rgb(None, false), [20, 20, 20]);
    }

    #[test]
    fn cut_at_the_box() {
        let b = Rect::new(100.0, 0.0, 300.0, 40.0);
        assert_eq!(grey_span(150.0, 80.0, false, Some(&b)), Some((150.0, 80.0)));
        assert_eq!(grey_span(380.0, 80.0, false, Some(&b)), Some((380.0, 20.0)));
        assert_eq!(grey_span(399.0, 80.0, false, Some(&b)), None);
        assert_eq!(grey_span(150.0, 80.0, true, Some(&b)), Some((100.0, 50.0)));
        assert_eq!(grey_span(300.0, 80.0, true, Some(&b)), Some((220.0, 80.0)));
        assert_eq!(grey_span(10.0, 80.0, false, None), Some((10.0, 80.0)));
    }

    #[test]
    fn baseline_from_the_caret_and_the_font() {
        // A 22 px Segoe UI: baseline 23.7 from the top of a 29.3 px line, in a 29.3 px rectangle: the line sits where the program's does.
        let b = baseline_y(&Rect::new(0.0, 100.0, 1.0, 29.3), 23.7, 29.3, None, Spread::Half);
        assert!((b - 123.7).abs() < 0.01);
        // A rectangle taller than the line (the new Notepad's 34 px for a 19.5 px line): the rest is spread half above, half below.
        assert!((baseline_y(&Rect::new(0.0, 242.0, 1.0, 34.0), 15.8, 19.5, None, Spread::Half) - 265.05).abs() < 0.01);
        // The new Notepad's RichEdit puts the text at the bottom of its line.
        assert!((baseline_y(&Rect::new(0.0, 242.0, 1.0, 34.0), 15.8, 19.5, None, Spread::Above) - 272.3).abs() < 0.01);
        // A classic control says its own ascent (Consolas at 15 px: tmAscent 14 of an 18 px line), whatever the caret's height is.
        let n = LineFont { em: 15.0, ascent: 14.0, height: 18.0 };
        assert_eq!(baseline_y(&Rect::new(0.0, 100.0, 1.0, 17.0), 15.8, 19.5, Some(&n), Spread::Half), 114.0);
        assert_eq!(baseline_y(&Rect::new(0.0, 242.0, 1.0, 34.0), 15.8, 19.5, Some(&n), Spread::Half), 256.0);
    }

    #[test]
    fn dots_below_the_baseline_on_whole_pixels() {
        // 100 %: 2 px dots, the first row one pixel under the baseline row; 150 %: 2 px dots (1.5 x 1.5 = 2.25), three pixels under.
        let r = dots_row(&Rect::new(10.4, 90.0, 40.2, 20.0), 105.0, 1.0);
        assert_eq!((r.x, r.y, r.w, r.h), (10.0, 106.0, 41.0, 2.0));
        let r = dots_row(&Rect::new(10.0, 90.0, 40.0, 20.0), 105.4, 1.5);
        assert_eq!((r.y, r.h), (105.0 + 2.0, 2.0));
        // Never above the baseline, never thinner than a pixel.
        let r = dots_row(&Rect::new(0.0, 0.0, 10.0, 10.0), 8.0, 0.5);
        assert!(r.y > 8.0 && r.h >= 1.0);
    }

    #[test]
    fn the_strong_letters_of_a_fix() {
        assert_eq!(diff_parts("definately", "definitely"), ("defin".into(), "i".into(), "tely".into()));
    }
}
