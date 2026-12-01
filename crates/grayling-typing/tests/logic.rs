//! The rules of `logic.ts`, as the TypeScript tests (`suggest-test.ts`) checked them, one test for each part. Each `assert` carries the
//! TypeScript's words for what it checks.
mod common;

use common::*;
use grayling_typing::logic::*;
use grayling_typing::types::*;
use std::collections::HashSet;

// ---- when to ask

#[test]
fn when_to_ask_at_a_word_end() {
    assert!(at_word_end(&f("Hello wor", "")), "at the end of a word");
    assert!(at_word_end(&f("Hello ", "")), "after a space");
    assert!(at_word_end(&f("Hello\n", "")), "after a newline");
    assert!(at_word_end(&f("Γειά σου Κό", "")), "a Greek word");
    assert!(at_word_end(&f("日本語", "")), "a word of another script");
    assert!(at_word_end(&f("don'", "")), "an apostrophe inside a word");
    assert!(!at_word_end(&f("", "")), "no text");
    assert!(!at_word_end(&f("   ", "")), "only spaces");
    assert!(!at_word_end(&f("Hello.", "")), "after punctuation");
    assert!(!at_word_end(&f("Hello", " there")), "more text on the line");
    assert!(!at_word_end(&f("Hel", "lo")), "mid-word");
    assert!(at_word_end(&f("Hello wor", "\nnext line")), "more text only on later lines");
    assert!(!at_word_end(&Field { composing: true, ..f("Hello wor", "") }), "while an input method composes");
    assert!(!at_word_end(&Field { selected: true, ..f("Hello wor", "") }), "a selection");
    assert!(!at_word_end(&f("look at @src/ma", "")), "an @file being picked");
    assert!(!at_word_end(&f("/comp", "")), "a /command being picked");
    assert!(!at_word_end(&f("see https://exam", "")), "an address");
    assert!(at_word_end(&f("either and/or", "")), "a slash inside a word");
    assert!(at_word_end(&f("@src/main.ts and then ", "")), "after a space once the file is done");
    assert!(starts_word(&f("a ", "")) && !starts_word(&f("a", "")), "a new word begins after whitespace");
}

#[test]
fn a_line_ends_with_spaces_and_a_break_but_not_a_lone_return() {
    assert!(at_word_end(&f("Hello wor", "  \t\r\nnext")), "spaces and a CRLF after the caret: the line ends");
    assert!(!at_word_end(&f("Hello wor", "\rnext")), "a lone carriage return is no line break (/^[ \\t]*(\\r?\\n|$)/)");
    assert!(!at_word_end(&f("Hello wor", " \u{a0}")), "a no-break space is more text on the line");
}

#[test]
fn white_space_is_ecmascripts_not_unicodes() {
    // U+FEFF is white space for \s and U+0085 is not.
    assert!(is_space('\u{feff}') && !is_space('\u{85}'));
    assert!(is_space('\u{a0}') && is_space('\u{2028}') && is_space('\u{3000}') && is_space('\t'));
    assert!(!is_space('\u{200b}'), "a zero-width space is none");
    assert!(starts_word(&f("a\u{feff}", "")), "a BOM before the caret begins a word");
    assert!(!starts_word(&f("a\u{85}", "")), "a next-line character does not");
    assert!(!at_word_end(&f("\u{feff}\u{feff}", "")), "only BOMs: no text");
    assert!(!at_word_end(&f("\u{85}", "")), "U+0085 alone is text before the caret that is neither a letter nor white space");
}

#[test]
fn a_word_is_a_letter_number_mark_or_apostrophe_of_any_script() {
    for c in ['a', 'Z', 'é', 'Ω', '日', '٣', '5', '\u{301}', '\'', '’', 'ß', 'Ⅻ', '²'] {
        assert!(is_word(c), "{c:?} is a word character");
    }
    for c in ['.', ',', '-', ' ', '"', '😀', '€', '(', '_'] {
        assert!(!is_word(c), "{c:?} is not");
    }
}

// ---- the switches

#[test]
fn the_switches() {
    let on = on();
    assert!(allowed(&on, Place::Chat), "allowed when on");
    assert!(!allowed(&on, Place::Docs), "a place turned off");
    assert!(!allowed(&Gate { enabled: false, ..on }, Place::Chat), "turned off");
    assert!(!allowed(&Gate { browser: false, ..on }, Place::Chat), "off in this browser");
    assert!(!allowed(&Gate { state: Some(State::SettingUp), ..on }, Place::Chat), "still setting up");
    assert!(!allowed(&Gate { state: Some(State::Waiting), ..on }, Place::Chat), "not set up yet: only the focus (warm) starts it");
    assert!(!allowed(&Gate { state: Some(State::Failed), ..on }, Place::Chat), "failed");
    assert!(!allowed(&Gate { state: None, ..on }, Place::Chat), "status not known yet");
    assert!(allowed(&Gate { state: Some(State::Starting), ..on }, Place::Chat), "loading");
}

// ---- what is sent

#[test]
fn what_is_sent() {
    let long = "x".repeat(2500);
    let ctx = Context { reply: Some(long.clone()), prev: Some("before".into()), session: Some("k1".into()), ..Context::default() };
    let r1 = request_of(Place::Chat, &f(&long, ""), &ctx, "c1");
    assert_eq!(
        (r1.surface, r1.text.len(), r1.reply.as_ref().map(String::len), r1.prev.as_deref(), r1.session.as_deref(), r1.client.as_deref()),
        (Surface::Chat, 2000, Some(2000), Some("before"), Some("k1"), Some("c1")),
        "a message"
    );
    let ctx = Context { doc: Some("the document".into()), reply: Some("no".into()), ..Context::default() };
    let r2 = request_of(Place::Docs, &f("ab", ""), &ctx, "c1");
    assert_eq!((r2.surface, r2.doc.as_deref(), r2.reply, r2.session), (Surface::Doc, Some("the document"), None, None), "a document");
    let ctx = Context { reply: Some("no".into()), doc: Some("no".into()), ..Context::default() };
    let r3 = request_of(Place::Notes, &f("ab", ""), &ctx, "c1");
    assert_eq!((r3.surface, r3.reply, r3.doc), (Surface::Text, None, None), "a note");
    assert_eq!(request_of(Place::Other, &f("ab", ""), &ctx, "c1").surface, Surface::Text, "any other box is text too");
}

