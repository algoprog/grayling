//! The Rust suggester against the TypeScript one: `golden/typing_traces.json` holds random scenarios (typing, caret moves, keys, gates,
//! slow, lost and missing answers…) that the TypeScript `Suggester` ran on a virtual clock (`golden/gen_traces.ts` makes them), with
//! everything it told: what to draw, ask, cancel, insert, replace, count, judge and keep, op by op, and the box and marks after each.
//! This replays each scenario (with the answers the TypeScript was given, at the same times) and demands the same, event for event.
//! The texts are ASCII, so that byte offsets are the TypeScript's UTF-16 ones; other text is the job of the property tests.
mod common;

use common::TextBox;
use grayling_typing::logic::{Field, Gate, Place};
use grayling_typing::types::{Answer, State, Where};
use grayling_typing::{Context, Effect, Key, Suggester};
use serde_json::{Value, json};
use std::collections::VecDeque;

fn gate_of(v: &Value) -> Gate {
    let w = &v["where"];
    Gate {
        enabled: v["enabled"].as_bool().unwrap(),
        state: Some(match v["state"].as_str().unwrap() {
            "ready" => State::Ready,
            "starting" => State::Starting,
            "setting-up" => State::SettingUp,
            "waiting" => State::Waiting,
            "failed" => State::Failed,
            _ => State::Off,
        }),
        places: Where {
            chat: w["chat"].as_bool().unwrap(),
            docs: w["docs"].as_bool().unwrap(),
            notes: w["notes"].as_bool().unwrap(),
            other: w["other"].as_bool().unwrap(),
        },
        browser: v["browser"].as_bool().unwrap(),
        mid_text: v["midText"].as_bool().unwrap(),
        fix_typos: v["fixTypos"].as_bool().unwrap(),
        space_after: v["spaceAfter"].as_bool().unwrap_or(false),
    }
}

fn place_of(s: &str) -> Place {
    match s {
        "chat" => Place::Chat,
        "docs" => Place::Docs,
        "notes" => Place::Notes,
        _ => Place::Other,
    }
}

struct Delivery {
    due: u64,
    seq: u64,
    id: u64,
    answer: Option<Answer>,
}

struct Replay {
    s: Suggester,
    b: TextBox,
    clock: u64,
    wakes: Vec<u64>,
    deliveries: Vec<Delivery>,
    seq: u64,
    ids: Vec<u64>,
    reqs: Vec<Value>,
    ev: Vec<Value>,
    queue: VecDeque<(u64, Option<Answer>)>,
    missing: bool,
}

impl Replay {
    fn read(&self) -> Option<Field> {
        self.b.read()
    }

    fn apply(&mut self, fx: Vec<Effect>) {
        for e in fx {
            match e {
                Effect::Show(v) => {
                    let grey = v.grey.as_ref().map(|g| json!({"word": g.word, "next": g.next}));
                    let fix =
                        v.fix.as_ref().map(|f| json!({"start": f.start, "end": f.end, "typed": f.typed, "word": f.word, "tab": f.tab}));
                    self.ev.push(json!(["view", {"grey": grey, "mid": v.mid, "marks": v.marks.iter().map(|m| json!({"start": m.start, "end": m.end})).collect::<Vec<_>>(), "fix": fix}]));
                }
                Effect::Ask { request_id, request } => {
                    let n = self.ids.len();
                    self.ids.push(request_id);
                    self.ev.push(json!(["ask", n, serde_json::to_value(&request).unwrap()]));
                    let Some(r) = self.reqs.get(n).cloned() else {
                        self.missing = true;
                        continue;
                    };
                    let answer: Option<Answer> =
                        if r["answer"].is_null() { None } else { Some(serde_json::from_value(r["answer"].clone()).unwrap()) };
                    match r["delay"].as_u64() {
                        None => {}
                        Some(0) => self.queue.push_back((request_id, answer)),
                        Some(d) => {
                            self.seq += 1;
                            self.deliveries.push(Delivery { due: self.clock + d, seq: self.seq, id: request_id, answer });
                        }
                    }
                }
                Effect::Cancel { request_id } => {
                    let n = self.ids.iter().position(|&i| i == request_id).unwrap();
                    self.ev.push(json!(["cancel", n]));
                }
                Effect::Insert(t) => {
                    self.ev.push(json!(["insert", t]));
                    self.b.type_str(&t);
                    let fx = self.s.applied(self.clock, self.read());
                    self.apply(fx);
                }
                Effect::Replace { start, end, word } => {
                    self.ev.push(json!(["replace", start, end, word]));
                    let tail = self.b.text.len() - self.b.caret.max(end);
                    self.b.text = format!("{}{}{}", &self.b.text[..start], word, &self.b.text[end..]);
                    self.b.caret = self.b.text.len() - tail;
                    let fx = self.s.applied(self.clock, self.read());
                    self.apply(fx);
                }
                Effect::Count(c) => {
                    let mut v = serde_json::to_value(c).unwrap();
                    v.as_object_mut().unwrap().retain(|_, n| n.as_u64() != Some(0));
                    if !v.as_object().unwrap().is_empty() {
                        self.ev.push(json!(["count", v]));
                    }
                }
                Effect::Judge { plan, conf, right } => self.ev.push(json!(["judge", serde_json::to_value(plan).unwrap(), conf, right])),
                Effect::KeepWord(w) => self.ev.push(json!(["keep", w])),
                Effect::WakeAt(t) => self.wakes.push(t),
            }
        }
        while let Some((id, a)) = self.queue.pop_front() {
            let fx = self.s.answered(self.clock, id, a, self.read());
            self.apply(fx);
        }
    }

