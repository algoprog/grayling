//! The Windows harness: runs the real loop (`grayling_app::run`) with the real [`WinSystem`] and a fake link that answers like a small
//! brain, and prints one JSON line for each thing that happens, so that `tools/e2e/windows.ps1` can drive programs and read what
//! happened.
//!
//! ```text
//! harness [--seconds N] [--data DIR] [--fonts DIR]   (Windows only)
//! ```
//!
//! The brain: `ques` → `tions`, `tomor` → `row`, `definately ` → the fix `definitely`, `thank ` → the next word `you`. Settings come from
//! `desktop.json` in the data folder (a temporary one when none is given). Lines (`t` is milliseconds since the start):
//!
//! | `ev` | what |
//! |---|---|
//! | `ready`, `end` | the loop runs; the harness ends after N seconds |
//! | `event` | what the system told the loop: `Focus`, `Changed`, `Blur`, `Moved`, `Key(Tab)`, `Sleep` |
//! | `read` | the box read, when it differs from the one before: ids, program, lengths, rectangles, secure/editable/composing, classes |
//! | `fact` | a fact of the system: control type, class, framework, path taken, caret source, HRESULTs (see `diag`) |
//! | `problem` | a problem for the tray (secure desktop, elevated program, hotkey taken, UI Automation unavailable) |
//! | `show` | what the loop asked to draw (yes/no, counts), and `placed`: where the overlay's windows were put |
//! | `arm`, `pass`, `insert`, `replace` | what the loop asked of the system, and whether it worked |
//!
//! Never text: only with `GRAYLING_E2E=1` (the harness of the tests, on test texts) `read` has `text`, `insert` and `replace` the words.

#[cfg(not(windows))]
fn main() {
    eprintln!("the Windows harness runs on Windows only");
}

#[cfg(windows)]
fn main() {
    harness::run();
}

#[cfg(windows)]
mod harness {
    use grayling_app::fake::FakeLink;
    use grayling_app::keys::MemoryKeyStore;
    use grayling_app::link::Reply;
    use grayling_app::system::{BoxState, Event, Key, Rect, Shown, System};
    use grayling_app::{Bag, Config, SettingsFile, SystemClock, spawn};
    use grayling_typing::types::{Answer, Fix, Plan, Request};
    use grayling_windows::{Options, Placed, WinSystem};
    use serde_json::{Value, json};
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    fn e2e() -> bool {
        std::env::var("GRAYLING_E2E").is_ok_and(|v| v == "1")
    }

    struct Out {
        start: Instant,
    }

    static OUT: std::sync::OnceLock<Out> = std::sync::OnceLock::new();
    /// Lines go to a thread that prints them, so that a stdout that blocks never holds up the loop or the system's threads.
    static LINES: std::sync::OnceLock<Mutex<Sender<String>>> = std::sync::OnceLock::new();

    fn start_writer() {
        let (tx, rx) = channel::<String>();
        let _ = LINES.set(Mutex::new(tx));
        std::thread::spawn(move || {
            use std::io::Write;
            let mut out = std::io::stdout();
            while let Ok(l) = rx.recv() {
                let _ = writeln!(out, "{l}");
                let _ = out.flush();
            }
        });
    }

    /// One JSON line on stdout.
    fn line(ev: &str, mut v: Value) {
        let t = OUT.get().map_or(0, |o| o.start.elapsed().as_millis() as u64);
        if let Some(o) = v.as_object_mut() {
            o.insert("t".into(), json!(t));
            o.insert("ev".into(), json!(ev));
        }
        match LINES.get().and_then(|l| l.lock().ok().map(|l| l.send(v.to_string()))) {
            Some(_) => {}
            None => println!("{v}"),
        }
    }

    fn rect(r: &Option<Rect>) -> Value {
        match r {
            Some(r) => json!([r.x.round(), r.y.round(), r.w.round(), r.h.round()]),
            None => Value::Null,
        }
    }

