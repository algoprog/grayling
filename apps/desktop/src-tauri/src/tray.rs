//! The tray (menu bar) icon and its menu (docs/desktop-ui.md, "The tray"): the fish (hollow while paused or off, with a dot while setting
//! up or learning), a menu with what it is doing now, the switch, two pauses, "Leave out <the program in front>", the day's saved
//! keystrokes, Settings and Quit. A left click opens Settings on Windows and Linux, the menu on macOS.
//!
//! The icons are made by `tools/icons/make-icons.mjs` from `brand/tray.svg`: a black template on macOS, light and dark fish on Windows (by
//! the taskbar's theme), the coloured mark on Linux.

use crate::core::{AppState, Core};
use crate::words::{fill, language, t};
use grayling_app::Clock;
use serde_json::Value;
use std::sync::{Arc, Mutex, OnceLock};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Wry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Normal,
    Paused,
    Busy,
}

impl Look {
    fn name(self) -> &'static str {
        match self {
            Look::Normal => "normal",
            Look::Paused => "paused",
            Look::Busy => "busy",
        }
    }
}

macro_rules! icons {
    ($kind:literal) => {
        [
            include_bytes!(concat!("../icons/tray/", $kind, "-normal.png")).as_slice(),
            include_bytes!(concat!("../icons/tray/", $kind, "-paused.png")).as_slice(),
            include_bytes!(concat!("../icons/tray/", $kind, "-busy.png")).as_slice(),
        ]
    };
}

const MAC: [&[u8]; 3] = icons!("mac");
const WHITE: [&[u8]; 3] = icons!("white");
const BLACK: [&[u8]; 3] = icons!("black");
const COLOR: [&[u8]; 3] = icons!("color");

/// Which set of icons this system wants right now.
fn set() -> [&'static [u8]; 3] {
    if cfg!(target_os = "macos") {
        MAC
    } else if cfg!(windows) {
        if taskbar_is_light() { BLACK } else { WHITE }
    } else {
        COLOR
    }
}

#[cfg(windows)]
fn taskbar_is_light() -> bool {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .and_then(|k| k.get_value::<u32, _>("SystemUsesLightTheme"))
        .map(|v| v != 0)
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn taskbar_is_light() -> bool {
    false
}

fn image(look: Look) -> Option<Image<'static>> {
    let i = match look {
        Look::Normal => 0,
        Look::Paused => 1,
        Look::Busy => 2,
    };
    Image::from_bytes(set()[i]).ok()
}

