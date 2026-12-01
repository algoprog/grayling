//! The small model (`model.py`, `graph.py`, `ort_slm.py`, and `SlmRunner` of `engine.py`): a next-token model run on the CPU, one chunk of
//! new tokens at a time, with an incremental [`State`].
//!
//! Layers are `c` (a double-gated short convolution) or `a` (grouped-query attention with QK-norm and partial rotary, full or over a
//! sliding window), each followed by a SwiGLU MLP, with RMSNorm before them and, when `sandwich` is set, after them; the embedding may be
//! factorised (ids -> rank -> d) and is shared with the output layer. The numbers are `ort_slm.py`'s within rounding.
//!
//! The weights are used where they lie: a model file is mapped into memory ("native") and the tensors are `&[f32]` views of the mapping
//! (a tensor that is not 4-byte aligned, or is not `f32`, is copied once), or the model owns the bytes it was given (`from_bytes`, for a
//! web page). The 248,326-row output table is read once per token, so it is the biggest cost; it and the layers' products are split over
//! a small pool of parked threads when there are several.
//!
//! The state is never changed in place and is cheap to clone: the convolutions' last values and the attention layers' keys and values are
//! behind `Arc`s, the keys and values in blocks of `BLOCK` positions, so a step copies at most the one block it extends.

use std::collections::HashMap;
#[cfg(feature = "native")]
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use crate::config::{Kind, SlmConfig};
use crate::simd;
use crate::{Error, Result};

/// The specials the model never predicts as a next token (`<bos>`, `<agent>`, `<user>`, `<doc>`); only `<unk>` and `<eos>` are outputs.
const NEVER_PREDICT: [usize; 4] = [1, 3, 4, 5];
/// Contexts kept before the last one by a [`SlmRunner`].
const PAST_CONTEXTS: usize = 6;
/// Positions in one block of an attention layer's cached keys and values.
const BLOCK: usize = 32;
/// Below this many multiply-adds a product is not worth waking the pool for (the dispatch costs some microseconds).
const PAR_MIN_WORK: usize = 1 << 17;
/// Queries per group of the prompt's attention (a group is one product of `GROUP * heads / kv_heads` rows).
const GROUP: usize = 16;
/// Floats of scratch a thread keeps after a call (16 MB).
const MAX_KEPT_SCRATCH: usize = 4 << 20;
/// Rows of the output table one task reads at least.
const OUT_CHUNK_MIN: usize = 2048;
/// Steps a runner keeps for the context it has (past this the paths are made again as asked for).
const MAX_STEPS: usize = 24;
/// Sequences one batched step takes at most.
const MANY_MAX: usize = 6;

// ---- threads -------------------------------------------------------------------------------------------------------------------

struct Job {
    f: *const (dyn Fn(usize) + Sync),
    n: usize,
    next: AtomicUsize,
    left: AtomicUsize,
    panicked: AtomicBool,
}

// SAFETY: `f` is only called while `Pool::run` (which owns the closure) waits for `left` to reach 0.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

struct Inner {
    generation: u64,
    job: Option<Arc<Job>>,
    quit: bool,
}

struct Shared {
    inner: Mutex<Inner>,
    wake: Condvar,
    done: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs tasks of the job until none is left to take.
    fn work(&self, job: &Job) {
        loop {
            let i = job.next.fetch_add(1, Ordering::Relaxed);
            if i >= job.n {
                break;
            }
            // SAFETY: i < n, so `Pool::run` is still waiting and the closure is alive
            let f = unsafe { &*job.f };
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(i))).is_err() {
                job.panicked.store(true, Ordering::Relaxed);
            }
            if job.left.fetch_sub(1, Ordering::AcqRel) == 1 {
                // the lock is taken so that the waiter cannot miss this between its check and its wait
                drop(self.lock());
                self.done.notify_all();
            }
        }
    }
}

/// Threads that sleep on a condition variable until a job comes (they never spin). `run` is done by the caller and the workers together;
/// with one thread nothing is spawned and `run` is a loop.
struct Pool {
    shared: Arc<Shared>,
    workers: Vec<std::thread::JoinHandle<()>>,
    /// One job at a time: a second caller (or a task that asks for a job) runs its tasks itself.
    gate: Mutex<()>,
}

