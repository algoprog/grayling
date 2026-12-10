//! The sentence-correction files (the adapter, `gate.json`, `vocab.bin`): where they are, when they are fetched, what a folder of one's own does.

mod common;
use common::*;
use grayling_fetch::pins::Pins;
use grayling_fetch::{Cancel, FetchCommand, Overrides, Quant, Setup};
use std::fs;

const REV: &str = "89abcdef0123456789abcdef0123456789abcdef";

fn bodies() -> Vec<(&'static str, Vec<u8>)> {
    vec![("adapter-f16.gguf", data(30_000, 3)), ("gate.json", b"{\"settings\":{}}".to_vec()), ("vocab.bin", data(5_000, 4))]
}

/// A set-up whose pins name the three files at `rev` (empty: not published), the server having them.
fn with_correct(rev: &str, own: Option<std::path::PathBuf>) -> (Fixture, Setup) {
    let f = fixture("r1111111111111111");
    let mut pins: Pins = test_pins("r1111111111111111", None, None, &f.server.base());
    pins.correct_repo = "test/correct".into();
    pins.correct_revision = rev.into();
    pins.correct_files = bodies().iter().map(|(n, b)| pin(n, b)).collect();
    for (n, b) in bodies() {
        f.server.set(&format!("/test/correct/resolve/{REV}/{n}"), Route::File(b));
    }
    let setup = Setup::new(&f.data, &f.cache)
        .with_fetch(FetchCommand::new(BIN))
        .with_pins(pins)
        .with_overrides(Overrides { hf_endpoint: Some(f.server.base()), correct_dir: own, ..Default::default() })
        .with_hydor_cache(None)
        .with_hydor_llama(None)
        .with_stall_secs(5)
        .with_retry_waits(vec![]);
    (f, setup)
}

#[test]
fn nothing_is_fetched_before_the_release_is_published() {
    let (f, s) = with_correct("", None);
    assert!(!s.correct_published() && !s.correct_missing() && s.correct_paths().is_none());
    s.prepare_correct(|_| {}, &Cancel::new()).unwrap();
    assert!(f.server.hits().iter().all(|h| !h.path.contains("/test/correct/")));
}

#[test]
fn the_three_files_are_fetched_checked_and_counted_in_the_language_models_download() {
    let (f, s) = with_correct(REV, None);
    assert!(s.correct_published() && s.correct_missing() && s.correct_paths().is_none());
    let total: u64 = bodies().iter().map(|(_, b)| b.len() as u64).sum();
    // they count for the language model's download, not for the small model's alone
    assert_eq!(s.download_bytes(Some(Quant::Q8)), s.download_bytes(None) + 200_008 + total);
    let lines = Lines::default();
    s.prepare_correct(lines.sink(), &Cancel::new()).unwrap();
    let p = s.correct_paths().expect("all three are there");
    assert_eq!(fs::read(&p.adapter).unwrap(), bodies()[0].1);
    assert_eq!(fs::read(&p.gate).unwrap(), bodies()[1].1);
    assert_eq!(fs::read(&p.vocab).unwrap(), bodies()[2].1);
    assert!(
        p.adapter.starts_with(s.correct_dir())
            && s.correct_dir().file_name().unwrap().to_string_lossy().starts_with("correct-89abcdef0123")
    );
    assert!(!s.correct_missing());
    assert_eq!(s.download_bytes(Some(Quant::Q8)), s.download_bytes(None) + 200_008);
    // again: nothing is downloaded
    let hits = f.server.hits().len();
    s.prepare_correct(|_| {}, &Cancel::new()).unwrap();
    assert_eq!(f.server.hits().len(), hits);
}

#[test]
fn a_file_of_the_wrong_size_is_fetched_again_and_a_wrong_download_is_refused() {
    let (f, s) = with_correct(REV, None);
    s.prepare_correct(|_| {}, &Cancel::new()).unwrap();
    let p = s.correct_paths().unwrap();
    fs::write(&p.gate, b"cut").unwrap();
    assert!(s.correct_paths().is_none() && s.correct_missing());
    s.prepare_correct(|_| {}, &Cancel::new()).unwrap();
    assert_eq!(fs::read(&s.correct_paths().unwrap().gate).unwrap(), bodies()[1].1);
    // the server gives another file of the same size: its SHA-256 is wrong
    fs::remove_file(&p.vocab).unwrap();
    f.server.set(&format!("/test/correct/resolve/{REV}/vocab.bin"), Route::File(data(5_000, 99)));
    assert!(s.prepare_correct(|_| {}, &Cancel::new()).is_err());
    assert!(s.correct_paths().is_none());
}

#[test]
fn a_folder_of_ones_own_is_used_as_it_is_and_nothing_is_fetched() {
    let own = tempfile::tempdir().unwrap();
    let (f, s) = with_correct(REV, Some(own.path().to_path_buf()));
    assert!(s.correct_published() && !s.correct_missing() && s.correct_paths().is_none(), "empty folder: not there");
    // the research's export has the adapter under its own name and no vocab.bin yet
    fs::write(own.path().join("gate.json"), b"{}").unwrap();
    fs::write(own.path().join("my-adapter.gguf"), b"gguf").unwrap();
    assert!(s.correct_paths().is_none());
    fs::write(own.path().join("vocab.bin"), b"v").unwrap();
    let p = s.correct_paths().unwrap();
    assert_eq!(
        (p.adapter.clone(), p.gate.clone(), p.vocab.clone()),
        (own.path().join("my-adapter.gguf"), own.path().join("gate.json"), own.path().join("vocab.bin"))
    );
    // two adapters: not told which
    fs::write(own.path().join("other.gguf"), b"gguf").unwrap();
    assert!(s.correct_paths().is_none());
    s.prepare_correct(|_| {}, &Cancel::new()).unwrap();
    assert!(f.server.hits().iter().all(|h| !h.path.contains("/test/correct/")));
    assert_eq!(s.download_bytes(Some(Quant::Q8)), s.download_bytes(None) + 200_008);
}

#[test]
fn the_real_pins_name_the_three_files_and_no_revision_yet() {
    let p = Pins::real();
    assert_eq!(p.correct_repo, "algoprog/grayling-0.8b");
    assert_eq!(
        p.correct_files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        ["grayling-0.8b-v2-adapter-f16.gguf", "gate.json", "vocab.bin"]
    );
    assert!(p.correct_files.iter().all(|f| f.sha256.len() == 64 && f.bytes > 0));
    assert!(p.correct_revision.is_empty() || grayling_fetch::pins::words_published(&p.correct_revision));
}
