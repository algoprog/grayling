//! The loop of docs/desktop.md: events from a [`System`] and the host's [`Link`] are merged, the box with the focus is read (at most once
//! every 8 ms), [`Suggester`] says what to do, and the effects are carried out: what shows, which hotkeys are held, requests, counts, the
//! bag.
//!
//! [`Looper`] is the loop as a state machine with no thread and no waiting: [`Looper::handle`] takes what happened, [`Looper::poll`]
//! does what is due, [`Looper::next_wake`] says when to come again. It reads time only through its [`Clock`], so a test drives it with a
//! manual one and a fake system and link. [`spawn`] runs it on a thread of its own and gives a [`Handle`].
//!
//! Rules it keeps (they are tested):
//!
//! * **A read at most every 8 ms** however many events come; except that a key that was held as a hotkey is answered with a read of its own.
//! * **Hotkeys are held exactly while there is something for them to do**: after every call, the keys held are those [`Suggester::takes`]
//!   says (Tab, → and Esc, with the key `accept` names doing Tab's work) and none while the loop is not showing anything: when the focus
//!   leaves, the computer sleeps, suggestions are paused or turned off, the box is left alone, or the host is gone, everything is hidden and
//!   released in the same call.
//! * **A screen reader running** (docs/accessibility.md): while [`System::screen_reader`] says so and the setting `with_screen_reader`
//!   is off, the loop is as paused: hides and releases every key in the same call, reads nothing, tells the bag's follower nothing.
//!   With the setting on, a suggestion that has stood unchanged for [`SPEAK_AFTER_MS`] is said once through [`System::announce`].
//! * **A hung program** (a read that takes longer than the system's [`System::read_limit`]) hides everything, and the loop does not read
//!   again for 250 ms, doubling up to 4 s, so that it costs nothing.
//! * **Nothing typed is logged.** This module has no log.

use crate::bag::{CONTEXT_WORDS, Finished, Follower, Own, SharedBag};
use crate::chord::{Chord, Os};
use crate::clock::{Clock, Millis};
use crate::link::{AskOptions, CorrectReply, Link, LinkEvent, LinkSink, NoAnswer, Reply};
use crate::policy::{Policy, Why};
use crate::provider;
use crate::sentence::{Act, Corrector};
use crate::sentences;
use crate::settings::{Accept, Settings, SettingsFile};
use crate::system::{BoxState, Chip, Event, GreyText, Key, Shown, Span, System};
use grayling_typing::logic::{self, add_counts, add_verdict, chips_of, split_counts_default};
use grayling_typing::types::{Counts, Judged, State, Where};
use grayling_typing::{Effect, Effects, Field, Gate, Key as TKey, Place, Suggester};
use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Reads of the box are at least this far apart.
pub const READ_EVERY_MS: Millis = 8;
/// An Improve asked for (the shortcut, the tray) waits this long for the box to be read (the tray's menu takes the focus for a moment).
pub const IMPROVE_WAIT_MS: Millis = 10_000;
/// While something shows, the caret is read again this often.
pub const CARET_EVERY_MS: Millis = 100;
/// Counts and judged guesses are sent to the host in batches this far apart.
pub const COUNTS_EVERY_MS: Millis = 15_000;
/// The settings file is looked at this often.
pub const SETTINGS_EVERY_MS: Millis = 1_000;
/// After a hung read: how long before the next one, first and at most.
pub const HUNG_FIRST_MS: Millis = 250;
pub const HUNG_MAX_MS: Millis = 4_000;
/// How long what shows stays while the program does not answer the looks at the caret's place ([`System::unanswered`]).
pub const UNANSWERED_MS: Millis = 1_000;
/// When a box that was being read gives nothing: the looks for it made after that though nothing says that anything changed, each this long
/// after the one before. A busy program can fail a read in ways that cannot be told from a box that is gone (Firefox as it starts, asked what
/// has the focus, may not say what it is), and after the last letter typed nothing else would have it read again.
pub const LOOK_AGAIN_MS: [Millis; 4] = [300, 700, 2_000, 4_000];
/// `provide` is told that the person has typed at most this often.
pub const PROVIDE_EVERY_MS: u64 = 60_000;
/// `warm` is sent at most this often.
pub const WARM_EVERY_MS: Millis = 10_000;

/// The screen reader is asked for at least this often while anything could show.
pub const SCREEN_READER_EVERY_MS: Millis = 2_000;
/// A suggestion that has stood unchanged this long is said aloud (once) when a screen reader runs and the person allows it.
pub const SPEAK_AFTER_MS: Millis = 700;

/// What is said aloud, for the shell's [`Speech`] to put in the person's language. `key` is the key that takes the word (the setting
/// `accept`); a fix that is only tapped (no key takes it) has none.
#[derive(Clone, PartialEq, Eq)]
pub enum Spoken {
    /// The whole word, "questions" (not only the rest of it that is grey).
    Word { word: String, key: Accept },
    /// A word typed wrong, and the right one.
    Fix { word: String, typed: String, key: Option<Accept> },
    /// A whole sentence, corrected (`improve` false) or reworded on request (`improve` true), as it will read once `key` takes it.
    Sentence { text: String, improve: bool, key: Accept },
}

/// What a word typed in a box is, in a log: how much, never which words.
impl std::fmt::Debug for Spoken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Spoken::Word { word, key } => write!(f, "Spoken::Word({} characters, {key:?})", word.chars().count()),
            Spoken::Fix { word, typed, key } => {
                write!(f, "Spoken::Fix({} for {} characters, {key:?})", word.chars().count(), typed.chars().count())
            }
            Spoken::Sentence { text, improve, key } => {
                write!(f, "Spoken::Sentence({} characters, improve {improve}, {key:?})", text.chars().count())
            }
        }
    }
}

/// The words of an announcement, in the person's language (the shell gives it in [`Config`]).
pub type Speech = Box<dyn Fn(Spoken) -> String + Send>;

/// English: "questions, Tab" and "definitely, for definately, Tab" (docs/accessibility.md).
pub fn plain_speech() -> Speech {
    Box::new(|s| {
        let label = |k: Accept| match k {
            Accept::Tab => "Tab",
            Accept::Right => "Right arrow",
            Accept::CtrlSpace => "Control Space",
        };
        match s {
            Spoken::Word { word, key } => format!("{word}, {}", label(key)),
            Spoken::Fix { word, typed, key: Some(k) } => format!("{word}, for {typed}, {}", label(k)),
            Spoken::Fix { word, typed, key: None } => format!("{word}, for {typed}"),
            Spoken::Sentence { text, improve: false, key } => format!("Corrected: {text}, {}", label(key)),
            Spoken::Sentence { text, improve: true, key } => format!("Reworded: {text}, {}", label(key)),
        }
    })
}

/// What the loop knows about a screen reader, as the shell shows it (the tray, Settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScreenReader {
    /// One runs.
    pub running: bool,
    /// One runs and the setting is off: the loop is quiet for that reason.
    pub quiet: bool,
}

/// [`ScreenReader`] shared between the loop's thread and the shell.
#[derive(Debug, Default)]
pub struct ScreenReaderSign {
    running: AtomicBool,
    quiet: AtomicBool,
}

