//! What learning keeps between runs and restarts, in one small JSON file (`<data>/learn.json`, private, written whole): when the
//! last attempt was, a paused run, the graphics card held back for a day, where the last run learned, and which clients were
//! seen with texts to learn from. Never any text.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::util::write_private;

/// After a graphics card fails or cannot be set up, the processor is used for a day.
pub const GPU_HOLD_MS: u64 = 24 * 3_600_000;

/// A run the person paused: where it had got. Kept across a restart; while it is there the schedule starts nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paused {
    pub at: u64,
    pub done: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuHold {
    pub until: u64,
    pub why: String,
}

/// Where the last run learned (`cpu`, `cuda`, `mps`), and why not on the graphics card when that was wanted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastDevice {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// A client that offered its texts, and when it was last connected (ms).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    pub client: String,
    pub instance: String,
    pub at: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    /// When the last run was tried (ms; 0: never).
    pub attempt: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused: Option<Paused>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_hold: Option<GpuHold>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_device: Option<LastDevice>,
    pub providers: Vec<Seen>,
}

pub struct StateFile {
    path: PathBuf,
    data: Mutex<Data>,
}

impl StateFile {
    /// Reads the file (a missing or damaged one reads as none).
    pub fn open(path: &Path) -> StateFile {
        let data = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        StateFile { path: path.to_path_buf(), data: Mutex::new(data) }
    }

    pub fn get(&self) -> Data {
        self.data.lock().unwrap().clone()
    }

    /// Changes the data and writes the file whole.
    pub fn update<R>(&self, f: impl FnOnce(&mut Data) -> R) -> R {
        let mut d = self.data.lock().unwrap();
        let before = d.clone();
        let r = f(&mut d);
        if *d != before {
            if let Some(p) = self.path.parent() {
                let _ = crate::util::mk_private(p);
            }
            let _ = write_private(&self.path, &serde_json::to_vec(&*d).unwrap_or_default());
        }
        r
    }

    pub fn attempt(&self) -> u64 {
        self.get().attempt
    }
    pub fn set_attempt(&self, at: u64) {
        self.update(|d| d.attempt = at);
    }
    pub fn paused(&self) -> Option<Paused> {
        self.get().paused
    }
    pub fn set_paused(&self, p: Option<Paused>) {
        self.update(|d| d.paused = p);
    }
    /// Why the graphics card is not used until when (a failure, or a set-up that did not work), while that holds.
    pub fn gpu_hold(&self, now: u64) -> Option<GpuHold> {
        self.get().gpu_hold.filter(|h| h.until > now)
    }
    pub fn hold_gpu(&self, why: &str, now: u64) {
        self.update(|d| d.gpu_hold = Some(GpuHold { until: now + GPU_HOLD_MS, why: why.to_string() }));
    }
    pub fn release_gpu(&self) {
        self.update(|d| d.gpu_hold = None);
    }
    pub fn last_device(&self) -> Option<LastDevice> {
        self.get().last_device.filter(|l| matches!(l.kind.as_str(), "cpu" | "cuda" | "mps"))
    }
    pub fn set_last_device(&self, l: LastDevice) {
        self.update(|d| d.last_device = Some(l));
    }
    /// A client with texts was connected at `at`.
    pub fn saw(&self, client: &str, instance: &str, at: u64) {
        self.update(|d| match d.providers.iter_mut().find(|s| s.client == client && s.instance == instance) {
            Some(s) => s.at = s.at.max(at),
            None => d.providers.push(Seen { client: client.into(), instance: instance.into(), at }),
        });
    }
    /// A client has no texts to learn from any more.
    pub fn forget_provider(&self, client: &str, instance: &str) {
        self.update(|d| d.providers.retain(|s| !(s.client == client && s.instance == instance)));
    }
}
