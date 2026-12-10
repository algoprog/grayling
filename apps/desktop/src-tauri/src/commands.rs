//! The commands of docs/desktop-ui.md, and `try_suggest`. Each answers the new `AppState` unless it says otherwise; each is `async`, and
//! whatever can wait (the files, the host, a dialog) runs on a thread of the blocking pool, so that no window freezes.

use crate::core::{AppState, Core};
use crate::{bagview, input, programs, updates, urls};
use grayling_app::Clock;
use grayling_pins::{GGUF_PREFIX, GGUF_REVISION, folder_name};
use grayling_protocol::messages::LearnAction;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, State};

type Core_<'a> = State<'a, Arc<Core>>;

/// Runs a blocking job on the pool.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|_| "Something went wrong inside Grayling. Try again.".to_string())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn app_state(core: Core_<'_>) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || core.state()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_settings(app: AppHandle, core: Core_<'_>, patch: Value) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || {
        core.update_settings(&patch)?;
        if let Some(on) = patch.get("autostart").and_then(Value::as_bool) {
            // The settings file says what the person wants; the system's entry follows it.
            match crate::autostart::set(&app, core.channel, on) {
                Ok(()) => core.autostart.store(on, Ordering::SeqCst),
                Err(e) => {
                    core.report(crate::problems::Fact::Autostart);
                    return Err(e);
                }
            }
            core.problems.clear_kind("autostart");
        }
        Ok(core.state())
    })
    .await?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_host_settings(core: Core_<'_>, patch: Value) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || {
        core.host.set_settings(patch)?;
        core.notify();
        Ok(core.state())
    })
    .await?
}

/// `minutes`: 0 goes on, -1 until turned on again, -2 until tomorrow morning (6 o'clock: the tray's "Pause until tomorrow", the same function).
#[tauri::command(rename_all = "snake_case")]
pub async fn pause(core: Core_<'_>, minutes: i64) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || {
        let until = match minutes {
            0 => 0,
            -2 => crate::tray::tomorrow_ms(),
            m if m < 0 => grayling_app::settings::PAUSED_FOR_EVER,
            m => core.clock.wall() + (m.min(60 * 24 * 365) as u64) * 60_000,
        };
        core.update_settings(&json!({ "paused_until": until }))?;
        Ok(core.state())
    })
    .await?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn ask_permission(core: Core_<'_>) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || {
        core.engine.ask_permission();
        core.state()
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn open_permission_settings(app: AppHandle, core: Core_<'_>) -> Result<AppState, String> {
    #[cfg(target_os = "macos")]
    {
        use tauri_plugin_opener::OpenerExt;
        let _ = app.opener().open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility", None::<&str>);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = &app;
    let core = core.inner().clone();
    blocking(move || core.state()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_up_input_source(core: Core_<'_>, remove: Option<bool>) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || {
        if cfg!(target_os = "linux") {
            input::set_up(&core, remove.unwrap_or(false))?;
        }
        core.notify();
        Ok(core.state())
    })
    .await?
}

/// Starts the downloads. `small_only`: the small model alone (0.3 GB): the host's language model is turned off for it.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_up_models(core: Core_<'_>, small_only: Option<bool>) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || {
        if small_only.unwrap_or(false) {
            core.host.set_settings(json!({ "llm": "off" }))?;
            core.chose_small.store(true, Ordering::SeqCst);
        } else if core.chose_small.swap(false, Ordering::SeqCst) {
            core.host.set_settings(json!({ "llm": "auto" }))?;
        }
        // (Not `warm`: after a failed download the engine waits before the next try, and the person pressed a button now.)
        core.host.retry()?;
        core.notify();
        Ok(core.state())
    })
    .await?
}

/// Tries again now what failed: set-up, or the language model's download (which goes on from where it stopped).
#[tauri::command(rename_all = "snake_case")]
pub async fn retry(core: Core_<'_>) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || {
        core.host.retry()?;
        core.notify();
        Ok(core.state())
    })
    .await?
}

/// Opens the folder of the language model's file, for a person who got the file some other way (docs/using.md). It is made when it is
/// not there, so that there is somewhere to put the file.
#[tauri::command(rename_all = "snake_case")]
pub async fn open_models_folder(app: AppHandle, core: Core_<'_>) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let core = core.inner().clone();
    blocking(move || {
        let dir = core.host.cache_dir()?.join(folder_name(GGUF_PREFIX, GGUF_REVISION));
        std::fs::create_dir_all(&dir).map_err(|e| format!("The models folder could not be made: {e}"))?;
        app.opener().open_path(dir.to_string_lossy(), None::<&str>).map_err(|_| "Grayling could not open the folder.".to_string())
    })
    .await?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn bag_list(
    core: Core_<'_>,
    query: Option<String>,
    month: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
) -> Result<Value, String> {
    let core = core.inner().clone();
    blocking(move || bagview::list(&core, query, month, offset.unwrap_or(0), limit.unwrap_or(100))).await?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn bag_delete(core: Core_<'_>, ids: Option<Vec<String>>, month: Option<String>, all: Option<bool>) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || {
        bagview::delete(&core, ids, month, all.unwrap_or(false))?;
        Ok(core.state())
    })
    .await?
}

