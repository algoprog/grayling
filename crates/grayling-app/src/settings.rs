//! `<data>/desktop.json` (docs/desktop.md, "Settings"): the desktop app's own settings, only what differs from the defaults. The app and the
//! Linux input method share the file, and each watches it by its modification time ([`SettingsFile::poll`]). The host's own settings
//! (model, learning schedule…) go through the host, not here.
//!
//! A damaged file, or a value that is not valid any more, reads as the default of that field. A change ([`Settings::merged`]) is checked,
//! and its error names the field. Fields this copy does not know are kept and written back, so that an older copy never drops what a
//! newer one wrote.

use serde_json::{Map, Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The key that takes the grey word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accept {
    Tab,
    Right,
    CtrlSpace,
}

impl Accept {
    pub const NAMES: [&'static str; 3] = ["tab", "right", "ctrl+space"];

    pub fn name(self) -> &'static str {
        match self {
            Accept::Tab => "tab",
            Accept::Right => "right",
            Accept::CtrlSpace => "ctrl+space",
        }
    }

    pub fn from_name(s: &str) -> Option<Accept> {
        match s {
            "tab" => Some(Accept::Tab),
            "right" => Some(Accept::Right),
            "ctrl+space" => Some(Accept::CtrlSpace),
            _ => None,
        }
    }
}

/// The most programs in each of `left_out` and `let_in`, and the longest name of one.
pub const PROGRAMS_MAX: usize = 200;
pub const PROGRAM_LEN: usize = 200;
/// The pause with no end: `paused_until` this large.
pub const PAUSED_FOR_EVER: u64 = 9_007_199_254_740_991;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    /// Milliseconds since 1970 until which nothing shows; 0: not paused.
    pub paused_until: u64,
    /// How sure a suggestion must be to show (0.2–0.6).
    pub precision: f64,
    pub next_word: bool,
    pub mid_text: bool,
    pub fix_typos: bool,
    /// Whole sentences: when a sentence is finished (a sentence mark and a space), the engine's language model corrects it; the changed words are
    /// marked and Tab puts them all in (a preview; docs/suggestions.md, "Whole sentences"). Off when installed.
    pub fix_sentences: bool,
    /// The shortcut of "Improve the last sentence" (docs/desktop.md): `ctrl+shift+meta+g` and so on ([`crate::chord::Chord`]); "" is this system's own.
    pub improve_shortcut: String,
    /// Put a space after a word that Tab or → takes, as a phone's keyboard does (taken back when punctuation is typed next).
    pub space_after: bool,
    pub learn: bool,
    /// Read the text shown around the box (the message being answered, the question above a field): the models read it when suggesting,
    /// and the bag keeps it, encrypted, with the sentences learned from (docs/learning.md). Off: it is neither sent nor kept.
    pub text_around: bool,
    /// Suggest while a screen reader runs, and say each suggestion aloud (docs/accessibility.md). Off: the app stays quiet then.
    pub with_screen_reader: bool,
    pub accept: Accept,
    /// Programs (bundle id, exe name or wm_class) the person leaves out, over the list that comes with the app.
    pub left_out: Vec<String>,
    /// Programs of that list the person lets in again (never a password manager, a password prompt or a lock screen).
    pub let_in: Vec<String>,
    /// Times the program's font size (0.5–3).
    pub size: f64,
    /// Of the grey text (0.1–1).
    pub opacity: f64,
    pub autostart: bool,
    /// Update automatically (where the app updates itself): look for a newer version a minute after the start and every four hours (github.com), download it
    /// at once, and install it while nobody is typing (docs/desktop.md, "Updates"). Off: only the person's own "Check for updates" looks.
    pub check_updates: bool,
    /// The settings window's language; "" follows the system.
    pub language: String,
    pub welcomed: bool,
    /// Fields of a newer copy.
    extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            enabled: true,
            paused_until: 0,
            precision: 0.2,
            next_word: true,
            mid_text: true,
            fix_typos: true,
            fix_sentences: false,
            improve_shortcut: String::new(),
            space_after: true,
            learn: true,
            text_around: true,
            with_screen_reader: false,
            accept: Accept::Tab,
            left_out: Vec::new(),
            let_in: Vec::new(),
            size: 1.0,
            opacity: 0.55,
            autostart: true,
            check_updates: true,
            language: String::new(),
            welcomed: false,
            extra: Map::new(),
        }
    }
}

