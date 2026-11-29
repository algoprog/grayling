//! The programs the person can leave out (`programs`, `pick_program`, the tray's "Leave out …"): the ones running, those already left out or
//! let in, and what Grayling decides about each (the list that comes with the app is `grayling_app::policy`).
//!
//! A program is its `id`: the bundle identifier on macOS, the program's file name without `.exe` on Windows, the file name of the program
//! on Linux. It is what `left_out` and `let_in` of the settings hold.

use grayling_app::Settings;
use grayling_app::policy::{Kind, kind_of, norm};
use grayling_app::system::App;
use grayling_protocol::messages::App as Claimed;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Program {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    /// `on`, `off`, or `never`: it cannot be let in.
    pub state: &'static str,
    /// A code the pages say in words: `terminal`, `editor`, `remote`, `vm`, `passwords`, `prompt`, `lock`, `own_suggestions`, `spreadsheet`, `claimed`, `left_out`, `own`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<&'static str>,
    pub running: bool,
}

/// The app Grayling's policy sees for a program id.
fn app_of(p: &Program) -> App {
    if cfg!(target_os = "macos") {
        App { bundle: Some(p.id.clone()), name: p.name.clone(), ..App::default() }
    } else if cfg!(windows) {
        App { exe: Some(p.id.clone()), name: p.name.clone(), ..App::default() }
    } else {
        App { exe: Some(p.id.clone()), wm_class: Some(p.id.clone()), name: p.name.clone(), ..App::default() }
    }
}

fn claimed(id: &str, claims: &[Claimed]) -> bool {
    let id = norm(id);
    claims.iter().any(|c| [&c.bundle, &c.exe, &c.wm_class].into_iter().flatten().any(|x| norm(x) == id))
}

/// Why a kind of program is left alone: the code the pages say in words.
fn why_kind(k: Kind) -> &'static str {
    match k {
        Kind::Terminal => "terminal",
        // A remote desktop or a virtual machine: one kind of the policy, one code (`vm` is for the pages to use when a system tells them apart).
        Kind::Remote => "remote",
        Kind::CodeEditor => "editor",
        Kind::PasswordManager => "passwords",
        Kind::PasswordPrompt => "prompt",
        Kind::LockScreen => "lock",
        // A program with grey words of its own (Edge, Word, Outlook): they would show beside ours.
        Kind::OwnSuggestions => "own_suggestions",
        // A spreadsheet: Tab moves to the next cell there.
        Kind::Spreadsheet => "spreadsheet",
    }
}

/// Grayling's own windows (the try-it box and the settings are claimed so that the loop leaves them alone).
fn own(id: &str) -> bool {
    matches!(norm(id).as_str(), "com.algoprog.grayling" | "grayling-desktop" | "grayling")
}

/// What Grayling does with a program, and why.
pub fn entry(p: &Program, running: bool, s: &Settings, claims: &[Claimed]) -> Entry {
    let id = norm(&p.id);
    let listed = kind_of(&app_of(p));
    let (state, why) = match listed {
        Some(k) if !k.can_be_let_in() => ("never", Some(why_kind(k))),
        _ if own(&p.id) => ("never", Some("own")),
        _ if s.left_out.iter().any(|x| norm(x) == id) => ("off", Some("left_out")),
        Some(k) if !s.let_in.iter().any(|x| norm(x) == id) => ("off", Some(why_kind(k))),
        _ if claimed(&p.id, claims) => ("off", Some("claimed")),
        _ => ("on", None),
    };
    Entry { id: p.id.clone(), name: p.name.clone(), state, why, running }
}

/// The list the Programs page shows: running programs first (by name), then those the person named that are not running.
pub fn entries(s: &Settings, claims: &[Claimed], running: &[Program]) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut run: Vec<&Program> = running.iter().collect();
    run.sort_by_key(|p| p.name.to_lowercase());
    for p in run {
        let k = norm(&p.id);
        if !seen.contains(&k) {
            seen.push(k);
            out.push(entry(p, true, s, claims));
        }
    }
    for id in s.left_out.iter().chain(&s.let_in) {
        let k = norm(id);
        if !seen.contains(&k) {
            seen.push(k);
            out.push(entry(&Program { id: id.clone(), name: id.clone() }, false, s, claims));
        }
    }
    out
}

/// The program id of the settings for a file name or a bundle: the name without `.exe`.
pub fn id_of_file(name: &str) -> String {
    let n = name.trim();
    n.strip_suffix(".exe").or_else(|| n.strip_suffix(".EXE")).unwrap_or(n).to_string()
}

