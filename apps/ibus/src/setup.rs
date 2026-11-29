//! `grayling-ibus --xml`, `setup`, `setup --remove` and `status`: the component file that tells IBus the engine exists, and the input
//! source that makes the desktop use it.
//!
//! **Where IBus looks.** `ibus-daemon` reads component files from `<prefix>/share/ibus/component` only (its code for a folder in the
//! user's data directory is switched off, up to 1.5.35), or from the folders of `IBUS_COMPONENT_PATH` when that is set. So:
//!
//! 1. a package puts `grayling.xml` in `/usr/share/ibus/component` and there is nothing to do but add the input source;
//! 2. `setup` otherwise writes it there when it can (running as root), else asks for it with `pkexec` (the system's own prompt);
//! 3. with `--user`, or when there is no way to ask, it writes the file in the person's own data folder and puts
//!    `IBUS_COMPONENT_PATH` (with the system folder first) in `~/.config/environment.d/`, which a systemd user session reads at the next
//!    login: no password asked, one log-out.
//!
//! **The input source.** On GNOME (and the desktops that use its settings) `setup` adds `('ibus', 'grayling')` to
//! `org.gnome.desktop.input-sources sources` beside the layouts the person has, which stay as they are. On KDE Plasma and others it says
//! what to click.

use crate::wire::{Component, EngineDesc};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const COMPONENT_NAME: &str = "org.freedesktop.IBus.Grayling";
pub const ENGINE: &str = "grayling";
pub const FILE: &str = "grayling.xml";
pub const SYSTEM_DIR: &str = "/usr/share/ibus/component";
pub const DEFAULT_PROGRAM: &str = "/usr/lib/grayling/grayling-ibus";
pub const SETUP_PROGRAM: &str = "/usr/bin/grayling-desktop --settings";
pub const SOURCES_SCHEMA: &str = "org.gnome.desktop.input-sources";

const DESCRIPTION: &str = "Grayling: suggestions as you type";
const LICENSE: &str = "AGPL-3.0-only";
const AUTHOR: &str = "Grayling contributors";
const HOMEPAGE: &str = "https://github.com/algoprog/grayling";

/// The engine as `grayling.xml` describes it.
pub fn engine_desc() -> EngineDesc {
    EngineDesc {
        name: ENGINE.into(),
        longname: "Grayling".into(),
        description: "Suggestions as you type".into(),
        language: "other".into(),
        license: LICENSE.into(),
        author: AUTHOR.into(),
        icon: "grayling".into(),
        // "default": the engine keeps the person's layout (and its dead keys and Compose); it never has one of its own.
        layout: "default".into(),
        rank: 0,
        hotkeys: String::new(),
        symbol: "G".into(),
        setup: SETUP_PROGRAM.into(),
        layout_variant: String::new(),
        layout_option: String::new(),
        version: env!("CARGO_PKG_VERSION").into(),
        textdomain: "grayling".into(),
        // The panel draws the symbol of this property (G, or g while paused) instead of the engine's.
        icon_prop_key: crate::panel::KEY_MENU.into(),
    }
}