impl Pool {
    fn new(threads: usize) -> Pool {
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner { generation: 0, job: None, quit: false }),
            wake: Condvar::new(),
            done: Condvar::new(),
        });
        let mut workers = Vec::new();
        for i in 1..threads {
            let s = shared.clone();
            let spawned = std::thread::Builder::new().name(format!("grayling-slm-{i}")).spawn(move || {
                let mut seen = 0;
                loop {
                    let job = {
                        let mut g = s.lock();
                        loop {
                            if g.quit {
                                return;
                            }
                            if g.generation != seen {
                                seen = g.generation;
                                break g.job.clone();
                            }
                            g = s.wake.wait(g).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    if let Some(job) = job {
                        s.work(&job);
                    }
                }
            });
            match spawned {
                Ok(h) => workers.push(h),
                Err(_) => break, // a platform without threads: fewer helpers, the same answers
            }
        }
        Pool { shared, workers, gate: Mutex::new(()) }
    }

    /// How many threads `run` may use (the caller counts).
    fn size(&self) -> usize {
        self.workers.len() + 1
    }

    /// Calls `f(0..n)`, each index once, on the threads of the pool; returns when all are done.
    fn run(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        let serial = || (0..n).for_each(f);
        if n <= 1 || self.workers.is_empty() {
            return serial();
        }
        let Ok(_gate) = self.gate.try_lock() else {
            return serial();
        };
        // SAFETY: only the lifetime is erased; this function does not return before every started task has finished (`left` is 0), and
        // a worker that comes late finds `next >= n` and does not call `f`.
        let f: *const (dyn Fn(usize) + Sync) =
            unsafe { std::mem::transmute::<&(dyn Fn(usize) + Sync), &'static (dyn Fn(usize) + Sync)>(f) };
        let job = Arc::new(Job { f, n, next: AtomicUsize::new(0), left: AtomicUsize::new(n), panicked: AtomicBool::new(false) });
        {
            let mut g = self.shared.lock();
            g.job = Some(job.clone());
            g.generation += 1;
        }
        self.shared.wake.notify_all();
        self.shared.work(&job);
        let mut g = self.shared.lock();
        while job.left.load(Ordering::Acquire) != 0 {
            g = self.shared.done.wait(g).unwrap_or_else(|e| e.into_inner());
        }
        g.job = None;
        drop(g);
        if job.panicked.load(Ordering::Relaxed) {
            panic!("a task of the small model panicked");
        }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.lock().quit = true;
        self.shared.wake.notify_all();
        for h in self.workers.drain(..) {
            let _ = h.join();
        }
    }
}

/// A value that tasks on several threads may share although it holds raw pointers (each task touches its own part).
struct Sharable<T>(T);
// SAFETY: used only for pointers to disjoint regions and to data that outlives the pool job
unsafe impl<T> Sync for Sharable<T> {}
unsafe impl<T> Send for Sharable<T> {}

impl<T> Sharable<T> {
    /// (A method, so that a closure captures the whole wrapper and not the field.)
    fn get(&self) -> &T {
        &self.0
    }
}

// ---- weights -------------------------------------------------------------------------------------------------------------------------

/// A read-only run of `f32`s inside the model's weights (the mapping or the owned bytes, or a copy the model keeps).
#[derive(Clone, Copy)]
struct Tensor {
    ptr: *const f32,
    len: usize,
}

// SAFETY: the data is never written, and `Slm` keeps what it points into alive and in place
unsafe impl Send for Tensor {}
unsafe impl Sync for Tensor {}

impl Tensor {
    /// The address `off` floats in (a method, so that a closure that uses it captures the whole tensor).
    fn at(&self, off: usize) -> *const f32 {
        self.ptr.wrapping_add(off)
    }

    fn s(&self) -> &[f32] {
        // SAFETY: `ptr` points to `len` initialised floats that live as long as the `Slm` that holds this tensor
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

enum Store {
    #[cfg(feature = "native")]
    Mapped(memmap2::Mmap),
    Owned(Vec<u8>),
}

impl Store {
    fn bytes(&self) -> &[u8] {
        match self {
            #[cfg(feature = "native")]
            Store::Mapped(m) => m,
            Store::Owned(v) => v,
        }
    }
}

enum Mixer {
    Conv { in_proj: Tensor, conv: Tensor, out_proj: Tensor },
    Attn { q: Tensor, k: Tensor, v: Tensor, o: Tensor, q_norm: Option<Tensor>, k_norm: Option<Tensor>, window: usize },
}

struct Layer {
    mixer: Mixer,
    gate: Tensor,
    up: Tensor,
    down: Tensor,
    n1: Tensor,
    n2: Tensor,
    p1: Option<Tensor>,
    p2: Option<Tensor>,
}

struct Net {
    embed: Tensor,
    emb_proj: Option<Tensor>,
    layers: Vec<Layer>,
    norm: Tensor,
    /// The rotary tables, `[max_len, rot / 2]`.
    cos: Vec<f32>,
    sin: Vec<f32>,
}

struct Reader<'a> {
    st: safetensors::SafeTensors<'a>,
    copies: Vec<Vec<f32>>,
}

impl Reader<'_> {
    /// The named tensor with this shape, as `f32`s: in place when aligned, else copied.
    fn get(&mut self, name: &str, shape: &[usize]) -> Result<Tensor> {
        use safetensors::Dtype;
        let t = self.st.tensor(name).map_err(|_| Error::Model(format!("the weights do not fit the config: missing {name}")))?;
        if t.shape() != shape {
            return Err(Error::Model(format!("the weights do not fit the config: {name} is {:?}, expected {:?}", t.shape(), shape)));
        }
        let data = t.data();
        let n: usize = shape.iter().product();
        let aligned = (data.as_ptr() as usize).is_multiple_of(4);
        match t.dtype() {
            Dtype::F32 if aligned && cfg!(target_endian = "little") => Ok(Tensor { ptr: data.as_ptr() as *const f32, len: n }),
            Dtype::F32 | Dtype::F16 | Dtype::BF16 => {
                let v: Vec<f32> = match t.dtype() {
                    Dtype::F32 => data.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect(),
                    Dtype::F16 => data.chunks_exact(2).map(|b| half::f16::from_le_bytes([b[0], b[1]]).to_f32()).collect(),
                    _ => data.chunks_exact(2).map(|b| half::bf16::from_le_bytes([b[0], b[1]]).to_f32()).collect(),
                };
                let tensor = Tensor { ptr: v.as_ptr(), len: v.len() };
                self.copies.push(v); // (a Vec moved keeps its heap buffer where it was)
                Ok(tensor)
            }
            other => Err(Error::Model(format!("the weights do not fit the config: {name} is {other:?}, not a float tensor"))),
        }
    }
}

fn rope_tables(rot: usize, max_len: usize, theta: f64) -> (Vec<f32>, Vec<f32>) {
    // The same arithmetic as the Python tables (float32 throughout, as torch and NumPy do), then cos and sin of those angles.
    let half = rot / 2;
    let inv: Vec<f32> = (0..half).map(|i| 1.0f32 / (theta as f32).powf((2 * i) as f32 / rot as f32)).collect();
    let mut cos = Vec::with_capacity(max_len * half);
    let mut sin = Vec::with_capacity(max_len * half);
    for p in 0..max_len {
        for &f in &inv {
            let ang = (p as f32 * f) as f64;
            cos.push(ang.cos() as f32);
            sin.push(ang.sin() as f32);
        }
    }
    (cos, sin)
}

fn build(cfg: &SlmConfig, bytes: &[u8]) -> Result<(Net, Vec<Vec<f32>>)> {
    cfg.validate()?;
    let st = safetensors::SafeTensors::deserialize(bytes).map_err(|e| Error::Model(format!("model.safetensors cannot be read: {e}")))?;
    let mut r = Reader { st, copies: Vec::new() };
    let (d, hd) = (cfg.d, cfg.head_dim());
    if cfg.rot_dim() > hd {
        return Err(Error::Model("the small model's configuration is not usable: rotary is more than the head".into()));
    }
    let emb = cfg.emb_rank;
    let embed = r.get("embed.weight", &[cfg.vocab, if emb > 0 { emb } else { d }])?;
    let emb_proj = if emb > 0 { Some(r.get("emb_proj.weight", &[d, emb])?) } else { None };
    let mut layers = Vec::new();
    for (i, kind) in cfg.layer_types().into_iter().enumerate() {
        let p = format!("blocks.{i}.");
        let mixer = match kind {
            Kind::Conv => Mixer::Conv {
                in_proj: r.get(&format!("{p}mixer.in_proj.weight"), &[3 * d, d])?,
                conv: r.get(&format!("{p}mixer.conv"), &[cfg.kernel, d])?,
                out_proj: r.get(&format!("{p}mixer.out_proj.weight"), &[d, d])?,
            },
            Kind::Full | Kind::Sliding => {
                let q = r.get(&format!("{p}mixer.q_proj.weight"), &[cfg.heads * hd, d])?;
                let k = r.get(&format!("{p}mixer.k_proj.weight"), &[cfg.kv_heads * hd, d])?;
                let v = r.get(&format!("{p}mixer.v_proj.weight"), &[cfg.kv_heads * hd, d])?;
                let o = r.get(&format!("{p}mixer.o_proj.weight"), &[d, cfg.heads * hd])?;
                let (q_norm, k_norm) = if cfg.qk_norm {
                    (Some(r.get(&format!("{p}mixer.q_norm.weight"), &[hd])?), Some(r.get(&format!("{p}mixer.k_norm.weight"), &[hd])?))
                } else {
                    (None, None)
                };
                Mixer::Attn { q, k, v, o, q_norm, k_norm, window: if kind == Kind::Sliding { cfg.window } else { 0 } }
            }
        };
        let gate = r.get(&format!("{p}mlp.gate.weight"), &[cfg.ffn, d])?;
        let up = r.get(&format!("{p}mlp.up.weight"), &[cfg.ffn, d])?;
        let down = r.get(&format!("{p}mlp.down.weight"), &[d, cfg.ffn])?;
        let n1 = r.get(&format!("{p}n1.weight"), &[d])?;
        let n2 = r.get(&format!("{p}n2.weight"), &[d])?;
        let (p1, p2) = if cfg.sandwich {
            (Some(r.get(&format!("{p}p1.weight"), &[d])?), Some(r.get(&format!("{p}p2.weight"), &[d])?))
        } else {
            (None, None)
        };
        layers.push(Layer { mixer, gate, up, down, n1, n2, p1, p2 });
    }
    let norm = r.get("norm.weight", &[d])?;
    let (cos, sin) = rope_tables(cfg.rot_dim(), cfg.max_len, cfg.rope_theta);
    Ok((Net { embed, emb_proj, layers, norm, cos, sin }, r.copies))
}

// ---- the state -------------------------------------------------------------------------------------------------------------------

/// Keys and values of up to `BLOCK` positions, `[kv_head][position][head_dim]`.
struct Block {
    len: usize,
    k: Vec<f32>,
    v: Vec<f32>,
}

/// The cached keys and values of one attention layer: absolute positions `base ..`, in blocks (all full but the last).
#[derive(Clone)]
struct Kv {
    base: usize,
    blocks: Vec<Arc<Block>>,
}

impl Kv {
    #[cfg(test)]
    fn end(&self) -> usize {
        self.base + self.blocks.iter().map(|b| b.len).sum::<usize>()
    }

    /// These keys and values and `take` more positions (rows `from..` of `k`, `v`, each `[kv_heads * hd]` wide), sharing every full block.
    fn extended(&self, kv_heads: usize, hd: usize, k: &[f32], v: &[f32], t: usize) -> Kv {
        let mut blocks = self.blocks.clone();
        let mut at = 0;
        let width = kv_heads * hd;
        let add = |old: Option<&Block>, at: usize, take: usize| -> Block {
            let old_len = old.map_or(0, |b| b.len);
            let len = old_len + take;
            let mut nk = vec![0f32; kv_heads * len * hd];
            let mut nv = vec![0f32; kv_heads * len * hd];
            for h in 0..kv_heads {
                let dst = h * len * hd;
                if let Some(b) = old {
                    nk[dst..dst + old_len * hd].copy_from_slice(&b.k[h * old_len * hd..(h + 1) * old_len * hd]);
                    nv[dst..dst + old_len * hd].copy_from_slice(&b.v[h * old_len * hd..(h + 1) * old_len * hd]);
                }
                for j in 0..take {
                    let src = (at + j) * width + h * hd;
                    let o = dst + (old_len + j) * hd;
                    nk[o..o + hd].copy_from_slice(&k[src..src + hd]);
                    nv[o..o + hd].copy_from_slice(&v[src..src + hd]);
                }
            }
            Block { len, k: nk, v: nv }
        };
        if let Some(last) = blocks.last().filter(|b| b.len < BLOCK) {
            let take = (BLOCK - last.len).min(t);
            let nb = add(Some(last), 0, take);
            *blocks.last_mut().expect("there is a last block") = Arc::new(nb);
            at = take;
        }
        while at < t {
            let take = (t - at).min(BLOCK);
            blocks.push(Arc::new(add(None, at, take)));
            at += take;
        }
        Kv { base: self.base, blocks }
    }

    /// Without the leading blocks that lie before the last `keep` positions up to `end`.
    fn trimmed(&self, keep: usize, end: usize) -> Kv {
        let mut kv = self.clone();
        let need = end.saturating_sub(keep);
        let mut drop_n = 0;
        while drop_n + 1 < kv.blocks.len() && kv.base + (drop_n + 1) * BLOCK <= need {
            drop_n += 1;
        }
        kv.blocks.drain(..drop_n);
        kv.base += drop_n * BLOCK;
        kv
    }
}

#[derive(Clone)]
enum LayerState {
    /// A convolution of length 1 has none.
    None,
    /// The last `kernel - 1` values of `B * x`, `[kernel - 1, d]`.
    Conv(Arc<[f32]>),
    Attn(Kv),
}

/// The tokens the model has read and, per layer, what it keeps of them. Never changed in place; a clone shares everything.
#[derive(Clone)]
pub struct State {
    pos: usize,
    layers: Arc<[LayerState]>,
}

impl State {
    /// The number of tokens read.
    pub fn len(&self) -> usize {
        self.pos
    }

    pub fn is_empty(&self) -> bool {
        self.pos == 0
    }
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "State({} tokens)", self.pos)
    }
}

