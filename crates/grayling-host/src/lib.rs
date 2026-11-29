//! The Grayling engine host: one engine per person and computer, on a local socket (docs/host.md, docs/protocol.md).
//!
//! The parts: the lock, the socket, the connections, the service (state, status, failures, set-up, ending), the engine's thread and its
//! queue, llama-server, memory, the processes left behind, the log, and the command line (`cli`, with `http` and `tryit`). What was
//! written apart plugs into the traits of [`seams`] (`Setup`, `Store`, `Learn`, `Adopter`): [`parts`] makes the real ones, `fake` the
//! ones of `GRAYLING_FAKE=1`, and `standins` the ones that do nothing.

#![deny(unsafe_code)]

pub mod adopt;
pub mod cli;
pub mod conn;
pub mod fake;
pub mod host;
pub mod http;
pub mod ipc;
pub mod learn;
pub mod llama;
pub mod lock;
pub mod log;
pub mod memory;
pub mod parts;
pub mod procs;
#[cfg(feature = "engine")]
pub mod real;
pub mod seams;
pub mod setup;
pub mod service;
pub mod standins;
pub mod store;
pub mod testing;
pub mod tryit;
pub mod worker;

/// This program's version, as hello says it. `GRAYLING_TEST_VERSION` replaces it (tests of replacing a host by a newer one).
pub fn version() -> String {
    std::env::var("GRAYLING_TEST_VERSION").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}
