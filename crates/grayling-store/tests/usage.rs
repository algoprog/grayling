//! Counts: checked bodies, the totals, the local days, the 366 days kept, month and year, reset, import, damaged and newer files. Ported from the usage
//! tests of Hydor's `suggest-test.ts`.

mod common;

use common::{at, counts, local_ms};
use grayling_store::jsonfile;
use grayling_store::usage::{Counts, NAMES, UsageStore, day_before, day_key};
use serde_json::{Value, json};

fn store(dir: &tempfile::TempDir) -> UsageStore {
    UsageStore::new(dir.path().join("usage.json"))
}

fn refused(body: Value, field: &str) {
    let err = Counts::clean(&body).expect_err(&body.to_string());
    assert!(err.starts_with(field), "{err} should name {field} for {body}");
}

#[test]
fn a_body_is_checked_whole_numbers_from_0_to_5000_known_names_only() {
    assert_eq!(Counts::clean(&json!({})).unwrap(), Counts::default(), "a count left out is 0");
    assert_eq!(
        Counts::clean(&json!({ "shown": 5000, "typed_chars": 5000, "taken": 0 })).unwrap(),
        counts(&[("shown", 5000), ("typed_chars", 5000)])
    );
    assert_eq!(Counts::clean(&json!({ "shown": 3.0 })).unwrap().shown, 3, "3.0 is the whole number 3");
    assert_eq!(Counts::clean(&json!({ "shown": 1, "judged": {} })).unwrap().shown, 1, "judged is checked apart");
    refused(json!({ "shown": -1 }), "shown: a whole number from 0 to 5000");
    refused(json!({ "taken": 1.5 }), "taken: a whole number from 0 to 5000");
    refused(json!({ "wrong": "3" }), "wrong: a whole number from 0 to 5000");
    refused(json!({ "saved": null }), "saved: a whole number from 0 to 5000");
    refused(json!({ "typed_chars": 5001 }), "typed_chars: a whole number from 0 to 5000");
    refused(json!({ "shown": 1e300 }), "shown: a whole number from 0 to 5000");
    refused(json!({ "shown": 18446744073709551615u64 }), "shown: a whole number from 0 to 5000");
    refused(json!({ "text": "hello" }), "text: not a count");
    refused(json!({ "typedThrough": 1 }), "typedThrough: not a count");
    refused(json!({ "shown": 1, "taken": 2, "extra": 1 }), "extra: not a count");
    assert_eq!(Counts::clean(&json!([1, 2])).unwrap_err(), "Send the counts as an object");
}

#[test]
fn counts_add_up_into_the_totals_and_today_and_nothing_else_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir);
    let now = at(0, 12);
    let first = s.read(now);
    assert_eq!((first.total, first.today, first.week), (Counts::default(), Counts::default(), Counts::default()));
    assert_eq!(first.since, now, "nothing kept: since is now");

    s.add(&counts(&[("shown", 10), ("taken", 3), ("typed_through", 2), ("wrong", 4), ("saved", 20), ("typed_chars", 90)]), now).unwrap();
    s.add(&counts(&[("shown", 1), ("saved", 2)]), now).unwrap();
    let u = s.read(now);
    assert_eq!(u.total, counts(&[("shown", 11), ("taken", 3), ("typed_through", 2), ("wrong", 4), ("saved", 22), ("typed_chars", 90)]));
    assert_eq!(u.today, u.total);
    assert_eq!(u.week, u.total);

    s.add(
        &counts(&[
            ("mid_shown", 4),
            ("mid_taken", 1),
            ("mid_through", 1),
            ("mid_wrong", 2),
            ("mid_saved", 6),
            ("fix_shown", 3),
            ("fix_taken", 2),
            ("fix_kept", 1),
        ]),
        now,
    )
    .unwrap();
    let total = s.read(now).total;
    assert_eq!((total.mid_shown, total.mid_saved, total.fix_shown, total.fix_taken, total.fix_kept), (4, 6, 3, 2, 1));

    let raw = jsonfile::read(s.path()).unwrap();
    assert_eq!(raw["total"].as_object().unwrap().len(), 14, "every count, and only counts");
    assert_eq!(raw["days"].as_object().unwrap().len(), 1);
    let names: Vec<&str> = raw["total"].as_object().unwrap().keys().map(String::as_str).collect();
    let mut sorted = names.clone();
    sorted.sort();
    let mut expected: Vec<&str> = NAMES.to_vec();
    expected.sort();
    assert_eq!(sorted, expected);
}

