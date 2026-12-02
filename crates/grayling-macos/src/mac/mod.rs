//! The macOS system.
pub mod announce;
pub mod around;
pub mod ax;
pub mod face;
pub mod hotkeys;
pub mod input_source;
pub mod main_thread;
pub mod overlay;
pub mod popup;
pub mod post;
pub mod predictions;
pub mod reader;
pub mod report;
pub mod system;
pub mod worker;

pub use around::set_enabled as set_text_around;
pub use face::register_fonts;
pub use main_thread::MainThread;
pub use report::{Report, Reporter, set_reporter};
pub use system::MacSystem;