impl ScreenReaderSign {
    pub fn get(&self) -> ScreenReader {
        ScreenReader { running: self.running.load(Ordering::SeqCst), quiet: self.quiet.load(Ordering::SeqCst) }
    }

    fn set(&self, v: ScreenReader) {
        self.running.store(v.running, Ordering::SeqCst);
        self.quiet.store(v.quiet, Ordering::SeqCst);
    }
}

/// When the text of a box last changed under the person's hands, on the loop's clock: shared between the loop's thread and the shell, which
/// waits for a quiet moment with it (the app installs a new version only when nobody has typed for a while). It is a time and nothing more;
/// the loop notices a change by comparing a hash of the box's text with the one before, and keeps no text for it.
#[derive(Debug, Default)]
pub struct ChangeSign {
    /// The time of the last change + 1 (0: none since the loop began).
    at: AtomicU64,
}

impl ChangeSign {
    pub fn get(&self) -> Option<Millis> {
        self.at.load(Ordering::SeqCst).checked_sub(1)
    }

    fn set(&self, now: Millis) {
        self.at.store(now.saturating_add(1), Ordering::SeqCst);
    }
}

/// What the app (the tray, the settings window) tells the loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// `desktop.json` was changed: read it again at once (other programs' changes are found by its modification time).
    SettingsChanged,
    /// Show the system's prompt for the permission to read boxes.
    AskPermission,
    /// "Improve the last sentence" from the tray: the sentence before the caret of the box that has the focus, as soon as the box is read.
    Improve,
    /// End: hide, release the hotkeys, send what waits, write the bag.
    Quit,
}

/// Everything the loop is told.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    System(Event),
    Link(LinkEvent),
    Control(Control),
}

/// What the loop is made of.
pub struct Config {
    pub system: Box<dyn System>,
    pub link: Box<dyn Link>,
    pub clock: Arc<dyn Clock>,
    /// `<data>/desktop.json`.
    pub settings: SettingsFile,
    pub bag: SharedBag,
    /// The words of what is said to a screen reader, in the person's language ([`plain_speech`] is English).
    pub speech: Speech,
}

/// The key that does Tab's work, and how the keys pressed map to the rules' keys.
pub fn suggester_key(accept: Accept, k: Key) -> Option<TKey> {
    match (accept, k) {
        (_, Key::Escape) => Some(TKey::Escape),
        (Accept::Tab, Key::Tab) => Some(TKey::Tab),
        (Accept::Tab | Accept::CtrlSpace, Key::Right) => Some(TKey::Right),
        (Accept::Right, Key::Right) => Some(TKey::Tab),
        (Accept::CtrlSpace, Key::CtrlSpace) => Some(TKey::Tab),
        _ => None,
    }
}

/// The hotkeys to hold while a corrected sentence shows: the key of `accept` (it takes every change) and Esc.
pub fn sentence_keys(accept: Accept) -> Vec<Key> {
    let mut v = vec![
        match accept {
            Accept::Tab => Key::Tab,
            Accept::Right => Key::Right,
            Accept::CtrlSpace => Key::CtrlSpace,
        },
        Key::Escape,
    ];
    v.sort();
    v
}

/// The hotkeys to hold for what shows now: exactly those `s.takes` says would be taken, as the keys of `accept`.
pub fn keys_to_arm(s: &Suggester, accept: Accept) -> Vec<Key> {
    let mut v = Vec::new();
    match accept {
        Accept::Tab => {
            if s.takes(TKey::Tab) {
                v.push(Key::Tab);
            }
            if s.takes(TKey::Right) {
                v.push(Key::Right);
            }
        }
        Accept::CtrlSpace => {
            if s.takes(TKey::Tab) {
                v.push(Key::CtrlSpace);
            }
            if s.takes(TKey::Right) {
                v.push(Key::Right);
            }
        }
        // → does Tab's work: only where it would not move the caret (a word at the end of the text, or a chip that Tab is for).
        Accept::Right => {
            if s.takes(TKey::Tab) && (s.takes(TKey::Right) || s.view().fix.as_ref().is_some_and(|f| f.tab)) {
                v.push(Key::Right);
            }
        }
    }
    if s.takes(TKey::Escape) {
        v.push(Key::Escape);
    }
    v.sort();
    v.dedup();
    v
}

fn field_of(b: &BoxState) -> Field {
    Field {
        before: b.before.clone(),
        after: b.after.clone(),
        selected: !b.picked.is_empty(),
        picked: (!b.picked.is_empty()).then(|| b.picked.clone()),
        composing: b.composing,
        id: Some(b.id.to_string()),
    }
}

/// How a read went.
enum Read {
    Box(Box<BoxState>),
    /// There is no box to read.
    Nothing,
    /// The program did not answer in time.
    Hung,
    /// The program did not answer in time, as the system says ([`System::unanswered`]): sooner than the loop's own limit.
    Unanswered,
}

/// The loop.
pub struct Looper {
    sys: Box<dyn System>,
    link: Box<dyn Link>,
    clock: Arc<dyn Clock>,
    settings: SettingsFile,
    bag: SharedBag,
    speech: Speech,
    policy: Policy,
    sug: Suggester,
    /// Whole sentences: a finished sentence corrected, the last one improved on request.
    fixer: Corrector,
    /// An Improve was asked for and waits for the box to be read (until this time).
    improve_due: Option<Millis>,
    /// The shortcut of Improve as the system holds it now.
    chord: Option<Chord>,
    /// The system's key serial when the correction out was asked for.
    fix_serial: u64,
    follower: Follower,
    /// The setting `text_around` as it was last looked at (turning it off clears what waits).
    around_on: bool,

    // The world.
    permission: bool,
    host_up: bool,
    engine: Option<State>,
    asleep: bool,
    quit: bool,
    paused: bool,
    /// A screen reader runs (as the system said last), when it was asked, and what the shell is told.
    screen_reader: bool,
    screen_reader_due: Millis,
    sign: Arc<ScreenReaderSign>,
    /// When a box's text last changed, and the box and the hash of the text it had when it was read last (nothing else of it is kept).
    changed: Arc<ChangeSign>,
    last_text: Option<(u64, u64)>,
    /// What stands now and since when, and what was said already (while it stands).
    talk: Option<(Spoken, Millis)>,
    spoken: Option<Spoken>,

    // The box.
    /// The last box read that suggestions show in (None: left alone, or none).
    box_now: Option<BoxState>,
    /// The id of the last box read, left alone or not.
    focus_box: Option<u64>,
    /// A box that another client asked about: left alone until the focus moves.
    elsewhere: Option<u64>,
    dirty: bool,
    last_read: Option<Millis>,
    hung_until: Millis,
    hung_for: Millis,
    /// A read hung lately: what shows is hidden before the next read.
    suspect: bool,
    /// When the program first did not answer, of the reads since the last one it did.
    unanswered_since: Option<Millis>,
    /// The next look for a box that gave nothing, and which of [`LOOK_AGAIN_MS`] it is.
    look_again: Option<(Millis, usize)>,

