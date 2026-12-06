//! The personal model's folder: what is known of it, and putting a new one in the place of the old (a rename dance that a crash
//! cannot leave half done). A port of the folder rules in Hydor's server/suggest/train.ts.
//!
//! `<personal>` holds `model.safetensors`, `config.json`, `meta.json`, `state.json` and, while a run is going, `train/` (its texts,
//! `job.json` and its resume state). A whole new model waits in `<personal>.next`; the old one stays in `<personal>.prev` until
//! the new one is in.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::util::keep_private;

pub const PERSONAL_FILES: [&str; 2] = ["model.safetensors", "config.json"];

/// What is known of the personal model: written beside it when it was trained (the names are camelCase, as the earlier program wrote them).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalState {
    pub trained_at: u64,
    /// The time its texts were read until: the next run has something to learn only when more was written after it.
    #[serde(default)]
    pub since: u64,
    /// Providers represented in this model; absent on models made by older versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub providers: Option<Vec<crate::learner::Provider>>,
    /// What it was learnt from (the published model's id): another base, or none, and the next run learns again from the new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub languages: Option<BTreeMap<String, u64>>,
    /// The loss on a held-out part of the writing: runs hold none out now, so it is only in a model an older version made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dev_nll: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
}

/// The folders of learning, all under the data folder.
#[derive(Debug, Clone)]
pub struct Layout {
    pub data: PathBuf,
}

impl Layout {
    pub fn new(data: impl Into<PathBuf>) -> Layout {
        Layout { data: data.into() }
    }
    /// The personal model: where the engine loads it from.
    pub fn personal(&self) -> PathBuf {
        self.data.join("personal")
    }
    pub fn next(&self) -> PathBuf {
        suffixed(&self.personal(), ".next")
    }
    pub fn prev(&self) -> PathBuf {
        suffixed(&self.personal(), ".prev")
    }
    /// A run's work folder: its texts, `job.json` and `out/`.
    pub fn work(&self) -> PathBuf {
        self.personal().join("train")
    }
    pub fn out(&self) -> PathBuf {
        self.work().join("out")
    }
    pub fn texts(&self) -> PathBuf {
        self.work().join("texts.jsonl")
    }
    pub fn job(&self) -> PathBuf {
        self.work().join("job.json")
    }
    /// The scripts of the trainer, written from the program.
    pub fn scripts_root(&self) -> PathBuf {
        self.data.join("learn")
    }
    /// The state file of learning: the schedule, a pause, the card held back, the providers seen.
    pub fn state_file(&self) -> PathBuf {
        self.data.join("learn.json")
    }
}

fn suffixed(p: &Path, s: &str) -> PathBuf {
    let mut o = p.as_os_str().to_owned();
    o.push(s);
    PathBuf::from(o)
}

/// The folder holds a personalised model.
pub fn has_personal(dir: &Path) -> bool {
    PERSONAL_FILES.iter().all(|f| dir.join(f).exists())
}

pub fn personal_state(dir: &Path) -> Option<PersonalState> {
    serde_json::from_slice(&fs::read(dir.join("state.json")).ok()?).ok()
}

/// Removes the personal model (and any training half done).
pub fn forget_personal(l: &Layout) {
    for d in [l.personal(), l.next(), l.prev()] {
        let _ = fs::remove_dir_all(d);
    }
}

/// A model folder made whole: its files and the state written beside them.
fn complete(d: &Path) -> bool {
    PERSONAL_FILES.iter().all(|f| d.join(f).exists()) && d.join("state.json").exists()
}

/// Puts the new model (`personal.next`, whole) in the place of the old one, which stays (`personal.prev`) until it is in: so a
/// crash between the two renames leaves one of them to be found (`recover_personal`).
pub fn swap_in(l: &Layout) -> std::io::Result<()> {
    let (personal, next, prev) = (l.personal(), l.next(), l.prev());
    let _ = fs::remove_dir_all(&prev);
    if personal.exists() {
        fs::rename(&personal, &prev)?;
    }
    fs::rename(&next, &personal)?;
    keep_private(&personal);
    let _ = fs::remove_dir_all(&prev);
    Ok(())
}

/// At start: a swap that a crash cut short is finished (a whole `personal.next` takes the place) or undone (`personal.prev` comes
/// back when there is no `personal`); what else is left over goes.
pub fn recover_personal(l: &Layout) {
    let (personal, next, prev) = (l.personal(), l.next(), l.prev());
    if next.exists() {
        if complete(&next) {
            let _ = swap_in(l);
        } else {
            let _ = fs::remove_dir_all(&next);
        }
    }
    if prev.exists() {
        if !personal.exists() {
            let _ = fs::rename(&prev, &personal);
        } else {
            let _ = fs::remove_dir_all(&prev);
        }
    }
}
