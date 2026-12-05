//! Harness mode (`GRAYLING_FAKE_LINK=1`): the engine host is replaced by a small brain that knows a few words, so that the whole
//! input method can be run and looked at (tools/e2e/ibus.sh, the tests) with no models and no host.

use grayling_app::fake::{FakeLink, answer};
use grayling_app::link::{CorrectAsk, CorrectEdit, CorrectMode, CorrectReply, Correction, NoAnswer, NoCorrection, Reply};
use grayling_typing::types::{Answer, Fix, Request};

/// What the brain knows:
///
/// | text before the caret ends with | the answer |
/// |---|---|
/// | `ques` | `tions`, then ` about` |
/// | `tomor` | `row`, then ` at` |
/// | `definately ` | the fix `definitely` (the word is typed wrong: 10 letters and the space) |
/// | `teh ` | the fix `the` |
/// | `wrold ` | the fix `world` (a typo that no program's own autocorrect knows) |
/// | `thank ` | nothing for the word, the next word `you` |
/// | `questions ` | the word `about` (what comes after `questions`, once Tab has put it in with the space after it) |
/// | `questions` | nothing for the word, the next word ` about` (the same, with the setting of the space off) |
///
/// Anything else has no answer.
pub fn brain(r: &Request) -> Reply {
    let t = r.text.as_str();
    let fix = |typed: &str, word: &str| {
        Reply::Answer(Box::new(Answer {
            show: false,
            fix: Some(Fix { back: typed.chars().count() as i64 + 1, typed: typed.into(), word: word.into(), conf: 0.99, open: false }),
            ..answer("", "")
        }))
    };
    if t.ends_with("definately ") {
        fix("definately", "definitely")
    } else if t.ends_with("teh ") {
        fix("teh", "the")
    } else if t.ends_with("wrold ") {
        fix("wrold", "world")
    } else if t.ends_with("thank ") {
        Reply::Answer(Box::new(answer("", "you")))
    } else if t.ends_with("questions ") {
        Reply::Answer(Box::new(answer("about", "")))
    } else if t.ends_with("questions") {
        Reply::Answer(Box::new(answer("", " about")))
    } else if t.ends_with("ques") {
        Reply::Answer(Box::new(answer("tions", " about")))
    } else if t.ends_with("tomor") {
        Reply::Answer(Box::new(answer("row", " at")))
    } else {
        Reply::None(NoAnswer::Dropped)
    }
}

/// Words the correcting brain fixes. (Not `definately` and `teh`: those are left to the words' own check ([`brain`]), so that a sentence with them
/// shows the engine's changes and the words typed wrong as one set, the way the whole-sentence tests need.)
const FIXES: &[(&str, &str)] = &[("recieve", "receive"), ("tommorow", "tomorrow")];
/// Phrases it rewrites when asked to improve (matched as whole words, without case).
const PHRASES: &[(&str, &str)] = &[("very good", "great"), ("a lot of", "many")];

