//! The Windows system (see the crate docs). The parts are modules of their own.

pub mod a11y;
pub mod around;
mod classic;
mod com;
mod edit;
mod emit;
pub mod fonts;
mod gdi;
mod hub;
mod input;
pub mod overlay;
mod perf;
mod proc;
mod read;
mod system;
mod uia;

pub use system::{Options, WinSystem};