#[test]
fn today_and_the_week_are_summed_by_local_day_and_a_day_is_kept_for_366_days() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir);
    let now = at(0, 15);
    assert_eq!(day_key(now), "2026-06-20");
    assert_eq!(day_before(now, 0), "2026-06-20");
    assert_eq!(day_before(now, 7), "2026-06-13");
    assert_eq!(day_before(now, 20), "2026-05-31", "across a month");
    assert_eq!(day_before(local_ms(2026, 1, 3, 9), 5), "2025-12-29", "and a year");

    s.reset(at(400, 10)).unwrap();
    // One count of each size on the days 31, 30 (just after midnight), 7 (just before midnight), 6, 1 and 0 before `now`.
    s.add(&counts(&[("shown", 1)]), at(31, 10)).unwrap();
    s.add(&counts(&[("shown", 2)]), at(30, 0)).unwrap();
    s.add(&counts(&[("shown", 4)]), at(7, 23)).unwrap();
    s.add(&counts(&[("shown", 8)]), at(6, 0)).unwrap();
    s.add(&counts(&[("shown", 16), ("saved", 5)]), at(1, 10)).unwrap();
    s.add(&counts(&[("shown", 32), ("saved", 7)]), now).unwrap();

    let u = s.read(now);
    assert_eq!(u.since, at(400, 10));
    assert_eq!(u.today, counts(&[("shown", 32), ("saved", 7)]), "today is the local day");
    assert_eq!(u.week, counts(&[("shown", 8 + 16 + 32), ("saved", 12)]), "the week is today and the six days before");
    assert_eq!(u.total.shown, 63, "the total keeps what the pruned days held");

    let raw = jsonfile::read(s.path()).unwrap();
    let mut days: Vec<&String> = raw["days"].as_object().unwrap().keys().collect();
    days.sort();
    assert_eq!(
        days,
        ["2026-05-20", "2026-05-21", "2026-06-13", "2026-06-14", "2026-06-19", "2026-06-20"],
        "the days of the last year are all kept, the 30-day ones too"
    );

    let later = now + 40 * 86_400_000;
    assert_eq!(s.read(later).week, Counts::default(), "a later week is empty");
    assert_eq!(s.read(later).total, u.total, "and the total is not");
    assert_eq!(jsonfile::read(s.path()).unwrap()["days"].as_object().unwrap().len(), 6, "reading changes nothing kept");
}

#[test]
fn the_days_are_calendar_days_across_a_change_of_the_clocks() {
    // The clocks change on 29 March and 25 October in much of Europe: those days are 23 and 25 hours long, and still one day each.
    assert_eq!(day_before(local_ms(2026, 3, 30, 0), 1), "2026-03-29");
    assert_eq!(day_before(local_ms(2026, 4, 1, 12), 3), "2026-03-29");
    assert_eq!(day_before(local_ms(2026, 10, 26, 12), 1), "2026-10-25");
    assert_eq!(day_before(local_ms(2026, 10, 27, 0), 2), "2026-10-25");
}

#[test]
fn counts_stored_before_newer_ones_existed_read_them_as_0_and_damaged_values_read_as_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir);
    let now = at(0, 15);
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        s.path(),
        r#"{"since": 5, "total": {"shown": 7, "taken": 2, "saved": 9}, "days": {"2026-06-20": {"shown": 3, "taken": 1, "saved": 4}}}"#,
    )
    .unwrap();
    assert_eq!(s.read(now).total, counts(&[("shown", 7), ("taken", 2), ("saved", 9)]));
    s.add(&counts(&[("mid_shown", 2), ("fix_taken", 1), ("shown", 1)]), now).unwrap();
    assert_eq!(s.read(now).total, counts(&[("shown", 8), ("taken", 2), ("saved", 9), ("mid_shown", 2), ("fix_taken", 1)]));
    assert_eq!(s.read(now).today, counts(&[("shown", 4), ("taken", 1), ("saved", 4), ("mid_shown", 2), ("fix_taken", 1)]));

    std::fs::write(s.path(), "{nonsense").unwrap();
    assert_eq!(s.read(now).total, Counts::default());
    std::fs::write(s.path(), r#"{"since": 5, "total": {"shown": -3, "taken": "x", "saved": 4.9}, "days": {"not a day": {"shown": 1}, "2026-06-20": {"shown": 2, "typed_chars": "NaN"}}}"#).unwrap();
    let d = s.read(now);
    assert_eq!((d.since, d.total), (5, counts(&[("saved", 4)])), "a float is floored, a negative or a string is 0");
    assert_eq!(d.today, counts(&[("shown", 2)]));
}

