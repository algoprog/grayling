//! What the engine objects (`service.rs`) and the loop of `grayling-app` share, with no D-Bus in it: [`Hub`] keeps what each context says
//! (focus, capabilities, content type, surrounding text, caret), answers key events, and queues the signals to send ([`Out`]);
//! [`IbusSystem`] is the [`System`] the loop reads and draws through.
//!
//! **Trust** (docs/design.md): the hub never looks at a key but to decide whether it is one of the held ones ([`crate::keys`]); the
//! only thing it keeps of any other key is *that* one was pressed (to know that a box which never sends surrounding text is deaf), and
//! it keeps text only as the surrounding text of the box with the focus, in memory, until the next one. There is no log in this crate.
//!
//! Signals leave in the order they were queued, and a key's answer is sent after the signals that came with it, so that the pre-edit is
//! hidden or shortened *before* the program is told to handle the key itself.

use crate::ahead::{Ahead, Op};
use crate::compose::{self, Composer, Feed, Table};
use crate::content::{self, Content};
use crate::keys::{self, Swallowed, Verdict};
use crate::panel;
use crate::surround::{self, Edit, Surround};
use crate::typed::Typed;
use crate::wire::{self, Attr, Prop};
use grayling_app::chord::Chord;
use grayling_app::settings::{Accept, SettingsFile};
use grayling_app::system::{BoxState, Event, Key, Rect, Shown, System};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

pub type EngineId = u64;

/// A box that sends no surrounding text within this long of a key is left alone.
/// A `Reset` this long after the last key is taken for a click.
pub const RESET_IDLE: Duration = Duration::from_millis(250);
pub const DEAF_AFTER: Duration = Duration::from_millis(300);
/// After a key passed, the program's text is asked for this much later (it has handled the key by then).
pub const REQUIRE_AFTER_KEY_MS: u64 = 20;
/// After a letter was typed through the grey text, the grey text is sent again this much later (Firefox ends its composition when it handles the letter).
pub const REPEAT_AFTER_KEY_MS: u64 = 40;
/// After that, twice more, later: a toolkit that is behind (a slow computer) handles the letter, and ends its composition, after the first one.
pub const REPEAT_LATER_MS: [u64; 2] = [250, 800];
/// Another request for surrounding text is not made while one is out, unless it is this old.
pub const REQUIRE_LAPSE: Duration = Duration::from_millis(150);

/// The grey of the word, and the lighter grey of the word after it.
pub const GREY_WORD: u32 = 0x7f7f7f;
pub const GREY_NEXT: u32 = 0xa8a8a8;

/// What the engine says to the program, as signals of the engine object.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Commit(String),
    /// `UpdatePreeditText(text, 0, visible, CLEAR)`: the caret stays before it, and nothing is committed when the focus leaves.
    Preedit {
        text: String,
        attrs: Vec<Attr>,
    },
    HidePreedit,
    /// `UpdateAuxiliaryText(text, true)`.
    Aux(String),
    /// The same with styled stretches: the changed words of a corrected sentence.
    AuxMarked {
        text: String,
        attrs: Vec<Attr>,
    },
    HideAux,
    Delete {
        offset: i32,
        n: u32,
    },
    Forward {
        keyval: u32,
        keycode: u32,
        state: u32,
    },
    /// The pre-edit is sent again after `after_ms`, if it is still wanted then (see [`Hub::repeat_preedit`]); never a signal itself.
    Again {
        after_ms: u64,
    },
    /// `RequireSurroundingText`: the program sends its text again (after `after_ms`).
    Require {
        after_ms: u64,
    },
    RegisterProps(Prop),
    UpdateProp(Prop),
}

/// A signal and the engine it comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct Addressed {
    pub engine: EngineId,
    pub out: Out,
}

/// What the person has chosen that the hub needs to know, and where the settings are.
/// Where the suggestion shows: in the text as pre-edit, or in the input method's own popup (the auxiliary text).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suggest {
    Auto,
    Preedit,
    Popup,
}

impl Suggest {
    /// Whether the suggestion goes to the popup. Auto: the pre-edit only where it is known to be clean (`content::preedit_is_clean`): it must never become text by itself. A toolkit may
    /// commit it when the focus leaves or a click comes (Qt's IBus plugin, Chrome), GNOME Shell's text-input carries no style (it reads as the person's own text, and the same with IBus
    /// 1.5.33's prediction hint), and a program that takes no pre-edit at all (what the capabilities say) or that is not known gets the popup too (docs/notes-linux.md).
    pub fn popup(self, client: &str, caps: u32, blind: bool) -> bool {
        match self {
            Suggest::Popup => true,
            Suggest::Preedit => false,
            Suggest::Auto => caps & content::CAP_PREEDIT_TEXT == 0 || !content::preedit_is_clean(client, blind),
        }
    }

    /// `GRAYLING_IBUS_SUGGEST`: `aux` or `preedit` (for tests); anything else is `Auto`.
    pub fn from_env(v: Option<&str>) -> Suggest {
        match v {
            Some("aux") | Some("popup") => Suggest::Popup,
            Some("preedit") => Suggest::Preedit,
            _ => Suggest::Auto,
        }
    }
}

#[derive(Clone)]
pub struct Config {
    /// `<data>/desktop.json`.
    pub settings: std::path::PathBuf,
    /// IBus 1.5.33 and later know the prediction hint.
    pub hint: bool,
    /// Where a suggestion is shown: by what is known (`Auto`), or always one way (for the tests of both: `GRAYLING_IBUS_SUGGEST=aux|preedit`; not a setting).
    pub suggest: Suggest,
    /// The program of the settings window (`grayling-desktop --settings`); None: the menu has the item but it does nothing.
    pub settings_program: Option<std::path::PathBuf>,
}

impl Config {
    pub fn new(settings: impl Into<std::path::PathBuf>) -> Config {
        Config { settings: settings.into(), hint: false, suggest: Suggest::Auto, settings_program: None }
    }
}

struct Focus {
    /// The input context's object path (or the engine's, for an old client with no ids).
    ctx: String,
    client: String,
    /// The box's id for the loop: new at each focus.
    id: u64,
}

#[derive(Default)]
struct Engine {
    focus: Option<Focus>,
    /// None: the program has not said (all are assumed).
    caps: Option<u32>,
    content: Content,
    /// The text the program sent and what was done to it since (the box is ahead of what the program says).
    ahead: Ahead,
    /// The program tells the engine no text (no surrounding-text capability, or none came though letters were passed on): the engine puts the
    /// text together from the keys it passes on (`typed.rs`).
    blind: bool,
    typed: Typed,
    /// Letters passed on while the program had sent no text at all (four of them make the engine blind).
    silent_keys: u32,
    /// The blind text started over: the loop is given a new box (see [`Hub::renew_box`]).
    renew: bool,
    caret: Option<Rect>,
    /// When the first key came while no surrounding text had.
    first_key: Option<Instant>,
    /// The text around the caret (before it, after it) that the suggestion shown now was worked out for, and followed by the letters typed through it: what Tab puts in is put in only
    /// against the same text now, with every key passed on since (`insert`); else it is not put in and the key goes to the program.
    grey_basis: Option<(String, String)>,
    /// The characters that take back the space added after a word Tab put in, and the text around the caret (before it, after it) they are for: when one is
    /// pressed against that same text, the engine takes the key itself and commits it in place of the space (a deletion made after the key has passed could
    /// come before the program has put the key's character in, and hit the wrong ones).
    take_back: Option<(String, (String, String))>,
    /// How many more times the cut grey text is sent again (see [`Hub::repeat_preedit`]).
    repeats_left: u8,
    /// When the last key that types was passed on (a `Reset` soon after one is the toolkit's own: Firefox calls it on almost every key; a `Reset` long after is a click).
    last_key: Option<Instant>,
    /// What the program shows now of what was sent.
    preedit: Option<(String, Vec<Attr>)>,
    /// The pre-edit texts shown in the last second: a program that puts the pre-edit in its own text (LibreOffice) says them in its surrounding
    /// text, right after the caret, and that is not its text.
    trail: Vec<(Instant, String)>,
    aux: Option<String>,
    /// The styled stretches of `aux` (the changed words of a corrected sentence).
    aux_marks: Vec<Attr>,
    /// A suggestion shown in the popup instead of the pre-edit: what is left of it to type (what a letter typed through cuts off). `aux` holds its text.
    aux_grey: Option<String>,
    /// When the last request for surrounding text was made and has not been answered.
    requested: Option<Instant>,
    require_pending: bool,
    /// A dead key or Compose sequence in the making, and the key whose release is swallowed with the press that was.
    compose: Composer,
    compose_release: Option<u32>,
}

impl Engine {
    /// Applies an edit (a key passed on, or what this engine committed) to what is known of the text: the model that runs ahead of the program, or,
    /// for a blind box, the text put together from the keys. A start of the blind text (what stood before is unknown now) is a new box for the loop.
    fn edit(&mut self, now: Instant, op: Op) {
        if !self.blind {
            self.ahead.push(now, op);
            return;
        }
        let had = !self.typed.is_empty();
        match op {
            Op::Insert(t) => {
                self.typed.insert(&t);
                if had && self.typed.is_empty() {
                    self.renew = true;
                }
            }
            Op::Backspace => self.typed.backspace(),
            Op::Delete { .. } | Op::DeleteForward | Op::Unknown => {
                self.typed.restart();
                self.renew |= had;
            }
        }
    }

    /// A letter passed on while the program has said nothing of its text: four of them and the program has no text to give.
    /// The text around the caret as the engine holds it now (`None`: it does not know it).
    fn text_now(&self) -> Option<(String, String)> {
        if self.blind {
            return Some((self.typed.text().to_string(), String::new()));
        }
        self.ahead.model().filter(|s| s.is_sane()).map(|s| {
            let p = s.split();
            (p.before, p.after)
        })
    }

    fn silent_letter(&mut self, now: Instant) {
        if !self.blind && !self.ahead.is_known() {
            self.silent_keys += 1;
            // Four letters and a good while with no text: Firefox on a slow computer sends its first text long after its first letters, and is not a program that tells none
            // (which would give it the popup instead of the pre-edit until the text came).
            if self.silent_keys >= SILENT_LETTERS && self.first_key.is_some_and(|t| now.duration_since(t) >= SILENT_AFTER) {
                self.blind = true;
                self.typed.restart();
            }
        }
    }
}

/// Letters passed on without a word of text from the program before the engine stops waiting for it.
pub const SILENT_LETTERS: u32 = 4;
/// ... for this long, since the first of them.
pub const SILENT_AFTER: Duration = Duration::from_millis(1500);

struct Inner {
    events: Option<Sender<Event>>,
    armed: Vec<Key>,
    /// A held key that was swallowed, and whether its release was swallowed too.
    held: Option<(Swallowed, bool)>,
    /// The shortcut of Improve while the loop holds it, and the key whose press it swallowed (its release is swallowed too).
    chord: Option<Chord>,
    chord_held: Option<u32>,
    engines: HashMap<EngineId, Engine>,
    focused: Option<EngineId>,
    next_engine: EngineId,
    next_box: u64,
    outbox: Vec<Addressed>,
    settings: SettingsFile,
    accept: Accept,
    settings_checked: Option<Instant>,
    down: bool,
}

/// The state the engine objects and the loop share.
pub struct Hub {
    inner: Mutex<Inner>,
    config: Config,
    now: Arc<dyn Fn() -> Instant + Send + Sync>,
    wall: Arc<dyn Fn() -> u64 + Send + Sync>,
    wake: async_channel::Sender<()>,
    wakes: async_channel::Receiver<()>,
    /// The Compose table, read by a thread of its own when the hub is made (or by the first dead key, if that comes first).
    table: Arc<OnceLock<Arc<Table>>>,
    /// Keys that change the text and were passed on to the program.
    keys_passed: AtomicU64,
    /// `GRAYLING_IBUS_TRACE=<file>`: what the engine sent and was told, as counts and places, never a text or a key (tools/e2e/ibus-apps.sh).
    trace: Mutex<Option<std::fs::File>>,
    started: Instant,
    /// A screen reader runs (a11y.rs keeps it true; false where nothing says).
    screen_reader: AtomicBool,
    /// Where what is to be said to a screen reader goes (a11y.rs).
    speaker: Mutex<Option<async_channel::Sender<String>>>,
}

/// The text of a grey suggestion and how it looks: the word in grey, the next word in a lighter one, and (IBus 1.5.33 and later) the
/// prediction hint over all of it.
pub fn preedit_of(word: &str, next: &str, hint: bool) -> (String, Vec<Attr>) {
    let w = word.chars().count() as u32;
    let n = next.chars().count() as u32;
    let mut attrs = Vec::new();
    if w > 0 {
        attrs.push(Attr::foreground(GREY_WORD, 0, w));
    }
    if n > 0 {
        attrs.push(Attr::foreground(GREY_NEXT, w, w + n));
    }
    if hint && w + n > 0 {
        attrs.push(Attr::hint(wire::PREEDIT_PREDICTION, 0, w + n));
    }
    (format!("{word}{next}"), attrs)
}

/// The key that takes a word, as the popups say it.
fn key_name(accept: Accept) -> &'static str {
    match accept {
        Accept::Tab => "Tab",
        Accept::Right => "→",
        Accept::CtrlSpace => "Ctrl+Space",
    }
}

/// The text of the chip of a word typed wrong: the word as typed, the right one, then the key that puts it in.
pub fn chip_text(accept: Accept, typed: &str, word: &str) -> String {
    format!("{typed} → {word}  ⇥ {}", key_name(accept))
}

