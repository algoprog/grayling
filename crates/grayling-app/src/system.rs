//! The seam between the loop and a system (docs/desktop.md): what a system (macOS, Windows, the Linux input method) says about the box
//! with the focus, and what it is asked to do. Three systems are written against this trait, and the fake one in [`crate::fake`].
//!
//! # What the loop requires of a system
//!
//! * **Events** go to the `Sender` given to [`System::start`], from any thread. `Changed` and `Moved` may come as often as the system
//!   likes; the loop merges them and reads at most once every 8 ms.
//! * **`read`** answers within [`System::read_limit`]. A program that does not answer (hung) gives `None` once the limit is over; the
//!   loop also measures: a read that took longer than the limit is a hung one, everything is hidden, and the loop waits (0.25 s, doubling
//!   up to 4 s) before it reads again.
//! * **Hotkeys** ([`System::arm`]) are registered only for the keys given, and all of them released by `arm(&[])`. A key that was pressed
//!   is swallowed by the hotkey, so when the loop decides it was not for the suggestion (it was armed a moment too long) it calls
//!   [`System::pass`], and the system types the key into the program as the person pressed it.
//! * **`insert` and `replace` return promptly too** (a program that hangs there must not freeze the loop for long): the same limit.
//! * **Nothing typed is ever logged**: not in a log, an error or a panic message. [`BoxState`]'s `Debug` shows no text on purpose.
//!
//! Offsets are bytes into UTF-8: `replace` and [`Span`] count in `before + picked + after` of the [`BoxState`] last read.

use std::sync::mpsc::Sender;
use std::time::Duration;

/// A key the app may hold as a hotkey: Tab, → and Esc (never with Shift, Ctrl, Alt or Meta) and, when the person chose it, Ctrl+Space.
/// Which of them takes the word is the setting `accept` (settings.rs); the loop arms only what that setting and what shows say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    Tab,
    Right,
    Escape,
    CtrlSpace,
}

/// A rectangle on the screen, in points or physical pixels as the system's overlay takes them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }
}

/// How the program draws its text, when it says.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Font {
    pub family: Option<String>,
    /// In the same units as the rectangles.
    pub size: Option<f64>,
    /// Red, green, blue, alpha.
    pub color: Option<[u8; 4]>,
    /// The text is bold, or italic (as the program says; Chromium does on macOS).
    pub bold: bool,
    pub italic: bool,
}

/// The program a box is in. A system fills what it knows: macOS `bundle` and `name`, Windows `exe` (the file name without `.exe`) and
/// `name`, Linux `wm_class` and `exe`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct App {
    pub pid: u32,
    pub bundle: Option<String>,
    pub exe: Option<String>,
    pub name: String,
    pub wm_class: Option<String>,
}

impl App {
    pub fn exe(exe: &str) -> App {
        App { exe: Some(exe.to_string()), name: exe.to_string(), ..App::default() }
    }

    pub fn bundle(bundle: &str, name: &str) -> App {
        App { bundle: Some(bundle.to_string()), name: name.to_string(), ..App::default() }
    }
}

/// What the box with the focus is and holds, as far as it can be read.
#[derive(Clone, PartialEq)]
pub struct BoxState {
    pub app: App,
    /// The same for the same box while it has the focus.
    pub id: u64,
    /// At most the 2,000 characters before the caret (or the selection).
    pub before: String,
    /// The selected text ("" for none; only its first 200 characters matter).
    pub picked: String,
    /// At most the 300 characters after it.
    pub after: String,
    /// An input method is composing.
    pub composing: bool,
    /// A password box, or the system says input is secure.
    pub secure: bool,
    /// A web box's class list (`grayling-box`: it has suggestions of its own).
    pub classes: Vec<String>,
    /// The window's title: looked at for private windows, never kept.
    pub title: String,
    /// The caret, on the screen.
    pub caret: Option<Rect>,
    /// The box: the grey text is cut at its right edge.
    pub bounds: Option<Rect>,
    pub font: Option<Font>,
    pub rtl: bool,
    /// Whether text can be typed in it (added: a box that cannot be edited is left alone).
    pub editable: bool,
    /// The box says that it completes inline by itself (ARIA `autocomplete` `inline` or `both`): it is left alone, so that
    /// suggestions never show twice in it.
    pub own_suggestions: bool,
    /// The text shown around the box, before it in the window (a message being answered, the question above a field), at most the
    /// last 100 words, when the system can read it: what the person is answering. Given to the models as the text a typed text answers,
    /// and kept with what is learned only as the settings allow. Never logged.
    pub around: Option<String>,
}

