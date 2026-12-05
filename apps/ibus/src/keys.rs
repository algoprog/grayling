//! Which keys the engine holds. The rule of docs/design.md ("Trust") is the whole of this file: **a key passes through** (the answer to
//! `ProcessKeyEvent` is false, and nothing is kept of it) unless it is Tab, → or Esc (or Ctrl+Space when the person chose that), has
//! no other modifier, and the loop holds it just now because something shows. The engine never looks at, counts or remembers any other
//! key; that is what makes it an input method and not a key logger.

use grayling_app::system::Key;

pub const KEY_TAB: u32 = 0xff09;
pub const KEY_ESCAPE: u32 = 0xff1b;
pub const KEY_RIGHT: u32 = 0xff53;
pub const KEY_SPACE: u32 = 0x20;

pub const SHIFT: u32 = 1 << 0;
pub const LOCK: u32 = 1 << 1;
pub const CONTROL: u32 = 1 << 2;
pub const MOD2: u32 = 1 << 4;
/// Set by clients on a key that was forwarded or handled already.
pub const HANDLED: u32 = 1 << 24;
pub const IGNORED: u32 = 1 << 25;
pub const RELEASE: u32 = 1 << 30;

/// The bits that say nothing about which key it is: Caps Lock, Num Lock, and the marks of a client.
const NEUTRAL: u32 = LOCK | MOD2 | HANDLED | IGNORED | RELEASE;

/// What a key event is, if it is one that the engine may hold; `None` for every other key (which passes).
pub fn classify(keyval: u32, state: u32) -> Option<(Key, bool)> {
    let release = state & RELEASE != 0;
    let mods = state & !NEUTRAL;
    let key = match (keyval, mods) {
        (KEY_TAB, 0) => Key::Tab,
        (KEY_RIGHT, 0) => Key::Right,
        (KEY_ESCAPE, 0) => Key::Escape,
        (KEY_SPACE, CONTROL) => Key::CtrlSpace,
        _ => return None,
    };
    Some((key, release))
}

/// The key value of the key of a [`Chord`](grayling_app::chord::Chord): a letter is its lower-case value, a digit its own, `space` 0x20, `f1`–`f12` from 0xffbe.
pub fn chord_keyval(key: &str) -> Option<u32> {
    match key {
        "space" => Some(KEY_SPACE),
        k if k.len() == 1 => k.chars().next().map(|c| c as u32),
        k => k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=12).contains(n)).map(|n| 0xffbe + n - 1),
    }
}

/// Whether `keyval` is the chord's key (a letter with Shift held arrives upper-case).
pub fn chord_key_matches(chord: &grayling_app::chord::Chord, keyval: u32) -> bool {
    let lower = if (0x41..=0x5a).contains(&keyval) { keyval + 0x20 } else { keyval };
    chord_keyval(&chord.key) == Some(lower)
}

/// The modifiers of a key event as the four of a chord: Control (bit 2), Alt (Mod1, bit 3), Shift (bit 0) and Super (Mod4, bit 6, or the virtual
/// Super and Meta of GTK, bits 26 and 28). Caps Lock, Num Lock and the marks of a client say nothing.
fn modifiers(state: u32) -> (bool, bool, bool, bool) {
    (state & CONTROL != 0, state & (1 << 3) != 0, state & SHIFT != 0, state & ((1 << 6) | (1 << 26) | (1 << 28)) != 0)
}

/// Whether a key press is exactly the chord: its key, and its modifiers and no others.
pub fn chord_matches(chord: &grayling_app::chord::Chord, keyval: u32, state: u32) -> bool {
    modifiers(state) == (chord.ctrl, chord.alt, chord.shift, chord.meta) && chord_key_matches(chord, keyval)
}

/// A held key that was swallowed, with what the program sent, so that [`crate::hub`] can type it into the program after all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swallowed {
    pub key: Key,
    pub keyval: u32,
    pub keycode: u32,
    pub state: u32,
}

