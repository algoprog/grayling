//! `grayling try`: a one-line text box in the terminal, to see how the suggestions feel. It is driven by `grayling-typing`'s `Suggester`,
//! the rules the apps use (when to ask, what shows, what Tab, → and Esc do), so that it behaves as they do; only the box is
//! different: here it is a line of text with the caret at its end.
//!
//! Type; the rest of the word shows in grey after the cursor (and the next word, dimmer); Tab takes the word, → takes it and the next
//! one, Esc hides it. A word typed wrong is underlined, with the fix in a line below (Tab puts it in, Esc keeps the word as typed).
//! Enter starts a new line; Ctrl+C ends. The time of each suggestion is shown.
//!
//! `--fake` needs no host and no models: the answers come from the fake brain's list of words.

use std::collections::VecDeque;
use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event as Term, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::style::{Attribute, Color, Print, ResetColor, SetAttribute, SetForegroundColor};
use crossterm::terminal::{self, Clear, ClearType};
use crossterm::{cursor, queue};
use grayling_protocol::client::{Client, ClientError};
use grayling_protocol::messages as wire;
use grayling_typing::logic::text_of;
use grayling_typing::types::{Answer, Fix, Plan, Request, Surface, Want};
use grayling_typing::{Effect, Field, Gate, Key, Place, Suggester, View};

use crate::cli::options;

/// Where the answers come from.
enum Backend {
    Host(std::sync::Arc<grayling_protocol::Kept>),
    /// The fake brain's list, in this process.
    Fake,
}

/// An answer on its way: the suggester's id of the request, the host's (to cancel), when it was sent, and where it will arrive.
struct Flight {
    request_id: u64,
    host_id: Option<u64>,
    sent: Instant,
    rx: Receiver<Result<wire::Suggestion, ClientError>>,
}

fn to_wire(r: &Request) -> wire::SuggestRequest {
    wire::SuggestRequest {
        surface: match r.surface {
            Surface::Chat => wire::Surface::Chat,
            Surface::Doc => wire::Surface::Doc,
            Surface::Text => wire::Surface::Text,
        },
        text: r.text.clone(),
        reply: r.reply.clone(),
        prev: r.prev.clone(),
        doc: r.doc.clone(),
        session: r.session.clone(),
        after: r.after.clone(),
        apart: r.apart,
        want: if r.want == Some(Want::Fix) { wire::Want::Fix } else { wire::Want::All },
        fix: true,
        precision: Some(0.2),
        tab: Some("try".into()),
        ..Default::default()
    }
}

fn from_wire(a: &wire::Answer) -> Answer {
    Answer {
        word: a.word.clone(),
        next: a.next.clone(),
        conf: a.conf,
        conf_next: a.conf_next,
        show: a.show,
        show_next: a.show_next,
        plan: Some(match a.plan {
            wire::Plan::Mix => Plan::Mix,
            wire::Plan::Llm => Plan::Llm,
            wire::Plan::Slm => Plan::Slm,
        }),
        lang: a.lang.clone(),
        model: a.model.clone(),
        ms: Some(a.ms.total),
        fix: a.fix.as_ref().map(|f| Fix { back: f.back as i64, typed: f.typed.clone(), word: f.word.clone(), conf: f.conf, open: f.open }),
    }
}

impl Backend {
    fn ask(&self, req: &Request, request_id: u64) -> Flight {
        let wire_req = to_wire(req);
        match self {
            Backend::Host(k) => match k.up(Duration::from_millis(300)).suggest_async(&wire_req) {
                Ok((host_id, rx)) => Flight { request_id, host_id: Some(host_id), sent: Instant::now(), rx },
                Err(e) => {
                    let (tx, rx) = channel();
                    let _ = tx.send(Err(e));
                    Flight { request_id, host_id: None, sent: Instant::now(), rx }
                }
            },
            Backend::Fake => {
                let (tx, rx) = channel();
                let _ = tx.send(Ok(wire::Suggestion::Answer(Box::new(crate::fake::answer_for(&wire_req)))));
                Flight { request_id, host_id: None, sent: Instant::now(), rx }
            }
        }
    }

