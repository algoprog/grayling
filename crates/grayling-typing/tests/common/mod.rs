//! What the tests share: a fake text box, and a loop that does for a [`Suggester`] what the desktop app's loop does: it keeps a
//! virtual clock, wakes the suggester when it asked, answers its requests (at once, or when the test says so) and applies its
//! insertions. It records what was told to be drawn, counted, judged and kept.
#![allow(dead_code)]

use grayling_typing::logic::{Field, Gate, Place, View, add_counts, no_counts};
use grayling_typing::types::{Answer, Counts, Fix, Plan, Request, State, Where};
use grayling_typing::{Context, Effect, Key, Suggester};
use std::collections::{HashSet, VecDeque};

pub fn f(before: &str, after: &str) -> Field {
    Field::new(before, after)
}

pub fn fid(before: &str, after: &str, id: &str) -> Field {
    Field { id: Some(id.to_string()), ..Field::new(before, after) }
}

/// The gate of the first TypeScript tests: chat, notes and other on, nothing inside a text, no fixes.
pub fn on() -> Gate {
    Gate {
        enabled: true,
        state: Some(State::Ready),
        places: Where { chat: true, docs: false, notes: true, other: true },
        browser: true,
        mid_text: false,
        fix_typos: false,
        space_after: false,
    }
}

/// Everything on: suggestions inside a text, and words typed wrong.
pub fn all() -> Gate {
    Gate { mid_text: true, fix_typos: true, ..on() }
}

// ---- answers

pub fn ans() -> Answer {
    Answer { conf: 0.5, conf_next: 0.5, show: true, show_next: true, ..Answer::default() }
}

pub trait AnsExt {
    fn w(self, word: &str) -> Self;
    fn n(self, next: &str) -> Self;
    fn conf(self, c: f64) -> Self;
    fn show(self, s: bool) -> Self;
    fn show_next(self, s: bool) -> Self;
    fn plan(self, p: Plan) -> Self;
    fn fix(self, back: i64, typed: &str, word: &str) -> Self;
}

impl AnsExt for Answer {
    fn w(mut self, word: &str) -> Self {
        self.word = word.into();
        self
    }
    fn n(mut self, next: &str) -> Self {
        self.next = next.into();
        self
    }
    fn conf(mut self, c: f64) -> Self {
        self.conf = c;
        self
    }
    fn show(mut self, s: bool) -> Self {
        self.show = s;
        self
    }
    fn show_next(mut self, s: bool) -> Self {
        self.show_next = s;
        self
    }
    fn plan(mut self, p: Plan) -> Self {
        self.plan = Some(p);
        self
    }
    fn fix(mut self, back: i64, typed: &str, word: &str) -> Self {
        self.fix = Some(Fix { back, typed: typed.into(), word: word.into(), conf: 0.9, open: false });
        self
    }
}

/// A guess of the mix: shown, with no next word.
pub fn guess(word: &str) -> Answer {
    ans().w(word).plan(Plan::Mix).conf(0.5).n("").show_next(false)
}

/// A guess that is not shown.
pub fn hide(word: &str, conf: f64) -> Answer {
    guess(word).conf(conf).show(false)
}

/// An answer with nothing but a fix.
pub fn fix_ans(back: i64, typed: &str, word: &str) -> Answer {
    ans().show(false).w("").n("").conf(0.0).fix(back, typed, word)
}

/// The same with an open fix (the word is still being typed).
pub fn fix_ans_open(back: i64, typed: &str, word: &str) -> Answer {
    let mut a = fix_ans(back, typed, word);
    a.fix.as_mut().unwrap().open = true;
    a
}

/// An answer with nothing to show and no fix.
pub fn none() -> Answer {
    ans().show(false).w("")
}

// ---- the box

pub struct TextBox {
    pub text: String,
    pub caret: usize,
    pub focused: bool,
    /// A selection (start, end), when there is one.
    pub selection: Option<(usize, usize)>,
    pub composing: bool,
    /// What an insertion of text at a place that is no character boundary would be: never done.
    pub replace_fails: bool,
}

impl TextBox {
    pub fn new(text: &str) -> TextBox {
        TextBox { text: text.to_string(), caret: text.len(), focused: true, selection: None, composing: false, replace_fails: false }
    }

