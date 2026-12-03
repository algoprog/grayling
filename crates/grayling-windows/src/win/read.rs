//! Reading the box with the focus, on the UI Automation thread.
//!
//! The order of what is tried for the text (docs/desktop.md, notes-windows.md): TextPattern2's caret range, else TextPattern's selection,
//! cut to the 2,000 characters before and 300 after with ranges moved by `TextUnit_Character`; else ValuePattern's value with
//! `EM_GETSEL` of a native Edit control; else the classic control by messages. The caret's rectangle: the caret range's own, else a
//! range of one character beside it, else the accessible caret (`OBJID_CARET`), else `GetGUIThreadInfo`.
//!
//! Nothing here logs text: facts say the control type, the class, the framework, the path taken and counts of characters.

use crate::diag::Problem;
use crate::geom::{caret_from_char, caret_ok, pt_to_px};
use crate::text::{self, AFTER_MAX, BEFORE_MAX, PICKED_MAX, StepMode, Window, is_rtl_text, normalize_units};
use crate::win::classic;
use crate::win::com::{bstr_units, hr, take_f64_array, take_i32_array};
use crate::win::proc;
use crate::win::uia::Worker;
use grayling_app::system::{App, BoxState, Font, Rect};
use windows::Win32::Foundation::{E_ACCESSDENIED, HWND, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_SWITCHDESKTOP, OpenInputDesktop};
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_BSTR, VT_I4, VT_R8};
use windows::Win32::UI::Accessibility::{
    AccessibleObjectFromWindow, IAccessible, IUIAutomationElement, IUIAutomationTextEditPattern, IUIAutomationTextPattern,
    IUIAutomationTextPattern2, IUIAutomationTextRange, IUIAutomationValuePattern, TextPatternRangeEndpoint_End,
    TextPatternRangeEndpoint_Start, TextUnit_Character, TextUnit_Line, UIA_AriaPropertiesPropertyId, UIA_ComboBoxControlTypeId,
    UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_FontNameAttributeId, UIA_FontSizeAttributeId, UIA_FontWeightAttributeId,
    UIA_ForegroundColorAttributeId, UIA_IsItalicAttributeId, UIA_TEXTATTRIBUTE_ID, UIA_TextEditPatternId, UIA_TextPattern2Id,
    UIA_TextPatternId, UIA_ValuePatternId, UIA_WindowControlTypeId,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::Ime::{GCS_COMPSTR, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GUITHREADINFO, GetAncestor, GetForegroundWindow, GetGUIThreadInfo, GetWindowTextW, OBJID_CARET,
};
use windows::core::Interface;

/// Which way the text of the last box was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Path {
    /// TextPattern ranges: the text, the caret and replacing go through them.
    Uia,
    /// ValuePattern's value with a native Edit control's selection.
    Value,
    /// A classic control by messages.
    Classic,
}

impl Path {
    pub fn name(self) -> &'static str {
        match self {
            Path::Uia => "textpattern",
            Path::Value => "value+EM_GETSEL",
            Path::Classic => "messages",
        }
    }
}

/// What the worker keeps of the last box it read (for `replace` and for the rectangles of marks).
pub struct Ctx {
    pub id: u64,
    pub path: Path,
    pub window: Window,
    pub mode: StepMode,
    /// A collapsed range at the start of the selection (Path::Uia).
    pub anchor: Option<IUIAutomationTextRange>,
    /// A native Edit or RichEdit control that messages can be sent to.
    pub edit: Option<EditWindow>,
    pub digest: u64,
    /// The height of the caret (the program's line), for the rectangles of a native Edit's text.
    pub line_h: f64,
}

#[derive(Clone, Copy)]
pub struct EditWindow {
    pub hwnd: HWND,
    pub rich: bool,
}

const CHARACTER: windows::Win32::UI::Accessibility::TextUnit = TextUnit_Character;

fn rect_of(r: &RECT) -> Rect {
    Rect::new(r.left as f64, r.top as f64, (r.right - r.left) as f64, (r.bottom - r.top) as f64)
}

/// The id of a box: a hash of its runtime id (the same while the box lives), else of its window and class.
fn element_id(el: &IUIAutomationElement) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |v: u64| h = (h ^ v).wrapping_mul(0x0000_0100_0000_01b3);
    // SAFETY: COM calls on an element we hold; the SAFEARRAY is taken and destroyed by `take_i32_array`.
    unsafe {
        let ids = el.GetRuntimeId().map(take_i32_array).unwrap_or_default();
        if ids.is_empty() {
            mix(el.CurrentNativeWindowHandle().map_or(0, |h| h.0 as u64));
            mix(el.CurrentProcessId().unwrap_or(0) as u64);
            for u in el.CurrentClassName().map(|b| bstr_units(&b)).unwrap_or_default() {
                mix(u as u64);
            }
        }
        for i in ids {
            mix(i as u32 as u64);
        }
    }
    h
}

fn secure_desktop() -> bool {
    // SAFETY: OpenInputDesktop takes plain values; the desktop handle is closed at once.
    unsafe {
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_SWITCHDESKTOP) {
            Ok(d) => {
                let _ = CloseDesktop(d);
                false
            }
            Err(e) => e.code() == E_ACCESSDENIED || e.code().0 as u32 == 0x8007_0005,
        }
    }
}

fn is_collapsed(r: &IUIAutomationTextRange) -> bool {
    // SAFETY: COM call on a range we hold.
    unsafe { r.CompareEndpoints(TextPatternRangeEndpoint_Start, r, TextPatternRangeEndpoint_End).map(|v| v == 0).unwrap_or(true) }
}

/// The rectangles of a range (one for each line it covers), in physical pixels.
pub fn rects_of_range(r: &IUIAutomationTextRange) -> Vec<Rect> {
    // SAFETY: COM call on a range we hold; the SAFEARRAY is taken and destroyed by `take_f64_array`.
    let v = unsafe { r.GetBoundingRectangles().map(take_f64_array).unwrap_or_default() };
    v.chunks_exact(4).map(|c| Rect::new(c[0], c[1], c[2], c[3])).filter(|r| r.h > 0.0 && r.x.is_finite() && r.y.is_finite()).collect()
}

fn text_of(r: &IUIAutomationTextRange, max: i32) -> Option<Vec<u16>> {
    // SAFETY: COM call on a range we hold; the BSTR is copied and freed by its wrapper.
    unsafe { r.GetText(max).ok().map(|b| bstr_units(&b)) }
}

/// The text of a VARIANT that holds a BSTR (a mixed value is an IUnknown: `None`).
fn variant_str(v: &VARIANT) -> Option<String> {
    if v.vt() != VT_BSTR {
        return None;
    }
    // SAFETY: the type tag says the union holds a BSTR, which the VARIANT owns; it is only read here.
    let s = unsafe { (*v.Anonymous.Anonymous.Anonymous.bstrVal).to_string() };
    Some(s).filter(|s| !s.is_empty())
}

fn variant_f64(v: &VARIANT) -> Option<f64> {
    // SAFETY: the type tag is checked before the union field is read.
    (v.vt() == VT_R8).then(|| unsafe { v.Anonymous.Anonymous.Anonymous.dblVal })
}