/// The correcting brain: the words of [`FIXES`] fixed, a lone `i` made `I`, the first letter a capital (the host's fake brain does the same,
/// docs/host.md "The fake brain"); `improve` also rewrites the [`PHRASES`]. The edits are in characters of the sentence asked about.
pub fn correct_brain(ask: &CorrectAsk) -> CorrectReply {
    let chars: Vec<char> = ask.text.chars().collect();
    let mut edits: Vec<CorrectEdit> = Vec::new();
    let (mut i, mut first) = (0, true);
    while i < chars.len() {
        if !chars[i].is_alphabetic() {
            i += 1;
            continue;
        }
        let s = i;
        while i < chars.len() && chars[i].is_alphabetic() {
            i += 1;
        }
        let w: String = chars[s..i].iter().collect();
        let mut right = FIXES.iter().find(|(a, _)| *a == w).map(|(_, b)| b.to_string());
        let mut kind = "slip_nonword";
        if right.is_none() && w == "i" {
            right = Some("I".into());
            kind = "case";
        }
        if first && w.chars().next().is_some_and(char::is_lowercase) {
            let base = right.clone().unwrap_or_else(|| w.clone());
            let mut cs = base.chars();
            right = cs.next().map(|c| c.to_uppercase().chain(cs).collect());
            if kind == "slip_nonword" && !FIXES.iter().any(|(a, _)| *a == w) {
                kind = "case";
            }
        }
        first = false;
        if let Some(r) = right.filter(|r| *r != w) {
            edits.push(CorrectEdit { start: s, end: i, replacement: r, kind: kind.into() });
        }
    }
    if ask.mode == CorrectMode::Improve {
        let low: Vec<char> = ask.text.to_lowercase().chars().collect();
        if low.len() == chars.len() {
            for (from, to) in PHRASES {
                let pat: Vec<char> = from.chars().collect();
                let mut at = 0;
                while at + pat.len() <= low.len() {
                    let whole = (at == 0 || !low[at - 1].is_alphabetic()) && low.get(at + pat.len()).is_none_or(|c| !c.is_alphabetic());
                    if low[at..at + pat.len()] == pat[..] && whole && !edits.iter().any(|e| e.start < at + pat.len() && at < e.end) {
                        edits.push(CorrectEdit { start: at, end: at + pat.len(), replacement: (*to).into(), kind: "other".into() });
                        at += pat.len();
                    } else {
                        at += 1;
                    }
                }
            }
            edits.sort_by_key(|e| e.start);
        }
    }
    if edits.is_empty() {
        return CorrectReply::None(NoCorrection::NothingToFix);
    }
    let mut text = String::new();
    let mut at = 0;
    for e in &edits {
        text.extend(&chars[at..e.start]);
        text.push_str(&e.replacement);
        at = e.end;
    }
    text.extend(&chars[at..]);
    CorrectReply::Correction(Box::new(Correction { text, edits, ms: Default::default() }))
}

/// A fake link with that brain.
pub fn link() -> FakeLink {
    let l = FakeLink::new();
    l.set_brain(brain);
    l.set_correct_brain(correct_brain);
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(text: &str) -> Reply {
        brain(&Request { text: text.into(), ..Request::default() })
    }

    #[test]
    fn the_brain_knows_its_few_words() {
        let Reply::Answer(a) = ask("Hello ques") else { panic!() };
        assert_eq!((a.word.as_str(), a.next.as_str(), a.show), ("tions", " about", true));
        let Reply::Answer(a) = ask("see you tomor") else { panic!() };
        assert_eq!(a.word, "row");
        let Reply::Answer(a) = ask("I definately ") else { panic!() };
        let f = a.fix.unwrap();
        assert_eq!((f.typed.as_str(), f.word.as_str(), f.back), ("definately", "definitely", 11));
        let Reply::Answer(a) = ask("a wrold ") else { panic!() };
        assert_eq!(a.fix.unwrap().word, "world");
        let Reply::Answer(a) = ask("Please thank ") else { panic!() };
        assert_eq!((a.word.as_str(), a.next.as_str()), ("", "you"));
        let Reply::Answer(a) = ask("Hello questions ") else { panic!() };
        assert_eq!((a.word.as_str(), a.next.as_str()), ("about", ""));
        let Reply::Answer(a) = ask("Hello questions") else { panic!() };
        assert_eq!((a.word.as_str(), a.next.as_str()), ("", " about"));
        assert!(matches!(ask("nothing"), Reply::None(_)));
    }

    fn correct(text: &str, mode: CorrectMode) -> CorrectReply {
        correct_brain(&CorrectAsk { text: text.into(), mode, ..Default::default() })
    }

    #[test]
    fn the_correcting_brain_fixes_a_sentence_and_improves_one_on_request() {
        let CorrectReply::Correction(c) = correct("i will definately recieve teh message.", CorrectMode::Fix) else { panic!() };
        assert_eq!(c.text, "I will definately receive teh message.", "the two words typed wrong are the words' own check's");
        assert_eq!(c.edits.iter().map(|e| (e.start, e.end)).collect::<Vec<_>>(), [(0, 1), (18, 25)]);
        let CorrectReply::Correction(c) = correct("That was a very good day.", CorrectMode::Improve) else { panic!() };
        assert_eq!(c.text, "That was a great day.");
        assert!(matches!(correct("That was a very good day.", CorrectMode::Fix), CorrectReply::None(NoCorrection::NothingToFix)));
        assert!(matches!(correct("Nothing to fix here.", CorrectMode::Fix), CorrectReply::None(NoCorrection::NothingToFix)));
    }
}
