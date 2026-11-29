//! The overlay: what shows over the program's text box, drawn on a thread of its own.
//!
//! Three layered windows (grey text, the chip, the underlines of marks) with `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST |
//! WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`: the mouse goes through them, they never take the focus, and they have no taskbar button. Each is
//! drawn with Direct2D and DirectWrite into a 32-bit premultiplied DIB (a DC render target) and put on the screen with
//! `UpdateLayeredWindow`, which moves, resizes and repaints in one call, so nothing flickers. Text is anti-aliased in grey scale (a
//! layered window has no ClearType). `SetWindowDisplayAffinity` is **not** used: nothing here hides from a screen recorder.
//!
//! The loop's thread hands over a [`Frame`] (the newest replaces one that was not drawn yet) and a message wakes this thread.

use crate::diag::{Diag, Problem};
use crate::layout::{self, NEXT_DIM, diff_parts, grey_span, grey_top, scale_of, underline};
use crate::win::com::{hr, wide};
use grayling_app::system::{Font, Rect};
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_LINE_METRICS, DWRITE_READING_DIRECTION_RIGHT_TO_LEFT, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    ReleaseDC, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_TOPMOST, MSG, PostThreadMessageW, RegisterClassExW,
    SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA,
    UpdateLayeredWindow, WM_APP, WM_MOUSEACTIVATE, WM_NCHITTEST, WM_QUIT, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{IUnknown, Interface, PCWSTR};

const WM_FRAME: u32 = WM_APP + 10;

/// The grey text: the rest of the word and the next one, after the caret (before it for text that runs right to left).
#[derive(Clone, PartialEq)]
pub struct GreyDraw {
    pub word: String,
    pub next: String,
    pub caret: Rect,
    pub bounds: Option<Rect>,
    pub font: Option<Font>,
    /// Times the program's font size.
    pub size: f64,
    pub rtl: bool,
}

/// A chip: a word with the letters that differ from what was typed in strong type, and the key that takes it.
#[derive(Clone, PartialEq)]
pub struct ChipDraw {
    pub typed: String,
    pub word: String,
    /// "Tab" (or the key set in the settings), shown as a key cap.
    pub cap: Option<String>,
    /// What the chip points at: the word, or the caret.
    pub anchor: Rect,
    /// A suggestion of the middle of a text: the whole word is strong-free (no diff).
    pub plain: bool,
}

#[derive(Clone, PartialEq, Default)]
pub struct Frame {
    pub grey: Option<GreyDraw>,
    pub chip: Option<ChipDraw>,
    /// The words typed wrong, one rectangle for each line.
    pub marks: Vec<Rect>,
    pub opacity: f64,
}

/// Counts only: a frame holds words that were typed.
impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Frame(grey: {}, chip: {}, marks: {})", self.grey.is_some(), self.chip.is_some(), self.marks.len())
    }
}

/// Where the overlay's windows are now, in physical pixels (`None`: hidden).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Placed {
    pub grey: Option<Rect>,
    pub chip: Option<Rect>,
    pub marks: Option<Rect>,
}

/// What the loop's thread holds of the overlay.
pub struct Overlay {
    slot: Arc<Mutex<Option<Frame>>>,
    thread_id: Arc<AtomicU32>,
    placed: Arc<Mutex<Placed>>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Overlay {
    pub fn start(diag: Diag) -> Result<Overlay, String> {
        let slot = Arc::new(Mutex::new(None));
        let thread_id = Arc::new(AtomicU32::new(0));
        let placed = Arc::new(Mutex::new(Placed::default()));
        let (rtx, rrx) = channel::<Result<(), String>>();
        let (s2, t2, p2) = (slot.clone(), thread_id.clone(), placed.clone());
        let join = std::thread::Builder::new()
            .name("grayling-overlay".into())
            .spawn(move || {
                if catch_unwind(AssertUnwindSafe(|| run(diag, s2, t2, p2, rtx.clone()))).is_err() {
                    let _ = rtx.send(Err("the overlay thread panicked".into()));
                }
            })
            .map_err(|e| e.to_string())?;
        match rrx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Overlay { slot, thread_id, placed, join: Some(join) }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the overlay thread did not start in 5 s".into()),
        }
    }

