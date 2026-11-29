//! The controller of `suggester.ts` as `suggest-test.ts` checked it, driven by a fake box and a virtual clock (tests/common). A test that
//! awaited `settle()` there lets the clock go by here (`wait`, `settle`); the answers the TypeScript gave at once are given at once.
mod common;

use common::*;
use grayling_typing::controller::{DEBOUNCE_MS, MAX_FLIGHT_MS};
use grayling_typing::logic::*;
use grayling_typing::types::*;
use grayling_typing::{Effect, Key};

fn g(word: &str, next: &str) -> Option<Grey> {
    Some(Grey::new(word, next))
}

fn sp(start: usize, end: usize) -> Spot {
    Spot { start, end }
}

fn say(t: &Rig, what: &str, want: Counts) {
    assert_eq!(t.tally, want, "{what}");
}

/// A box with the shared answer of the first TypeScript tests: `orld` and ` is`.
fn rig_orld(text: &str, gate: Gate) -> Rig {
    let mut t = Rig::new(text, gate);
    t.auto_const(Some(ans().w("orld").n(" is")));
    t
}

/// The box of `slow()`: its answers come when the test says so.
fn slow(text: &str) -> Rig {
    let mut t = Rig::new(text, on());
    t.sync();
    t
}

// ---- typing asks once after a pause, and the letters of the grey word are used without asking again

#[test]
fn typing_asks_once_after_a_pause_and_the_grey_letters_are_used_up() {
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    assert_eq!(t.sent.len(), 1, "one request");
    assert_eq!(
        t.sent[0],
        Request {
            surface: Surface::Chat,
            text: "Hello w".into(),
            client: Some("tab1".into()),
            reply: Some("the reply".into()),
            session: Some("s1".into()),
            ..Request::default()
        },
        "the request"
    );
    assert_eq!(t.s.grey().cloned(), g("orld", " is"), "shows the answer");
    t.b.type_str("o");
    t.sync();
    assert_eq!(t.s.grey().cloned(), g("rld", " is"), "typing its letter keeps the rest");
    t.b.type_str("rld");
    t.sync();
    t.wait();
    assert_eq!(t.sent.len(), 1, "no new request while its letters are typed");
    assert_eq!(t.s.grey().cloned(), g("", " is"), "the next word stays");
    // a different letter asks again
    t.b.type_str("x");
    t.sync();
    assert_eq!(t.s.grey(), None, "another letter clears it");
    t.wait();
    assert_eq!(t.sent.len(), 2, "and asks again");
    assert_eq!(t.sent[1].text, "Hello worldx", "with the text so far");
}

#[test]
fn fast_typing_sends_only_the_last_text() {
    let mut t = Rig::new("He", on());
    t.auto_const(Some(ans().w("lo").n("")));
    t.sync();
    t.type_str("l");
    t.type_str("l");
    t.wait();
    assert_eq!(t.sent.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["Hell"], "one request for fast typing");

    // Backspace and caret moves clear and ask again
    t.b.back();
    t.sync();
    assert_eq!(t.s.grey(), None, "Backspace clears");
    t.wait();
    assert_eq!(t.sent.last().unwrap().text, "Hel", "and asks for the shorter text");
    t.move_to(1);
    assert_eq!(t.s.grey(), None, "a caret move clears");
    t.wait();
    let n = t.sent.len();
    t.move_to(3);
    t.wait();
    assert_eq!(t.sent.len(), n + 1, "back at a word end it asks");
}

#[test]
fn a_slow_answer_for_text_that_has_changed_is_dropped() {
    let mut t = Rig::new("ab", on());
    t.sync();
    t.wait();
    t.b.type_str("c");
    t.answer(Some(ans().w("zzz")), None);
    assert_eq!(t.s.grey(), None, "a stale answer is not shown");
}

// ---- Tab, the arrow, Esc

#[test]
fn tab_inserts_the_word_and_the_next_word_becomes_the_grey_word() {
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    assert!(tab(&mut t), "Tab is taken");
    assert_eq!(t.b.text, "Hello world", "Tab inserts the word");
    assert_eq!(t.s.grey().cloned(), g(" is", ""), "the next word is now the grey word");
    t.auto_const(Some(ans().w("").n(" is")));
    t.wait();
    assert_eq!(t.s.grey().cloned(), g(" is", ""), "an answer that repeats it changes nothing");
    assert!(tab(&mut t), "Tab again");
    assert_eq!(t.b.text, "Hello world is", "takes the next word");
    t.wait();
}

#[test]
fn keys_are_left_to_the_box_when_nothing_shows() {
    let mut t = Rig::new("Hello w", on());
    t.auto_const(None);
    t.sync();
    t.wait();
    assert!(!tab(&mut t), "Tab with nothing shown is left alone");
    assert!(!esc(&mut t), "Esc with nothing shown is left alone");
    assert!(!right(&mut t), "→ with nothing shown is left alone");
}

#[test]
fn the_arrow_at_the_end_takes_both_words() {
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    assert!(right(&mut t), "→ at the end is taken");
    assert_eq!(t.b.text, "Hello world is", "→ takes both");
}

#[test]
fn esc_hides_until_the_next_word() {
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    assert!(esc(&mut t), "Esc is taken");
    assert_eq!(t.s.grey(), None, "Esc hides");
    t.sent.clear();
    t.type_str("o");
    t.wait();
    assert_eq!((t.s.grey(), t.sent.len()), (None, 0), "more letters of the same word: still hidden, nothing asked");
    t.type_str(" ");
    t.wait();
    assert_eq!(t.sent.len(), 1, "a new word asks again");
    assert!(t.s.grey().is_some(), "and shows");

    // turning the switches off clears what shows
    t.set_gate(Gate { enabled: false, ..on() });
    t.sync();
    t.type_str("a");
    assert_eq!(t.s.grey(), None, "off clears it");
    t.set_gate(on());
    // a box that loses the focus shows nothing
    t.b.focused = false;
    t.sync();
    assert_eq!(t.s.grey(), None, "no caret, nothing shown");
    t.reset();
}

#[test]
fn an_error_or_no_answer_shows_nothing_and_does_not_break() {
    let mut t = Rig::new("Hello w", on());
    t.auto_const(None);
    t.sync();
    t.wait();
    assert_eq!(t.s.grey(), None, "nothing to show");
    t.reset();
}

// ---- the counts: what each outcome adds, and what typing adds

#[test]
fn counts_of_a_suggestion_typed_through() {
    // each letter counts as typed; the whole word is right, and the next word is a new suggestion
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    say(&t, "a suggestion showing is counted once", Counts { shown: 1, ..no_counts() });
    t.type_str("or");
    say(&t, "letters of it: typed, nothing decided", Counts { shown: 1, typed_chars: 2, ..no_counts() });
    t.type_str("ld");
    say(
        &t,
        "its last letter typed: right, and the next word is now the grey word",
        Counts { shown: 2, typed_through: 1, typed_chars: 4, ..no_counts() },
    );
    t.type_str(" is");
    say(&t, "the next word typed through too", Counts { shown: 2, typed_through: 2, typed_chars: 7, ..no_counts() });
    t.auto_const(None);
    t.wait();
    say(&t, "and nothing more", Counts { shown: 2, typed_through: 2, typed_chars: 7, ..no_counts() });
    t.reset();
}

#[test]
fn counts_of_a_suggestion_that_was_wrong() {
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    t.auto_const(None);
    t.type_str("x");
    say(&t, "a letter that differs is wrong", Counts { shown: 1, wrong: 1, typed_chars: 1, ..no_counts() });
    t.type_str("y");
    say(&t, "and only once", Counts { shown: 1, wrong: 1, typed_chars: 2, ..no_counts() });
    t.reset();

    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    t.auto_const(None);
    t.back();
    say(&t, "Backspace is wrong (and is not typing)", Counts { shown: 1, wrong: 1, ..no_counts() });
    t.reset();
}

#[test]
fn counts_of_a_suggestion_hidden_with_no_verdict() {
    // Esc
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    assert!(esc(&mut t), "Esc hides");
    t.type_str("o");
    say(&t, "Esc: neither right nor wrong (the letter is typing)", Counts { shown: 1, typed_chars: 1, ..no_counts() });
    t.reset();
    // a blur
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    t.b.focused = false;
    t.sync();
    t.b.focused = true;
    t.sync();
    say(&t, "a blur: neither", Counts { shown: 1, ..no_counts() });
    t.auto_const(None);
    t.move_to(2);
    t.b.type_str("x");
    say(&t, "a caret move, then typing it does not read as an answer: neither", Counts { shown: 1, ..no_counts() });
    t.reset();
    // a caret move
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    t.auto_const(None);
    t.move_to(3);
    say(&t, "a caret move: neither", Counts { shown: 1, ..no_counts() });
    t.reset();
    // the switch turned off
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    t.set_gate(Gate { enabled: false, ..on() });
    t.b.type_str("o");
    t.sync();
    say(&t, "switched off: neither, and nothing typed is counted", Counts { shown: 1, ..no_counts() });
    t.reset();
}

