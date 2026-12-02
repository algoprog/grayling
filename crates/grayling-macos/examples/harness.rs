//! The test harness of the macOS system (docs/desktop.md, "How it is tested"; tools/e2e/macos.sh runs it on GitHub's Macs).
//!
//! A tiny `NSApplication` (an accessory: no Dock icon) runs the real loop of `grayling_app` with the real `MacSystem` and a fake link that
//! answers as the fake brain does: "ques" → "tions", "tomor" → "row", "recie" → "ve", a next word after the completion; and a word typed
//! wrong, followed by a space, as a fix ("definately " → "definitely", "recieve " → "receive", "teh " → "the"). Settings are in a
//! temporary folder (`--data`), so that nothing of the person's is read or written.
//!
//! It prints one JSON line per fact on stdout: the system's own reports (`focus`, `read`, `event`, `shown`, `hotkey`, `armed`,
//! `hotkey_refused`, `insert`, `replace`, `pass`, `permission`…) and what the loop asked of it (`tap`: show yes/no with rectangles, arm,
//! insert, replace, pass). No text is printed, except with `GRAYLING_E2E=1`, which adds the box's text and the grey text: the test
//! documents of the harness only.
//!
//! ```text
//! harness [--seconds N] [--data DIR] [--ready FILE]
//! ```
//! It ends after N seconds (60), after writing `--ready` when it is running.

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("the macOS harness runs on macOS only");
}

#[cfg(target_os = "macos")]
fn main() {
    real::main();
}

#[cfg(target_os = "macos")]
mod real {
    use grayling_app::bag::Bag;
    use grayling_app::fake::{FakeLink, answer};
    use grayling_app::keys::MemoryKeyStore;
    use grayling_app::link::{NoAnswer, Reply};
    use grayling_app::run::{Config, spawn};
    use grayling_app::system::{BoxState, Event, Key, Shown, System};
    use grayling_app::{SettingsFile, SystemClock};
    use grayling_macos::{MacSystem, Report, set_reporter};
    use grayling_typing::types::{Answer, Fix, Request};
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    use serde_json::{Value, json};
    use std::io::Write;
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// Words the fake brain completes, and typos it fixes.
    const WORDS: &[&str] = &["questions", "tomorrow", "receive", "definitely", "separate", "please", "answer"];
    const TYPOS: &[(&str, &str)] =
        &[("definately", "definitely"), ("recieve", "receive"), ("teh", "the"), ("seperate", "separate"), ("occured", "occurred")];

    fn trailing_word(s: &str) -> &str {
        let end = s.len();
        let start = s.char_indices().rev().take_while(|(_, c)| c.is_alphabetic() || *c == '\'').last().map_or(end, |(i, _)| i);
        &s[start..]
    }

    /// The fake brain.
    fn brain(req: &Request) -> Reply {
        let t = req.text.as_str();
        if t.ends_with(' ') {
            // A word typed wrong among the last three words, the caret after the space that follows the last: `back` counts the units from
            // the caret to the start of the wrong word.
            let words: Vec<(usize, &str)> = {
                let mut v = Vec::new();
                let mut i = 0;
                for part in t.split(' ') {
                    if !part.is_empty() {
                        v.push((i, part));
                    }
                    i += part.len() + 1;
                }
                v
            };
            for (start, w) in words.iter().rev().take(3) {
                if let Some((_, right)) = TYPOS.iter().find(|(wrong, _)| wrong.eq_ignore_ascii_case(w)) {
                    let back = t[*start..].encode_utf16().count() as i64;
                    return Reply::Answer(Box::new(Answer {
                        show: false,
                        fix: Some(Fix { back, typed: w.to_string(), word: (*right).to_string(), conf: 0.99, open: false }),
                        ..answer("", "")
                    }));
                }
            }
            return Reply::None(NoAnswer::Dropped);
        }
        // The fonts page (tools/e2e/macos.sh, "Fonts"): "how to m" is completed to "make" and a next word.
        if t.ends_with("how to m") {
            return Reply::Answer(Box::new(answer("ake", " the")));
        }
        // The web apps page (tools/e2e/macos.sh, "Fonts"): a Gmail-like box with "Hi," and "m" on a line of its own, and lines of two short words
        // (Chrome's text has no line break between the lines of a contenteditable).
        let flat = t.replace(['\n', '\r'], "");
        if flat.ends_with("Hi,m") {
            return Reply::Answer(Box::new(answer("y", " name")));
        }
        if flat.ends_with("ques") {
            return Reply::Answer(Box::new(answer("tions", " and")));
        }
        let w = trailing_word(t);
        if w.chars().count() >= 3 {
            let lower = w.to_lowercase();
            if let Some(full) = WORDS.iter().find(|full| full.starts_with(lower.as_str()) && full.len() > lower.len()) {
                return Reply::Answer(Box::new(answer(&full[lower.len()..], " and")));
            }
        }
        Reply::None(NoAnswer::Dropped)
    }

