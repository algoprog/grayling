//! The settings: defaults, checked changes, what is kept, damaged and newer files, and the thread counts. Ported from the settings tests
//! of Hydor's `suggest-test.ts`, with the numbers and errors of `protocol.md`.

use grayling_store::jsonfile;
use grayling_store::settings::{Llm, Quant, Schedule, Settings, llm_threads, merge, read, train_threads, worker_threads, write};
use serde_json::{Value, json};

fn fails(patch: Value, field: &str) {
    let err = merge(&Settings::default(), &patch, true).expect_err(&patch.to_string());
    assert!(err.starts_with(field), "{err} should name {field}");
}

#[test]
fn defaults_checked_changes_and_only_what_differs_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    assert_eq!(read(&path), Settings::default(), "no file: the defaults");
    assert!(Settings::default().personalise, "on from the start");

    let base = Settings::default();
    let a = merge(&base, &json!({ "personalise": false, "threads": 2, "user_weight": 6, "llm": "off" }), true).unwrap();
    assert!(!a.personalise);
    assert_eq!((a.threads, a.user_weight, a.llm), (2, 6, Llm::Off));
    assert_eq!(base, Settings::default(), "the defaults are never changed");

    write(&path, &a).unwrap();
    assert_eq!(
        jsonfile::read(&path).unwrap(),
        json!({ "llm": "off", "personalise": false, "threads": 2, "user_weight": 6 }),
        "only what differs is kept"
    );
    assert_eq!(read(&path), a);
    write(&path, &Settings::default()).unwrap();
    assert_eq!(jsonfile::read(&path).unwrap(), json!({}), "the defaults keep nothing");
    assert_eq!(read(&path), Settings::default());
}

#[test]
fn a_wrong_value_is_an_error_that_names_the_field_and_limits_are_inclusive() {
    fails(json!({ "llm": "maybe" }), "llm: one of auto, on, off");
    fails(json!({ "quant": "q5" }), "quant: one of q8, q4");
    fails(json!({ "schedule": "daily" }), "schedule: one of nightly, weekly, manual");
    fails(json!({ "personalise": "yes" }), "personalise: true or false");
    fails(json!({ "train_gpu": 1 }), "train_gpu: true or false");
    fails(json!({ "threads": 33 }), "threads: a whole number from 0 to 32");
    fails(json!({ "threads": -1 }), "threads: a whole number from 0 to 32");
    fails(json!({ "user_weight": 0 }), "user_weight: a whole number from 1 to 16");
    fails(json!({ "user_weight": 17 }), "user_weight: a whole number from 1 to 16");
    fails(json!({ "train_threads": 65 }), "train_threads: a whole number from 0 to 64");
    fails(json!({ "nonsense": 1 }), "nonsense: not a setting of word suggestions");
    fails(json!({ "precision": 0.2 }), "precision: not a setting of word suggestions");
    let err = merge(&Settings::default(), &json!([]), true).unwrap_err();
    assert_eq!(err, "Send the settings to change as an object");

    let edge = merge(&Settings::default(), &json!({ "threads": 32, "user_weight": 16, "train_threads": 64 }), true).unwrap();
    assert_eq!((edge.threads, edge.user_weight, edge.train_threads), (32, 16, 64));
    let low = merge(&Settings::default(), &json!({ "user_weight": 1, "threads": 0, "train_threads": 0 }), true).unwrap();
    assert_eq!((low.user_weight, low.threads, low.train_threads), (1, 0, 0));
}

#[test]
fn what_is_not_strict_is_left_as_it_was_and_unknown_fields_are_ignored() {
    let base = Settings::default();
    let a = merge(&base, &json!({ "llm": "x", "quant": "q4", "user_weight": 99, "newer_thing": { "a": 1 } }), false).unwrap();
    assert_eq!(a.llm, Llm::Auto, "a value no longer valid reads as its default");
    assert_eq!(a.quant, Quant::Q4);
    assert_eq!(a.user_weight, 4);
    assert_eq!(merge(&base, &json!("not an object"), false).unwrap(), base);
}

#[test]
fn numbers_as_floats_and_very_large_numbers() {
    // JSON 2.0 is the whole number 2, as in JavaScript; 2.5 and anything past the limits are refused.
    let s = merge(&Settings::default(), &json!({ "threads": 2.0, "user_weight": 16.0 }), true).unwrap();
    assert_eq!((s.threads, s.user_weight), (2, 16));
    fails(json!({ "threads": 2.5 }), "threads: a whole number from 0 to 32");
    fails(json!({ "user_weight": 1e300 }), "user_weight: a whole number from 1 to 16");
    fails(json!({ "train_threads": 18446744073709551615u64 }), "train_threads: a whole number from 0 to 64");
    fails(json!({ "threads": 4294967296u64 }), "threads: a whole number from 0 to 32");
    fails(json!({ "user_weight": -3.0 }), "user_weight: a whole number from 1 to 16");
}

#[test]
fn damaged_files_read_as_the_defaults_and_a_newer_file_keeps_what_it_knows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, "{nonsense").unwrap();
    assert_eq!(read(&path), Settings::default());
    std::fs::write(&path, "[1, 2]").unwrap();
    assert_eq!(read(&path), Settings::default(), "not an object");
    std::fs::write(&path, r#"{"threads": "x", "llm": "on", "quant": "q5", "train_gpu": false}"#).unwrap();
    let s = read(&path);
    assert_eq!((s.threads, s.llm, s.quant, s.train_gpu), (0, Llm::On, Quant::Q8, false), "each value read on its own");

    // Written by a newer version: its own fields are ignored here, and what it knows is read.
    std::fs::write(&path, r#"{"threads": 3, "schedule": "weekly", "future_switch": true, "future_block": {"x": [1]}}"#).unwrap();
    let s = read(&path);
    assert_eq!((s.threads, s.schedule), (3, Schedule::Weekly));
    assert!(merge(&s, &json!({ "future_switch": true }), true).is_err(), "a change of it is refused");
}

#[test]
fn threads_are_chosen_from_the_cores_unless_the_setting_says_otherwise() {
    let d = Settings::default();
    assert_eq!([1, 2, 8, 32].map(|c| llm_threads(&d, c)), [1, 1, 4, 4], "the smaller of 4 and half the cores");
    assert_eq!(llm_threads(&Settings { threads: 3, ..d.clone() }, 1), 3);
    assert_eq!(worker_threads(&d), 2);
    assert_eq!(worker_threads(&Settings { threads: 10, ..d.clone() }), 4);
    assert_eq!(worker_threads(&Settings { threads: 3, ..d.clone() }), 3);
    assert_eq!([1, 8, 32, 40].map(|c| train_threads(&d, c)), [1, 4, 16, 16], "half the cores, at most 16");
    assert_eq!(train_threads(&Settings { train_threads: 3, ..d.clone() }, 32), 3, "the setting wins");
}