    fn cancel(&self, f: &Flight) {
        if let (Backend::Host(k), Some(id)) = (self, f.host_id) {
            let _ = k.current().cancel(id);
        }
    }
}

/// Puts the terminal back as it was, however the program ends.
struct Raw;

impl Raw {
    fn on() -> std::io::Result<Raw> {
        terminal::enable_raw_mode()?;
        Ok(Raw)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        let mut o = std::io::stdout();
        let _ = queue!(o, cursor::Show, ResetColor, SetAttribute(Attribute::Reset));
        let _ = o.flush();
        let _ = terminal::disable_raw_mode();
    }
}

/// What the box and its line of facts hold.
struct Screen {
    last_ms: Option<f64>,
    times: Vec<f64>,
    note: String,
    plan: String,
}

/// Draws the box: the text with the marks underlined and the grey words after the caret; the fix; the facts.
fn draw(s: &Suggester, scr: &Screen, field: &Field) -> std::io::Result<()> {
    let mut o = std::io::stdout();
    let view: &View = s.view();
    let text = text_of(field);
    let caret = field.before.len();
    queue!(o, cursor::Hide, cursor::MoveToColumn(0), Clear(ClearType::CurrentLine), Print("> "))?;
    // The text, with the marked stretches underlined.
    let mut at = 0;
    let mut marks: Vec<_> = view
        .marks
        .iter()
        .filter(|m| m.start >= at && m.end <= text.len() && text.is_char_boundary(m.start) && text.is_char_boundary(m.end))
        .collect();
    marks.sort_by_key(|m| m.start);
    for m in marks {
        if m.start < at {
            continue;
        }
        queue!(o, Print(&text[at..m.start]))?;
        queue!(
            o,
            SetAttribute(Attribute::Underlined),
            SetForegroundColor(Color::Red),
            Print(&text[m.start..m.end]),
            ResetColor,
            SetAttribute(Attribute::NoUnderline)
        )?;
        at = m.end;
    }
    queue!(o, Print(&text[at..]))?;
    // The grey words after the caret (at the end of the text: the caret is there).
    if let Some(g) = &view.grey {
        queue!(o, SetForegroundColor(Color::DarkGrey), Print(&g.word))?;
        queue!(o, SetAttribute(Attribute::Dim), Print(&g.next), SetAttribute(Attribute::NormalIntensity), ResetColor)?;
    }
    // The fix.
    queue!(o, cursor::MoveDown(1), cursor::MoveToColumn(0), Clear(ClearType::CurrentLine))?;
    if let Some(f) = &view.fix {
        queue!(
            o,
            Print("  "),
            SetForegroundColor(Color::Red),
            Print(&f.typed),
            ResetColor,
            Print(" → "),
            SetForegroundColor(Color::Green),
            Print(&f.word),
            ResetColor,
            SetForegroundColor(Color::DarkGrey),
            Print(if f.tab { "   Tab puts it in, Esc keeps it" } else { "" }),
            ResetColor
        )?;
    }
    // The facts.
    queue!(o, cursor::MoveDown(1), cursor::MoveToColumn(0), Clear(ClearType::CurrentLine), SetForegroundColor(Color::DarkGrey))?;
    let mut facts = Vec::new();
    if let Some(ms) = scr.last_ms {
        let mut sorted = scr.times.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let p50 = sorted.get(sorted.len() / 2).copied().unwrap_or(ms);
        facts.push(format!("{ms:.0} ms (median {p50:.0} ms over {})", scr.times.len()));
    }
    if !scr.plan.is_empty() {
        facts.push(scr.plan.clone());
    }
    if !scr.note.is_empty() {
        facts.push(scr.note.clone());
    }
    queue!(o, Print(if facts.is_empty() { "  ".to_string() } else { format!("  {}", facts.join(" · ")) }), ResetColor)?;
    // The caret.
    let caret_col = 2 + text[..caret.min(text.len())].chars().count() as u16;
    queue!(o, cursor::MoveUp(2), cursor::MoveToColumn(caret_col), cursor::Show)?;
    o.flush()
}

