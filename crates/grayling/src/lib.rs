//! Word suggestions as you type, on your own computer: the rest of the word being typed, the next one, and the right word for one
//! typed wrong, in about 200 languages. Two models read the text before the caret (a small one of 49 million parameters, and a larger
//! one through llama.cpp's llama-server when it runs), their chances are mixed, the word is decoded inside the letters already typed,
//! and it is shown when it is sure enough.
//!
//! [`Engine`] loads a release folder and answers requests; docs/engine.md says what each module does.

mod error;

pub mod api;
pub mod cache;
pub mod chars;
pub mod config;
pub mod correct;
pub mod decode;
pub mod engine;
pub mod fixes;
pub mod infill;
pub mod lid;
pub mod llm;
pub mod mix;
pub mod rows;
pub mod simd;
pub mod slm;
pub mod text;
pub mod tokbytes;
pub mod vocab;
pub mod words;

pub use api::{Answer, FixAnswer, LoadOptions, Loaded, Millis, Plan, Request, Surface, Want};
pub use engine::Engine;
pub use error::{Error, Result};

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
