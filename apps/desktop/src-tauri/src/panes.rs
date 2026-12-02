//! The two windows: the welcome (720 × 560, first start) and Settings (860 × 640). Each is made when it is asked for and destroyed when it
//! is closed, so that the web view's memory goes with it. Both load the same pages (`ui/dist/index.html`); which one it is says in the
//! window's label (`welcome`, `settings`) and in the address (`?window=settings&page=general`).
//!
//! Windows are made on a thread of their own and not in a command or an event of the tray: on Windows, building a window from the thread
//! that runs the events deadlocks.

use crate::args::PAGES;
use crate::core::Core;
use serde_json::json;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

pub const WELCOME: &str = "welcome";
pub const SETTINGS: &str = "settings";

/// The address of a window's page.
pub fn url_of(label: &str, page: &str) -> String {
    if page.is_empty() { format!("index.html?window={label}") } else { format!("index.html?window={label}&page={page}") }
}

fn page_ok(page: &str) -> &str {
    if PAGES.contains(&page) { page } else { "" }
}

/// `GRAYLING_WEB_CONSOLE=1` (Linux): the page's console messages and errors go to this program's output, which is how the pages are looked at in the
/// real window (docs/e2e-shell). Nothing of it is kept or sent anywhere.
fn console_to_output(w: &tauri::WebviewWindow) {
    #[cfg(target_os = "linux")]
    if std::env::var_os("GRAYLING_WEB_CONSOLE").is_some() {
        let _ = w.with_webview(|view| {
            use webkit2gtk::{SettingsExt, WebViewExt};
            if let Some(s) = WebViewExt::settings(&view.inner()) {
                s.set_enable_write_console_messages_to_stdout(true);
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = w;
}

fn bring_front(w: &tauri::WebviewWindow) {
    console_to_output(w);
    // On macOS an open window puts the app in the Dock and in Cmd+Tab, as any app with windows is; `window_destroyed` puts it back in the
    // menu bar when the last one closes. Set before the window is shown, so that it comes to the front as an app of the Dock.
    #[cfg(target_os = "macos")]
    let _ = w.app_handle().set_activation_policy(tauri::ActivationPolicy::Regular);
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_focus();
}

/// Shows Settings (on a page, when one is named); before the welcome is finished, the welcome. Returns at once.
pub fn open_settings(app: &AppHandle, core: &Arc<Core>, page: Option<&str>) {
    if !core.settings_value().welcomed {
        open_welcome(app);
        return;
    }
    let (app, page) = (app.clone(), page.map(|p| page_ok(p).to_string()).unwrap_or_default());
    std::thread::spawn(move || {
        if let Some(w) = app.get_webview_window(SETTINGS) {
            bring_front(&w);
            if !page.is_empty() {
                let _ = app.emit_to(SETTINGS, "show", json!({ "page": page }));
            }
            return;
        }
        let built = WebviewWindowBuilder::new(&app, SETTINGS, WebviewUrl::App(url_of(SETTINGS, &page).into()))
            .title("Grayling")
            .inner_size(860.0, 640.0)
            .min_inner_size(480.0, 480.0)
            .center()
            .build();
        match built {
            Ok(w) => bring_front(&w),
            Err(_) => crate::crashlog::line("window", "settings could not be made"),
        }
    });
}

/// Shows the welcome (first start).
pub fn open_welcome(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(w) = app.get_webview_window(WELCOME) {
            bring_front(&w);
            return;
        }
        let built = WebviewWindowBuilder::new(&app, WELCOME, WebviewUrl::App(url_of(WELCOME, "").into()))
            .title("Grayling")
            .inner_size(720.0, 560.0)
            .resizable(false)
            .maximizable(false)
            .center()
            .build();
        match built {
            Ok(w) => bring_front(&w),
            Err(_) => crate::crashlog::line("window", "welcome could not be made"),
        }
    });
}

/// Closes (destroys) a window if it is open.
pub fn close(app: &AppHandle, label: &str) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.destroy();
    }
}

/// Whether any window of the app is open (the state is sent only then).
pub fn any_open(app: &AppHandle) -> bool {
    !app.webview_windows().is_empty()
}

/// Whether a window of the app is open and in use: the welcome (the first start, with its downloads) while it is open, and Settings while it has
/// the focus. A window that stands open behind the person's work is not in use, and does not keep an update from being installed.
pub fn in_use(app: &AppHandle) -> bool {
    app.webview_windows().iter().any(|(label, w)| label == WELCOME || w.is_focused().unwrap_or(true))
}

/// Called when a window is destroyed. When no other window of the app is left, the app goes back to the menu bar: no Dock icon and no entry
/// in Cmd+Tab, as at sign-in. The destroyed window may still be listed while its event is handled, so it is not counted.
#[cfg(target_os = "macos")]
pub fn window_destroyed(app: &AppHandle, label: &str) {
    if app.webview_windows().keys().all(|l| l.as_str() == label) {
        let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(url_of("welcome", ""), "index.html?window=welcome");
        assert_eq!(url_of("settings", "learning"), "index.html?window=settings&page=learning");
        assert_eq!(page_ok("about"), "about");
        assert_eq!(page_ok("../../etc"), "");
    }
}