    // What is going on.
    shown: Shown,
    /// What the system was last told by `System::wanted`.
    wanted: Option<bool>,
    /// The program with the focus is one that is left out (the person's list, the built-in list, a claimed program).
    program_left_out: bool,
    armed: Vec<Key>,
    /// The characters the system was told would take the added space back ([`System::take_back`]).
    back: String,
    wake: Option<Millis>,
    caret_due: Option<Millis>,
    /// The requests out, with the box each was for.
    asks: HashMap<u64, u64>,
    /// The system's [`System::key_serial`] as it was when the box a request was made for was read.
    ask_serial: HashMap<u64, u64>,
    read_serial: u64,
    /// The key that was taken for the suggestion last (it goes to the program if what it took cannot be put in).
    taken: Option<Key>,
    own: Own,

    // Counts.
    counts: Counts,
    judged: Judged,
    flush_due: Option<Millis>,
    last_provide: Option<u64>,
    provided: Option<bool>,
    last_warm: Option<Millis>,
    settings_due: Millis,
    began: bool,
}

impl Looper {
    pub fn new(c: Config) -> Looper {
        let mut policy = Policy::new();
        policy.set_lists(c.settings.get());
        let around_on = c.settings.get().text_around;
        let mut sug = Suggester::new(Place::Other, "desktop");
        sug.set_gate(Gate {
            enabled: false,
            state: None,
            places: Where::ALL,
            browser: true,
            mid_text: false,
            fix_typos: false,
            space_after: false,
        });
        Looper {
            sys: c.system,
            link: c.link,
            clock: c.clock,
            settings: c.settings,
            bag: c.bag,
            speech: c.speech,
            policy,
            sug,
            fixer: Corrector::new(),
            improve_due: None,
            chord: None,
            fix_serial: 0,
            follower: Follower::new(),
            around_on,
            permission: true,
            host_up: false,
            engine: None,
            asleep: false,
            quit: false,
            paused: false,
            screen_reader: false,
            screen_reader_due: 0,
            sign: Arc::new(ScreenReaderSign::default()),
            changed: Arc::new(ChangeSign::default()),
            last_text: None,
            talk: None,
            spoken: None,
            box_now: None,
            focus_box: None,
            elsewhere: None,
            dirty: false,
            last_read: None,
            hung_until: 0,
            hung_for: HUNG_FIRST_MS,
            suspect: false,
            unanswered_since: None,
            look_again: None,
            shown: Shown::default(),
            wanted: None,
            program_left_out: false,
            armed: Vec::new(),
            back: String::new(),
            wake: None,
            caret_due: None,
            asks: HashMap::new(),
            ask_serial: HashMap::new(),
            read_serial: 0,
            taken: None,
            own: Own::Nothing,
            counts: Counts::default(),
            judged: Judged::default(),
            flush_due: None,
            last_provide: None,
            provided: None,
            last_warm: None,
            settings_due: 0,
            began: false,
        }
    }

    /// Starts the system and the link: events go to `events` and `sink`. Nothing is read until one comes.
    pub fn begin(&mut self, events: Sender<Event>, sink: LinkSink) -> Result<(), String> {
        self.sys.start(events)?;
        self.sys.text_around(self.around_on);
        self.link.start(sink);
        self.permission = self.sys.permission();
        self.began = true;
        let now = self.clock.mono();
        self.settings_due = now + SETTINGS_EVERY_MS;
        self.paused = self.settings.get().paused(self.clock.wall());
        self.screen_reader = self.sys.screen_reader();
        self.screen_reader_due = now + SCREEN_READER_EVERY_MS;
        self.publish_sign();
        let learn = self.settings.get().learn;
        self.link.provide(learn, 0);
        self.provided = Some(learn);
        self.regate(now);
        self.dirty = self.possible();
        Ok(())
    }

    // ---- the state

    fn s(&self) -> &Settings {
        self.settings.get()
    }

    /// Whether anything could show now (apart from a screen reader).
    fn could_show(&self) -> bool {
        self.began && !self.quit && !self.asleep && self.permission && self.s().enabled && !self.paused
    }

    /// A screen reader runs and the person did not ask for suggestions then: the loop is as paused.
    fn quiet(&self) -> bool {
        self.screen_reader && !self.s().with_screen_reader
    }

    /// Whether the loop reads boxes at all now.
    fn possible(&self) -> bool {
        self.could_show() && !self.quiet()
    }

    /// What the shell is told about a screen reader.
    pub fn screen_reader(&self) -> ScreenReader {
        ScreenReader { running: self.screen_reader, quiet: self.quiet() }
    }

    /// The sign the shell reads from another thread.
    pub fn sign(&self) -> Arc<ScreenReaderSign> {
        self.sign.clone()
    }

    /// The sign of the last change of a box's text, which the shell reads from another thread.
    pub fn changed_sign(&self) -> Arc<ChangeSign> {
        self.changed.clone()
    }

    /// Notes that a box was read: when it is the box read before and its text is not the one it had, the person (or a program) changed it.
    fn note_text(&mut self, b: &BoxState) {
        let mut h = DefaultHasher::new();
        b.before.hash(&mut h);
        b.picked.hash(&mut h);
        b.after.hash(&mut h);
        let now = (b.id, h.finish());
        if let Some((id, hash)) = self.last_text
            && id == now.0
            && hash != now.1
        {
            self.changed.set(self.clock.mono());
        }
        self.last_text = Some(now);
    }

    fn publish_sign(&self) {
        self.sign.set(self.screen_reader());
    }

    /// Asks the system whether a screen reader runs; what follows from a change is done at once.
    fn ask_screen_reader(&mut self) {
        let now = self.clock.mono();
        self.screen_reader_due = now + SCREEN_READER_EVERY_MS;
        let running = self.sys.screen_reader();
        if running == self.screen_reader {
            return;
        }
        self.screen_reader = running;
        self.screen_reader_changed(now);
    }

    /// What follows from a screen reader that came or went, or from the setting that decides what it means.
    fn screen_reader_changed(&mut self, now: Millis) {
        self.publish_sign();
        if !self.could_show() {
            return;
        }
        if self.quiet() {
            self.stand_down();
        } else {
            self.regate(now);
            self.dirty = true;
        }
    }

    fn gate(&self) -> Gate {
        let s = self.s();
        Gate {
            enabled: s.enabled && !self.paused && self.permission && !self.quiet(),
            state: if self.host_up { self.engine } else { None },
            places: Where::ALL,
            browser: true,
            mid_text: s.mid_text,
            fix_typos: s.fix_typos,
            // (A space that cannot be taken back is not added: where nothing can be deleted safely, there is none.)
            space_after: s.space_after && !self.sys.partial() && self.sys.fixes(),
        }
    }

    /// The text shown around the box with the focus, as a request gives it to the models: its last [`CONTEXT_WORDS`] words. None when
    /// the setting `text_around` is off, or the system has none.
    fn around_to_ask(&self) -> Option<String> {
        if !self.s().text_around {
            return None;
        }
        sentences::around_to_ask(self.box_now.as_ref()?.around.as_deref()?, CONTEXT_WORDS)
    }

    fn ask_options(&self) -> AskOptions {
        let s = self.s();
        let partial = self.sys.partial();
        // In a box whose text is put together from keys nothing can be deleted safely: no fixing of words typed wrong.
        AskOptions { precision: s.precision, next_word: s.next_word, fix_typos: s.fix_typos && !partial && self.sys.fixes(), partial }
    }

