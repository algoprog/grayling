//! Unpacking an archive the safe way: a `.tar.gz` or a `.zip`, into `<to>.partial`; then the folder that holds the wanted program (at
//! most three levels down) is renamed to `to`.
//!
//! Safe: a name that is absolute, or has a `..` in it, is refused (the whole archive is); so is a link (symbolic or hard) that points
//! outside the folder: a symbolic link must be relative and have no `..` in it, so that nothing a link leads to can lie outside.
//! Devices and the like are left out. Nothing is made setuid.

use crate::download::{FetchError, failed};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// What an archive may hold, unpacked (a bomb that fills the disk is refused).
const MAX_UNPACKED: u64 = 4 << 30;

fn bad(archive: &str, why: impl fmt::Display) -> FetchError {
    FetchError::Failed(format!("Could not unpack {archive}: {why}"))
}
use std::fmt;

/// An entry's name inside the folder, with `strip` leading components dropped: `Ok(None)` when nothing is left (the folder itself).
/// Absolute names and `..` are refused.
pub fn safe_rel(name: &str, strip: usize) -> Result<Option<PathBuf>, String> {
    let name = name.replace('\\', "/");
    // A drive letter ("C:/x") is absolute on Windows, whatever system unpacks it.
    if name.as_bytes().get(1) == Some(&b':') && name.as_bytes()[0].is_ascii_alphabetic() {
        return Err(format!("{name} is an absolute path"));
    }
    let mut parts = Vec::new();
    for c in Path::new(&name).components() {
        match c {
            Component::Normal(p) => parts.push(p.to_os_string()),
            Component::CurDir => {}
            Component::ParentDir => return Err(format!("{name} leaves the folder")),
            Component::RootDir | Component::Prefix(_) => return Err(format!("{name} is an absolute path")),
        }
    }
    if parts.len() <= strip {
        return Ok(None);
    }
    Ok(Some(parts.into_iter().skip(strip).collect()))
}

/// A symbolic link's target: relative, with no `..`.
fn safe_target(target: &str, name: &str) -> Result<PathBuf, String> {
    let t = target.replace('\\', "/");
    if t.is_empty() {
        return Err(format!("the link {name} leads nowhere"));
    }
    for c in Path::new(&t).components() {
        match c {
            Component::Normal(_) | Component::CurDir => {}
            _ => return Err(format!("the link {name} leads out of the folder ({target})")),
        }
    }
    Ok(PathBuf::from(t))
}

fn sibling(to: &Path, suffix: &str) -> PathBuf {
    let mut s = to.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// The names `find` may have: itself, and with `.exe` on Windows.
pub fn program_names(find: &str, windows: bool) -> Vec<String> {
    let mut v = vec![find.to_string()];
    if windows && !find.to_ascii_lowercase().ends_with(".exe") {
        v.push(format!("{find}.exe"));
    }
    v
}

/// The folder under `dir` that holds a file with one of `names` (at most three levels down; `dir` itself first, then the subfolders in
/// the order of their names).
pub fn find_in(dir: &Path, names: &[String], depth: u32) -> Option<PathBuf> {
    if names.iter().any(|n| dir.join(n).is_file()) {
        return Some(dir.to_path_buf());
    }
    if depth == 0 {
        return None;
    }
    let mut subs: Vec<PathBuf> =
        fs::read_dir(dir).ok()?.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
    subs.sort();
    subs.into_iter().find_map(|s| find_in(&s, names, depth - 1))
}

#[cfg(unix)]
fn set_mode(p: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(p, fs::Permissions::from_mode(mode));
}
#[cfg(not(unix))]
fn set_mode(_: &Path, _: u32) {}

#[cfg(unix)]
fn symlink(target: &Path, at: &Path) -> io::Result<()> {
    let _ = fs::remove_file(at);
    std::os::unix::fs::symlink(target, at)
}
#[cfg(not(unix))]
fn symlink(_: &Path, _: &Path) -> io::Result<()> {
    Ok(()) // archives made for Windows have none; a link is left out rather than made with rights it may not have
}

fn make_parent(p: &Path) -> io::Result<()> {
    match p.parent() {
        Some(d) => fs::create_dir_all(d),
        None => Ok(()),
    }
}

/// Counts what has been unpacked.
struct Budget(u64);
impl Budget {
    fn take(&mut self, n: u64) -> bool {
        self.0 += n;
        self.0 <= MAX_UNPACKED
    }
}

fn write_file(dest: &Path, r: &mut dyn Read, mode: Option<u32>, budget: &mut Budget, cancel: &AtomicBool) -> Result<(), String> {
    make_parent(dest).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(dest);
    let mut out = File::create(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("stopped".into());
        }
        let n = r.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if !budget.take(n as u64) {
            return Err("it holds more than 4 GB".into());
        }
        io::Write::write_all(&mut out, &buf[..n]).map_err(|e| format!("{}: {e}", dest.display()))?;
    }
    drop(out);
    if let Some(m) = mode {
        set_mode(dest, (m & 0o777) | 0o600);
    }
    Ok(())
}

