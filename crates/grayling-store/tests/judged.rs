//! Judged guesses: the release's thresholds, the fit, the checked bodies, halving past 3,000, the latest four models, and import. Ported
//! from the threshold tests of Hydor's `suggest-test.ts`.

mod common;

use common::{bins, judged, near};
use grayling_store::jsonfile;
use grayling_store::judged::{
    BINS, Bins, Calibration, Judged, JudgedStore, Thresholds, clean_judged, fit_theta, fitted_thetas, lower_bound, score_key, theta_for,
    thresholds_of, with_points, worker_calibration,
};
use serde_json::{Value, json};

fn cal(entries: &[(&str, &[(&str, f64)])]) -> Calibration {
    entries.iter().map(|(plan, t)| ((*plan).to_string(), t.iter().map(|(k, v)| ((*k).to_string(), *v)).collect())).collect()
}

fn body(j: &Bins) -> Value {
    json!({ "judged": { "mix": { "right": j.right, "total": j.total } } })
}

#[test]
fn the_release_thresholds_are_read_as_the_worker_reads_them() {
    let c = with_points(
        &cal(&[("mix", &[("0.3", 0.2), ("0.4", 0.3), ("0.5", 0.5)]), ("llm", &[("0.3", 0.25)])]),
        Some(&cal(&[("mix", &[("0.2", 0.08), ("0.3", 0.9)]), ("slm", &[("0.2", 0.1)])])),
    );
    assert_eq!(
        c["mix"],
        cal(&[("mix", &[("0.2", 0.08), ("0.3", 0.2), ("0.4", 0.3), ("0.5", 0.5)])])["mix"],
        "points the release does not list are added; its own stay"
    );
    assert!(!c.contains_key("slm"), "no table is made for a plan without one");
    near(theta_for(&c, "mix", 0.35), 0.25);
    near(theta_for(&c, "mix", 0.1), 0.08);
    near(theta_for(&c, "mix", 0.6), 0.5);
    near(theta_for(&c, "slm", 0.4), 0.3);
    near(theta_for(&Calibration::new(), "slm", 0.4), 0.4);

    let marg = cal(&[("mix", &[("0.2", 0.7)])]);
    assert_eq!(worker_calibration(&c, None, Some(&marg)), marg, "the app's table in place of the release's");
    assert_eq!(worker_calibration(&c, None, None), c, "else the release's own");
}

#[test]
fn a_threshold_is_fitted_from_400_judged_guesses_on_within_bounds_of_the_releases() {
    let release = 0.3;
    assert_eq!(fit_theta(None, release, 0.2), None);
    assert_eq!(fit_theta(Some(&bins(&[(0.5, 399.0, 300.0)])), release, 0.2), None, "too few");

    // None right around 0.05, 10% around 0.1, 30% around 0.2, 80% around 0.6: from 0.075 up, 32% are right.
    let b = bins(&[(0.05, 600.0, 0.0), (0.1, 200.0, 20.0), (0.2, 200.0, 60.0), (0.6, 100.0, 80.0)]);
    near(fit_theta(Some(&b), 0.15, 0.2).unwrap(), 0.075);
    near(fit_theta(Some(&bins(&[(0.1, 400.0, 40.0), (0.2, 200.0, 100.0)])), release, 0.4).unwrap(), 0.125);
    near(fit_theta(Some(&bins(&[(0.5, 400.0, 400.0)])), release, 0.2).unwrap(), 0.1);
    near(fit_theta(Some(&bins(&[(0.7, 400.0, 0.0), (0.9, 100.0, 90.0)])), release, 0.4).unwrap(), 0.45);
    // At least 60 guesses at or above the edge: a handful of sure ones does not make it.
    near(fit_theta(Some(&bins(&[(0.05, 400.0, 0.0), (0.9, 59.0, 59.0)])), release, 0.2).unwrap(), release);
    // Right exactly as often as wanted, on few guesses, is not enough: the lower bound of the share must reach it.
    near(fit_theta(Some(&bins(&[(0.05, 340.0, 0.0), (0.5, 60.0, 12.0)])), release, 0.2).unwrap(), release);
    assert!(lower_bound(1200.0, 6000.0) > 0.19 && lower_bound(12.0, 60.0) < 0.16, "the bound tightens with more guesses");
    assert_eq!(lower_bound(5.0, 0.0), 0.0);

    let judged_map: Judged = [("mix".to_string(), bins(&[(0.15, 500.0, 250.0)])), ("slm".to_string(), bins(&[(0.15, 100.0, 50.0)]))].into();
    let f = fitted_thetas(&judged_map, &cal(&[("mix", &[("0.2", 0.3)])]), 0.2);
    assert_eq!(f.keys().collect::<Vec<_>>(), ["mix"], "a plan without enough keeps the release's");
}