/// The text of the chip of a corrected sentence (or of an Improve): the sentence as it will be, then the key that puts it in; and the stretches
/// of it that changed, in characters, as styled stretches (the colour of a word typed wrong, underlined).
pub fn sentence_chip(accept: Accept, text: &str, changed: &[grayling_app::system::Span]) -> (String, Vec<Attr>) {
    let chars = |upto: usize| text[..upto].chars().count() as u32;
    let mut attrs = Vec::new();
    for c in changed {
        if c.start < c.end && c.end <= text.len() && text.is_char_boundary(c.start) && text.is_char_boundary(c.end) {
            attrs.push(Attr::foreground(CHANGED, chars(c.start), chars(c.end)));
            attrs.push(Attr::underline(chars(c.start), chars(c.end)));
        }
    }
    (format!("{text}  ⇥ {}", key_name(accept)), attrs)
}

/// The amber of a word typed wrong, as the other systems draw it.
pub const CHANGED: u32 = 0xd98c00;

/// The text of a suggestion shown in the popup: the whole word (and the next one), then the key that takes it.
pub fn suggestion_text(accept: Accept, whole: &str, next: &str) -> String {
    format!("{whole}{next}  ⇥ {}", key_name(accept))
}

/// The character a key press types, when it types one (`None`: a modifier, an arrow, Backspace, a dead key…). Letters of every script count.
pub fn char_of_keyval(keyval: u32) -> Option<char> {
    compose::char_of(keyval)
}

/// Keys that change nothing by themselves: pressing them must not hide the grey text (Shift, Control, Alt, Super, Caps Lock, Num Lock,
/// Level 3 and 5 shifts).
fn is_modifier(keyval: u32) -> bool {
    matches!(keyval, 0xffe1..=0xffee | 0xff7f | 0xff7e | 0xfe01..=0xfe13 | 0xff14)
}

/// What a key passed on does to the text, as far as it can be told: a letter is typed, BackSpace and Delete remove a character; Return, Tab,
/// the arrows, shortcuts and the rest do what the program makes of them.
fn op_of(keyval: u32, state: u32) -> Op {
    let shortcut = state & (keys::CONTROL | (1 << 3) | (1 << 26) | (1 << 27) | (1 << 28)) != 0;
    if shortcut {
        return Op::Unknown;
    }
    match keyval {
        0xff08 => Op::Backspace,
        0xffff => Op::DeleteForward,
        k => char_of_keyval(k).map_or(Op::Unknown, |c| Op::Insert(c.to_string())),
    }
}

impl Hub {
    pub fn new(config: Config) -> Arc<Hub> {
        Hub::with_clocks(config, Arc::new(Instant::now), Arc::new(wall_ms))
    }

