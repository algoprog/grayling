//! The engine: loads a release folder (and the personal model beside it) and answers suggest requests.
//!
//! A request is cut into the context and R (the word being typed with the whitespace before it); the language model and one of the
//! small models read the context (the published one, or the personal one: both are loaded, see [`Engine::pick_slot`]); the plan (mix,
//! llm or slm) decides which distribution the word is decoded from; the decoded word and its confidence are compared with the threshold
//! for the asked precision. With text after the caret the word is chosen to fit before it (infill.rs), and the word just typed is
//! checked for a slip (fixes.rs). The confidence is the word's chance over all its spellings (load option `word_conf` "marg",
//! `decode::marginal`) or along the decoded tokens alone ("greedy"); the two have thresholds of their own.
//!
//! A port of `engine.py`. What is different on purpose: the language model comes in as a [`LargeModel`] (the host builds its client),
//! a request for the language model alone does not read its context through the small model (the rows would never be used), and a
//! fix that fails is not printed but kept in [`Engine::last_fix_error`].

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

use tokenizers::Tokenizer;

use crate::api::{Answer, Calibration, FixAnswer, LoadOptions, Loaded, Millis, Plan, Request, Surface, Want, WordConf};
use crate::cache::{CacheFit, CacheState, SessionCaches, default_fit};
use crate::chars::CharTable;
use crate::config::SlmConfig;
use crate::decode::{Decoded, Marg, decode, marginal, next_word_text, text_after};
use crate::fixes::{self, Fix, Scorer, Target, Words};
use crate::infill;
use crate::lid::{Lid, mostly_letters};
use crate::llm::{LargeModel, dense_from_top};
use crate::mix::{Gate, Switch, gate_features, linear};
use crate::rows::{Cancel, Row, Rows};
use crate::slm::{Slm, SlmRunner};
use crate::text::{is_nfc, lstrip, nfc, rstrip, utf16_len};
use crate::tokbytes::{PrefixIndex, TokenBytes, end_token_ids};
use crate::vocab::{self, NSPEC};
use crate::words::{self, Lang, WordList, WordsOptions};
use crate::{Error, Result};

#[cfg(test)]
mod tests;

/// The release format this engine reads.
pub const FORMAT: &str = "hydor-suggest/1";
/// Seconds the language model is left alone after it failed.
pub const LLM_BACKOFF: f64 = 30.0;
/// The tokenizations the cache of token ids may hold: entries, and characters of the texts.
pub const ENC_MAX_ENTRIES: usize = 4096;
pub const ENC_MAX_CHARS: usize = 2_000_000;
/// The person's own tokens in a language from which the personal model counts as trained on it.
pub const PERSONAL_LANG_TOKENS: u64 = 2000;
/// The longest typed word (in bytes) that is answered.
pub const MAX_TYPED_BYTES: usize = 128;
/// The words looked at for a slip that are remembered.
pub const LOOKED: usize = 256;
/// A word inside a text must be at least as sure as this precision asks (it interrupts more than grey text at the end).
pub const INSIDE_PRECISION: f64 = 0.4;
/// The language model's tops kept for the next request of the same context (the paths of a word's candidates come again with the next letter).
pub const TOPS_KEPT: usize = 64;
/// The answers kept for the percentiles.
const DURATIONS: usize = 500;

// ---- thresholds ---------------------------------------------------------------------------------------------------------------------

/// The confidence threshold for a plan at the asked precision: linear between the listed precisions, clamped to the first and last. A
/// plan with no table uses the mix's; with none at all the precision itself.
pub fn theta_for(calibration: &Calibration, plan: &str, precision: f64) -> f64 {
    let table = calibration.get(plan).filter(|t| !t.is_empty()).or_else(|| calibration.get("mix"));
    let mut pts: Vec<(f64, f64)> =
        table.map(|t| t.iter().filter_map(|(k, &v)| k.trim().parse::<f64>().ok().map(|k| (k, v))).collect()).unwrap_or_default();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(&(first_x, first_y)) = pts.first() else { return precision };
    if precision <= first_x {
        return first_y;
    }
    for w in pts.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        if precision <= x1 {
            return y0 + (y1 - y0) * (precision - x0) / (x1 - x0);
        }
    }
    pts[pts.len() - 1].1
}

/// A release's calibration with the thresholds `extra` adds: points measured for that release the same way, at precisions its own table
/// does not list (the app's pin of the release). They go only into a plan the release has a table for, and never in place of a precision
/// it lists.
pub fn with_points(calibration: &Calibration, extra: Option<&Calibration>) -> Calibration {
    let mut out = calibration.clone();
    for (plan, pts) in extra.into_iter().flatten() {
        let Some(table) = out.get_mut(plan) else { continue };
        let listed: Vec<f64> = table.keys().filter_map(|k| k.trim().parse::<f64>().ok()).collect();
        for (k, &v) in pts {
            let Ok(x) = k.trim().parse::<f64>() else { continue };
            if !listed.contains(&x) {
                table.insert(k.clone(), v);
            }
        }
    }
    out
}

/// A calibration file: the plans' tables (an entry that is not a table of numbers is left out).
fn calibration_of(v: &serde_json::Value) -> Calibration {
    let mut out = Calibration::new();
    for (plan, t) in v.as_object().into_iter().flatten() {
        if let Some(t) = t.as_object() {
            out.insert(plan.clone(), t.iter().filter_map(|(k, v)| v.as_f64().map(|v| (k.clone(), v))).collect());
        }
    }
    out
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

// ---- an ordered map that forgets the least recently used ----------------------------------------------------------------------------

/// Python's `OrderedDict` as the engine uses it: a use moves an entry to the end, the front is forgotten first.
struct Lru<K, V> {
    map: HashMap<K, (V, u64)>,
    order: std::collections::BTreeMap<u64, K>,
    tick: u64,
}

impl<K: Hash + Eq + Clone, V> Lru<K, V> {
    fn new() -> Self {
        Lru { map: HashMap::new(), order: Default::default(), tick: 0 }
    }

    fn len(&self) -> usize {
        self.map.len()
    }

    fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }

    fn peek(&self, k: &K) -> Option<&V> {
        self.map.get(k).map(|e| &e.0)
    }

    /// The entry, moved to the end.
    fn get(&mut self, k: &K) -> Option<&V> {
        self.touch(k);
        self.map.get(k).map(|e| &e.0)
    }

    fn touch(&mut self, k: &K) {
        if let Some(e) = self.map.get_mut(k) {
            self.tick += 1;
            self.order.remove(&e.1);
            e.1 = self.tick;
            self.order.insert(self.tick, k.clone());
        }
    }

    /// Sets an entry and puts it last.
    fn insert(&mut self, k: K, v: V) {
        if let Some((_, t)) = self.map.remove(&k) {
            self.order.remove(&t);
        }
        self.tick += 1;
        self.order.insert(self.tick, k.clone());
        self.map.insert(k, (v, self.tick));
    }

    fn remove(&mut self, k: &K) -> Option<V> {
        let (v, t) = self.map.remove(k)?;
        self.order.remove(&t);
        Some(v)
    }

    fn pop_oldest(&mut self) -> Option<(K, V)> {
        let (_, k) = self.order.pop_first()?;
        let (v, _) = self.map.remove(&k)?;
        Some((k, v))
    }

    /// The keys, oldest first.
    fn keys(&self) -> Vec<K> {
        self.order.values().cloned().collect()
    }
}

// ---- tokens -------------------------------------------------------------------------------------------------------------------------

/// What a stamp says about a file: where it is, how big, and when it was written (a loaded model or tokenizer is kept while it is the same).
#[derive(Clone, PartialEq, Eq, Debug)]
struct Stamp {
    path: String,
    size: u64,
    mtime: u128,
}

/// The tokenizer and what is made from it, shared by the loads of one release.
struct Tokens {
    tok: Tokenizer,
    index: PrefixIndex,
    chars: OnceLock<CharTable>,
    stamp: Option<Stamp>,
    v: usize,
}

impl Tokens {
    /// The letters of the tokens (made when first needed, in about a second: a load with `fix` makes it).
    fn chars(&self) -> &CharTable {
        self.chars.get_or_init(|| CharTable::new(&self.index.tb))
    }
}

/// Qwen ids of texts, remembered: bounded by entries and by the characters of what it holds.
struct Encoder {
    tokens: Option<Arc<Tokens>>,
    lru: Lru<String, Arc<[u32]>>,
    chars: usize,
    max_entries: usize,
    max_chars: usize,
}

impl Encoder {
    fn new() -> Self {
        Encoder { tokens: None, lru: Lru::new(), chars: 0, max_entries: ENC_MAX_ENTRIES, max_chars: ENC_MAX_CHARS }
    }

    fn clear(&mut self) {
        self.lru.clear();
        self.chars = 0;
    }

    /// Qwen ids of a text (tokenized alone, no special tokens).
    fn encode(&mut self, text: &str) -> Result<Arc<[u32]>> {
        if text.is_empty() {
            return Ok(Arc::from(Vec::new()));
        }
        if let Some(hit) = self.lru.get(&text.to_string()) {
            return Ok(hit.clone());
        }
        let tokens = self.tokens.as_ref().ok_or_else(|| Error::Request("no model is loaded".into()))?;
        let enc = tokens.tok.encode(text, false).map_err(|e| Error::Model(format!("the tokenizer failed: {e}")))?;
        let ids: Arc<[u32]> = Arc::from(enc.get_ids());
        self.lru.insert(text.to_string(), ids.clone());
        self.chars += text.chars().count();
        while self.lru.len() > 0 && (self.lru.len() > self.max_entries || self.chars > self.max_chars) {
            let Some((old, _)) = self.lru.pop_oldest() else { break };
            self.chars -= old.chars().count();
        }
        Ok(ids)
    }
}