// ---- the model -------------------------------------------------------------------------------------------------------------------

/// The small model. `Send + Sync`: several threads may run it at once (each call has its own buffers; the pool serves one at a time).
pub struct Slm {
    cfg: SlmConfig,
    net: Net,
    threads: usize,
    pool: Pool,
    // What the tensors point into: dropped after the pool's threads have stopped.
    _copies: Vec<Vec<f32>>,
    _store: Store,
}

impl Slm {
    /// The model with the weights of a `model.safetensors`, mapped into memory (the file must not be changed while the model is loaded).
    /// `threads`: 0 is `min(4, cores)`, 1 spawns nothing.
    #[cfg(feature = "native")]
    pub fn load(cfg: &SlmConfig, weights: &Path, threads: usize) -> Result<Slm> {
        let file = std::fs::File::open(weights).map_err(|e| Error::Model(format!("{}: {e}", weights.display())))?;
        // SAFETY: the usual contract of a mapped file: nobody truncates or rewrites it while it is mapped (releases are replaced by
        // renaming a new file over the old one, which leaves this mapping alone).
        let map = unsafe { memmap2::Mmap::map(&file) }.map_err(|e| Error::Model(format!("{}: {e}", weights.display())))?;
        Self::with_store(cfg, Store::Mapped(map), threads)
    }

    /// The model with weights it owns (a `model.safetensors` read into memory).
    pub fn from_bytes(cfg: &SlmConfig, weights: Vec<u8>, threads: usize) -> Result<Slm> {
        Self::with_store(cfg, Store::Owned(weights), threads)
    }

    fn with_store(cfg: &SlmConfig, store: Store, threads: usize) -> Result<Slm> {
        let (net, copies) = build(cfg, store.bytes())?;
        let want = if !cfg!(feature = "native") {
            1
        } else if threads == 0 {
            std::thread::available_parallelism().map_or(1, |n| n.get()).min(4)
        } else {
            threads
        };
        let pool = Pool::new(want);
        Ok(Slm { cfg: cfg.clone(), net, threads: pool.size(), pool, _copies: copies, _store: store })
    }

    pub fn config(&self) -> &SlmConfig {
        &self.cfg
    }

    /// How many threads a product may use.
    pub fn threads(&self) -> usize {
        self.threads
    }

    /// The state before the first token.
    pub fn init_state(&self) -> State {
        let cfg = &self.cfg;
        let layers: Vec<LayerState> = self
            .net
            .layers
            .iter()
            .map(|l| match l.mixer {
                Mixer::Conv { .. } if cfg.kernel > 1 => LayerState::Conv(vec![0f32; (cfg.kernel - 1) * cfg.d].into()),
                Mixer::Conv { .. } => LayerState::None,
                Mixer::Attn { .. } => LayerState::Attn(Kv { base: 0, blocks: Vec::new() }),
            })
            .collect();
        State { pos: 0, layers: layers.into() }
    }

    fn check_state(&self, st: &State) -> Result<()> {
        let ok = st.layers.len() == self.net.layers.len()
            && st.layers.iter().zip(&self.net.layers).all(|(s, l)| match (s, &l.mixer) {
                (LayerState::None, Mixer::Conv { .. }) => self.cfg.kernel == 1,
                (LayerState::Conv(c), Mixer::Conv { .. }) => c.len() == (self.cfg.kernel.max(1) - 1) * self.cfg.d,
                (LayerState::Attn(_), Mixer::Attn { .. }) => true,
                _ => false,
            });
        if ok { Ok(()) } else { Err(Error::Request("this state is of another model".into())) }
    }

    /// Feeds `ids` after `state` (a fresh one if `None`): the last token's logits over the whole vocabulary, with the specials that are
    /// never predicted at -inf, and the new state. `state` is not changed.
    pub fn last_logits(&self, ids: &[u32], state: Option<&State>) -> Result<(Vec<f32>, State)> {
        let mut out = vec![0f32; self.cfg.vocab];
        let st = self.logits_into(ids, state, &mut out)?;
        Ok((out, st))
    }

    /// As [`Slm::last_logits`], as log-probabilities (the log-softmax of the logits).
    pub fn last_logprobs(&self, ids: &[u32], state: Option<&State>) -> Result<(Vec<f32>, State)> {
        let (mut row, st) = self.last_logits(ids, state)?;
        log_softmax(&mut row);
        Ok((row, st))
    }

    /// The log-probabilities in an `Arc` (one copy of the row, about 50 microseconds for 248,326 floats).
    fn last_logprobs_arc(&self, ids: &[u32], state: Option<&State>) -> Result<(Arc<[f32]>, State)> {
        let (row, st) = self.last_logprobs(ids, state)?;
        Ok((row.into(), st))
    }

    /// One token after each of several states at once (`toks[i]` after `states[i]`): the log-probabilities of the next token after each, and
    /// the new states. The sequences share the products over the weights (the output table is read once for every four of them), so a few
    /// cost little more than one. The same numbers as one call each, within rounding.
    pub fn step_many(&self, toks: &[u32], states: &[&State]) -> Result<Vec<(Arc<[f32]>, State)>> {
        if toks.len() != states.len() {
            return Err(Error::Request("a token for each state".into()));
        }
        match toks.len() {
            0 => return Ok(Vec::new()),
            1 => return self.last_logprobs_arc(toks, Some(states[0])).map(|r| vec![r]),
            _ => {}
        }
        let (z, new_states) = self.body_many(toks, states)?;
        let (bn, vocab) = (toks.len(), self.cfg.vocab);
        let mut out = vec![0f32; bn * vocab];
        self.output_many(&z, bn, &mut out);
        Ok(out
            .chunks_exact_mut(vocab)
            .zip(new_states)
            .map(|(row, st)| {
                for i in NEVER_PREDICT {
                    row[i] = f32::NEG_INFINITY;
                }
                log_softmax(row);
                (Arc::from(&*row), st)
            })
            .collect())
    }

    /// The body and the output layer of one call timed apart (for the benchmark): `(body, output layer, new state)`.
    #[doc(hidden)]
    pub fn timed_step(&self, ids: &[u32], state: Option<&State>) -> Result<(std::time::Duration, std::time::Duration, State)> {
        let fresh;
        let state = match state {
            Some(s) => s,
            None => {
                fresh = self.init_state();
                &fresh
            }
        };
        let t0 = std::time::Instant::now();
        let (z, st) = self.body(ids, state)?;
        let t1 = std::time::Instant::now();
        let mut out = vec![0f32; self.cfg.vocab];
        self.output(&z, &mut out);
        Ok((t1 - t0, t1.elapsed(), st))
    }

    fn logits_into(&self, ids: &[u32], state: Option<&State>, out: &mut [f32]) -> Result<State> {
        let fresh;
        let state = match state {
            Some(s) => s,
            None => {
                fresh = self.init_state();
                &fresh
            }
        };
        let (z, st) = self.body(ids, state)?;
        self.output(&z, out);
        for i in NEVER_PREDICT {
            out[i] = f32::NEG_INFINITY;
        }
        Ok(st)
    }

    // ---- products ------------------------------------------------------------------------------------------------------------

    /// `outs[j] = a · jobs[j].weightᵀ` for `a` `[t, k]`: the jobs share their input and one dispatch of the pool.
    fn linears<const J: usize>(&self, a: &[f32], t: usize, k: usize, jobs: [(Tensor, usize, &mut [f32]); J]) {
        assert!(a.len() >= t * k);
        let mut raw = [(std::ptr::null::<f32>(), 0usize, std::ptr::null_mut::<f32>()); J];
        for (slot, (w, n, out)) in raw.iter_mut().zip(jobs) {
            assert!(w.len >= n * k && out.len() >= t * n, "a product's buffers are too short");
            *slot = (w.ptr, n, out.as_mut_ptr());
        }
        let total: usize = raw.iter().map(|r| r.1).sum();
        if self.threads < 2 || t * k * total < PAR_MIN_WORK {
            for (w, n, out) in raw {
                // SAFETY: the lengths were checked; the buffers are distinct
                unsafe { simd::matmul_nt_cols(a.as_ptr(), t, k, w, out, n, 0, n) };
            }
            return;
        }
        let nr = simd::panel_width();
        let chunk = total.div_ceil(self.threads * 3).next_multiple_of(nr).max(nr);
        let mut tasks = Vec::new();
        for (j, r) in raw.iter().enumerate() {
            let mut n0 = 0;
            while n0 < r.1 {
                let n1 = (n0 + chunk).min(r.1);
                tasks.push((j, n0, n1));
                n0 = n1;
            }
        }
        let raw = Sharable(raw);
        self.pool.run(tasks.len(), &|i| {
            let (j, n0, n1) = tasks[i];
            let (w, n, out) = raw.get()[j];
            // SAFETY: the lengths were checked above; each task writes its own columns
            unsafe { simd::matmul_nt_cols(a.as_ptr(), t, k, w, out, n, n0, n1) };
        });
    }

