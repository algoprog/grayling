//! Bringing in what an earlier Hydor kept for itself (docs/protocol.md, "Bringing things in"), once, each only where the host has
//! none, so that a person who used word suggestions in Hydor starts with their counts, their kept words, their personal model and what
//! was downloaded, and nothing is learnt or fetched twice.
//!
//! | `adopt` field | What Hydor kept | What is done |
//! |---|---|---|
//! | `usage` | its `suggest.usage` (JSON, camelCase) | becomes the client's counts when it has none |
//! | `judged` | its `suggest.judged` | the client's judged guesses when it has none |
//! | `kept` | its `suggest.kept` (a list) | merged with the words kept here |
//! | `settings` | its `suggest.settings` (what differs from its defaults) | `llm`, `quant`, `threads`, `personalise`, `schedule`, `userWeight`, `trainThreads`, `trainGpu`, each only where ours is still the default |
//! | `personal` | a folder: `model.safetensors`, `config.json`, `meta.json`, `state.json` | becomes `<data>/personal` when there is none (its `base` says whether it is learnt again from this release) |
//! | `llama` | `<DATA_DIR>/suggest/llama`, holding a folder for each llama.cpp build | the pinned build's folder, when it is there |
//! | `venv`, `venv_gpu` | the Python environments of its learning | taken when they still run (`grayling-fetch`) |
//! | `models` | folders of its model cache | the pinned files in them are linked in (nothing is downloaded) |
//!
//! Every move of a folder is safe against a crash in the middle: what is to be brought in is made whole beside its place under a name
//! that is not the place's (`<name>.adopting`), then renamed into it, and only then is the source removed. A crash before the rename leaves
//! the source as it was (and the next `adopt` does it again); one after leaves the source, which is only a copy by then.
//!
//! What was adopted is kept by name in `<data>/adopted.json`, so that one that was brought in is never brought in a second time (a
//! setting the person changed back is not set again).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use grayling_fetch::{Setup as Fetcher, pins};
use grayling_learn::personal::{Layout, has_personal};
use grayling_protocol::messages::{Adopt, Settings};
use grayling_store::jsonfile;
use serde_json::{Map, Value, json};

use crate::log;
use crate::seams::{Adopter, Store, Who};
use crate::store::FileStore;

pub struct RealAdopter {
    data: PathBuf,
    store: Arc<FileStore>,
    fetcher: Arc<Fetcher>,
    /// One `adopt` at a time.
    busy: Mutex<()>,
}

impl RealAdopter {
    pub fn new(data: impl Into<PathBuf>, store: Arc<FileStore>, fetcher: Arc<Fetcher>) -> Arc<RealAdopter> {
        Arc::new(RealAdopter { data: data.into(), store, fetcher, busy: Mutex::new(()) })
    }

    fn adopted_file(&self) -> PathBuf {
        self.data.join("adopted.json")
    }

    fn adopted(&self) -> Vec<String> {
        jsonfile::read(&self.adopted_file())
            .and_then(|v| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()))
            .unwrap_or_default()
    }

    fn remember(&self, names: &[String]) {
        let mut all = self.adopted();
        for n in names {
            if !all.contains(n) {
                all.push(n.clone());
            }
        }
        let _ = jsonfile::write(&self.adopted_file(), &json!(all));
    }
}

/// A folder given to `adopt`: an absolute path. None when nothing is there (it was adopted before, or never was): nothing to do, no error.
fn folder(s: &str) -> Result<Option<PathBuf>, String> {
    let p = PathBuf::from(s);
    if !p.is_absolute() {
        return Err(format!("{s}: give the folder's whole path"));
    }
    if !p.exists() {
        return Ok(None);
    }
    if !p.is_dir() {
        return Err(format!("{s}: not a folder"));
    }
    Ok(Some(p))
}

/// What `f` makes of the folder, or nothing done when it is not there.
fn in_folder(s: &str, f: impl FnOnce(&Path) -> Result<bool, String>) -> Result<bool, String> {
    folder(s)?.map_or(Ok(false), |d| f(&d))
}

