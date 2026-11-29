//! How sure a suggestion must be, fitted to the person's own writing: a port of Hydor's `server/suggest/fit.ts` for the engine host.
//!
//! The page judges every guess, shown or not, against what the person then typed, and sends counts only: for each plan (`mix`, `llm`,
//! `slm`), how many guesses there were in each of 40 bins of confidence and how many were right. They are kept per client, under the
//! model that made them ([`score_key`]), the older ones counting for less as new ones come: a plan's counts are halved when their total
//! passes 3,000, and the latest four models are kept. A plan with 400 judged guesses or more gets a threshold of its own in place of the
//! release's, which was measured on other people's text.
//!
//! The release's thresholds are a [`Calibration`]: for each plan, the threshold at each precision the release lists, with the points
//! of the app's table added ([`with_points`]); [`worker_calibration`] is the table the worker decides with.

use crate::jsonfile;
use crate::usage::CAP;
use crate::whole;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// The plans whose guesses are judged: the mix of both models, Qwen3.5 alone, and the small model alone.
pub const PLANS: [&str; 3] = ["mix", "llm", "slm"];
/// The bins of how sure a guess was (confidence 0 to 1, each 1/40 wide).
pub const BINS: usize = 40;
/// What the engine means by its confidence: bump it when that changes, and what was judged before is no longer used.
/// 2: the word's chance over all its spellings (1: along the decoded tokens only).
pub const SCORE_VERSION: u32 = 2;
/// A plan's counts are halved when their total passes this.
pub const DECAY_AT: f64 = 3000.0;
/// A threshold needs at least this many judged guesses at or above it.
pub const FIT_ABOVE: f64 = 60.0;
/// A plan needs this many judged guesses before its threshold is fitted.
pub const FIT_MIN: u64 = 400;
/// How many models' counts are kept (the latest ones).
pub const KEYS_KEPT: usize = 4;
/// The largest count a stored bin may hold: far past any real count, and well inside what halving and adding keep finite.
const MAX_BIN: f64 = 1e12;

/// The judged counts of one plan: `right` and `total` for each of the 40 bins.
#[derive(Debug, Clone, PartialEq)]
pub struct Bins {
    pub right: Vec<f64>,
    pub total: Vec<f64>,
}

/// The judged counts of a model, by plan.
pub type Judged = BTreeMap<String, Bins>;

/// The release's thresholds: for each plan, the threshold at each listed precision.
pub type Calibration = BTreeMap<String, BTreeMap<String, f64>>;

impl Bins {
    pub fn empty() -> Self {
        Bins { right: vec![0.0; BINS], total: vec![0.0; BINS] }
    }

    fn sum_total(&self) -> f64 {
        self.total.iter().sum()
    }

    fn to_json(&self) -> Value {
        json!({ "right": self.right, "total": self.total })
    }

    /// The bins of a stored object, leniently: both lists of 40 finite numbers from 0 to [`MAX_BIN`], else nothing.
    fn stored(v: &Value) -> Option<Bins> {
        let obj = v.as_object()?;
        let list = |k: &str| -> Option<Vec<f64>> {
            let a = obj.get(k)?.as_array()?;
            if a.len() != BINS {
                return None;
            }
            a.iter().map(|n| n.as_f64().filter(|f| f.is_finite() && (0.0..=MAX_BIN).contains(f))).collect()
        };
        Some(Bins { right: list("right")?, total: list("total")? })
    }
}

/// The count at `i`, or 0 when the list is short.
fn at(v: &[f64], i: usize) -> f64 {
    v.get(i).copied().unwrap_or(0.0)
}

/// The key the counts are kept under: the kind of small model (`personal` or `published`), the release it is from, and what its
/// confidence means.
pub fn score_key(personal: bool, revision: &str) -> String {
    format!("{}:{revision}:{SCORE_VERSION}", if personal { "personal" } else { "published" })
}

// ---- the release's thresholds

/// The release's calibration with the points `extra` adds at the precisions its own table does not list. A plan without a table of its
/// own gets none from `extra`.
pub fn with_points(calibration: &Calibration, extra: Option<&Calibration>) -> Calibration {
    let mut out = calibration.clone();
    for (plan, points) in extra.into_iter().flatten() {
        let Some(table) = out.get_mut(plan) else { continue };
        let listed: Vec<f64> = table.keys().filter_map(|k| k.parse().ok()).collect();
        for (k, v) in points {
            let Ok(x) = k.parse::<f64>() else { continue };
            if !listed.contains(&x) {
                table.insert(k.clone(), *v);
            }
        }
    }
    out
}