    fn out(v: Value) {
        let mut so = std::io::stdout().lock();
        let _ = writeln!(so, "{v}");
        let _ = so.flush();
    }

    fn rect(r: Option<grayling_app::system::Rect>) -> Value {
        r.map_or(Value::Null, |r| json!([r.x, r.y, r.w, r.h]))
    }

    /// The system the loop gets: `MacSystem`, with what the loop asks of it printed.
    struct Tap {
        inner: MacSystem,
        e2e: bool,
        t0: Instant,
        /// While this file exists the caret of every box read is dropped (a box whose caret cannot be found: the chip is anchored at the box).
        no_caret: Option<std::path::PathBuf>,
        /// While this file exists the text around the box is not read (to measure what it costs).
        no_around: Option<std::path::PathBuf>,
        /// What `screen_reader` said last.
        sign: std::sync::atomic::AtomicBool,
    }

    impl Tap {
        fn line(&self, kind: &str, mut v: Value) {
            if let Value::Object(m) = &mut v {
                m.insert("kind".into(), json!(kind));
                m.insert("t".into(), json!(self.t0.elapsed().as_millis() as u64));
            }
            out(v);
        }
    }

    impl System for Tap {
        fn start(&mut self, events: Sender<Event>) -> Result<(), String> {
            let r = self.inner.start(events);
            self.line("tap_start", json!({ "ok": r.is_ok(), "error": r.as_ref().err() }));
            r
        }

        fn read(&mut self) -> Option<BoxState> {
            if let Some(f) = &self.no_around {
                grayling_macos::set_text_around(!f.exists());
            }
            let t = Instant::now();
            let mut r = self.inner.read();
            if let (Some(b), Some(f)) = (r.as_mut(), &self.no_caret)
                && f.exists()
            {
                b.caret = None;
            }
            let mut v = json!({
                "box": r.is_some(),
                "ms": t.elapsed().as_secs_f64() * 1000.0,
            });
            if let (Some(b), Value::Object(m)) = (&r, &mut v) {
                m.insert("id".into(), json!(b.id));
                m.insert("secure".into(), json!(b.secure));
                m.insert("editable".into(), json!(b.editable));
                m.insert("before".into(), json!(b.before.chars().count()));
                m.insert("after".into(), json!(b.after.chars().count()));
                m.insert("classes".into(), json!(b.classes.len()));
                m.insert("grayling_box".into(), json!(b.classes.iter().any(|c| c == "grayling-box")));
                m.insert("caret".into(), rect(b.caret));
                // The text around the box: its length in characters and a hash of its last 40 (null: none).
                m.insert("around".into(), json!(b.around.as_ref().map(|a| a.chars().count())));
                // How many reads of it the system has made so far (a program the loop does not want has none).
                m.insert("around_reads".into(), json!(grayling_macos::around::reads()));
                m.insert("around_tail".into(), json!(b.around.as_ref().map(|a| grayling_macos::logic::tail_hash(a, 40))));
                if self.e2e {
                    m.insert("text_around".into(), json!(b.around));
                    m.insert("text_before".into(), json!(b.before));
                    m.insert("text_after".into(), json!(b.after));
                }
            }
            self.line("tap_read", v);
            r
        }

        fn read_limit(&self) -> Duration {
            self.inner.read_limit()
        }

        fn draws_without_caret(&self) -> bool {
            self.inner.draws_without_caret()
        }

        fn screens(&self) -> Vec<grayling_app::system::Rect> {
            self.inner.screens()
        }

        fn wanted(&mut self, on: bool) {
            self.line("tap_wanted", json!({ "on": on }));
            self.inner.wanted(on);
        }

