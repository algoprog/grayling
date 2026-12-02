//! What is said between a client (the command line, the desktop app, Hydor) and the Grayling engine host: the messages
//! (docs/protocol.md), where the socket is, and a blocking client that finds the host or starts it.

#![deny(unsafe_code)]

pub mod client;
pub mod kept;
pub mod messages;
pub mod paths;
pub mod winproc;

/// How many of the last words of the text a typed text answered (a request's `reply`) the models read, and a learning run reads in front
/// of the person's own text: the engine host loads the engine with it (`LoadOptions::context_words`), the desktop app cuts what it sends and
/// keeps to it, and the trainer is given it as `--ctx-words`, so that what is learned and what is suggested from are cut alike.
pub const CONTEXT_WORDS: i64 = 100;

pub use client::{Client, ClientError, Options};
pub use kept::Kept;
pub use messages::*;
pub use paths::{Paths, Socket};
