//! Where IBus's bus is, as libibus finds it (`src/ibusshare.c`): `IBUS_ADDRESS`, else the address file
//! `~/.config/ibus/bus/<machine id>-<host>-<display>` (X11: `DISPLAY` `host:0.0`, host `unix` when there is none; Wayland:
//! `WAYLAND_DISPLAY` as the display), whose `IBUS_ADDRESS=` line is the address and `IBUS_DAEMON_PID=` the daemon that must still live.
//! `IBUS_ADDRESS_FILE` names the file directly.

use std::path::PathBuf;

/// What the environment says (a function so that tests give their own).
pub type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The machine id as libibus reads it.
pub fn machine_id() -> String {
    for p in ["/var/lib/dbus/machine-id", "/etc/machine-id"] {
        if let Ok(s) = std::fs::read_to_string(p) {
            let s = s.trim();
            if !s.is_empty() {
                return s.to_string();
            }
        }
    }
    "machine-id".to_string()
}

/// The name of the address file for this display.
pub fn file_name(machine: &str, wayland: Option<&str>, x11: Option<&str>) -> String {
    let (host, number) = match (wayland, x11) {
        (Some(w), _) if !w.is_empty() => ("unix".to_string(), w.to_string()),
        (_, Some(d)) if !d.is_empty() => {
            // "host:0.0", ":0", "host:0": the screen number is not used.
            let (host, rest) = d.split_once(':').unwrap_or((d, "0"));
            let number = rest.split('.').next().unwrap_or("0");
            (if host.is_empty() { "unix".to_string() } else { host.to_string() }, number.to_string())
        }
        _ => ("unix".to_string(), "0".to_string()),
    };
    format!("{machine}-{host}-{number}")
}

/// The address file: `IBUS_ADDRESS_FILE`, else under the user's config folder.
pub fn address_file(env: Env<'_>, machine: &str) -> Option<PathBuf> {
    if let Some(p) = env("IBUS_ADDRESS_FILE").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let config = match env("XDG_CONFIG_HOME").filter(|p| !p.is_empty()) {
        Some(c) => PathBuf::from(c),
        None => PathBuf::from(env("HOME").filter(|h| !h.is_empty())?).join(".config"),
    };
    let wayland = env("WAYLAND_DISPLAY");
    let x11 = env("DISPLAY");
    Some(config.join("ibus").join("bus").join(file_name(machine, wayland.as_deref(), x11.as_deref())))
}

/// The address and daemon pid a file holds.
pub fn parse_address_file(text: &str) -> (Option<String>, Option<i32>) {
    let (mut address, mut pid) = (None, None);
    for line in text.lines() {
        if line.starts_with('#') {
            continue;
        }
        if let Some(a) = line.strip_prefix("IBUS_ADDRESS=") {
            address = Some(a.to_string());
        } else if let Some(p) = line.strip_prefix("IBUS_DAEMON_PID=") {
            pid = p.trim().parse().ok();
        }
    }
    (address, pid)
}

#[allow(unsafe_code)]
fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// The bus's address, or why there is none.
pub fn find(env: Env<'_>, machine: &str) -> Result<String, String> {
    if let Some(a) = env("IBUS_ADDRESS").filter(|a| !a.is_empty()) {
        return Ok(a);
    }
    let file = address_file(env, machine).ok_or("no home folder to look for IBus's address in")?;
    let text = std::fs::read_to_string(&file).map_err(|_| format!("IBus is not running: there is no {}", file.display()))?;
    let (address, pid) = parse_address_file(&text);
    match (address, pid) {
        (Some(a), Some(pid)) if alive(pid) => Ok(a),
        (Some(_), _) => Err(format!("IBus is not running: the daemon of {} is gone", file.display())),
        _ => Err(format!("{} has no address", file.display())),
    }
}

/// [`find`] in this process's environment.
pub fn find_here() -> Result<String, String> {
    find(&|k| std::env::var(k).ok(), &machine_id())
}

/// `IBus 1.5.29` or `1.5.29` as numbers.
pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let word = s.split_whitespace().find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
    let mut it = word.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next()??, it.next()??))
}

/// The version of the library file `libibus-1.0.so.5.0.529` (IBus 1.5.29: the last number is 500 and the release).
pub fn version_of_library(file_name: &str) -> Option<(u32, u32, u32)> {
    let rest = file_name.strip_prefix("libibus-1.0.so.")?;
    let n: u32 = rest.rsplit('.').next()?.parse().ok()?;
    (n >= 500).then(|| (1, 5, n - 500))
}

/// IBus 1.5.33 and later know the prediction hint of the pre-edit text.
pub fn has_hint(v: (u32, u32, u32)) -> bool {
    v >= (1, 5, 33)
}