    /// The output layer: `out[i] = dot(embed row i, z)` for the whole vocabulary.
    fn output(&self, z: &[f32], out: &mut [f32]) {
        let table = self.net.embed;
        let cols = z.len();
        let rows = out.len();
        if self.threads < 2 || rows * cols < 4 * OUT_CHUNK_MIN * 16 {
            simd::dot_rows(table.s(), cols, z, out);
            return;
        }
        let chunk = rows.div_ceil(self.threads * 4).max(OUT_CHUNK_MIN).next_multiple_of(8);
        let tasks = rows.div_ceil(chunk);
        let dst = Sharable(out.as_mut_ptr());
        self.pool.run(tasks, &|i| {
            let r0 = i * chunk;
            let n = chunk.min(rows - r0);
            // SAFETY: rows r0..r0+n are inside the table and `out`; each task writes its own
            unsafe { simd::dot_rows_multi(table.at(r0 * cols), n, cols, z.as_ptr(), cols, 1, dst.get().add(r0), n) };
        });
    }

    /// The output layer for `bn` vectors (`z`: `[bn, cols]`) into `out` (`[bn, vocab]`): each part of the table is read once for every four.
    fn output_many(&self, z: &[f32], bn: usize, out: &mut [f32]) {
        let table = self.net.embed;
        let cols = z.len() / bn;
        let rows = out.len() / bn;
        let dst = Sharable(out.as_mut_ptr());
        // a part of the table small enough to stay in the cache while the other groups of four read it
        let chunk = if bn > 4 { OUT_CHUNK_MIN } else { rows.div_ceil(self.threads.max(1) * 4).max(OUT_CHUNK_MIN) }.next_multiple_of(8);
        let tasks = rows.div_ceil(chunk);
        let run = |i: usize| {
            let r0 = i * chunk;
            let n = chunk.min(rows - r0);
            let mut v0 = 0;
            while v0 < bn {
                let nv = (bn - v0).min(4);
                // SAFETY: rows r0..r0+n of the table and of each of the vectors' outputs are inside their buffers; each task writes its own
                unsafe {
                    simd::dot_rows_multi(
                        table.at(r0 * cols),
                        n,
                        cols,
                        z.as_ptr().add(v0 * cols),
                        cols,
                        nv,
                        dst.get().add(v0 * rows + r0),
                        rows,
                    )
                };
                v0 += nv;
            }
        };
        if self.threads < 2 || rows * cols * bn < 4 * OUT_CHUNK_MIN * 16 {
            (0..tasks).for_each(run);
        } else {
            self.pool.run(tasks, &run);
        }
    }

    fn norm_rows(&self, x: &[f32], w: Tensor, rows: usize, out: &mut [f32]) {
        let d = self.cfg.d;
        let eps = self.cfg.norm_eps as f32;
        for r in 0..rows {
            simd::rms_norm(&x[r * d..(r + 1) * d], w.s(), eps, &mut out[r * d..(r + 1) * d]);
        }
    }

    // ---- the body ------------------------------------------------------------------------------------------------------------

    /// Feeds `ids` after `state`: the last token's final hidden state taken to the embedding's width (the output layer's first
    /// factor), and the new state.
    fn body(&self, ids: &[u32], state: &State) -> Result<(Vec<f32>, State)> {
        let cfg = &self.cfg;
        let t = ids.len();
        if t == 0 {
            return Err(Error::Request("no tokens to read".into()));
        }
        self.check_state(state)?;
        let pos = state.pos;
        if pos + t > cfg.max_len {
            return Err(Error::Request(format!("sequence longer than max_len ({})", cfg.max_len)));
        }
        let (d, e) = (cfg.d, if cfg.emb_rank > 0 { cfg.emb_rank } else { cfg.d });
        let mut emb = vec![0f32; t * e];
        for (row, &id) in emb.chunks_exact_mut(e).zip(ids) {
            let id = id as usize;
            if id >= cfg.vocab {
                return Err(Error::Request(format!("token id {id} is outside the vocabulary ({})", cfg.vocab)));
            }
            row.copy_from_slice(&self.net.embed.s()[id * e..(id + 1) * e]);
        }
        with_scratch(|sc| {
            let mut x = match self.net.emb_proj {
                Some(proj) => {
                    let mut x = vec![0f32; t * d];
                    self.linears(&emb, t, e, [(proj, d, &mut x)]);
                    x
                }
                None => emb,
            };
            let mut new_layers = Vec::with_capacity(self.net.layers.len());
            let last = self.net.layers.len() - 1;
            let ffn = cfg.ffn;
            for (li, layer) in self.net.layers.iter().enumerate() {
                // The last layer's output only matters at the last position (the state it leaves needs the others' keys, values and
                // convolution inputs, which the mixer makes, but not their MLP).
                let ro = if li == last { t - 1 } else { 0 };
                let rows = t - ro;
                self.norm_rows(&x, layer.n1, t, buf(&mut sc.h, t * d));
                // the mixer leaves its output (rows ro..t) in sc.m
                let ls = match &layer.mixer {
                    Mixer::Conv { in_proj, conv, out_proj } => self.conv(sc, t, ro, [*in_proj, *conv, *out_proj], &state.layers[li]),
                    Mixer::Attn { q, k, v, o, q_norm, k_norm, window } => {
                        self.attention(sc, t, ro, pos, [*q, *k, *v, *o], [*q_norm, *k_norm], *window, &state.layers[li])
                    }
                };
                new_layers.push(ls);
                match layer.p1 {
                    Some(p1) => {
                        self.norm_rows(&sc.m, p1, rows, buf(&mut sc.tmp, rows * d));
                        simd::add_assign(&mut x[ro * d..], &sc.tmp[..rows * d]);
                    }
                    None => simd::add_assign(&mut x[ro * d..], &sc.m[..rows * d]),
                }
                // the MLP
                self.norm_rows(&x[ro * d..], layer.n2, rows, buf(&mut sc.h, rows * d));
                let (gate, up) = (buf(&mut sc.gate, rows * ffn), buf(&mut sc.up, rows * ffn));
                self.linears(&sc.h, rows, d, [(layer.gate, ffn, gate), (layer.up, ffn, up)]);
                simd::silu_mul(&sc.gate[..rows * ffn], &sc.up[..rows * ffn], buf(&mut sc.act, rows * ffn));
                self.linears(&sc.act, rows, ffn, [(layer.down, d, buf(&mut sc.m, rows * d))]);
                match layer.p2 {
                    Some(p2) => {
                        self.norm_rows(&sc.m, p2, rows, buf(&mut sc.tmp, rows * d));
                        simd::add_assign(&mut x[ro * d..], &sc.tmp[..rows * d]);
                    }
                    None => simd::add_assign(&mut x[ro * d..], &sc.m[..rows * d]),
                }
            }
            // the final norm of the last token, then the first factor of the output layer
            let mut z0 = vec![0f32; d];
            simd::rms_norm(&x[(t - 1) * d..], self.net.norm.s(), cfg.norm_eps as f32, &mut z0);
            let z = match self.net.emb_proj {
                Some(proj) => {
                    let mut z = vec![0f32; e];
                    for (i, &zi) in z0.iter().enumerate() {
                        simd::axpy(zi, &proj.s()[i * e..(i + 1) * e], &mut z);
                    }
                    z
                }
                None => z0,
            };
            Ok((z, State { pos: pos + t, layers: new_layers.into() }))
        })
    }

