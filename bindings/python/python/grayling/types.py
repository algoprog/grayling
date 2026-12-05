"""The shapes of what goes in and out: the same JSON as the engine's (`crates/grayling/src/api.rs`, `docs/protocol.md`), as typed dicts.

Nothing here is needed at run time; type checkers read it.
"""

from typing import Dict, List, Literal, Optional, TypedDict

Surface = Literal["chat", "doc", "text"]
Plan = Literal["mix", "llm", "slm"]


class WordsOptions(TypedDict, total=False):
    """Choose the word among the listed words that begin with the typed letters (needs `Engine.load(..., words=FILE)`)."""

    #: Used when at least this many letters of the word are typed (2).
    min_prefix: int
    #: How many of the commonest listed words that begin with them are weighed (20).
    m: int
    #: The weight of the word's share of the listed frequency beside the models' chance: log P + lam * log f (0.25).
    lam: float
    #: At most this many words are read in full by the models (4), and the rows their other spellings may cost (0).
    weigh: int
    budget: int


class Request(TypedDict, total=False):
    """What is wanted. Only `text` is needed."""

    surface: Surface
    #: The text before the caret.
    text: str
    #: Chat: the message being answered, and the person's message before it.
    reply: Optional[str]
    prev: Optional[str]
    #: Doc: the text before the caret's paragraph.
    doc: Optional[str]
    #: Chat: the session whose earlier texts feed the cache (`Engine.session`).
    session: Optional[str]
    #: The text after the caret, when something stands there.
    after: Optional[str]
    #: The letters right after the caret are another word.
    apart: bool
    #: "all" (the word and the fix) or "fix" (the fix alone).
    want: Literal["all", "fix"]
    #: Look for a word typed wrong at the caret or just before it.
    fix: bool
    #: The share of shown suggestions meant to be right: 0.2 shows more, 0.5 fewer and surer ones.
    precision: Optional[float]
    next: Optional[bool]
    cache: Optional[bool]
    switch: Optional[bool]
    typed_words: Optional[int]
    context_words: Optional[int]
    #: Thresholds fitted to the person's writing, by plan.
    theta: Optional[Dict[str, float]]
    #: Choose among the words of a loaded word list (off when left out).
    words: Optional[WordsOptions]
    #: A text box (Client only): a newer request of the same tab drops the one before.
    tab: Optional[str]


class FixAnswer(TypedDict, total=False):
    #: Where the typed word begins: how many UTF-16 units before the caret.
    back: int
    typed: str
    word: str
    conf: float
    open: bool


class Millis(TypedDict):
    total: float
    llm: float
    slm: float


class CorrectEdit(TypedDict):
    """One change to the request's text: the characters `start..end` (counted in characters; `end` excluded) become `replacement`."""

    start: int
    end: int
    replacement: str
    #: "case", "punct", "slip_nonword", "slip_word", "word_ins", "word_del" or "other".
    kind: str


class Correction(TypedDict, total=False):
    """`Client.correct`: `text` is the sentence with every edit applied (fix), or the rewrite (improve); `edits` are for the text asked about."""

    text: str
    edits: List[CorrectEdit]
    ms: Millis


class CorrectRequest(TypedDict, total=False):
    #: The sentence the person has just finished (at most 400 characters).
    text: str
    #: The text before it in the box, as context (not used yet).
    before: str
    #: "fix" (the default) or "improve".
    mode: Literal["fix", "improve"]
    #: The sentence's language when known ("en", "el", "de-AT"): a language the model was not trained on gets none.
    lang: str
    #: A text box: a newer request of the same tab drops the one before.
    tab: str


class Answer(TypedDict, total=False):
    """A suggestion. `word` is what to add to the word being typed (empty when it is complete), `next` the word after it."""

    word: str
    next: str
    #: The chance that `word` is right, and that `next` is, given `word`.
    conf: float
    conf_next: float
    #: The chance it needs to be shown.
    theta: float
    show: bool
    show_next: bool
    plan: Plan
    #: The language guessed (a FLORES code such as "eng_Latn"), when it was sure.
    lang: str
    #: "base" or "personal": the small model that answered.
    model: str
    fix: FixAnswer
    rows: int
    ms: Millis


class Loaded(TypedDict, total=False):
    model: str
    languages: Dict[str, int]
    personal_error: str