#[test]
fn what_is_sent_is_cut_by_characters_not_bytes() {
    let long: String = "é😀".repeat(1500);
    let r = request_of(Place::Notes, &f(&long, ""), &Context::default(), "c");
    assert_eq!(r.text.chars().count(), 2000, "2,000 characters");
    assert!(long.ends_with(&r.text), "the last ones");
    assert_eq!(tail("abc", 5), "abc");
    assert_eq!(tail("abc", 0), "");
    assert_eq!(tail("abc", 3), "abc");
    assert_eq!(tail("abcd", 3), "bcd");
    assert_eq!(head("a😀c", 2), "a😀");
    assert_eq!(head("ab", 5), "ab");
}

#[test]
fn the_request_is_json_as_the_engine_reads_it() {
    let r = mid_request_of(Place::Chat, &f("Hello w", " there"), &Context { reply: Some("r".into()), ..Context::default() }, "c1", true);
    let j = serde_json::to_value(&r).unwrap();
    assert_eq!(j, serde_json::json!({"surface":"chat","text":"Hello w","client":"c1","reply":"r","after":" there","apart":true}));
    let r = fix_request_of(Place::Other, &f("I saw teh.", ""), &Context::default(), "c1");
    assert_eq!(serde_json::to_value(&r).unwrap(), serde_json::json!({"surface":"text","text":"I saw teh.","client":"c1","want":"fix"}));
}

#[test]
fn an_answer_is_read_from_the_engines_json() {
    let a: Answer = serde_json::from_str(
        r#"{"word":"orld","next":" is","conf":0.7,"confNext":0.4,"show":true,"showNext":false,"plan":"mix","lang":"eng_Latn","model":"base","ms":12.5,
            "fix":{"back":3,"typed":"teh","word":"the","conf":0.9,"open":true}}"#,
    )
    .unwrap();
    assert_eq!((a.word.as_str(), a.conf_next, a.show_next, a.plan), ("orld", 0.4, false, Some(Plan::Mix)));
    assert_eq!(a.fix, Some(Fix { back: 3, typed: "teh".into(), word: "the".into(), conf: 0.9, open: true }));
    let a: Answer = serde_json::from_str(r#"{"word":"","next":"","conf":0,"confNext":0,"show":false,"showNext":false}"#).unwrap();
    assert!(a.fix.is_none() && a.plan.is_none());
    let c = serde_json::to_value(Counts { typed_through: 1, mid_shown: 2, ..Counts::default() }).unwrap();
    assert_eq!(c["typedThrough"], 1);
    assert_eq!(c["midShown"], 2);
    assert_eq!(c["fixKept"], 0);
}

// ---- what an answer shows

#[test]
fn what_an_answer_shows() {
    let g = |w: &str, n: &str| Some(Grey::new(w, n));
    assert_eq!(grey_of(Some(&ans().w("ld").n(" is"))), g("ld", " is"), "word and next");
    assert_eq!(grey_of(Some(&ans().w("ld").n(" is").show_next(false))), g("ld", ""), "next not shown");
    assert_eq!(grey_of(Some(&ans().w("ld").n(" is").show(false).show_next(false))), None, "not shown");
    assert_eq!(grey_of(Some(&ans().w("").n(" is"))), g("", " is"), "only the next word");
    assert_eq!(
        after_space(g("", " 100"), "at gain "),
        g("100", ""),
        "after a typed space, no second space: the next word becomes the word"
    );
    assert_eq!(after_space(g(" the", " end"), "to "), g("the", " end"), "after a typed space, the word loses its leading space");
    assert_eq!(after_space(g("ld", " is"), "wor"), g("ld", " is"), "mid-word: unchanged");
    assert_eq!(after_space(g("", " "), "a "), None, "nothing but whitespace: nothing to show");
    assert_eq!(grey_of(Some(&ans().w("").n(""))), None, "nothing");
    assert_eq!(grey_of(None), None, "no content");
    assert!(same_grey(g("or", "ld").as_ref(), g("orl", "d").as_ref()), "the same letters, split elsewhere, read the same");
    assert!(same_grey(None, g("", "").as_ref()), "nothing and an empty grey read the same");
    assert!(!same_grey(g("or", "").as_ref(), None));
}

// ---- typing the grey letters

#[test]
fn typing_the_grey_letters() {
    let g = |w: &str, n: &str| Grey::new(w, n);
    let rest = |w: &str, n: &str| Consumed::Rest(g(w, n));
    assert_eq!(consume(&g("orld", " is"), "o"), rest("rld", " is"), "one letter");
    assert_eq!(consume(&g("orld", " is"), "or"), rest("ld", " is"), "two letters");
    assert_eq!(consume(&g("orld", " is"), "orld"), rest("", " is"), "the whole word leaves the next word, dim");
    assert_eq!(consume(&g("orld", " is"), "orld "), rest("is", ""), "and its space");
    assert_eq!(consume(&g("orld", " is"), "orld i"), rest("s", ""), "and the next word begun is the word being typed");
    assert_eq!(consume(&g("orld", ""), "orld"), Consumed::All, "all typed");
    assert_eq!(consume(&g("orld", " is"), "a"), Consumed::Mismatch, "another letter");
    assert_eq!(consume(&g("orld", " is"), "O"), Consumed::Mismatch, "another case");
    assert_eq!(consume(&g("orld", ""), ""), rest("orld", ""), "nothing typed");
    assert_eq!(consume(&g("é", " ü"), "é "), rest("ü", ""), "by bytes of a character that is two");
    assert_eq!(consume(&g("wörld", ""), "wö"), rest("rld", ""), "in the middle of a word");
}

// ---- what is taken

#[test]
fn what_is_taken() {
    let g = |w: &str, n: &str| Grey::new(w, n);
    assert_eq!(
        take_word(&g("orld", " is")),
        Taken { insert: "orld".into(), grey: Some(g(" is", "")), space: false },
        "Tab takes the word; the next becomes the word"
    );
    assert_eq!(take_word(&g("orld", "")), Taken { insert: "orld".into(), grey: None, space: false }, "Tab, no next");
    assert_eq!(take_word(&g("", " is")), Taken { insert: " is".into(), grey: None, space: false }, "Tab on only the next word");
    assert_eq!(take_all(&g("orld", " is")), "orld is", "the arrow takes both");
}

// ---- what was typed

