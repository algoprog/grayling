//! The app as a provider of texts (docs/protocol.md, "Learning"): when the host starts a learning run it sends `texts` with the name of an
//! empty private file; the app decrypts the bags and writes the sentences there, one JSON object a line, with `ts` the `until` of the event
//! for all (the bags have no times), then answers with how many there are. A sentence kept with the text it answered (the setting
//! `text_around`, on) is a `user` line, `{"kind": "user", "text", "ts", "reply"}`, which the trainer learns as the engine will read it:
//! after that text, with no loss on it. Any other is a `doc` line, `{"kind": "doc", "text", "ts"}`. With the setting off nothing is written
//! with a `reply`, whatever was kept before. `fresh` is how many were added since the last run: a counter kept by the bag, never times.
//!
//! What waits in memory goes too: it is the person's own typing, on the way to a file that the host deletes when the run ends.

use crate::bag::{Sentence, SharedBag};
use grayling_protocol::messages::{TextsEvent, TextsReply};
use std::io::Write;
use std::path::Path;

/// Writes the texts as JSON lines to `file` (which exists, and is the person's alone: it is written in place). A sentence with the text it
/// answered is a `user` line with it as `reply` when `with_around` (the setting `text_around`), else a `doc` line. Returns how many of
/// each: `(user, doc)`.
pub fn write_texts(texts: &[Sentence], file: &Path, ts: u64, with_around: bool) -> std::io::Result<(u64, u64)> {
    let mut f = std::fs::OpenOptions::new().write(true).truncate(true).open(file)?;
    let mut out = Vec::new();
    let (mut user, mut doc) = (0, 0);
    for t in texts {
        match t.around.as_deref().filter(|_| with_around) {
            Some(reply) => {
                serde_json::to_writer(&mut out, &serde_json::json!({ "kind": "user", "text": t.text, "ts": ts, "reply": reply }))?;
                user += 1;
            }
            None => {
                serde_json::to_writer(&mut out, &serde_json::json!({ "kind": "doc", "text": t.text, "ts": ts }))?;
                doc += 1;
            }
        }
        out.push(b'\n');
    }
    f.write_all(&out)?;
    f.sync_all()?;
    Ok((user, doc))
}

/// The answer to a `texts` event: writes the file, and counts. `with_around` is the setting `text_around`. An error says what failed in
/// fixed words (never any text).
pub fn answer(bag: &SharedBag, ev: &TextsEvent, with_around: bool) -> TextsReply {
    let fail =
        |why: &str| TextsReply { reference: ev.reference.clone(), user: 0, agent: 0, doc: 0, fresh: 0, error: Some(why.to_string()) };
    let Ok(mut bag) = bag.lock() else { return fail("the bag is not available") };
    let (texts, _unreadable) = match bag.texts() {
        Ok(t) => t,
        Err(e) => return fail(&e.to_string()),
    };
    let Ok((user, doc)) = write_texts(&texts, Path::new(&ev.file), ev.until, with_around) else {
        return fail("the file for the texts cannot be written");
    };
    let fresh = bag.take_fresh().min(user + doc);
    TextsReply { reference: ev.reference.clone(), user, agent: 0, doc, fresh, error: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bag::{Bag, Finished};
    use crate::fake::ManualClock;
    use crate::keys::MemoryKeyStore;
    use std::sync::Arc;

    fn ev(file: &Path) -> TextsEvent {
        TextsEvent { reference: "r1".into(), file: file.display().to_string(), since: 0, until: 1_800_000_000_000, fresh_since: 0 }
    }

    #[test]
    fn writes_the_sentences_and_counts_the_fresh_ones() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut bag = Bag::new(dir.path().join("bag"), Box::new(MemoryKeyStore::new()), clock);
        for i in 0..45 {
            let s = format!("This is sentence number {i} of the bag.");
            bag.add(&Finished::new(s.clone(), s)).unwrap();
        }
        let bag = bag.shared();
        let file = dir.path().join("texts.jsonl");
        std::fs::write(&file, b"").unwrap();
        let r = answer(&bag, &ev(&file), true);
        assert_eq!((r.doc, r.fresh, r.user, r.agent), (45, 45, 0, 0));
        assert_eq!(r.reference, "r1");
        assert!(r.error.is_none());
        let text = std::fs::read_to_string(&file).unwrap();
        let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 45);
        assert!(lines.iter().all(|l| l["kind"] == "doc" && l["ts"] == 1_800_000_000_000u64 && l["text"].is_string()));
        let mut texts: Vec<&str> = lines.iter().map(|l| l["text"].as_str().unwrap()).collect();
        texts.sort();
        assert_eq!(texts.len(), 45);
        // The next run: nothing is fresh, everything is still there.
        let r = answer(&bag, &ev(&file), true);
        assert_eq!((r.doc, r.fresh), (45, 0));
        // More typed since.
        {
            let mut b = bag.lock().unwrap();
            let s = "A brand new sentence for the next run.".to_string();
            b.add(&Finished::new(s.clone(), s)).unwrap();
        }
        let r = answer(&bag, &ev(&file), true);
        assert_eq!((r.doc, r.fresh), (46, 1));
    }

    #[test]
    fn a_file_that_cannot_be_written_is_an_error_in_fixed_words() {
        let dir = tempfile::tempdir().unwrap();
        let bag = Bag::new(dir.path().join("bag"), Box::new(MemoryKeyStore::new()), Arc::new(ManualClock::new())).shared();
        let r = answer(&bag, &ev(&dir.path().join("nope/missing.jsonl")), true);
        assert!(r.error.is_some());
        assert_eq!(r.doc, 0);
    }
}