        fn insert(&mut self, text: &str) -> bool {
            let ok = self.inner.insert(text);
            self.line("tap_insert", json!({ "ok": ok, "chars": text.chars().count() }));
            ok
        }

        fn replace(&mut self, b: &BoxState, start: usize, end: usize, word: &str) -> bool {
            let ok = self.inner.replace(b, start, end, word);
            self.line("tap_replace", json!({ "ok": ok, "start": start, "end": end, "chars": word.chars().count() }));
            ok
        }

        fn show(&mut self, v: &Shown) {
            let mut j = json!({
                "yes": !v.is_empty(),
                "grey": v.grey.is_some(),
                "chip": v.chip.is_some(),
                "marks": v.marks.len(),
                "caret": rect(v.caret),
                "bounds": rect(v.bounds),
            });
            if let (true, Value::Object(m)) = (self.e2e, &mut j) {
                if let Some(g) = &v.grey {
                    m.insert("text_grey".into(), json!([g.word, g.next]));
                }
                if let Some(c) = &v.chip {
                    m.insert("text_chip".into(), json!([c.typed, c.word]));
                }
            }
            self.line("tap_show", j);
            self.inner.show(v);
        }

        fn arm(&mut self, keys: &[Key]) {
            self.line("tap_arm", json!({ "keys": keys.iter().map(|k| format!("{k:?}")).collect::<Vec<_>>() }));
            self.inner.arm(keys);
        }

        fn pass(&mut self, key: Key) {
            self.line("tap_pass", json!({ "key": format!("{key:?}") }));
            self.inner.pass(key);
        }

        fn permission(&self) -> bool {
            self.inner.permission()
        }

        fn ask_permission(&mut self) {
            self.inner.ask_permission();
        }

        fn stop(&mut self) {
            self.inner.stop();
        }

        fn screen_reader(&self) -> bool {
            // Told when it changes (the loop asks at every focus and every 2 s).
            let now = self.inner.screen_reader();
            if self.sign.swap(now, std::sync::atomic::Ordering::SeqCst) != now {
                self.line("screen_reader", json!({ "running": now }));
            }
            now
        }

        fn announce(&mut self, text: &str) {
            self.line("announce", json!({ "chars": text.chars().count() }));
            self.inner.announce(text);
        }
    }

    fn arg(name: &str) -> Option<String> {
        let a: Vec<String> = std::env::args().collect();
        a.iter().position(|x| x == name).and_then(|i| a.get(i + 1).cloned())
    }

