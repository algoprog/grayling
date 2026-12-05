//! Whole sentences in the loop (docs/desktop.md, "Whole sentences"): a finished sentence is corrected, the marks and the chip show, Tab puts
//! every change in, Esc dismisses; Improve on request; the next-word suggestion waits; the same exclusions as suggestions. The engine's answer is
//! scripted, as the host's fake brain's is.

use grayling_app::fake::{Rig, answer};
use grayling_app::link::{CorrectEdit, CorrectMode, CorrectReply, Correction, NoCorrection};
use grayling_app::run::Control;
use grayling_app::system::{App, Key, Span};
use serde_json::json;
use tempfile::TempDir;

const TYPED: &str = "I definately recieved teh letter.";
const FIXED: &str = "I definitely received the letter.";

fn editor() -> App {
    App::bundle("com.apple.TextEdit", "TextEdit")
}

fn rig(on: bool) -> (Rig, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut r = Rig::new(dir.path());
    if on {
        r.change_settings(json!({ "fix_sentences": true }));
    }
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    (r, dir)
}

fn correction() -> CorrectReply {
    let e = |s, z, r: &str| CorrectEdit { start: s, end: z, replacement: r.into(), kind: "spelling".into() };
    CorrectReply::Correction(Box::new(Correction {
        text: FIXED.into(),
        edits: vec![e(2, 12, "definitely"), e(13, 21, "received"), e(22, 25, "the")],
        ms: Default::default(),
    }))
}

/// Types the sentence and the space after it, and lets the request go out.
fn sentence(r: &mut Rig) -> u64 {
    r.type_str(TYPED, 120);
    r.type_str(" ", 120);
    r.advance(50);
    r.link.last_correction().expect("a correction was asked for").0
}

#[test]
fn it_is_off_when_installed() {
    let (mut r, _d) = rig(false);
    r.type_str(&format!("{TYPED} "), 120);
    r.advance(200);
    assert!(r.link.corrections().is_empty());
    assert_eq!(r.sys.chord(), None, "no shortcut is held");
}

#[test]
fn a_finished_sentence_is_asked_about_once_and_its_changes_are_marked_with_one_chip() {
    let (mut r, _d) = rig(true);
    r.type_str(TYPED, 120);
    assert!(r.link.corrections().is_empty(), "the mark is not enough: the space after it ends the sentence");
    r.type_str(" ", 120);
    r.advance(200);
    let all = r.link.corrections();
    assert_eq!(all.len(), 1);
    let (id, _, ask) = &all[0];
    assert_eq!((ask.text.as_str(), ask.mode, ask.before.as_deref()), (TYPED, CorrectMode::Fix, None));
    r.link.corrected(*id, correction());
    r.pump();
    let shown = r.sys.shown();
    assert_eq!(shown.marks, vec![Span { start: 2, end: 12 }, Span { start: 13, end: 21 }, Span { start: 22, end: 25 }]);
    let chip = shown.sentence.expect("the chip of the sentence");
    assert_eq!(chip.text, FIXED);
    assert_eq!(chip.changed.len(), 3);
    assert!(shown.grey.is_none() && shown.chip.is_none());
    assert_eq!(r.sys.armed(), vec![Key::Tab, Key::Escape], "Tab and Esc are held, and nothing else");
}

#[test]
fn tab_puts_every_change_in_at_once_and_what_followed_stays() {
    let (mut r, _d) = rig(true);
    let id = sentence(&mut r);
    r.link.corrected(id, correction());
    r.pump();
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), format!("{FIXED} "), "the sentence is corrected and the space after it is still there");
    assert_eq!(r.sys.caret(), r.sys.text().len(), "the caret is where it was after the space");
    assert_eq!(r.sys.replaced().len(), 1, "one replacement: one undo");
    assert!(r.sys.shown().is_empty() && r.sys.armed().is_empty());
    assert!(r.sys.passed().is_empty());
}

#[test]
fn tab_in_the_middle_of_a_text_leaves_the_text_after_the_caret() {
    let (mut r, _d) = rig(true);
    r.sys.focus(editor(), 1, " And more text.");
    r.sys.set_caret(0);
    r.advance(20);
    r.type_str(&format!("{TYPED} "), 120);
    r.advance(50);
    let (id, ..) = r.link.last_correction().expect("asked");
    r.link.corrected(id, correction());
    r.pump();
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), format!("{FIXED}  And more text."));
}