    /// The suggester, for tests and for whoever draws.
    pub fn suggester(&self) -> &Suggester {
        &self.sug
    }

    /// What shows now.
    pub fn shown(&self) -> &Shown {
        &self.shown
    }

    /// The hotkeys held now.
    pub fn armed(&self) -> &[Key] {
        &self.armed
    }

    pub fn settings(&self) -> &Settings {
        self.settings.get()
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    pub fn is_quit(&self) -> bool {
        self.quit
    }

    // ---- what is told

    /// Something happened.
    pub fn handle(&mut self, input: Input) {
        if self.quit {
            return;
        }
        match input {
            Input::System(e) => self.on_system(e),
            Input::Link(e) => self.on_link(e),
            Input::Control(c) => self.on_control(c),
        }
        self.reconcile();
    }

    fn on_system(&mut self, e: Event) {
        match e {
            Event::Focus | Event::Changed | Event::Moved => {
                self.asleep = false;
                if e == Event::Focus && self.could_show() {
                    self.ask_screen_reader();
                }
                // The wait after reads that a program did not answer is not for the box the focus moves to now.
                if e == Event::Focus && self.unanswered_since.take().is_some() {
                    self.hung_until = 0;
                    self.hung_for = HUNG_FIRST_MS;
                }
                self.dirty = true;
            }
            Event::Blur => {
                self.blur();
            }
            Event::Key(k) => self.on_key(k),
            Event::Improve => self.want_improve(),
            Event::Permission(p) => {
                self.permission = p;
                if p {
                    self.dirty = true;
                } else {
                    self.stand_down();
                }
            }
            Event::Sleep => {
                self.asleep = true;
                self.stand_down();
            }
            Event::Quit => self.shutdown(),
        }
    }

    fn on_control(&mut self, c: Control) {
        match c {
            Control::SettingsChanged => {
                self.settings.poll();
                self.settings_applied();
            }
            Control::AskPermission => self.sys.ask_permission(),
            Control::Improve => self.want_improve(),
            Control::Quit => self.shutdown(),
        }
    }

    fn on_link(&mut self, e: LinkEvent) {
        let now = self.clock.mono();
        match e {
            LinkEvent::Host(up) => {
                self.host_up = up;
                if up {
                    self.link.provide(self.s().learn, 0);
                    self.provided = Some(self.s().learn);
                    self.regate(now);
                    self.dirty = true;
                    // A host that was started again has nothing loaded: a box that has the focus loads it.
                    if self.box_now.is_some() {
                        self.last_warm = None;
                        self.warm(now);
                    }
                } else {
                    // Asks that were out will never be answered.
                    self.asks.clear();
                    self.ask_serial.clear();
                    self.hide_all();
                    self.regate(now);
                }
            }
            LinkEvent::State(s) => {
                self.engine = Some(s);
                self.regate(now);
            }
            LinkEvent::Claims(apps) => {
                self.policy.set_claims(apps);
                self.recheck();
            }
            LinkEvent::Texts(ev) => {
                let reply = provider::answer(&self.bag, &ev, self.s().text_around);
                self.link.texts_reply(reply);
            }
            LinkEvent::Answer { id, reply } => self.on_answer(id, reply),
            LinkEvent::Corrected { id, reply } => self.on_corrected(id, reply),
        }
    }

    /// The answer to a correction: shown when the box is still as it was when asked.
    fn on_corrected(&mut self, id: u64, reply: CorrectReply) {
        if !self.fixer.asking() {
            return;
        }
        // A key that changes the text was passed on after the box was read for this request: the answer is for text from before it.
        let stale = self.fix_serial != self.sys.key_serial();
        if stale {
            self.dirty = true;
        }
        self.refresh_if_dirty();
        let b = self.box_now.take();
        let changed = !stale && self.fixer.answered(id, reply, b.as_ref());
        self.box_now = b;
        if changed {
            // (The sentence waits for the words typed wrong in it: they are joined as it is drawn.)
            self.refresh_shown();
        }
    }

    /// Whole sentences are on and the engine can be asked.
    fn fixing(&self) -> bool {
        self.s().fix_sentences && self.host_up && self.engine == Some(State::Ready)
    }

    /// A sentence can be replaced in the box the system reads now (not a text put together from keys, not a program where deleting fails).
    fn can_fix(&self) -> bool {
        self.sys.fixes() && !self.sys.partial()
    }

    /// Improve was asked for (the shortcut or the tray): it is done at the next read of the box.
    fn want_improve(&mut self) {
        if self.fixing() && self.possible() {
            self.improve_due = Some(self.clock.mono() + IMPROVE_WAIT_MS);
            self.dirty = true;
        }
    }

    /// What the corrector said to do.
    fn run_acts(&mut self, box_id: u64, acts: Vec<Act>) {
        for a in acts {
            match a {
                Act::Ask { id, ask } => {
                    self.fix_serial = self.read_serial;
                    self.link.correct(id, box_id, &ask);
                }
                Act::Cancel { id } => self.link.cancel(id),
            }
        }
    }

    /// The box was read: a finished sentence is asked about, an Improve that waited is asked for, what shows or is out for a box that changed goes.
    fn fix_observe(&mut self) {
        let Some(b) = self.box_now.take() else { return };
        let (on, can) = (self.fixing(), self.can_fix());
        // A sentence with two or more words typed wrong is one set, with the preview off as well: as long as words typed wrong are looked for.
        self.fixer.set_typo_sets(self.s().fix_typos && self.possible());
        let mut acts = self.fixer.observe(&b, on, can);
        if on
            && can
            && let Some(due) = self.improve_due
        {
            if self.clock.mono() <= due {
                acts.extend(self.fixer.improve(&b, on, can));
            }
            self.improve_due = None;
        }
        self.run_acts(b.id, acts);
        self.box_now = Some(b);
    }

    /// Forgets what the corrector shows and has out (the focus left, the setting went off, the host went).
    fn fix_reset(&mut self) {
        let id = self.box_now.as_ref().map_or(0, |b| b.id);
        let acts = self.fixer.reset();
        self.run_acts(id, acts);
    }

    fn on_answer(&mut self, id: u64, reply: Reply) {
        let Some(box_id) = self.asks.remove(&id) else { return };
        // A key that changes the text was passed on after the box was read for this request: the answer is for text from before it.
        let stale = self.ask_serial.remove(&id).is_some_and(|s| s != self.sys.key_serial());
        if stale {
            self.dirty = true;
        }
        let now = self.clock.mono();
        if let Reply::None(NoAnswer::Elsewhere) = reply {
            self.elsewhere = Some(box_id);
        }
        self.refresh_if_dirty();
        if self.box_now.is_none() {
            return;
        }
        if self.elsewhere == self.focus_box && self.elsewhere.is_some() {
            self.hide_all();
            return;
        }
        let answer = match reply {
            Reply::Answer(a) if !stale => Some(*a),
            _ => None,
        };
        let field = self.box_now.as_ref().map(field_of);
        let effects = self.sug.answered(now, id, answer, field);
        self.apply(effects);
    }

    // ---- the reads

    fn can_read(&self, now: Millis) -> bool {
        self.possible() && now >= self.hung_until
    }

    /// A read, timed against the system's limit.
    fn read(&mut self) -> Read {
        if self.suspect {
            self.hide_all();
        }
        let limit = self.sys.read_limit().as_millis() as Millis;
        // Before the read, so that a key that comes during it counts as after it.
        self.read_serial = self.sys.key_serial();
        let t0 = self.clock.mono();
        let r = self.sys.read();
        let took = self.clock.mono().saturating_sub(t0);
        self.last_read = Some(self.clock.mono());
        if took > limit {
            self.hung();
            return Read::Hung;
        }
        if r.is_none() && self.sys.unanswered() {
            return Read::Unanswered;
        }
        self.unanswered_since = None;
        if self.suspect {
            self.suspect = false;
            self.hung_for = HUNG_FIRST_MS;
        }
        match r {
            Some(b) => Read::Box(Box::new(b)),
            None => Read::Nothing,
        }
    }

    fn hung(&mut self) {
        let now = self.clock.mono();
        self.hide_all();
        self.suspect = true;
        self.hung_until = now + self.hung_for;
        self.hung_for = (self.hung_for * 2).min(HUNG_MAX_MS);
        self.dirty = true;
        self.end_stretch();
    }

    /// The program did not answer a read in time (it is busy for a moment: Firefox as it starts). When the read only looked at the caret's
    /// place again (`look`: no change was heard of since the read before), what shows is most likely right still: it stays, and the look is made
    /// again soon, for [`UNANSWERED_MS`] at most. Else, or after that, the program is taken as hung: everything is hidden and the box is read
    /// again after a while, so that the suggestion comes back by itself once the program answers.
    fn no_answer(&mut self, look: bool) {
        let now = self.clock.mono();
        let since = *self.unanswered_since.get_or_insert(now);
        if look && !self.suspect && self.box_now.is_some() && now.saturating_sub(since) < UNANSWERED_MS {
            self.caret_due = Some(now + CARET_EVERY_MS);
        } else {
            self.hung();
        }
    }

    /// A read of the box and what follows from it.
    fn do_read(&mut self) {
        let look = !self.dirty;
        self.dirty = false;
        if !self.possible() {
            self.stand_down();
            return;
        }
        match self.read() {
            Read::Hung => {}
            Read::Unanswered => self.no_answer(look),
            Read::Nothing => self.lost_box(),
            Read::Box(b) => {
                self.look_again = None;
                if let Some(field) = self.prepare(*b) {
                    let now = self.clock.mono();
                    self.fix_observe();
                    let effects = self.sug.sync(now, Some(field));
                    self.apply(effects);
                }
            }
        }
    }

    /// Reads the box if something changed since the last read and a read is allowed now.
    fn refresh_if_dirty(&mut self) {
        let now = self.clock.mono();
        if self.dirty && self.can_read(now) && self.last_read.is_none_or(|t| now >= t + READ_EVERY_MS) {
            self.do_read();
        }
    }

    /// No box has the focus.
    fn no_box(&mut self) {
        self.focus_box = None;
        self.elsewhere = None;
        self.end_stretch();
        self.hide_all();
    }

    /// A read found no box: [`Looper::no_box`], and, when there was one until now, it is looked for again ([`LOOK_AGAIN_MS`]).
    fn lost_box(&mut self) {
        let now = self.clock.mono();
        let had = self.focus_box.is_some();
        self.no_box();
        self.look_again = match self.look_again {
            _ if had => Some((now + LOOK_AGAIN_MS[0], 0)),
            Some((due, i)) if now >= due => LOOK_AGAIN_MS.get(i + 1).map(|ms| (now + ms, i + 1)),
            other => other,
        };
    }

    /// What follows from a box that was read: what is learned, whether it is left alone. The box's field when suggestions show in it.
    fn prepare(&mut self, b: BoxState) -> Option<Field> {
        let now = self.clock.mono();
        self.note_text(&b);
        let moved = self.focus_box != Some(b.id);
        if moved {
            self.elsewhere = None;
        }
        self.focus_box = Some(b.id);
        if moved {
            self.policy.set_screens(self.sys.screens());
        }
        let d = self.policy.decide(&b);
        self.program_left_out = matches!(d.left_alone, Some(Why::LeftOut | Why::Listed(_) | Why::Claimed));
        self.learn_from(&b, d.keep, now);
        if d.left_alone.is_some() || self.elsewhere == Some(b.id) {
            self.box_now = None;
            self.hide_all();
            return None;
        }
        if moved {
            self.warm(now);
        }
        let f = field_of(&b);
        self.box_now = Some(b);
        Some(f)
    }

    fn warm(&mut self, now: Millis) {
        // Setting up too: a host that says so with nothing under way (a new model pinned since it was last used) starts at a warm.
        let ok = self.host_up && matches!(self.engine, None | Some(State::Starting) | Some(State::Ready) | Some(State::SettingUp));
        if ok && self.last_warm.is_none_or(|t| now >= t + WARM_EVERY_MS) {
            self.last_warm = Some(now);
            self.link.warm();
        }
    }

    // ---- learning

    fn learn_from(&mut self, b: &BoxState, keep: bool, now: Millis) {
        if !self.s().learn || !keep {
            self.own = Own::Nothing;
            self.end_stretch();
            return;
        }
        let own = std::mem::replace(&mut self.own, Own::Nothing);
        // A text put together from keys begins in the middle of a sentence, in general: only what follows its first sentence mark was typed from
        // a first letter.
        let before = if self.sys.partial() {
            match b.before.find(['.', '!', '?']) {
                Some(i) => &b.before[i + 1..],
                None => "",
            }
        } else {
            b.before.as_str()
        };
        let around = b.around.as_deref().filter(|_| self.s().text_around);
        let done = self.follower.observe(now, b.id, before, &b.after, around, &own);
        self.bag_add(done);
    }

    fn bag_add(&mut self, done: Vec<Finished>) {
        if done.is_empty() || !self.s().learn {
            return;
        }
        if let Ok(mut bag) = self.bag.lock() {
            for f in done {
                let _ = bag.add(&f);
            }
        }
    }

    fn end_stretch(&mut self) {
        let done = self.follower.end();
        self.bag_add(done.into_iter().collect());
    }

    // ---- showing and holding keys

    /// Hides everything and releases the hotkeys, at once; the suggester forgets what it was doing.
    fn hide_all(&mut self) {
        let now = self.clock.mono();
        let effects = self.sug.reset(now);
        self.fix_reset();
        self.box_now = None;
        self.apply(effects);
        self.wake = None;
        self.caret_due = None;
        self.draw(Shown::default());
        self.release();
    }

    /// Hides everything, and ends what was followed (the person cannot be read from now).
    fn stand_down(&mut self) {
        self.end_stretch();
        self.hide_all();
        self.focus_box = None;
        self.dirty = false;
        self.look_again = None;
    }

    fn blur(&mut self) {
        self.dirty = false;
        self.look_again = None;
        self.no_box();
    }

    fn draw(&mut self, s: Shown) {
        if s != self.shown {
            if self.sys.show_for(&s, self.read_serial) {
                self.shown = s;
            } else {
                // A key passed on after the box was read: what was worked out is for text from before it. Nothing was drawn; look again.
                self.shown = Shown::default();
                self.dirty = true;
            }
        }
        self.watch_speech();
    }

    // ---- saying what shows

    /// What a screen reader is to hear for what shows now: only while one runs and the person allows suggestions then.
    fn spoken_now(&self) -> Option<Spoken> {
        if !self.screen_reader || !self.s().with_screen_reader || self.shown.is_empty() {
            return None;
        }
        let accept = self.s().accept;
        if let Some(c) = &self.shown.sentence {
            return Some(Spoken::Sentence { text: c.text.clone(), improve: c.improve, key: accept });
        }
        if let Some(c) = &self.shown.chip {
            return Some(Spoken::Fix { word: c.word.clone(), typed: c.typed.clone(), key: c.tab.then_some(accept) });
        }
        let g = self.shown.grey.as_ref()?;
        let before = self.box_now.as_ref().map_or("", |b| b.before.as_str());
        let from = before
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_alphanumeric() || *c == '\'' || *c == '\u{2019}')
            .last()
            .map_or(before.len(), |(i, _)| i);
        let word = format!("{}{}", &before[from..], g.word.trim());
        (!word.trim().is_empty()).then_some(Spoken::Word { word, key: accept })
    }

