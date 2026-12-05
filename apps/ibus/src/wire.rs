//! IBus's serialised objects (`IBusSerializable`), by hand, as D-Bus values.
//!
//! libibus sends every object as a variant `v` that holds a structure: the type name, an `a{sv}` of attachments (always empty here), then
//! the object's own fields, in the order of its `serialize` function in `src/ibus*.c` (IBus 1.5.29 to 1.5.35; a field is only ever added
//! at the end, so older readers still read what is written here):
//!
//! | Object | Signature of the structure |
//! |---|---|
//! | `IBusText` | `(sa{sv}sv)`: the text, an `IBusAttrList` |
//! | `IBusAttrList` | `(sa{sv}av)`: `IBusAttribute`s, each in a variant |
//! | `IBusAttribute` | `(sa{sv}uuuu)`: type, value, start, end (in characters, not bytes) |
//! | `IBusProperty` | `(sa{sv}suvsvbbuvv)`: key, type, label (`IBusText`), icon, tooltip (`IBusText`), sensitive, visible, state, sub-properties (`IBusPropList`), symbol (`IBusText`) |
//! | `IBusPropList` | `(sa{sv}av)`: `IBusProperty`s |
//! | `IBusEngineDesc` | `(sa{sv}ssssssssussssssss)` (see [`EngineDesc`]) |
//! | `IBusComponent` | `(sa{sv}ssssssssavav)`: observed paths, engine descriptions |
//!
//! `tests/wire.rs` compares the bytes of each with what the real libibus makes (`tests/golden/wire.json`, written by
//! `tools/golden/ibus_wire.py`).
//!
//! Nothing here touches the bus: these are pure functions from what to show to the value that goes in a signal.

use std::collections::HashMap;
pub use zbus::wire::Variant;
use zbus::wire::{Signature, Structure};

/// `IBusAttrType`.
pub const ATTR_UNDERLINE: u32 = 1;
pub const ATTR_FOREGROUND: u32 = 2;
pub const ATTR_BACKGROUND: u32 = 3;
/// New in IBus 1.5.33: the value says what the text is for ([`PREEDIT_PREDICTION`]) and the desktop decides how it looks.
pub const ATTR_HINT: u32 = 4;
/// `IBusAttrPreedit`.
pub const PREEDIT_PREDICTION: u32 = 3;
/// `IBusAttrUnderline`.
pub const UNDERLINE_NONE: u32 = 0;
pub const UNDERLINE_SINGLE: u32 = 1;

/// `IBusPreeditFocusMode`: what a client does with the pre-edit text when the focus leaves.
pub const PREEDIT_CLEAR: u32 = 0;
pub const PREEDIT_COMMIT: u32 = 1;

/// `IBusPropType`.
pub const PROP_NORMAL: u32 = 0;
pub const PROP_TOGGLE: u32 = 1;
pub const PROP_RADIO: u32 = 2;
pub const PROP_MENU: u32 = 3;
pub const PROP_SEPARATOR: u32 = 4;
/// `IBusPropState`.
pub const STATE_UNCHECKED: u32 = 0;
pub const STATE_CHECKED: u32 = 1;

/// A styled stretch of an `IBusText`, in characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attr {
    pub kind: u32,
    pub value: u32,
    pub start: u32,
    pub end: u32,
}

impl Attr {
    pub fn foreground(rgb: u32, start: u32, end: u32) -> Attr {
        Attr { kind: ATTR_FOREGROUND, value: rgb & 0xff_ffff, start, end }
    }

    /// A single underline.
    pub fn underline(start: u32, end: u32) -> Attr {
        Attr { kind: ATTR_UNDERLINE, value: UNDERLINE_SINGLE, start, end }
    }

    pub fn hint(value: u32, start: u32, end: u32) -> Attr {
        Attr { kind: ATTR_HINT, value, start, end }
    }
}

type Attachments = HashMap<String, Variant<'static>>;

