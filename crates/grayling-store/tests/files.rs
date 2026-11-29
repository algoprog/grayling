//! The files under the data folder: whole writes and reads, damaged and missing files, folder and file modes, names that are odd, folders
//! made by several writers at once, and the same stores over several clients.

mod common;

use common::counts;
use grayling_store::jsonfile;
use grayling_store::judged::{Judged, JudgedStore};
use grayling_store::kept::KeptStore;
use grayling_store::settings::{self, Settings};
use grayling_store::usage::{Counts, UsageStore};
use grayling_store::{client_folder, judged_file, kept_file, settings_file, usage_file};
use serde_json::json;
use std::path::{Path, PathBuf};

fn names_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[test]
fn a_file_is_read_whole_and_written_whole_with_no_temporary_left_behind() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub").join("deeper").join("file.json");
    assert_eq!(jsonfile::read(&path), None, "missing reads as None");
    jsonfile::write(&path, &json!({ "a": 1 })).unwrap();
    assert_eq!(jsonfile::read(&path), Some(json!({ "a": 1 })));
    jsonfile::write(&path, &json!({ "a": 2, "b": [true] })).unwrap();
    assert_eq!(jsonfile::read(&path), Some(json!({ "a": 2, "b": [true] })), "replaced whole");
    assert_eq!(names_in(path.parent().unwrap()), ["file.json"], "no temporary file is left in the folder");
}

#[test]
fn a_damaged_file_reads_as_none_and_a_write_replaces_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.json");
    for junk in ["", "{", "{\"a\": 1", "\u{0}\u{1}", "{\"a\": 1e400}", "nul"] {
        std::fs::write(&path, junk).unwrap();
        assert_eq!(jsonfile::read(&path), None, "{junk:?}");
    }
    jsonfile::write(&path, &json!([])).unwrap();
    assert_eq!(jsonfile::read(&path), Some(json!([])));
    assert_eq!(jsonfile::read(dir.path()), None, "a folder is not a file");
}

#[cfg(unix)]
#[test]
fn files_are_0600_and_the_folders_made_for_them_0700() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("data");
    let mut s = UsageStore::new(usage_file(&root, "hydor", "a"));
    s.add(&counts(&[("shown", 1)]), 1_000).unwrap();
    let file = usage_file(&root, "hydor", "a");
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(&root.join("clients")), 0o700);
    assert_eq!(mode(file.parent().unwrap()), 0o700);
    jsonfile::write(&kept_file(&root), &json!(["x"])).unwrap();
    assert_eq!(mode(&kept_file(&root)), 0o600);
}

#[test]
fn the_folder_of_a_client_and_instance_follows_the_layout() {
    let root = PathBuf::from("/data");
    assert_eq!(usage_file(&root, "hydor", ""), PathBuf::from("/data/clients/hydor/usage.json"));
    assert_eq!(usage_file(&root, "desktop", "win-2"), PathBuf::from("/data/clients/desktop@win-2/usage.json"));
    assert_eq!(
        judged_file(&root, "desktop"),
        PathBuf::from("/data/clients/desktop/judged.json"),
        "judged belongs to the client, not the instance"
    );
    assert_eq!(kept_file(&root), PathBuf::from("/data/kept.json"));
    assert_eq!(settings_file(&root), PathBuf::from("/data/settings.json"));
}

