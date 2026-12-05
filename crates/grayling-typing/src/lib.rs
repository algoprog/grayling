//! One text box's word suggestions: the rules of when to ask, what shows (the rest of the word and the next one in grey, a word inside
//! a text, the marks of words typed wrong), and what Tab, → and Esc do. A port of the TypeScript `suggest/logic.ts` and
//! `suggest/suggester.ts` of Hydor.
//!
//! * [`logic`]: every rule as a plain function.
//! * [`controller`]: [`Suggester`], the state machine of one box. It has no threads, no I/O and no clock: it is told what happened
//!   (the box changed, a key was pressed, an answer came, a timer it asked for came) and says what to do ([`Effect`]s).
//! * [`types`]: the request, the answer and the counts, as the engine host reads and writes them.

pub mod controller;
pub mod logic;
pub mod types;

pub use controller::{Effect, Effects, Key, Millis, Suggester};
pub use logic::{Context, Field, Gate, Grey, Place, TypoFix, View};
pub use types::{Answer, Counts, Request};
