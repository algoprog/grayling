//! The hotkeys the app holds: which virtual key and modifiers each [`Key`] is, and how they are numbered. Pure Rust.

use grayling_app::system::Key;

pub const VK_TAB: u32 = 0x09;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_SPACE: u32 = 0x20;
pub const VK_RIGHT: u32 = 0x27;
pub const MOD_CONTROL: u32 = 0x0002;

/// The modifiers and the virtual key of a hotkey (never with Shift, Alt or Win; Ctrl only for Ctrl+Space).
pub fn hotkey_of(k: Key) -> (u32, u32) {
    match k {
        Key::Tab => (0, VK_TAB),
        Key::Right => (0, VK_RIGHT),
        Key::Escape => (0, VK_ESCAPE),
        Key::CtrlSpace => (MOD_CONTROL, VK_SPACE),
    }
}

/// The id a hotkey is registered under (and comes back as in `WM_HOTKEY`'s `wParam`).
pub fn hotkey_id(k: Key) -> i32 {
    0x4701
        + match k {
            Key::Tab => 0,
            Key::Right => 1,
            Key::Escape => 2,
            Key::CtrlSpace => 3,
        }
}

pub fn key_of_id(id: i32) -> Option<Key> {
    [Key::Tab, Key::Right, Key::Escape, Key::CtrlSpace].into_iter().find(|k| hotkey_id(*k) == id)
}

pub fn name(k: Key) -> &'static str {
    match k {
        Key::Tab => "Tab",
        Key::Right => "Right",
        Key::Escape => "Escape",
        Key::CtrlSpace => "Ctrl+Space",
    }
}

/// What typing a key into a program takes: its virtual key, whether it is an extended one, and the modifiers held down for it.
pub fn typed_as(k: Key) -> (u32, bool, Option<u32>) {
    match k {
        Key::Tab => (VK_TAB, false, None),
        Key::Right => (VK_RIGHT, true, None),
        Key::Escape => (VK_ESCAPE, false, None),
        Key::CtrlSpace => (VK_SPACE, false, Some(0x11)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for k in [Key::Tab, Key::Right, Key::Escape, Key::CtrlSpace] {
            assert_eq!(key_of_id(hotkey_id(k)), Some(k));
        }
        assert_eq!(key_of_id(1), None);
    }

    #[test]
    fn plain_keys_have_no_modifiers() {
        assert_eq!(hotkey_of(Key::Tab), (0, 9));
        assert_eq!(hotkey_of(Key::CtrlSpace), (2, 0x20));
    }
}
