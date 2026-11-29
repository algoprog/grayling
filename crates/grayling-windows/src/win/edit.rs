//! Putting a word in place of a stretch of the box, on the UI Automation thread.
//!
//! In this order: (1) a native Edit or RichEdit control by messages (`EM_SETSEL` + `EM_REPLACESEL`, with undo, synchronous); (2) the
//! stretch selected with a TextPattern range, checked that the selection took, then typed over with `SendInput`, then the arrow keys
//! that put the caret back where it was in relation to the text after it; (3) when a range cannot be selected and the stretch ends at the
//! caret or a few characters before it: Backspaces, the word, and the characters after it again; (4) otherwise `false`. Nothing is
//! typed unless what stands in place of the stretch is what the loop thinks it is. The hotkeys are released by the caller meanwhile.

use crate::text::normalize_units;
use crate::win::classic;
use crate::win::input;
use crate::win::read::Path;
use crate::win::uia::Worker;
use grayling_app::system::Rect;
use std::time::{Duration, Instant};
use windows::Win32::UI::Accessibility::{IUIAutomationTextPattern, IUIAutomationTextRange};

/// How long a selection made through UI Automation is waited for (providers in other processes apply it a moment later).
const SELECT_WAIT: Duration = Duration::from_millis(150);
/// The most characters after the stretch that are retyped by the Backspace way.
const BACKSPACE_AFTER_MAX: usize = 8;