/// The component and its engine, as the daemon holds them (and as `tests/wire.rs` compares them with the real library's).
pub fn component_wire() -> (Component, EngineDesc) {
    let e = engine_desc();
    let c = Component {
        name: COMPONENT_NAME.into(),
        description: DESCRIPTION.into(),
        version: env!("CARGO_PKG_VERSION").into(),
        license: LICENSE.into(),
        author: AUTHOR.into(),
        homepage: HOMEPAGE.into(),
        exec: format!("{DEFAULT_PROGRAM} --ibus"),
        textdomain: "grayling".into(),
        engines: vec![e.clone()],
    };
    (c, e)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The component file for the program at `program` (what `grayling-ibus --xml` prints). With [`DEFAULT_PROGRAM`] it is `data/grayling.xml`.
pub fn component_xml(program: &str) -> String {
    let (c, e) = component_wire();
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>
<component>
    <name>{}</name>
    <description>{}</description>
    <exec>{} --ibus</exec>
    <version>{}</version>
    <author>{}</author>
    <license>{}</license>
    <homepage>{}</homepage>
    <textdomain>{}</textdomain>
    <engines>
        <engine>
            <name>{}</name>
            <language>{}</language>
            <license>{}</license>
            <author>{}</author>
            <icon>{}</icon>
            <layout>{}</layout>
            <longname>{}</longname>
            <description>{}</description>
            <rank>{}</rank>
            <symbol>{}</symbol>
            <setup>{}</setup>
            <version>{}</version>
            <textdomain>{}</textdomain>
            <icon_prop_key>{}</icon_prop_key>
        </engine>
    </engines>
</component>
",
        escape(&c.name),
        escape(&c.description),
        escape(program),
        escape(&c.version),
        escape(&c.author),
        escape(&c.license),
        escape(&c.homepage),
        escape(&c.textdomain),
        escape(&e.name),
        escape(&e.language),
        escape(&e.license),
        escape(&e.author),
        escape(&e.icon),
        escape(&e.layout),
        escape(&e.longname),
        escape(&e.description),
        e.rank,
        escape(&e.symbol),
        escape(&e.setup),
        escape(&e.version),
        escape(&e.textdomain),
        escape(&e.icon_prop_key),
    )
}

// ---- GNOME's input sources

/// `[('xkb', 'us'), ('ibus', 'x')]` as pairs; `None` when it is not that.
pub fn parse_sources(text: &str) -> Option<Vec<(String, String)>> {
    let t = text.trim();
    // An empty list prints with its type.
    let t = t.strip_prefix("@a(ss)").map_or(t, str::trim);
    let inner = t.strip_prefix('[')?.strip_suffix(']')?;
    let mut out = Vec::new();
    let mut chars = inner.chars().peekable();
    let mut strings: Vec<String> = Vec::new();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                let q = c;
                let mut s = String::new();
                loop {
                    match chars.next()? {
                        '\\' => s.push(chars.next()?),
                        x if x == q => break,
                        x => s.push(x),
                    }
                }
                strings.push(s);
            }
            '(' | ')' | ',' | ' ' | '\n' => {}
            _ => return None,
        }
    }
    if !strings.len().is_multiple_of(2) {
        return None;
    }
    for pair in strings.chunks(2) {
        out.push((pair[0].clone(), pair[1].clone()));
    }
    Some(out)
}

/// The list as `gsettings set` takes it.
pub fn format_sources(v: &[(String, String)]) -> String {
    let q = |s: &str| format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"));
    if v.is_empty() {
        return "@a(ss) []".to_string();
    }
    format!("[{}]", v.iter().map(|(a, b)| format!("({}, {})", q(a), q(b))).collect::<Vec<_>>().join(", "))
}

/// The sources with the engine added at the end (as they were when it is there already).
pub fn with_engine(mut v: Vec<(String, String)>) -> Vec<(String, String)> {
    if !v.iter().any(|(k, n)| k == "ibus" && n == ENGINE) {
        v.push(("ibus".to_string(), ENGINE.to_string()));
    }
    v
}

pub fn without_engine(mut v: Vec<(String, String)>) -> Vec<(String, String)> {
    v.retain(|(k, n)| !(k == "ibus" && n == ENGINE));
    v
}

// ---- the system

/// What `setup` and `status` ask of the system: its programs and its environment (a trait so that tests give their own).
pub trait Host {
    fn env(&self, key: &str) -> Option<String>;
    /// Runs a program and gives its output, or why it did not run or did not succeed.
    fn run(&self, program: &str, args: &[&str]) -> Result<String, String>;
    /// Whether a screen reader runs (the accessibility bus says so). Nobody does, unless the host says.
    fn screen_reader(&self) -> bool {
        false
    }
}

/// This computer.
pub struct Here;