    /// With the clocks given (tests).
    pub fn with_clocks(config: Config, now: Arc<dyn Fn() -> Instant + Send + Sync>, wall: Arc<dyn Fn() -> u64 + Send + Sync>) -> Arc<Hub> {
        let settings = SettingsFile::open(config.settings.clone());
        let accept = settings.get().accept;
        let started = now();
        let (wake, wakes) = async_channel::unbounded();
        let table: Arc<OnceLock<Arc<Table>>> = Arc::new(OnceLock::new());
        let t = table.clone();
        let _ = std::thread::Builder::new().name("grayling-compose".into()).spawn(move || {
            t.get_or_init(load_table);
        });
        Arc::new(Hub {
            inner: Mutex::new(Inner {
                events: None,
                armed: Vec::new(),
                held: None,
                chord: None,
                chord_held: None,
                engines: HashMap::new(),
                focused: None,
                next_engine: 1,
                next_box: 1,
                outbox: Vec::new(),
                settings,
                accept,
                settings_checked: None,
                down: false,
            }),
            config,
            now,
            wall,
            wake,
            wakes,
            table,
            keys_passed: AtomicU64::new(0),
            trace: Mutex::new(None),
            started,
            screen_reader: AtomicBool::new(false),
            speaker: Mutex::new(None),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while the lock was held leaves the state as it was: the next call carries on.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The signals to send, in order: the service takes them when woken ([`Hub::woken`]).
    pub fn take_outbox(&self) -> Vec<Addressed> {
        std::mem::take(&mut self.lock().outbox)
    }

    /// Ends the pump (the program is going).
    pub fn shutdown(&self) {
        self.lock().down = true;
        let _ = self.wake.try_send(());
    }

    pub fn is_down(&self) -> bool {
        self.lock().down
    }

    /// Whether a screen reader runs, as the accessibility bus says (false where it says nothing).
    pub fn screen_reader(&self) -> bool {
        self.screen_reader.load(Ordering::SeqCst)
    }

    /// The accessibility bus said that a screen reader runs or does not. The loop is told at once (it would find out within 2 s anyway).
    pub fn set_screen_reader(&self, on: bool) {
        if self.screen_reader.swap(on, Ordering::SeqCst) != on {
            let g = self.lock();
            Hub::tell(&g, Event::Focus);
            let _ = self.wake.try_send(());
        }
    }

    /// A screen reader runs and the person has not allowed suggestions then: the engine shows nothing and holds no key.
    fn quiet(&self, g: &Inner) -> bool {
        self.screen_reader() && !g.settings.get().with_screen_reader
    }

    /// Where to send what a screen reader is to say.
    pub fn set_speaker(&self, tx: async_channel::Sender<String>) {
        *self.speaker.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    }

    fn speak(&self, text: &str) {
        if let Some(tx) = self.speaker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = tx.try_send(text.to_string());
        }
    }

    /// Reads the settings file again if another program changed it, and puts the menu right (false: nothing changed).
    pub fn poll_settings(&self) -> bool {
        let changed = {
            let mut g = self.lock();
            g.settings.poll()
        };
        if changed {
            self.refresh_menus();
        }
        changed
    }

    /// Completes when there may be signals to send.
    pub async fn woken(&self) {
        let _ = self.wakes.recv().await;
        // One wake is enough for everything queued before it.
        while self.wakes.try_recv().is_ok() {}
    }

    /// Opens the trace file (appending).
    pub fn set_trace(&self, path: &std::path::Path) {
        if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            *self.trace.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
        }
    }

    pub fn trace(&self, line: impl FnOnce() -> String) {
        let mut t = self.trace.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = t.as_mut() {
            use std::io::Write;
            let ms = (self.now)().saturating_duration_since(self.started).as_millis();
            let _ = writeln!(f, "{ms} {}", line());
        }
    }

    /// Gives the box a new id for the loop when its blind text started over (it forgets `elsewhere`, the bag ends its stretch); what showed is hidden.
    fn renew_box(g: &mut Inner, eid: EngineId) -> Vec<(EngineId, Out)> {
        let next = g.next_box;
        let mut outs = Vec::new();
        if let Some(e) = g.engines.get_mut(&eid)
            && std::mem::take(&mut e.renew)
            && let Some(f) = e.focus.as_mut()
        {
            f.id = next;
            if e.preedit.take().is_some() {
                outs.push((eid, Out::HidePreedit));
            }
            if e.aux.take().is_some() {
                outs.push((eid, Out::HideAux));
            }
            g.next_box += 1;
        }
        outs
    }

    /// Notes a pre-edit that was sent (see `Engine::trail`).
    fn sent_preedit(e: &mut Engine, now: Instant, text: &str) {
        if !text.is_empty() {
            e.trail.push((now, text.to_string()));
            if e.trail.len() > 6 {
                e.trail.remove(0);
            }
        }
    }

    fn flush(&self, inner: &mut Inner, outs: Vec<(EngineId, Out)>) {
        if outs.is_empty() {
            return;
        }
        for (_, o) in &outs {
            self.trace(|| match o {
                Out::Commit(t) => format!("commit chars={}", t.chars().count()),
                Out::Preedit { text, .. } => format!("preedit chars={}", text.chars().count()),
                Out::HidePreedit => "preedit hidden".to_string(),
                Out::Aux(t) => format!("aux chars={}", t.chars().count()),
                Out::AuxMarked { text, attrs } => format!("aux chars={} marked={}", text.chars().count(), attrs.len() / 2),
                Out::HideAux => "aux hidden".to_string(),
                Out::Delete { offset, n } => format!("delete offset={offset} n={n}"),
                Out::Forward { .. } => "forward key".to_string(),
                Out::Require { .. } => "require surrounding".to_string(),
                Out::Again { .. } => "preedit again later".to_string(),
                Out::RegisterProps(_) => "menu registered".to_string(),
                Out::UpdateProp(_) => "menu updated".to_string(),
            });
        }
        inner.outbox.extend(outs.into_iter().map(|(engine, out)| Addressed { engine, out }));
        let _ = self.wake.try_send(());
    }

    fn tell(inner: &Inner, e: Event) {
        if let Some(tx) = &inner.events {
            let _ = tx.send(e);
        }
    }

    /// Queues a signal from outside a call (the timer of requests for text).
    pub fn queue(&self, eid: EngineId, out: Out) {
        let mut g = self.lock();
        self.flush(&mut g, vec![(eid, out)]);
    }

    // ---- engines and their focus

    pub fn create_engine(&self) -> EngineId {
        let mut g = self.lock();
        let id = g.next_engine;
        g.next_engine += 1;
        g.engines.insert(id, Engine::default());
        id
    }

    pub fn destroy_engine(&self, id: EngineId) {
        let mut g = self.lock();
        g.engines.remove(&id);
        if g.focused == Some(id) {
            g.focused = None;
            Hub::tell(&g, Event::Blur);
        }
    }

    pub fn engine_count(&self) -> usize {
        self.lock().engines.len()
    }

    /// The focus came to a context (`FocusIn`, or `FocusInId` with its path and the client's name).
    pub fn focus_in(&self, eid: EngineId, ctx: &str, client: &str) {
        let mut g = self.lock();
        let id = g.next_box;
        let Some(e) = g.engines.get_mut(&eid) else { return };
        if let Some(f) = &e.focus
            && f.ctx == ctx
        {
            // Told twice.
            return;
        }
        self.trace(|| format!("focus client={client} keys_passed={}", self.keys_passed.load(Ordering::SeqCst)));
        *e = Engine {
            caps: e.caps,
            content: e.content,
            blind: e.caps.is_some_and(|c| c & content::CAP_SURROUNDING_TEXT == 0),
            focus: Some(Focus { ctx: ctx.to_string(), client: client.to_string(), id }),
            ..Engine::default()
        };
        g.next_box += 1;
        g.focused = Some(eid);
        g.held = None;
        // The panel's menu comes with the focus; so does the request for the box's text (clients answer it at once).
        let now_wall = (self.wall)();
        let menu = panel::menu(g.settings.get(), now_wall);
        let outs = vec![(eid, Out::RegisterProps(menu)), (eid, Out::Require { after_ms: 0 })];
        if let Some(e) = g.engines.get_mut(&eid) {
            e.requested = Some((self.now)());
        }
        self.flush(&mut g, outs);
        Hub::tell(&g, Event::Focus);
    }

    /// The focus left a context (`FocusOut`, or `FocusOutId` with its path).
    pub fn focus_out(&self, eid: EngineId, ctx: Option<&str>) {
        let mut g = self.lock();
        let Some(e) = g.engines.get_mut(&eid) else { return };
        match (&e.focus, ctx) {
            (None, _) => return,
            (Some(f), Some(c)) if f.ctx != c => return,
            _ => {}
        }
        e.focus = None;
        e.ahead.clear();
        e.caret = None;
        e.preedit = None;
        e.aux = None;
        e.compose.cancel();
        e.compose_release = None;
        if g.focused == Some(eid) {
            g.focused = None;
            g.held = None;
            Hub::tell(&g, Event::Blur);
        }
    }

    /// The grey text that was cut after a typed letter is sent again if it is still wanted (nothing hid or changed it meanwhile): a program that
    /// ended its composition when it handled the letter (Firefox) shows it again, and one that did not (GTK) is sent what it shows.
    pub fn repeat_preedit(&self, eid: EngineId) {
        let mut g = self.lock();
        let mut outs = Vec::new();
        if let Some(e) = g.engines.get_mut(&eid)
            && e.focus.is_some()
            && !e.compose.active()
            && let Some((text, attrs)) = e.preedit.clone()
        {
            outs.push((eid, Out::Preedit { text, attrs }));
            if e.repeats_left > 0 {
                let i = REPEAT_LATER_MS.len() - e.repeats_left as usize;
                e.repeats_left -= 1;
                outs.push((eid, Out::Again { after_ms: REPEAT_LATER_MS[i] }));
            }
        }
        self.flush(&mut g, outs);
    }

    /// `Reset`: the program dropped what it showed of the pre-edit. A sequence being composed is given up. Grey text that is still wanted is sent
    /// again: Firefox ends its composition when a letter is typed through the grey text (and calls reset), and the grey text would be gone while Tab
    /// is held for it.
    pub fn reset(&self, eid: EngineId) {
        let mut g = self.lock();
        let mut outs = Vec::new();
        self.trace(|| "reset".to_string());
        if let Some(e) = g.engines.get_mut(&eid) {
            let composing = e.compose.active();
            e.compose.cancel();
            e.compose_release = None;
            let had_aux = e.aux.take().is_some();
            let idle = e.last_key.is_none_or(|t| (self.now)().duration_since(t) > RESET_IDLE);
            if e.blind && idle {
                // The toolkit sends it on a click (the caret may be anywhere now): a start. What showed was for text that is not the box's now. (One soon after a key is the toolkit's own:
                // Firefox, taken for a program that tells no text on a slow computer, calls it on almost every key; it is given the grey text again, below.)
                if !e.typed.is_empty() {
                    e.renew = true;
                }
                e.typed.restart();
                e.preedit = None;
            } else if composing {
                e.preedit = None;
            } else if idle && e.focus.is_some() && (e.preedit.is_some() || had_aux) {
                // A `Reset` with no key before it is a click (or another move of the caret that nobody tells): what shows is for a caret that is not there now. It goes, and the
                // box is not known until the program says its text again; a suggestion that stays over the old place (or a pre-edit that the toolkit commits) is the worst thing.
                if e.preedit.take().is_some() {
                    outs.push((eid, Out::HidePreedit));
                }
                if had_aux {
                    outs.push((eid, Out::HideAux));
                }
                e.ahead.push((self.now)(), Op::Unknown);
                e.renew = true;
            } else if let Some((text, attrs)) = e.preedit.clone() {
                outs.push((eid, Out::Preedit { text, attrs }));
            }
        }
        outs.extend(Hub::renew_box(&mut g, eid));
        self.flush(&mut g, outs);
        if g.focused == Some(eid) {
            Hub::tell(&g, Event::Changed);
        }
    }

    pub fn set_capabilities(&self, eid: EngineId, caps: u32) {
        self.trace(|| format!("caps {caps:#x}"));
        if let Some(e) = self.lock().engines.get_mut(&eid) {
            e.caps = Some(caps);
            // A program that says it has no surrounding text is blind from the start; one that says it has is trusted until letters pass.
            if caps & content::CAP_SURROUNDING_TEXT == 0 && !e.blind {
                e.blind = true;
                e.typed.restart();
            }
        }
    }

    pub fn set_content_type(&self, eid: EngineId, purpose: u32, hints: u32) {
        self.trace(|| format!("content purpose={purpose} hints={hints:#x}"));
        let mut g = self.lock();
        if let Some(e) = g.engines.get_mut(&eid) {
            e.content = Content { purpose, hints };
        }
        if g.focused == Some(eid) {
            Hub::tell(&g, Event::Changed);
        }
    }

    pub fn set_surrounding(&self, eid: EngineId, text: &str, cursor: u32, anchor: u32) {
        let mut g = self.lock();
        let now = (self.now)();
        let next = g.next_box;
        let Some(e) = g.engines.get_mut(&eid) else { return };
        let mut s = Surround::new(text, cursor as usize, anchor as usize);
        let mut switched = false;
        e.trail.retain(|(t, _)| now.duration_since(*t) < Duration::from_secs(1));
        s.without_preedit(e.trail.iter().map(|(_, p)| p.as_str()));
        if e.blind && e.caps.is_none_or(|c| c & content::CAP_SURROUNDING_TEXT != 0) {
            // It does send text after all. What it says is believed from now on, when it is as far on as the letters that were passed on since the engine went blind: on a slow computer
            // the first text of Firefox comes many letters late (it is the text of a moment long gone), and believing it would put the box back to that moment. Else it is left, and
            // the letters put together stay the box's text until a text that has them comes (Firefox sends one before each key).
            let before = if s.is_sane() { s.split().before } else { String::new() };
            if e.typed.is_empty() || before.ends_with(e.typed.text()) {
                e.blind = false;
                e.typed.restart();
                switched = true;
            } else {
                self.trace(|| "surrounding text ignored: older than the letters passed on".to_string());
                e.requested = None;
                return;
            }
        }
        e.requested = None;
        let chars = text.chars().count();
        let (mut changed, jumped) = e.ahead.confirm(now, s);
        if switched {
            // It is as far on as the letters passed on since the engine went blind: the text it says is the box's.
            let was = e.ahead.model().cloned();
            e.ahead.trust();
            changed |= was.as_ref() != e.ahead.model();
        }
        let (pending, unknown) = (e.ahead.pending(), e.ahead.is_unknown());
        let flags = e.ahead.flags();
        self.trace(|| format!("surrounding chars={chars} cursor={cursor} anchor={anchor} changed={changed} jumped={jumped} pending={pending} unknown={unknown} {flags}"));
        let mut outs = Vec::new();
        let mut renewed = false;
        if jumped && let Some(f) = e.focus.as_mut() {
            // A browser has one input context for all the boxes of a page: text that has nothing of the box's beginning is another box.
            // It is a new box for the loop (what was known of the old one, as `elsewhere`, does not hold), and what showed is gone.
            f.id = next;
            renewed = true;
            if e.preedit.take().is_some() {
                outs.push((eid, Out::HidePreedit));
            }
            if e.aux.take().is_some() {
                outs.push((eid, Out::HideAux));
            }
        }
        if renewed {
            g.next_box += 1;
        }
        self.flush(&mut g, outs);
        if (changed || renewed) && g.focused == Some(eid) {
            Hub::tell(&g, Event::Changed);
        }
    }

    pub fn set_cursor_location(&self, eid: EngineId, x: i32, y: i32, w: i32, h: i32) {
        let mut g = self.lock();
        let now = (self.now)();
        let Some(e) = g.engines.get_mut(&eid) else { return };
        let r = Rect::new(f64::from(x), f64::from(y), f64::from(w), f64::from(h));
        self.trace(|| format!("caret {x} {y} {w} {h}"));
        if e.caret == Some(r) {
            return;
        }
        e.caret = Some(r);
        let focused = g.focused == Some(eid);
        let mut outs = Vec::new();
        if focused {
            // The caret moved: the text may have changed under it (typing, a click). Ask for it, unless a request is out.
            let e = g.engines.get_mut(&eid).expect("it was just found");
            let waiting = e.requested.is_some_and(|t| now.duration_since(t) < REQUIRE_LAPSE);
            if !waiting && e.focus.is_some() {
                e.requested = Some(now);
                outs.push((eid, Out::Require { after_ms: 0 }));
            }
            Hub::tell(&g, Event::Moved);
        }
        self.flush(&mut g, outs);
    }

    // ---- keys

    /// `ProcessKeyEvent`: whether the engine handled the key, and (queued first) what to tell the program. Called in the order keys come.
    pub fn process_key(&self, eid: EngineId, keyval: u32, keycode: u32, state: u32) -> bool {
        let mut g = self.lock();
        let now = (self.now)();
        let focused = g.focused == Some(eid);
        let held_now = if focused { g.held.filter(|(_, released)| !released).map(|(s, _)| s) } else { None };
        // A screen reader runs and the setting is off: every key passes (the dead keys and Compose are the input method's job, as always).
        // Something must show: after a key the grey text may be hidden already (the loop has not heard of it yet), and then the keys are the
        // program's.
        let shown = g.engines.get(&eid).is_some_and(|e| e.preedit.is_some() || e.aux.is_some());
        let mut armed = if focused && shown && !self.quiet(&g) { g.armed.clone() } else { Vec::new() };
        // A blind box: → would move a caret that cannot be seen: it is passed on (and ends the text that was put together).
        if g.engines.get(&eid).is_some_and(|e| e.blind) {
            armed.retain(|k| *k != Key::Right);
        }
        if focused {
            let release = state & keys::RELEASE != 0;
            // A key after a quiet time: the program has caught up and the text it says before the key is the text it holds.
            let promoted =
                g.engines.get_mut(&eid).is_some_and(|e| e.focus.is_some() && !release && !is_modifier(keyval) && e.ahead.key(now));
            if promoted {
                Hub::tell(&g, Event::Changed);
            }
            // Read already by the thread that began it, or now (the first dead key waits for it: a few milliseconds, once).
            let table = self.table.get_or_init(load_table).clone();
            if let Some(e) = g.engines.get_mut(&eid)
                && e.focus.is_some()
            {
                if release {
                    if e.compose_release == Some(keyval) {
                        e.compose_release = None;
                        return true;
                    }
                } else {
                    let (fed, outs) = Hub::compose_step(eid, e, now, &table, keyval, state);
                    match fed {
                        Feed::Taken { .. } => {
                            e.compose_release = Some(keyval);
                            self.flush(&mut g, outs);
                            Hub::tell(&g, Event::Changed);
                            return true;
                        }
                        Feed::Ended { .. } => {
                            self.flush(&mut g, outs);
                            Hub::tell(&g, Event::Changed);
                        }
                        Feed::Pass => {}
                    }
                }
            }
        }
        // The shortcut of Improve, while the loop holds it (a box that suggestions show in has the focus): it is the only key but the held ones
        // that is ever compared, and nothing of it is kept but that it was pressed.
        if focused && let Some(chord) = g.chord.clone() {
            if state & keys::RELEASE != 0 {
                if g.chord_held == Some(chord_keyval(&chord.key).unwrap_or(0)) && keys::chord_key_matches(&chord, keyval) {
                    g.chord_held = None;
                    return true;
                }
            } else if keys::chord_matches(&chord, keyval, state) {
                g.chord_held = chord_keyval(&chord.key);
                Hub::tell(&g, Event::Improve);
                return true;
            }
        }
        match keys::decide(&armed, held_now.as_ref(), keyval, keycode, state) {
            Verdict::Press(sw) => {
                g.held = Some((sw, false));
                Hub::tell(&g, Event::Key(sw.key));
                true
            }
            Verdict::Release => {
                if let Some((s, _)) = g.held {
                    g.held = Some((s, true));
                }
                true
            }
            Verdict::Pass => {
                if state & keys::RELEASE != 0 || !focused {
                    return false;
                }
                let mut outs = Vec::new();
                let mut changed = false;
                // The space added after a word Tab put in, and a key that takes it back, pressed against the text it was added to: the engine takes the key
                // itself and puts the character in place of the space (the deletion and the commit reach the program in this order, whatever the program
                // has done with the keys before).
                if !is_modifier(keyval)
                    && let Some(e) = g.engines.get_mut(&eid)
                    && e.focus.is_some()
                    && let Some((chars, basis)) = e.take_back.take()
                {
                    let plain = state & (keys::CONTROL | (1 << 3) | (1 << 26) | (1 << 27) | (1 << 28)) == 0;
                    if let Some(c) = char_of_keyval(keyval).filter(|c| plain && !e.blind && chars.contains(*c))
                        && e.text_now().as_ref() == Some(&basis)
                    {
                        if e.preedit.take().is_some() {
                            outs.push((eid, Out::HidePreedit));
                        }
                        if e.aux.take().is_some() {
                            e.aux_grey = None;
                            outs.push((eid, Out::HideAux));
                        }
                        e.last_key = Some(now);
                        e.compose_release = Some(keyval);
                        e.ahead.push(now, Op::Delete { offset: -1, n: 1 });
                        e.ahead.push(now, Op::Insert(c.to_string()));
                        outs.push((eid, Out::Delete { offset: -1, n: 1 }));
                        outs.push((eid, Out::Commit(c.to_string())));
                        self.keys_passed.fetch_add(1, Ordering::SeqCst);
                        outs.extend(Hub::renew_box(&mut g, eid));
                        self.flush(&mut g, outs);
                        Hub::tell(&g, Event::Changed);
                        return true;
                    }
                }
                if let Some(e) = g.engines.get_mut(&eid)
                    && e.focus.is_some()
                {
                    if !e.ahead.is_known() && e.first_key.is_none() {
                        e.first_key = Some(now);
                    }
                    if !is_modifier(keyval) {
                        e.last_key = Some(now);
                        // The box is ahead of what the program says from here on: the loop reads the text as this key makes it, and an answer
                        // asked before it is not shown (the serial) nor taken.
                        self.keys_passed.fetch_add(1, Ordering::SeqCst);
                        let op = op_of(keyval, state);
                        if matches!(op, Op::Insert(_)) {
                            e.silent_letter(now);
                        }
                        e.edit(now, op);
                        changed = true;
                        // The key will change the text (or the caret): the grey text must not stay in its way. What is typed through is
                        // cut off the grey text at once; anything else hides it, before the program is told to handle the key.
                        let ctrl = state & (keys::CONTROL | (1 << 3) | (1 << 26) | (1 << 27) | (1 << 28)) != 0;
                        if let Some((text, attrs)) = e.preedit.clone() {
                            let typed = if ctrl { None } else { char_of_keyval(keyval) };
                            match (typed, text.chars().next()) {
                                (Some(t), Some(first)) if t == first => {
                                    let rest: String = text.chars().skip(1).collect();
                                    if rest.is_empty() {
                                        e.preedit = None;
                                        outs.push((eid, Out::HidePreedit));
                                    } else {
                                        let shifted: Vec<Attr> = attrs
                                            .iter()
                                            .filter(|a| a.end > 1)
                                            .map(|a| Attr { start: a.start.saturating_sub(1), end: a.end - 1, ..*a })
                                            .collect();
                                        Hub::sent_preedit(e, now, &rest);
                                        if let (Some(b), Some(t)) = (e.grey_basis.as_mut(), typed) {
                                            b.0.push(t);
                                        }
                                        e.preedit = Some((rest.clone(), shifted.clone()));
                                        outs.push((eid, Out::Preedit { text: rest, attrs: shifted }));
                                        e.repeats_left = REPEAT_LATER_MS.len() as u8;
                                        outs.push((eid, Out::Again { after_ms: REPEAT_AFTER_KEY_MS }));
                                    }
                                }
                                _ => {
                                    e.preedit = None;
                                    outs.push((eid, Out::HidePreedit));
                                }
                            }
                        }
                        // A suggestion in the popup stays while the letters follow it (the whole word does not change), else it goes.
                        let typed = if ctrl { None } else { char_of_keyval(keyval) };
                        let follows = match (&e.aux_grey, typed) {
                            (Some(rest), Some(t)) if e.aux.is_some() && rest.starts_with(t) && rest.chars().count() > 1 => {
                                Some(rest.chars().skip(1).collect::<String>())
                            }
                            _ => None,
                        };
                        if let Some(rest) = follows {
                            if let (Some(b), Some(t)) = (e.grey_basis.as_mut(), typed) {
                                b.0.push(t);
                            }
                            e.aux_grey = Some(rest);
                        } else if e.aux.take().is_some() {
                            e.aux_grey = None;
                            outs.push((eid, Out::HideAux));
                        }
                        if !e.require_pending {
                            e.require_pending = true;
                            outs.push((eid, Out::Require { after_ms: REQUIRE_AFTER_KEY_MS }));
                        }
                    }
                }
                outs.extend(Hub::renew_box(&mut g, eid));
                self.flush(&mut g, outs);
                if changed {
                    Hub::tell(&g, Event::Changed);
                }
                false
            }
        }
    }

    /// Feeds a key press to the sequence of the engine and gives the signals that come of it.
    fn compose_step(eid: EngineId, e: &mut Engine, now: Instant, table: &Table, keyval: u32, state: u32) -> (Feed, Vec<(EngineId, Out)>) {
        let fed = e.compose.feed(table, keyval, state);
        let mut outs = Vec::new();
        let (pre, commit) = match &fed {
            Feed::Pass => return (fed, outs),
            Feed::Taken { pre, commit } => (pre.clone(), commit.clone()),
            Feed::Ended { commit } => (None, commit.clone()),
        };
        if let Some(c) = commit {
            if e.preedit.take().is_some() {
                outs.push((eid, Out::HidePreedit));
            }
            e.edit(now, Op::Insert(c.clone()));
            outs.push((eid, Out::Commit(c)));
        }
        if e.aux.take().is_some() {
            outs.push((eid, Out::HideAux));
        }
        match pre {
            Some(text) => {
                let n = text.chars().count() as u32;
                let attrs = vec![Attr { kind: wire::ATTR_UNDERLINE, value: 1, start: 0, end: n }];
                Hub::sent_preedit(e, now, &text);
                e.preedit = Some((text.clone(), attrs.clone()));
                outs.push((eid, Out::Preedit { text, attrs }));
            }
            None => {
                if e.preedit.take().is_some() {
                    outs.push((eid, Out::HidePreedit));
                }
            }
        }
        (fed, outs)
    }

    /// The signal asking for surrounding text left (called by the service): another may be scheduled after a later key.
    pub fn required(&self, eid: EngineId) {
        let mut g = self.lock();
        let now = (self.now)();
        if let Some(e) = g.engines.get_mut(&eid) {
            e.require_pending = false;
            e.requested = Some(now);
        }
    }

    // ---- the loop's side

    fn focused_engine(g: &Inner) -> Option<(EngineId, &Engine, &Focus)> {
        let id = g.focused?;
        let e = g.engines.get(&id)?;
        let f = e.focus.as_ref()?;
        Some((id, e, f))
    }

    /// The box with the focus, as the loop reads it: the text as it is after the keys passed on, whether or not the program has said so.
    pub fn read(&self) -> Option<BoxState> {
        let mut g = self.lock();
        let now = (self.now)();
        // Paused, off or quiet: a text put together from keys is not kept (it starts again when suggestions do).
        let off = {
            let s = g.settings.get();
            !s.enabled || s.paused((self.wall)()) || self.quiet(&g)
        };
        if off && let Some(e) = g.focused.and_then(|id| g.engines.get_mut(&id)) {
            e.typed.restart();
        }
        let (_, e, f) = Hub::focused_engine(&g)?;
        let mut b = BoxState::new(content::app_of(&f.client), f.id, "", "");
        b.caret = e.caret;
        b.bounds = None;
        b.secure = e.content.secure();
        b.composing = e.compose.active();
        if e.content.private() {
            b.title = content::PRIVATE_TITLE.to_string();
        }
        if e.blind {
            // The text put together from the keys: all before the caret; left alone until a word is known from its first letter.
            b.before = e.typed.text().to_string();
            b.editable = e.typed.safe();
        } else {
            let no_text = e.caps.is_some_and(|c| c & content::CAP_SURROUNDING_TEXT == 0);
            let deaf = !e.ahead.is_known() && e.first_key.is_some_and(|t| now.duration_since(t) >= DEAF_AFTER);
            match e.ahead.model() {
                Some(s) if s.is_sane() => {
                    let p = s.split();
                    b.before = p.before;
                    b.picked = p.picked;
                    b.after = p.after;
                }
                // Counts that do not fit the text: another unit, or out of date. Left alone until they do.
                Some(_) => b.editable = false,
                // A key whose effect is not known: left alone until the program says its text.
                None if e.ahead.is_unknown() => b.editable = false,
                None => {}
            }
            if no_text || deaf {
                b.editable = false;
            }
        }
        self.trace(|| {
            format!(
                "read before={} editable={} secure={} composing={} blind={} keys_passed={}",
                b.before.chars().count(),
                b.editable,
                b.secure,
                b.composing,
                e.blind,
                self.keys_passed.load(Ordering::SeqCst)
            )
        });
        Some(b)
    }

    /// The box with the focus has a text that the engine put together (see `typed.rs`).
    pub fn is_blind(&self) -> bool {
        let g = self.lock();
        Hub::focused_engine(&g).is_some_and(|(_, e, _)| e.blind)
    }

    /// Whether a word typed wrong can be put right in the box with the focus: not in a blind box, nor in a program whose deleting around the caret is
    /// wrong (LibreOffice's).
    pub fn fixes(&self) -> bool {
        let g = self.lock();
        Hub::focused_engine(&g).is_none_or(|(_, e, f)| !e.blind && content::fixes_allowed(&f.client))
    }

    /// How many keys that change the text were passed on: the loop notes it when it reads, and drops an answer asked before the last one.
    pub fn keys_passed(&self) -> u64 {
        self.keys_passed.load(Ordering::SeqCst)
    }

    fn check_settings(&self, g: &mut Inner) {
        let now = (self.now)();
        if g.settings_checked.is_some_and(|t| now.duration_since(t) < Duration::from_millis(500)) {
            return;
        }
        g.settings_checked = Some(now);
        g.settings.poll();
        g.accept = g.settings.get().accept;
    }

    /// What the settings file says, read again if it changed (the service polls this to keep the menu true).
    pub fn menu_now(&self) -> Prop {
        let mut g = self.lock();
        g.settings.poll();
        panel::menu(g.settings.get(), (self.wall)())
    }

    /// Queues the menu for every engine that has the focus (after the settings changed in another program).
    pub fn refresh_menus(&self) {
        let mut g = self.lock();
        let menu = panel::menu(g.settings.get(), (self.wall)());
        let ids: Vec<EngineId> = g.engines.iter().filter(|(_, e)| e.focus.is_some()).map(|(i, _)| *i).collect();
        let outs = ids.into_iter().map(|i| (i, Out::UpdateProp(menu.clone()))).collect();
        self.flush(&mut g, outs);
    }

    /// `PropertyActivate`: a click in the menu. Returns what to do besides sending signals.
    pub fn property_activate(&self, eid: EngineId, key: &str, state: u32) -> panel::Action {
        let mut g = self.lock();
        let now_wall = (self.wall)();
        g.settings.poll();
        let action = match panel::activate(&mut g.settings, key, state, now_wall) {
            Ok(a) => a,
            Err(_) => panel::Action::None,
        };
        if action == panel::Action::Changed {
            g.settings_checked = None;
            let menu = panel::menu(g.settings.get(), now_wall);
            let ids: Vec<EngineId> = g.engines.iter().filter(|(_, e)| e.focus.is_some()).map(|(i, _)| *i).collect();
            let ids = if ids.contains(&eid) { ids } else { [ids, vec![eid]].concat() };
            let outs = ids.into_iter().map(|i| (i, Out::UpdateProp(menu.clone()))).collect();
            self.flush(&mut g, outs);
        }
        action
    }

    /// The program of the settings window, if there is one to start.
    pub fn settings_program(&self) -> Option<std::path::PathBuf> {
        self.config.settings_program.clone()
    }

    pub fn armed(&self) -> Vec<Key> {
        self.lock().armed.clone()
    }

    pub fn focused_box(&self) -> Option<u64> {
        let g = self.lock();
        Hub::focused_engine(&g).map(|(_, _, f)| f.id)
    }

    /// What the program shows now of the pre-edit and the auxiliary text (for tests).
    pub fn displayed(&self, eid: EngineId) -> (Option<String>, Option<String>) {
        let g = self.lock();
        g.engines.get(&eid).map_or((None, None), |e| (e.preedit.as_ref().map(|p| p.0.clone()), e.aux.clone()))
    }
}

fn load_table() -> Arc<Table> {
    Arc::new(Table::load(&|k| std::env::var(k).ok()))
}

fn wall_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The loop's system: reads the box with the focus, and types and draws through the engine's signals.
pub struct IbusSystem {
    hub: Arc<Hub>,
}

impl IbusSystem {
    pub fn new(hub: Arc<Hub>) -> IbusSystem {
        IbusSystem { hub }
    }