/// The files of a folder, linked (else copied) into `to`.
fn bring_files(from: &Path, to: &Path, names: &[&str]) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for n in names {
        let (src, dst) = (from.join(n), to.join(n));
        if !src.exists() {
            continue;
        }
        if fs::hard_link(&src, &dst).is_err() {
            fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

fn private(p: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o700));
        if let Ok(rd) = fs::read_dir(p) {
            for e in rd.flatten() {
                let _ = fs::set_permissions(e.path(), fs::Permissions::from_mode(0o600));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = p;
}

fn beside(p: &Path, suffix: &str) -> PathBuf {
    let mut o = p.as_os_str().to_owned();
    o.push(suffix);
    PathBuf::from(o)
}

/// Makes `to` of the files `names` of `from` and takes `from` away: whole beside `to` first (a crash leaves `from` alone), then renamed
/// into place, then the source goes.
fn move_files(from: &Path, to: &Path, names: &[&str]) -> io::Result<()> {
    let stage = beside(to, ".adopting");
    let _ = fs::remove_dir_all(&stage);
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Err(e) = bring_files(from, &stage, names) {
        let _ = fs::remove_dir_all(&stage);
        return Err(e);
    }
    private(&stage);
    // (An empty folder that is in the way, such as a `personal` that only held a run's work, is no obstacle.)
    let _ = fs::remove_dir(to);
    if let Err(e) = fs::rename(&stage, to) {
        let _ = fs::remove_dir_all(&stage);
        return Err(e);
    }
    let _ = fs::remove_dir_all(from);
    Ok(())
}

/// A whole tree moved: renamed when it can be, else copied beside the place and renamed from there; the source goes last.
fn move_tree(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let stage = beside(to, ".adopting");
    let _ = fs::remove_dir_all(&stage);
    let copied = copy_tree(from, &stage).and_then(|()| {
        let _ = fs::remove_dir_all(to);
        fs::rename(&stage, to)
    });
    if let Err(e) = copied {
        let _ = fs::remove_dir_all(&stage);
        return Err(e);
    }
    let _ = fs::remove_dir_all(from);
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let t = e.file_type()?;
        if t.is_dir() {
            copy_tree(&src, &dst)?;
        } else if t.is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(fs::read_link(&src)?, &dst)?;
        } else {
            fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

impl RealAdopter {
    fn settings(&self, v: &Value) -> bool {
        let Value::Object(theirs) = v else { return false };
        let ours = self.store.settings();
        let (mine, def) = (serde_json::to_value(&ours).unwrap_or_default(), serde_json::to_value(Settings::default()).unwrap_or_default());
        let mut next = ours.clone();
        for (hydor, name) in [
            ("llm", "llm"),
            ("quant", "quant"),
            ("threads", "threads"),
            ("personalise", "personalise"),
            ("schedule", "schedule"),
            ("userWeight", "user_weight"),
            ("trainThreads", "train_threads"),
            ("trainGpu", "train_gpu"),
        ] {
            let Some(val) = theirs.get(hydor) else { continue };
            // Only where ours is still the default.
            if mine.get(name) != def.get(name) {
                continue;
            }
            let patch = Value::Object(Map::from_iter([(name.to_string(), val.clone())]));
            if let Ok(n) = next.merged(&patch) {
                next = n;
            }
        }
        next != ours && self.store.save_settings(&next).is_ok()
    }

    fn personal(&self, dir: &Path) -> Result<bool, String> {
        let layout = Layout::new(&self.data);
        let mine = layout.personal();
        if has_personal(&mine) || layout.next().exists() || layout.prev().exists() {
            return Ok(false);
        }
        let whole = ["model.safetensors", "config.json", "state.json"].iter().all(|f| dir.join(f).is_file());
        if !whole {
            return Err(format!("{}: not a personal model (it needs model.safetensors, config.json and state.json)", dir.display()));
        }
        move_files(dir, &mine, &["model.safetensors", "config.json", "meta.json", "state.json"]).map_err(|e| e.to_string())?;
        Ok(true)
    }

    fn llama(&self, dir: &Path) -> Result<bool, String> {
        let target = self.fetcher.llama_folder();
        if self.fetcher.llama_binary().is_some() {
            return Ok(false);
        }
        let exe = self.fetcher.platform().exe("llama-server");
        // The folder holds one folder for each build of llama.cpp (named by its tag); only the pinned build is of use.
        let from = [dir.join(&self.fetcher.pins().llama_tag), dir.to_path_buf()].into_iter().find(|d| d.join(&exe).is_file());
        let Some(from) = from else { return Ok(false) };
        if from == dir && dir.file_name().is_none_or(|n| n.to_string_lossy() != pins::LLAMA_TAG) {
            return Ok(false);
        }
        move_tree(&from, &target).map_err(|e| e.to_string())?;
        Ok(true)
    }
}

/// What one `adopt` came to.
#[derive(Default)]
struct Run {
    done: Vec<String>,
    keys: Vec<String>,
    errors: Vec<String>,
}

impl Run {
    /// `name` is what is answered, `key` what is remembered (counts belong to a client).
    fn note(&mut self, name: &str, key: String, r: Result<bool, String>) {
        match r {
            Ok(true) => {
                self.done.push(name.to_string());
                self.keys.push(key);
            }
            Ok(false) => {}
            Err(e) => {
                log::line(&format!("adopt {name}: {e}"));
                self.errors.push(format!("{name}: {e}"));
            }
        }
    }
}

impl Adopter for RealAdopter {
    fn adopt(&self, who: &Who, what: &Adopt) -> Result<Vec<String>, String> {
        let _one = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        let before = self.adopted();
        let fresh = |key: &str| !before.iter().any(|d| d == key);
        let mut run = Run::default();

        if let Some(v) = &what.usage {
            let key = format!("usage:{}:{}", who.client, who.instance);
            if fresh(&key) {
                run.note("usage", key, Ok(self.store.import_usage(who, v)));
            }
        }
        if let Some(v) = &what.judged {
            let key = format!("judged:{}", who.client);
            if fresh(&key) {
                run.note("judged", key, Ok(self.store.import_judged(who, v)));
            }
        }
        if let Some(v) = &what.kept {
            run.note("kept", "kept".into(), Ok(fresh("kept") && self.store.import_kept(v)));
        }
        if let Some(v) = &what.settings {
            run.note("settings", "settings".into(), Ok(fresh("settings") && self.settings(v)));
        }
        if let Some(d) = &what.personal {
            run.note("personal", "personal".into(), in_folder(d, |d| self.personal(d)));
        }
        if let Some(d) = &what.llama {
            run.note("llama", "llama".into(), in_folder(d, |d| self.llama(d)));
        }
        for (name, d, gpu) in [("venv", &what.venv, false), ("venv_gpu", &what.venv_gpu, true)] {
            if let Some(d) = d {
                let r = in_folder(d, |d| {
                    let r = if gpu { self.fetcher.adopt_gpu_venv(d) } else { self.fetcher.adopt_venv(d) };
                    r.map_err(|e| e.to_string())
                });
                run.note(name, name.into(), r);
            }
        }
        if let Some(dirs) = &what.models {
            let mut took = false;
            let mut err = None;
            for d in dirs.iter().take(8) {
                match folder(d) {
                    Ok(Some(d)) => took |= !self.fetcher.adopt_models(&d).is_empty(),
                    Ok(None) => {}
                    Err(e) => err = Some(e),
                }
            }
            let r = match err {
                Some(e) if !took => Err(e),
                _ => Ok(took),
            };
            run.note("models", "models".into(), r);
        }
        self.remember(&run.keys);
        if run.done.is_empty() && !run.errors.is_empty() {
            return Err(run.errors.join("; "));
        }
        Ok(run.done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_moved_whole_or_not_at_all() {
        let d = tempfile::tempdir().unwrap();
        let from = d.path().join("hydor/personal");
        fs::create_dir_all(from.join("train")).unwrap();
        for f in ["model.safetensors", "config.json", "meta.json", "state.json"] {
            fs::write(from.join(f), f).unwrap();
        }
        fs::write(from.join("train/job.json"), "{}").unwrap();
        let to = d.path().join("data/personal");
        move_files(&from, &to, &["model.safetensors", "config.json", "meta.json", "state.json"]).unwrap();
        assert!(!from.exists());
        assert_eq!(fs::read_to_string(to.join("config.json")).unwrap(), "config.json");
        assert!(!to.join("train").exists(), "a run's work is not taken");
        assert!(!beside(&to, ".adopting").exists());
    }

    #[test]
    fn a_tree_is_moved_by_rename() {
        let d = tempfile::tempdir().unwrap();
        let from = d.path().join("a/b");
        fs::create_dir_all(from.join("lib")).unwrap();
        fs::write(from.join("lib/x"), "x").unwrap();
        move_tree(&from, &d.path().join("c/d")).unwrap();
        assert_eq!(fs::read_to_string(d.path().join("c/d/lib/x")).unwrap(), "x");
        assert!(!from.exists());
    }

    #[test]
    fn folders_must_be_whole_paths_of_folders() {
        assert!(folder("relative/dir").is_err());
        assert_eq!(folder("/definitely/not/here"), Ok(None));
        assert!(folder(&std::env::temp_dir().to_string_lossy()).unwrap().is_some());
        let f = tempfile::NamedTempFile::new().unwrap();
        assert!(folder(&f.path().to_string_lossy()).is_err(), "a file is not a folder");
    }
}