impl Host for Here {
    fn env(&self, key: &str) -> Option<String> {
        std::env::var(key).ok()
    }

    fn run(&self, program: &str, args: &[&str]) -> Result<String, String> {
        let out =
            Command::new(program).args(args).stdin(Stdio::null()).stderr(Stdio::piped()).output().map_err(|e| format!("{program}: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).to_string())
        } else {
            Err(format!("{program} failed: {}", String::from_utf8_lossy(&out.stderr).trim()))
        }
    }

    fn screen_reader(&self) -> bool {
        crate::a11y::running_now()
    }
}

/// The folders `ibus-daemon` reads components from here.
pub fn component_dirs(host: &dyn Host) -> Vec<PathBuf> {
    match host.env("IBUS_COMPONENT_PATH").filter(|p| !p.is_empty()) {
        Some(p) => p.split(':').filter(|d| !d.is_empty()).map(PathBuf::from).collect(),
        None => vec![PathBuf::from(SYSTEM_DIR)],
    }
}

/// Where the component file is, if it is in a folder IBus reads.
pub fn installed_at(host: &dyn Host) -> Option<PathBuf> {
    component_dirs(host).into_iter().map(|d| d.join(FILE)).find(|p| p.is_file())
}

fn data_home(host: &dyn Host) -> Option<PathBuf> {
    match host.env("XDG_DATA_HOME").filter(|d| !d.is_empty()) {
        Some(d) => Some(PathBuf::from(d)),
        None => Some(PathBuf::from(host.env("HOME").filter(|h| !h.is_empty())?).join(".local/share")),
    }
}

fn config_home(host: &dyn Host) -> Option<PathBuf> {
    match host.env("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        Some(d) => Some(PathBuf::from(d)),
        None => Some(PathBuf::from(host.env("HOME").filter(|h| !h.is_empty())?).join(".config")),
    }
}

fn write_world_readable(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644))?;
    }
    Ok(())
}

/// The name of the file in `environment.d` that points IBus at the person's own folder.
pub const ENVIRONMENT_FILE: &str = "60-grayling-ibus.conf";

/// Writes the component in the person's own data folder and points IBus there (read at the next login). Returns what it wrote.
pub fn install_for_user(host: &dyn Host, program: &str) -> Result<Vec<PathBuf>, String> {
    let data = data_home(host).ok_or("no home folder")?.join("ibus/component");
    let config = config_home(host).ok_or("no home folder")?.join("environment.d").join(ENVIRONMENT_FILE);
    let component = data.join(FILE);
    write_world_readable(&component, &component_xml(program)).map_err(|e| format!("cannot write {}: {e}", component.display()))?;
    let path = format!("{SYSTEM_DIR}:{}", data.display());
    write_world_readable(&config, &format!("# Where IBus finds Grayling (grayling-ibus setup).\nIBUS_COMPONENT_PATH={path}\n"))
        .map_err(|e| format!("cannot write {}: {e}", config.display()))?;
    Ok(vec![component, config])
}

/// Removes what [`install_for_user`] wrote.
pub fn uninstall_for_user(host: &dyn Host) -> Vec<PathBuf> {
    let mut gone = Vec::new();
    let files = [
        data_home(host).map(|d| d.join("ibus/component").join(FILE)),
        config_home(host).map(|d| d.join("environment.d").join(ENVIRONMENT_FILE)),
    ];
    for f in files.into_iter().flatten() {
        if std::fs::remove_file(&f).is_ok() {
            gone.push(f);
        }
    }
    gone
}

fn is_root() -> bool {
    std::env::var("USER").is_ok_and(|u| u == "root")
        || std::path::Path::new("/proc/self").metadata().is_ok_and(|m| {
            use std::os::unix::fs::MetadataExt;
            m.uid() == 0
        })
}

