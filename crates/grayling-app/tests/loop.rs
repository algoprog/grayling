//! The loop with a fake system, a fake link and a manual clock: letters of the grey word, Tab, Esc, →, a chip, a fix, focus moving away
//! while a request is out, claimed programs, password boxes, pause, a hung read, a host that dies and comes back, hotkeys, the bag.
//! Time is a manual clock: nothing here sleeps (but `threaded`).

use grayling_app::fake::{Rig, answer};
use grayling_app::link::{NoAnswer, TextsEvent};
use grayling_app::policy::Why;
use grayling_app::run::{Control, Input, keys_to_arm};
use grayling_app::system::{App, Key};
use grayling_typing::types::{Answer, Fix, State};
use serde_json::json;
use tempfile::TempDir;

fn rig() -> (Rig, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let r = Rig::new(dir.path());
    (r, dir)
}

fn editor() -> App {
    App::bundle("com.apple.TextEdit", "TextEdit")
}

/// Types "Hello w" in a box and lets the request go out.
fn hello(r: &mut Rig) {
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    r.type_then_ask("Hello w", 120);
    r.advance(100);
}

fn fix_answer(typed: &str, word: &str, back: i64) -> Answer {
    Answer { show: false, fix: Some(Fix { back, typed: typed.into(), word: word.into(), conf: 0.99, open: false }), ..answer("", "") }
}

#[test]
fn an_answer_asked_before_a_key_that_was_passed_on_is_dropped() {
    let (mut r, _d) = rig();
    hello(&mut r);
    let (id, ..) = r.link.last_ask().expect("asked");
    // A key was passed on to the program after the request was made (the system's text is still behind it): the answer is for older text.
    r.sys.pass_key_on();
    r.link.answer(id, answer("orld", " and"));
    r.pump();
    assert!(r.sys.shown().is_empty(), "nothing shows for text from before the key");
    assert!(r.sys.armed().is_empty());
    // The text then moves on (the key reaches the box): what is asked about is the text as it is, and its answer shows.
    r.sys.type_char('o');
    r.advance(200);
    let (id2, _, req, _) = r.link.last_ask().expect("asked again");
    assert!(id2 > id && req.text == "Hello wo");
    r.link.answer(id2, answer("rld", " and"));
    r.pump();
    assert_eq!(r.sys.shown().grey.unwrap().word, "rld");
}

#[test]
fn a_partial_text_is_asked_about_as_partial_and_without_fixes_and_a_box_where_fixes_fail_gets_none() {
    let (mut r, _d) = rig();
    r.sys.set_partial(true, true);
    hello(&mut r);
    let (_, _, _, o) = r.link.last_ask().expect("asked");
    assert!(o.partial && !o.fix_typos, "{o:?}");
    let (mut r, _d) = rig();
    r.sys.set_partial(false, false);
    hello(&mut r);
    let (_, _, _, o) = r.link.last_ask().expect("asked");
    assert!(!o.partial && !o.fix_typos, "{o:?}");
    let (mut r, _d) = rig();
    hello(&mut r);
    let (_, _, _, o) = r.link.last_ask().expect("asked");
    assert!(!o.partial && o.fix_typos);
}

#[test]
fn the_grey_word_shows_and_letters_of_it_are_typed_through() {
    let (mut r, _d) = rig();
    hello(&mut r);
    let (id, tab, req, o) = r.link.last_ask().expect("asked");
    assert_eq!(req.text, "Hello w");
    assert_eq!(tab, 1, "the box's id is the tab");
    assert_eq!(o.precision, 0.2);
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
    r.link.answer(id, answer("orld", " and"));
    r.pump();
    let s = r.sys.shown();
    let g = s.grey.clone().expect("grey shows");
    assert_eq!((g.word.as_str(), g.next.as_str(), g.mid), ("orld", " and", false));
    assert!(s.caret.is_some());
    assert_eq!((s.size, s.opacity), (1.0, 0.55));
    assert_eq!(r.sys.armed(), vec![Key::Tab, Key::Right, Key::Escape]);
    // The person types the letters of it: what shows shortens, nothing new is asked, and nothing is armed once it is used up.
    let asks = r.link.asks().len();
    for (c, rest) in [('o', "rld"), ('r', "ld"), ('l', "d")] {
        r.sys.type_char(c);
        r.advance(100);
        assert_eq!(r.sys.shown().grey.unwrap().word, rest);
    }
    assert_eq!(r.link.asks().len(), asks);
    r.sys.type_char('d');
    r.advance(100);
    r.advance(15_000);
    let c = r.link.counts();
    assert_eq!(c.shown, 2, "the next word became the grey one");
    assert_eq!(c.typed_through, 1);
    assert_eq!(c.taken, 0);
    assert_eq!(r.sys.text(), "Hello world");
}

#[test]
fn tab_takes_the_word_and_the_next_one_shows() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", " and");
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), "Hello world ", "a space after the word, as a phone puts one");
    assert_eq!(r.sys.inserted(), vec!["orld ".to_string()]);
    assert!(r.sys.passed().is_empty(), "the key was the suggestion's");
    // The next word is now the grey one, without the space it begins with.
    assert_eq!(r.sys.shown().grey.unwrap().word, "and");
    r.advance(15_000);
    let c = r.link.counts();
    assert_eq!((c.shown, c.taken), (2, 1), "the next word becoming the grey one is a suggestion shown");
    assert!(c.saved >= 3);
}