fn variant_i32(v: &VARIANT) -> Option<i32> {
    // SAFETY: the type tag is checked before the union field is read.
    (v.vt() == VT_I4).then(|| unsafe { v.Anonymous.Anonymous.Anonymous.lVal })
}

fn variant_bool(v: &VARIANT) -> Option<bool> {
    // SAFETY: the type tag is checked before the union field is read.
    (v.vt() == VT_BOOL).then(|| unsafe { v.Anonymous.Anonymous.Anonymous.boolVal.0 != 0 })
}

fn attr(r: &IUIAutomationTextRange, id: UIA_TEXTATTRIBUTE_ID) -> Option<VARIANT> {
    // SAFETY: COM call on a range we hold. A mixed value comes back as an IUnknown, which the conversions below refuse.
    unsafe { r.GetAttributeValue(id).ok() }
}

fn window_title() -> String {
    let mut buf = [0u16; 256];
    // SAFETY: GetForegroundWindow and GetWindowTextW with a buffer of the length given; GetWindowTextW does not send a message to a
    // window of another program (it reads what the system holds), so a hung program cannot block it.
    let n = unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() { 0 } else { GetWindowTextW(fg, &mut buf) }
    };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// The caret from the accessible object of the window with the caret (`OBJID_CARET`).
fn caret_accessible(hwnd: HWND) -> Option<Rect> {
    let mut p: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: AccessibleObjectFromWindow writes an IAccessible pointer (an owned reference) into `p`, which `from_raw` takes over.
    unsafe {
        AccessibleObjectFromWindow(hwnd, OBJID_CARET.0 as u32, &IAccessible::IID, &mut p).ok()?;
        if p.is_null() {
            return None;
        }
        let acc = IAccessible::from_raw(p);
        let (mut l, mut t, mut w, mut h) = (0, 0, 0, 0);
        acc.accLocation(&mut l, &mut t, &mut w, &mut h, &VARIANT::from(0i32)).ok()?;
        Some(Rect::new(l as f64, t as f64, w as f64, h as f64))
    }
}

/// The caret from the focus window's thread info (`rcCaret`, in the client coordinates of `hwndCaret`).
fn caret_gui_thread(gti: &GUITHREADINFO) -> Option<Rect> {
    if gti.hwndCaret.is_invalid() {
        return None;
    }
    let mut tl = windows::Win32::Foundation::POINT { x: gti.rcCaret.left, y: gti.rcCaret.top };
    let mut br = windows::Win32::Foundation::POINT { x: gti.rcCaret.right, y: gti.rcCaret.bottom };
    // SAFETY: ClientToScreen with valid points on the stack.
    let ok = unsafe { ClientToScreen(gti.hwndCaret, &mut tl).as_bool() && ClientToScreen(gti.hwndCaret, &mut br).as_bool() };
    ok.then(|| Rect::new(tl.x as f64, tl.y as f64, (br.x - tl.x) as f64, (br.y - tl.y) as f64))
}

pub(crate) fn gui_thread_info() -> Option<GUITHREADINFO> {
    let mut gti = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: `gti` has its size set and outlives the call; thread id 0 is the foreground thread.
    unsafe { GetGUIThreadInfo(0, &mut gti).ok()? };
    Some(gti)
}

/// What is asked of a box once and kept for a second: its control type, class, patterns and the classes round it (about twenty calls into
/// the program that the next read, a few milliseconds later, need not make again).
#[derive(Clone)]
struct Cls {
    ct: i32,
    class: String,
    framework: String,
    password: bool,
    tp: Option<IUIAutomationTextPattern>,
    vp: Option<IUIAutomationValuePattern>,
    editable: bool,
    text_box: bool,
    /// ARIA `autocomplete` is `inline` or `both` (UI Automation's `AriaProperties`): the box completes by itself.
    own_suggestions: bool,
    /// The names (not the values) of the ARIA properties it gave, for the facts: whether a program gives them at all.
    aria_names: String,
}

/// The answer to a question about a box, or `None` when UI Automation gave up on the program instead of answering it.
fn in_time<T>(r: windows::core::Result<T>) -> Option<windows::core::Result<T>> {
    match r {
        Err(e) if e.code().0 as u32 == UIA_TIMEOUT => None,
        r => Some(r),
    }
}

/// What the box is; `Err` with the error when the program did not say. A question that is not answered is never taken for "no": a program busy for a
/// moment (Firefox as it starts) would otherwise leave a text box that cannot be typed in, until the next key, or a password box that is not secret.
fn classify(el: &IUIAutomationElement, native: Option<HWND>) -> windows::core::Result<Cls> {
    let late = || windows::core::Error::from_hresult(windows::core::HRESULT(UIA_TIMEOUT as i32));
    // SAFETY: COM calls on an element we hold.
    unsafe {
        // Every element answers these: any error is no answer.
        let ct = el.CurrentControlType()?.0;
        if ct == 0 {
            return Err(late());
        }
        let framework = el.CurrentFrameworkId()?.to_string();
        let enabled = el.CurrentIsEnabled()?.as_bool();
        let password = el.CurrentIsPassword()?.as_bool();
        let class = in_time(el.CurrentClassName()).ok_or_else(late)?.map(|b| b.to_string()).unwrap_or_default();
        // A pattern the box does not have is an error too: only UI Automation giving up counts.
        let tp = in_time(el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)).ok_or_else(late)?.ok();
        let vp = in_time(el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)).ok_or_else(late)?.ok();
        let te = in_time(el.GetCurrentPatternAs::<IUIAutomationTextEditPattern>(UIA_TextEditPatternId)).ok_or_else(late)?.ok();
        let writable = match &vp {
            Some(v) => in_time(v.CurrentIsReadOnly()).ok_or_else(late)?.ok().map(|b| !b.as_bool()),
            None => None,
        };
        let edit_class = crate::win::classic::edit_kind(&class).is_some();
        let native_readonly = native.is_some_and(classic::is_read_only);
        let by_type = ct == UIA_EditControlTypeId.0 || ct == UIA_ComboBoxControlTypeId.0;
        let doc_like = ct == UIA_DocumentControlTypeId.0 || ct == 50025 /* Custom */ || ct == 50026 /* Group */ || te.is_some();
        // Firefox gives a contenteditable as a focusable Group with a TextPattern and nothing that says it can be edited (no
        // ValuePattern, no TextEditPattern): a focused one is taken as editable.
        let gecko_editable = framework == "Gecko"
            && (ct == 50026 || ct == 50025)
            && tp.is_some()
            && in_time(el.CurrentIsKeyboardFocusable()).ok_or_else(late)?.is_ok_and(|b| b.as_bool());
        // Is it a text box that can be typed in?
        let editable = if by_type {
            writable.unwrap_or(tp.is_some() || edit_class) && !native_readonly
        } else if doc_like {
            (te.is_some() || writable == Some(true) || edit_class || gecko_editable) && !native_readonly
        } else {
            false
        };
        let has_source = tp.is_some() || vp.is_some() || edit_class;
        let text_box = enabled && (by_type || doc_like) && has_source && ct != UIA_WindowControlTypeId.0;
        // ARIA, in the programs that carry it (Chromium; Firefox: the checks say).
        let aria = in_time(el.GetCurrentPropertyValue(UIA_AriaPropertiesPropertyId)).ok_or_else(late)?;
        let aria = aria.ok().and_then(|v| variant_str(&v)).unwrap_or_default();
        let own_suggestions = text_box && text::aria_own_suggestions(&aria);
        Ok(Cls {
            ct,
            class,
            framework,
            password,
            tp,
            vp,
            editable: editable && enabled,
            text_box,
            own_suggestions,
            aria_names: text::aria_names(&aria),
        })
    }
}

