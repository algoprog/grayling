//! Geometry and the merging of events: pure Rust, tested everywhere. All rectangles are in physical pixels of the virtual screen.

use grayling_app::system::{Event, Rect};

/// The shortest and the tallest a caret is believed to be, in physical pixels.
pub const CARET_H_MIN: f64 = 6.0;
pub const CARET_H_MAX: f64 = 200.0;
/// A caret is narrow: a rectangle wider than this is the box or a word (what an empty range gives in some programs).
pub const CARET_W_MAX: f64 = 40.0;

pub fn right(r: &Rect) -> f64 {
    r.x + r.w
}

pub fn bottom(r: &Rect) -> f64 {
    r.y + r.h
}

pub fn intersects(a: &Rect, b: &Rect) -> bool {
    a.x < right(b) && b.x < right(a) && a.y < bottom(b) && b.y < bottom(a)
}

pub fn inflate(r: &Rect, d: f64) -> Rect {
    Rect::new(r.x - d, r.y - d, r.w + 2.0 * d, r.h + 2.0 * d)
}

pub fn union(a: &Rect, b: &Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, right(a).max(right(b)) - x, bottom(a).max(bottom(b)) - y)
}

/// Whether a rectangle can be a caret of the box `bounds`: finite, 6–200 pixels tall, and touching the box (a little outside is allowed:
/// a caret at the edge, or a box that reports its bounds a pixel too small). A caret that was scrolled out of the box is not one.
pub fn caret_ok(caret: &Rect, bounds: Option<&Rect>) -> bool {
    let finite = [caret.x, caret.y, caret.w, caret.h].iter().all(|v| v.is_finite());
    if !finite || caret.w < 0.0 || caret.w > CARET_W_MAX || !(CARET_H_MIN..=CARET_H_MAX).contains(&caret.h) {
        return false;
    }
    match bounds {
        Some(b) if b.w > 0.0 && b.h > 0.0 => {
            // The caret may be zero wide: test its centre line against the box, 4 pixels loose.
            let c = Rect::new(caret.x, caret.y, caret.w.max(1.0), caret.h);
            intersects(&c, &inflate(b, 4.0))
        }
        _ => true,
    }
}

/// Points to physical pixels at `dpi` (96 is 100 %).
pub fn pt_to_px(pt: f64, dpi: u32) -> f64 {
    pt * f64::from(dpi.max(48)) / 72.0
}

/// The caret rectangle from the bounding rectangles of a range of one character to the right of the caret (its left edge) or to the
/// left (its right edge): `right_of` says which.
pub fn caret_from_char(r: &Rect, right_of: bool) -> Rect {
    if right_of { Rect::new(r.x, r.y, 0.0, r.h) } else { Rect::new(right(r), r.y, 0.0, r.h) }
}

/// Where a chip of `size` goes: above the anchor (a word, the caret) when there is room in `work`, else below it; kept inside `work`
/// sideways.
pub fn chip_origin(anchor: &Rect, size: (f64, f64), work: &Rect) -> (f64, f64) {
    let gap = 4.0;
    let mut y = anchor.y - size.1 - gap;
    if y < work.y {
        y = bottom(anchor) + gap;
    }
    let max_x = (right(work) - size.0).max(work.x);
    let x = (anchor.x + anchor.w / 2.0 - size.0 / 2.0).clamp(work.x, max_x);
    (x.round(), y.round())
}

/// Where a chip goes over a word or the caret: its left edge on the anchor's, above it when there is room in `work`, else under it;
/// kept inside `work` sideways.
pub fn chip_origin_over(anchor: &Rect, size: (f64, f64), work: &Rect) -> (f64, f64) {
    let gap = 4.0;
    let mut y = anchor.y - size.1 - gap;
    if y < work.y {
        y = bottom(anchor) + gap;
    }
    let max_x = (right(work) - size.0).max(work.x);
    (anchor.x.clamp(work.x, max_x).round(), y.min(bottom(work) - size.1).max(work.y).round())
}

