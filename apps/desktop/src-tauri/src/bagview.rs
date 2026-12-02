//! The sentences the app keeps (`bag_list`, `bag_delete`): listed word for word, with search, by month; deleted one by one, by month, or all.
//!
//! A sentence's `id` says where it is (the bag file's number, or `m` for what still waits in memory), its place in the list, and a hash of
//! its text, so that a list that changed meanwhile (a deletion shuffles a bag) cannot make the wrong sentence go: the id is looked for
//! again by bag and hash.

use crate::core::Core;
use grayling_app::bag::{BagError, Entry, SentenceRef};
use grayling_app::clock::Month;
use serde_json::{Value, json};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// The most sentences one deletion may name.
pub const IDS_MAX: usize = 2000;

fn hash(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

pub fn id_of(at: SentenceRef, text: &str) -> String {
    format!("{}:{}:{:x}", at.bag.map_or("m".to_string(), |n| n.to_string()), at.index, hash(text))
}

/// `(bag, index, hash)` of an id.
pub fn parse_id(id: &str) -> Option<(Option<u64>, usize, u64)> {
    let mut it = id.split(':');
    let bag = match it.next()? {
        "m" => None,
        n => Some(n.parse().ok()?),
    };
    let index = it.next()?.parse().ok()?;
    let h = u64::from_str_radix(it.next()?, 16).ok()?;
    it.next().is_none().then_some((bag, index, h))
}

pub fn parse_month(s: &str) -> Option<Month> {
    let (y, m) = s.split_once('-')?;
    let (year, month) = (y.parse::<i32>().ok()?, m.parse::<u8>().ok()?);
    ((1..=12).contains(&month) && (1970..=9999).contains(&year)).then_some(Month { year, month })
}

/// What is told of a failure: fixed words, never any of the text.
pub fn say(_e: BagError) -> String {
    "Grayling could not read or change the sentences it keeps.".to_string()
}

/// Whether the search (lower case) is in the sentence or in the text it answered.
fn matches(e: &Entry, q: &str) -> bool {
    e.text.to_lowercase().contains(q) || e.around.as_ref().is_some_and(|a| a.to_lowercase().contains(q))
}

/// A sentence as the page lists it: with the text it answered, kept with it, when there is one.
fn item_of(e: &Entry) -> Value {
    let mut item = json!({ "id": id_of(e.at, &e.text), "text": e.text, "month": e.month.to_string() });
    if let (Some(a), Some(m)) = (&e.around, item.as_object_mut()) {
        m.insert("around".into(), json!(a));
    }
    item
}

pub fn list(core: &Core, query: Option<String>, month: Option<String>, offset: usize, limit: usize) -> Result<Value, String> {
    let l = core.bag.lock().unwrap_or_else(|e| e.into_inner()).list().map_err(say)?;
    let q = query.map(|q| q.trim().to_lowercase()).filter(|q| !q.is_empty());
    let month = month.filter(|m| !m.is_empty());
    let matching: Vec<_> = l
        .entries
        .iter()
        .filter(|e| month.as_ref().is_none_or(|m| e.month.to_string() == *m))
        .filter(|e| q.as_ref().is_none_or(|q| matches(e, q)))
        .collect();
    let items: Vec<Value> = matching.iter().skip(offset).take(limit.clamp(1, 500)).map(|e| item_of(e)).collect();
    Ok(json!({ "items": items, "total": matching.len() }))
}

pub fn delete(core: &Core, ids: Option<Vec<String>>, month: Option<String>, all: bool) -> Result<(), String> {
    let result = (|| {
        let mut bag = core.bag.lock().unwrap_or_else(|e| e.into_inner());
        if all {
            return bag.delete_all();
        }
        if let Some(m) = month.as_deref().filter(|m| !m.is_empty()) {
            let m = parse_month(m).ok_or(BagError::Damaged)?;
            return bag.delete_month(m).map(drop);
        }
        for id in ids.unwrap_or_default().iter().take(IDS_MAX) {
            let Some((bag_no, index, h)) = parse_id(id) else { continue };
            // Where it is now: by the bag and the hash (a bag is shuffled when a sentence is taken out of it).
            let l = bag.list()?;
            let found = l
                .entries
                .iter()
                .find(|e| e.at.bag == bag_no && hash(&e.text) == h && e.at.index == index)
                .or_else(|| l.entries.iter().find(|e| e.at.bag == bag_no && hash(&e.text) == h));
            if let Some(e) = found {
                bag.delete_sentence(e.at)?;
            }
        }
        Ok(())
    })();
    core.bag_changed();
    result.map_err(say)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_is_listed_with_the_text_it_answered_and_found_by_either() {
        let at = SentenceRef { bag: Some(3), index: 1 };
        let month = Month { year: 2026, month: 12 };
        let with = Entry { at, month, text: "Yes, on Friday.".into(), around: Some("Are you free on Friday?".into()) };
        let without = Entry { at, month, text: "Yes, on Friday.".into(), around: None };
        let v = item_of(&with);
        assert_eq!(
            (v["text"].as_str(), v["around"].as_str(), v["month"].as_str()),
            (Some("Yes, on Friday."), Some("Are you free on Friday?"), Some("2026-12"))
        );
        assert_eq!(v["id"], item_of(&without)["id"], "the id is of the sentence only");
        assert!(item_of(&without).get("around").is_none());
        assert!(matches(&with, "friday?") && matches(&with, "free on") && matches(&without, "yes"));
        assert!(!matches(&without, "free on") && !matches(&with, "nothing"));
    }

    #[test]
    fn ids_round_trip() {
        let id = id_of(SentenceRef { bag: Some(12), index: 3 }, "a sentence");
        let (b, i, h) = parse_id(&id).unwrap();
        assert_eq!((b, i, h), (Some(12), 3, hash("a sentence")));
        let id = id_of(SentenceRef { bag: None, index: 0 }, "x");
        assert_eq!(parse_id(&id).unwrap().0, None);
        assert!(parse_id("nonsense").is_none());
        assert!(parse_id("1:2:3:4").is_none());
        assert!(parse_id("x:2:3").is_none());
    }

    #[test]
    fn months() {
        assert_eq!(parse_month("2026-11"), Some(Month { year: 2026, month: 11 }));
        assert!(parse_month("2026-13").is_none());
        assert!(parse_month("November").is_none());
    }
}
