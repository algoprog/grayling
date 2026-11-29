//! A property test over random event sequences: after every event, the hotkeys held are exactly what the suggester would take (and only
//! while something is drawn), and none while the box must be left alone, nothing is read or shown, or the host is gone.

use grayling_app::fake::{Rig, answer};
use grayling_app::link::NoAnswer;
use grayling_app::run::keys_to_arm;
use grayling_app::system::{App, Key};
use grayling_typing::types::{Answer, Fix};
use serde_json::json;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len() as u64) as usize]
    }
}

/// What the test knows about the world, kept by itself (not read from the loop).
#[derive(Default)]
struct Model {
    has_box: bool,
    secure: bool,
    composing: bool,
    class: bool,
    app: usize,
    claimed: bool,
    paused: bool,
    off: bool,
    asleep: bool,
    host_down: bool,
    no_permission: bool,
    hung: bool,
    empty: bool,
    /// A screen reader runs, and the person allows suggestions then (`with_screen_reader`).
    sr: bool,
    sr_allowed: bool,
}

impl Model {
    /// A screen reader runs and the setting is off: the loop is as paused.
    fn quiet(&self) -> bool {
        self.sr && !self.sr_allowed
    }
}

const APPS: [(&str, bool); 5] = [
    ("com.apple.TextEdit", false),
    ("com.apple.Terminal", true),
    ("org.mozilla.firefox", false),
    ("com.agilebits.onepassword7", true),
    ("com.microsoft.VSCode", true),
];

fn words(r: &mut Rng) -> &'static str {
    const W: [&str; 9] = ["orld", "ello", "the", "and", "ing", " and", "x", "ation", "s"];
    W[r.below(W.len() as u64) as usize]
}

/// Turns a disruption off (the world mends).
fn mend(rig: &mut Rig, m: &mut Model, rng: &mut Rng, claim: &grayling_protocol::App) -> Option<String> {
    let mut on: Vec<&str> = Vec::new();
    for (name, v) in [
        ("secure", m.secure),
        ("class", m.class),
        ("composing", m.composing),
        ("claimed", m.claimed),
        ("paused", m.paused),
        ("off", m.off),
        ("asleep", m.asleep),
        ("host", m.host_down),
        ("permission", m.no_permission),
        ("hung", m.hung),
    ] {
        if v {
            on.push(name);
        }
    }
    if on.is_empty() {
        return None;
    }
    let name = *rng.pick(&on);
    match name {
        "secure" => {
            m.secure = false;
            rig.sys.set_secure(false);
        }
        "class" => {
            m.class = false;
            rig.sys.set_classes(&[]);
        }
        "composing" => {
            m.composing = false;
            rig.sys.set_composing(false);
        }
        "claimed" => {
            m.claimed = false;
            rig.link.set_claims(vec![]);
        }
        "paused" => {
            m.paused = false;
            rig.change_settings(json!({ "paused_until": 0 }));
        }
        "off" => {
            m.off = false;
            rig.change_settings(json!({ "enabled": true }));
        }
        "asleep" => {
            m.asleep = false;
            // The wake-up is a focus: a box of its own, with nothing of the one before.
            (m.has_box, m.secure, m.class, m.composing) = (true, false, false, false);
            rig.sys.focus(App::bundle(APPS[m.app].0, "x"), 1, "Hello w");
        }
        "host" => {
            m.host_down = false;
            rig.link.host(true);
        }
        "permission" => {
            m.no_permission = false;
            rig.sys.set_permission(true);
        }
        _ => {
            m.hung = false;
            rig.sys.unhang();
        }
    }
    let _ = claim;
    Some(format!("mend {name}"))
}