/// The program that is running, as the component's `exec`.
pub fn this_program() -> String {
    std::env::current_exe().ok().and_then(|p| p.to_str().map(str::to_string)).unwrap_or_else(|| DEFAULT_PROGRAM.to_string())
}

/// What `setup` found and did, for the person and for tests.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub lines: Vec<String>,
    /// Something is not finished (needs a log-out, or the person to click somewhere).
    pub incomplete: bool,
    pub failed: bool,
}

impl Report {
    fn say(&mut self, s: impl Into<String>) {
        self.lines.push(s.into());
    }
}

/// Options of `setup`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SetupOptions {
    pub remove: bool,
    /// Never ask for the system folder: the person's own.
    pub user_only: bool,
    /// Leave the desktop's input sources alone.
    pub no_sources: bool,
}

fn gnome_sources(host: &dyn Host) -> Option<Vec<(String, String)>> {
    let out = host.run("gsettings", &["get", SOURCES_SCHEMA, "sources"]).ok()?;
    parse_sources(&out)
}

/// Whether this desktop keeps its input sources in the GNOME settings (Cinnamon and MATE have their own).
pub fn has_gnome_sources(host: &dyn Host) -> bool {
    host.run("gsettings", &["list-keys", SOURCES_SCHEMA]).is_ok_and(|k| k.lines().any(|l| l.trim() == "sources"))
}

fn desktop_is(host: &dyn Host, name: &str) -> bool {
    host.env("XDG_CURRENT_DESKTOP").is_some_and(|d| d.to_ascii_lowercase().contains(&name.to_ascii_lowercase()))
}

/// `grayling-ibus setup [--remove] [--user] [--no-sources]`.
pub fn setup(host: &dyn Host, opts: SetupOptions) -> Report {
    let mut r = Report::default();
    if opts.remove {
        remove(host, opts, &mut r);
        return r;
    }
    let program = this_program();
    install_component(host, &program, opts, &mut r);
    if !opts.no_sources {
        add_source(host, &mut r);
    }
    r
}

fn install_component(host: &dyn Host, program: &str, opts: SetupOptions, r: &mut Report) {
    let xml = component_xml(program);
    // Already there, as it should be.
    if let Some(p) = installed_at(host)
        && std::fs::read_to_string(&p).is_ok_and(|t| t == xml || p.starts_with("/usr/share"))
    {
        r.say(format!("The component is installed: {}", p.display()));
        return;
    }
    let dirs = component_dirs(host);
    if !opts.user_only {
        // A folder of IBUS_COMPONENT_PATH, or the system's, that this person may write.
        for d in &dirs {
            let file = d.join(FILE);
            if (is_root() || d != Path::new(SYSTEM_DIR)) && write_world_readable(&file, &xml).is_ok() {
                r.say(format!("Wrote {}", file.display()));
                return;
            }
        }
        // The system's folder, asked for.
        let tmp = std::env::temp_dir().join(format!("grayling-ibus-{}.xml", std::process::id()));
        if write_world_readable(&tmp, &xml).is_ok() {
            let dest = dirs.first().map_or_else(|| PathBuf::from(SYSTEM_DIR), Clone::clone).join(FILE);
            let asked = host.run("pkexec", &["install", "-Dm0644", &tmp.to_string_lossy(), &dest.to_string_lossy()]);
            let _ = std::fs::remove_file(&tmp);
            match asked {
                Ok(_) => {
                    r.say(format!("Installed {} (the system's prompt asked for it)", dest.display()));
                    return;
                }
                Err(e) => r.say(format!("Could not install it system-wide ({e}); using your own folder instead.")),
            }
        }
    }
    match install_for_user(host, program) {
        Ok(files) => {
            for f in files {
                r.say(format!("Wrote {}", f.display()));
            }
            r.say("IBus reads that folder from the next login: log out and in again (or run `ibus restart` after setting IBUS_COMPONENT_PATH).");
            r.incomplete = true;
        }
        Err(e) => {
            r.say(e);
            r.failed = true;
        }
    }
}