/// What to answer a key event with, and what it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Not for the engine: answer false at once.
    Pass,
    /// A press of a held key: answer true, and tell the loop.
    Press(Swallowed),
    /// The release of a key whose press was swallowed: answer true.
    Release,
}

/// Decides an event. `armed` is what the loop holds now; `pending` the press that was swallowed and whose release has not come.
pub fn decide(armed: &[Key], pending: Option<&Swallowed>, keyval: u32, keycode: u32, state: u32) -> Verdict {
    let Some((key, release)) = classify(keyval, state) else {
        return Verdict::Pass;
    };
    if release {
        // The release goes with its press: swallowed when the press was, and only then.
        return match pending {
            Some(p) if p.key == key => Verdict::Release,
            _ => Verdict::Pass,
        };
    }
    if armed.contains(&key) { Verdict::Press(Swallowed { key, keyval, keycode, state }) } else { Verdict::Pass }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_four_keys_without_modifiers() {
        assert_eq!(classify(KEY_TAB, 0), Some((Key::Tab, false)));
        assert_eq!(classify(KEY_TAB, RELEASE), Some((Key::Tab, true)));
        assert_eq!(classify(KEY_RIGHT, 0), Some((Key::Right, false)));
        assert_eq!(classify(KEY_ESCAPE, 0), Some((Key::Escape, false)));
        assert_eq!(classify(KEY_SPACE, CONTROL), Some((Key::CtrlSpace, false)));
        // Caps Lock and Num Lock do not matter.
        assert_eq!(classify(KEY_TAB, LOCK | MOD2), Some((Key::Tab, false)));
        assert_eq!(classify(KEY_SPACE, CONTROL | LOCK | MOD2 | HANDLED), Some((Key::CtrlSpace, false)));
        // Anything else does.
        assert_eq!(classify(KEY_TAB, SHIFT), None);
        assert_eq!(classify(KEY_TAB, CONTROL), None);
        assert_eq!(classify(KEY_TAB, 1 << 3), None); // Alt
        assert_eq!(classify(KEY_RIGHT, 1 << 26), None); // Super
        assert_eq!(classify(KEY_RIGHT, SHIFT), None);
        assert_eq!(classify(KEY_RIGHT, 1 << 8), None); // a mouse button held
        assert_eq!(classify(KEY_SPACE, 0), None);
        assert_eq!(classify(KEY_SPACE, CONTROL | SHIFT), None);
        assert_eq!(classify(0x61, 0), None); // a
        assert_eq!(classify(0xfe20, SHIFT), None); // ISO_Left_Tab
        assert_eq!(classify(0xffe3, 0), None); // Control_L itself
    }

    #[test]
    fn keys_are_held_only_when_armed_and_their_release_goes_with_them() {
        let armed = [Key::Tab, Key::Escape];
        let Verdict::Press(p) = decide(&armed, None, KEY_TAB, 23, 0) else { panic!("held") };
        assert_eq!((p.key, p.keyval, p.keycode, p.state), (Key::Tab, KEY_TAB, 23, 0));
        // Not armed: passes, with nothing kept.
        assert_eq!(decide(&[], None, KEY_TAB, 23, 0), Verdict::Pass);
        assert_eq!(decide(&armed, None, KEY_RIGHT, 114, 0), Verdict::Pass);
        assert_eq!(decide(&armed, None, 0x61, 38, 0), Verdict::Pass);
        // The release of a swallowed press is swallowed, even when the key is not held any more.
        assert_eq!(decide(&[], Some(&p), KEY_TAB, 23, RELEASE), Verdict::Release);
        // The release of a key whose press passed passes.
        assert_eq!(decide(&armed, None, KEY_TAB, 23, RELEASE), Verdict::Pass);
        assert_eq!(decide(&armed, Some(&p), KEY_ESCAPE, 9, RELEASE), Verdict::Pass);
    }
}