fn run(seed: u64, steps: usize, accept: &str) -> (usize, usize, usize) {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = Rig::new(dir.path());
    if accept != "tab" {
        rig.change_settings(json!({ "accept": accept }));
    }
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut m = Model { empty: true, has_box: true, ..Model::default() };
    let claim = grayling_protocol::App { bundle: Some("org.mozilla.firefox".into()), exe: None, wm_class: None };
    let mut log: Vec<String> = Vec::new();
    let (mut held, mut idle, mut quiet_steps) = (0, 0, 0);
    rig.sys.focus(App::bundle(APPS[0].0, "x"), 1, "Hello w");
    rig.advance(20);
    for step in 0..steps {
        if rng.below(100) < 35
            && let Some(w) = mend(&mut rig, &mut m, &mut rng, &claim)
        {
            log.push(w);
        }
        let a = rng.below(100);
        let (quiet_before, reads_before, asks_before) = (m.quiet(), rig.sys.reads(), rig.link.asks().len());
        let what: String = match a {
            0..=29 => {
                let c = *rng.pick(&['a', 'b', 'e', 'o', ' ', ' ', 'r', 'l', '.', 't', 'h']);
                rig.sys.type_char(c);
                m.asleep = false;
                m.empty = false;
                format!("type {c:?}")
            }
            30..=34 => {
                rig.sys.backspace();
                m.asleep = false;
                "backspace".into()
            }
            35..=36 => {
                rig.sys.paste("pasted words here");
                m.asleep = false;
                m.empty = false;
                "paste".into()
            }
            37..=41 => {
                let id = rng.below(3) + 1;
                // Mostly ordinary programs.
                let app = if rng.below(4) == 0 { rng.below(APPS.len() as u64) as usize } else { *rng.pick(&[0usize, 2]) };
                rig.sys.focus(App::bundle(APPS[app].0, "x"), id, "Hello w");
                m.has_box = true;
                m.secure = false;
                m.class = false;
                m.composing = false;
                m.app = app;
                m.asleep = false;
                m.empty = false;
                format!("focus {id} {}", APPS[app].0)
            }
            42 => {
                rig.sys.blur();
                m.has_box = false;
                "blur".into()
            }
            43 => {
                rig.sys.sleep();
                m.asleep = true;
                "sleep".into()
            }
            44..=45 => {
                m.secure = true;
                rig.sys.set_secure(true);
                m.asleep = false;
                "secure".into()
            }
            46 => {
                m.class = true;
                rig.sys.set_classes(&["grayling-box"]);
                "class".into()
            }
            47..=58 => {
                let k = *rng.pick(&[Key::Tab, Key::Right, Key::Escape, Key::CtrlSpace]);
                // A key that is not held reaches the program, which changes its box: that wakes the loop.
                if !rig.sys.armed().contains(&k) && matches!(k, Key::Tab | Key::Right) {
                    m.asleep = false;
                }
                rig.sys.press(k);
                format!("press {k:?}")
            }
            59..=83 => {
                if let Some((id, ..)) = rig.link.last_ask() {
                    let r = rng.below(8);
                    match r {
                        0 => rig.link.answer_none(id, NoAnswer::Failed),
                        1 => rig.link.answer(
                            id,
                            Answer {
                                show: false,
                                fix: Some(Fix {
                                    back: 1 + rng.below(6) as i64,
                                    typed: "x".into(),
                                    word: "y".into(),
                                    conf: 0.9,
                                    open: false,
                                }),
                                ..answer("", "")
                            },
                        ),
                        _ => rig.link.answer(id, answer(words(&mut rng), if rng.below(2) == 0 { " and" } else { "" })),
                    }
                    format!("answer {r}")
                } else {
                    "no ask".into()
                }
            }
            84 => {
                m.host_down = true;
                rig.link.host(false);
                "host down".into()
            }
            85 => {
                let until = rig.clock_wall() + 200 + rng.below(3000);
                rig.change_settings(json!({ "paused_until": until }));
                m.paused = true;
                "pause".into()
            }
            86 => {
                m.off = true;
                rig.change_settings(json!({ "enabled": false }));
                "off".into()
            }
            87..=89 => {
                let at = rng.below(12) as usize;
                rig.sys.set_caret(at);
                m.asleep = false;
                format!("caret {at}")
            }
            90 => {
                m.hung = true;
                rig.sys.hang(300, rng.below(2) == 0);
                "hang".into()
            }
            91 => {
                m.claimed = true;
                rig.link.set_claims(vec![claim.clone()]);
                "claims".into()
            }
            92 => {
                m.no_permission = true;
                rig.sys.set_permission(false);
                "no permission".into()
            }
            93 => {
                m.composing = true;
                rig.sys.set_composing(true);
                m.asleep = false;
                "composing".into()
            }
            94..=95 => {
                m.sr = !m.sr;
                rig.sys.set_screen_reader(m.sr);
                // The loop is told at the next focus event (the box stays as it is).
                rig.sys.refocus();
                m.asleep = false;
                format!("screen reader {}", m.sr)
            }
            96 => {
                m.sr_allowed = !m.sr_allowed;
                rig.change_settings(json!({ "with_screen_reader": m.sr_allowed }));
                format!("with_screen_reader {}", m.sr_allowed)
            }
            _ => "wait".into(),
        };
        log.push(what);
        // What needs a read is found within 8 ms (the reads are merged); what the loop is told of directly is done at once.
        let at_once = matches!(a, 42 | 43 | 84..=86 | 91 | 92);
        let ms = *rng.pick(&[0u64, 1, 5, 9, 40, 120, 400]);
        rig.advance(if at_once { ms } else { ms.max(9) });
        // A pause that has ended by itself.
        if m.paused && rig.looper.settings().paused_until <= rig.clock_wall() {
            m.paused = false;
        }
        check(&rig, &m, accept, seed, step, &log);
        // While a screen reader runs and the setting is off nothing is read or asked, from the step before to this one.
        if quiet_before && m.quiet() {
            assert_eq!(
                rig.sys.reads(),
                reads_before,
                "a read while a screen reader runs: seed {seed} step {step} {:?}",
                &log[log.len().saturating_sub(8)..]
            );
            assert_eq!(rig.link.asks().len(), asks_before, "asked while a screen reader runs: seed {seed} step {step}");
            quiet_steps += 1;
        }
        if m.sr && rig.looper.settings().with_screen_reader {
            assert!(!rig.looper.screen_reader().quiet, "quiet with the setting on: seed {seed} step {step}");
        }
        if rig.sys.armed().is_empty() {
            idle += 1;
        } else {
            held += 1;
        }
    }
    (held, idle, quiet_steps)
}

