//! Bringing in what an earlier Hydor kept for itself (docs/protocol.md, "Bringing things in"), once, each only where the host has
//! none, so that a person who used word suggestions in Hydor starts with their counts, their kept words, their personal model and what
//! was downloaded, and nothing is learnt or fetched twice.
//!
//! | `adopt` field | What Hydor kept | What is done |
//! |---|---|---|
//! | `models` | the folder of its model cache (the one that holds the model folders) | the pinned files are linked in (nothing is downloaded); the small model is checked at once, the language model's file in the background |
//! | `personal` | a folder: `model.safetensors`, `config.json`, `meta.json`, `state.json` | **copied** to `<data>/personal` when there is none (the weights as a second name for the same file where the disk allows, the rest copied; its `base` says whether it is learnt again from this release) |
//! | `llama` | `<DATA_DIR>/suggest/llama`, holding a folder for each llama.cpp build | the pinned build's folder is **copied** (hard links where it can) |
//! | `usage` | its `suggest.usage` (JSON, camelCase) | becomes the client's counts when it has none |
//! | `judged` | its `suggest.judged` | the client's judged guesses when it has none |
//! | `kept` | its `suggest.kept` (a list) | merged with the words kept here |
//! | `settings` | its `suggest.settings` (what differs from its defaults) | `llm`, `quant`, `threads`, `personalise`, `schedule`, `userWeight`, `trainThreads`, `trainGpu`, each only where ours is still the default |
//! | `venv`, `venv_gpu` | the Python environments of its learning | **moved**, in the background and last, when they still run, and only when each is a real folder (not a symbolic link) whose real path is inside the folder it came from (`<data>/suggest/venv`: two levels up) |
//!
//! That order is the order of need: the answer comes when the models, the personal model, llama.cpp and the counts are in (all a
//! suggestion needs); the Python environments (a run of Python to try each, seconds) follow in a thread of their own.
//!
//! Nothing is ever taken out of an earlier Hydor's folder except an environment that is moved: what is brought in is made whole beside
//! its place (`<name>.adopting`, `<name>.partial`), renamed into it, and the source is left as it was, so that an older Hydor that is
//! still used goes on and a crash in the middle leaves both sides whole. A folder reached through a symbolic link is never moved from.
//!
//! What was adopted is kept by name in `<data>/adopted.json`, so that one that was brought in is never brought in a second time (a
//! setting the person changed back is not set again).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use grayling_fetch::Setup as Fetcher;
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
    me: Weak<RealAdopter>,
}