    /// `--probe-ax PID`: what makes a Chromium browser give the rectangles of its text? Each experiment is done, the program is given a few
    /// seconds, and the rectangle of the last character before the caret of the focused element is asked again; the answers are JSON lines.
    fn probe_ax(pid: i32) {
        use grayling_macos::ax::{Element, names};
        use std::thread::sleep;
        let app = Element::application(pid);
        let t0 = Instant::now();
        let last_ok = std::cell::Cell::new(false);
        let measure = |step: &str, waited_ms: u64| {
            let mut v = json!({ "kind": "probe", "step": step, "waited_ms": waited_ms, "t": t0.elapsed().as_millis() as u64 });
            let m = v.as_object_mut().expect("an object");
            match app.element(names::FOCUSED_UI_ELEMENT) {
                Err(e) => {
                    m.insert("focused_error".into(), json!(e.0));
                }
                Ok(el) => {
                    m.insert("role".into(), json!(el.string(names::ROLE).unwrap_or_default()));
                    match el.range(names::SELECTED_TEXT_RANGE) {
                        Ok(r) if r.location > 0 => {
                            let rect = el.bounds_for_range((r.location - 1) as usize, 1);
                            match rect {
                                Ok(r) => {
                                    m.insert("rect".into(), json!([r.x, r.y, r.w, r.h]));
                                    m.insert("rect_ok".into(), json!(r.w > 0.0 && r.h > 0.0));
                                    last_ok.set(r.w > 0.0 && r.h > 0.0);
                                }
                                Err(e) => {
                                    m.insert("rect_error".into(), json!(e.0));
                                }
                            }
                            m.insert("caret".into(), json!(r.location));
                        }
                        Ok(_) => {
                            m.insert("note".into(), json!("caret at 0"));
                        }
                        Err(e) => {
                            m.insert("range_error".into(), json!(e.0));
                        }
                    }
                    m.insert("markers".into(), json!(el.attr(names::SELECTED_TEXT_MARKER_RANGE).is_ok()));
                }
            }
            for n in [names::ENHANCED_USER_INTERFACE, names::MANUAL_ACCESSIBILITY] {
                m.insert(
                    format!("value_{n}"),
                    app.attr(n).ok().and_then(|v| grayling_macos::ax::as_bool(&v)).map_or(json!(null), |b| json!(b)),
                );
            }
            out(v);
        };
        // Walks the tree below an element asking each node's role and children (what an assistive client does), at most `cap` nodes.
        fn walk(el: &Element, depth: usize, cap: &mut usize) {
            if depth == 0 || *cap == 0 {
                return;
            }
            *cap -= 1;
            let _ = el.string(names::ROLE);
            if let Ok(v) = el.attr("AXChildren")
                && let Some(a) = v.downcast_ref::<objc2_core_foundation::CFArray>()
            {
                // SAFETY: the array holds accessibility elements.
                let a: &objc2_core_foundation::CFArray<objc2_core_foundation::CFType> = unsafe { a.cast_unchecked() };
                for c in a.iter().take(40) {
                    if let Ok(c) = c.downcast::<objc2_application_services::AXUIElement>() {
                        // SAFETY: the child is a live accessibility element.
                        let c = unsafe { Element::retained(objc2_core_foundation::CFRetained::as_ptr(&c)) };
                        walk(&c, depth - 1, cap);
                    }
                }
            }
        }
        // First contact: nothing is set, the rectangle is only asked for, once a second for 20 s (does asking start the work?).
        let mut flipped = None;
        for i in 0..20u64 {
            if i > 0 {
                sleep(Duration::from_secs(1));
            }
            measure("only asking", i * 1000);
            if flipped.is_none() && last_ok.get() {
                flipped = Some(i);
                break;
            }
        }
        out(json!({ "kind": "probe", "step": "result of only asking", "rectangle_after_s": flipped }));
        if flipped.is_some() {
            return;
        }
        let r = app.set_bool(names::ENHANCED_USER_INTERFACE, true);
        out(json!({ "kind": "probe", "step": "set AXEnhancedUserInterface true (boolean)", "error": r.err().map_or(0, |e| e.0) }));
        for ms in [0u64, 1000, 3000] {
            sleep(Duration::from_millis(ms));
            measure("after set AXEnhancedUserInterface (boolean)", ms);
        }
        let r = app.set_i32(names::ENHANCED_USER_INTERFACE, 1);
        out(json!({ "kind": "probe", "step": "set AXEnhancedUserInterface 1 (number)", "error": r.err().map_or(0, |e| e.0) }));
        sleep(Duration::from_secs(3));
        measure("after set AXEnhancedUserInterface (number)", 3000);
        let r = app.set_bool(names::MANUAL_ACCESSIBILITY, true);
        out(json!({ "kind": "probe", "step": "set AXManualAccessibility true", "error": r.err().map_or(0, |e| e.0) }));
        sleep(Duration::from_secs(3));
        measure("after set AXManualAccessibility", 3000);
        // An assistive client's walk of the focused window's tree, and of the focused element's web area.
        let mut cap = 3000usize;
        if let Ok(w) = app.element(names::FOCUSED_WINDOW) {
            walk(&w, 12, &mut cap);
        }
        out(json!({ "kind": "probe", "step": "walked the focused window (roles and children)", "nodes": 3000 - cap }));
        for ms in [0u64, 3000] {
            sleep(Duration::from_millis(ms));
            measure("after the walk", ms);
        }
        // Asking for the rectangle again and again (the first answer may start the work, a later one carry it).
        for i in 0..8 {
            sleep(Duration::from_millis(500));
            measure(&format!("asked again {i}"), 500 * (i + 1));
        }
        let r1 = app.set_bool(names::ENHANCED_USER_INTERFACE, false);
        let r2 = app.set_bool(names::ENHANCED_USER_INTERFACE, true);
        out(
            json!({ "kind": "probe", "step": "off and on again", "error_off": r1.err().map_or(0, |e| e.0), "error_on": r2.err().map_or(0, |e| e.0) }),
        );
        sleep(Duration::from_secs(3));
        measure("after off and on", 3000);
        if let Ok(el) = app.element(names::FOCUSED_UI_ELEMENT) {
            // The element's own attribute list, and its children (the inline text boxes of a text field are its children).
            out(json!({ "kind": "probe", "step": "attributes of the focused element", "names": el.attribute_names().unwrap_or_default() }));
            let mut cap = 200usize;
            walk(&el, 6, &mut cap);
            out(json!({ "kind": "probe", "step": "walked the focused element", "nodes": 200 - cap }));
            sleep(Duration::from_secs(2));
            measure("after walking the focused element", 2000);
        }
    }