/// Whether a program belongs to Windows itself: it lives under the Windows folder (`%WINDIR%`: the shell, the consent prompt, the sign-in
/// and lock screens, system dialogs) and is not one of the two programs that live there and are programs people write in.
pub fn is_windows_itself(path: &str, windir: &str) -> bool {
    let norm = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
    let (path, windir) = (norm(path), norm(windir));
    if windir.is_empty() || !path.starts_with(&format!("{windir}\\")) {
        return false;
    }
    let file = path.rsplit('\\').next().unwrap_or("");
    !matches!(file, "notepad.exe" | "write.exe")
}

// ---- the systems ----

#[cfg(target_os = "macos")]
mod sys {
    use super::Program;
    use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};

    fn of(a: &NSRunningApplication) -> Option<Program> {
        let id = a.bundleIdentifier()?.to_string();
        let name = a.localizedName().map(|n| n.to_string()).unwrap_or_else(|| id.clone());
        Some(Program { id, name })
    }

    pub fn running() -> Vec<Program> {
        let ws = NSWorkspace::sharedWorkspace();
        ws.runningApplications()
            .iter()
            .filter(|a| a.activationPolicy() == NSApplicationActivationPolicy::Regular)
            .filter_map(|a| of(&a))
            .filter(|p| p.id != "com.algoprog.grayling")
            .collect()
    }

    /// The program in front, when it is an application of the Dock's kind (the regular activation policy): not a background program
    /// that shows a dialog (an authorization prompt, a permission sheet, the screen saver).
    pub fn frontmost() -> Option<Program> {
        let a = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        if a.activationPolicy() != NSApplicationActivationPolicy::Regular {
            return None;
        }
        of(&a).filter(|p| p.id != "com.algoprog.grayling")
    }
}

#[cfg(windows)]
mod sys {
    use super::{Program, id_of_file};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetForegroundWindow, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
    };
    use windows::core::{BOOL, PWSTR};

    /// The path of a process's program, when it can be asked.
    fn path_of(pid: u32) -> Option<String> {
        // SAFETY: a handle opened for a query only, closed again; the buffer is as long as it says.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = vec![0u16; 1024];
            let mut len = buf.len() as u32;
            let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
            let _ = CloseHandle(h);
            r.ok()?;
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        }
    }

    fn program_of_path(path: &str) -> Option<Program> {
        let id = id_of_file(path.rsplit(['\\', '/']).next()?);
        Some(Program { name: id.clone(), id })
    }

    fn program(pid: u32) -> Option<Program> {
        if pid == std::process::id() {
            return None;
        }
        program_of_path(&path_of(pid)?)
    }

    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the vector `running` passed, alive for the whole of `EnumWindows`.
        let out = unsafe { &mut *(lparam.0 as *mut Vec<Program>) };
        // SAFETY: plain queries about a window handle.
        unsafe {
            if IsWindowVisible(hwnd).as_bool() && GetWindow(hwnd, GW_OWNER).is_err() && GetWindowTextLengthW(hwnd) > 0 {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if let Some(p) = program(pid)
                    && !out.iter().any(|o| o.id.eq_ignore_ascii_case(&p.id))
                {
                    out.push(p);
                }
            }
        }
        BOOL(1)
    }

    pub fn running() -> Vec<Program> {
        let mut out: Vec<Program> = Vec::new();
        // SAFETY: the callback only touches `out`, which outlives the call.
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut Vec<Program> as isize));
        }
        out.retain(|p| {
            !matches!(p.id.to_ascii_lowercase().as_str(), "explorer" | "textinputhost" | "searchhost" | "startmenuexperiencehost")
        });
        out
    }

    pub fn frontmost() -> Option<Program> {
        // SAFETY: plain queries.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == std::process::id() {
                return None;
            }
            let path = path_of(pid)?;
            // Not a system dialog (the UAC prompt, the lock screen, the shell's own windows): only what is not Windows itself, and
            // Notepad and WordPad, which are.
            if super::is_windows_itself(&path, &std::env::var("SystemRoot").or_else(|_| std::env::var("WINDIR")).unwrap_or_default()) {
                return None;
            }
            program_of_path(&path)
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod sys {
    use super::Program;
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};

    /// Programs that have a launcher (a `.desktop` file that is shown) by the name of the file they run from: id → name.
    fn launchers() -> HashMap<String, String> {
        let mut dirs: Vec<PathBuf> = vec![PathBuf::from("/usr/share/applications"), PathBuf::from("/usr/local/share/applications")];
        if let Some(h) = std::env::var_os("HOME") {
            dirs.push(Path::new(&h).join(".local/share/applications"));
        }
        let mut out = HashMap::new();
        for d in dirs {
            let Ok(rd) = std::fs::read_dir(d) else { continue };
            for e in rd.flatten() {
                let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
                if let Some((id, name)) = parse_desktop(&text) {
                    out.entry(id).or_insert(name);
                }
            }
        }
        out
    }

    /// `(program file name, Name)` of a launcher that is shown.
    pub fn parse_desktop(text: &str) -> Option<(String, String)> {
        let (mut exec, mut name, mut hidden, mut app) = (None, None, false, false);
        let mut in_entry = false;
        for l in text.lines() {
            let l = l.trim();
            if l.starts_with('[') {
                in_entry = l == "[Desktop Entry]";
                continue;
            }
            if !in_entry {
                continue;
            }
            if let Some(v) = l.strip_prefix("Exec=") {
                exec = v.split_whitespace().find(|w| !w.contains('=') && *w != "env").map(str::to_string);
            } else if let Some(v) = l.strip_prefix("Name=") {
                name = Some(v.to_string());
            } else if l.eq_ignore_ascii_case("NoDisplay=true") || l.eq_ignore_ascii_case("Hidden=true") {
                hidden = true;
            } else if l == "Type=Application" {
                app = true;
            }
        }
        if hidden || !app {
            return None;
        }
        let file = exec?.trim_matches('"').rsplit('/').next()?.to_string();
        (!file.is_empty()).then(|| (file, name.unwrap_or_default()))
    }

    pub fn running() -> Vec<Program> {
        let launch = launchers();
        let mut out: Vec<Program> = Vec::new();
        let Ok(rd) = std::fs::read_dir("/proc") else { return out };
        for e in rd.flatten() {
            if !e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            // The name of the program as the kernel keeps it (15 characters), and its file name when that is longer.
            let exe = std::fs::read_link(e.path().join("exe")).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            let comm = std::fs::read_to_string(e.path().join("comm")).ok().map(|c| c.trim().to_string());
            for id in [exe, comm].into_iter().flatten() {
                if let Some(name) = launch.get(&id)
                    && !out.iter().any(|p| p.id == id)
                {
                    out.push(Program { name: if name.is_empty() { id.clone() } else { name.clone() }, id });
                    break;
                }
            }
        }
        out
    }

    pub fn frontmost() -> Option<Program> {
        None
    }
}