    /// Follows what stands: a new one starts the clock, one that was said stays said while it stands, and nothing resets both.
    fn watch_speech(&mut self) {
        let Some(s) = self.spoken_now() else {
            self.talk = None;
            self.spoken = None;
            return;
        };
        if self.spoken.as_ref() == Some(&s) {
            self.talk = None;
        } else if self.talk.as_ref().is_none_or(|(t, _)| *t != s) {
            self.talk = Some((s, self.clock.mono()));
        }
    }

    /// Says what has stood long enough.
    fn speak_if_due(&mut self, now: Millis) {
        if self.talk.as_ref().is_some_and(|(_, since)| now >= since + SPEAK_AFTER_MS)
            && let Some((s, _)) = self.talk.take()
        {
            let text = (self.speech)(s.clone());
            self.spoken = Some(s);
            if !text.is_empty() {
                self.sys.announce(&text);
            }
        }
    }

    fn release(&mut self) {
        if !self.armed.is_empty() {
            self.armed.clear();
            self.sys.arm(&[]);
        }
    }

    /// What shows, from the suggester's view and the last read.
    fn refresh_shown(&mut self) {
        let Some(b) = self.box_now.clone() else {
            self.draw(Shown::default());
            self.caret_due = None;
            return;
        };
        // The words typed wrong that stand in the box join the sentence that waits (what it changes, and they: one set).
        let typos = self.sug.typo_fixes();
        self.fixer.sync_typos(&typos);
        let v = self.sug.view();
        let chips = chips_of(v);
        let grey = if v.mid { chips.mid.clone() } else { v.grey.clone() };
        let s = &self.settings.get();
        // A corrected sentence takes the place of everything else (the next word waits; the words typed wrong in other sentences keep their line).
        let sentence = self.fixer.view();
        let mut shown = Shown {
            box_id: b.id,
            grey: if sentence.is_some() { None } else { grey.map(|g| GreyText { word: g.word, next: g.next, mid: v.mid }) },
            marks: {
                let mut marks: Vec<Span> = v.marks.iter().map(|m| Span { start: m.start, end: m.end }).collect();
                if let Some(sh) = sentence {
                    marks.retain(|m| !sh.marks.iter().any(|x| m.start < x.end && x.start < m.end));
                    marks.extend(sh.marks.iter().cloned());
                    marks.sort_by_key(|m| m.start);
                }
                marks
            },
            chip: if sentence.is_some() {
                None
            } else {
                chips.fix.map(|f| Chip { span: Span { start: f.start, end: f.end }, typed: f.typed, word: f.word, tab: f.tab })
            },
            sentence: sentence.map(|sh| sh.chip.clone()),
            caret: b.caret,
            bounds: b.bounds,
            font: b.font.clone(),
            rtl: b.rtl,
            size: s.size,
            opacity: s.opacity,
        };
        // The caret is read again while there is anything to show, also when it cannot be drawn just now.
        self.caret_due = (!shown.is_empty()).then(|| self.last_read.unwrap_or_else(|| self.clock.mono()) + CARET_EVERY_MS);
        // When the caret's place cannot be read there is nowhere to draw: nothing shows, unless the system can anchor a chip at the box.
        if b.caret.is_none() && !(b.bounds.is_some() && self.sys.draws_without_caret()) {
            shown = Shown::default();
        }
        self.draw(shown);
    }