fn explain_not_set_up(detail: &str) {
    eprintln!("The models are not set up yet: {detail}");
}

/// Asks whether to set up now; true when it was done.
fn offer_setup() -> bool {
    let paths = match grayling_protocol::paths::Paths::resolve() {
        Ok(p) => p,
        Err(_) => return false,
    };
    let fetch = crate::setup::fetcher(&paths.data, &paths.cache);
    let mb = fetch.download_bytes(Some(grayling_fetch::Quant::Q8)) >> 20;
    let small = fetch.download_bytes(None) >> 20;
    eprint!(
        "Set them up now? It downloads about {} (the small model alone: about {}), once. [y/N] ",
        if mb >= 1024 { format!("{:.1} GB", mb as f64 / 1024.0) } else { format!("{mb} MB") },
        if small >= 1024 { format!("{:.1} GB", small as f64 / 1024.0) } else { format!("{small} MB") }
    );
    let _ = std::io::stderr().flush();
    let mut l = String::new();
    if std::io::stdin().read_line(&mut l).is_err() || !matches!(l.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        return false;
    }
    crate::cli::run(vec!["setup".into()]) == ExitCode::SUCCESS
}

pub fn run(rest: &[String]) -> ExitCode {
    let mut fake = false;
    for a in rest {
        match a.as_str() {
            "--fake" => fake = true,
            other => {
                eprintln!("grayling try: not understood: {other}\n(grayling try --help says how)");
                return ExitCode::from(2);
            }
        }
    }
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        eprintln!("grayling try needs a terminal");
        return ExitCode::from(1);
    }
    // (`GRAYLING_FAKE=1` is the host's brain: this is still a client of it. `--fake` is the box's own.)
    let backend = if fake {
        Backend::Fake
    } else {
        let c = match Client::connect_or_start(&options(), |_| {}) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("grayling try: {e}");
                return ExitCode::from(1);
            }
        };
        match c.state() {
            Ok(st) if st.status.state == wire::State::Waiting => {
                explain_not_set_up(st.status.detail.as_deref().unwrap_or("it sets itself up the first time it is used"));
                if !offer_setup() {
                    eprintln!("Run `grayling setup` to set them up, or `grayling try --fake` to try the box without the models.");
                    return ExitCode::from(1);
                }
            }
            Ok(st) if matches!(st.status.state, wire::State::Failed | wire::State::Off) => {
                eprintln!("grayling try: {}", st.status.detail.unwrap_or_else(|| "word suggestions are not available".into()));
                return ExitCode::from(1);
            }
            Ok(_) => {}
            Err(e) => {
                eprintln!("grayling try: {e}");
                return ExitCode::from(1);
            }
        }
        let _ = c.warm();
        Backend::Host(grayling_protocol::Kept::new(c))
    };
    match drive(&backend) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("grayling try: {e}");
            ExitCode::from(1)
        }
    }
}

