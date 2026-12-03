//! What learning needs from the program around it, as traits (so that this crate depends on no host, and no downloader).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use grayling_protocol::messages::{Schedule, TextsEvent};

/// The settings that learning reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Learn from what the person writes at all.
    pub personalise: bool,
    pub schedule: Schedule,
    /// 1–16: how much more the person's own tokens count than the public text's.
    pub user_weight: u32,
    /// 0–64 (0: chosen from the computer's cores).
    pub train_threads: u32,
    /// Learn on the graphics card when there is one to use.
    pub train_gpu: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { personalise: true, schedule: Schedule::Nightly, user_weight: 4, train_threads: 0, train_gpu: true }
    }
}

/// How many threads a run uses: the setting, or half the cores (at least one, at most 8: a run with 16 threads learned about 1.2
/// times as fast as with 8, and on a busy computer 8 were barely faster than 4 for twice the processor time, evals/learn-0.1.8;
/// a run in the background is not worth that).
pub fn train_threads(s: &Settings, cpus: usize) -> usize {
    if s.train_threads > 0 { s.train_threads as usize } else { (cpus / 2).clamp(1, 8) }
}

/// The published small model: its folder (the run's `--base`, `--init` and replay), and an id that tells it from another
/// publication (a personal model learnt from another one is learnt again from this).
#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub dir: PathBuf,
    pub base: String,
}

/// What a run asks of the program around it.
pub trait Hooks: Send + Sync + 'static {
    fn settings(&self) -> Settings;
    /// When word suggestions were first wanted (ms): learning is scheduled only from then on.
    fn used_at(&self) -> Option<u64>;
    /// The small model's release, when it is set up; else why not.
    fn release(&self) -> Result<Release, String>;
    /// What the system could give a new program now, in bytes; None when it cannot be told.
    fn memory_available(&self) -> Option<u64>;
    /// When the host last answered a request for a suggestion (ms; 0: none): the person is typing.
    fn last_request_at(&self) -> u64;
    /// Sends the `texts` event to a provider's connection; false when it is gone.
    fn send_texts(&self, conn: u64, event: TextsEvent) -> bool;
    /// Something in the status changed (progress, a state): the clients that watch it hear within 150 ms.
    fn changed(&self);
    /// The models must let go of the personal model's files (a new one is about to take their place).
    fn unload_models(&self);
    /// A new personal model is in place: the engine loads it.
    fn personal_changed(&self);
    /// A learning run was started (its process id, and a word of its command line: the script's path).
    fn track_train(&self, pid: u32, marker: &str);
    /// It ended.
    fn untrack_train(&self, pid: u32);
    /// A learning run an earlier host left is still saving its place: a new run waits for it (they write the same folder).
    fn leftover_training(&self) -> bool;
}

/// Asked to stop: a set-up that downloads watches it.
#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// The Python environments learning runs from, and the setting up of them (what `grayling fetch` and `uv` do).
pub trait Pythons: Send + Sync + 'static {
    /// PyTorch (the CPU build) is in the environment that learning on the processor (and on a Mac's graphics) runs from.
    fn cpu_ready(&self) -> bool;
    /// Puts it there, reporting where it is, and stopping when `cancel` is set.
    fn prepare_cpu(&self, report: &dyn Fn(String), cancel: &Cancel) -> Result<(), String>;
    /// The CUDA environment is set up for this PyTorch build (a tag such as `cu126`).
    fn gpu_ready(&self, tag: &str) -> bool;
    /// Sets it up (downloads PyTorch's CUDA build), reporting where it is, and stopping when `cancel` is set.
    fn prepare_gpu(&self, tag: &str, report: &dyn Fn(String), cancel: &Cancel) -> Result<(), String>;
    /// The interpreter of the first environment.
    fn cpu_python(&self) -> PathBuf;
    /// The interpreter of the second.
    fn gpu_python(&self) -> PathBuf;
}
