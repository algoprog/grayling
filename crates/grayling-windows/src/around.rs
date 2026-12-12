//! The text shown around the box (`BoxState::around`): the rules that are pure Rust (built and tested on every system). What reads the
//! tree and the text ranges is `win/around.rs`.
//!
//! * the cut to the last 100 whole words, newest last ([`last_words`], [`around_text`]);
//! * what an element of the tree gives, by its control type ([`source_of`]);
//! * the masked runs of a password's bullets, dropped ([`drop_masked`]);
//! * whether a box may be read around at all ([`allowed`]), and when ([`Due`]);
//! * the budget: a program whose reads keep going over it is left alone for a while ([`Strikes`]).
//!
//! Nothing here sees text that is not given to it; nothing is logged.

use grayling_app::policy;
use grayling_app::system::{App, BoxState};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::Duration;

/// The most words of the text shown before the box that are kept (whole words, the newest last).
pub const AROUND_WORDS: usize = 100;
/// And the most characters (whole words are dropped from the start until it fits: a "word" of a page can be a whole URL or a data string).
pub const AROUND_CHARS: usize = 1_500;
/// A read of it that takes longer than this is given up (milliseconds).
pub const AROUND_BUDGET_MS: u64 = 30;
/// The most that `GRAYLING_AROUND_BUDGET_MS` may make the budget (milliseconds).
pub const AROUND_BUDGET_MAX_MS: u64 = 1_000;

/// The budget of a read (milliseconds): [`AROUND_BUDGET_MS`], or, for a computer on which every call to another program costs several times what it does on a
/// desktop (a virtual machine, as the Windows on Arm ones of the end-to-end test are), what `GRAYLING_AROUND_BUDGET_MS` in the environment says. Asked once.
pub fn budget_ms() -> u64 {
    static BUDGET: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *BUDGET.get_or_init(|| budget_from(std::env::var("GRAYLING_AROUND_BUDGET_MS").ok().as_deref()))
}

/// What a value of `GRAYLING_AROUND_BUDGET_MS` makes the budget: a whole number of milliseconds from the default up to [`AROUND_BUDGET_MAX_MS`] (it is never made
/// tighter than the default, and a value that is not that is not taken).
pub fn budget_from(value: Option<&str>) -> u64 {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|ms| (AROUND_BUDGET_MS..=AROUND_BUDGET_MAX_MS).contains(ms))
        .unwrap_or(AROUND_BUDGET_MS)
}
/// The box keeps its last result at least this long before the text is read again (milliseconds).
pub const AROUND_EVERY_MS: u64 = 3_000;
/// The most elements of a program's tree one read looks at.
pub const AROUND_NODES: usize = 150;
/// The characters before the box's start that a text range of a web page is made to reach back for (the last 100 words are cut from them).
pub const RANGE_CHARS: i32 = 1_100;
/// A box is read around from its third read by the loop on, at least this long after the first (milliseconds): see [`Due`].
pub const SETTLE_MS: u64 = 150;
/// How many reads of a box by the loop come before the first read of the text around it.
pub const SETTLE_READS: u32 = 2;

// ---- the switch

/// 0: not looked at yet, 1: on, 2: off.
static STATE: AtomicU8 = AtomicU8::new(0);

/// Whether the text around the box is read at all: on, unless `GRAYLING_NO_AROUND=1` is in the environment or [`set_enabled`] turned it off
/// (the setting `text_around` of the app, and the test of what it costs).
pub fn enabled() -> bool {
    match STATE.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let off = std::env::var("GRAYLING_NO_AROUND").is_ok_and(|v| v == "1");
            // (A switch set meanwhile wins over the environment.)
            let _ = STATE.compare_exchange(0, if off { 2 } else { 1 }, Ordering::Relaxed, Ordering::Relaxed);
            STATE.load(Ordering::Relaxed) != 2
        }
    }
}

/// Turns the reading of the text around the box on or off, for every box from now on.
pub fn set_enabled(on: bool) {
    STATE.store(if on { 1 } else { 2 }, Ordering::Relaxed);
}

// ---- whether the loop wants it now

/// How many reads of the text around the box have been started since the program began (a program the loop does not want has none: the e2e
/// checks it).
static READS: AtomicU64 = AtomicU64::new(0);

