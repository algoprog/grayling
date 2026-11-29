//! The session cache: a token cache of what was already written in a chat, mixed on top of the plan's distribution.
//!
//! The cache holds the counts of the session's earlier texts (every earlier agent reply, the person's earlier messages; each text is
//! its own sequence, so no pair of tokens crosses a text boundary) and of the target's own earlier tokens as they are typed. Tokens
//! are the language model's ids.
//!
//! P_cache(w | h): an interpolated bigram/unigram model, Witten-Bell. With c(h, w) the bigram counts, c(h) = sum_w c(h, w), T(h) the
//! number of distinct followers of h and P_uni(w) = count(w) / N (N = tokens in the cache):
//!     P(w | h) = (c(h, w) + T(h) * P_uni(w)) / (c(h) + T(h))        (P_uni(w) when h was never followed by anything)
//! It sums to 1 over the cache's tokens and is 0 outside it. The history of a text's first token is a text-start marker.
//!
//! Mixed with the plan's distribution: P = (1 - mu) P_plan + mu P_cache, mu = sigmoid(a + b log(1 + N) + c [the previous token is in
//! the cache]) (mu = 0 while the cache is empty); the previous token counts as in the cache if it occurs there apart from the
//! occurrence just typed. a, b, c were fitted by the research on development chat messages, per plan.

use std::collections::HashMap;
use std::sync::Arc;

use crate::Plan;
use crate::rows::Row;

/// The mixing weight's fit: mu = sigmoid(a + b log(1 + N) + c seen).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CacheFit {
    pub a: f64,
    pub b: f64,
    pub c: f64,
}

impl CacheFit {
    pub fn mu(&self, n: f64, seen: bool) -> f64 {
        if n <= 0.0 {
            return 0.0;
        }
        let z = self.a + self.b * n.ln_1p() + self.c * (seen as u8 as f64);
        1.0 / (1.0 + (-z).exp())
    }
}

// the research's fits (E9, chat, development messages) for the variant each plan decodes: the mix of both models, Qwen3.5 alone;
// the small model alone has none of its own and takes the mix's
const MIX_FIT: CacheFit = CacheFit { a: -6.767442628857174, b: 0.1627437939917934, c: 1.153333431395821 };
const LLM_FIT: CacheFit = CacheFit { a: -7.622039160450995, b: 0.36632966933677874, c: 1.1195938076787828 };

/// The fit for the variant a plan decodes.
pub fn default_fit(plan: Plan) -> CacheFit {
    match plan {
        Plan::Llm => LLM_FIT,
        Plan::Mix | Plan::Slm => MIX_FIT,
    }
}

/// Counts of a set of token sequences (ids below V; the id V separates the texts and marks their start), never changed after it is
/// built. A token of V or more is taken as a separator as well: it is not a token the cache can hold.
pub struct CacheBase {
    v: u32,
    n: u64,
    /// (token, count), sorted by token
    uni: Vec<(u32, f64)>,
    /// (history * (V + 1) + follower, count), sorted by key
    bi: Vec<(u64, f64)>,
}

impl CacheBase {
    pub fn new(v: u32, seqs: &[Vec<u32>]) -> CacheBase {
        let mut toks: Vec<u32> = Vec::new();
        let mut keys: Vec<u64> = Vec::new();
        for s in seqs {
            let mut h = v;
            for &w in s {
                if w >= v {
                    h = v;
                    continue;
                }
                toks.push(w);
                keys.push(h as u64 * (v as u64 + 1) + w as u64);
                h = w;
            }
        }
        let n = toks.len() as u64;
        toks.sort_unstable();
        keys.sort_unstable();
        CacheBase { v, n, uni: runs(&toks, |t| t), bi: runs(&keys, |k| k) }
    }
}

