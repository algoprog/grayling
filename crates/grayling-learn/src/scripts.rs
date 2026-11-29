//! The trainer's Python scripts are in the program (python/grayling_train) and are written to `<data>/learn/py-<hash>/` when
//! that folder is missing: a new program with other scripts has a folder of its own, and an old one is removed.

use std::fs;
use std::path::{Path, PathBuf};

use crate::util::{fnv64, mk_private};

/// The launcher, then the package: every file `python -I train.py` really imports.
pub const FILES: &[(&str, &str)] = &[
    ("train.py", include_str!("../../../python/grayling_train/train.py")),
    ("grayling_train/__init__.py", include_str!("../../../python/grayling_train/grayling_train/__init__.py")),
    ("grayling_train/config.py", include_str!("../../../python/grayling_train/grayling_train/config.py")),
    ("grayling_train/fused_ce.py", include_str!("../../../python/grayling_train/grayling_train/fused_ce.py")),
    ("grayling_train/lid.py", include_str!("../../../python/grayling_train/grayling_train/lid.py")),
    ("grayling_train/model.py", include_str!("../../../python/grayling_train/grayling_train/model.py")),
    ("grayling_train/train.py", include_str!("../../../python/grayling_train/grayling_train/train.py")),
    ("grayling_train/vocab.py", include_str!("../../../python/grayling_train/grayling_train/vocab.py")),
];

const DONE: &str = ".complete";

/// A short name for exactly these scripts.
pub fn hash() -> String {
    let parts: Vec<&[u8]> = FILES.iter().flat_map(|(n, c)| [n.as_bytes(), c.as_bytes()]).collect();
    format!("{:016x}", fnv64(&parts))[..12].to_string()
}

pub fn folder(root: &Path) -> PathBuf {
    root.join(format!("py-{}", hash()))
}

/// The launcher's path (`train.py`), writing the scripts first when their folder is missing or was cut short.
pub fn ensure(root: &Path) -> std::io::Result<PathBuf> {
    let dir = folder(root);
    if dir.join(DONE).exists() && FILES.iter().all(|(n, _)| dir.join(n).exists()) {
        return Ok(dir.join("train.py"));
    }
    mk_private(root)?;
    let tmp = root.join(format!("py-{}.tmp-{}", hash(), std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    for (name, content) in FILES {
        let p = tmp.join(name);
        if let Some(parent) = p.parent() {
            mk_private(parent)?;
        }
        fs::write(&p, content)?;
    }
    fs::write(tmp.join(DONE), b"")?;
    let _ = fs::remove_dir_all(&dir);
    if let Err(e) = fs::rename(&tmp, &dir) {
        // Another process wrote it first: that one is as good.
        let _ = fs::remove_dir_all(&tmp);
        if !dir.join(DONE).exists() {
            return Err(e);
        }
    }
    Ok(dir.join("train.py"))
}

/// Removes the folders other programs wrote (and leftovers of a write that was cut short).
pub fn remove_stale(root: &Path) {
    let keep = format!("py-{}", hash());
    let Ok(rd) = fs::read_dir(root) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("py-") && name != keep {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}