    /// The hotkeys held are the ones the suggester would take, and none when nothing shows or the loop is not reading.
    fn reconcile(&mut self) {
        let wanted = self.possible() && !self.program_left_out;
        if self.wanted != Some(wanted) {
            self.wanted = Some(wanted);
            self.sys.wanted(wanted);
        }
        // Only what is drawn has keys: a suggestion that cannot be drawn (the caret cannot be read) has nothing for them to do.
        let on = self.box_now.is_some() && self.possible() && !self.shown.is_empty();
        let want = match on {
            true if self.fixer.view().is_some() => sentence_keys(self.s().accept),
            true => keys_to_arm(&self.sug, self.s().accept),
            false => Vec::new(),
        };
        if want != self.armed {
            self.armed.clone_from(&want);
            self.sys.arm(&want);
        }
        // The shortcut of Improve: held only while a box that suggestions show in has the focus and whole sentences can be asked for.
        let chord = (self.fixing() && self.can_fix() && self.possible() && self.box_now.is_some() && !self.program_left_out)
            .then(|| Chord::from_setting(&self.s().improve_shortcut, Os::this()));
        if chord != self.chord {
            self.chord.clone_from(&chord);
            self.sys.improve_chord(chord.as_ref());
        }
        // The space added after a word Tab took: the system may take it back itself as it commits the key.
        let back = match &self.box_now {
            Some(_) if self.possible() => self.sug.take_back_chars(),
            _ => String::new(),
        };
        if back != self.back {
            self.back.clone_from(&back);
            let (before, after) = self.box_now.as_ref().map(|b| (b.before.as_str(), b.after.as_str())).unwrap_or(("", ""));
            self.sys.take_back(&back, before, after);
        }
    }

    // ---- the effects