#[test]
fn punctuation_typed_after_the_added_space_takes_it_back() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", " and");
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), "Hello world ");
    r.type_str(",", 20);
    r.advance(100);
    assert_eq!(r.sys.text(), "Hello world,", "the space went: the word and the comma");
    assert_eq!(r.sys.replaced().len(), 1, "taken back as a typo's fix goes in");
    r.advance(15_000);
    let c = r.link.counts();
    assert_eq!((c.taken, c.saved), (1, 3), "the 'orld' it put in saved 3 keys; the space taken back saved none");
}

#[test]
fn a_space_that_stays_counts_as_a_character_put_in() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    r.press(Key::Tab);
    r.type_str("a", 20);
    r.advance(15_000);
    assert_eq!(r.sys.text(), "Hello world a");
    assert_eq!(r.link.counts().saved, 4, "orld and the space, less the key");
}

#[test]
fn no_space_is_added_when_the_setting_is_off() {
    let (mut r, _d) = rig();
    r.change_settings(json!({ "space_after": false }));
    hello(&mut r);
    r.answer_last("orld", " and");
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), "Hello world");
    assert_eq!(r.sys.shown().grey.unwrap().word, " and");
}

#[test]
fn right_takes_the_word_and_the_next_and_esc_hides() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", " and");
    r.press(Key::Right);
    assert_eq!(r.sys.text(), "Hello world and ");
    r.advance(200);
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    assert_eq!(r.sys.armed(), vec![Key::Tab, Key::Right, Key::Escape]);
    r.press(Key::Escape);
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
    assert_eq!(r.sys.text(), "Hello w");
    // With nothing showing the keys are the program's.
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), "Hello w\t");
}

#[test]
fn a_fix_shows_as_a_chip_and_tab_puts_the_right_word_in() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    r.type_then_ask("I saw teh ", 120);
    r.advance(100);
    let (id, ..) = r.link.last_ask().unwrap();
    r.link.answer(id, fix_answer("teh", "the", 4));
    r.pump();
    let s = r.sys.shown();
    let chip = s.chip.clone().expect("a chip shows");
    assert_eq!((chip.typed.as_str(), chip.word.as_str()), ("teh", "the"));
    assert_eq!(s.marks.len(), 1);
    assert!(chip.tab);
    assert!(r.sys.armed().contains(&Key::Tab));
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), "I saw the ");
    assert_eq!(r.sys.replaced().len(), 1);
    r.advance(15_000);
    assert_eq!(r.link.counts().fix_taken, 1);
    assert_eq!(r.link.counts().fix_shown, 1);
}

#[test]
fn esc_on_a_fix_keeps_the_word_and_tells_the_host() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    r.type_then_ask("I saw teh ", 120);
    r.advance(100);
    let (id, ..) = r.link.last_ask().unwrap();
    r.link.answer(id, fix_answer("teh", "the", 4));
    r.pump();
    assert!(r.sys.shown().chip.is_some());
    r.press(Key::Escape);
    assert_eq!(r.link.kept(), vec!["teh".to_string()]);
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
    assert_eq!(r.sys.text(), "I saw teh ");
}

#[test]
fn focus_moving_away_while_a_request_is_out() {
    let (mut r, _d) = rig();
    hello(&mut r);
    let (id, ..) = r.link.last_ask().unwrap();
    // The focus goes to another box before the answer.
    r.sys.focus(editor(), 2, "Something else");
    r.advance(20);
    assert!(r.link.cancels().contains(&id), "the request is no longer wanted");
    // The late answer is not shown anywhere.
    r.link.answer(id, answer("orld", ""));
    r.pump();
    r.advance(20);
    assert!(r.sys.shown().grey.is_none());
    assert!(r.sys.armed().is_empty());
    // And a blur while out.
    let (mut r, _d) = rig();
    hello(&mut r);
    let (id, ..) = r.link.last_ask().unwrap();
    r.sys.blur();
    r.advance(20);
    assert!(r.link.cancels().contains(&id));
    r.link.answer(id, answer("orld", ""));
    r.pump();
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
}

#[test]
fn the_same_box_in_a_claimed_program_is_left_alone() {
    let (mut r, _d) = rig();
    r.link.set_claims(vec![grayling_protocol::App { bundle: Some("com.hydor.app".into()), exe: Some("Hydor".into()), wm_class: None }]);
    r.pump();
    r.sys.focus(App::bundle("com.hydor.app", "Hydor"), 5, "");
    r.advance(20);
    r.type_str("Hello w", 120);
    r.advance(200);
    assert!(r.link.asks().is_empty(), "nothing is asked in a program that has suggestions of its own");
    assert!(r.sys.shown().is_empty());
    // The same box in an ordinary program is not.
    r.sys.focus(editor(), 5, "Hello w");
    r.advance(200);
    assert!(!r.link.asks().is_empty());
    // A program that becomes claimed while its suggestion shows: hidden at once.
    r.answer_last("orld", "");
    assert!(r.sys.shown().grey.is_some());
    r.link.set_claims(vec![grayling_protocol::App { bundle: Some("com.apple.TextEdit".into()), exe: None, wm_class: None }]);
    r.pump();
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
}

