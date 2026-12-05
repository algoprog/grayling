//! Grayling's downloads.
//!
//! The design (docs/design.md, "Trust"): the engine host opens no network connection but to the language model on this computer.
//! Everything that is downloaded comes through a child process, `grayling fetch`, which is given a plan as JSON and tells its progress as
//! JSON lines, and never sees text.
//!
//! - The child's side: [`plan`] (the plan and the progress lines), [`download`] (`ureq` with rustls and the system's trust store;
//!   resumes, checks, renames), [`unpack`] (`.tar.gz` and `.zip`, safely), [`fetch`] (`run_fetch`: the program).
//! - The host's side, no network code at all: [`setup`] (where things are, what is already on the computer, plans for the small model,
//!   the language model, llama.cpp and uv, run through the child) and [`python`] (the private Python for learning, made by uv).
//! - [`pins`]: what is downloaded, pinned: sizes and SHA-256.

//! # Using it
//!
//! In the `grayling` program, `grayling fetch` returns [`run_fetch`]`(stdin(), stdout())` from `main`. The host makes one
//! [`Setup`] and calls it from threads of its own:
//!
//! ```no_run
//! use grayling_fetch::{Cancel, Quant, Setup};
//! let setup = Setup::new("/home/me/.local/share/grayling", "/home/me/.cache/grayling");
//! let cancel = Cancel::new(); // `cancel.cancel()` from another thread stops it and kills the child
//! if !setup.ready() {
//!     setup.prepare_release(|detail| println!("{detail}"), &cancel)?; // "Downloading the small model: 12 of 314 MB"
//! }
//! setup.prepare_gguf(Quant::Q8, |d| println!("{d}"), &cancel)?;
//! setup.prepare_llama(|d| println!("{d}"), &cancel)?;
//! let llama_server = setup.llama_binary();
//! # Ok::<(), grayling_fetch::SetupError>(())
//! ```

pub mod download;
pub mod fetch;
mod flight;
/// What is pinned: sizes and SHA-256 (the crate `grayling-pins`, which has no network code, so that other programs can have the numbers).
pub use grayling_pins as pins;
pub mod plan;
pub mod python;
pub mod run;
pub mod setup;
pub mod unpack;
mod verified;

pub use download::FetchError;
pub use fetch::run_fetch;
pub use pins::Calibration;
pub use plan::{Phase, Plan, PlanFile, Progress, Unpack};
pub use run::FetchCommand;
pub use setup::{Adopted, Cancel, CorrectPaths, FetchBytes, Fetching, Overrides, Platform, Quant, Report, Setup, SetupError};