#[test]
fn counts_of_tab_and_the_arrow() {
    // Tab and →: taken, the keystrokes saved, and what they insert is never counted as typed
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    assert!(tab(&mut t), "Tab");
    t.auto_const(Some(ans().w("").n(" is")));
    t.sync();
    t.wait();
    say(
        &t,
        "Tab: right, 3 keystrokes saved (4 characters, one key), the next word is a new suggestion, nothing typed",
        Counts { shown: 2, taken: 1, saved: 3, ..no_counts() },
    );
    assert!(tab(&mut t), "Tab again");
    t.sync();
    t.auto_const(None);
    t.wait();
    say(&t, "the next word taken: 2 more saved, still nothing typed", Counts { shown: 2, taken: 2, saved: 5, ..no_counts() });
    t.reset();

    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    t.auto_const(None);
    assert!(right(&mut t), "→");
    t.sync();
    t.wait();
    say(
        &t,
        "→ takes the word and the next: two taken, one key pressed, 7 characters inserted",
        Counts { shown: 2, taken: 2, saved: 6, ..no_counts() },
    );
    t.reset();
}

#[test]
fn a_suggestion_replaced_by_another_is_neither() {
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    t.auto_const(Some(ans().w("ill").n("")));
    t.type_str("o");
    t.back();
    t.wait();
    say(&t, "wrong for the Backspace, then a new suggestion", Counts { shown: 2, wrong: 1, typed_chars: 1, ..no_counts() });
    t.reset();
}

#[test]
fn typing_counts_one_to_four_characters_at_a_time() {
    let mut t = Rig::new("Hello ", on());
    t.auto_const(None);
    t.sync();
    t.b.type_str("abcd");
    t.sync();
    say(&t, "four at once", Counts { typed_chars: 4, ..no_counts() });
    t.b.type_str("abcde");
    t.sync();
    say(&t, "five at once is a paste: not counted", Counts { typed_chars: 4, ..no_counts() });
    t.b.type_str("é");
    t.sync();
    say(&t, "and typing goes on counting", Counts { typed_chars: 5, ..no_counts() });
    t.back();
    say(&t, "Backspace is not typing", Counts { typed_chars: 5, ..no_counts() });
    t.reset();
}

#[test]
fn a_paste_over_a_suggestion_is_wrong_not_typed() {
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    t.auto_const(None);
    t.b.type_str("pasted text");
    t.sync();
    say(&t, "a paste of something else: wrong, not typed", Counts { shown: 1, wrong: 1, ..no_counts() });
    t.reset();
}

#[test]
fn an_input_methods_text_is_not_counted() {
    let mut t = Rig::new("Hello ", on());
    t.auto_const(None);
    t.b.composing = true;
    t.sync();
    t.b.type_str("ab");
    t.sync();
    say(&t, "while composing nothing is counted", no_counts());
    t.reset();
}

#[test]
fn a_key_press_while_composing_is_the_input_methods() {
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    t.b.composing = true;
    assert!(!tab(&mut t), "Tab while an input method composes is its own");
    assert_eq!(t.b.text, "Hello w");
}

// ---- keeping what shows while a request is out

#[test]
fn a_burst_of_letters_during_one_slow_request_is_used_up_by_them() {
    let mut t = slow("Hello w");
    t.wait();
    t.type_str("orl");
    t.wait();
    assert_eq!((t.sent.len(), t.most, t.aborted), (1, 1, 0), "typing on does not stop the request, and no second one is sent");
    t.answer(Some(guess("orld")), None);
    assert_eq!(t.s.grey().cloned(), g("d", ""), "the rest of the late answer shows");
    assert_eq!(t.tally, Counts { shown: 1, typed_chars: 3, ..no_counts() }, "counted as shown, the three letters as typed");
    t.wait();
    assert_eq!((t.sent.len(), t.sent[1].text.as_str(), t.most), (2, "Hello worl", 1), "then one request for the box as it is now");
    t.answer(Some(hide("d", 0.05)), None);
    assert_eq!(t.s.grey().cloned(), g("d", ""), "a follow-up with nothing to show leaves the letters being typed");
    t.type_str("d");
    assert_eq!(t.tally.typed_through, 1, "typed through: right");
    t.reset();
}

#[test]
fn a_letter_that_does_not_match_drops_the_answer_and_asks_again() {
    let mut t = slow("Hello w");
    t.wait();
    t.type_str("x");
    t.answer(Some(guess("orld")), None);
    assert_eq!((t.s.grey(), t.tally.shown), (None, 0), "an answer that does not fit is dropped, and not counted");
    t.wait();
    assert_eq!((t.sent.len(), t.sent[1].text.as_str(), t.aborted), (2, "Hello wx", 0), "and one request is sent");
    t.reset();
}

#[test]
fn a_follow_up_with_another_word_replaces_what_shows() {
    let mut t = slow("Hello w");
    t.wait();
    t.type_str("o");
    t.answer(Some(guess("orld")), None);
    t.wait();
    t.answer(Some(guess("ods")), None);
    assert_eq!((t.s.grey().map(|g| g.word.clone()), t.tally.shown), (Some("ods".into()), 2), "a newer answer replaces the old rest");
    t.reset();
}

#[test]
fn typing_the_letters_of_what_shows_while_the_follow_up_is_out_does_not_stop_it() {
    let mut t = slow("Hello w");
    t.wait();
    t.type_str("o");
    t.answer(Some(guess("orld")), None);
    t.wait();
    t.type_str("r");
    assert_eq!((t.s.grey().map(|g| g.word.clone()), t.aborted), (Some("ld".into()), 0), "the rest shows on, the follow-up stays out");
    t.answer(Some(guess("ld")), None);
    assert_eq!(t.s.grey().map(|g| g.word.clone()), Some("ld".into()), "an older answer changes nothing that shows");
    t.wait();
    assert_eq!((t.sent.len(), t.sent[2].text.as_str()), (3, "Hello wor"), "and the box as it is now is asked about");
    t.reset();
}

#[test]
fn backspace_a_caret_move_and_a_blur_make_the_request_stale() {
    let mut t = slow("Hello w");
    t.wait();
    t.b.back();
    t.sync();
    assert_eq!(t.aborted, 1, "Backspace stops it");
    t.answer(Some(guess("orld")), Some(0));
    assert_eq!(t.s.grey(), None, "and its answer is not shown");
    t.wait();
    assert_eq!(t.sent.len(), 2, "one new request");
    t.move_to(2);
    assert_eq!(t.aborted, 2, "a caret move stops it");
    t.move_to(6);
    t.wait();
    t.reset();
    assert_eq!(t.aborted, 3, "a blur stops it");
}

#[test]
fn esc_stops_the_request_out() {
    // (The TypeScript set the grey word by hand; here the letter typed after an answer gives a grey word with a follow-up out.)
    let mut t = slow("Hello w");
    t.wait();
    t.type_str("o");
    t.answer(Some(guess("orld")), None);
    t.wait();
    assert!(t.s.in_flight() && t.s.grey().is_some(), "a grey word and a request out");
    assert!(esc(&mut t));
    assert_eq!((t.aborted, t.s.grey()), (1, None), "Esc stops it");
    t.reset();
}

#[test]
fn a_request_that_hangs_is_given_up_on_at_a_later_keystroke() {
    let mut t = slow("Hello w");
    t.wait();
    t.clock += MAX_FLIGHT_MS + 1;
    t.type_str("o");
    assert_eq!(t.aborted, 1, "out too long: stopped");
    t.wait();
    assert_eq!(t.sent.last().unwrap().text, "Hello wo", "and asked afresh");
    t.reset();
}

#[test]
fn an_answer_before_the_boxs_own_event_was_handled_does_not_use_the_letter_twice() {
    let mut t = slow("Hello w");
    t.wait();
    t.b.type_str("o");
    t.answer(Some(guess("orld")), None);
    t.sync();
    assert_eq!((t.s.grey().map(|g| g.word.clone()), t.tally.wrong, t.tally.typed_chars), (Some("rld".into()), 0, 1), "read once");
    t.reset();
}

// ---- judging guesses

