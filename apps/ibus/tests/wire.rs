//! The bytes of every object the engine sends, against what the real libibus and GDBus put on the wire (`tests/golden/wire.json`, made by
//! `tools/golden/ibus_wire.py` with libibus 1.5.35; 1.5.29 gives the same bytes for all but the hint attribute, which it refuses).
#![cfg(target_os = "linux")]

use grayling_ibus::hub::{GREY_NEXT, GREY_WORD, chip_text, preedit_of};
use grayling_ibus::wire::{self, Attr, Prop};
use zbus::wire::Endian;
use zbus::wire::serialized::Context;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn encode<T: serde::Serialize + zbus::wire::DynamicType>(body: &T) -> String {
    let data = zbus::wire::to_bytes(Context::new(Endian::Little, 0), body).expect("the body encodes");
    hex(data.bytes())
}

struct Golden {
    entries: Vec<(String, String, String)>,
}

fn golden() -> Golden {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/wire.json")).expect("the golden file");
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let entries = v["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (e["name"].as_str().unwrap().to_string(), e["signature"].as_str().unwrap().to_string(), e["body"].as_str().unwrap().to_string())
        })
        .collect();
    Golden { entries }
}

impl Golden {
    fn check(&self, name: &str, signature: &str, mine: String) {
        let (_, sig, body) = self.entries.iter().find(|e| e.0 == name).unwrap_or_else(|| panic!("no golden entry {name}"));
        assert_eq!(sig, signature, "{name}: signature");
        assert_eq!(&mine, body, "{name}: bytes");
    }
}

/// `Prop`s of the menu, as the golden script makes them.
fn menu() -> Prop {
    let mut enabled = Prop::new("grayling.enabled", wire::PROP_TOGGLE, "Suggestions");
    enabled.state = wire::STATE_CHECKED;
    let mut pause = Prop::new("grayling.pause", wire::PROP_TOGGLE, "Pause for an hour");
    pause.sensitive = false;
    let mut learn = Prop::new("grayling.learn", wire::PROP_TOGGLE, "Learning");
    learn.state = wire::STATE_CHECKED;
    let sep = Prop::new("grayling.separator", wire::PROP_SEPARATOR, "");
    let settings = Prop::new("grayling.settings", wire::PROP_NORMAL, "Settings…");
    let mut top = Prop::new("grayling", wire::PROP_MENU, "Grayling");
    top.tooltip = "Grayling: suggestions as you type".into();
    top.symbol = "G".into();
    top.sub = vec![enabled, pause, learn, sep, settings];
    top
}

#[test]
fn texts_attributes_and_the_signals_that_carry_them() {
    let g = golden();
    g.check("commit_text", "(v)", encode(&(wire::text_arg("héllo 😀 w", &[]),)));
    g.check("empty_text", "(v)", encode(&(wire::text_arg("", &[]),)));
    g.check("aux_chip", "(vb)", encode(&(wire::text_arg("Tab ⇥ definitely", &[]), true)));
    let grey = [Attr::foreground(GREY_WORD, 0, 5), Attr::foreground(GREY_NEXT, 5, 10)];
    g.check("preedit_grey", "(vubu)", encode(&(wire::text_arg("tions next", &grey), 0u32, true, wire::PREEDIT_CLEAR)));
    let with_hint = [grey[0], grey[1], Attr::hint(wire::PREEDIT_PREDICTION, 0, 10)];
    g.check("preedit_grey_with_hint", "(vubu)", encode(&(wire::text_arg("tions next", &with_hint), 0u32, true, wire::PREEDIT_CLEAR)));
}

#[test]
fn what_the_hub_makes_of_a_suggestion_is_what_the_golden_says() {
    // "tions" then " next": the word in grey, the next word lighter, the hint over both on IBus 1.5.33 and later.
    let (text, attrs) = preedit_of("tions", " next", false);
    assert_eq!(text, "tions next");
    assert_eq!(attrs, [Attr::foreground(0x7f7f7f, 0, 5), Attr::foreground(0xa8a8a8, 5, 10)]);
    let (_, attrs) = preedit_of("tions", " next", true);
    assert_eq!(attrs.len(), 3);
    assert_eq!(attrs[2], Attr { kind: wire::ATTR_HINT, value: wire::PREEDIT_PREDICTION, start: 0, end: 10 });
    assert_eq!(chip_text(grayling_app::settings::Accept::Tab, "definately", "definitely"), "definately → definitely  ⇥ Tab");
}

#[test]
fn the_menu_and_its_updates() {
    let g = golden();
    g.check("register_properties", "(v)", encode(&(wire::prop_list(&[menu()]),)));
    g.check("update_property", "(v)", encode(&(wire::property(&menu()),)));
}

#[test]
fn the_engine_and_the_component() {
    let g = golden();
    let (mut comp, mut desc) = grayling_ibus::setup::component_wire();
    // The version the golden bytes were made with.
    for v in [&mut comp.version, &mut comp.engines[0].version, &mut desc.version] {
        *v = "0.1.0".into();
    }
    g.check("engine_desc", "(v)", encode(&(wire::engine_desc(&desc),)));
    g.check("component", "(v)", encode(&(wire::component(&comp),)));
}
