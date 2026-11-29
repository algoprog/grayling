//! Random typing with a fake engine: whatever the person types, the engine says (right, wrong, late, never, with fixes that point into
//! the middle of a character) and the program does, the suggester never panics, every offset it tells is on a character boundary of
//! the text it is about, at most one request is out, and the counts add up. The text has letters of other scripts, emoji, combining
//! marks, and the white space JavaScript and Unicode do not agree on.
mod common;

use common::*;
use grayling_typing::controller::Suggester;
use grayling_typing::logic::*;
use grayling_typing::types::*;
use grayling_typing::{Context, Effect, Key};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n.max(1)
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn pick<'a, T>(&mut self, a: &'a [T]) -> &'a T {
        &a[self.below(a.len())]
    }
}

const FRAGS: &[&str] = &[
    "teh ",
    "recieve ",
    "hello ",
    "wor",
    "ld",
    ".",
    ",",
    " ",
    "  ",
    "\n",
    "\r\n",
    "(",
    ")",
    "\"",
    "don't",
    "don’t",
    "a",
    "the cat",
    "é",
    "日本語 ",
    "😀",
    "naïve ",
    "Ω",
    "'",
    "\u{feff}",
    "\u{301}",
    "e\u{301}",
    "x",
    "teh",
    "th",
    "😀😀",
    "ça va ",
    "@src/ma",
    "https://exa",
    "/co",
    "1234",
    "…",
    "\t",
];

const WORDS: &[&str] = &["hello", "world", "the", "récif", "日本語", "naïve", "😀", "x", "e\u{301}", "ça", "Ωmega", "don't", ""];

fn text_check(what: &str, text: &str, start: usize, end: usize) {
    assert!(start <= end && end <= text.len(), "{what}: {start}..{end} is not in a text of {} bytes: {text:?}", text.len());
    assert!(
        text.is_char_boundary(start) && text.is_char_boundary(end),
        "{what}: {start}..{end} is not on character boundaries of {text:?}"
    );
}

fn utf16_len(s: &str) -> i64 {
    s.chars().map(|c| c.len_utf16() as i64).sum()
}

/// What the fake engine says to a request: a number made of the request and a random state.
fn engine(rng: &mut Rng, req: &Request) -> Option<Answer> {
    if rng.chance(8) {
        return None;
    }
    let word = rng.pick(WORDS).to_string();
    let next = format!(" {}", rng.pick(WORDS));
    let mut a = Answer {
        word,
        next,
        conf: (rng.below(95) as f64 + 3.0) / 100.0,
        conf_next: 0.4,
        show: rng.chance(70),
        show_next: rng.chance(50),
        plan: [Some(Plan::Mix), Some(Plan::Llm), Some(Plan::Slm), None][rng.below(4)],
        ..Answer::default()
    };
    if rng.chance(65) {
        // A fix about the last word of the text: sometimes right, sometimes pointing anywhere.
        let w: String = req.text.chars().rev().take_while(|c| is_word(*c)).collect::<Vec<_>>().into_iter().rev().collect();
        let (typed, back) = match rng.below(8) {
            0 | 1 | 5 | 6 => (w.clone(), utf16_len(&w)),
            7 => (w.clone(), utf16_len(&w) + rng.below(3) as i64),
            2 => (
                format!("{w}{}", req.after.as_deref().unwrap_or("").chars().take_while(|c| is_word(*c)).collect::<String>()),
                utf16_len(&w),
            ),
            3 => (rng.pick(WORDS).to_string(), rng.below(12) as i64),
            _ => (w.clone(), -(rng.below(3) as i64)),
        };
        a.fix = Some(Fix { back, typed, word: format!("{}s", rng.pick(WORDS)), conf: 0.9, open: rng.chance(30) });
    }
    Some(a)
}

#[derive(Default, Debug)]
struct Seen {
    replaces: usize,
    inserts: usize,
    marks: usize,
    mid: usize,
    asks: usize,
    judged: usize,
    cancels: usize,
}