    /// Draws `frame` (an empty one hides everything). Returns at once.
    pub fn show(&self, frame: Frame) {
        *self.slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(frame);
        let t = self.thread_id.load(Ordering::SeqCst);
        // SAFETY: PostThreadMessageW with a thread id and plain integers; a thread that is gone makes it fail, which is fine.
        unsafe {
            let _ = PostThreadMessageW(t, WM_FRAME, WPARAM(0), LPARAM(0));
        }
    }

    /// The cell that says where the windows were last put (shared with the thread that puts them).
    pub fn placed_cell(&self) -> Arc<Mutex<Placed>> {
        self.placed.clone()
    }

    /// Where the windows were last put.
    pub fn placed(&self) -> Placed {
        *self.placed.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn stop(&mut self) {
        self.show(Frame::default());
        let t = self.thread_id.load(Ordering::SeqCst);
        // SAFETY: as above.
        unsafe {
            let _ = PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        if self.join.is_some() {
            self.stop();
        }
    }
}

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(-1),    // HTTRANSPARENT
        WM_MOUSEACTIVATE => LRESULT(3), // MA_NOACTIVATE
        // SAFETY: DefWindowProcW with the arguments we were called with.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// One layered window with the DIB it is drawn from.
struct Surface {
    hwnd: HWND,
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut c_void,
    cap: (i32, i32),
    visible: bool,
}

impl Surface {
    fn new(inst: HINSTANCE, class: &[u16]) -> Result<Surface, windows::core::Error> {
        // SAFETY: window and DC creation with valid arguments; each is released in Drop.
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                PCWSTR(class.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(inst),
                None,
            )?;
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            Ok(Surface {
                hwnd,
                dc,
                bmp: HBITMAP::default(),
                old: HGDIOBJ::default(),
                bits: std::ptr::null_mut(),
                cap: (0, 0),
                visible: false,
            })
        }
    }

    /// A DIB at least `w` by `h` selected into the DC (made larger in steps of 64, so that it is not remade for each word).
    fn ensure(&mut self, w: i32, h: i32) -> bool {
        if !self.bmp.is_invalid() && self.cap.0 >= w && self.cap.1 >= h {
            return true;
        }
        let (cw, ch) = (((w + 63) / 64 * 64).max(64), ((h + 15) / 16 * 16).max(32));
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: cw,
                biHeight: -ch, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: CreateDIBSection with a filled-in BITMAPINFO and a valid out-pointer; the old bitmap is selected out and deleted once.
        unsafe {
            let Ok(bmp) = CreateDIBSection(Some(self.dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else { return false };
            if !self.bmp.is_invalid() {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.bmp.into());
            }
            self.old = SelectObject(self.dc, bmp.into());
            self.bmp = bmp;
            self.bits = bits;
            self.cap = (cw, ch);
        }
        true
    }

    /// Puts the DIB's top-left `w` by `h` on the screen at `x`, `y`.
    fn present(&mut self, x: i32, y: i32, w: i32, h: i32) -> bool {
        let (pt, size, src) = (POINT { x, y }, SIZE { cx: w, cy: h }, POINT { x: 0, y: 0 });
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        // SAFETY: UpdateLayeredWindow with pointers to locals that outlive the call, our window and our memory DC.
        unsafe {
            let ok = UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&pt),
                Some(&size),
                Some(self.dc),
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok();
            if ok && !self.visible {
                let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                self.visible = true;
            }
            ok
        }
    }

    fn hide(&mut self) {
        if self.visible {
            // SAFETY: hides our own window.
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: releases what `new` and `ensure` made, once.
        unsafe {
            if !self.bmp.is_invalid() {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.bmp.into());
            }
            let _ = DeleteDC(self.dc);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn color(rgb: [u8; 3], a: f64) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: f32::from(rgb[0]) / 255.0, g: f32::from(rgb[1]) / 255.0, b: f32::from(rgb[2]) / 255.0, a: a.clamp(0.0, 1.0) as f32 }
}

fn rect_f(l: f64, t: f64, r: f64, b: f64) -> D2D_RECT_F {
    D2D_RECT_F { left: l as f32, top: t as f32, right: r as f32, bottom: b as f32 }
}

/// Whether apps are drawn dark (Settings → Personalization → Colors → "Choose your default app mode").
fn apps_dark() -> bool {
    let mut v = 1u32;
    let mut n = 4u32;
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide("AppsUseLightTheme");
    // SAFETY: RegGetValueW with NUL-terminated names and a 4-byte buffer for a DWORD.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut c_void),
            Some(&mut n),
        )
    };
    r.0 == 0 && v == 0
}

