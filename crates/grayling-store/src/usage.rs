//! What word suggestions did, as counts only (never any text), a port of Hydor's `server/suggest/usage.ts`.
//!
//! One file per client and instance (`clients/<client>[@<instance>]/usage.json`) keeps the totals since a moment and one bucket of
//! counts per local day, the last 366 days (a year and a day, so the 12 months are whole on a leap day too). The days are the local calendar's (a day of 23 or 25 hours is one day), and a day's
//! bucket is kept by its date, `YYYY-MM-DD`.
//!
//! The counts' meanings are those of the protocol's `usage` request: `shown taken typed_through wrong saved typed_chars`, the `mid_`
//! ones for suggestions inside a text, and the `fix_` ones for words typed wrong.

use crate::{jsonfile, whole};
use chrono::{Days, Local, NaiveDate, TimeZone, Utc};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// The most one `usage` request may add to each count, and the most a count is checked to be.
pub const CAP: u64 = 5000;
/// How many local days of counts are kept: today and the 365 before. A file written when 31 were kept reads as before: the days it
/// lacks count as nothing.
pub const DAYS: u64 = 366;
/// The days the week is: today and the 6 before.
pub const WEEK: u64 = 7;
/// The days the month is: today and the 29 before.
pub const MONTH: u64 = 30;
/// The days the year is: today and the 364 before.
pub const YEAR: u64 = 365;

/// The counts' names, in the order of [`Counts`]'s fields, as the protocol writes them.
pub const NAMES: [&str; 14] = [
    "shown",
    "taken",
    "typed_through",
    "wrong",
    "saved",
    "typed_chars",
    "mid_shown",
    "mid_taken",
    "mid_through",
    "mid_wrong",
    "mid_saved",
    "fix_shown",
    "fix_taken",
    "fix_kept",
];

/// The same names in the camelCase Hydor stored them under, which an import accepts too.
const CAMEL: [&str; 14] = [
    "shown",
    "taken",
    "typedThrough",
    "wrong",
    "saved",
    "typedChars",
    "midShown",
    "midTaken",
    "midThrough",
    "midWrong",
    "midSaved",
    "fixShown",
    "fixTaken",
    "fixKept",
];

/// Fourteen counts of what suggestions did. `shown`: suggestions shown. `taken`: inserted with Tab or →. `typed_through`: the person
/// typed the whole grey word themselves. `wrong`: something else was typed while it showed. `saved`: for each Tab or →, the characters
/// inserted minus the key pressed. `typed_chars`: what was typed in boxes where suggestions are on. The `mid_` counts are the same for
/// suggestions inside a text; the `fix_` counts are the words typed wrong: shown, taken, and kept as typed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub shown: u64,
    pub taken: u64,
    pub typed_through: u64,
    pub wrong: u64,
    pub saved: u64,
    pub typed_chars: u64,
    pub mid_shown: u64,
    pub mid_taken: u64,
    pub mid_through: u64,
    pub mid_wrong: u64,
    pub mid_saved: u64,
    pub fix_shown: u64,
    pub fix_taken: u64,
    pub fix_kept: u64,
}

impl Counts {
    /// The counts in the order of [`NAMES`].
    pub fn to_array(&self) -> [u64; 14] {
        [
            self.shown,
            self.taken,
            self.typed_through,
            self.wrong,
            self.saved,
            self.typed_chars,
            self.mid_shown,
            self.mid_taken,
            self.mid_through,
            self.mid_wrong,
            self.mid_saved,
            self.fix_shown,
            self.fix_taken,
            self.fix_kept,
        ]
    }

    /// The counts from a list in the order of [`NAMES`].
    pub fn from_array(a: [u64; 14]) -> Self {
        Self {
            shown: a[0],
            taken: a[1],
            typed_through: a[2],
            wrong: a[3],
            saved: a[4],
            typed_chars: a[5],
            mid_shown: a[6],
            mid_taken: a[7],
            mid_through: a[8],
            mid_wrong: a[9],
            mid_saved: a[10],
            fix_shown: a[11],
            fix_taken: a[12],
            fix_kept: a[13],
        }
    }