fn run(seed: u64, seen: &mut Seen) {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let place = *rng.pick(&[Place::Chat, Place::Docs, Place::Notes, Place::Other]);
    let gate = Gate { mid_text: rng.chance(70), fix_typos: rng.chance(80), ..Gate::ON };
    let mut t = Rig::new("", gate);
    t.s = Suggester::new(place, "p");
    t.s.set_gate(gate);
    t.s.set_context(Context { reply: Some("r".into()), doc: Some("d".repeat(2500)), ..Context::default() });
    t.s.set_rest(40);
    t.b.type_str(&format!("{}{}", rng.pick(FRAGS), rng.pick(FRAGS)));
    t.sync();
    for _ in 0..150 {
        match rng.below(100) {
            0..=29 => {
                let t_ = rng.pick(FRAGS).to_string();
                t.type_str(&t_);
            }
            30..=49 => t.settle(rng.pick(&[1, 5, 29, 31, 45, 80, 130, 520, 3100]).to_owned()),
            50..=58 => {
                // Answer a request the program was holding, maybe an old one.
                if !t.open.is_empty() {
                    let i = rng.below(t.open.len());
                    let req = &t.sent[t.ids.iter().position(|&id| id == t.open[i]).unwrap()].clone();
                    let a = engine(&mut rng, req);
                    t.answer(a, Some(i));
                }
            }
            59..=66 => {
                tab(&mut t);
            }
            67 => {
                right(&mut t);
            }
            68..=71 => {
                esc(&mut t);
            }
            72..=77 => {
                if t.b.caret > 0 {
                    t.back();
                }
            }
            78..=83 => {
                let mut n = rng.below(t.b.text.len() + 1);
                while !t.b.text.is_char_boundary(n) {
                    n -= 1;
                }
                t.move_to(n);
            }
            84..=86 => t.accept(),
            87 => t.keep(),
            88 => {
                t.b.focused = false;
                t.sync();
                t.b.focused = true;
                t.sync();
            }
            89..=90 => {
                let len = t.b.text.len();
                let mut a = rng.below(len + 1);
                while !t.b.text.is_char_boundary(a) {
                    a -= 1;
                }
                let mut z = (a + rng.below(10)).min(len);
                while !t.b.text.is_char_boundary(z) {
                    z -= 1;
                }
                t.b.selection = Some((a, z));
                t.sync();
                t.b.selection = None;
                t.sync();
            }
            91 => {
                t.b.composing = !t.b.composing;
                t.sync();
            }
            92 => t.b.replace_fails = !t.b.replace_fails,
            93 => {
                let g = Gate { mid_text: rng.chance(60), fix_typos: rng.chance(60), enabled: rng.chance(90), ..Gate::ON };
                t.set_gate(g);
                t.sync();
            }
            94 => t.reset(),
            95 => t.clock += 3500,
            96 => {
                // A paste.
                let p = format!("{} {}", rng.pick(FRAGS), rng.pick(FRAGS));
                t.b.type_str(&p);
                t.sync();
            }
            _ => t.sync(),
        }
        // Engine requests that nobody holds are answered at random too (a delayed answer to a stale request).
        if rng.chance(10) && !t.ids.is_empty() {
            let id = t.ids[rng.below(t.ids.len())];
            let req = t.sent[t.ids.iter().position(|&i| i == id).unwrap()].clone();
            let a = engine(&mut rng, &req);
            t.deliver(id, a);
        }
        check(&mut t, seen);
    }
    let c = t.tally;
    let s = summarise(&c);
    seen.mid += (c.mid_shown + c.fix_shown) as usize;
    seen.judged += t.judged.len();
    assert!(
        s.judged <= c.shown + c.mid_shown,
        "seed {seed}: right + wrong ({}) is more than shown ({}): {c:?}",
        s.judged,
        c.shown + c.mid_shown
    );
    assert!(c.mid_taken + c.taken <= c.shown + c.mid_shown, "seed {seed}: taken is more than shown: {c:?}");
}