#[test]
fn what_was_typed_between_two_states() {
    assert_eq!(typed_between(Some(&f("ab", "")), &f("abc", "")), Some("c"), "a letter");
    assert_eq!(typed_between(Some(&f("ab", "")), &f("ab", "")), Some(""), "nothing");
    assert_eq!(typed_between(Some(&f("abc", "")), &f("ab", "")), None, "Backspace");
    assert_eq!(typed_between(Some(&f("ab", "x")), &f("abc", "x")), Some("c"), "typed before text that follows");
    assert_eq!(typed_between(Some(&f("ab", "x")), &f("abc", "y")), None, "the text after changed");
    assert_eq!(typed_between(None, &f("a", "")), None, "no earlier state");
    assert_eq!(typed_between(Some(&fid("ab", "", "p1")), &fid("abc", "", "p2")), None, "another box");
}

// ---- the counts

#[test]
fn what_typing_adds_to_the_counts() {
    assert_eq!(typed_chars(Some("a")), 1, "one letter typed");
    assert_eq!(typed_chars(Some("abcd")), 4, "four characters at once still count");
    assert_eq!(typed_chars(Some("abcde")), 0, "five at once is a paste or dictation");
    assert_eq!(typed_chars(Some("")), 0, "nothing grew");
    assert_eq!(typed_chars(None), 0, "not a growth (Backspace, a caret move)");
    assert_eq!(typed_chars(Some("日本語")), 3, "characters, not code units");
    assert_eq!(typed_chars(Some("😀😀😀😀")), 4, "an emoji is one");
    assert_eq!(char_count("😀a"), 2, "characters of a text");
    assert_eq!(saved_by("orld"), 3, "the characters it inserted minus the key");
    assert_eq!(saved_by("a"), 0, "one character saves nothing");
    assert_eq!(saved_by(""), 0, "never below zero");
}

#[test]
fn what_tab_and_the_arrow_add_to_the_counts() {
    let g = |w: &str, n: &str| Grey::new(w, n);
    let c = |shown, taken, saved| Counts { shown, taken, saved, ..no_counts() };
    assert_eq!(taken_counts(&g("orld", " is"), "orld", false), c(0, 1, 3), "Tab takes one word");
    assert_eq!(
        taken_counts(&g("orld", " is"), "orld is", true),
        c(1, 2, 6),
        "→ takes two: the next was shown too, and one key saved the rest"
    );
    assert_eq!(taken_counts(&g("orld", ""), "orld", true), c(0, 1, 3), "→ with no next word takes one");
    assert_eq!(taken_counts(&g("", " is"), " is", false), c(0, 1, 2), "Tab on only the next word");
}

#[test]
fn the_verdict_on_typing_while_a_suggestion_showed() {
    let shows = Grey::new("orld", " is");
    let t = |through, fresh, wrong| Typed { through, fresh, wrong };
    assert_eq!(judge_typed(&shows, "o"), t(0, false, false), "a letter of it");
    assert_eq!(judge_typed(&shows, "orld"), t(1, true, false), "the whole word: right, and the next word is now the grey word");
    assert_eq!(judge_typed(&shows, "orld "), t(1, true, false), "the word and its space");
    assert_eq!(judge_typed(&shows, "orld is"), t(2, true, false), "both words in one change");
    assert_eq!(judge_typed(&shows, "x"), t(0, false, true), "another letter is wrong");
    assert_eq!(judge_typed(&shows, "orx"), t(0, false, true), "a letter that differs inside it");
    assert_eq!(judge_typed(&Grey::new("orld", ""), "orld"), t(1, false, false), "the last word typed through");
    assert_eq!(judge_typed(&Grey::new("", " is"), " "), t(0, false, false), "only the next word showing: its first character");
    assert_eq!(judge_typed(&Grey::new("", " is"), " is"), t(1, false, false), "only the next word showing: all of it");
}

#[test]
fn backspace_is_a_deletion_before_the_caret_and_nothing_else() {
    assert!(
        backspaced(Some(&f("abc", "")), &f("ab", "")) && backspaced(Some(&f("abc", "x")), &f("a", "x")),
        "Backspace, and Ctrl+Backspace"
    );
    assert!(
        !backspaced(Some(&f("abc", "")), &f("abcd", ""))
            && !backspaced(Some(&f("abc", "x")), &f("ab", "xy"))
            && !backspaced(Some(&f("abc", "")), &f("xy", ""))
            && !backspaced(None, &f("a", "")),
        "not a deletion before the caret"
    );
}

#[test]
fn counts_add_up_and_are_cut_into_pieces() {
    assert_eq!(
        add_counts(&no_counts(), &Counts { shown: 2, saved: 5, ..no_counts() }),
        Counts { shown: 2, saved: 5, ..no_counts() },
        "counts add up"
    );
    assert!(
        !has_counts(&no_counts()) && has_counts(&add_counts(&no_counts(), &Counts { wrong: 1, ..no_counts() })),
        "whether anything was counted"
    );
    assert_eq!(split_counts(&no_counts(), 5000), vec![], "nothing to send");
    let pieces = split_counts(&Counts { typed_chars: 12000, saved: 7, ..no_counts() }, 5000);
    assert_eq!(
        pieces.iter().map(|c| (c.typed_chars, c.saved)).collect::<Vec<_>>(),
        vec![(5000, 7), (5000, 0), (2000, 0)],
        "no count above the cap in one piece"
    );
    assert_eq!(split_counts_default(&Counts { shown: 5001, ..no_counts() }).len(), 2);
}

#[test]
fn the_numbers_shown() {
    let c = Counts { shown: 10, taken: 3, typed_through: 2, wrong: 5, saved: 30, typed_chars: 70, ..no_counts() };
    assert_eq!(summarise(&c), Summary { saved: 30, saved_share: 30, right: 5, judged: 10, right_share: 50, taken: 3 }, "the numbers shown");
    assert_eq!(
        summarise(&no_counts()),
        Summary { saved: 0, saved_share: 0, right: 0, judged: 0, right_share: 0, taken: 0 },
        "no division by nothing"
    );
    let both = Counts {
        taken: 1,
        mid_taken: 2,
        typed_through: 1,
        mid_through: 1,
        wrong: 1,
        mid_wrong: 2,
        saved: 3,
        mid_saved: 4,
        typed_chars: 3,
        ..no_counts()
    };
    assert_eq!(summarise(&both), Summary { saved: 7, saved_share: 70, right: 5, judged: 8, right_share: 63, taken: 3 }, "both are summed");
}

