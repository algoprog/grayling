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

fn bring_front(w: &tauri::WebviewWindow) {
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
            .min_inner_size(360.0, 480.0)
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
