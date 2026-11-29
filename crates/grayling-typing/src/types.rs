//! What is said between a text box's rules and the engine: the request, the answer, the counts. A port of `shared/suggest.ts`
//! (only what the rules use). The JSON of each is the same as the TypeScript one, so an answer from the engine host reads as is.

use serde::{Deserialize, Serialize};

/// Where a suggestion is asked for: a message to an agent, a document, or any other text box.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Surface {
    Chat,
    Doc,
    #[default]
    Text,
}

/// What a request wants: the word at the caret and a fix (`All`, what it is when left out), or a fix alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Want {
    All,
    Fix,
}

/// What the engine is asked, as the engine host reads it. Fields that are not there are left out of the JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub surface: Surface,
    /// The text before the caret (at most its last [`crate::logic::MAX_CHARS`] characters).
    pub text: String,
    /// chat: the agent's last reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// chat: the person's previous message in this session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev: Option<String>,
    /// doc: the document's text before the caret's paragraph.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// chat: the session's key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// This client's id: a new request cancels its one before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    /// The text after the caret (its first [`crate::logic::AFTER_MAX`] characters), when something stands there on the caret's line, or
    /// the caret is in a word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// The letters right after the caret begin another word (one is being put in before it).
    #[serde(default, skip_serializing_if = "is_false")]
    pub apart: bool,
    /// `None` is `All`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub want: Option<Want>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Which models made a suggestion: both (`Mix`), Qwen3.5 alone (`Llm`), or the small model alone (`Slm`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plan {
    Mix,
    Llm,
    Slm,
}

/// The plans, in the order their counts are kept.
pub const PLANS: [Plan; 3] = [Plan::Mix, Plan::Llm, Plan::Slm];

/// A word typed wrong, and the right one: the word at the caret, or the one before it when the caret is past its end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fix {
    /// Where the word begins: how many characters (UTF-16 units, as the engine counts them) before the caret.
    pub back: i64,
    /// The word as it stands in the text, with its letters after the caret when the caret is inside it.
    pub typed: String,
    /// The word to put in its place.
    pub word: String,
    /// How sure (0..1).
    pub conf: f64,
    /// The word is still being typed, so `word` guesses its end too.
    #[serde(default, skip_serializing_if = "is_false")]
    pub open: bool,
}

/// The engine's answer. With `show` false it is not shown, but `word` and `conf` still say what was guessed (it is judged unseen).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    /// The rest of the word being typed ('' when the word is complete).
    #[serde(default)]
    pub word: String,
    /// The word after it, with its leading space ('' when none).
    #[serde(default)]
    pub next: String,
    /// The chance that `word` is right (0..1), and that `next` is, given `word`.
    #[serde(default)]
    pub conf: f64,
    #[serde(default)]
    pub conf_next: f64,
    /// Whether to show `word`, and `next` after it.
    #[serde(default)]
    pub show: bool,
    #[serde(default)]
    pub show_next: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<f64>,
    /// A word typed wrong: not there when there is none, or it is not sure enough.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
}

/// The statuses of the engine in which suggestions may show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Off,
    Waiting,
    SettingUp,
    Starting,
    Ready,
    Failed,
}

/// Which kinds of place suggestions are on in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Where {
    pub chat: bool,
    pub docs: bool,
    pub notes: bool,
    pub other: bool,
}

impl Where {
    /// Every place on.
    pub const ALL: Where = Where { chat: true, docs: true, notes: true, other: true };
}

/// What suggestions did, as counts only (never any text). `shown`: suggestions shown (the next word becoming the grey word is a new
/// one). `taken`: inserted with Tab or → (→ takes the word and the next: two). `typed_through`: the person typed the whole grey word.
/// Right is taken + typed_through; `wrong`: something else was typed while it showed (a different letter, Backspace). `saved`: for each
/// Tab or →, the characters inserted minus the key pressed. `typed_chars`: what was typed in boxes where suggestions are on (never what
/// Tab inserted). The `mid` ones are the same for suggestions shown inside a text, and the `fix` ones are the words typed wrong: shown
/// with the right one, taken (Tab or a tap), and kept as typed (Esc or ×).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub shown: u64,
    pub taken: u64,
    pub typed_through: u64,
    pub wrong: u64,
    pub saved: u64,
    pub typed_chars: u64,
    pub mid_shown: u64,
    pub mid_taken: u64,
    pub mid_through: u64,
    pub mid_wrong: u64,
    pub mid_saved: u64,
    pub fix_shown: u64,
    pub fix_taken: u64,
    pub fix_kept: u64,
}

/// The number of counts.
pub const COUNT_KEYS: usize = 14;

impl Counts {
    /// The counts as a list, in the order of the fields.
    pub fn to_array(&self) -> [u64; COUNT_KEYS] {
        [
            self.shown,
            self.taken,
            self.typed_through,
            self.wrong,
            self.saved,
            self.typed_chars,
            self.mid_shown,
            self.mid_taken,
            self.mid_through,
            self.mid_wrong,
            self.mid_saved,
            self.fix_shown,
            self.fix_taken,
            self.fix_kept,
        ]
    }

    /// The counts from a list in the order of the fields.
    pub fn from_array(a: [u64; COUNT_KEYS]) -> Counts {
        Counts {
            shown: a[0],
            taken: a[1],
            typed_through: a[2],
            wrong: a[3],
            saved: a[4],
            typed_chars: a[5],
            mid_shown: a[6],
            mid_taken: a[7],
            mid_through: a[8],
            mid_wrong: a[9],
            mid_saved: a[10],
            fix_shown: a[11],
            fix_taken: a[12],
            fix_kept: a[13],
        }
    }
}

/// The most words kept as typed (Esc on a fix): the oldest go.
pub const KEPT_MAX: usize = 500;

/// The most one batch of usage may add to each count.
pub const USAGE_CAP: u64 = 5000;

/// The bins of how sure a guess was (conf 0..1, each 1/40 wide) that judged guesses are counted in.
pub const BINS: usize = 40;

/// Judged guesses of one plan by how sure they were: how many there were in each bin, and how many of them were right.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bins {
    pub right: Vec<u64>,
    pub total: Vec<u64>,
}

impl Default for Bins {
    fn default() -> Self {
        Bins { right: vec![0; BINS], total: vec![0; BINS] }
    }
}

/// Guesses judged against what the person then typed, as counts per plan (never any text).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judged {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix: Option<Bins>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub llm: Option<Bins>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slm: Option<Bins>,
}

impl Judged {
    /// The bins of a plan, when any guess of it was judged.
    pub fn get(&self, plan: Plan) -> Option<&Bins> {
        match plan {
            Plan::Mix => self.mix.as_ref(),
            Plan::Llm => self.llm.as_ref(),
            Plan::Slm => self.slm.as_ref(),
        }
    }

    /// The bins of a plan, made when there are none.
    pub fn bins_mut(&mut self, plan: Plan) -> &mut Bins {
        let slot = match plan {
            Plan::Mix => &mut self.mix,
            Plan::Llm => &mut self.llm,
            Plan::Slm => &mut self.slm,
        };
        slot.get_or_insert_with(Bins::default)
    }
}