    /// The two added together, each count saturating at the largest number (a stored file may hold anything).
    pub fn plus(&self, other: &Counts) -> Counts {
        let (a, b) = (self.to_array(), other.to_array());
        Counts::from_array(std::array::from_fn(|i| a[i].saturating_add(b[i])))
    }

    /// The counts as the file keeps them: an object with every count.
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        for (name, n) in NAMES.iter().zip(self.to_array()) {
            m.insert((*name).into(), n.into());
        }
        Value::Object(m)
    }

    /// The counts of a `usage` request's body, checked: an object of whole numbers from 0 to [`CAP`] under the names of [`NAMES`]
    /// (a count left out is 0). Nothing else may be in it but `judged`, which [`crate::judged::clean_judged`] checks. Any error is a
    /// string naming the field.
    pub fn clean(body: &Value) -> Result<Counts, String> {
        let fields = body.as_object().ok_or("Send the counts as an object")?;
        for key in fields.keys() {
            if key != "judged" && !NAMES.contains(&key.as_str()) {
                return Err(format!("{key}: not a count ({})", NAMES.join(", ")));
            }
        }
        let mut a = [0u64; 14];
        for (i, name) in NAMES.iter().enumerate() {
            if let Some(v) = fields.get(*name) {
                a[i] = whole(v, CAP).ok_or_else(|| format!("{name}: a whole number from 0 to {CAP}"))?;
            }
        }
        Ok(Counts::from_array(a))
    }

    /// The counts of a stored object, read leniently as the file was stored: each count under its snake_case name or its camelCase one,
    /// a float floored, anything else (a missing or negative count, a string) as 0. Never an error.
    fn stored(v: Option<&Value>) -> Counts {
        let obj = v.and_then(Value::as_object);
        let a = std::array::from_fn(|i| {
            let n = obj.and_then(|o| o.get(NAMES[i]).or_else(|| o.get(CAMEL[i])));
            stored_count(n)
        });
        Counts::from_array(a)
    }
}

/// A stored number as a count: a whole number, or a float floored, from 0 up to the largest number; anything else is 0.
fn stored_count(v: Option<&Value>) -> u64 {
    match v.and_then(Value::as_number) {
        Some(n) => match n.as_u64() {
            Some(u) => u,
            None => n.as_f64().filter(|f| f.is_finite() && *f >= 0.0).map_or(0, |f| f.floor() as u64),
        },
        None => 0,
    }
}

/// What a client's counts are, for the protocol's `state`: the totals since `since` (ms), today (the local day) and the last 7, 30
/// and 365 days (today and the 6, 29 or 364 before).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    pub since: u64,
    pub total: Counts,
    pub today: Counts,
    pub week: Counts,
    pub month: Counts,
    pub year: Counts,
}

/// The counts of one client and instance, in one file (see [`crate::usage_file`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageStore {
    path: PathBuf,
}

/// What the file keeps: the totals since `since`, and the counts of each local day ("YYYY-MM-DD") of the last 366.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stored {
    since: u64,
    total: Counts,
    days: BTreeMap<String, Counts>,
}

impl Stored {
    fn fresh(now: u64) -> Self {
        Stored { since: now, total: Counts::default(), days: BTreeMap::new() }
    }

    /// Reads the stored object, leniently: what is not an object is a fresh start, a day that is not a date or is older than the 366
    /// kept is dropped, and a `since` that is missing or 0 is `now`.
    fn parse(v: &Value, now: u64) -> Self {
        let Some(obj) = v.as_object() else { return Stored::fresh(now) };
        let since = match stored_count(obj.get("since")) {
            0 => now,
            s => s,
        };
        let oldest = day_before(now, DAYS - 1);
        let days = obj
            .get("days")
            .and_then(Value::as_object)
            .map(|days| {
                days.iter()
                    .filter(|(d, _)| is_day_key(d) && d.as_str() >= oldest.as_str())
                    .map(|(d, c)| (d.clone(), Counts::stored(Some(c))))
                    .collect()
            })
            .unwrap_or_default();
        Stored { since, total: Counts::stored(obj.get("total")), days }
    }