/// The version of IBus on this computer: `GRAYLING_IBUS_VERSION`, else what `ibus version` says, else the library that is installed
/// (the one the programs load is the one the daemon runs with). `None` when it cannot be told: then no hint is sent.
pub fn version() -> Option<(u32, u32, u32)> {
    if let Some(v) = std::env::var("GRAYLING_IBUS_VERSION").ok().and_then(|v| parse_version(&v)) {
        return Some(v);
    }
    if let Ok(out) =
        std::process::Command::new("ibus").arg("version").stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output()
        && let Some(v) = parse_version(&String::from_utf8_lossy(&out.stdout))
    {
        return Some(v);
    }
    let mut dirs: Vec<PathBuf> =
        std::env::var("LD_LIBRARY_PATH").unwrap_or_default().split(':').filter(|d| !d.is_empty()).map(PathBuf::from).collect();
    dirs.extend(["/usr/lib/x86_64-linux-gnu", "/usr/lib/aarch64-linux-gnu", "/usr/lib64", "/usr/lib"].map(PathBuf::from));
    dirs.into_iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .filter_map(|e| e.ok())
        .find_map(|e| version_of_library(&e.file_name().to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_named_as_libibus_names_it() {
        assert_eq!(file_name("abc", None, Some(":0")), "abc-unix-0");
        assert_eq!(file_name("abc", None, Some(":1.0")), "abc-unix-1");
        assert_eq!(file_name("abc", None, Some("host:10.2")), "abc-host-10");
        assert_eq!(file_name("abc", Some("wayland-0"), Some(":0")), "abc-unix-wayland-0");
        assert_eq!(file_name("abc", None, None), "abc-unix-0");
        assert_eq!(file_name("abc", Some(""), Some(":3")), "abc-unix-3");
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("IBus 1.5.29\n"), Some((1, 5, 29)));
        assert_eq!(parse_version("1.5.33"), Some((1, 5, 33)));
        assert_eq!(parse_version("IBus 1.5.35~rc1"), Some((1, 5, 35)));
        assert_eq!(parse_version("nothing"), None);
        assert_eq!(version_of_library("libibus-1.0.so.5.0.529"), Some((1, 5, 29)));
        assert_eq!(version_of_library("libibus-1.0.so.5.0.535"), Some((1, 5, 35)));
        assert_eq!(version_of_library("libibus-1.0.so.5"), None);
        assert!(has_hint((1, 5, 33)) && has_hint((1, 5, 35)) && has_hint((1, 6, 0)) && !has_hint((1, 5, 32)) && !has_hint((1, 5, 29)));
    }

    #[test]
    fn the_address_comes_from_the_environment_then_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_str().unwrap().to_string();
        let me = i32::try_from(std::process::id()).unwrap();
        let bus = dir.path().join(".config/ibus/bus");
        std::fs::create_dir_all(&bus).unwrap();
        std::fs::write(bus.join("m-unix-0"), format!("# comment\nIBUS_ADDRESS=unix:path=/x/y,guid=1\nIBUS_DAEMON_PID={me}\n")).unwrap();
        let env_home = |k: &str| match k {
            "HOME" => Some(home.clone()),
            "DISPLAY" => Some(":0".to_string()),
            _ => None,
        };
        assert_eq!(find(&env_home, "m").unwrap(), "unix:path=/x/y,guid=1");
        // The variable wins.
        let env_var = |k: &str| (k == "IBUS_ADDRESS").then(|| "unix:path=/z".to_string());
        assert_eq!(find(&env_var, "m").unwrap(), "unix:path=/z");
        // A daemon that is gone.
        std::fs::write(bus.join("m-unix-0"), "IBUS_ADDRESS=unix:path=/x\nIBUS_DAEMON_PID=2147483000\n").unwrap();
        assert!(find(&env_home, "m").unwrap_err().contains("gone"));
        // No file.
        assert!(find(&env_home, "other").unwrap_err().contains("not running"));
        // XDG_CONFIG_HOME and the Wayland display.
        let xdg = dir.path().join("cfg");
        std::fs::create_dir_all(xdg.join("ibus/bus")).unwrap();
        std::fs::write(xdg.join("ibus/bus/m-unix-wayland-1"), format!("IBUS_ADDRESS=unix:path=/w\nIBUS_DAEMON_PID={me}\n")).unwrap();
        let xdgs = xdg.to_str().unwrap().to_string();
        let env_w = |k: &str| match k {
            "XDG_CONFIG_HOME" => Some(xdgs.clone()),
            "WAYLAND_DISPLAY" => Some("wayland-1".to_string()),
            "DISPLAY" => Some(":0".to_string()),
            _ => None,
        };
        assert_eq!(find(&env_w, "m").unwrap(), "unix:path=/w");
    }
}