// ---- the release --------------------------------------------------------------------------------------------------------------------

/// The files of a release handed in by name (None: there is no such file).
pub type Files<'a> = &'a dyn Fn(&str) -> Option<Vec<u8>>;

/// Where a release's files come from: a folder, or bytes the host hands in (a web page).
#[derive(Clone, Copy)]
enum Source<'a> {
    #[cfg(feature = "native")]
    Dir(&'a std::path::Path),
    Bytes(Files<'a>),
}

impl Source<'_> {
    fn read(&self, name: &str) -> Result<Option<Vec<u8>>> {
        match self {
            #[cfg(feature = "native")]
            Source::Dir(d) => {
                let p = d.join(name);
                if p.is_file() { Ok(Some(std::fs::read(&p).map_err(|e| Error::Model(format!("{}: {e}", p.display())))?)) } else { Ok(None) }
            }
            Source::Bytes(f) => Ok(f(name)),
        }
    }

    fn text(&self, name: &str) -> Result<Option<String>> {
        match self.read(name)? {
            Some(b) => String::from_utf8(b).map(Some).map_err(|_| Error::Model(format!("{name} is not UTF-8 text"))),
            None => Ok(None),
        }
    }

    fn has(&self, name: &str) -> bool {
        match self {
            #[cfg(feature = "native")]
            Source::Dir(d) => d.join(name).is_file(),
            Source::Bytes(f) => f(name).is_some(),
        }
    }

    fn label(&self) -> String {
        match self {
            #[cfg(feature = "native")]
            Source::Dir(d) => d.display().to_string(),
            Source::Bytes(_) => "the release".to_string(),
        }
    }

    /// The stamp of a file of a folder (None for bytes: they are never taken for the same).
    fn stamp(&self, name: &str) -> Option<Stamp> {
        match self {
            #[cfg(feature = "native")]
            Source::Dir(d) => {
                let p = d.join(name);
                let m = std::fs::metadata(&p).ok()?;
                let mtime = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
                let path = std::fs::canonicalize(&p).unwrap_or(p).display().to_string();
                Some(Stamp { path, size: m.len(), mtime })
            }
            Source::Bytes(_) => {
                let _ = name;
                None
            }
        }
    }

    /// The small model of the weights file: mapped (a folder) or read (bytes).
    fn slm(&self, cfg: &SlmConfig, threads: usize) -> Result<Slm> {
        match self {
            #[cfg(feature = "native")]
            Source::Dir(d) => Slm::load(cfg, &d.join("model.safetensors"), threads),
            Source::Bytes(f) => {
                let w = f("model.safetensors").ok_or_else(|| Error::Model("the release has no model.safetensors".into()))?;
                Slm::from_bytes(cfg, w, threads)
            }
        }
    }
}

/// What a release folder holds, loaded.
struct Release {
    slm: SlmConfig,
    v: usize,
    max_ctx: usize,
    eos: Option<u32>,
    gate: Option<Gate>,
    switch: Switch,
    lid: Option<Lid>,
    /// calibration.json as the release has it.
    own_calibration: Calibration,
    cache_fits: HashMap<Plan, CacheFit>,
    tokens: Arc<Tokens>,
    weights: Option<Stamp>,
}

impl Release {
    fn read(src: &Source, before: Option<&Arc<Release>>) -> Result<Release> {
        let cfg_text = src.text("config.json")?.ok_or_else(|| Error::Model(format!("{}: no config.json", src.label())))?;
        let config: serde_json::Value = serde_json::from_str(&cfg_text)?;
        if config.get("format").and_then(|f| f.as_str()) != Some(FORMAT) {
            return Err(Error::Model(format!(
                "{}: unknown format {}",
                src.label(),
                config.get("format").unwrap_or(&serde_json::Value::Null)
            )));
        }
        if let Some(sp) = config.get("specials").filter(|s| !s.is_null() && s.as_array().is_none_or(|a| !a.is_empty())) {
            let same = sp
                .as_array()
                .is_some_and(|a| a.len() == vocab::SPECIALS.len() && a.iter().zip(vocab::SPECIALS).all(|(x, y)| x.as_str() == Some(y)));
            if !same {
                return Err(Error::Model("the release has other specials than this engine".into()));
            }
        }
        let slm = SlmConfig::from_release_json(&cfg_text)?;
        let v =
            config.get("llm_vocab").and_then(|x| x.as_u64()).ok_or_else(|| Error::Model("config.json has no llm_vocab".into()))? as usize;
        if slm.vocab != v + NSPEC as usize {
            return Err(Error::Model("the small model's vocabulary is not the specials plus the language model's".into()));
        }
        let max_ctx =
            config.get("max_ctx_tokens").and_then(|x| x.as_u64()).filter(|&x| x > 0).map_or(vocab::MAX_CTX_TOKENS, |x| x as usize);
        let tokens = Self::tokens(src, v, before)?;
        let eot = tokens.tok.token_to_id("<|endoftext|>");
        let eos = match config.get("llm_eos").and_then(|x| x.as_u64()) {
            Some(e) => Some(e as u32),
            None => eot.filter(|&e| (e as usize) < v),
        };
        let gate = src.text("gate.json")?.map(|t| Gate::from_json(&t)).transpose()?;
        let switch = match src.text("switch.json")? {
            Some(t) => Switch::from_json(&t)?,
            None => Switch::default(),
        };
        let lid = match (src.text("lid.json")?, src.read("lid.bin")?) {
            (Some(j), Some(b)) => Some(Lid::from_parts(&j, &b)?),
            _ => None,
        };
        let own_calibration = match src.text("calibration.json")? {
            Some(t) => calibration_of(&serde_json::from_str(&t)?),
            None => Calibration::new(),
        };
        let mut cache_fits: HashMap<Plan, CacheFit> = [Plan::Mix, Plan::Llm].into_iter().map(|p| (p, default_fit(p))).collect();
        if let Some(t) = src.text("cache.json")? {
            let d: serde_json::Value = serde_json::from_str(&t)?;
            for (name, f) in d.as_object().into_iter().flatten() {
                let plan = match name.as_str() {
                    "mix" => Plan::Mix,
                    "llm" => Plan::Llm,
                    "slm" => Plan::Slm,
                    _ => continue,
                };
                let num = |k: &str| f.get(k).and_then(|x| x.as_f64()).ok_or_else(|| Error::Model(format!("cache.json: {name} has no {k}")));
                cache_fits.insert(plan, CacheFit { a: num("a")?, b: num("b")?, c: num("c")? });
            }
        }
        if !src.has("model.safetensors") {
            return Err(Error::Model(format!("{}: no model.safetensors", src.label())));
        }
        Ok(Release {
            slm,
            v,
            max_ctx,
            eos,
            gate,
            switch,
            lid,
            own_calibration,
            cache_fits,
            tokens,
            weights: src.stamp("model.safetensors"),
        })
    }

    /// The tokenizer, its token bytes and prefix index: the ones of the release loaded before when its file is the same.
    fn tokens(src: &Source, v: usize, before: Option<&Arc<Release>>) -> Result<Arc<Tokens>> {
        let stamp = src.stamp("tokenizer.json");
        if let (Some(old), Some(s)) = (before, &stamp)
            && old.tokens.stamp.as_ref() == Some(s)
            && old.tokens.v == v
        {
            return Ok(old.tokens.clone());
        }
        let bytes = src.read("tokenizer.json")?.ok_or_else(|| Error::Model(format!("{}: no tokenizer.json", src.label())))?;
        let mut tok = Tokenizer::from_bytes(&bytes).map_err(|e| Error::Model(format!("tokenizer.json: {e}")))?;
        tok.with_truncation(None).map_err(|e| Error::Model(format!("tokenizer.json: {e}")))?;
        tok.with_padding(None);
        let tb = TokenBytes::from_tokenizer(&tok, v);
        let index = PrefixIndex::new(tb, end_token_ids(&tok, v));
        Ok(Arc::new(Tokens { tok, index, chars: OnceLock::new(), stamp, v }))
    }
}

// ---- the small models ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Kind {
    Base,
    Personal,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Base => "base",
            Kind::Personal => "personal",
        }
    }
}

/// What makes two loads of a weights file the same model.
#[derive(Clone, PartialEq, Debug)]
struct ModelKey {
    stamp: Stamp,
    threads: usize,
    cfg: SlmConfig,
}

/// One small model with its own incremental state (the published one, or the personal one), the gate that mixes it with the language
/// model, and (the personal one) the languages the person wrote in, with their tokens.
struct Slot {
    model: Arc<Slm>,
    key: Option<ModelKey>,
    gate: Option<Gate>,
    languages: BTreeMap<String, u64>,
    runner: SlmRunner,
}

impl Slot {
    fn new(model: Arc<Slm>, key: Option<ModelKey>, gate: Option<Gate>, languages: BTreeMap<String, u64>) -> Result<Slot> {
        let mut runner = SlmRunner::new(model.clone());
        runner.prepare(&[vocab::BOS, vocab::DOC])?; // warms the threads and gives the first request a state
        Ok(Slot { model, key, gate, languages, runner })
    }
}

/// A slot that is built, or an old one that is kept (by its place among the old ones: 0 the published model, 1 the personal one).
enum Built {
    Keep(usize),
    New(Box<Slot>),
}

// ---- a request cut up ---------------------------------------------------------------------------------------------------------------

