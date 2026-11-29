//! Grayling's desktop app on macOS: the [`System`](grayling_app::system::System) of docs/desktop.md, written against Apple's Accessibility,
//! Carbon hotkey, Quartz event and AppKit APIs (docs/notes-macos.md says where Apple's API cannot do what the design asks, and what to look at
//! on a real Mac).
//!
//! **Trust** (docs/design.md): no event tap and no key listening, only the Accessibility permission, and nothing typed is ever logged. The
//! only keys the app sees are the hotkeys it holds while a suggestion shows. The [`Report`]s the system can give (for the test harness)
//! hold technical facts only: error codes, roles, which path was taken, counts of characters, rectangles; never text.
//!
//! The crate is empty on other systems, except [`logic`], which is plain arithmetic and rules and is tested everywhere.

pub mod logic;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::*;
