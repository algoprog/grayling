//! The engine on a fake IBus daemon (a peer-to-peer D-Bus connection) with the loop of `grayling-app` over a fake host (the harness
//! brain: `ques` is completed with `tions about`, `tomor` with `row at`, `definately ` is a typo for `definitely`).
#![cfg(target_os = "linux")]

mod common;

use common::{CAPS_ALL, Rig, Seen, run};
use grayling_ibus::keys::{KEY_ESCAPE, KEY_RIGHT, KEY_TAB};

const CTX: &str = "/org/freedesktop/IBus/InputContext_1";
const CTX2: &str = "/org/freedesktop/IBus/InputContext_2";

async fn ready(r: &mut Rig, client: &str) -> String {
    let e = r.create_engine().await;
    r.set_caps(&e, CAPS_ALL).await;
    r.engine_call(&e, "Enable", &()).await;
    r.focus_in(&e, CTX, client).await;
    r.prog.set("", 0);
    r.send_surrounding(&e).await;
    e
}

fn has_pre(r: &Rig) -> bool {
    r.prog.preedit.is_some()
}

#[test]
fn grey_text_appears_and_tab_takes_the_word() {
    run(true, |mut r| async move {
        let e = ready(&mut r, "gtk3-im:gedit").await;
        r.type_str(&e, "Hello ques", 140).await;
        assert!(r.until(&e, 3000, has_pre).await, "the grey text shows; seen {:?}", r.seen);
        assert_eq!(r.prog.preedit.as_deref(), Some("tions about"));
        // The caret stays before it, and nothing is committed when the focus leaves.
        let pre = r
            .seen
            .iter()
            .rev()
            .find_map(|s| {
                if let Seen::Preedit { cursor, mode, visible, attrs, .. } = s {
                    Some((*cursor, *mode, *visible, attrs.clone()))
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!((pre.0, pre.1, pre.2), (0, 0, true));
        assert_eq!(pre.3[0].value, 0x7f7f7f);
        assert_eq!(pre.3.iter().map(|a| a.kind).collect::<Vec<_>>(), [2, 2]);
        // Tab is held, takes the word, and the text is what it should be.
        assert!(r.process_key(&e, KEY_TAB, 23, 0).await, "Tab is for the engine now");
        // Its release goes with it.
        assert!(r.process_key(&e, KEY_TAB, 23, grayling_ibus::keys::RELEASE).await);
        r.settle(&e, 200).await;
        assert!(r.prog.text().starts_with("Hello questions"), "{:?}", r.prog.text());
        assert!(!r.prog.text().contains('\t'));
        r.stop();
    });
}

#[test]
fn escape_hides_it_and_a_second_escape_goes_to_the_program() {
    run(true, |mut r| async move {
        let e = ready(&mut r, "gtk3-im:gedit").await;
        r.type_str(&e, "see you tomor", 140).await;
        assert!(r.until(&e, 3000, has_pre).await);
        assert!(r.process_key(&e, KEY_ESCAPE, 9, 0).await);
        r.process_key(&e, KEY_ESCAPE, 9, grayling_ibus::keys::RELEASE).await;
        r.settle(&e, 100).await;
        assert!(!has_pre(&r), "hidden: {:?}", r.seen);
        assert_eq!(r.prog.text(), "see you tomor");
        // Nothing shows now: Esc, Tab and → are the program's.
        for k in [KEY_ESCAPE, KEY_TAB, KEY_RIGHT] {
            assert!(!r.process_key(&e, k, 9, 0).await, "{k:#x} passes");
        }
        r.stop();
    });
}

#[test]
fn other_keys_pass_at_once_and_tab_with_nothing_showing_is_the_programs() {
    run(true, |mut r| async move {
        let e = ready(&mut r, "gtk3-im:gedit").await;
        assert!(!r.process_key(&e, KEY_TAB, 23, 0).await);
        assert!(!r.process_key(&e, 0x61, 38, 0).await);
        assert!(!r.process_key(&e, 0xff0d, 36, 0).await); // Return
        assert!(!r.process_key(&e, 0xff08, 22, 0).await); // BackSpace
        assert!(!r.process_key(&e, KEY_TAB, 23, 1).await); // Shift+Tab
        r.type_str(&e, "Hello ques", 140).await;
        assert!(r.until(&e, 3000, has_pre).await);
        // While it shows: Shift+Tab, Ctrl+Tab, Alt+Right and a letter still pass.
        assert!(!r.process_key(&e, KEY_TAB, 23, 1).await);
        assert!(!r.process_key(&e, KEY_TAB, 23, 4).await);
        assert!(!r.process_key(&e, KEY_RIGHT, 114, 8).await);
        r.stop();
    });
}

#[test]
fn a_letter_that_continues_the_grey_text_shortens_it_before_the_key_is_answered() {
    run(true, |mut r| async move {
        let e = ready(&mut r, "gtk3-im:gedit").await;
        r.type_str(&e, "Hello ques", 140).await;
        assert!(r.until(&e, 3000, has_pre).await);
        r.seen.clear();
        // "t" continues "tions about": the pre-edit is cut before the reply arrives.
        let handled = r.process_key(&e, 't' as u32, 28, 0).await;
        assert!(!handled);
        assert_eq!(
            r.seen.first(),
            Some(&Seen::Preedit {
                text: "ions about".into(),
                attrs: r.seen.iter().find_map(|s| if let Seen::Preedit { attrs, .. } = s { Some(attrs.clone()) } else { None }).unwrap(),
                cursor: 0,
                visible: true,
                mode: 0
            }),
            "{:?}",
            r.seen
        );
        // A letter that does not continue it hides it.
        r.seen.clear();
        let handled = r.process_key(&e, 'z' as u32, 52, 0).await;
        assert!(!handled);
        assert_eq!(r.seen.first(), Some(&Seen::HidePreedit), "{:?}", r.seen);
        r.stop();
    });
}

#[test]
fn password_pin_and_terminal_boxes_see_nothing() {
    for purpose in [8u32, 9, 10] {
        run(true, move |mut r| async move {
            let e = r.create_engine().await;
            r.set_caps(&e, CAPS_ALL).await;
            r.set_content_type(&e, purpose, 0).await;
            r.focus_in(&e, CTX, "gtk3-im:gedit").await;
            r.prog.set("", 0);
            r.send_surrounding(&e).await;
            r.type_str(&e, "Hello ques", 140).await;
            r.settle(&e, 600).await;
            assert!(!has_pre(&r), "purpose {purpose}");
            assert!(!r.seen.iter().any(|s| matches!(s, Seen::Preedit { .. } | Seen::Aux { .. } | Seen::Commit(_))), "{:?}", r.seen);
            assert!(!r.process_key(&e, KEY_TAB, 23, 0).await);
            assert_eq!(r.prog.text(), "Hello ques");
            r.stop();
        });
    }
}

#[test]
fn a_typo_is_fixed_with_the_right_characters_also_after_emoji_and_combining_letters() {
    for before in ["I definately ", "😀 cafe\u{301} ok definately ", "naïve 👩‍👩‍👧 definately "] {
        run(true, move |mut r| async move {
            let e = ready(&mut r, "gtk3-im:gedit").await;
            r.prog.set(before, before.chars().count());
            r.send_surrounding(&e).await;
            // The word is typed (its last space): the host says it is wrong.
            r.type_str(&e, "", 0).await;
            let ok = r.until(&e, 3000, |r| r.prog.aux.is_some()).await;
            assert!(ok, "the chip shows for {before:?}: {:?}", r.seen);
            assert_eq!(r.prog.aux.as_deref(), Some("definately → definitely  ⇥ Tab"));
            assert!(r.process_key(&e, KEY_TAB, 23, 0).await);
            r.settle(&e, 200).await;
            assert_eq!(r.prog.text(), before.replace("definately", "definitely"), "{:?}", r.seen);
            assert!(r.prog.aux.is_none(), "{:?}", r.seen);
            r.stop();
        });
    }
}

#[test]
fn the_focus_moves_between_contexts() {
    run(true, |mut r| async move {
        let e = ready(&mut r, "gtk3-im:gedit").await;
        r.type_str(&e, "Hello ques", 140).await;
        assert!(r.until(&e, 3000, has_pre).await);
        // The focus leaves: nothing is left showing and the keys are the program's.
        r.focus_out(&e, CTX).await;
        r.settle(&e, 100).await;
        assert!(!has_pre(&r));
        assert!(!r.process_key(&e, KEY_TAB, 23, 0).await);
        // It comes to another context (a fresh box) with other text: nothing shows for text the brain does not know.
        r.focus_in(&e, CTX2, "gtk3-im:gedit").await;
        r.prog.set("Nothing here", 12);
        r.send_surrounding(&e).await;
        r.settle(&e, 300).await;
        assert!(!has_pre(&r));
        r.stop();
    });
}

#[test]
fn two_contexts_do_not_mix() {
    run(true, |mut r| async move {
        let a = ready(&mut r, "gtk3-im:gedit").await;
        r.type_str(&a, "Hello ques", 140).await;
        assert!(r.until(&a, 3000, has_pre).await);
        // A second engine takes the focus (the daemon made one for another input context).
        let b = r.create_engine().await;
        r.set_caps(&b, CAPS_ALL).await;
        r.focus_out(&a, CTX).await;
        r.focus_in(&b, CTX2, "gtk3-im:firefox").await;
        r.prog.set("Other box", 9);
        r.send_surrounding(&b).await;
        r.settle(&b, 300).await;
        assert!(!has_pre(&r));
        // The first engine does not have the focus: its Tab is the program's.
        assert!(!r.process_key(&a, KEY_TAB, 23, 0).await);
        assert!(!r.process_key(&b, KEY_TAB, 23, 0).await);
        r.stop();
    });
}

#[test]
fn the_daemon_reads_the_properties_it_needs_and_the_factory_names_the_engine() {
    run(false, |mut r| async move {
        let e = r.create_engine().await;
        assert_eq!(e, "/org/freedesktop/IBus/Engine/1");
        let get = |name: &'static str| (grayling_ibus::service::ENGINE_IFACE, name);
        for name in ["FocusId", "ActiveSurroundingText"] {
            let reply = r.call(&e, "org.freedesktop.DBus.Properties", "Get", &get(name)).await.unwrap();
            let body = reply.body();
            let v: zbus::wire::Variant<'_> = body.deserialize().unwrap();
            assert!(matches!(v, zbus::wire::Variant::Bool(true)), "{name}: {v:?}");
        }
        // An engine that is not this one's cannot be made; a second one gets its own path.
        let bad = r.call(grayling_ibus::service::FACTORY_PATH, "org.freedesktop.IBus.Factory", "CreateEngine", &("pinyin",)).await;
        assert!(bad.is_err());
        let second = r.create_engine().await;
        assert_eq!(second, "/org/freedesktop/IBus/Engine/2");
        // What is not an IBusText is refused, with an error and no harm.
        let bad =
            r.call(&e, grayling_ibus::service::ENGINE_IFACE, "SetSurroundingText", &(zbus::wire::Variant::new(7u32), 0u32, 0u32)).await;
        assert!(bad.is_err());
        // The calls the engine has no use for are answered.
        for m in ["Enable", "Disable", "Reset", "PageUp", "PageDown", "CursorUp", "CursorDown", "FocusOut"] {
            r.engine_call(&e, m, &()).await;
        }
        r.engine_call(&e, "PropertyShow", &("grayling",)).await;
        r.engine_call(&e, "PropertyHide", &("grayling",)).await;
        r.engine_call(&e, "CandidateClicked", &(0u32, 1u32, 0u32)).await;
        r.engine_call(&e, "CancelHandWriting", &(0u32,)).await;
        r.stop();
    });
}

#[test]
fn dead_keys_and_compose_work_over_the_bus_and_in_a_password_box() {
    run(true, |mut r| async move {
        let e = ready(&mut r, "gtk3-im:gedit").await;
        r.prog.set("caf", 3);
        r.send_surrounding(&e).await;
        // dead_acute then e: the sequence is the pre-edit, and é is committed.
        assert!(r.process_key(&e, 0xfe51, 0, 0).await);
        assert_eq!(r.prog.preedit.as_deref(), Some("´"));
        assert!(r.process_key(&e, 0xfe51, 0, grayling_ibus::keys::RELEASE).await);
        assert!(r.process_key(&e, 'e' as u32, 26, 0).await);
        assert!(r.process_key(&e, 'e' as u32, 26, grayling_ibus::keys::RELEASE).await);
        assert_eq!(r.prog.text(), "café");
        assert_eq!(r.prog.preedit, None);
        // Compose: Multi_key ' a.
        r.send_surrounding(&e).await;
        for k in [0xff20u32, 0x27, 'a' as u32] {
            assert!(r.process_key(&e, k, 0, 0).await);
        }
        assert_eq!(r.prog.text(), "caféa".replace('a', "á").replace("cáfé", "café"));
        // In a password box too.
        r.set_content_type(&e, 8, 0).await;
        r.prog.set("", 0);
        for k in [0xfe50u32, 'a' as u32] {
            assert!(r.process_key(&e, k, 0, 0).await);
        }
        assert_eq!(r.prog.text(), "à");
        r.stop();
    });
}

#[test]
fn the_menu_is_registered_with_the_focus_and_its_items_write_the_settings() {
    run(false, |mut r| async move {
        let e = r.create_engine().await;
        r.focus_in(&e, CTX, "gtk3-im:gedit").await;
        assert!(r.seen.contains(&Seen::RegisterProps), "{:?}", r.seen);
        let file = r.dir.path().join("desktop.json");
        r.engine_call(&e, "PropertyActivate", &("grayling.learn", 0u32)).await;
        r.engine_call(&e, "PropertyActivate", &("grayling.enabled", 0u32)).await;
        r.drain();
        assert!(r.seen.iter().filter(|s| **s == Seen::UpdateProp).count() >= 2, "{:?}", r.seen);
        let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(written["learn"], false);
        assert_eq!(written["enabled"], false);
        // Pause for an hour, then again to end it.
        r.engine_call(&e, "PropertyActivate", &("grayling.pause", 1u32)).await;
        let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(written["paused_until"].as_u64().unwrap() > 0);
        // "Settings…" starts nothing when there is no program for it, and is answered.
        r.engine_call(&e, "PropertyActivate", &("grayling.settings", 0u32)).await;
        r.stop();
    });
}

#[test]
fn a_screen_reader_keeps_the_engine_quiet_and_tab_stays_tab_until_the_setting_is_on() {
    run(true, |mut r| async move {
        let e = ready(&mut r, "gtk3-im:gedit").await;
        // The accessibility bus says a screen reader runs (a11y.rs keeps this up; here the test is the bus).
        r.hub.set_screen_reader(true);
        r.settle(&e, 100).await;
        r.type_str(&e, "Hello ques", 140).await;
        r.settle(&e, 800).await;
        assert!(!has_pre(&r), "nothing shows while a screen reader runs; seen {:?}", r.seen);
        assert!(r.prog.aux.is_none());
        // Tab is not the engine's: the program gets it.
        assert!(!r.process_key(&e, KEY_TAB, 23, 0).await, "Tab passes");
        assert!(!r.process_key(&e, KEY_RIGHT, 106, 0).await, "→ passes");
        // The person allows suggestions with a screen reader: the next word shows, and Tab is held again.
        std::fs::write(r.dir.path().join("desktop.json"), r#"{"with_screen_reader": true}"#).unwrap();
        r.settle(&e, 1_600).await;
        r.prog.set("Hello que", 9);
        r.send_surrounding(&e).await;
        r.type_char(&e, 's').await;
        assert!(r.until(&e, 3000, has_pre).await, "the grey text shows with the setting on; seen {:?}", r.seen);
        assert!(r.process_key(&e, KEY_TAB, 23, 0).await, "Tab is for the engine again");
        // The screen reader goes: as before.
        r.hub.set_screen_reader(false);
        assert!(!r.hub.screen_reader());
        r.stop();
    });
}

#[test]
fn no_session_bus_and_no_property_is_no_screen_reader() {
    // The hub says false until told otherwise, and asking it costs no wait.
    let hub = grayling_ibus::hub::Hub::new(grayling_ibus::hub::Config::new(std::env::temp_dir().join("grayling-a11y-test.json")));
    assert!(!hub.screen_reader());
    let t = std::time::Instant::now();
    for _ in 0..1000 {
        let _ = hub.screen_reader();
    }
    assert!(t.elapsed() < std::time::Duration::from_millis(50));
}