fn add_source(host: &dyn Host, r: &mut Report) {
    if has_gnome_sources(host) {
        match gnome_sources(host) {
            Some(v) if v.iter().any(|(k, n)| k == "ibus" && n == ENGINE) => r.say("The input source is added already."),
            Some(v) => {
                let had = v.len();
                let v = with_engine(v);
                match host.run("gsettings", &["set", SOURCES_SCHEMA, "sources", &format_sources(&v)]) {
                    Ok(_) => r.say(format!("Added the input source Grayling beside your {had} layout(s), which stay as they are.")),
                    Err(e) => {
                        r.say(format!("Could not add the input source: {e}"));
                        r.failed = true;
                    }
                }
            }
            None => {
                r.say("Could not read the input sources; add Grayling in Settings ▸ Keyboard ▸ Input Sources ▸ + ▸ Other.");
                r.incomplete = true;
            }
        }
        return;
    }
    r.incomplete = true;
    if desktop_is(host, "kde") {
        r.say("KDE Plasma: run `ibus-setup`, choose Input Method ▸ Add ▸ Other ▸ Grayling, and keep your layout in the list.");
        r.say("On Wayland: System Settings ▸ Keyboard ▸ Virtual Keyboard ▸ IBus Wayland, and log in again.");
    } else {
        r.say("Add Grayling as an input source: run `ibus-setup`, Input Method ▸ Add ▸ Other ▸ Grayling.");
    }
    r.say("Programs must use IBus: GTK_IM_MODULE=ibus, QT_IM_MODULE=ibus and XMODIFIERS=@im=ibus (most desktops set them for you).");
}

fn remove(host: &dyn Host, opts: SetupOptions, r: &mut Report) {
    if !opts.no_sources && has_gnome_sources(host) {
        match gnome_sources(host) {
            Some(v) if v.iter().any(|(k, n)| k == "ibus" && n == ENGINE) => {
                match host.run("gsettings", &["set", SOURCES_SCHEMA, "sources", &format_sources(&without_engine(v))]) {
                    Ok(_) => r.say("Took the input source out of your list."),
                    Err(e) => {
                        r.say(format!("Could not change the input sources: {e}"));
                        r.failed = true;
                    }
                }
            }
            Some(_) => r.say("The input source was not in your list."),
            None => r.say("Could not read the input sources."),
        }
    }
    for f in uninstall_for_user(host) {
        r.say(format!("Removed {}", f.display()));
    }
    if let Some(p) = installed_at(host) {
        if p.starts_with(Path::new(SYSTEM_DIR)) && !is_root() {
            if opts.user_only {
                r.say(format!("{} is installed system-wide; remove it with your package manager.", p.display()));
            } else {
                match host.run("pkexec", &["rm", "-f", &p.to_string_lossy()]) {
                    Ok(_) => r.say(format!("Removed {}", p.display())),
                    Err(e) => r.say(format!("Could not remove {} ({e}); remove it with your package manager.", p.display())),
                }
            }
        } else if std::fs::remove_file(&p).is_ok() {
            r.say(format!("Removed {}", p.display()));
        }
    }
    r.say("Done. Log out and in again, or run `ibus restart`.");
}

