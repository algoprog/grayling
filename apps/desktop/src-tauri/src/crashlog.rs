//! `<data>/app.log`: what a crash leaves behind, and nothing else (docs/design.md, "Trust").
//!
//! A panic writes **one technical line**: the time, the version, the system, the thread's name and the place in the source (file, line,
//! column). Never the panic's message (it can hold a value that was typed), never a backtrace of values, nothing of the text boxes.
//! Nothing is uploaded, ever: the file is for the person to read, and to attach to a bug report if they choose to. The file is at most 256
//! KB, with one older copy (`app.log.old`), as the engine host's log.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const MAX_BYTES: u64 = 256 * 1024;

static LOG: OnceLock<PathBuf> = OnceLock::new();

pub fn path(data: &Path) -> PathBuf {
    data.join("app.log")
}

/// Appends a technical line (`kind` and plain `key=value` facts: counts, codes and names of things, never what was typed).
pub fn line(kind: &str, facts: &str) {
    if let Some(p) = LOG.get() {
        write_line(p, &format!("{} {kind} {facts}", now()));
    }
}

fn now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    secs.to_string()
}

/// What goes in the line of a panic: only where it happened.
pub fn panic_line(version: &str, thread: &str, file: &str, line: u32, column: u32) -> String {
    let thread: String =
        thread.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '<' | '>')).take(40).collect();
    let file = file.replace('\\', "/");
    // Only the part of the path that is inside the source tree or a crate: never the person's folders.
    let file = file.rsplit_once("/src/").map_or_else(|| file.rsplit('/').next().unwrap_or("").to_string(), |(_, f)| format!("src/{f}"));
    format!(
        "{} panic version={version} os={} arch={} thread={thread} at={file}:{line}:{column}",
        now(),
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

fn write_line(path: &Path, text: &str) {
    if let Ok(m) = std::fs::metadata(path)
        && m.len() > MAX_BYTES
    {
        let _ = std::fs::rename(path, path.with_extension("log.old"));
    }
    if let Some(dir) = path.parent() {
        let _ = grayling_app::settings::create_private_dir(dir);
    }
    let mut o = std::fs::OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    if let Ok(mut f) = o.open(path) {
        let _ = writeln!(f, "{text}");
    }
}

/// Installs the panic hook: one technical line in `<data>/app.log`, and the place on stderr. The default hook, which prints the message,
/// is not called.
pub fn install(data: &Path, version: &'static str) {
    let _ = LOG.set(path(data));
    std::panic::set_hook(Box::new(move |info| {
        let (file, line, col) = info.location().map_or(("", 0, 0), |l| (l.file(), l.line(), l.column()));
        let thread = std::thread::current();
        let text = panic_line(version, thread.name().unwrap_or("unnamed"), file, line, col);
        if let Some(p) = LOG.get() {
            write_line(p, &text);
        }
        eprintln!("grayling-desktop: panic at {file}:{line}");
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_line_has_a_place_and_no_message() {
        let l = panic_line("0.1.0", "main", "/home/someone/grayling/crates/grayling-app/src/run.rs", 10, 5);
        assert!(l.contains("at=src/run.rs:10:5"), "{l}");
        assert!(!l.contains("someone"));
        let l = panic_line("0.1.0", "thread \"secret words\"", "C:\\Users\\Name\\x.rs", 1, 1);
        assert!(!l.contains("secret") || !l.contains("words\""), "{l}");
        assert!(!l.contains("Users"));
    }

    #[test]
    fn the_file_is_kept_small() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("app.log");
        let big = "x".repeat(1000);
        for _ in 0..300 {
            write_line(&p, &big);
        }
        assert!(std::fs::metadata(&p).unwrap().len() <= MAX_BYTES + 2000);
        assert!(p.with_extension("log.old").exists());
    }
}
