//! The panel's menu: what shows in the input source's menu of the desktop (GNOME's top bar, KDE's tray, ibus-ui) while the engine has
//! the focus, and what its items do. All of it is the desktop app's own settings file (`desktop.json`): the menu is a way to reach the
//! switches without the app, and what always shows (docs/desktop.md).
//!
//! ```text
//! G  ▸ Suggestions          [x]   settings `enabled`
//!      Pause for an hour          settings `paused_until` (now + 1 h; again: ends the pause)
//!      Learning             [x]   settings `learn`
//!      ───────────────
//!      Settings…                  starts `grayling-desktop --settings`
//! ```
//!
//! The state's symbol is `G` while suggestions are on, `g` while they are paused or off.

use crate::wire::{PROP_MENU, PROP_NORMAL, PROP_SEPARATOR, PROP_TOGGLE, Prop, STATE_CHECKED, STATE_UNCHECKED};
use grayling_app::settings::{PAUSED_FOR_EVER, Settings, SettingsFile};
use serde_json::json;

pub const KEY_MENU: &str = "grayling";
pub const KEY_ENABLED: &str = "grayling.enabled";
pub const KEY_PAUSE: &str = "grayling.pause";
pub const KEY_LEARN: &str = "grayling.learn";
pub const KEY_SETTINGS: &str = "grayling.settings";
const SEPARATOR: &str = "grayling.separator";

pub const PAUSE_MS: u64 = 3_600_000;

fn state(on: bool) -> u32 {
    if on { STATE_CHECKED } else { STATE_UNCHECKED }
}

/// The symbol the panel shows for the engine.
pub fn symbol(s: &Settings, now_wall: u64) -> &'static str {
    if s.enabled && !s.paused(now_wall) { "G" } else { "g" }
}

/// The menu for these settings, as one top-level property (the panel draws its sub-properties as the menu).
pub fn menu(s: &Settings, now_wall: u64) -> Prop {
    let paused = s.paused(now_wall) && s.enabled;
    let mut enabled = Prop::new(KEY_ENABLED, PROP_TOGGLE, "Suggestions");
    enabled.state = state(s.enabled);
    let mut pause = Prop::new(KEY_PAUSE, PROP_TOGGLE, "Pause for an hour");
    pause.state = state(paused);
    pause.sensitive = s.enabled;
    let mut learn = Prop::new(KEY_LEARN, PROP_TOGGLE, "Learning");
    learn.state = state(s.learn);
    let sep = Prop::new(SEPARATOR, PROP_SEPARATOR, "");
    let settings = Prop::new(KEY_SETTINGS, PROP_NORMAL, "Settings…");
    let mut top = Prop::new(KEY_MENU, PROP_MENU, "Grayling");
    top.tooltip = "Grayling: suggestions as you type".to_string();
    top.symbol = symbol(s, now_wall).to_string();
    top.sub = vec![enabled, pause, learn, sep, settings];
    top
}

/// What an item of the menu does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Nothing to do (an item this version does not know, or a click that changes nothing).
    None,
    /// The settings changed: show the menu again.
    Changed,
    /// Start the settings window.
    OpenSettings,
}

/// Does what an item says: writes the app's settings file. `state` is what the panel says the toggle is now (0 off, 1 on).
pub fn activate(file: &mut SettingsFile, key: &str, state: u32, now_wall: u64) -> Result<Action, String> {
    let on = state == STATE_CHECKED;
    let patch = match key {
        KEY_ENABLED => json!({ "enabled": on }),
        KEY_LEARN => json!({ "learn": on }),
        KEY_PAUSE => {
            // A pause that is on is ended; else one hour from now.
            let paused = file.get().paused(now_wall);
            json!({ "paused_until": if paused { 0 } else { (now_wall + PAUSE_MS).min(PAUSED_FOR_EVER) } })
        }
        KEY_SETTINGS => return Ok(Action::OpenSettings),
        _ => return Ok(Action::None),
    };
    file.update(&patch)?;
    Ok(Action::Changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_796_040_000_000;

    #[test]
    fn the_menu_and_its_symbol_follow_the_settings() {
        let s = Settings::default();
        let m = menu(&s, NOW);
        assert_eq!(m.symbol, "G");
        assert_eq!(m.kind, PROP_MENU);
        let keys: Vec<_> = m.sub.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, [KEY_ENABLED, KEY_PAUSE, KEY_LEARN, SEPARATOR, KEY_SETTINGS]);
        assert!(m.sub[0].state == STATE_CHECKED && m.sub[2].state == STATE_CHECKED && m.sub[1].state == STATE_UNCHECKED);

        let paused = s.merged(&json!({"paused_until": NOW + 1000})).unwrap();
        assert_eq!(menu(&paused, NOW).symbol, "g");
        assert_eq!(menu(&paused, NOW).sub[1].state, STATE_CHECKED);
        // The pause is over after its time.
        assert_eq!(menu(&paused, NOW + 2000).symbol, "G");

        let off = s.merged(&json!({"enabled": false, "learn": false})).unwrap();
        let m = menu(&off, NOW);
        assert_eq!(m.symbol, "g");
        assert!(!m.sub[1].sensitive);
        assert_eq!(m.sub[2].state, STATE_UNCHECKED);
    }

    #[test]
    fn items_write_the_settings_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = SettingsFile::open(dir.path().join("desktop.json"));
        assert_eq!(activate(&mut f, KEY_ENABLED, 0, NOW), Ok(Action::Changed));
        assert!(!f.get().enabled);
        assert_eq!(activate(&mut f, KEY_ENABLED, 1, NOW), Ok(Action::Changed));
        assert!(f.get().enabled);
        assert_eq!(activate(&mut f, KEY_LEARN, 0, NOW), Ok(Action::Changed));
        assert!(!f.get().learn);
        assert_eq!(activate(&mut f, KEY_PAUSE, 1, NOW), Ok(Action::Changed));
        assert_eq!(f.get().paused_until, NOW + PAUSE_MS);
        // Again: the pause ends.
        assert_eq!(activate(&mut f, KEY_PAUSE, 0, NOW + 5), Ok(Action::Changed));
        assert_eq!(f.get().paused_until, 0);
        assert_eq!(activate(&mut f, KEY_SETTINGS, 0, NOW), Ok(Action::OpenSettings));
        assert_eq!(activate(&mut f, "other", 1, NOW), Ok(Action::None));
        // Another copy of the app sees the change by the file's time.
        let mut other = SettingsFile::open(dir.path().join("desktop.json"));
        assert!(!other.get().learn);
        activate(&mut f, KEY_LEARN, 1, NOW).unwrap();
        assert!(other.poll());
        assert!(other.get().learn);
    }
}
