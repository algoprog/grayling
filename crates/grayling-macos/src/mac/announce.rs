//! Speaking to VoiceOver (docs/accessibility.md), and asking whether it runs.
//!
//! An announcement is `NSAccessibilityAnnouncementRequestedNotification` posted on the application, with the text and the priority
//! medium (`NSAccessibilityPriorityMedium`: VoiceOver says it after what it is saying, and drops it only for something more urgent). It is
//! posted on the main thread, as AppKit wants.
//!
//! Whether VoiceOver runs (`NSWorkspace.isVoiceOverEnabled`) is looked at on the main thread, once a second, and kept in an atomic: the
//! loop asks from its own thread at every focus and must never wait for the main thread.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAccessibilityAnnouncementKey, NSAccessibilityAnnouncementRequestedNotification, NSAccessibilityPostNotificationWithUserInfo,
    NSAccessibilityPriorityKey, NSAccessibilityPriorityLevel, NSApplication, NSWorkspace,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use std::sync::atomic::{AtomicBool, Ordering};

static VOICE_OVER: AtomicBool = AtomicBool::new(false);
static LOOKED: AtomicBool = AtomicBool::new(false);

/// Looks at VoiceOver (main thread only); the first look and each change are reported (the end-to-end test reads them).
pub fn look(_mtm: MainThreadMarker) {
    let now = NSWorkspace::sharedWorkspace().isVoiceOverEnabled();
    let was = VOICE_OVER.swap(now, Ordering::SeqCst);
    if was != now || !LOOKED.swap(true, Ordering::SeqCst) {
        super::report::emit_with(|| super::report::Report::new("voice_over").flag("running", now));
    }
}

/// Whether VoiceOver ran at the last look; any thread, never waits.
pub fn voice_over() -> bool {
    VOICE_OVER.load(Ordering::SeqCst)
}

/// Has VoiceOver say `text` after what it is saying (main thread only).
pub fn say(mtm: MainThreadMarker, text: &str) {
    let app = NSApplication::sharedApplication(mtm);
    let words = NSString::from_str(text);
    let priority: Retained<NSNumber> = NSNumber::new_isize(NSAccessibilityPriorityLevel::Medium.0);
    let words_obj: &AnyObject = &words;
    let priority_obj: &AnyObject = &priority;
    // SAFETY: the keys and the notification name are AppKit's constants; the values are an NSString and an NSNumber, which is what the
    // notification documents; the element is the application object.
    unsafe {
        let dict: Retained<NSDictionary<NSString, AnyObject>> =
            NSDictionary::from_slices(&[NSAccessibilityAnnouncementKey, NSAccessibilityPriorityKey], &[words_obj, priority_obj]);
        NSAccessibilityPostNotificationWithUserInfo(&app, NSAccessibilityAnnouncementRequestedNotification, Some(&dict));
    }
}