    pub fn hub(&self) -> &Arc<Hub> {
        &self.hub
    }
}

/// The key value of the chord's key (`g` is 0x67, `space` 0x20, `f9` 0xffc6).
fn chord_keyval(key: &str) -> Option<u32> {
    keys::chord_keyval(key)
}

fn key_event_of(key: Key) -> (u32, u32) {
    match key {
        Key::Tab => (keys::KEY_TAB, 0),
        Key::Right => (keys::KEY_RIGHT, 0),
        Key::Escape => (keys::KEY_ESCAPE, 0),
        Key::CtrlSpace => (keys::KEY_SPACE, keys::CONTROL),
    }
}

impl IbusSystem {
    fn show_checked(&mut self, v: &Shown, serial: Option<u64>) -> bool {
        let h = &self.hub;
        let mut g = h.lock();
        // The keys are passed on with this lock held: a suggestion worked out before one of them is not drawn after it (the grey word would be for text that is not the box's now).
        if let Some(s) = serial
            && s != h.keys_passed()
            && (v.grey.is_some() || v.chip.is_some() || v.sentence.is_some())
        {
            h.trace(|| "show dropped: a key passed after the read".to_string());
            return false;
        }
        h.check_settings(&mut g);
        let accept = g.accept;
        let quiet = h.quiet(&g);
        let Some(eid) = g.focused else { return true };
        let box_now = Hub::focused_engine(&g).map(|(_, _, f)| f.id);
        let client = Hub::focused_engine(&g).map(|(_, _, f)| f.client.clone()).unwrap_or_default();
        let current = box_now == Some(v.box_id);
        h.trace(|| {
            format!(
                "loop shows grey={} chip={} for_this_box={current}",
                v.grey.as_ref().map_or(0, |g| g.word.chars().count() + g.next.chars().count()),
                v.chip.is_some()
            )
        });
        let Some(e) = g.engines.get_mut(&eid) else { return true };
        let caps = e.caps.unwrap_or(u32::MAX);
        let mut outs = Vec::new();
        if e.compose.active() {
            // The pre-edit is the sequence being composed; the grey text waits for it to end.
            return true;
        }

        // Where the suggestion shows: in the text as pre-edit (grey where the toolkit allows), or in the popup of the input method, where a pre-edit would look like the
        // person's own text (`Suggest::popup`).
        let popup = h.config.suggest.popup(&client, caps, e.blind);

        // The grey text: the pre-edit, with the caret before it.
        let want = match (&v.grey, current && !quiet && !popup) {
            (Some(g), true) if !(g.word.is_empty() && g.next.is_empty()) => Some(preedit_of(&g.word, &g.next, h.config.hint)),
            _ => None,
        };
        if want != e.preedit {
            match &want {
                Some((text, attrs)) => outs.push((eid, Out::Preedit { text: text.clone(), attrs: attrs.clone() })),
                None => outs.push((eid, Out::HidePreedit)),
            }
            if let Some((t, _)) = &want {
                Hub::sent_preedit(e, (h.now)(), t);
            }
            e.preedit = want;
        }

        // The chip of a word typed wrong: the auxiliary text. Whether the program draws it (it says so in its capabilities) or the panel does
        // (the daemon sends it there when the program does not), it is sent. Where Tab is not held there is nothing to tell the person to press.
        // A suggestion in the popup is the same text: the whole word and the key.
        let fixes = !e.blind && content::fixes_allowed(&client);
        let mut grey_rest = None;
        let mut want_marks = Vec::new();
        let want_aux = match (&v.chip, current && !quiet && fixes) {
            _ if v.sentence.is_some() => match (&v.sentence, current && !quiet && fixes) {
                (Some(sc), true) => {
                    let (t, a) = sentence_chip(accept, &sc.text, &sc.changed);
                    want_marks = a;
                    Some(t)
                }
                _ => None,
            },
            (Some(c), true) if c.tab => Some(chip_text(accept, &c.typed, &c.word)),
            _ => match (&v.grey, popup && current && !quiet) {
                (Some(g), true) if !(g.word.is_empty() && g.next.is_empty()) => {
                    let before =
                        if e.blind { e.typed.text().to_string() } else { e.ahead.model().map(|s| s.split().before).unwrap_or_default() };
                    let start: String = before
                        .chars()
                        .rev()
                        .take_while(|c| c.is_alphanumeric() || *c == '\'')
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect();
                    grey_rest = Some(format!("{}{}", g.word, g.next));
                    Some(suggestion_text(accept, &format!("{start}{}", g.word), &g.next))
                }
                _ => None,
            },
        };
        if want_aux != e.aux || (want_aux.is_some() && want_marks != e.aux_marks) {
            match &want_aux {
                Some(t) if !want_marks.is_empty() => outs.push((eid, Out::AuxMarked { text: t.clone(), attrs: want_marks.clone() })),
                Some(t) => outs.push((eid, Out::Aux(t.clone()))),
                None => outs.push((eid, Out::HideAux)),
            }
            e.aux = want_aux;
            e.aux_marks = want_marks;
        }
        e.aux_grey = grey_rest;
        // What is drawn is for the text the loop read, which is the text now (a key that passed since was refused above).
        e.grey_basis = if e.preedit.is_some() || (e.aux.is_some() && e.aux_grey.is_some()) { e.text_now() } else { None };
        h.flush(&mut g, outs);
        true
    }
}

impl System for IbusSystem {
    fn start(&mut self, events: Sender<Event>) -> Result<(), String> {
        self.hub.lock().events = Some(events);
        Ok(())
    }

