//! The overlay: what shows over the program's text box, drawn on a thread of its own.
//!
//! Three layered windows (grey text, the chip, the underlines of marks) with `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST |
//! WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`: the mouse goes through them, they never take the focus, and they have no taskbar button. Each is
//! drawn with Direct2D and DirectWrite into a 32-bit premultiplied DIB (a DC render target) and put on the screen with
//! `UpdateLayeredWindow`, which moves, resizes and repaints in one call, so nothing flickers. Text is anti-aliased in grey scale (a
//! layered window has no ClearType). `SetWindowDisplayAffinity` is **not** used: nothing here hides from a screen recorder.
//!
//! The loop's thread hands over a [`Frame`] (the newest replaces one that was not drawn yet) and a message wakes this thread.
//!
//! With a **contrast theme** on (docs/accessibility.md) the grey text is drawn in the system's text colour at no less than 0.85, and chips
//! in the system's window and text colours with a full border and no shadow. What is said to a screen reader goes out from this thread
//! too ([`Overlay::announce`]): a UI Automation notification of the grey window.

use crate::diag::{Diag, Problem};
use crate::layout::{self, LineFont, NEXT_DIM, Spread, baseline_y, dots_row, grey_span, scale_of};
use crate::win::a11y::{self, Look, Theme};
use crate::win::com::{hr, wide};
use crate::win::fonts::{self, Face, Fonts};
use crate::win::perf;
use grayling_app::system::{App, Font, Rect};
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE,
    D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1Brush, ID2D1DCRenderTarget, ID2D1Factory,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_LINE_METRICS, DWRITE_READING_DIRECTION_RIGHT_TO_LEFT,
    DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextLayout,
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
const WM_SPEAK: u32 = WM_APP + 11;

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
    /// The program's own line, when it is a classic control that says (GDI's ascent and whole-pixel size).
    pub line: Option<LineFont>,
    /// Where the room of a line taller than the text goes.
    pub spread: Spread,
    /// The program the box is in: its font is looked for by what it says and what it is known to draw with (`grayling_app::fonts`).
    pub app: App,
}

/// Where a chip goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Where {
    /// Over a word or the caret, its left edge on the anchor's (under it when there is no room above).
    Over(Rect),
    /// The program did not say where the caret is: under the box's bottom-left corner (above its top-left when there is no room).
    Box(Rect),
}

/// A chip (Hydor's): an opaque rounded body with a hairline border and a soft shadow; for a word typed wrong a 3 DIP amber bar at the
/// left; then the word (13 DIP; the letters that changed semibold; what is left of a suggested word dim), then the key cap (dim when Tab
/// is not this chip's).
#[derive(Clone, PartialEq)]
pub struct ChipDraw {
    pub bar: bool,
    /// The word: the letters shared with what was typed, the ones that changed (semibold), and what follows them.
    pub pre: String,
    pub strong: String,
    pub post: String,
    /// What is left of a suggested word, drawn dim after the rest.
    pub rest: String,
    /// The changed words of a corrected sentence, as stretches of the whole text in UTF-16 units (the whole text is `pre`, `strong` empty): each
    /// semibold in the full colour, the rest muted.
    pub changed: Vec<(usize, usize)>,
    /// "Tab" (or the key set in the settings), as a key cap.
    pub cap: Option<String>,
    pub cap_dim: bool,
    pub at: Where,
}

#[derive(Clone, PartialEq, Default)]
pub struct Frame {
    pub grey: Option<GreyDraw>,
    pub chip: Option<ChipDraw>,
    /// The words typed wrong, one rectangle for each line.
    pub marks: Vec<Rect>,
    /// The font the marks' lines stand under (to find the baseline of each).
    pub marks_font: MarksFont,
    pub opacity: f64,
}