    fn advance(&mut self, ms: u64) {
        let target = self.clock + ms;
        loop {
            self.wakes.sort_unstable();
            let wake = self.wakes.first().copied().filter(|&w| w <= target);
            let del = self
                .deliveries
                .iter()
                .enumerate()
                .filter(|(_, d)| d.due <= target)
                .min_by_key(|(_, d)| (d.due, d.seq))
                .map(|(i, d)| (i, d.due));
            match (wake, del) {
                (None, None) => break,
                (Some(w), d) if d.is_none_or(|(_, due)| w <= due) => {
                    self.wakes.remove(0);
                    self.clock = self.clock.max(w);
                    let fx = self.s.tick(self.clock, self.read());
                    self.apply(fx);
                }
                (_, Some((i, due))) => {
                    let d = self.deliveries.remove(i);
                    self.clock = self.clock.max(due);
                    let fx = self.s.answered(self.clock, d.id, d.answer, self.read());
                    self.apply(fx);
                }
                _ => unreachable!(),
            }
        }
        self.clock = self.clock.max(target);
    }

    fn sync(&mut self) {
        let fx = self.s.sync(self.clock, self.read());
        self.apply(fx);
    }
}

fn run(sc: &Value) -> Result<(), String> {
    let gates: Vec<Gate> = sc["gates"].as_array().unwrap().iter().map(gate_of).collect();
    let place = place_of(sc["place"].as_str().unwrap());
    let mut s = Suggester::new(place, "tab1");
    s.set_gate(gates[0]);
    s.set_context(Context {
        reply: Some("the reply".into()),
        prev: Some("prev msg".into()),
        doc: Some("the doc".into()),
        session: Some("s1".into()),
    });
    s.set_rest(sc["rest"].as_u64().unwrap());
    let initial = sc["initial"].as_str().unwrap();
    let mut r = Replay {
        s,
        b: TextBox::new(initial),
        clock: 0,
        wakes: vec![],
        deliveries: vec![],
        seq: 0,
        ids: vec![],
        reqs: sc["reqs"].as_array().unwrap().clone(),
        ev: vec![],
        queue: VecDeque::new(),
        missing: false,
    };
    // The TypeScript clock started elsewhere; only differences matter.
    r.clock = 1000;
    let mut last_text = String::from(initial);
    let ops = sc["ops"].as_array().unwrap();
    let trace = sc["trace"].as_array().unwrap();
    for (i, (op, want)) in ops.iter().zip(trace).enumerate() {
        r.ev.clear();
        match op["op"].as_str().unwrap() {
            "type" => {
                for c in op["s"].as_str().unwrap().chars() {
                    r.b.type_str(c.encode_utf8(&mut [0; 4]));
                    r.sync();
                }
            }
            "raw" => r.b.type_str(op["s"].as_str().unwrap()),
            "back" => {
                if r.b.caret > 0 {
                    r.b.back();
                }
                r.sync();
            }
            "move" => {
                r.b.move_to((op["n"].as_u64().unwrap() as usize).min(r.b.text.len()));
                r.sync();
            }
            "sync" => r.sync(),
            "focus" => {
                r.b.focused = op["v"].as_bool().unwrap();
                r.sync();
            }
            "select" => {
                let len = r.b.text.len();
                r.b.selection = Some(((op["a"].as_u64().unwrap() as usize).min(len), (op["z"].as_u64().unwrap() as usize).min(len)));
                r.sync();
            }
            "unselect" => {
                r.b.selection = None;
                r.sync();
            }
            "compose" => {
                r.b.composing = op["v"].as_bool().unwrap();
                r.sync();
            }
            "key" => {
                let k = match op["k"].as_str().unwrap() {
                    "Tab" => Key::Tab,
                    "ArrowRight" => Key::Right,
                    _ => Key::Escape,
                };
                let (taken, fx) = r.s.key(r.clock, k, r.read());
                // (The TypeScript told `taken` after the effects of the key, which were all told by then.)
                r.apply(fx);
                r.ev.push(json!(["taken", taken]));
            }
            "accept" => {
                let fx = r.s.accept(r.clock, r.read());
                r.apply(fx);
            }
            "keep" => {
                let fx = r.s.keep(r.clock, r.read());
                r.apply(fx);
            }
            "tab" => {
                let fx = r.s.tab(r.clock, r.read());
                r.apply(fx);
            }
            "reset" => {
                let fx = r.s.reset(r.clock);
                r.apply(fx);
            }
            "gate" => r.s.set_gate(gates[op["i"].as_u64().unwrap() as usize]),
            "advance" => r.advance(op["ms"].as_u64().unwrap()),
            "clock" => r.clock += op["ms"].as_u64().unwrap(),
            other => panic!("unknown op {other}"),
        }
        // The box that was selected is not edited by the TypeScript driver either.
        let want_ev = want["ev"].as_array().unwrap();
        if &r.ev != want_ev {
            return Err(format!(
                "op {i} {op}: events differ\n  rust: {}\n  ts:   {}",
                Value::Array(r.ev.clone()),
                Value::Array(want_ev.clone())
            ));
        }
        if r.missing {
            return Err(format!("op {i} {op}: a request the TypeScript never made"));
        }
        let st = &want["state"];
        if let Some(t) = st["text"].as_str() {
            last_text = t.to_string();
        }
        if r.b.text != last_text || r.b.caret as u64 != st["caret"].as_u64().unwrap() {
            return Err(format!(
                "op {i} {op}: the box is {:?} caret {}, TypeScript's {:?} caret {}",
                r.b.text, r.b.caret, last_text, st["caret"]
            ));
        }
        let grey = r.s.grey().map(|g| json!({"word": g.word, "next": g.next})).unwrap_or(Value::Null);
        if grey != st["grey"] || r.s.is_mid() != st["mid"].as_bool().unwrap() {
            return Err(format!("op {i} {op}: grey {grey} mid {}, TypeScript's {} {}", r.s.is_mid(), st["grey"], st["mid"]));
        }
        let marks: Vec<Value> =
            r.s.marks()
                .iter()
                .map(|m| json!({"typed": m.typed, "word": m.word, "open": m.open, "left": m.left, "at": m.at, "conf": m.conf}))
                .collect();
        if Value::Array(marks.clone()) != st["marks"] {
            return Err(format!("op {i} {op}: marks {} differ from the TypeScript's {}", Value::Array(marks), st["marks"]));
        }
    }
    Ok(())
}