#[test]
fn what_settings_says_about_the_fitting() {
    assert_eq!(thresholds_of(&Judged::new()), Thresholds { judged: 0, needed: 400, fitted: false });
    let some: Judged = [("mix".to_string(), bins(&[(0.1, 120.0, 1.0)])), ("llm".to_string(), bins(&[(0.1, 30.0, 1.0)]))].into();
    assert_eq!(thresholds_of(&some), Thresholds { judged: 120, needed: 400, fitted: false }, "the plan nearest to it");
    let fitted: Judged = [
        ("mix".to_string(), bins(&[(0.1, 500.0, 1.0)])),
        ("llm".to_string(), bins(&[(0.1, 450.0, 1.0)])),
        ("slm".to_string(), bins(&[(0.1, 30.0, 1.0)])),
    ]
    .into();
    assert_eq!(thresholds_of(&fitted), Thresholds { judged: 950, needed: 400, fitted: true }, "those that are fitted");
    assert_ne!(score_key(true, "r1"), score_key(false, "r1"));
    assert_eq!(score_key(false, "r1"), "published:r1:2", "the score version is part of the key");
    assert_eq!(score_key(true, "r1"), "personal:r1:2");
}

#[test]
fn judged_counts_are_checked_plans_only_whole_and_never_more_right_than_judged() {
    assert_eq!(clean_judged(&json!({})).unwrap(), Judged::new());
    let good = bins(&[(0.3, 10.0, 4.0)]);
    let ok = clean_judged(&body(&good)).unwrap();
    assert_eq!(ok, judged("mix", good.clone()));
    let mut as_floats = body(&good);
    as_floats["judged"]["mix"]["total"][12] = json!(10.0);
    assert_eq!(clean_judged(&as_floats).unwrap(), judged("mix", good.clone()), "10.0 is 10");

    let wrong = [
        json!({ "judged": 3 }),
        json!({ "judged": { "all": { "right": good.right, "total": good.total } } }),
        json!({ "judged": { "mix": { "right": good.right } } }),
        json!({ "judged": { "mix": { "right": good.right, "total": good.total, "text": "a" } } }),
        json!({ "judged": { "mix": { "right": &good.right[1..], "total": good.total } } }),
        json!({ "judged": { "mix": { "right": good.total, "total": good.right } } }),
        body(&bins(&[(0.3, 5001.0, 0.0)])),
        body(&bins(&[(0.3, 1.5, 0.0)])),
        body(&bins(&[(0.3, -1.0, 0.0)])),
    ];
    for w in &wrong {
        let err = clean_judged(w).expect_err(&w.to_string());
        assert!(err.starts_with("judged"), "{err}");
    }
    assert!(clean_judged(&json!({ "judged": { "mix": { "right": [0], "total": [0] } } })).unwrap_err().contains("40 whole numbers"));
}

#[test]
fn judged_counts_are_kept_by_model_and_halved_past_3000() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = JudgedStore::new(dir.path().join("judged.json"));
    let key = "published:a:2";
    s.add(key, &judged("mix", bins(&[(0.3, 2000.0, 1000.0)]))).unwrap();
    let mut second = judged("mix", bins(&[(0.5, 1000.0, 400.0)]));
    second.insert("slm".into(), bins(&[(0.1, 4.0, 2.0)]));
    s.add(key, &second).unwrap();
    let total: f64 = s.read(key)["mix"].total.iter().sum();
    assert_eq!(total, 3000.0, "3,000 is not past it");

    s.add(key, &judged("mix", bins(&[(0.5, 2.0, 2.0)]))).unwrap();
    let k = s.read(key);
    let mix = &k["mix"];
    assert_eq!(
        [mix.total[12], mix.right[12], mix.total[20], mix.right[20], k["slm"].total[4]],
        [1000.0, 500.0, 501.0, 201.0, 4.0],
        "every bin of the plan halved, the other plan not"
    );
    assert!(s.read("personal:a:2").is_empty(), "another model starts afresh");

    for other in ["b", "c", "d", "e"] {
        s.add(other, &judged("mix", bins(&[(0.3, 1.0, 1.0)]))).unwrap();
    }
    let keys = keys_in_file(s.path());
    assert_eq!(keys, ["b", "c", "d", "e"], "the latest four models are kept, the latest last");
    assert!(s.read(key).is_empty(), "the oldest went");

    std::fs::write(s.path(), "{nonsense").unwrap();
    assert!(s.read("b").is_empty(), "damaged reads as nothing judged");
    s.add("f", &judged("mix", bins(&[(0.3, 1.0, 1.0)]))).unwrap();
    assert_eq!(keys_in_file(s.path()), ["f"], "and a write starts a fresh file");
}