/// Run-length counts of a sorted list: (key, count).
fn runs<T: Copy + PartialEq, K>(sorted: &[T], key: impl Fn(T) -> K) -> Vec<(K, f64)> {
    let mut out: Vec<(K, f64)> = Vec::new();
    let mut i = 0;
    while i < sorted.len() {
        let mut j = i;
        while j < sorted.len() && sorted[j] == sorted[i] {
            j += 1;
        }
        out.push((key(sorted[i]), (j - i) as f64));
        i = j;
    }
    out
}

/// A base plus what was added since (the target's tokens). Cloning it is a fork: the base is shared, the small maps are copied.
#[derive(Clone)]
pub struct CacheState {
    base: Arc<CacheBase>,
    n: u64,
    dyn_uni: HashMap<u32, u64>,
    /// the followers of each added history; a history's map is shared with forks until one of them writes to it
    dyn_bi: HashMap<u32, Arc<HashMap<u32, u64>>>,
}

impl CacheState {
    pub fn new(base: Arc<CacheBase>) -> CacheState {
        let n = base.n;
        CacheState { base, n, dyn_uni: HashMap::new(), dyn_bi: HashMap::new() }
    }

    /// The token w came after history h (h = bos at the start of a text).
    pub fn add(&mut self, h: u32, w: u32) {
        self.n += 1;
        *self.dyn_uni.entry(w).or_insert(0) += 1;
        let followers = self.dyn_bi.entry(h).or_default();
        *Arc::make_mut(followers).entry(w).or_insert(0) += 1;
    }

    pub fn add_sequence(&mut self, seq: &[u32]) {
        let mut h = self.bos();
        for &w in seq {
            self.add(h, w);
            h = w;
        }
    }

    /// The start-of-text history.
    pub fn bos(&self) -> u32 {
        self.base.v
    }

    /// The tokens in the cache, counting the target's.
    pub fn n(&self) -> u64 {
        self.n
    }

    /// A copy that can grow on its own.
    pub fn fork(&self) -> CacheState {
        self.clone()
    }

    fn count(&self, w: u32) -> f64 {
        let base = match self.base.uni.binary_search_by_key(&w, |e| e.0) {
            Ok(i) => self.base.uni[i].1,
            Err(_) => 0.0,
        };
        base + self.dyn_uni.get(&w).copied().unwrap_or(0) as f64
    }

