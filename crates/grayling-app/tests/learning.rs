//! The bag through the loop: what is kept (what was typed, what Tab put in, what a fix put in) and what is not (password boxes, pasted
//! text, private windows, left-out programs, a switch turned off), and that nothing typed is anywhere but in the encrypted bag.

use grayling_app::fake::{Rig, answer};
use grayling_app::system::{App, Key};
use grayling_typing::types::{Answer, Fix};
use serde_json::json;
use std::path::Path;
use tempfile::TempDir;

fn rig() -> (Rig, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let r = Rig::new(dir.path());
    r.link.quiet();
    (r, dir)
}

fn editor() -> App {
    App::bundle("com.apple.TextEdit", "TextEdit")
}

fn kept(r: &Rig) -> Vec<String> {
    let mut v: Vec<String> = r.bag.lock().unwrap().list().unwrap().entries.into_iter().map(|e| e.text).collect();
    v.sort();
    v
}

/// The focus leaves the box, which ends what was typed in it.
fn leave(r: &mut Rig) {
    r.sys.focus(editor(), 99, "");
    r.advance(50);
}

#[test]
fn what_was_typed_is_kept_after_the_focus_moves() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    r.type_str("This is my first sentence here. And this is the second one! Then a third", 20);
    assert!(kept(&r).is_empty(), "nothing before the stretch ends");
    leave(&mut r);
    assert_eq!(kept(&r), ["And this is the second one!", "Then a third", "This is my first sentence here."]);
    assert_eq!(r.bag.lock().unwrap().fresh(), 3);
}

#[test]
fn an_idle_stretch_ends_after_ten_seconds() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    r.type_str("The quick brown fox jumps over the lazy dog.", 20);
    r.advance(9_000);
    assert!(kept(&r).is_empty());
    r.advance(1_500);
    assert_eq!(kept(&r), ["The quick brown fox jumps over the lazy dog."]);
}

#[test]
fn pasted_text_and_text_that_was_there_are_not_kept() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "Some text that was already in the box before. ");
    r.advance(20);
    r.sys.paste("This sentence was pasted from somewhere else.");
    r.advance(50);
    r.type_str(" And this sentence was typed by hand.", 20);
    leave(&mut r);
    assert_eq!(kept(&r), ["And this sentence was typed by hand."]);
}

#[test]
fn words_put_in_by_tab_and_by_a_fix_are_kept() {
    let (mut r, _d) = rig();
    r.change_settings(json!({ "space_after": false }));
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    r.type_then_ask("Hello w", 100);
    r.advance(100);
    r.answer_last("orld", "");
    r.press(Key::Tab);
    r.link.quiet();
    r.type_str(" is a very nice place. I saw teh ", 20);
    r.link.clear_brain();
    r.type_str("c", 20);
    r.advance(100);
    let (id, ..) = r.link.last_ask().unwrap();
    // "I saw teh c": the fix is for "teh".
    let fix = Answer {
        show: false,
        fix: Some(Fix { back: 5, typed: "teh".into(), word: "the".into(), conf: 0.99, open: false }),
        ..answer("", "")
    };
    r.link.answer(id, fix);
    r.pump();
    assert!(r.sys.shown().chip.is_some());
    r.press(Key::Tab);
    assert_eq!(r.sys.text(), "Hello world is a very nice place. I saw the c");
    r.link.quiet();
    r.type_str("at today.", 20);
    leave(&mut r);
    assert_eq!(kept(&r), ["Hello world is a very nice place.", "I saw the cat today."]);
}

#[test]
fn what_was_deleted_is_not_kept() {
    let (mut r, _d) = rig();
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    r.type_str("This sentence will be deleted again.", 20);
    for _ in 0.."This sentence will be deleted again.".len() {
        r.sys.backspace();
        r.advance(20);
    }
    leave(&mut r);
    assert!(kept(&r).is_empty());
}