#[test]
fn a_box_with_the_class_grayling_box_is_left_alone() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    r.sys.set_classes(&["editor", "grayling-box"]);
    r.advance(20);
    r.type_str("Hello w", 120);
    r.advance(200);
    assert!(r.link.asks().is_empty());
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
}

#[test]
fn a_password_box_is_left_alone_and_nothing_is_kept_from_it() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    r.sys.set_secure(true);
    r.advance(20);
    r.type_str("hunter two is my secret password", 120);
    r.advance(200);
    assert!(r.link.asks().is_empty());
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
    r.sys.blur();
    r.advance(20);
    assert_eq!(r.bag.lock().unwrap().waiting(), 0);
    // A box that becomes secure while its suggestion shows: hidden at once.
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    assert!(r.sys.shown().grey.is_some());
    r.sys.set_secure(true);
    r.advance(10);
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
}

#[test]
fn pause_hides_at_once_and_ends_by_itself() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    assert!(!r.sys.armed().is_empty());
    let until = r.clock_wall() + 5_000;
    r.change_settings(json!({ "paused_until": until }));
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
    let asks = r.link.asks().len();
    r.sys.type_str("or");
    r.advance(1_000);
    assert_eq!(r.link.asks().len(), asks, "nothing is asked while paused");
    assert!(r.sys.shown().is_empty());
    r.advance(5_000);
    r.sys.type_char('x');
    r.advance(300);
    assert!(r.link.asks().len() > asks, "asks again when the pause is over");
}

#[test]
fn turned_off_in_the_settings() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    r.change_settings(json!({ "enabled": false }));
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
    let reads = r.sys.reads();
    r.sys.type_char('o');
    r.advance(500);
    assert_eq!(r.sys.reads(), reads, "a loop that is off does not read boxes");
}

#[test]
fn a_hung_read_hides_everything_and_costs_nothing_after() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    assert!(r.sys.shown().grey.is_some());
    // The program stops answering: each read takes 700 ms of the clock and says nothing.
    r.sys.hang(700, false);
    r.sys.type_char('o');
    r.advance(20);
    assert!(r.sys.shown().is_empty(), "hidden after the read that hung");
    assert!(r.sys.armed().is_empty());
    let reads = r.sys.reads();
    // Typing on does not make a read for each key: the loop waits (250 ms, then twice that, to 4 s).
    for _ in 0..30 {
        r.sys.type_char('r');
        r.advance(100);
    }
    let made = r.sys.reads() - reads;
    assert!(made <= 6, "{made} reads in 3 s of a hung program");
    // It answers again.
    r.sys.unhang();
    r.advance(5_000);
    r.sys.type_char(' ');
    r.advance(300);
    assert!(r.link.asks().len() >= 2);
    // A read that answers but takes too long is hung as well.
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    r.sys.hang(400, true);
    r.sys.type_char('o');
    r.advance(20);
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
}

#[test]
fn a_look_the_program_does_not_answer_keeps_what_shows_for_a_moment() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    assert!(r.sys.shown().grey.is_some());
    let armed = r.sys.armed();
    // Nothing changes, and the program is busy for a moment: the looks at the caret's place get no answer.
    let reads = r.sys.reads();
    r.sys.busy(200);
    r.advance(150);
    assert!(r.sys.reads() > reads, "the caret was looked at");
    assert!(r.sys.shown().grey.is_some(), "what shows stays");
    assert_eq!(r.sys.armed(), armed);
    // It answers again: as before, and nothing new was asked.
    let asks = r.link.asks().len();
    r.sys.unhang();
    r.advance(500);
    assert!(r.sys.shown().grey.is_some());
    assert_eq!(r.sys.armed(), armed);
    assert_eq!(r.link.asks().len(), asks);
}

#[test]
fn a_program_busy_for_long_is_hidden_and_what_showed_comes_back_by_itself() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    r.sys.busy(200);
    r.advance(3_000);
    assert!(r.sys.shown().is_empty(), "not for long: the box may have changed");
    assert!(r.sys.armed().is_empty());
    // It answers again, and nobody types: the box is read and asked about once more.
    let asks = r.link.asks().len();
    r.sys.unhang();
    r.advance(5_000);
    assert!(r.link.asks().len() > asks, "asked again without a keystroke");
    r.answer_last("orld", "");
    assert!(r.sys.shown().grey.is_some());
    assert!(!r.sys.armed().is_empty());
}

#[test]
fn a_change_the_program_does_not_answer_about_hides_and_is_read_again() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    r.sys.busy(200);
    r.sys.type_char('x');
    r.advance(20);
    assert!(r.sys.shown().is_empty(), "the text changed: what showed is not kept");
    assert!(r.sys.armed().is_empty());
    let asks = r.link.asks().len();
    r.sys.unhang();
    r.advance(2_000);
    assert!(r.link.asks().len() > asks, "read again without another keystroke");
}

#[test]
fn the_wait_after_unanswered_reads_ends_when_the_focus_moves() {
    let (mut r, _d) = rig();
    hello(&mut r);
    // Long enough for the wait between reads to have grown to seconds.
    r.sys.busy(200);
    r.sys.type_char('x');
    r.advance(10_000);
    r.sys.unhang();
    r.sys.focus(editor(), 2, "Something else");
    let reads = r.sys.reads();
    r.advance(20);
    assert!(r.sys.reads() > reads, "the box the focus moved to is read at once");
}

