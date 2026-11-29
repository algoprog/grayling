//! The small model's configuration (`config.py`): the fields of `SLMConfig`, their defaults, and a release's `config.json` "slm" part.

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// What one layer of the small model is: a double-gated short convolution, a full-attention layer, or a sliding-window attention layer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// `c`
    Conv,
    /// `a`
    Full,
    /// `s`
    Sliding,
}

/// The small model's configuration. Unknown fields of a `config.json` are ignored; a missing one has the Python default; `sandwich` and
/// `rotary`, which depend on `arch` when they are not given, are filled in on reading (as `SLMConfig.__post_init__` does).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(try_from = "Raw")]
pub struct SlmConfig {
    /// `lfm` or `tf` (any other name is read as `lfm`, as the Python code does).
    pub arch: String,
    pub vocab: usize,
    pub d: usize,
    pub n_layers: usize,
    pub ffn: usize,
    pub heads: usize,
    pub kv_heads: usize,
    /// The short convolution's length (lfm).
    pub kernel: usize,
    /// The sliding window of the sliding attention layers (0: every attention layer is full).
    pub window: usize,
    /// A norm on each mixer / MLP output.
    pub sandwich: bool,
    pub qk_norm: bool,
    /// The fraction of the head dimension that is rotated.
    pub rotary: f64,
    pub rope_theta: f64,
    pub max_len: usize,
    pub norm_eps: f64,
    /// More than 0: a factorised tied embedding, ids -> rank -> d (and the output through the same two factors).
    pub emb_rank: usize,
}

/// The fields as a file has them (what is missing is filled in by `TryFrom`).
#[derive(Deserialize)]
#[serde(default)]
struct Raw {
    arch: String,
    vocab: usize,
    d: usize,
    n_layers: usize,
    ffn: usize,
    heads: usize,
    kv_heads: usize,
    kernel: usize,
    window: usize,
    sandwich: Option<bool>,
    qk_norm: bool,
    rotary: Option<f64>,
    rope_theta: f64,
    max_len: usize,
    norm_eps: f64,
    emb_rank: usize,
}

impl Default for Raw {
    fn default() -> Self {
        Raw {
            arch: "lfm".into(),
            vocab: 32000,
            d: 192,
            n_layers: 6,
            ffn: 512,
            heads: 6,
            kv_heads: 2,
            kernel: 3,
            window: 0,
            sandwich: None,
            qk_norm: true,
            rotary: None,
            rope_theta: 10000.0,
            max_len: 2048,
            norm_eps: 1e-5,
            emb_rank: 0,
        }
    }
}

impl TryFrom<Raw> for SlmConfig {
    type Error = String;

    fn try_from(r: Raw) -> std::result::Result<Self, String> {
        let cfg = SlmConfig {
            sandwich: r.sandwich.unwrap_or(r.arch == "lfm"),
            rotary: r.rotary.unwrap_or(if r.arch == "lfm" { 0.5 } else { 1.0 }),
            arch: r.arch,
            vocab: r.vocab,
            d: r.d,
            n_layers: r.n_layers,
            ffn: r.ffn,
            heads: r.heads,
            kv_heads: r.kv_heads,
            kernel: r.kernel,
            window: r.window,
            qk_norm: r.qk_norm,
            rope_theta: r.rope_theta,
            max_len: r.max_len,
            norm_eps: r.norm_eps,
            emb_rank: r.emb_rank,
        };
        // The Python class asserts the head layout when it is made; the rest is what the engine needs to run it.
        cfg.validate().map_err(|e| e.to_string())?;
        Ok(cfg)
    }
}

impl Default for SlmConfig {
    fn default() -> Self {
        Raw::default().try_into().expect("the defaults are a valid configuration")
    }
}

impl SlmConfig {
    pub fn head_dim(&self) -> usize {
        self.d / self.heads
    }

    /// How many dimensions of a head are rotated (an even number).
    pub fn rot_dim(&self) -> usize {
        (self.head_dim() as f64 * self.rotary) as usize / 2 * 2
    }

    /// lfm: c,c,a,c,a,c,... (attention at 2,4,6,...); tf: all attention. With a window, every second attention layer, starting with the
    /// first, slides.
    pub fn layer_types(&self) -> Vec<Kind> {
        let mut kinds: Vec<Kind> =
            (0..self.n_layers).map(|i| if self.arch == "tf" || (i >= 2 && i % 2 == 0) { Kind::Full } else { Kind::Conv }).collect();
        if self.window > 0 {
            for (k, kind) in kinds.iter_mut().filter(|k| **k == Kind::Full).enumerate() {
                if k % 2 == 0 {
                    *kind = Kind::Sliding;
                }
            }
        }
        kinds
    }

