//! `<data>/host.log`: starts, stops and errors, 256 KB and one older (`host.log.1`). Never any text a person typed: only
//! fixed words, numbers, file names and the system's own error messages are written.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// The most a log file holds before it becomes the older one.
pub const MAX_BYTES: u64 = 256 * 1024;

pub struct Log {
    path: PathBuf,
    file: File,
    size: u64,
    max: u64,
}

fn open_append(path: &Path) -> std::io::Result<File> {
    let mut o = OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)
}

impl Log {
    pub fn open(path: &Path, max: u64) -> std::io::Result<Log> {
        if let Some(d) = path.parent() {
            fs::create_dir_all(d)?;
        }
        let file = open_append(path)?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(Log { path: path.to_path_buf(), file, size, max })
    }

    fn older(&self) -> PathBuf {
        let mut s = self.path.clone().into_os_string();
        s.push(".1");
        PathBuf::from(s)
    }

    pub fn write(&mut self, msg: &str) {
        let line = format!("{} {}\n", utc_stamp(SystemTime::now()), msg.replace(['\n', '\r'], " "));
        if self.size > 0 && self.size + line.len() as u64 > self.max {
            let _ = fs::rename(&self.path, self.older());
            if let Ok(f) = open_append(&self.path) {
                self.file = f;
                self.size = 0;
            }
        }
        if self.file.write_all(line.as_bytes()).is_ok() {
            self.size += line.len() as u64;
        }
    }
}

static LOG: Mutex<Option<Log>> = Mutex::new(None);

/// Starts logging to `path` (failing quietly: a host that cannot write its log still serves).
pub fn init(path: &Path) {
    if let Ok(l) = Log::open(path, MAX_BYTES) {
        *LOG.lock().unwrap() = Some(l);
    }
}

pub fn line(msg: &str) {
    if let Some(l) = LOG.lock().unwrap().as_mut() {
        l.write(msg);
    }
}

pub fn close() {
    *LOG.lock().unwrap() = None;
}

/// `2026-11-29T12:00:00Z`
pub fn utc_stamp(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn stamps() {
        assert_eq!(utc_stamp(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        assert_eq!(utc_stamp(UNIX_EPOCH + Duration::from_secs(1_795_000_000)), "2026-11-18T11:06:40Z");
        assert_eq!(utc_stamp(UNIX_EPOCH + Duration::from_secs(951_782_400 + 86_399)), "2000-02-29T23:59:59Z");
    }

    #[test]
    fn rotates_at_the_limit_and_keeps_one_older() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("host.log");
        let mut l = Log::open(&p, 400).unwrap();
        for i in 0..30 {
            l.write(&format!("line number {i}"));
        }
        let now = fs::metadata(&p).unwrap().len();
        let old = fs::metadata(d.path().join("host.log.1")).unwrap().len();
        assert!(now <= 400 && old <= 400 && old > 0, "{now} {old}");
        assert!(!d.path().join("host.log.2").exists());
        assert!(fs::read_to_string(&p).unwrap().contains("line number 29"));
        l.write("one\ntwo");
        assert!(fs::read_to_string(&p).unwrap().contains("one two"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
}
