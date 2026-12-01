//! Harness mode (`GRAYLING_FAKE_LINK=1`): the engine host is replaced by a small brain that knows a few words, so that the whole
//! input method can be run and looked at (tools/e2e/ibus.sh, the tests) with no models and no host.

use grayling_app::fake::{FakeLink, answer};
use grayling_app::link::{NoAnswer, Reply};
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

/// A fake link with that brain.
pub fn link() -> FakeLink {
    let l = FakeLink::new();
    l.set_brain(brain);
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
}