#[test]
fn a_box_that_suddenly_gives_nothing_is_looked_for_again() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    // The read after the last letter fails in a way that says nothing (not even that the program did not answer), and nothing more is typed.
    r.sys.hang(20, false);
    r.sys.type_char('x');
    r.advance(100);
    assert!(r.sys.shown().is_empty());
    let asks = r.link.asks().len();
    r.sys.unhang();
    r.advance(1_000);
    assert!(r.link.asks().len() > asks, "found again without another keystroke");

    // A box that is really gone is looked for a few times only.
    r.sys.hang(0, false);
    r.sys.type_char('y');
    r.advance(100);
    let reads = r.sys.reads();
    r.advance(60_000);
    let made = r.sys.reads() - reads;
    assert!((1..=4).contains(&made), "{made} looks for a box that is gone");
}

#[test]
fn the_host_dies_and_comes_back() {
    let (mut r, _d) = rig();
    hello(&mut r);
    let (id, ..) = r.link.last_ask().unwrap();
    r.link.host(false);
    r.pump();
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
    // The answer of the host that is gone never comes; and nothing is asked while it is.
    r.link.answer(id, answer("orld", ""));
    r.pump();
    let asks = r.link.asks().len();
    r.sys.type_char('o');
    r.advance(500);
    assert_eq!(r.link.asks().len(), asks);
    assert!(r.sys.shown().is_empty());
    // It comes back.
    r.link.host(true);
    r.link.set_state(State::Ready);
    r.advance(100);
    assert!(r.link.asks().len() > asks, "asks again for what is typed");
    assert_eq!(r.link.last_ask().unwrap().2.text, "Hello wo");
    r.answer_last("rld", "");
    assert_eq!(r.sys.shown().grey.unwrap().word, "rld");
    assert!(!r.sys.armed().is_empty());
    // The host says it provides again.
    assert!(r.link.provides().len() >= 2);
}

#[test]
fn nothing_shows_before_the_engine_is_ready() {
    let (mut r, _d) = rig();
    r.link.set_state(State::SettingUp);
    r.pump();
    hello(&mut r);
    assert!(r.link.asks().is_empty());
    assert_eq!(r.link.warms(), 0, "the first set-up is never started by a text box having the focus");
    r.link.set_state(State::Ready);
    r.advance(100);
    r.sys.type_char('o');
    r.advance(300);
    assert!(!r.link.asks().is_empty());
}

#[test]
fn another_client_asked_about_the_same_text() {
    let (mut r, _d) = rig();
    hello(&mut r);
    let (id, ..) = r.link.last_ask().unwrap();
    r.link.answer_none(id, NoAnswer::Elsewhere);
    r.pump();
    let asks = r.link.asks().len();
    r.sys.type_str("or");
    r.advance(500);
    assert_eq!(r.link.asks().len(), asks, "left alone until the focus moves");
    assert!(r.sys.shown().is_empty());
    r.sys.focus(editor(), 2, "Hello w");
    r.advance(300);
    assert!(r.link.asks().len() > asks);
}

#[test]
fn reads_are_at_most_one_every_eight_milliseconds() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "Hello");
    r.advance(20);
    let before = r.sys.reads();
    // A hundred events in 40 ms.
    for _ in 0..100 {
        r.sys.scroll();
        r.pump();
        r.looper.poll();
        r.clock.advance(1);
    }
    r.looper.poll();
    let made = r.sys.reads() - before;
    assert!(made <= 100 / 8 + 2, "{made} reads for 100 events in 100 ms");
    assert!(made >= 1);
}

#[test]
fn the_caret_is_read_again_every_hundred_milliseconds_while_something_shows() {
    let (mut r, _d) = rig();
    hello(&mut r);
    // Nothing shows: no reads by themselves.
    let reads = r.sys.reads();
    r.advance(2_000);
    assert_eq!(r.sys.reads(), reads);
    r.answer_last("orld", "");
    let reads = r.sys.reads();
    r.advance(1_000);
    let made = r.sys.reads() - reads;
    assert!((9..=11).contains(&made), "{made} reads in a second");
    // The window moves: what shows follows.
    let x = r.sys.shown().caret.unwrap().x;
    r.sys.shift_silently(40.0);
    r.advance(150);
    assert!(r.sys.shown().caret.unwrap().x > x);
}

#[test]
fn a_key_that_nothing_takes_goes_to_the_program() {
    let (mut r, _d) = rig();
    hello(&mut r);
    // A hotkey press that arrives when nothing shows (it was released a moment before): the program gets it.
    r.looper.handle(Input::System(grayling_app::system::Event::Key(Key::Tab)));
    assert_eq!(r.sys.passed(), vec![Key::Tab]);
    // So does a key that is not one the setting uses.
    r.looper.handle(Input::System(grayling_app::system::Event::Key(Key::CtrlSpace)));
    assert_eq!(r.sys.passed(), vec![Key::Tab, Key::CtrlSpace]);
}