/// The release's threshold for a plan at a precision: linear between the listed points, and the first or last one's beyond them. A plan
/// with no table uses the `mix` table; with no table at all the threshold is the precision itself.
pub fn theta_for(calibration: &Calibration, plan: &str, precision: f64) -> f64 {
    let table = calibration.get(plan).or_else(|| calibration.get("mix"));
    let mut points: Vec<(f64, f64)> = table
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.parse::<f64>().ok()?, *v)))
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(&(x_first, y_first)) = points.first() else { return precision };
    if precision <= x_first {
        return y_first;
    }
    for w in points.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        if precision <= x1 {
            return y0 + (y1 - y0) * (precision - x0) / (x1 - x0);
        }
    }
    points.last().map_or(precision, |p| p.1)
}

/// The table the worker decides with: `marg`, the app's table for the whole-word confidence, in place of the release's when there is one,
/// else the release's own with the points the app adds.
pub fn worker_calibration(own: &Calibration, extra: Option<&Calibration>, marg: Option<&Calibration>) -> Calibration {
    marg.cloned().unwrap_or_else(|| with_points(own, extra))
}

// ---- the counts

/// The judged counts of a request's body, checked: an optional `judged` object of plans (`mix`, `llm`, `slm`), each `{right, total}` of
/// 40 whole numbers from 0 to 5,000, with no bin right more often than judged. Nothing given is no counts.
pub fn clean_judged(body: &Value) -> Result<Judged, String> {
    let Some(v) = body.get("judged") else { return Ok(Judged::new()) };
    let plans = v.as_object().ok_or_else(|| format!("judged: an object by plan ({})", PLANS.join(", ")))?;
    let mut out = Judged::new();
    for (plan, bins) in plans {
        if !PLANS.contains(&plan.as_str()) {
            return Err(format!("judged.{plan}: not a plan ({})", PLANS.join(", ")));
        }
        let pair = bins
            .as_object()
            .filter(|o| o.len() == 2 && o.contains_key("right") && o.contains_key("total"))
            .ok_or_else(|| format!("judged.{plan}: {{ right, total }}"))?;
        let list = |k: &str| -> Result<Vec<f64>, String> {
            pair.get(k)
                .and_then(Value::as_array)
                .filter(|a| a.len() == BINS)
                .and_then(|a| a.iter().map(|n| whole(n, CAP).map(|c| c as f64)).collect::<Option<Vec<f64>>>())
                .ok_or_else(|| format!("judged.{plan}.{k}: {BINS} whole numbers from 0 to {CAP}"))
        };
        let right = list("right")?;
        let total = list("total")?;
        if right.iter().zip(&total).any(|(r, t)| r > t) {
            return Err(format!("judged.{plan}: more right than judged"));
        }
        out.insert(plan.clone(), Bins { right, total });
    }
    Ok(out)
}

/// The Wilson score's lower bound of the share right, at z = 1 (about 84% sure the share is at least this). A threshold is lowered only
/// as far as the counts show it keeps the share wanted, not as far as luck in a few dozen guesses allows.
pub fn lower_bound(right: f64, total: f64) -> f64 {
    const Z: f64 = 1.0;
    if total <= 0.0 {
        return 0.0;
    }
    let p = right / total;
    let z2 = Z * Z;
    (p + z2 / (2.0 * total) - Z * (p * (1.0 - p) / total + z2 / (4.0 * total * total)).sqrt()) / (1.0 + z2 / total)
}

/// The threshold fitted to a plan's judged guesses for the share right wanted (`p`): the lowest bin edge above which at least
/// [`FIT_ABOVE`] guesses were judged and right often enough (by [`lower_bound`]), kept between a third of the release's threshold and
/// one and a half times it. The release's own when no edge does that. `None` below [`FIT_MIN`] judged guesses.
pub fn fit_theta(bins: Option<&Bins>, release: f64, p: f64) -> Option<f64> {
    let bins = bins?;
    if bins.sum_total() < FIT_MIN as f64 {
        return None;
    }
    let (mut right, mut total) = (0.0, 0.0);
    let mut edge = release;
    for i in (0..BINS).rev() {
        right += at(&bins.right, i);
        total += at(&bins.total, i);
        if total >= FIT_ABOVE && lower_bound(right, total) >= p {
            edge = i as f64 / BINS as f64;
        }
    }
    Some((release * 1.5).min((release / 3.0).max(edge)))
}

/// The fitted thresholds of the plans with enough judged guesses, at a precision. A plan left out keeps the release's.
pub fn fitted_thetas(judged: &Judged, calibration: &Calibration, precision: f64) -> BTreeMap<String, f64> {
    PLANS
        .iter()
        .filter_map(|plan| {
            let t = fit_theta(judged.get(*plan), theta_for(calibration, plan, precision), precision)?;
            Some(((*plan).to_string(), t))
        })
        .collect()
}

/// What Settings says about the fitting: the judged guesses of the fitted plans (or of the plan nearest to enough while none is), how many
/// a plan needs, and whether any plan is fitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thresholds {
    pub judged: u64,
    pub needed: u64,
    pub fitted: bool,
}