/// `grayling-ibus status`: what is ready and what is not. Returns the text and whether all is well.
pub fn status(host: &dyn Host) -> (String, bool) {
    let mut lines = Vec::new();
    let mut ok = true;
    let mut line = |label: &str, text: String, good: bool| {
        lines.push(format!("{label:<14}{text}"));
        if !good {
            ok = false;
        }
    };
    let env = |k: &str| host.env(k);
    match crate::bus::find(&|k| env(k), &crate::bus::machine_id()) {
        Ok(a) => line("IBus:", format!("running ({a})"), true),
        Err(e) => line("IBus:", e, false),
    }
    if let Some(v) = crate::bus::version() {
        line(
            "IBus version:",
            format!("{}.{}.{}{}", v.0, v.1, v.2, if crate::bus::has_hint(v) { " (knows the prediction hint)" } else { "" }),
            true,
        );
    }
    match installed_at(host) {
        Some(p) => line("Component:", p.display().to_string(), true),
        None => {
            let own = data_home(host).map(|d| d.join("ibus/component").join(FILE)).filter(|p| p.is_file());
            match own {
                Some(p) => line("Component:", format!("{} (your own folder: IBus reads it from the next login)", p.display()), false),
                None => line("Component:", "not installed: run `grayling-ibus setup`".to_string(), false),
            }
        }
    }
    if has_gnome_sources(host) {
        match gnome_sources(host) {
            Some(v) if v.iter().any(|(k, n)| k == "ibus" && n == ENGINE) => line("Input source:", "added".to_string(), true),
            Some(_) => line("Input source:", "not added: run `grayling-ibus setup`".to_string(), false),
            None => line("Input source:", "could not be read".to_string(), false),
        }
    } else {
        line("Input source:", "add it in your desktop's settings or with `ibus-setup` (this desktop is not GNOME)".to_string(), true);
    }
    let session = host.env("XDG_SESSION_TYPE").unwrap_or_else(|| "unknown".to_string());
    line("Session:", session, true);
    let ims: Vec<String> =
        ["GTK_IM_MODULE", "QT_IM_MODULE", "XMODIFIERS"].iter().map(|k| format!("{k}={}", host.env(k).unwrap_or_default())).collect();
    line("Environment:", ims.join(" "), true);
    if let Ok(p) = grayling_protocol::paths::Paths::resolve() {
        let settings = grayling_app::settings_path(&p.data);
        let f = grayling_app::SettingsFile::open(&settings);
        let s = f.get();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let state = if !s.enabled {
            "off"
        } else if s.paused(now) {
            "paused"
        } else {
            "on"
        };
        line("Suggestions:", state.to_string(), true);
    }
    (lines.join("\n") + "\n", ok)
}