#[test]
fn a_hidden_guess_is_judged_when_the_word_is_finished() {
    let mut t = slow("Hello w");
    t.wait();
    t.answer(Some(hide("orld", 0.05)), None);
    assert_eq!((t.s.grey(), t.tally.shown), (None, 0), "hidden: nothing shows");
    t.type_str("orld");
    assert_eq!(t.judged, vec![], "not before the word is ended");
    t.type_str(" ");
    assert_eq!(t.judged[0], (Plan::Mix, 0.05, true), "the word typed is the guess");
    t.reset();

    let mut t = slow("Hello w");
    t.wait();
    t.answer(Some(hide("orld", 0.05)), None);
    t.type_str("ould.");
    assert_eq!(t.judged, vec![(Plan::Mix, 0.05, false)], "another word: wrong");
    t.reset();
}

#[test]
fn guesses_for_each_place_in_the_word_are_judged_together() {
    let mut t = slow("Hello w");
    t.wait();
    t.type_str("o");
    t.answer(Some(hide("orld", 0.1)), None);
    t.wait();
    t.answer(Some(hide("rld", 0.2)), None);
    t.type_str("rld ");
    assert_eq!(t.judged, vec![(Plan::Mix, 0.1, true), (Plan::Mix, 0.2, true)], "the late guess and the next one");
    t.reset();
}

#[test]
fn an_answer_that_arrives_once_the_word_is_finished_is_judged_at_once() {
    let mut t = slow("Hello w");
    t.wait();
    t.type_str("as ");
    t.answer(Some(hide("orld", 0.05)), None);
    assert_eq!(t.judged, vec![(Plan::Mix, 0.05, false)], "judged as it arrives");
    t.reset();
}

#[test]
fn a_deletion_a_caret_move_a_blur_or_a_paste_gives_no_verdict() {
    type Spoil = fn(&mut Rig);
    let cases: [(&str, Spoil); 4] = [
        ("a deletion", |x| {
            x.type_str("ox");
            x.b.back();
            x.sync();
            x.type_str("rld ");
        }),
        ("a caret move", |x| {
            x.b.move_to(2);
            x.sync();
            x.b.move_to(7);
            x.sync();
            x.type_str("orld ");
        }),
        ("a blur", |x| {
            x.reset();
            x.sync();
            x.type_str("orld ");
        }),
        ("a paste", |x| {
            x.b.type_str("orld and more ");
            x.sync();
        }),
    ];
    for (what, spoil) in cases {
        let mut t = slow("Hello w");
        t.wait();
        t.answer(Some(hide("orld", 0.05)), None);
        spoil(&mut t);
        assert_eq!(t.judged, vec![], "{what}: no verdict");
        t.reset();
    }
}

#[test]
fn a_shown_guess_typed_through_and_ended_is_right_once() {
    let mut t = slow("Hello w");
    t.wait();
    t.answer(Some(guess("orld")), None);
    t.type_str("orld");
    assert_eq!(t.judged, vec![], "typed through: not yet, the word may go on");
    t.type_str(" ");
    assert_eq!(t.judged, vec![(Plan::Mix, 0.5, true)], "typed through and ended: right");
    t.type_str("it ");
    assert_eq!(t.judged.len(), 1, "and only once");
    t.reset();
}

#[test]
fn a_shown_guess_typed_through_and_made_longer_is_wrong() {
    let mut t = slow("Hello w");
    t.wait();
    t.answer(Some(guess("orld")), None);
    t.type_str("orldly ");
    assert_eq!(t.judged, vec![(Plan::Mix, 0.5, false)], "typed through, then a longer word: wrong");
    t.reset();
}

#[test]
fn a_guess_taken_with_tab_is_right_once() {
    let mut t = slow("Hello w");
    t.wait();
    t.answer(Some(guess("orld")), None);
    tab(&mut t);
    t.type_str(" ");
    assert_eq!(t.judged, vec![(Plan::Mix, 0.5, true)], "Tab: right, once");
    t.reset();
}

#[test]
fn a_shown_guess_with_another_letter_typed_is_wrong_once() {
    let mut t = slow("Hello w");
    t.wait();
    t.answer(Some(guess("orld")), None);
    t.type_str("a ");
    assert_eq!(t.judged, vec![(Plan::Mix, 0.5, false)], "another letter: wrong, once");
    t.reset();
}

#[test]
fn backspace_or_a_caret_move_on_a_shown_guess_gives_no_verdict() {
    let mut t = slow("Hello w");
    t.wait();
    t.answer(Some(guess("orld")), None);
    t.b.back();
    t.sync();
    assert_eq!(t.judged, vec![], "Backspace on a shown one: no verdict, as for a hidden one");
    t.reset();

    let mut t = slow("Hello w");
    t.wait();
    t.answer(Some(guess("orld")), None);
    t.move_to(2);
    assert_eq!(t.judged, vec![], "a caret move on a shown one: no verdict");
    t.reset();
}

#[test]
fn a_guess_hidden_with_esc_is_still_judged_by_the_word() {
    let mut t = slow("Hello w");
    t.wait();
    t.answer(Some(guess("orld")), None);
    esc(&mut t);
    t.type_str("orld ");
    assert_eq!(t.judged, vec![(Plan::Mix, 0.5, true)], "hidden with Esc, judged by the word");
    t.reset();
}

#[test]
fn the_next_word_taken_up_as_the_grey_word_is_not_judged() {
    let mut t = slow("Hello w");
    t.wait();
    t.answer(Some(guess("orld").n(" is").show_next(true)), None);
    t.type_str("orld is ");
    assert_eq!(t.judged, vec![(Plan::Mix, 0.5, true)], "only the word");
    t.reset();
}

// ---- inside a text

fn mid_gate() -> Gate {
    Gate { mid_text: true, ..on() }
}

#[test]
fn typing_inside_a_text_asks_with_what_follows_the_caret() {
    // a caret moved to a place inside a text asks for nothing; typing there does, with what follows
    let mut t = Rig::new("Hello world today", mid_gate());
    t.auto_const(Some(guess("es").n(" x").show_next(true)));
    t.move_to(5);
    t.wait();
    assert_eq!(t.sent.len(), 0, "a caret move inside a text: nothing asked");
    t.type_str("x");
    t.wait();
    assert_eq!(
        t.sent,
        vec![Request {
            surface: Surface::Chat,
            text: "Hellox".into(),
            client: Some("tab1".into()),
            reply: Some("the reply".into()),
            session: Some("s1".into()),
            after: Some(" world today".into()),
            ..Request::default()
        }],
        "typing there asks, with the text after the caret"
    );
    assert_eq!(
        (t.s.grey().cloned(), t.s.view().mid, t.s.view().grey.clone()),
        (g("es", ""), true, g("es", "")),
        "it shows as a word inside a text, with no next word"
    );
    assert_eq!(t.tally, Counts { mid_shown: 1, typed_chars: 1, ..no_counts() }, "counted as shown inside a text");
    assert_eq!(t.judged, vec![], "never judged");
    t.reset();
}

#[test]
fn inside_a_word_nothing_unless_a_new_word_is_begun_before_one() {
    let mut t = Rig::new("Hello world", mid_gate());
    t.auto_const(Some(guess("es")));
    t.b.move_to(8);
    t.sync();
    t.type_str("a");
    t.wait();
    assert_eq!(t.sent.len(), 0, "typing in the middle of a word: nothing");
    t.reset();

    let mut t = Rig::new("Hello world", mid_gate());
    t.auto_const(Some(guess("ey")));
    t.b.move_to(6);
    t.sync();
    t.type_str("h");
    t.wait();
    assert_eq!(
        t.sent.iter().map(|r| (r.text.as_str(), r.after.as_deref(), r.apart)).collect::<Vec<_>>(),
        vec![("Hello h", Some("world"), true)],
        "a new word put in before another: asks, with apart"
    );
    assert!(t.s.view().mid, "and shows inside the text");
    t.reset();
}

#[test]
fn backspace_and_a_caret_move_start_over() {
    let mut t = Rig::new("Hello x world", mid_gate());
    t.auto_const(None);
    t.b.move_to(7);
    t.sync();
    t.back();
    t.wait();
    assert_eq!(t.sent.len(), 0, "Backspace: nothing typed there");
    t.type_str("y");
    t.wait();
    assert_eq!(t.sent.len(), 1, "typing again asks");
    t.move_to(3);
    t.move_to(7);
    t.type_str("z");
    t.wait();
    assert_eq!(t.sent.len(), 2, "a caret move away and back, then typing: asks");
    t.reset();
}

#[test]
fn suggesting_inside_a_text_switched_off_in_the_settings() {
    let mut t = Rig::new("Hello world", on());
    t.auto_const(Some(guess("es")));
    t.move_to(5);
    t.type_str("x");
    t.wait();
    assert_eq!((t.sent.len(), t.s.grey()), (0, None), "Suggest inside a text off: nothing asked");
    t.reset();
}