pub use sys::running;

/// The program in front now (None where the system does not say).
pub fn frontmost() -> Option<Program> {
    sys::frontmost()
}

/// Remembers the last program that was in front, so that "Leave out …" in the tray means the one the person was in (the tray's own
/// menu is not a program). Reads one name once a second; never what is typed.
pub fn track_front(core: std::sync::Arc<crate::core::Core>) {
    if !cfg!(any(target_os = "macos", windows)) {
        return;
    }
    let _ = std::thread::Builder::new().name("grayling-front".into()).spawn(move || {
        while !core.quitting.load(std::sync::atomic::Ordering::SeqCst) {
            if let Some(p) = frontmost() {
                let mut f = core.front.lock().unwrap_or_else(|e| e.into_inner());
                if f.as_ref() != Some(&p) {
                    *f = Some(p);
                    drop(f);
                    core.notify();
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
}

/// What a file the person picked is, as a program: a bundle (macOS), a program file, or a launcher (Linux).
pub fn program_of_path(path: &std::path::Path) -> Option<Program> {
    #[cfg(target_os = "macos")]
    {
        let plist = path.join("Contents/Info.plist");
        let v = plist::Value::from_file(plist).ok()?;
        let d = v.as_dictionary()?;
        let id = d.get("CFBundleIdentifier")?.as_string()?.to_string();
        let name = d
            .get("CFBundleDisplayName")
            .or_else(|| d.get("CFBundleName"))
            .and_then(|n| n.as_string())
            .map(str::to_string)
            .unwrap_or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| id.clone()));
        Some(Program { id, name })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let file = path.file_name()?.to_string_lossy().into_owned();
        #[cfg(target_os = "linux")]
        if file.ends_with(".desktop") {
            let text = std::fs::read_to_string(path).ok()?;
            let (id, name) = sys::parse_desktop(&text)?;
            return Some(Program { name: if name.is_empty() { id.clone() } else { name }, id });
        }
        let id = id_of_file(&file);
        (!id.is_empty()).then(|| Program { name: id.clone(), id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn program(id: &str) -> Program {
        Program { id: id.into(), name: id.into() }
    }

    #[test]
    fn what_is_decided_and_why() {
        let s = Settings::default().merged(&json!({"left_out": ["Slack"], "let_in": ["iTerm2"]})).unwrap();
        let e = |id: &str| entry(&program(id), true, &s, &[]);
        assert_eq!(e("Slack").state, "off");
        assert_eq!(e("Slack").why, Some("left_out"));
        assert_eq!(e("TextEdit").state, "on");
        assert_eq!(e("TextEdit").why, None);
        // A password manager cannot be let in, a terminal can.
        let pm = entry(&Program { id: "com.1password.1password".into(), name: "1Password".into() }, true, &s, &[]);
        let term = entry(&Program { id: "com.apple.Terminal".into(), name: "Terminal".into() }, true, &s, &[]);
        if cfg!(target_os = "macos") {
            assert_eq!((pm.state, pm.why), ("never", Some("passwords")));
            assert_eq!(term.why, Some("terminal"));
            assert_eq!(term.state, "off");
        }
        assert_eq!(entry(&program("Hydor"), true, &s, &[Claimed { exe: Some("hydor".into()), ..Claimed::default() }]).state, "off");
        assert_eq!(entry(&program("Hydor"), true, &s, &[Claimed { exe: Some("hydor".into()), ..Claimed::default() }]).why, Some("claimed"));
        assert_eq!(entry(&program("grayling-desktop"), true, &s, &[]).why, Some("own"));
    }

    #[test]
    fn programs_with_grey_words_of_their_own_and_spreadsheets_can_be_let_in() {
        let (id, name) = if cfg!(target_os = "macos") { ("com.microsoft.edgemac", "Microsoft Edge") } else { ("msedge", "Microsoft Edge") };
        let calc = if cfg!(target_os = "macos") { "com.microsoft.Excel" } else { "excel" };
        let off = Settings::default();
        let e = entry(&Program { id: id.into(), name: name.into() }, true, &off, &[]);
        assert_eq!((e.state, e.why), ("off", Some("own_suggestions")));
        let x = entry(&Program { id: calc.into(), name: "Excel".into() }, true, &off, &[]);
        assert_eq!((x.state, x.why), ("off", Some("spreadsheet")));
        let on = Settings::default().merged(&json!({"let_in": [id, calc]})).unwrap();
        assert_eq!(entry(&Program { id: id.into(), name: name.into() }, true, &on, &[]).state, "on");
        assert_eq!(entry(&Program { id: calc.into(), name: "Excel".into() }, true, &on, &[]).state, "on");
        // The codes are the ones the pages say in words (docs/desktop-ui.md).
        assert_eq!(why_kind(Kind::OwnSuggestions), "own_suggestions");
        assert_eq!(why_kind(Kind::Spreadsheet), "spreadsheet");
    }

    #[test]
    fn the_list_has_running_programs_then_the_named_ones() {
        let s = Settings::default().merged(&json!({"left_out": ["Slack", "Zoom"]})).unwrap();
        let running = vec![program("Zoom"), program("Alpha"), program("Zoom")];
        let l = entries(&s, &[], &running);
        let ids: Vec<_> = l.iter().map(|e| (e.id.as_str(), e.running)).collect();
        assert_eq!(ids, [("Alpha", true), ("Zoom", true), ("Slack", false)]);
    }

    #[test]
    fn what_belongs_to_windows_and_what_does_not() {
        let w = "C:\\Windows";
        for system in [
            "C:\\Windows\\System32\\consent.exe",
            "C:\\Windows\\explorer.exe",
            "c:\\windows\\system32\\LogonUI.exe",
            "C:/Windows/System32/CredentialUIBroker.exe",
            "C:\\Windows\\SystemApps\\ShellExperienceHost_cw5n1h2txyewy\\ShellExperienceHost.exe",
        ] {
            assert!(is_windows_itself(system, w), "{system}");
        }
        for person in [
            "C:\\Windows\\System32\\notepad.exe",
            "C:\\Windows\\notepad.exe",
            "C:\\Windows\\System32\\WRITE.EXE",
            "C:\\Program Files\\Mozilla Firefox\\firefox.exe",
            "C:\\Users\\a\\AppData\\Local\\Windows Thing\\x.exe",
            "C:\\WindowsApps\\x.exe",
        ] {
            assert!(!is_windows_itself(person, w), "{person}");
        }
        assert!(!is_windows_itself("C:\\Windows\\System32\\consent.exe", ""));
    }

    #[test]
    fn file_names() {
        assert_eq!(id_of_file("Notepad.exe"), "Notepad");
        assert_eq!(id_of_file("firefox"), "firefox");
    }
}