    /// As [`Slm::body`] for several sequences of one token each: `toks[i]` after `states[i]`. What the sequences share (the norms, the
    /// projections, the MLPs, the output factor) is computed for all of them at once; what is theirs (the convolution's last values, the
    /// attention's keys and values) one by one. Returns `[bn, e]` (the output layer's first factor of each) and the new states.
    fn body_many(&self, toks: &[u32], states: &[&State]) -> Result<(Vec<f32>, Vec<State>)> {
        let cfg = &self.cfg;
        let bn = toks.len();
        for st in states {
            self.check_state(st)?;
            if st.pos + 1 > cfg.max_len {
                return Err(Error::Request(format!("sequence longer than max_len ({})", cfg.max_len)));
            }
        }
        let (d, e) = (cfg.d, if cfg.emb_rank > 0 { cfg.emb_rank } else { cfg.d });
        let mut emb = vec![0f32; bn * e];
        for (row, &id) in emb.chunks_exact_mut(e).zip(toks) {
            let id = id as usize;
            if id >= cfg.vocab {
                return Err(Error::Request(format!("token id {id} is outside the vocabulary ({})", cfg.vocab)));
            }
            row.copy_from_slice(&self.net.embed.s()[id * e..(id + 1) * e]);
        }
        with_scratch(|sc| {
            let mut x = match self.net.emb_proj {
                Some(proj) => {
                    let mut x = vec![0f32; bn * d];
                    self.linears(&emb, bn, e, [(proj, d, &mut x)]);
                    x
                }
                None => emb,
            };
            let mut new_layers: Vec<Vec<LayerState>> = (0..bn).map(|_| Vec::with_capacity(self.net.layers.len())).collect();
            let ffn = cfg.ffn;
            for (li, layer) in self.net.layers.iter().enumerate() {
                self.norm_rows(&x, layer.n1, bn, buf(&mut sc.h, bn * d));
                let layer_states: Vec<&LayerState> = states.iter().map(|s| &s.layers[li]).collect();
                let produced = match &layer.mixer {
                    Mixer::Conv { in_proj, conv, out_proj } => self.conv_many(sc, bn, [*in_proj, *conv, *out_proj], &layer_states),
                    Mixer::Attn { q, k, v, o, q_norm, k_norm, window } => {
                        let pos: Vec<usize> = states.iter().map(|s| s.pos).collect();
                        self.attention_many(sc, bn, &pos, [*q, *k, *v, *o], [*q_norm, *k_norm], *window, &layer_states)
                    }
                };
                for (nl, ls) in new_layers.iter_mut().zip(produced) {
                    nl.push(ls);
                }
                match layer.p1 {
                    Some(p1) => {
                        self.norm_rows(&sc.m, p1, bn, buf(&mut sc.tmp, bn * d));
                        simd::add_assign(&mut x, &sc.tmp[..bn * d]);
                    }
                    None => simd::add_assign(&mut x, &sc.m[..bn * d]),
                }
                self.norm_rows(&x, layer.n2, bn, buf(&mut sc.h, bn * d));
                let (gate, up) = (buf(&mut sc.gate, bn * ffn), buf(&mut sc.up, bn * ffn));
                self.linears(&sc.h, bn, d, [(layer.gate, ffn, gate), (layer.up, ffn, up)]);
                simd::silu_mul(&sc.gate[..bn * ffn], &sc.up[..bn * ffn], buf(&mut sc.act, bn * ffn));
                self.linears(&sc.act, bn, ffn, [(layer.down, d, buf(&mut sc.m, bn * d))]);
                match layer.p2 {
                    Some(p2) => {
                        self.norm_rows(&sc.m, p2, bn, buf(&mut sc.tmp, bn * d));
                        simd::add_assign(&mut x, &sc.tmp[..bn * d]);
                    }
                    None => simd::add_assign(&mut x, &sc.m[..bn * d]),
                }
            }
            let mut z = vec![0f32; bn * e];
            let mut z0 = vec![0f32; d];
            for b in 0..bn {
                simd::rms_norm(&x[b * d..(b + 1) * d], self.net.norm.s(), cfg.norm_eps as f32, &mut z0);
                let zb = &mut z[b * e..(b + 1) * e];
                match self.net.emb_proj {
                    Some(proj) => {
                        for (i, &zi) in z0.iter().enumerate() {
                            simd::axpy(zi, &proj.s()[i * e..(i + 1) * e], zb);
                        }
                    }
                    None => zb.copy_from_slice(&z0),
                }
            }
            let states = new_layers.into_iter().zip(states).map(|(l, st)| State { pos: st.pos + 1, layers: l.into() }).collect();
            Ok((z, states))
        })
    }

    /// [`Slm::conv`] for `bn` sequences of one token each (`sc.h`: `[bn, d]`): the outputs go to `sc.m`; returns each one's new state.
    fn conv_many(&self, sc: &mut Scratch, bn: usize, w: [Tensor; 3], ls: &[&LayerState]) -> Vec<LayerState> {
        let (d, kk) = (self.cfg.d, self.cfg.kernel);
        let bcx = buf(&mut sc.bcx, bn * 3 * d);
        self.linears(&sc.h, bn, d, [(w[0], 3 * d, bcx)]);
        let wk = w[1].s();
        let cy = buf(&mut sc.cy, bn * d);
        let mut y = vec![0f32; d];
        let mut out = Vec::with_capacity(bn);
        for b in 0..bn {
            let row = &sc.bcx[b * 3 * d..(b + 1) * 3 * d];
            // the last `kernel - 1` values of the sequence, then this token's
            let mut full = vec![0f32; kk * d];
            if let LayerState::Conv(prev) = ls[b] {
                full[..(kk - 1) * d].copy_from_slice(&prev[..(kk - 1) * d]);
            }
            simd::mul(&mut full[(kk - 1) * d..kk * d], &row[..d], &row[2 * d..]);
            y.fill(0.0);
            for k in 0..kk {
                simd::mul_acc(&mut y, &full[k * d..(k + 1) * d], &wk[k * d..(k + 1) * d]);
            }
            simd::mul(&mut cy[b * d..(b + 1) * d], &row[d..2 * d], &y);
            out.push(if kk > 1 { LayerState::Conv(full[d..kk * d].into()) } else { LayerState::None });
        }
        self.linears(&sc.cy, bn, d, [(w[2], d, buf(&mut sc.m, bn * d))]);
        out
    }

    /// [`Slm::attention`] for `bn` sequences of one token each (`sc.h`: `[bn, d]`, the token of sequence `b` at position `pos[b]`).
    #[allow(clippy::too_many_arguments)]
    fn attention_many(
        &self,
        sc: &mut Scratch,
        bn: usize,
        pos: &[usize],
        w: [Tensor; 4],
        norms: [Option<Tensor>; 2],
        window: usize,
        ls: &[&LayerState],
    ) -> Vec<LayerState> {
        let cfg = &self.cfg;
        let (d, heads, kvh, hd) = (cfg.d, cfg.heads, cfg.kv_heads, cfg.head_dim());
        let rot = cfg.rot_dim();
        let eps = cfg.norm_eps as f32;
        let (qw, kw) = (heads * hd, kvh * hd);
        let q = buf(&mut sc.q, bn * qw);
        let k = buf(&mut sc.k, bn * kw);
        let v = buf(&mut sc.v, bn * kw);
        self.linears(&sc.h, bn, d, [(w[0], qw, q), (w[1], kw, k), (w[2], kw, v)]);
        let tmp = buf(&mut sc.tmp, hd);
        for (x, norm) in [(&mut *q, norms[0]), (&mut *k, norms[1])] {
            if let Some(nw) = norm {
                for head in x.chunks_exact_mut(hd) {
                    tmp.copy_from_slice(head);
                    simd::rms_norm(tmp, nw.s(), eps, head);
                }
            }
        }
        if rot > 0 {
            for b in 0..bn {
                self.rope(&mut q[b * qw..(b + 1) * qw], 1, heads, hd, rot, pos[b]);
                self.rope(&mut k[b * kw..(b + 1) * kw], 1, kvh, hd, rot, pos[b]);
            }
        }
        let ctx = buf(&mut sc.ctx, bn * qw);
        let mut out = Vec::with_capacity(bn);
        for b in 0..bn {
            let LayerState::Attn(old) = ls[b] else { unreachable!("the state was checked") };
            let all = old.extended(kvh, hd, &k[b * kw..(b + 1) * kw], &v[b * kw..(b + 1) * kw], 1);
            self.attend(&all, window, &q[b * qw..(b + 1) * qw], 1, pos[b], &mut ctx[b * qw..(b + 1) * qw]);
            out.push(LayerState::Attn(if window > 0 { all.trimmed(window - 1, pos[b] + 1) } else { all }));
        }
        self.linears(&sc.ctx, bn, qw, [(w[3], d, buf(&mut sc.m, bn * d))]);
        out
    }