    /// A value of an accessibility attribute as JSON, for `--dump-ax`: strings, numbers, booleans, ranges, rectangles, elements (role, subrole,
    /// title, description), arrays (the length and the roles of the first few), anything else by the kind of CF object it is.
    fn describe(v: &objc2_core_foundation::CFType) -> Value {
        use grayling_macos::ax::{self, Element, names};
        use objc2_core_foundation::{CFArray, CFType};
        if let Some(s) = ax::as_string(v) {
            return json!({ "string": s });
        }
        if let Some(b) = ax::as_bool(v) {
            return json!({ "bool": b });
        }
        if let Some(n) = ax::as_f64(v) {
            return json!({ "number": n });
        }
        if let Some(r) = ax::as_range(v) {
            return json!({ "range": [r.location, r.length] });
        }
        if let Some(r) = ax::as_rect(v) {
            return json!({ "rect": [r.origin.x, r.origin.y, r.size.width, r.size.height] });
        }
        if let Some(e) = v.downcast_ref::<objc2_application_services::AXUIElement>() {
            // SAFETY: the element is live for the call; `retained` keeps its own reference.
            let e = unsafe { Element::retained(std::ptr::NonNull::from(e)) };
            return json!({ "element": { "role": e.string(names::ROLE).ok(), "subrole": e.string(names::SUBROLE).ok(), "title": e.string(names::TITLE).ok(), "description": e.string("AXDescription").ok() } });
        }
        if let Some(a) = v.downcast_ref::<CFArray>() {
            // SAFETY: the array holds CF objects.
            let a: &CFArray<CFType> = unsafe { a.cast_unchecked() };
            let items: Vec<Value> = a
                .iter()
                .take(6)
                .map(|x| ax::as_string(&x).map_or_else(|| json!(format!("{:?}", x).chars().take(60).collect::<String>()), |s| json!(s)))
                .collect();
            return json!({ "array": a.len(), "first": items });
        }
        json!({ "other": format!("{v:?}").chars().take(80).collect::<String>() })
    }

    /// `--dump-ax PID`: every attribute name and value of the focused element of the program (the test of what a page's marks reach), as one JSON line.
    fn dump_ax(pid: i32) {
        use grayling_macos::ax::{Element, names};
        use objc2_core_foundation::{CFArray, CFType};
        let app = Element::application(pid);
        // Firefox builds its page content for an accessibility client once it is told one is there.
        let _ = app.set_bool(names::ENHANCED_USER_INTERFACE, true);
        std::thread::sleep(Duration::from_secs(3));
        let el = match app.element(names::FOCUSED_UI_ELEMENT) {
            Ok(e) => e,
            Err(e) => {
                out(json!({ "kind": "dump", "error": e.0, "error_name": e.name() }));
                return;
            }
        };
        let is_box = |e: &Element| matches!(e.string(names::ROLE).as_deref(), Ok("AXTextArea" | "AXTextField" | "AXComboBox"));
        let mut found = if is_box(&el) { Some(el.clone()) } else { None };
        let mut how = "focused";
        if found.is_none() {
            // The focus is on the window (a browser that has not said which element has it): the first text box below it.
            how = "first text box below the focused element";
            let mut queue = std::collections::VecDeque::from([el.clone()]);
            let mut seen = 0;
            let mut roles: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
            while let Some(e) = queue.pop_front() {
                seen += 1;
                if seen > 20000 {
                    break;
                }
                *roles.entry(e.string(names::ROLE).unwrap_or_default()).or_default() += 1;
                if is_box(&e) {
                    found = Some(e);
                    break;
                }
                if let Ok(v) = e.attr("AXChildren")
                    && let Some(a) = v.downcast_ref::<CFArray>()
                {
                    // SAFETY: the array holds accessibility elements.
                    let a: &CFArray<CFType> = unsafe { a.cast_unchecked() };
                    for c in a.iter() {
                        if let Some(c) = c.downcast_ref::<objc2_application_services::AXUIElement>() {
                            // SAFETY: the child is live for the call; `retained` keeps its own reference.
                            queue.push_back(unsafe { Element::retained(std::ptr::NonNull::from(c)) });
                        }
                    }
                }
            }
            out(json!({ "kind": "dump_roles", "nodes": seen, "roles": roles }));
        }
        let target = found.unwrap_or(el);
        out(json!({ "kind": "dump_walk", "found_a_text_box": is_box(&target) }));
        let mut attrs = serde_json::Map::new();
        for n in target.attribute_names().unwrap_or_default() {
            attrs.insert(n.clone(), target.attr(&n).map_or_else(|e| json!({ "error": e.0 }), |v| describe(&v)));
        }
        out(json!({ "kind": "dump", "how": how, "attributes": attrs }));
    }