#[test]
fn inside_a_text_counts_have_keys_of_their_own() {
    let c = Counts { shown: 1, taken: 2, typed_through: 1, wrong: 1, saved: 3, typed_chars: 4, fix_shown: 1, ..no_counts() };
    assert_eq!(
        to_mid(&c),
        Counts { typed_chars: 4, fix_shown: 1, mid_shown: 1, mid_taken: 2, mid_through: 1, mid_wrong: 1, mid_saved: 3, ..no_counts() },
        "inside a text the keys are its own, the typing and the fixes are not"
    );
}

// ---- judging guesses, shown or not

#[test]
fn a_guess_is_what_an_answer_holds_shown_or_not() {
    let g = guess_of(&f("Hello w", ""), Some(&ans().w("orld").conf(0.05).show(false).plan(Plan::Mix)));
    assert_eq!(g, Some(Guess { base: f("Hello w", ""), word: "orld".into(), plan: Plan::Mix, conf: 0.05 }), "a hidden word is a guess");
    assert_eq!(
        guess_of(&f("Hello ", ""), Some(&ans().w(" world").conf(0.2).plan(Plan::Llm))).map(|g| g.word),
        Some("world".into()),
        "after a space, without the space"
    );
    assert_eq!(
        [
            guess_of(&f("Hello", ""), Some(&ans().w("").plan(Plan::Mix))),
            guess_of(&f("a", ""), Some(&ans().w("b").conf(0.0).plan(Plan::Mix))),
            guess_of(&f("a", ""), Some(&ans().w("b"))),
            guess_of(&f("a", ""), None)
        ],
        [None, None, None, None],
        "no word, no confidence, no plan, no answer: nothing to judge"
    );
    assert_eq!(guess_of(&f("a ", ""), Some(&ans().w("  ").plan(Plan::Mix))), None, "only white space is no word");
    assert_eq!(guess_of(&f("a", ""), Some(&ans().w("b").conf(f64::NAN).plan(Plan::Mix))), None, "no number is no confidence");
}

#[test]
fn a_guess_is_judged_by_the_word_the_person_finishes() {
    let v = verdict_of;
    assert_eq!([v("orld", ""), v("orld", "or"), v("orld", "orld")], [None, None, None], "still typing the word");
    assert_eq!([v("orld", "orld "), v("orld", "orld."), v("orld", "orld\n")], [Some(true), Some(true), Some(true)], "typed, and ended");
    assert_eq!([v("orld", "orlds"), v("orld", "orld'")], [Some(false), Some(false)], "a longer word is another word");
    assert_eq!(
        [v("orld", "ork"), v("orld", "ork "), v("orld", "or "), v("orld", " ")],
        [None, Some(false), Some(false), Some(false)],
        "another word: wrong once it is finished"
    );
    assert_eq!(
        [v("ld,", "ld,"), v("ld,", "ld, "), v(".g.", ".g.")],
        [None, Some(true), None],
        "punctuation inside the guess is part of it"
    );
    assert_eq!(
        v("𝒜b", "𝒞"),
        None,
        "a letter of another plane that differs is still the word being typed (the TypeScript compared halves of it)"
    );
}

#[test]
fn judged_guesses_are_counted_by_bin() {
    assert_eq!([bin_of(0.0), bin_of(0.024), bin_of(0.025), bin_of(0.5), bin_of(1.0), bin_of(-1.0)], [0, 0, 1, 20, 39, 0], "bins of 0.025");
    assert_eq!(bin_of(f64::NAN), 0);
    let mut j1 = Judged::default();
    assert!(!has_judged(&j1), "nothing judged");
    add_verdict(&mut j1, Plan::Mix, 0.3, true);
    add_verdict(&mut j1, Plan::Mix, 0.3, false);
    let mut j2 = Judged::default();
    add_verdict(&mut j2, Plan::Mix, 0.3, true);
    add_verdict(&mut j2, Plan::Slm, 0.9, false);
    merge_judged(&mut j1, &j2);
    assert!(has_judged(&j1), "something judged");
    let (mix, slm) = (j1.get(Plan::Mix).unwrap(), j1.get(Plan::Slm).unwrap());
    assert_eq!(
        (mix.total[12], mix.right[12], slm.total[36], slm.right[36], j1.get(Plan::Llm), mix.total.len()),
        (3, 2, 1, 0, None, 40),
        "counts per plan and bin"
    );
}

#[test]
fn a_bin_never_holds_more_than_one_request_may_send() {
    let mut j = Judged::default();
    for _ in 0..USAGE_CAP + 10 {
        add_verdict(&mut j, Plan::Llm, 0.5, true);
    }
    assert_eq!(j.get(Plan::Llm).unwrap().total[20], USAGE_CAP);
    let mut into = Judged::default();
    merge_judged(&mut into, &j);
    merge_judged(&mut into, &j);
    assert_eq!(into.get(Plan::Llm).unwrap().total[20], USAGE_CAP, "a merge stops at the cap too");
    assert_eq!(into.get(Plan::Llm).unwrap().right[20], USAGE_CAP);
}

// ---- inside a text: where a suggestion goes