/// What both models read for a request.
struct Prepared {
    surface: Surface,
    /// The word being typed with the whitespace before it.
    r: Vec<u8>,
    /// The typed text before R (its last words).
    target_text: String,
    /// The reply being answered (chat) or the document (doc): the context the models read, as text.
    ctx_text: String,
    agent_ids: Arc<[u32]>,
    doc_ids: Arc<[u32]>,
    target_ids: Arc<[u32]>,
    /// What the language model reads before the next token.
    llm_prompt: Vec<u32>,
    /// What the small model reads (its own ids).
    slm_ids: Vec<u32>,
}

/// Cuts a request into the contexts and the typed bytes, and tokenizes what both models read. `text` is the text before the caret.
fn prepare(rel: &Release, opts: &LoadOptions, enc: &mut Encoder, req: &Request, text: &str) -> Result<Prepared> {
    let surface = req.surface;
    let text = nfc(text);
    let typed_words = req.typed_words.unwrap_or(opts.typed_words);
    let ctx_words = req.context_words.unwrap_or(opts.context_words);
    let (ctx_text, r_str) = vocab::split_typed(&text);
    let target_text = vocab::last_words(ctx_text, typed_words).to_string();
    let reply = nfc(req.reply.as_deref().unwrap_or(""));
    let doc = nfc(req.doc.as_deref().unwrap_or(""));
    // The text a typed text answers is read on every surface, in the form the trainer learns a user line with a `reply` in (`<agent> reply
    // <user>`): in a chat always, in a text, and in a document that has none of its own (the desktop app sends the text shown around the
    // box as `reply` wherever the box is). A document that is given is read as before.
    let doc_ctx = if surface == Surface::Doc { vocab::last_words(&doc, ctx_words).to_string() } else { String::new() };
    let answers = surface != Surface::Doc || doc_ctx.is_empty();
    let agent_ctx = if answers { vocab::last_words(&reply, ctx_words).to_string() } else { String::new() };
    // The prefix of a request that reads a reply is the chat one, whatever its surface.
    let framing = if agent_ctx.is_empty() { surface } else { Surface::Chat };
    let agent_ids = enc.encode(&agent_ctx)?;
    let doc_ids = enc.encode(&doc_ctx)?;
    let target_ids = enc.encode(&target_text)?;
    let mut llm_prompt: Vec<u32> = enc.encode(&vocab::build_prefix(&agent_ctx, "", &doc_ctx))?.to_vec();
    if llm_prompt.is_empty() {
        llm_prompt.push(rel.eos.unwrap_or(0));
    }
    llm_prompt.extend_from_slice(&target_ids);
    // the small model: its prefix, then the target; a target that would not fit is cut from the front
    let mut slm_ids = vocab::prefix_from_ids(framing, &vocab::to_slm(&agent_ids), &[], &vocab::to_slm(&doc_ids), rel.max_ctx);
    let room = rel.slm.max_len as i64 - slm_ids.len() as i64 - opts.max_tokens as i64 * 2 - 1;
    let target = vocab::to_slm(&target_ids);
    if room > 0 {
        slm_ids.extend_from_slice(&target[target.len().saturating_sub(room as usize)..]);
    }
    let ctx_text = if agent_ctx.is_empty() { doc_ctx } else { agent_ctx };
    Ok(Prepared { surface, r: r_str.as_bytes().to_vec(), target_text, ctx_text, agent_ids, doc_ids, target_ids, llm_prompt, slm_ids })
}

/// The language model as a reference whose lifetime is the borrow's (a `Box<dyn LargeModel>` holds a `'static` one, and a `&mut` is not
/// covariant in it, so the rows could not hold it for a shorter time otherwise).
fn as_dyn<'a>(llm: &'a mut Option<Box<dyn LargeModel>>) -> Option<&'a mut (dyn LargeModel + 'a)> {
    match llm {
        Some(b) => Some(&mut **b),
        None => None,
    }
}

fn session_id(req: &Request) -> Option<&str> {
    req.session.as_deref().filter(|s| !s.is_empty())
}

/// The language model's top list after a prompt, kept.
type Tops = Lru<Vec<u32>, Arc<[(u32, f32)]>>;

// ---- the rows of one request --------------------------------------------------------------------------------------------------------

/// What a request measures of itself.
#[derive(Default, Clone, Copy, Debug)]
struct Stats {
    llm: f64,
    slm: f64,
    rows: usize,
}

/// The session cache after each path (the spellings of a word branch).
struct CachePaths {
    states: HashMap<Vec<u32>, CacheState>,
    target: Vec<u32>,
}

impl CachePaths {
    fn after(&mut self, path: &[u32]) -> &CacheState {
        if !self.states.contains_key(path) {
            let mut st = self.after(&path[..path.len() - 1]).fork();
            let h = if path.len() > 1 { path[path.len() - 2] } else { self.target.last().copied().unwrap_or_else(|| st.bos()) };
            st.add(h, path[path.len() - 1]);
            self.states.insert(path.to_vec(), st);
        }
        &self.states[path]
    }
}

/// The distribution of the plan after the context and a path: the small model's, the language model's alone, or both mixed; then the
/// session cache along the path. Each row is made once.
struct PlanRows<'a> {
    plan: Plan,
    rel: &'a Release,
    runner: Option<&'a mut SlmRunner>,
    llm: Option<&'a mut dyn LargeModel>,
    tops: &'a mut Tops,
    prompt: &'a [u32],
    n_target: usize,
    gate: Option<&'a Gate>,
    fit: CacheFit,
    cache: Option<CachePaths>,
    memo: HashMap<Vec<u32>, Row>,
    timer: &'a dyn Fn() -> f64,
    ms_slm: f64,
    ms_llm: f64,
}

impl PlanRows<'_> {
    /// The small model's row after a path, with the chance of `<unk>`.
    fn small_row(&mut self, path: &[u32]) -> Result<(Row, f64)> {
        let t = (self.timer)();
        let runner = self.runner.as_mut().ok_or_else(|| Error::Request("no context has been prepared".into()))?;
        let sp: Vec<u32> = path.iter().map(|x| x + NSPEC).collect();
        let lp = runner.logprobs(&sp)?;
        let small = vocab::spread(&lp, self.rel.eos);
        self.ms_slm += ((self.timer)() - t) * 1000.0;
        Ok(small)
    }

    fn keep_top(&mut self, prompt: Vec<u32>, top: &Arc<[(u32, f32)]>) {
        self.tops.insert(prompt, top.clone());
        while self.tops.len() > TOPS_KEPT {
            self.tops.pop_oldest();
        }
    }

    fn prompt_of(&self, path: &[u32]) -> Vec<u32> {
        let mut prompt = Vec::with_capacity(self.prompt.len() + path.len());
        prompt.extend_from_slice(self.prompt);
        prompt.extend_from_slice(path);
        prompt
    }

    /// The row of the plan after a path, from the small model's (when the plan reads it): the language model's, the mix, the session cache.
    fn finish(&mut self, path: &[u32], small: Option<(Row, f64)>, top: Option<Arc<[(u32, f32)]>>) -> Result<Row> {
        let mut p: Row = match (self.plan, small) {
            (Plan::Slm, Some((p, _))) => p,
            (plan, small) => {
                let top = match top {
                    Some(top) => top,
                    None => {
                        let prompt = self.prompt_of(path);
                        match self.tops.get(&prompt) {
                            Some(hit) => hit.clone(),
                            None => {
                                let t = (self.timer)();
                                let llm = self.llm.as_mut().ok_or_else(|| Error::LlmUnavailable("no language model".into()))?;
                                let top = llm.top_logprobs(&prompt);
                                self.ms_llm += ((self.timer)() - t) * 1000.0;
                                let top: Arc<[(u32, f32)]> = top?.into();
                                self.keep_top(prompt, &top);
                                top
                            }
                        }
                    }
                };
                let tail = small.as_ref().map(|(p, _)| &p[..]);
                let p = dense_from_top(&top, self.rel.v, tail);
                match (plan, small) {
                    (Plan::Mix, Some((p_slm, unk))) => {
                        let t = (self.timer)();
                        let lam = match self.gate {
                            None => 0.5,
                            Some(g) => g.lam(&gate_features(&p, &p_slm, unk, self.n_target + path.len(), 1.0)),
                        };
                        let mixed = linear(&p, &p_slm, lam);
                        self.ms_slm += ((self.timer)() - t) * 1000.0;
                        mixed
                    }
                    _ => p,
                }
            }
        };
        if let Some(cache) = self.cache.as_mut() {
            let hist = path.last().or(cache.target.last()).copied();
            p = cache.after(path).mix(&p, hist, hist.is_some(), self.fit);
        }
        self.memo.insert(path.to_vec(), p.clone());
        Ok(p)
    }
}

