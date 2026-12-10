//! What the engine host says to `grayling fetch` (a plan, one JSON line on its stdin) and what it hears back (progress, JSON lines on
//! its stdout).
//!
//! ```text
//! → {"files": [{"url": "https://…", "dest": "/data/x.bin", "bytes": 123, "sha256": "…"}], "stall_secs": 60}
//! ← {"file": "/data/x.bin", "done": 1024, "total": 123456}
//! ← {"file": "/data/x.bin", "done": 123456, "total": 123456, "phase": "check"}
//! ← {"done": true}                       (all files are there)
//! ← {"error": "…"}                       (it could not: the text can be shown to the person)
//! ```
//!
//! The plan's stdin stays open while the child works: closing it (or the parent going away) stops the child, which keeps what it has
//! of a file (`<dest>.part`) for the next time.

use serde::{Deserialize, Serialize};

/// A download that gets no data for this long is given up (a stalled connection would hold the set-up for ever).
pub const STALL_SECS: u64 = 60;

fn stall_default() -> u64 {
    STALL_SECS
}

/// What to download.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub files: Vec<PlanFile>,
    /// No data for this many seconds is an error (0 means [`STALL_SECS`]).
    #[serde(default = "stall_default")]
    pub stall_secs: u64,
    /// The waits, in milliseconds, before each new try of a transfer that failed for a reason that passes (None: 2, 5, 15, 30 and 60 seconds;
    /// an empty list: no tries again). A knob for tests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_ms: Option<Vec<u64>>,
}

/// One file: where from, where to, and what it must be.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanFile {
    /// `https://…` (`http://127.0.0.1…` too, for tests).
    pub url: String,
    /// The file's place (its folder is made). With `unpack`, the archive's place: it is removed once unpacked.
    pub dest: String,
    /// Its size, when known: checked once it has come, and the disk space is checked for it first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// Its SHA-256 (lower-case hex), when known: a file that differs is removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// The file is a `.tar.gz` or `.zip` to unpack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpack: Option<Unpack>,
}

/// How an archive is unpacked: into `<to>.partial`, then the folder that holds the program `find` (at most three levels down) is
/// renamed to `to`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Unpack {
    pub to: String,
    /// Leading path components dropped from every name (like `tar --strip-components`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub strip: u32,
    /// The program that must be in the folder (`llama-server`: `llama-server.exe` is taken on Windows). It is made executable on Unix.
    pub find: String,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// What the child is doing now, apart from downloading.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// All the bytes are there; the SHA-256 is being checked.
    Check,
    /// The archive is being unpacked.
    Unpack,
}

/// One line of the child's stdout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Progress {
    /// A file (its `dest` as the plan gave it): the bytes there are of it so far, and how many there will be (0: not known).
    File {
        file: String,
        done: u64,
        total: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        phase: Option<Phase>,
    },
    /// The last line of a plan that went through: `{"done": true}`.
    Done { done: bool },
    /// The last line of one that did not: a sentence for the person.
    Error { error: String },
}

impl Progress {
    pub fn file(file: &str, done: u64, total: u64) -> Progress {
        Progress::File { file: file.to_string(), done, total, phase: None }
    }
    pub fn phase(file: &str, done: u64, total: u64, phase: Phase) -> Progress {
        Progress::File { file: file.to_string(), done, total, phase: Some(phase) }
    }
    /// The line as written (no newline).
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).expect("progress is plain data")
    }
    pub fn parse(line: &str) -> Result<Progress, serde_json::Error> {
        serde_json::from_str(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_round_trips_and_has_defaults() {
        let p: Plan = serde_json::from_str(r#"{"files":[{"url":"https://a/b","dest":"/x/b"}]}"#).unwrap();
        assert_eq!(p.stall_secs, 60);
        assert_eq!(p.retry_ms, None);
        assert_eq!(p.files[0].bytes, None);
        assert!(p.files[0].unpack.is_none());
        let q = Plan {
            files: vec![PlanFile {
                url: "https://a/b.tar.gz".into(),
                dest: "/x/b.tar.gz".into(),
                bytes: Some(5),
                sha256: Some("ab".into()),
                unpack: Some(Unpack { to: "/x/b".into(), strip: 1, find: "prog".into() }),
            }],
            stall_secs: 7,
            retry_ms: Some(vec![5, 10]),
        };
        assert_eq!(serde_json::from_str::<Plan>(&serde_json::to_string(&q).unwrap()).unwrap(), q);
        let u: Unpack = serde_json::from_str(r#"{"to":"/t","find":"f"}"#).unwrap();
        assert_eq!(u.strip, 0);
    }

    #[test]
    fn progress_lines_are_told_apart() {
        for p in [
            Progress::file("a", 1, 2),
            Progress::phase("a", 2, 2, Phase::Check),
            Progress::phase("a", 2, 2, Phase::Unpack),
            Progress::Done { done: true },
            Progress::Error { error: "no".into() },
        ] {
            assert_eq!(Progress::parse(&p.to_line()).unwrap(), p, "{}", p.to_line());
        }
        assert_eq!(Progress::Done { done: true }.to_line(), r#"{"done":true}"#);
        assert_eq!(Progress::file("a", 1, 2).to_line(), r#"{"file":"a","done":1,"total":2}"#);
        assert_eq!(Progress::parse(r#"{"file":"a","done":1,"total":2,"future":"x"}"#).unwrap(), Progress::file("a", 1, 2));
        assert!(Progress::parse("{}").is_err());
    }
}