#[test]
fn the_accept_key_is_the_settings() {
    for (accept, key, other) in [("right", Key::Right, Key::Tab), ("ctrl+space", Key::CtrlSpace, Key::Tab)] {
        let (mut r, _d) = rig();
        r.change_settings(json!({ "accept": accept }));
        hello(&mut r);
        r.answer_last("orld", "");
        let armed = r.sys.armed();
        assert!(armed.contains(&key), "{accept}: {armed:?}");
        assert!(armed.contains(&Key::Escape));
        assert!(!armed.contains(&other), "{accept}: {armed:?}");
        r.press(key);
        assert_eq!(r.sys.text(), "Hello world ", "{accept}");
    }
}

#[test]
fn the_look_and_the_asking_follow_the_settings() {
    let (mut r, _d) = rig();
    r.change_settings(json!({ "precision": 0.4, "next_word": false, "size": 1.5, "opacity": 0.3, "fix_typos": false }));
    hello(&mut r);
    let (_, _, _, o) = r.link.last_ask().unwrap();
    assert_eq!((o.precision, o.next_word, o.fix_typos), (0.4, false, false));
    r.answer_last("orld", "");
    let s = r.sys.shown();
    assert_eq!((s.size, s.opacity), (1.5, 0.3));
}

#[test]
fn counts_are_batched_every_fifteen_seconds() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    r.press(Key::Tab);
    r.advance(14_000);
    assert_eq!(r.link.count_batches(), 0);
    r.advance(1_500);
    assert_eq!(r.link.count_batches(), 1);
    assert_eq!(r.link.counts().taken, 1);
    r.advance(30_000);
    assert_eq!(r.link.count_batches(), 1, "nothing to send");
}

#[test]
fn judged_guesses_go_to_the_host_in_the_same_batch() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    r.press(Key::Tab);
    r.advance(16_000);
    let judged = r.link.0.lock().unwrap().judged.clone();
    assert_eq!(judged.len(), 1);
    let bins = judged[0].get(grayling_typing::types::Plan::Mix).expect("a mix guess was judged");
    assert_eq!(bins.total.iter().sum::<u64>(), 1);
    assert_eq!(bins.right.iter().sum::<u64>(), 1);
}

#[test]
fn the_host_asks_for_texts() {
    let (mut r, d) = rig();
    let file = d.path().join("texts.jsonl");
    std::fs::write(&file, b"").unwrap();
    r.link.texts(TextsEvent {
        reference: "run1".into(),
        file: file.display().to_string(),
        since: 0,
        until: 1_800_000_000_000,
        fresh_since: 0,
    });
    r.pump();
    let replies = r.link.texts_replies();
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].reference, "run1");
    assert_eq!(replies[0].doc, 0);
    assert!(replies[0].error.is_none());
}

#[test]
fn provide_is_told_when_the_person_types_at_most_once_a_minute() {
    let (mut r, _d) = rig();
    assert_eq!(r.link.provides(), vec![(true, 0), (true, 0)].into_iter().take(r.link.provides().len()).collect::<Vec<_>>());
    let n0 = r.link.provides().len();
    hello(&mut r);
    let n1 = r.link.provides().len();
    assert_eq!(n1, n0 + 1);
    r.type_str("or", 100);
    r.type_str("ld", 100);
    assert_eq!(r.link.provides().len(), n1);
    r.advance(61_000);
    r.type_str(" and", 100);
    assert_eq!(r.link.provides().len(), n1 + 1);
    let last = *r.link.provides().last().unwrap();
    assert!(last.0 && last.1 > 0);
    // Turning learning off tells the host.
    r.change_settings(json!({ "learn": false }));
    assert_eq!(*r.link.provides().last().unwrap(), (false, 0));
}

#[test]
fn quitting_hides_releases_sends_and_writes_the_bag() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    // Twelve sentences typed, in a box that stays.
    for i in 0..12 {
        let w = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet", "kilo", "lima"][i];
        r.type_str(&format!("This is sentence {w} of my text. "), 20);
    }
    r.advance(100);
    r.answer_last("orld", "");
    r.press(Key::Tab);
    r.looper.handle(Input::Control(Control::Quit));
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
    assert!(r.sys.stopped());
    assert!(r.link.0.lock().unwrap().stopped);
    assert!(r.link.counts().taken >= 1, "the counts that waited were sent");
    let dir = r.bag.lock().unwrap().dir().to_path_buf();
    assert_eq!(std::fs::read_dir(dir).map(|d| d.flatten().count()).unwrap_or(0), 1, "the twelve sentences were written at exit");
    // After it nothing happens.
    r.sys.type_char('x');
    r.advance(1_000);
    assert!(r.sys.shown().is_empty());
}

#[test]
fn permission_is_given_and_taken_away() {
    let (mut r, _d) = rig();
    r.sys.set_permission(false);
    r.pump();
    r.sys.focus(editor(), 1, "Hello w");
    r.advance(200);
    assert!(r.link.asks().is_empty());
    assert_eq!(r.sys.reads(), 0);
    r.sys.set_permission(true);
    r.advance(200);
    assert!(!r.link.asks().is_empty());
    r.looper.handle(Input::Control(Control::AskPermission));
    assert_eq!(r.sys.0.lock().unwrap().asked_permission, 1);
}

#[test]
fn sleep_hides_and_the_next_focus_wakes() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    r.sys.sleep();
    r.pump();
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
    let reads = r.sys.reads();
    r.advance(2_000);
    assert_eq!(r.sys.reads(), reads);
    r.sys.focus(editor(), 1, "Hello w");
    r.advance(200);
    assert!(r.sys.reads() > reads);
}