    /// The short convolution on `sc.h` (`[t, d]`): the output for rows `ro..t` goes to `sc.m`; returns the new layer state.
    fn conv(&self, sc: &mut Scratch, t: usize, ro: usize, w: [Tensor; 3], ls: &LayerState) -> LayerState {
        let (d, kk) = (self.cfg.d, self.cfg.kernel);
        // rows of `h` whose projection is needed: all, or (when only the last output is) the last `kernel` of them
        let r0 = if ro > 0 { t.saturating_sub(kk) } else { 0 };
        let n = t - r0;
        let rows = t - ro;
        let bcx = buf(&mut sc.bcx, n * 3 * d);
        self.linears(&sc.h[r0 * d..t * d], n, d, [(w[0], 3 * d, bcx)]);
        let prev_rows = if r0 == 0 { kk - 1 } else { 0 };
        let full = buf(&mut sc.full, (prev_rows + n) * d);
        if let LayerState::Conv(prev) = ls {
            full[..prev_rows * d].copy_from_slice(&prev[..prev_rows * d]);
        }
        for i in 0..n {
            let row = &sc.bcx[i * 3 * d..(i + 1) * 3 * d];
            simd::mul(&mut full[(prev_rows + i) * d..(prev_rows + i + 1) * d], &row[..d], &row[2 * d..]);
        }
        let wk = w[1].s();
        let cy = buf(&mut sc.cy, rows * d);
        let mut y = vec![0f32; d];
        for (oi, o) in (ro..t).enumerate() {
            // y[o] = sum over k of full[o + k - (kernel - 1) + prev_rows - r0] * w[k], in this order as the Python code adds them
            let first = o - r0 + prev_rows + 1 - kk;
            y.fill(0.0);
            for k in 0..kk {
                simd::mul_acc(&mut y, &full[(first + k) * d..(first + k + 1) * d], &wk[k * d..(k + 1) * d]);
            }
            let c = &sc.bcx[(o - r0) * 3 * d + d..(o - r0) * 3 * d + 2 * d];
            simd::mul(&mut cy[oi * d..(oi + 1) * d], c, &y);
        }
        self.linears(&sc.cy, rows, d, [(w[2], d, buf(&mut sc.m, rows * d))]);
        if kk > 1 {
            let total = prev_rows + n;
            LayerState::Conv(sc.full[(total - (kk - 1)) * d..total * d].into())
        } else {
            LayerState::None
        }
    }

    /// Grouped-query attention for the chunk `sc.h` (`[t, d]`, at positions `pos..`): the output for rows `ro..t` goes to `sc.m`;
    /// returns the new state.
    #[allow(clippy::too_many_arguments)]
    fn attention(
        &self,
        sc: &mut Scratch,
        t: usize,
        ro: usize,
        pos: usize,
        w: [Tensor; 4],
        norms: [Option<Tensor>; 2],
        window: usize,
        ls: &LayerState,
    ) -> LayerState {
        let cfg = &self.cfg;
        let (d, heads, kvh, hd) = (cfg.d, cfg.heads, cfg.kv_heads, cfg.head_dim());
        let rot = cfg.rot_dim();
        let rows = t - ro;
        let eps = cfg.norm_eps as f32;
        let q = buf(&mut sc.q, rows * heads * hd);
        let k = buf(&mut sc.k, t * kvh * hd);
        let v = buf(&mut sc.v, t * kvh * hd);
        if ro == 0 {
            self.linears(&sc.h, t, d, [(w[0], heads * hd, q), (w[1], kvh * hd, k), (w[2], kvh * hd, v)]);
        } else {
            self.linears(&sc.h[ro * d..t * d], rows, d, [(w[0], heads * hd, q)]);
            self.linears(&sc.h, t, d, [(w[1], kvh * hd, k), (w[2], kvh * hd, v)]);
        }
        let tmp = buf(&mut sc.tmp, hd);
        for (x, norm) in [(&mut *q, norms[0]), (&mut *k, norms[1])] {
            if let Some(nw) = norm {
                for head in x.chunks_exact_mut(hd) {
                    tmp.copy_from_slice(head);
                    simd::rms_norm(tmp, nw.s(), eps, head);
                }
            }
        }
        if rot > 0 {
            self.rope(q, rows, heads, hd, rot, pos + ro);
            self.rope(k, t, kvh, hd, rot, pos);
        }
        let LayerState::Attn(old) = ls else { unreachable!("the state was checked") };
        let all = old.extended(kvh, hd, k, v, t);
        self.attend(&all, window, &sc.q[..rows * heads * hd], rows, pos + ro, buf(&mut sc.ctx, rows * heads * hd));
        self.linears(&sc.ctx, rows, heads * hd, [(w[3], d, buf(&mut sc.m, rows * d))]);
        LayerState::Attn(if window > 0 { all.trimmed(window - 1, pos + t) } else { all })
    }

    /// Rotates the first `rot` dimensions of each head (the half-split layout); row `r` is at position `pos0 + r`.
    fn rope(&self, x: &mut [f32], rows: usize, heads: usize, hd: usize, rot: usize, pos0: usize) {
        let half = rot / 2;
        for r in 0..rows {
            let cos = &self.net.cos[(pos0 + r) * half..(pos0 + r + 1) * half];
            let sin = &self.net.sin[(pos0 + r) * half..(pos0 + r + 1) * half];
            for head in x[r * heads * hd..(r + 1) * heads * hd].chunks_exact_mut(hd) {
                let (a, b) = head[..rot].split_at_mut(half);
                for i in 0..half {
                    let (x1, x2) = (a[i], b[i]);
                    a[i] = x1 * cos[i] - x2 * sin[i];
                    b[i] = x2 * cos[i] + x1 * sin[i];
                }
            }
        }
    }

    /// The first absolute position a query at `p` reads.
    fn first_key(&self, kv: &Kv, window: usize, p: usize) -> usize {
        (if window > 0 { (p + 1).saturating_sub(window) } else { 0 }).max(kv.base)
    }

    /// Each of the `rows` queries (the first at absolute position `p0`, `[heads, hd]` each) reads the keys up to its own position, and
    /// the last `window` of those when there is a window; the weighted values go to `ctx`.
    fn attend(&self, kv: &Kv, window: usize, q: &[f32], rows: usize, p0: usize, ctx: &mut [f32]) {
        let cfg = &self.cfg;
        let (heads, kvh, hd) = (cfg.heads, cfg.kv_heads, cfg.head_dim());
        if rows < GROUP {
            // a few queries (decoding): each one's scores against the keys it reads, `rep` heads of one key head together
            let mut scores = Vec::new();
            for (i, ctx_row) in ctx.chunks_exact_mut(heads * hd).enumerate() {
                self.attend_one(kv, window, &q[i * heads * hd..(i + 1) * heads * hd], p0 + i, &mut scores, ctx_row);
            }
            return;
        }
        // a prompt: groups of `GROUP` queries, per key head, as products (scores = Q·Kᵀ, then P·V) of the gathered keys and values
        let groups = rows.div_ceil(GROUP);
        let dst = Sharable(ctx.as_mut_ptr());
        let task = |ti: usize| {
            let (h, gi) = (ti / groups, ti % groups);
            let (i0, g) = (gi * GROUP, GROUP.min(rows - gi * GROUP));
            // SAFETY: this task writes the head slots of key head `h` of the rows i0..i0+g, which no other task writes
            unsafe { self.attend_group(kv, window, q, p0, i0, g, h, *dst.get()) };
        };
        if self.threads < 2 {
            (0..kvh * groups).for_each(task);
        } else {
            self.pool.run(kvh * groups, &task);
        }
    }

    /// One query's attention over all its heads (`scores`: scratch).
    fn attend_one(&self, kv: &Kv, window: usize, q: &[f32], p: usize, scores: &mut Vec<f32>, ctx_row: &mut [f32]) {
        let cfg = &self.cfg;
        let (heads, kvh, hd) = (cfg.heads, cfg.kv_heads, cfg.head_dim());
        let scale = 1.0 / (hd as f32).sqrt();
        let lo = self.first_key(kv, window, p);
        let n = p + 1 - lo;
        let rep = heads / kvh;
        if scores.len() < 4 * n {
            scores.resize(4 * n, 0.0);
        }
        for h in 0..kvh {
            let mut g0 = 0;
            while g0 < rep {
                let nv = (rep - g0).min(4);
                let qp = &q[(h * rep + g0) * hd..];
                let sc = &mut scores[..nv * n];
                for (bi, blk) in kv.blocks.iter().enumerate() {
                    let b0 = kv.base + bi * BLOCK;
                    let (s0, s1) = (lo.max(b0), (p + 1).min(b0 + blk.len));
                    if s0 >= s1 {
                        continue;
                    }
                    // SAFETY: the rows s0-b0..s1-b0 of head h are in the block; the scores of vector v go to sc[v * n + (s0 - lo)..]
                    unsafe {
                        simd::dot_rows_multi(
                            blk.k.as_ptr().add((h * blk.len + s0 - b0) * hd),
                            s1 - s0,
                            hd,
                            qp.as_ptr(),
                            hd,
                            nv,
                            sc.as_mut_ptr().add(s0 - lo),
                            n,
                        );
                    }
                }
                for r in 0..nv {
                    let s = &mut sc[r * n..(r + 1) * n];
                    let m = simd::max(s) * scale;
                    simd::scale_shift(s, scale, m);
                    simd::exp_in_place(s);
                    let sum = simd::sum_f64(s) as f32;
                    let out = &mut ctx_row[(h * rep + g0 + r) * hd..(h * rep + g0 + r + 1) * hd];
                    out.fill(0.0);
                    for (bi, blk) in kv.blocks.iter().enumerate() {
                        let b0 = kv.base + bi * BLOCK;
                        let (s0, s1) = (lo.max(b0), (p + 1).min(b0 + blk.len));
                        if s0 >= s1 {
                            continue;
                        }
                        let vrows = &blk.v[(h * blk.len + s0 - b0) * hd..(h * blk.len + s1 - b0) * hd];
                        for (j, vr) in vrows.chunks_exact(hd).enumerate() {
                            simd::axpy(s[s0 - lo + j], vr, out);
                        }
                    }
                    simd::scale(out, 1.0 / sum);
                }
                g0 += nv;
            }
        }
    }