#[test]
fn a_word_inside_a_text_typed_through_is_counted_inside() {
    let mut t = Rig::new("I li cats", mid_gate());
    t.auto_const(Some(guess("e").conf(0.6)));
    t.move_to(4);
    t.type_str("k");
    t.wait();
    assert_eq!(t.s.grey().cloned(), g("e", ""), "shows");
    t.type_str("e");
    assert_eq!(
        (t.tally.mid_through, t.tally.typed_through, t.tally.typed_chars, t.judged.len()),
        (1, 0, 2, 0),
        "typed through: counted inside a text, typing counted as ever, no verdict judged"
    );
    t.reset();
}

#[test]
fn tab_takes_a_word_inside_a_text_and_the_arrow_is_the_boxs() {
    let mut t = Rig::new("I li cats", mid_gate());
    t.auto_const(Some(guess("ed")));
    t.move_to(4);
    t.type_str("k");
    t.wait();
    assert!(!right(&mut t), "→ is the box's inside a text");
    assert!(tab(&mut t), "Tab takes it");
    assert_eq!(t.b.text, "I liked cats", "inserted");
    assert_eq!(
        (t.tally.mid_taken, t.tally.mid_saved, t.tally.taken, t.tally.typed_chars),
        (1, 1, 0, 1),
        "counted inside a text; what Tab inserted is not typing"
    );
    t.wait();
    assert_eq!(t.sent.len(), 2, "and the word at the caret is asked again, as typing there");
    t.reset();
}

#[test]
fn esc_hides_a_word_inside_a_text_until_the_next_word() {
    let mut t = Rig::new("I li cats", mid_gate());
    t.auto_const(Some(guess("ked")));
    t.move_to(4);
    t.type_str("k");
    t.wait();
    assert!(esc(&mut t), "Esc is taken");
    assert_eq!(t.s.grey(), None, "hides it");
    t.type_str("e");
    t.wait();
    assert_eq!((t.s.grey(), t.sent.len()), (None, 1), "until the next word");
    t.type_str(" ");
    t.wait();
    assert_eq!(t.sent.len(), 2, "a new word asks again");
    t.reset();
}

#[test]
fn the_end_of_a_text_is_as_it_was_with_suggestions_inside_a_text_on() {
    let mut t = Rig::new("Hello w", mid_gate());
    t.auto_const(Some(guess("orld").n(" is").show_next(true)));
    t.sync();
    t.wait();
    assert_eq!(
        (t.s.view().mid, t.s.grey().cloned(), t.sent[0].after.clone()),
        (false, g("orld", " is"), None),
        "at the end: grey, with a next word, no after"
    );
    assert!(right(&mut t), "→ at the end still takes it");
    assert_eq!(t.tally.taken, 2, "counted as before");
    t.reset();
}

// ---- words typed wrong

fn fix_rig(text: &str, back: i64, typed: &str, word: &str) -> Rig {
    let mut t = Rig::new(text, all());
    let a = fix_ans(back, typed, word);
    t.auto_const(Some(a));
    t
}

#[test]
fn an_answer_with_a_fix_makes_a_mark_shown_with_its_chip() {
    let mut t = fix_rig("I saw teh", 3, "teh", "the");
    t.sync();
    t.wait();
    assert_eq!(t.s.view().marks, vec![sp(6, 9)], "the word is marked");
    assert_eq!(
        t.s.view().fix,
        Some(FixView { start: 6, end: 9, typed: "teh".into(), word: "the".into(), tab: true }),
        "with its chip: Tab is its"
    );
    assert_eq!(
        (t.tally.fix_shown, t.s.marks()[0].left.as_str(), t.s.marks()[0].open),
        (1, "I saw ", false),
        "counted once, with what stood before it"
    );
    t.reset();
    assert_eq!(
        (t.s.view().marks.len(), t.s.view().fix.clone(), t.s.marks().len()),
        (0, None, 1),
        "a blur hides the chip and the marks, and keeps them"
    );
    t.sync();
    assert_eq!(
        (t.s.view().marks.len(), t.s.view().fix.as_ref().map(|f| f.word.clone())),
        (1, Some("the".into())),
        "they show again on the focus"
    );
    t.b.focused = false;
    t.sync();
    t.b.focused = true;
    t.sync();
    assert_eq!(t.tally.fix_shown, 1, "and are not counted again");
    t.reset();
}

#[test]
fn an_answer_about_text_that_has_moved_on_is_not_taken() {
    let mut t = Rig::new("I saw teh", all());
    t.sync();
    t.wait();
    t.type_str("x");
    t.answer(Some(fix_ans(3, "teh", "the")), None);
    assert_eq!((t.s.marks().len(), t.tally.fix_shown), (0, 0), "the word is no longer there as it was: ignored");
    t.reset();

    let mut t = Rig::new("I saw teh", all());
    t.sync();
    t.wait();
    t.answer(Some(fix_ans(5, "teh", "the")), None);
    assert_eq!(t.s.marks().len(), 0, "a place that is not where it says: ignored");
    t.reset();

    let mut t = Rig::new("I saw teh", all());
    t.sync();
    t.wait();
    t.type_str(" ");
    t.answer(Some(fix_ans(3, "teh", "the")), None);
    assert_eq!(t.s.marks().len(), 1, "text typed after it: still taken");
    t.reset();
}

#[test]
fn a_fix_whose_place_lands_inside_a_character_is_ignored() {
    // `back` counts UTF-16 units: 3 before the caret of "I saw 😀eh" lands inside the emoji.
    let mut t = Rig::new("I saw 😀eh", all());
    t.sync();
    t.wait();
    t.answer(Some(fix_ans(3, "😀eh", "the")), None);
    assert_eq!(t.s.marks().len(), 0, "inside a character: refused");
    t.reset();
    let mut t = Rig::new("I saw 😀eh", all());
    t.sync();
    t.wait();
    t.answer(Some(fix_ans(4, "😀eh", "the")), None);
    assert_eq!(t.s.marks().len(), 1, "an emoji is two units: 4 reach back to its start");
    assert_eq!(t.s.view().marks, vec![sp(6, 12)]);
    t.reset();
}

#[test]
fn a_word_before_the_one_being_typed_is_marked_once() {
    // someone who types fast: the answer tells of the word before the one being typed, each time
    let mut t = Rig::new("I saw teh c", all());
    t.auto_fn(|r| Some(fix_ans(r.text.len() as i64 - 6, "teh", "the")));
    t.sync();
    t.wait();
    assert_eq!(
        (t.s.view().marks.clone(), t.s.view().fix.as_ref().map(|f| (f.word.clone(), f.tab))),
        (vec![sp(6, 9)], Some(("the".into(), true))),
        "the word before is marked, its chip shows (nothing grey: Tab is its)"
    );
    let first = t.s.marks()[0].clone();
    t.type_str("at");
    t.wait();
    assert!(t.s.marks().len() == 1 && t.s.marks()[0] == first, "told again: the same mark, as it was");
    assert_eq!(t.tally.fix_shown, 1, "and counted once");
    t.reset();
}

#[test]
fn an_open_mark_goes_when_the_answer_says_nothing_about_its_word() {
    let mut t = Rig::new("I saw teh beatif", all());
    t.auto_const(Some(fix_ans_open(6, "beatif", "beautiful")));
    t.sync();
    t.wait();
    assert_eq!((t.s.marks().len(), t.s.marks()[0].open), (1, true), "an open mark");
    t.auto_fn(|r| Some(fix_ans(r.text.len() as i64 - 6, "teh", "the")));
    t.type_str("y");
    t.wait();
    assert_eq!(
        t.s.marks().iter().map(|m| m.typed.as_str()).collect::<Vec<_>>(),
        ["teh"],
        "the open mark is gone, the word before is marked"
    );
    t.reset();
}