fn check(rig: &Rig, m: &Model, accept: &str, seed: u64, step: usize, log: &[String]) {
    let ctx = || format!("seed {seed} step {step} accept {accept}: {:?}", &log[log.len().saturating_sub(8)..]);
    let armed = rig.sys.armed();
    // What the system holds is what the loop says it holds.
    assert_eq!(armed, rig.looper.armed(), "{}", ctx());
    let a = rig.looper.settings().accept;
    // Exactly what the suggester takes, while something is drawn; nothing else.
    let want = if rig.sys.shown().is_empty() { vec![] } else { keys_to_arm(rig.looper.suggester(), a) };
    assert_eq!(armed, want, "{}", ctx());
    // Never a key that the setting does not use.
    for k in &armed {
        match (accept, k) {
            ("tab", Key::CtrlSpace) | ("right", Key::Tab | Key::CtrlSpace) | ("ctrl+space", Key::Tab) => panic!("{k:?} held: {}", ctx()),
            _ => {}
        }
    }
    // Nothing is held, drawn or asked where nothing must be.
    let (terminal_like, _) = (APPS[m.app].1, 0);
    let alone = !m.has_box
        || m.secure
        || m.class
        || m.composing
        || m.claimed && APPS[m.app].0 == "org.mozilla.firefox"
        || terminal_like
        || m.paused
        || m.off
        || m.asleep
        || m.no_permission
        || m.quiet();
    if alone || m.host_down {
        assert!(rig.sys.shown().is_empty(), "drawn where nothing may be: {}", ctx());
        assert!(armed.is_empty(), "keys held where nothing may be: {}", ctx());
    }
    // The suggester's own idea: a key it would not take is never held.
    for k in &armed {
        let t = grayling_app::run::suggester_key(a, *k).unwrap_or_else(|| panic!("{k:?} is no key of the setting: {}", ctx()));
        assert!(rig.looper.suggester().takes(t), "{k:?} held but not taken: {}", ctx());
    }
}

#[test]
fn hotkeys_are_armed_exactly_while_there_is_something_for_them_to_do() {
    let (mut held, mut idle, mut quiet) = (0, 0, 0);
    for (i, accept) in ["tab", "right", "ctrl+space"].iter().enumerate() {
        for seed in 0..50u64 {
            let (h, d, q) = run(seed + 1000 * i as u64, 70, accept);
            held += h;
            idle += d;
            quiet += q;
        }
    }
    // The sequences do reach both kinds of state.
    eprintln!("held {held}, idle {idle}, quiet for a screen reader {quiet}");
    assert!(held > 150 && idle > 150, "held {held}, idle {idle}");
    assert!(quiet > 100, "the sequences reach the state 'a screen reader runs': {quiet}");
}