#[test]
fn nothing_judged_writes_nothing_and_reset_forgets_everything() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = JudgedStore::new(dir.path().join("judged.json"));
    s.add("k", &Judged::new()).unwrap();
    s.add("k", &judged("mix", bins(&[(0.3, 0.0, 0.0)]))).unwrap();
    assert!(!s.path().exists(), "no judged guesses: no file");
    s.add("k", &judged("mix", bins(&[(0.3, 3.0, 1.0)]))).unwrap();
    assert_eq!(thresholds_of(&s.read("k")), Thresholds { judged: 3, needed: 400, fitted: false });
    s.reset().unwrap();
    assert!(s.read("k").is_empty());
    assert_eq!(jsonfile::read(s.path()).unwrap(), json!([]));
}

#[test]
fn stored_counts_that_are_too_large_or_not_lists_of_40_are_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let s = JudgedStore::new(dir.path().join("judged.json"));
    std::fs::create_dir_all(dir.path()).unwrap();
    let ok = vec![1.0; BINS];
    let huge = vec![1e300; BINS];
    std::fs::write(
        s.path(),
        json!([
            { "key": "a", "plans": { "mix": { "right": ok, "total": ok }, "llm": { "right": huge, "total": huge }, "slm": { "right": [1.0], "total": [1.0] }, "xyz": { "right": ok, "total": ok } } },
            { "key": "b", "plans": "nothing" },
            { "plans": {} }
        ])
        .to_string(),
    )
    .unwrap();
    let a = s.read("a");
    assert_eq!(a.keys().collect::<Vec<_>>(), ["mix"], "a plan with a count past the cap, one not of 40, or not a plan is left out");
    assert!(s.read("b").is_empty());
}

#[test]
fn an_earlier_hydor_is_imported_once_and_only_into_a_client_with_nothing_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = JudgedStore::new(dir.path().join("clients").join("c").join("judged.json"));
    let old = json!({
        "published:a:2": { "mix": { "right": vec![1.0; BINS], "total": vec![2.0; BINS] } },
        "personal:a:2": { "slm": { "right": [0.0], "total": [0.0] } },
        "published:old:1": { "mix": { "right": vec![0.0; BINS], "total": vec![3.0; BINS] } },
        "published:older:1": { "mix": { "right": vec![0.0; BINS], "total": vec![3.0; BINS] } },
        "published:oldest:1": { "mix": { "right": vec![0.0; BINS], "total": vec![3.0; BINS] } }
    });
    assert!(s.import(&old).unwrap());
    assert_eq!(keys_in_file(s.path()).len(), 4, "the latest four keys in sorted order are kept");
    assert_eq!(s.read("published:a:2")["mix"].total[0], 2.0);
    assert!(s.read("personal:a:2").is_empty(), "sorted first: beyond the four");
    assert!(
        !s.import(&json!({ "published:z:2": { "mix": { "right": vec![0.0; BINS], "total": vec![9.0; BINS] } } })).unwrap(),
        "twice: nothing is added"
    );
    assert!(s.read("published:z:2").is_empty());
    assert!(!s.import(&json!([1])).unwrap());
    s.reset().unwrap();
    assert!(!s.import(&old).unwrap(), "a reset client has something kept");
}

#[test]
fn judged_counts_in_a_newer_file_with_unknown_fields_are_read_as_far_as_they_are_known() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = JudgedStore::new(dir.path().join("judged.json"));
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        s.path(),
        json!([{ "key": "published:a:2", "plans": { "mix": { "right": vec![0.0; BINS], "total": vec![5.0; BINS] } }, "future": true }])
            .to_string(),
    )
    .unwrap();
    assert_eq!(thresholds_of(&s.read("published:a:2")).judged, 200);
    s.add("published:a:2", &judged("mix", bins(&[(0.3, 1.0, 1.0)]))).unwrap();
    assert_eq!(thresholds_of(&s.read("published:a:2")).judged, 201);
}

fn keys_in_file(path: &std::path::Path) -> Vec<String> {
    let v = jsonfile::read(path).unwrap();
    v.as_array().unwrap().iter().map(|i| i["key"].as_str().unwrap().to_string()).collect()
}