impl BoxState {
    /// An editable box with a collapsed caret between `before` and `after`.
    pub fn new(app: App, id: u64, before: &str, after: &str) -> BoxState {
        BoxState {
            app,
            id,
            before: before.to_string(),
            picked: String::new(),
            after: after.to_string(),
            composing: false,
            secure: false,
            classes: Vec::new(),
            title: String::new(),
            caret: Some(Rect::new(100.0, 100.0, 1.0, 16.0)),
            bounds: Some(Rect::new(0.0, 90.0, 600.0, 40.0)),
            font: None,
            rtl: false,
            editable: true,
            own_suggestions: false,
            around: None,
        }
    }

    /// The whole text of the box: before, selected and after.
    pub fn text(&self) -> String {
        format!("{}{}{}", self.before, self.picked, self.after)
    }
}

/// What a box looks like in a log: never its text, its title or its classes.
impl std::fmt::Debug for BoxState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BoxState")
            .field("id", &self.id)
            .field("pid", &self.app.pid)
            .field("before", &self.before.chars().count())
            .field("picked", &self.picked.chars().count())
            .field("after", &self.after.chars().count())
            .field("around", &self.around.as_ref().map(|a| a.chars().count()))
            .field("composing", &self.composing)
            .field("secure", &self.secure)
            .field("editable", &self.editable)
            .finish_non_exhaustive()
    }
}

/// What a system tells the loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The focus moved to another box (or window, or program).
    Focus,
    /// The box's text or selection changed.
    Changed,
    /// The focus left every text box.
    Blur,
    /// The caret, the box or its window moved or was scrolled.
    Moved,
    /// A hotkey that was armed was pressed (and swallowed: see [`System::pass`]).
    Key(Key),
    /// The permission to read boxes was given (true) or taken away.
    Permission(bool),
    /// The computer goes to sleep, or the screen is locked.
    Sleep,
    /// The system ends the app.
    Quit,
    /// The shortcut of "Improve the last sentence" ([`System::improve_chord`]) was pressed (and swallowed).
    Improve,
}

/// The grey text: the rest of the word at the caret and the word after it (dimmer).
#[derive(Clone, PartialEq, Eq, Default)]
pub struct GreyText {
    pub word: String,
    pub next: String,
    /// A suggestion inside a text: a chip over the caret, not grey text after it.
    pub mid: bool,
}

/// A stretch of the box's text, as byte offsets into `before + picked + after`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// The chip of a word typed wrong: the stretch it stands on, the word as typed, the right one, and whether Tab puts it in (the chip says
/// `Tab: definitely`; else it is tapped).
#[derive(Clone, PartialEq, Eq)]
pub struct Chip {
    pub span: Span,
    pub typed: String,
    pub word: String,
    pub tab: bool,
}

/// The chip of a whole sentence (docs/desktop.md, "Whole sentences"): the corrected sentence with the changes marked, or the rewrite of Improve. It
/// stands by the caret, wide, with the key that takes it. The words of the box it changes are in [`Shown::marks`] (dotted, as a word typed wrong).
#[derive(Clone, PartialEq, Eq)]
pub struct SentenceChip {
    /// The sentence as it will be: the corrected one, or the rewrite.
    pub text: String,
    /// The changed words, as byte spans of `text` (a rewrite has none: it is shown whole).
    pub changed: Vec<Span>,
    /// What the key replaces: bytes of `before + picked + after`, from the sentence's first change to its last (a rewrite: the whole sentence).
    pub span: Span,
    /// The replacement of `span`, which is `text` cut to what `span` covers.
    pub with: String,
    /// An Improve rewrite, not a correction.
    pub improve: bool,
}