/// How long a box's `Cls` is kept.
const CLS_TTL: std::time::Duration = std::time::Duration::from_millis(1000);

pub struct ClsCache {
    id: u64,
    at: std::time::Instant,
    cls: Cls,
    classes: Vec<String>,
    /// The element, its process and window, and whether it is a plain Edit control (whose window with the focus says that it still has it).
    el: IUIAutomationElement,
    pid: u32,
    native: Option<HWND>,
    classic: bool,
}

/// The font at the caret's line and the box's bounds, kept for a moment (a font does not change from one key to the next, nor a box's place).
pub struct LookCache {
    id: u64,
    at: std::time::Instant,
    /// The caret's top, rounded: another line, another font maybe.
    line: i64,
    font: Option<Font>,
    bounds: Option<Rect>,
    bounds_at: std::time::Instant,
}

/// The font chosen by the text on a line (`guess_font`), kept for the box and the line while that line has not grown by 8 characters.
pub struct GuessCache {
    id: u64,
    line: i64,
    /// Characters measured (the caret's line and the lines before it, up to 40) when it was measured.
    typed: usize,
    /// Whether a font was chosen then, or the characters were all there were room for: else it is looked at again as the line grows.
    decided: bool,
    family: Option<String>,
    /// What was measured, to be said once as a fact.
    note: String,
    said: bool,
}

/// `UIA_E_TIMEOUT`: UI Automation gave up on a program that did not answer in its time (250 ms, set in `uia.rs`).
const UIA_TIMEOUT: u32 = 0x8013_1505;
/// For this long a box that was read before and gives no text now is taken to be there still, and read again; then it is let go.
const NO_TEXT_FOR: std::time::Duration = std::time::Duration::from_secs(10);

/// How long a font is kept for the same box and line, and how long a box's bounds.
const FONT_TTL: std::time::Duration = std::time::Duration::from_millis(1000);
const BOUNDS_TTL: std::time::Duration = std::time::Duration::from_millis(300);

struct Got {
    window: Window,
    anchor: Option<IUIAutomationTextRange>,
    mode: StepMode,
    path: Path,
    edit: Option<EditWindow>,
}