fn name_and_attachments(name: &str) -> (String, Attachments) {
    (name.to_string(), Attachments::new())
}

/// An `IBusAttribute`.
fn attribute(a: &Attr) -> Variant<'static> {
    let (n, d) = name_and_attachments("IBusAttribute");
    Variant::new((n, d, a.kind, a.value, a.start, a.end))
}

/// An `IBusAttrList`.
pub fn attr_list(attrs: &[Attr]) -> Variant<'static> {
    let (n, d) = name_and_attachments("IBusAttrList");
    let items: Vec<Variant<'static>> = attrs.iter().map(|a| attribute(a)).collect();
    Variant::new((n, d, items))
}

/// An `IBusText`: the structure itself (what a `v` holds).
pub fn text(s: &str, attrs: &[Attr]) -> Variant<'static> {
    let (n, d) = name_and_attachments("IBusText");
    Variant::new((n, d, s.to_string(), attr_list(attrs)))
}

/// An `IBusText` as the `v` argument of a signal (a `Variant` is a `v` where it is put in a tuple or an array: no more wrapping).
pub fn text_arg(s: &str, attrs: &[Attr]) -> Variant<'static> {
    text(s, attrs)
}

/// What a property is, as the panel draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    pub key: String,
    pub kind: u32,
    pub label: String,
    pub icon: String,
    pub tooltip: String,
    pub sensitive: bool,
    pub visible: bool,
    pub state: u32,
    pub sub: Vec<Prop>,
    pub symbol: String,
}

impl Prop {
    pub fn new(key: &str, kind: u32, label: &str) -> Prop {
        Prop {
            key: key.to_string(),
            kind,
            label: label.to_string(),
            icon: String::new(),
            tooltip: String::new(),
            sensitive: true,
            visible: true,
            state: STATE_UNCHECKED,
            sub: Vec::new(),
            symbol: String::new(),
        }
    }
}

/// An `IBusProperty`.
pub fn property(p: &Prop) -> Variant<'static> {
    let (n, d) = name_and_attachments("IBusProperty");
    Variant::new((
        n,
        d,
        p.key.clone(),
        p.kind,
        text(&p.label, &[]),
        p.icon.clone(),
        text(&p.tooltip, &[]),
        p.sensitive,
        p.visible,
        p.state,
        prop_list(&p.sub),
        text(&p.symbol, &[]),
    ))
}

/// An `IBusPropList`.
pub fn prop_list(props: &[Prop]) -> Variant<'static> {
    let (n, d) = name_and_attachments("IBusPropList");
    let items: Vec<Variant<'static>> = props.iter().map(|p| property(p)).collect();
    Variant::new((n, d, items))
}

/// An engine, as the component file says it (`<engine>`).
#[derive(Debug, Clone, PartialEq)]
pub struct EngineDesc {
    pub name: String,
    pub longname: String,
    pub description: String,
    pub language: String,
    pub license: String,
    pub author: String,
    pub icon: String,
    pub layout: String,
    pub rank: u32,
    pub hotkeys: String,
    pub symbol: String,
    pub setup: String,
    pub layout_variant: String,
    pub layout_option: String,
    pub version: String,
    pub textdomain: String,
    pub icon_prop_key: String,
}

/// An `IBusEngineDesc`.
pub fn engine_desc(e: &EngineDesc) -> Variant<'static> {
    let (n, d) = name_and_attachments("IBusEngineDesc");
    let mut b = Structure::builder().add_field(n).add_field(d);
    for s in [&e.name, &e.longname, &e.description, &e.language, &e.license, &e.author, &e.icon, &e.layout] {
        b = b.add_field(s.clone());
    }
    b = b.add_field(e.rank);
    for s in [&e.hotkeys, &e.symbol, &e.setup, &e.layout_variant, &e.layout_option, &e.version, &e.textdomain, &e.icon_prop_key] {
        b = b.add_field(s.clone());
    }
    Variant::Structure(b.build().expect("a structure of fields"))
}

