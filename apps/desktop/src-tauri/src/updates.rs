//! Updates. The app updates itself (tauri-plugin-updater: the feed is `latest.json` of the latest GitHub release, signed with a key whose
//! public half is in the app) where it can: macOS and Windows installed from the download, and the AppImage. The Microsoft Store's copy and
//! the deb and rpm packages are updated by their own systems, and the page says so (`update_by` of the state).

use crate::core::{Core, UpdateOut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::AppHandle;
use tauri_plugin_updater::{Update, UpdaterExt};

/// How this copy is brought up to date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// By the app itself.
    App,
    /// By the Microsoft Store.
    Store,
    /// By the package manager (deb, rpm).
    Package,
}

pub fn detect() -> Channel {
    #[cfg(windows)]
    {
        if packaged() {
            return Channel::Store;
        }
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("APPIMAGE").is_none() {
            return Channel::Package;
        }
    }
    Channel::App
}

/// Whether this process runs from an MSIX package (the Microsoft Store's copy).
#[cfg(windows)]
pub fn packaged() -> bool {
    use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
    const APPMODEL_ERROR_NO_PACKAGE: u32 = 15700;
    let mut len = 0u32;
    // SAFETY: a length to fill in and no buffer: the call only says whether there is a package.
    let r = unsafe { GetCurrentPackageFullName(&mut len, None) };
    r.0 != APPMODEL_ERROR_NO_PACKAGE
}

/// Whether Windows started this process as the Store package's startup task (at sign-in: no window should open). The startup task passes
/// no arguments, so the app asks Windows how it was activated.
#[cfg(windows)]
pub fn started_by_startup_task() -> bool {
    use windows::ApplicationModel::Activation::ActivationKind;
    use windows::ApplicationModel::AppInstance;
    AppInstance::GetActivatedEventArgs().and_then(|a| a.Kind()).is_ok_and(|k| k == ActivationKind::StartupTask)
}

#[cfg(not(windows))]
pub fn started_by_startup_task() -> bool {
    false
}

struct Found {
    update: Update,
    version: String,
    notes: Option<String>,
}

pub struct UpdateState {
    found: Mutex<Option<Found>>,
    progress: Mutex<Option<f64>>,
    busy: AtomicBool,
}

impl Default for UpdateState {
    fn default() -> Self {
        UpdateState::new()
    }
}

impl UpdateState {
    pub fn new() -> UpdateState {
        UpdateState { found: Mutex::new(None), progress: Mutex::new(None), busy: AtomicBool::new(false) }
    }

    pub fn out(&self) -> Option<UpdateOut> {
        let f = self.found.lock().unwrap_or_else(|e| e.into_inner());
        let p = *self.progress.lock().unwrap_or_else(|e| e.into_inner());
        f.as_ref().map(|f| UpdateOut { version: f.version.clone(), notes: f.notes.clone(), progress: p })
    }
}

/// How long between the looks of the updater.
pub const CHECK_EVERY_SECS: u64 = 24 * 3600;

/// Looks for a newer version. A failure is not an error the person needs to see: no network is the usual cause.
pub async fn check(app: &AppHandle, core: &Arc<Core>) -> Result<(), String> {
    if !core.updater_on.load(Ordering::SeqCst) {
        return Ok(());
    }
    let updater = app.updater().map_err(|_| "Updates are not set up in this copy of Grayling.".to_string())?;
    match updater.check().await {
        Ok(Some(u)) => {
            let version = u.version.clone();
            let notes = u.body.clone().filter(|b| !b.trim().is_empty());
            *core.update.found.lock().unwrap_or_else(|e| e.into_inner()) = Some(Found { update: u, version, notes });
        }
        Ok(None) => *core.update.found.lock().unwrap_or_else(|e| e.into_inner()) = None,
        Err(_) => return Err("Grayling could not look for updates. Check your internet connection.".to_string()),
    }
    core.notify();
    Ok(())
}

/// Downloads and installs what `check` found, then starts the new version.
pub async fn install(app: &AppHandle, core: &Arc<Core>) -> Result<(), String> {
    if core.update.busy.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let update = core.update.found.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|f| f.update.clone());
    let Some(update) = update else {
        core.update.busy.store(false, Ordering::SeqCst);
        return Err("There is no update to install.".to_string());
    };
    *core.update.progress.lock().unwrap_or_else(|e| e.into_inner()) = Some(0.0);
    core.notify();
    let mut got: u64 = 0;
    let c = core.clone();
    let result = update
        .download_and_install(
            move |chunk, total| {
                got += chunk as u64;
                if let Some(t) = total.filter(|t| *t > 0) {
                    *c.update.progress.lock().unwrap_or_else(|e| e.into_inner()) = Some((got as f64 / t as f64).min(1.0));
                    c.notify();
                }
            },
            || {},
        )
        .await;
    core.update.busy.store(false, Ordering::SeqCst);
    match result {
        Ok(()) => {
            // The loop is stopped and the hotkeys released before the new copy starts.
            core.shutdown();
            app.restart();
        }
        Err(_) => {
            *core.update.progress.lock().unwrap_or_else(|e| e.into_inner()) = None;
            core.notify();
            Err("The update could not be installed. Try again later, or download it from the website.".to_string())
        }
    }
}

/// Checks now and then, for as long as the app runs: a minute after the start, then once a day. Only while `check_updates` is on (the
/// setting is looked at each time); the person's own "Check for updates" works either way.
pub fn start_checking(app: AppHandle, core: Arc<Core>) {
    let _ = std::thread::Builder::new().name("grayling-updates".into()).spawn(move || {
        let mut wait = 60;
        loop {
            for _ in 0..wait {
                if core.quitting.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            wait = CHECK_EVERY_SECS;
            if core.settings_value().check_updates {
                let _ = tauri::async_runtime::block_on(check(&app, &core));
            }
        }
    });
}