impl Worker {
    /// The box with the focus, now; `None` when there is none to read.
    pub fn read_box(&mut self) -> Option<BoxState> {
        let t_focus = std::time::Instant::now();
        let gti = gui_thread_info();
        // A classic Edit control that had the focus a moment ago and has it still (the window with the focus is the same): its element is the one we
        // hold, and `GetFocusedElement` (over a millisecond of processor time on Server 2025) is not asked again until the class cache runs out.
        let reuse = self
            .cls_cache
            .as_ref()
            .filter(|c| c.classic && c.at.elapsed() < CLS_TTL && gti.as_ref().is_some_and(|g| c.native.is_some_and(|n| n == g.hwndFocus)))
            .map(|c| (c.el.clone(), c.pid, c.id, c.native));
        let t_props = std::time::Instant::now();
        let (el, pid, id, native) = match reuse {
            Some(r) => r,
            None => {
                // SAFETY: COM call on the automation object this thread owns.
                let mut focused = crate::win::perf::R_GFE.time(|| unsafe { self.auto.GetFocusedElement() });
                // UI Automation's timeout (the program was too busy for 250 ms, as Edge was when Tab was pressed) is asked again once: believed at the first
                // time it hides what shows and lets Tab go to the program. When the second is not answered either, the loop is told so ([`Worker::unanswered`]).
                if focused.as_ref().is_err_and(|e| e.code().0 as u32 == UIA_TIMEOUT) {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    focused = crate::win::perf::R_GFE.time(|| unsafe { self.auto.GetFocusedElement() });
                }
                let t_props = std::time::Instant::now();
                let el = match focused {
                    Ok(e) => e,
                    Err(e) => {
                        // The box read before is most likely there still: what is held of it is kept.
                        self.unanswered = e.code().0 as u32 == UIA_TIMEOUT;
                        if !self.unanswered {
                            self.ctx = None;
                        }
                        if secure_desktop() {
                            self.diag.problem(Problem::SecureDesktop);
                        } else if e.code() == E_ACCESSDENIED {
                            // SAFETY: plain window queries.
                            let pid = unsafe { proc::pid_of_window(GetForegroundWindow()) };
                            let exe = proc::exe_name(pid).unwrap_or_default();
                            self.diag.problem(Problem::Elevated { exe });
                        } else {
                            self.fact_once(&format!("no focused element hresult={}", hr(&e)));
                        }
                        return None;
                    }
                };
                // SAFETY: COM call on an element we hold.
                let pid = match unsafe { el.CurrentProcessId() } {
                    Ok(p) => p as u32,
                    // Which program it is decides what may be read of it: without that nothing is.
                    Err(e) => {
                        self.not_said(&e);
                        return None;
                    }
                };
                if proc::blocked_by_elevation(pid, self.ours_elevated) {
                    let exe = proc::exe_name(pid).unwrap_or_default();
                    self.fact_once(&format!("elevated program exe={exe}"));
                    self.diag.problem(Problem::Elevated { exe });
                    self.ctx = None;
                    return None;
                }
                let id = element_id(&el);
                self.bind(&el, id);
                // SAFETY: a COM call on an element we hold.
                let native = unsafe { el.CurrentNativeWindowHandle().ok().filter(|h| !h.is_invalid()) };
                crate::win::perf::R_PROPS.add(t_props.elapsed());
                (el, pid, id, native)
            }
        };
        // SAFETY: a plain window query.
        let fg = unsafe { GetForegroundWindow() };
        let top = (!fg.is_invalid()).then(|| unsafe { GetAncestor(fg, GA_ROOT) }).filter(|h| !h.is_invalid());
        let app = self.apps.app(pid, top.or((!fg.is_invalid()).then_some(fg)));
        if let Ok(mut e) = self.last_exe.lock() {
            e.clone_from(&app.name);
        }
        let _ = t_props;
        let t_cls = std::time::Instant::now();
        let (cls, classes) = match self.cls_cache.as_ref().filter(|c| c.id == id && c.at.elapsed() < CLS_TTL) {
            Some(c) => (c.cls.clone(), c.classes.clone()),
            None => {
                let cls = match classify(&el, native) {
                    Ok(c) => c,
                    Err(e) => {
                        self.not_said(&e);
                        return None;
                    }
                };
                let classes = if cls.text_box { self.class_list(&el, &cls.class) } else { Vec::new() };
                let classic = native.is_some()
                    && cls.text_box
                    && !classic::edit_kind(&cls.class).unwrap_or(true)
                    && classic::draws_with_gdi(&cls.class);
                self.cls_cache = Some(ClsCache {
                    id,
                    at: std::time::Instant::now(),
                    cls: cls.clone(),
                    classes: classes.clone(),
                    el: el.clone(),
                    pid,
                    native,
                    classic,
                });
                (cls, classes)
            }
        };
        crate::win::perf::R_CLS.add(t_cls.elapsed());
        if self.cls_cache.as_ref().is_some_and(|c| c.id == id && c.classic) {
            self.drop_handlers();
        }
        let focus_hwnd = native.or_else(|| gti.as_ref().map(|g| g.hwndFocus).filter(|h| !h.is_invalid()));
        let kind = format!("exe={} ct={} class={} framework={}", app.name, cls.ct, cls.class, cls.framework);
        if cls.password {
            self.ctx = None;
            self.fact_once(&format!("focus {kind} secure"));
            let mut b = BoxState::new(app, id, "", "");
            b.secure = true;
            b.caret = None;
            b.bounds = None;
            return Some(b);
        }
        if !cls.text_box {
            self.ctx = None;
            self.fact_once(&format!("focus {kind} not-a-text-box"));
            return None;
        }
        crate::win::perf::R_FOCUS.add(t_focus.elapsed());
        // The text.
        let mut got = crate::win::perf::R_TEXT.time(|| self.read_text(&el, &cls, focus_hwnd));
        // A box that was read a moment ago and gives no text now has most likely answered late or in the middle of a change (a slow WPF box): a read that finds no
        // box hides what shows and lets Tab go to the program, so it is tried twice more, 12 ms apart, before it is believed.
        if got.is_none() && self.ctx.as_ref().is_some_and(|c| c.id == id) {
            for _ in 0..2 {
                std::thread::sleep(std::time::Duration::from_millis(12));
                got = crate::win::perf::R_TEXT.time(|| self.read_text(&el, &cls, focus_hwnd));
                if got.is_some() {
                    self.fact_once(&format!("focus {kind} the text came on a second try"));
                    break;
                }
            }
        }
        let Some(got) = got else {
            // Still so after the tries above: the program is busy (Firefox as it starts, also just after the last letter typed, when nothing else
            // would have the box read again). It has not answered with the box yet, and the loop reads it again later.
            self.unanswered = self.ctx.as_ref().is_some_and(|c| c.id == id)
                && self.no_text_since.get_or_insert_with(std::time::Instant::now).elapsed() < NO_TEXT_FOR;
            if !self.unanswered {
                self.ctx = None;
            }
            self.fact_once(&format!("focus {kind} no-text-source"));
            return None;
        };
        self.no_text_since = None;
        let w = &got.window;
        let mut b = BoxState::new(app, id, &w.before.text, &w.after.text);
        b.picked = w.picked.text.clone();
        b.editable = cls.editable;
        b.title = window_title();
        b.rtl = is_rtl_text(&w.before.text);
        // Bounds.
        // SAFETY: COM call on an element we hold.
        b.bounds = match self.look_cache.as_ref().filter(|c| c.id == id && c.bounds_at.elapsed() < BOUNDS_TTL) {
            Some(c) => c.bounds,
            None => crate::win::perf::R_BOUNDS
                .time(|| unsafe { el.CurrentBoundingRectangle().ok() })
                .map(|r| rect_of(&r))
                .filter(|r| r.w > 0.0 && r.h > 0.0),
        };
        // The caret.
        let (caret, how) = crate::win::perf::R_CARET.time(|| self.caret_of(got.anchor.as_ref(), w, b.bounds.as_ref(), gti.as_ref()));
        b.caret = caret;
        // The font, the classes, the composition.
        let dpi = if fg.is_invalid() { 96 } else { unsafe { GetDpiForWindow(fg) }.max(96) };
        let line = b.caret.map_or(i64::MIN, |c| c.y.round() as i64);
        b.font = match self.look_cache.as_ref().filter(|c| c.id == id && c.line == line && c.at.elapsed() < FONT_TTL) {
            Some(c) => c.font.clone(),
            None => crate::win::perf::R_FONT.time(|| match (&got.anchor, got.edit) {
                (Some(a), _) => font_of(
                    a,
                    w,
                    dpi,
                    (cls.framework == "Chrome").then_some(Chromium {
                        app: &b.app,
                        title: &b.title,
                        guess: &mut self.guess_cache,
                        id,
                        line,
                    }),
                ),
                // A classic control read by messages: its own font, from the control.
                (None, Some(ed)) => classic_font(ed),
                (None, None) => None,
            }),
        };
        // What the width of the line said about a font no table knows (once for each measuring).
        if let Some(g) = self.guess_cache.as_mut().filter(|g| !g.said) {
            g.said = true;
            let note = format!("font by width: {}", g.note);
            self.diag.fact(&note);
        }
        let keep = self.look_cache.take().filter(|c| c.id == id);
        let now = std::time::Instant::now();
        self.look_cache = Some(match keep {
            Some(c) if c.line == line && c.at.elapsed() < FONT_TTL => {
                LookCache { bounds: b.bounds, bounds_at: if c.bounds_at.elapsed() < BOUNDS_TTL { c.bounds_at } else { now }, ..c }
            }
            _ => LookCache { id, at: now, line, font: b.font.clone(), bounds: b.bounds, bounds_at: now },
        });
        b.classes = classes;
        b.own_suggestions = cls.own_suggestions;
        b.composing =
            crate::win::perf::R_COMPOSING.time(|| self.composing(&el, gti.as_ref(), got.path == Path::Classic, cls.framework == "Chrome"));
        // The text shown around the box: after what the loop's policy looks at in the box (above), and only for a box it wants suggestions in.
        // (Not in Firefox: its UI Automation answers slowly, and a second client asking at the same time slowed its reads of the box down in the e2e.)
        b.around = if cls.framework == "Gecko" { None } else { self.around_for(&el, &b, cls.framework == "Chrome", self.looked) };
        // One line for each change of what is read and how, not for each letter typed: the counts go in the line, not in its key.
        let key = format!(
            "focus {kind} path={} caret={how} editable={} font={} aria=[{}] own_suggestions={}",
            got.path.name(),
            cls.editable,
            b.font.is_some(),
            cls.aria_names,
            cls.own_suggestions
        );
        let line =
            format!("{key} composing={} before={} picked={} after={}", b.composing, w.before.chars(), w.picked.chars(), w.after.chars());
        self.fact_keyed(&key, &line);
        self.ctx = Some(Ctx {
            id,
            path: got.path,
            digest: w.digest(),
            window: got.window,
            mode: got.mode,
            anchor: got.anchor,
            edit: got.edit,
            line_h: b.caret.map_or(16.0, |c| c.h),
        });
        Some(b)
    }

    /// A fact that is said again only when `key` changes.
    fn fact_keyed(&mut self, key: &str, line: &str) {
        if self.last_fact.as_deref() != Some(key) {
            self.diag.fact(line);
            self.last_fact = Some(key.to_string());
        }
    }