impl SentenceChip {
    /// The sentence cut to at most `max` characters for a chip of one line, as pieces with whether each is a changed word: a long sentence is shown
    /// around its changes (from a little before the first, on whole words, with `…` where it is cut). A sentence that fits is whole.
    pub fn excerpt(&self, max: usize) -> Vec<(String, bool)> {
        let t = &self.text;
        let total = t.chars().count();
        // The window, in characters.
        let (mut a, mut z) = (0, total);
        if total > max {
            let ch = |b: usize| t[..b].chars().count();
            let first = self.changed.first().map_or(0, |c| ch(c.start));
            a = first.saturating_sub(12).min(total.saturating_sub(max));
            z = (a + max).min(total);
        }
        let byte = |c: usize| t.char_indices().nth(c).map_or(t.len(), |(i, _)| i);
        let (mut ba, mut bz) = (byte(a), byte(z));
        // On whole words: the cut moves in to a space when there is one near.
        if a > 0
            && let Some(i) = t[ba..].find(char::is_whitespace).filter(|i| *i < 12)
        {
            ba += i + 1;
        }
        if z < total
            && let Some(i) = t[..bz].rfind(char::is_whitespace).filter(|i| bz - *i < 12 && *i > ba)
        {
            bz = i;
        }
        let mut out: Vec<(String, bool)> = Vec::new();
        if ba > 0 {
            out.push(("… ".into(), false));
        }
        let mut at = ba;
        for c in &self.changed {
            let (s, e) = (c.start.max(ba), c.end.min(bz));
            if s >= e || s < at {
                continue;
            }
            if s > at {
                out.push((t[at..s].to_string(), false));
            }
            out.push((t[s..e].to_string(), true));
            at = e;
        }
        if at < bz {
            out.push((t[at..bz].to_string(), false));
        }
        if bz < t.len() {
            out.push((" …".into(), false));
        }
        out
    }
}

impl std::fmt::Debug for SentenceChip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SentenceChip({} characters, {} changed, improve: {})", self.text.chars().count(), self.changed.len(), self.improve)
    }
}

/// The `Debug` of what shows says how much, never which words (the chip holds a word that was typed).
impl std::fmt::Debug for GreyText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GreyText({} + {} characters, mid: {})", self.word.chars().count(), self.next.chars().count(), self.mid)
    }
}

impl std::fmt::Debug for Chip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Chip({:?}, tab: {})", self.span, self.tab)
    }
}

/// What shows now. `Shown::default()` shows nothing and hides everything a system drew; it is what [`System::show`] gets to hide.
/// The look (`size`, `opacity`) is the person's setting; the place (`caret`, `bounds`, `font`, `rtl`) is as the last read said. `caret` may be
/// `None` with `bounds` given, only for a system whose [`System::draws_without_caret`] is true.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    /// The box it is for.
    pub box_id: u64,
    pub grey: Option<GreyText>,
    /// The words typed wrong, underlined.
    pub marks: Vec<Span>,
    pub chip: Option<Chip>,
    /// A whole sentence corrected (or rewritten): its chip. While it shows nothing else does (no grey text, no chip of a word).
    pub sentence: Option<SentenceChip>,
    pub caret: Option<Rect>,
    pub bounds: Option<Rect>,
    pub font: Option<Font>,
    pub rtl: bool,
    /// Times the program's own font size (1.0).
    pub size: f64,
    /// Of the grey text (0.55).
    pub opacity: f64,
}

impl Shown {
    /// Whether there is nothing to draw.
    pub fn is_empty(&self) -> bool {
        self.grey.is_none() && self.marks.is_empty() && self.chip.is_none() && self.sentence.is_none()
    }
}

