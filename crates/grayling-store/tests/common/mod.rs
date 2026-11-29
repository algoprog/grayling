//! Helpers shared by the tests: moments by the local calendar, counts by name, and judged bins by confidence.

#![allow(dead_code)]

use chrono::{Datelike, Days, Local, NaiveDate, TimeZone};
use grayling_store::judged::{BINS, Bins, Judged};
use grayling_store::usage::{Counts, NAMES};

/// The moment of a local date and hour, in milliseconds since 1970.
pub fn local_ms(y: i32, m: u32, d: u32, h: u32) -> u64 {
    let naive = NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, 0, 0).unwrap();
    let t = Local.from_local_datetime(&naive).earliest().expect("a local time that exists");
    u64::try_from(t.timestamp_millis()).unwrap()
}

/// `back` local days before 2026-06-20 at `hour` (the day of the tests of Hydor's `usage.ts`).
pub fn at(back: u64, hour: u32) -> u64 {
    let d = NaiveDate::from_ymd_opt(2026, 6, 20).unwrap().checked_sub_days(Days::new(back)).unwrap();
    local_ms(d.year(), d.month(), d.day(), hour)
}

/// Counts from `(name, value)` pairs; a name left out is 0.
pub fn counts(pairs: &[(&str, u64)]) -> Counts {
    let mut a = [0u64; 14];
    for (name, n) in pairs {
        let i = NAMES.iter().position(|x| x == name).unwrap_or_else(|| panic!("no count named {name}"));
        a[i] = *n;
    }
    Counts::from_array(a)
}

/// Bins with `(confidence, judged, right)` guesses in them, as the TypeScript test's `bins` helper.
pub fn bins(points: &[(f64, f64, f64)]) -> Bins {
    let mut b = Bins { right: vec![0.0; BINS], total: vec![0.0; BINS] };
    for &(conf, total, right) in points {
        let i = ((conf * BINS as f64 + 1e-9).floor() as usize).min(BINS - 1);
        b.total[i] += total;
        b.right[i] += right;
    }
    b
}

/// A judged map with one plan.
pub fn judged(plan: &str, b: Bins) -> Judged {
    let mut j = Judged::new();
    j.insert(plan.to_string(), b);
    j
}

pub fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} is not {b}");
}