    fn fact_once(&mut self, line: &str) {
        let key: String = line.to_string();
        if self.last_fact.as_deref() != Some(key.as_str()) {
            self.diag.fact(line);
            self.last_fact = Some(key);
        }
    }

    fn read_text(&mut self, el: &IUIAutomationElement, cls: &Cls, focus_hwnd: Option<HWND>) -> Option<Got> {
        let edit = focus_hwnd.and_then(classic::edit_window);
        // A plain Edit control (Notepad, the text boxes of Win32 and WinForms) is read by its messages: UI Automation's proxy for it sends the
        // same messages, dozens of them for one read (several milliseconds of processor time a key); three do here.
        if let Some(ed) = edit.filter(|e| !e.rich && classic::draws_with_gdi(&cls.class))
            && let Some((full, s, e)) = classic::read_all(ed)
        {
            return Some(Got {
                window: text::window_of_full(&full, s, e),
                anchor: None,
                mode: StepMode::CodePoint,
                path: Path::Classic,
                edit,
            });
        }
        if let Some(tp) = &cls.tp
            && let Some((window, anchor, mode)) = self.read_uia(el, tp)
        {
            return Some(Got { window, anchor: Some(anchor), mode, path: Path::Uia, edit });
        }
        if let (Some(vp), Some(ed)) = (&cls.vp, edit) {
            // SAFETY: COM call on a pattern we hold.
            let value = unsafe { vp.CurrentValue().ok() }.map(|b| bstr_units(&b));
            if let Some(v) = value
                && let Some((s, e)) = classic::get_sel(ed.hwnd)
                && !classic::rich_unsure(ed, &v, e)
            {
                return Some(Got {
                    window: text::window_of_full(&v, s, e),
                    anchor: None,
                    mode: StepMode::CodePoint,
                    path: Path::Value,
                    edit,
                });
            }
        }
        if let Some(ed) = edit
            && let Some((full, s, e)) = classic::read_all(ed)
        {
            return Some(Got {
                window: text::window_of_full(&full, s, e),
                anchor: None,
                mode: StepMode::CodePoint,
                path: Path::Classic,
                edit,
            });
        }
        None
    }

    /// The program did not say what the box with the focus is: the loop reads it again later.
    fn not_said(&mut self, e: &windows::core::Error) {
        self.unanswered = true;
        self.fact_once(&format!("the box's properties not answered hresult={}", hr(e)));
    }

    /// The text around the caret by ranges. A provider in another process applies a keystroke to its text and to its selection at
    /// different moments, so a read that straddles one is torn (the caret one character behind the text): the selection is asked again
    /// at the end, and when it moved the read is done again (three times at most).
    fn read_uia(&mut self, el: &IUIAutomationElement, tp: &IUIAutomationTextPattern) -> Option<(Window, IUIAutomationTextRange, StepMode)> {
        for attempt in 0..3 {
            let got = self.read_uia_once(el, tp)?;
            // SAFETY: COM calls on a pattern and ranges this thread holds.
            let steady = unsafe {
                match tp.GetSelection().ok().filter(|a| a.Length().unwrap_or(0) > 0).and_then(|a| a.GetElement(0).ok()) {
                    Some(now) => got
                        .1
                        .CompareEndpoints(TextPatternRangeEndpoint_Start, &now, TextPatternRangeEndpoint_Start)
                        .map(|v| v == 0)
                        .unwrap_or(true),
                    None => true,
                }
            };
            if steady || attempt == 2 {
                if !steady {
                    self.diag.fact("a read of the text stayed torn after three tries");
                }
                return Some(got);
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        None
    }

    fn read_uia_once(
        &mut self,
        el: &IUIAutomationElement,
        tp: &IUIAutomationTextPattern,
    ) -> Option<(Window, IUIAutomationTextRange, StepMode)> {
        // SAFETY: COM calls on a pattern and ranges this thread holds; `active` is a valid out-pointer.
        unsafe {
            let selection = tp.GetSelection().ok().and_then(|a| if a.Length().unwrap_or(0) > 0 { a.GetElement(0).ok() } else { None });
            let sel = match selection {
                Some(r) if !is_collapsed(&r) => r,
                other => {
                    let caret = el.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id).ok().and_then(|tp2| {
                        let mut active = windows::core::BOOL(0);
                        tp2.GetCaretRange(&mut active).ok().map(|r| (r, active.as_bool()))
                    });
                    match (caret, other) {
                        (Some((r, true)), _) => r,
                        (Some((r, false)), None) => r,
                        (_, Some(s)) => s,
                        (None, None) => return None,
                    }
                }
            };
            let collapsed = is_collapsed(&sel);
            // A collapsed range at the start of the selection.
            let anchor = sel.Clone().ok()?;
            anchor.MoveEndpointByRange(TextPatternRangeEndpoint_End, &sel, TextPatternRangeEndpoint_Start).ok()?;
            // The text before it.
            let rb = anchor.Clone().ok()?;
            let mut moved = rb.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, CHARACTER, -(BEFORE_MAX as i32)).ok()?;
            // Chromium's ranges run on into the rest of the page: the box's text ends where the box's own document range does.
            let doc = tp.DocumentRange().ok();
            let mut clamped = false;
            if let Some(d) = &doc
                && rb.CompareEndpoints(TextPatternRangeEndpoint_Start, d, TextPatternRangeEndpoint_Start).unwrap_or(0) < 0
            {
                rb.MoveEndpointByRange(TextPatternRangeEndpoint_Start, d, TextPatternRangeEndpoint_Start).ok()?;
                clamped = true;
            }
            let before = text_of(&rb, (BEFORE_MAX * 2 + 64) as i32)?;
            if clamped {
                moved = -(before.len() as i32);
            }
            // What is selected.
            let (picked, cut) = if collapsed {
                (Vec::new(), false)
            } else {
                let p = text_of(&sel, PICKED_MAX as i32).unwrap_or_default();
                let cut = p.len() >= PICKED_MAX;
                (p, cut)
            };
            // The text after it.
            let ra = sel.Clone().ok()?;
            ra.MoveEndpointByRange(TextPatternRangeEndpoint_Start, &sel, TextPatternRangeEndpoint_End).ok()?;
            ra.MoveEndpointByUnit(TextPatternRangeEndpoint_End, CHARACTER, AFTER_MAX as i32).ok()?;
            if let Some(d) = &doc
                && ra.CompareEndpoints(TextPatternRangeEndpoint_End, d, TextPatternRangeEndpoint_End).unwrap_or(0) > 0
            {
                ra.MoveEndpointByRange(TextPatternRangeEndpoint_End, d, TextPatternRangeEndpoint_End).ok()?;
            }
            let after = text_of(&ra, (AFTER_MAX * 2 + 64) as i32).unwrap_or_default();
            let mode = StepMode::detect(&before, -moved);
            let window = Window {
                before: normalize_units(&before),
                picked: normalize_units(&picked),
                after: normalize_units(&after),
                picked_cut: cut,
            };
            Some((window, anchor, mode))
        }
    }

