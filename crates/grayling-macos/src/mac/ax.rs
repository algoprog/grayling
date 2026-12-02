//! A small safe wrapper over `AXUIElement`, `AXValue` and `AXObserver` (HIServices). Every call has a messaging timeout of 0.25 s, so a
//! hung program costs a quarter of a second and not the five seconds of the default; every error code has a name; nothing here logs.
//!
//! # Why the `unsafe` in this file is sound
//!
//! * The bindings (`objc2-application-services`) take references to live CF objects; ours are `CFRetained`, which keep them alive for as
//!   long as the call lasts.
//! * Out parameters are `*const CFType` slots that start null; a copy function that succeeds hands over one retained object, which is
//!   taken by `CFRetained::from_raw` exactly once (a null slot is `NoValue`).
//! * Values passed to `AXValueGetValue` are plain C structs of the size the `AXValueType` says.
//! * An observer's callback gets a `refcon` that the caller keeps alive for as long as the observer exists (see `worker.rs`).

use objc2_application_services::{AXCopyMultipleAttributeOptions, AXObserver, AXObserverCallback, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFHash, CFIndex, CFNumber, CFRange, CFRetained, CFRunLoop, CFRunLoopSource, CFString, CFType,
    CGPoint, CGRect, CGSize, kCFRunLoopDefaultMode,
};
use std::ffi::c_void;
use std::hash::{Hash, Hasher};
use std::ptr::{self, NonNull};

use grayling_app::system::Rect;

/// How long one call to a program may take.
pub const MESSAGING_TIMEOUT: f32 = 0.25;

/// An `AXError` that was not success, by number.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AxError(pub i32);

impl AxError {
    pub const FAILURE: AxError = AxError(-25200);
    pub const ILLEGAL_ARGUMENT: AxError = AxError(-25201);
    pub const INVALID_ELEMENT: AxError = AxError(-25202);
    pub const INVALID_OBSERVER: AxError = AxError(-25203);
    pub const CANNOT_COMPLETE: AxError = AxError(-25204);
    pub const ATTRIBUTE_UNSUPPORTED: AxError = AxError(-25205);
    pub const ACTION_UNSUPPORTED: AxError = AxError(-25206);
    pub const NOTIFICATION_UNSUPPORTED: AxError = AxError(-25207);
    pub const NOT_IMPLEMENTED: AxError = AxError(-25208);
    pub const NOTIFICATION_ALREADY_REGISTERED: AxError = AxError(-25209);
    pub const NOTIFICATION_NOT_REGISTERED: AxError = AxError(-25210);
    pub const API_DISABLED: AxError = AxError(-25211);
    pub const NO_VALUE: AxError = AxError(-25212);
    pub const PARAMETERIZED_UNSUPPORTED: AxError = AxError(-25213);
    pub const NOT_ENOUGH_PRECISION: AxError = AxError(-25214);
    /// Not an Apple code: the value had another type than asked for.
    pub const WRONG_TYPE: AxError = AxError(-1);

    /// The name of the code, as Apple's header has it.
    pub fn name(self) -> &'static str {
        match self.0 {
            0 => "kAXErrorSuccess",
            -25200 => "kAXErrorFailure",
            -25201 => "kAXErrorIllegalArgument",
            -25202 => "kAXErrorInvalidUIElement",
            -25203 => "kAXErrorInvalidUIElementObserver",
            -25204 => "kAXErrorCannotComplete",
            -25205 => "kAXErrorAttributeUnsupported",
            -25206 => "kAXErrorActionUnsupported",
            -25207 => "kAXErrorNotificationUnsupported",
            -25208 => "kAXErrorNotImplemented",
            -25209 => "kAXErrorNotificationAlreadyRegistered",
            -25210 => "kAXErrorNotificationNotRegistered",
            -25211 => "kAXErrorAPIDisabled",
            -25212 => "kAXErrorNoValue",
            -25213 => "kAXErrorParameterizedAttributeUnsupported",
            -25214 => "kAXErrorNotEnoughPrecision",
            -1 => "wrong type of value",
            _ => "unknown AXError",
        }
    }

    /// The program did not answer in time (or is busy for good).
    pub fn is_hung(self) -> bool {
        self == AxError::CANNOT_COMPLETE
    }

    /// The attribute is simply not there (not a failure of the program).
    pub fn is_absent(self) -> bool {
        matches!(self, AxError::ATTRIBUTE_UNSUPPORTED | AxError::NO_VALUE | AxError::PARAMETERIZED_UNSUPPORTED | AxError::NOT_IMPLEMENTED)
    }
}

