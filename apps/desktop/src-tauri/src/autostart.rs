//! Starting when the person signs in: a Login Item (macOS LaunchAgent), the Run key (Windows), an XDG autostart entry (Linux), and in the
//! Microsoft Store's copy the manifest's startup task. The app starts with `--hidden`: the tray is enough.

use crate::updates::Channel;
use tauri::AppHandle;

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--hidden"]))
}

/// Whether the plugin is the one to ask (not the Store's startup task, not the Linux packages' system entry).
fn by_plugin(channel: Channel) -> bool {
    match channel {
        Channel::Store => false,
        Channel::Package => !cfg!(target_os = "linux"),
        Channel::App => true,
    }
}

pub fn is_on(app: &AppHandle, channel: Channel) -> bool {
    if by_plugin(channel) {
        use tauri_plugin_autostart::ManagerExt;
        return app.autolaunch().is_enabled().unwrap_or(false);
    }
    #[cfg(windows)]
    if channel == Channel::Store {
        return store::state().is_some_and(|s| s.0);
    }
    #[cfg(target_os = "linux")]
    return xdg::is_on();
    #[allow(unreachable_code)]
    false
}

pub fn set(app: &AppHandle, channel: Channel, on: bool) -> Result<(), String> {
    let fail = || "Grayling could not change whether it starts when you sign in.".to_string();
    if by_plugin(channel) {
        use tauri_plugin_autostart::ManagerExt;
        let m = app.autolaunch();
        return if on { m.enable() } else { m.disable() }.map_err(|_| fail());
    }
    #[cfg(windows)]
    if channel == Channel::Store {
        return store::set(on).map_err(|e| e.unwrap_or_else(fail));
    }
    #[cfg(target_os = "linux")]
    return xdg::set(on).map_err(|_| fail());
    #[allow(unreachable_code)]
    Err(fail())
}

/// The Linux packages carry `/etc/xdg/autostart/grayling-desktop.desktop`; the person's choice is an entry of their own with the same name
/// (XDG: a user's entry replaces the system's; `Hidden=true` turns it off).
#[cfg(target_os = "linux")]
mod xdg {
    use std::path::PathBuf;

    const NAME: &str = "grayling-desktop.desktop";

    fn user_file() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("autostart").join(NAME))
    }

    fn system_file() -> PathBuf {
        PathBuf::from("/etc/xdg/autostart").join(NAME)
    }

    pub fn is_on() -> bool {
        match user_file().and_then(|p| std::fs::read_to_string(p).ok()) {
            Some(t) => !t.lines().any(|l| l.trim().eq_ignore_ascii_case("Hidden=true")),
            None => system_file().exists(),
        }
    }

    pub fn set(on: bool) -> std::io::Result<()> {
        let p = user_file().ok_or_else(|| std::io::Error::other("no home"))?;
        if on && system_file().exists() {
            // The system's entry does it.
            return match std::fs::remove_file(&p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        let text = if on {
            "[Desktop Entry]\nType=Application\nName=Grayling\nExec=grayling-desktop --hidden\nX-GNOME-Autostart-enabled=true\n"
        } else {
            "[Desktop Entry]\nType=Application\nName=Grayling\nExec=grayling-desktop --hidden\nHidden=true\n"
        };
        std::fs::write(p, text)
    }
}

/// The Microsoft Store's copy: the startup task of the manifest (`GraylingStartup`).
#[cfg(windows)]
mod store {
    use windows::ApplicationModel::{StartupTask, StartupTaskState};
    use windows::core::HSTRING;

    const TASK: &str = "GraylingStartup";

    /// (on, the person turned it off in Windows' settings, where the app cannot turn it on again).
    pub fn state() -> Option<(bool, bool)> {
        let task = StartupTask::GetAsync(&HSTRING::from(TASK)).ok()?.join().ok()?;
        let s = task.State().ok()?;
        Some((s == StartupTaskState::Enabled || s == StartupTaskState::EnabledByPolicy, s == StartupTaskState::DisabledByUser))
    }

    pub fn set(on: bool) -> Result<(), Option<String>> {
        let task = StartupTask::GetAsync(&HSTRING::from(TASK)).map_err(|_| None)?.join().map_err(|_| None)?;
        if on {
            let s = task.RequestEnableAsync().map_err(|_| None)?.join().map_err(|_| None)?;
            if s == StartupTaskState::DisabledByUser {
                return Err(Some("Windows has this turned off: turn Grayling on in Settings, Apps, Startup.".into()));
            }
        } else {
            task.Disable().map_err(|_| None)?;
        }
        Ok(())
    }
}