    /// The caret's rectangle, and which way it was found.
    fn caret_of(
        &self,
        anchor: Option<&IUIAutomationTextRange>,
        w: &Window,
        bounds: Option<&Rect>,
        gti: Option<&GUITHREADINFO>,
    ) -> (Option<Rect>, &'static str) {
        let ok = |r: &Rect| caret_ok(r, bounds);
        if let Some(a) = anchor {
            // 1. The range's own rectangle (a degenerate range often has none).
            if let Some(r) = rects_of_range(a).into_iter().find(|r| ok(r)) {
                return (Some(r), "range");
            }
            // 2. A character to the right (its left edge), unless the caret is at the end of a line, or to the left (its right edge).
            let right_first = w.after.text.chars().next().is_some_and(|c| c != '\n');
            let left_ok = w.before.text.chars().last().is_some_and(|c| c != '\n');
            let tries: [(bool, bool); 2] = if right_first { [(true, true), (false, left_ok)] } else { [(false, left_ok), (true, false)] };
            for (right, allowed) in tries {
                if !allowed {
                    continue;
                }
                // SAFETY: COM calls on a range we hold.
                let one = unsafe {
                    a.Clone().ok().and_then(|c| {
                        let (ep, n) = if right { (TextPatternRangeEndpoint_End, 1) } else { (TextPatternRangeEndpoint_Start, -1) };
                        (c.MoveEndpointByUnit(ep, CHARACTER, n).ok()? != 0).then_some(c)
                    })
                };
                if let Some(c) = one
                    && let Some(r) = rects_of_range(&c).into_iter().next().map(|r| caret_from_char(&r, right)).filter(|r| ok(r))
                {
                    return (Some(r), if right { "next-character" } else { "previous-character" });
                }
            }
        }
        // 3. The accessible caret, 4. the thread info's caret (a classic control, read by messages, has its caret there, and asking for it
        // costs one call, not a round trip into the program: first).
        if anchor.is_none()
            && let Some(g) = gti
            && let Some(r) = caret_gui_thread(g).filter(|r| ok(r))
        {
            return (Some(r), "guithreadinfo");
        }
        if let Some(g) = gti {
            let h = if !g.hwndCaret.is_invalid() { g.hwndCaret } else { g.hwndFocus };
            if !h.is_invalid()
                && let Some(r) = caret_accessible(h).filter(|r| ok(r))
            {
                return (Some(r), "accessible");
            }
            if let Some(r) = caret_gui_thread(g).filter(|r| ok(r)) {
                return (Some(r), "guithreadinfo");
            }
        }
        (None, "none")
    }

    fn class_list(&self, el: &IUIAutomationElement, own: &str) -> Vec<String> {
        let mut out: Vec<String> = own.split_whitespace().map(str::to_string).collect();
        // Firefox gives no class list through UI Automation, but its AutomationId is the element's `id`, and `grayling/web` gives a box without an `id` one that starts with
        // `grayling-box`.
        // SAFETY: a COM call on an element we hold.
        if unsafe { el.CurrentAutomationId().ok() }.is_some_and(|id| id.to_string().starts_with("grayling-box"))
            && !out.iter().any(|c| c == "grayling-box")
        {
            out.push("grayling-box".to_string());
        }
        // Up to three ancestors, inside the document: a web box that has suggestions of its own carries `grayling-box` on itself or a
        // wrapper around it.
        let mut cur = el.clone();
        for _ in 0..3 {
            let Some(p) = crate::win::uia::parent_of(self, &cur) else { break };
            // SAFETY: COM calls on an element we hold.
            let (ct, class) =
                unsafe { (p.CurrentControlType().map_or(0, |c| c.0), p.CurrentClassName().map(|b| b.to_string()).unwrap_or_default()) };
            if ct == UIA_DocumentControlTypeId.0 || ct == UIA_WindowControlTypeId.0 {
                break;
            }
            out.extend(class.split_whitespace().map(str::to_string));
            cur = p;
        }
        out.dedup();
        out
    }

    /// Whether a composition may be running in the box (`text::composing`): what the box says through `TextEditPattern.GetActiveComposition`, else the input method's composition
    /// string; and, where the box does not say, that an input method is open in a native mode.
    fn composing(&mut self, el: &IUIAutomationElement, gti: Option<&GUITHREADINFO>, classic: bool, chromium: bool) -> bool {
        let focus = gti.map(|g| g.hwndFocus).filter(|h| !h.is_invalid());
        // SAFETY: COM calls on a pattern and a range we hold; the IMM calls take the window that has the focus and release the context.
        unsafe {
            // (A classic control has no pattern to ask: it does not say.)
            let (mut box_says, mut uia) = (false, false);
            if !classic && let Ok(te) = el.GetCurrentPatternAs::<IUIAutomationTextEditPattern>(UIA_TextEditPatternId) {
                match te.GetActiveComposition() {
                    Ok(r) => (box_says, uia) = (true, text_of(&r, 2).is_some_and(|t| !t.is_empty())),
                    // (No composition comes back as a null range, which the bindings make an error with no code: the box answered.)
                    Err(e) => box_says = e.code().0 == 0,
                }
            }
            let mut imm = false;
            if let Some(h) = focus {
                let himc = ImmGetContext(h);
                if !himc.0.is_null() {
                    imm = ImmGetCompositionStringW(himc, GCS_COMPSTR, None, 0) > 0;
                    let _ = ImmReleaseContext(h, himc);
                }
            }
            // The keyboard is only asked about when it can matter.
            let ime_state = focus.map(ime_state);
            // (Chromium's provider answers "no composition" whatever the input method does: it does not say.)
            let box_says = box_says && !chromium;
            let ime = !uia && !imm && !box_says && ime_state.is_some_and(|(i, o, c)| text::ime_native_open(i, o, c));
            // (Said when an input method is the keyboard: whether it is open and its mode, and what the box says.)
            if let Some((true, o, c)) = ime_state {
                let f = format!(
                    "input method: open {o}, conversion {c:#x}; the box says {box_says} (composition {uia}), the input context's string {imm}; composing {ime}"
                );
                if f != self.last_ime_fact {
                    self.diag.fact(&f);
                    self.last_ime_fact = f;
                }
            }
            text::composing(box_says, uia, imm, ime)
        }
    }

    // ---- ranges of the last box read