    pub fn read(&self) -> Option<Field> {
        if !self.focused {
            return None;
        }
        Some(match self.selection {
            Some((a, z)) => Field {
                before: self.text[..a].to_string(),
                after: self.text[z..].to_string(),
                selected: true,
                picked: Some(self.text[a..z].to_string()),
                composing: self.composing,
                id: None,
            },
            None => Field {
                before: self.text[..self.caret].to_string(),
                after: self.text[self.caret..].to_string(),
                composing: self.composing,
                ..Field::default()
            },
        })
    }

    pub fn type_str(&mut self, s: &str) {
        self.text.insert_str(self.caret, s);
        self.caret += s.len();
    }

    pub fn back(&mut self) {
        let c = self.text[..self.caret].chars().next_back().expect("something to delete");
        self.caret -= c.len_utf8();
        self.text.remove(self.caret);
    }

    pub fn move_to(&mut self, n: usize) {
        self.caret = n;
    }

    fn replace(&mut self, a: usize, z: usize, w: &str) {
        let tail = self.text.len() - self.caret.max(z);
        self.text = format!("{}{}{}", &self.text[..a], w, &self.text[z..]);
        self.caret = self.text.len() - tail;
    }
}

// ---- the loop

type Auto = Box<dyn FnMut(&Request) -> Option<Answer>>;

pub struct Rig {
    pub b: TextBox,
    pub s: Suggester,
    pub clock: u64,
    pub sent: Vec<Request>,
    /// The ids of the requests, as sent.
    pub ids: Vec<u64>,
    /// The ids of the requests the test answers itself (those no `auto` did), in order.
    pub open: Vec<u64>,
    /// Requests out now, and the most there were at once.
    pub out_now: i64,
    pub most: i64,
    pub aborted: usize,
    pub tally: Counts,
    pub judged: Vec<(Plan, f64, bool)>,
    pub kept: Vec<String>,
    pub views: Vec<View>,
    pub auto: Option<Auto>,
    pub gate: Gate,
    wakes: Vec<u64>,
    cancelled: HashSet<u64>,
    delivered: HashSet<u64>,
    queue: VecDeque<(u64, Option<Answer>)>,
    /// Every effect told, for the tests that look at order.
    pub log: Vec<Effect>,
}

impl Rig {
    pub fn new(text: &str, gate: Gate) -> Rig {
        let mut s = Suggester::new(Place::Chat, "tab1");
        s.set_gate(gate);
        s.set_context(Context { reply: Some("the reply".into()), session: Some("s1".into()), ..Context::default() });
        s.set_rest(40);
        Rig {
            b: TextBox::new(text),
            s,
            clock: 0,
            sent: vec![],
            ids: vec![],
            open: vec![],
            out_now: 0,
            most: 0,
            aborted: 0,
            tally: no_counts(),
            judged: vec![],
            kept: vec![],
            views: vec![],
            auto: None,
            gate,
            wakes: vec![],
            cancelled: HashSet::new(),
            delivered: HashSet::new(),
            queue: VecDeque::new(),
            log: vec![],
        }
    }

    pub fn set_gate(&mut self, gate: Gate) {
        self.gate = gate;
        self.s.set_gate(gate);
    }

    /// Every request is answered with this, at once.
    pub fn auto_const(&mut self, a: Option<Answer>) {
        self.auto = Some(Box::new(move |_| a.clone()));
    }

    pub fn auto_fn(&mut self, f: impl FnMut(&Request) -> Option<Answer> + 'static) {
        self.auto = Some(Box::new(f));
    }

    pub fn no_auto(&mut self) {
        self.auto = None;
    }