    fn read(&mut self) -> Option<BoxState> {
        self.hub.read()
    }

    fn insert(&mut self, text: &str) -> bool {
        let h = &self.hub;
        let mut g = h.lock();
        let Some(eid) = g.focused else { return false };
        if text.is_empty() {
            return true;
        }
        let now = (h.now)();
        let mut outs = Vec::new();
        if let Some(e) = g.engines.get_mut(&eid) {
            // What goes in was worked out for a text: it goes in only against that text with every key passed on since, which the engine must be certain of (the program's own text
            // and its own edits after it). Else nothing goes in, what shows goes, and the key that took it goes to the program.
            if let Some(basis) = e.grey_basis.take()
                && e.text_now().as_ref() != Some(&basis)
            {
                h.trace(|| "insert refused: the text is not the one the suggestion was for".to_string());
                if e.preedit.take().is_some() {
                    outs.push((eid, Out::HidePreedit));
                }
                if e.aux.take().is_some() {
                    outs.push((eid, Out::HideAux));
                }
                e.aux_grey = None;
                h.flush(&mut g, outs);
                Hub::tell(&g, Event::Changed);
                return false;
            }
            // The grey word is what is being committed: it goes before the text does.
            if e.preedit.take().is_some() {
                outs.push((eid, Out::HidePreedit));
            }
            e.edit(now, Op::Insert(text.to_string()));
        }
        outs.push((eid, Out::Commit(text.to_string())));
        outs.extend(Hub::renew_box(&mut g, eid));
        h.flush(&mut g, outs);
        Hub::tell(&g, Event::Changed);
        true
    }

    fn replace(&mut self, b: &BoxState, start: usize, end: usize, word: &str) -> bool {
        let h = &self.hub;
        let mut g = h.lock();
        let Some((eid, e, f)) = Hub::focused_engine(&g) else { return false };
        // Nothing can be deleted safely where the text is put together from keys, nor where the program deletes around the caret wrongly.
        if e.blind || !content::fixes_allowed(&f.client) {
            return false;
        }
        // The box must still be the one the loop read, with the same text around the caret.
        let Some(s) = e.ahead.model().filter(|s| s.is_sane()) else { return false };
        let p = s.split();
        if f.id != b.id || p.before != b.before || p.picked != b.picked || p.after != b.after {
            return false;
        }
        let Some(Edit { offset, delete, commit }) = surround::plan_replace(&b.before, &b.picked, &b.after, start, end, word) else {
            return false;
        };
        let mut outs = Vec::new();
        if delete > 0 {
            outs.push((eid, Out::Delete { offset, n: delete }));
        }
        // What the program holds now: the loop reads it at once (the program says the same a moment later).
        let now = (h.now)();
        if let Some(e) = g.engines.get_mut(&eid) {
            if delete > 0 {
                e.ahead.push(now, Op::Delete { offset, n: delete });
            }
            e.ahead.push(now, Op::Insert(commit.clone()));
        }
        outs.push((eid, Out::Commit(commit)));
        h.flush(&mut g, outs);
        Hub::tell(&g, Event::Changed);
        true
    }

    fn improve_chord(&mut self, chord: Option<&Chord>) {
        let mut g = self.hub.lock();
        g.chord = chord.cloned();
        if chord.is_none() {
            g.chord_held = None;
        }
    }

    fn show(&mut self, v: &Shown) {
        self.show_checked(v, None);
    }

    fn show_for(&mut self, v: &Shown, serial: u64) -> bool {
        self.show_checked(v, Some(serial))
    }

    fn take_back(&mut self, chars: &str, before: &str, after: &str) {
        let mut g = self.hub.lock();
        let Some(eid) = g.focused else { return };
        if let Some(e) = g.engines.get_mut(&eid) {
            // Only against the text the loop read (its before may be the last 2,000 characters of the engine's).
            let basis = e.text_now().filter(|b| b.0.ends_with(before) && b.1.starts_with(after));
            e.take_back = if chars.is_empty() || e.blind { None } else { basis.map(|b| (chars.to_string(), b)) };
        }
    }

    fn arm(&mut self, keys: &[Key]) {
        self.hub.trace(|| format!("loop holds {} keys", keys.len()));
        let mut g = self.hub.lock();
        g.armed = keys.to_vec();
    }

    fn pass(&mut self, key: Key) {
        let h = &self.hub;
        let mut g = h.lock();
        let Some(eid) = g.focused else { return };
        // The key as the program sent it, when it is the one that was swallowed.
        let (sw, released) = match g.held {
            Some((s, r)) if s.key == key => (s, r),
            _ => {
                let (keyval, state) = key_event_of(key);
                (Swallowed { key, keyval, keycode: 0, state }, true)
            }
        };
        let mut outs = vec![(eid, Out::Forward { keyval: sw.keyval, keycode: sw.keycode, state: sw.state })];
        if released {
            // The program never saw the release: it gets one now. (If the release has not come, it passes by itself.)
            outs.push((eid, Out::Forward { keyval: sw.keyval, keycode: sw.keycode, state: sw.state | keys::RELEASE }));
        }
        g.held = None;
        // The program does with the key what it does: the box is ahead by something that cannot be worked out.
        let now = (h.now)();
        if let Some(e) = g.engines.get_mut(&eid) {
            e.edit(now, Op::Unknown);
        }
        h.keys_passed.fetch_add(1, Ordering::SeqCst);
        outs.extend(Hub::renew_box(&mut g, eid));
        h.flush(&mut g, outs);
        Hub::tell(&g, Event::Changed);
    }

    fn key_serial(&self) -> u64 {
        self.hub.keys_passed()
    }

    fn partial(&self) -> bool {
        self.hub.is_blind()
    }

    fn fixes(&self) -> bool {
        self.hub.fixes()
    }

    fn permission(&self) -> bool {
        true
    }

    fn ask_permission(&mut self) {}

    fn screen_reader(&self) -> bool {
        self.hub.screen_reader()
    }

    fn announce(&mut self, text: &str) {
        self.hub.speak(text);
    }