    /// The range of the bytes `start..end` of the last box's text (`before + picked + after`), checked against `expect` (what the loop
    /// believes stands there): `None` when it cannot be found or what it holds is not that.
    pub fn range_for(&self, id: u64, start: usize, end: usize, expect: Option<&str>) -> Option<IUIAutomationTextRange> {
        let ctx = self.ctx.as_ref().filter(|c| c.id == id && c.path == Path::Uia)?;
        let anchor = ctx.anchor.as_ref()?;
        let (rs, re) = ctx.window.raw_range(start, end)?;
        let caret = ctx.window.caret_raw();
        let (ss, se) = (ctx.window.steps(ctx.mode, caret, rs)?, ctx.window.steps(ctx.mode, caret, re)?);
        // SAFETY: COM calls on ranges we hold. The end is moved first: when it goes behind the start, UI Automation moves the start
        // along, so the start is then at `se.min(0)` and is moved from there.
        let r = unsafe {
            let r = anchor.Clone().ok()?;
            r.MoveEndpointByUnit(TextPatternRangeEndpoint_End, CHARACTER, se).ok()?;
            r.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, CHARACTER, ss - se.min(0)).ok()?;
            r
        };
        let want = expect.map(str::to_string).or_else(|| ctx.window.slice(start, end))?;
        let got = normalize_units(&text_of(&r, (want.len() * 2 + 64) as i32)?);
        (got.text == want).then_some(r)
    }

    /// The rectangles of stretches of the last box's text, one list (a rectangle for each line) for each stretch; empty when a stretch
    /// cannot be found.
    pub fn rects_of(&mut self, id: u64, digest: u64, spans: &[(usize, usize)]) -> Vec<Vec<Rect>> {
        if self.ctx.as_ref().is_none_or(|c| c.id != id || c.digest != digest) {
            return spans.iter().map(|_| Vec::new()).collect();
        }
        if self.ctx.as_ref().is_some_and(|c| c.path != Path::Uia) {
            return self.native_rects(spans);
        }
        let mut miss = 0;
        let out: Vec<Vec<Rect>> = spans
            .iter()
            .map(|&(s, e)| match self.range_for(id, s, e, None) {
                Some(r) => rects_of_range(&r),
                None => {
                    miss += 1;
                    Vec::new()
                }
            })
            .collect();
        if miss > 0 {
            self.fact_once(&format!("span rectangles missed {miss} of {}", spans.len()));
        }
        out
    }

    /// The caret moved, or the box: hands the focus to the worker's own bookkeeping and tells the loop.
    pub fn on_focus_changed(&mut self) {
        use grayling_app::system::Event;
        // SAFETY: COM calls on the automation object and an element this thread holds.
        let ev = unsafe {
            match self.auto.GetFocusedElement() {
                Ok(el) => {
                    let id = element_id(&el);
                    self.bind(&el, id);
                    let native = el.CurrentNativeWindowHandle().ok().filter(|h| !h.is_invalid());
                    // A box the program does not say anything about may be a text box: the loop reads it, and again.
                    if classify(&el, native).map_or(true, |c| c.text_box || c.password) { Event::Focus } else { Event::Blur }
                }
                Err(e) if e.code().0 as u32 == UIA_TIMEOUT => Event::Focus,
                Err(_) => Event::Blur,
            }
        };
        self.emitter.post(ev);
    }
}

/// The keyboard of the window with the focus: whether it is an input method (`ImmIsIME` of its thread's layout) and, if so, whether it is open and its conversion mode
/// (`WM_IME_CONTROL` with `IMC_GETOPENSTATUS` and `IMC_GETCONVERSIONMODE` to `ImmGetDefaultIMEWnd`, with a 50 ms limit: a program that hangs costs that, not the loop).
fn ime_state(hwnd: HWND) -> (bool, bool, u32) {
    use windows::Win32::UI::Input::Ime::{ImmGetDefaultIMEWnd, ImmIsIME};
    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, WM_IME_CONTROL};
    const IMC_GETCONVERSIONMODE: usize = 0x0001;
    const IMC_GETOPENSTATUS: usize = 0x0005;
    // SAFETY: plain queries of a window handle and its thread's layout.
    let (is_ime, ime_wnd) = unsafe {
        let tid = GetWindowThreadProcessId(hwnd, None);
        (ImmIsIME(GetKeyboardLayout(tid)).as_bool(), ImmGetDefaultIMEWnd(hwnd))
    };
    if !is_ime || ime_wnd.is_invalid() {
        return (false, false, 0);
    }
    let ask = |what: usize| crate::win::com::send_plain(ime_wnd, WM_IME_CONTROL, what, 0, 50);
    match (ask(IMC_GETOPENSTATUS), ask(IMC_GETCONVERSIONMODE)) {
        (Some(open), Some(conv)) => (true, open != 0, conv as u32),
        _ => (true, false, 0),
    }
}

/// The font of a classic control, as it says (`WM_GETFONT`): family, size in physical pixels (the em), the text colour the system gives edit controls.
fn classic_font(ed: EditWindow) -> Option<Font> {
    let (lf, _) = crate::win::gdi::control_logfont(ed.hwnd);
    let lf = lf?;
    let line = crate::win::gdi::line_of(&lf)?;
    let c = unsafe { windows::Win32::Graphics::Gdi::GetSysColor(windows::Win32::Graphics::Gdi::COLOR_WINDOWTEXT) };
    Some(Font {
        family: Some(crate::win::gdi::face(&lf)).filter(|f| !f.is_empty()),
        size: Some(line.em),
        color: Some([(c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8, 255]),
        ..Font::default()
    })
}

/// What the font of a Chromium box needs besides the range: the program, and where the choice by width is kept (for the box `id` and the caret's `line`).
struct Chromium<'a> {
    app: &'a App,
    /// The window's title (a web app is found by it; only compared).
    title: &'a str,
    guess: &'a mut Option<GuessCache>,
    id: u64,
    line: i64,
}

/// The font a web font no table knows is, from the width of the text before the caret (`Fonts::guess`): the caret's line from its start to the caret and
/// the lines before it in the box, 40 characters in all at most, and the width each line's range gives. Made again when the text has grown by 8
/// characters (or while it is too short and more comes), else the choice is kept (the same box and line); under 8 characters in all gives none.
fn guess_font(
    anchor: &IUIAutomationTextRange,
    w: &Window,
    dpi: u32,
    font: &Font,
    fonts: &crate::win::fonts::Fonts,
    ch: &mut Chromium,
) -> Option<String> {
    let (cache, id, line) = (&mut *ch.guess, ch.id, ch.line);
    let is_break = |c: &char| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
    let available = w.before.text.chars().rev().filter(|c| !is_break(c)).take(crate::layout::GUESS_MAX_CHARS).count();
    if let Some(c) = cache.as_ref().filter(|c| c.id == id && c.line == line)
        && !crate::layout::guess_again(c.typed, available, c.decided)
    {
        return c.family.clone();
    }
    let (family, note, typed) = measure_line(anchor, &w.before.text, font, fonts, dpi);
    // A font chosen for this line stays when a later look cannot tell (the line grew, and its tail is a text that does not tell the fonts apart).
    let family = family.or_else(|| cache.as_ref().filter(|c| c.id == id && c.line == line).and_then(|c| c.family.clone()));
    let decided = family.is_some() || typed >= crate::layout::GUESS_MAX_CHARS;
    *cache = Some(GuessCache { id, line, typed, decided, family: family.clone(), note, said: false });
    family
}