impl Worker {
    /// The rectangles of stretches of a native Edit control's text (no TextPattern): where `EM_POSFROMCHAR` says the stretch begins and
    /// ends, one line high. A stretch that runs over a line end gets the rectangle of its first line, to the right edge of the box.
    pub fn native_rects(&self, spans: &[(usize, usize)]) -> Vec<Vec<Rect>> {
        let none = || spans.iter().map(|_| Vec::new()).collect::<Vec<_>>();
        let Some(ctx) = self.ctx.as_ref() else { return none() };
        let Some(ed) = ctx.edit else { return none() };
        let Some((a, _)) = classic::get_sel(ed.hwnd) else { return none() };
        let w = &ctx.window;
        let caret = w.caret_raw();
        let pos = |r: u32| -> Option<usize> {
            if r >= caret { Some(a + w.raw_units(caret, r)?.len()) } else { a.checked_sub(w.raw_units(r, caret)?.len()) }
        };
        let to_screen = |x: i32, y: i32| {
            let mut p = windows::Win32::Foundation::POINT { x, y };
            // SAFETY: ClientToScreen with a valid point on the stack and the control's window.
            unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(ed.hwnd, &mut p).as_bool() }.then_some((p.x, p.y))
        };
        spans
            .iter()
            .map(|&(s, e)| {
                let one = (|| {
                    let (rs, re) = w.raw_range(s, e)?;
                    let (su, eu) = (pos(rs)?, pos(re)?);
                    let (x1, y1) = classic::pos_from_char(ed.hwnd, su)?;
                    let (x2, y2) = classic::pos_from_char(ed.hwnd, eu)?;
                    let (sx, sy) = to_screen(x1, y1)?;
                    let width = if y1 == y2 && x2 > x1 { x2 - x1 } else { 40 };
                    Some(Rect::new(f64::from(sx), f64::from(sy), f64::from(width), ctx.line_h))
                })();
                one.into_iter().collect()
            })
            .collect()
    }

    /// Whether the time for this replacement is over: nothing is typed then.
    fn expired(&self) -> bool {
        self.deadline.is_some_and(|d| Instant::now() >= d)
    }

    pub fn replace_span(&mut self, id: u64, start: usize, end: usize, word: &str, expect: &str) -> bool {
        let Some(ctx) = self.ctx.as_ref().filter(|c| c.id == id) else {
            self.diag.fact("replace: not the box last read");
            return false;
        };
        // What the loop saw is what we saw.
        if ctx.window.slice(start, end).as_deref() != Some(expect) {
            self.diag.fact("replace: the stretch is not what the loop thinks");
            return false;
        }
        if self.replace_native(start, end, word, expect) {
            self.diag.fact(&format!("replace: done by messages, {} characters", word.chars().count()));
            return true;
        }
        if ctx.path == Path::Uia {
            if self.replace_by_range(id, start, end, word, expect) {
                self.diag.fact(&format!("replace: done by range and typing, {} characters", word.chars().count()));
                return true;
            }
            if self.replace_by_backspaces(start, end, word) {
                self.diag.fact(&format!("replace: done by backspaces, {} characters", word.chars().count()));
                return true;
            }
        }
        self.diag.fact("replace: not possible");
        false
    }

    /// (1) A native Edit or RichEdit control.
    fn replace_native(&self, start: usize, end: usize, word: &str, expect: &str) -> bool {
        let Some(ctx) = self.ctx.as_ref() else { return false };
        let Some(ed) = ctx.edit else { return false };
        let w = &ctx.window;
        let Some((rs, re)) = w.raw_range(start, end) else { return false };
        let caret = w.caret_raw();
        // Where the control's selection is now: the window's caret is there (nothing moved since the read, or the check below fails).
        let Some((a, b)) = classic::get_sel(ed.hwnd) else { return false };
        let u = |from: u32, to: u32| w.raw_units(from, to).map(|v| v.len());
        let pos = |r: u32| -> Option<usize> { if r >= caret { Some(a + u(caret, r)?) } else { a.checked_sub(u(r, caret)?) } };
        let (Some(su), Some(eu)) = (pos(rs), pos(re)) else { return false };
        // What the control holds there.
        let Some((full, ..)) = classic::read_all(ed) else { return false };
        if su > eu || eu > full.len() || normalize_units(&full[su..eu]).text != expect {
            self.diag.fact("replace: the control's text is not what was read");
            return false;
        }
        let word_u = word.encode_utf16().count();
        if !classic::set_sel(ed.hwnd, su, eu) || !classic::replace_sel(ed.hwnd, word) {
            return false;
        }
        // The caret keeps its place in relation to the text after the stretch (a caret inside it goes to the end of the word).
        let new_caret = if a >= eu && b == a { a + word_u - (eu - su) } else { su + word_u };
        classic::set_sel(ed.hwnd, new_caret, new_caret);
        true
    }

    /// (2) A TextPattern range, selected and typed over.
    fn replace_by_range(&self, id: u64, start: usize, end: usize, word: &str, expect: &str) -> bool {
        let Some(ctx) = self.ctx.as_ref() else { return false };
        let w = &ctx.window;
        if !w.picked.text.is_empty() {
            return false;
        }
        let Some(range) = self.range_for(id, start, end, Some(expect)) else {
            self.diag.fact("replace: the range was not found");
            return false;
        };
        // SAFETY: COM call on a range we hold.
        if let Err(e) = unsafe { range.Select() } {
            self.diag.fact(&format!("replace: Select failed {}", crate::win::com::hr(&e)));
            return false;
        }
        if !self.selection_is(expect) {
            self.diag.fact("replace: the selection did not take");
            return false;
        }
        // Where the caret was: `k` characters after the stretch's end, when the stretch ended at or before it.
        let caret_byte = w.before.text.len();
        let k = if end <= caret_byte { w.before.text[end..].chars().count() } else { 0 };
        if self.expired() {
            self.diag.fact("replace: too late, nothing typed");
            return false;
        }
        let mut inputs = input::text_inputs(word);
        inputs.extend(input::rights(k));
        input::send_clean(&inputs).is_ok()
    }

    /// Whether the selection of the focused box holds `expect` (waits a moment for a program that is slow to apply it).
    fn selection_is(&self, expect: &str) -> bool {
        let Some(tp) = self.current_text_pattern() else { return false };
        let t0 = Instant::now();
        loop {
            // SAFETY: COM calls on a pattern and a range this thread holds.
            let got =
                unsafe {
                    tp.GetSelection().ok().filter(|a| a.Length().unwrap_or(0) == 1).and_then(|a| a.GetElement(0).ok()).and_then(
                        |r: IUIAutomationTextRange| r.GetText((expect.len() * 2 + 64) as i32).ok().map(|b| normalize_units(&b).text),
                    )
                };
            if got.as_deref() == Some(expect) {
                return true;
            }
            if t0.elapsed() >= SELECT_WAIT {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn current_text_pattern(&self) -> Option<IUIAutomationTextPattern> {
        use windows::Win32::UI::Accessibility::UIA_TextPatternId;
        // SAFETY: COM calls on the automation object this thread owns.
        unsafe { self.auto.GetFocusedElement().ok()?.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok() }
    }

    /// (3) Backspaces over the stretch and what stands between it and the caret, then the word and that text again.
    fn replace_by_backspaces(&self, start: usize, end: usize, word: &str) -> bool {
        let Some(ctx) = self.ctx.as_ref() else { return false };
        let w = &ctx.window;
        let before = &w.before.text;
        if !w.picked.text.is_empty() || end > before.len() || start > end {
            return false;
        }
        let (stretch, after) = (&before[start..end], &before[end..]);
        let simple = |s: &str| {
            s.chars().all(|c| {
                c != '\n' && (c as u32) < 0x300 || c.is_alphanumeric() && (c as u32) <= 0xFFFF && !(0x300..=0x36F).contains(&(c as u32))
            })
        };
        if after.chars().count() > BACKSPACE_AFTER_MAX || !simple(stretch) || !simple(after) || w.before.has_object(0, w.before.chars()) {
            return false;
        }
        if self.expired() {
            return false;
        }
        let mut inputs = input::backspaces(stretch.chars().count() + after.chars().count());
        inputs.extend(input::text_inputs(word));
        inputs.extend(input::text_inputs(after));
        input::send_clean(&inputs).is_ok()
    }
}
