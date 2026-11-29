//! The small stores of Grayling's engine host, a port of the TypeScript files of Hydor's `server/suggest/`: `settings.ts`,
//! `usage.ts`, `fit.ts` and `kept.ts`, with the limits of `shared/suggest.ts`.
//!
//! * [`settings`]: the settings shared by every client (`settings.json`), checked when changed.
//! * [`usage`]: what suggestions did, as counts only, one file per client and instance.
//! * [`judged`]: guesses judged against what was typed, and the thresholds fitted from them, one file per client.
//! * [`kept`]: the words kept as typed, one list for every client.
//! * [`jsonfile`]: a JSON file read whole (damaged or missing reads as `None`) and written whole.
//!
//! Every store is a plain struct with a path and `&mut self` methods. There are no threads and no globals, and the clock is passed
//! in as milliseconds since 1970 wherever it matters. Validation errors are `String`s naming the field, as the TypeScript's 400s do.
//!
//! The layout under the data folder (`<data>`):
//!
//! ```text
//! <data>/settings.json
//! <data>/kept.json
//! <data>/clients/<client>[@<instance>]/usage.json
//! <data>/clients/<client>/judged.json
//! ```
//!
//! The folder names are made safe by [`client_folder`]: a name of letters, digits, `.`, `_` and `-` is kept as it is; any other
//! name becomes a readable part with a hash of the whole name after it, so that different names never share a folder.

use serde_json::Value;
use std::path::{Path, PathBuf};

pub mod jsonfile;
pub mod judged;
pub mod kept;
pub mod settings;
pub mod usage;

/// A whole number of a JSON value, from 0 to `max`. Like JavaScript's `Number.isInteger`, a float with no fraction counts (`2.0` is 2),
/// and anything else (`2.5`, a negative number, a string, a number past `max`) is refused.
pub(crate) fn whole(v: &Value, max: u64) -> Option<u64> {
    let n = match v {
        Value::Number(n) => n,
        _ => return None,
    };
    if let Some(u) = n.as_u64() {
        return (u <= max).then_some(u);
    }
    let f = n.as_f64()?;
    (f.is_finite() && f >= 0.0 && f.fract() == 0.0 && f <= max as f64).then_some(f as u64)
}

/// The folder of a client and instance, under `clients/`: `client` when that is a safe name, else a readable form of it with a hash
/// of the whole name, and `@` and the instance's own folder name when there is an instance (`clients/<client>[@<instance>]`).
pub fn client_folder(client: &str, instance: &str) -> String {
    if instance.is_empty() { safe_name(client) } else { format!("{}@{}", safe_name(client), safe_name(instance)) }
}

/// `<root>/clients/<client>[@<instance>]/usage.json`.
pub fn usage_file(root: &Path, client: &str, instance: &str) -> PathBuf {
    root.join("clients").join(client_folder(client, instance)).join("usage.json")
}

/// `<root>/clients/<client>/judged.json`: judged guesses belong to the client, not to each of its instances.
pub fn judged_file(root: &Path, client: &str) -> PathBuf {
    root.join("clients").join(client_folder(client, "")).join("judged.json")
}

/// `<root>/kept.json`: the kept words are shared by every client.
pub fn kept_file(root: &Path) -> PathBuf {
    root.join("kept.json")
}

/// `<root>/settings.json`: the settings shared by every client.
pub fn settings_file(root: &Path) -> PathBuf {
    root.join("settings.json")
}

const FOLDER_MAX: usize = 40;

/// A name made safe for a folder on every system: lower-case letters, digits, `.`, `_` and `-`, at most 40 of them, not starting or
/// ending with a dot, and not a name Windows reserves (`con`, `nul`, `com1`…). Anything else is replaced, and a hash of the original
/// name follows, so that two names never give one folder.
fn safe_name(name: &str) -> String {
    let plain = !name.is_empty()
        && name.len() <= FOLDER_MAX
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
        && !reserved(name);
    if plain {
        return name.to_string();
    }
    let base: String = name
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '.' | '_' | '-' => c,
            'A'..='Z' => c.to_ascii_lowercase(),
            _ => '_',
        })
        .take(FOLDER_MAX)
        .collect();
    let base = if base.is_empty() || base.starts_with('.') { format!("x{base}") } else { base };
    format!("{base}-{:016x}", fnv1a(name))
}

fn reserved(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or("");
    matches!(stem, "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

/// FNV-1a, 64 bits: a fixed hash for folder names (the standard library's is not promised to be the same between releases).
fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_names_are_kept_and_others_are_hashed() {
        assert_eq!(client_folder("hydor", ""), "hydor");
        assert_eq!(client_folder("hydor", "a1.b_c-d"), "hydor@a1.b_c-d");
        assert_eq!(client_folder("my.app-2", ""), "my.app-2");
        assert_ne!(client_folder("a/b", ""), client_folder("a_b", ""));
        assert_ne!(client_folder("Hydor", ""), client_folder("hydor", ""), "case does not merge folders on case-blind systems");
        assert!(client_folder("con", "").starts_with("con-"), "a Windows device name is hashed too");
        assert!(client_folder("x.", "").len() > 2, "a trailing dot is hashed");
        assert!(client_folder(&"a".repeat(41), "").len() <= FOLDER_MAX + 17);
    }
}
