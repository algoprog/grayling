//! Grayling's suggestions on Linux: an IBus input method (docs/desktop.md, "Linux: an IBus input method"). It works on X11 and Wayland
//! alike, because the programs talk to IBus themselves; nothing here reads the screen, the keyboard or another program.
//!
//! | Module | What |
//! |---|---|
//! | [`wire`] | IBus's serialised objects (text, attributes, properties, engine and component descriptions) as D-Bus values |
//! | [`keys`] | which keys are held, and that all others pass |
//! | [`compose`], [`keysyms`] | dead keys and the Compose key (the toolkits' IBus modules leave that to the engine) |
//! | [`content`] | what a box says it is for (password, terminal, private) and the program from the client's name |
//! | [`surround`] | surrounding text in characters, and the edit that puts a word in place of another |
//! | [`hub`] | the state shared by the engine objects and the loop; [`hub::IbusSystem`] is the `System` of `grayling-app` |
//! | [`panel`] | the menu of the panel (on/off, pause, learning, settings) |
//! | [`service`] | the factory and engine objects on D-Bus |
//! | [`bus`] | finding IBus's bus |
//! | [`a11y`] | whether a screen reader runs (`org.a11y.Status` on the session bus) and speaking to Orca |
//! | [`harness`] | the fake brain of `GRAYLING_FAKE_LINK=1` |
//! | [`setup`] | `grayling-ibus setup`, `status`, `--xml`: the component file and the input sources |
//!
//! **Trust** (docs/design.md): a key passes through unless it is one of the few that are held while something shows; nothing typed is
//! logged (this crate has no log), kept (but the surrounding text of the box in focus, in memory) or sent anywhere but to the engine
//! host's loopback socket by `grayling-app`.

#![cfg(target_os = "linux")]
#![deny(unsafe_code)]

pub mod a11y;
pub mod ahead;
pub mod bus;
pub mod compose;
pub mod content;
pub mod harness;
pub mod hub;
pub mod keys;
pub mod keysyms;
pub mod keyuni;
pub mod panel;
pub mod service;
pub mod setup;
pub mod surround;
pub mod typed;
pub mod wire;

use std::path::PathBuf;

/// Starts the settings window (`grayling-desktop --settings`), if there is a program for it; never waits for it.
pub fn open_settings(program: Option<PathBuf>) {
    let Some(p) = program else { return };
    if let Ok(mut child) = std::process::Command::new(p)
        .arg("--settings")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        // Reaped when it ends, so that it is not left a zombie.
        let _ = std::thread::Builder::new().name("grayling-settings".into()).spawn(move || {
            let _ = child.wait();
        });
    }
}
