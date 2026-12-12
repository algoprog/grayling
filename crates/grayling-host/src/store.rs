//! The host's `Store` over `grayling-store`: the settings, the counts of each client, the judged guesses and the thresholds fitted from
//! them, the kept words, and the day word suggestions were first wanted. Every file is read and written whole (a temporary file, then a
//! rename; 0600); the stores of that crate have `&mut self` and no threads, so they sit behind one mutex here.
//!
//! ```text
//! <data>/settings.json                         only what differs from the default
//! <data>/kept.json                             the words kept as typed
//! <data>/used.json                             {"at": ms}: when suggestions were first wanted
//! <data>/clients/<client>[@<instance>]/usage.json   counts only
//! <data>/clients/<client>/judged.json          judged guesses by plan, under the model that made them
//! ```
//!
//! The thresholds fitted to a client's writing are worked out for a precision and kept until what was judged changes: a request for a
//! suggestion asks for them every time.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use grayling_protocol::messages as wire;
use grayling_store::judged::{self, Bins, Calibration, Judged, JudgedStore};
use grayling_store::kept::{self, KeptStore};
use grayling_store::usage::{self, UsageStore};
use grayling_store::{jsonfile, judged_file, kept_file, settings_file, usage_file};
use serde_json::{Value, json};

use crate::seams::{Setup, Store, Who};

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// What the thresholds are fitted for: the client, the score key of the model in use, and the precision.
type FitKey = (String, String, u64);

struct Inner {
    settings: wire::Settings,
    used: Option<u64>,
    kept: KeptStore,
    kept_set: HashSet<String>,
    fits: HashMap<FitKey, Option<BTreeMap<String, f64>>>,
    /// The release's thresholds with the app's points, by the release folder they were read for.
    release: Option<(PathBuf, Calibration)>,
}

pub struct FileStore {
    root: PathBuf,
    /// Which model is in use and what its release says (for the key the judged guesses are kept under, and the thresholds).
    setup: Arc<dyn Setup>,
    inner: Mutex<Inner>,
}