#[test]
fn odd_client_and_instance_names_become_safe_folders_that_stay_apart() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let odd = [
        "../../etc/passwd",
        "a/b",
        "a\\b",
        "C:x",
        "con",
        "NUL.txt",
        "dot.",
        ".",
        "..",
        "",
        "é ü",
        "emoji 🎉",
        "x@y",
        "Hydor",
        "hydor",
        "a b\u{0}c",
        "name with spaces and a very long tail that goes past forty characters",
    ];
    let mut folders = std::collections::BTreeSet::new();
    for (i, client) in odd.iter().enumerate() {
        let instance = odd[odd.len() - 1 - i];
        let path = usage_file(root, client, instance);
        let folder = path.parent().unwrap();
        assert_eq!(folder.parent().unwrap(), root.join("clients"), "{client:?} stays in clients/");
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.len() <= 2 * (40 + 1 + 16) + 1, "{name}");
        assert!(name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-' | b'@')), "{name}");
        assert!(!name.starts_with('.') && name != "..", "{name}");
        folders.insert(folder.to_path_buf());
        let mut s = UsageStore::new(path);
        s.add(&counts(&[("shown", 1)]), 5_000).unwrap();
        assert_eq!(s.read(5_000).total.shown, 1, "{client:?} is kept");
    }
    assert_eq!(folders.len(), odd.len(), "no two of them share a folder");
    assert_ne!(client_folder("x@y", ""), client_folder("x", "y"), "an @ in a name cannot make an instance");
    assert_ne!(client_folder("a/b", ""), client_folder("a_b", ""));
    assert_eq!(client_folder("hydor", ""), "hydor");
    assert_eq!(client_folder("hydor", "win-2"), "hydor@win-2");
    assert!(client_folder("con", "").starts_with("con-"), "a Windows device name is hashed");
}

/// Stores have no locks: two writers of one file can lose an update (each reads, then writes the whole file). The host has one thread
/// for its stores, so that is not met in use. What is promised, and tested here, is that writers creating folders and files at once
/// all succeed, with no temporary file left behind, and that files written apart keep what was written in them.
#[test]
fn several_writers_creating_folders_and_files_at_once_all_succeed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("fresh").join("data");
    let handles: Vec<_> = (0..12)
        .map(|i| {
            let root = root.clone();
            std::thread::spawn(move || {
                let mut u = UsageStore::new(usage_file(&root, &format!("client{i}"), "shared"));
                u.add(&counts(&[("shown", i as u64 + 1)]), 9_000).unwrap();
                let mut j = JudgedStore::new(judged_file(&root, &format!("judge{i}")));
                let mut plan = Judged::new();
                plan.insert("mix".into(), common::bins(&[(0.3, 1.0, 1.0)]));
                j.add("published:r1:2", &plan).unwrap();
                // One file shared by all of them: each write is whole, so the file is a valid list whichever write came last.
                KeptStore::new(kept_file(&root)).add(&format!("word{i}")).unwrap();
                settings::write(&settings_file(&root), &Settings { threads: i as u32 % 8 + 1, ..Settings::default() }).unwrap();
            })
        })
        .collect();
    for h in handles {
        h.join().expect("no writer panicked");
    }
    for i in 0..12 {
        assert_eq!(UsageStore::new(usage_file(&root, &format!("client{i}"), "shared")).read(9_000).total.shown, i as u64 + 1);
        assert_eq!(
            JudgedStore::new(judged_file(&root, &format!("judge{i}"))).read("published:r1:2")["mix"].total[12],
            1.0,
            "confidence 0.3 is bin 12"
        );
    }
    assert_eq!(names_in(&root.join("clients")).len(), 24, "twelve usage folders and twelve judged ones");
    assert!(!names_in(&root).iter().any(|n| n.ends_with(".tmp")));
    let kept = KeptStore::new(kept_file(&root)).read().len();
    assert!((1..=12).contains(&kept), "a whole list, whichever write came last: {kept}");
    assert!(settings::read(&settings_file(&root)).threads >= 1);
}

#[test]
fn a_store_over_a_file_that_a_newer_version_wrote_keeps_working_in_every_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root).unwrap();
    jsonfile::write(&settings_file(root), &json!({ "threads": 2, "a_future_setting": { "x": 1 } })).unwrap();
    jsonfile::write(&kept_file(root), &json!(["kept", { "future": true }])).unwrap();
    let s = settings::read(&settings_file(root));
    assert_eq!(s.threads, 2);
    assert_eq!(KeptStore::new(kept_file(root)).read(), ["kept"]);
    let mut u = UsageStore::new(usage_file(root, "c", ""));
    jsonfile::write(&usage_file(root, "c", ""), &json!({ "since": 7, "total": { "shown": 4, "a_future": 1 }, "days": {} })).unwrap();
    u.add(&Counts { shown: 1, ..Counts::default() }, 10_000).unwrap();
    assert_eq!(u.read(10_000).total.shown, 5);
}