/// What the tray shows now, so that nothing is set again when it did not change.
#[derive(Default, PartialEq, Clone)]
struct Shown {
    look: Option<(bool, &'static str)>,
    status: String,
    toggle: Option<bool>,
    improve: Option<bool>,
    leave: (String, bool),
    saved: String,
    texts: String,
}

struct Parts {
    tray: TrayIcon<Wry>,
    status: MenuItem<Wry>,
    toggle: CheckMenuItem<Wry>,
    improve: MenuItem<Wry>,
    pause_hour: MenuItem<Wry>,
    pause_day: MenuItem<Wry>,
    leave: MenuItem<Wry>,
    saved: MenuItem<Wry>,
    settings: MenuItem<Wry>,
    quit: MenuItem<Wry>,
    shown: Mutex<Shown>,
}

static PARTS: OnceLock<Parts> = OnceLock::new();

/// The look the state asks for.
pub fn look_of(state: &AppState, paused: bool) -> Look {
    let enabled = state.settings.get("enabled").and_then(Value::as_bool).unwrap_or(true);
    // Quiet for a screen reader is shown as paused: nothing shows, nothing is held.
    if !enabled || paused || state.screen_reader.quiet {
        return Look::Paused;
    }
    let status = state.host.status.as_ref();
    let st = status.and_then(|s| s.get("state")).and_then(Value::as_str).unwrap_or("");
    let training = status.and_then(|s| s.get("training")).and_then(|t| t.get("state")).and_then(Value::as_str).unwrap_or("");
    // Loading the models (`starting`) takes a moment each time the engine wakes: the dot is for the set-up and for learning.
    if st == "setting-up" || training == "running" { Look::Busy } else { Look::Normal }
}

/// The line that says what Grayling is doing now.
pub fn status_line(state: &AppState, paused_until: u64, now_wall: u64, lang: &str) -> String {
    let enabled = state.settings.get("enabled").and_then(Value::as_bool).unwrap_or(true);
    let welcomed = state.settings.get("welcomed").and_then(Value::as_bool).unwrap_or(false);
    if !welcomed {
        return t(lang, "Finish setting up Grayling");
    }
    if let Some(p) = state.problems.iter().find(|p| !matches!(p.kind.as_str(), "secure-desktop" | "hung")) {
        return p.text.clone();
    }
    if !enabled {
        return t(lang, "Suggestions are off");
    }
    if paused_until > now_wall {
        if paused_until >= grayling_app::settings::PAUSED_FOR_EVER / 2 {
            return t(lang, "Paused until you turn it on");
        }
        let minutes = (paused_until - now_wall).div_ceil(60_000);
        return if minutes <= 90 {
            fill(&t(lang, "Paused: {n} min left"), "", minutes)
        } else {
            fill(&t(lang, "Paused: {n} h left"), "", minutes.div_ceil(60))
        };
    }
    if state.screen_reader.quiet {
        return t(lang, "Quiet while a screen reader is on");
    }
    if !state.host.connected {
        return t(lang, "Starting…");
    }
    let status = state.host.status.as_ref();
    let get = |a: &str| status.and_then(|s| s.get(a)).and_then(Value::as_str).unwrap_or("");
    match get("state") {
        "setting-up" | "starting" => {
            let detail = get("detail");
            if detail.is_empty() { t(lang, "Getting ready…") } else { detail.chars().take(80).collect() }
        }
        "failed" => t(lang, "Something went wrong with the engine"),
        _ => {
            let training = status.and_then(|s| s.get("training"));
            if training.and_then(|t| t.get("state")).and_then(Value::as_str) == Some("running") {
                t(lang, "Learning how you write…")
            } else {
                t(lang, "Suggestions are on")
            }
        }
    }
}

/// The saved keystrokes of today, from the host's counts.
pub fn saved_today(state: &AppState) -> u64 {
    state
        .host
        .status
        .as_ref()
        .and_then(|s| s.get("usage"))
        .and_then(|u| u.get("today"))
        .and_then(|t| t.get("saved"))
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

/// "Until tomorrow": 6 in the morning, local time (the next 6 o'clock when this one is less than an hour away). The tray and the pages'
/// `pause({ minutes: -2 })` both use this one function, so that they never differ. Milliseconds since 1970.
pub fn tomorrow_ms() -> u64 {
    tomorrow_ms_from(chrono::Local::now())
}

pub fn tomorrow_ms_from(now: chrono::DateTime<chrono::Local>) -> u64 {
    use chrono::{Duration, TimeZone};
    let six = |days: i64| {
        (now.date_naive() + Duration::days(days)).and_hms_opt(6, 0, 0).and_then(|t| chrono::Local.from_local_datetime(&t).earliest())
    };
    let mut at = six(0);
    if at.is_none_or(|t| t <= now + Duration::hours(1)) {
        at = six(1);
    }
    // (A day that has no 6 o'clock because the clocks changed: twelve hours from now.)
    at.map_or(now.timestamp_millis() as u64 + 12 * 3_600_000, |t| t.timestamp_millis() as u64)
}

/// Makes the icon and its menu. Called once, in `setup`.
pub fn build(app: &AppHandle, core: &Arc<Core>) -> tauri::Result<()> {
    let lang = core.lang();
    let status = MenuItem::with_id(app, "status", t(&lang, "Starting…"), false, None::<&str>)?;
    let toggle = CheckMenuItem::with_id(app, "toggle", t(&lang, "Suggestions on"), true, true, None::<&str>)?;
    let improve = MenuItem::with_id(app, "improve", t(&lang, "Improve the last sentence"), false, None::<&str>)?;
    let pause_hour = MenuItem::with_id(app, "pause_hour", t(&lang, "Pause for an hour"), true, None::<&str>)?;
    let pause_day = MenuItem::with_id(app, "pause_day", t(&lang, "Pause until tomorrow"), true, None::<&str>)?;
    let leave = MenuItem::with_id(app, "leave", t(&lang, "Leave out the program in front"), false, None::<&str>)?;
    let saved = MenuItem::with_id(app, "saved", fill(&t(&lang, "Keystrokes saved today: {n}"), "", 0), false, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", t(&lang, "Settings…"), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", t(&lang, "Quit Grayling"), true, None::<&str>)?;
    let sep = || PredefinedMenuItem::separator(app);
    let (s1, s2, s3) = (sep()?, sep()?, sep()?);
    let mut items: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = vec![&status, &s1, &toggle, &improve, &pause_hour, &pause_day];
    if cfg!(any(target_os = "macos", windows)) {
        items.push(&leave);
    }
    items.extend([&s2 as &dyn tauri::menu::IsMenuItem<Wry>, &saved, &settings, &s3, &quit]);
    let menu = Menu::with_items(app, &items)?;
    let mut b = TrayIconBuilder::with_id("grayling").menu(&menu).tooltip("Grayling").show_menu_on_left_click(cfg!(target_os = "macos"));
    if let Some(i) = image(Look::Normal) {
        b = b.icon_templated(i);
    }
    let core2 = core.clone();
    let tray = b
        .on_menu_event(move |app, event| on_menu(app, &core2, event.id().as_ref()))
        .on_tray_icon_event({
            let core = core.clone();
            move |tray, event| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event
                    && !cfg!(target_os = "macos")
                {
                    crate::panes::open_settings(tray.app_handle(), &core, None);
                }
            }
        })
        .build(app)?;
    let _ = PARTS.set(Parts {
        tray,
        status,
        toggle,
        improve,
        pause_hour,
        pause_day,
        leave,
        saved,
        settings,
        quit,
        shown: Mutex::new(Shown::default()),
    });
    Ok(())
}

fn on_menu(app: &AppHandle, core: &Arc<Core>, id: &str) {
    let now = core.clock.wall();
    match id {
        "toggle" => {
            let s = core.settings_value();
            let patch = if s.paused(now) || !s.enabled {
                serde_json::json!({ "enabled": true, "paused_until": 0 })
            } else {
                serde_json::json!({ "enabled": false })
            };
            let _ = core.update_settings(&patch);
        }
        "improve" => core.engine.improve(),
        "pause_hour" => {
            let _ = core.update_settings(&serde_json::json!({ "paused_until": now + 3_600_000 }));
        }
        "pause_day" => {
            let _ = core.update_settings(&serde_json::json!({ "paused_until": tomorrow_ms() }));
        }
        "leave" => {
            if let Some(p) = core.front.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                let s = core.settings_value();
                let mut out = s.left_out.clone();
                if let Some(i) = out.iter().position(|x| grayling_app::policy::norm(x) == grayling_app::policy::norm(&p.id)) {
                    out.remove(i);
                } else {
                    out.push(p.id);
                }
                let _ = core.update_settings(&serde_json::json!({ "left_out": out }));
            }
        }
        "settings" => crate::panes::open_settings(app, core, None),
        "quit" => crate::quit(app, core),
        _ => {}
    }
}

