//! The accent menu of press-and-hold (hold `e`, a row of é è ê… opens over the text): the system draws it as a small window of the program at the
//! dock window level (20), and Esc, the arrows, the digits and Space belong to it while it is open. A suggestion that holds Tab and Esc then takes
//! keys that are the menu's, so while such a window is on the screen the box counts as composing.
//!
//! The window list is read for its owner and level and size, which need no permission (names and pictures of other programs' windows are what
//! Screen Recording guards, and none is asked for); no key is looked at.

use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFString, CFType};
use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption, kCGWindowBounds, kCGWindowLayer, kCGWindowOwnerPID};
use std::ffi::c_void;

/// `kCGDockWindowLevel`: the level the accent menu has (seen on macOS 15 and 26).
const MENU_LEVEL: i64 = 20;
/// The accent menu is a row of up to a dozen letters: wider than a few characters, never taller than this (a bigger window at the dock level is
/// a program's own, such as a widget layer).
const MENU_MAX_HEIGHT: f64 = 120.0;
const MENU_MIN_WIDTH: f64 = 60.0;

fn number(d: &CFDictionary, key: &CFString) -> Option<f64> {
    // SAFETY: a CFDictionary lookup by a CFString key; the value is a CF object (or null) that lives as long as the dictionary.
    let v = unsafe { d.value(key as *const CFString as *const c_void) } as *const CFType;
    // SAFETY: a non-null value is a live CF object.
    unsafe { v.as_ref() }.and_then(|v| v.downcast_ref::<CFNumber>()).and_then(|n| n.as_f64())
}

/// Whether the program with this pid has an accent menu on the screen.
pub fn accent_menu_open(pid: i32) -> bool {
    let Some(list) = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements, 0)
    else {
        return false;
    };
    // SAFETY: the list holds window dictionaries, which are CF objects.
    let items: &CFArray<CFType> = unsafe { list.cast_unchecked() };
    // SAFETY: the keys are constants of the framework.
    let (k_pid, k_layer, k_bounds) = unsafe { (kCGWindowOwnerPID, kCGWindowLayer, kCGWindowBounds) };
    let (k_w, k_h) = (CFString::from_str("Width"), CFString::from_str("Height"));
    items.iter().any(|w| {
        let Some(d) = w.downcast_ref::<CFDictionary>() else { return false };
        if number(d, k_pid) != Some(pid as f64) || number(d, k_layer) != Some(MENU_LEVEL as f64) {
            return false;
        }
        // SAFETY: as in `number`: the bounds are a dictionary of numbers.
        let b = unsafe { d.value(k_bounds as *const CFString as *const c_void) } as *const CFType;
        // SAFETY: a non-null value is a live CF object.
        let Some(b) = unsafe { b.as_ref() }.and_then(|b| b.downcast_ref::<CFDictionary>()) else { return false };
        matches!((number(b, &k_w), number(b, &k_h)), (Some(w), Some(h)) if w >= MENU_MIN_WIDTH && h <= MENU_MAX_HEIGHT)
    })
}
