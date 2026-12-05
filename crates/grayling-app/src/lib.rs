//! Everything of Grayling's desktop app that is the same on macOS, Windows and Linux (docs/desktop.md): the loop that reads the box with
//! the focus and draws, holds hotkeys and types for the rules of `grayling-typing`; which boxes are left alone; the settings file; the bag
//! of sentences the app learns from; and the provider that gives the engine host those sentences. Pure Rust: each system (macOS, Windows,
//! the Linux input method) implements [`system::System`], and the tests run the whole loop with [`fake`]s.
//!
//! | Module | What |
//! |---|---|
//! | [`system`] | the seam: [`system::System`], [`system::BoxState`], [`system::Event`], [`system::Shown`] |
//! | [`run`] | the loop ([`run::Looper`], on a thread: [`run::spawn`]) |
//! | [`updating`] | when the app looks for a newer version, downloads it and installs it (pure: times are passed in) |
//! | [`link`] | the connection to the engine host, behind a trait ([`link::Link`]), and the real one ([`link::HostLink`]) |
//! | [`policy`] | which boxes are left alone, and which are not kept from (private windows) |
//! | [`settings`] | `desktop.json` |
//! | [`bag`], [`sentences`], [`keys`] | the encrypted bag of sentences |
//! | [`provider`] | the texts event: the sentences as a file for a learning run |
//! | [`clock`] | time, passed in |
//! | `fake` | a fake system and link, and a rig that drives the loop (tests; the feature `fake` for other crates' tests) |
//!
//! **Trust** (docs/design.md): no keyboard hook, no key log; nothing typed is ever in a log, an error or a panic message. This crate has
//! no logging at all, the `Debug` of every type that holds text shows counts only, and the only thing written that comes from typing is
//! the encrypted bag.

#![deny(unsafe_code)]

pub mod bag;
pub mod chord;
pub mod clock;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod fonts;
pub mod keys;
pub mod link;
pub mod policy;
pub mod provider;
pub mod run;
pub mod sentence;
pub mod sentences;
pub mod settings;
pub mod system;
pub mod updating;

pub use bag::{Bag, SharedBag};
pub use clock::{Clock, SystemClock};
pub use link::{HostLink, Link};
pub use run::{ChangeSign, Config, Handle, Looper, ScreenReader, Speech, Spoken, plain_speech, spawn};
pub use settings::{Settings, SettingsFile};
pub use system::{BoxState, Event, Key, System};

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// `<data>/desktop.json`.
pub fn settings_path(data: &Path) -> PathBuf {
    data.join("desktop.json")
}

/// `<data>/bag`: the bags.
pub fn bag_dir(data: &Path) -> PathBuf {
    data.join("bag")
}

/// `<data>/bag.key`: where the bag's key is kept when the system's keychain cannot keep it.
pub fn bag_key_path(data: &Path) -> PathBuf {
    data.join("bag.key")
}

/// The bag of the app: in `<data>/bag`, its key in the system's keychain (service "Grayling", account "sentences"), else in
/// `<data>/bag.key`.
#[cfg(feature = "keyring")]
pub fn open_bag(data: &Path, clock: Arc<dyn Clock>) -> SharedBag {
    Bag::new(bag_dir(data), Box::new(keys::SystemKeyStore::new(bag_key_path(data))), clock).shared()
}