#[test]
fn tab_puts_the_fix_in_once_and_keeps_the_caret() {
    let mut t = fix_rig("I saw teh cat", 3, "teh", "the");
    t.b.move_to(7);
    t.sync();
    t.b.move_to(9);
    t.sync();
    t.settle(80);
    assert_eq!(t.wants(), ["fix"], "a caret that came to a word and rested asks for it once");
    assert!(t.s.view().fix.is_some(), "its chip shows");
    t.auto_const(None);
    assert!(tab(&mut t), "Tab is taken");
    assert_eq!((t.b.text.as_str(), t.b.caret), ("I saw the cat", 9), "the word is put in place and the caret stays at its end");
    assert_eq!(
        (t.tally.fix_taken, t.tally.typed_chars, t.s.marks().len(), t.s.view().fix.clone()),
        (1, 0, 0, None),
        "counted once, never as typing; the mark is gone"
    );
    t.wait();
    t.reset();

    let mut t = fix_rig("I saw teh cat", 2, "teh", "the");
    t.b.move_to(8);
    t.sync();
    t.settle(80);
    assert!(tab(&mut t), "Tab with the caret inside the word");
    assert_eq!((t.b.text.as_str(), t.b.caret), ("I saw the cat", 9), "the caret ends the word");
    t.reset();

    let mut t = fix_rig("I saw teh cat", 7, "teh", "the");
    t.sync();
    t.settle(80);
    assert!(t.s.view().fix.is_some(), "the caret at the end of the line, the mark before: its chip");
    assert!(tab(&mut t), "Tab");
    assert_eq!((t.b.text.as_str(), t.b.caret), ("I saw the cat", 13), "the caret stays after the text that followed");
    t.auto_const(Some(ans().w("x").show(true)));
    t.sync();
    t.wait();
    t.reset();
}

#[test]
fn tab_asks_again_as_after_typing_so_that_grey_text_comes_back() {
    let mut t = Rig::new("I saw teh", all());
    t.auto_fn(|r| Some(if r.text == "I saw teh" { fix_ans(3, "teh", "the") } else { guess(" cat") }));
    t.sync();
    t.wait();
    assert!(tab(&mut t), "Tab");
    t.wait();
    assert_eq!(
        (t.sent.len(), t.s.grey().map(|g| g.word.clone())),
        (2, Some(" cat".into())),
        "asked again after the fix; its grey word shows"
    );
    t.reset();
}

#[test]
fn esc_keeps_the_word_as_typed() {
    let mut t = fix_rig("I saw teh", 3, "teh", "the");
    t.sync();
    t.wait();
    assert!(esc(&mut t), "Esc is taken by the chip");
    assert_eq!(
        (t.kept.clone(), t.tally.fix_kept, t.s.marks().len(), t.s.view().fix.clone(), t.b.text.as_str()),
        (vec!["teh".to_string()], 1, 0, None, "I saw teh"),
        "kept: told, counted, nothing changed"
    );
    t.type_str(" ");
    t.wait();
    assert_eq!((t.s.marks().len(), t.tally.fix_shown), (0, 1), "never marked again in this box");
    t.reset();

    let mut t = fix_rig("I saw teh", 3, "teh", "the");
    t.sync();
    t.wait();
    t.keep();
    assert_eq!((t.kept.clone(), t.tally.fix_kept), (vec!["teh".to_string()], 1), "the chip's × does the same");
    t.reset();

    let mut t = fix_rig("I saw teh", 3, "teh", "the");
    t.sync();
    t.wait();
    t.accept();
    assert_eq!((t.b.text.as_str(), t.tally.fix_taken), ("I saw the", 1), "and a tap on the word does what Tab does");
    t.reset();
}

#[test]
fn no_fix_no_mark_and_the_keys_are_the_boxs() {
    let mut t = Rig::new("I saw the", all());
    t.auto_const(Some(ans().show(false).w("")));
    t.sync();
    t.wait();
    assert_eq!((t.s.marks().len(), t.s.view().fix.clone()), (0, None), "no fix: no mark");
    assert!(!tab(&mut t) && !esc(&mut t), "and the keys are the box's");
    t.reset();
}

#[test]
fn an_open_mark_the_word_goes_on_and_a_later_answer_with_no_fix_takes_it_away() {
    let open_then_none =
        |r: &Request| Some(if r.text == "I saw recie" { fix_ans_open(5, "recie", "receive") } else { ans().show(false).w("") });
    let mut t = Rig::new("I saw recie", all());
    t.auto_fn(open_then_none);
    t.sync();
    t.wait();
    assert_eq!((t.s.marks()[0].open, t.s.view().fix.as_ref().map(|f| f.word.clone())), (true, Some("receive".into())), "an open mark");
    t.no_auto();
    t.type_str("v");
    assert_eq!(t.s.view().fix.as_ref().map(|f| f.typed.clone()), Some("reciev".into()), "the word goes on: the mark stays on it");
    t.auto_const(Some(fix_ans_open(6, "reciev", "receive")));
    t.wait();
    assert!(tab(&mut t), "Tab");
    assert_eq!(t.b.text, "I saw receive", "an open mark is replaced up to the caret");
    t.reset();

    let mut t = Rig::new("I saw recie", all());
    t.auto_fn(open_then_none);
    t.sync();
    t.wait();
    t.type_str("v");
    t.wait();
    assert_eq!((t.s.marks().len(), t.s.view().fix.clone()), (0, None), "a new answer for the place with no fix takes an open mark away");
    t.reset();

    let mut t = Rig::new("I saw teh", all());
    t.auto_fn(|r| Some(if r.text == "I saw teh" { fix_ans(3, "teh", "the") } else { ans().show(false).w("") }));
    t.sync();
    t.wait();
    t.type_str(" ");
    t.wait();
    assert_eq!(t.s.marks().len(), 1, "a closed mark stays");
    t.reset();
}

#[test]
fn marks_survive_typing_elsewhere_the_chip_goes_after_six_words_and_a_caret_move_passes_them() {
    let mut t = Rig::new("I saw teh", all());
    t.auto_fn(|r| if r.text == "I saw teh" { Some(fix_ans(3, "teh", "the")) } else { None });
    t.sync();
    t.wait();
    t.type_str(" one two three four five six");
    assert_eq!(t.s.view().fix.as_ref().map(|f| f.word.clone()), Some("the".into()), "six words typed after it: its chip");
    assert_eq!(t.s.view().fix.as_ref().map(|f| f.tab), Some(true), "and no grey word, so its Tab");
    t.type_str(" seven");
    assert_eq!((t.s.view().fix.clone(), t.s.view().marks.len()), (None, 1), "a seventh: no chip, the mark stays");
    t.move_to(7);
    assert_eq!(t.s.view().fix.as_ref().map(|f| f.word.clone()), Some("the".into()), "the caret in it: its chip again");
    t.move_to(t.b.text.len());
    assert_eq!(t.s.view().fix, None, "the caret passed and far: none");
    t.b.text = format!("Before. {}", t.b.text);
    t.b.caret = 12;
    t.sync();
    assert_eq!(t.s.view().marks, vec![sp(14, 17)], "typing before it moves the mark with its word");
    t.b.text = String::new();
    t.b.caret = 0;
    t.sync();
    assert_eq!((t.s.marks().len(), t.s.view().marks.clone()), (0, vec![]), "a box emptied: the marks are dropped");
    t.reset();
}

#[test]
fn when_the_word_changed_its_mark_is_gone() {
    let mut t = fix_rig("I saw teh cat", 3, "teh", "the");
    t.move_to(9);
    t.settle(80);
    assert_eq!(t.s.marks().len(), 1, "a mark");
    t.b.text = "I saw teh. cat".into();
    t.sync();
    assert_eq!(t.s.marks().len(), 1, "punctuation after it does not change the word");
    t.b.text = "I saw tehh. cat".into();
    t.sync();
    assert_eq!(t.s.marks().len(), 0, "the word changed: gone");
    t.reset();
}

#[test]
fn the_chips_tab_is_the_grey_words_when_the_caret_has_gone_on_and_a_grey_word_shows() {
    let mut t = Rig::new("I saw teh cat an", all());
    t.auto_const(Some(ans().w("d").n("").fix(10, "teh", "the")));
    t.sync();
    t.wait();
    assert_eq!(
        (
            t.s.view().grey.as_ref().map(|g| g.word.clone()),
            t.s.view().fix.as_ref().map(|f| f.word.clone()),
            t.s.view().fix.as_ref().map(|f| f.tab)
        ),
        (Some("d".into()), Some("the".into()), Some(false)),
        "both show, the Tab is the grey word's"
    );
    assert!(tab(&mut t), "Tab");
    assert_eq!(t.b.text, "I saw teh cat and", "it takes the grey word");
    assert_eq!(t.s.marks().len(), 1, "the mark stays");
    t.reset();
}

#[test]
fn an_adapter_that_cannot_replace_counts_nothing_and_drops_the_mark() {
    let mut t = fix_rig("I saw teh", 3, "teh", "the");
    t.sync();
    t.wait();
    t.b.replace_fails = true;
    t.accept();
    assert_eq!(
        (t.b.text.as_str(), t.tally.fix_taken, t.s.marks().len()),
        ("I saw teh", 0, 0),
        "nothing replaced: nothing counted, the mark goes"
    );
    t.reset();
}

