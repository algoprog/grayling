//! Linux: the input source. The input method (`grayling-ibus`, which the packages put in `/usr/lib/grayling`) does the work in the text
//! boxes; the app shows whether it is set up (`input` of the state) and sets it up (`set_up_input_source`). Everything is asked of
//! `grayling-ibus` itself (`status --json`, `setup`), which knows IBus and the desktop.

use crate::core::{Core, InputOut};
use crate::words::t;
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Where `grayling-ibus` is: in the packages' folder, next to the app, or (AppImage) in the person's own folder.
pub fn find_ibus() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = vec!["/usr/lib/grayling/grayling-ibus".into()];
    if let Some(d) = std::env::current_exe().ok().and_then(|m| m.parent().map(PathBuf::from)) {
        c.push(d.join("grayling-ibus"));
    }
    if let Some(h) = std::env::var_os("HOME") {
        c.push(PathBuf::from(h).join(".local/lib/grayling/grayling-ibus"));
    }
    c.into_iter().find(|p| p.is_file())
}

/// Runs a program with a time limit; its standard output, or None when it failed, did not end in time or could not start.
pub fn run(program: &PathBuf, args: &[&str], limit: Duration) -> Option<(bool, String)> {
    let mut child = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let end = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out = String::new();
                if let Some(mut so) = child.stdout.take() {
                    use std::io::Read;
                    let _ = so.read_to_string(&mut out);
                }
                return Some((status.success(), out));
            }
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// What `grayling-ibus status --json` said, as the pages' `input`.
pub fn view_of(j: &Value, lang: &str) -> InputOut {
    view_with(j, lang, is_plasma())
}

/// Whether the desktop is KDE Plasma (where IBus is chosen in the virtual keyboard's page of the settings, and `grayling-ibus setup` only says what to click).
fn is_plasma() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|p| p.eq_ignore_ascii_case("kde")))
}

pub fn view_with(j: &Value, lang: &str, plasma: bool) -> InputOut {
    let s = |k: &str| j.get(k).and_then(Value::as_str).unwrap_or("");
    let ibus = j.get("ibus").and_then(Value::as_bool).unwrap_or(false);
    let active = j.get("active").and_then(Value::as_bool).unwrap_or(false);
    let component = s("component");
    let source = s("source");
    let installed = component != "none" && matches!(source, "added" | "manual");
    let detail = if !ibus {
        Some("IBus is not running. Install and start IBus, then open Settings again.")
    } else if component == "none" || source == "not-added" || source == "unknown" {
        None
    } else if component == "user" && !active {
        Some("Log out and in again to finish setting up the input source.")
    } else if source == "manual" && !active && plasma {
        Some(
            "On Plasma with Wayland, choose IBus Wayland in System Settings ▸ Keyboard ▸ Virtual Keyboard, then add Grayling in ibus-setup (Input Method ▸ Add ▸ Other ▸ Grayling).",
        )
    } else if source == "manual" && !active {
        Some("Add Grayling as an input source in your desktop's settings, then switch to it.")
    } else if !active {
        Some("Switch to the Grayling input source to use it.")
    } else {
        None
    };
    InputOut { needed: true, installed: installed && ibus, active, detail: detail.map(|d| t(lang, d)) }
}

/// Looks again. True when it changed.
pub fn refresh(core: &Core) -> bool {
    let lang = core.lang();
    let mut screen_reader = None;
    let next = match find_ibus().and_then(|p| run(&p, &["status", "--json"], Duration::from_secs(8))) {
        Some((_, out)) => match serde_json::from_str::<Value>(out.trim()) {
            Ok(j) => {
                screen_reader = Some(j.get("screen_reader").and_then(Value::as_bool).unwrap_or(false));
                view_of(&j, &lang)
            }
            Err(_) => return false,
        },
        None => InputOut { needed: true, installed: false, active: false, detail: None },
    };
    if let Some(r) = screen_reader {
        core.screen_reader_linux.store(r, std::sync::atomic::Ordering::SeqCst);
    }
    let mut cur = core.input.lock().unwrap_or_else(|e| e.into_inner());
    let changed = cur.installed != next.installed || cur.active != next.active || cur.detail != next.detail;
    *cur = next;
    changed
}

/// Sets the input source up (or, with `remove`, takes it away). The packages carry the component file, so what is left to do is adding
/// the source to the desktop (GNOME: by itself; other desktops: the person is told where to click, which `detail` of the state says). The
/// AppImage cannot be found by IBus at a path that changes with each start: it copies the two programs to the person's own folder first.
pub fn set_up(core: &Core, remove: bool) -> Result<(), String> {
    let fail = || t(&core.lang(), "The input source could not be set up. Try again, or install Grayling from its package.");
    let mut program = find_ibus().ok_or_else(fail)?;
    if std::env::var_os("APPIMAGE").is_some() && !remove {
        program = copy_for_user(&program).ok_or_else(fail)?;
    }
    let mut args = vec!["setup"];
    if remove {
        args.push("--remove");
    }
    if std::env::var_os("APPIMAGE").is_some() {
        args.push("--user");
    }
    // `pkexec` may show its own dialog: the person is given time.
    let r = run(&program, &args, Duration::from_secs(180));
    refresh(core);
    match r {
        Some((true, _)) => Ok(()),
        _ => Err(fail()),
    }
}

fn copy_for_user(ibus: &PathBuf) -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("HOME")?).join(".local/lib/grayling");
    std::fs::create_dir_all(&dir).ok()?;
    let to = dir.join("grayling-ibus");
    std::fs::copy(ibus, &to).ok()?;
    if let Some(host) = ibus.parent().map(|d| d.join("grayling")).filter(|p| p.is_file()) {
        let _ = std::fs::copy(host, dir.join("grayling"));
    }
    Some(to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_the_pages_get() {
        let ok = view_with(&json!({"ibus": true, "component": "system", "source": "added", "active": true}), "", false);
        assert!(ok.installed && ok.active && ok.detail.is_none());
        let none = view_with(&json!({"ibus": true, "component": "none", "source": "not-added", "active": false}), "", false);
        assert!(!none.installed);
        let user = view_with(&json!({"ibus": true, "component": "user", "source": "added", "active": false}), "", false);
        assert!(user.installed && !user.active);
        assert!(user.detail.unwrap().starts_with("Log out"));
        let manual = view_with(&json!({"ibus": true, "component": "system", "source": "manual", "active": false}), "", false);
        assert!(manual.installed && manual.detail.unwrap().contains("desktop's settings"));
        let off = view_with(&json!({"ibus": false, "component": "system", "source": "added"}), "", false);
        let plasma = view_with(&json!({"ibus": true, "component": "system", "source": "manual", "active": false}), "", true);
        assert!(plasma.detail.unwrap().starts_with("On Plasma with Wayland, choose IBus Wayland"));
        let plasma_on = view_with(&json!({"ibus": true, "component": "system", "source": "manual", "active": true}), "", true);
        assert!(plasma_on.detail.is_none());
        assert!(!off.installed && off.detail.unwrap().contains("IBus is not running"));
    }
}