pub fn reads() -> u64 {
    READS.load(Ordering::Relaxed)
}

#[derive(Default)]
struct WantedState {
    on: bool,
    /// Moves on at each change of `on`, so that a read that began under one answer is told from the next.
    epoch: u64,
}

/// Whether the loop wants suggestions in the program with the focus (what `System::wanted` was told last; nothing is read before it is told),
/// asked **by the reading itself, when it begins and when it ends**: a read begins only while it is true, and one that was under way when it
/// turned false is dropped whole ([`Wanted::holds`]). One lock holds the answer and the count of reads begun, so that once `set(false)` has
/// returned no read begins and the count does not move.
#[derive(Default)]
pub struct Wanted(Mutex<WantedState>);

impl Wanted {
    fn state(&self) -> std::sync::MutexGuard<'_, WantedState> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn set(&self, on: bool) {
        let mut s = self.state();
        if s.on != on {
            s.epoch += 1;
        }
        s.on = on;
    }

    pub fn get(&self) -> bool {
        self.state().on
    }

    /// A read of the text around a box is about to begin: whether it may (the loop wants it and the switch is on), counted when it may, with the
    /// epoch to give to [`Wanted::holds`] when it ends.
    pub fn begin_read(&self, enabled: bool) -> Option<u64> {
        let s = self.state();
        (s.on && enabled).then(|| {
            READS.fetch_add(1, Ordering::Relaxed);
            s.epoch
        })
    }

    /// Whether a read that began at `epoch` may be used now: the loop still wants it, it never said no in between, and the switch is on.
    pub fn holds(&self, epoch: u64, enabled: bool) -> bool {
        let s = self.state();
        s.on && s.epoch == epoch && enabled
    }
}

// ---- masked text

/// The characters a password box shows for its letters.
pub fn is_mask(c: char) -> bool {
    matches!(c, '\u{2022}' | '\u{25CF}' | '\u{26AB}' | '\u{2219}' | '\u{25CB}' | '\u{25E6}' | '\u{2A}')
}

/// The text without runs of two or more mask characters: where a page's password field, which shows bullets for what it holds, has been read as
/// text, no trace of it is left (a bullet alone, as a list's, stays; neither does a single `*`: only runs of them go, which also takes out a
/// field of asterisks).
pub fn drop_masked(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut run = String::new();
    let mut n = 0usize;
    for c in s.chars() {
        if is_mask(c) {
            run.push(c);
            n += 1;
        } else {
            if n == 1 {
                out.push_str(&run);
            }
            run.clear();
            n = 0;
            out.push(c);
        }
    }
    if n == 1 {
        out.push_str(&run);
    }
    out
}

// ---- the cut

/// The last `max_words` whole words of a text (a word is what is between white space), at most `max_chars` characters long: words are dropped from
/// the start until it fits. A line break between words stays one `\n` (messages stay apart), other white space is one space. `None` when there is
/// no word.
pub fn last_words(text: &str, max_words: usize, max_chars: usize) -> Option<String> {
    let mut words: Vec<(&str, bool)> = Vec::new();
    let mut newline = false;
    let mut start: Option<usize> = None;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            if let Some(s) = start.take() {
                words.push((&text[s..i], newline));
                newline = false;
            }
            if c == '\n' || c == '\r' || c == '\u{2028}' || c == '\u{2029}' {
                newline = true;
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        words.push((&text[s..], newline));
    }
    if words.is_empty() || max_words == 0 {
        return None;
    }
    let mut from = words.len().saturating_sub(max_words);
    // Characters in all: the words and a separator before each but the first.
    let size = |from: usize| words[from..].iter().map(|(w, _)| w.chars().count() + 1).sum::<usize>() - 1;
    while from < words.len() && size(from) > max_chars {
        from += 1;
    }
    if from >= words.len() {
        return None;
    }
    let mut out = String::new();
    for (k, (w, nl)) in words[from..].iter().enumerate() {
        if k > 0 {
            out.push(if *nl { '\n' } else { ' ' });
        }
        out.push_str(w);
    }
    Some(out)
}