impl FileStore {
    pub fn new(root: impl Into<PathBuf>, setup: Arc<dyn Setup>) -> Arc<FileStore> {
        let root = root.into();
        let settings = jsonfile::read(&settings_file(&root)).map(|v| wire::Settings::from_kept(&v)).unwrap_or_default();
        let used = jsonfile::read(&root.join("used.json")).and_then(|v| v.get("at")?.as_u64()).filter(|at| *at > 0);
        let kept = KeptStore::new(kept_file(&root));
        let kept_set = kept.read().into_iter().collect();
        Arc::new(FileStore {
            root,
            setup,
            inner: Mutex::new(Inner { settings, used, kept, kept_set, fits: HashMap::new(), release: None }),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The key the judged guesses are kept under: the kind of small model in use, its release (`local` for a folder of one's own), and
    /// what the engine's confidence means.
    fn score_key(&self) -> String {
        match self.setup.ready() {
            Ok(p) => judged::score_key(p.personal.is_some(), p.revision()),
            Err(_) => judged::score_key(false, "none"),
        }
    }

    fn judged_store(&self, who: &Who) -> JudgedStore {
        JudgedStore::new(judged_file(&self.root, &who.client))
    }

    fn usage_store(&self, who: &Who) -> UsageStore {
        UsageStore::new(usage_file(&self.root, &who.client, &who.instance))
    }

    fn forget_fits(g: &mut Inner, client: &str) {
        g.fits.retain(|k, _| k.0 != client);
    }

    // ---- what an earlier Hydor kept (adopt.rs) ---------------------------------------------------------------------------------

    /// Takes Hydor's counts (its `suggest.usage`) for this client, when it has none. True when it did.
    pub fn import_usage(&self, who: &Who, v: &Value) -> bool {
        let _g = self.lock();
        self.usage_store(who).import(v, now_ms()).unwrap_or(false)
    }

    /// Takes Hydor's judged guesses (its `suggest.judged`) for this client, when it has none. True when it did.
    pub fn import_judged(&self, who: &Who, v: &Value) -> bool {
        let mut g = self.lock();
        let done = self.judged_store(who).import(v).unwrap_or(false);
        if done {
            FileStore::forget_fits(&mut g, &who.client);
        }
        done
    }

    /// Merges Hydor's kept words (its `suggest.kept`, a list) with ours. True when the list had words.
    pub fn import_kept(&self, v: &Value) -> bool {
        let mut g = self.lock();
        let had = g.kept.read().len();
        match g.kept.import(v) {
            Ok(n) => {
                g.kept_set = g.kept.read().into_iter().collect();
                n != had
            }
            Err(_) => false,
        }
    }

    // ---- the thresholds -------------------------------------------------------------------------------------------------------

    /// The release's table (its `calibration.json`) with the app's points, read once per release folder; empty when the file is not
    /// there (nothing to hold a fit to).
    fn release_calibration(g: &mut Inner, dir: &Path, points: Option<&Calibration>) -> Calibration {
        if g.release.as_ref().is_none_or(|(d, _)| d != dir) {
            let own: Option<Calibration> = std::fs::read(dir.join("calibration.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
            let Some(own) = own else { return Calibration::new() };
            g.release = Some((dir.to_path_buf(), judged::with_points(&own, points)));
        }
        g.release.as_ref().map(|(_, c)| c.clone()).unwrap_or_default()
    }
}

fn counts_in(c: &wire::Counts) -> usage::Counts {
    usage::Counts::clean(&serde_json::to_value(c).unwrap_or_default()).unwrap_or_default()
}

fn counts_out(c: &usage::Counts) -> wire::Counts {
    serde_json::from_value(c.to_json()).unwrap_or_default()
}

fn usage_out(u: &usage::Usage) -> wire::Usage {
    wire::Usage {
        since: u.since,
        total: counts_out(&u.total),
        today: counts_out(&u.today),
        week: counts_out(&u.week),
        month: counts_out(&u.month),
        year: counts_out(&u.year),
    }
}

fn thresholds_out(t: &judged::Thresholds) -> wire::Thresholds {
    wire::Thresholds { judged: t.judged, needed: t.needed, fitted: t.fitted }
}

fn judged_in(j: &wire::Judged) -> Judged {
    j.iter()
        .map(|(plan, b)| {
            (plan.clone(), Bins { right: b.right.iter().map(|n| *n as f64).collect(), total: b.total.iter().map(|n| *n as f64).collect() })
        })
        .collect()
}

impl Store for FileStore {
    fn settings(&self) -> wire::Settings {
        self.lock().settings.clone()
    }

    fn save_settings(&self, s: &wire::Settings) -> Result<(), String> {
        let mut g = self.lock();
        jsonfile::write(&settings_file(&self.root), &Value::Object(s.diff())).map_err(|e| e.to_string())?;
        g.settings = s.clone();
        Ok(())
    }

    fn used_at(&self) -> Option<u64> {
        self.lock().used
    }

    fn mark_used(&self, at: u64) {
        let mut g = self.lock();
        if g.used.is_none() {
            let at = at.max(1);
            if jsonfile::write(&self.root.join("used.json"), &json!({ "at": at })).is_ok() {
                g.used = Some(at);
            }
        }
    }

    fn add_usage(&self, who: &Who, report: &wire::UsageReport) -> (wire::Usage, wire::Thresholds) {
        let key = self.score_key();
        {
            let mut g = self.lock();
            let _ = self.usage_store(who).add(&counts_in(&report.counts), now_ms());
            if !report.judged.is_empty() {
                let _ = self.judged_store(who).add(&key, &judged_in(&report.judged));
                FileStore::forget_fits(&mut g, &who.client);
            }
        }
        self.usage(who)
    }

    fn usage(&self, who: &Who) -> (wire::Usage, wire::Thresholds) {
        let key = self.score_key();
        let _g = self.lock();
        let u = self.usage_store(who).read(now_ms());
        let t = judged::thresholds_of(&self.judged_store(who).read(&key));
        (usage_out(&u), thresholds_out(&t))
    }

    fn reset_usage(&self, who: &Who) {
        let mut g = self.lock();
        let _ = self.usage_store(who).reset(now_ms());
        let _ = self.judged_store(who).reset();
        FileStore::forget_fits(&mut g, &who.client);
    }

    fn theta(&self, who: &Who, precision: f64) -> Option<BTreeMap<String, f64>> {
        let p = self.setup.ready().ok()?;
        let key = judged::score_key(p.personal.is_some(), p.revision());
        let fit_key = (who.client.clone(), key.clone(), precision.to_bits());
        let mut g = self.lock();
        if let Some(t) = g.fits.get(&fit_key) {
            return t.clone();
        }
        // Without the release's table there is nothing to hold a fit to (and it is looked for again next time).
        let calibration = FileStore::release_calibration(&mut g, &p.model_dir, p.calibration.as_ref());
        if calibration.is_empty() {
            return None;
        }
        let fitted = judged::fitted_thetas(&self.judged_store(who).read(&key), &calibration, precision);
        let t = (!fitted.is_empty()).then_some(fitted);
        if g.fits.len() > 64 {
            g.fits.clear();
        }
        g.fits.insert(fit_key, t.clone());
        t
    }

    fn keep(&self, word: &str) -> u64 {
        let mut g = self.lock();
        match g.kept.add(word) {
            Ok(n) => {
                g.kept_set = g.kept.read().into_iter().collect();
                n as u64
            }
            Err(_) => g.kept_set.len() as u64,
        }
    }

    fn is_kept(&self, word: &str) -> bool {
        self.lock().kept_set.contains(&kept::kept_form(word))
    }

    fn kept_count(&self) -> u64 {
        self.lock().kept_set.len() as u64
    }

    fn forget_kept(&self) {
        let mut g = self.lock();
        let _ = g.kept.forget();
        g.kept_set.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeSetup;

    fn who(c: &str) -> Who {
        Who { client: c.into(), instance: String::new() }
    }

    fn judged_report(total_each: u64, right_each: u64, plan: &str) -> wire::UsageReport {
        let bins = wire::Bins { right: vec![right_each; 40], total: vec![total_each; 40] };
        wire::UsageReport { counts: wire::Counts { shown: 3, ..Default::default() }, judged: [(plan.to_string(), bins)].into() }
    }

    #[test]
    fn settings_used_and_kept_words_survive_a_restart() {
        let d = tempfile::tempdir().unwrap();
        let setup = FakeSetup::new(true);
        let s = FileStore::new(d.path(), setup.clone());
        assert_eq!(s.settings(), wire::Settings::default());
        let mut next = s.settings();
        next.threads = 3;
        next.llm = wire::LlmMode::Off;
        s.save_settings(&next).unwrap();
        // Only what differs is on disk.
        let on_disk: Value = serde_json::from_slice(&std::fs::read(d.path().join("settings.json")).unwrap()).unwrap();
        assert_eq!(on_disk, json!({"llm": "off", "threads": 3}));
        assert_eq!(s.used_at(), None);
        s.mark_used(1234);
        s.mark_used(9999);
        assert_eq!(s.keep("Don't"), 1);
        assert_eq!(s.keep("teh"), 2);
        assert!(s.is_kept("DON'T") && s.is_kept("teh") && !s.is_kept("the"));
        let again = FileStore::new(d.path(), setup);
        assert_eq!(again.settings(), next);
        assert_eq!(again.used_at(), Some(1234));
        assert_eq!(again.kept_count(), 2);
        again.forget_kept();
        assert_eq!((again.kept_count(), again.is_kept("teh")), (0, false));
        // A damaged file reads as the default.
        std::fs::write(d.path().join("settings.json"), "{ not json").unwrap();
        assert_eq!(FileStore::new(d.path(), FakeSetup::new(true)).settings(), wire::Settings::default());
    }

    #[test]
    fn counts_are_kept_for_each_client_and_instance_apart() {
        let d = tempfile::tempdir().unwrap();
        let s = FileStore::new(d.path(), FakeSetup::new(true));
        let (u, t) = s.add_usage(&who("hydor"), &judged_report(0, 0, "mix"));
        assert_eq!((u.total.shown, u.today.shown, u.week.shown, u.month.shown, u.year.shown), (3, 3, 3, 3, 3));
        assert_eq!(t, wire::Thresholds { judged: 0, needed: 400, fitted: false });
        s.add_usage(&who("hydor"), &judged_report(0, 0, "mix"));
        assert_eq!(s.usage(&who("hydor")).0.total.shown, 6);
        assert_eq!(s.usage(&who("desktop")).0.total.shown, 0);
        let i2 = Who { client: "hydor".into(), instance: "b".into() };
        assert_eq!(s.usage(&i2).0.total.shown, 0);
        s.add_usage(&i2, &judged_report(0, 0, "mix"));
        assert_eq!(s.usage(&i2).0.total.shown, 3);
        assert_eq!(s.usage(&who("hydor")).0.total.shown, 6);
        assert!(d.path().join("clients/hydor/usage.json").exists() && d.path().join("clients/hydor@b/usage.json").exists());
        s.reset_usage(&who("hydor"));
        assert_eq!(s.usage(&who("hydor")).0.total.shown, 0);
        assert_eq!(s.usage(&i2).0.total.shown, 3);
    }

    #[test]
    fn thresholds_are_fitted_after_enough_judged_guesses_and_kept_until_more_come() {
        let d = tempfile::tempdir().unwrap();
        // A release folder with a table.
        let rel = tempfile::tempdir().unwrap();
        std::fs::write(
            rel.path().join("calibration.json"),
            json!({"mix": {"0.2": 0.3, "0.5": 0.6}, "llm": {"0.2": 0.3}, "slm": {"0.2": 0.3}}).to_string(),
        )
        .unwrap();
        let setup = FakeSetup::new(true);
        let setup = Arc::new(FakeSetup { dir: rel.path().to_path_buf(), ..Arc::try_unwrap(setup).ok().unwrap() });
        let s = FileStore::new(d.path(), setup.clone());
        let h = who("hydor");
        assert_eq!(s.theta(&h, 0.2), None, "nothing judged yet");
        // 40 bins x 10 judged each = 400 guesses, all right: the threshold falls to a third of the release's.
        let (_, t) = s.add_usage(&h, &judged_report(10, 10, "mix"));
        assert_eq!(t, wire::Thresholds { judged: 400, needed: 400, fitted: true });
        let th = s.theta(&h, 0.2).unwrap();
        assert!((th["mix"] - 0.1).abs() < 1e-9, "{th:?}");
        assert!(!th.contains_key("llm"));
        // Cached: the same answer; and changed when more is judged (every guess in the top bins wrong now).
        assert_eq!(s.theta(&h, 0.2).unwrap(), th);
        let mut wrong = judged_report(10, 0, "mix");
        wrong.judged.get_mut("mix").unwrap().total = vec![100; 40];
        s.add_usage(&h, &wrong);
        let th2 = s.theta(&h, 0.2).unwrap();
        assert_ne!(th2["mix"], th["mix"], "{th2:?}");
        // Another client has judged nothing; another model (a personal one) has its own counts.
        assert_eq!(s.theta(&who("desktop"), 0.2), None);
        *setup.personal.lock().unwrap() =
            Some(crate::seams::Personal { dir: d.path().into(), trained_at: 5, tokens: None, languages: None });
        assert_eq!(s.theta(&h, 0.2), None);
        assert_eq!(s.usage(&h).1.judged, 0, "counted under the personal model's key");
        s.reset_usage(&h);
        *setup.personal.lock().unwrap() = None;
        assert_eq!(s.theta(&h, 0.2), None);
    }

    #[test]
    fn what_hydor_kept_is_taken_once_and_not_over_ours() {
        let d = tempfile::tempdir().unwrap();
        let s = FileStore::new(d.path(), FakeSetup::new(true));
        let h = who("hydor");
        let usage = json!({"since": 1_700_000_000_000u64, "total": {"shown": 10, "typedThrough": 4}, "days": {}});
        assert!(s.import_usage(&h, &usage));
        let u = s.usage(&h).0;
        assert_eq!((u.total.shown, u.total.typed_through, u.since), (10, 4, 1_700_000_000_000));
        assert!(!s.import_usage(&h, &json!({"total": {"shown": 99}})), "ours is kept");
        assert_eq!(s.usage(&h).0.total.shown, 10);
        assert!(s.import_kept(&json!(["Teh", "wich"])));
        assert!(s.is_kept("teh") && s.kept_count() == 2);
        assert!(!s.import_kept(&json!(["teh"])), "nothing new");
    }
}