const NAMES: [&str; 21] = [
    "enabled",
    "paused_until",
    "precision",
    "next_word",
    "mid_text",
    "fix_typos",
    "fix_sentences",
    "improve_shortcut",
    "space_after",
    "learn",
    "text_around",
    "with_screen_reader",
    "accept",
    "left_out",
    "let_in",
    "size",
    "opacity",
    "autostart",
    "check_updates",
    "language",
    "welcomed",
];

fn boolean(v: &Value, name: &str) -> Result<bool, String> {
    v.as_bool().ok_or_else(|| format!("{name}: true or false"))
}

fn number(v: &Value, name: &str, lo: f64, hi: f64) -> Result<f64, String> {
    match v.as_f64() {
        Some(x) if x.is_finite() && (lo..=hi).contains(&x) => Ok(x),
        _ => Err(format!("{name}: a number from {lo} to {hi}")),
    }
}

fn programs(v: &Value, name: &str) -> Result<Vec<String>, String> {
    let bad = || format!("{name}: a list of at most {PROGRAMS_MAX} program names (bundle id, exe name or wm_class)");
    let a = v.as_array().ok_or_else(bad)?;
    if a.len() > PROGRAMS_MAX {
        return Err(bad());
    }
    let mut out: Vec<String> = Vec::new();
    for x in a {
        let s = x.as_str().ok_or_else(bad)?.trim();
        if s.is_empty() || s.chars().count() > PROGRAM_LEN || s.chars().any(char::is_control) {
            return Err(bad());
        }
        if !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
    }
    Ok(out)
}

impl Settings {
    fn set(&mut self, name: &str, v: &Value) -> Result<(), String> {
        match name {
            "enabled" => self.enabled = boolean(v, name)?,
            "paused_until" => {
                self.paused_until = match v.as_u64() {
                    Some(n) if n <= PAUSED_FOR_EVER => n,
                    _ => return Err(format!("{name}: a time in milliseconds since 1970, or 0")),
                }
            }
            "precision" => self.precision = number(v, name, 0.2, 0.6)?,
            "next_word" => self.next_word = boolean(v, name)?,
            "mid_text" => self.mid_text = boolean(v, name)?,
            "fix_typos" => self.fix_typos = boolean(v, name)?,
            "fix_sentences" => self.fix_sentences = boolean(v, name)?,
            "improve_shortcut" => {
                self.improve_shortcut = match v.as_str() {
                    Some("") => String::new(),
                    Some(t) => crate::chord::Chord::parse(t).map_err(|e| format!("{name}: {e}"))?.name(),
                    None => return Err(format!("{name}: a shortcut such as ctrl+shift+meta+g, or \"\" for this system's own")),
                }
            }
            "space_after" => self.space_after = boolean(v, name)?,
            "learn" => self.learn = boolean(v, name)?,
            "text_around" => self.text_around = boolean(v, name)?,
            "with_screen_reader" => self.with_screen_reader = boolean(v, name)?,
            "accept" => {
                self.accept =
                    v.as_str().and_then(Accept::from_name).ok_or_else(|| format!("{name}: one of {}", Accept::NAMES.join(", ")))?
            }
            "left_out" => self.left_out = programs(v, name)?,
            "let_in" => self.let_in = programs(v, name)?,
            "size" => self.size = number(v, name, 0.5, 3.0)?,
            "opacity" => self.opacity = number(v, name, 0.1, 1.0)?,
            "autostart" => self.autostart = boolean(v, name)?,
            "check_updates" => self.check_updates = boolean(v, name)?,
            "language" => {
                self.language = match v.as_str() {
                    Some(s) if s.len() <= 16 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') => s.to_string(),
                    _ => return Err(format!("{name}: a language code such as en or pt-BR, or \"\"")),
                }
            }
            "welcomed" => self.welcomed = boolean(v, name)?,
            _ => return Err(format!("{name}: not a setting")),
        }
        Ok(())
    }

    /// The settings of a JSON object (a file's contents): a field that is not valid is the default, and unknown fields are kept.
    pub fn from_value(v: &Value) -> Settings {
        let mut s = Settings::default();
        let Some(m) = v.as_object() else { return s };
        for (k, x) in m {
            if NAMES.contains(&k.as_str()) {
                let mut t = s.clone();
                if t.set(k, x).is_ok() {
                    s = t;
                }
            } else {
                s.extra.insert(k.clone(), x.clone());
            }
        }
        s
    }

    /// These settings with `patch` (an object of some of the fields) applied. Every field is checked, an unknown one is refused, and
    /// nothing changes when any is wrong.
    pub fn merged(&self, patch: &Value) -> Result<Settings, String> {
        let m = patch.as_object().ok_or("send an object of settings")?;
        let mut s = self.clone();
        for (k, v) in m {
            s.set(k, v)?;
        }
        Ok(s)
    }

