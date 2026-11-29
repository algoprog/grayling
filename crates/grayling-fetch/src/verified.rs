//! What was checked once is not checked again: a small file in the cache (`.verified.json`) remembers, for a file, its SHA-256 by
//! what a file's identity is (its size, its modification time and, where there is one, its inode). Hashing the models (a gigabyte)
//! is then done once per file for ever, wherever it is linked or copied to (a hard link is the same inode and time). A file that is
//! written to again changes its size or its time and is hashed again; one that is only touched is too (the time is part of the key).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

/// The most entries kept (the oldest-written go first when more are added).
const MAX: usize = 400;

pub(crate) struct Verified {
    path: PathBuf,
    map: Mutex<Option<HashMap<String, String>>>,
}

/// A file's identity: `<inode>:<size>:<modified, ns>`; None when it is not a readable file.
fn identity(p: &Path) -> Option<String> {
    let m = fs::metadata(p).ok().filter(|m| m.is_file())?;
    let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        m.ino()
    };
    // (Where a file has no inode to ask for, the path stands in for it.)
    #[cfg(not(unix))]
    let ino = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        p.hash(&mut h);
        h.finish()
    };
    Some(format!("{ino}:{}:{t}", m.len()))
}

impl Verified {
    pub(crate) fn new(path: PathBuf) -> Verified {
        Verified { path, map: Mutex::new(None) }
    }

    fn with<R>(&self, f: impl FnOnce(&mut HashMap<String, String>) -> R) -> R {
        let mut g = self.map.lock().unwrap_or_else(|e| e.into_inner());
        let m = g.get_or_insert_with(|| {
            fs::read(&self.path).ok().and_then(|b| serde_json::from_slice::<HashMap<String, String>>(&b).ok()).unwrap_or_default()
        });
        f(m)
    }

    /// The SHA-256 remembered for the file as it is now.
    pub(crate) fn known(&self, p: &Path) -> Option<String> {
        let id = identity(p)?;
        self.with(|m| m.get(&id).cloned())
    }

    /// Remembers the SHA-256 of the file as it is now (it was just computed from it).
    pub(crate) fn remember(&self, p: &Path, sha: &str) {
        let Some(id) = identity(p) else { return };
        let snapshot = self.with(|m| {
            if m.len() >= MAX {
                let drop: Vec<String> = m.keys().take(m.len() - MAX + 1).cloned().collect();
                for k in drop {
                    m.remove(&k);
                }
            }
            m.insert(id, sha.to_ascii_lowercase());
            serde_json::to_vec(m).ok()
        });
        if let Some(bytes) = snapshot {
            // Whole or not at all: written beside, then renamed (a crash leaves the file as it was).
            let mut t = self.path.as_os_str().to_owned();
            t.push(format!(".{}.tmp", std::process::id()));
            let t = PathBuf::from(t);
            if let Some(d) = self.path.parent() {
                let _ = fs::create_dir_all(d);
            }
            if fs::write(&t, bytes).and_then(|_| fs::rename(&t, &self.path)).is_err() {
                let _ = fs::remove_file(&t);
            }
        }
    }
}
