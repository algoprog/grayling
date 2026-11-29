//! A classic control's line as GDI measures it, so that the grey text can stand on the baseline the control's own text stands on.
//!
//! An Edit control (Notepad, WinForms' text boxes) and the RichEdit family draw with GDI: the font is made at a whole number of pixels
//! (`-MulDiv(points, dpi, 72)`), and the text stands on the top of the line plus the font's `tmAscent`, which is not the ascent that
//! DirectWrite finds in the same font (hinting and the Windows metrics differ by a pixel or three). The control's font comes from
//! `WM_GETFONT` and `GetObject` when Windows lets us (a GDI handle of another program); else it is made here from the family and size the
//! program told UI Automation, at the same whole pixels.

use crate::layout::LineFont;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    CreateFontIndirectW, DeleteObject, GetDC, GetObjectW, GetTextMetricsW, HGDIOBJ, LOGFONTW, ReleaseDC, SelectObject, TEXTMETRICW,
};

/// `WM_GETFONT`: the control's font (an `HFONT`, or 0 for the system's).
const WM_GETFONT: u32 = 0x0031;

/// The line of a font as GDI makes it.
pub fn line_of(lf: &LOGFONTW) -> Option<LineFont> {
    let mut tm = TEXTMETRICW::default();
    // SAFETY: a font is made from a filled-in LOGFONTW, selected into the screen's DC, measured and put back and deleted, and the DC
    // released; every handle is used on this thread only.
    let ok = unsafe {
        let font = CreateFontIndirectW(lf);
        if font.is_invalid() {
            return None;
        }
        let dc = GetDC(None);
        let old = SelectObject(dc, font.into());
        let ok = GetTextMetricsW(dc, &mut tm).as_bool();
        SelectObject(dc, old);
        ReleaseDC(None, dc);
        let _ = DeleteObject(HGDIOBJ(font.0));
        ok
    };
    // The em is the cell without the internal leading: what the font was asked for in pixels.
    (ok && tm.tmHeight > 0 && tm.tmAscent > 0).then(|| LineFont {
        em: f64::from(tm.tmHeight - tm.tmInternalLeading).max(1.0),
        ascent: f64::from(tm.tmAscent),
        height: f64::from(tm.tmHeight),
    })
}

/// The font a program told UI Automation (`family`, `em_px` physical pixels), made the way a control makes its own: at whole pixels.
pub fn line_from_family(family: &str, em_px: f64) -> Option<LineFont> {
    let mut lf = LOGFONTW { lfHeight: -(em_px.round() as i32).max(1), lfWeight: 400, ..Default::default() };
    for (i, u) in family.encode_utf16().take(31).enumerate() {
        lf.lfFaceName[i] = u;
    }
    line_of(&lf)
}

/// The control's own font, if it says (`WM_GETFONT`, then `GetObject` on that handle: not every Windows gives another program's), and what
/// happened, for a fact.
pub fn control_logfont(hwnd: HWND) -> (Option<LOGFONTW>, String) {
    let Some(h) = crate::win::com::send_plain(hwnd, WM_GETFONT, 0, 0, 120) else { return (None, "WM_GETFONT did not answer".into()) };
    if h == 0 {
        return (None, "WM_GETFONT gave no font (the system's)".into());
    }
    let mut lf = LOGFONTW::default();
    // SAFETY: GetObjectW writes at most the size we give into `lf`; a handle that is not a font of ours or is stale gives 0.
    let n = unsafe { GetObjectW(HGDIOBJ(h as *mut _), std::mem::size_of::<LOGFONTW>() as i32, Some(&mut lf as *mut LOGFONTW as *mut _)) };
    if n > 0 && lf.lfHeight != 0 { (Some(lf), String::new()) } else { (None, format!("GetObject({h:#x}) gave {n}")) }
}

/// The face name of a LOGFONTW.
pub fn face(lf: &LOGFONTW) -> String {
    let n = lf.lfFaceName.iter().position(|&c| c == 0).unwrap_or(lf.lfFaceName.len());
    String::from_utf16_lossy(&lf.lfFaceName[..n])
}