impl RealAdopter {
    pub fn new(data: impl Into<PathBuf>, store: Arc<FileStore>, fetcher: Arc<Fetcher>) -> Arc<RealAdopter> {
        let data = data.into();
        Arc::new_cyclic(|me| RealAdopter { data, store, fetcher, busy: Mutex::new(()), me: me.clone() })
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

fn private(p: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = p;
}

fn private_file(p: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = p;
}

fn beside(p: &Path, suffix: &str) -> PathBuf {
    let mut o = p.as_os_str().to_owned();
    o.push(suffix);
    PathBuf::from(o)
}

/// Makes `to` of the files `names` of `from`, whole beside it first (`<to>.adopting`), then renamed into place. The source is only read:
/// a file named in `linked` is given a second name where the disk allows (it is never written in place), the others are copied.
fn copy_files(from: &Path, to: &Path, names: &[&str], linked: &[&str]) -> io::Result<()> {
    let stage = beside(to, ".adopting");
    let _ = fs::remove_dir_all(&stage);
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    let made = (|| {
        fs::create_dir_all(&stage)?;
        private(&stage);
        for n in names {
            let (src, dst) = (from.join(n), stage.join(n));
            if !src.is_file() {
                continue;
            }
            if linked.contains(n) && fs::hard_link(&src, &dst).is_ok() {
                continue;
            }
            fs::copy(&src, &dst)?;
            private_file(&dst);
        }
        // (An empty folder that is in the way, such as a `personal` that only held a run's work, is no obstacle.)
        let _ = fs::remove_dir(to);
        fs::rename(&stage, to)
    })();
    if made.is_err() {
        let _ = fs::remove_dir_all(&stage);
    }
    made
}

/// Whether a folder may be moved: a real folder (not a symbolic link) whose real path is inside the folder it sits in two levels up
/// (`<data>/suggest/venv`), so that a link along the way cannot make this take something out of a folder it points to.
fn movable(p: &Path) -> bool {
    if !fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) {
        return false;
    }
    let (Ok(real), Some(base)) = (fs::canonicalize(p), p.parent().and_then(Path::parent)) else { return false };
    fs::canonicalize(base).is_ok_and(|b| real.starts_with(b))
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
        copy_files(dir, &mine, &["model.safetensors", "config.json", "meta.json", "state.json"], &["model.safetensors"])
            .map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// The Python environments, one after the other, in a thread of their own: each is tried (a run of Python) and moved when it runs.
    fn venvs_later(&self, items: Vec<(&'static str, PathBuf, bool)>) {
        let (fetcher, me) = (self.fetcher.clone(), self.me.clone());
        std::thread::spawn(move || {
            for (name, dir, gpu) in items {
                let r = if gpu { fetcher.adopt_gpu_venv(&dir) } else { fetcher.adopt_venv(&dir) };
                match r {
                    Ok(true) => {
                        log::line(&format!("adopt {name}: moved in"));
                        if let Some(me) = me.upgrade() {
                            me.remember(&[name.to_string()]);
                        }
                    }
                    Ok(false) => {}
                    Err(e) => log::line(&format!("adopt {name}: {e}")),
                }
            }
        });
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

        // First what a suggestion needs: the models (links), the personal model, llama.cpp.
        if let Some(dirs) = &what.models {
            let mut took = false;
            let mut err = None;
            for d in dirs.iter().take(8) {
                match folder(d) {
                    Ok(Some(d)) => took |= !self.fetcher.adopt_models(&d).done.is_empty(),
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
        if let Some(d) = &what.personal {
            run.note("personal", "personal".into(), in_folder(d, |d| self.personal(d)));
        }
        if let Some(d) = &what.llama {
            run.note("llama", "llama".into(), in_folder(d, |d| self.fetcher.adopt_llama(d).map_err(|e| e.to_string())));
        }
        // Then the counts, the words and the settings.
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
        self.remember(&run.keys);
        // Last, in the background: the Python environments (taken only when they are real folders).
        let mut later = vec![];
        for (name, d, gpu) in [("venv", &what.venv, false), ("venv_gpu", &what.venv_gpu, true)] {
            let Some(d) = d else { continue };
            if !fresh(name) {
                continue;
            }
            match folder(d) {
                Ok(Some(d)) if movable(&d) => later.push((name, d, gpu)),
                Ok(Some(d)) => log::line(&format!("adopt {name}: {} is a link, or not in the folder it is in: not moved", d.display())),
                Ok(None) => {}
                Err(e) => {
                    log::line(&format!("adopt {name}: {e}"));
                    run.errors.push(format!("{name}: {e}"));
                }
            }
        }
        if !later.is_empty() {
            self.venvs_later(later);
        }
        if run.done.is_empty() && !run.errors.is_empty() {
            return Err(run.errors.join("; "));
        }
        Ok(run.done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: [&str; 4] = ["model.safetensors", "config.json", "meta.json", "state.json"];

    #[test]
    fn a_folder_is_copied_whole_and_the_source_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let from = d.path().join("hydor/personal");
        fs::create_dir_all(from.join("train")).unwrap();
        for f in FILES {
            fs::write(from.join(f), f).unwrap();
        }
        fs::write(from.join("train/job.json"), "{}").unwrap();
        let to = d.path().join("data/personal");
        copy_files(&from, &to, &FILES, &["model.safetensors"]).unwrap();
        for f in FILES {
            assert_eq!(fs::read_to_string(from.join(f)).unwrap(), f, "the source is as it was");
            assert_eq!(fs::read_to_string(to.join(f)).unwrap(), f);
        }
        assert!(from.join("train/job.json").exists());
        assert!(!to.join("train").exists(), "a run's work is not taken");
        assert!(!beside(&to, ".adopting").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(
                fs::metadata(from.join("model.safetensors")).unwrap().ino(),
                fs::metadata(to.join("model.safetensors")).unwrap().ino(),
                "the weights: a second name"
            );
            assert_ne!(
                fs::metadata(from.join("state.json")).unwrap().ino(),
                fs::metadata(to.join("state.json")).unwrap().ino(),
                "what is written to is copied"
            );
        }
    }

    #[test]
    fn a_crash_in_the_middle_leaves_both_sides_whole_and_the_next_try_goes_through() {
        let d = tempfile::tempdir().unwrap();
        let from = d.path().join("hydor/personal");
        fs::create_dir_all(&from).unwrap();
        for f in FILES {
            fs::write(from.join(f), f).unwrap();
        }
        let to = d.path().join("data/personal");
        // What a crash left: a half-made stage beside the place (with a file that is not whole).
        let stage = beside(&to, ".adopting");
        fs::create_dir_all(&stage).unwrap();
        fs::write(stage.join("model.safetensors"), "half").unwrap();
        assert!(!to.exists(), "the place has nothing yet");
        copy_files(&from, &to, &FILES, &["model.safetensors"]).unwrap();
        assert_eq!(fs::read_to_string(to.join("model.safetensors")).unwrap(), "model.safetensors");
        assert!(!stage.exists());
        assert_eq!(fs::read_to_string(from.join("model.safetensors")).unwrap(), "model.safetensors");
        // A copy that cannot be finished (a file of the source is gone) leaves no place and no stage, and the source is as it was.
        let to2 = d.path().join("data/personal2");
        let broken = d.path().join("hydor/broken");
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join("model.safetensors"), "w").unwrap();
        fs::create_dir(broken.join("config.json")).unwrap(); // not a file: skipped, so the place is made of what is whole
        copy_files(&broken, &to2, &FILES, &[]).unwrap();
        assert!(!to2.join("config.json").exists());
    }

    #[test]
    fn only_real_folders_inside_their_own_folder_are_moved() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("hydor-data");
        let venv = data.join("suggest/venv");
        fs::create_dir_all(&venv).unwrap();
        assert!(movable(&venv), "a real folder inside its data folder");
        assert!(!movable(&data.join("suggest/nothing")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            // The mistake that was met: the folder is a link to a folder of someone else's (a live app's).
            let theirs = d.path().join("live-app/suggest/venv");
            fs::create_dir_all(&theirs).unwrap();
            let linked = data.join("suggest/venv-gpu");
            symlink(&theirs, &linked).unwrap();
            assert!(!movable(&linked), "a symbolic link is never moved from");
            // The folder that holds it is a link: its real path is somewhere else.
            let other = d.path().join("elsewhere");
            fs::create_dir_all(other.join("suggest/venv")).unwrap();
            let via = d.path().join("via");
            fs::create_dir_all(&via).unwrap();
            symlink(other.join("suggest"), via.join("suggest")).unwrap();
            assert!(!movable(&via.join("suggest/venv")), "a link along the way leads out of the folder");
        }
    }

    #[test]
    fn folders_must_be_whole_paths_of_folders() {
        assert!(folder("relative/dir").is_err());
        // An absolute path that is not there: `/` starts one on Unix, a drive does on Windows.
        let missing = if cfg!(windows) { r"C:\definitely\not\here" } else { "/definitely/not/here" };
        assert_eq!(folder(missing), Ok(None));
        assert!(folder(&std::env::temp_dir().to_string_lossy()).unwrap().is_some());
        let f = tempfile::NamedTempFile::new().unwrap();
        assert!(folder(&f.path().to_string_lossy()).is_err(), "a file is not a folder");
    }
}