    /// The queries `i0..i0+g` of key head `h`, all their heads of that group at once. The keys they may read run from the first
    /// query's first key to the last query's position; each query's own range is cut out of that by zeroing the rest of its scores.
    ///
    /// # Safety
    /// `ctx` must be the context buffer of all the rows; the slots of head group `h` of rows `i0..i0+g` must be written by this call alone.
    #[allow(clippy::too_many_arguments)]
    unsafe fn attend_group(&self, kv: &Kv, window: usize, q: &[f32], p0: usize, i0: usize, g: usize, h: usize, ctx: *mut f32) {
        let cfg = &self.cfg;
        let (heads, kvh, hd) = (cfg.heads, cfg.kv_heads, cfg.head_dim());
        let (rep, width) = (heads / kvh, heads * hd);
        let scale = 1.0 / (hd as f32).sqrt();
        let nvec = g * rep;
        let (p_first, p_last) = (p0 + i0, p0 + i0 + g - 1);
        let lo_g = self.first_key(kv, window, p_first);
        let n = p_last + 1 - lo_g;
        let mut qg = vec![0f32; nvec * hd];
        for gi in 0..g {
            let src = &q[(i0 + gi) * width + h * rep * hd..][..rep * hd];
            qg[gi * rep * hd..(gi + 1) * rep * hd].copy_from_slice(src);
        }
        let mut kg = vec![0f32; n * hd];
        let mut vg = vec![0f32; n * hd];
        for (bi, blk) in kv.blocks.iter().enumerate() {
            let b0 = kv.base + bi * BLOCK;
            let (s0, s1) = (lo_g.max(b0), (p_last + 1).min(b0 + blk.len));
            if s0 >= s1 {
                continue;
            }
            let from = (h * blk.len + s0 - b0) * hd;
            let (dst, len) = ((s0 - lo_g) * hd, (s1 - s0) * hd);
            kg[dst..dst + len].copy_from_slice(&blk.k[from..from + len]);
            vg[dst..dst + len].copy_from_slice(&blk.v[from..from + len]);
        }
        let mut s = vec![0f32; nvec * n];
        // SAFETY: the buffers are as long as the products read and write them
        unsafe { simd::matmul_nt_cols(qg.as_ptr(), nvec, hd, kg.as_ptr(), s.as_mut_ptr(), n, 0, n) };
        let mut sums = vec![0f32; nvec];
        for gi in 0..g {
            let p = p_first + gi;
            let (a, b) = (self.first_key(kv, window, p) - lo_g, p + 1 - lo_g);
            for r in 0..rep {
                let row = &mut s[(gi * rep + r) * n..(gi * rep + r + 1) * n];
                row[..a].fill(0.0);
                row[b..].fill(0.0);
                let mid = &mut row[a..b];
                let m = simd::max(mid) * scale;
                simd::scale_shift(mid, scale, m);
                simd::exp_in_place(mid);
                sums[gi * rep + r] = simd::sum_f64(mid) as f32;
            }
        }
        let mut o = vec![0f32; nvec * hd];
        // SAFETY: as above
        unsafe { simd::matmul_nn_cols(s.as_ptr(), nvec, n, vg.as_ptr(), hd, o.as_mut_ptr(), hd, 0, hd) };
        for gi in 0..g {
            for r in 0..rep {
                let inv = 1.0 / sums[gi * rep + r];
                let from = &o[(gi * rep + r) * hd..(gi * rep + r + 1) * hd];
                // SAFETY: the caller's guarantee covers these head slots
                let out = unsafe { std::slice::from_raw_parts_mut(ctx.add((i0 + gi) * width + (h * rep + r) * hd), hd) };
                for (o, f) in out.iter_mut().zip(from) {
                    *o = f * inv;
                }
            }
        }
    }
}

/// Buffers a forward pass reuses from layer to layer (and from call to call on a thread: a prompt's are a few MB).
#[derive(Default)]
struct Scratch {
    h: Vec<f32>,
    m: Vec<f32>,
    tmp: Vec<f32>,
    gate: Vec<f32>,
    up: Vec<f32>,
    act: Vec<f32>,
    bcx: Vec<f32>,
    full: Vec<f32>,
    cy: Vec<f32>,
    q: Vec<f32>,
    k: Vec<f32>,
    v: Vec<f32>,
    ctx: Vec<f32>,
}

impl Scratch {
    fn floats(&self) -> usize {
        [
            &self.h, &self.m, &self.tmp, &self.gate, &self.up, &self.act, &self.bcx, &self.full, &self.cy, &self.q, &self.k, &self.v,
            &self.ctx,
        ]
        .iter()
        .map(|v| v.capacity())
        .sum()
    }
}

/// The first `n` values of a buffer, grown if it is shorter (what is in them is whatever was there: every use writes before it reads).
fn buf(v: &mut Vec<f32>, n: usize) -> &mut [f32] {
    if v.len() < n {
        v.resize(n, 0.0);
    }
    &mut v[..n]
}

/// Runs `f` with this thread's scratch buffers (a new set if this thread is already using them).
fn with_scratch<R>(f: impl FnOnce(&mut Scratch) -> R) -> R {
    thread_local! {
        static SCRATCH: std::cell::RefCell<Scratch> = std::cell::RefCell::new(Scratch::default());
    }
    SCRATCH.with(|cell| match cell.try_borrow_mut() {
        Ok(mut sc) => {
            let r = f(&mut sc);
            if sc.floats() > MAX_KEPT_SCRATCH {
                *sc = Scratch::default(); // a very long prompt: do not hold on to its memory
            }
            r
        }
        Err(_) => f(&mut Scratch::default()),
    })
}

/// Log-probabilities of a row of logits, in place (-inf stays -inf).
pub fn log_softmax(row: &mut [f32]) {
    let m = simd::max(row);
    let lse = simd::exp_shifted_sum(row, m).ln() as f32;
    simd::shift_sub(row, m, lse);
}

// ---- the runner ----------------------------------------------------------------------------------------------------------------------

/// One context kept: its log-probabilities for the next token and the state after it.
#[derive(Clone)]
struct Kept {
    row: Arc<[f32]>,
    state: State,
}

/// The contexts of an ordered map the way Python's `OrderedDict` keeps them (a few, searched in a line).
#[derive(Clone, Default)]
struct Past(Vec<(Vec<u32>, Kept)>);

impl Past {
    fn get(&self, key: &[u32]) -> Option<&Kept> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn move_to_end(&mut self, key: &[u32]) {
        if let Some(i) = self.0.iter().position(|(k, _)| k == key) {
            let e = self.0.remove(i);
            self.0.push(e);
        }
    }

    /// `d[key] = value`: an existing key keeps its place.
    fn set(&mut self, key: &[u32], value: Kept) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some(e) => e.1 = value,
            None => self.0.push((key.to_vec(), value)),
        }
    }

    fn trim(&mut self) {
        while self.0.len() > PAST_CONTEXTS {
            self.0.remove(0);
        }
    }

    fn len(&self) -> usize {
        self.0.len()
    }
}

/// The small model with an incremental state: the state after the last context is kept and extended when the next one only adds tokens;
/// decoding steps run on copies of it. A few contexts before it are kept too, so that going back (a Backspace, the word just finished
/// looked at again: [`SlmRunner::at`]) does not read the text over.
pub struct SlmRunner {
    model: Arc<Slm>,
    /// The tokens of the context.
    pub ids: Vec<u32>,
    state: Option<State>,
    base_row: Option<Arc<[f32]>>,
    /// Tokens run through the model (the statistics, the tests).
    pub fed: usize,
    steps: HashMap<Vec<u32>, Kept>,
    past: Past,
}

impl SlmRunner {
    pub fn new(model: Arc<Slm>) -> Self {
        SlmRunner { model, ids: Vec::new(), state: None, base_row: None, fed: 0, steps: HashMap::new(), past: Past::default() }
    }

    pub fn model(&self) -> &Arc<Slm> {
        &self.model
    }

    /// The log-probabilities after the context (what `logprobs(&[])` gives).
    pub fn base_row(&self) -> Option<&Arc<[f32]>> {
        self.base_row.as_ref()
    }

    /// The contexts kept before this one (the tests).
    pub fn past_len(&self) -> usize {
        self.past.len()
    }

    /// Whether the context before this one was this: `ids` (the tests).
    pub fn has_past(&self, ids: &[u32]) -> bool {
        self.past.get(ids).is_some()
    }

    /// The paths whose steps are kept (the tests).
    pub fn step_paths(&self) -> Vec<Vec<u32>> {
        self.steps.keys().cloned().collect()
    }