#[test]
fn very_large_stored_counts_saturate_and_adding_to_them_does_not_overflow() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir);
    let now = at(0, 15);
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        s.path(),
        r#"{"since": 1e300, "total": {"shown": 1e300, "taken": 18446744073709551615}, "days": {"2026-06-20": {"shown": 1e300}}}"#,
    )
    .unwrap();
    let before = s.read(now);
    assert_eq!(before.total.shown, u64::MAX);
    assert_eq!(before.total.taken, u64::MAX);
    assert_eq!(before.today.shown, u64::MAX);
    s.add(&counts(&[("shown", 5000)]), now).unwrap();
    assert_eq!(s.read(now).total.shown, u64::MAX, "saturates instead of wrapping");
}

#[test]
fn reset_starts_again_since_now() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir);
    s.add(&counts(&[("shown", 9)]), at(3, 10)).unwrap();
    s.reset(at(2, 10)).unwrap();
    let u = s.read(at(2, 10));
    assert_eq!((u.since, u.total), (at(2, 10), Counts::default()));
    let fresh = json!({ "since": at(2, 10), "total": Counts::default().to_json(), "days": {} });
    assert_eq!(jsonfile::read(s.path()).unwrap(), fresh, "the file as a reset writes it");
}

#[test]
fn an_earlier_hydor_is_imported_once_and_only_into_a_client_with_nothing_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir);
    let now = at(0, 12);
    let old = json!({
        "since": at(5, 9),
        "total": { "shown": 7, "taken": 2, "typedThrough": 1, "typedChars": 40, "midShown": 3, "fixKept": 1 },
        "days": {
            "2026-06-20": { "shown": 3, "typedChars": 10 },
            "2026-06-19": { "midTaken": 2, "fix_taken": 1 },
            "2025-01-01": { "shown": 999 }
        }
    });
    assert!(s.import(&old, now).unwrap(), "imported");
    let u = s.read(now);
    assert_eq!(u.since, at(5, 9));
    assert_eq!(
        u.total,
        counts(&[("shown", 7), ("taken", 2), ("typed_through", 1), ("typed_chars", 40), ("mid_shown", 3), ("fix_kept", 1)])
    );
    assert_eq!(u.today, counts(&[("shown", 3), ("typed_chars", 10)]));
    assert_eq!(u.week, counts(&[("shown", 3), ("typed_chars", 10), ("mid_taken", 2), ("fix_taken", 1)]));
    let kept: Vec<String> = jsonfile::read(s.path()).unwrap()["days"].as_object().unwrap().keys().cloned().collect();
    assert_eq!(kept.len(), 2, "a day too old is not kept");

    assert!(!s.import(&json!({ "since": 1, "total": { "shown": 1000 } }), now).unwrap(), "twice: nothing is added");
    assert_eq!(s.read(now).total, u.total);
    s.reset(now).unwrap();
    assert!(!s.import(&old, now).unwrap(), "a client that was reset has something kept");
    assert_eq!(s.read(now).total, Counts::default());

    let mut fresh = UsageStore::new(dir.path().join("other").join("usage.json"));
    assert!(!fresh.import(&json!([1, 2]), now).unwrap(), "not an object: nothing");
    assert!(fresh.import(&json!({ "total": { "shown": 1 } }), now).unwrap());
    assert_eq!(fresh.read(now).total.shown, 1);
}

