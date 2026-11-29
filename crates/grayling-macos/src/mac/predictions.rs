//! macOS's own grey words: since macOS 14 text fields (AppKit's `NSTextView` and friends) can show inline predictions of their own, which Tab takes.
//! They are on by default and one switch turns them off for the person: `NSAutomaticInlinePredictionEnabled` of the global domain (System Settings →
//! Keyboard → Text Input → "Show inline predictions"). When Grayling's grey words are on too, the two sets show on top of each other: the app offers to
//! turn macOS's off (`set(false)`) and to give it back (`set(true)`).
//!
//! Read and written through CFPreferences (the global domain, the current user, any host), so that it is what `defaults write -g` does and what
//! `defaults read -g` reads; programs notice a change when they next ask (a program that is running may keep what it had until its next start).

use objc2_core_foundation::{
    CFBoolean, CFNumber, CFPreferencesCopyValue, CFPreferencesSetValue, CFPreferencesSynchronize, CFString, CFType,
    kCFPreferencesAnyApplication, kCFPreferencesAnyHost, kCFPreferencesCurrentUser,
};
use objc2_foundation::{NSOperatingSystemVersion, NSProcessInfo};

/// The key of the global domain.
pub const KEY: &str = "NSAutomaticInlinePredictionEnabled";

/// Whether this macOS has inline predictions at all (14 and later).
pub fn available() -> bool {
    NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(NSOperatingSystemVersion {
        majorVersion: 14,
        minorVersion: 0,
        patchVersion: 0,
    })
}

/// Whether macOS's inline predictions are on: `None` before macOS 14, else the switch (not set: on).
pub fn state() -> Option<bool> {
    if !available() {
        return None;
    }
    let key = CFString::from_str(KEY);
    // SAFETY: the three names are CFString constants of CoreFoundation.
    let v = unsafe { CFPreferencesCopyValue(&key, kCFPreferencesAnyApplication, kCFPreferencesCurrentUser, kCFPreferencesAnyHost) };
    Some(match v {
        None => true,
        Some(v) => value_of(&v).unwrap_or(true),
    })
}

fn value_of(v: &CFType) -> Option<bool> {
    if let Some(b) = v.downcast_ref::<CFBoolean>() {
        return Some(b.as_bool());
    }
    v.downcast_ref::<CFNumber>().and_then(|n| n.as_i64()).map(|n| n != 0)
}

/// Turns macOS's inline predictions on or off for the current user (any host) and synchronizes. `false` when it could not (before macOS 14, or the
/// write was refused).
pub fn set(on: bool) -> bool {
    if !available() {
        return false;
    }
    let key = CFString::from_str(KEY);
    let value: &CFType = CFBoolean::new(on);
    // SAFETY: as above.
    unsafe {
        CFPreferencesSetValue(&key, Some(value), kCFPreferencesAnyApplication, kCFPreferencesCurrentUser, kCFPreferencesAnyHost);
        CFPreferencesSynchronize(kCFPreferencesAnyApplication, kCFPreferencesCurrentUser, kCFPreferencesAnyHost);
    }
    state() == Some(on)
}