#[test]
fn esc_dismisses_and_that_sentence_is_not_offered_again() {
    let (mut r, _d) = rig(true);
    let id = sentence(&mut r);
    r.link.corrected(id, correction());
    r.pump();
    r.press(Key::Escape);
    assert!(r.sys.shown().sentence.is_none() && r.sys.armed().is_empty());
    assert_eq!(r.sys.text(), format!("{TYPED} "), "nothing changed");
    // Typing it again in another place is not offered either (what was dismissed stays dismissed).
    r.sys.focus(editor(), 2, "");
    r.advance(50);
    r.type_str(&format!("{TYPED} "), 120);
    r.advance(100);
    assert_eq!(r.link.corrections().len(), 1);
}

#[test]
fn typing_on_hides_it_and_a_late_answer_is_dropped() {
    let (mut r, _d) = rig(true);
    let id = sentence(&mut r);
    r.link.corrected(id, correction());
    r.pump();
    r.type_str("T", 120);
    assert!(r.sys.shown().sentence.is_none() && r.sys.shown().marks.is_empty());
    assert!(r.sys.armed().is_empty());
    // A request that is out when the person types on is cancelled, and its answer shows nothing.
    let (mut r, _d) = rig(true);
    let id = sentence(&mut r);
    r.type_str("T", 120);
    assert!(r.link.cancels().contains(&id));
    r.link.corrected(id, correction());
    r.pump();
    assert!(r.sys.shown().sentence.is_none());
}

#[test]
fn nothing_to_fix_shows_nothing_and_a_host_without_the_model_too() {
    for why in [NoCorrection::NothingToFix, NoCorrection::NoModel, NoCorrection::Busy, NoCorrection::Off, NoCorrection::Failed] {
        let (mut r, _d) = rig(true);
        let id = sentence(&mut r);
        r.link.corrected(id, CorrectReply::None(why));
        r.pump();
        assert!(r.sys.shown().is_empty(), "{why:?}");
        assert!(r.sys.armed().is_empty(), "{why:?}");
    }
}

#[test]
fn the_correction_has_tab_and_the_next_word_waits_then_comes_back_with_esc() {
    let (mut r, _d) = rig(true);
    r.type_then_ask(&format!("{TYPED} "), 120);
    r.advance(100);
    // The next word is asked for at the same time and answers first.
    let (sid, ..) = r.link.last_ask().expect("a suggestion was asked for");
    r.link.answer(sid, answer("My", " dear"));
    r.pump();
    assert_eq!(r.sys.shown().grey.expect("the suggestion shows").word, "My");
    assert!(r.sys.armed().contains(&Key::Tab));
    let (id, ..) = r.link.last_correction().expect("asked");
    r.link.corrected(id, correction());
    r.pump();
    let s = r.sys.shown();
    assert!(s.sentence.is_some() && s.grey.is_none(), "the correction takes the place of the suggestion");
    assert_eq!(r.sys.armed(), vec![Key::Tab, Key::Escape], "→ is not held while the correction shows");
    r.press(Key::Escape);
    let s = r.sys.shown();
    assert!(s.sentence.is_none());
    assert_eq!(s.grey.expect("the suggestion is back").word, "My");
    assert!(r.sys.armed().contains(&Key::Tab));
    assert_eq!(r.sys.text(), format!("{TYPED} "));
}

#[test]
fn the_accept_setting_names_the_key_that_takes_it() {
    let (mut r, _d) = rig(true);
    r.change_settings(json!({ "accept": "right" }));
    let id = sentence(&mut r);
    r.link.corrected(id, correction());
    r.pump();
    assert_eq!(r.sys.armed(), vec![Key::Right, Key::Escape]);
    r.press(Key::Right);
    assert_eq!(r.sys.text(), format!("{FIXED} "));
}