#[test]
fn left_alone_boxes_say_why() {
    // The policy's reasons, through the loop: a terminal.
    let (mut r, _d) = rig();
    r.sys.focus(App::bundle("com.apple.Terminal", "Terminal"), 1, "");
    r.advance(20);
    r.type_str("ls -la /home/someone", 100);
    r.advance(200);
    assert!(r.link.asks().is_empty());
    assert!(r.sys.armed().is_empty());
    assert_eq!(
        r.looper
            .policy()
            .decide(&grayling_app::system::BoxState::new(App::bundle("com.apple.Terminal", "T"), 1, "x", ""))
            .left_alone
            .map(|w| matches!(w, Why::Listed(_))),
        Some(true)
    );
}

#[test]
fn the_keys_follow_what_the_suggester_takes() {
    let (mut r, _d) = rig();
    hello(&mut r);
    assert_eq!(keys_to_arm(r.looper.suggester(), r.looper.settings().accept), Vec::<Key>::new());
    r.answer_last("orld", "");
    assert_eq!(keys_to_arm(r.looper.suggester(), r.looper.settings().accept), r.sys.armed());
    // With text after the caret, → moves the caret: it is not held.
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    r.type_str("Hello w", 120);
    r.sys.0.lock().unwrap().text.push_str(" tail");
    r.advance(100);
    r.sys.set_caret(7);
    r.advance(100);
    if r.link.last_ask().is_some() {
        r.answer_last("orld", "");
    }
    assert!(!r.sys.armed().contains(&Key::Right));
}

#[test]
fn a_system_that_anchors_at_the_box_gets_the_suggestion_without_a_caret_and_keys_are_held() {
    let (mut r, _d) = rig();
    r.sys.set_anchors_at_box(true);
    hello(&mut r);
    r.answer_last("orld", "");
    r.sys.set_caret_unreadable(true);
    r.advance(150);
    let s = r.sys.shown();
    assert!(s.grey.is_some(), "the grey word is handed over");
    assert!(s.caret.is_none() && s.bounds.is_some(), "with the box and no caret");
    assert!(!r.sys.armed().is_empty(), "keys are held while it shows");
    // Tab still takes it.
    r.press(Key::Tab);
    assert!(r.sys.text().ends_with("world "));
}

#[test]
fn a_typo_chip_is_handed_over_without_a_caret_to_a_system_that_anchors_at_the_box() {
    let (mut r, _d) = rig();
    r.sys.set_anchors_at_box(true);
    r.sys.set_caret_unreadable(true);
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    r.type_then_ask("I saw teh ", 120);
    r.advance(100);
    let (id, ..) = r.link.last_ask().unwrap();
    r.link.answer(id, fix_answer("teh", "the", 4));
    r.pump();
    let s = r.sys.shown();
    assert!(s.caret.is_none() && s.bounds.is_some());
    let chip = s.chip.clone().expect("a chip shows");
    assert_eq!((chip.typed.as_str(), chip.word.as_str()), ("teh", "the"));
    assert!(r.sys.armed().contains(&Key::Tab));
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), "I saw the ");
}

#[test]
fn a_typo_typed_letter_by_letter_gets_its_chip_without_a_caret_after_a_chip_at_the_box_was_taken() {
    use grayling_app::link::{NoAnswer, Reply};
    let (mut r, _d) = rig();
    r.sys.set_anchors_at_box(true);
    r.sys.set_caret_unreadable(true);
    r.link.set_brain(|req| {
        let t = req.text.as_str();
        if t.ends_with(' ') {
            return match t.trim_end().rsplit(' ').next() {
                Some("teh") => Reply::Answer(Box::new(fix_answer("teh", "the", 4))),
                _ => Reply::None(NoAnswer::Dropped),
            };
        }
        match t.rsplit(' ').next() {
            Some("ques") => Reply::Answer(Box::new(grayling_app::fake::answer("tion", ""))),
            _ => Reply::None(NoAnswer::Dropped),
        }
    });
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    for c in "Any ques".chars() {
        r.sys.type_char(c);
        r.advance(120);
    }
    assert!(r.sys.shown().grey.is_some(), "the chip at the box shows");
    r.press(Key::Tab);
    for c in " I saw teh ".chars() {
        r.sys.type_char(c);
        r.advance(120);
    }
    r.advance(300);
    assert!(r.sys.shown().chip.is_some(), "the typo chip shows: {:?}", r.sys.shown());
}

#[test]
fn the_system_is_told_when_suggestions_are_wanted_and_when_they_are_not() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    assert_eq!(r.sys.wanted().last(), Some(&true), "wanted at first: {:?}", r.sys.wanted());
    // Paused: not wanted; and wanted again when the pause ends.
    r.change_settings(serde_json::json!({ "paused_until": r.clock_wall() + 60_000 }));
    r.advance(20);
    assert_eq!(r.sys.wanted().last(), Some(&false), "{:?}", r.sys.wanted());
    r.change_settings(serde_json::json!({ "paused_until": 0 }));
    r.advance(20);
    assert_eq!(r.sys.wanted().last(), Some(&true), "{:?}", r.sys.wanted());
    // A program that is left out: not wanted while it has the focus.
    r.change_settings(serde_json::json!({ "left_out": ["com.apple.TextEdit"] }));
    r.type_then_ask("Hello w", 120);
    r.advance(100);
    assert_eq!(r.sys.wanted().last(), Some(&false), "left out: {:?}", r.sys.wanted());
    // Off: not wanted either.
    r.change_settings(serde_json::json!({ "left_out": [], "enabled": false }));
    r.advance(20);
    assert_eq!(r.sys.wanted().last(), Some(&false));
}