    fn key_name(k: Key) -> &'static str {
        match k {
            Key::Tab => "Tab",
            Key::Right => "Right",
            Key::Escape => "Escape",
            Key::CtrlSpace => "CtrlSpace",
        }
    }

    /// The system the loop gets: the real one, and a line for everything that passes through.
    struct Tap {
        inner: WinSystem,
        last_read: Option<Value>,
        /// How long each read took (microseconds), and when the text last changed (the loop's `Changed`), for the latency of the grey text.
        reads: Arc<Mutex<Vec<u64>>>,
        last_changed: Arc<Mutex<Option<Instant>>>,
        /// What `screen_reader` said last.
        sign: std::sync::atomic::AtomicBool,
        /// The monitors' rectangles last asked for (a line is printed when they change).
        screens: Mutex<Vec<Rect>>,
        /// While this file exists the text around the box is not read (to measure what it costs).
        no_around: Option<std::path::PathBuf>,
    }

    impl System for Tap {
        fn start(&mut self, events: Sender<Event>) -> Result<(), String> {
            let (tx, rx) = channel::<Event>();
            let changed = self.last_changed.clone();
            std::thread::spawn(move || {
                while let Ok(e) = rx.recv() {
                    if matches!(e, Event::Changed | Event::Focus)
                        && let Ok(mut c) = changed.lock()
                    {
                        *c = Some(Instant::now());
                    }
                    let name = match e {
                        Event::Key(k) => format!("Key({})", key_name(k)),
                        other => format!("{other:?}"),
                    };
                    line("event", json!({ "kind": name }));
                    if events.send(e).is_err() {
                        break;
                    }
                }
            });
            self.inner.start(tx)?;
            if let Some(cell) = self.inner.placed_cell() {
                std::thread::spawn(move || watch_placed(cell));
            }
            Ok(())
        }

        fn read(&mut self) -> Option<BoxState> {
            if let Some(f) = &self.no_around {
                grayling_windows::set_text_around(!f.exists());
            }
            let t0 = Instant::now();
            let b = self.inner.read();
            if let Ok(mut r) = self.reads.lock() {
                r.push(t0.elapsed().as_micros() as u64);
            }
            let v = match &b {
                Some(b) => {
                    let mut v = json!({
                        "id": b.id, "pid": b.app.pid, "exe": b.app.exe, "name": b.app.name,
                        "before": b.before.chars().count(), "picked": b.picked.chars().count(), "after": b.after.chars().count(),
                        "caret": rect(&b.caret), "bounds": rect(&b.bounds), "secure": b.secure, "editable": b.editable,
                        "composing": b.composing, "rtl": b.rtl, "classes": b.classes, "own_suggestions": b.own_suggestions,
                        // The text around the box: its length in characters and a hash of its last 40 (null: none), and how many reads of it
                        // the system has made so far (a program the loop does not want has none).
                        "around": b.around.as_ref().map(|a| a.chars().count()),
                        "around_tail": b.around.as_ref().map(|a| grayling_windows::tail_hash(a, 40)),
                        "around_reads": grayling_windows::around_reads(),
                        "font": b.font.as_ref().map(|f| json!({"family": f.family, "size": f.size, "color": f.color, "bold": f.bold, "italic": f.italic})),
                    });
                    if e2e() {
                        v["text"] = json!(b.text());
                        v["caret_at"] = json!(b.before.chars().count());
                        v["text_around"] = json!(b.around);
                    }
                    v
                }
                None => json!({ "box": null, "unanswered": self.inner.unanswered() }),
            };
            if self.last_read.as_ref() != Some(&v) {
                line("read", v.clone());
                self.last_read = Some(v);
            }
            b
        }

        fn read_limit(&self) -> Duration {
            self.inner.read_limit()
        }

        fn unanswered(&self) -> bool {
            self.inner.unanswered()
        }

        fn screens(&self) -> Vec<Rect> {
            let now = self.inner.screens();
            if let Ok(mut last) = self.screens.lock()
                && *last != now
            {
                line("screens", json!({ "rects": now.iter().map(|r| rect(&Some(*r))).collect::<Vec<_>>() }));
                *last = now.clone();
            }
            now
        }

        fn insert(&mut self, text: &str) -> bool {
            let ok = self.inner.insert(text);
            let mut v = json!({ "chars": text.chars().count(), "ok": ok });
            if e2e() {
                v["text"] = json!(text);
            }
            line("insert", v);
            ok
        }

        fn replace(&mut self, b: &BoxState, start: usize, end: usize, word: &str) -> bool {
            let ok = self.inner.replace(b, start, end, word);
            let mut v = json!({ "start": start, "end": end, "chars": word.chars().count(), "ok": ok });
            if e2e() {
                v["word"] = json!(word);
            }
            line("replace", v);
            ok
        }

        fn show(&mut self, v: &Shown) {
            self.inner.show(v);
            // From the first change that this answer follows to the moment it was handed to the overlay.
            let since = if v.grey.is_some() || v.chip.is_some() {
                self.last_changed.lock().ok().and_then(|mut c| c.take()).map(|t| t.elapsed().as_millis() as u64)
            } else {
                None
            };
            let mut j = json!({
                "since_change_ms": since,
                "shown": !v.is_empty(),
                "grey": v.grey.as_ref().map(|g| json!({"word": g.word.chars().count(), "next": g.next.chars().count(), "mid": g.mid})),
                "chip": v.chip.as_ref().map(|c| json!({"tab": c.tab})),
                "marks": v.marks.len(), "caret": rect(&v.caret), "box": rect(&v.bounds),
            });
            if e2e() {
                if let Some(g) = &v.grey {
                    j["grey_text"] = json!([g.word, g.next]);
                }
                if let Some(c) = &v.chip {
                    j["chip_text"] = json!([c.typed, c.word]);
                }
            }
            line("show", j);
        }

        fn arm(&mut self, keys: &[Key]) {
            self.inner.arm(keys);
            line("arm", json!({ "keys": keys.iter().map(|k| key_name(*k)).collect::<Vec<_>>() }));
        }

        fn pass(&mut self, key: Key) {
            self.inner.pass(key);
            line("pass", json!({ "key": key_name(key) }));
        }

        fn permission(&self) -> bool {
            self.inner.permission()
        }

        fn wanted(&mut self, on: bool) {
            self.inner.wanted(on);
            // (How many reads of the text around the system has begun, as `set(false)` returned: from then on it does not move.)
            line("wanted", json!({ "on": on, "around_reads": grayling_windows::around_reads() }));
        }

        fn ask_permission(&mut self) {
            self.inner.ask_permission()
        }

        fn stop(&mut self) {
            self.inner.stop();
        }

        fn screen_reader(&self) -> bool {
            // Told when it changes (the loop asks at every focus and every 2 s).
            let now = self.inner.screen_reader();
            if self.sign.swap(now, std::sync::atomic::Ordering::SeqCst) != now {
                line("screen_reader", json!({ "running": now }));
            }
            now
        }

        fn announce(&mut self, text: &str) {
            line("announce", json!({ "chars": text.chars().count() }));
            self.inner.announce(text);
        }
    }

    /// Prints where the overlay's windows are, when that changes.
    fn watch_placed(cell: Arc<Mutex<Placed>>) {
        let mut prev = Placed::default();
        loop {
            std::thread::sleep(Duration::from_millis(40));
            let now = cell.lock().map(|p| *p).unwrap_or_default();
            if now != prev {
                line("placed", json!({ "grey": rect(&now.grey), "chip": rect(&now.chip), "marks": rect(&now.marks) }));
                prev = now;
            }
        }
    }

    /// The word being typed at the end of `text`.
    fn answer(word: &str, next: &str) -> Answer {
        Answer {
            word: word.into(),
            next: next.into(),
            conf: 0.95,
            conf_next: if next.is_empty() { 0.0 } else { 0.8 },
            show: true,
            show_next: !next.is_empty(),
            plan: Some(Plan::Mix),
            ..Answer::default()
        }
    }

    /// The words typed wrong that the brain knows (the test uses a new one each time: a word kept with Esc is never offered again).
    const TYPOS: [(&str, &str); 20] = [
        ("definately", "definitely"),
        ("recieve", "receive"),
        ("seperate", "separate"),
        ("occured", "occurred"),
        ("untill", "until"),
        ("wich", "which"),
        ("accomodate", "accommodate"),
        ("arguement", "argument"),
        ("beleive", "believe"),
        ("calender", "calendar"),
        ("commited", "committed"),
        ("enviroment", "environment"),
        ("goverment", "government"),
        ("harrass", "harass"),
        ("immediatly", "immediately"),
        ("knowlege", "knowledge"),
        ("libary", "library"),
        ("neccessary", "necessary"),
        ("occassion", "occasion"),
        ("publically", "publicly"),
    ];

    /// A small brain: knows a few words.
    fn brain(r: &Request) -> Reply {
        let t = r.text.as_str();
        // (Chromium may give no line break between the lines of a contenteditable, or \r\n.)
        let lines = t.replace(['\n', '\r'], "");
        let a = if lines.ends_with("Hi,m") {
            // The web apps page (tools/e2e/windows.ps1, fonts): "Hi," and "m" on a line of its own, as in a mail; lines of two short words.
            Some(answer("y", " name"))
        } else if t.ends_with("ques") {
            Some(answer("tions", ""))
        } else if t.ends_with("tomor") {
            Some(answer("row", ""))
        } else if let Some((typed, right)) = TYPOS.iter().find(|(typed, _)| t.ends_with(&format!("{typed} "))) {
            Some(Answer {
                show: false,
                fix: Some(Fix { back: typed.len() as i64 + 1, typed: (*typed).into(), word: (*right).into(), conf: 0.99, open: false }),
                ..answer("", "")
            })
        } else if t.ends_with("thank ") {
            Some(answer("", "you"))
        } else {
            None
        };
        match a {
            Some(a) => Reply::Answer(Box::new(a)),
            None => Reply::None(grayling_app::link::NoAnswer::Dropped),
        }
    }

    /// How long reads took: the number, the median, the 95th percentile and the longest, in milliseconds.
    fn stats(reads: &Arc<Mutex<Vec<u64>>>) {
        let mut v = reads.lock().map(|r| r.clone()).unwrap_or_default();
        if v.is_empty() {
            return;
        }
        v.sort_unstable();
        let at = |p: f64| v[((v.len() - 1) as f64 * p) as usize] as f64 / 1000.0;
        line("stats", json!({ "reads": v.len(), "p50_ms": at(0.5), "p95_ms": at(0.95), "max_ms": at(1.0) }));
    }

    /// `--probe-keys`: holds Tab, Right, Escape and Ctrl+Space as hotkeys with no loop, and prints each press (the test presses them).
    fn probe_keys(seconds: u64) {
        let system = WinSystem::with_options(Options {
            log: Some(Box::new(|m| line("fact", json!({ "msg": m })))),
            problems: Some(Box::new(|p| line("problem", json!({ "msg": p.to_string() })))),
        });
        let mut tap = Tap {
            inner: system,
            last_read: None,
            reads: Arc::new(Mutex::new(Vec::new())),
            last_changed: Arc::new(Mutex::new(None)),
            sign: Default::default(),
            screens: Default::default(),
            no_around: None,
        };
        let (tx, rx) = channel::<Event>();
        if let Err(e) = tap.start(tx) {
            line("problem", json!({ "msg": format!("start: {e}") }));
            return;
        }
        tap.arm(&[Key::Tab, Key::Right, Key::Escape, Key::CtrlSpace]);
        line("ready", json!({ "probe": "keys" }));
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(seconds) {
            if let Ok(Event::Key(k)) = rx.recv_timeout(Duration::from_millis(100)) {
                line("pressed", json!({ "key": key_name(k) }));
            }
        }
        tap.arm(&[]);
        tap.stop();
        line("end", json!({}));
    }

    /// `--gallery --box x,y,w,h --low x,y,w,h`: draws states the loop does not make and waits, after each, for the test to take a picture
    /// and create the file `next` in the data folder: a chip over a word typed wrong (Tab's, and not), a suggestion with no caret under a
    /// box and (a box low on the screen) above it, a word inside a text.
    fn gallery(args: &[String], data: &std::path::Path) {
        use grayling_windows::{ChipDraw, Frame, Where};
        let rect = |name: &str| -> Rect {
            let v: Vec<f64> = args
                .iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
                .map(|s| s.split(',').filter_map(|n| n.parse().ok()).collect())
                .unwrap_or_default();
            if v.len() == 4 { Rect::new(v[0], v[1], v[2], v[3]) } else { Rect::new(100.0, 100.0, 500.0, 200.0) }
        };
        let (b, low) = (rect("--box"), rect("--low"));
        let mut sys = WinSystem::with_options(Options { log: Some(Box::new(|m| line("fact", json!({ "msg": m })))), problems: None });
        let (tx, _rx) = channel::<Event>();
        if let Err(e) = sys.start(tx) {
            line("problem", json!({ "msg": format!("start: {e}") }));
            return;
        }
        let chip = |bar: bool, pre: &str, strong: &str, post: &str, rest: &str, dim: bool, at: Where| ChipDraw {
            bar,
            pre: pre.into(),
            strong: strong.into(),
            post: post.into(),
            rest: rest.into(),
            cap: Some("Tab".into()),
            cap_dim: dim,
            changed: Vec::new(),
            at,
        };
        let word = Rect::new(b.x + 60.0, b.y + 40.0, 80.0, 20.0);
        let states: Vec<(&str, Frame)> = vec![
            (
                "typo",
                Frame {
                    chip: Some(chip(true, "re", "ce", "ive", "", false, Where::Over(word))),
                    marks: vec![word],
                    opacity: 0.55,
                    ..Frame::default()
                },
            ),
            (
                "typo-tab-not-its",
                Frame {
                    chip: Some(chip(true, "re", "ce", "ive", "", true, Where::Over(word))),
                    marks: vec![word],
                    opacity: 0.55,
                    ..Frame::default()
                },
            ),
            (
                "suggest-over-caret",
                Frame { chip: Some(chip(false, "hello", "", "", " there", false, Where::Over(word))), opacity: 0.55, ..Frame::default() },
            ),
            (
                "suggest-no-caret-under-box",
                Frame { chip: Some(chip(false, "ques", "", "", "tion", false, Where::Box(b))), opacity: 0.55, ..Frame::default() },
            ),
            (
                "suggest-no-caret-above-box",
                Frame { chip: Some(chip(false, "ques", "", "", "tion", false, Where::Box(low))), opacity: 0.55, ..Frame::default() },
            ),
            (
                "typo-no-word-rect",
                Frame { chip: Some(chip(true, "re", "ce", "ive", "", false, Where::Box(b))), opacity: 0.55, ..Frame::default() },
            ),
        ];
        line("ready", json!({ "gallery": states.len() }));
        for (name, frame) in states {
            sys.draw(frame);
            std::thread::sleep(Duration::from_millis(300));
            line(
                "gallery",
                json!({ "name": name, "placed": sys.placed().map(|p| json!({"chip": rect_arr(&p.chip), "marks": rect_arr(&p.marks)})) }),
            );
            let t0 = Instant::now();
            while !data.join("next").exists() && t0.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = std::fs::remove_file(data.join("next"));
        }
        sys.draw(Frame::default());
        sys.stop();
        line("end", json!({}));
    }

    fn rect_arr(r: &Option<Rect>) -> Value {
        rect(r)
    }

    pub fn run() {
        // Per-monitor-v2 DPI aware, before any window: every rectangle is in physical pixels.
        // SAFETY: sets the process's DPI awareness; no pointers.
        unsafe {
            let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
                windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            );
        }
        let _ = OUT.set(Out { start: Instant::now() });
        start_writer();
        // A panic anywhere says so in the log and on stderr (the harness is a test: it should not die quietly).
        std::panic::set_hook(Box::new(|info| {
            line("problem", json!({ "msg": format!("panic: {info}") }));
            eprintln!("panic: {info}");
        }));
        std::thread::spawn(|| {
            // A heartbeat: when the lines stop, the process is hung or gone.
            loop {
                std::thread::sleep(Duration::from_secs(5));
                line("beat", json!({}));
            }
        });
        let args: Vec<String> = std::env::args().collect();
        let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
        let seconds: u64 = arg("--seconds").and_then(|s| s.parse().ok()).unwrap_or(60);
        if args.iter().any(|a| a == "--gallery") {
            let d = std::path::PathBuf::from(arg("--data").unwrap_or_else(|| ".".into()));
            let _ = std::fs::create_dir_all(&d);
            gallery(&args, &d);
            return;
        }
        if args.iter().any(|a| a == "--probe-keys") {
            probe_keys(seconds);
            return;
        }
        let temp;
        let data = match arg("--data") {
            Some(d) => std::path::PathBuf::from(d),
            None => {
                temp = std::env::temp_dir().join(format!("grayling-harness-{}", std::process::id()));
                temp.clone()
            }
        };
        let _ = std::fs::create_dir_all(&data);
        // The fonts the app carries (apps/desktop/src-tauri/fonts): the app finds them in its resources, the harness is told.
        if let Some(d) = arg("--fonts") {
            grayling_windows::use_fonts(std::path::Path::new(&d));
        }
        let system = WinSystem::with_options(Options {
            log: Some(Box::new(|m| line("fact", json!({ "msg": m })))),
            problems: Some(Box::new(|p| line("problem", json!({ "msg": p.to_string() })))),
        });
        let link = FakeLink::new();
        link.set_brain(brain);
        let reads: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let clock = Arc::new(SystemClock::new());
        let bag = Bag::new(grayling_app::bag_dir(&data), Box::new(MemoryKeyStore::new()), clock.clone()).shared();
        let config = Config {
            system: Box::new(Tap {
                inner: system,
                last_read: None,
                reads: reads.clone(),
                last_changed: Arc::new(Mutex::new(None)),
                sign: Default::default(),
                screens: Default::default(),
                no_around: arg("--no-around-file").map(std::path::PathBuf::from),
            }),
            link: Box::new(link),
            clock,
            settings: SettingsFile::open(grayling_app::settings_path(&data)),
            bag,
            speech: grayling_app::plain_speech(),
        };
        let handle = match spawn(config) {
            Ok(h) => h,
            Err(e) => {
                line("problem", json!({ "msg": format!("the loop did not start: {e}") }));
                std::process::exit(2);
            }
        };
        line("ready", json!({ "seconds": seconds, "e2e": e2e(), "data": data.display().to_string() }));
        let t0 = Instant::now();
        // Ends after the time, or when a file `stop` appears in the data folder (the test says so, to get the statistics).
        let mut last_stats = Instant::now();
        while t0.elapsed() < Duration::from_secs(seconds) && handle.is_running() && !data.join("stop").exists() {
            std::thread::sleep(Duration::from_millis(100));
            // The test asks for the numbers of a stretch: a file `stats-reset` starts one (the reads so far are forgotten), `stats-now` says them.
            if data.join("stats-reset").exists() {
                let _ = std::fs::remove_file(data.join("stats-reset"));
                if let Ok(mut r) = reads.lock() {
                    r.clear();
                }
            }
            if data.join("stats-now").exists() {
                let _ = std::fs::remove_file(data.join("stats-now"));
                stats(&reads);
            }
            if last_stats.elapsed() > Duration::from_secs(10) {
                stats(&reads);
                last_stats = Instant::now();
            }
        }
        stats(&reads);
        handle.quit();
        line("end", json!({}));
    }
}
