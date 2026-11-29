//! Classic edit controls by messages: `Edit` and the RichEdit family. Only messages that Windows marshals between processes are used
//! (those below `WM_USER`: `WM_GETTEXT`, `EM_GETSEL`, `EM_SETSEL`, `EM_REPLACESEL`); `EM_EXGETSEL` and the other `WM_USER` ones carry
//! pointers that would be read in the other program's address space, so they are not sent (notes-windows.md). Every send has a time limit
//! and aborts for a hung program. Buffers that a timed-out send may still write to are leaked, not freed.

use crate::win::com::{send_plain, send_timeout};
use crate::win::read::EditWindow;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{ES_READONLY, GWL_STYLE, GetClassNameW, GetWindowLongPtrW, WM_GETTEXT, WM_GETTEXTLENGTH};

pub const EM_GETSEL: u32 = 0x00B0;
pub const EM_SETSEL: u32 = 0x00B1;
pub const EM_POSFROMCHAR: u32 = 0x00D6;
pub const EM_REPLACESEL: u32 = 0x00C2;
/// Longest text read from a control, in UTF-16 units.
pub const READ_MAX: usize = 200_000;
const LIMIT_MS: u32 = 120;

/// `Some(false)` for an `Edit`, `Some(true)` for a RichEdit (any version), `None` for any other class.
pub fn edit_kind(class: &str) -> Option<bool> {
    let c = class.to_ascii_lowercase();
    // `Edit`, and the classes made from it: WinForms' `WindowsForms10.EDIT.app...` and `WindowsForms10.RichEdit20W...`.
    if c == "edit" || c.contains(".edit.") {
        Some(false)
    } else if c.starts_with("richedit") || c.contains("richedit") {
        Some(true)
    } else {
        None
    }
}

/// Whether the class draws its text with GDI (`Edit`, WinForms' text boxes, RichEdit up to 5.0), not with DirectWrite (`RichEditD2DPT`, the new
/// Notepad's).
pub fn draws_with_gdi(class: &str) -> bool {
    edit_kind(class).is_some() && !class.to_ascii_lowercase().contains("d2d")
}

pub fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: the buffer is 128 units and the call writes at most that many.
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// The control as something that takes edit messages, if its class says so.
pub fn edit_window(hwnd: HWND) -> Option<EditWindow> {
    edit_kind(&class_of(hwnd)).map(|rich| EditWindow { hwnd, rich })
}

/// Whether an edit control has the read-only style (the style is read from the window's data: no message is sent to the program).
pub fn is_read_only(hwnd: HWND) -> bool {
    if edit_kind(&class_of(hwnd)).is_none() {
        return false;
    }
    // SAFETY: GetWindowLongPtrW reads the style of a window handle; a bad handle gives 0.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
    style & (ES_READONLY as isize) != 0
}

/// `EM_GETSEL`: the start and the end of the selection, in UTF-16 units of the control's text.
pub fn get_sel(hwnd: HWND) -> Option<(usize, usize)> {
    let buf: Box<[u32; 2]> = Box::new([u32::MAX; 2]);
    let p = Box::into_raw(buf);
    // SAFETY: `p` points to two u32 on the heap; EM_GETSEL writes the start and the end through its two pointers. The box is freed
    // below only when the send was answered; after a timeout the program might still write, so it is leaked.
    let r = unsafe { send_timeout(hwnd, EM_GETSEL, p as usize, (p as usize + 4) as isize, LIMIT_MS) };
    r?;
    // SAFETY: the send was answered: nothing writes to `p` any more, and it came from Box::into_raw above.
    let v = unsafe { *Box::from_raw(p) };
    (v[0] != u32::MAX && v[1] != u32::MAX && v[0] <= v[1]).then_some((v[0] as usize, v[1] as usize))
}

/// The whole text of the control (up to [`READ_MAX`] units) and its selection.
pub fn read_all(ed: EditWindow) -> Option<(Vec<u16>, usize, usize)> {
    let len = send_plain(ed.hwnd, WM_GETTEXTLENGTH, 0, 0, LIMIT_MS)?;
    if len > READ_MAX {
        return None;
    }
    let mut buf = vec![0u16; len + 1].into_boxed_slice();
    let p = buf.as_mut_ptr();
    // SAFETY: `p` is the buffer of `len + 1` units that WM_GETTEXT fills; it is leaked (below) when the send is not answered.
    let n = match unsafe { send_timeout(ed.hwnd, WM_GETTEXT, len + 1, p as isize, LIMIT_MS) } {
        Some(n) => n,
        None => {
            std::mem::forget(buf);
            return None;
        }
    };
    let text = buf[..n.min(len)].to_vec();
    let (s, e) = get_sel(ed.hwnd)?;
    if rich_unsure(ed, &text, e) {
        return None;
    }
    Some((text, s, e))
}

/// A RichEdit counts a line end as one character (`\r`) while its text may be given with `\r\n`: positions are not trusted past the
/// first one (notes-windows.md).
pub fn rich_unsure(ed: EditWindow, text: &[u16], upto: usize) -> bool {
    ed.rich && text.iter().take(upto.max(1)).any(|&u| u == 0x0D || u == 0x0A)
}

pub fn set_sel(hwnd: HWND, start: usize, end: usize) -> bool {
    send_plain(hwnd, EM_SETSEL, start, end as isize, LIMIT_MS).is_some()
}

/// `EM_POSFROMCHAR` of an `Edit` control: where a character stands, in the control's client coordinates (the top left of it).
pub fn pos_from_char(hwnd: HWND, index: usize) -> Option<(i32, i32)> {
    let r = send_plain(hwnd, EM_POSFROMCHAR, index, 0, LIMIT_MS)?;
    if r == usize::MAX || r as u32 == u32::MAX {
        return None;
    }
    Some((i32::from((r & 0xFFFF) as u16 as i16), i32::from(((r >> 16) & 0xFFFF) as u16 as i16)))
}

/// `EM_REPLACESEL` with undo: puts `word` in place of the selection.
pub fn replace_sel(hwnd: HWND, word: &str) -> bool {
    let w: Box<[u16]> = word.encode_utf16().chain(std::iter::once(0)).collect();
    let p = Box::into_raw(w);
    // SAFETY: `p` points to the NUL-terminated text on the heap, which EM_REPLACESEL reads (the system marshals it for the other
    // program). Freed only when answered; after a timeout it is leaked, since the program may still read it.
    let r = unsafe { send_timeout(hwnd, EM_REPLACESEL, 1, (p as *mut u16) as isize, LIMIT_MS) };
    if r.is_some() {
        // SAFETY: answered: the program is done with the text, and `p` came from Box::into_raw above.
        drop(unsafe { Box::from_raw(p) });
    }
    r.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes() {
        assert_eq!(edit_kind("Edit"), Some(false));
        assert_eq!(edit_kind("RICHEDIT50W"), Some(true));
        assert_eq!(edit_kind("RichEditD2DPT"), Some(true));
        assert_eq!(edit_kind("Chrome_RenderWidgetHostHWND"), None);
        assert_eq!(edit_kind("TextBox"), None);
        assert!(draws_with_gdi("Edit") && draws_with_gdi("RICHEDIT50W") && draws_with_gdi("WindowsForms10.EDIT.app.0.1"));
        assert!(!draws_with_gdi("RichEditD2DPT") && !draws_with_gdi("Chrome_RenderWidgetHostHWND"));
        assert_eq!(edit_kind("WindowsForms10.EDIT.app.0.34f5582_r7_ad1"), Some(false));
        assert_eq!(edit_kind("WindowsForms10.RichEdit20W.app.0.1"), Some(true));
    }
}
