//! The Grayling engine host: one engine per person and computer, on a local socket (docs/host.md, docs/protocol.md).
//!
//! Written so far: the lock, the socket, the connections, the service (state, status, failures, set-up, ending), the engine's
//! thread and its queue, llama-server, memory, the processes left behind, the log, and the command line. The parts that come
//! next plug into the traits of [`seams`] (`Setup`, `Store`, `Learn`, `Adopter`); `standins` has what runs until they land.
//! Modules for them (`store`, `pins`, `fetch`, `setup`, `learn`, `gpu`, `adopt`, `tryit`, `http`) are added to this list.

#![deny(unsafe_code)]

pub mod cli;
pub mod conn;
pub mod host;
pub mod ipc;
pub mod learn;
pub mod llama;
pub mod lock;
pub mod log;
pub mod memory;
pub mod procs;
#[cfg(feature = "engine")]
pub mod real;
pub mod seams;
pub mod service;
pub mod standins;
pub mod testing;
pub mod worker;

/// This program's version, as hello says it. `GRAYLING_TEST_VERSION` replaces it (tests of replacing a host by a newer one).
pub fn version() -> String {
    std::env::var("GRAYLING_TEST_VERSION").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}
