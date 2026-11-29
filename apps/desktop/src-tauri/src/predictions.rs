//! macOS' own grey words: since macOS 14 text boxes show inline predictions of their own ("Show inline predictive text" in System
//! Settings → Keyboard → Text Input → Edit; the default `NSAutomaticInlinePredictionEnabled`, on when it is not set). Two sets of grey
//! words in one box get in each other's way, so the app asks the person once (the welcome's "Allow" page) and has a switch in General.
//!
//! Two functions, the one place to change: on macOS they are `grayling_macos::predictions::{state, set}` (CFPreferences of the global domain);
//! elsewhere they answer `None` and `false`.

/// Whether macOS shows inline predictions of its own: `Some(true)` or `Some(false)`, or `None` where there are none to turn off (not
/// macOS, or a macOS before 14).
#[cfg(target_os = "macos")]
pub fn state() -> Option<bool> {
    grayling_macos::predictions::state()
}

#[cfg(not(target_os = "macos"))]
pub fn state() -> Option<bool> {
    None
}

/// Turns macOS' inline predictions on or off; whether it was done. Programs that are open follow when they are started again.
#[cfg(target_os = "macos")]
pub fn set(on: bool) -> bool {
    grayling_macos::predictions::set(on)
}

#[cfg(not(target_os = "macos"))]
pub fn set(_on: bool) -> bool {
    false
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn nothing_to_turn_off_off_macos() {
        assert_eq!(state(), None);
        assert!(!set(false));
    }
}