    /// Only what differs from the defaults (and fields of a newer copy), as the file keeps it.
    pub fn diff(&self) -> Map<String, Value> {
        let d = Settings::default();
        let mut m = self.extra.clone();
        macro_rules! put {
            ($f:ident, $v:expr) => {
                if self.$f != d.$f {
                    m.insert(stringify!($f).into(), $v);
                }
            };
        }
        put!(enabled, json!(self.enabled));
        put!(paused_until, json!(self.paused_until));
        put!(precision, json!(self.precision));
        put!(next_word, json!(self.next_word));
        put!(mid_text, json!(self.mid_text));
        put!(fix_typos, json!(self.fix_typos));
        put!(fix_sentences, json!(self.fix_sentences));
        put!(improve_shortcut, json!(self.improve_shortcut));
        put!(space_after, json!(self.space_after));
        put!(learn, json!(self.learn));
        put!(text_around, json!(self.text_around));
        put!(with_screen_reader, json!(self.with_screen_reader));
        put!(accept, json!(self.accept.name()));
        put!(left_out, json!(self.left_out));
        put!(let_in, json!(self.let_in));
        put!(size, json!(self.size));
        put!(opacity, json!(self.opacity));
        put!(autostart, json!(self.autostart));
        put!(check_updates, json!(self.check_updates));
        put!(language, json!(self.language));
        put!(welcomed, json!(self.welcomed));
        m
    }

    /// Every field, with its value now (what the settings window shows).
    pub fn to_value(&self) -> Value {
        let mut m = self.extra.clone();
        m.insert("enabled".into(), json!(self.enabled));
        m.insert("paused_until".into(), json!(self.paused_until));
        m.insert("precision".into(), json!(self.precision));
        m.insert("next_word".into(), json!(self.next_word));
        m.insert("mid_text".into(), json!(self.mid_text));
        m.insert("fix_typos".into(), json!(self.fix_typos));
        m.insert("fix_sentences".into(), json!(self.fix_sentences));
        m.insert("improve_shortcut".into(), json!(self.improve_shortcut));
        m.insert("space_after".into(), json!(self.space_after));
        m.insert("learn".into(), json!(self.learn));
        m.insert("text_around".into(), json!(self.text_around));
        m.insert("with_screen_reader".into(), json!(self.with_screen_reader));
        m.insert("accept".into(), json!(self.accept.name()));
        m.insert("left_out".into(), json!(self.left_out));
        m.insert("let_in".into(), json!(self.let_in));
        m.insert("size".into(), json!(self.size));
        m.insert("opacity".into(), json!(self.opacity));
        m.insert("autostart".into(), json!(self.autostart));
        m.insert("check_updates".into(), json!(self.check_updates));
        m.insert("language".into(), json!(self.language));
        m.insert("welcomed".into(), json!(self.welcomed));
        Value::Object(m)
    }

    /// Whether suggestions are paused at `now_wall` (ms since 1970).
    pub fn paused(&self, now_wall: u64) -> bool {
        self.paused_until > now_wall
    }
}