impl std::fmt::Debug for AxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}({})", self.name(), self.0)
    }
}

impl std::fmt::Display for AxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}

pub type Result<T> = std::result::Result<T, AxError>;

fn check(e: objc2_application_services::AXError) -> Result<()> {
    if e.0 == 0 { Ok(()) } else { Err(AxError(e.0)) }
}

/// A value as the Accessibility API gives it.
pub type Value = CFRetained<CFType>;

/// Names of attributes and notifications (HIServices headers, and WebKit's for text markers).
pub mod names {
    pub const FOCUSED_UI_ELEMENT: &str = "AXFocusedUIElement";
    pub const FOCUSED_WINDOW: &str = "AXFocusedWindow";
    pub const MAIN_WINDOW: &str = "AXMainWindow";
    pub const WINDOW: &str = "AXWindow";
    pub const PARENT: &str = "AXParent";
    pub const CHILDREN: &str = "AXChildren";
    pub const DESCRIPTION: &str = "AXDescription";
    pub const START_TEXT_MARKER: &str = "AXStartTextMarker";
    pub const MARKER_FOR_INDEX: &str = "AXTextMarkerForIndex";
    pub const PREVIOUS_LINE_START_MARKER: &str = "AXPreviousLineStartTextMarkerForTextMarker";
    pub const ROLE: &str = "AXRole";
    pub const SUBROLE: &str = "AXSubrole";
    pub const TITLE: &str = "AXTitle";
    pub const VALUE: &str = "AXValue";
    pub const FRAME: &str = "AXFrame";
    pub const POSITION: &str = "AXPosition";
    pub const SIZE: &str = "AXSize";
    pub const EDITABLE: &str = "AXEditable";
    pub const EDITABLE_ANCESTOR: &str = "AXEditableAncestor";
    pub const HIGHEST_EDITABLE_ANCESTOR: &str = "AXHighestEditableAncestor";
    pub const DOM_CLASS_LIST: &str = "AXDOMClassList";
    pub const DOM_IDENTIFIER: &str = "AXDOMIdentifier";
    pub const AUTOCOMPLETE_VALUE: &str = "AXAutocompleteValue";
    pub const NUMBER_OF_CHARACTERS: &str = "AXNumberOfCharacters";
    pub const SELECTED_TEXT_RANGE: &str = "AXSelectedTextRange";
    pub const SELECTED_TEXT: &str = "AXSelectedText";
    /// The text an input method (or a pending dead key) is still working on. (`AXMarkedTextRange` is not an attribute that any program has;
    /// AppKit and WebKit publish this one, and WebKit also `AXTextInputMarkedTextMarkerRange`.)
    pub const MARKED_TEXT_RANGE: &str = "AXTextInputMarkedRange";
    pub const INSERTION_POINT_LINE: &str = "AXInsertionPointLineNumber";
    pub const STRING_FOR_RANGE: &str = "AXStringForRange";
    pub const BOUNDS_FOR_RANGE: &str = "AXBoundsForRange";
    pub const ATTRIBUTED_STRING_FOR_RANGE: &str = "AXAttributedStringForRange";
    pub const RANGE_FOR_LINE: &str = "AXRangeForLine";
    pub const ENHANCED_USER_INTERFACE: &str = "AXEnhancedUserInterface";
    pub const MANUAL_ACCESSIBILITY: &str = "AXManualAccessibility";
    // Text markers (web content).
    pub const SELECTED_TEXT_MARKER_RANGE: &str = "AXSelectedTextMarkerRange";
    pub const MARKER_RANGE_FOR_ELEMENT: &str = "AXTextMarkerRangeForUIElement";
    pub const MARKER_RANGE_FOR_UNORDERED: &str = "AXTextMarkerRangeForUnorderedTextMarkers";
    pub const STRING_FOR_MARKER_RANGE: &str = "AXStringForTextMarkerRange";
    pub const START_MARKER_FOR_RANGE: &str = "AXStartTextMarkerForTextMarkerRange";
    pub const END_MARKER_FOR_RANGE: &str = "AXEndTextMarkerForTextMarkerRange";
    pub const NEXT_MARKER: &str = "AXNextTextMarkerForTextMarker";
    pub const PREVIOUS_MARKER: &str = "AXPreviousTextMarkerForTextMarker";
    pub const LEFT_LINE_MARKER_RANGE: &str = "AXLeftLineTextMarkerRangeForTextMarker";
    pub const BOUNDS_FOR_MARKER_RANGE: &str = "AXBoundsForTextMarkerRange";
    pub const INDEX_FOR_MARKER: &str = "AXIndexForTextMarker";
    pub const ATTRIBUTED_STRING_FOR_MARKER_RANGE: &str = "AXAttributedStringForTextMarkerRange";
    // Notifications.
    pub const N_FOCUSED_ELEMENT: &str = "AXFocusedUIElementChanged";
    pub const N_FOCUSED_WINDOW: &str = "AXFocusedWindowChanged";
    pub const N_MAIN_WINDOW: &str = "AXMainWindowChanged";
    pub const N_VALUE: &str = "AXValueChanged";
    pub const N_SELECTED_TEXT: &str = "AXSelectedTextChanged";
    pub const N_DESTROYED: &str = "AXUIElementDestroyed";
    pub const N_WINDOW_MOVED: &str = "AXWindowMoved";
    pub const N_WINDOW_RESIZED: &str = "AXWindowResized";
    // Font attributes of an attributed string.
    pub const A_FONT: &str = "AXFont";
    pub const A_FONT_NAME: &str = "AXFontName";
    pub const A_FONT_FAMILY: &str = "AXFontFamily";
    pub const A_FONT_SIZE: &str = "AXFontSize";
    pub const A_FONT_BOLD: &str = "AXFontBold";
    pub const A_FONT_ITALIC: &str = "AXFontItalic";
    pub const A_FOREGROUND: &str = "AXForegroundColor";
}