    pub fn main() {
        if let Some(pid) = arg("--dump-ax").and_then(|s| s.parse::<i32>().ok()) {
            dump_ax(pid);
            return;
        }
        // `--input-source get|list|select ID|enable ID`: the keyboard input source (crate::input_source), as JSON. `enable` enables the source
        // first and then selects it.
        if let Some(what) = arg("--input-source") {
            use grayling_macos::input_source;
            let Some(mtm) = objc2::MainThreadMarker::new() else { return };
            let id = arg("--input-source-id").unwrap_or_default();
            let done = match what.as_str() {
                "select" | "enable" => Some(
                    input_source::select(mtm, &id, what == "enable").map(|(en, se)| json!({ "enable_status": en, "select_status": se })),
                ),
                _ => None,
            };
            // The input source takes a moment to change: look again after a short wait.
            std::thread::sleep(Duration::from_millis(if done.is_some() { 800 } else { 0 }));
            let now = input_source::current(mtm).map(|s| json!({ "id": s.id, "kind": s.kind.name(), "ascii": s.ascii, "composes": grayling_macos::logic::source_composes(s.kind, s.ascii) }));
            let list =
                (what == "list").then(|| input_source::installed(mtm).iter().map(|(i, k, a)| json!([i, k.name(), a])).collect::<Vec<_>>());
            out(json!({ "kind": "input_source", "current": now, "result": done, "installed": list }));
            return;
        }
        // `--predictions get|on|off`: macOS's own inline predictions (crate::predictions), as JSON.
        if let Some(what) = arg("--predictions") {
            use grayling_macos::predictions;
            let before = predictions::state();
            let ok = match what.as_str() {
                "on" => Some(predictions::set(true)),
                "off" => Some(predictions::set(false)),
                _ => None,
            };
            out(
                json!({ "kind": "predictions", "available": predictions::available(), "before": before, "set_ok": ok, "state": predictions::state() }),
            );
            return;
        }
        // `--ax-switch PID on|off`: Chromium's accessibility switch by hand (the cost measurement of the notes), as JSON.
        if let (Some(pid), Some(what)) = (arg("--ax-switch").and_then(|s| s.parse::<i32>().ok()), arg("--ax-switch-to")) {
            use grayling_macos::ax::{Element, names};
            let app = Element::application(pid);
            let on = what == "on";
            let r = app.set_bool(names::ENHANCED_USER_INTERFACE, on);
            let m = app.set_bool(names::MANUAL_ACCESSIBILITY, on);
            out(
                json!({ "kind": "ax_switch", "pid": pid, "to": on, "error": r.err().map_or(0, |e| e.0), "error_manual": m.err().map_or(0, |e| e.0), "reads_back": app.bool(names::ENHANCED_USER_INTERFACE).ok() }),
            );
            return;
        }
        if let Some(pid) = arg("--probe-ax").and_then(|s| s.parse::<i32>().ok()) {
            probe_ax(pid);
            return;
        }
        let seconds: u64 = arg("--seconds").and_then(|s| s.parse().ok()).unwrap_or(60);
        let data = arg("--data")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join(format!("grayling-harness-{}", std::process::id())));
        let _ = std::fs::create_dir_all(&data);
        let e2e = std::env::var("GRAYLING_E2E").is_ok_and(|v| v == "1");
        let t0 = Instant::now();

