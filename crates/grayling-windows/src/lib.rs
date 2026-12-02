//! The Windows system of Grayling's desktop app (docs/desktop.md, "Windows"): suggestions in the text boxes of any program.
//!
//! * [`WinSystem`] implements [`grayling_app::system::System`]. It reads the box with the focus through UI Automation (a thread of its
//!   own in the MTA, with time limits so that a hung program costs nothing), takes the Tab, → and Esc hotkeys (`RegisterHotKey`
//!   without modifiers, on a message-only window), types with `SendInput` and draws with layered windows (Direct2D, DirectWrite).
//! * **Trust** (docs/design.md): **no keyboard hook of any kind**, no raw input, no key listening. The app never sees a key but the
//!   hotkeys it holds while a suggestion shows. WinEvents are used out of context and report windows and the caret, not keys. Nothing
//!   typed is ever logged: [`diag`] says facts (HRESULTs, control types, class names, which path was taken, counts), never text.
//! * Where Windows' API cannot do something, the closest choice is in `docs/notes-windows.md`.
//!
//! The parts that are pure Rust ([`text`], [`geom`], [`keys`], [`diag`]) build and are tested on every system. The rest exists on Windows
//! only: on other systems this crate is empty, so that the workspace builds everywhere.

pub mod around;
pub mod diag;
pub mod geom;
pub mod keys;
pub mod layout;
pub mod text;

pub use around::{reads as around_reads, set_enabled as set_text_around, tail_hash};

#[cfg(windows)]
mod win;

#[cfg(windows)]
pub use win::fonts::use_fonts;
#[cfg(windows)]
pub use win::overlay::{ChipDraw, Frame, GreyDraw, Placed, Where};
#[cfg(windows)]
pub use win::{Options, WinSystem};
