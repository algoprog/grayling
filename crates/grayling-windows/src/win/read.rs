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
use grayling_app::system::{BoxState, Font, Rect};
use windows::Win32::Foundation::{E_ACCESSDENIED, HWND, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_SWITCHDESKTOP, OpenInputDesktop};
use windows::Win32::System::Variant::{VARIANT, VT_BSTR, VT_I4, VT_R8};
use windows::Win32::UI::Accessibility::{
    AccessibleObjectFromWindow, IAccessible, IUIAutomationElement, IUIAutomationTextEditPattern, IUIAutomationTextPattern,
    IUIAutomationTextPattern2, IUIAutomationTextRange, IUIAutomationValuePattern, TextPatternRangeEndpoint_End,
    TextPatternRangeEndpoint_Start, TextUnit_Character, UIA_AriaPropertiesPropertyId, UIA_ComboBoxControlTypeId, UIA_DocumentControlTypeId,
    UIA_EditControlTypeId, UIA_FontNameAttributeId, UIA_FontSizeAttributeId, UIA_ForegroundColorAttributeId, UIA_TEXTATTRIBUTE_ID,
    UIA_TextEditPatternId, UIA_TextPattern2Id, UIA_TextPatternId, UIA_ValuePatternId, UIA_WindowControlTypeId,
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

/// IAccessible2's state `SUPPORTS_AUTOCOMPLETION`: the box completes (Chromium sets it for any `aria-autocomplete` and gives no attribute to say which).
const IA2_STATE_SUPPORTS_AUTOCOMPLETION: u32 = 0x0008_0000;

/// IAccessible2's attributes of the element (`autocomplete:inline;...`), for the programs that carry ARIA there and not in UI Automation's `AriaProperties`
/// (Chromium gives its own short list without `autocomplete`; Firefox gives none): the element's IAccessible, from the LegacyIAccessible pattern, asked for
/// IAccessible2 through `IServiceProvider::QueryService`, and `get_attributes` called by its place in the interface (IAccessible2 is not in the headers the
/// bindings are made from: IUnknown's 3 methods, IDispatch's 4, IAccessible's 21, then IAccessible2's 17 before it: `get_attributes` is the 46th, index 45).
fn ia2_attributes(el: &IUIAutomationElement, focus_hwnd: Option<HWND>) -> Result<(String, u32), String> {
    use windows::Win32::System::Com::{IDispatch, IServiceProvider};
    use windows::Win32::UI::Accessibility::{IUIAutomationLegacyIAccessiblePattern, UIA_LegacyIAccessiblePatternId};
    use windows::core::{BSTR, GUID, Interface};
    /// IAccessible2's interface id.
    const IID_IACCESSIBLE2: GUID = GUID::from_u128(0xE89F726E_C4F4_4C19_BB19_B647D7FA8478);
    // SAFETY: COM calls on interfaces we hold; the IAccessible2 pointer is an owned reference that is released below, and `get_attributes` is called through the
    // interface's own table with the signature `HRESULT (IAccessible2*, BSTR*)`, its BSTR taken over (and freed) by `BSTR`.
    unsafe {
        // The element's IAccessible: from the LegacyIAccessible pattern (Firefox's bridge gives it), else, as MSAA clients do, the window's client object and its focused
        // child (Chromium's own UI Automation provider gives a pattern with no IAccessible).
        let from_pattern = el
            .GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId)
            .ok()
            .and_then(|p| p.GetIAccessible().ok());
        let acc = match from_pattern {
            Some(a) => a,
            None => {
                let h = focus_hwnd.ok_or("no IAccessible from the pattern, and no window")?;
                let mut p: *mut std::ffi::c_void = std::ptr::null_mut();
                AccessibleObjectFromWindow(h, 0xFFFF_FFFC /* OBJID_CLIENT */, &IAccessible::IID, &mut p)
                    .map_err(|e| format!("no client object {}", hr(&e)))?;
                if p.is_null() {
                    return Err("no client object (null)".into());
                }
                let root = IAccessible::from_raw(p);
                let child = root.accFocus().map_err(|e| format!("no focus child {}", hr(&e)))?;
                match IDispatch::try_from(&child).ok().and_then(|d| d.cast::<IAccessible>().ok()) {
                    Some(a) => a,
                    None => root,
                }
            }
        };
        let sp: IServiceProvider = acc.cast().map_err(|e| format!("no IServiceProvider {}", hr(&e)))?;
        let mut p: *mut std::ffi::c_void = std::ptr::null_mut();
        // (The service is IAccessible's own id, as IAccessible2's documents say.)
        let q = (Interface::vtable(&sp).QueryService)(sp.as_raw(), &IAccessible::IID, &IID_IACCESSIBLE2, &mut p);
        if q.is_err() || p.is_null() {
            return Err(format!("no IAccessible2 {:#010x}", q.0 as u32));
        }
        let vtbl = *(p as *const *const usize);
        type GetAttributes = unsafe extern "system" fn(*mut std::ffi::c_void, *mut BSTR) -> windows::core::HRESULT;
        let get: GetAttributes = std::mem::transmute(*vtbl.add(45));
        let mut out = BSTR::new();
        let r = get(p, &mut out);
        // `get_states` (index 35): IA2_STATE_SUPPORTS_AUTOCOMPLETION is 0x80000.
        type GetStates = unsafe extern "system" fn(*mut std::ffi::c_void, *mut i32) -> windows::core::HRESULT;
        let get_states: GetStates = std::mem::transmute(*vtbl.add(35));
        let mut states = 0i32;
        if get_states(p, &mut states).is_err() {
            states = 0;
        }
        // Release (IUnknown's third method).
        let release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
        release(p);
        if r.is_err() { Err(format!("get_attributes {:#010x}", r.0 as u32)) } else { Ok((out.to_string(), states as u32)) }
    }
}

