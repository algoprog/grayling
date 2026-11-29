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
        let f = Font { family: Some("Calibri".into()), size: Some(16.0), color: None };
        assert_eq!(font_px(Some(&f), 20.0, 1.0), 16.0);
        assert_eq!(font_px(Some(&f), 20.0, 1.5), 24.0);
        assert!((font_px(None, 19.95, 1.0) - 15.0).abs() < 0.01);
        assert_eq!(font_px(None, 1000.0, 1.0), FONT_MAX_PX);
        assert_eq!(font_px(None, 2.0, 1.0), FONT_MIN_PX);
    }

    #[test]
    fn colour() {
        let f = Font { family: None, size: None, color: Some([10, 20, 30, 255]) };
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