#[test]
fn where_a_suggestion_goes() {
    let mid_on = (true, false);
    let spot = |before: &str, after: &str, o: (bool, bool)| spot_of(&f(before, after), o.0, o.1);
    assert_eq!(
        [spot("Hello wor", "", mid_on), spot("Hello ", "", mid_on), spot("Hello wor", "\nnext line", mid_on)],
        [Some(Slot::End); 3],
        "nothing more on the line: the end, as before"
    );
    assert_eq!(spot("Hello wor", " there", mid_on), Some(Slot::Mid), "text after the caret, after typing there: inside");
    assert_eq!(spot("Hello wor", " there", (false, false)), None, "inside a text, not before anything was typed there");
    assert_eq!(spot("Hello ", "there", (true, false)), None, "a word begins right before the next one: no");
    assert_eq!(spot("Hello ", "there", (true, true)), Some(Slot::Mid), "a new word put in before the next one (seam): yes");
    assert_eq!(spot("Hel", "lo there", (true, false)), None, "in the middle of a word: no");
    assert_eq!(spot("Hel", "lo there", (true, true)), Some(Slot::Mid), "seam lets a letter follow");
    assert_eq!(spot("Hello ", " there", mid_on), Some(Slot::Mid), "after whitespace, before a space: a new word");
    assert_eq!(spot("Hello wor", ", there", mid_on), Some(Slot::Mid), "before punctuation");
    assert_eq!(spot("Hello,", " there", mid_on), None, "after punctuation: no word to suggest");
    assert_eq!(spot_of(&Field { selected: true, ..f("Hello wor", " there") }, true, false), None, "a selection");
    assert_eq!(spot_of(&Field { composing: true, ..f("Hello wor", " there") }, true, false), None, "an input method");
    assert_eq!(spot("   ", " there", mid_on), None, "no text before it");
    assert_eq!(spot("see @src/ma", " there", mid_on), None, "an @file being picked");
    assert_eq!(spot("/comp", " there", mid_on), None, "a /command");
    assert_eq!(spot("see https://exam", " there", mid_on), None, "an address");
    assert_eq!(spot("Hello wor", " there", (true, true)), Some(Slot::Mid), "seam changes nothing before a space");
    assert_eq!(spot("Hello w", "Ωmega", (true, false)), None, "a letter of another script after it counts as a word letter");
    assert_eq!(
        [
            seam_of(&f("Hello ", "there")),
            seam_of(&f("", "there")),
            seam_of(&f("Hello", " there")),
            seam_of(&f("Hello ", ". there")),
            seam_of(&f("Hello", "there"))
        ],
        [true, true, false, false, false],
        "a seam: whitespace or nothing before, a letter after"
    );
}

// ---- the place a caret came to, and what was typed there

#[test]
fn the_place_a_caret_came_to_and_what_was_typed_there() {
    let go = |p: Option<&PlaceState>, prev: Option<&Field>, cur: &Field, grown: bool, tab: bool| place_of(p, prev, cur, grown, tab);
    let mut pl = go(None, None, &f("Hello ", "world"), false, false);
    assert_eq!((pl.seam, pl.typed), (true, false), "a caret comes to a seam: nothing typed yet");
    pl = go(Some(&pl), Some(&f("Hello ", "world")), &f("Hello n", "world"), true, false);
    assert_eq!((pl.seam, pl.typed), (true, true), "typing there keeps the seam");
    pl = go(Some(&pl), Some(&f("Hello n", "world")), &f("Hello ne", "world"), true, false);
    assert_eq!((pl.seam, pl.typed), (true, true), "and more typing keeps it");
    pl = go(Some(&pl), Some(&f("Hello ne", "world")), &f("Hello n", "world"), false, false);
    assert_eq!((pl.seam, pl.typed, pl.before.as_str()), (false, false, "Hello n"), "Backspace starts over (no seam after a letter)");
    pl = go(Some(&pl), Some(&f("Hello n", "world")), &f("Hello n", "wor"), false, false);
    assert_eq!((pl.typed, pl.after.as_str()), (false, "wor"), "the text after changed: a new place");
    pl = go(None, None, &f("ab", " cd"), false, false);
    pl = go(Some(&pl), Some(&f("ab", " cd")), &fid("ab", " cd", "p2"), true, false);
    assert!(!pl.typed, "another box (id): a new place, typing there is a new start");
    pl = go(None, None, &f("ab", " cd"), false, false);
    pl = go(Some(&pl), Some(&f("ab", " cd")), &f("ab", " cd"), false, true);
    assert!(pl.typed, "Tab taking a suggestion is typing there");
    pl = go(Some(&pl), Some(&f("ab", " cd")), &f("xy", " cd"), false, false);
    assert!(!pl.typed, "the text before no longer begins as it did: a new place");
    pl = go(None, None, &f("ab", " cd"), false, false);
    pl = go(Some(&pl), Some(&f("ab", " cd")), &f("ab pasted text", " cd"), false, false);
    assert!(!pl.typed, "a paste is not typing");
}

// ---- what is sent inside a text, and for a fix alone

#[test]
fn what_is_sent_inside_a_text_and_for_a_fix_alone() {
    let ctx = Context { reply: Some("r".into()), session: Some("s".into()), ..Context::default() };
    assert_eq!(
        mid_request_of(Place::Chat, &f("Hello w", " there"), &ctx, "c1", false),
        Request {
            surface: Surface::Chat,
            text: "Hello w".into(),
            client: Some("c1".into()),
            reply: Some("r".into()),
            session: Some("s".into()),
            after: Some(" there".into()),
            ..Request::default()
        },
        "inside a text: the text after the caret goes too"
    );
    let none = Context::default();
    assert_eq!(
        mid_request_of(Place::Notes, &f("Hello ", &"x".repeat(500)), &none, "c1", true).after.map(|a| a.len()),
        Some(300),
        "at most 300 characters of it"
    );
    assert!(
        mid_request_of(Place::Notes, &f("Hello ", "world"), &none, "c1", true).apart,
        "apart when a new word is put in before the next one"
    );
    assert!(!mid_request_of(Place::Notes, &f("Hello w", " world"), &none, "c1", false).apart, "and not otherwise");
    assert_eq!(request_of(Place::Chat, &f("Hello w", ""), &none, "c1").after, None, "at the end of a text: no after");
    assert_eq!(
        fix_request_of(Place::Chat, &f("I saw teh.", ""), &none, "c1"),
        Request {
            surface: Surface::Chat,
            text: "I saw teh.".into(),
            client: Some("c1".into()),
            want: Some(Want::Fix),
            ..Request::default()
        },
        "a fix alone, nothing after"
    );
    let after = |b: &str, a: &str| fix_request_of(Place::Chat, &f(b, a), &none, "c1").after;
    assert_eq!(after("I saw t", "eh cat").as_deref(), Some("eh cat"), "with the rest of the word after the caret");
    assert_eq!(after("I saw teh ", "cat").as_deref(), Some("cat"), "and a word that follows");
    assert_eq!(after("I saw teh", "\nnext"), None, "a new line after: nothing");
    assert_eq!(after("I saw teh", " cat").as_deref(), Some(" cat"), "more text on the line: it goes");
}

// ---- words typed wrong: where a mark stands

fn mk(typed: &str, left: &str) -> Mark {
    Mark { typed: typed.into(), word: "x".into(), conf: 0.9, open: false, left: left.into(), at: 1, id: None }
}