struct Text {
    layout: IDWriteTextLayout,
    w: f64,
    h: f64,
    /// From the top of the layout to its baseline.
    baseline: f64,
}

struct Renderer {
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    rt: Option<ID2D1DCRenderTarget>,
    grey: Surface,
    chip: Surface,
    marks: Surface,
    diag: Diag,
    placed: Arc<Mutex<Placed>>,
    dark: (Instant, bool),
}

impl Renderer {
    fn dark(&mut self) -> bool {
        if self.dark.0.elapsed() > Duration::from_secs(2) {
            self.dark = (Instant::now(), apps_dark());
        }
        self.dark.1
    }

    fn target(&mut self) -> Option<ID2D1DCRenderTarget> {
        if self.rt.is_none() {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            // SAFETY: COM call with a filled-in properties structure.
            match unsafe { self.d2d.CreateDCRenderTarget(&props) } {
                Ok(rt) => {
                    // SAFETY: COM call on the target we just made.
                    unsafe { rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
                    self.rt = Some(rt);
                }
                Err(e) => {
                    self.diag.problem(Problem::Overlay { what: "render target", code: e.code().0 });
                    return None;
                }
            }
        }
        self.rt.clone()
    }

    fn text(&self, s: &str, family: &str, px: f64, weight_strong: Option<(usize, usize)>, rtl: bool) -> Option<Text> {
        let fam = wide(family);
        let u: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: COM calls on the DirectWrite factory with NUL-terminated names and a text slice that outlives them.
        unsafe {
            let fmt = self
                .dw
                .CreateTextFormat(
                    PCWSTR(fam.as_ptr()),
                    None::<&IDWriteFontCollection>,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    px as f32,
                    windows::core::w!("en-us"),
                )
                .ok()?;
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            if rtl {
                let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT);
            }
            let layout = self.dw.CreateTextLayout(&u, &fmt, 8192.0, (px * 4.0) as f32).ok()?;
            if let Some((a, b)) = weight_strong {
                let _ = layout
                    .SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_RANGE { startPosition: a as u32, length: (b - a) as u32 });
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            let mut lines = [DWRITE_LINE_METRICS::default(); 1];
            let mut count = 0u32;
            let baseline = match layout.GetLineMetrics(Some(&mut lines), &mut count) {
                Ok(()) | Err(_) if count > 0 && lines[0].baseline > 0.0 => f64::from(lines[0].baseline),
                _ => px * 1.0,
            };
            Some(Text { layout, w: f64::from(m.widthIncludingTrailingWhitespace.max(m.width)), h: f64::from(m.height), baseline })
        }
    }

    /// Draws into the surface `which` (0 grey, 1 chip, 2 marks) of size `w` by `h` and puts it at `x`, `y`.
    fn paint(&mut self, which: u8, x: i32, y: i32, w: i32, h: i32, draw: impl FnOnce(&ID2D1DCRenderTarget)) -> bool {
        let Some(rt) = self.target() else { return false };
        let surf = match which {
            0 => &mut self.grey,
            1 => &mut self.chip,
            _ => &mut self.marks,
        };
        if !surf.ensure(w, h) {
            return false;
        }
        let area = RECT { left: 0, top: 0, right: w, bottom: h };
        // SAFETY: COM calls on the render target, bound to our memory DC whose bitmap is at least `w` by `h`.
        let ended = unsafe {
            if rt.BindDC(surf.dc, &area).is_err() {
                return false;
            }
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            draw(&rt);
            rt.EndDraw(None, None)
        };
        if let Err(e) = ended {
            self.diag.fact(&format!("overlay draw failed {}", hr(&e)));
            self.rt = None; // D2DERR_RECREATE_TARGET and the like: a new target next time
            return false;
        }
        let surf = match which {
            0 => &mut self.grey,
            1 => &mut self.chip,
            _ => &mut self.marks,
        };
        surf.present(x, y, w, h)
    }

