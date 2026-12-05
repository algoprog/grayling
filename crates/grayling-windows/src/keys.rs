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

/// The id the shortcut of Improve is registered under (the keys' ids are 0x4701 to 0x4704).
pub const IMPROVE_ID: i32 = 0x4710;
/// `MOD_ALT`, `MOD_SHIFT`, `MOD_WIN` and `MOD_NOREPEAT` of `RegisterHotKey`.
pub const MOD_ALT: u32 = 0x0001;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
pub const MOD_NOREPEAT: u32 = 0x4000;

/// The virtual key of a chord's key: a letter or a digit is its capital's code, F1 to F12 start at 0x70, Space is 0x20.
pub fn chord_vk(key: &str) -> Option<u32> {
    match key {
        "space" => Some(VK_SPACE),
        k if k.len() == 1 => {
            k.chars().next().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).map(|c| c.to_ascii_uppercase() as u32)
        }
        k => k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=12).contains(n)).map(|n| 0x70 + n - 1),
    }
}

/// The modifiers and the virtual key of the shortcut of Improve (the meta key is the Windows key); not repeated while it is held.
pub fn chord_hotkey(c: &grayling_app::chord::Chord) -> Option<(u32, u32)> {
    let vk = chord_vk(&c.key)?;
    let mods = [(c.alt, MOD_ALT), (c.ctrl, MOD_CONTROL), (c.shift, MOD_SHIFT), (c.meta, MOD_WIN)]
        .iter()
        .filter(|(on, _)| *on)
        .fold(MOD_NOREPEAT, |a, (_, m)| a | m);
    Some((mods, vk))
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
    fn the_shortcut_of_improve_is_a_virtual_key_and_modifiers_that_do_not_repeat() {
        use grayling_app::chord::{Chord, Os};
        // The Windows key and Shift with G.
        assert_eq!(chord_hotkey(&Chord::default_for(Os::Windows)), Some((MOD_NOREPEAT | MOD_WIN | MOD_SHIFT, 0x47)));
        assert_eq!(chord_hotkey(&Chord::parse("ctrl+shift+y").unwrap()), Some((MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT, 0x59)));
        assert_eq!(chord_vk("5"), Some(0x35));
        assert_eq!(chord_vk("f1"), Some(0x70));
        assert_eq!(chord_vk("f12"), Some(0x7B));
        assert_eq!(chord_vk("space"), Some(0x20));
        assert_eq!(chord_vk("f13"), None);
        assert_eq!(chord_vk("é"), None);
        // The id is not one of the keys'.
        assert_eq!(key_of_id(IMPROVE_ID), None);
    }

    #[test]
    fn plain_keys_have_no_modifiers() {
        assert_eq!(hotkey_of(Key::Tab), (0, 9));
        assert_eq!(hotkey_of(Key::CtrlSpace), (2, 0x20));
    }
}