    /// The unigram counts of the cache, sorted by token.
    fn unigrams(&self) -> std::borrow::Cow<'_, [(u32, f64)]> {
        if self.dyn_uni.is_empty() {
            return std::borrow::Cow::Borrowed(&self.base.uni);
        }
        let mut extra: Vec<(u32, f64)> = self.dyn_uni.iter().map(|(&w, &c)| (w, c as f64)).collect();
        extra.sort_unstable_by_key(|e| e.0);
        std::borrow::Cow::Owned(merge(&self.base.uni, &extra))
    }

    /// The followers of h with their counts, sorted by token.
    fn followers(&self, h: u32) -> Vec<(u32, f64)> {
        let stride = self.base.v as u64 + 1;
        let lo = h as u64 * stride;
        let from = self.base.bi.partition_point(|e| e.0 < lo);
        let to = self.base.bi.partition_point(|e| e.0 < lo + stride);
        let mut out: Vec<(u32, f64)> = self.base.bi[from..to].iter().map(|&(k, c)| ((k - lo) as u32, c)).collect();
        if let Some(d) = self.dyn_bi.get(&h) {
            for (&w, &c) in d.iter() {
                match out.binary_search_by_key(&w, |e| e.0) {
                    Ok(i) => out[i].1 += c as f64,
                    Err(i) => out.insert(i, (w, c as f64)),
                }
            }
        }
        out
    }

    /// 1 if the previous token h is in the cache apart from its own latest occurrence (own = 1 when h is the target's token just
    /// typed, which is already counted); at the start of a text (h = bos): true if the cache holds anything.
    pub fn seen(&self, h: u32, own: u64) -> bool {
        if self.n == 0 {
            return false;
        }
        if h == self.bos() {
            return true;
        }
        self.count(h) - own as f64 > 0.0
    }

    /// (ids, probabilities) of P(. | h) over the cache's tokens, ids ascending: the probabilities sum to 1. Empty when the cache is.
    pub fn row(&self, h: u32) -> (Vec<u32>, Vec<f64>) {
        if self.n == 0 {
            return (Vec::new(), Vec::new());
        }
        let uni = self.unigrams();
        let total = self.n as f64;
        let fol = self.followers(h);
        let c: f64 = fol.iter().map(|e| e.1).sum();
        let t = fol.len() as f64;
        let ids: Vec<u32> = uni.iter().map(|e| e.0).collect();
        let mut ps: Vec<f64> = uni.iter().map(|e| e.1 / total).collect();
        if c > 0.0 {
            let share = t / (c + t);
            let mut j = 0;
            for (i, p) in ps.iter_mut().enumerate() {
                *p *= share;
                // both lists are sorted: the followers are a subset of the cache's tokens
                while j < fol.len() && fol[j].0 < ids[i] {
                    j += 1;
                }
                if j < fol.len() && fol[j].0 == ids[i] {
                    *p += fol[j].1 / (c + t);
                }
            }
        }
        (ids, ps)
    }

    /// P(w | h) by the formula above (0 outside the cache).
    pub fn prob(&self, h: u32, w: u32) -> f64 {
        let (ids, ps) = self.row(h);
        match ids.binary_search(&w) {
            Ok(i) => ps[i],
            Err(_) => 0.0,
        }
    }

    /// P = (1 - mu) p + mu P_cache for the row after a history (None: the start of the target). `typed`: the history token is the
    /// target's own (it is counted in the cache already).
    pub fn mix(&self, p: &Row, history: Option<u32>, typed: bool, fit: CacheFit) -> Row {
        let h = history.unwrap_or(self.bos());
        let mu = fit.mu(self.n as f64, self.seen(h, typed as u64));
        if mu <= 0.0 {
            return p.clone();
        }
        let (ids, pc) = self.row(h);
        let keep = (1.0 - mu) as f32;
        let mut out: Vec<f32> = p.iter().map(|&x| keep * x).collect();
        for (&w, &q) in ids.iter().zip(&pc) {
            // a token beyond the row's length is left out, as the vocabulary has no such id
            if let Some(o) = out.get_mut(w as usize) {
                *o += (mu * q) as f32;
            }
        }
        out.into()
    }
}

/// Two sorted lists of (token, count) as one, counts of a token added.
fn merge(a: &[(u32, f64)], b: &[(u32, f64)]) -> Vec<(u32, f64)> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if j >= b.len() || (i < a.len() && a[i].0 < b[j].0) {
            out.push(a[i]);
            i += 1;
        } else if i >= a.len() || b[j].0 < a[i].0 {
            out.push(b[j]);
            j += 1;
        } else {
            out.push((a[i].0, a[i].1 + b[j].1));
            i += 1;
            j += 1;
        }
    }
    out
}

/// The caches of the last few sessions: the earlier texts the client sent, tokenized once.
pub struct SessionCaches {
    v: u32,
    size: usize,
    /// least recently used first
    items: Vec<Item>,
    empty: Arc<CacheBase>,
}

struct Item {
    session: String,
    base: Arc<CacheBase>,
    /// the extras' state, kept while its key stays the same
    extra_key: Option<u64>,
    extra: Option<CacheState>,
}

impl SessionCaches {
    pub fn new(v: u32, size: usize) -> Self {
        SessionCaches { v, size, items: Vec::new(), empty: Arc::new(CacheBase::new(v, &[])) }
    }

    /// The session's earlier texts (its base); the least recently used sessions are forgotten beyond `size`.
    pub fn set(&mut self, session: &str, seqs: &[Vec<u32>]) {
        self.items.retain(|i| i.session != session);
        self.items.push(Item { session: session.to_string(), base: Arc::new(CacheBase::new(self.v, seqs)), extra_key: None, extra: None });
        while self.items.len() > self.size {
            self.items.remove(0);
        }
    }