/// Brings the icon and the menu in step with the state. Cheap: only what changed is set.
pub fn refresh(_app: &AppHandle, core: &Arc<Core>, state: &AppState) {
    let Some(p) = PARTS.get() else { return };
    let s = core.settings_value();
    let now = core.clock.wall();
    let lang = language(&s.language);
    let paused = s.paused(now);
    let look = look_of(state, paused);
    let status = status_line(state, s.paused_until, now, &lang);
    let on = s.enabled && !paused;
    let front = core.front.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let leave = match &front {
        Some(f) if s.left_out.iter().any(|x| grayling_app::policy::norm(x) == grayling_app::policy::norm(&f.id)) => {
            (fill(&t(&lang, "Let {name} in again"), &f.name, 0), true)
        }
        Some(f) => (fill(&t(&lang, "Leave out {name}"), &f.name, 0), true),
        None => (t(&lang, "Leave out the program in front"), false),
    };
    let saved = fill(&t(&lang, "Keystrokes saved today: {n}"), "", saved_today(state));
    let theme = if cfg!(windows) { taskbar_is_light() } else { false };
    let mut shown = p.shown.lock().unwrap_or_else(|e| e.into_inner());
    if shown.look != Some((theme, look.name())) {
        if let Some(i) = image(look) {
            let _ = p.tray.set_icon_templated(Some(i));
        }
        shown.look = Some((theme, look.name()));
    }
    if shown.status != status {
        let _ = p.status.set_text(&status);
        let _ = p.tray.set_tooltip(Some(format!("Grayling: {status}")));
        shown.status = status;
    }
    if shown.toggle != Some(on) {
        let _ = p.toggle.set_checked(on);
        shown.toggle = Some(on);
    }
    // "Improve the last sentence" is there to use when the setting is on and Grayling is not paused.
    let can_improve = on && s.fix_sentences;
    if shown.improve != Some(can_improve) {
        let _ = p.improve.set_enabled(can_improve);
        shown.improve = Some(can_improve);
    }
    if shown.leave != leave {
        let _ = p.leave.set_text(&leave.0);
        let _ = p.leave.set_enabled(leave.1);
        shown.leave = leave;
    }
    if shown.saved != saved {
        let _ = p.saved.set_text(&saved);
        shown.saved = saved;
    }
    // The words of the menu follow the language.
    let texts = lang.clone();
    if shown.texts != texts {
        let _ = p.toggle.set_text(t(&lang, "Suggestions on"));
        let _ = p.improve.set_text(t(&lang, "Improve the last sentence"));
        let _ = p.pause_hour.set_text(t(&lang, "Pause for an hour"));
        let _ = p.pause_day.set_text(t(&lang, "Pause until tomorrow"));
        let _ = p.settings.set_text(t(&lang, "Settings…"));
        let _ = p.quit.set_text(t(&lang, "Quit Grayling"));
        shown.texts = texts;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{BagOut, HostOut, InputOut, Permission};
    use crate::problems::Problem;
    use serde_json::json;

    fn state(settings: Value, status: Option<Value>, connected: bool, problems: Vec<Problem>) -> AppState {
        AppState {
            version: "0".into(),
            engine: "0".into(),
            platform: "linux",
            settings,
            host: HostOut { connected, error: None, settings: None, status },
            permission: Permission { needed: false, granted: true },
            input: InputOut::default(),
            bag: BagOut { sentences: 0, months: vec![], key: "file" },
            problems,
            update: None,
            updated: None,
            autostart: true,
            update_by: "app",
            screen_reader: crate::core::ScreenReaderOut::default(),
            system_predictions: None,
        }
    }

    #[test]
    fn the_lines() {
        let ok =
            state(json!({"enabled": true, "welcomed": true}), Some(json!({"state": "ready", "training": {"state": "idle"}})), true, vec![]);
        assert_eq!(status_line(&ok, 0, 1000, ""), "Suggestions are on");
        assert_eq!(look_of(&ok, false), Look::Normal);
        assert_eq!(look_of(&ok, true), Look::Paused);
        assert_eq!(status_line(&ok, 1000 + 30 * 60_000, 1000, ""), "Paused: 30 min left");
        assert_eq!(status_line(&ok, 1000 + 5 * 3_600_000, 1000, ""), "Paused: 5 h left");
        assert_eq!(status_line(&ok, grayling_app::settings::PAUSED_FOR_EVER, 1000, ""), "Paused until you turn it on");
        let setting = state(
            json!({"enabled": true, "welcomed": true}),
            Some(json!({"state": "setting-up", "detail": "Downloading 40%"})),
            true,
            vec![],
        );
        assert_eq!(status_line(&setting, 0, 0, ""), "Downloading 40%");
        assert_eq!(look_of(&setting, false), Look::Busy);
        let learning = state(json!({"welcomed": true}), Some(json!({"state": "ready", "training": {"state": "running"}})), true, vec![]);
        assert_eq!(look_of(&learning, false), Look::Busy);
        assert_eq!(status_line(&learning, 0, 0, ""), "Learning how you write…");
        // A screen reader runs and the setting is off: quiet, shown as paused. With the setting on it is as usual.
        let mut quiet = state(json!({"enabled": true, "welcomed": true}), Some(json!({"state": "ready"})), true, vec![]);
        quiet.screen_reader = crate::core::ScreenReaderOut { running: true, quiet: true };
        assert_eq!(status_line(&quiet, 0, 0, ""), "Quiet while a screen reader is on");
        assert_eq!(status_line(&quiet, 0, 0, "de"), "Leise, solange ein Screenreader läuft");
        assert_eq!(look_of(&quiet, false), Look::Paused);
        quiet.screen_reader = crate::core::ScreenReaderOut { running: true, quiet: false };
        assert_eq!(status_line(&quiet, 0, 0, ""), "Suggestions are on");
        assert_eq!(look_of(&quiet, false), Look::Normal);
        let off = state(json!({"enabled": false, "welcomed": true}), None, true, vec![]);
        assert_eq!(status_line(&off, 0, 0, ""), "Suggestions are off");
        assert_eq!(look_of(&off, false), Look::Paused);
        let first = state(json!({"welcomed": false}), None, false, vec![]);
        assert_eq!(status_line(&first, 0, 0, ""), "Finish setting up Grayling");
        let sick = state(
            json!({"welcomed": true}),
            None,
            true,
            vec![Problem { kind: "hotkey".into(), name: None, text: "Another program…".into() }],
        );
        assert_eq!(status_line(&sick, 0, 0, ""), "Another program…");
        // The lock screen is not something to say in the tray.
        let secure = state(
            json!({"welcomed": true}),
            Some(json!({"state": "ready"})),
            true,
            vec![Problem { kind: "secure-desktop".into(), name: None, text: "x".into() }],
        );
        assert_eq!(status_line(&secure, 0, 0, ""), "Suggestions are on");
    }

    #[test]
    fn the_numbers() {
        let s = state(json!({}), Some(json!({"usage": {"today": {"saved": 1234}}})), true, vec![]);
        assert_eq!(saved_today(&s), 1234);
        let ahead = tomorrow_ms() as i64 - chrono::Local::now().timestamp_millis();
        assert!((60 * 60_000..=31 * 3_600_000).contains(&ahead), "{ahead}");
    }

    #[test]
    fn tomorrow_is_six_in_the_morning() {
        use chrono::{Local, TimeZone, Timelike};
        let at = |h, m| Local.with_ymd_and_hms(2026, 11, 29, h, m, 0).earliest().unwrap();
        let min = |h, m| (tomorrow_ms_from(at(h, m)) as i64 - at(h, m).timestamp_millis()) / 60_000;
        assert_eq!(min(12, 0), 18 * 60);
        assert_eq!(min(2, 0), 4 * 60);
        assert_eq!(min(5, 30), 24 * 60 + 30, "6 is too near: the next one");
        assert_eq!(min(23, 59), 6 * 60 + 1);
        // Exactly 6 o'clock.
        let t = chrono::DateTime::from_timestamp_millis(tomorrow_ms_from(at(12, 0)) as i64).unwrap().with_timezone(&Local);
        assert_eq!((t.hour(), t.minute(), t.second()), (6, 0, 0));
    }
}