    fn apply(&mut self, effects: Effects) {
        let mut q: VecDeque<Effect> = effects.into();
        while let Some(e) = q.pop_front() {
            let now = self.clock.mono();
            match e {
                Effect::Show(_) => {}
                Effect::Ask { request_id, mut request } => {
                    let tab = self.box_now.as_ref().map_or(0, |b| b.id);
                    // What the person is answering goes to the models as the text a typed text answers, wherever the box is.
                    if request.reply.is_none() {
                        request.reply = self.around_to_ask();
                    }
                    self.asks.insert(request_id, tab);
                    self.ask_serial.insert(request_id, self.read_serial);
                    let o = self.ask_options();
                    self.link.ask(request_id, tab, &request, &o);
                }
                Effect::Cancel { request_id } => {
                    self.ask_serial.remove(&request_id);
                    if self.asks.remove(&request_id).is_some() {
                        self.link.cancel(request_id);
                    }
                }
                Effect::Insert(text) => {
                    if self.sys.insert(&text) {
                        self.own = Own::Inserted(text);
                        let field = self.read_after_change();
                        q.extend(self.sug.applied(now, field));
                    } else {
                        // The system is not certain of the text this was worked out for: nothing goes in, and the key that took it goes to the program.
                        if let Some(k) = self.taken.take() {
                            self.sys.pass(k);
                        }
                        let field = self.read_after_change();
                        q.extend(self.sug.apply_failed(now, field));
                    }
                }
                Effect::Replace { start, end, word } => {
                    let ok = match self.box_now.clone() {
                        Some(b) => self.sys.replace(&b, start, end, &word),
                        None => false,
                    };
                    if ok {
                        self.own = Own::Replaced { start, end, word };
                    }
                    let field = self.read_after_change();
                    q.extend(if ok { self.sug.applied(now, field) } else { self.sug.apply_failed(now, field) });
                }
                Effect::Count(c) => {
                    if c.typed_chars > 0 {
                        self.typed();
                    }
                    self.counts = add_counts(&self.counts, &c);
                    self.flush_due.get_or_insert(now + COUNTS_EVERY_MS);
                }
                Effect::Judge { plan, conf, right } => {
                    add_verdict(&mut self.judged, plan, conf, right);
                    self.flush_due.get_or_insert(now + COUNTS_EVERY_MS);
                }
                Effect::KeepWord(w) => self.link.keep(&w),
                Effect::WakeAt(t) => self.wake = Some(t),
            }
        }
        self.refresh_shown();
    }

    /// The box after the loop changed it: its field when suggestions still show in it.
    fn read_after_change(&mut self) -> Option<Field> {
        match self.read() {
            Read::Box(b) => self.prepare(*b),
            r @ (Read::Nothing | Read::Hung | Read::Unanswered) => {
                if matches!(r, Read::Unanswered) {
                    self.no_answer(false);
                }
                self.own = Own::Nothing;
                if self.box_now.is_some() {
                    self.box_now = None;
                }
                None
            }
        }
    }

    /// The person typed: the host is told that there are texts to learn from, at most once a minute.
    fn typed(&mut self) {
        let wall = self.clock.wall();
        if self.s().learn && self.last_provide.is_none_or(|t| wall >= t + PROVIDE_EVERY_MS) {
            self.last_provide = Some(wall);
            self.link.provide(true, wall);
        }
    }

    // ---- keys

    fn on_key(&mut self, k: Key) {
        let accept = self.s().accept;
        let Some(tk) = suggester_key(accept, k) else {
            self.sys.pass(k);
            return;
        };
        if !self.possible() || self.box_now.is_none() {
            self.sys.pass(k);
            return;
        }
        // The box as it is this moment (not as it was 8 ms ago).
        let field = match self.read() {
            Read::Box(b) => self.prepare(*b),
            Read::Nothing => {
                self.no_box();
                None
            }
            Read::Hung => None,
            // The key goes to the program (what it took could not be checked), and the box is read again after a while.
            Read::Unanswered => {
                self.no_answer(false);
                None
            }
        };
        let Some(field) = field else {
            self.sys.pass(k);
            return;
        };
        let now = self.clock.mono();
        // The suggestion is judged against the box as it is this moment, before the key is: a text that came since the box was last read (Firefox sends its
        // text just before a key) may have had a letter typed through the grey word, or none of it: Tab then takes the rest, or goes to the program.
        self.fix_observe();
        let effects = self.sug.sync(now, Some(field.clone()));
        self.apply(effects);
        // A corrected sentence that shows has the key: Tab (or what `accept` names) puts every change in, Esc dismisses it.
        if self.fixer.view().is_some() {
            match tk {
                TKey::Tab => self.take_sentence(k),
                TKey::Escape => {
                    // The words typed wrong that were in the set go with it, and are not offered again one by one.
                    if let Some(ats) = self.fixer.dismiss() {
                        let effects = self.sug.drop_typos(&ats);
                        self.apply(effects);
                    }
                    self.refresh_shown();
                }
                // → was not held for it: it moves the caret in the program.
                TKey::Right => self.sys.pass(k),
            }
            self.dirty = false;
            return;
        }
        let (taken, effects) = self.sug.key(now, tk, Some(field));
        if taken {
            self.taken = Some(k);
        } else {
            self.sys.pass(k);
        }
        self.apply(effects);
        self.dirty = false;
    }

    /// Tab on a corrected sentence: the box's words from the first change to the last are replaced, as one change that Undo takes back.
    fn take_sentence(&mut self, k: Key) {
        let Some(a) = self.fixer.take() else {
            self.sys.pass(k);
            return;
        };
        let ok = match self.box_now.clone() {
            Some(b) => self.sys.replace(&b, a.start, a.end, &a.with),
            None => false,
        };
        if ok {
            // A correction is what the person accepted, so learning takes it as a fix of a word does: the words they typed in its place go out of
            // what is followed and the corrected ones come in (what they did not type is never learned). A rewrite is the model's: the stretch ends.
            self.own = Own::Replaced { start: a.start, end: a.end, word: if a.improve { String::new() } else { a.with } };
        } else {
            // Nothing could be put in: the key goes to the program.
            self.sys.pass(k);
        }
        let field = self.read_after_change();
        self.fix_observe();
        if let Some(f) = field {
            let now = self.clock.mono();
            let effects = self.sug.sync(now, Some(f));
            self.apply(effects);
        }
        self.refresh_shown();
    }

    // ---- settings, gates

    fn regate(&mut self, now: Millis) {
        let g = self.gate();
        let field = self.box_now.as_ref().map(field_of);
        let effects = self.sug.gate_changed(now, g, field);
        self.apply(effects);
    }

    /// The same box judged again, without reading it.
    fn recheck(&mut self) {
        if let Some(b) = self.box_now.clone() {
            let d = self.policy.decide(&b);
            // The program is left out (or claimed) now: the system is told at once (`reconcile`), not at the next read of the box.
            self.program_left_out = matches!(d.left_alone, Some(Why::LeftOut | Why::Listed(_) | Why::Claimed));
            if d.left_alone.is_some() {
                self.end_stretch();
                self.hide_all();
            }
        }
        self.dirty = true;
    }

    /// The settings were read again: what changed takes effect now.
    fn settings_applied(&mut self) {
        let now = self.clock.mono();
        let wall = self.clock.wall();
        self.policy.set_lists(self.settings.get());
        let was_paused = self.paused;
        self.paused = self.s().paused(wall);
        let around = self.s().text_around;
        if self.around_on != around {
            self.around_on = around;
            // The system stops (or starts) reading the text around the box at once.
            self.sys.text_around(around);
            if !around {
                // Turned off: what is followed goes on without it, and what waits keeps none.
                self.follower.forget_around();
                if let Ok(mut bag) = self.bag.lock() {
                    bag.forget_waiting_around();
                }
            }
            // What shows was asked for with or without it.
            self.dirty = true;
        }
        // Whole sentences turned off: what shows goes, what is out is cancelled; turned on: the box is read again.
        if !self.s().fix_sentences {
            self.fix_reset();
            self.improve_due = None;
        } else {
            self.dirty = true;
        }
        let learn = self.s().learn;
        if self.provided != Some(learn) {
            self.provided = Some(learn);
            self.link.provide(learn, 0);
            if !learn {
                self.follower.discard();
                if let Ok(mut bag) = self.bag.lock() {
                    bag.forget_waiting();
                }
            }
        }
        // What the shell was told last says whether the loop was quiet before the settings changed.
        let was_quiet = self.sign.get().quiet;
        if self.could_show() {
            self.screen_reader = self.sys.screen_reader();
            self.screen_reader_due = now + SCREEN_READER_EVERY_MS;
        }
        self.publish_sign();
        if !self.possible() {
            self.stand_down();
        } else {
            self.regate(now);
            self.recheck();
            if (was_paused && !self.paused) || was_quiet {
                self.dirty = true;
            }
        }
        self.refresh_shown();
    }

