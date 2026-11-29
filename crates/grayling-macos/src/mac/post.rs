//! Typing into a program: key events with a string, and the keys the app passes on after swallowing them as hotkeys. Events are made from a
//! private event source (so that the keys the person holds, Shift or Caps Lock, are not mixed in), carry no modifiers, are tagged with
//! `kCGEventSourceUserData` (so that nothing of ours is mistaken for the person's), and are posted to the program's pid with
//! `CGEventPostToPid`.
//!
//! A [`Typist`] belongs to the Accessibility thread (CF objects are not shared between threads here).

use crate::logic::{self, EVENT_TAG, keycode};
use grayling_app::system::Key;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID};

/// The flags of a real arrow key: numeric pad and function.
const ARROW_FLAGS: u64 = 0x0020_0000 | 0x0080_0000;
const CONTROL_FLAG: u64 = 0x0004_0000;

pub struct Typist {
    source: CFRetained<CGEventSource>,
}

impl Typist {
    pub fn new() -> Option<Typist> {
        let source = CGEventSource::new(CGEventSourceStateID::Private)?;
        CGEventSource::set_user_data(Some(&source), EVENT_TAG);
        Some(Typist { source })
    }

    fn event(&self, key: u16, down: bool, flags: u64) -> Option<CFRetained<CGEvent>> {
        let ev = CGEvent::new_keyboard_event(Some(&self.source), key, down)?;
        CGEvent::set_flags(Some(&ev), CGEventFlags(flags));
        CGEvent::set_integer_value_field(Some(&ev), CGEventField::EventSourceUserData, EVENT_TAG);
        Some(ev)
    }

    /// Types `text` in pieces of at most 20 UTF-16 units, key down and up for each. Returns the number of pieces, or `None` when an event
    /// could not be made.
    pub fn type_str(&self, pid: i32, text: &str) -> Option<usize> {
        let pieces = logic::chunks(text);
        for p in &pieces {
            for down in [true, false] {
                let ev = self.event(keycode::CARRIER, down, 0)?;
                // SAFETY: `p` holds `p.len()` units and lives through the call (the event copies them).
                unsafe { CGEvent::keyboard_set_unicode_string(Some(&ev), p.len() as _, p.as_ptr()) };
                CGEvent::post_to_pid(pid, Some(&ev));
            }
        }
        Some(pieces.len())
    }

    /// A key down and up, with its own flags (no others).
    pub fn press(&self, pid: i32, key: u16, flags: u64) -> bool {
        for down in [true, false] {
            match self.event(key, down, flags) {
                Some(ev) => CGEvent::post_to_pid(pid, Some(&ev)),
                None => return false,
            }
        }
        true
    }

    /// Types a hotkey the app swallowed.
    pub fn pass(&self, pid: i32, k: Key) -> bool {
        match k {
            Key::Tab => self.press(pid, keycode::TAB, 0),
            Key::Escape => self.press(pid, keycode::ESCAPE, 0),
            Key::Right => self.press(pid, keycode::RIGHT, ARROW_FLAGS),
            Key::CtrlSpace => self.press(pid, keycode::SPACE, CONTROL_FLAG),
        }
    }

    pub fn backspace(&self, pid: i32, times: usize) -> bool {
        (0..times).all(|_| self.press(pid, keycode::DELETE, 0))
    }
}