/// The text around a box from the pieces read (in reading order, the newest last): each trimmed, the empty ones and a piece that says what the one
/// before it did dropped, masked runs gone, the last 100 words. `None` when nothing is left.
pub fn around_text(pieces: &[String]) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for p in pieces {
        // (An embedded object, which web content gives as U+FFFC, is a gap between words; so is a no-break space.)
        let p = drop_masked(p).replace(['\u{FFFC}', '\u{00A0}'], " ");
        let p = p.trim();
        if p.is_empty() || parts.last().is_some_and(|l| l == p) {
            continue;
        }
        parts.push(p.to_string());
    }
    last_words(&parts.join("\n"), AROUND_WORDS, AROUND_CHARS)
}

/// How many words a piece has (the walk stops when it has enough).
pub fn word_count(s: &str) -> usize {
    s.split_whitespace().count()
}

/// A hash of the last `n` characters of a text, its white space taken as single spaces and its ends trimmed (FNV-1a over their UTF-8 bytes, as
/// 16 hex digits): what the test harness says of the text around, to be compared with the page's, without the text.
pub fn tail_hash(s: &str, n: usize) -> String {
    let flat: Vec<char> = s.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    let tail: String = flat[flat.len().saturating_sub(n)..].iter().collect();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in tail.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

// ---- what an element of the tree gives

/// What an element of a program's tree gives to the text around a box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Nothing, and nothing below it is looked at (buttons, menus, scroll bars, pictures).
    Skip,
    /// A container: its children are looked at.
    Descend,
    /// A static text, a label or a link: its name.
    Label,
    /// Another text box (a subject line): its value.
    Field,
    /// A list item, a data item: its children, else its name.
    Item,
}

pub const CT_BUTTON: i32 = 50000;
pub const CT_CHECKBOX: i32 = 50002;
pub const CT_COMBOBOX: i32 = 50003;
pub const CT_EDIT: i32 = 50004;
pub const CT_HYPERLINK: i32 = 50005;
pub const CT_IMAGE: i32 = 50006;
pub const CT_LISTITEM: i32 = 50007;
pub const CT_TEXT: i32 = 50020;
pub const CT_DATAITEM: i32 = 50029;
pub const CT_DOCUMENT: i32 = 50030;
pub const CT_WINDOW: i32 = 50032;

/// What an element gives, by its UI Automation control type. An element the program says is a password is skipped by the walk before this is asked.
pub fn source_of(control_type: i32) -> Source {
    match control_type {
        CT_TEXT | CT_HYPERLINK => Source::Label,
        CT_EDIT | CT_COMBOBOX => Source::Field,
        CT_LISTITEM | CT_DATAITEM => Source::Item,
        // Button, Calendar, CheckBox, Image, Menu, MenuBar, MenuItem, ProgressBar, RadioButton, ScrollBar, Slider, Spinner, StatusBar, Tab,
        // TabItem, ToolBar, ToolTip, TitleBar, Header, HeaderItem, Separator, SplitButton, Thumb, SemanticZoom, AppBar.
        CT_BUTTON | 50001 | CT_CHECKBOX | CT_IMAGE | 50009..=50019 | 50021 | 50022 | 50027 | 50031 | 50034 | 50035 | 50037..=50040 => {
            Source::Skip
        }
        // List, Tree, TreeItem, Custom, Group, DataGrid, Document, Window, Pane, Table: containers.
        _ => Source::Descend,
    }
}

/// The text of an element of the tree that is on the screen, as the walk takes it.
pub fn on_screen(offscreen: bool, zero_size: bool) -> bool {
    !offscreen && !zero_size
}

// ---- may it be read

/// What is known of a box and its program when the text around it is about to be read.
#[derive(Debug, Clone, Copy)]
pub struct Gate<'a> {
    /// Whether the reading is on at all ([`enabled`]).
    pub on: bool,
    /// Whether the loop wants suggestions in the program with the focus (`System::wanted`): false while it is paused, the program is left out, listed
    /// or claimed. It is told after the loop's first look at a box, which is why [`Due`] waits.
    pub wanted: bool,
    pub b: &'a BoxState,
}