    fn to_json(&self) -> Value {
        let days: Map<String, Value> = self.days.iter().map(|(d, c)| (d.clone(), c.to_json())).collect();
        let mut m = Map::new();
        m.insert("since".into(), self.since.into());
        m.insert("total".into(), self.total.to_json());
        m.insert("days".into(), Value::Object(days));
        Value::Object(m)
    }
}

impl UsageStore {
    /// The store of the file at `path` (see [`crate::usage_file`] for the usual one).
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What the file keeps as it is read now, without the days beyond the 366 kept.
    fn load(&self, now: u64) -> Stored {
        jsonfile::read(&self.path).map_or_else(|| Stored::fresh(now), |v| Stored::parse(&v, now))
    }

    fn save(&self, s: &Stored) -> io::Result<()> {
        jsonfile::write(&self.path, &s.to_json())
    }

    /// Adds `c` to the totals and to the bucket of today; the days beyond the 366 kept are dropped.
    pub fn add(&mut self, c: &Counts, now: u64) -> io::Result<()> {
        let mut s = self.load(now);
        s.total = s.total.plus(c);
        let today = day_key(now);
        let bucket = s.days.get(&today).copied().unwrap_or_default();
        s.days.insert(today, bucket.plus(c));
        self.save(&s)
    }

    /// The counts as they are now: the totals, today and the last 7, 30 and 365 days. Reading changes nothing kept.
    pub fn read(&self, now: u64) -> Usage {
        let s = self.load(now);
        // One walk back from today, adding each day into the periods it belongs to (the week is inside the month, inside the year).
        let (mut week, mut month, mut year) = (Counts::default(), Counts::default(), Counts::default());
        for back in 0..YEAR {
            let Some(c) = s.days.get(&day_before(now, back)) else { continue };
            if back < WEEK {
                week = week.plus(c);
            }
            if back < MONTH {
                month = month.plus(c);
            }
            year = year.plus(c);
        }
        let today = s.days.get(&day_key(now)).copied().unwrap_or_default();
        Usage { since: s.since, total: s.total, today, week, month, year }
    }

    /// Starts the counts again from nothing, since `now`.
    pub fn reset(&mut self, now: u64) -> io::Result<()> {
        self.save(&Stored::fresh(now))
    }

    /// Takes an earlier Hydor's stored counts (the value of its `suggest.usage`: `{since, total, days}`, its count names in camelCase or
    /// snake_case), once: only when this client has nothing kept yet, so importing twice adds nothing. Returns whether it imported.
    pub fn import(&mut self, v: &Value, now: u64) -> io::Result<bool> {
        if jsonfile::read(&self.path).is_some_and(|kept| kept.is_object()) {
            return Ok(false);
        }
        if !v.is_object() {
            return Ok(false);
        }
        self.save(&Stored::parse(v, now))?;
        Ok(true)
    }
}

/// Whether `d` is a local day as the file names it: `YYYY-MM-DD`.
fn is_day_key(d: &str) -> bool {
    let b = d.as_bytes();
    b.len() == 10 && b[4] == b'-' && b[7] == b'-' && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// The local calendar day of a moment, as "YYYY-MM-DD": the day of the computer's own clock and zone.
pub fn day_key(ms: u64) -> String {
    local_date(ms).format("%Y-%m-%d").to_string()
}

/// The local calendar day `back` days before the one of `ms`, as "YYYY-MM-DD". Counted in calendar days, so a day of 23 or 25 hours
/// (a change of the clocks) is one day.
pub fn day_before(ms: u64, back: u64) -> String {
    let date = local_date(ms).checked_sub_days(Days::new(back)).unwrap_or(NaiveDate::MIN);
    date.format("%Y-%m-%d").to_string()
}

fn local_date(ms: u64) -> NaiveDate {
    let at = i64::try_from(ms).unwrap_or(i64::MAX);
    match Local.timestamp_millis_opt(at).single() {
        Some(t) => t.date_naive(),
        None => Utc.timestamp_millis_opt(at).single().map_or(NaiveDate::MIN, |t| t.date_naive()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_fields_agree() {
        let c = Counts::from_array(std::array::from_fn(|i| i as u64 + 1));
        assert_eq!(c.fix_kept, 14);
        assert_eq!(c.to_array()[0], 1);
        assert_eq!(c.to_json().as_object().unwrap().len(), 14);
    }
}