#[test]
fn nothing_from_password_boxes_terminals_left_out_programs_and_private_windows() {
    let (mut r, _d) = rig();
    let say = "My secret passphrase is plugh xyzzy today.";
    // A password box.
    r.sys.focus(editor(), 1, "");
    r.sys.set_secure(true);
    r.advance(20);
    r.type_str(say, 20);
    leave(&mut r);
    // A terminal.
    r.sys.focus(App::bundle("com.apple.Terminal", "Terminal"), 2, "");
    r.advance(20);
    r.type_str(say, 20);
    leave(&mut r);
    // A password manager, and a prompt.
    for (i, a) in [App::exe("1Password"), App::exe("consent"), App::exe("Code")].into_iter().enumerate() {
        r.sys.focus(a, 10 + i as u64, "");
        r.advance(20);
        r.type_str(say, 20);
        leave(&mut r);
    }
    // A program the person leaves out.
    r.change_settings(json!({ "left_out": ["com.apple.TextEdit"] }));
    r.sys.focus(editor(), 3, "");
    r.advance(20);
    r.type_str(say, 20);
    leave(&mut r);
    assert!(r.link.asks().is_empty());
    r.change_settings(json!({ "left_out": [] }));
    // A private window: suggestions work, nothing is kept.
    r.sys.focus(App::bundle("org.mozilla.firefox", "Firefox"), 4, "");
    r.sys.set_title("Mozilla Firefox Private Browsing");
    r.advance(20);
    r.type_str(say, 20);
    r.advance(100);
    assert!(!r.link.asks().is_empty(), "suggestions still work in a private window");
    leave(&mut r);
    assert!(kept(&r).is_empty());
    // The same words in an ordinary window are kept.
    r.sys.focus(App::bundle("org.mozilla.firefox", "Firefox"), 5, "");
    r.advance(20);
    r.type_str(say, 20);
    leave(&mut r);
    assert_eq!(kept(&r), [say]);
}

#[test]
fn nothing_while_paused_or_with_learning_off() {
    let (mut r, _d) = rig();
    r.change_settings(json!({ "learn": false }));
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    r.type_str("This sentence is typed with learning off.", 20);
    leave(&mut r);
    assert!(kept(&r).is_empty());
    r.change_settings(json!({ "learn": true }));
    let until = r.clock_wall() + 60_000;
    r.change_settings(json!({ "paused_until": until }));
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    r.type_str("This sentence is typed while paused.", 20);
    leave(&mut r);
    assert!(kept(&r).is_empty());
    // Turning learning off forgets what waits in memory.
    r.advance(61_000);
    r.sys.focus(editor(), 1, "");
    r.advance(20);
    r.type_str("This sentence is typed with learning on.", 20);
    leave(&mut r);
    assert_eq!(kept(&r).len(), 1);
    r.change_settings(json!({ "learn": false }));
    assert!(kept(&r).is_empty());
}

fn all_files(dir: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(all_files(&p));
        } else {
            let b = std::fs::read(&p).unwrap_or_default();
            out.push((p, b));
        }
    }
    out
}

#[test]
fn a_secret_word_is_only_ever_in_the_encrypted_bag() {
    let (mut r, d) = rig();
    let secret = "zorkmidplover";
    let mut said = Vec::new();
    for i in 0..45 {
        r.sys.focus(editor(), 100 + i, "");
        r.advance(20);
        r.type_str(
            &format!(
                "The word {secret} is in sentence number {}.",
                ["a", "b", "c", "d", "e", "f", "g", "h", "i"][(i % 9) as usize].repeat(1 + i as usize / 9)
            ),
            10,
        );
        said.push(format!("{:?}", r.sys.0.lock().unwrap().shows.last()));
        said.push(format!("{:?}", r.bag.lock().unwrap()));
    }
    // And in a password box, a terminal, with a pause.
    r.sys.focus(editor(), 1, "");
    r.sys.set_secure(true);
    r.advance(20);
    r.type_str(&format!("{secret} secret one two three."), 10);
    leave(&mut r);
    r.sys.focus(App::bundle("com.apple.Terminal", "T"), 2, "");
    r.advance(20);
    r.type_str(&format!("{secret} terminal one two three."), 10);
    r.advance(15_000);
    r.looper.handle(grayling_app::run::Input::Control(grayling_app::run::Control::Quit));
    // The box states say no text when written out.
    said.push(format!("{:?}", r.sys.0.lock().unwrap().shows.len()));
    let state = r.looper.suggester().text().to_string();
    let _ = state;
    for s in &said {
        assert!(!s.contains(secret));
    }
    let files = all_files(d.path());
    assert!(files.iter().any(|(p, _)| p.extension().is_some_and(|e| e == "bag")), "bags were written");
    for (p, b) in files {
        let text = String::from_utf8_lossy(&b);
        // The settings file and the bag hold no word of it.
        assert!(!text.contains(secret), "{}", p.display());
    }
}