#[test]
fn punctuation_asks_for_a_fix_alone_through_the_same_single_flight() {
    let mut t = fix_rig("I saw teh", 4, "teh", "the");
    t.sync();
    t.wait();
    t.sent.clear();
    t.type_str(".");
    t.wait();
    assert_eq!(t.wants(), ["fix"], "a full stop after a word: a fix alone");
    assert_eq!(t.sent[0].text, "I saw teh.", "with the text before the caret");
    assert_eq!(t.s.view().fix.as_ref().map(|f| f.word.clone()), Some("the".into()), "and its answer is a mark");
    t.reset();
}

#[test]
fn a_request_out_makes_the_fix_wait_for_it() {
    let mut t = Rig::new("I saw teh", all());
    t.sync();
    t.wait();
    assert_eq!(t.wants(), ["all"], "the word at the end of a text, as before");
    t.type_str(".");
    t.wait();
    assert_eq!((t.wants(), t.most), (vec!["all"], 1), "a request is out: the fix waits for it");
    t.answer(Some(none()), None);
    t.wait();
    assert_eq!((t.wants(), t.most), (vec!["all", "fix"], 1), "and is asked for when it answers: never two at once");
    t.reset();
}

#[test]
fn punctuation_and_a_word_typed_after_it_ask_for_one_fix_at_most() {
    let mut t = Rig::new("I saw teh", all());
    t.auto_const(None);
    t.sync();
    t.wait();
    t.sent.clear();
    t.type_str(", and");
    t.wait();
    assert!(t.wants().iter().filter(|w| **w == "fix").count() <= 1, "at most one fix for it (the word typed after it asks for the word)");
    t.reset();
}

#[test]
fn a_closing_bracket_asks_and_a_quote_after_a_space_does_not() {
    let mut t = Rig::new("I saw (teh", all());
    t.auto_const(None);
    t.sync();
    t.wait();
    t.sent.clear();
    t.type_str(")");
    t.wait();
    assert_eq!(t.wants(), ["fix"], "a closing bracket too");
    t.type_str(" ");
    t.type_str("\"");
    t.wait();
    assert_eq!(t.wants(), ["fix"], "a quote after a space is not after a word");
    t.reset();
}

#[test]
fn correct_typos_off_asks_and_takes_no_fix() {
    let mut t = Rig::new("I saw teh", Gate { fix_typos: false, ..all() });
    t.auto_const(Some(fix_ans(3, "teh", "the")));
    t.sync();
    t.type_str(".");
    t.settle(80);
    assert_eq!(
        (t.sent.iter().filter(|r| r.want == Some(Want::Fix)).count(), t.s.marks().len()),
        (0, 0),
        "Correct typos off: no fix asked, none taken"
    );
    t.reset();
}

#[test]
fn the_caret_at_rest_asks_once_per_word_and_only_after_a_caret_move() {
    let mut t = Rig::new("I saw teh cat", all());
    t.auto_const(Some(none()));
    t.move_to(7);
    t.settle(20);
    assert_eq!(t.sent.len(), 0, "not before it has rested");
    t.settle(60);
    assert_eq!(t.wants(), ["fix"], "rested in a word: asked");
    assert_eq!((t.sent[0].text.as_str(), t.sent[0].after.as_deref()), ("I saw t", Some("eh cat")), "with the rest of the word");
    t.move_to(11);
    t.settle(80);
    assert_eq!(t.sent.len(), 2, "another word: asked");
    t.move_to(8);
    t.settle(80);
    assert_eq!(t.sent.len(), 2, "a word asked about before, at the same place: not again");
    t.move_to(4);
    t.move_to(12);
    t.settle(80);
    assert_eq!(t.sent.len(), 2, "the caret that did not rest: nothing");
    t.move_to(3);
    t.move_to(13);
    t.settle(80);
    assert_eq!(
        t.wants(),
        ["fix", "fix", "all"],
        "at the end of a text the word is asked for as usual (its answer holds the fix), not once more alone"
    );
    t.reset();
}

#[test]
fn typing_is_not_a_caret_move_so_no_rest_request() {
    let mut t = Rig::new("I saw teh", all());
    t.auto_const(None);
    t.type_str(" x");
    t.settle(80);
    assert_eq!(t.wants().iter().filter(|w| **w == "fix").count(), 0, "typing is not a caret move: no rest request");
    t.reset();

    let mut t = Rig::new("I saw teh cat", all());
    t.auto_const(None);
    t.move_to(7);
    t.b.type_str("h");
    t.sync();
    t.settle(80);
    assert_eq!(t.wants().iter().filter(|w| **w == "fix").count(), 0, "typing after the move cancels the rest");
    t.reset();

    let mut t = Rig::new("I saw teh cat", Gate { fix_typos: false, ..all() });
    t.auto_const(None);
    t.move_to(7);
    t.settle(80);
    assert_eq!(t.sent.len(), 0, "Correct typos off: the caret resting asks nothing");
    t.reset();
}

#[test]
fn a_caret_at_the_beginning_of_a_word_is_asked_about_as_from_inside_it() {
    let mut t = fix_rig("I saw teh cat", 1, "teh", "the");
    t.move_to(6);
    t.settle(80);
    assert_eq!(
        (t.sent[0].text.as_str(), t.sent[0].after.as_deref()),
        ("I saw t", Some("eh cat")),
        "the caret at the beginning of a word: the word it stands before"
    );
    assert_eq!(
        (t.s.view().marks.clone(), t.s.view().fix.as_ref().map(|f| (f.word.clone(), f.tab))),
        (vec![sp(6, 9)], Some(("the".into(), true))),
        "and its answer is the mark there"
    );
    assert!(tab(&mut t), "Tab");
    assert_eq!(t.b.text, "I saw the cat", "puts the word in");
    t.reset();
}

#[test]
fn the_text_the_places_are_in_is_the_boxs_as_last_read() {
    let mut t = Rig::new("A long beginning, and then I saw teh", all());
    let n = fix_ans(3, "teh", "the");
    t.auto_fn(move |r| Some(if r.text.ends_with("teh") { n.clone() } else { none() }));
    t.sync();
    t.wait();
    let told = t.views.len();
    t.type_str(" ");
    assert_eq!(
        (t.views.len(), t.s.text(), t.s.view().marks.clone()),
        (told, "A long beginning, and then I saw teh ", vec![sp(33, 36)]),
        "nothing told, the text read"
    );
    t.reset();
}

#[test]
fn a_selection_hides_the_chip_and_keeps_the_marks_wherever_it_is() {
    let mut t = fix_rig("I saw teh cat", 3, "teh", "the");
    t.move_to(9);
    t.settle(80);
    for (a, z) in [(0, 3), (2, 8), (6, 9), (0, 13)] {
        t.b.selection = Some((a, z));
        t.sync();
        assert_eq!(
            (t.s.view().fix.clone(), t.s.view().marks.clone()),
            (None, vec![sp(6, 9)]),
            "a selection from {a} to {z}: no chip, the mark stays"
        );
    }
    t.b.selection = None;
    t.sync();
    assert_eq!(t.s.view().fix.as_ref().map(|f| f.word.clone()), Some("the".into()), "and the caret back in the word: its chip again");
    t.reset();
}

#[test]
fn a_word_asked_about_without_an_answer_is_asked_about_again() {
    let mut t = Rig::new("I saw teh cat", all());
    t.auto_const(None);
    t.move_to(7);
    t.settle(80);
    t.move_to(1);
    t.move_to(8);
    t.settle(80);
    assert_eq!(t.sent.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["I saw t", "I saw te"], "no answer: asked about again");
    t.reset();

    let mut t = Rig::new("I saw teh cat", all());
    t.move_to(7);
    t.settle(80);
    t.move_to(8);
    t.settle(80);
    assert_eq!((t.sent.len(), t.most), (2, 1), "the request dropped because the caret moved on: asked about again, and never two at once");
    t.reset();
}

#[test]
fn a_fix_that_waits_for_the_request_out_is_asked_once_or_not_at_all() {
    let mut t = Rig::new("I saw teh", all());
    t.sync();
    t.wait();
    t.type_str(".");
    t.wait();
    t.type_str(" ");
    t.wait();
    t.answer(Some(none()), None);
    t.wait();
    assert_eq!(t.wants(), ["all", "all"], "a space typed meanwhile: the word at the caret is asked for, whose answer has the fix");
    t.answer(Some(none()), None);
    t.wait();
    t.type_str("x");
    t.wait();
    t.answer(Some(none()), None);
    t.wait();
    assert_eq!(t.wants(), ["all", "all", "all"], "and no fix alone is left over from it");
    t.reset();

    let mut t = Rig::new("I saw teh", all());
    t.sync();
    t.wait();
    t.type_str(".\"");
    t.wait();
    t.answer(Some(none()), None);
    t.wait();
    assert_eq!(
        (t.wants(), t.sent[1].text.as_str()),
        (vec!["all", "fix"], "I saw teh.\""),
        "more punctuation typed meanwhile: still asked for"
    );
    t.reset();
}