#[test]
fn password_boxes_programs_left_out_and_boxes_where_fixing_fails_get_nothing() {
    let (mut r, _d) = rig(true);
    r.sys.set_secure(true);
    r.type_str(&format!("{TYPED} "), 120);
    r.advance(100);
    assert!(r.link.corrections().is_empty());
    assert_eq!(r.sys.chord(), None);
    // A program that is left out.
    let (mut r, _d) = rig(true);
    r.change_settings(json!({ "left_out": ["com.apple.TextEdit"] }));
    r.type_str(&format!("{TYPED} "), 120);
    r.advance(100);
    assert!(r.link.corrections().is_empty());
    assert_eq!(r.sys.chord(), None);
    // A program in which deleting around the caret goes wrong, or a text put together from keys.
    for (partial, fixes) in [(false, false), (true, true)] {
        let (mut r, _d) = rig(true);
        r.sys.set_partial(partial, fixes);
        r.type_str(&format!("{TYPED} "), 120);
        r.advance(100);
        assert!(r.link.corrections().is_empty(), "partial {partial}, fixes {fixes}");
        assert_eq!(r.sys.chord(), None);
    }
}

#[test]
fn turning_the_setting_off_hides_and_cancels_at_once() {
    let (mut r, _d) = rig(true);
    let id = sentence(&mut r);
    r.link.corrected(id, correction());
    r.pump();
    assert!(r.sys.shown().sentence.is_some());
    r.change_settings(json!({ "fix_sentences": false }));
    assert!(r.sys.shown().sentence.is_none() && r.sys.armed().is_empty());
    assert_eq!(r.sys.chord(), None);
    r.advance(100);
    // And one that is out is cancelled.
    let (mut r, _d) = rig(true);
    let id = sentence(&mut r);
    r.change_settings(json!({ "fix_sentences": false }));
    assert!(r.link.cancels().contains(&id));
}

#[test]
fn the_host_going_hides_it() {
    let (mut r, _d) = rig(true);
    let id = sentence(&mut r);
    r.link.corrected(id, correction());
    r.pump();
    r.link.host(false);
    r.pump();
    assert!(r.sys.shown().is_empty());
}

#[test]
fn improve_by_the_shortcut_shows_the_rewrite_and_tab_puts_it_in() {
    let (mut r, _d) = rig(true);
    let chord = r.sys.chord();
    assert!(chord.is_none(), "no box with text yet: held only where the box is read");
    r.type_str("Thanks for the mail. I will send the docs tomorow", 100);
    r.advance(100);
    let chord = r.sys.chord().expect("the shortcut is held while a box that suggestions show in has the focus");
    assert_eq!(chord, grayling_app::chord::Chord::default_for(grayling_app::chord::Os::this()));
    r.sys.press_improve();
    r.advance(50);
    let (id, _, ask) = r.link.last_correction().expect("asked");
    assert_eq!(
        (ask.text.as_str(), ask.mode, ask.before.as_deref()),
        ("I will send the docs tomorow", CorrectMode::Improve, Some("Thanks for the mail."))
    );
    let rewrite = "I will send you the documents tomorrow.";
    r.link.corrected(id, CorrectReply::Correction(Box::new(Correction { text: rewrite.into(), edits: vec![], ms: Default::default() })));
    r.pump();
    let s = r.sys.shown();
    let chip = s.sentence.expect("the chip");
    assert!(chip.improve && chip.text == rewrite && s.marks.is_empty());
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), format!("Thanks for the mail. {rewrite}"));
}

#[test]
fn improve_from_the_tray_waits_for_the_box_and_the_shortcut_can_be_changed() {
    let (mut r, _d) = rig(true);
    r.type_str("This is a sentnce. ", 100);
    r.advance(100);
    r.looper.handle(grayling_app::run::Input::Control(Control::Improve));
    r.advance(50);
    let (_, _, ask) = r.link.last_correction().expect("asked");
    assert_eq!((ask.text.as_str(), ask.mode), ("This is a sentnce.", CorrectMode::Improve));
    // The shortcut of the settings.
    r.change_settings(json!({ "improve_shortcut": "ctrl+shift+y" }));
    r.advance(50);
    assert_eq!(r.sys.chord().unwrap().name(), "ctrl+shift+y");
    assert!(r.looper.settings().improve_shortcut == "ctrl+shift+y");
}

