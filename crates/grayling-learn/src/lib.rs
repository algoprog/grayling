//! Learning for Grayling: personalising the small model on what the person writes.
//!
//! The engine host asks a client that has texts (Hydor, say) to write them, joins them, and runs the Python trainer
//! (`python/grayling_train`, embedded in this crate and written to `<data>/learn/py-<hash>/`) at the lowest priority, on the
//! processor or on a graphics card that has room; the new model takes the place of the old one by renames that a crash cannot
//! leave half done. This crate depends on no host: what it needs from outside is the traits of [`traits`] (`Hooks`, `Pythons`)
//! and a [`clock::Clock`]; `grayling-host` has an adapter (`grayling_host::learn`) that puts it behind its `Learn` seam.
//!
//! A port of Hydor's server/suggest/{train,gpu}.ts and the learning parts of service.ts.
//!
//! Files, all under the data folder and private (0700 / 0600): `personal/` (the model: `model.safetensors`, `config.json`,
//! `meta.json`, `state.json`; and while a run goes, `train/` with its texts, `job.json` and resume state), `personal.next` and
//! `personal.prev` (the swap), `learn.json` (what is kept between runs), `learn/py-<hash>/` (the scripts).

#![deny(unsafe_op_in_unsafe_fn)]

pub mod clock;
pub mod gpu;
mod learner;
pub mod personal;
mod run;
pub mod scripts;
pub mod state;
pub mod traits;
mod util;

pub use clock::{Clock, SystemClock};
pub use learner::{Config, Learner, Provider, Timings};
pub use personal::{Layout, PersonalState};
pub use run::{MAX_OWN_TOKENS, REPLAY_RATIO, run_seed};
pub use traits::{Cancel, Hooks, Pythons, Release, Settings, train_threads};