#[test]
fn a_newer_file_with_unknown_fields_reads_and_adds_normally() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir);
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        s.path(),
        r#"{"since": 5, "total": {"shown": 7, "future_count": 9}, "future": [1], "days": {"2026-06-20": {"shown": 3, "future_count": 1}}}"#,
    )
    .unwrap();
    let now = at(0, 12);
    assert_eq!(s.read(now).total, counts(&[("shown", 7)]), "unknown counts read as nothing");
    s.add(&counts(&[("shown", 1)]), now).unwrap();
    assert_eq!(s.read(now).total.shown, 8);
}

#[test]
fn the_month_is_today_and_the_29_days_before_and_the_year_the_364_before() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir);
    let now = at(0, 15);
    s.reset(at(500, 10)).unwrap();
    // Just before midnight on the last day of each period, and the day after it (one back too far), and today just after midnight.
    for (back, hour, shown) in [(0, 0, 1), (6, 23, 2), (7, 12, 4), (29, 0, 8), (30, 23, 16), (364, 0, 32), (365, 23, 64)] {
        s.add(&counts(&[("shown", shown)]), at(back, hour)).unwrap();
    }
    let u = s.read(now);
    assert_eq!(u.today.shown, 1);
    assert_eq!(u.week.shown, 1 + 2, "7 days: today and 6 before");
    assert_eq!(u.month.shown, 1 + 2 + 4 + 8, "30 days: today and 29 before; the 30th back is out");
    assert_eq!(u.year.shown, 1 + 2 + 4 + 8 + 16 + 32, "365 days: today and 364 before; the 365th back is out");
    assert_eq!(u.total.shown, 127, "the total is everything ever added");
    // The next day, the periods move on by one: the oldest day of each drops out.
    let tomorrow = now + 24 * 3_600_000;
    let n = s.read(tomorrow);
    assert_eq!((n.today.shown, n.week.shown, n.month.shown, n.year.shown), (0, 1, 1 + 2 + 4, 1 + 2 + 4 + 8 + 16));
}

#[test]
fn nothing_older_than_366_days_is_kept_and_adding_prunes_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir);
    let now = at(0, 12);
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        s.path(),
        format!(
            r#"{{"since": 5, "total": {{"shown": 100}}, "days": {{"{}": {{"shown": 1}}, "{}": {{"shown": 2}}, "{}": {{"shown": 4}}}}}}"#,
            day_before(now, 365),
            day_before(now, 366),
            day_before(now, 400)
        ),
    )
    .unwrap();
    let u = s.read(now);
    assert_eq!(u.year, counts(&[]), "the 366th day is kept, but is not in the 365 of the year");
    assert_eq!(u.total.shown, 100);
    s.add(&counts(&[("shown", 8)]), now).unwrap();
    let raw = jsonfile::read(s.path()).unwrap();
    let mut days: Vec<&String> = raw["days"].as_object().unwrap().keys().collect();
    days.sort();
    assert_eq!(days, [&day_before(now, 365), &day_key(now)], "older than the 366 days are dropped on the next add");
    assert_eq!(s.read(now).year.shown, 8);
    assert_eq!(s.read(now).total.shown, 108);
}

#[test]
fn a_file_written_with_31_days_kept_reads_as_before_and_the_missing_days_count_as_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir);
    let now = at(0, 12);
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        s.path(),
        r#"{"since": 5, "total": {"shown": 700}, "days": {"2026-06-20": {"shown": 3}, "2026-06-10": {"shown": 5}, "2026-05-21": {"shown": 9}}}"#,
    )
    .unwrap();
    let u = s.read(now);
    // 2026-05-21 is the 31st day back: in the year, not in the 30 days.
    assert_eq!((u.today.shown, u.week.shown, u.month.shown, u.year.shown), (3, 3, 3 + 5, 17));
    assert_eq!(u.total.shown, 700, "the total is what it was");
    s.add(&counts(&[("shown", 1)]), now).unwrap();
    let u = s.read(now);
    assert_eq!((u.today.shown, u.month.shown, u.year.shown, u.total.shown), (4, 4 + 5, 18, 701));
    // A client with no days at all: every period is empty.
    std::fs::write(s.path(), r#"{"since": 5, "total": {"shown": 7}}"#).unwrap();
    let u = s.read(now);
    assert_eq!((u.month, u.year), (Counts::default(), Counts::default()));
}
