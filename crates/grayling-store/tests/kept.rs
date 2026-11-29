//! Kept words: checked, lower case, newest last, no duplicates, at most 500, damaged reads as none, and import. Ported from the kept
//! words test of Hydor's `suggest-test.ts`.

use grayling_store::kept::{KeptStore, MAX, clean_word, kept_form};
use serde_json::{Value, json};

#[test]
fn a_word_is_checked_trimmed_lower_case_and_in_nfc() {
    assert_eq!(clean_word(&json!("  Wrng ")).unwrap(), "wrng");
    assert_eq!(clean_word(&json!("Don't")).unwrap(), "don't");
    assert_eq!(clean_word(&json!("don\u{2019}t")).unwrap(), "don\u{2019}t", "a curly apostrophe");
    assert_eq!(clean_word(&json!("Ελληνικά")).unwrap(), "ελληνικά");
    assert_eq!(clean_word(&json!("cafe\u{0301}")).unwrap(), "caf\u{e9}", "NFC");
    assert_eq!(clean_word(&json!("e\u{0301}tat")).unwrap(), "\u{e9}tat", "a combining mark is part of a letter");
    assert_eq!(clean_word(&json!("a".repeat(64))).unwrap().len(), 64);
    assert_eq!(clean_word(&json!("ʼa")).unwrap(), "ʼa", "the modifier apostrophe");
    for v in [
        json!(""),
        json!("   "),
        json!("two words"),
        json!("a-b"),
        json!("abc1"),
        json!("a.b"),
        json!("a".repeat(65)),
        json!(5),
        json!(null),
        json!({}),
        json!(["a"]),
    ] {
        assert_eq!(clean_word(&v).unwrap_err(), "word: one word", "{v}");
    }
    assert_eq!(kept_form("ΑΒΓ"), "αβγ");
}

#[test]
fn kept_words_are_newest_last_once_and_at_most_500() {
    let dir = tempfile::tempdir().unwrap();
    let mut k = KeptStore::new(dir.path().join("kept.json"));
    assert!(k.read().is_empty());
    assert_eq!(k.add("one").unwrap(), 1);
    assert_eq!(k.add("two").unwrap(), 2);
    assert_eq!(k.add("three").unwrap(), 3);
    assert_eq!(k.add("one").unwrap(), 3, "keeping one again adds no second");
    assert_eq!(k.read(), ["two", "three", "one"], "and moves it to the end");
    assert_eq!(k.add("TWO").unwrap(), 3, "case does not matter");
    assert_eq!(k.read(), ["three", "one", "two"]);
    assert!(k.contains("Three") && !k.contains("four"));
    k.forget().unwrap();
    assert!(k.read().is_empty());

    for i in 0..MAX + 5 {
        k.add(&format!("w{i}")).unwrap();
    }
    let all = k.read();
    assert_eq!(all.len(), MAX, "at most 500");
    assert_eq!(all.last().unwrap(), &format!("w{}", MAX + 4), "the newest is last");
    assert!(!all.contains(&"w0".to_string()), "the oldest went");
}

#[test]
fn a_damaged_or_odd_file_reads_as_none_or_skips_what_is_not_a_word() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kept.json");
    let k = grayling_store::kept::KeptStore::new(&path);
    std::fs::write(&path, "{nonsense").unwrap();
    assert!(k.read().is_empty());
    std::fs::write(&path, r#"{"a": 1}"#).unwrap();
    assert!(k.read().is_empty(), "not a list");
    std::fs::write(&path, r#"["ok", 3, "", "OK", null, "fine", {"word": "x"}]"#).unwrap();
    assert_eq!(k.read(), ["ok", "fine"], "what is not a word is skipped, and a word once");
}

#[test]
fn importing_merges_the_lists_and_importing_twice_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut k = KeptStore::new(dir.path().join("kept.json"));
    k.add("here").unwrap();
    k.add("shared").unwrap();
    let old: Value = json!(["Old", "shared", "", 4, "old"]);
    // Imported words count as the older ones; a word in both is kept once, at its newest place: ["old", "here", "shared"].
    assert_eq!(k.import(&old).unwrap(), 3);
    assert_eq!(k.read(), ["old", "here", "shared"]);
    assert_eq!(k.import(&old).unwrap(), 3, "twice: nothing is added");
    assert_eq!(k.read(), ["old", "here", "shared"]);
    assert_eq!(k.import(&json!({ "not": "a list" })).unwrap(), 3, "not a list: nothing");
    assert_eq!(k.read(), ["old", "here", "shared"]);
}

#[test]
fn a_store_over_a_damaged_file_starts_again_and_contains_is_case_blind() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kept.json");
    std::fs::write(&path, "[[").unwrap();
    let mut k = KeptStore::new(&path);
    assert!(!k.contains("anything"));
    assert_eq!(k.add("Fresh").unwrap(), 1);
    assert!(k.contains("FRESH"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "[\n  \"fresh\"\n]");
}