// ---- values

/// The UTF-16 units of a CFString.
pub fn units_of(s: &CFString) -> Vec<u16> {
    let n = s.length();
    if n <= 0 {
        return Vec::new();
    }
    let mut buf = vec![0u16; n as usize];
    // SAFETY: `buf` has room for `n` units, the string's length.
    unsafe { s.characters(CFRange { location: 0, length: n }, buf.as_mut_ptr()) };
    buf
}

pub fn range_value(r: CFRange) -> CFRetained<AXValue> {
    let mut r = r;
    // SAFETY: `r` is a CFRange, which is what `AXValueType::CFRange` stands for; the value copies it.
    unsafe { AXValue::new(AXValueType::CFRange, NonNull::from(&mut r).cast()) }.expect("AXValueCreate for a CFRange")
}

pub fn point_value(p: CGPoint) -> CFRetained<AXValue> {
    let mut p = p;
    // SAFETY: as `range_value`, for a CGPoint.
    unsafe { AXValue::new(AXValueType::CGPoint, NonNull::from(&mut p).cast()) }.expect("AXValueCreate for a CGPoint")
}

/// A `CFRange` out of a value (None when it is not one).
pub fn as_range(v: &CFType) -> Option<CFRange> {
    let a = v.downcast_ref::<AXValue>()?;
    // SAFETY: the type is checked first; a CFRange is written to the slot, which is one.
    unsafe {
        if a.r#type() != AXValueType::CFRange {
            return None;
        }
        let mut r = CFRange { location: 0, length: 0 };
        a.value(AXValueType::CFRange, NonNull::from(&mut r).cast()).then_some(r)
    }
}