/// The traces of the first TypeScript suggester (no space after a word Tab takes), and those of this repository's, with the space.
fn scenarios() -> Vec<Value> {
    ["typing_traces.json", "typing_traces_space.json"]
        .iter()
        .flat_map(|name| {
            let path = format!("{}/tests/golden/{name}", env!("CARGO_MANIFEST_DIR"));
            let text = std::fs::read_to_string(path).expect("the golden traces");
            serde_json::from_str::<Value>(&text).unwrap().as_array().unwrap().clone()
        })
        .collect()
}

#[test]
fn every_scenario_the_typescript_ran_goes_the_same_here() {
    let all = scenarios();
    let mut failures = vec![];
    for sc in &all {
        if let Err(e) = run(sc) {
            failures.push(format!("seed {} ({}): {e}", sc["seed"], sc["place"]));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} scenarios differ:\n{}",
        failures.len(),
        all.len(),
        failures.iter().take(3).cloned().collect::<Vec<_>>().join("\n\n")
    );
}

#[test]
fn the_golden_traces_cover_what_matters() {
    let mut seen = std::collections::BTreeSet::new();
    for sc in scenarios() {
        for t in sc["trace"].as_array().unwrap() {
            for e in t["ev"].as_array().unwrap() {
                let kind = e[0].as_str().unwrap();
                if kind == "count" {
                    for k in e[1].as_object().unwrap().keys() {
                        seen.insert(format!("count {k}"));
                    }
                } else {
                    seen.insert(kind.to_string());
                }
            }
        }
    }
    for want in [
        "view",
        "ask",
        "cancel",
        "insert",
        "replace",
        "judge",
        "keep",
        "count shown",
        "count typedThrough",
        "count wrong",
        "count midShown",
        "count fixShown",
        "count fixTaken",
        "count fixKept",
        "count taken",
        "count typedChars",
    ] {
        assert!(seen.contains(want), "the traces never show {want}: {seen:?}");
    }
}