    fn draw_grey(&mut self, g: &GreyDraw, opacity: f64, dark: bool) -> Option<Rect> {
        let px = layout::font_px(g.font.as_ref(), g.caret.h, g.size);
        let family = g.font.as_ref().and_then(|f| f.family.clone()).unwrap_or_else(|| "Segoe UI".into());
        let all = format!("{}{}", g.word, g.next);
        if all.is_empty() {
            return None;
        }
        let t = self.text(&all, &family, px, None, g.rtl)?;
        let (left, vis_w) = grey_span(g.caret.x, t.w, g.rtl, g.bounds.as_ref())?;
        let top = grey_top(&g.caret, t.baseline, t.h, px);
        let (w, h) = (vis_w.ceil() as i32 + 1, t.h.ceil() as i32 + 1);
        let rgb = layout::text_rgb(g.font.as_ref(), dark);
        let a = opacity.clamp(0.1, 1.0);
        let (word_u, next_u) = (g.word.encode_utf16().count() as u32, g.next.encode_utf16().count() as u32);
        let origin_x = if g.rtl { vis_w - t.w } else { 0.0 };
        let (rx, ry) = (left.round() as i32, top.round() as i32);
        let ok = self.paint(0, rx, ry, w, h, |rt| {
            // SAFETY: COM calls on the render target inside BeginDraw/EndDraw, with brushes and a layout we hold.
            unsafe {
                let Ok(main) = rt.CreateSolidColorBrush(&color(rgb, a), None) else { return };
                if next_u > 0
                    && let Ok(dim) = rt.CreateSolidColorBrush(&color(rgb, a * NEXT_DIM), None)
                    && let Ok(u) = dim.cast::<IUnknown>()
                {
                    let _ = t.layout.SetDrawingEffect(&u, DWRITE_TEXT_RANGE { startPosition: word_u, length: next_u });
                }
                rt.PushAxisAlignedClip(&rect_f(0.0, 0.0, f64::from(w), f64::from(h)), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                rt.DrawTextLayout(windows_numerics::Vector2 { X: origin_x as f32, Y: 0.0 }, &t.layout, &main, D2D1_DRAW_TEXT_OPTIONS_NONE);
                rt.PopAxisAlignedClip();
            }
        });
        ok.then(|| Rect::new(f64::from(rx), f64::from(ry), f64::from(w), f64::from(h)))
    }

    fn draw_chip(&mut self, c: &ChipDraw, dark: bool) -> Option<Rect> {
        let (work, dpi) = monitor_at(c.anchor.x + c.anchor.w / 2.0, c.anchor.y + c.anchor.h / 2.0);
        let s = scale_of(dpi);
        let px = 13.0 * s;
        let (pre, mid, post) = if c.plain { (c.word.clone(), String::new(), String::new()) } else { diff_parts(&c.typed, &c.word) };
        let all = format!("{pre}{mid}{post}");
        let a = pre.encode_utf16().count();
        let b = a + mid.encode_utf16().count();
        let word = self.text(&all, "Segoe UI", px, (b > a).then_some((a, b)), false)?;
        let cap = match &c.cap {
            Some(k) => Some(self.text(k, "Segoe UI", px * 0.8, None, false)?),
            None => None,
        };
        let (pad_x, pad_y, gap) = (9.0 * s, 5.0 * s, 8.0 * s);
        let cap_box = cap.as_ref().map(|k| (k.w + 10.0 * s, k.h + 3.0 * s));
        let inner_h = word.h.max(cap_box.map_or(0.0, |c| c.1));
        let (cw, ch) = (pad_x * 2.0 + word.w + cap_box.map_or(0.0, |c| gap + c.0), pad_y * 2.0 + inner_h);
        let (ox, oy) = geom_origin(&c.anchor, (cw + 2.0, ch + 2.0), &work);
        let (w, h) = (cw.ceil() as i32 + 2, ch.ceil() as i32 + 2);
        let (bg, border, fg, cap_bg) = if dark {
            (color([44, 44, 48], 0.96), color([255, 255, 255], 0.22), color([240, 240, 240], 1.0), color([255, 255, 255], 0.16))
        } else {
            (color([252, 252, 253], 0.97), color([0, 0, 0], 0.22), color([28, 28, 30], 1.0), color([0, 0, 0], 0.08))
        };
        let ok = self.paint(1, ox.round() as i32, oy.round() as i32, w, h, |rt| {
            // SAFETY: COM calls on the render target inside BeginDraw/EndDraw, with brushes and layouts we hold.
            unsafe {
                let (Ok(bgb), Ok(bob), Ok(fgb), Ok(cpb)) = (
                    rt.CreateSolidColorBrush(&bg, None),
                    rt.CreateSolidColorBrush(&border, None),
                    rt.CreateSolidColorBrush(&fg, None),
                    rt.CreateSolidColorBrush(&cap_bg, None),
                ) else {
                    return;
                };
                let body =
                    D2D1_ROUNDED_RECT { rect: rect_f(1.0, 1.0, 1.0 + cw, 1.0 + ch), radiusX: (7.0 * s) as f32, radiusY: (7.0 * s) as f32 };
                rt.FillRoundedRectangle(&body, &bgb);
                rt.DrawRoundedRectangle(&body, &bob, 1.0, None);
                rt.DrawTextLayout(
                    windows_numerics::Vector2 { X: (1.0 + pad_x) as f32, Y: (1.0 + (ch - word.h) / 2.0) as f32 },
                    &word.layout,
                    &fgb,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                if let (Some(k), Some((kw, kh))) = (&cap, cap_box) {
                    let kx = 1.0 + pad_x + word.w + gap;
                    let ky = 1.0 + (ch - kh) / 2.0;
                    let r =
                        D2D1_ROUNDED_RECT { rect: rect_f(kx, ky, kx + kw, ky + kh), radiusX: (4.0 * s) as f32, radiusY: (4.0 * s) as f32 };
                    rt.FillRoundedRectangle(&r, &cpb);
                    rt.DrawTextLayout(
                        windows_numerics::Vector2 { X: (kx + 5.0 * s) as f32, Y: (ky + 1.5 * s) as f32 },
                        &k.layout,
                        &fgb,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
            }
        });
        ok.then(|| Rect::new(ox.round(), oy.round(), f64::from(w), f64::from(h)))
    }

    fn draw_marks(&mut self, marks: &[Rect]) -> Option<Rect> {
        let (_, dpi) = monitor_at(marks[0].x, marks[0].y);
        let s = scale_of(dpi);
        let lines: Vec<Rect> = marks.iter().map(|r| underline(r, s)).collect();
        let u = lines.iter().skip(1).fold(lines[0], |a, b| crate::geom::union(&a, b));
        let pad = 3.0 * s;
        let (x, y) = ((u.x - pad).floor(), (u.y - pad).floor());
        let (w, h) = ((u.w + 2.0 * pad).ceil() as i32 + 1, (u.h + 2.0 * pad).ceil() as i32 + 1);
        if w > 4000 || h > 4000 {
            return None;
        }
        let red = color([226, 64, 64], 0.95);
        let ok = self.paint(2, x as i32, y as i32, w, h, |rt| {
            // SAFETY: COM calls on the render target inside BeginDraw/EndDraw.
            unsafe {
                let Ok(brush) = rt.CreateSolidColorBrush(&red, None) else { return };
                draw_squiggles(rt, &brush, &lines, (x, y), s);
            }
        });
        ok.then(|| Rect::new(x, y, f64::from(w), f64::from(h)))
    }

    fn apply(&mut self, f: &Frame) {
        let dark = self.dark();
        let mut placed = Placed::default();
        if let Some(g) = &f.grey {
            placed.grey = self.draw_grey(g, f.opacity, dark)
        }
        if placed.grey.is_none() {
            self.grey.hide();
        }
        if let Some(c) = &f.chip {
            placed.chip = self.draw_chip(c, dark)
        }
        if placed.chip.is_none() {
            self.chip.hide();
        }
        if !f.marks.is_empty() {
            placed.marks = self.draw_marks(&f.marks);
        }
        if placed.marks.is_none() {
            self.marks.hide();
        }
        *self.placed.lock().unwrap_or_else(|p| p.into_inner()) = placed;
    }
}

/// A zigzag under each line.
///
/// # Safety
/// Must be called between `BeginDraw` and `EndDraw` of `rt`.
unsafe fn draw_squiggles(rt: &ID2D1DCRenderTarget, brush: &ID2D1SolidColorBrush, lines: &[Rect], origin: (f64, f64), s: f64) {
    let step = 3.0 * s;
    let amp = 1.5 * s;
    for r in lines {
        let (x0, y0) = (r.x - origin.0, r.y - origin.1 + r.h / 2.0);
        let mut x = x0;
        let mut up = true;
        while x < x0 + r.w {
            let nx = (x + step).min(x0 + r.w);
            let (ya, yb) = if up { (y0 + amp, y0 - amp) } else { (y0 - amp, y0 + amp) };
            // SAFETY: the caller is inside BeginDraw/EndDraw.
            unsafe {
                rt.DrawLine(
                    windows_numerics::Vector2 { X: x as f32, Y: ya as f32 },
                    windows_numerics::Vector2 { X: nx as f32, Y: yb as f32 },
                    brush,
                    (1.2 * s) as f32,
                    None,
                );
            }
            x = nx;
            up = !up;
        }
    }
}

fn geom_origin(anchor: &Rect, size: (f64, f64), work: &Rect) -> (f64, f64) {
    crate::geom::chip_origin(anchor, size, work)
}

/// The work area of the monitor at a point, and its DPI.
fn monitor_at(x: f64, y: f64) -> (Rect, u32) {
    // SAFETY: monitor queries with plain values and a filled-in MONITORINFO.
    unsafe {
        let hm = MonitorFromPoint(POINT { x: x as i32, y: y as i32 }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let work = if GetMonitorInfoW(hm, &mut mi).as_bool() {
            Rect::new(
                mi.rcWork.left as f64,
                mi.rcWork.top as f64,
                (mi.rcWork.right - mi.rcWork.left) as f64,
                (mi.rcWork.bottom - mi.rcWork.top) as f64,
            )
        } else {
            Rect::new(0.0, 0.0, 1920.0, 1080.0)
        };
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(hm, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (work, dx.max(48))
    }
}

fn run(
    diag: Diag,
    slot: Arc<Mutex<Option<Frame>>>,
    thread_id: Arc<AtomicU32>,
    placed: Arc<Mutex<Placed>>,
    ready: Sender<Result<(), String>>,
) {
    // SAFETY: thread set-up and window class registration, with values that outlive the calls.
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        thread_id.store(windows::Win32::System::Threading::GetCurrentThreadId(), Ordering::SeqCst);
        let inst: HINSTANCE = GetModuleHandleW(PCWSTR::null()).map(|m| m.into()).unwrap_or_default();
        let class = wide("GraylingOverlay");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(overlay_proc),
            hInstance: inst,
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let d2d = match D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) {
            Ok(f) => f,
            Err(e) => {
                diag.problem(Problem::Overlay { what: "Direct2D", code: e.code().0 });
                let _ = ready.send(Err(format!("Direct2D: {}", hr(&e))));
                return;
            }
        };
        let dw = match DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) {
            Ok(f) => f,
            Err(e) => {
                diag.problem(Problem::Overlay { what: "DirectWrite", code: e.code().0 });
                let _ = ready.send(Err(format!("DirectWrite: {}", hr(&e))));
                return;
            }
        };
        let mk = || Surface::new(inst, &class);
        let (grey, chip, marks) = match (mk(), mk(), mk()) {
            (Ok(a), Ok(b), Ok(c)) => (a, b, c),
            (Err(e), ..) | (_, Err(e), _) | (_, _, Err(e)) => {
                diag.problem(Problem::Overlay { what: "window", code: e.code().0 });
                let _ = ready.send(Err(format!("overlay window: {}", hr(&e))));
                return;
            }
        };
        let mut r = Renderer {
            d2d,
            dw,
            rt: None,
            grey,
            chip,
            marks,
            diag: diag.clone(),
            placed,
            dark: (Instant::now() - Duration::from_secs(10), false),
        };
        let _ = ready.send(Ok(()));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if m.message == WM_FRAME {
                // The newest frame wins; frames that were not drawn are dropped.
                let frame = slot.lock().unwrap_or_else(|p| p.into_inner()).take();
                if let Some(f) = frame
                    && catch_unwind(AssertUnwindSafe(|| r.apply(&f))).is_err()
                {
                    diag.fact("overlay drawing panicked (ignored)");
                }
                continue;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        // r drops here: windows, DIBs and DCs are released on this thread.
    }
}