    /// Carry out what the suggester says, and answer the requests that are answered at once.
    pub fn apply(&mut self, fx: Vec<Effect>) {
        for e in fx {
            self.log.push(e.clone());
            match e {
                Effect::Show(v) => self.views.push(v),
                Effect::Ask { request_id, request } => {
                    self.sent.push(request.clone());
                    self.ids.push(request_id);
                    self.out_now += 1;
                    self.most = self.most.max(self.out_now);
                    match self.auto.as_mut().map(|a| a(&request)) {
                        Some(a) => self.queue.push_back((request_id, a)),
                        None => self.open.push(request_id),
                    }
                }
                Effect::Cancel { request_id } => {
                    self.cancelled.insert(request_id);
                    self.aborted += 1;
                    self.out_now -= 1;
                }
                Effect::Insert(t) => {
                    self.b.type_str(&t);
                    let fx = self.s.applied(self.clock, self.b.read());
                    self.apply(fx);
                }
                Effect::Replace { start, end, word } => {
                    if self.b.replace_fails {
                        let fx = self.s.apply_failed(self.clock, self.b.read());
                        self.apply(fx);
                    } else {
                        self.b.replace(start, end, &word);
                        let fx = self.s.applied(self.clock, self.b.read());
                        self.apply(fx);
                    }
                }
                Effect::Count(c) => self.tally = add_counts(&self.tally, &c),
                Effect::Judge { plan, conf, right } => self.judged.push((plan, conf, right)),
                Effect::KeepWord(w) => self.kept.push(w),
                Effect::WakeAt(t) => self.wakes.push(t),
            }
        }
        // The answers that come at once come after what was running (a promise's microtask).
        while let Some((id, a)) = self.queue.pop_front() {
            self.deliver(id, a);
        }
    }

    /// An answer comes (also one for a request that was cancelled or answered already).
    pub fn deliver(&mut self, id: u64, a: Option<Answer>) {
        if !self.cancelled.contains(&id) && self.delivered.insert(id) {
            self.out_now -= 1;
        }
        let fx = self.s.answered(self.clock, id, a, self.b.read());
        self.apply(fx);
    }

    pub fn sync(&mut self) {
        let fx = self.s.sync(self.clock, self.b.read());
        self.apply(fx);
    }

    pub fn reset(&mut self) {
        let fx = self.s.reset(self.clock);
        self.apply(fx);
    }

    pub fn type_str(&mut self, t: &str) {
        for c in t.chars() {
            self.b.type_str(c.encode_utf8(&mut [0; 4]));
            self.sync();
        }
    }

    pub fn back(&mut self) {
        self.b.back();
        self.sync();
    }

    pub fn move_to(&mut self, n: usize) {
        self.b.move_to(n);
        self.sync();
    }

    pub fn key(&mut self, k: Key) -> bool {
        let (taken, fx) = self.s.key(self.clock, k, self.b.read());
        self.apply(fx);
        taken
    }

    pub fn accept(&mut self) {
        let fx = self.s.accept(self.clock, self.b.read());
        self.apply(fx);
    }

    pub fn keep(&mut self) {
        let fx = self.s.keep(self.clock, self.b.read());
        self.apply(fx);
    }

    /// Time goes by (what a test awaits): the suggester is woken when it asked, in order.
    pub fn settle(&mut self, ms: u64) {
        let target = self.clock + ms;
        loop {
            self.wakes.sort_unstable();
            let Some(&w) = self.wakes.first().filter(|&&w| w <= target) else { break };
            self.wakes.remove(0);
            self.clock = self.clock.max(w);
            let fx = self.s.tick(self.clock, self.b.read());
            self.apply(fx);
        }
        self.clock = target;
    }

    /// The usual wait of the TypeScript tests (the pause and a little more).
    pub fn wait(&mut self) {
        self.settle(grayling_typing::controller::DEBOUNCE_MS + 25);
    }

    /// The test answers the request it sent as number `i` among those it answers itself (the last when `None`), then a moment passes.
    pub fn answer(&mut self, a: Option<Answer>, i: Option<usize>) {
        let id = self.open[i.unwrap_or(self.open.len() - 1)];
        self.deliver(id, a);
        self.settle(5);
    }

    /// The kinds of the requests sent: all or fix.
    pub fn wants(&self) -> Vec<&'static str> {
        self.sent.iter().map(|r| if r.want == Some(grayling_typing::types::Want::Fix) { "fix" } else { "all" }).collect()
    }
}

pub fn tab(r: &mut Rig) -> bool {
    r.key(Key::Tab)
}

pub fn esc(r: &mut Rig) -> bool {
    r.key(Key::Escape)
}

pub fn right(r: &mut Rig) -> bool {
    r.key(Key::Right)
}
