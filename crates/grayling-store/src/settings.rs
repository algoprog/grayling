//! The settings of word suggestions that every client shares, a port of Hydor's `server/suggest/settings.ts` for the engine host.
//!
//! The file keeps only what differs from the defaults, so a default that changes later shows in whatever was never changed. Reading
//! a damaged file, or a value that is no longer valid, gives the default for it; a changed setting is checked by [`merge`] with
//! `strict` set, and its error names the field.

use crate::{jsonfile, whole};
use serde_json::{Map, Value};
use std::io;
use std::path::Path;

macro_rules! choice {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name {
            $(#[doc = $text] $variant),+
        }

        impl $name {
            /// The names this setting takes, as the protocol writes them.
            pub const NAMES: &'static [&'static str] = &[$($text),+];

            /// The name of the value, as the protocol writes it.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }

            /// The value of a name, or `None` for a name that is not one of [`Self::NAMES`].
            pub fn from_name(s: &str) -> Option<Self> {
                match s {
                    $($text => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

choice! {
    /// Qwen3.5-0.8B beside the small model: `auto` (when the computer has the memory), `on`, or `off`.
    Llm { Auto = "auto", On = "on", Off = "off" }
}

choice! {
    /// The language model's size: 8-bit (better) or 4-bit (smaller, a little worse).
    Quant { Q8 = "q8", Q4 = "q4" }
}

choice! {
    /// When personalising runs.
    Schedule { Nightly = "nightly", Weekly = "weekly", Manual = "manual" }
}

/// The lowest and highest value of each number setting (inclusive).
pub const THREADS_MAX: u32 = 32;
pub const USER_WEIGHT: (u32, u32) = (1, 16);
pub const TRAIN_THREADS_MAX: u32 = 64;

/// The settings. The defaults are those of `protocol.md`: auto, 8-bit, 0 threads (chosen from the cores), personalising on, nightly,
/// a user weight of 4, 0 training threads, and learning on a graphics card when there is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub llm: Llm,
    pub quant: Quant,
    /// Threads for suggestions: 0 to 32 (0: chosen from the cores).
    pub threads: u32,
    pub personalise: bool,
    pub schedule: Schedule,
    /// How much more the person's own typed words count than the rest: 1 to 16.
    pub user_weight: u32,
    /// Threads for personalising: 0 to 64 (0: chosen from the cores).
    pub train_threads: u32,
    /// Learn on a graphics card when there is one.
    pub train_gpu: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            llm: Llm::Auto,
            quant: Quant::Q8,
            threads: 0,
            personalise: true,
            schedule: Schedule::Nightly,
            user_weight: 4,
            train_threads: 0,
            train_gpu: true,
        }
    }
}

impl Settings {
    /// Every setting, as the protocol names it.
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("llm".into(), self.llm.name().into());
        m.insert("quant".into(), self.quant.name().into());
        m.insert("threads".into(), self.threads.into());
        m.insert("personalise".into(), self.personalise.into());
        m.insert("schedule".into(), self.schedule.name().into());
        m.insert("user_weight".into(), self.user_weight.into());
        m.insert("train_threads".into(), self.train_threads.into());
        m.insert("train_gpu".into(), self.train_gpu.into());
        Value::Object(m)
    }

    /// Only the settings that differ from the defaults, as the file keeps them.
    fn changes(&self) -> Value {
        let defaults = Settings::default().to_json();
        let Value::Object(all) = self.to_json() else { unreachable!("to_json is an object") };
        let Value::Object(def) = defaults else { unreachable!("to_json is an object") };
        Value::Object(all.into_iter().filter(|(k, v)| def.get(k) != Some(v)).collect())
    }

    /// Sets one setting from its JSON value. An unknown name is an error, as is a value that is not allowed.
    fn set(&mut self, key: &str, v: &Value) -> Result<(), String> {
        match key {
            "llm" => self.llm = pick(v, Llm::NAMES, Llm::from_name)?,
            "quant" => self.quant = pick(v, Quant::NAMES, Quant::from_name)?,
            "schedule" => self.schedule = pick(v, Schedule::NAMES, Schedule::from_name)?,
            "personalise" => self.personalise = flag(v)?,
            "train_gpu" => self.train_gpu = flag(v)?,
            "threads" => self.threads = number(v, 0, THREADS_MAX)?,
            "user_weight" => self.user_weight = number(v, USER_WEIGHT.0, USER_WEIGHT.1)?,
            "train_threads" => self.train_threads = number(v, 0, TRAIN_THREADS_MAX)?,
            _ => return Err("not a setting of word suggestions".into()),
        }
        Ok(())
    }
}

fn pick<T>(v: &Value, names: &[&str], from: fn(&str) -> Option<T>) -> Result<T, String> {
    v.as_str().and_then(from).ok_or_else(|| format!("one of {}", names.join(", ")))
}

fn flag(v: &Value) -> Result<bool, String> {
    v.as_bool().ok_or_else(|| "true or false".to_string())
}

fn number(v: &Value, lo: u32, hi: u32) -> Result<u32, String> {
    whole(v, u64::from(hi)).filter(|&n| n >= u64::from(lo)).map(|n| n as u32).ok_or_else(|| format!("a whole number from {lo} to {hi}"))
}

/// `patch` laid over `base`, every field checked. With `strict` a field of the wrong type, outside its limits or not a setting is an
/// error naming it (`"user_weight: a whole number from 1 to 16"`), and the first one is returned. Without it, such a field is left as
/// it was and unknown fields are ignored, as when a file written by a newer version is read.
pub fn merge(base: &Settings, patch: &Value, strict: bool) -> Result<Settings, String> {
    let mut out = base.clone();
    let Value::Object(fields) = patch else {
        return if strict { Err("Send the settings to change as an object".into()) } else { Ok(out) };
    };
    for (key, v) in fields {
        if let Err(why) = out.set(key, v)
            && strict
        {
            return Err(format!("{key}: {why}"));
        }
    }
    Ok(out)
}

/// The settings in the file, or the defaults for what is missing or damaged there.
pub fn read(path: &Path) -> Settings {
    match jsonfile::read(path) {
        Some(v) => merge(&Settings::default(), &v, false).unwrap_or_default(),
        None => Settings::default(),
    }
}

/// Keeps `settings` in the file, only what differs from the defaults.
pub fn write(path: &Path, settings: &Settings) -> io::Result<()> {
    jsonfile::write(path, &settings.changes())
}

/// Threads for the language model's server, given the computer's cores: the setting, else the smaller of 4 and half the cores (at
/// least 1).
pub fn llm_threads(s: &Settings, cores: usize) -> usize {
    if s.threads > 0 { s.threads as usize } else { (cores / 2).clamp(1, 4) }
}

/// Threads for the small model's worker: the setting at most 4, else 2.
pub fn worker_threads(s: &Settings) -> usize {
    if s.threads > 0 { (s.threads as usize).min(4) } else { 2 }
}

/// Threads for personalising, given the computer's cores: the setting, else half the cores, at least 1 and at most 16. Personalising
/// runs at the lowest priority, so it counts the logical cores halved: on a computer with two threads a core, that is its physical
/// cores.
pub fn train_threads(s: &Settings, cores: usize) -> usize {
    if s.train_threads > 0 { s.train_threads as usize } else { (cores / 2).clamp(1, 16) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for name in Llm::NAMES {
            assert_eq!(Llm::from_name(name).unwrap().name(), *name);
        }
        assert_eq!(Quant::from_name("q5"), None);
        assert_eq!(Schedule::from_name("daily"), None);
    }
}