impl Rows for PlanRows<'_> {
    fn row(&mut self, path: &[u32]) -> Result<Row> {
        if let Some(hit) = self.memo.get(path) {
            return Ok(hit.clone());
        }
        let small = if self.plan != Plan::Llm { Some(self.small_row(path)?) } else { None };
        self.finish(path, small, None)
    }

    fn rows(&mut self, paths: &[Vec<u32>]) -> Result<Vec<Row>> {
        let mut missing: Vec<&Vec<u32>> = Vec::new();
        for p in paths {
            if !self.memo.contains_key(p) && !missing.contains(&p) {
                missing.push(p);
            }
        }
        if missing.len() > 1 {
            let missing: Vec<Vec<u32>> = missing.into_iter().cloned().collect();
            // the small model makes its rows together; the rest of each row (the language model's, the mix) is made one at a time
            let smalls: Vec<Option<(Row, f64)>> = if self.plan != Plan::Llm {
                let t = (self.timer)();
                let runner = self.runner.as_mut().ok_or_else(|| Error::Request("no context has been prepared".into()))?;
                let sp: Vec<Vec<u32>> = missing.iter().map(|p| p.iter().map(|x| x + NSPEC).collect()).collect();
                let lps = runner.logprobs_many(&sp)?;
                let smalls = lps.iter().map(|lp| Some(vocab::spread(lp, self.rel.eos))).collect();
                self.ms_slm += ((self.timer)() - t) * 1000.0;
                smalls
            } else {
                vec![None; missing.len()]
            };
            for (p, small) in missing.iter().zip(smalls) {
                self.finish(p, small, None)?;
            }
        }
        paths.iter().map(|p| self.row(p)).collect()
    }

    fn cached(&self, path: &[u32]) -> bool {
        self.memo.contains_key(path)
    }

    fn cached_paths(&self) -> Vec<Vec<u32>> {
        self.memo.keys().cloned().collect()
    }
}

/// The small model's rows for looking at a word typed wrong, shared by the two handles the check is given.
struct SmallShared {
    runner: SlmRunner,
    eos: Option<u32>,
    memo: HashMap<Vec<u32>, Row>,
    ms: f64,
}

struct SmallRows<'a> {
    shared: &'a RefCell<SmallShared>,
    timer: &'a dyn Fn() -> f64,
}

impl Rows for SmallRows<'_> {
    fn row(&mut self, path: &[u32]) -> Result<Row> {
        let mut s = self.shared.borrow_mut();
        if let Some(p) = s.memo.get(path) {
            return Ok(p.clone());
        }
        let t = (self.timer)();
        let sp: Vec<u32> = path.iter().map(|x| x + NSPEC).collect();
        let lp = s.runner.logprobs(&sp)?;
        let p = vocab::spread(&lp, s.eos).0;
        s.ms += ((self.timer)() - t) * 1000.0;
        s.memo.insert(path.to_vec(), p.clone());
        Ok(p)
    }
}

/// The language model's rows for the same check: its top, with the small model's chances for the rest.
struct LargeRows<'a> {
    small: SmallRows<'a>,
    llm: &'a mut dyn LargeModel,
    prompt: &'a [u32],
    v: usize,
    memo: HashMap<Vec<u32>, Row>,
    ms: f64,
}

impl Rows for LargeRows<'_> {
    fn row(&mut self, path: &[u32]) -> Result<Row> {
        if let Some(p) = self.memo.get(path) {
            return Ok(p.clone());
        }
        let tail = self.small.row(path)?;
        let t = (self.small.timer)();
        let mut prompt = Vec::with_capacity(self.prompt.len() + path.len());
        prompt.extend_from_slice(self.prompt);
        prompt.extend_from_slice(path);
        let top = self.llm.top_logprobs(&prompt);
        self.ms += ((self.small.timer)() - t) * 1000.0;
        let p = dense_from_top(&top?, self.v, Some(&tail));
        self.memo.insert(path.to_vec(), p.clone());
        Ok(p)
    }
}

/// A word looked at for a slip: what the memory is keyed by.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct LookKey {
    kind: Kind,
    llm: bool,
    ids: Vec<u32>,
    lead: String,
    typed: String,
    tail: String,
    going_on: bool,
}

type Found = Option<(String, f64)>;

/// The answer's `fix` from what was found (the confidence to four places).
fn told(found: &Found, target: &Target, back: usize) -> Option<FixAnswer> {
    let (word, conf) = found.as_ref()?;
    Some(FixAnswer { back, typed: target.typed.clone(), word: word.clone(), conf: (conf * 1e4).round() / 1e4, open: target.open })
}

/// What a test may put in place of the check of a word typed wrong: (the word is still being typed, the target, the small model's
/// rows, the language model's, the language) -> the fix.
#[cfg(test)]
type CheckStub = Box<dyn FnMut(bool, &Target, &mut dyn Rows, Option<&mut dyn Rows>, Option<&str>) -> Result<Option<Fix>> + Send>;

// ---- the engine ---------------------------------------------------------------------------------------------------------------------

/// Loads a release and answers requests, one at a time.
pub struct Engine {
    rel: Option<Arc<Release>>,
    /// The published small model: always loaded with a release.
    base: Option<Slot>,
    /// The personal one, when there is one: loaded beside it.
    personal: Option<Slot>,
    llm: Option<Box<dyn LargeModel>>,
    /// Whole-sentence correction: the gate and its word list, when they are loaded (`correct`).
    corrector: Option<crate::correct::Corrector>,
    opts: LoadOptions,
    /// The thresholds in use: the release's own with the app's points, or the app's table for the whole-word confidence.
    calibration: Calibration,
    caches: Option<SessionCaches>,
    session_texts: Lru<String, Vec<String>>,
    /// session -> (what the agents wrote, what the person wrote), in lower case
    session_low: HashMap<String, (String, String)>,
    scorer: Option<Scorer>,
    /// The word list, when one is loaded (a request that asks for it chooses among its words).
    words: Option<WordList>,
    looked: Lru<LookKey, Found>,
    tops: Tops,
    enc: Encoder,
    clock: Box<dyn Fn() -> f64 + Send + Sync>,
    timer: Box<dyn Fn() -> f64 + Send + Sync>,
    llm_down_until: f64,
    llm_error: Option<String>,
    fix_error: Option<String>,
    requests: u64,
    durations: Vec<f64>,
    #[cfg(test)]
    stub: Option<CheckStub>,
    #[cfg(test)]
    word_stub: Option<Answer>,
    /// How many session-cache states were asked for (the tests).
    #[cfg(test)]
    cache_states: usize,
}

impl Default for Engine {
    fn default() -> Self {
        Engine::new()
    }
}

/// Seconds since the first call (a clock that never goes back).
fn mono() -> f64 {
    #[cfg(feature = "native")]
    {
        static START: OnceLock<std::time::Instant> = OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
    }
    #[cfg(not(feature = "native"))]
    {
        0.0 // a web page sets its own with `set_timer`
    }
}

impl Engine {
    pub fn new() -> Engine {
        Engine {
            rel: None,
            base: None,
            personal: None,
            llm: None,
            corrector: None,
            opts: LoadOptions::default(),
            calibration: Calibration::new(),
            caches: None,
            session_texts: Lru::new(),
            session_low: HashMap::new(),
            scorer: None,
            words: None,
            looked: Lru::new(),
            tops: Lru::new(),
            enc: Encoder::new(),
            clock: Box::new(mono),
            timer: Box::new(mono),
            llm_down_until: 0.0,
            llm_error: None,
            fix_error: None,
            requests: 0,
            durations: Vec::new(),
            #[cfg(test)]
            stub: None,
            #[cfg(test)]
            word_stub: None,
            #[cfg(test)]
            cache_states: 0,
        }
    }

    // ---- what is loaded ------------------------------------------------------------------------------------------------------------

    pub fn is_loaded(&self) -> bool {
        self.rel.is_some()
    }

    /// How many requests were answered.
    pub fn requests(&self) -> u64 {
        self.requests
    }

