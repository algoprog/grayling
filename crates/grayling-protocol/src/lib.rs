//! What is said between a client (the command line, the desktop app, Hydor) and the Grayling engine host: the messages
//! (docs/protocol.md), where the socket is, and a blocking client that finds the host or starts it.

#![deny(unsafe_code)]

pub mod client;
pub mod kept;
pub mod messages;
pub mod paths;
pub mod winproc;

pub use client::{Client, ClientError, Options};
pub use kept::Kept;
pub use messages::*;
pub use paths::{Paths, Socket};