    // ---- the clock

    /// Does what is due now.
    pub fn poll(&mut self) {
        if self.quit || !self.began {
            return;
        }
        let now = self.clock.mono();
        if now >= self.settings_due {
            self.settings_due = now + SETTINGS_EVERY_MS;
            if self.settings.poll() {
                self.settings_applied();
            }
        }
        let paused = self.s().paused(self.clock.wall());
        if paused != self.paused {
            self.paused = paused;
            if paused {
                self.stand_down();
            } else {
                self.regate(now);
                self.dirty = true;
            }
        }
        let now = self.clock.mono();
        if self.could_show() && now >= self.screen_reader_due {
            self.ask_screen_reader();
        }
        let now = self.clock.mono();
        if self.look_again.is_some_and(|(due, _)| now >= due) && self.can_read(now) {
            self.dirty = true;
        }
        if self.dirty && self.can_read(now) && self.last_read.is_none_or(|t| now >= t + READ_EVERY_MS) {
            self.do_read();
        } else if !self.dirty && self.box_now.is_some() && self.caret_due.is_some_and(|t| now >= t) && self.can_read(now) {
            // The caret's place, read again: scrolling, a window that moves.
            self.do_read();
        }
        let now = self.clock.mono();
        if self.wake.is_some_and(|t| now >= t) {
            self.wake = None;
            let field = self.box_now.as_ref().map(field_of);
            if field.is_some() {
                let effects = self.sug.tick(now, field);
                self.apply(effects);
            }
        }
        self.speak_if_due(now);
        if let Some(done) = self.follower.tick(now) {
            self.bag_add(vec![done]);
        }
        if self.flush_due.is_some_and(|t| now >= t) {
            self.flush_counts();
        }
        self.reconcile();
    }

    /// Sends the counts and judged guesses that wait.
    pub fn flush_counts(&mut self) {
        self.flush_due = None;
        let c = std::mem::take(&mut self.counts);
        for part in split_counts_default(&c) {
            if logic::has_counts(&part) {
                self.link.count(part);
            }
        }
        let j = std::mem::take(&mut self.judged);
        if logic::has_judged(&j) {
            self.link.judge(j);
        }
    }

    /// When the loop wants to be called again (on the clock's `mono`), if at all.
    pub fn next_wake(&self) -> Option<Millis> {
        if self.quit || !self.began {
            return None;
        }
        let now = self.clock.mono();
        let mut t: Vec<Millis> = vec![self.settings_due];
        if self.dirty && self.possible() {
            t.push(self.last_read.map_or(now, |l| l + READ_EVERY_MS).max(self.hung_until));
        }
        t.extend(self.wake);
        if self.possible() {
            t.extend(self.look_again.map(|(due, _)| due.max(self.hung_until)));
        }
        if self.could_show() {
            t.push(self.screen_reader_due);
        }
        t.extend(self.talk.as_ref().map(|(_, since)| since + SPEAK_AFTER_MS));
        if self.box_now.is_some() {
            t.extend(self.caret_due.map(|c| c.max(self.hung_until)));
        }
        t.extend(self.follower.due());
        t.extend(self.flush_due);
        let until = self.s().paused_until;
        if until > 0 && self.paused {
            t.push(now + until.saturating_sub(self.clock.wall()));
        }
        t.into_iter().min()
    }

    /// The app ends.
    fn shutdown(&mut self) {
        if self.quit {
            return;
        }
        self.end_stretch();
        self.hide_all();
        self.flush_counts();
        if let Ok(mut bag) = self.bag.lock() {
            let _ = bag.finish();
        }
        self.sys.stop();
        self.link.stop();
        self.quit = true;
    }
}

// ---- the thread

/// A loop running on a thread of its own.
pub struct Handle {
    tx: Sender<Input>,
    join: Option<JoinHandle<()>>,
    sign: Arc<ScreenReaderSign>,
    changed: Arc<ChangeSign>,
}

impl Handle {
    /// When the text of a box last changed (on the loop's clock, `Config::clock`), or None when none has since the loop began.
    pub fn last_change(&self) -> Option<Millis> {
        self.changed.get()
    }

    /// Whether a screen reader runs, and whether the loop is quiet for that reason (the tray and Settings say so).
    pub fn screen_reader(&self) -> ScreenReader {
        self.sign.get()
    }

    /// Tell the loop that `desktop.json` was changed.
    pub fn settings_changed(&self) {
        let _ = self.tx.send(Input::Control(Control::SettingsChanged));
    }

    pub fn ask_permission(&self) {
        let _ = self.tx.send(Input::Control(Control::AskPermission));
    }

    /// "Improve the last sentence" from the tray.
    pub fn improve(&self) {
        let _ = self.tx.send(Input::Control(Control::Improve));
    }

    /// Ends the loop and waits for it.
    pub fn quit(mut self) {
        let _ = self.tx.send(Input::Control(Control::Quit));
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }

    pub fn is_running(&self) -> bool {
        self.join.as_ref().is_some_and(|j| !j.is_finished())
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.tx.send(Input::Control(Control::Quit));
    }
}

/// Starts the loop on a thread of its own.
pub fn spawn(config: Config) -> Result<Handle, String> {
    let clock = config.clock.clone();
    let (tx, rx): (Sender<Input>, Receiver<Input>) = mpsc::channel();
    let mut looper = Looper::new(config);
    let sign = looper.sign();
    let changed = looper.changed_sign();
    // The system's events come on a channel of their own and are forwarded.
    let (etx, erx) = mpsc::channel::<Event>();
    let t2 = tx.clone();
    std::thread::Builder::new()
        .name("grayling-events".into())
        .spawn(move || {
            while let Ok(e) = erx.recv() {
                if t2.send(Input::System(e)).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    let t3 = Mutex::new(tx.clone());
    let sink: LinkSink = Arc::new(move |e| {
        if let Ok(t) = t3.lock() {
            let _ = t.send(Input::Link(e));
        }
    });
    looper.begin(etx, sink)?;
    let join = std::thread::Builder::new()
        .name("grayling-loop".into())
        .spawn(move || {
            loop {
                looper.poll();
                if looper.is_quit() {
                    break;
                }
                let now = clock.mono();
                let wait = looper.next_wake().map_or(Duration::from_secs(3600), |t| Duration::from_millis(t.saturating_sub(now).max(1)));
                match rx.recv_timeout(wait) {
                    Ok(first) => {
                        // Everything that is waiting is told before the next read: they merge.
                        looper.handle(first);
                        while let Ok(more) = rx.try_recv() {
                            looper.handle(more);
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        looper.handle(Input::Control(Control::Quit));
                        break;
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Handle { tx, join: Some(join), sign, changed })
}