#[test]
fn a_word_typed_inside_a_text_is_checked_once_ended_by_a_space_too() {
    let mut t = Rig::new("I saw . Then", Gate { mid_text: false, ..all() });
    t.auto_const(Some(fix_ans(4, "teh", "the")));
    t.move_to(6);
    t.type_str("teh");
    t.wait();
    assert_eq!(t.sent.len(), 0, "the word at the caret is not asked for");
    t.type_str(" ");
    t.wait();
    assert_eq!(
        (t.wants(), t.sent[0].text.as_str(), t.s.view().fix.as_ref().map(|f| f.word.clone())),
        (vec!["fix"], "I saw teh ", Some("the".into())),
        "a space after it asks for a fix alone"
    );
    t.reset();
}

fn last_word(text: &str) -> &str {
    text.rsplit(|c: char| c.is_whitespace()).next().unwrap_or("")
}

#[test]
fn an_open_mark_that_goes_on_is_one_typo_shown() {
    let mut t = Rig::new("I saw recie", all());
    t.auto_fn(|r| {
        let w = last_word(&r.text);
        Some(if w.is_empty() { fix_ans(8, "recieve", "receive") } else { fix_ans_open(w.len() as i64, w, "receive") })
    });
    t.sync();
    t.wait();
    t.type_str("v");
    t.wait();
    t.type_str("e");
    t.wait();
    t.type_str(" ");
    t.wait();
    assert_eq!(
        (t.tally.fix_shown, t.s.marks().len(), t.s.marks()[0].open, t.s.marks()[0].typed.as_str()),
        (1, 1, false, "recieve"),
        "counted once, as one mark, closed when the word ends"
    );
    t.reset();
}

#[test]
fn an_open_word_kept_is_not_marked_again_however_it_goes_on() {
    let mut t = Rig::new("I run kubern", all());
    t.auto_fn(|r| {
        let w = last_word(&r.text);
        Some(if w.is_empty() { none() } else { fix_ans_open(w.len() as i64, w, "cuberns") })
    });
    t.sync();
    t.wait();
    assert!(esc(&mut t), "Esc");
    t.type_str("e");
    t.wait();
    t.type_str("tes");
    t.wait();
    assert_eq!(
        (t.kept.clone(), t.s.marks().len(), t.tally.fix_shown, t.tally.fix_kept),
        (vec!["kubern".to_string()], 0, 1, 1),
        "an open word kept: not marked again however it goes on"
    );
    t.reset();
}

#[test]
fn an_open_mark_whose_word_just_ended_goes_with_an_answer_that_has_no_fix() {
    let mut t = Rig::new("I saw recie", all());
    t.auto_fn(|r| Some(if r.text.ends_with(char::is_whitespace) { none() } else { fix_ans_open(5, "recie", "receive") }));
    t.sync();
    t.wait();
    t.type_str(" ");
    assert_eq!(t.s.marks().len(), 1, "an open mark, its word just ended");
    t.wait();
    assert_eq!(t.s.marks().len(), 0, "and an answer about the ended word with no fix takes it away");
    t.reset();
}

#[test]
fn marks_the_caret_has_left_stay_left() {
    let ans_fn = |r: &Request| Some(if r.text == "I saw teh" { fix_ans(3, "teh", "the") } else { none() });
    let mut t = Rig::new("I saw teh", all());
    t.auto_fn(ans_fn);
    t.sync();
    t.wait();
    t.type_str(" a b c d e f g");
    let cut = t.b.text.len() - 4;
    t.b.text.truncate(cut);
    t.b.caret -= 4;
    t.sync();
    assert_eq!((t.s.view().fix.clone(), t.s.view().marks.len()), (None, 1), "seven words on and two taken back: no chip again");
    t.reset();

    let mut t = Rig::new("I saw teh", all());
    t.auto_fn(ans_fn);
    t.sync();
    t.wait();
    t.type_str(" one two");
    assert_eq!(t.s.view().fix.as_ref().map(|f| f.word.clone()), Some("the".into()), "its chip");
    t.b.focused = false;
    t.sync();
    t.b.focused = true;
    t.sync();
    assert_eq!(
        t.s.view().fix.as_ref().map(|f| f.word.clone()),
        Some("the".into()),
        "the focus gone and back at the same place: its chip again"
    );
    t.b.focused = false;
    t.sync();
    t.b.focused = true;
    t.move_to(13);
    assert_eq!((t.s.view().fix.clone(), t.s.view().marks.len()), (None, 1), "the focus back at another place: the mark alone");
    t.reset();
}

#[test]
fn one_chip_at_a_time_inside_a_text() {
    let mut t = Rig::new("I saw . Then", all());
    t.auto_fn(|r| {
        Some(if r.text.ends_with("teh ") {
            ans().w("cat").n("").fix(4, "teh", "the")
        } else if r.text.ends_with('c') {
            guess("at")
        } else {
            none()
        })
    });
    t.move_to(6);
    t.type_str("teh ");
    t.wait();
    assert_eq!(
        (t.s.grey().cloned(), t.s.view().fix.as_ref().map(|f| f.tab), t.tally.mid_shown),
        (None, Some(true), 0),
        "right after a word typed wrong: no word inside the text, and none counted"
    );
    t.type_str("c");
    t.wait();
    assert_eq!(
        (t.s.grey().map(|g| g.word.clone()), t.s.view().mid, t.s.view().fix.as_ref().map(|f| f.tab), t.tally.mid_shown),
        (Some("at".into()), true, Some(false), 1),
        "a letter on: the word inside the text has Tab"
    );
    let chips = chips_of(t.s.view());
    assert_eq!((chips.fix, chips.mid.map(|g| g.word)), (None, Some("at".into())), "and the one chip");
    assert!(tab(&mut t), "Tab");
    assert_eq!(t.b.text, "I saw teh cat. Then", "takes it");
    let chips = chips_of(t.s.view());
    assert_eq!(
        (chips.fix.map(|f| f.word), t.s.view().fix.as_ref().map(|f| f.tab)),
        (Some("the".into()), Some(true)),
        "and the chip of the word typed wrong is back"
    );
    assert!(tab(&mut t), "Tab");
    assert_eq!((t.b.text.as_str(), t.b.caret), ("I saw the cat. Then", 13), "puts it right, the caret where it was");
    t.reset();
}

#[test]
fn a_new_word_put_in_before_another_is_still_that_after_a_fix_in_it() {
    let mut t = Rig::new("I saw world", all());
    t.auto_fn(|r| Some(if r.text.ends_with("teh ") { fix_ans(4, "teh", "the") } else { none() }));
    t.move_to(6);
    t.type_str("teh ");
    t.wait();
    assert!(tab(&mut t), "Tab");
    t.type_str("b");
    t.wait();
    let last = t.sent.last().unwrap();
    assert_eq!(
        (t.b.text.as_str(), last.text.as_str(), last.after.as_deref(), last.apart),
        ("I saw the bworld", "I saw the b", Some("world"), true),
        "the word that follows is still another word (apart)"
    );
    t.reset();
}

#[test]
fn a_key_that_comes_before_the_change_it_follows_is_read_is_not_taken_for_a_chip_that_has_gone() {
    let mut t = fix_rig("I saw teh", 3, "teh", "the");
    t.sync();
    t.wait();
    t.b.type_str("x");
    assert!(!tab(&mut t) && !esc(&mut t), "the word is no longer there: the keys are the box's");
    assert_eq!((t.b.text.as_str(), t.tally.fix_taken, t.tally.fix_kept), ("I saw tehx", 0, 0), "and nothing is put in");
    t.reset();
}

#[test]
fn switched_off_while_they_show() {
    let mut t = fix_rig("I saw teh", 3, "teh", "the");
    t.sync();
    t.wait();
    t.set_gate(Gate { fix_typos: false, ..all() });
    t.sync();
    assert_eq!(
        (t.s.marks().len(), t.views.last().unwrap().fix.clone(), t.views.last().unwrap().marks.clone()),
        (0, None, vec![]),
        "Correct typos off, with no other change: marks and chip go at once"
    );
    t.reset();

    let mut t = Rig::new("I li cats", all());
    t.auto_const(Some(guess("ked")));
    t.move_to(4);
    t.type_str("k");
    t.wait();
    assert!(t.s.view().mid, "a word inside a text");
    t.set_gate(Gate { mid_text: false, ..all() });
    t.sync();
    assert_eq!((t.s.grey(), t.views.last().unwrap().mid), (None, false), "Suggest inside a text off: it goes at once");
    t.reset();
}