/// A line's range (or the stretch of it the budget allows) as a piece for the width: its text (the last `left` characters of it) and its rectangle's width and
/// height; `None` when it is not one stretch of one line (see `layout::line_piece`).
fn piece_of(r: &IUIAutomationTextRange, left: usize, earlier: bool, expect: Option<&str>) -> Option<(String, f64, f64)> {
    let units = text_of(r, 400)?;
    let text = String::from_utf16_lossy(&units);
    let text = crate::layout::line_piece(&text, earlier)?.to_string();
    // A line above the caret's is the box's only when the box's own text says so.
    if expect.is_some_and(|e| e != text) {
        return None;
    }
    let n = text.chars().count();
    // SAFETY: COM calls on a range we hold (a clone, so the line's own range stays).
    let (r, text) = if n > left {
        let cut = n - left;
        let c = unsafe { r.Clone().ok()? };
        // (Line breaks at the end of the range are not in the text, so the cut is counted from its start.)
        unsafe { c.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, CHARACTER, cut as i32).ok()? };
        (c, text.chars().skip(cut).collect::<String>())
    } else {
        (unsafe { r.Clone().ok()? }, text)
    };
    let rects = rects_of_range(&r);
    // One line only: the rectangles of a range that wraps are not one stretch of text.
    let first = rects.first()?;
    if rects.iter().any(|c| (c.y - first.y).abs() > 2.0) {
        return None;
    }
    Some((text, rects.iter().map(|c| c.w).sum::<f64>(), first.h))
}

/// The width the program gives to the text from the caret's line's start to the caret and to the lines before it (40 characters back at most), what
/// `Fonts::guess` makes of it, and how many characters were measured.
fn measure_line(
    anchor: &IUIAutomationTextRange,
    before: &str,
    font: &Font,
    fonts: &crate::win::fonts::Fonts,
    dpi: u32,
) -> (Option<String>, String, usize) {
    let no = |why: &str| (None, why.to_string(), 0);
    let max = crate::layout::GUESS_MAX_CHARS;
    // SAFETY: COM calls on ranges we hold.
    let (line, mut pieces, char_h) = unsafe {
        let Ok(line) = anchor.Clone() else { return no("no range") };
        if line.ExpandToEnclosingUnit(TextUnit_Line).is_err() {
            return no("the line is not a unit of the range");
        }
        let Ok(r) = line.Clone() else { return no("no range") };
        if r.MoveEndpointByRange(TextPatternRangeEndpoint_End, anchor, TextPatternRangeEndpoint_Start).is_err() {
            return no("the range does not end at the caret");
        }
        let first = piece_of(&r, max, false, None);
        // (A caret on an empty line has no text on it: the lines before it are measured.)
        let empty = text_of(&r, 4).is_some_and(|t| t.is_empty());
        if first.is_none() && !empty {
            return no("the text on the line is not one stretch of one line");
        }
        match first {
            Some((t, w, h)) => (line, vec![(t, w)], h),
            None => (line, Vec::new(), 0.0),
        }
    };
    // The lines above the caret's, while there is room for them and they are the box's own lines (the text before the caret says what they are: a range moved
    // up by a line can leave the box): the program's own lines (`Move` by a line); a blank line is passed over, any other that cannot be measured ends it.
    let mut char_h = char_h;
    let mut chars: usize = pieces.iter().map(|p| p.0.chars().count()).sum();
    let mut above = crate::layout::lines_above(before).into_iter().peekable();
    for _ in 0..8 {
        let Some(expect) = above.peek().copied() else { break };
        // SAFETY: COM call on a range we hold; `Move` gives the number of lines moved.
        if chars >= max || unsafe { line.Move(TextUnit_Line, -1) }.unwrap_or(0) == 0 {
            break;
        }
        if let Some((t, w, h)) = piece_of(&line, max - chars, !pieces.is_empty(), Some(expect)) {
            chars += t.chars().count();
            if char_h == 0.0 {
                char_h = h;
            }
            pieces.insert(0, (t, w));
            above.next();
        } else if text_of(&line, 4).is_none_or(|t| crate::layout::line_piece(&String::from_utf16_lossy(&t), false).is_some()) {
            break;
        }
    }
    if pieces.is_empty() || char_h <= 0.0 {
        return no("no text on the line or the lines before it");
    }
    let (family, note) = fonts.guess(font, &pieces, char_h, dpi);
    (family, note, chars)
}

/// The font of the character before the caret (else the one after it): family, size in physical pixels, colour; `None` when the program
/// does not say, or the text is of mixed fonts there.
///
/// Chromium (`chromium` is the program: browsers, Electron) says the size of the page's text without the page's zoom. The zoom is found from the
/// character's rectangle: its height against ascent + descent of the font the grey text will be drawn in (when the font is found), at the size
/// said; the size is then made as many times larger (`layout::zoom_ratio`).
fn font_of(anchor: &IUIAutomationTextRange, w: &Window, dpi: u32, chromium: Option<Chromium>) -> Option<Font> {
    // SAFETY: COM calls on a range we hold.
    let r = unsafe {
        let r = anchor.Clone().ok()?;
        let back = w.before.chars() > 0 && !w.before.text.ends_with('\n');
        let (ep, n) = if back { (TextPatternRangeEndpoint_Start, -1) } else { (TextPatternRangeEndpoint_End, 1) };
        if r.MoveEndpointByUnit(ep, CHARACTER, n).ok()? == 0 {
            return None;
        }
        r
    };
    let family = attr(&r, UIA_FontNameAttributeId).and_then(|v| variant_str(&v));
    let size =
        attr(&r, UIA_FontSizeAttributeId).and_then(|v| variant_f64(&v)).filter(|s| *s > 0.0 && s.is_finite()).map(|pt| pt_to_px(pt, dpi));
    let color = attr(&r, UIA_ForegroundColorAttributeId)
        .and_then(|v| variant_i32(&v))
        .filter(|c| *c >= 0)
        .map(|c| [(c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8, 255]);
    // Bold from the weight (600 and over), italic as the program says; a mixed value says neither.
    let bold = attr(&r, UIA_FontWeightAttributeId).and_then(|v| variant_i32(&v)).is_some_and(|w| w >= 600);
    let italic = attr(&r, UIA_IsItalicAttributeId).and_then(|v| variant_bool(&v)).unwrap_or(false);
    if family.is_none() && size.is_none() && color.is_none() {
        return None;
    }
    let mut font = Font { family, size, color, bold, italic };
    if let (Some(mut ch), Some(px)) = (chromium, font.size)
        && let Some(fonts) = crate::win::fonts::shared()
    {
        let mut res = fonts.resolve(Some(&font), ch.app, ch.title);
        // A web font that no table knows: the font its text's width on the line says it is (Segoe UI when none fits).
        if !res.found
            && let Some(name) = guess_font(anchor, w, dpi, &font, fonts, &mut ch)
        {
            font.family = Some(name);
            res = fonts.resolve(Some(&font), ch.app, ch.title);
        }
        // The family it is, said outright: the grey text is drawn in it without the window's title.
        if res.found {
            font.family = Some(res.face.family.clone());
        }
        let char_h = crate::win::read::rects_of_range(&r).first().map(|c| c.h);
        // Only a font that was found has a height to compare with (Segoe UI instead of a page's font would be a guess).
        if let (true, Some(char_h), Some(font_h)) = (res.found, char_h, fonts.line_height(&res.face, px)) {
            font.size = Some(px * crate::layout::zoom_ratio(char_h, font_h));
        }
    }
    Some(font)
}
