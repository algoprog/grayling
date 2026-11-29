//! What goes wrong and what is going on, said so that a failure explains itself: technical facts only (HRESULTs and error codes,
//! control types, class names, framework ids, which path was taken, counts of characters). **Never text that was typed or read.**
//! A harness may log the texts of its own test boxes itself (`GRAYLING_E2E=1`); this crate never does.

use grayling_app::system::Key;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// Why something cannot be done, for the tray to explain later. Each is reported once.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Problem {
    /// The secure desktop has the input (the lock screen, the UAC prompt, Ctrl+Alt+Del): nothing can be read there, by design.
    SecureDesktop,
    /// The program with the focus runs with more rights than Grayling (as administrator): Windows does not let it be read.
    Elevated { exe: String },
    /// A hotkey could not be registered (another program holds it), with the Win32 error code.
    HotkeyTaken { key: Key, code: u32 },
    /// UI Automation could not be started (the HRESULT).
    UiaUnavailable { hresult: i32 },
    /// A program did not answer (hung): its exe name. Reported once for each.
    Hung { exe: String },
    /// The overlay could not be made or drawn (the HRESULT or error code, and where).
    Overlay { what: &'static str, code: i32 },
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::SecureDesktop => write!(f, "secure-desktop"),
            Problem::Elevated { exe } => write!(f, "elevated-program exe={exe}"),
            Problem::HotkeyTaken { key, code } => write!(f, "hotkey-taken key={} code={code}", crate::keys::name(*key)),
            Problem::UiaUnavailable { hresult } => write!(f, "uia-unavailable hresult=0x{:08X}", *hresult as u32),
            Problem::Hung { exe } => write!(f, "hung-program exe={exe}"),
            Problem::Overlay { what, code } => write!(f, "overlay what={what} code=0x{:08X}", *code as u32),
        }
    }
}

type Sink = Box<dyn Fn(&str) + Send + Sync>;
type Reporter = Box<dyn Fn(&Problem) + Send + Sync>;

#[derive(Default)]
struct Inner {
    seen: HashSet<Problem>,
    list: Vec<Problem>,
    sink: Option<Sink>,
    reporter: Option<Reporter>,
}

/// Where problems and facts go. Clones are the same one.
#[derive(Clone, Default)]
pub struct Diag(Arc<Mutex<Inner>>);

impl Diag {
    pub fn new() -> Diag {
        Diag::default()
    }

    /// Facts go to `f` as lines (no text that was typed: see the module docs).
    pub fn set_sink(&self, f: impl Fn(&str) + Send + Sync + 'static) {
        self.with(|i| i.sink = Some(Box::new(f)));
    }

    /// `f` is told of each new problem once (the tray shows it).
    pub fn set_reporter(&self, f: impl Fn(&Problem) + Send + Sync + 'static) {
        self.with(|i| i.reporter = Some(Box::new(f)));
    }

    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        match self.0.lock() {
            Ok(mut g) => f(&mut g),
            Err(p) => f(&mut p.into_inner()),
        }
    }

    /// A fact about what is going on.
    pub fn fact(&self, line: &str) {
        self.with(|i| {
            if let Some(s) = &i.sink {
                s(line);
            }
        });
    }

    /// A problem; true when it is new (and so was reported).
    pub fn problem(&self, p: Problem) -> bool {
        self.with(|i| {
            if !i.seen.insert(p.clone()) {
                return false;
            }
            i.list.push(p.clone());
            if let Some(s) = &i.sink {
                s(&format!("problem {p}"));
            }
            if let Some(r) = &i.reporter {
                r(&p);
            }
            true
        })
    }

    /// A hotkey problem is over (the key was registered): it is reported again if it comes back.
    pub fn problem_cleared(&self, p: &Problem) {
        if let Problem::HotkeyTaken { key, .. } = p {
            for q in self.problems() {
                if matches!(&q, Problem::HotkeyTaken { key: k, .. } if k == key) {
                    self.clear(&q);
                }
            }
        }
    }

    /// The problems met so far, each once, in the order they came.
    pub fn problems(&self) -> Vec<Problem> {
        self.with(|i| i.list.clone())
    }

    /// A problem is over (the program was closed, the key is free again): it will be reported again if it comes back.
    pub fn clear(&self, p: &Problem) {
        self.with(|i| {
            i.seen.remove(p);
            i.list.retain(|x| x != p);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_problem_is_reported_once() {
        let d = Diag::new();
        let n = Arc::new(AtomicUsize::new(0));
        let n2 = n.clone();
        d.set_reporter(move |_| {
            n2.fetch_add(1, Ordering::SeqCst);
        });
        assert!(d.problem(Problem::SecureDesktop));
        assert!(!d.problem(Problem::SecureDesktop));
        assert!(d.problem(Problem::Elevated { exe: "regedit".into() }));
        assert_eq!(n.load(Ordering::SeqCst), 2);
        d.clear(&Problem::SecureDesktop);
        assert!(d.problem(Problem::SecureDesktop));
        assert_eq!(d.problems().len(), 2);
    }

    #[test]
    fn problems_say_what_they_are() {
        let s = Problem::HotkeyTaken { key: Key::Tab, code: 1409 }.to_string();
        assert_eq!(s, "hotkey-taken key=Tab code=1409");
        assert_eq!(Problem::UiaUnavailable { hresult: -2147221008 }.to_string(), "uia-unavailable hresult=0x800401F0");
    }
}