fn mko(typed: &str, left: &str) -> Mark {
    Mark { open: true, ..mk(typed, left) }
}

fn mka(typed: &str, left: &str, at: u64) -> Mark {
    Mark { at, ..mk(typed, left) }
}

fn sp(start: usize, end: usize) -> Spot {
    Spot { start, end }
}

#[test]
fn where_a_mark_stands() {
    assert_eq!(find_mark("I saw teh cat", &mk("teh", "I saw ")), Some(sp(6, 9)), "a mark stands where its word is");
    assert_eq!(find_mark("Yesterday I saw teh cat", &mk("teh", "I saw ")), Some(sp(16, 19)), "moved by typing before it");
    assert_eq!(find_mark("I saw the cat", &mk("teh", "I saw ")), None, "the word changed: gone");
    assert_eq!(find_mark("I see teh cat", &mk("teh", "I saw ")), None, "what was before it changed: gone");
    assert_eq!(find_mark("I saw tehs cat", &mk("teh", "I saw ")), None, "a longer word is another word");
    assert_eq!(find_mark("I saw xteh cat", &mk("teh", "I saw ")), None, "with a letter before it too");
    assert_eq!(find_mark("I saw teh", &mk("teh", "I saw ")), Some(sp(6, 9)), "at the end of the text");
    assert_eq!(find_mark("teh cat", &mk("teh", "")), Some(sp(0, 3)), "at the start, nothing before it");
    assert_eq!(find_mark("teh teh", &mk("teh", "teh ")), Some(sp(4, 7)), "the first place where what stands before it fits");
    assert_eq!(find_mark("teh teh", &mk("teh", "")), Some(sp(0, 3)), "and the first place of all when nothing was before it");
    assert_eq!(find_mark("I saw (teh) cat", &mk("teh", "I saw (")), Some(sp(7, 10)), "punctuation ends a word");
    assert_eq!(find_mark("I saw it's cat", &mk("it's", "I saw ")), Some(sp(6, 10)), "an apostrophe is part of a word");
    assert_eq!(find_mark("I recieve it", &mko("recie", "I ")), Some(sp(2, 9)), "an open mark: the word may have gone on by letters");
    assert_eq!(find_mark("I recieved it", &mko("recie", "I ")), Some(sp(2, 10)), "by three");
    assert_eq!(find_mark("I recievedd it", &mko("recie", "I ")), None, "not by four");
    assert_eq!(find_mark("I recieve it", &mk("recie", "I ")), None, "a closed mark does not grow");
    assert_eq!(find_mark("I recie it", &mko("recie", "I ")), Some(sp(2, 7)), "an open mark as it was found");
    assert_eq!(find_mark("I saw  cat", &mk("", "I saw ")), None, "an empty word is nothing");
}

#[test]
fn a_mark_is_found_in_text_that_is_not_ascii() {
    // Offsets are bytes, always on a character boundary.
    assert_eq!(find_mark("Ça va très bién", &mk("bién", "très ")), Some(sp(13, 18)));
    assert_eq!(find_mark("日本語 teh 日本", &mk("teh", "日本語 ")), Some(sp(10, 13)));
    assert_eq!(find_mark("😀teh", &mk("teh", "")), Some(sp(4, 7)), "an emoji is no letter: the word stands after it");
    assert_eq!(find_mark("aa aa", &mk("aa", "aa ")), Some(sp(3, 5)), "a match is looked for from the next character on");
    assert_eq!(find_mark("é teh", &mk("teh", "é ")), Some(sp(3, 6)));
    assert_eq!(find_mark("eé", &mko("e", "")), Some(sp(0, 3)), "an open mark goes on by a letter of two bytes");
    assert_eq!(left_of("0123456789abcdefghij", 20), "456789abcdefghij", "the 16 characters before");
    let jp = "日本語日本語日本語日本語日本語日本語";
    let all: Vec<char> = jp.chars().collect();
    assert_eq!(left_of(jp, jp.len()), all[all.len() - 16..].iter().collect::<String>(), "the 16 characters before, by characters");
    assert_eq!(left_of("ab", 1), "a");
}

#[test]
fn the_marks_that_stand_with_where() {
    let marks = [mka("teh", "I saw ", 1), mk("gone", "x"), mka("tpyo", "cat ", 2)];
    let placed = place_marks("I saw teh cat tpyo", marks.iter());
    assert_eq!(
        placed.iter().map(|x| (x.mark.typed.as_str(), x.spot.start, x.spot.end)).collect::<Vec<_>>(),
        vec![("teh", 6, 9), ("tpyo", 14, 18)],
        "the marks that stand, with where"
    );
}

#[test]
fn a_spot_moves_with_its_words() {
    let s = sp(6, 9);
    let from = "I saw teh cat";
    assert_eq!(
        [
            move_spot(s, from, from),
            move_spot(s, from, "I saw teh cats"),
            move_spot(s, from, "Yes I saw teh cat"),
            move_spot(s, from, "saw teh cat")
        ],
        [Some(sp(6, 9)), Some(sp(6, 9)), Some(sp(10, 13)), Some(sp(4, 7))],
        "a change elsewhere moves it with its words"
    );
    assert_eq!(
        [move_spot(s, from, "I saw tech cat"), move_spot(s, from, ""), move_spot(sp(0, 3), "teh", "the")],
        [None, None, None],
        "a change in it: nowhere"
    );
    assert_eq!(move_spot(s, "aa aa teh", "aa aa aa teh"), Some(sp(9, 12)), "the same letters on both sides of the change");
}

// ---- the mark the chip shows, and who owns Tab

const T1: &str = "I saw teh cat and tpyo here now ok";

fn marks_t1() -> Vec<Mark> {
    vec![mka("teh", "I saw ", 1), mka("tpyo", "and ", 2)]
}

fn typed_at(marks: &[Mark], text: &str, caret: usize, passed: Option<&HashSet<u64>>) -> Option<String> {
    let placed = place_marks(text, marks.iter());
    current_mark(&placed, text, caret, passed).map(|x| x.mark.typed.clone())
}