    fn start_steps(&mut self) {
        self.steps.clear();
        if let (Some(row), Some(state)) = (&self.base_row, &self.state) {
            self.steps.insert(Vec::new(), Kept { row: row.clone(), state: state.clone() });
        }
    }

    /// Forgets the steps made after the context (what the next request of the same context would have found made).
    pub fn forget_steps(&mut self) {
        self.start_steps();
    }

    /// Keeps the steps within `MAX_STEPS` (a row is a megabyte): past that only the context's own is left.
    fn trim_steps(&mut self) {
        if self.steps.len() > MAX_STEPS {
            self.start_steps();
        }
    }

    /// Makes `ids` the context: reads only what the kept contexts do not already cover.
    pub fn prepare(&mut self, ids: &[u32]) -> Result<()> {
        if self.state.is_some() && ids == self.ids.as_slice() {
            // the same context (the next letter of the word being typed): the rows after the paths already stepped are still right
            if self.steps.is_empty() {
                self.start_steps();
            }
            return Ok(());
        }
        self.keep();
        let kept = self.context(ids)?;
        self.base_row = Some(kept.row);
        self.state = Some(kept.state);
        self.ids = ids.to_vec();
        self.start_steps();
        Ok(())
    }

    fn keep(&mut self) {
        if let (Some(row), Some(state)) = (&self.base_row, &self.state) {
            let key = self.ids.clone();
            self.past.set(&key, Kept { row: row.clone(), state: state.clone() });
            self.past.move_to_end(&key);
            self.past.trim();
        }
    }

    /// The log-probabilities and state after these ids: from the longest kept context they begin with, else read from the start.
    fn context(&mut self, ids: &[u32]) -> Result<Kept> {
        if let Some(hit) = self.past.get(ids).cloned() {
            self.past.move_to_end(ids);
            return Ok(hit);
        }
        let mut start = 0;
        let mut from: Option<&State> = None;
        for (past, kept) in &self.past.0 {
            if start < past.len() && past.len() < ids.len() && ids[..past.len()] == past[..] {
                start = past.len();
                from = Some(&kept.state);
            }
        }
        let (row, state) = self.model.last_logprobs_arc(&ids[start..], from)?;
        self.fed += ids.len() - start;
        Ok(Kept { row, state })
    }

    /// A runner of its own after `ids`, from what this one keeps; the context of this one stays.
    pub fn at(&mut self, ids: &[u32]) -> Result<SlmRunner> {
        let mut other = SlmRunner::new(self.model.clone());
        if let (Some(row), Some(state)) = (&self.base_row, &self.state) {
            other.past.set(&self.ids, Kept { row: row.clone(), state: state.clone() });
        }
        for (k, v) in &self.past.0 {
            other.past.set(k, v.clone());
        }
        other.prepare(ids)?;
        self.fed += other.fed;
        if ids != self.ids.as_slice() {
            // kept here as well: the next request often asks again
            if let (Some(row), Some(state)) = (&other.base_row, &other.state) {
                self.past.set(ids, Kept { row: row.clone(), state: state.clone() });
            }
            self.past.trim();
        }
        Ok(other)
    }

    /// [`SlmRunner::logprobs`] of several paths: the steps they need and the runner has not made are made together, one depth at a time
    /// (a batch of at most `MANY_MAX` sequences reads the weights once). The rows come back in the order of `paths`.
    pub fn logprobs_many(&mut self, paths: &[Vec<u32>]) -> Result<Vec<Arc<[f32]>>> {
        self.trim_steps();
        let mut need: Vec<Vec<u32>> = Vec::new();
        let mut seen: std::collections::HashSet<&[u32]> = std::collections::HashSet::new();
        for p in paths {
            for end in 1..=p.len() {
                if !self.steps.contains_key(&p[..end]) && seen.insert(&p[..end]) {
                    need.push(p[..end].to_vec());
                }
            }
        }
        need.sort_by_key(|p| p.len());
        if !need.is_empty() && !self.steps.contains_key(&[][..]) {
            return Err(Error::Request("no context has been prepared".into()));
        }
        let mut i = 0;
        while i < need.len() {
            let depth = need[i].len();
            let mut j = i;
            while j < need.len() && need[j].len() == depth {
                j += 1;
            }
            for batch in need[i..j].chunks(MANY_MAX) {
                let toks: Vec<u32> = batch.iter().map(|p| p[depth - 1]).collect();
                let parents: Vec<State> = batch.iter().map(|p| self.steps[&p[..depth - 1]].state.clone()).collect();
                let refs: Vec<&State> = parents.iter().collect();
                let done = self.model.step_many(&toks, &refs)?;
                for (p, (row, state)) in batch.iter().zip(done) {
                    self.steps.insert(p.clone(), Kept { row, state });
                    self.fed += 1;
                }
            }
            i = j;
        }
        Ok(paths.iter().map(|p| self.steps[p].row.clone()).collect())
    }

    /// The log-probabilities of the next token after the context and the tokens of `path` (the small model's ids).
    pub fn logprobs(&mut self, path: &[u32]) -> Result<Arc<[f32]>> {
        self.trim_steps();
        if let Some(hit) = self.steps.get(path) {
            return Ok(hit.row.clone());
        }
        // the longest prefix of the path already stepped (the context itself at least)
        let mut have = path.len();
        while have > 0 && !self.steps.contains_key(&path[..have]) {
            have -= 1;
        }
        if !self.steps.contains_key(&path[..have]) {
            return Err(Error::Request("no context has been prepared".into()));
        }
        for end in have + 1..=path.len() {
            let parent = self.steps.get(&path[..end - 1]).expect("the parent was made before").state.clone();
            let (row, state) = self.model.last_logprobs_arc(&path[end - 1..end], Some(&parent))?;
            self.steps.insert(path[..end].to_vec(), Kept { row, state });
            self.fed += 1;
        }
        Ok(self.steps[path].row.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pool_runs_every_task_once_and_survives_reuse() {
        let pool = Pool::new(4);
        assert_eq!(pool.size(), 4);
        for round in 0..200usize {
            let n = 1 + round % 37;
            let hits: Vec<AtomicUsize> = (0..n).map(|_| AtomicUsize::new(0)).collect();
            pool.run(n, &|i| {
                hits[i].fetch_add(1, Ordering::SeqCst);
            });
            assert!(hits.iter().all(|h| h.load(Ordering::SeqCst) == 1), "round {round}");
        }
        // a task that asks for a job runs it itself
        let total = AtomicUsize::new(0);
        pool.run(5, &|_| {
            pool.run(3, &|_| {
                total.fetch_add(1, Ordering::SeqCst);
            });
        });
        assert_eq!(total.load(Ordering::SeqCst), 15);
        assert_eq!(Pool::new(1).size(), 1);
    }

    #[test]
    fn the_model_and_its_state_can_cross_threads() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<Slm>();
        send_sync::<State>();
        send_sync::<Arc<Slm>>();
        fn send<T: Send>() {}
        send::<SlmRunner>();
    }

    #[test]
    fn log_softmax_normalises_and_keeps_minus_infinity() {
        let mut row = vec![1.0f32, 2.0, f32::NEG_INFINITY, 0.5, -3.0];
        log_softmax(&mut row);
        assert_eq!(row[2], f32::NEG_INFINITY);
        let total: f64 = row.iter().map(|v| (*v as f64).exp()).sum();
        assert!((total - 1.0).abs() < 1e-6);
        assert!(row[1] > row[0] && row[0] > row[3]);
    }

    #[test]
    fn blocks_are_shared_and_a_step_copies_at_most_one() {
        let kv = Kv { base: 0, blocks: Vec::new() };
        let (kvh, hd) = (2, 3);
        let rows = |n: usize, from: usize| -> Vec<f32> { (0..n * kvh * hd).map(|i| (from * kvh * hd + i) as f32).collect() };
        let a = kv.extended(kvh, hd, &rows(70, 0), &rows(70, 0), 70);
        assert_eq!((a.blocks.len(), a.end()), (3, 70));
        let b = a.extended(kvh, hd, &rows(1, 70), &rows(1, 70), 1);
        assert_eq!(b.end(), 71);
        assert!(Arc::ptr_eq(&a.blocks[0], &b.blocks[0]) && Arc::ptr_eq(&a.blocks[1], &b.blocks[1]), "full blocks are shared");
        assert!(!Arc::ptr_eq(&a.blocks[2], &b.blocks[2]));
        assert_eq!(a.end(), 70, "the older one is untouched");
        // the values are where the layout says: head h, position j of block 2
        let blk = &b.blocks[2];
        assert_eq!(blk.len, 7);
        assert_eq!(blk.k[(blk.len + 6) * hd], (70 * kvh * hd + hd) as f32);
        let t = b.trimmed(5, 71);
        assert_eq!((t.base, t.blocks.len()), (64, 1));
        assert_eq!(b.trimmed(39, 71).base, 32);
        assert_eq!(b.trimmed(40, 71).base, 0);
    }
}