#[test]
fn a_program_left_out_while_it_is_typed_in_is_not_wanted_at_once() {
    let (mut r, _d) = rig();
    hello(&mut r);
    assert_eq!(r.sys.wanted().last(), Some(&true), "{:?}", r.sys.wanted());
    // The person leaves the program out in the middle of typing: the system is told in the same step, before any read of the box (a system
    // that reads more than the box, as the text around it, stops at once).
    let reads = r.sys.reads();
    r.change_settings(serde_json::json!({ "left_out": ["com.apple.TextEdit"] }));
    assert_eq!(r.sys.wanted().last(), Some(&false), "left out, no read yet: {:?}", r.sys.wanted());
    assert_eq!(r.sys.reads(), reads, "no read was needed to say so");
    // And wanted again when the program is let back in (at the next read of the box).
    r.change_settings(serde_json::json!({ "left_out": [] }));
    r.advance(100);
    assert_eq!(r.sys.wanted().last(), Some(&true), "{:?}", r.sys.wanted());
}

#[test]
fn the_system_is_told_whether_to_read_the_text_around_the_box() {
    let (mut r, _d) = rig();
    hello(&mut r);
    // At the start, as the setting is (on by default).
    assert_eq!(r.sys.text_around(), vec![true]);
    // Turned off: the system is told at once, so that it reads nothing around a box from then on; on again, the same.
    r.change_settings(serde_json::json!({ "text_around": false }));
    assert_eq!(r.sys.text_around(), vec![true, false]);
    r.change_settings(serde_json::json!({ "text_around": true }));
    assert_eq!(r.sys.text_around(), vec![true, false, true]);
    // A change of another setting says nothing new.
    r.change_settings(serde_json::json!({ "fix_typos": false }));
    assert_eq!(r.sys.text_around(), vec![true, false, true]);
}

#[test]
fn when_the_caret_cannot_be_read_nothing_shows_and_no_key_is_held() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    assert!(r.sys.shown().grey.is_some());
    assert!(!r.sys.armed().is_empty());
    r.sys.set_caret_unreadable(true);
    r.advance(150);
    assert!(r.sys.shown().is_empty());
    assert!(r.sys.armed().is_empty());
    // It can be read again: it shows again.
    r.sys.set_caret_unreadable(false);
    r.advance(150);
    assert!(r.sys.shown().grey.is_some());
    assert!(!r.sys.armed().is_empty());
}

// ---- a screen reader (docs/accessibility.md)

#[test]
fn while_a_screen_reader_runs_and_the_setting_is_off_the_loop_is_as_paused() {
    let (mut r, _d) = rig();
    hello(&mut r);
    r.answer_last("orld", "");
    assert!(!r.sys.armed().is_empty());
    assert!(!r.sys.shown().is_empty());
    // The screen reader starts; the loop finds out at the next focus event, and hides and releases every key in that same call.
    r.sys.set_screen_reader(true);
    r.sys.refocus();
    r.pump();
    assert!(r.sys.shown().is_empty() && r.sys.armed().is_empty());
    assert_eq!(r.looper.screen_reader(), grayling_app::ScreenReader { running: true, quiet: true });
    // Nothing is read or asked, and Tab is Tab.
    let (reads, asks) = (r.sys.reads(), r.link.asks().len());
    r.sys.type_str("or");
    r.advance(1_500);
    assert_eq!(r.sys.reads(), reads, "no reads while a screen reader runs");
    assert_eq!(r.link.asks().len(), asks, "nothing asked");
    assert!(r.sys.shown().is_empty() && r.sys.armed().is_empty());
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), "Hello wor\t");
    assert!(r.sys.announced().is_empty());
    // It ends: found within 2 s without any event; suggestions come back.
    r.sys.set_screen_reader(false);
    r.advance(2_100);
    assert_eq!(r.looper.screen_reader(), grayling_app::ScreenReader::default());
    r.sys.type_char('x');
    r.advance(300);
    assert!(r.link.asks().len() > asks, "asks again when the screen reader is gone");
}

#[test]
fn a_screen_reader_is_asked_at_the_start_at_every_focus_and_every_two_seconds() {
    let (mut r, _d) = rig();
    assert_eq!(r.sys.screen_reader_asks(), 1, "at the start");
    r.sys.focus(editor(), 1, "");
    r.advance(10);
    assert_eq!(r.sys.screen_reader_asks(), 2, "at a focus event");
    let n = r.sys.screen_reader_asks();
    r.advance(10_000);
    let made = r.sys.screen_reader_asks() - n;
    assert!((4..=6).contains(&made), "{made} asks in ten seconds");
    // Not while nothing could show.
    r.change_settings(json!({ "enabled": false }));
    let n = r.sys.screen_reader_asks();
    r.advance(10_000);
    assert!(r.sys.screen_reader_asks() - n <= 1, "not asked while turned off");
}