fn check(t: &mut Rig, seen: &mut Seen) {
    // What is drawn is about the text last read, and every place in it is on a character boundary.
    let text = t.s.text().to_string();
    let v = t.s.view().clone();
    for m in &v.marks {
        text_check("a mark", &text, m.start, m.end);
        assert!(m.start < m.end, "a mark has letters");
    }
    if let Some(fix) = &v.fix {
        text_check("the chip", &text, fix.start, fix.end);
        assert_eq!(&text[fix.start..fix.end], fix.typed, "the chip says the word it stands on");
        assert!(v.marks.iter().any(|m| m.start == fix.start && m.end == fix.end), "the chip is for a drawn mark");
    }
    let sorted = v.marks.windows(2).all(|w| w[0].start <= w[1].start);
    assert!(sorted, "marks are told in order");
    assert!(t.s.marks().len() <= MARKS_MAX, "never more than {MARKS_MAX} marks");
    for m in t.s.marks() {
        assert!(m.left.chars().count() <= LEFT_MAX);
    }
    // The views told along the way were as consistent.
    for v in &t.views {
        if v.fix.is_some() {
            assert!(!v.marks.is_empty(), "a chip with no mark");
        }
        if v.mid {
            assert!(v.grey.is_some(), "mid with nothing to show");
        }
    }
    t.views.clear();
    // One request out at a time.
    assert!(t.out_now <= 1, "{} requests out at once", t.out_now);
    // Requests have limits.
    for r in &t.sent {
        assert!(r.text.chars().count() <= MAX_CHARS);
        assert!(r.after.as_deref().is_none_or(|a| a.chars().count() <= AFTER_MAX));
        assert!(r.doc.as_deref().is_none_or(|a| a.chars().count() <= MAX_CHARS));
    }
    // What the box is, is text.
    assert!(t.b.text.is_char_boundary(t.b.caret));
    for e in &t.log {
        match e {
            Effect::Replace { start, end, .. } => {
                assert!(start <= end);
                seen.replaces += 1;
            }
            Effect::Insert(_) => seen.inserts += 1,
            Effect::Ask { .. } => seen.asks += 1,
            Effect::Cancel { .. } => seen.cancels += 1,
            _ => {}
        }
    }
    seen.marks = seen.marks.max(t.s.marks().len());
    t.log.clear();
}

#[test]
fn random_typing_never_panics_and_what_is_told_is_consistent() {
    let mut seen = Seen::default();
    for seed in 0..600 {
        run(seed, &mut seen);
    }
    assert!(
        seen.replaces > 20
            && seen.inserts > 20
            && seen.marks >= 2
            && seen.mid > 100
            && seen.asks > 1000
            && seen.cancels > 50
            && seen.judged > 20,
        "the random runs reach what they check: {seen:?}"
    );
}

#[test]
fn replacements_are_on_character_boundaries_of_the_text_they_replace() {
    // Run with the box checking its own replacement.
    for seed in 1000..1200 {
        let mut rng = Rng(seed * 7 + 3);
        let mut t = Rig::new("", Gate::ON);
        t.auto_fn(|req| {
            let w: String = req.text.chars().rev().take_while(|c| is_word(*c)).collect::<Vec<_>>().into_iter().rev().collect();
            Some(Answer {
                show: false,
                fix: if w.is_empty() {
                    None
                } else {
                    Some(Fix { back: utf16_len(&w), typed: w.clone(), word: "é😀".into(), conf: 0.9, open: false })
                },
                ..Answer::default()
            })
        });
        for _ in 0..40 {
            let f = rng.pick(FRAGS).to_string();
            t.type_str(&f);
            t.settle(rng.pick(&[31, 60, 600]).to_owned());
            if t.s.view().fix.as_ref().is_some_and(|f| f.tab) {
                let text = t.s.text().to_string();
                let fix = t.s.view().fix.clone().unwrap();
                text_check("the chip", &text, fix.start, fix.end);
                let before = t.log.len();
                let had = t.b.text.clone();
                key_replace(&mut t);
                for e in &t.log[before..] {
                    if let Effect::Replace { start, end, .. } = e {
                        text_check("a replacement", &had, *start, *end);
                    }
                }
            }
            t.log.clear();
        }
    }
}

fn key_replace(t: &mut Rig) {
    t.key(Key::Tab);
}