    /// A fresh state for a request: the session's base (empty if the session is unknown or none is given) plus the extra sequences
    /// (the agent's last reply, the person's previous message). Those are kept between requests while `extra_key` stays the same.
    pub fn state(&mut self, session: Option<&str>, extras: &[Vec<u32>], extra_key: u64) -> CacheState {
        let found = session.filter(|s| !s.is_empty()).and_then(|s| self.items.iter().position(|i| i.session == s));
        let Some(pos) = found else {
            let mut st = CacheState::new(self.empty.clone());
            for s in extras {
                st.add_sequence(s);
            }
            return st;
        };
        let item = self.items.remove(pos);
        self.items.push(item);
        let item = self.items.last_mut().expect("the session was just pushed");
        if item.extra_key != Some(extra_key) || item.extra.is_none() {
            let mut st = CacheState::new(item.base.clone());
            for s in extras {
                st.add_sequence(s);
            }
            item.extra = Some(st);
            item.extra_key = Some(extra_key);
        }
        item.extra.as_ref().expect("set just above").fork()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap as Map;

    const V: u32 = 20;

    /// Witten-Bell by definition over the sequences (each a separate text), the history u32::MAX meaning the text start.
    fn brute_prob(seqs: &[Vec<u32>], h: u32, w: u32, extra: &[u32]) -> f64 {
        let mut all: Vec<Vec<u32>> = seqs.to_vec();
        if !extra.is_empty() {
            all.push(extra.to_vec());
        }
        let (mut uni, mut bi): (Map<u32, f64>, Map<u32, Map<u32, f64>>) = (Map::new(), Map::new());
        let mut n = 0.0;
        for s in &all {
            let mut prev = u32::MAX;
            for &t in s {
                *uni.entry(t).or_insert(0.0) += 1.0;
                n += 1.0;
                *bi.entry(prev).or_default().entry(t).or_insert(0.0) += 1.0;
                prev = t;
            }
        }
        let pu = uni.get(&w).copied().unwrap_or(0.0) / n;
        let f = bi.get(&h).cloned().unwrap_or_default();
        let c: f64 = f.values().sum();
        let t = f.len() as f64;
        if c == 0.0 { pu } else { (f.get(&w).copied().unwrap_or(0.0) + t * pu) / (c + t) }
    }

    fn seqs() -> Vec<Vec<u32>> {
        vec![vec![1, 2, 3, 2, 3, 4], vec![5, 2, 3], vec![7, 7, 7]]
    }

    #[test]
    fn witten_bell_matches_the_definition() {
        let st = CacheState::new(Arc::new(CacheBase::new(V, &seqs())));
        for h in [u32::MAX, 2, 3, 7, 9] {
            for w in 0..V {
                let hh = if h == u32::MAX { st.bos() } else { h };
                assert!((st.prob(hh, w) - brute_prob(&seqs(), h, w, &[])).abs() < 1e-12, "{h} {w}");
            }
        }
    }

    #[test]
    fn rows_sum_to_one_and_are_zero_outside_the_cache() {
        let st = CacheState::new(Arc::new(CacheBase::new(V, &seqs())));
        let (ids, p) = st.row(2);
        assert!((p.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        assert_eq!(ids, vec![1, 2, 3, 4, 5, 7]);
        assert_eq!(st.prob(2, 19), 0.0);
    }

    #[test]
    fn added_tokens_count_like_a_text_of_their_own() {
        let mut st = CacheState::new(Arc::new(CacheBase::new(V, &seqs())));
        st.add_sequence(&[2, 3, 9]);
        for (h, w) in [(u32::MAX, 2), (2, 3), (3, 9), (3, 2), (9, 9)] {
            let hh = if h == u32::MAX { st.bos() } else { h };
            assert!((st.prob(hh, w) - brute_prob(&seqs(), h, w, &[2, 3, 9])).abs() < 1e-12, "{h} {w}");
        }
        assert_eq!(st.n(), 12 + 3);
    }

    #[test]
    fn a_fork_grows_alone() {
        let mut st = CacheState::new(Arc::new(CacheBase::new(V, &seqs())));
        st.add_sequence(&[2, 3]);
        let mut a = st.fork();
        let mut b = st.fork();
        a.add(3, 11);
        assert_eq!(st.prob(3, 11), 0.0);
        assert_eq!(b.prob(3, 11), 0.0);
        assert!(a.prob(3, 11) > 0.0);
        assert_eq!(b.n(), st.n());
        assert_eq!(a.n(), st.n() + 1);
        b.add(3, 12);
        assert_eq!(a.prob(3, 12), 0.0);
    }

    #[test]
    fn seen_counts_the_token_apart_from_the_one_just_typed() {
        let mut st = CacheState::new(Arc::new(CacheBase::new(V, &[vec![1, 2, 3]])));
        assert!(st.seen(st.bos(), 0));
        assert!(st.seen(2, 0));
        assert!(!st.seen(9, 0));
        st.add(st.bos(), 9);
        assert!(!st.seen(9, 1));
        st.add(9, 9);
        assert!(st.seen(9, 1));
        assert!(!CacheState::new(Arc::new(CacheBase::new(V, &[]))).seen(1, 0));
    }

    #[test]
    fn an_empty_cache_never_mixes() {
        let st = CacheState::new(Arc::new(CacheBase::new(V, &[])));
        let p: Row = vec![1.0 / V as f32; V as usize].into();
        let out = st.mix(&p, None, false, CacheFit { a: 0.0, b: 0.0, c: 0.0 });
        assert!(Arc::ptr_eq(&out, &p));
    }

    #[test]
    fn mix_is_a_convex_combination() {
        let st = CacheState::new(Arc::new(CacheBase::new(V, &seqs())));
        let p: Row = vec![1.0 / V as f32; V as usize].into();
        let fit = CacheFit { a: -1.0, b: 0.1, c: 0.5 };
        let out = st.mix(&p, Some(2), true, fit);
        let mu = fit.mu(st.n() as f64, st.seen(2, 1));
        let (ids, pc) = st.row(2);
        let mut want: Vec<f64> = p.iter().map(|&x| (1.0 - mu) * x as f64).collect();
        for (&w, &q) in ids.iter().zip(&pc) {
            want[w as usize] += mu * q;
        }
        for (o, w) in out.iter().zip(&want) {
            assert!((*o as f64 - w).abs() < 1e-6);
        }
        assert!((out.iter().map(|&x| x as f64).sum::<f64>() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn mu_formula() {
        let f = CacheFit { a: -2.0, b: 0.5, c: 1.0 };
        assert!((f.mu(10.0, true) - 1.0 / (1.0 + (-(-2.0 + 0.5 * 11f64.ln() + 1.0)).exp())).abs() < 1e-12);
        assert_eq!(f.mu(0.0, true), 0.0);
    }

    #[test]
    fn session_caches_keep_the_last_few_and_their_extras() {
        let mut sc = SessionCaches::new(V, 2);
        sc.set("a", &[vec![1, 2, 3]]);
        sc.set("b", &[vec![4, 5]]);
        sc.set("c", &[vec![6]]);
        assert_eq!(sc.state(Some("a"), &[], 0).n(), 0);
        assert_eq!(sc.state(Some("b"), &[], 0).n(), 2);
        let mut st = sc.state(Some("c"), &[vec![8, 9]], 1);
        assert_eq!(st.n(), 3);
        st.add(9, 1);
        assert_eq!(sc.state(Some("c"), &[vec![8, 9]], 1).n(), 3);
        assert_eq!(sc.state(Some("c"), &[vec![8, 9, 10]], 2).n(), 4);
        assert_eq!(sc.state(None, &[vec![1]], 0).n(), 1);
    }
}