/// `grayling-ibus status --json`: the same facts as `status`, for the desktop app (docs/desktop-ui.md, `input`), and `screen_reader`
/// (whether the accessibility bus says one runs, for the app's `screen_reader`).
///
/// `component` is `system` (in a folder IBus reads), `user` (only in the person's own folder: IBus reads it at the next login) or `none`;
/// `source` is `added`, `not-added`, `unknown` (GNOME's settings could not be read) or `manual` (a desktop that is not GNOME: the person
/// adds it); `active` is whether IBus has Grayling selected now.
pub fn status_json(host: &dyn Host) -> serde_json::Value {
    let env = |k: &str| host.env(k);
    let running = crate::bus::find(&|k| env(k), &crate::bus::machine_id()).is_ok();
    let system = installed_at(host);
    let own = data_home(host).map(|d| d.join("ibus/component").join(FILE)).filter(|p| p.is_file());
    let component = if system.is_some() {
        "system"
    } else if own.is_some() {
        "user"
    } else {
        "none"
    };
    let source = if has_gnome_sources(host) {
        match gnome_sources(host) {
            Some(v) if v.iter().any(|(k, n)| k == "ibus" && n == ENGINE) => "added",
            Some(_) => "not-added",
            None => "unknown",
        }
    } else {
        "manual"
    };
    let active = running && host.run("ibus", &["engine"]).is_ok_and(|s| s.trim() == ENGINE);
    let version = crate::bus::version().map(|v| format!("{}.{}.{}", v.0, v.1, v.2));
    serde_json::json!({
        "ibus": running,
        "ibus_version": version,
        "component": component,
        "source": source,
        "active": active,
        "session": host.env("XDG_SESSION_TYPE").unwrap_or_default(),
        "desktop": host.env("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        "gtk_im_module": host.env("GTK_IM_MODULE").unwrap_or_default(),
        "qt_im_module": host.env("QT_IM_MODULE").unwrap_or_default(),
        "xmodifiers": host.env("XMODIFIERS").unwrap_or_default(),
        "screen_reader": host.screen_reader(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake {
        env: HashMap<String, String>,
        /// What `run` says to each program and its first argument.
        said: HashMap<String, Result<String, String>>,
        ran: Mutex<Vec<Vec<String>>>,
    }

    impl Host for Fake {
        fn env(&self, key: &str) -> Option<String> {
            self.env.get(key).cloned()
        }

        fn run(&self, program: &str, args: &[&str]) -> Result<String, String> {
            let mut all = vec![program.to_string()];
            all.extend(args.iter().map(|a| a.to_string()));
            self.ran.lock().unwrap().push(all);
            let key = format!("{program} {}", args.first().unwrap_or(&""));
            self.said.get(&key).cloned().unwrap_or(Err("not found".to_string()))
        }
    }

    #[test]
    fn status_json_has_what_the_desktop_app_reads() {
        // A GNOME desktop without the source and without IBus running: nothing is ready, and the facts are named.
        let mut f = Fake::default();
        f.env.insert("XDG_SESSION_TYPE".into(), "wayland".into());
        f.env.insert("XDG_CURRENT_DESKTOP".into(), "GNOME".into());
        f.env.insert("IBUS_COMPONENT_PATH".into(), "/nonexistent-folder".into());
        f.said.insert("gsettings list-keys".into(), Ok("sources\n".into()));
        f.said.insert("gsettings get".into(), Ok("[('xkb', 'us')]\n".into()));
        let j = status_json(&f);
        assert_eq!(j["ibus"], false);
        assert_eq!(j["component"], "none");
        assert_eq!(j["source"], "not-added");
        assert_eq!(j["active"], false);
        assert_eq!(j["session"], "wayland");
        assert_eq!(j["screen_reader"], false, "nobody says otherwise");
        // The source is added: `added`.
        f.said.insert("gsettings get".into(), Ok("[('xkb', 'us'), ('ibus', 'grayling')]\n".into()));
        assert_eq!(status_json(&f)["source"], "added");
        // A desktop that is not GNOME: the person adds it.
        let mut g = Fake::default();
        g.env.insert("IBUS_COMPONENT_PATH".into(), "/nonexistent-folder".into());
        assert_eq!(status_json(&g)["source"], "manual");
    }

    #[test]
    fn the_xml_in_data_is_what_the_program_prints() {
        let file = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/data/grayling.xml")).unwrap();
        assert_eq!(component_xml(DEFAULT_PROGRAM), file);
        assert!(component_xml("/opt/a&b/grayling-ibus").contains("<exec>/opt/a&amp;b/grayling-ibus --ibus</exec>"));
    }

    #[test]
    fn sources_are_read_and_written_as_gsettings_does() {
        let v = parse_sources("[('xkb', 'us'), ('xkb', 'gr'), ('ibus', 'libpinyin')]").unwrap();
        assert_eq!(v.len(), 3);
        assert_eq!(v[1], ("xkb".into(), "gr".into()));
        assert_eq!(parse_sources("@a(ss) []").unwrap(), Vec::<(String, String)>::new());
        assert_eq!(parse_sources("[('xkb', 'us+intl')]\n").unwrap()[0].1, "us+intl");
        assert_eq!(parse_sources("nonsense"), None);
        assert_eq!(parse_sources("[('a')]"), None);
        let added = with_engine(v.clone());
        assert_eq!(added.len(), 4);
        assert_eq!(added[3], ("ibus".into(), "grayling".into()));
        assert_eq!(with_engine(added.clone()), added);
        assert_eq!(without_engine(added), v);
        assert_eq!(format_sources(&v), "[('xkb', 'us'), ('xkb', 'gr'), ('ibus', 'libpinyin')]");
        assert_eq!(format_sources(&[]), "@a(ss) []");
        assert_eq!(parse_sources(&format_sources(&[("x".into(), "it's".into())])).unwrap()[0].1, "it's");
    }

    #[test]
    fn the_layouts_stay_and_the_source_is_added_and_removed() {
        let mut f = Fake::default();
        f.said.insert("gsettings list-keys".to_string(), Ok("sources\nxkb-options\n".into()));
        f.said.insert("gsettings get".into(), Ok("[('xkb', 'us'), ('xkb', 'gr')]\n".into()));
        f.said.insert("gsettings set".into(), Ok(String::new()));
        let mut r = Report::default();
        add_source(&f, &mut r);
        assert!(!r.failed && !r.incomplete, "{r:?}");
        let ran = f.ran.lock().unwrap().clone();
        let set = ran.iter().find(|c| c[1] == "set").unwrap();
        assert_eq!(set[4], "[('xkb', 'us'), ('xkb', 'gr'), ('ibus', 'grayling')]");

        let mut f2 = Fake::default();
        f2.said.insert("gsettings list-keys".into(), Ok("sources\n".into()));
        f2.said.insert("gsettings get".into(), Ok("[('xkb', 'us'), ('ibus', 'grayling')]".into()));
        f2.said.insert("gsettings set".into(), Ok(String::new()));
        let mut r = Report::default();
        remove(&f2, SetupOptions { remove: true, user_only: true, no_sources: false }, &mut r);
        let ran = f2.ran.lock().unwrap().clone();
        assert_eq!(ran.iter().find(|c| c[1] == "set").unwrap()[4], "[('xkb', 'us')]");
    }

    #[test]
    fn other_desktops_are_told_what_to_do() {
        let mut f = Fake::default();
        f.env.insert("XDG_CURRENT_DESKTOP".into(), "KDE".into());
        let mut r = Report::default();
        add_source(&f, &mut r);
        assert!(r.incomplete);
        assert!(r.lines.iter().any(|l| l.contains("KDE Plasma") && l.contains("ibus-setup")));
    }

    #[test]
    fn a_person_without_root_gets_their_own_folder_and_the_variable() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = Fake::default();
        f.env.insert("HOME".into(), dir.path().to_str().unwrap().into());
        let files = install_for_user(&f, "/home/me/bin/grayling-ibus").unwrap();
        let xml = std::fs::read_to_string(&files[0]).unwrap();
        assert!(xml.contains("<exec>/home/me/bin/grayling-ibus --ibus</exec>"));
        let conf = std::fs::read_to_string(&files[1]).unwrap();
        assert!(conf.contains(&format!("IBUS_COMPONENT_PATH={SYSTEM_DIR}:{}/.local/share/ibus/component", dir.path().display())));
        // The folder IBUS_COMPONENT_PATH names is where the file is looked for.
        f.env.insert("IBUS_COMPONENT_PATH".into(), format!("{SYSTEM_DIR}:{}/.local/share/ibus/component", dir.path().display()));
        assert_eq!(installed_at(&f), Some(files[0].clone()));
        assert_eq!(uninstall_for_user(&f).len(), 2);
        assert_eq!(installed_at(&f), None);
    }

    #[test]
    fn setup_writes_into_a_folder_it_may_write() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = Fake::default();
        f.env.insert("IBUS_COMPONENT_PATH".into(), dir.path().to_str().unwrap().into());
        f.env.insert("HOME".into(), dir.path().to_str().unwrap().into());
        let r = setup(&f, SetupOptions { no_sources: true, ..SetupOptions::default() });
        assert!(!r.failed && !r.incomplete, "{r:?}");
        assert!(dir.path().join(FILE).is_file());
        let r = setup(&f, SetupOptions { no_sources: true, ..SetupOptions::default() });
        assert!(r.lines[0].contains("installed"), "{r:?}");
        let r = setup(&f, SetupOptions { remove: true, no_sources: true, user_only: true });
        assert!(!dir.path().join(FILE).exists(), "{r:?}");
    }
}