pub fn as_rect(v: &CFType) -> Option<CGRect> {
    let a = v.downcast_ref::<AXValue>()?;
    // SAFETY: as `as_range`, for a CGRect.
    unsafe {
        if a.r#type() != AXValueType::CGRect {
            return None;
        }
        let mut r = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 0.0, height: 0.0 } };
        a.value(AXValueType::CGRect, NonNull::from(&mut r).cast()).then_some(r)
    }
}

pub fn as_point(v: &CFType) -> Option<CGPoint> {
    let a = v.downcast_ref::<AXValue>()?;
    // SAFETY: as `as_range`, for a CGPoint.
    unsafe {
        if a.r#type() != AXValueType::CGPoint {
            return None;
        }
        let mut p = CGPoint { x: 0.0, y: 0.0 };
        a.value(AXValueType::CGPoint, NonNull::from(&mut p).cast()).then_some(p)
    }
}

pub fn as_size(v: &CFType) -> Option<CGSize> {
    let a = v.downcast_ref::<AXValue>()?;
    // SAFETY: as `as_range`, for a CGSize.
    unsafe {
        if a.r#type() != AXValueType::CGSize {
            return None;
        }
        let mut s = CGSize { width: 0.0, height: 0.0 };
        a.value(AXValueType::CGSize, NonNull::from(&mut s).cast()).then_some(s)
    }
}