#[test]
fn the_mark_the_chip_shows() {
    let m = marks_t1();
    let at = |caret: usize| typed_at(&m, T1, caret, None);
    assert_eq!(at(7).as_deref(), Some("teh"), "the caret in a mark: its chip");
    assert_eq!(at(9).as_deref(), Some("teh"), "at its end too");
    assert_eq!(at(6).as_deref(), Some("teh"), "and at its start");
    assert_eq!(at(23).as_deref(), Some("tpyo"), "right after the newest");
    assert_eq!(at(33).as_deref(), Some("tpyo"), "with up to six words typed after it: still (here \"here now ok\" is three)");
    let one = [mk("teh", "")];
    assert_eq!(typed_at(&one, "teh a b c d e f g", 17, None), None, "seven words after it: no chip");
    assert_eq!(typed_at(&one, "teh a b c d e f", 15, None).as_deref(), Some("teh"), "six words after it: still");
    assert_eq!(typed_at(&one, "teh a\nb", 7, None), None, "a line break between: no chip");
    assert_eq!(at(1), None, "before every mark: none");
    let passed: HashSet<u64> = [2].into();
    assert_eq!(
        typed_at(&m, T1, 33, Some(&passed)).as_deref(),
        Some("teh"),
        "a mark the caret moved away from is passed over: the one before shows"
    );
    let both: HashSet<u64> = [1, 2].into();
    assert_eq!(typed_at(&m, T1, 33, Some(&both)), None, "both passed: none");
    assert_eq!(typed_at(&m, T1, 20, Some(&both)).as_deref(), Some("tpyo"), "but the caret in a passed mark shows it again");
}

#[test]
fn the_newest_mark_wins_where_several_hold_the_caret() {
    let m = [mka("ab", "", 3), mka("ab", "ab ", 7)];
    // "ab ab": the carets at 2 is the end of the first only; both marks cannot hold one caret here, so look at "ab" twice with one at at=9.
    let text = "ab ab";
    assert_eq!(placed_at(&m, text, 5), Some(7));
    assert_eq!(placed_at(&m, text, 2), Some(3));
}

fn placed_at(marks: &[Mark], text: &str, caret: usize) -> Option<u64> {
    let placed = place_marks(text, marks.iter());
    current_mark(&placed, text, caret, None).map(|x| x.mark.at)
}

#[test]
fn who_owns_tab() {
    assert!(fix_owns_tab(T1, sp(6, 9), 7, true), "the caret in the word: its Tab");
    assert!(fix_owns_tab(T1, sp(6, 9), 10, true), "only a space typed since");
    assert!(fix_owns_tab("I saw teh, ok", sp(6, 9), 11, true), "only punctuation and a space typed since");
    assert!(!fix_owns_tab(T1, sp(6, 9), 14, true), "a word typed since, with a grey word showing: the grey word's");
    assert!(fix_owns_tab(T1, sp(6, 9), 14, false), "no grey word showing: the chip's");
    let t = "I saw teh, ok";
    assert_eq!(
        [caret_at_word(t, sp(6, 9), 5), caret_at_word(t, sp(6, 9), 6), caret_at_word(t, sp(6, 9), 11), caret_at_word(t, sp(6, 9), 12)],
        [false, true, true, false],
        "in a word or right after it"
    );
}

#[test]
fn a_mark_the_caret_has_left_behind() {
    assert_eq!(
        [
            left_behind("teh a b c d e f", sp(0, 3), 15),
            left_behind("teh a b c d e f g", sp(0, 3), 17),
            left_behind("teh\n", sp(0, 3), 4),
            left_behind("a teh", sp(2, 5), 1)
        ],
        [false, true, true, false],
        "left behind: more than six words on, or a line"
    );
    assert!(left_behind("teh\r", sp(0, 3), 4), "a carriage return is a line break too");
    assert!(!left_behind("teh\u{2028}", sp(0, 3), 6), "a line separator is not (the TypeScript's /[\\r\\n]/)");
}

#[test]
fn a_word_just_ended() {
    assert_eq!(
        [
            word_ended("teh."),
            word_ended("teh.\""),
            word_ended("teh..."),
            word_ended("teh...."),
            word_ended("teh"),
            word_ended("teh. "),
            word_ended(". ")
        ],
        [true, true, true, false, false, false, false],
        "a word just ended, by up to three characters"
    );
    assert!(word_ended("it'."), "a full stop after an apostrophe that ends a word");
    assert!(
        word_ended("teh'"),
        "an apostrophe is a letter and punctuation: after a letter it ends nothing, but the regex lets it stand as one"
    );
    assert!(word_ended("teh\u{2019}\u{2019}"), "apostrophes are no letters for the run after the word");
    assert!(!word_ended("'"), "a lone apostrophe has no word before it");
    assert!(word_ended("日本語。"), "an ideographic full stop");
    assert!(!word_ended(""), "nothing");
    assert!(word_ended("teh1."), "a number is a word character");
}

#[test]
fn a_word_and_one_space() {
    assert_eq!(
        [space_after_word("teh "), space_after_word("teh  "), space_after_word("teh. "), space_after_word("teh")],
        [true, false, false, false]
    );
    assert!(space_after_word("teh\u{a0}"), "a no-break space is white space");
    assert!(!space_after_word(" "));
}

#[test]
fn as_if_one_character_into_the_word() {
    let into = |b: &str, a: &str| {
        let x = into_word(&f(b, a));
        (x.before, x.after)
    };
    let s = |b: &str, a: &str| (b.to_string(), a.to_string());
    assert_eq!(into("I saw ", "teh cat"), s("I saw t", "eh cat"));
    assert_eq!(into("I saw t", "eh cat"), s("I saw t", "eh cat"));
    assert_eq!(into("I saw teh", " cat"), s("I saw teh", " cat"));
    assert_eq!(into("I saw ", "😀"), s("I saw ", "😀"), "as if one character into the word the caret is before");
    assert_eq!(into("I saw ", "éh cat"), s("I saw é", "h cat"), "a character of two bytes");
}

#[test]
fn the_word_around_the_caret() {
    let t = "I saw teh cat";
    assert_eq!(
        [word_around(t, 7), word_around(t, 9), word_around(t, 6), word_around(t, 5), word_around("I saw  cat", 6), word_around("", 0)],
        [Some(sp(6, 9)), Some(sp(6, 9)), Some(sp(6, 9)), Some(sp(2, 5)), None, None],
        "the word the caret is in, or at an end of"
    );
    assert_eq!(word_around("日本 語", 3), Some(sp(0, 6)), "a word of another script, by bytes");
    assert_eq!(word_around("naïve x", 4), Some(sp(0, 6)), "inside a character's two bytes is not asked for: a boundary");
}