    /// Whether the numbers make a model that can run (the head layout the Python class asserts, and what the engine's code relies on).
    pub fn validate(&self) -> Result<()> {
        let bad = |what: &str| Err(Error::Model(format!("the small model's configuration is not usable: {what}")));
        if self.heads == 0
            || self.kv_heads == 0
            || self.d == 0
            || !self.d.is_multiple_of(self.heads)
            || !self.heads.is_multiple_of(self.kv_heads)
        {
            return bad("d must be a multiple of heads, and heads of kv_heads");
        }
        if self.n_layers == 0 || self.ffn == 0 || self.kernel == 0 || self.max_len == 0 {
            return bad("n_layers, ffn, kernel and max_len must be at least 1");
        }
        if self.vocab < 6 {
            return bad("the vocabulary must hold the six specials");
        }
        if !(0.0..=1.0).contains(&self.rotary) || self.rotary.is_nan() {
            return bad("rotary is a fraction between 0 and 1");
        }
        if !self.rope_theta.is_finite() || self.rope_theta <= 0.0 || !self.norm_eps.is_finite() {
            return bad("rope_theta and norm_eps must be finite numbers");
        }
        Ok(())
    }

    /// The configuration from a release's `config.json` "slm" part (fields it does not know are ignored).
    pub fn from_value(v: &serde_json::Value) -> Result<SlmConfig> {
        serde_json::from_value(v.clone()).map_err(|e| Error::Model(format!("the small model's configuration is not usable: {e}")))
    }

    /// The configuration from a whole release `config.json` (its "slm" part).
    pub fn from_release_json(s: &str) -> Result<SlmConfig> {
        let v: serde_json::Value = serde_json::from_str(s)?;
        match v.get("slm") {
            Some(slm) => Self::from_value(slm),
            None => Err(Error::Model("config.json has no \"slm\" part".into())),
        }
    }

    pub fn to_value(&self) -> serde_json::Value {
        serde_json::to_value(self).expect("a configuration is JSON")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_post_init() {
        let c: SlmConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(c, SlmConfig::default());
        assert_eq!((c.vocab, c.d, c.n_layers, c.heads, c.kv_heads), (32000, 192, 6, 6, 2));
        assert!(c.sandwich && c.rotary == 0.5);
        let t: SlmConfig = serde_json::from_str(r#"{"arch":"tf","d":24,"heads":4,"kv_heads":1,"zzz":3}"#).unwrap();
        assert!(!t.sandwich && t.rotary == 1.0);
        assert_eq!(t.layer_types(), vec![Kind::Full; 6]);
        let t: SlmConfig = serde_json::from_str(r#"{"arch":"tf","sandwich":true,"rotary":0.25}"#).unwrap();
        assert!(t.sandwich && t.rotary == 0.25);
    }

    #[test]
    fn layers_and_rotation() {
        use Kind::*;
        let c = SlmConfig { n_layers: 10, d: 384, heads: 6, ..SlmConfig::default() };
        assert_eq!(c.layer_types(), vec![Conv, Conv, Full, Conv, Full, Conv, Full, Conv, Full, Conv]);
        assert_eq!((c.head_dim(), c.rot_dim()), (64, 32));
        let w = SlmConfig { window: 5, n_layers: 7, ..SlmConfig::default() };
        assert_eq!(w.layer_types(), vec![Conv, Conv, Sliding, Conv, Full, Conv, Sliding]);
        let odd = SlmConfig { d: 30, heads: 6, rotary: 0.7, ..SlmConfig::default() };
        assert_eq!((odd.head_dim(), odd.rot_dim()), (5, 2));
    }

    #[test]
    fn bad_layouts_are_refused() {
        assert!(serde_json::from_str::<SlmConfig>(r#"{"d":30,"heads":4}"#).is_err());
        assert!(serde_json::from_str::<SlmConfig>(r#"{"heads":6,"kv_heads":4}"#).is_err());
        let real = r#"{"format":"x","slm":{"vocab":430,"d":32,"heads":4,"emb_rank":16}}"#;
        assert_eq!(SlmConfig::from_release_json(real).unwrap().emb_rank, 16);
        assert!(SlmConfig::from_release_json("{}").is_err());
    }

    #[test]
    fn round_trips() {
        let c = SlmConfig { arch: "tf".into(), window: 4, emb_rank: 8, ..SlmConfig::default() };
        assert_eq!(SlmConfig::from_value(&c.to_value()).unwrap(), c);
    }
}
