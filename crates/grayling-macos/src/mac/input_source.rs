//! The keyboard input source (Text Input Sources, `TIS…`), for one question: is the person typing through an input method that composes
//! (Japanese, Chinese, Korean…)? Such a method keeps the text it is still working on in the box as marked text, and uses Tab, the arrows and
//! Escape itself to choose among its candidates, so nothing may be suggested while it is the input source, and none of our hotkeys may be held.
//! Accessibility has no reliable way to say that a box is composing (docs/notes-macos.md), so the input source is the signal.
//!
//! Text Input Sources must only be called on the main thread (newer macOS versions assert on the main queue). The answer is therefore kept
//! in an atomic: it is read once at the start and again on the distributed notification `kTISNotifySelectedKeyboardInputSourceChanged`
//! (which is delivered on the main thread), and the Accessibility thread only reads the atomic. Nothing is read of the keyboard: the input
//! source is a setting, not a key; its identifier is never reported (which languages a person types is theirs), only its kind.
//!
//! # Why the `unsafe` here is sound
//! The declarations are those of `<Carbon/HIToolbox/TextInputSources.h>`; a source is a CF object returned retained by a `Copy`/`Create`
//! function (taken once by `CFRetained::from_raw`), a property is a borrowed CF object that is read at once while its source is alive.

use super::ax;
use super::report::{self, Report};
use crate::logic::{SourceKind, source_composes};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType};
use objc2_foundation::{NSDistributedNotificationCenter, NSNotification, NSNotificationName, NSObjectProtocol};
use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardInputSource() -> *const CFType;
    fn TISGetInputSourceProperty(source: &CFType, key: &CFString) -> *const CFType;
    fn TISCreateInputSourceList(properties: *const CFType, include_all_installed: u8) -> *const CFArray;
    fn TISSelectInputSource(source: &CFType) -> i32;
    fn TISEnableInputSource(source: &CFType) -> i32;
    static kTISPropertyInputSourceType: &'static CFString;
    static kTISPropertyInputSourceIsASCIICapable: &'static CFString;
    static kTISPropertyInputSourceID: &'static CFString;
    static kTISTypeKeyboardLayout: &'static CFString;
    static kTISTypeKeyboardInputMode: &'static CFString;
    static kTISTypeKeyboardInputMethodWithoutModes: &'static CFString;
    static kTISTypeKeyboardInputMethodModeEnabled: &'static CFString;
    static kTISNotifySelectedKeyboardInputSourceChanged: &'static CFString;
}

/// Whether the current input source is an input method (or one of its modes) that is not ASCII-capable: the one thing the Accessibility
/// thread asks. `false` until the first reading.
static METHOD_COMPOSES: AtomicBool = AtomicBool::new(false);

/// Whether an input method that composes is the current input source (as of the last reading).
pub fn method_composes() -> bool {
    METHOD_COMPOSES.load(Ordering::Relaxed)
}

/// The current input source: its kind, whether it can type ASCII, and (for the harness only) its identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub kind: SourceKind,
    pub ascii: bool,
    pub id: String,
}

fn string_property(source: &CFType, key: &CFString) -> Option<String> {
    // SAFETY: a borrowed property of a live source; read at once.
    let p = unsafe { TISGetInputSourceProperty(source, key) };
    // SAFETY: a non-null property is a live CF object.
    NonNull::new(p as *mut CFType).and_then(|p| ax::as_string(unsafe { p.as_ref() }))
}

fn describe(source: &CFType) -> Source {
    // SAFETY: the keys and the type names are CFString constants of the framework.
    let (ty, id, ascii_key) = unsafe {
        (
            string_property(source, kTISPropertyInputSourceType),
            string_property(source, kTISPropertyInputSourceID).unwrap_or_default(),
            kTISPropertyInputSourceIsASCIICapable,
        )
    };
    // SAFETY: as above.
    let names = unsafe {
        [
            (kTISTypeKeyboardLayout.to_string(), SourceKind::Layout),
            (kTISTypeKeyboardInputMode.to_string(), SourceKind::Mode),
            (kTISTypeKeyboardInputMethodWithoutModes.to_string(), SourceKind::Method),
            (kTISTypeKeyboardInputMethodModeEnabled.to_string(), SourceKind::Method),
        ]
    };
    let kind = names.into_iter().find(|(n, _)| Some(n) == ty.as_ref()).map_or(SourceKind::Other, |(_, k)| k);
    // SAFETY: a borrowed property of a live source, read at once.
    let ascii_p = unsafe { TISGetInputSourceProperty(source, ascii_key) };
    let ascii = NonNull::new(ascii_p as *mut CFType).and_then(|p| ax::as_bool(unsafe { p.as_ref() })).unwrap_or(false);
    Source { kind, ascii, id }
}