/// Where a chip goes when the program did not say where the caret is: just under the box's bottom-left corner, or above its top-left
/// corner when there is no room under it, or (a box that fills the screen's height) inside it at the bottom; always inside `work`.
pub fn chip_origin_box(bounds: &Rect, size: (f64, f64), work: &Rect) -> (f64, f64) {
    let gap = 4.0;
    let mut y = bottom(bounds) + gap;
    if y + size.1 > bottom(work) {
        y = bounds.y - size.1 - gap;
        if y < work.y {
            y = bottom(bounds) - size.1 - gap;
        }
    }
    let max_x = (right(work) - size.0).max(work.x);
    (bounds.x.clamp(work.x, max_x).round(), y.clamp(work.y, (bottom(work) - size.1).max(work.y)).round())
}

/// What is waiting to be told to the loop: events are merged until the flush, and one kind that is stronger than another drops it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Pending {
    sleep: bool,
    quit: bool,
    blur: bool,
    focus: bool,
    changed: bool,
    moved: bool,
}

impl Pending {
    pub fn push(&mut self, e: Event) {
        match e {
            Event::Sleep => self.sleep = true,
            Event::Quit => self.quit = true,
            // The newest of focus and blur wins.
            Event::Blur => {
                self.blur = true;
                self.focus = false;
            }
            Event::Focus => {
                self.focus = true;
                self.blur = false;
            }
            Event::Changed => self.changed = true,
            Event::Moved => self.moved = true,
            // Keys, permissions: never merged.
            _ => {}
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Pending::default()
    }

    /// What to tell now, in the order to tell it. A focus says the box may have changed and moved too: `Changed` and `Moved` after it are
    /// dropped, and `Moved` after `Changed`.
    pub fn take(&mut self) -> Vec<Event> {
        let mut v = Vec::new();
        if self.sleep {
            v.push(Event::Sleep);
        }
        if self.blur {
            v.push(Event::Blur);
        }
        if self.focus {
            v.push(Event::Focus);
        } else if self.changed {
            v.push(Event::Changed);
        } else if self.moved {
            v.push(Event::Moved);
        }
        if self.quit {
            v.push(Event::Quit);
        }
        *self = Pending::default();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carets_are_checked() {
        let b = Rect::new(100.0, 100.0, 400.0, 200.0);
        assert!(caret_ok(&Rect::new(120.0, 110.0, 1.0, 18.0), Some(&b)));
        assert!(caret_ok(&Rect::new(120.0, 110.0, 0.0, 18.0), Some(&b)));
        assert!(!caret_ok(&Rect::new(120.0, 110.0, 1.0, 5.0), Some(&b)));
        assert!(!caret_ok(&Rect::new(120.0, 110.0, 1.0, 201.0), Some(&b)));
        assert!(!caret_ok(&Rect::new(120.0, 110.0, 300.0, 18.0), Some(&b)));
        assert!(!caret_ok(&Rect::new(20.0, 110.0, 1.0, 18.0), Some(&b)));
        assert!(!caret_ok(&Rect::new(120.0, 500.0, 1.0, 18.0), Some(&b)));
        assert!(!caret_ok(&Rect::new(f64::NAN, 110.0, 1.0, 18.0), Some(&b)));
        assert!(caret_ok(&Rect::new(20.0, 110.0, 1.0, 18.0), None));
        // at the box's edge
        assert!(caret_ok(&Rect::new(99.0, 110.0, 1.0, 18.0), Some(&b)));
    }

    #[test]
    fn a_caret_from_a_character() {
        let c = Rect::new(50.0, 10.0, 8.0, 16.0);
        assert_eq!(caret_from_char(&c, true), Rect::new(50.0, 10.0, 0.0, 16.0));
        assert_eq!(caret_from_char(&c, false), Rect::new(58.0, 10.0, 0.0, 16.0));
    }

    #[test]
    fn chips_go_above_else_below_and_stay_inside() {
        let work = Rect::new(0.0, 0.0, 1000.0, 800.0);
        let anchor = Rect::new(500.0, 400.0, 1.0, 20.0);
        assert_eq!(chip_origin(&anchor, (100.0, 30.0), &work), (451.0, 366.0));
        let top = Rect::new(5.0, 10.0, 1.0, 20.0);
        assert_eq!(chip_origin(&top, (100.0, 30.0), &work), (0.0, 34.0));
        let edge = Rect::new(990.0, 400.0, 1.0, 20.0);
        assert_eq!(chip_origin(&edge, (100.0, 30.0), &work).0, 900.0);
    }

    #[test]
    fn chips_over_a_word_stand_at_its_left_edge() {
        let work = Rect::new(0.0, 0.0, 1000.0, 800.0);
        let word = Rect::new(500.0, 400.0, 60.0, 20.0);
        assert_eq!(chip_origin_over(&word, (100.0, 28.0), &work), (500.0, 368.0));
        // no room above: under
        let top = Rect::new(5.0, 10.0, 60.0, 20.0);
        assert_eq!(chip_origin_over(&top, (100.0, 28.0), &work), (5.0, 34.0));
        // at the right edge: kept inside
        let edge = Rect::new(980.0, 400.0, 10.0, 20.0);
        assert_eq!(chip_origin_over(&edge, (100.0, 28.0), &work).0, 900.0);
    }

    #[test]
    fn chips_without_a_caret_go_under_the_box_else_above_it() {
        let work = Rect::new(0.0, 0.0, 1000.0, 800.0);
        let b = Rect::new(100.0, 200.0, 400.0, 100.0);
        assert_eq!(chip_origin_box(&b, (120.0, 28.0), &work), (100.0, 304.0));
        // the box ends at the bottom of the screen: above its top-left corner
        let low = Rect::new(100.0, 700.0, 400.0, 95.0);
        assert_eq!(chip_origin_box(&low, (120.0, 28.0), &work), (100.0, 668.0));
        // a box as tall as the screen: inside it, at the bottom
        let tall = Rect::new(100.0, 0.0, 400.0, 800.0);
        assert_eq!(chip_origin_box(&tall, (120.0, 28.0), &work), (100.0, 768.0));
        // a box partly off the screen on the left: the chip stays in the work area
        let off = Rect::new(-50.0, 200.0, 400.0, 100.0);
        assert_eq!(chip_origin_box(&off, (120.0, 28.0), &work).0, 0.0);
    }

    #[test]
    fn dpi() {
        assert_eq!(pt_to_px(12.0, 96), 16.0);
        assert_eq!(pt_to_px(12.0, 144), 24.0);
    }

    #[test]
    fn events_merge() {
        let mut p = Pending::default();
        assert!(p.is_empty());
        p.push(Event::Moved);
        p.push(Event::Changed);
        p.push(Event::Moved);
        assert_eq!(p.take(), vec![Event::Changed]);
        assert!(p.is_empty());
        p.push(Event::Changed);
        p.push(Event::Focus);
        p.push(Event::Moved);
        assert_eq!(p.take(), vec![Event::Focus]);
        p.push(Event::Focus);
        p.push(Event::Blur);
        assert_eq!(p.take(), vec![Event::Blur]);
        p.push(Event::Blur);
        p.push(Event::Focus);
        assert_eq!(p.take(), vec![Event::Focus]);
        p.push(Event::Sleep);
        p.push(Event::Changed);
        p.push(Event::Quit);
        assert_eq!(p.take(), vec![Event::Sleep, Event::Changed, Event::Quit]);
    }

    #[test]
    fn union_of_rects() {
        let u = union(&Rect::new(0.0, 0.0, 10.0, 10.0), &Rect::new(20.0, 5.0, 10.0, 10.0));
        assert_eq!(u, Rect::new(0.0, 0.0, 30.0, 15.0));
    }
}