    fn stop(&mut self) {
        let h = &self.hub;
        let mut g = h.lock();
        g.armed.clear();
        g.held = None;
        let ids: Vec<EngineId> = g.engines.iter().filter(|(_, e)| e.preedit.is_some() || e.aux.is_some()).map(|(i, _)| *i).collect();
        let mut outs = Vec::new();
        for id in ids {
            if let Some(e) = g.engines.get_mut(&id) {
                if e.preedit.take().is_some() {
                    outs.push((id, Out::HidePreedit));
                }
                if e.aux.take().is_some() {
                    outs.push((id, Out::HideAux));
                }
            }
        }
        h.flush(&mut g, outs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grayling_app::system::{Chip, GreyText, Span};
    use std::sync::mpsc::{Receiver, channel};

    struct T {
        hub: Arc<Hub>,
        sys: IbusSystem,
        events: Receiver<Event>,
        now: Arc<Mutex<Instant>>,
        eid: EngineId,
        _dir: tempfile::TempDir,
    }

    fn rig() -> T {
        rig_in(Suggest::Preedit)
    }

    fn rig_in(suggest: Suggest) -> T {
        let dir = tempfile::tempdir().unwrap();
        let start = Instant::now();
        let now = Arc::new(Mutex::new(start));
        let n = now.clone();
        let hub = Hub::with_clocks(
            Config { suggest, ..Config::new(dir.path().join("desktop.json")) },
            Arc::new(move || *n.lock().unwrap()),
            Arc::new(|| 1_796_040_000_000),
        );
        let mut sys = IbusSystem::new(hub.clone());
        let (tx, events) = channel();
        sys.start(tx).unwrap();
        let eid = hub.create_engine();
        hub.set_capabilities(eid, 0b11_1111);
        T { hub, sys, events, now, eid, _dir: dir }
    }

    impl T {
        fn advance(&self, ms: u64) {
            *self.now.lock().unwrap() += Duration::from_millis(ms);
        }

        fn focus(&self, ctx: &str, client: &str) {
            self.hub.focus_in(self.eid, ctx, client);
        }

        fn sur(&self, text: &str, cursor: u32) {
            self.hub.set_surrounding(self.eid, text, cursor, cursor);
            self.hub.set_cursor_location(self.eid, 10, 20, 1, 16);
        }

        fn outs(&self) -> Vec<Out> {
            self.hub.take_outbox().into_iter().map(|a| a.out).collect()
        }

        fn events(&self) -> Vec<Event> {
            self.events.try_iter().collect()
        }

        fn grey(&self, id: u64, word: &str, next: &str) -> Shown {
            Shown { box_id: id, grey: Some(GreyText { word: word.into(), next: next.into(), mid: false }), ..Shown::default() }
        }
    }

    #[test]
    fn a_box_is_read_with_its_program_and_its_state() {
        let mut t = rig();
        assert!(t.sys.read().is_none());
        t.focus("/ctx/1", "gtk3-im:firefox");
        t.sur("Hello wor", 9);
        let b = t.sys.read().unwrap();
        assert_eq!((b.before.as_str(), b.after.as_str(), b.picked.as_str()), ("Hello wor", "", ""));
        assert_eq!(b.app.exe.as_deref(), Some("firefox"));
        assert!(b.editable && !b.secure && !b.composing && b.caret.is_some() && b.title.is_empty());
        assert_eq!(t.events(), [Event::Focus, Event::Changed, Event::Moved]);
        // The same box keeps its id; a new focus has a new one.
        let id = b.id;
        t.sur("Hello worl", 10);
        assert_eq!(t.sys.read().unwrap().id, id);
        t.hub.focus_out(t.eid, Some("/ctx/1"));
        assert!(t.sys.read().is_none());
        t.focus("/ctx/1", "gtk3-im:firefox");
        assert_ne!(t.sys.read().unwrap().id, id);
        assert!(t.events().contains(&Event::Blur));
    }

    #[test]
    fn what_the_box_says_about_itself() {
        let mut t = rig();
        t.focus("/ctx/1", "gtk3-im:gedit");
        t.sur("Hello", 5);
        t.hub.set_content_type(t.eid, content::PURPOSE_PASSWORD, 0);
        assert!(t.sys.read().unwrap().secure);
        t.hub.set_content_type(t.eid, content::PURPOSE_TERMINAL, 0);
        assert!(t.sys.read().unwrap().secure);
        // Private (sensitive: all that Qt 6 on Wayland says of a password box): left alone, and not learned from.
        t.hub.set_content_type(t.eid, 0, content::HINT_PRIVATE);
        let b = t.sys.read().unwrap();
        assert!(b.secure);
        assert!(grayling_app::policy::is_private_title(&b.title), "{:?}", b.title);
        // A selection is read as picked text.
        t.hub.set_surrounding(t.eid, "one two three", 3, 7);
        let b = t.sys.read().unwrap();
        assert_eq!((b.before.as_str(), b.picked.as_str(), b.after.as_str()), ("one", " two", " three"));
    }

    #[test]
    fn text_with_nothing_of_the_boxs_beginning_is_another_box_of_the_same_context() {
        let mut t = rig();
        t.focus("/ctx/1", "gtk3-im:firefox");
        t.sur("Hello wor", 9);
        let id = t.sys.read().unwrap().id;
        // Typing on, deleting, a click inside the text: the same box.
        t.sur("Hello worl", 10);
        t.sur("Hello", 5);
        assert_eq!(t.sys.read().unwrap().id, id);
        t.outs();
        t.events();
        let g = t.grey(id, "d", "");
        t.sys.show(&g);
        // Another box of the page, the same input context: a new box for the loop, and what showed is gone.
        t.sur("A plain textarea", 16);
        let b = t.sys.read().unwrap();
        assert_ne!(b.id, id);
        assert_eq!(b.before, "A plain textarea");
        assert!(t.outs().contains(&Out::HidePreedit));
        assert!(t.events().contains(&Event::Changed));
        // A box that starts empty and the first letters are not "another box".
        t.sur("", 0);
        let id2 = t.sys.read().unwrap().id;
        t.sur("H", 1);
        assert_eq!(t.sys.read().unwrap().id, id2);
    }

    #[test]
    fn a_program_that_says_the_pre_edit_in_its_own_text_is_not_believed_about_it() {
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.sur("Hello ques", 10);
        let id = t.sys.read().unwrap().id;
        t.sys.show(&t.grey(id, "tions", " about"));
        // LibreOffice: its text holds the pre-edit, right after the caret.
        t.hub.set_surrounding(t.eid, "Hello questions about", 10, 10);
        let b = t.sys.read().unwrap();
        assert_eq!((b.before.as_str(), b.after.as_str()), ("Hello ques", ""));
        // Long after, it is the program's own text again.
        t.advance(2000);
        t.hub.set_surrounding(t.eid, "Hello questions about", 10, 10);
        assert_eq!(t.sys.read().unwrap().after, "tions about");
    }

    #[test]
    fn a_reset_that_dropped_the_grey_text_gets_it_back_while_it_is_wanted() {
        let mut t = rig();
        t.focus("/ctx/1", "gtk3-im:firefox");
        t.sur("Hello ques", 10);
        let id = t.sys.read().unwrap().id;
        t.sys.show(&t.grey(id, "tions", ""));
        t.outs();
        // The letter of the grey text typed through, and the toolkit's reset at once after it (a reset long after a key is a click: the next test).
        assert!(!t.hub.process_key(t.eid, 0x74, 28, 0));
        t.outs();
        t.hub.reset(t.eid);
        let outs = t.outs();
        assert!(matches!(&outs[..], [Out::Preedit { text, .. }] if text == "ions"), "{outs:?}");
        // Once hidden, a reset has nothing to give back; a sequence being composed is given up.
        t.sys.show(&Shown::default());
        t.outs();
        t.hub.reset(t.eid);
        assert!(t.outs().is_empty());
        assert!(t.hub.process_key(t.eid, 0xfe51, 0, 0));
        t.outs();
        t.hub.reset(t.eid);
        assert!(!t.sys.read().unwrap().composing);
        assert!(t.outs().is_empty());
    }

    /// A box of a program that tells no text (Chrome): the engine's own text starts empty at the focus.
    fn blind_rig() -> T {
        let t = rig();
        t.hub.set_capabilities(t.eid, 0b01_1001); // pre-edit, focus, property: no surrounding text
        t.focus("/ctx/1", "gtk3-im:google-chrome");
        t.hub.set_cursor_location(t.eid, 10, 20, 1, 16);
        t
    }

    fn type_str(t: &T, s: &str) {
        for c in s.chars() {
            assert!(!t.hub.process_key(t.eid, c as u32, 30, 0));
            t.hub.process_key(t.eid, c as u32, 30, keys::RELEASE);
        }
    }

    #[test]
    fn a_program_that_tells_no_text_gets_a_text_put_together_from_its_keys() {
        let mut t = blind_rig();
        assert!(t.sys.partial());
        // Nothing is known at the focus (the box may be full of text), and nothing is suggested until a word is known from its first letter.
        let b = t.sys.read().unwrap();
        assert_eq!((b.before.as_str(), b.editable), ("", false));
        type_str(&t, "the");
        let b = t.sys.read().unwrap();
        assert_eq!((b.before.as_str(), b.editable, b.after.as_str()), ("the", false, ""));
        type_str(&t, " ques");
        let b = t.sys.read().unwrap();
        assert_eq!((b.before.as_str(), b.editable), ("the ques", true));
        // Backspaces are known; the space typed away makes the word unknown again.
        t.hub.process_key(t.eid, 0xff08, 22, 0);
        assert_eq!(t.sys.read().unwrap().before, "the que");
        // Nothing can be deleted, so nothing is fixed; Tab commits what is asked for and the text follows.
        let b = t.sys.read().unwrap();
        assert!(!t.sys.fixes());
        assert!(!t.sys.replace(&b, 0, 3, "x"));
        assert!(t.sys.insert("stions"));
        assert_eq!(t.sys.read().unwrap().before, "the questions");
    }

    #[test]
    fn what_moves_the_caret_or_changes_the_text_unseen_is_a_start() {
        let mut t = blind_rig();
        type_str(&t, "one two");
        let id = t.sys.read().unwrap().id;
        for (key, state) in [
            (0xff51u32, 0u32),
            (0xff50, 0),
            (0xff55, 0),
            (0xffff, 0),
            (0xff0d, 0),
            (0xff1b, 0),
            (0xff09, 0),
            (0x76, keys::CONTROL),
            (0xff63, 1),
        ] {
            type_str(&t, "one two");
            assert!(!t.hub.process_key(t.eid, key, 40, state), "{key:#x}");
            let b = t.sys.read().unwrap();
            assert_eq!((b.before.as_str(), b.editable), ("", false), "{key:#x}");
            assert_ne!(b.id, id, "a start is a new box for the loop");
        }
        // A click: the toolkit's Reset, with no key just before it.
        type_str(&t, "one two");
        let id = t.sys.read().unwrap().id;
        t.advance(1_000);
        t.hub.reset(t.eid);
        let b = t.sys.read().unwrap();
        assert_eq!((b.before.as_str(), b.editable), ("", false));
        assert_ne!(b.id, id);
        // A new focus is a start too, and so is a pause.
        type_str(&t, "one two");
        t.hub.focus_out(t.eid, None);
        t.focus("/ctx/2", "gtk3-im:google-chrome");
        assert_eq!(t.sys.read().unwrap().before, "");
        type_str(&t, "one two");
        let f = SettingsFile::open(t._dir.path().join("desktop.json"));
        drop(f);
        std::fs::write(t._dir.path().join("desktop.json"), r#"{"enabled": false}"#).unwrap();
        t.hub.poll_settings();
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(t.sys.read().unwrap().before, "");
    }

    #[test]
    fn right_is_passed_on_in_a_blind_box_and_ends_the_text() {
        let mut t = blind_rig();
        type_str(&t, "the ques");
        let id = t.sys.read().unwrap().id;
        t.sys.show(&t.grey(id, "tions", ""));
        t.sys.arm(&[Key::Tab, Key::Right, Key::Escape]);
        t.outs();
        assert!(!t.hub.process_key(t.eid, keys::KEY_RIGHT, 114, 0), "→ takes nothing");
        assert_eq!(t.sys.read().unwrap().before, "");
        // Tab still is held while the grey text shows.
        let mut t = blind_rig();
        type_str(&t, "the ques");
        let id = t.sys.read().unwrap().id;
        t.sys.show(&t.grey(id, "tions", ""));
        t.sys.arm(&[Key::Tab, Key::Right, Key::Escape]);
        assert!(t.hub.process_key(t.eid, keys::KEY_TAB, 23, 0));
    }

    #[test]
    fn a_program_that_says_it_has_text_and_never_sends_it_is_blind_after_four_letters() {
        let mut t = rig();
        t.focus("/ctx/1", "gtk3-im:slack");
        t.hub.set_cursor_location(t.eid, 10, 20, 1, 16);
        assert!(!t.sys.partial());
        type_str(&t, "abc");
        assert!(!t.sys.partial());
        // (four letters in a moment are not enough: a slow program may be about to send its text)
        t.advance(2_000);
        type_str(&t, "d");
        assert!(t.sys.partial(), "four letters and no text for a good while");
        // What is known begins with the letter that made it blind (the ones before it were not kept).
        type_str(&t, "e fg");
        assert_eq!(t.sys.read().unwrap().before, "de fg");
        // A program that does send its text is believed from then on.
        t.hub.set_surrounding(t.eid, "abcde fg", 8, 8);
        assert!(!t.sys.partial());
        assert_eq!(t.sys.read().unwrap().before, "abcde fg");
    }

    #[test]
    fn a_first_text_that_is_older_than_the_letters_passed_on_is_not_believed() {
        let mut t = rig();
        t.focus("/ctx/1", "gtk3-im:firefox");
        t.hub.set_cursor_location(t.eid, 10, 20, 1, 16);
        // A slow computer: eleven letters and a space are passed on before Firefox has sent a word of text (blind from the fourth letter).
        type_str(&t, "Plea");
        t.advance(2_000);
        type_str(&t, "se send me");
        assert!(t.sys.partial());
        // Its first text is the one from five letters in: not the box's text now. The letters put together stay, and the engine does not go back to it.
        t.hub.set_surrounding(t.eid, "Pleas", 5, 5);
        assert!(t.sys.partial(), "still putting the text together");
        let before = t.sys.read().unwrap().before;
        assert!(before.ends_with("send me"), "{before:?}");
        // A text that has the letters is believed.
        t.hub.set_surrounding(t.eid, "Please send me", 14, 14);
        assert!(!t.sys.partial());
        assert_eq!(t.sys.read().unwrap().before, "Please send me");
    }

    #[test]
    fn a_reset_right_after_a_key_does_not_restart_the_text_put_together() {
        let mut t = rig();
        t.focus("/ctx/1", "gtk3-im:firefox");
        t.hub.set_cursor_location(t.eid, 10, 20, 1, 16);
        type_str(&t, "Plea");
        t.advance(2_000);
        type_str(&t, "se send me");
        assert!(t.sys.partial());
        // Firefox's reset after a key: the letters stay.
        t.advance(40);
        t.hub.reset(t.eid);
        assert!(t.sys.read().unwrap().before.ends_with("send me"));
        // A reset long after a key is a click: a start.
        t.advance(2_000);
        t.hub.reset(t.eid);
        assert_eq!(t.sys.read().unwrap().before, "");
    }

    #[test]
    fn libreoffice_gets_no_fix_but_its_suggestions_stay() {
        let mut t = rig();
        t.focus("/ctx/1", "gtk3-im:soffice");
        t.sur("I wrold ", 8);
        let b = t.sys.read().unwrap();
        assert!(!t.sys.fixes() && !t.sys.partial());
        assert!(!t.sys.replace(&b, 2, 7, "world"));
        t.outs();
        let chip = Chip { span: Span { start: 2, end: 7 }, typed: "wrold".into(), word: "world".into(), tab: true };
        t.sys.show(&Shown { box_id: b.id, chip: Some(chip), ..Shown::default() });
        assert!(t.outs().is_empty(), "no auxiliary text where the fix is not offered");
        t.sys.show(&t.grey(b.id, "tions", ""));
        assert!(matches!(&t.outs()[..], [Out::Preedit { .. }]));
    }

    #[test]
    fn no_caret_rectangle_no_caret() {
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.hub.set_surrounding(t.eid, "Hello", 5, 5);
        assert!(t.sys.read().unwrap().caret.is_none());
        t.hub.set_cursor_location(t.eid, 1, 2, 3, 4);
        assert!(t.sys.read().unwrap().caret.is_some());
    }

    #[test]
    fn a_box_that_never_sends_its_text_is_left_alone_after_300_ms_of_keys() {
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.hub.set_cursor_location(t.eid, 1, 2, 3, 4);
        assert!(t.sys.read().unwrap().editable);
        // A key comes and nothing follows.
        assert!(!t.hub.process_key(t.eid, 'a' as u32, 38, 0));
        t.advance(299);
        assert!(t.sys.read().unwrap().editable);
        t.advance(2);
        assert!(!t.sys.read().unwrap().editable);
        // When it sends its text it is a box like any.
        t.hub.set_surrounding(t.eid, "a", 1, 1);
        assert!(t.sys.read().unwrap().editable);
        // A program that says it has no surrounding text is left alone at once.
        let t2 = rig();
        t2.hub.set_capabilities(t2.eid, 0b01);
        t2.hub.focus_in(t2.eid, "/c", "x");
        let mut s2 = IbusSystem::new(t2.hub.clone());
        assert!(!s2.read().unwrap().editable);
    }

    #[test]
    fn text_that_does_not_fit_its_counts_is_not_believed() {
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.hub.set_surrounding(t.eid, "abc", 7, 7);
        assert!(!t.sys.read().unwrap().editable);
        t.hub.set_surrounding(t.eid, "abc", 3, 3);
        assert!(t.sys.read().unwrap().editable);
    }

    #[test]
    fn insert_and_replace_edit_what_the_program_holds_in_characters() {
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.sur("😀 cafe\u{301} definately ", 19);
        let b = t.sys.read().unwrap();
        t.outs();
        let start = b.before.find("definately").unwrap();
        assert!(t.sys.replace(&b, start, start + 10, "definitely"));
        let outs = t.outs();
        assert_eq!(outs, [Out::Delete { offset: -11, n: 11 }, Out::Commit("definitely ".into())]);
        let after = t.sys.read().unwrap();
        assert_eq!(after.before, "😀 cafe\u{301} definitely ");
        // Insert at the caret.
        assert!(t.sys.insert("ok"));
        assert_eq!(t.outs(), [Out::Commit("ok".into())]);
        assert_eq!(t.sys.read().unwrap().before, "😀 cafe\u{301} definitely ok");
        assert!(t.events().iter().filter(|e| **e == Event::Changed).count() >= 2);
    }

    #[test]
    fn a_key_that_takes_back_the_added_space_is_taken_by_the_engine_and_committed_in_its_place() {
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.sur("Hello questions ", 16);
        t.outs();
        // The loop says which characters would take the space back, for the text it read.
        t.sys.take_back(",.", "Hello questions ", "");
        let comma = 0x2c;
        assert!(t.hub.process_key(t.eid, comma, 0, 0), "the engine takes the key");
        assert_eq!(t.outs(), [Out::Delete { offset: -1, n: 1 }, Out::Commit(",".into())]);
        assert_eq!(t.sys.read().unwrap().before, "Hello questions,");
        // Its release is swallowed too, and nothing is left to take back.
        assert!(t.hub.process_key(t.eid, comma, 0, keys::RELEASE));
        assert!(!t.hub.process_key(t.eid, comma, 0, 0), "the next comma is the program's");
        // A letter is the program's, and clears it; so does a key against another text.
        t.sur("Hello questions ", 16);
        t.sys.take_back(",.", "Hello questions ", "");
        assert!(!t.hub.process_key(t.eid, 'x' as u32, 0, 0));
        assert!(!t.hub.process_key(t.eid, comma, 0, 0));
        t.sur("Hello questions ", 16);
        t.sys.take_back(",.", "Hello questions ", "");
        t.sur("Hello", 5);
        assert!(!t.hub.process_key(t.eid, comma, 0, 0), "the text is not the one the space was added to");
        // The loop's text is not the engine's: no take-over is set.
        t.sur("Hello questions ", 16);
        t.sys.take_back(",.", "Other text ", "");
        assert!(!t.hub.process_key(t.eid, comma, 0, 0));
    }

    #[test]
    fn a_replace_that_no_longer_fits_is_refused() {
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.sur("I definately ", 13);
        let b = t.sys.read().unwrap();
        t.outs();
        // The text changed since it was read.
        t.sur("I definately x", 14);
        assert!(!t.sys.replace(&b, 2, 12, "definitely"));
        // The focus moved to another box.
        t.sur("I definately ", 13);
        let b = t.sys.read().unwrap();
        t.focus("/ctx/2", "x");
        t.sur("I definately ", 13);
        assert!(!t.sys.replace(&b, 2, 12, "definitely"));
        // A selection cannot be replaced around.
        t.hub.set_surrounding(t.eid, "I definately ", 13, 2);
        let b = t.sys.read().unwrap();
        t.outs();
        assert!(!t.sys.replace(&b, 2, 12, "definitely"));
        assert!(t.outs().is_empty());
        // Nothing has the focus: nothing is typed.
        t.hub.focus_out(t.eid, None);
        assert!(!t.sys.insert("x"));
    }

    #[test]
    fn grey_text_is_the_preedit_with_the_caret_before_it_and_is_sent_once() {
        let mut t = rig_in(Suggest::Auto);
        t.focus("/ctx/1", "gtk3-im:gedit");
        t.sur("Hello ques", 10);
        t.outs();
        let id = t.sys.read().unwrap().id;
        t.sys.show(&t.grey(id, "tions", " about"));
        let outs = t.outs();
        let [Out::Preedit { text, attrs }] = &outs[..] else { panic!("{outs:?}") };
        assert_eq!(text, "tions about");
        assert_eq!(attrs.len(), 2);
        // The same again sends nothing.
        t.sys.show(&t.grey(id, "tions", " about"));
        assert!(t.outs().is_empty());
        // Nothing to show hides it, once.
        t.sys.show(&Shown::default());
        assert_eq!(t.outs(), [Out::HidePreedit]);
        t.sys.show(&Shown::default());
        assert!(t.outs().is_empty());
        // What is for another box does not show.
        t.sys.show(&t.grey(id + 5, "x", ""));
        assert!(t.outs().is_empty());
        // A program that cannot show pre-edit text gets the suggestion in the popup instead (what the capabilities say).
        t.hub.set_capabilities(t.eid, 0b10);
        t.sys.show(&t.grey(id, "tions", ""));
        assert_eq!(
            t.outs(),
            [Out::Aux("tions  ⇥ Tab".into())],
            "no pre-edit; the box is blind here (no surrounding text), so the whole word is what is known of it"
        );
    }

    #[test]
    fn a_reset_with_no_key_before_it_is_a_click_and_takes_the_suggestion_away() {
        for suggest in [Suggest::Preedit, Suggest::Popup] {
            let mut t = rig_in(suggest);
            t.focus("/ctx/1", "gtk3-im:x");
            t.sur("Hello ques", 10);
            t.outs();
            let id = t.sys.read().unwrap().id;
            t.sys.show(&t.grey(id, "tions", " about"));
            t.outs();
            // A key, then a reset at once: the toolkit's own (Firefox does it on almost every key): the suggestion is sent again.
            assert!(!t.hub.process_key(t.eid, 0x71, 24, 0));
            t.outs();
            t.advance(40);
            t.hub.reset(t.eid);
            // A reset much later, with no key: a click. What shows goes, and the box is not known until the program says its text.
            t.advance(2_000);
            t.sys.show(&t.grey(id, "tions", " about"));
            t.outs();
            t.hub.reset(t.eid);
            let o = t.outs();
            assert!(o.contains(&if suggest == Suggest::Preedit { Out::HidePreedit } else { Out::HideAux }), "{suggest:?}: {o:?}");
            assert!(!t.sys.read().unwrap().editable, "unknown until the program says its text");
            t.sur("Hello ques", 3);
            let b = t.sys.read().unwrap();
            assert!(b.editable && b.before == "Hel");
        }
    }

    #[test]
    fn what_was_worked_out_before_a_key_is_not_drawn_after_it() {
        for suggest in [Suggest::Preedit, Suggest::Popup] {
            let mut t = rig_in(suggest);
            t.focus("/ctx/1", "gtk3-im:x");
            t.sur("Hello que", 9);
            t.outs();
            let id = t.sys.read().unwrap().id;
            let serial = t.sys.key_serial();
            // The key `s` is passed on between the loop's read and its draw (they are different threads).
            assert!(!t.hub.process_key(t.eid, 0x73, 39, 0));
            t.outs();
            assert!(!t.sys.show_for(&t.grey(id, "stion", " about"), serial));
            assert!(t.outs().is_empty(), "{suggest:?}: nothing of the old suggestion is drawn");
            // A suggestion worked out after it is.
            let serial = t.sys.key_serial();
            assert!(t.sys.show_for(&t.grey(id, "tion", " about"), serial));
            assert!(!t.outs().is_empty());
            // Hiding is always fine.
            assert!(t.sys.show_for(&Shown::default(), 0));
        }
    }

    #[test]
    fn what_was_worked_out_for_another_text_is_not_put_in() {
        for suggest in [Suggest::Preedit, Suggest::Popup] {
            let mut t = rig_in(suggest);
            t.focus("/ctx/1", "gtk3-im:firefox");
            t.sur("Hello que", 9);
            t.outs();
            let id = t.sys.read().unwrap().id;
            t.sys.show(&t.grey(id, "stion", " about"));
            t.outs();
            // The program's text moves on without a key the engine saw (Firefox sends its text just before a key): the letter was typed.
            t.hub.set_surrounding(t.eid, "Hello ques", 10, 10);
            assert!(!t.sys.insert("stion about"), "{suggest:?}: not for this text");
            let o = t.outs();
            assert!(o.contains(&if suggest == Suggest::Preedit { Out::HidePreedit } else { Out::HideAux }), "{o:?}");
            assert!(!o.iter().any(|x| matches!(x, Out::Commit(_))));
            // For the text it was worked out for (and the letters typed through it), it goes in.
            t.sur("Hello que", 9);
            t.sys.show(&t.grey(id, "stion", ""));
            t.outs();
            assert!(!t.hub.process_key(t.eid, 0x73, 39, 0));
            t.outs();
            assert!(t.sys.insert("tion"));
            assert!(t.outs().iter().any(|x| matches!(x, Out::Commit(c) if c == "tion")));
            // A box the engine does not know (a key it cannot work out passed): nothing goes in.
            t.sys.show(&t.grey(id, "x", ""));
            assert!(!t.hub.process_key(t.eid, 0xff51, 100, 0));
            t.outs();
            assert!(!t.sys.insert("x"));
        }
    }

    #[test]
    fn firefox_at_a_human_speed_says_its_text_after_the_keys_and_is_always_known() {
        let mut t = rig();
        t.focus("/ctx/1", "gtk3-im:firefox");
        t.hub.set_surrounding(t.eid, "", 0, 0);
        t.advance(300);
        type_str(&t, "H");
        t.advance(7);
        t.hub.reset(t.eid);
        t.advance(4);
        t.hub.set_surrounding(t.eid, "H", 1, 1);
        assert_eq!(t.sys.read().unwrap().before, "H");
        t.advance(9);
        t.hub.reset(t.eid);
        t.advance(5);
        type_str(&t, "e");
        t.advance(12);
        // Its text before the second key is the text with the first only.
        t.hub.set_surrounding(t.eid, "H", 1, 1);
        let b = t.sys.read().unwrap();
        assert!(b.editable, "known");
        assert_eq!(b.before, "He");
        t.advance(10);
        t.hub.reset(t.eid);
        t.hub.set_surrounding(t.eid, "He", 2, 2);
        assert_eq!(t.sys.read().unwrap().before, "He");
    }

    #[test]
    fn where_the_suggestion_shows_is_decided_by_what_is_known() {
        let all = 0b11_1111;
        // The pre-edit only where it was measured clean: GTK's module (and Firefox, which uses it) with a box that tells its text.
        assert!(!Suggest::Auto.popup("gtk3-im:firefox", all, false));
        assert!(!Suggest::Auto.popup("gtk4-im:gedit", all, false));
        // Not clean, or not known: the popup. GNOME Shell (no style), Qt's plugin and Chromium (they commit it), XIM, no name, a box that tells no text.
        for client in ["gnome-shell", "QIBusInputContext", "xim", "", "fake", "gtk3-im:epiphany"] {
            assert!(Suggest::Auto.popup(client, all, false), "{client:?}");
        }
        assert!(Suggest::Auto.popup("gtk3-im:google-chrome", 0x9, true));
        // A program that takes no pre-edit.
        assert!(Suggest::Auto.popup("gtk3-im:x", 0b10, false));
        assert!(Suggest::Popup.popup("gtk3-im:x", all, false) && !Suggest::Preedit.popup("gnome-shell", 0, true));
        assert_eq!(
            (Suggest::from_env(Some("aux")), Suggest::from_env(Some("preedit")), Suggest::from_env(None)),
            (Suggest::Popup, Suggest::Preedit, Suggest::Auto)
        );
    }

    #[test]
    fn a_suggestion_in_the_popup_is_the_whole_word_and_the_key_and_stays_while_the_letters_follow_it() {
        let mut t = rig_in(Suggest::Popup);
        t.focus("/ctx/1", "gnome-shell");
        t.sur("Hello ques", 10);
        t.outs();
        let id = t.sys.read().unwrap().id;
        t.sys.show(&t.grey(id, "tions", " about"));
        // No pre-edit; the whole word (not what is left of it), the next word, the key.
        assert_eq!(t.outs(), [Out::Aux("questions about  ⇥ Tab".into())]);
        t.sys.show(&t.grey(id, "tions", " about"));
        assert!(t.outs().is_empty(), "sent once");
        t.sys.arm(&[Key::Tab, Key::Right, Key::Escape]);
        // The next letter of the suggestion: the popup stays (the whole word is the same); anything else takes it away.
        assert!(!t.hub.process_key(t.eid, 0x74, 28, 0));
        let o = t.outs();
        assert!(!o.contains(&Out::HideAux), "{o:?}");
        assert!(!t.hub.process_key(t.eid, 0x78, 53, 0));
        let o = t.outs();
        assert!(o.contains(&Out::HideAux), "{o:?}");
        // A word typed wrong has its chip in the same place, and wins.
        let chip = Chip { span: Span { start: 2, end: 12 }, typed: "definately".into(), word: "definitely".into(), tab: true };
        t.sur("I definately ", 13);
        t.outs();
        let id = t.sys.read().unwrap().id;
        t.sys.show(&Shown {
            box_id: id,
            chip: Some(chip),
            grey: Some(GreyText { word: "x".into(), next: "".into(), mid: false }),
            ..Shown::default()
        });
        assert_eq!(t.outs(), [Out::Aux("definately → definitely  ⇥ Tab".into())]);
    }

    #[test]
    fn the_chip_is_the_auxiliary_text_and_names_the_key() {
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.sur("I definately ", 13);
        t.outs();
        let id = t.sys.read().unwrap().id;
        let chip = |tab| Chip { span: Span { start: 2, end: 12 }, typed: "definately".into(), word: "definitely".into(), tab };
        t.sys.show(&Shown { box_id: id, chip: Some(chip(true)), ..Shown::default() });
        assert_eq!(t.outs(), [Out::Aux("definately → definitely  ⇥ Tab".into())]);
        // A chip that Tab does not take has nothing to say.
        t.sys.show(&Shown { box_id: id, chip: Some(chip(false)), ..Shown::default() });
        assert_eq!(t.outs(), [Out::HideAux]);
        assert_eq!(chip_text(Accept::Right, "teh", "the"), "teh → the  ⇥ →");
        assert_eq!(chip_text(Accept::CtrlSpace, "teh", "the"), "teh → the  ⇥ Ctrl+Space");
    }

    #[test]
    fn a_corrected_sentence_is_the_auxiliary_text_with_its_changed_words_styled_and_wins_over_a_word() {
        use grayling_app::system::SentenceChip;
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.sur("I definately recieved teh letter. ", 34);
        t.outs();
        let id = t.sys.read().unwrap().id;
        let text = "I definitely received the letter.";
        let changed = vec![Span { start: 2, end: 12 }, Span { start: 13, end: 21 }, Span { start: 22, end: 25 }];
        let sentence = SentenceChip {
            text: text.into(),
            changed,
            span: Span { start: 2, end: 25 },
            with: "definitely received the".into(),
            improve: false,
        };
        let chip = Chip { span: Span { start: 2, end: 12 }, typed: "definately".into(), word: "definitely".into(), tab: true };
        let v = Shown { box_id: id, sentence: Some(sentence.clone()), chip: Some(chip), ..Shown::default() };
        t.sys.show(&v);
        let o = t.outs();
        let [Out::AuxMarked { text: shown, attrs }] = o.as_slice() else { panic!("{o:?}") };
        assert_eq!(shown, "I definitely received the letter.  ⇥ Tab");
        // Each changed word is amber and underlined, in characters.
        let spans: Vec<(u32, u32)> = attrs.iter().filter(|a| a.kind == wire::ATTR_UNDERLINE).map(|a| (a.start, a.end)).collect();
        assert_eq!(spans, [(2, 12), (13, 21), (22, 25)]);
        assert!(attrs.iter().any(|a| a.kind == wire::ATTR_FOREGROUND && a.value == CHANGED));
        // Sent once; an Improve (nothing marked) is plain text; hiding takes it away.
        t.sys.show(&v);
        assert!(t.outs().is_empty());
        let improve = SentenceChip { changed: vec![], improve: true, text: "A rewrite.".into(), ..sentence };
        t.sys.show(&Shown { box_id: id, sentence: Some(improve), ..Shown::default() });
        assert_eq!(t.outs(), [Out::Aux("A rewrite.  ⇥ Tab".into())]);
        t.sys.show(&Shown::default());
        assert_eq!(t.outs(), [Out::HideAux]);
    }

    #[test]
    fn the_shortcut_of_improve_is_taken_only_while_it_is_held_and_nothing_else_is() {
        use grayling_app::chord::Chord;
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.sur("Hello there. ", 13);
        t.outs();
        let chord = Chord::parse("shift+meta+g").unwrap();
        let (g, shift, super_mask) = (0x47, keys::SHIFT, 1 << 26);
        // Not held: every key passes, whatever it is.
        assert!(!t.hub.process_key(t.eid, g, 42, shift | super_mask));
        t.sys.improve_chord(Some(&chord));
        // Held: exactly this key with exactly these modifiers (Caps Lock and Num Lock do not count; Shift makes the letter upper case).
        assert!(!t.hub.process_key(t.eid, g, 42, super_mask));
        assert!(!t.hub.process_key(t.eid, g, 42, shift));
        assert!(!t.hub.process_key(t.eid, g, 42, shift | super_mask | keys::CONTROL));
        assert!(!t.hub.process_key(t.eid, 0x48, 43, shift | super_mask));
        assert!(t.hub.process_key(t.eid, g, 42, shift | super_mask | keys::LOCK | keys::MOD2));
        // Its release goes with it, and then the key passes again.
        assert!(t.hub.process_key(t.eid, g, 42, shift | super_mask | keys::RELEASE));
        assert!(!t.hub.process_key(t.eid, g, 42, shift | super_mask | keys::RELEASE));
        // Let go: it passes.
        t.sys.improve_chord(None);
        assert!(!t.hub.process_key(t.eid, g, 42, shift | super_mask));
    }

    #[test]
    fn typed_through_letters_cut_the_pre_edit_before_the_answer() {
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.sur("Hello ques", 10);
        let id = t.sys.read().unwrap().id;
        t.sys.show(&t.grey(id, "tions", " about"));
        t.outs();
        assert!(!t.hub.process_key(t.eid, 't' as u32, 28, 0));
        let outs = t.outs();
        let Out::Preedit { text, attrs } = &outs[0] else { panic!("{outs:?}") };
        assert_eq!(text, "ions about");
        // The colours moved with it: the word covers 4 characters now, the next word begins at 4.
        assert_eq!((attrs[0].start, attrs[0].end, attrs[1].start, attrs[1].end), (0, 4, 4, 10));
        assert_eq!(outs[1], Out::Again { after_ms: REPEAT_AFTER_KEY_MS });
        assert_eq!(outs[2], Out::Require { after_ms: REQUIRE_AFTER_KEY_MS });
        // Sent again when it is due, if it is still wanted; not after it was hidden.
        t.hub.repeat_preedit(t.eid);
        assert!(matches!(&t.outs()[..], [Out::Preedit { text, .. }, Out::Again { after_ms: 250 }] if text == "ions about"));
        // Twice more, later (a slow toolkit ends its composition after the first); then no more.
        t.hub.repeat_preedit(t.eid);
        assert!(matches!(&t.outs()[..], [Out::Preedit { .. }, Out::Again { after_ms: 800 }]));
        t.hub.repeat_preedit(t.eid);
        assert!(matches!(&t.outs()[..], [Out::Preedit { .. }]));
        // The release changes nothing; another letter that does not fit hides it.
        assert!(!t.hub.process_key(t.eid, 't' as u32, 28, keys::RELEASE));
        assert!(t.outs().is_empty());
        assert!(!t.hub.process_key(t.eid, 'x' as u32, 53, 0));
        assert_eq!(t.outs()[0], Out::HidePreedit);
        // Modifiers on their own change nothing.
        t.sys.show(&t.grey(id, "tions", ""));
        t.outs();
        assert!(!t.hub.process_key(t.eid, 0xffe1, 50, 0));
        assert!(t.outs().is_empty());
        // Backspace, an arrow, Ctrl+a: hide.
        for k in [0xff08u32, 0xff51] {
            t.sys.show(&Shown::default());
            t.sys.show(&t.grey(id, "tions", ""));
            t.outs();
            assert!(!t.hub.process_key(t.eid, k, 1, 0));
            assert_eq!(t.outs()[0], Out::HidePreedit, "{k:#x}");
        }
    }

    #[test]
    fn requests_for_text_after_keys_are_not_repeated_while_one_waits() {
        let t = rig();
        t.focus("/ctx/1", "x");
        t.sur("a", 1);
        t.outs();
        for c in "bcd".chars() {
            t.hub.process_key(t.eid, c as u32, 40, 0);
        }
        let requires = t.outs().into_iter().filter(|o| matches!(o, Out::Require { .. })).count();
        assert_eq!(requires, 1);
        // Once it was sent, the next key asks again.
        t.hub.required(t.eid);
        t.hub.process_key(t.eid, 'e' as u32, 40, 0);
        assert_eq!(t.outs().into_iter().filter(|o| matches!(o, Out::Require { .. })).count(), 1);
        // A caret that moves asks at once, unless a request is out.
        t.hub.set_surrounding(t.eid, "abcde", 5, 5);
        t.hub.set_cursor_location(t.eid, 50, 20, 1, 16);
        assert_eq!(t.outs(), [Out::Require { after_ms: 0 }]);
        t.hub.set_cursor_location(t.eid, 60, 20, 1, 16);
        assert!(t.outs().is_empty());
        t.advance(200);
        t.hub.set_cursor_location(t.eid, 70, 20, 1, 16);
        assert_eq!(t.outs(), [Out::Require { after_ms: 0 }]);
    }

    #[test]
    fn held_keys_are_swallowed_with_their_release_and_passed_on_when_the_loop_says() {
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.sur("Hello ques", 10);
        t.outs();
        // Not held: passes.
        assert!(!t.hub.process_key(t.eid, keys::KEY_TAB, 23, 0));
        t.sur("Hello ques", 10);
        let id = t.sys.read().unwrap().id;
        t.sys.show(&t.grey(id, "tions", ""));
        t.outs();
        // Held, but nothing shows (the grey text was hidden by a key): the key is the program's.
        t.sys.arm(&[Key::Tab, Key::Escape]);
        t.sys.show(&Shown::default());
        assert!(!t.hub.process_key(t.eid, keys::KEY_TAB, 23, 0));
        t.sur("Hello ques", 10);
        t.sys.show(&t.grey(id, "tions", ""));
        t.outs();
        assert!(t.hub.process_key(t.eid, keys::KEY_TAB, 23, 0));
        assert!(t.events().contains(&Event::Key(Key::Tab)));
        // The loop finds it was not for the suggestion and types the key into the program: its press now, its release passes by itself.
        t.outs();
        t.sys.pass(Key::Tab);
        assert_eq!(t.outs(), [Out::Forward { keyval: keys::KEY_TAB, keycode: 23, state: 0 }]);
        assert!(!t.hub.process_key(t.eid, keys::KEY_TAB, 23, keys::RELEASE));
        // When the release came before, the program gets both.
        assert!(t.hub.process_key(t.eid, keys::KEY_ESCAPE, 9, 0));
        assert!(t.hub.process_key(t.eid, keys::KEY_ESCAPE, 9, keys::RELEASE));
        t.sys.pass(Key::Escape);
        assert_eq!(
            t.outs(),
            [
                Out::Forward { keyval: keys::KEY_ESCAPE, keycode: 9, state: 0 },
                Out::Forward { keyval: keys::KEY_ESCAPE, keycode: 9, state: keys::RELEASE }
            ]
        );
        // Released (the loop disarmed): the keys pass.
        t.sys.arm(&[]);
        assert!(!t.hub.process_key(t.eid, keys::KEY_TAB, 23, 0));
        // Keys of a box that is not in focus are not held either.
        t.sys.arm(&[Key::Tab]);
        t.hub.focus_out(t.eid, None);
        assert!(!t.hub.process_key(t.eid, keys::KEY_TAB, 23, 0));
    }

    #[test]
    fn dead_keys_and_compose_are_done_by_the_engine_and_then_its_keys_are_swallowed_with_their_releases() {
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.sur("caf", 3);
        t.outs();
        let id = t.sys.read().unwrap().id;
        t.sys.show(&t.grey(id, "e", ""));
        t.outs();
        assert!(t.hub.process_key(t.eid, 0xfe51, 0, 0));
        let outs = t.outs();
        let Out::Preedit { text, attrs } = outs.last().unwrap() else { panic!("{outs:?}") };
        assert_eq!(text, "´");
        assert_eq!(attrs[0].kind, wire::ATTR_UNDERLINE);
        assert!(t.sys.read().unwrap().composing, "the loop leaves a box alone while it is composing");
        // The grey text does not come back while it composes.
        t.sys.show(&t.grey(id, "e", ""));
        assert!(t.outs().is_empty());
        assert!(t.hub.process_key(t.eid, 0xfe51, 0, keys::RELEASE));
        assert!(t.hub.process_key(t.eid, 'e' as u32, 26, 0));
        let outs = t.outs();
        assert!(outs.contains(&Out::Commit("é".into())), "{outs:?}");
        assert!(t.hub.process_key(t.eid, 'e' as u32, 26, keys::RELEASE));
        assert!(!t.sys.read().unwrap().composing);
        assert_eq!(t.sys.read().unwrap().before, "café");
        // A key that is not part of one passes as before, and a release that was not swallowed passes.
        assert!(!t.hub.process_key(t.eid, 'x' as u32, 26, 0));
        assert!(!t.hub.process_key(t.eid, 'x' as u32, 26, keys::RELEASE));
        // Dead keys work in a password box too (typing é there is typing).
        t.hub.set_content_type(t.eid, content::PURPOSE_PASSWORD, 0);
        assert!(t.hub.process_key(t.eid, 0xfe50, 0, 0));
        assert!(t.hub.process_key(t.eid, 'a' as u32, 0, 0));
        assert!(t.outs().contains(&Out::Commit("à".into())));
    }

    #[test]
    fn the_menu_comes_with_the_focus_and_its_items_change_the_settings() {
        let t = rig();
        t.focus("/ctx/1", "x");
        let outs = t.outs();
        let Out::RegisterProps(menu) = &outs[0] else { panic!("{outs:?}") };
        assert_eq!(menu.symbol, "G");
        assert!(matches!(outs[1], Out::Require { after_ms: 0 }));
        let action = t.hub.property_activate(t.eid, crate::panel::KEY_ENABLED, 0);
        assert_eq!(action, crate::panel::Action::Changed);
        let outs = t.outs();
        let Out::UpdateProp(menu) = &outs[0] else { panic!("{outs:?}") };
        assert_eq!(menu.symbol, "g");
        assert_eq!(menu.sub[0].state, wire::STATE_UNCHECKED);
        assert_eq!(t.hub.property_activate(t.eid, crate::panel::KEY_SETTINGS, 0), crate::panel::Action::OpenSettings);
        // Another copy of the app changes the file: the menu follows.
        std::thread::sleep(Duration::from_millis(20));
        let mut f = SettingsFile::open(t._dir.path().join("desktop.json"));
        f.update(&serde_json::json!({"enabled": true, "learn": false})).unwrap();
        assert!(t.hub.poll_settings());
        let outs = t.outs();
        let Out::UpdateProp(menu) = &outs[0] else { panic!("{outs:?}") };
        assert_eq!(menu.symbol, "G");
        assert_eq!(menu.sub[2].state, wire::STATE_UNCHECKED);
    }

    #[test]
    fn engines_come_and_go() {
        let t = rig();
        assert_eq!(t.hub.engine_count(), 1);
        let second = t.hub.create_engine();
        assert_ne!(second, t.eid);
        t.hub.focus_in(second, "/a", "x");
        assert!(t.hub.focused_box().is_some());
        t.hub.destroy_engine(second);
        assert_eq!(t.hub.focused_box(), None);
        assert_eq!(t.hub.engine_count(), 1);
        assert!(t.events().contains(&Event::Blur));
    }

    #[test]
    fn stop_hides_what_shows_and_releases_the_keys() {
        let mut t = rig();
        t.focus("/ctx/1", "x");
        t.sur("Hello ques", 10);
        let id = t.sys.read().unwrap().id;
        t.sys.show(&t.grey(id, "tions", ""));
        t.sys.arm(&[Key::Tab]);
        t.outs();
        t.sys.stop();
        assert_eq!(t.outs(), [Out::HidePreedit]);
        assert!(t.hub.armed().is_empty());
        assert!(t.sys.permission());
    }
}