pub fn thresholds_of(judged: &Judged) -> Thresholds {
    let totals: Vec<f64> = PLANS.iter().map(|p| judged.get(*p).map_or(0.0, Bins::sum_total)).collect();
    let fitted: Vec<f64> = totals.iter().copied().filter(|n| *n >= FIT_MIN as f64).collect();
    let judged_count = if fitted.is_empty() { totals.iter().copied().fold(0.0, f64::max) } else { fitted.iter().sum() };
    Thresholds { judged: judged_count.floor() as u64, needed: FIT_MIN, fitted: !fitted.is_empty() }
}

// ---- the store

/// The judged counts of one client, in one file (see [`crate::judged_file`]): a list of `{key, plans}`, the latest written last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgedStore {
    path: PathBuf,
}

type Entries = Vec<(String, Judged)>;

impl JudgedStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn entries(&self) -> Entries {
        let Some(v) = jsonfile::read(&self.path) else { return Vec::new() };
        let Some(items) = v.as_array() else { return Vec::new() };
        let mut out: Entries = Vec::new();
        for item in items {
            let (Some(key), Some(plans)) = (item.get("key").and_then(Value::as_str), item.get("plans").and_then(Value::as_object)) else {
                continue;
            };
            out.retain(|(k, _)| k != key);
            out.push((key.to_string(), judged_from(plans)));
        }
        out
    }

    fn save(&self, entries: &Entries) -> io::Result<()> {
        let list: Vec<Value> = entries
            .iter()
            .map(|(key, judged)| {
                let plans: Map<String, Value> = judged.iter().map(|(p, b)| (p.clone(), b.to_json())).collect();
                json!({ "key": key, "plans": plans })
            })
            .collect();
        jsonfile::write(&self.path, &Value::Array(list))
    }

    /// The counts kept under `key`, or none.
    pub fn read(&self, key: &str) -> Judged {
        self.entries().into_iter().find(|(k, _)| k == key).map(|(_, j)| j).unwrap_or_default()
    }

    /// Adds judged counts under `key`: each plan's bins are added to what was kept, then halved while the plan's total passes
    /// [`DECAY_AT`]. The key is written last, and the oldest keys go past [`KEYS_KEPT`]. Nothing judged adds nothing and writes nothing.
    pub fn add(&mut self, key: &str, add: &Judged) -> io::Result<()> {
        if !PLANS.iter().any(|p| add.get(*p).is_some_and(|b| b.sum_total() > 0.0)) {
            return Ok(());
        }
        let mut entries = self.entries();
        let mut mine = entries.iter().find(|(k, _)| k == key).map(|(_, j)| j.clone()).unwrap_or_default();
        entries.retain(|(k, _)| k != key);
        for plan in PLANS {
            let Some(a) = add.get(plan) else { continue };
            let had = mine.get(plan);
            let mut b = Bins {
                right: (0..BINS).map(|i| sane(at(&a.right, i) + had.map_or(0.0, |h| at(&h.right, i)))).collect(),
                total: (0..BINS).map(|i| sane(at(&a.total, i) + had.map_or(0.0, |h| at(&h.total, i)))).collect(),
            };
            while b.sum_total() > DECAY_AT {
                b.right.iter_mut().for_each(|n| *n /= 2.0);
                b.total.iter_mut().for_each(|n| *n /= 2.0);
            }
            mine.insert(plan.to_string(), b);
        }
        entries.push((key.to_string(), mine));
        let drop = entries.len().saturating_sub(KEYS_KEPT);
        entries.drain(..drop);
        self.save(&entries)
    }

    /// Forgets every judged count.
    pub fn reset(&mut self) -> io::Result<()> {
        self.save(&Vec::new())
    }

    /// Takes an earlier Hydor's judged counts (the value of its `suggest.judged`: an object by score key, each with its plans), once: only
    /// when this client has nothing kept yet, so importing twice adds nothing. Where there are more than [`KEYS_KEPT`] keys, the last of
    /// them in sorted order are kept, since the earlier order is not kept by the file it was read from. Returns whether it imported.
    pub fn import(&mut self, v: &Value) -> io::Result<bool> {
        if jsonfile::read(&self.path).is_some_and(|kept| kept.is_array()) {
            return Ok(false);
        }
        let Some(keys) = v.as_object() else { return Ok(false) };
        let mut entries: Entries = keys.iter().filter_map(|(key, plans)| Some((key.clone(), judged_from(plans.as_object()?)))).collect();
        let drop = entries.len().saturating_sub(KEYS_KEPT);
        entries.drain(..drop);
        self.save(&entries)?;
        Ok(true)
    }
}

/// A stored bin count the file can hold, or 0 for anything else (NaN, a negative number, a number past the cap).
fn sane(n: f64) -> f64 {
    if n.is_finite() && n > 0.0 { n.min(MAX_BIN) } else { 0.0 }
}

/// The plans of a stored object, leniently: the three plans only, each with bins that read; anything else is left out.
fn judged_from(plans: &Map<String, Value>) -> Judged {
    PLANS.iter().filter_map(|p| Some(((*p).to_string(), Bins::stored(plans.get(*p)?)?))).collect()
}