fn kept(r: &Rig) -> Vec<String> {
    let mut v: Vec<String> = r.bag.lock().unwrap().list().unwrap().entries.into_iter().map(|e| e.text).collect();
    v.sort();
    v
}

#[test]
fn learning_takes_the_corrected_sentence_as_typed_and_a_rewrite_is_not_learned() {
    // A fix: what the person accepted counts as typed, as a fixed word does; what was typed wrong is not in the box, so it is not kept.
    let (mut r, _d) = rig(true);
    let id = sentence(&mut r);
    r.link.corrected(id, correction());
    r.pump();
    r.press(Key::Tab);
    r.type_str("Then comes the next one here.", 60);
    r.sys.focus(editor(), 99, "");
    r.advance(50);
    assert_eq!(kept(&r), [FIXED, "Then comes the next one here."]);

    // An Improve: the rewrite is the model's, not the person's words: it is not learned (and the sentence it replaced is gone from the box).
    let (mut r, _d) = rig(true);
    r.type_str("Thanks for the mail. I will send the docs tomorow", 60);
    r.advance(100);
    r.sys.press_improve();
    r.advance(50);
    let (id, ..) = r.link.last_correction().expect("asked");
    let rewrite = "I will send you the documents tomorrow.";
    r.link.corrected(id, CorrectReply::Correction(Box::new(Correction { text: rewrite.into(), edits: vec![], ms: Default::default() })));
    r.pump();
    r.press(Key::Tab);
    r.sys.focus(editor(), 99, "");
    r.advance(50);
    assert_eq!(kept(&r), ["Thanks for the mail."]);
}

#[test]
fn a_screen_reader_hears_the_corrected_sentence_once_and_hiding_forgets_it() {
    let (mut r, _d) = rig(true);
    r.change_settings(json!({ "with_screen_reader": true }));
    r.sys.set_screen_reader(true);
    let id = sentence(&mut r);
    r.link.corrected(id, correction());
    r.pump();
    r.advance(800);
    assert_eq!(r.sys.announced(), [format!("Corrected: {FIXED}, Tab")]);
    r.advance(5_000);
    assert_eq!(r.sys.announced().len(), 1, "nothing twice");
    r.press(Key::Escape);
    r.advance(1_000);
    assert_eq!(r.sys.announced().len(), 1);
}

#[test]
fn a_sentence_the_engine_had_nothing_for_is_asked_about_again_in_another_box() {
    let (mut r, _d) = rig(true);
    let id = sentence(&mut r);
    r.link.corrected(id, CorrectReply::None(NoCorrection::Busy));
    r.pump();
    assert!(r.sys.shown().sentence.is_none());
    r.sys.focus(editor(), 2, "");
    r.advance(20);
    let before = r.link.corrections().len();
    r.type_str(TYPED, 120);
    r.type_str(" ", 120);
    r.advance(50);
    assert_eq!(r.link.corrections().len(), before + 1);
}

// ---- words typed wrong join the sentence: one set, one Tab

/// A brain for the words' own check: three misspellings are marked as the person types them.
fn typo_brain(r: &Rig) {
    use grayling_app::link::Reply;
    use grayling_typing::types::{Answer, Fix};
    r.link.set_brain(|req| {
        for (typed, word) in [("definately", "definitely"), ("recieved", "received"), ("teh", "the")] {
            if req.text.ends_with(&format!("{typed} ")) {
                let fix = Fix { back: typed.chars().count() as i64 + 1, typed: typed.into(), word: word.into(), conf: 0.99, open: false };
                return Reply::Answer(Box::new(Answer { show: false, fix: Some(fix), ..answer("", "") }));
            }
        }
        Reply::None(grayling_app::link::NoAnswer::Dropped)
    });
}

/// The engine corrects only the first word of the sentence (the other two are left to the words' own check).
fn one_correction() -> CorrectReply {
    CorrectReply::Correction(Box::new(Correction {
        text: "I definitely recieved teh letter.".into(),
        edits: vec![CorrectEdit { start: 2, end: 12, replacement: "definitely".into(), kind: "spelling".into() }],
        ms: Default::default(),
    }))
}