        // The fonts the app carries, from the repository's folder, as the app does from its resources (`--fonts DIR`).
        let fonts_n = arg("--fonts").map_or(0, |d| grayling_macos::register_fonts(std::path::Path::new(&d)));

        // What the system says about itself goes out as lines too.
        let printer: Arc<Mutex<Instant>> = Arc::new(Mutex::new(t0));
        set_reporter(Some(Arc::new(move |r: Report| {
            let mut j = r.json();
            if let Value::Object(m) = &mut j {
                let t = printer.lock().map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
                m.insert("t".into(), json!(t));
            }
            out(j);
        })));

        let mtm = MainThreadMarker::new().expect("the harness runs on the main thread");
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

        let (sw, sh, scale) = objc2_app_kit::NSScreen::mainScreen(mtm)
            .map_or((0.0, 0.0, 1.0), |s| (s.frame().size.width, s.frame().size.height, s.backingScaleFactor()));
        let trusted = grayling_macos::ax::trusted();
        out(
            json!({ "kind": "harness", "pid": std::process::id(), "trusted": trusted, "e2e": e2e, "seconds": seconds, "os": std::env::consts::ARCH, "fonts_registered": fonts_n, "screen": [sw, sh], "scale": scale, "screens": grayling_macos::MainThread::run(Duration::from_millis(200), grayling_macos::overlay::visible_frames).unwrap_or_default().iter().map(|r| json!([r.x, r.y, r.w, r.h])).collect::<Vec<_>>() }),
        );

        // Does RegisterEventHotKey take Tab, Right, Escape and Ctrl+Space without modifiers (and Control for the last)? Said as `armed`
        // (the keys held) and `hotkey_refused` (with the OSStatus), then everything is let go again.
        grayling_macos::hotkeys::arm(&[Key::Tab, Key::Right, Key::Escape, Key::CtrlSpace]);
        grayling_macos::hotkeys::release_all();

        let clock: Arc<dyn grayling_app::Clock> = Arc::new(SystemClock::new());
        let link = FakeLink::new();
        let t_brain = t0;
        link.set_brain(move |req| {
            let reply = brain(req);
            // What the loop asked and what it was told (lengths and kinds only, never the text).
            let kind = match &reply {
                Reply::Answer(a) if a.fix.is_some() => "fix",
                Reply::Answer(_) => "word",
                Reply::None(_) => "none",
            };
            out(json!({ "kind": "brain", "t": t_brain.elapsed().as_millis() as u64, "text_chars": req.text.chars().count(), "reply": kind, "want": format!("{:?}", req.want) }));
            reply
        });
        let bag = Bag::new(data.join("bag"), Box::new(MemoryKeyStore::new()), clock.clone()).shared();
        let settings = SettingsFile::open(data.join("desktop.json"));
        let system = Tap {
            inner: MacSystem::new(),
            e2e,
            t0,
            no_caret: arg("--no-caret-file").map(std::path::PathBuf::from),
            no_around: arg("--no-around-file").map(std::path::PathBuf::from),
            sign: Default::default(),
        };
        let handle =
            spawn(Config { system: Box::new(system), link: Box::new(link), clock, settings, bag, speech: grayling_app::plain_speech() });
        let handle = match handle {
            Ok(h) => h,
            Err(e) => {
                out(json!({ "kind": "fatal", "error": e }));
                std::process::exit(2);
            }
        };
        if let Some(path) = arg("--ready") {
            let _ = std::fs::write(path, "ready\n");
        }
        out(json!({ "kind": "ready" }));

        // The end: after N seconds the loop is quit (on another thread: the main thread must keep running for the system's last work).
        std::thread::spawn(move || {
            // What the loop says about a screen reader (running, quiet), when it changes: a loop that is quiet suggests nothing.
            let end = Instant::now() + Duration::from_secs(seconds);
            let mut last = None;
            while Instant::now() < end {
                let sr = handle.screen_reader();
                let now = (sr.running, sr.quiet);
                if last != Some(now) {
                    last = Some(now);
                    out(
                        json!({ "kind": "loop_state", "t": t0.elapsed().as_millis() as u64, "screen_reader_running": now.0, "quiet": now.1 }),
                    );
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            handle.quit();
            out(json!({ "kind": "end" }));
            std::process::exit(0);
        });
        app.run();
    }
}