/// Whether the text around the box may be read: the reading is on, the loop wants suggestions in this program, and the box is not one the
/// loop leaves alone for what it is (secure, not editable, composing, completing by itself, a box of Grayling's own) nor in a program or window
/// that is never read: a password manager, a password prompt or a lock screen (also when the person lets other kinds of programs in), a
/// private window.
pub fn allowed(g: &Gate) -> bool {
    let b = g.b;
    g.on && g.wanted
        && !b.secure
        && b.editable
        && !b.composing
        && !b.own_suggestions
        && !b.classes.iter().any(|c| c == "grayling-box")
        && !never_read_in(&b.app, &b.title)
}

/// Whether a program or a window is one the text around a box is never read in, whatever the person lets in or leaves out: the programs that the
/// person cannot let in (`policy::Kind::can_be_let_in`), and private browser windows. (The person's own left-out list and the programs a client of
/// the host claims are the loop's: it says `wanted(false)`.)
pub fn never_read_in(app: &App, title: &str) -> bool {
    policy::kind_of(app).is_some_and(|k| !k.can_be_let_in())
        || policy::title_kind(title).is_some_and(|k| !k.can_be_let_in())
        || policy::is_private_title(title)
}

/// When the text around a box is read, as the loop's reads of the box go: not at the first looks (the loop decides at its first look at a box
/// whether the program is left out, and says it with `wanted` before its next read; the first reads of a box are not trusted to have had that
/// word), then at the box's first read after those, and again when the last request is [`AROUND_EVERY_MS`] old. Never on each key.
#[derive(Debug, Clone, Default)]
pub struct Due {
    /// When the box was first read by the loop (milliseconds on the system's clock), and how many reads of it by the loop since.
    first_ms: Option<u64>,
    reads: u32,
    /// When the text around it was last asked for.
    asked_ms: Option<u64>,
}

impl Due {
    /// A read of the box by the loop at `now_ms`; true when the text around it is to be read now.
    pub fn read(&mut self, now_ms: u64) -> bool {
        let first = *self.first_ms.get_or_insert(now_ms);
        self.reads += 1;
        if self.reads <= SETTLE_READS || now_ms < first + SETTLE_MS {
            return false;
        }
        match self.asked_ms {
            Some(t) if now_ms < t + AROUND_EVERY_MS => false,
            _ => {
                self.asked_ms = Some(now_ms);
                true
            }
        }
    }
}

// ---- the budget

/// How long a program that keeps going over the budget is left alone: after `STRIKES` reads in a row over it, 60 s, then twice as long each
/// time it happens again, 10 minutes at most; one read within the budget forgives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Strikes {
    over: u32,
    wait_ms: u64,
    until_ms: u64,
}

pub const STRIKES: u32 = 3;
pub const STRIKE_WAIT_MS: u64 = 60_000;
pub const STRIKE_WAIT_MAX_MS: u64 = 600_000;

impl Default for Strikes {
    fn default() -> Strikes {
        Strikes { over: 0, wait_ms: STRIKE_WAIT_MS, until_ms: 0 }
    }
}

impl Strikes {
    /// Whether the program is left alone now.
    pub fn blocked(&self, now_ms: u64) -> bool {
        now_ms < self.until_ms
    }