/// What the component says about itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    pub name: String,
    pub description: String,
    pub version: String,
    pub license: String,
    pub author: String,
    pub homepage: String,
    pub exec: String,
    pub textdomain: String,
    pub engines: Vec<EngineDesc>,
}

/// An `IBusComponent`.
pub fn component(c: &Component) -> Variant<'static> {
    let (n, d) = name_and_attachments("IBusComponent");
    let observed: Vec<Variant<'static>> = Vec::new();
    let engines: Vec<Variant<'static>> = c.engines.iter().map(|e| engine_desc(e)).collect();
    Variant::new((
        n,
        d,
        c.name.clone(),
        c.description.clone(),
        c.version.clone(),
        c.license.clone(),
        c.author.clone(),
        c.homepage.clone(),
        c.exec.clone(),
        c.textdomain.clone(),
        observed,
        engines,
    ))
}

// ---- reading what the daemon sends

/// The text of an `IBusText` (what `SetSurroundingText` carries), whether it is given as the `v` or as the structure itself. `None` when
/// it is not one.
pub fn read_text(v: &Variant<'_>) -> Option<String> {
    let mut v = v;
    while let Variant::Variant(inner) = v {
        v = inner;
    }
    let Variant::Structure(s) = v else { return None };
    let f = s.fields();
    match (f.first(), f.get(2)) {
        (Some(Variant::Str(name)), Some(Variant::Str(t))) if name.as_str() == "IBusText" => Some(t.as_str().to_string()),
        _ => None,
    }
}

/// The signature of a value, for tests and logs.
pub fn signature_of(v: &Variant<'_>) -> Signature {
    v.value_signature().clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_are_those_of_libibus() {
        assert_eq!(text("a", &[]).value_signature().to_string(), "(sa{sv}sv)");
        assert_eq!(attr_list(&[]).value_signature().to_string(), "(sa{sv}av)");
        assert_eq!(attribute(&Attr::foreground(0x7f7f7f, 0, 1)).value_signature().to_string(), "(sa{sv}uuuu)");
        assert_eq!(property(&Prop::new("k", PROP_NORMAL, "l")).value_signature().to_string(), "(sa{sv}suvsvbbuvv)");
        assert_eq!(prop_list(&[]).value_signature().to_string(), "(sa{sv}av)");
        let e = EngineDesc {
            name: "n".into(),
            longname: String::new(),
            description: String::new(),
            language: String::new(),
            license: String::new(),
            author: String::new(),
            icon: String::new(),
            layout: String::new(),
            rank: 0,
            hotkeys: String::new(),
            symbol: String::new(),
            setup: String::new(),
            layout_variant: String::new(),
            layout_option: String::new(),
            version: String::new(),
            textdomain: String::new(),
            icon_prop_key: String::new(),
        };
        assert_eq!(engine_desc(&e).value_signature().to_string(), "(sa{sv}ssssssssussssssss)");
        let c = Component {
            name: String::new(),
            description: String::new(),
            version: String::new(),
            license: String::new(),
            author: String::new(),
            homepage: String::new(),
            exec: String::new(),
            textdomain: String::new(),
            engines: vec![e],
        };
        assert_eq!(component(&c).value_signature().to_string(), "(sa{sv}ssssssssavav)");
    }

    #[test]
    fn a_text_is_read_back() {
        let v = text_arg("héllo", &[Attr::foreground(0x7f7f7f, 0, 3)]);
        assert_eq!(read_text(&v).as_deref(), Some("héllo"));
        assert_eq!(read_text(&text("x", &[])).as_deref(), Some("x"));
        assert_eq!(read_text(&Variant::new(7u32)), None);
        assert_eq!(read_text(&Variant::new(("IBusAttrList".to_string(), 1u32, 2u32))), None);
    }
}