#[test]
fn punctuation_right_after_a_word() {
    let p = punct_after_word;
    assert_eq!(
        [p("I saw teh."), p("I saw teh,"), p("I saw (teh)"), p("I saw teh \""), p("I saw teh"), p("I saw teh "), p("I saw ."), p("")],
        [true, true, true, false, false, false, false, false],
        "punctuation typed right after a word"
    );
    assert!(p("日本語。"));
    assert!(!p("😀"), "an emoji with nothing before it");
    assert!(p("teh😀"), "an emoji after a word is a character that is no letter");
}

#[test]
fn the_letters_that_differ() {
    let d = |t: &str, w: &str| {
        let x = diff_letters(t, w);
        (x.pre, x.mid, x.post)
    };
    let s = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
    assert_eq!(d("teh", "the"), s("t", "he", ""), "the letters that differ");
    assert_eq!(d("recieve", "receive"), s("rec", "ei", "ve"), "two letters swapped");
    assert_eq!(d("wich", "which"), s("w", "h", "ich"), "one letter added");
    assert_eq!(d("i", "I"), s("", "I", ""), "a capital");
    assert_eq!(d("recie", "receive"), s("rec", "eiv", "e"), "an open word: the whole word");
    assert_eq!(d("same", "same"), s("same", "", ""), "nothing differs");
    assert_eq!(d("", "ab"), s("", "ab", ""), "nothing typed");
    assert_eq!(d("café", "cafè"), s("caf", "è", ""), "by characters");
}

#[test]
fn the_chips_one_at_a_time() {
    let fix = |tab| Some(FixView { start: 0, end: 1, typed: "x".into(), word: "y".into(), tab });
    let v = |mid, tab| View { grey: Some(Grey::new("a", "")), mid, marks: vec![], fix: fix(tab) };
    assert_eq!(chips_of(&v(false, false)).fix.map(|f| f.word), Some("y".into()), "beside grey text at the end of a text its chip stays");
    let c = chips_of(&v(true, false));
    assert_eq!((c.fix, c.mid.map(|g| g.word)), (None, Some("a".into())), "a word inside a text with Tab: the one chip");
    let c = chips_of(&v(true, true));
    assert_eq!((c.fix.map(|f| f.word), c.mid), (Some("y".into()), None), "a fix whose Tab it is");
    let c = chips_of(&View { grey: Some(Grey::new("a", "")), mid: true, marks: vec![], fix: None });
    assert_eq!(c.mid.map(|g| g.word), Some("a".into()));
}

#[test]
fn a_fixs_back_counts_utf16_units_and_lands_on_a_character() {
    assert_eq!(back_to_byte("I saw teh", 3), Some(6));
    assert_eq!(back_to_byte("I saw teh", 0), Some(9));
    assert_eq!(back_to_byte("I saw teh", 9), Some(0));
    assert_eq!(back_to_byte("I saw teh", 10), None, "back past the start");
    assert_eq!(back_to_byte("I saw teh", -1), None, "negative");
    assert_eq!(back_to_byte("😀teh", 3), Some(4), "an emoji is two units");
    assert_eq!(back_to_byte("😀teh", 4), None, "inside the emoji");
    assert_eq!(back_to_byte("😀teh", 5), Some(0));
    assert_eq!(back_to_byte("😀teh", 6), None, "past the start");
    assert_eq!(back_to_byte("a😀", 1), None, "inside an emoji");
    assert_eq!(back_to_byte("café", 2), Some(2), "é is one unit and two bytes");
}

// ---- a space after a word that Tab takes (the TypeScript's `the rules as functions` test)

fn ctx<'a>(before: &'a str, after: &'a str, lang: Option<&'a str>, space_after: bool) -> TakeCtx<'a> {
    TakeCtx { before, after, lang, space_after }
}

#[test]
fn the_space_rules_as_functions() {
    let g = |w: &str, n: &str| Grey::new(w, n);
    let c = |b, a| ctx(b, a, None, true);
    assert!(wants_space("lo", &c("Hel", "")), "a first word");
    assert!(!wants_space("lo", &ctx("Hel", "", None, false)), "the setting off");
    assert!(!wants_space("", &c("Hel", "")), "nothing put in");
    assert!(!wants_space("lo", &c("Hel", "'s")), "before an apostrophe");
    assert!(!wants_space("lo", &c("Hel", "’s")), "before a right single quote");
    assert!(!wants_space("lo", &c("Hel", " more")), "before a space");
    assert!(wants_space("lo", &c("Hel", "\nmore")), "before a line break: nothing on the line");
    assert!(wants_space("lo", &c("Hel", "more")), "before a letter");
    assert!(!wants_space("lo", &ctx("Hello wor", "", Some("jpn_Jpan"), true)), "a language without spaces");
    assert!(!wants_space("lo", &ctx("Hello wor", "", Some("THA"), true)), "a language without spaces, in capitals");
    assert!(wants_space("lo", &ctx("Hello wor", "", Some("msa"), true)), "Malay is written with spaces (not Burmese my)");
    assert!(!wants_space("lo", &c("日本語wo", "")), "no space before it and not the first word");
    assert!(!wants_space("(", &c("Hello ", "")), "an opening bracket");
    assert!(wants_space("end.", &c("Hello ", "")), "a period");
    assert!(spaced_lang(None) && !spaced_lang(Some("zho")));
    assert!(takes_back(",", None) && !takes_back(";", Some("fra_Latn")) && takes_back(",", Some("fra_Latn")) && !takes_back(",,", None));
    let q = "Please let me know if you have any ques";
    assert_eq!(
        take(&g("tions", " about"), false, None),
        Taken { insert: "tions".into(), grey: Some(g(" about", "")), space: false },
        "without a box: no space"
    );
    assert_eq!(
        take(&g("tions", " about"), false, Some(&c(q, ""))),
        Taken { insert: "tions ".into(), grey: Some(g("about", "")), space: true },
        "Tab"
    );
    assert_eq!(take(&g("tions", " about"), true, Some(&c(q, ""))), Taken { insert: "tions about ".into(), grey: None, space: true }, "→");
    assert_eq!(
        take(&g("", " about"), false, Some(&c("Hello", ""))),
        Taken { insert: " about ".into(), grey: None, space: true },
        "only the next word"
    );
}
