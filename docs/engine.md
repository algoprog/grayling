# The engine (crates/grayling)

A port of the Python engine of Hydor's word suggestions (`hydor_suggest`), module by module. It must give the Python engine's
numbers for the same inputs: the same words, the same decisions, confidences within `1e-4` of each other (relative), and
probabilities within `1e-5`. `tests/golden/` holds the reference numbers on tiny random models (`tools/golden/make.py` makes
them); `dev/real/` (not in git) holds them for the real models (`tools/golden/real.py`).

| Rust | Python | What |
|---|---|---|
| `api.rs` | `worker.py` (the protocol) | requests and answers |
| `rows.rs` | | `Row`, `Rows` (`row`, and `rows` for several paths made together, `cached`, `cached_paths`), `Cancel`, small helpers |
| `text.rs` | | Python's string rules that the port relies on (`str.isspace`, `rstrip`, categories, NFC) |
| `vocab.rs` | `vocab.py` | the small model's ids, prefixes, the cut of a typed text, `spread` |
| `tokbytes.rs` | `tokbytes.py` | the bytes of every token; `PrefixIndex` |
| `decode.rs` | `decode.py` | constrained greedy decoding; `marginal` (the whole-word confidence) |
| `infill.rs` | `infill.py` | a word inside a text |
| `config.rs` | `config.py` | `SlmConfig` and a release's `config.json` |
| `simd.rs` | | vector kernels with run-time dispatch |
| `slm.rs` | `model.py`, `graph.py`, `ort_slm.py`, `SlmRunner` of `engine.py` | the small model |
| `mix.rs` | `mix.py` | gate, switch, mixing |
| `lid.rs` | `lid.py` | the language guess |
| `cache.rs` | `cache.py` | the session cache |
| `llm.rs` | `llm.py` | the language model's client |
| `chars.rs` | `chars.py` | letters and edit distances |
| `fixes.rs` | `fixes.py` | words typed wrong |
| `words.rs` | | the word list: lists by language, the words that begin with some letters, the choice among them (`pick`), its options (`WordsOptions`) |
| `correct/` | `ft/edit_gate.py`, `ft/sgate.py` (the research) | whole-sentence correction: `diff.rs` (difflib's `SequenceMatcher`), `vocab.rs` (the word list, without the listed misspellings), `gate.rs` (the guard, edit kinds and confidences, the per-edit and hybrid rules), `mod.rs` (the prompt, the gate file and the pinned sentence gate `data/correct-gate.json`, `Corrector`) |
| `engine.rs` | `engine.py` | `Engine`: load, suggest, session, correct |

## Signatures

The public surface of each module, abridged (the code is the reference; keep these names and types stable, other crates and the Python and Node bindings use them).

```rust
// text.rs
pub fn is_space(c: char) -> bool;              // Python's str.isspace() of one character: char::is_whitespace() plus U+001C..U+001F
pub fn rstrip(s: &str) -> &str;                // str.rstrip()
pub fn lstrip(s: &str) -> &str;
pub fn nfc(s: &str) -> String;                 // unicodedata.normalize('NFC')
pub fn is_nfc(s: &str) -> bool;
pub fn is_letter(c: char) -> bool;             // category L*
pub fn is_mark(c: char) -> bool;               // category M*
pub fn is_number(c: char) -> bool;             // category N*
pub fn is_alnum(c: char) -> bool;              // str.isalnum() of one character, as \w without the underscore
pub fn utf16_len(s: &str) -> usize;
pub fn lower_first(c: char) -> char;           // c.lower()[:1]

// vocab.rs
pub const UNK: u32 = 0; pub const BOS: u32 = 1; pub const EOS: u32 = 2; pub const AGENT: u32 = 3; pub const USER: u32 = 4; pub const DOC: u32 = 5;
pub const NSPEC: u32 = 6; pub const SPECIALS: [&str; 6]; pub const NEVER_PREDICT: [u32; 4]; pub const MAX_CTX_TOKENS: usize = 256;
pub fn to_slm(ids: &[u32]) -> Vec<u32>;
pub fn prefix_from_ids(surface: Surface, agent: &[u32], user: &[u32], doc: &[u32], max_ctx: usize) -> Vec<u32>;   // given in the small model's ids
pub fn build_prefix(agent: &str, user: &str, doc: &str) -> String;
pub fn last_words(text: &str, n: i64) -> &str;
pub fn split_typed(text: &str) -> (&str, &str);
pub fn spread(logp: &[f32], eos: Option<u32>) -> (Row, f64);          // (probabilities over the language model's ids, P(<unk>))

// tokbytes.rs
pub struct TokenBytes;                                                // one arena and offsets, not a Vec per token
impl TokenBytes { pub fn from_tokenizer(tok: &tokenizers::Tokenizer, n_vocab: usize) -> Self; pub fn len(&self) -> usize; pub fn get(&self, id: u32) -> Option<&[u8]>; }
pub fn end_token_ids(tok: &tokenizers::Tokenizer, n_vocab: usize) -> Vec<u32>;
pub fn starts_with_whitespace(b: &[u8]) -> bool;
pub struct PrefixIndex { pub tb: TokenBytes, pub sorted_ids: Vec<u32>, pub ws_only: Vec<bool>, pub ends_word: Vec<bool>, pub ends_ids: Vec<u32>, pub end_ids: Vec<u32>, pub max_len: usize, /* .. */ }
impl PrefixIndex {
    pub fn new(tb: TokenBytes, end_ids: Vec<u32>) -> Self;
    pub fn range_for(&self, r: &[u8]) -> std::ops::Range<usize>;      // into sorted_ids
    pub fn by_bytes(&self, b: &[u8]) -> &[u32];                       // the ids whose bytes are exactly b (a slice of sorted_ids: no map)
    pub fn allowed(&self, r: &[u8]) -> Arc<[u32]>;
    pub fn step_allowed(&self, r: &[u8], started: bool) -> Arc<[u32]>;
    pub fn closing(&self, stem: &[u8]) -> Vec<u32>;                   // built when first asked for
}

// decode.rs
pub const MAX_TOKENS: usize = 8; pub const MARG_BUDGET: usize = 8; pub const MARG_MIN_MASS: f64 = 0.002;
pub struct Decoded { pub produced: Vec<u8>, pub conf: f64, pub ended: bool, pub path: Vec<u32>, pub tokens: usize, pub eot: bool }
pub fn decode(rows: &mut dyn Rows, index: &PrefixIndex, r: &[u8], path: &[u32], max_tokens: usize, cancel: Option<Cancel>) -> Result<Decoded>;
pub struct Marg { pub theta: Option<f64>, pub budget: usize, pub min_mass: f64, pub max_tokens: usize }
pub fn marginal(rows: &mut dyn Rows, index: &PrefixIndex, d: &Decoded, r: &[u8], path: &[u32], m: &Marg, cancel: Option<Cancel>) -> Result<f64>;
pub fn spelled_many(rows, index, ts: &[&[u8]], r, m, known, cancel, stop) -> Result<Vec<Spelled>>;   // the chances of given words over their spellings, their rows made together (Rows::rows)
pub fn first_step_bound(rows, index, t, r) -> Result<f64>;                                          // the most a word can have, from the first row
pub fn text_after(produced: &[u8], r: &[u8]) -> String;
pub fn next_word_text(produced: &[u8]) -> String;

// infill.rs
pub struct Word { pub text: Vec<u8>, pub chance: f64, pub path: Vec<u32>, pub top: f64 }
pub fn nbest(rows: &mut dyn Rows, index: &PrefixIndex, r: &[u8], max_rows: usize, cancel: Option<Cancel>) -> Result<Vec<Word>>;
pub fn fitting(words: Vec<Word>, rows: &mut dyn Rows, after_ids: &[u32], directly: f64) -> Result<Vec<(Word, f64)>>;

// config.rs
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)] pub struct SlmConfig { .. }   // the fields of config.py, its defaults, unknown fields ignored
pub enum Kind { Conv, Full, Sliding }
impl SlmConfig { pub fn head_dim(&self) -> usize; pub fn rot_dim(&self) -> usize; pub fn layer_types(&self) -> Vec<Kind>; }

// slm.rs
pub struct Slm;                                                       // Send + Sync; the weights are mapped from the file ("native") or owned
impl Slm {
    pub fn load(cfg: &SlmConfig, weights: &Path, threads: usize) -> Result<Slm>;            // ("native")
    pub fn from_bytes(cfg: &SlmConfig, weights: Vec<u8>, threads: usize) -> Result<Slm>;
    pub fn config(&self) -> &SlmConfig;
    pub fn init_state(&self) -> State;
    pub fn last_logits(&self, ids: &[u32], state: Option<&State>) -> Result<(Vec<f32>, State)>;   // the specials never predicted at -inf
    pub fn last_logprobs(&self, ids: &[u32], state: Option<&State>) -> Result<(Vec<f32>, State)>; // their log-softmax
    pub fn step_many(&self, toks: &[u32], states: &[&State]) -> Result<Vec<(Arc<[f32]>, State)>>;  // one token after each of several states: the weights are read once for a few (examples/bench_batch.rs)
}
#[derive(Clone)] pub struct State;                                    // never changed in place; cheap to clone
pub fn log_softmax(row: &mut [f32]);
pub struct SlmRunner { pub ids: Vec<u32>, pub fed: usize, .. }        // engine.py SlmRunner
impl SlmRunner {
    pub fn new(model: Arc<Slm>) -> Self;
    pub fn prepare(&mut self, ids: &[u32]) -> Result<()>;
    pub fn at(&mut self, ids: &[u32]) -> Result<SlmRunner>;
    pub fn logprobs(&mut self, path: &[u32]) -> Result<Arc<[f32]>>;   // path in the small model's ids; the steps stay while the context does (at most 24)
    pub fn logprobs_many(&mut self, paths: &[Vec<u32>]) -> Result<Vec<Arc<[f32]>>>;   // the steps they need made together, a depth at a time
}

// mix.rs
pub struct Gate; pub struct Switch;
pub fn gate_features(p_llm: &[f32], p_slm: &[f32], unk: f64, position: usize, word_start: f64) -> [f64; 7];
impl Gate { pub fn load(path: &Path) -> Result<Gate>; pub fn from_json(s: &str) -> Result<Gate>; pub fn lam(&self, f: &[f64; 7]) -> f64; }
pub fn linear(p_llm: &[f32], p_slm: &[f32], lam: f64) -> Row;
impl Switch { pub fn load(path: &Path) -> Result<Switch>; pub fn from_json(s: &str) -> Result<Switch>; pub fn choice(&self, lang: Option<&str>) -> Plan; }   // Plan::Llm or Plan::Mix; Default: mix for all

// lid.rs
pub struct Lid { pub languages: Vec<String>, .. }
pub struct Guess { pub lang: Option<String>, pub posterior: f64, pub tokens: usize }
impl Lid { pub fn load(folder: &Path) -> Result<Option<Lid>>; pub fn from_parts(json: &str, bin: &[u8]) -> Result<Lid>; pub fn scores(&self, ids: &[u32]) -> Vec<f64>; pub fn guess(&self, ids: &[u32]) -> Guess; }
pub fn mostly_letters(text: &str) -> bool;

// cache.rs
#[derive(Clone, Copy)] pub struct CacheFit { pub a: f64, pub b: f64, pub c: f64 }
impl CacheFit { pub fn mu(&self, n: f64, seen: bool) -> f64; }
pub fn default_fit(plan: Plan) -> CacheFit;
pub struct CacheBase; #[derive(Clone)] pub struct CacheState;         // clone is fork()
impl CacheState { pub fn add(&mut self, h: u32, w: u32); pub fn add_sequence(&mut self, seq: &[u32]); pub fn bos(&self) -> u32; pub fn n(&self) -> u64; pub fn seen(&self, h: u32, own: u64) -> bool;
                  pub fn row(&self, h: u32) -> (Vec<u32>, Vec<f64>); pub fn mix(&self, p: &Row, history: Option<u32>, typed: bool, fit: CacheFit) -> Row; }
pub struct SessionCaches;
impl SessionCaches { pub fn new(v: u32, size: usize) -> Self; pub fn set(&mut self, session: &str, seqs: &[Vec<u32>]); pub fn state(&mut self, session: Option<&str>, extras: &[Vec<u32>], extra_key: u64) -> CacheState; }

// llm.rs
pub trait LargeModel: Send {
    fn top_logprobs(&mut self, prompt: &[u32]) -> Result<Vec<(u32, f32)>>;
    /// The adapter's greedy answer to a text prompt, with its tokens' log-probabilities (`Error::LlmUnavailable` by default); `stop` is asked every 15 ms.
    fn complete(&mut self, prompt: &str, n_predict: u32, stop: Option<&dyn Fn() -> bool>) -> Result<correct::Completion>;
}
pub fn cut_prompt(ids: &[u32]) -> &[u32];
pub fn dense_from_top(top: &[(u32, f32)], v: usize, tail: Option<&[f32]>) -> Row;
pub struct LlamaClient;                                               // ("native") llama-server over HTTP/1.1 on a kept-alive TcpStream, std only
impl LlamaClient { pub fn new(url: &str, k: usize, timeout: Duration) -> Result<LlamaClient>; pub fn with_adapter(self, adapter: bool) -> LlamaClient; }
// with the adapter every request carries "lora": [{"id": 0, "scale": 0}] (suggestions, slot 0) or scale 1 (complete, slot 1, its own short-lived connection)

// chars.rs
pub const MAX_CHARS: usize = 16;
pub enum Begin { Word, GoesOn }                                       // STARTS, GOES_ON
pub struct CharTable;                                                 // chars(id) -> &[u32] code points, length(id)
impl CharTable { pub fn new(tb: &TokenBytes) -> Self; pub fn chars(&self, id: u32) -> &[char]; pub fn words(&self, k: Begin, typed: &[char]) -> Vec<u32>; pub fn beginnings(..) -> Vec<u32>; pub fn longer(..) -> Vec<u32>; }
pub fn base_char(c: char) -> char; pub fn near_keys(a: char, b: char) -> bool; pub fn is_word_char(c: char) -> bool; pub fn letters_mask(s: &[char]) -> u64;
pub struct TypedWord; pub struct Aligned { pub row: Vec<f64>, pub before: Option<Vec<f64>>, pub last: i64 }
pub struct Advanced { pub row: Vec<f64>, pub before: Vec<f64>, pub last: i64, pub reached: f64 }
pub fn advance(w: &mut TypedWord, at: &Aligned, chars: &[char], reach: bool) -> Advanced;   // one token at a time

// fixes.rs
pub struct Target { pub start: usize /* bytes into `before` */, pub typed: String, pub lead: String, pub tail: String, pub open: bool, pub plain: bool, pub name: bool }
pub struct Fix { pub word: String, pub conf: f64 }
pub fn word_at(before: &str, after: &str, apart: bool, typing: bool) -> Option<Target>;
pub fn worth(t: &Target, before: &str) -> bool;
pub fn known(word: &str, others: &[&str], own: &[&str]) -> bool;
pub struct Scorer; impl Scorer { pub fn bundled() -> Scorer; /* typo.json and misspellings.json with include_str! */ }
pub struct Words<'a> { pub table: &'a CharTable, pub index: &'a PrefixIndex, pub encode: &'a mut dyn FnMut(&str) -> Vec<u32>, pub scorer: &'a Scorer, pub cancel: Option<Cancel<'a>>, pub lang: Option<&'a str> }
pub fn check_word(small: &mut dyn Rows, large: Option<&mut dyn Rows>, w: &mut Words, t: &Target) -> Result<Option<Fix>>;
pub fn check_open(small: &mut dyn Rows, large: Option<&mut dyn Rows>, w: &mut Words, t: &Target) -> Result<Option<Fix>>;

// words.rs
pub struct WordList; impl WordList { pub fn open(path: &Path) -> Result<WordList>; pub fn from_bytes(b: Vec<u8>) -> Result<WordList>; pub fn lang(&mut self, code: &str) -> Result<Option<Arc<Lang>>>; }
pub struct WordsOptions { pub min_prefix: usize, pub m: usize, pub lam: f64, pub weigh: usize, pub budget: usize, pub cap_ms: f64, pub cap_ratio: f64 }   // Request.words
impl Lang { pub fn beginning(&self, lower_prefix: &str, m: usize) -> Begin; pub fn frequency(&self, key: &str) -> Option<f64>; }
pub fn pick(rows, index, r, typed_at, lang, begin, own, o, marg, cancel, stop) -> Result<Option<Picked>>;   // ln P + lam ln f over the listed words and the decoded one

// engine.rs
pub struct Engine;                                                    // Send; one request at a time
impl Engine {
    pub fn new() -> Engine;
    /// ("native") Everything is built before anything is swapped in: a load that fails leaves the engine as it was. A model already
    /// loaded is kept when its file is the same (path, size, time, threads, configuration); a broken personal model never stops the
    /// published one (`Loaded::personal_error`). `calibration`: the app's points added to the release's own table (`with_points`);
    /// `calibration_marg`: with `WordConf::Marg` (the default) the app's table REPLACES the release's.
    pub fn load(&mut self, model_dir: &Path, personal_dir: Option<&Path>, llm: Option<Box<dyn LargeModel>>, options: &LoadOptions,
                calibration: Option<&Calibration>, calibration_marg: Option<&Calibration>) -> Result<Loaded>;
    /// The same from the release's files handed in by name (`config.json`, `tokenizer.json`, `gate.json`, `switch.json`,
    /// `calibration.json`, `cache.json`, `lid.json`, `lid.bin`, `model.safetensors`; the personal model's `config.json`, `meta.json`,
    /// `gate.json`, `model.safetensors`): a web page loads it so (`--features wasm`).
    pub fn load_bytes(&mut self, files: Files, personal: Option<Files>, llm: Option<Box<dyn LargeModel>>, options: &LoadOptions,
                      calibration: Option<&Calibration>, calibration_marg: Option<&Calibration>) -> Result<Loaded>;
    pub fn set_llm(&mut self, llm: Option<Box<dyn LargeModel>>);      // the language model came up, or went; no load
    pub fn load_word_list(&mut self, path: Option<&Path>) -> Result<()>;
    pub fn forget_rows(&mut self);                                    // the rows kept for the next request of the same context (tests, measurements)   // words.bin (training/scripts/build_wordlist.py); None takes it away
    pub fn suggest(&mut self, req: &Request, cancel: Option<Cancel>) -> Result<Answer>;
    pub fn session(&mut self, session: &str, texts: &[String], own: Option<&[bool]>);
    pub fn set_corrector(&mut self, c: Option<correct::Corrector>);   // the gate and word list of whole-sentence correction (kept across load)
    pub fn correct(&mut self, req: &correct::CorrectRequest, stop: Option<&dyn Fn() -> bool>) -> Result<correct::Correction>;   // docs/suggestions.md, "Whole sentences"
    pub fn is_loaded(&self) -> bool;
    pub fn requests(&self) -> u64;
    pub fn percentile(&self, q: f64) -> Option<f64>;                  // ms, over the last 500 requests
    pub fn encode(&mut self, text: &str) -> Result<Vec<u32>>;         // Qwen ids, remembered (4096 texts, 2,000,000 characters)
    pub fn llm_error(&self) -> Option<&str>;                          // why the language model is left alone / failed last
    pub fn last_fix_error(&self) -> Option<&str>;                     // why the last check of a word typed wrong failed
    pub fn set_clock(&mut self, clock: impl Fn() -> f64 + Send + Sync + 'static);   // seconds: the 30 s back-off of the language model
    pub fn set_timer(&mut self, timer: impl Fn() -> f64 + Send + Sync + 'static);   // seconds: the answer's `ms` (a web page sets its own)
    pub fn calibration(&self) -> &Calibration;                        // the thresholds in use
}
pub fn theta_for(calibration: &Calibration, plan: &str, precision: f64) -> f64;
pub fn with_points(calibration: &Calibration, extra: Option<&Calibration>) -> Calibration;
```

## Rules

- No `unsafe` outside `simd.rs` and `slm.rs`. No panics on bad input: a `Result`, or the Python code's own fallback.
- Positions in text are byte offsets in Rust; what Python counts in characters is counted in `char`s where a number is compared (word lengths,
  the last 600 characters of a text…).
- Python's float is f64; NumPy's rows are f32; sums of rows are f64. `np.argmax` takes the first of equal values.
- Comments say why, in plain sentences; keep the Python module's explanations that still hold.
- `cargo fmt` and `cargo clippy --all-targets -- -D warnings` are clean; `cargo test -p grayling` passes.
