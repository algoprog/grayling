//! A JSON file, read whole and written whole.
//!
//! [`read`] gives `None` for a file that is missing, cannot be read or is not JSON: a damaged file reads as nothing kept. [`write`]
//! writes the new contents to a temporary file in the same folder and renames it over the file, so that a crash leaves the old
//! file or the new one, never half of each. On Unix the files are 0600 and the folders 0700 (folders made here, with their parents).

use serde_json::Value;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The JSON value in the file, or `None` when it is missing, unreadable or not JSON.
pub fn read(path: &Path) -> Option<Value> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Writes `value` to `path` whole: the folder is made if it is missing (0700), the value goes to a temporary file in the same folder
/// (0600), which is synced and renamed over `path`. A failure leaves `path` as it was and removes the temporary file.
pub fn write(path: &Path, value: &Value) -> io::Result<()> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    create_private_dir(dir)?;
    let bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    let (tmp, mut file) = create_temp(dir, path)?;
    let written = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    let renamed = written.and_then(|()| fs::rename(&tmp, path));
    if renamed.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    renamed?;
    sync_dir(dir);
    Ok(())
}

/// A folder and the folders above it that are missing, 0700 on Unix. Two callers making the same folder at once both succeed.
fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// A new temporary file beside `path`, with a name no other file has (the process, the time and a counter in the name).
fn create_temp(dir: &Path, path: &Path) -> io::Result<(PathBuf, File)> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    for attempt in 0..100 {
        let tmp = dir.join(format!(".{name}.{}.{nanos}.{attempt}.tmp", std::process::id()));
        match private_file(&tmp) {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "no free name for a temporary file"))
}

fn private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Makes the rename durable on Unix (a directory cannot be synced elsewhere); failing to do so is not an error of the write.
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    {
        if let Ok(d) = File::open(dir) {
            let _ = d.sync_all();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}