/// A system: it reads the box with the focus and draws, holds hotkeys and types for the loop. Methods are called from the loop's thread
/// only (except `permission`, which may be asked from any).
pub trait System: Send {
    /// Starts watching; events go to `events` from then on. May be called once.
    fn start(&mut self, events: Sender<Event>) -> Result<(), String>;
    /// The box with the focus, now; `None` when there is none to read (or the program did not answer within [`System::read_limit`]).
    fn read(&mut self) -> Option<BoxState>;
    /// The longest a `read` may take (added: 250 ms).
    fn read_limit(&self) -> Duration {
        Duration::from_millis(250)
    }
    /// Whether the last [`System::read`] gave nothing only because the program did not answer in time, or not yet with the box it showed a moment
    /// ago (added: on Windows UI Automation gives up on a program after a time of its own, shorter than [`System::read_limit`]; Firefox keeps it
    /// waiting, or gives no text, for a moment as it starts). The box may well be there still: the loop does not take it for gone, and reads it
    /// again. Default: false.
    fn unanswered(&self) -> bool {
        false
    }
    /// Whether the system can draw a suggestion for a box whose caret it cannot place, from the box's `bounds` alone (a chip just under the
    /// box's bottom-left corner, or above its top-left when there is no room below). The loop then hands [`Shown`] with `caret: None` and
    /// `bounds: Some(..)` and arms the keys as for anything drawn; when it is `false` (the default: Windows, the fake) a box without a caret
    /// shows nothing and holds no key. Also a typo chip whose word has no rectangle is drawn this way.
    fn draws_without_caret(&self) -> bool {
        false
    }
    /// The screens' rectangles, in the units of the boxes' (added): a box outside every one of them is one nobody sees (a web editor's hidden
    /// input) and is left alone. A system that cannot tell says nothing, and nothing is judged by it.
    fn screens(&self) -> Vec<Rect> {
        Vec::new()
    }
    /// How many keys that change the text were passed on to the program so far (a counter that only grows; a system that sees keys before the
    /// program's text changes, as the Linux input method does). An answer to a request made when this was `n` is dropped if it is more than
    /// `n` now: it was made for text from before a key. Systems that read the text after each change leave it at 0.
    fn key_serial(&self) -> u64 {
        0
    }
    /// The text of the box that `read` gives is only what the system could put together (the Linux input method, for a program that tells it no
    /// text): it begins somewhere in the box's text, and nothing after the caret is known. The requests say so (`partial`), words typed
    /// wrong are not fixed, and the bag learns only the sentences that were typed from their first letter. Default: false.
    fn partial(&self) -> bool {
        false
    }
    /// Whether a word typed wrong can be put right in the box that has the focus (a program whose way of deleting text around the caret is
    /// wrong, as LibreOffice's, says no: no fix is offered there). Default: true.
    fn fixes(&self) -> bool {
        true
    }
    /// Types `text` at the caret, as typing would (so that Undo takes it out).
    fn insert(&mut self, text: &str) -> bool;
    /// Puts `word` in place of the bytes `start..end` of `before + picked + after` of `b`, as one change that can be undone, and leaves
    /// the caret where it was in relation to the text after it.
    fn replace(&mut self, b: &BoxState, start: usize, end: usize, word: &str) -> bool;
    /// Holds the shortcut of "Improve the last sentence" (`Some`), or lets it go (`None`): the loop says `Some` only while a box that suggestions
    /// show in has the focus and whole sentences are on, so the chord works nowhere else. Pressed, it is swallowed and [`Event::Improve`] comes. Called
    /// only when it changes. A system that has no way to hold a shortcut leaves it (the tray item still works).
    fn improve_chord(&mut self, _chord: Option<&crate::chord::Chord>) {}
    /// Draws what shows; [`Shown::default`] hides it all.
    fn show(&mut self, v: &Shown);
    /// [`System::show`] for what was worked out from a box read when [`System::key_serial`] was `serial`: a system that sees a key that changes the text pass between that read and this
    /// call (the loop and the keys are different threads) draws nothing of a suggestion and says false, and the loop works it out again. The default draws it.
    fn show_for(&mut self, v: &Shown, _serial: u64) -> bool {
        self.show(v);
        true
    }
    /// The hotkeys held now: `&[]` releases them all. Called only when the set changes.
    fn arm(&mut self, keys: &[Key]);
    /// The characters that would take back the space just added after a word that Tab put in (`chars`; "" for none), for the box the loop read as
    /// `before` + `after`. A system that sees the keys before the program (the Linux input method) may take the space back itself as it
    /// commits one of them (the program's text may be behind the keys, so a deletion made afterwards could hit the wrong characters), and the
    /// loop then reads the box with the space gone. Called only when it changes. Default: nothing (the loop takes the space back).
    fn take_back(&mut self, _chars: &str, _before: &str, _after: &str) {}
    /// Types the key into the program (added: it was held as a hotkey and swallowed, and the loop found it was not for the suggestion).
    /// The system releases its own hotkey while it types, so that the key does not come back as [`Event::Key`].
    fn pass(&mut self, key: Key);
    /// Whether the permission to read boxes is given (macOS: Accessibility; elsewhere always true).
    fn permission(&self) -> bool;
    /// Asks for the permission (the system's own prompt).
    fn ask_permission(&mut self);
    /// Whether the loop wants suggestions in the program with the focus now (added): `false` while paused, off, without the permission, quiet for a
    /// screen reader, or while the program with the focus is left out (the person's list, what comes with the app, a claimed program). Called when it
    /// changes, and with `true` first. A system that has switched something on in a program to be able to read it (macOS: Chromium's accessibility mode)
    /// takes it off again on `false` and on [`System::stop`], and puts it on only while `true`.
    fn wanted(&mut self, _on: bool) {}
    /// Whether the text around the box is read at all (the setting `text_around`): told at the start and whenever it changes. A system that
    /// reads it reads nothing around a box while it is off.
    fn text_around(&mut self, _on: bool) {}
    /// The app ends: release everything (added; the loop has hidden and disarmed already).
    fn stop(&mut self) {}
    /// Whether a screen reader runs (VoiceOver, Narrator, NVDA, JAWS, Orca…), as the system says. Cheap: the loop asks at its start, at
    /// every [`Event::Focus`] and every 2 s while anything could show, from its own thread. A system that cannot tell says `false`.
    fn screen_reader(&self) -> bool {
        false
    }
    /// Has the screen reader say `text` after what it is saying now (politely: it is never cut off). Called from the loop's thread; a
    /// system whose API wants another thread hands it over. Only called while a screen reader runs and the person turned
    /// `with_screen_reader` on.
    fn announce(&mut self, _text: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chip(text: &str, changed: &[(usize, usize)]) -> SentenceChip {
        SentenceChip {
            text: text.into(),
            changed: changed.iter().map(|(start, end)| Span { start: *start, end: *end }).collect(),
            span: Span { start: 0, end: text.len() },
            with: text.into(),
            improve: false,
        }
    }

    #[test]
    fn a_sentence_that_fits_is_shown_whole_with_its_changed_words() {
        let c = chip("I definitely received the letter.", &[(2, 12), (13, 21)]);
        let e = c.excerpt(90);
        assert_eq!(e.iter().map(|(t, _)| t.as_str()).collect::<String>(), "I definitely received the letter.");
        assert_eq!(e.iter().filter(|(_, c)| *c).map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["definitely", "received"]);
    }

    #[test]
    fn a_long_sentence_is_cut_around_its_changes_on_whole_words() {
        let text = format!("{} the wrong word here {}", "lorem ipsum dolor sit amet".repeat(8), "consectetur adipiscing elit ".repeat(8));
        let at = text.find("wrong").unwrap();
        let c = chip(&text, &[(at, at + 5)]);
        let e = c.excerpt(80);
        let shown: String = e.iter().map(|(t, _)| t.as_str()).collect();
        assert!(shown.starts_with("… ") && shown.ends_with(" …"), "{shown}");
        assert!(shown.chars().count() <= 80 + 4, "{shown}");
        assert_eq!(e.iter().filter(|(_, c)| *c).map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["wrong"]);
        // A change at the very start has no ellipsis before it; characters that are wider than a byte are cut at their boundaries.
        let wide = format!("Ünïcödé wörds {}", "ünïcödé ".repeat(30));
        let e = chip(&wide, &[(0, 8)]).excerpt(40);
        assert!(!e[0].0.starts_with('…') && e[0].1);
    }

    #[test]
    fn a_change_that_the_window_leaves_out_is_not_marked() {
        let text = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon";
        let c = chip(text, &[(0, 5), (text.len() - 7, text.len())]);
        let e = c.excerpt(30);
        assert_eq!(e.iter().filter(|(_, c)| *c).map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["alpha"]);
    }
}