/// Writes `bytes` to `path` whole: to a file beside it, then renamed over it. The file is the person's alone (0600; its folder 0700).
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        create_private_dir(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let result = (|| {
        let mut f = open_private(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Makes a folder (and those above it) that only the person can open.
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

fn open_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)
}

/// The settings file and the settings read from it, watched by its modification time and length.
#[derive(Debug)]
pub struct SettingsFile {
    path: PathBuf,
    current: Settings,
    stamp: Option<(SystemTime, u64)>,
}

fn stamp_of(path: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

impl SettingsFile {
    /// Reads the file at `path` (missing or damaged: the defaults).
    pub fn open(path: impl Into<PathBuf>) -> SettingsFile {
        let path = path.into();
        let mut f = SettingsFile { path, current: Settings::default(), stamp: None };
        f.load();
        f
    }

    fn load(&mut self) {
        self.stamp = stamp_of(&self.path);
        self.current = match std::fs::read(&self.path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
            Some(v) => Settings::from_value(&v),
            None => Settings::default(),
        };
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn get(&self) -> &Settings {
        &self.current
    }

    /// Whether the file changed since it was read (by another program, or by hand); then it is read again. Cheap: one `stat`.
    pub fn poll(&mut self) -> bool {
        if stamp_of(&self.path) == self.stamp {
            return false;
        }
        let before = self.current.clone();
        self.load();
        self.current != before
    }

    /// Applies a change, checked, and writes the file (only what differs).
    pub fn update(&mut self, patch: &Value) -> Result<&Settings, String> {
        let next = self.current.merged(patch)?;
        let bytes = serde_json::to_vec_pretty(&Value::Object(next.diff())).map_err(|e| e.to_string())?;
        write_private(&self.path, &bytes).map_err(|e| format!("cannot write the settings: {}", e.kind()))?;
        self.stamp = stamp_of(&self.path);
        self.current = next;
        Ok(&self.current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_diff() {
        let s = Settings::default();
        assert!(s.diff().is_empty());
        let s = s.merged(&json!({"precision": 0.4, "left_out": ["Foo", "Foo", " bar "]})).unwrap();
        assert_eq!(s.left_out, ["Foo", "bar"]);
        let d = s.diff();
        assert_eq!(d.len(), 2);
        assert_eq!(d["precision"], json!(0.4));
    }

    #[test]
    fn with_screen_reader_is_off_by_default_and_kept_when_on() {
        let s = Settings::default();
        assert!(!s.with_screen_reader);
        assert_eq!(s.to_value()["with_screen_reader"], json!(false));
        let s = s.merged(&json!({"with_screen_reader": true})).unwrap();
        assert!(s.with_screen_reader);
        assert_eq!(s.diff()["with_screen_reader"], json!(true));
        assert_eq!(s.diff().len(), 1);
        let back = Settings::from_value(&Value::Object(s.diff()));
        assert!(back.with_screen_reader);
        // Off again: the file keeps nothing of it.
        assert!(s.merged(&json!({"with_screen_reader": false})).unwrap().diff().is_empty());
        // A damaged value is the default.
        assert!(!Settings::from_value(&json!({"with_screen_reader": "yes"})).with_screen_reader);
    }

    #[test]
    fn text_around_is_on_by_default_and_kept_only_when_off() {
        let s = Settings::default();
        assert!(s.text_around);
        assert_eq!(s.to_value()["text_around"], json!(true));
        assert!(s.diff().is_empty(), "on is the default: the file keeps nothing of it");
        let off = s.merged(&json!({"text_around": false})).unwrap();
        assert!(!off.text_around);
        assert_eq!(off.diff()["text_around"], json!(false));
        assert_eq!(off.diff().len(), 1);
        assert_eq!(off.to_value()["text_around"], json!(false));
        assert!(!Settings::from_value(&Value::Object(off.diff())).text_around);
        assert!(off.merged(&json!({"text_around": true})).unwrap().diff().is_empty());
        // Another setting does not turn it off, and a damaged value is the default (on).
        assert!(s.merged(&json!({"learn": false})).unwrap().text_around);
        assert!(Settings::from_value(&json!({"text_around": "no"})).text_around);
        assert!(s.merged(&json!({"text_around": "no"})).is_err());
        assert!(s.merged(&json!({"text_around": 0})).is_err());
    }

    #[test]
    fn checked() {
        let s = Settings::default();
        for bad in [
            json!({"precision": 0.9}),
            json!({"precision": "x"}),
            json!({"accept": "enter"}),
            json!({"opacity": 0.0}),
            json!({"left_out": [1]}),
            json!({"left_out": [""]}),
            json!({"paused_until": -1}),
            json!({"language": "no spaces"}),
            json!({"check_updates": "yes"}),
            json!({"with_screen_reader": "yes"}),
            json!({"with_screen_reader": 1}),
            json!({"nope": 1}),
            json!([]),
        ] {
            assert!(s.merged(&bad).is_err(), "{bad}");
        }
        // Nothing changes when one is wrong.
        assert!(s.merged(&json!({"learn": false, "precision": 5})).is_err());
    }

    #[test]
    fn damaged_values_are_defaults_and_unknown_are_kept() {
        let s = Settings::from_value(&json!({"precision": 7, "learn": false, "future": {"a": 1}}));
        assert_eq!(s.precision, 0.2);
        assert!(!s.learn);
        assert_eq!(s.diff()["future"], json!({"a": 1}));
    }

    #[test]
    fn file_is_watched_by_its_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/desktop.json");
        let mut a = SettingsFile::open(&path);
        assert!(!a.poll());
        a.update(&json!({"enabled": false})).unwrap();
        assert!(!a.poll());
        // Another copy writes it.
        let mut b = SettingsFile::open(&path);
        assert!(!b.get().enabled);
        b.update(&json!({"learn": false})).unwrap();
        assert!(a.poll());
        assert!(!a.get().learn);
        assert!(!a.poll());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::write(&path, b"not json").unwrap();
        assert!(a.poll());
        assert!(a.get().enabled);
    }
}