#[test]
fn with_the_setting_on_a_suggestion_is_spoken_once_after_0_7_seconds() {
    let (mut r, _d) = rig();
    r.change_settings(json!({ "with_screen_reader": true }));
    r.sys.set_screen_reader(true);
    hello(&mut r);
    r.answer_last("orld", "");
    assert!(!r.sys.shown().is_empty() && r.sys.armed().contains(&Key::Tab), "it shows with the setting on");
    assert_eq!(r.looper.screen_reader(), grayling_app::ScreenReader { running: true, quiet: false });
    r.advance(600);
    assert!(r.sys.announced().is_empty(), "not before 0.7 s");
    r.advance(200);
    assert_eq!(r.sys.announced(), ["world, Tab"], "the whole word and the key");
    r.advance(5_000);
    assert_eq!(r.sys.announced().len(), 1, "nothing twice");
    // Typing through the word is the same suggestion.
    r.sys.type_char('o');
    r.advance(2_000);
    assert_eq!(r.sys.announced().len(), 1);
}

#[test]
fn nothing_is_spoken_while_the_typing_goes_on() {
    let (mut r, _d) = rig();
    r.change_settings(json!({ "with_screen_reader": true }));
    r.sys.set_screen_reader(true);
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    // Each letter brings another word, a moment after the one before.
    let mut typed = String::new();
    for (c, word) in [('H', "Hello"), ('a', "Happy"), ('t', "Hates"), ('r', "Hatred")] {
        r.sys.type_char(c);
        typed.push(c);
        r.advance(30);
        r.answer_last(&word[typed.len()..], "");
        r.advance(300);
    }
    assert!(r.sys.announced().is_empty(), "{:?}", r.sys.announced());
    r.advance(1_000);
    assert_eq!(r.sys.announced(), ["Hatred, Tab"], "the last word, once it stood still");
}

#[test]
fn a_fix_is_spoken_and_hiding_forgets_it() {
    let (mut r, _d) = rig();
    r.change_settings(json!({ "with_screen_reader": true }));
    r.sys.set_screen_reader(true);
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    r.type_then_ask("I saw teh ", 120);
    r.advance(100);
    let (id, ..) = r.link.last_ask().unwrap();
    r.link.answer(id, fix_answer("teh", "the", 4));
    r.pump();
    r.advance(800);
    assert_eq!(r.sys.announced(), ["the, for teh, Tab"]);
    r.press(Key::Escape);
    r.advance(1_000);
    assert_eq!(r.sys.announced().len(), 1);
}

#[test]
fn the_key_spoken_is_the_one_the_setting_names() {
    let (mut r, _d) = rig();
    r.change_settings(json!({ "with_screen_reader": true, "accept": "ctrl+space" }));
    r.sys.set_screen_reader(true);
    hello(&mut r);
    r.answer_last("orld", "");
    r.advance(800);
    assert_eq!(r.sys.announced(), ["world, Control Space"]);
}

#[test]
fn turning_the_setting_off_or_on_while_a_screen_reader_runs_acts_at_once() {
    let (mut r, _d) = rig();
    r.sys.set_screen_reader(true);
    hello(&mut r);
    r.sys.refocus();
    r.pump();
    r.advance(300);
    assert!(r.sys.shown().is_empty());
    // The person turns it on: suggestions come.
    r.change_settings(json!({ "with_screen_reader": true }));
    r.sys.type_char('o');
    r.advance(300);
    r.answer_last("rld", "");
    assert!(!r.sys.shown().is_empty());
    // And off again: hidden and released in the same call.
    r.change_settings(json!({ "with_screen_reader": false }));
    assert!(r.sys.shown().is_empty() && r.sys.armed().is_empty());
    assert_eq!(r.looper.screen_reader(), grayling_app::ScreenReader { running: true, quiet: true });
}

#[test]
fn nothing_is_spoken_when_no_screen_reader_runs() {
    let (mut r, _d) = rig();
    r.change_settings(json!({ "with_screen_reader": true }));
    hello(&mut r);
    r.answer_last("orld", "");
    r.advance(3_000);
    assert!(r.sys.announced().is_empty());
}

// ---- when the text of a box last changed (the app waits for a quiet moment with it before it installs an update)

#[test]
fn the_loop_knows_when_the_text_of_a_box_last_changed_and_a_move_to_another_box_is_not_a_change() {
    let (mut r, _d) = rig();
    let sign = r.looper.changed_sign();
    assert_eq!(sign.get(), None);
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    assert_eq!(sign.get(), None, "a box that was read is not a box that changed");
    r.advance(10_000);
    r.sys.type_str("Hel");
    r.advance(300);
    let first = sign.get().expect("typing changes the text");
    assert!(first >= 10_000, "{first}");
    // Nothing typed: the time stays; the box is read again (the caret is looked at) and its text is the same.
    r.advance(30_000);
    assert_eq!(sign.get(), Some(first));
    r.sys.type_str("lo");
    r.advance(300);
    assert!(sign.get().unwrap() >= first + 30_000);
    // Focus moves to another box: that is not typing.
    let seen = sign.get();
    r.advance(20_000);
    r.sys.focus(editor(), 2, "other text");
    r.advance(300);
    assert_eq!(sign.get(), seen);
}
