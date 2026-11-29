//! macOS' own grey words: since macOS 14 text boxes show inline predictions of their own ("Show inline predictive text" in System
//! Settings → Keyboard → Text Input → Edit; the default `NSAutomaticInlinePredictionEnabled`, on when it is not set). Two sets of grey
//! words in one box get in each other's way, so the app asks the person once (the welcome's "Allow" page) and has a switch in General.
//!
//! Two functions, the one place to change: they answer `None` and `false` everywhere until the Mac's crate has the real ones
//! (`grayling_macos::predictions::{state, set}`).

/// Whether macOS shows inline predictions of its own: `Some(true)` or `Some(false)`, or `None` where there are none to turn off (not
/// macOS, or a macOS before 14).
pub fn state() -> Option<bool> {
    None
}

/// Turns macOS' inline predictions on or off; whether it was done. Programs that are open follow when they are started again.
pub fn set(_on: bool) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_to_turn_off_yet() {
        assert_eq!(state(), None);
        assert!(!set(false));
    }
}