    /// A read took `took`. Returns whether the program has just been given up for a while.
    pub fn note(&mut self, took: Duration, now_ms: u64) -> bool {
        if took <= Duration::from_millis(budget_ms()) {
            self.over = 0;
            // (The wait goes back to the first only after a read within the budget that came after the block.)
            if now_ms >= self.until_ms {
                self.wait_ms = STRIKE_WAIT_MS;
            }
            return false;
        }
        self.over += 1;
        if self.over >= STRIKES {
            self.over = 0;
            self.until_ms = now_ms + self.wait_ms;
            self.wait_ms = (self.wait_ms * 2).min(STRIKE_WAIT_MAX_MS);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_text_around_is_cut_to_whole_words() {
        assert_eq!(last_words("one two three", 2, 100).as_deref(), Some("two three"));
        assert_eq!(last_words("one two three", 5, 100).as_deref(), Some("one two three"));
        assert_eq!(last_words("  \n ", 5, 100), None);
        assert_eq!(last_words("", 5, 100), None);
        assert_eq!(last_words("a b", 0, 100), None);
        // Line breaks between words stay one; other white space is one space.
        assert_eq!(last_words("Hi Sam,\r\n\n  are you  coming\tnow?", 100, 100).as_deref(), Some("Hi Sam,\nare you coming now?"));
        // The 100 words are the last 100, none cut.
        let long: Vec<String> = (0..250).map(|i| format!("w{i}")).collect();
        let got = last_words(&long.join(" "), AROUND_WORDS, 10_000).unwrap();
        assert_eq!(got.split(' ').count(), 100);
        assert!(got.starts_with("w150 ") && got.ends_with(" w249"));
        // The character cap drops whole words from the start.
        assert_eq!(last_words("alpha beta gamma delta", 100, 11).unwrap(), "gamma delta");
        assert!(last_words("supercalifragilistic", 100, 5).is_none());
        // Never cuts inside a character.
        assert_eq!(last_words("héllo wörld ünï", 2, 100).as_deref(), Some("wörld ünï"));
        assert_eq!(last_words("日本語 のテキスト", 1, 100).as_deref(), Some("のテキスト"));
    }

    #[test]
    fn masked_runs_are_dropped() {
        assert_eq!(drop_masked("Password \u{2022}\u{2022}\u{2022}\u{2022}\u{2022} next"), "Password  next");
        assert_eq!(drop_masked("\u{25CF}\u{25CF}\u{25CF}"), "");
        assert_eq!(drop_masked("Password: ********"), "Password: ");
        // One bullet, as a list's, stays; so does one star.
        assert_eq!(drop_masked("\u{2022} milk \u{2022} eggs"), "\u{2022} milk \u{2022} eggs");
        assert_eq!(drop_masked("5 * 3"), "5 * 3");
        assert_eq!(drop_masked("plain"), "plain");
    }

    #[test]
    fn pieces_are_joined_in_reading_order() {
        assert_eq!(
            around_text(&p(&["Subject: Lunch?", "", "  Are you free ", "Are you free", "on Friday"])).as_deref(),
            Some("Subject: Lunch?\nAre you free\non Friday")
        );
        assert_eq!(around_text(&p(&["", "  "])), None);
        assert_eq!(around_text(&[]), None);
        // An embedded object (U+FFFC) and a no-break space are gaps between words.
        assert_eq!(around_text(&p(&["Subject\u{FFFC}\u{FFFC}", "\u{FFFC}Hello\u{00A0}there"])).as_deref(), Some("Subject\nHello there"));
        // A password's bullets are not in it.
        assert_eq!(around_text(&p(&["Name", "\u{2022}\u{2022}\u{2022}\u{2022}", "Why?"])).as_deref(), Some("Name\nWhy?"));
        // More than 100 words: the last.
        let many = p(&[&(0..120).map(|i| format!("a{i}")).collect::<Vec<_>>().join(" "), "z"]);
        let got = around_text(&many).unwrap();
        assert_eq!(word_count(&got), 100);
        assert!(got.ends_with("\nz") && got.starts_with("a21 "));
    }

    #[test]
    fn the_hash_of_the_tail_says_a_text_without_the_text() {
        let a = tail_hash("xxxx the quick brown fox", 9);
        assert_eq!(a, tail_hash("yy the quick brown fox", 9));
        assert_ne!(a, tail_hash("the quick brown fax", 9));
        assert_eq!(a.len(), 16);
        // White space is one space, and the ends are trimmed: a line break and a space are the same.
        assert_eq!(tail_hash("one\ntwo  three \n", 9), tail_hash("one two three", 9));
        // Characters, not bytes: 3 of them.
        assert_eq!(tail_hash("abc\u{1F600}\u{e9}z", 3), tail_hash("\u{1F600}\u{e9}z", 3));
        // FNV-1a of "a".
        assert_eq!(tail_hash("a", 40), "af63dc4c8601ec8c");
        assert_eq!(tail_hash("", 40), "cbf29ce484222325");
    }

    #[test]
    fn what_a_tree_gives_to_the_text_around() {
        assert_eq!(source_of(CT_TEXT), Source::Label);
        assert_eq!(source_of(CT_HYPERLINK), Source::Label);
        assert_eq!(source_of(CT_EDIT), Source::Field);
        assert_eq!(source_of(CT_COMBOBOX), Source::Field);
        assert_eq!(source_of(CT_LISTITEM), Source::Item);
        assert_eq!(source_of(CT_DATAITEM), Source::Item);
        for skip in [CT_BUTTON, CT_CHECKBOX, CT_IMAGE, 50009, 50010, 50011, 50013, 50014, 50017, 50021, 50037] {
            assert_eq!(source_of(skip), Source::Skip, "{skip}");
        }
        // List, Custom, Group, Document, Pane, Window.
        for d in [50008, 50025, 50026, CT_DOCUMENT, 50033, CT_WINDOW, 0] {
            assert_eq!(source_of(d), Source::Descend, "{d}");
        }
    }

    #[test]
    fn what_is_on_the_screen() {
        assert!(on_screen(false, false));
        assert!(!on_screen(true, false));
        assert!(!on_screen(false, true));
    }

    fn boxed(exe: &str, title: &str) -> BoxState {
        let mut b = BoxState::new(App::exe(exe), 1, "Hello", "");
        b.title = title.into();
        b
    }

    #[test]
    fn a_box_the_loop_does_not_want_is_not_read_around() {
        let b = boxed("notepad", "Untitled - Notepad");
        let g = |wanted: bool, b: &BoxState| allowed(&Gate { on: true, wanted, b });
        assert!(g(true, &b));
        // The loop says the program is left out, listed or claimed, or it is paused.
        assert!(!g(false, &b));
        // A box that is secure, cannot be edited, is composing, completes by itself or is Grayling's own.
        let mut s = boxed("notepad", "");
        s.secure = true;
        assert!(!g(true, &s));
        let mut n = boxed("notepad", "");
        n.editable = false;
        assert!(!g(true, &n));
        let mut c = boxed("notepad", "");
        c.composing = true;
        assert!(!g(true, &c));
        let mut o = boxed("notepad", "");
        o.own_suggestions = true;
        assert!(!g(true, &o));
        let mut k = boxed("notepad", "");
        k.classes = vec!["grayling-box".into()];
        assert!(!g(true, &k));
        // Programs that can never be let in, even if the loop says yes: a password manager, a lock screen, a password prompt.
        for exe in ["KeePass", "1Password", "Bitwarden", "LogonUI", "consent", "CredentialUIBroker"] {
            let k = policy::kind_of(&App::exe(exe));
            if k.is_some_and(|k| !k.can_be_let_in()) {
                assert!(!g(true, &boxed(exe, "")), "{exe}");
            }
        }
        assert!(!g(true, &boxed("KeePass", "")));
        // A private window, in any browser.
        assert!(!g(true, &boxed("chrome", "New Tab - Google Chrome (Incognito)")));
        assert!(!g(true, &boxed("msedge", "New tab - [InPrivate] - Microsoft Edge")));
        assert!(g(true, &boxed("chrome", "Inbox - Gmail - Google Chrome")));
        // A program the person can let in (Edge, a terminal) is the loop's to decide (`wanted`), not ours.
        assert!(g(true, &boxed("msedge", "Notes")));
    }

    #[test]
    fn a_read_begins_only_while_wanted_and_is_dropped_when_it_stops_being() {
        let w = Wanted::default();
        // Nothing before the loop has said yes.
        assert!(!w.get());
        let before = reads();
        assert_eq!(w.begin_read(true), None);
        assert_eq!(reads(), before);
        w.set(true);
        assert_eq!(w.begin_read(false), None, "the switch is off");
        let e = w.begin_read(true).expect("wanted");
        assert!(w.holds(e, true));
        assert!(!w.holds(e, false), "the switch went off meanwhile");
        // The loop says no while the read is under way: it is dropped whole, and no other begins.
        w.set(false);
        assert!(!w.holds(e, true));
        let begun = reads();
        assert_eq!(w.begin_read(true), None);
        assert_eq!(reads(), begun, "the count is frozen from the moment of `set(false)`");
        // No, then yes again before the read ended: it is another answer, and the old read is still dropped.
        w.set(true);
        assert!(!w.holds(e, true));
        let e2 = w.begin_read(true).unwrap();
        assert_ne!(e, e2);
        assert!(w.holds(e2, true));
        // Said twice, the same: the epoch stays.
        w.set(true);
        assert!(w.holds(e2, true));
    }

    #[test]
    fn the_switch_turns_the_reading_off() {
        let b = boxed("notepad", "");
        assert!(!allowed(&Gate { on: false, wanted: true, b: &b }));
        assert!(allowed(&Gate { on: true, wanted: true, b: &b }));
    }

    #[test]
    fn a_box_is_read_around_after_the_loop_has_had_its_look() {
        let mut d = Due::default();
        // The first reads, whatever time they come at: nothing.
        assert!(!d.read(1_000));
        assert!(!d.read(1_020));
        // A third read, but not yet 150 ms after the first: nothing.
        let mut e = Due::default();
        assert!(!e.read(1_000));
        assert!(!e.read(1_010));
        assert!(!e.read(1_100));
        // The first read after those two and the 150 ms: now.
        assert!(e.read(1_200));
        // Not again for 3 s, however many reads.
        for t in [1_300, 1_500, 2_000, 3_000, 4_199] {
            assert!(!e.read(t), "{t}");
        }
        assert!(e.read(4_200));
        assert!(!e.read(4_201));
        assert!(e.read(7_200));
        // A slow first look: the third read comes late: now.
        let mut f = Due::default();
        assert!(!f.read(0));
        assert!(!f.read(400));
        assert!(f.read(900));
    }

    #[test]
    fn the_budget_is_the_default_unless_the_environment_makes_it_longer() {
        assert_eq!(budget_from(None), AROUND_BUDGET_MS);
        assert_eq!(budget_from(Some("120")), 120);
        assert_eq!(budget_from(Some(" 150 ")), 150);
        assert_eq!(budget_from(Some("1000")), 1_000);
        // Never tighter than the default, never past the most, and nothing that is not a number of milliseconds.
        assert_eq!(budget_from(Some("10")), AROUND_BUDGET_MS);
        assert_eq!(budget_from(Some("0")), AROUND_BUDGET_MS);
        assert_eq!(budget_from(Some("1001")), AROUND_BUDGET_MS);
        assert_eq!(budget_from(Some("-5")), AROUND_BUDGET_MS);
        assert_eq!(budget_from(Some("fast")), AROUND_BUDGET_MS);
        assert_eq!(budget_from(Some("")), AROUND_BUDGET_MS);
    }

    #[test]
    fn a_program_that_keeps_going_over_the_budget_is_left_alone_for_a_while() {
        let ms = Duration::from_millis;
        let mut s = Strikes::default();
        assert!(!s.blocked(0));
        // Exactly the budget is within it (and forgives); a bit more is a strike.
        assert!(!s.note(ms(30), 500));
        assert!(!s.note(ms(30), 501));
        assert!(!s.note(ms(30), 502));
        assert!(!s.blocked(503));
        assert!(!s.note(Duration::from_micros(30_500), 1_000));
        assert!(!s.note(ms(80), 2_000));
        // A read within the budget forgives.
        assert!(!s.note(ms(10), 3_000));
        assert!(!s.note(ms(40), 4_000));
        assert!(!s.note(ms(40), 5_000));
        assert!(s.note(ms(40), 6_000));
        assert!(s.blocked(6_001));
        assert!(s.blocked(65_999));
        assert!(!s.blocked(66_000));
        // The next block is twice as long.
        assert!(!s.note(ms(40), 70_000));
        assert!(!s.note(ms(40), 71_000));
        assert!(s.note(ms(40), 72_000));
        assert!(s.blocked(191_999));
        assert!(!s.blocked(192_000));
        // A read within the budget after it ends the escalation.
        assert!(!s.note(ms(5), 200_000));
        assert!(!s.note(ms(40), 201_000));
        assert!(!s.note(ms(40), 202_000));
        assert!(s.note(ms(40), 203_000));
        assert!(!s.blocked(263_000));
        // At most ten minutes.
        let mut t = Strikes::default();
        let mut now = 0;
        for _ in 0..8 {
            for _ in 0..STRIKES {
                t.note(ms(99), now);
            }
            now += STRIKE_WAIT_MAX_MS + 1;
        }
        assert!(t.blocked(now - STRIKE_WAIT_MAX_MS));
        assert!(!t.blocked(now));
    }
}