/// `action`: now, pause, stop, forget.
#[tauri::command(rename_all = "snake_case")]
pub async fn learn(core: Core_<'_>, action: String) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || {
        let a: LearnAction = serde_json::from_value(json!(action)).map_err(|_| "That is not something learning can do.".to_string())?;
        core.host.learn(a)?;
        core.notify();
        Ok(core.state())
    })
    .await?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn forget_kept(core: Core_<'_>) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || {
        core.host.forget_kept()?;
        core.notify();
        Ok(core.state())
    })
    .await?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn reset_counts(core: Core_<'_>) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || {
        core.host.reset_counts()?;
        core.notify();
        Ok(core.state())
    })
    .await?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_autostart(app: AppHandle, core: Core_<'_>, on: bool) -> Result<AppState, String> {
    set_settings(app, core, json!({ "autostart": on })).await
}

/// Turns macOS' own inline predictions on or off (`predictions::set`; docs/desktop-ui.md): where there are none (`system_predictions` is
/// null) it does nothing. Answers the new state, which says how it went.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_system_predictions(core: Core_<'_>, on: bool) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || {
        if crate::predictions::state().is_some() && !crate::predictions::set(on) {
            return Err("macOS did not let Grayling change that. Change it in System Settings → Keyboard.".to_string());
        }
        core.notify();
        Ok(core.state())
    })
    .await?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn programs(core: Core_<'_>) -> Result<Value, String> {
    let core = core.inner().clone();
    blocking(move || {
        let s = core.settings_value();
        let claims = core.host.view().claims;
        let running = programs::running();
        serde_json::to_value(programs::entries(&s, &claims, &running)).unwrap_or(Value::Null)
    })
    .await
}

/// Lets the person pick a program to add: a bundle (macOS), a program (Windows), a launcher (Linux). `null` when they cancel.
#[tauri::command(rename_all = "snake_case")]
pub async fn pick_program() -> Result<Option<programs::Program>, String> {
    blocking(move || {
        let mut d = rfd::FileDialog::new().set_title("Grayling");
        d = if cfg!(target_os = "macos") {
            d.add_filter("Applications", &["app"]).set_directory("/Applications")
        } else if cfg!(windows) {
            d.add_filter("Programs", &["exe"])
        } else {
            d.add_filter("Programs", &["desktop"]).set_directory("/usr/share/applications")
        };
        d.pick_file().and_then(|p| programs::program_of_path(&p))
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn check_update(core: Core_<'_>) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || updates::check(&core).map(|()| core.state())).await?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn install_update(app: AppHandle, core: Core_<'_>) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || updates::install(&app, &core, updates::How::Asked).map(|()| core.state())).await?
}

/// The page showed what the update did ("Updated to …"): it is not shown again.
#[tauri::command(rename_all = "snake_case")]
pub async fn updated_seen(core: Core_<'_>) -> Result<AppState, String> {
    let core = core.inner().clone();
    blocking(move || {
        updates::forget_updated(&core);
        core.state()
    })
    .await
}

/// Opens a link in the person's browser: https, and only a short list of places.
#[tauri::command(rename_all = "snake_case")]
pub async fn open_url(app: AppHandle, core: Core_<'_>, url: String) -> Result<AppState, String> {
    use tauri_plugin_opener::OpenerExt;
    let u = urls::allowed(&url)?;
    app.opener().open_url(u.as_str(), None::<&str>).map_err(|_| "Grayling could not open your browser.".to_string())?;
    let core = core.inner().clone();
    blocking(move || core.state()).await
}

/// The welcome is done: it will not come again, the loop starts, the window goes.
#[tauri::command(rename_all = "snake_case")]
pub async fn finish_welcome(app: AppHandle, core: Core_<'_>) -> Result<AppState, String> {
    let core = core.inner().clone();
    let c2 = core.clone();
    blocking(move || {
        c2.update_settings(&json!({ "welcomed": true }))?;
        c2.engine.tick(&c2);
        Ok::<(), String>(())
    })
    .await??;
    crate::panes::close(&app, crate::panes::WELCOME);
    blocking(move || core.state()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn quit(app: AppHandle, core: Core_<'_>) -> Result<AppState, String> {
    let c = core.inner().clone();
    crate::quit(&app, &c);
    Ok(c.state())
}

/// A suggestion for the try-it box of the welcome: `request` is what `grayling/web`'s `send` gets; the answer is its `SuggestResponse`
/// (camelCase), or `null` when the engine has none yet.
#[tauri::command(rename_all = "snake_case")]
pub async fn try_suggest(core: Core_<'_>, request: Value) -> Result<Value, String> {
    let core = core.inner().clone();
    blocking(move || core.host.suggest(request, &core.settings_value())).await?
}

/// The commands, for the build script (the permissions of the capabilities file are made from these names) and the handler.
pub const NAMES: [&str; 26] = [
    "app_state",
    "set_settings",
    "set_host_settings",
    "pause",
    "ask_permission",
    "open_permission_settings",
    "set_up_input_source",
    "set_up_models",
    "retry",
    "open_models_folder",
    "bag_list",
    "bag_delete",
    "learn",
    "forget_kept",
    "reset_counts",
    "set_autostart",
    "programs",
    "pick_program",
    "check_update",
    "install_update",
    "updated_seen",
    "open_url",
    "finish_welcome",
    "quit",
    "try_suggest",
    "set_system_predictions",
];