fn classify(el: &IUIAutomationElement, native: Option<HWND>) -> Cls {
    // SAFETY: COM calls on an element we hold.
    unsafe {
        let ct = el.CurrentControlType().map_or(0, |c| c.0);
        let class = el.CurrentClassName().map(|b| b.to_string()).unwrap_or_default();
        let framework = el.CurrentFrameworkId().map(|b| b.to_string()).unwrap_or_default();
        let enabled = el.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(true);
        let password = el.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(false);
        let tp = el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok();
        let vp = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).ok();
        let te = el.GetCurrentPatternAs::<IUIAutomationTextEditPattern>(UIA_TextEditPatternId).ok();
        let writable = vp.as_ref().and_then(|v| v.CurrentIsReadOnly().ok()).map(|b| !b.as_bool());
        let edit_class = crate::win::classic::edit_kind(&class).is_some();
        let native_readonly = native.is_some_and(classic::is_read_only);
        let by_type = ct == UIA_EditControlTypeId.0 || ct == UIA_ComboBoxControlTypeId.0;
        let doc_like = ct == UIA_DocumentControlTypeId.0 || ct == 50025 /* Custom */ || ct == 50026 /* Group */ || te.is_some();
        // Firefox gives a contenteditable as a focusable Group with a TextPattern and nothing that says it can be edited (no
        // ValuePattern, no TextEditPattern): a focused one is taken as editable.
        let gecko_editable = framework == "Gecko"
            && (ct == 50026 || ct == 50025)
            && tp.is_some()
            && el.CurrentIsKeyboardFocusable().is_ok_and(|b| b.as_bool());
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
        let aria = el.GetCurrentPropertyValue(UIA_AriaPropertiesPropertyId).ok().and_then(|v| variant_str(&v)).unwrap_or_default();
        // Firefox carries the box's ARIA in IAccessible2's attributes. Chromium gives `aria-autocomplete` in neither UI Automation's AriaProperties nor IAccessible2 (attribute
        // or state: found on the runners, docs/notes-windows.md), and asking it for IAccessible2 turns more of its accessibility on: only Firefox is asked.
        let web = framework == "Gecko";
        let ia2 = if text_box && web {
            Some(ia2_attributes(el, native.or_else(|| gui_thread_info().map(|g| g.hwndFocus).filter(|h| !h.is_invalid()))))
        } else {
            None
        };
        let own_suggestions = text_box
            && (text::aria_own_suggestions(&aria)
                || matches!(&ia2, Some(Ok((a, st))) if text::ia2_own_suggestions(a) || (!text::ia2_has_autocomplete(a) && st & IA2_STATE_SUPPORTS_AUTOCOMPLETION != 0)));
        let ia2_names = match &ia2 {
            Some(Ok((a, st))) => {
                format!("{} states={st:#x}", a.split(';').filter_map(|kv| kv.split_once(':').map(|(k, _)| k)).collect::<Vec<_>>().join(","))
            }
            Some(Err(why)) => why.clone(),
            None => "not asked".into(),
        };
        Cls {
            ct,
            class,
            framework,
            password,
            tp,
            vp,
            editable: editable && enabled,
            text_box,
            own_suggestions,
            aria_names: format!("{} | ia2 {ia2_names}", text::aria_names(&aria)),
        }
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
                let focused = crate::win::perf::R_GFE.time(|| unsafe { self.auto.GetFocusedElement() });
                let t_props = std::time::Instant::now();
                let el = match focused {
                    Ok(e) => e,
                    Err(e) => {
                        self.ctx = None;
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
                let pid = unsafe { el.CurrentProcessId().unwrap_or(0) } as u32;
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
                let cls = classify(&el, native);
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
        let got = crate::win::perf::R_TEXT.time(|| self.read_text(&el, &cls, focus_hwnd));
        let Some(got) = got else {
            self.ctx = None;
            self.fact_once(&format!("focus {kind} no-text-source"));
            return None;
        };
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
                (Some(a), _) => font_of(a, w, dpi),
                // A classic control read by messages: its own font, from the control.
                (None, Some(ed)) => classic_font(ed),
                (None, None) => None,
            }),
        };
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
        b.composing = crate::win::perf::R_COMPOSING.time(|| self.composing(&el, gti.as_ref(), got.path == Path::Classic));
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

    fn composing(&self, el: &IUIAutomationElement, gti: Option<&GUITHREADINFO>, classic: bool) -> bool {
        // SAFETY: COM calls on a pattern and a range we hold; the IMM calls take the window that has the focus and release the context.
        unsafe {
            // (A classic control has no active composition to ask UI Automation for: the input method's own is looked at below.)
            if !classic
                && let Ok(te) = el.GetCurrentPatternAs::<IUIAutomationTextEditPattern>(UIA_TextEditPatternId)
                && let Ok(r) = te.GetActiveComposition()
                && text_of(&r, 2).is_some_and(|t| !t.is_empty())
            {
                return true;
            }
            if let Some(g) = gti.filter(|g| !g.hwndFocus.is_invalid()) {
                let himc = ImmGetContext(g.hwndFocus);
                if !himc.0.is_null() {
                    let n = ImmGetCompositionStringW(himc, GCS_COMPSTR, None, 0);
                    let _ = ImmReleaseContext(g.hwndFocus, himc);
                    return n > 0;
                }
            }
        }
        false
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
                    let cls = classify(&el, native);
                    if cls.text_box || cls.password { Event::Focus } else { Event::Blur }
                }
                Err(_) => Event::Blur,
            }
        };
        self.emitter.post(ev);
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
    })
}

/// The font of the character before the caret (else the one after it): family, size in physical pixels, colour; `None` when the program
/// does not say, or the text is of mixed fonts there.
fn font_of(anchor: &IUIAutomationTextRange, w: &Window, dpi: u32) -> Option<Font> {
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
    if family.is_none() && size.is_none() && color.is_none() {
        return None;
    }
    Some(Font { family, size, color })
}
