//! What the system tells a harness about itself: technical facts only (Accessibility error codes, roles, which path was taken, counts of
//! characters, rectangles, hotkey status codes), as JSON lines, through a function set once. Never a text: the constructors take numbers,
//! booleans and names of kinds; the few strings are role names, path names and key names.
//!
//! With no reporter set (the app), `emit` costs one atomic load.

use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

/// One fact: its kind and fields.
#[derive(Debug, Clone)]
pub struct Report {
    pub kind: &'static str,
    fields: Map<String, Value>,
}

impl Report {
    pub fn new(kind: &'static str) -> Report {
        Report { kind, fields: Map::new() }
    }

    pub fn num(mut self, k: &str, v: impl Into<f64>) -> Report {
        self.fields.insert(k.to_string(), json!(v.into()));
        self
    }

    pub fn int(mut self, k: &str, v: i64) -> Report {
        self.fields.insert(k.to_string(), json!(v));
        self
    }

    pub fn flag(mut self, k: &str, v: bool) -> Report {
        self.fields.insert(k.to_string(), json!(v));
        self
    }

    /// A name (a role, a path taken, a key); never a text.
    pub fn name(mut self, k: &str, v: &str) -> Report {
        self.fields.insert(k.to_string(), json!(v));
        self
    }

    pub fn rect(mut self, k: &str, r: Option<grayling_app::system::Rect>) -> Report {
        self.fields.insert(k.to_string(), r.map_or(Value::Null, |r| json!([r.x, r.y, r.w, r.h])));
        self
    }

    pub fn json(&self) -> Value {
        let mut m = Map::new();
        m.insert("kind".into(), json!(self.kind));
        for (k, v) in &self.fields {
            m.insert(k.clone(), v.clone());
        }
        Value::Object(m)
    }
}

/// Where reports go.
pub type Reporter = Arc<dyn Fn(Report) + Send + Sync>;

static ON: AtomicBool = AtomicBool::new(false);
static SINK: RwLock<Option<Reporter>> = RwLock::new(None);

/// Sets (or, with `None`, takes away) the function that gets the reports.
pub fn set_reporter(r: Option<Reporter>) {
    ON.store(r.is_some(), Ordering::SeqCst);
    if let Ok(mut s) = SINK.write() {
        *s = r;
    }
}

/// Whether anybody listens (so that a report that costs something is not made for nothing).
pub fn listening() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn emit(r: Report) {
    if !listening() {
        return;
    }
    let f = SINK.read().ok().and_then(|s| s.clone());
    if let Some(f) = f {
        f(r);
    }
}

/// Emits the report built by `f`, when somebody listens.
pub fn emit_with(f: impl FnOnce() -> Report) {
    if listening() {
        emit(f());
    }
}