/// What the lines under the words typed wrong need to find the baseline of the words: the program's font and, for a classic control, its line.
#[derive(Clone, PartialEq, Default)]
pub struct MarksFont {
    pub font: Option<Font>,
    pub line: Option<LineFont>,
    pub spread: Spread,
    pub app: App,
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
    /// What is to be said to a screen reader, in order.
    speech: Arc<Mutex<Vec<String>>>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Overlay {
    pub fn start(diag: Diag) -> Result<Overlay, String> {
        let slot = Arc::new(Mutex::new(None));
        let thread_id = Arc::new(AtomicU32::new(0));
        let placed = Arc::new(Mutex::new(Placed::default()));
        let (rtx, rrx) = channel::<Result<(), String>>();
        let speech = Arc::new(Mutex::new(Vec::new()));
        let (s2, t2, p2, v2) = (slot.clone(), thread_id.clone(), placed.clone(), speech.clone());
        let join = std::thread::Builder::new()
            .name("grayling-overlay".into())
            .spawn(move || {
                perf::register("overlay");
                if catch_unwind(AssertUnwindSafe(|| run(diag, s2, t2, p2, v2, rtx.clone()))).is_err() {
                    let _ = rtx.send(Err("the overlay thread panicked".into()));
                }
            })
            .map_err(|e| e.to_string())?;
        match rrx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Overlay { slot, thread_id, placed, speech, join: Some(join) }),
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

    /// Has a screen reader say `text` after what it is saying. Returns at once; the overlay's thread raises the notification.
    pub fn announce(&self, text: &str) {
        self.speech.lock().unwrap_or_else(|p| p.into_inner()).push(text.to_string());
        let t = self.thread_id.load(Ordering::SeqCst);
        // SAFETY: as in `show`.
        unsafe {
            let _ = PostThreadMessageW(t, WM_SPEAK, WPARAM(0), LPARAM(0));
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
    fn new(inst: HINSTANCE, class: &[u16], title: &str) -> Result<Surface, windows::core::Error> {
        let title = wide(title);
        // SAFETY: window and DC creation with valid arguments; each is released in Drop.
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                PCWSTR(class.as_ptr()),
                PCWSTR(title.as_ptr()),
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
    /// The system's fonts and the app's.
    fonts: &'static Fonts,
    /// The line last said about the grey text's font (said again when it changes).
    font_fact: String,
    rt: Option<ID2D1DCRenderTarget>,
    grey: Surface,
    chip: Surface,
    marks: Surface,
    diag: Diag,
    placed: Arc<Mutex<Placed>>,
    dark: (Instant, bool),
    look: (Instant, Look),
}

impl Renderer {
    /// What the accessibility settings ask now (looked at every 2 s; the facts are told when they change).
    fn look(&mut self) -> Look {
        if self.look.0.elapsed() > Duration::from_secs(2) {
            let now = Look::now();
            if now != self.look.1 {
                self.diag.fact(&format!("overlay look: contrast theme {}, animations off {}", now.contrast_theme, now.animations_off));
            }
            self.look = (Instant::now(), now);
        }
        self.look.1
    }

    /// Raises the notification for a screen reader (from the grey window, which belongs to this thread).
    fn say(&mut self, text: &str) {
        match a11y::raise(self.grey.hwnd, text) {
            Ok(()) => self.diag.fact(&format!("announced {} characters", text.chars().count())),
            Err(e) => self.diag.fact(&format!("announce failed: {e}")),
        }
    }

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

    /// The face the grey text (or the lines under the marks) is drawn in: a classic control's own family (GDI's), else the first family the
    /// program's font and the program lead to that exists, with the program's bold and italic.
    fn face_of(&mut self, font: Option<&Font>, app: &App, classic: bool, px: Option<f64>) -> Face {
        if classic {
            return font.and_then(|f| f.family.as_deref()).map_or_else(Face::segoe, Face::named);
        }
        let r = self.fonts.resolve(font, app, "");
        let said = font.and_then(|f| f.family.as_deref()).unwrap_or("");
        let fact = format!(
            "grey font: {} says '{said}'; drawn in {} ({}){}{}{}",
            if app.name.is_empty() { "the program" } else { &app.name },
            r.face.family,
            r.from,
            if r.face.bold { ", bold" } else { "" },
            if r.face.italic { ", italic" } else { "" },
            px.map_or(String::new(), |p| format!(", {p:.1} px"))
        );
        if fact != self.font_fact {
            if let Some(n) = self.fonts.bundled_note()
                && self.font_fact.is_empty()
            {
                self.diag.fact(n);
            }
            self.diag.fact(&fact);
            self.font_fact = fact;
        }
        r.face
    }

    fn text(&self, s: &str, face: &Face, px: f64, weight_strong: &[(usize, usize)], rtl: bool) -> Option<Text> {
        let fam = wide(&face.family);
        // The app's own fonts are asked for in the collection that holds them; the system's by None.
        let own = if face.bundled { self.fonts.bundled_collection() } else { None };
        let u: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: COM calls on the DirectWrite factory with NUL-terminated names and a text slice that outlives them.
        unsafe {
            let fmt = self
                .dw
                .CreateTextFormat(
                    PCWSTR(fam.as_ptr()),
                    own,
                    if face.bold { DWRITE_FONT_WEIGHT_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
                    if face.italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL },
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
            for &(a, b) in weight_strong {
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
        let t_paint = Instant::now();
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
        perf::PAINT.add(t_paint.elapsed());
        let surf = match which {
            0 => &mut self.grey,
            1 => &mut self.chip,
            _ => &mut self.marks,
        };
        perf::PRESENT.time(|| surf.present(x, y, w, h))
    }

    fn draw_grey(&mut self, g: &GreyDraw, opacity: f64, dark: bool, theme: Option<&Theme>) -> Option<Rect> {
        let mult = if g.size > 0.0 { g.size } else { 1.0 };
        // A classic control's font is at whole pixels, as GDI made it; else the program's size (or the caret's height says).
        let px = match &g.line {
            Some(l) => (l.em * mult).clamp(layout::FONT_MIN_PX, layout::FONT_MAX_PX),
            None => layout::font_px(g.font.as_ref(), g.caret.h, g.size),
        };
        let face = self.face_of(g.font.as_ref(), &g.app, g.line.is_some(), Some(px));
        let all = format!("{}{}", g.word, g.next);
        if all.is_empty() {
            return None;
        }
        let t = perf::LAYOUT.time(|| self.text(&all, &face, px, &[], g.rtl))?;
        let (left, vis_w) = grey_span(g.caret.x, t.w, g.rtl, g.bounds.as_ref())?;
        // The baseline on a whole pixel row (GDI's text stands on one; so do the browsers'), and the layout drawn so that its own baseline is there.
        let base = baseline_y(&g.caret, t.baseline, t.h, g.line.as_ref(), g.spread).round();
        let top = (base - t.baseline).floor();
        let dy = base - t.baseline - top;
        let (w, h) = (vis_w.ceil() as i32 + 1, (t.h + dy).ceil() as i32 + 1);
        // A contrast theme: the system's text colour, never fainter than 0.85 (the next word too).
        let rgb = theme.map_or_else(|| layout::text_rgb(g.font.as_ref(), dark), |t| t.text);
        let a = layout::grey_strength(opacity.clamp(0.1, 1.0), theme.is_some());
        let next_a = layout::grey_strength(a * NEXT_DIM, theme.is_some());
        let (word_u, next_u) = (g.word.encode_utf16().count() as u32, g.next.encode_utf16().count() as u32);
        let origin_x = if g.rtl { vis_w - t.w } else { 0.0 };
        let (rx, ry) = (left.round() as i32, top as i32);
        let ok = self.paint(0, rx, ry, w, h, |rt| {
            // SAFETY: COM calls on the render target inside BeginDraw/EndDraw, with brushes and a layout we hold.
            unsafe {
                let Ok(main) = rt.CreateSolidColorBrush(&color(rgb, a), None) else { return };
                if next_u > 0
                    && let Ok(dim) = rt.CreateSolidColorBrush(&color(rgb, next_a), None)
                    && let Ok(u) = dim.cast::<IUnknown>()
                {
                    let _ = t.layout.SetDrawingEffect(&u, DWRITE_TEXT_RANGE { startPosition: word_u, length: next_u });
                }
                rt.PushAxisAlignedClip(&rect_f(0.0, 0.0, f64::from(w), f64::from(h)), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                rt.DrawTextLayout(
                    windows_numerics::Vector2 { X: origin_x as f32, Y: dy as f32 },
                    &t.layout,
                    &main,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                rt.PopAxisAlignedClip();
            }
        });
        ok.then(|| Rect::new(f64::from(rx), f64::from(ry), f64::from(w), f64::from(h)))
    }

    fn draw_chip(&mut self, c: &ChipDraw, dark: bool, theme: Option<&Theme>) -> Option<Rect> {
        let probe = match c.at {
            Where::Over(r) | Where::Box(r) => r,
        };
        let (work, dpi) = monitor_at(probe.x + probe.w / 2.0, probe.y + probe.h / 2.0);
        let s = scale_of(dpi);
        let px = 13.0 * s;
        let all = format!("{}{}{}{}", c.pre, c.strong, c.post, c.rest);
        let (a, b) = (c.pre.encode_utf16().count(), c.pre.encode_utf16().count() + c.strong.encode_utf16().count());
        // The stretches that changed: the one word of a fix, or the words of a corrected sentence.
        let ranges: Vec<(usize, usize)> =
            if c.changed.is_empty() { (b > a).then_some((a, b)).into_iter().collect() } else { c.changed.clone() };
        let word = self.text(&all, &Face::segoe(), px, &ranges, false)?;
        let rest_from = all.encode_utf16().count() - c.rest.encode_utf16().count();
        let rest_len = c.rest.encode_utf16().count();
        let cap = match &c.cap {
            Some(k) => Some(self.text(k, &Face::segoe(), 11.0 * s, &[], false)?),
            None => None,
        };
        // Sizes (DIP times the scale): a 28 high body, 8 corners, 3 for the bar, the cap 18 high.
        let (height, radius, bar_w, pad_l, pad_r, gap, cap_h) = (28.0 * s, 8.0 * s, 3.0 * s, 10.0 * s, 8.0 * s, 8.0 * s, 18.0 * s);
        let left = if c.bar { bar_w + pad_l - 1.0 * s } else { pad_l };
        let cap_w = cap.as_ref().map(|k| k.w + 12.0 * s);
        let body_w = left + word.w + cap_w.map_or(0.0, |w| gap + w) + pad_r;
        let margin = (10.0 * s).ceil();
        let (ox, oy) = match c.at {
            Where::Over(r) => crate::geom::chip_origin_over(&r, (body_w, height), &work),
            Where::Box(r) => crate::geom::chip_origin_box(&r, (body_w, height), &work),
        };
        let (w, h) = ((body_w + 2.0 * margin).ceil() as i32 + 1, (height + 2.0 * margin).ceil() as i32 + 1);
        let hc = |k: f64| layout::grey_strength(k, theme.is_some());
        // The word of a fix: the letters that did not change in the muted colour, the ones that did semibold in the full colour (the web chip's
        // `--grayling-chip-fg` and `--grayling-chip-fg-strong`); a contrast theme has one colour and the weight alone says it.
        let muted_strong: Option<(D2D1_COLOR_F, D2D1_COLOR_F)> = match (theme, dark) {
            (Some(_), _) => None,
            (None, true) => Some((color([196, 200, 207], 1.0), color([243, 244, 246], 1.0))),
            (None, false) => Some((color([75, 82, 96], 1.0), color([20, 22, 26], 1.0))),
        };
        let (bg, border, fg, cap_bg, cap_border, shadow) = if let Some(t) = theme {
            (color(t.window, 1.0), color(t.text, 1.0), color(t.text, 1.0), color(t.window, 1.0), color(t.text, 1.0), color(t.text, 0.0))
        } else if dark {
            (
                color([34, 38, 43], 1.0),
                color([255, 255, 255], 0.14),
                color([230, 237, 243], 1.0),
                color([255, 255, 255], 0.06),
                color([255, 255, 255], 0.24),
                color([0, 0, 0], 0.028),
            )
        } else {
            (
                color([255, 255, 255], 1.0),
                color([0, 0, 0], 0.12),
                color([31, 35, 40], 1.0),
                color([246, 248, 250], 1.0),
                color([0, 0, 0], 0.18),
                color([0, 0, 0], 0.016),
            )
        };
        let dim = |c: D2D1_COLOR_F, k: f32| D2D1_COLOR_F { a: c.a * k, ..c };
        let amber = theme.map_or_else(|| color([240, 180, 41], 1.0), |t| color(t.accent, 1.0));
        // The border: a hairline, and under a contrast theme a full 2 px line.
        let border_w = if theme.is_some() { 2.0 * s } else { 1.0 };
        let d2d = self.d2d.clone();
        let (cx, cy) = (margin, margin);
        let ok = self.paint(1, (ox - margin).round() as i32, (oy - margin).round() as i32, w, h, |rt| {
            // SAFETY: COM calls on the render target inside BeginDraw/EndDraw, with brushes, geometry and layouts we hold.
            unsafe {
                let (Ok(bgb), Ok(bob), Ok(fgb), Ok(cpb), Ok(cbb), Ok(shb), Ok(amb)) = (
                    rt.CreateSolidColorBrush(&bg, None),
                    rt.CreateSolidColorBrush(&border, None),
                    rt.CreateSolidColorBrush(&fg, None),
                    rt.CreateSolidColorBrush(&cap_bg, None),
                    rt.CreateSolidColorBrush(&cap_border, None),
                    rt.CreateSolidColorBrush(&shadow, None),
                    rt.CreateSolidColorBrush(&amber, None),
                ) else {
                    return;
                };
                let rr = |grow: f64, dy: f64| D2D1_ROUNDED_RECT {
                    rect: rect_f(cx - grow, cy - grow + dy, cx + body_w + grow, cy + height + grow + dy),
                    radiusX: (radius + grow) as f32,
                    radiusY: (radius + grow) as f32,
                };
                // A soft shadow: layers of the body grown a little each, lower than the body.
                for i in (1..=8).rev() {
                    rt.FillRoundedRectangle(&rr(f64::from(i) * 0.9 * s, 2.0 * s), &shb);
                }
                let body = rr(0.0, 0.0);
                rt.FillRoundedRectangle(&body, &bgb);
                if c.bar {
                    // The bar: the left 3 DIP of the body, with the body's rounded corners (a polygon along the arcs).
                    let r = radius;
                    let dx = bar_w;
                    let yc = (r * r - (r - dx) * (r - dx)).max(0.0).sqrt();
                    let mut pts: Vec<windows_numerics::Vector2> = Vec::new();
                    let v = |x: f64, y: f64| windows_numerics::Vector2 { X: (cx + x) as f32, Y: (cy + y) as f32 };
                    let steps = 8;
                    let a0 = ((r - dx) / r).acos(); // the angle where the arc is at x = dx
                    // upper arc from (dx, r - yc) round to (0, r), then the lower arc to (dx, height - r + yc)
                    for i in 0..=steps {
                        let t = a0 + (std::f64::consts::FRAC_PI_2 - a0) * f64::from(i) / f64::from(steps);
                        pts.push(v(r - r * t.sin(), r - r * t.cos()));
                    }
                    for i in 0..=steps {
                        let t = std::f64::consts::FRAC_PI_2 - (std::f64::consts::FRAC_PI_2 - a0) * f64::from(i) / f64::from(steps);
                        pts.push(v(r - r * t.sin(), height - r + r * t.cos()));
                    }
                    let _ = yc;
                    if let Ok(path) = d2d.CreatePathGeometry()
                        && let Ok(sink) = path.Open()
                    {
                        sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
                        sink.AddLines(&pts[1..]);
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        let _ = sink.Close();
                        rt.FillGeometry(&path, &amb, None::<&ID2D1Brush>);
                    }
                }
                // The hairline border, half a pixel in so that it is one pixel wide.
                let edge = D2D1_ROUNDED_RECT {
                    rect: rect_f(cx + 0.5, cy + 0.5, cx + body_w - 0.5, cy + height - 0.5),
                    radiusX: (radius - 0.5) as f32,
                    radiusY: (radius - 0.5) as f32,
                };
                rt.DrawRoundedRectangle(&edge, &bob, border_w as f32, None);
                // The word; what is left of a suggestion dim.
                if rest_len > 0
                    && let Ok(dimb) = rt.CreateSolidColorBrush(&dim(fg, hc(0.5) as f32), None)
                    && let Ok(u) = dimb.cast::<IUnknown>()
                {
                    let _ =
                        word.layout.SetDrawingEffect(&u, DWRITE_TEXT_RANGE { startPosition: rest_from as u32, length: rest_len as u32 });
                }
                // A fix: what did not change muted (before and after the changed letters), what did in the full colour and semibold.
                let changed = !ranges.is_empty();
                let strong_brush = muted_strong.and_then(|(_, st)| rt.CreateSolidColorBrush(&st, None).ok());
                if changed
                    && let Some((mu, _)) = muted_strong
                    && let Ok(mb) = rt.CreateSolidColorBrush(&mu, None)
                    && let Ok(u) = mb.cast::<IUnknown>()
                {
                    // Muted between the changed stretches (and before the first and after the last, up to what is dim).
                    let mut at = 0u32;
                    for &(s, e) in &ranges {
                        let (s, e) = (s as u32, e as u32);
                        if s > at {
                            let _ = word.layout.SetDrawingEffect(&u, DWRITE_TEXT_RANGE { startPosition: at, length: s - at });
                        }
                        at = e;
                    }
                    let _ = word
                        .layout
                        .SetDrawingEffect(&u, DWRITE_TEXT_RANGE { startPosition: at, length: (rest_from as u32).saturating_sub(at) });
                }
                rt.DrawTextLayout(
                    windows_numerics::Vector2 { X: (cx + left) as f32, Y: (cy + (height - word.h) / 2.0) as f32 },
                    &word.layout,
                    strong_brush.as_ref().filter(|_| changed).unwrap_or(&fgb),
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                if let (Some(k), Some(kw)) = (&cap, cap_w) {
                    let kx = cx + left + word.w + gap;
                    let ky = cy + (height - cap_h) / 2.0;
                    let kr = D2D1_ROUNDED_RECT {
                        rect: rect_f(kx, ky, kx + kw, ky + cap_h),
                        radiusX: (4.0 * s) as f32,
                        radiusY: (4.0 * s) as f32,
                    };
                    let k_alpha = if c.cap_dim && theme.is_none() { 0.5 } else { 1.0 };
                    if let (Ok(f1), Ok(f2), Ok(f3)) = (
                        rt.CreateSolidColorBrush(&dim(cap_bg, k_alpha), None),
                        rt.CreateSolidColorBrush(&dim(cap_border, k_alpha), None),
                        rt.CreateSolidColorBrush(&dim(fg, hc(if c.cap_dim { 0.45 } else { 0.7 }) as f32), None),
                    ) {
                        rt.FillRoundedRectangle(&kr, &f1);
                        rt.DrawRoundedRectangle(&kr, &f2, 1.0, None);
                        rt.DrawTextLayout(
                            windows_numerics::Vector2 { X: (kx + (kw - k.w) / 2.0) as f32, Y: (ky + (cap_h - k.h) / 2.0) as f32 },
                            &k.layout,
                            &f3,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                    }
                    let _ = (&cpb, &cbb);
                }
            }
        });
        ok.then(|| Rect::new((ox - margin).round(), (oy - margin).round(), f64::from(w), f64::from(h)))
    }

    /// The marks under words typed wrong: an amber dotted line of square dots on whole pixels, just below the baseline of each word.
    fn draw_marks(&mut self, marks: &[Rect], mf: &MarksFont, theme: Option<&Theme>) -> Option<Rect> {
        let (_, dpi) = monitor_at(marks[0].x, marks[0].y);
        let s = scale_of(dpi);
        let face = self.face_of(mf.font.as_ref(), &mf.app, mf.line.is_some(), None);
        let mut rows: Vec<Rect> = Vec::new();
        for r in marks {
            // The baseline of the line the word stands on: a classic control's own, else our font's laid in the word's rectangle.
            let base = match &mf.line {
                Some(l) => baseline_y(r, l.ascent, l.height, Some(l), mf.spread),
                None => {
                    let px = layout::font_px(mf.font.as_ref(), r.h, 1.0);
                    let (b, h) = self.text("x", &face, px, &[], false).map_or((r.h * 0.8, r.h), |t| (t.baseline, t.h));
                    baseline_y(r, b, h, None, mf.spread)
                }
            };
            rows.push(dots_row(r, base, s));
        }
        let u = rows.iter().skip(1).fold(rows[0], |a, b| crate::geom::union(&a, b));
        let (x, y) = (u.x.floor() - 1.0, u.y.floor() - 1.0);
        let (w, h) = ((u.w + 2.0).ceil() as i32 + 1, (u.h + 2.0).ceil() as i32 + 1);
        if w > 4000 || h > 4000 {
            return None;
        }
        let amber = theme.map_or_else(|| color([240, 180, 41], 1.0), |t| color(t.accent, 1.0));
        let ok = self.paint(2, x as i32, y as i32, w, h, |rt| {
            // SAFETY: COM calls on the render target inside BeginDraw/EndDraw.
            unsafe {
                let Ok(brush) = rt.CreateSolidColorBrush(&amber, None) else { return };
                // Whole pixels, no anti-aliasing: every dot is the same square, a dot's size apart.
                rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
                for r in &rows {
                    let d = r.h;
                    let (y0, x1) = (r.y - y, r.x - x + r.w);
                    let mut x0 = r.x - x;
                    while x0 < x1 {
                        rt.FillRectangle(&rect_f(x0, y0, (x0 + d).min(x1), y0 + d), &brush);
                        x0 += 2.0 * d;
                    }
                }
                rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            }
        });
        ok.then(|| Rect::new(x, y, f64::from(w), f64::from(h)))
    }

    fn apply(&mut self, f: &Frame) {
        let dark = self.dark();
        let theme = self.look().contrast_theme.then(Theme::now);
        let mut placed = Placed::default();
        if let Some(g) = &f.grey {
            placed.grey = self.draw_grey(g, f.opacity, dark, theme.as_ref())
        }
        if placed.grey.is_none() {
            self.grey.hide();
        }
        if let Some(c) = &f.chip {
            placed.chip = self.draw_chip(c, dark, theme.as_ref())
        }
        if placed.chip.is_none() {
            self.chip.hide();
        }
        if !f.marks.is_empty() {
            placed.marks = self.draw_marks(&f.marks, &f.marks_font, theme.as_ref());
        }
        if placed.marks.is_none() {
            self.marks.hide();
        }
        *self.placed.lock().unwrap_or_else(|p| p.into_inner()) = placed;
    }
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
    speech: Arc<Mutex<Vec<String>>>,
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
        let Some(fonts) = fonts::shared() else {
            diag.problem(Problem::Overlay { what: "DirectWrite", code: -1 });
            let _ = ready.send(Err("DirectWrite: no fonts".into()));
            return;
        };
        let (grey, chip, marks) = match (
            Surface::new(inst, &class, "grayling-grey"),
            Surface::new(inst, &class, "grayling-chip"),
            Surface::new(inst, &class, "grayling-marks"),
        ) {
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
            fonts,
            font_fact: String::new(),
            rt: None,
            grey,
            chip,
            marks,
            diag: diag.clone(),
            placed,
            dark: (Instant::now() - Duration::from_secs(10), false),
            look: (Instant::now() - Duration::from_secs(10), Look::default()),
        };
        let _ = ready.send(Ok(()));
        let mut m = MSG::default();
        let mut last: Option<Frame> = None;
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if m.message == WM_FRAME {
                // The newest frame wins; frames that were not drawn are dropped.
                let frame = slot.lock().unwrap_or_else(|p| p.into_inner()).take();
                perf::FRAMES.hit();
                // A frame that is the one on the screen is not drawn again (the loop says the same thing every 100 ms while a caret is
                // watched): a draw is a Direct2D pass and an UpdateLayeredWindow.
                if let Some(f) = frame
                    && last.as_ref() != Some(&f)
                {
                    let t_draw = Instant::now();
                    if catch_unwind(AssertUnwindSafe(|| r.apply(&f))).is_err() {
                        diag.fact("overlay drawing panicked (ignored)");
                    }
                    perf::DRAWS.add(t_draw.elapsed());
                    last = Some(f);
                }
                continue;
            }
            if m.message == WM_SPEAK {
                let said: Vec<String> = std::mem::take(&mut *speech.lock().unwrap_or_else(|p| p.into_inner()));
                for t in said {
                    if catch_unwind(AssertUnwindSafe(|| r.say(&t))).is_err() {
                        diag.fact("announcing panicked (ignored)");
                    }
                }
                continue;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        // r drops here: windows, DIBs and DCs are released on this thread.
    }
}