    /// The small model that answers where nothing says otherwise: the personal one when there is one, else the published one.
    pub fn kind(&self) -> &'static str {
        if self.personal.is_some() { "personal" } else { "base" }
    }

    /// The load options in use.
    pub fn options(&self) -> &LoadOptions {
        &self.opts
    }

    /// The thresholds in use (plan -> precision -> confidence).
    pub fn calibration(&self) -> &Calibration {
        &self.calibration
    }

    /// The release's own calibration.json, without the app's points.
    pub fn own_calibration(&self) -> Option<&Calibration> {
        self.rel.as_ref().map(|r| &r.own_calibration)
    }

    /// Why the language model was last left alone (its last failure), if it failed.
    pub fn llm_error(&self) -> Option<&str> {
        self.llm_error.as_deref()
    }

    /// Why the last check of a word typed wrong failed, when it did: the word of that request was answered all the same.
    pub fn last_fix_error(&self) -> Option<&str> {
        self.fix_error.as_deref()
    }

    /// The clock the language model's back-off is measured by (seconds; a test sets its own).
    pub fn set_clock(&mut self, clock: impl Fn() -> f64 + Send + Sync + 'static) {
        self.clock = Box::new(clock);
    }

    /// The clock a request's milliseconds are measured by (seconds). A web page sets one (`performance.now() / 1000`): without one the
    /// answer's `ms` is 0 there.
    pub fn set_timer(&mut self, timer: impl Fn() -> f64 + Send + Sync + 'static) {
        self.timer = Box::new(timer);
    }

    /// Loads a word list (the file `training/scripts/build_wordlist.py` makes); a request with `words` set then chooses the word among the
    /// listed words that begin with the letters typed. None takes the list away.
    #[cfg(feature = "native")]
    pub fn load_word_list(&mut self, path: Option<&std::path::Path>) -> Result<()> {
        self.words = path.map(WordList::open).transpose()?;
        Ok(())
    }

    /// The same from the bytes of the file (a web page).
    pub fn set_word_list(&mut self, list: Option<WordList>) {
        self.words = list;
    }

    /// Forgets the rows kept for the next request of the same context (the small model's steps and the language model's answers): the
    /// next request makes them again. For tests and measurements.
    pub fn forget_rows(&mut self) {
        self.tops.clear();
        for slot in [self.base.as_mut(), self.personal.as_mut()].into_iter().flatten() {
            slot.runner.forget_steps();
        }
    }

    /// The language model came up, or went (None). The back-off of an earlier failure is forgotten.
    pub fn set_llm(&mut self, llm: Option<Box<dyn LargeModel>>) {
        self.llm = llm;
        self.tops.clear();
        self.llm_error = None;
        self.llm_down_until = 0.0;
    }

    /// The gate and word list of whole-sentence correction came (or went: None). Kept across `load`.
    pub fn set_corrector(&mut self, c: Option<crate::correct::Corrector>) {
        self.corrector = c;
    }

    /// The setting of the gate in use, when it is loaded.
    pub fn corrector(&mut self) -> Option<&mut crate::correct::Corrector> {
        self.corrector.as_mut()
    }

    /// Whole-sentence correction (a preview): the sentence fixed (each change kept only when the model is sure of it) or improved. The
    /// language model must run with the correction adapter (`Error::LlmUnavailable` otherwise). `stop` is asked while the model works:
    /// when it says true, `Error::Cancelled`. A sentence with nothing to change comes back with no edits.
    pub fn correct(&mut self, req: &crate::correct::CorrectRequest, stop: Option<&dyn Fn() -> bool>) -> Result<crate::correct::Correction> {
        use crate::correct::{self, Completion, Correction, Corrector, Mode};
        if req.text.chars().count() > correct::MAX_CHARS {
            return Err(Error::Request(format!("the sentence is at most {} characters", correct::MAX_CHARS)));
        }
        let t0 = (self.timer)();
        let nothing = |text: &str| Correction { text: text.to_string(), edits: Vec::new(), ms: Millis::default() };
        if req.text.trim().is_empty() || !Corrector::knows_language(req.lang.as_deref()) {
            return Ok(nothing(&req.text));
        }
        let Some(corrector) = self.corrector.as_ref() else {
            return Err(Error::LlmUnavailable("sentence correction is not loaded".into()));
        };
        let Some(llm) = self.llm.as_mut() else { return Err(Error::LlmUnavailable("no language model".into())) };
        let done: Completion = match llm.complete(&correct::prompt(&req.text, req.mode), correct::n_predict(&req.text), stop) {
            Ok(c) => c,
            Err(e) => {
                // (What went wrong is kept for `llm_error`, but a slow or missing answer to a correction does not put the suggestions' use of the
                // language model on hold: they find out for themselves, in 2 s at most.)
                if matches!(e, Error::LlmUnavailable(_)) {
                    self.llm_error = Some(e.to_string());
                }
                return Err(e);
            }
        };
        let edits = match req.mode {
            Mode::Fix => corrector.fix(&req.text, &done),
            Mode::Improve => corrector.improve(&req.text, &done),
        };
        let text = correct::apply(&req.text, &edits);
        let ms = round1(((self.timer)() - t0) * 1000.0);
        Ok(Correction { text, edits, ms: Millis { total: ms, llm: ms, slm: 0.0 } })
    }

    /// Whether the language model is there and not being left alone after a failure: plans are made as if there were none otherwise (it
    /// is not asked again, and a hung server is not waited for at every keystroke).
    fn llm_up(&self) -> bool {
        self.llm.is_some() && (self.clock)() >= self.llm_down_until
    }

    fn note_llm_error(&mut self, e: &Error) {
        self.llm_error = Some(e.to_string());
        if matches!(e, Error::LlmUnavailable(_)) {
            self.llm_down_until = (self.clock)() + LLM_BACKOFF; // the server is not there: not asked again for a while
        } // no answer for this prompt only: the next request asks again
    }

    /// Milliseconds over the last 500 requests at a quantile (0.5, 0.9).
    pub fn percentile(&self, q: f64) -> Option<f64> {
        if self.durations.is_empty() {
            return None;
        }
        let mut s = self.durations.clone();
        s.sort_by(|a, b| a.total_cmp(b));
        let i = ((q * (s.len() - 1) as f64 + 0.5) as usize).min(s.len() - 1);
        Some(round1(s[i]))
    }

    fn record(&mut self, ms: f64) {
        self.requests += 1;
        self.durations.push(ms);
        if self.durations.len() > DURATIONS {
            self.durations.drain(..self.durations.len() - DURATIONS);
        }
    }

    // ---- loading -------------------------------------------------------------------------------------------------------------------

    /// Loads a release folder and the personal model beside it (both stay loaded), with the language model (None: not there). The
    /// `calibration` of the app adds thresholds to the release's own ([`with_points`]), measured for the confidence of the decoded
    /// tokens; `calibration_marg` is the app's thresholds for the whole-word confidence, which REPLACE the release's table when
    /// `word_conf` is `Marg`. Everything is built before anything is swapped in: a load that fails leaves the engine as it was. A
    /// model already loaded is kept when its file is the same (path, size, time) at the same threads and configuration; a broken personal
    /// model never stops the published one (`personal_error`).
    #[cfg(feature = "native")]
    pub fn load(
        &mut self,
        model_dir: &std::path::Path,
        personal_dir: Option<&std::path::Path>,
        llm: Option<Box<dyn LargeModel>>,
        options: &LoadOptions,
        calibration: Option<&Calibration>,
        calibration_marg: Option<&Calibration>,
    ) -> Result<Loaded> {
        let personal = personal_dir.map(Source::Dir);
        self.load_from(Source::Dir(model_dir), personal, llm, options, calibration, calibration_marg)
    }

    /// As `load`, from the release's files handed in by name (`config.json`, `tokenizer.json`, `gate.json`, `switch.json`,
    /// `calibration.json`, `cache.json`, `lid.json`, `lid.bin`, `model.safetensors`; for the personal model `config.json`, `meta.json`,
    /// `gate.json`, `model.safetensors`): the way a web page loads it.
    pub fn load_bytes(
        &mut self,
        files: Files,
        personal: Option<Files>,
        llm: Option<Box<dyn LargeModel>>,
        options: &LoadOptions,
        calibration: Option<&Calibration>,
        calibration_marg: Option<&Calibration>,
    ) -> Result<Loaded> {
        self.load_from(Source::Bytes(files), personal.map(Source::Bytes), llm, options, calibration, calibration_marg)
    }

    fn load_from(
        &mut self,
        src: Source,
        personal_src: Option<Source>,
        llm: Option<Box<dyn LargeModel>>,
        options: &LoadOptions,
        calibration: Option<&Calibration>,
        calibration_marg: Option<&Calibration>,
    ) -> Result<Loaded> {
        let mut opts = options.clone();
        if !opts.marg_min_mass.is_finite() || opts.marg_min_mass < 0.0 {
            opts.marg_min_mass = 0.0;
        }
        let rel = Release::read(&src, self.rel.as_ref())?;
        let thresholds = match calibration_marg.filter(|c| !c.is_empty()) {
            Some(m) if opts.word_conf == WordConf::Marg => m.clone(),
            _ => with_points(&rel.own_calibration, calibration),
        };
        // the published model
        let (base_model, base_key) = self.model_for(&rel.slm, rel.weights.as_ref(), &src, opts.threads)?;
        let mut keep_taken: Vec<usize> = Vec::new();
        let base_built = match self.reusable(&base_key, &keep_taken) {
            Some(i) => {
                keep_taken.push(i);
                Built::Keep(i)
            }
            None => Built::New(Box::new(Slot::new(base_model.clone(), base_key.clone(), rel.gate.clone(), BTreeMap::new())?)),
        };
        // the personal one: nothing it does wrong stops the published one
        let mut personal_error = None;
        let mut personal_built: Option<(Built, Option<Gate>, BTreeMap<String, u64>)> = None;
        if let Some(ps) = personal_src.as_ref().filter(|p| p.has("model.safetensors")) {
            match self.build_personal(ps, &rel, opts.threads, &keep_taken) {
                Ok(p) => personal_built = Some(p),
                Err(e) => personal_error = Some(e.to_string()),
            }
        }
        if opts.fix {
            rel.tokens.chars(); // made now, not at the first word
        }
        let scorer = if opts.fix && self.scorer.is_none() { Some(Scorer::bundled()) } else { None };

        // nothing failed: swap it all in
        let mut old = [self.base.take(), self.personal.take()];
        let mut base = match base_built {
            Built::Keep(i) => old[i].take().expect("a kept slot is there"),
            Built::New(s) => *s,
        };
        base.gate = rel.gate.clone();
        let personal = personal_built.map(|(built, gate, languages)| {
            let mut slot = match built {
                Built::Keep(i) => old[i].take().expect("a kept slot is there"),
                Built::New(s) => *s,
            };
            slot.gate = gate;
            slot.languages = languages;
            slot
        });
        drop(old);
        let loaded = Loaded {
            model: if personal.is_some() { "personal" } else { "base" }.to_string(),
            languages: personal.as_ref().map(|p| p.languages.clone()).unwrap_or_default(),
            personal_error,
        };
        let rel = Arc::new(rel);
        if !self.enc.tokens.as_ref().is_some_and(|t| Arc::ptr_eq(t, &rel.tokens)) {
            self.enc.clear();
        }
        self.enc.tokens = Some(rel.tokens.clone());
        self.calibration = thresholds;
        self.looked.clear();
        if scorer.is_some() {
            self.scorer = scorer;
        }
        self.rel = Some(rel.clone());
        self.base = Some(base);
        self.personal = personal;
        self.opts = opts;
        self.llm = llm;
        self.tops.clear();
        self.llm_error = None;
        self.llm_down_until = 0.0;
        self.caches = Some(SessionCaches::new(rel.v as u32, self.opts.sessions));
        for session in self.session_texts.keys() {
            self.set_session_cache(&session);
        }
        Ok(loaded)
    }

    /// The personal model beside a release: its slot (or the old one kept), its gate (else the release's) and its languages.
    fn build_personal(
        &self,
        ps: &Source,
        rel: &Release,
        threads: usize,
        taken: &[usize],
    ) -> Result<(Built, Option<Gate>, BTreeMap<String, u64>)> {
        let text = ps.text("config.json")?.ok_or_else(|| Error::Model("the personal model has no config.json".into()))?;
        let v: serde_json::Value = serde_json::from_str(&text)?;
        let cfg = match v.get("slm").filter(|s| !s.is_null()) {
            Some(s) => SlmConfig::from_value(s)?,
            None => rel.slm.clone(),
        };
        if cfg.vocab != rel.slm.vocab {
            return Err(Error::Model("the personal model has another vocabulary".into()));
        }
        let mut languages = BTreeMap::new();
        if let Some(t) = ps.text("meta.json")? {
            let m: serde_json::Value = serde_json::from_str(&t)?;
            for (k, v) in m.get("languages").and_then(|l| l.as_object()).into_iter().flatten() {
                languages.insert(k.clone(), v.as_u64().unwrap_or(0));
            }
        }
        let gate = match ps.text("gate.json")? {
            Some(t) => Some(Gate::from_json(&t)?),
            None => rel.gate.clone(),
        };
        let (model, key) = self.model_for(&cfg, ps.stamp("model.safetensors").as_ref(), ps, threads)?;
        let built = match self.reusable(&key, taken) {
            Some(i) => Built::Keep(i),
            None => Built::New(Box::new(Slot::new(model, key, gate.clone(), languages.clone())?)),
        };
        Ok((built, gate, languages))
    }

    /// The old slot (0 published, 1 personal) that holds this model, when it is not one already taken.
    fn reusable(&self, key: &Option<ModelKey>, taken: &[usize]) -> Option<usize> {
        let key = key.as_ref()?;
        [(0, &self.base), (1, &self.personal)]
            .into_iter()
            .find(|(i, s)| !taken.contains(i) && s.as_ref().is_some_and(|s| s.key.as_ref() == Some(key)))
            .map(|(i, _)| i)
    }

    /// The small model for these weights: the one already loaded when it is the same file (the same size and time) at the same threads
    /// and configuration, else a new one.
    fn model_for(&self, cfg: &SlmConfig, weights: Option<&Stamp>, src: &Source, threads: usize) -> Result<(Arc<Slm>, Option<ModelKey>)> {
        let key = weights.map(|s| ModelKey { stamp: s.clone(), threads, cfg: cfg.clone() });
        if let Some(k) = &key {
            for s in [&self.base, &self.personal].into_iter().flatten() {
                if s.key.as_ref() == Some(k) {
                    return Ok((s.model.clone(), key));
                }
            }
        }
        Ok((Arc::new(src.slm(cfg, threads)?), key))
    }

    // ---- tokens --------------------------------------------------------------------------------------------------------------------

    /// Qwen ids of a text (tokenized alone, no special tokens); remembered.
    pub fn encode(&mut self, text: &str) -> Result<Vec<u32>> {
        Ok(self.enc.encode(text)?.to_vec())
    }

    /// The word fixer's regressions and list of misspellings, in place of the ones that come with the engine ([`Scorer::bundled`]); before
    /// `load`. The tests that hold the engine to the Python one give it the list the Python engine had.
    pub fn set_scorer(&mut self, scorer: Scorer) {
        self.scorer = Some(scorer);
    }

    // ---- sessions ------------------------------------------------------------------------------------------------------------------

    /// The earlier texts of a session, for its cache. The last `sessions` sessions are kept (least recently used out). `own`: which of the
    /// texts the person wrote (a missing flag counts as theirs: nobody knows, so none counts as the agents').
    pub fn session(&mut self, session: &str, texts: &[String], own: Option<&[bool]>) {
        self.session_texts.remove(&session.to_string()); // put last: the order is the order of use
        let kept: Vec<(String, bool)> = texts
            .iter()
            .enumerate()
            .filter(|(_, t)| !t.is_empty())
            .map(|(i, t)| (nfc(t), own.and_then(|o| o.get(i)).copied().unwrap_or(true)))
            .collect();
        let join =
            |mine: bool| kept.iter().filter(|(_, m)| *m == mine).map(|(t, _)| t.as_str()).collect::<Vec<_>>().join("\n").to_lowercase();
        self.session_low.insert(session.to_string(), (join(false), join(true)));
        self.session_texts.insert(session.to_string(), kept.into_iter().map(|(t, _)| t).collect());
        while self.session_texts.len() > self.opts.sessions {
            if let Some((gone, _)) = self.session_texts.pop_oldest() {
                self.session_low.remove(&gone);
            }
        }
        if self.caches.is_some() {
            self.set_session_cache(session);
        }
    }

    fn set_session_cache(&mut self, session: &str) {
        let Some(texts) = self.session_texts.peek(&session.to_string()).cloned() else { return };
        let seqs: Vec<Vec<u32>> = texts.iter().map(|t| self.enc.encode(t).map(|i| i.to_vec()).unwrap_or_default()).collect();
        if let Some(c) = self.caches.as_mut() {
            c.set(session, &seqs);
        }
    }

    // ---- the plan ------------------------------------------------------------------------------------------------------------------

    /// The language guessed on the typed text (with the context's when fewer than 8 tokens were typed), and only when that text is mostly
    /// letters (None otherwise, and in documents).
    fn lang_of(rel: &Release, surface: Surface, pr: &Prepared) -> Option<String> {
        let lid = rel.lid.as_ref()?;
        if surface == Surface::Doc {
            return None;
        }
        let short = pr.target_ids.len() < 8;
        if short {
            let ids: Vec<u32> = pr.agent_ids.iter().chain(pr.doc_ids.iter()).chain(pr.target_ids.iter()).copied().collect();
            if mostly_letters(&format!("{} {}", pr.ctx_text, pr.target_text)) {
                return lid.guess(&ids).lang;
            }
        } else if mostly_letters(&pr.target_text) {
            return lid.guess(&pr.target_ids).lang;
        }
        None
    }

    /// Which small model answers. The personal one (when there is one) in a language the person writes in (at least
    /// `PERSONAL_LANG_TOKENS` of their tokens in it), where no language could be guessed, and in documents; the published one in every
    /// other language: personalising costs the languages the person does not write in, so they keep the model that came with the app.
    fn pick_slot(&self, surface: Surface, lang: Option<&str>) -> Kind {
        match (&self.personal, lang) {
            (Some(p), Some(l)) if surface != Surface::Doc => {
                if p.languages.get(l).copied().unwrap_or(0) >= PERSONAL_LANG_TOKENS {
                    Kind::Personal
                } else {
                    Kind::Base
                }
            }
            (Some(_), _) => Kind::Personal,
            (None, _) => Kind::Base,
        }
    }

    /// (plan, language guessed or None, the small model). The plan of a request with the published small model is the language's switch
    /// (Qwen3.5 alone or the mix with it); with the personal one it is the mix.
    fn choose_plan(&self, rel: &Release, pr: &Prepared, use_switch: bool) -> (Plan, Option<String>, Kind) {
        let lang = Self::lang_of(rel, pr.surface, pr);
        let kind = self.pick_slot(pr.surface, lang.as_deref());
        let up = self.llm_up();
        let plan = if pr.surface == Surface::Doc {
            if up { Plan::Llm } else { Plan::Slm }
        } else if !up {
            Plan::Slm
        } else if kind == Kind::Personal {
            Plan::Mix
        } else if use_switch && lang.is_some() {
            if rel.switch.choice(lang.as_deref()) == Plan::Llm { Plan::Llm } else { Plan::Mix }
        } else {
            Plan::Mix
        };
        (plan, lang, kind)
    }

    fn slot(&mut self, kind: Kind) -> &mut Slot {
        match kind {
            Kind::Personal => self.personal.as_mut().or(self.base.as_mut()).expect("a release is loaded"),
            Kind::Base => self.base.as_mut().expect("a release is loaded"),
        }
    }

    /// The confidence a word of this plan needs: the request's own threshold for the plan (`theta`, which the app fits to the person's
    /// writing), else the release's at the asked precision.
    fn theta_of(&self, req: &Request, plan: Plan, precision: f64) -> f64 {
        match req.theta.as_ref().and_then(|t| t.get(plan.name())) {
            Some(&v) if v.is_finite() => v,
            _ => theta_for(&self.calibration, plan.name(), precision),
        }
    }

    // ---- suggest -------------------------------------------------------------------------------------------------------------------

    /// The suggestion for a request: the word at the caret and the next, and with `fix` a word typed wrong. `cancel` is asked between
    /// decoding steps; true ends the request with `Error::Cancelled`.
    pub fn suggest(&mut self, req: &Request, cancel: Option<Cancel>) -> Result<Answer> {
        let rel = self.rel.clone().ok_or_else(|| Error::Request("no model is loaded".into()))?;
        let t0 = (self.timer)();
        let mut stats = Stats::default();
        let mut out = if req.want == Want::Fix { empty_answer() } else { self.word(&rel, req, &mut stats, cancel)? };
        if req.fix {
            self.fix_error = None;
            match self.fix(&rel, req, &out, &mut stats, cancel) {
                Ok(fix) => out.fix = fix,
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(e) => self.fix_error = Some(e.to_string()), // the word is never lost to a check of the one before it
            }
        }
        let total = ((self.timer)() - t0) * 1000.0;
        self.record(total);
        out.ms = Millis { total: round1(total), llm: round1(stats.llm), slm: round1(stats.slm) };
        Ok(out)
    }

    /// The text of the request after the caret, as tokens: its first words, None when nothing stands there (what a word inside a text
    /// comes before).
    fn after_ids(&mut self, req: &Request) -> Result<Option<Arc<[u32]>>> {
        let after = nfc(req.after.as_deref().unwrap_or(""));
        if rstrip(lstrip(&after)).is_empty() {
            return Ok(None);
        }
        let after = if req.apart { format!(" {after}") } else { after };
        let cut: String = after.chars().take(48).collect();
        Ok(Some(self.enc.encode(&cut)?))
    }

    /// The word at the caret (and the next): the whole answer but the fix.
    fn word(&mut self, rel: &Arc<Release>, req: &Request, stats: &mut Stats, cancel: Option<Cancel>) -> Result<Answer> {
        #[cfg(test)]
        if let Some(a) = self.word_stub.clone() {
            return Ok(a);
        }
        let pr = prepare(rel, &self.opts, &mut self.enc, req, &req.text)?;
        if pr.r.len() > MAX_TYPED_BYTES {
            return Ok(empty_answer());
        }
        let (plan, lang, kind) = self.choose_plan(rel, &pr, req.switch.unwrap_or(true));
        let after_ids = self.after_ids(req)?;
        let want_cache = req.cache.unwrap_or(true) && pr.surface == Surface::Chat && self.caches.is_some() && after_ids.is_none();
        let (mut extras, mut extra_key) = (Vec::new(), 0u64);
        if want_cache {
            let sid = session_id(req);
            if let Some(s) = sid {
                let key = s.to_string();
                self.session_texts.touch(&key); // used: the last to be forgotten
            }
            let known: Vec<&String> = sid.and_then(|s| self.session_texts.peek(&s.to_string())).into_iter().flatten().collect();
            let texts: Vec<String> = [nfc(req.reply.as_deref().unwrap_or("")), nfc(req.prev.as_deref().unwrap_or(""))]
                .into_iter()
                .filter(|t| !t.is_empty() && !known.contains(&t))
                .collect();
            let mut h = std::collections::hash_map::DefaultHasher::new();
            texts.hash(&mut h);
            extra_key = h.finish();
            for t in &texts {
                extras.push(self.enc.encode(t)?.to_vec());
            }
        }
        let precision = req.precision.filter(|&p| p != 0.0).unwrap_or(0.2);
        let want_next = req.next.unwrap_or(true);
        let lex = self.lexicon_for(rel, req, &pr, lang.as_deref(), after_ids.is_some());
        let job = Job {
            plan,
            kind,
            pr: &pr,
            req,
            extras: &extras,
            extra_key,
            want_cache,
            precision,
            want_next,
            after: after_ids.as_deref(),
            lex: lex.as_ref(),
        };
        let mut used = plan;
        let result = match self.decode_plan(rel, &job, stats, cancel) {
            Err(e) if e.is_llm() && plan != Plan::Slm => {
                // the language model stopped answering: this suggestion comes from the small model
                self.note_llm_error(&e);
                used = Plan::Slm;
                stats.slm = 0.0;
                self.decode_plan(rel, &Job { plan: Plan::Slm, ..job }, stats, cancel)?
            }
            other => other?,
        };
        let (word, next, conf, conf_next) = result;
        let mut theta = self.theta_of(req, used, precision);
        if after_ids.is_some() {
            theta = theta.max(theta_for(&self.calibration, used.name(), precision.max(INSIDE_PRECISION)));
        }
        let show = conf >= theta;
        let show_next = show && !next.is_empty() && conf_next >= theta;
        Ok(Answer {
            word,
            next,
            conf,
            conf_next,
            theta,
            show,
            show_next,
            plan: used,
            lang,
            model: (used != Plan::Llm).then(|| kind.name().to_string()),
            fix: None,
            rows: stats.rows,
            ms: Millis::default(),
        })
    }

    /// The words of the language of the text, with the request's options, when the request asks for the list and one is loaded. The
    /// language is the one guessed, else the likeliest one whatever its chance (English for no text at all).
    fn lexicon_for(
        &mut self,
        rel: &Release,
        req: &Request,
        pr: &Prepared,
        lang: Option<&str>,
        inside: bool,
    ) -> Option<(Arc<Lang>, WordsOptions)> {
        let o = req.words?;
        if inside || self.words.is_none() {
            return None;
        }
        let guessed;
        let code = match lang {
            Some(l) => l,
            None => {
                let ids: Vec<u32> = pr.agent_ids.iter().chain(pr.doc_ids.iter()).chain(pr.target_ids.iter()).copied().collect();
                guessed = rel.lid.as_ref().and_then(|l| l.best(&ids)).map(str::to_string);
                guessed.as_deref().unwrap_or("eng_Latn")
            }
        };
        let list = self.words.as_mut()?;
        let lang = list.lang(code).ok().flatten().or_else(|| list.lang("eng_Latn").ok().flatten().filter(|_| lang.is_none()))?;
        Some((lang, o))
    }

    /// The word the list and the models choose together, once enough letters of the word are typed and the list has words that begin with
    /// them (`words::pick`); None leaves the word the models decoded.
    #[allow(clippy::too_many_arguments)]
    fn from_list(
        rows: &mut dyn Rows,
        index: &PrefixIndex,
        pr: &Prepared,
        d: &Decoded,
        conf: f64,
        lang: &Lang,
        o: &WordsOptions,
        marg: &Marg,
        cancel: Option<Cancel>,
        timer: &dyn Fn() -> f64,
        base_ms: f64,
    ) -> Result<Option<words::Picked>> {
        let Ok(r) = std::str::from_utf8(&pr.r) else { return Ok(None) };
        let Some((at, n)) = words::typed_letters(r) else { return Ok(None) };
        let Some(key) = words::key_of(&r[at..]) else { return Ok(None) };
        if n < o.min_prefix.max(1) {
            return Ok(None);
        }
        let begin = lang.beginning(&key, o.m);
        if begin.words.is_empty() {
            return Ok(None);
        }
        // the list's work may take as long as the rest of the request did, and at least `cap_ms`
        let t0 = timer();
        let cap = if o.cap_ms > 0.0 { o.cap_ms.max(o.cap_ratio * base_ms) } else { 0.0 };
        let stop = move || cap > 0.0 && (timer() - t0) * 1000.0 > cap;
        let own = (d.ended && d.conf > 0.0 && crate::tokbytes::has_content(&d.produced))
            .then(|| (crate::tokbytes::rstrip_ws_end(&d.produced), conf, &d.path[..]));
        words::pick(rows, index, &pr.r, at, lang, &begin, own, o, marg, cancel, Some(&stop))
    }

    /// Decodes the word (and the next) from the plan's distribution: (word, next, confidence, confidence of the next).
    fn decode_plan(
        &mut self,
        rel: &Arc<Release>,
        job: &Job,
        stats: &mut Stats,
        cancel: Option<Cancel>,
    ) -> Result<(String, String, f64, f64)> {
        let Job { plan, kind, pr, req, extras, extra_key, want_cache, precision, want_next, after, lex } = *job;
        let theta = self.theta_of(req, plan, precision);
        let max_tokens = self.opts.max_tokens;
        let (word_conf, marg_budget, marg_min_mass) = (self.opts.word_conf, self.opts.marg_budget, self.opts.marg_min_mass);
        let fit = rel.cache_fits.get(&plan).copied().unwrap_or_else(|| default_fit(Plan::Mix));
        let cache = if want_cache {
            #[cfg(test)]
            {
                self.cache_states += 1;
            }
            let caches = self.caches.as_mut().expect("the caches are there when they are wanted");
            let mut cs = caches.state(session_id(req), extras, extra_key);
            cs.add_sequence(&pr.target_ids);
            let mut states = HashMap::new();
            states.insert(Vec::new(), cs);
            Some(CachePaths { states, target: pr.target_ids.to_vec() })
        } else {
            None
        };
        let Engine { base, personal, llm, timer, tops, .. } = self;
        let slot = match kind {
            Kind::Personal => personal.as_mut().or(base.as_mut()),
            Kind::Base => base.as_mut(),
        }
        .expect("a release is loaded");
        let Slot { runner, gate, .. } = slot;
        if plan != Plan::Llm {
            let t = timer();
            runner.prepare(&pr.slm_ids)?;
            stats.slm += (timer() - t) * 1000.0;
        }
        let mut rows = PlanRows {
            plan,
            rel,
            runner: (plan != Plan::Llm).then_some(runner),
            llm: if plan != Plan::Slm { as_dyn(llm) } else { None },
            tops,
            prompt: &pr.llm_prompt,
            n_target: pr.target_ids.len(),
            gate: gate.as_ref(),
            fit,
            cache,
            memo: HashMap::new(),
            timer: &**timer,
            ms_slm: 0.0,
            ms_llm: 0.0,
        };
        let out = (|| -> Result<(String, String, f64, f64)> {
            let index = &rel.tokens.index;
            if let Some(after) = after {
                // inside a text: the likely words, weighed by how the text after the caret follows each
                let words = infill::nbest(&mut rows, index, &pr.r, infill::MAX_ROWS, cancel)?;
                let ranked = infill::fitting(words, &mut rows, after, infill::DIRECTLY)?;
                return Ok(match ranked.first() {
                    Some((w, c)) => (text_after(&w.text, &pr.r), String::new(), c.min(1.0), 0.0),
                    None => (String::new(), String::new(), 0.0, 0.0),
                });
            }
            let marg = Marg { theta: Some(theta), budget: marg_budget, min_mass: marg_min_mass, max_tokens };
            let confidence = |rows: &mut PlanRows, d: &Decoded, r: &[u8], path: &[u32]| -> Result<f64> {
                match word_conf {
                    WordConf::Greedy => Ok(d.conf),
                    WordConf::Marg => marginal(rows, index, d, r, path, &marg, cancel),
                }
            };
            let t_dp0 = timer();
            let mut d = decode(&mut rows, index, &pr.r, &[], max_tokens, cancel)?;
            let mut word = text_after(&d.produced, &pr.r);
            let mut conf = confidence(&mut rows, &d, &pr.r, &[])?;
            if let Some((lang, o)) = lex
                && let Some(p) =
                    Self::from_list(&mut rows, index, pr, &d, conf, lang, o, &marg, cancel, &**timer, (timer() - t_dp0) * 1000.0)?
            {
                if p.own {
                    conf = conf.max(p.chance);
                } else {
                    // another word of the list: its chance is the confidence, and the next word follows it
                    word = text_after(&p.t, &pr.r);
                    conf = p.chance;
                    d = Decoded { produced: p.t, conf: p.chance, ended: true, path: p.path, tokens: 0, eot: false };
                }
            }
            let (mut next, mut conf_next) = (String::new(), 0.0);
            if want_next && d.ended && !d.eot && conf >= theta {
                let d2 = decode(&mut rows, index, b"", &d.path, max_tokens, cancel)?;
                next = next_word_text(&d2.produced);
                conf_next = confidence(&mut rows, &d2, b"", &d.path)?;
            }
            Ok((word, next, conf, conf_next))
        })();
        stats.llm += rows.ms_llm;
        stats.slm += rows.ms_slm;
        if out.is_ok() {
            stats.rows = rows.memo.len();
        }
        out
    }

    // ---- words typed wrong ---------------------------------------------------------------------------------------------------------

    /// A word typed wrong at the caret, or just before it, with the right one: the answer's `fix`, None when there is none.
    fn fix(
        &mut self,
        rel: &Arc<Release>,
        req: &Request,
        out: &Answer,
        stats: &mut Stats,
        cancel: Option<Cancel>,
    ) -> Result<Option<FixAnswer>> {
        let (before, after) = (req.text.as_str(), req.after.as_deref().unwrap_or(""));
        if !is_nfc(before) || !is_nfc(after) {
            return Ok(None);
        }
        let Some(target) = fixes::word_at(before, after, req.apart, req.want != Want::Fix) else { return Ok(None) };
        if !target.open {
            return Ok(self.look(rel, &target, req, before, out, stats, cancel)?.0);
        }
        // The word before the one being typed may have been finished while a request was out (someone who types fast): it is looked at
        // once, before the one being typed; after that it is only told again when there is nothing newer to tell.
        let prev = fixes::word_at(&before[..target.start], "", false, false);
        let (told, fresh) = match prev {
            Some(p) => self.look(rel, &p, req, before, out, stats, cancel)?,
            None => (None, false),
        };
        if told.is_some() && fresh {
            return Ok(told);
        }
        // (Too little of a word to say, or one that a likely word begins with.)
        if target.typed.chars().count() >= fixes::OPEN_LETTERS
            && (!out.show || out.word.is_empty())
            && let (Some(now), _) = self.look(rel, &target, req, before, out, stats, cancel)?
        {
            return Ok(Some(now));
        }
        Ok(told)
    }

    /// (the fix of this word or None, whether it was worked out now rather than remembered).
    #[allow(clippy::too_many_arguments)]
    fn look(
        &mut self,
        rel: &Arc<Release>,
        target: &Target,
        req: &Request,
        before: &str,
        out: &Answer,
        stats: &mut Stats,
        cancel: Option<Cancel>,
    ) -> Result<(Option<FixAnswer>, bool)> {
        if !fixes::worth(target, before) {
            return Ok((None, false));
        }
        let sid = session_id(req);
        let (agents, mine) = sid.and_then(|s| self.session_low.get(s)).cloned().unwrap_or_default();
        let (reply, prev, doc) = (
            req.reply.as_deref().unwrap_or("").to_lowercase(),
            req.prev.as_deref().unwrap_or("").to_lowercase(),
            req.doc.as_deref().unwrap_or("").to_lowercase(),
        );
        let rest = if target.open { "" } else { before.get(target.start + target.typed.len()..).unwrap_or("") };
        let (earlier, tail) =
            (before[..target.start].to_lowercase(), if rest.is_empty() { target.tail.to_lowercase() } else { rest.to_lowercase() });
        if fixes::known(&target.typed, &[&reply, &agents], &[&prev, &doc, &mine, &earlier, &tail]) {
            return Ok((None, false));
        }
        if cancel.is_some_and(|c| c()) {
            return Err(Error::Cancelled);
        }
        if self.scorer.is_none() {
            self.scorer = Some(Scorer::bundled());
        }
        let pr = prepare(rel, &self.opts, &mut self.enc, req, &before[..target.start])?;
        let (_, lang, kind) = self.choose_plan(rel, &pr, req.switch.unwrap_or(true));
        let llm_up = self.llm_up();
        // A word still being typed that the suggestion takes for whole (it shows the next one) is looked at as a finished one.
        let going_on = target.open && !out.show;
        let mut key = LookKey {
            kind,
            llm: llm_up,
            ids: pr.slm_ids[pr.slm_ids.len().saturating_sub(64)..].to_vec(),
            lead: target.lead.clone(),
            typed: target.typed.clone(),
            tail: target.tail.chars().take(24).collect(),
            going_on,
        };
        let back = utf16_len(&before[target.start..]);
        if let Some(found) = self.looked.get(&key) {
            return Ok((told(found, target, back), false));
        }
        let t = (self.timer)();
        let runner = self.slot(kind).runner.at(&pr.slm_ids)?;
        stats.slm += ((self.timer)() - t) * 1000.0;

        let Engine { llm, enc, scorer, timer, clock, llm_down_until, llm_error, .. } = self;
        #[cfg(test)]
        let stub = &mut self.stub;
        let shared = RefCell::new(SmallShared { runner, eos: rel.eos, memo: HashMap::new(), ms: 0.0 });
        let timer: &dyn Fn() -> f64 = &**timer;
        let mut encode = |s: &str| enc.encode(s).map(|i| i.to_vec()).unwrap_or_default();
        let scorer = scorer.as_ref().expect("the scorer is made above");
        let check_open = going_on;
        let mut large_ms = 0.0;
        let mut large_memo: HashMap<Vec<u32>, Row> = HashMap::new();
        let mut run = |large: Option<&mut dyn LargeModel>, memo: &mut HashMap<Vec<u32>, Row>, ms: &mut f64| -> Result<Option<Fix>> {
            let mut w =
                Words { table: rel.tokens.chars(), index: &rel.tokens.index, encode: &mut encode, scorer, cancel, lang: lang.as_deref() };
            let mut small = SmallRows { shared: &shared, timer };
            let mut big = large.map(|llm| LargeRows {
                small: SmallRows { shared: &shared, timer },
                llm,
                prompt: &pr.llm_prompt,
                v: rel.v,
                memo: std::mem::take(memo),
                ms: 0.0,
            });
            #[cfg(test)]
            if let Some(stub) = stub.as_mut() {
                let r = stub(check_open, target, &mut small, big.as_mut().map(|b| b as &mut dyn Rows), lang.as_deref());
                if let Some(b) = big {
                    *ms += b.ms;
                    *memo = b.memo;
                }
                return r;
            }
            let large_rows = big.as_mut().map(|b| b as &mut dyn Rows);
            let r = if check_open {
                fixes::check_open(&mut small, large_rows, &mut w, target)
            } else {
                fixes::check_word(&mut small, large_rows, &mut w, target)
            };
            if let Some(b) = big {
                *ms += b.ms;
                *memo = b.memo;
            }
            r
        };
        let first = if llm_up { run(as_dyn(llm), &mut large_memo, &mut large_ms) } else { run(None, &mut large_memo, &mut large_ms) };
        let fix = match first {
            Err(e) if e.is_llm() && llm_up => {
                *llm_error = Some(e.to_string());
                if matches!(e, Error::LlmUnavailable(_)) {
                    *llm_down_until = clock() + LLM_BACKOFF;
                }
                key.llm = false; // remembered as the small model's alone
                run(None, &mut large_memo, &mut large_ms)?
            }
            other => other?,
        };
        stats.llm += large_ms;
        stats.slm += shared.borrow().ms;
        if cancel.is_some_and(|c| c()) {
            return Err(Error::Cancelled); // cut short: not remembered
        }
        let found: Found = fix.map(|f| (f.word, f.conf));
        let answer = told(&found, target, back);
        self.looked.insert(key, found);
        while self.looked.len() > LOOKED {
            self.looked.pop_oldest();
        }
        Ok((answer, true))
    }
}

/// The input of one decoding.
#[derive(Clone, Copy)]
struct Job<'a> {
    plan: Plan,
    kind: Kind,
    pr: &'a Prepared,
    req: &'a Request,
    extras: &'a [Vec<u32>],
    extra_key: u64,
    want_cache: bool,
    precision: f64,
    want_next: bool,
    after: Option<&'a [u32]>,
    /// The word list's words for the language and what to do with them (a request that asks for them).
    lex: Option<&'a (Arc<Lang>, WordsOptions)>,
}

/// The answer to a request that has nothing to say (or only a fix to look for).
fn empty_answer() -> Answer {
    Answer {
        word: String::new(),
        next: String::new(),
        conf: 0.0,
        conf_next: 0.0,
        theta: 1.0,
        show: false,
        show_next: false,
        plan: Plan::Slm,
        lang: None,
        model: None,
        fix: None,
        rows: 0,
        ms: Millis::default(),
    }
}