/// The current keyboard input source. Main thread only.
pub fn current(_mtm: MainThreadMarker) -> Option<Source> {
    // SAFETY: a `Copy` function: one retained object, taken once.
    let p = unsafe { TISCopyCurrentKeyboardInputSource() };
    let src: CFRetained<CFType> = NonNull::new(p as *mut CFType).map(|p| unsafe { CFRetained::from_raw(p) })?;
    Some(describe(&src))
}

/// Reads the input source again and keeps what it means. Main thread only; a change is reported (the kind and whether it types ASCII, no name).
pub fn refresh(mtm: MainThreadMarker) {
    let now = current(mtm).map(|s| (source_composes(s.kind, s.ascii), s.kind, s.ascii));
    let (on, kind, ascii) = match now {
        Some((on, kind, ascii)) => (on, Some(kind), ascii),
        None => (false, None, false),
    };
    if METHOD_COMPOSES.swap(on, Ordering::Relaxed) != on || kind.is_none() {
        report::emit_with(|| {
            Report::new("input_source").name("source", kind.map_or("unknown", SourceKind::name)).flag("ascii", ascii).flag("composes", on)
        });
    }
}

thread_local! {
    /// The observer of the distributed notification; main thread only.
    static TOKEN: RefCell<Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>> = const { RefCell::new(None) };
}

/// Reads the input source now and again whenever the person (or the system) selects another. Main thread only; once.
pub fn observe(mtm: MainThreadMarker) {
    refresh(mtm);
    if TOKEN.with(|t| t.borrow().is_some()) {
        return;
    }
    let center = NSDistributedNotificationCenter::defaultCenter();
    // SAFETY: the constant is the notification's name, an NSString (toll-free with CFString).
    let name: &NSNotificationName =
        unsafe { &*(kTISNotifySelectedKeyboardInputSourceChanged as *const CFString as *const NSNotificationName) };
    let block = block2::RcBlock::new(move |_: NonNull<NSNotification>| {
        // The reading belongs to the main thread; the block may be called elsewhere.
        super::MainThread::post(refresh);
    });
    // SAFETY: a block that takes the notification, as the method says.
    let t = unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block) };
    TOKEN.with(|tok| *tok.borrow_mut() = Some(t));
}

/// Stops observing. Main thread only.
pub fn unobserve() {
    if let Some(tok) = TOKEN.with(|t| t.borrow_mut().take()) {
        let center = NSDistributedNotificationCenter::defaultCenter();
        // SAFETY: a token returned by `addObserverForName…`, removed once.
        unsafe { center.removeObserver(AsRef::<AnyObject>::as_ref(&*tok)) };
    }
    METHOD_COMPOSES.store(false, Ordering::Relaxed);
}

fn find(id: &str) -> Option<CFRetained<CFType>> {
    // SAFETY: a `Create` function: one retained array (or none), taken once.
    let p = unsafe { TISCreateInputSourceList(std::ptr::null(), 1) };
    let list: CFRetained<CFArray> = NonNull::new(p as *mut CFArray).map(|p| unsafe { CFRetained::from_raw(p) })?;
    // SAFETY: the list holds input sources, which are CF objects.
    let items: &CFArray<CFType> = unsafe { list.cast_unchecked() };
    // SAFETY: the key is a constant of the framework.
    let key = unsafe { kTISPropertyInputSourceID };
    items.iter().find(|s| string_property(s, key).as_deref() == Some(id))
}

/// What the harness asks of the input sources: the OSStatus of enabling (when `enable`) and selecting the source with this identifier, or
/// `None` when there is no such source on this computer. Main thread only.
pub fn select(_mtm: MainThreadMarker, id: &str, enable: bool) -> Option<(i32, i32)> {
    let s = find(id)?;
    // SAFETY: plain calls with a live source.
    let en = if enable { unsafe { TISEnableInputSource(&s) } } else { 0 };
    // SAFETY: as above.
    let se = unsafe { TISSelectInputSource(&s) };
    Some((en, se))
}

/// The identifiers of the input sources installed (the harness lists them to say what a runner has). Main thread only.
pub fn installed(_mtm: MainThreadMarker) -> Vec<(String, SourceKind, bool)> {
    // SAFETY: as in `find`.
    let p = unsafe { TISCreateInputSourceList(std::ptr::null(), 1) };
    let Some(list) = NonNull::new(p as *mut CFArray).map(|p| unsafe { CFRetained::from_raw(p) }) else { return Vec::new() };
    // SAFETY: as in `find`.
    let items: &CFArray<CFType> = unsafe { list.cast_unchecked() };
    items
        .iter()
        .map(|s| {
            let d = describe(&s);
            (d.id, d.kind, d.ascii)
        })
        .collect()
}