#[test]
fn the_settings_turned_off_drop_the_marks() {
    let mut t = fix_rig("I saw teh", 3, "teh", "the");
    t.sync();
    t.wait();
    assert_eq!(t.s.marks().len(), 1, "a mark");
    t.set_gate(Gate { fix_typos: false, ..all() });
    t.b.type_str(" ");
    t.sync();
    assert_eq!(
        (t.s.marks().len(), t.s.view().fix.clone(), t.s.view().marks.clone()),
        (0, None, vec![]),
        "Correct typos turned off: every mark goes"
    );
    t.reset();
}

#[test]
fn never_more_than_twenty_marks_the_oldest_go() {
    let mut t = Rig::new("", all());
    let words: Vec<String> = (0..22u8).map(|i| format!("w{}x", (b'a' + i) as char)).collect();
    t.auto_fn(|r| {
        let w = r.text.rsplit(' ').next().unwrap_or("");
        if w.is_empty() { None } else { Some(fix_ans(w.len() as i64, w, &format!("{w}y"))) }
    });
    for w in &words {
        t.type_str(w);
        t.wait();
        t.type_str(" ");
    }
    assert_eq!(
        (t.s.marks().len(), t.s.marks()[0].typed.as_str(), t.s.marks().last().unwrap().typed.as_str()),
        (20, "wcx", "wvx"),
        "twenty marks: the oldest go"
    );
    t.reset();
}

// ---- what is new here: the effects, the timers, and what the app has to do

#[test]
fn the_pause_is_a_wake_up_and_the_request_comes_with_the_tick() {
    let mut s = grayling_typing::Suggester::new(Place::Other, "app");
    s.set_gate(Gate { fix_typos: false, ..all() });
    let fx = s.sync(1000, Some(f("Hello w", "")));
    assert_eq!(
        fx.iter().filter(|e| matches!(e, Effect::WakeAt(_))).collect::<Vec<_>>(),
        vec![&Effect::WakeAt(1000 + DEBOUNCE_MS)],
        "asked to be woken after the pause"
    );
    assert!(!fx.iter().any(|e| matches!(e, Effect::Ask { .. })), "nothing is asked before the pause ends");
    assert!(s.tick(1010, Some(f("Hello w", ""))).is_empty(), "a tick before the time does nothing");
    let fx = s.tick(1030, Some(f("Hello w", "")));
    let Some(Effect::Ask { request_id, request }) = fx.iter().find(|e| matches!(e, Effect::Ask { .. })).cloned() else {
        panic!("no request")
    };
    assert_eq!((request.surface, request.text.as_str()), (Surface::Text, "Hello w"), "the surface of an other box is text");
    assert!(s.in_flight());
    let fx = s.answered(1040, request_id, Some(ans().w("orld").n(" is")), Some(f("Hello w", "")));
    assert!(fx.contains(&Effect::Show(View { grey: g("orld", " is"), mid: false, marks: vec![], fix: None })), "and shows");
    // The wake-up is not said again while it stands.
    assert!(s.sync(1041, Some(f("Hello w", ""))).is_empty(), "the same box: nothing is told");
}

#[test]
fn tab_is_an_insert_and_the_rest_comes_with_applied() {
    let mut s = grayling_typing::Suggester::new(Place::Other, "app");
    s.set_gate(all());
    let fld = f("Hello w", "");
    s.sync(0, Some(fld.clone()));
    let fx = s.tick(30, Some(fld.clone()));
    let Some(Effect::Ask { request_id, .. }) = fx.iter().find(|e| matches!(e, Effect::Ask { .. })).cloned() else { panic!() };
    s.answered(35, request_id, Some(ans().w("orld").n(" is")), Some(fld.clone()));
    let (taken, fx) = s.key(100, Key::Tab, Some(fld.clone()));
    assert!(taken);
    assert_eq!(fx.last(), Some(&Effect::Insert("orld".into())), "the insertion is the last of what Tab says");
    assert!(fx.iter().any(|e| matches!(e, Effect::Count(c) if c.taken == 1 && c.saved == 3)), "counted before it");
    assert!(s.is_busy());
    assert!(s.sync(101, Some(f("Hello w", ""))).is_empty(), "while busy, other events wait for applied");
    assert!(!s.key(101, Key::Tab, Some(f("Hello w", ""))).0, "and keys are not taken");
    let after = f("Hello world", "");
    let fx = s.applied(102, Some(after.clone()));
    assert!(!s.is_busy());
    assert!(fx.contains(&Effect::Show(View { grey: g(" is", ""), mid: false, marks: vec![], fix: None })), "the next word shows now");
    assert!(fx.iter().any(|e| matches!(e, Effect::Count(c) if c.shown == 1)), "as a new suggestion");
    assert!(fx.contains(&Effect::WakeAt(132)), "and the next request waits for its pause");
}

#[test]
fn a_fix_replace_gives_byte_offsets_into_the_text() {
    let mut t = Rig::new("Ça va teh", all());
    t.auto_const(Some(fix_ans(3, "teh", "the")));
    t.sync();
    t.wait();
    assert_eq!(t.s.view().marks, vec![sp(7, 10)], "bytes: Ç is two");
    t.log.clear();
    assert!(tab(&mut t));
    assert!(t.log.contains(&Effect::Replace { start: 7, end: 10, word: "the".into() }), "the replacement says bytes");
    assert_eq!(t.b.text, "Ça va the");
}

#[test]
fn a_cancelled_request_is_cancelled_by_its_id_and_its_answer_is_dropped() {
    let mut t = slow("Hello w");
    t.wait();
    let id = t.ids[0];
    t.b.back();
    t.sync();
    assert!(t.log.contains(&Effect::Cancel { request_id: id }));
    let fx = t.s.answered(t.clock, id, Some(guess("orld")), t.b.read());
    assert!(fx.is_empty(), "an answer to a request that is no longer the one out changes nothing");
    let fx = t.s.answered(t.clock, 999, Some(guess("orld")), t.b.read());
    assert!(fx.is_empty(), "nor an answer to a request never made");
}

#[test]
fn a_box_with_no_caret_shows_nothing_and_reset_is_safe_to_repeat() {
    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    assert!(t.s.grey().is_some());
    t.b.focused = false;
    t.sync();
    assert_eq!(t.s.grey(), None);
    t.reset();
    t.reset();
    assert_eq!(t.s.view(), &View::default());
}

#[test]
fn a_gate_that_is_off_asks_nothing_and_a_gate_changed_acts_at_once() {
    let mut s = grayling_typing::Suggester::new(Place::Chat, "app");
    assert!(
        s.sync(0, Some(f("Hello w", ""))).iter().all(|e| !matches!(e, Effect::WakeAt(_) | Effect::Ask { .. })),
        "nothing is asked until the gate is set"
    );
    let fx = s.gate_changed(10, all(), Some(f("Hello w", "")));
    assert!(fx.contains(&Effect::WakeAt(40)), "the gate changed: the box is read again");
}

#[test]
fn the_keys_that_would_be_taken_are_known_so_that_hotkeys_can_come_and_go() {
    let none_taken = |t: &Rig| [Key::Tab, Key::Escape, Key::Right].map(|k| t.s.takes(k));
    let mut t = rig_orld("Hello w", on());
    assert_eq!(none_taken(&t), [false; 3], "nothing shows: no key is taken");
    t.sync();
    t.wait();
    assert_eq!(none_taken(&t), [true; 3], "a grey word at the end of a text: Tab, Esc and →");
    assert!(esc(&mut t));
    assert_eq!(none_taken(&t), [false; 3], "hidden with Esc: released");

    let mut t = Rig::new("I li cats", mid_gate());
    t.auto_const(Some(guess("ed")));
    t.move_to(4);
    t.type_str("k");
    t.wait();
    assert_eq!(none_taken(&t), [true, true, false], "inside a text → is the box's own");

    let mut t = fix_rig("I saw teh", 3, "teh", "the");
    t.sync();
    t.wait();
    assert_eq!(none_taken(&t), [true, true, false], "a chip whose Tab it is: Tab and Esc");
    t.b.type_str("x");
    t.sync();
    assert_eq!(none_taken(&t), [false; 3], "the word changed: the chip is gone and so are the keys");

    let mut t = rig_orld("Hello w", on());
    t.sync();
    t.wait();
    t.b.composing = true;
    t.sync();
    assert_eq!(none_taken(&t), [false; 3], "an input method is composing");
}