#[test]
fn the_words_typed_wrong_join_the_correction_one_tab_puts_them_all_right() {
    let (mut r, _d) = rig(true);
    typo_brain(&r);
    r.type_str(TYPED, 120);
    r.type_str(" ", 120);
    r.advance(300);
    let id = r.link.last_correction().expect("asked").0;
    r.link.corrected(id, one_correction());
    r.pump();
    let shown = r.sys.shown();
    let chip = shown.sentence.expect("one set");
    assert_eq!(chip.text, FIXED, "the engine's word and the two the words' check marked");
    assert_eq!(shown.marks.len(), 3);
    assert!(shown.chip.is_none(), "no chip of a single word beside it");
    assert_eq!(r.sys.text(), format!("{TYPED} "), "untouched until Tab");
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), format!("{FIXED} "));
    r.advance(500);
    let s = r.sys.shown();
    assert!(s.sentence.is_none() && s.chip.is_none() && s.marks.is_empty(), "nothing comes back: {s:?}");
}

#[test]
fn esc_dismisses_the_whole_set_and_no_chip_of_a_word_comes_back() {
    let (mut r, _d) = rig(true);
    typo_brain(&r);
    r.type_str(TYPED, 120);
    r.type_str(" ", 120);
    r.advance(300);
    let id = r.link.last_correction().expect("asked").0;
    r.link.corrected(id, one_correction());
    r.pump();
    assert!(r.sys.shown().sentence.is_some());
    r.press(Key::Escape);
    r.advance(500);
    let s = r.sys.shown();
    assert!(s.sentence.is_none() && s.chip.is_none(), "no chip of a word after it: {s:?}");
    assert!(s.marks.is_empty(), "and no dotted line: the set went as one");
    assert_eq!(r.sys.text(), format!("{TYPED} "));
    assert!(r.sys.armed().is_empty(), "Tab is the program's again");
}

#[test]
fn two_words_typed_wrong_alone_are_one_set_with_the_preview_off() {
    let (mut r, _d) = rig(false);
    typo_brain(&r);
    r.type_str("I definately recieved the letter.", 120);
    // One word typed wrong so far is the word's own chip; the sentence is not finished.
    r.type_str(" ", 120);
    r.advance(500);
    assert!(r.link.corrections().is_empty(), "nothing is asked of the engine with the preview off");
    let shown = r.sys.shown();
    let chip = shown.sentence.expect("the words typed wrong are a set");
    assert_eq!(chip.text, "I definitely received the letter.");
    assert_eq!(shown.marks.len(), 2, "the marks stay");
    assert!(r.sys.armed().contains(&Key::Tab) && r.sys.armed().contains(&Key::Escape));
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), "I definitely received the letter. ");
    r.advance(500);
    assert!(r.sys.shown().is_empty());
}

#[test]
fn two_words_typed_wrong_alone_esc_dismisses_both() {
    let (mut r, _d) = rig(false);
    typo_brain(&r);
    r.type_str("I definately recieved the letter. ", 120);
    r.advance(500);
    assert!(r.sys.shown().sentence.is_some());
    r.press(Key::Escape);
    r.advance(500);
    let s = r.sys.shown();
    assert!(s.is_empty(), "nothing of it is left: {s:?}");
    assert_eq!(r.sys.text(), "I definately recieved the letter. ");
}

#[test]
fn one_word_typed_wrong_keeps_its_own_chip_with_the_preview_off() {
    let (mut r, _d) = rig(false);
    typo_brain(&r);
    r.type_str("I definately go home. ", 120);
    r.advance(500);
    let s = r.sys.shown();
    assert!(s.sentence.is_none(), "one word is not a set");
    assert_eq!(s.marks.len(), 1);
}

#[test]
fn when_the_engine_has_nothing_the_words_typed_wrong_are_a_set() {
    let (mut r, _d) = rig(true);
    typo_brain(&r);
    r.type_str("I definately recieved the letter. ", 120);
    r.advance(300);
    let id = r.link.last_correction().expect("asked").0;
    r.link.corrected(id, CorrectReply::None(NoCorrection::NothingToFix));
    r.pump();
    r.advance(100);
    assert_eq!(r.sys.shown().sentence.expect("a set").text, "I definitely received the letter.");
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), "I definitely received the letter. ");
}