fn untar(archive: &Path, stage: &Path, strip: usize, cancel: &AtomicBool) -> Result<(), String> {
    let f = File::open(archive).map_err(|e| e.to_string())?;
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(io::BufReader::new(f)));
    let mut budget = Budget(0);
    for entry in ar.entries().map_err(|e| e.to_string())? {
        let mut e = entry.map_err(|e| e.to_string())?;
        let raw = e.path().map_err(|e| e.to_string())?.to_string_lossy().into_owned();
        let kind = e.header().entry_type();
        let mode = e.header().mode().ok();
        if kind.is_pax_global_extensions() || kind.is_pax_local_extensions() || kind.is_gnu_longname() || kind.is_gnu_longlink() {
            continue;
        }
        let Some(rel) = safe_rel(&raw, strip)? else { continue };
        let dest = stage.join(&rel);
        if kind.is_dir() {
            fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
            set_mode(&dest, mode.unwrap_or(0o755) | 0o700);
        } else if kind.is_file() || kind.is_contiguous() {
            write_file(&dest, &mut e, mode, &mut budget, cancel)?;
        } else if kind.is_symlink() {
            let target = e.link_name().map_err(|e| e.to_string())?.map(|t| t.to_string_lossy().into_owned()).unwrap_or_default();
            let target = safe_target(&target, &raw)?;
            make_parent(&dest).map_err(|e| e.to_string())?;
            symlink(&target, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        } else if kind.is_hard_link() {
            let target = e.link_name().map_err(|e| e.to_string())?.map(|t| t.to_string_lossy().into_owned()).unwrap_or_default();
            let Some(trel) = safe_rel(&target, strip)? else { return Err(format!("the link {raw} leads nowhere")) };
            let from = stage.join(trel);
            make_parent(&dest).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(&dest);
            if fs::hard_link(&from, &dest).is_err() {
                fs::copy(&from, &dest).map_err(|e| format!("{raw}: {e}"))?;
            }
        }
        // devices, fifos: left out
    }
    Ok(())
}

fn unzip(archive: &Path, stage: &Path, strip: usize, cancel: &AtomicBool) -> Result<(), String> {
    let f = File::open(archive).map_err(|e| e.to_string())?;
    let mut ar = zip::ZipArchive::new(io::BufReader::new(f)).map_err(|e| e.to_string())?;
    let mut budget = Budget(0);
    for i in 0..ar.len() {
        let mut e = ar.by_index(i).map_err(|e| e.to_string())?;
        let raw = e.name().map_err(|e| e.to_string())?.into_owned();
        let mode = e.unix_mode();
        let Some(rel) = safe_rel(&raw, strip)? else { continue };
        let dest = stage.join(&rel);
        if e.is_dir() {
            fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
        } else if mode.is_some_and(|m| m & 0o170000 == 0o120000) {
            let mut target = String::new();
            e.read_to_string(&mut target).map_err(|e| e.to_string())?;
            let target = safe_target(&target, &raw)?;
            make_parent(&dest).map_err(|e| e.to_string())?;
            symlink(&target, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        } else {
            write_file(&dest, &mut e, mode, &mut budget, cancel)?;
        }
    }
    Ok(())
}

/// Unpacks `archive` (`.tar.gz`, `.tgz` or `.zip`, told by its first bytes) and puts the folder that holds `find` at `to`.
pub fn unpack(archive: &Path, to: &Path, strip: usize, find: &str, cancel: &AtomicBool) -> Result<(), FetchError> {
    let name = archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stage = sibling(to, ".partial");
    let result = (|| -> Result<(), FetchError> {
        let mut magic = [0u8; 4];
        let n = File::open(archive).and_then(|mut f| f.read(&mut magic)).map_err(|e| bad(&name, e))?;
        let zip = n >= 2 && &magic[..2] == b"PK";
        let gz = n >= 2 && magic[..2] == [0x1f, 0x8b];
        if !zip && !gz {
            return Err(bad(&name, "it is not a .tar.gz or a .zip"));
        }
        let _ = fs::remove_dir_all(&stage);
        make_parent(to).map_err(|e| bad(&name, e))?;
        fs::create_dir_all(&stage).map_err(|e| bad(&name, e))?;
        let r = if zip { unzip(archive, &stage, strip, cancel) } else { untar(archive, &stage, strip, cancel) };
        if let Err(e) = r {
            return Err(if cancel.load(Ordering::Relaxed) { FetchError::Stopped } else { bad(&name, e) });
        }
        let names = program_names(find, cfg!(windows));
        let Some(at) = find_in(&stage, &names, 3) else { return failed(format!("The download {name} has no {find} in it")) };
        let _ = fs::remove_dir_all(to);
        if at == stage { fs::rename(&stage, to) } else { fs::rename(&at, to) }
            .map_err(|e| bad(&name, format!("it could not be put in its place: {e}")))?;
        if let Some(p) = names.iter().map(|n| to.join(n)).find(|p| p.is_file()) {
            set_mode(&p, 0o755);
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&stage);
    result
}