/// Whether the value is the `AXValue` that stands for an error (what `AXUIElementCopyMultipleAttributeValues` puts where an attribute failed).
fn is_error_value(v: &CFType) -> bool {
    match v.downcast_ref::<AXValue>() {
        // SAFETY: only the type is read.
        Some(a) => unsafe { a.r#type() == AXValueType::AXError },
        None => false,
    }
}

pub fn as_string(v: &CFType) -> Option<String> {
    v.downcast_ref::<CFString>().map(|s| s.to_string())
}

pub fn as_bool(v: &CFType) -> Option<bool> {
    v.downcast_ref::<CFBoolean>().map(|b| b.as_bool())
}

pub fn as_i64(v: &CFType) -> Option<i64> {
    v.downcast_ref::<CFNumber>().and_then(|n| n.as_i64())
}

pub fn as_f64(v: &CFType) -> Option<f64> {
    v.downcast_ref::<CFNumber>().and_then(|n| n.as_f64())
}

pub fn rect_of(r: CGRect) -> Rect {
    Rect { x: r.origin.x, y: r.origin.y, w: r.size.width, h: r.size.height }
}

// ---- elements

/// An accessibility element: a program, a window, a text box, a piece of a web page.
#[derive(Clone)]
pub struct Element(CFRetained<AXUIElement>);

impl PartialEq for Element {
    fn eq(&self, other: &Element) -> bool {
        *self.0 == *other.0
    }
}

impl Hash for Element {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl Element {
    fn wrap(e: CFRetained<AXUIElement>) -> Element {
        let el = Element(e);
        el.set_timeout(MESSAGING_TIMEOUT);
        el
    }

    /// The program with this process id.
    pub fn application(pid: i32) -> Element {
        // SAFETY: creates an element for a pid; no memory is touched.
        Element::wrap(unsafe { AXUIElement::new_application(pid) })
    }

    pub fn system_wide() -> Element {
        // SAFETY: as above.
        Element::wrap(unsafe { AXUIElement::new_system_wide() })
    }

    pub fn set_timeout(&self, seconds: f32) {
        // SAFETY: a plain call on a live element.
        unsafe { self.0.set_messaging_timeout(seconds) };
    }

    pub fn pid(&self) -> Option<i32> {
        let mut pid: libc::pid_t = 0;
        // SAFETY: `pid` is a valid slot.
        let e = unsafe { self.0.pid(NonNull::from(&mut pid)) };
        (e.0 == 0).then_some(pid)
    }

    /// A number that is the same for the same element (a hash; not an identity).
    pub fn token(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.hash(&mut h);
        h.finish() | 1
    }

    pub fn raw(&self) -> &AXUIElement {
        &self.0
    }

    /// The value of an attribute.
    pub fn attr(&self, name: &str) -> Result<Value> {
        let key = CFString::from_str(name);
        let mut out: *const CFType = ptr::null();
        // SAFETY: `out` is a valid slot; on success it holds one retained object, taken once below.
        let e = unsafe { self.0.copy_attribute_value(&key, NonNull::from(&mut out)) };
        check(e)?;
        NonNull::new(out as *mut CFType).map(|p| unsafe { CFRetained::from_raw(p) }).ok_or(AxError::NO_VALUE)
    }

    pub fn string(&self, name: &str) -> Result<String> {
        let v = self.attr(name)?;
        as_string(&v).ok_or(AxError::WRONG_TYPE)
    }

    pub fn bool(&self, name: &str) -> Result<bool> {
        let v = self.attr(name)?;
        as_bool(&v).ok_or(AxError::WRONG_TYPE)
    }

    pub fn int(&self, name: &str) -> Result<i64> {
        let v = self.attr(name)?;
        as_i64(&v).ok_or(AxError::WRONG_TYPE)
    }

    pub fn range(&self, name: &str) -> Result<CFRange> {
        let v = self.attr(name)?;
        as_range(&v).ok_or(AxError::WRONG_TYPE)
    }

    pub fn rect(&self, name: &str) -> Result<Rect> {
        let v = self.attr(name)?;
        as_rect(&v).map(rect_of).ok_or(AxError::WRONG_TYPE)
    }

    pub fn element(&self, name: &str) -> Result<Element> {
        let v = self.attr(name)?;
        v.downcast::<AXUIElement>().map(Element::wrap).map_err(|_| AxError::WRONG_TYPE)
    }

    /// The units of a string attribute.
    pub fn units(&self, name: &str) -> Result<Vec<u16>> {
        let v = self.attr(name)?;
        v.downcast_ref::<CFString>().map(units_of).ok_or(AxError::WRONG_TYPE)
    }

    /// The elements of an array attribute (the children), at most 3000.
    pub fn elements(&self, name: &str) -> Result<Vec<Element>> {
        let v = self.attr(name)?;
        let a = v.downcast_ref::<CFArray>().ok_or(AxError::WRONG_TYPE)?;
        // SAFETY: the array is read as the CFTypes it holds.
        let a: &CFArray<CFType> = unsafe { a.cast_unchecked() };
        Ok(a.iter().take(3000).filter_map(|x| x.downcast::<AXUIElement>().ok().map(Element::wrap)).collect())
    }

    /// The strings of an array attribute (a class list).
    pub fn strings(&self, name: &str) -> Result<Vec<String>> {
        let v = self.attr(name)?;
        let a = v.downcast_ref::<CFArray>().ok_or(AxError::WRONG_TYPE)?;
        // SAFETY: the array is read as the CFTypes it holds.
        let a: &CFArray<CFType> = unsafe { a.cast_unchecked() };
        Ok(a.iter().filter_map(|x| as_string(&x)).collect())
    }

    /// The names of the element's attributes.
    pub fn attribute_names(&self) -> Result<Vec<String>> {
        let mut out: *const CFArray = ptr::null();
        // SAFETY: `out` is a valid slot; on success it holds one retained array, taken once below.
        let e = unsafe { self.0.copy_attribute_names(NonNull::from(&mut out)) };
        check(e)?;
        let out = NonNull::new(out as *mut CFArray).map(|p| unsafe { CFRetained::from_raw(p) }).ok_or(AxError::NO_VALUE)?;
        // SAFETY: the array holds CFTypes.
        let items: &CFArray<CFType> = unsafe { out.cast_unchecked() };
        Ok(items.iter().filter_map(|v| as_string(&v)).collect())
    }

    /// Several attributes in one call to the program; one that failed is `None`.
    pub fn multi(&self, names: &[&str]) -> Result<Vec<Option<Value>>> {
        let keys: Vec<CFRetained<CFString>> = names.iter().map(|n| CFString::from_str(n)).collect();
        let arr = CFArray::from_retained_objects(&keys);
        // SAFETY: an array of CFStrings is read as an array of anything, as the API takes it.
        let arr: &CFArray = unsafe { arr.cast_unchecked() };
        let mut out: *const CFArray = ptr::null();
        // SAFETY: `out` is a valid slot; on success it holds one retained array, taken once below.
        let e = unsafe { self.0.copy_multiple_attribute_values(arr, AXCopyMultipleAttributeOptions(0), NonNull::from(&mut out)) };
        if let Err(err) = check(e) {
            // A program that does not do the combined call (or says it cannot) is asked one attribute at a time; one that hangs is not asked
            // again.
            if err.is_hung() || err == AxError::INVALID_ELEMENT || err == AxError::API_DISABLED {
                return Err(err);
            }
            return Ok(names.iter().map(|n| self.attr(n).ok()).collect());
        }
        let out = NonNull::new(out as *mut CFArray).map(|p| unsafe { CFRetained::from_raw(p) }).ok_or(AxError::NO_VALUE)?;
        // SAFETY: the array holds CFTypes.
        let items: &CFArray<CFType> = unsafe { out.cast_unchecked() };
        Ok(items.iter().map(|v| if is_error_value(&v) { None } else { Some(v) }).collect())
    }

    /// The value of a parameterized attribute (a string for a range, a rectangle for a range…).
    pub fn param(&self, name: &str, parameter: &CFType) -> Result<Value> {
        let key = CFString::from_str(name);
        let mut out: *const CFType = ptr::null();
        // SAFETY: as `attr`.
        let e = unsafe { self.0.copy_parameterized_attribute_value(&key, parameter, NonNull::from(&mut out)) };
        check(e)?;
        NonNull::new(out as *mut CFType).map(|p| unsafe { CFRetained::from_raw(p) }).ok_or(AxError::NO_VALUE)
    }

    /// The units of the text in `[location, location + length)`; the program may give less (it clamps), never more.
    pub fn string_for_range(&self, location: usize, length: usize) -> Result<Vec<u16>> {
        let r = range_value(CFRange { location: location as CFIndex, length: length as CFIndex });
        let v = self.param(names::STRING_FOR_RANGE, &r)?;
        v.downcast_ref::<CFString>().map(units_of).ok_or(AxError::WRONG_TYPE)
    }

    /// The rectangle of the characters `[location, location + length)`, in screen points from the top left of the main screen.
    pub fn bounds_for_range(&self, location: usize, length: usize) -> Result<Rect> {
        let r = range_value(CFRange { location: location as CFIndex, length: length as CFIndex });
        let v = self.param(names::BOUNDS_FOR_RANGE, &r)?;
        as_rect(&v).map(rect_of).ok_or(AxError::WRONG_TYPE)
    }

    pub fn is_settable(&self, name: &str) -> Result<bool> {
        let key = CFString::from_str(name);
        let mut b: u8 = 0;
        // SAFETY: `b` is a valid slot for a Boolean.
        let e = unsafe { self.0.is_attribute_settable(&key, NonNull::from(&mut b).cast()) };
        check(e)?;
        Ok(b != 0)
    }

    pub fn set(&self, name: &str, value: &CFType) -> Result<()> {
        let key = CFString::from_str(name);
        // SAFETY: a plain call with live objects.
        check(unsafe { self.0.set_attribute_value(&key, value) })
    }

    pub fn set_bool(&self, name: &str, v: bool) -> Result<()> {
        self.set(name, CFBoolean::new(v))
    }

    pub fn set_i32(&self, name: &str, v: i32) -> Result<()> {
        self.set(name, &CFNumber::new_i32(v))
    }

    pub fn set_range(&self, name: &str, r: CFRange) -> Result<()> {
        self.set(name, &range_value(r))
    }

    pub fn set_string(&self, name: &str, s: &str) -> Result<()> {
        self.set(name, &CFString::from_str(s))
    }

    /// An element handed to a notification callback, kept.
    ///
    /// # Safety
    /// `p` must point at a live `AXUIElement` (the callback's argument is one for the duration of the call).
    pub unsafe fn retained(p: NonNull<AXUIElement>) -> Element {
        // SAFETY: as the caller promises; `retain` adds the reference we keep.
        Element::wrap(unsafe { CFRetained::retain(p) })
    }
}

/// A hash of any CF object (for dedupe tokens of values that are not elements).
pub fn cf_hash(v: &CFType) -> u64 {
    CFHash(Some(v)) as u64
}

// ---- trust

/// Whether this program may use the Accessibility API.
pub fn trusted() -> bool {
    // SAFETY: a plain call.
    unsafe { objc2_application_services::AXIsProcessTrusted() }
}

/// Whether this program may, asking the person with the system's prompt when not (the prompt shows once per run of a program).
pub fn trusted_with_prompt() -> bool {
    // SAFETY: the key is a CFString constant of HIServices; the dictionary lives through the call.
    unsafe {
        let key: &CFString = objc2_application_services::kAXTrustedCheckOptionPrompt;
        let dict = CFDictionary::from_slices(&[key], &[CFBoolean::new(true) as &CFType]);
        objc2_application_services::AXIsProcessTrustedWithOptions(Some(dict.cast_unchecked()))
    }
}

// ---- observers

/// An `AXObserver` whose run loop source is on the current thread's run loop. Dropping it takes the source off again.
pub struct Observer {
    obs: CFRetained<AXObserver>,
    source: CFRetained<CFRunLoopSource>,
}

impl Observer {
    /// Makes an observer of the program `pid`; `callback` is called on this thread's run loop with the `refcon` given to `add`.
    pub fn new(pid: i32, callback: AXObserverCallback) -> Result<Observer> {
        let mut out: *mut AXObserver = ptr::null_mut();
        // SAFETY: `out` is a valid slot; on success it holds one retained observer, taken once below.
        let e = unsafe { AXObserver::create(pid, callback, NonNull::from(&mut out)) };
        check(e)?;
        let obs = NonNull::new(out).map(|p| unsafe { CFRetained::from_raw(p) }).ok_or(AxError::FAILURE)?;
        // SAFETY: a plain call on a live observer.
        let source = unsafe { obs.run_loop_source() };
        let rl = CFRunLoop::current().ok_or(AxError::FAILURE)?;
        rl.add_source(Some(&source), unsafe { kCFRunLoopDefaultMode });
        Ok(Observer { obs, source })
    }

    /// Asks for `notification` about `element`. Already registered counts as done.
    ///
    /// # Safety
    /// `refcon` must stay valid for as long as the observer lives (it is handed to the callback as it is).
    pub unsafe fn add(&self, element: &Element, notification: &str, refcon: *mut c_void) -> Result<()> {
        let n = CFString::from_str(notification);
        // SAFETY: as the caller promises for `refcon`; the rest are live objects.
        let e = unsafe { self.obs.add_notification(&element.0, &n, refcon) };
        match check(e) {
            Err(AxError::NOTIFICATION_ALREADY_REGISTERED) => Ok(()),
            r => r,
        }
    }

    pub fn remove(&self, element: &Element, notification: &str) {
        let n = CFString::from_str(notification);
        // SAFETY: live objects; an error (not registered, the element is gone) is of no use to anyone.
        let _ = unsafe { self.obs.remove_notification(&element.0, &n) };
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        if let Some(rl) = CFRunLoop::current() {
            rl.remove_source(Some(&self.source), unsafe { kCFRunLoopDefaultMode });
        }
        self.source.invalidate();
    }
}