fn drive(backend: &Backend) -> std::io::Result<()> {
    let mut out = std::io::stdout();
    println!("grayling try: type; Tab takes the word, → takes it and the next one, Esc hides it, Enter starts a new line, Ctrl+C ends.\n");
    // Room for the box: a line, the fix, the facts.
    println!("\n\n");
    let _raw = Raw::on()?;
    // Back to the first of them: the box draws with moves relative to where the cursor is (no asking the terminal where that is).
    queue!(out, cursor::MoveUp(3), cursor::MoveToColumn(0))?;
    out.flush()?;
    let t0 = Instant::now();
    let now = || t0.elapsed().as_millis() as u64;
    let mut s = Suggester::new(Place::Other, "grayling-try");
    s.set_gate(Gate::ON);
    let mut field = Field::new("", "");
    let mut scr = Screen { last_ms: None, times: Vec::new(), note: String::new(), plan: String::new() };
    let mut flights: Vec<Flight> = Vec::new();
    let mut wake: Option<u64> = None;
    let mut counts = grayling_typing::Counts::default();
    let mut kept: Vec<String> = Vec::new();
    let mut work: VecDeque<Effect> = VecDeque::new();
    let mut loading_since: Option<Instant> = None;

    macro_rules! effects {
        ($e:expr) => {{
            work.extend($e);
            while let Some(eff) = work.pop_front() {
                match eff {
                    Effect::Show(_) => {}
                    Effect::Ask { request_id, request } => flights.push(backend.ask(&request, request_id)),
                    Effect::Cancel { request_id } => {
                        if let Some(i) = flights.iter().position(|f| f.request_id == request_id) {
                            let f = flights.remove(i);
                            backend.cancel(&f);
                        }
                    }
                    Effect::Insert(t) => {
                        field.before.push_str(&t);
                        work.extend(s.applied(now(), Some(field.clone())));
                    }
                    Effect::Replace { start, end, word } => {
                        let mut text = text_of(&field);
                        if start <= end && end <= text.len() && text.is_char_boundary(start) && text.is_char_boundary(end) {
                            let caret_from_end = text.len() - field.before.len();
                            text.replace_range(start..end, &word);
                            let at = text.len() - caret_from_end;
                            field = Field::new(text[..at].to_string(), text[at..].to_string());
                            work.extend(s.applied(now(), Some(field.clone())));
                        } else {
                            work.extend(s.apply_failed(now(), Some(field.clone())));
                        }
                    }
                    Effect::Count(c) => {
                        let a = counts.to_array();
                        let b = c.to_array();
                        counts = grayling_typing::Counts::from_array(std::array::from_fn(|i| a[i].saturating_add(b[i])));
                    }
                    Effect::Judge { .. } => {}
                    Effect::KeepWord(w) => kept.push(w),
                    Effect::WakeAt(t) => wake = Some(t),
                }
            }
        }};
    }

    effects!(s.sync(now(), Some(field.clone())));
    draw(&s, &scr, &field)?;
    'main: loop {
        let mut changed = false;
        if event::poll(Duration::from_millis(8))? {
            match event::read()? {
                Term::Key(k) if k.kind != KeyEventKind::Release => {
                    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                    let plain = k.modifiers.difference(KeyModifiers::SHIFT).is_empty();
                    match k.code {
                        KeyCode::Char('c') if ctrl => break 'main,
                        KeyCode::Char('d') if ctrl => break 'main,
                        KeyCode::Char('u') if ctrl => {
                            field = Field::new("", "");
                            effects!(s.sync(now(), Some(field.clone())));
                        }
                        KeyCode::Char(c) if !ctrl && !k.modifiers.contains(KeyModifiers::ALT) => {
                            field.before.push(c);
                            effects!(s.sync(now(), Some(field.clone())));
                        }
                        KeyCode::Backspace => {
                            field.before.pop();
                            effects!(s.sync(now(), Some(field.clone())));
                        }
                        KeyCode::Enter => {
                            field = Field::new("", "");
                            effects!(s.sync(now(), Some(field.clone())));
                        }
                        KeyCode::Tab | KeyCode::Right | KeyCode::Esc if plain => {
                            let key = match k.code {
                                KeyCode::Tab => Key::Tab,
                                KeyCode::Right => Key::Right,
                                _ => Key::Escape,
                            };
                            if s.takes(key) {
                                let (_, e) = s.key(now(), key, Some(field.clone()));
                                effects!(e);
                            }
                        }
                        _ => {}
                    }
                    changed = true;
                }
                Term::Resize(..) => changed = true,
                _ => {}
            }
        }
        // Answers that came.
        let mut i = 0;
        while i < flights.len() {
            match flights[i].rx.try_recv() {
                Err(TryRecvError::Empty) => i += 1,
                got => {
                    let f = flights.remove(i);
                    let ms = f.sent.elapsed().as_secs_f64() * 1000.0;
                    let answer = match got {
                        Ok(Ok(wire::Suggestion::Answer(a))) => {
                            scr.last_ms = Some(ms);
                            scr.times.push(ms);
                            scr.plan = match (a.plan, a.model.as_deref()) {
                                (wire::Plan::Mix, m) => {
                                    format!("both models{}", m.map(|m| format!(", {m} small model")).unwrap_or_default())
                                }
                                (wire::Plan::Llm, _) => "language model".into(),
                                (wire::Plan::Slm, m) => format!("small model{}", m.map(|m| format!(" ({m})")).unwrap_or_default()),
                            } + &a.lang.as_ref().map(|l| format!(", {l}")).unwrap_or_default();
                            scr.note.clear();
                            loading_since = None;
                            Some(from_wire(&a))
                        }
                        Ok(Ok(wire::Suggestion::None(why))) => {
                            scr.note = match why.as_str() {
                                "starting" => {
                                    loading_since.get_or_insert_with(Instant::now);
                                    "loading the models…".to_string()
                                }
                                "dropped" => String::new(),
                                other => format!("no suggestion: {other}"),
                            };
                            None
                        }
                        Ok(Err(e)) => {
                            scr.note = format!("{e}");
                            None
                        }
                        Err(_) => None,
                    };
                    effects!(s.answered(now(), f.request_id, answer, Some(field.clone())));
                    changed = true;
                }
            }
        }
        // While the models load, the box asks again now and then.
        if loading_since.is_some() && flights.is_empty() && now() % 400 < 10 {
            effects!(s.sync(now(), Some(Field::new(field.before.clone(), field.after.clone()))));
        }
        if wake.is_some_and(|w| now() >= w) {
            wake = None;
            effects!(s.tick(now(), Some(field.clone())));
            changed = true;
        }
        if changed {
            draw(&s, &scr, &field)?;
        }
    }
    // What was counted, to the host (counts only, never any text), and the words kept.
    if let Backend::Host(k) = backend {
        let c = k.up(Duration::from_secs(1));
        let counts: wire::Counts = serde_json::from_value(serde_json::to_value(counts).unwrap_or_default()).unwrap_or_default();
        let _ = c.usage(&counts, None);
        for w in kept {
            let _ = c.keep(&w);
        }
        k.close();
    }
    queue!(out, cursor::MoveDown(3), cursor::MoveToColumn(0), Print("\r\n"))?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_and_answers_cross_over() {
        let r = Request { text: "Hello w".into(), after: Some(" there".into()), apart: true, want: Some(Want::Fix), ..Default::default() };
        let w = to_wire(&r);
        assert_eq!((w.text.as_str(), w.after.as_deref(), w.apart, w.want, w.fix), ("Hello w", Some(" there"), true, wire::Want::Fix, true));
        let a = crate::fake::answer_for(&wire::SuggestRequest { text: "tha".into(), ..Default::default() });
        let t = from_wire(&a);
        assert_eq!((t.word.as_str(), t.next.as_str(), t.show, t.show_next), ("nks", " for", true, true));
    }

    #[test]
    fn the_suggester_asks_and_shows_what_the_fake_says() {
        // The box as the program drives it, without a terminal: type, wait for the pause, ask, answer.
        let mut s = Suggester::new(Place::Other, "t");
        s.set_gate(Gate::ON);
        let field = Field::new("Looking", "");
        let mut effects = s.sync(0, Some(field.clone()));
        effects.extend(s.tick(100, Some(field.clone())));
        let Some(Effect::Ask { request_id, request }) = effects.iter().find(|e| matches!(e, Effect::Ask { .. })).cloned() else {
            panic!("no request asked for: {effects:?}")
        };
        let answer = from_wire(&crate::fake::answer_for(&to_wire(&request)));
        let shown = s.answered(110, request_id, Some(answer), Some(field));
        assert!(
            shown
                .iter()
                .any(|e| matches!(e, Effect::Show(v) if v.grey.as_ref().is_some_and(|g| g.word.is_empty() && g.next == " forward"))),
            "{shown:?}"
        );
        assert!(s.takes(Key::Tab));
    }
}
