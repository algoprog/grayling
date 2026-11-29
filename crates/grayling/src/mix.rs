//! Mixing the language model's and the small model's distributions: the gate's features, the gate, the language switch.
//!
//! Distributions are probability vectors over the language model's ids. The gate's lambda is the weight of the LANGUAGE MODEL:
//! P = lambda * P_llm + (1 - lambda) * P_slm (the research's convention: the weight of the entropy of the language model is
//! negative, so a language model that is unsure gives the small model more).

use std::path::Path;

use serde::Deserialize;

use crate::rows::Row;
use crate::{Error, Plan, Result};

const LOGIT_LIMIT: f64 = 30.0;

/// The gate reads these seven features, in this order (the research's names).
pub const FEATURES: [&str; 7] = ["llm_entropy", "llm_maxp", "slm_entropy", "slm_maxp", "slm_unk", "log1p_pos", "word_start"];

/// Entropy (nats) and the largest probability of a probability vector. Entries that are zero add nothing. The vector kernel takes the
/// logarithms in single precision: the entropy is right to about 2e-7 of itself (the gate's weight to under 1e-6), and about four
/// times quicker than the double-precision logarithms of the research's code.
fn entropy_maxp(p: &[f32]) -> (f64, f64) {
    let (h, m) = crate::simd::entropy_max(p);
    (h, m as f64)
}

/// The seven features of one decoding step: entropy and largest probability of each model, the small model's P(<unk>),
/// log(1 + the number of target tokens before this step), the word-start flag (the research's real decoding always passes 1).
pub fn gate_features(p_llm: &[f32], p_slm: &[f32], unk: f64, position: usize, word_start: f64) -> [f64; 7] {
    let (le, lm) = entropy_maxp(p_llm);
    let (se, sm) = entropy_maxp(p_slm);
    [le, lm, se, sm, unk, (position as f64).ln_1p(), word_start]
}

/// lambda = sigmoid(w . standardize(f) + b); P = lambda P_llm + (1 - lambda) P_slm.
#[derive(Debug, Clone, PartialEq)]
pub struct Gate {
    w: [f64; 7],
    b: f64,
    mu: [f64; 7],
    sd: [f64; 7],
}

/// The research's gate file. Missing `mu` and `sd` are zeros and ones; `meta` and other fields are ignored.
#[derive(Deserialize)]
struct GateFile {
    #[serde(default = "features_list")]
    features: Vec<String>,
    w: Vec<f64>,
    b: f64,
    mu: Option<Vec<f64>>,
    sd: Option<Vec<f64>>,
}

fn features_list() -> Vec<String> {
    FEATURES.iter().map(|s| s.to_string()).collect()
}

fn seven(name: &str, v: &[f64]) -> Result<[f64; 7]> {
    v.try_into().map_err(|_| Error::Model(format!("the gate's {name} has {} values, not 7", v.len())))
}

impl Gate {
    pub fn load(path: &Path) -> Result<Gate> {
        Gate::from_json(&std::fs::read_to_string(path)?)
    }

    pub fn from_json(s: &str) -> Result<Gate> {
        let f: GateFile = serde_json::from_str(s)?;
        if f.features.iter().map(String::as_str).ne(FEATURES) {
            return Err(Error::Model("the gate reads other features than this engine computes".into()));
        }
        let mu = match f.mu {
            Some(v) => seven("mu", &v)?,
            None => [0.0; 7],
        };
        let sd = match f.sd {
            Some(v) => seven("sd", &v)?,
            None => [1.0; 7],
        };
        Ok(Gate { w: seven("w", &f.w)?, b: f.b, mu, sd })
    }

    /// The language model's weight for these features. A logit that is NaN counts as 0 and one beyond +-30 is clamped: a feature
    /// with a tiny sd (the shipped gate's slm_unk) can give a huge z.
    pub fn lam(&self, f: &[f64; 7]) -> f64 {
        let mut logit = self.b;
        for (((&x, &m), &sd), &w) in f.iter().zip(&self.mu).zip(&self.sd).zip(&self.w) {
            logit += (x - m) / sd * w;
        }
        let logit = if logit.is_nan() { 0.0 } else { logit.clamp(-LOGIT_LIMIT, LOGIT_LIMIT) };
        1.0 / (1.0 + (-logit).exp())
    }
}

/// lam * P_llm + (1 - lam) * P_slm, with lam kept within 1e-6 .. 1 - 1e-6 (as the research's). The arithmetic is NumPy's: the
/// products and the sum are in single precision, the weights are Python floats first.
pub fn linear(p_llm: &[f32], p_slm: &[f32], lam: f64) -> Row {
    let lam = lam.clamp(1e-6, 1.0 - 1e-6);
    let (a, b) = (lam as f32, (1.0 - lam) as f32);
    p_llm.iter().zip(p_slm).map(|(&x, &y)| a * x + b * y).collect()
}

/// What the language switch can say about a language: the language model alone, or the mix.
#[derive(Debug, Clone, PartialEq)]
pub struct Switch {
    choices: std::collections::HashMap<String, Plan>,
    default: Plan,
}

impl Switch {
    pub fn load(path: &Path) -> Result<Switch> {
        Switch::from_json(&std::fs::read_to_string(path)?)
    }

    /// The research's format ({"switch": {lang: choice}, "switch_default": choice}, as its gates carry it), or
    /// {"languages" or "switch": {...}, "default": choice}. A choice is "llm" or "mix"; any other name is refused.
    pub fn from_json(s: &str) -> Result<Switch> {
        let d: serde_json::Value = serde_json::from_str(s)?;
        let obj = d.as_object().ok_or_else(|| Error::Model("the switch is not a JSON object".into()))?;
        let table = |k: &str| obj.get(k).and_then(|v| v.as_object()).filter(|m| !m.is_empty());
        let ch = table("switch").or_else(|| table("languages")).cloned().unwrap_or_default();
        let text = |k: &str| obj.get(k).and_then(|v| v.as_str()).filter(|t| !t.is_empty());
        let default = text("switch_default").or_else(|| text("default")).unwrap_or("mix");
        let mut choices = std::collections::HashMap::new();
        for (lang, v) in &ch {
            let c = v.as_str().ok_or_else(|| Error::Model(format!("the switch's choice for {lang} is not a name")))?;
            choices.insert(lang.clone(), parse_choice(c)?);
        }
        Ok(Switch { choices, default: parse_choice(default)? })
    }

    /// The plan for a language (None, or one the switch does not list: the default).
    pub fn choice(&self, lang: Option<&str>) -> Plan {
        match lang {
            Some(l) if !l.is_empty() => self.choices.get(l).copied().unwrap_or(self.default),
            _ => self.default,
        }
    }
}

impl Default for Switch {
    fn default() -> Self {
        Switch { choices: Default::default(), default: Plan::Mix }
    }
}

fn parse_choice(c: &str) -> Result<Plan> {
    match c {
        "llm" => Ok(Plan::Llm),
        "mix" => Ok(Plan::Mix),
        other => Err(Error::Model(format!("the switch has the choice {other:?}: only \"llm\" and \"mix\" are known"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate(w: [f64; 7], b: f64) -> Gate {
        Gate { w, b, mu: [0.0; 7], sd: [1.0; 7] }
    }

    #[test]
    fn entropy_and_max_probability() {
        let (e, m) = entropy_maxp(&[0.5, 0.25, 0.25, 0.0]);
        assert!((e - -(0.5 * 0.5f64.ln() + 2.0 * 0.25 * 0.25f64.ln())).abs() < 1e-6, "single-precision logarithms: {e}");
        assert_eq!(m, 0.5);
    }

    #[test]
    fn features_in_the_documented_order() {
        let a = [0.7, 0.1, 0.1, 0.1];
        let b = [0.25; 4];
        let f = gate_features(&a, &b, 0.02, 4, 1.0);
        assert!((f[1] - 0.7f32 as f64).abs() < 1e-7);
        assert!((f[2] - 4f64.ln()).abs() < 1e-6);
        assert!((f[3] - 0.25).abs() < 1e-12);
        assert_eq!(f[4], 0.02);
        assert!((f[5] - 5f64.ln()).abs() < 1e-12);
        assert_eq!(f[6], 1.0);
    }

    #[test]
    fn lambda_is_the_language_models_weight() {
        let g = gate([-1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], 0.0);
        assert!(g.lam(&[0.1, 0., 0., 0., 0., 0., 0.]) > g.lam(&[5.0, 0., 0., 0., 0., 0., 0.]));
        assert!((g.lam(&[0.0; 7]) - 0.5).abs() < 1e-15);
    }

    #[test]
    fn gate_standardises_the_features() {
        let g = Gate { w: [1.0, 0., 0., 0., 0., 0., 0.], b: 0.0, mu: [2.0, 0., 0., 0., 0., 0., 0.], sd: [4.0, 1., 1., 1., 1., 1., 1.] };
        assert!((g.lam(&[6.0, 0., 0., 0., 0., 0., 0.]) - 1.0 / (1.0 + (-1.0f64).exp())).abs() < 1e-15);
    }

    #[test]
    fn gate_loads_the_research_format_and_refuses_other_features() {
        let s = r#"{"features": ["llm_entropy", "llm_maxp", "slm_entropy", "slm_maxp", "slm_unk", "log1p_pos", "word_start"],
                    "w": [0.1,0.1,0.1,0.1,0.1,0.1,0.1], "b": 0.3, "mu": [0,0,0,0,0,0,0], "sd": [1,1,1,1,1,1,1], "meta": {"x": 1}}"#;
        let g = Gate::from_json(s).unwrap();
        assert_eq!(g.b, 0.3);
        let other = s.replace("llm_entropy", "other");
        assert!(matches!(Gate::from_json(&other), Err(Error::Model(_))));
    }

    #[test]
    fn the_gate_logit_is_clamped_and_nan_is_zero() {
        // the shipped gate's slm_unk: a tiny sd
        let g =
            Gate { w: [0., 0., 0., 0., -0.06, 0., 0.], b: 0.0, mu: [0., 0., 0., 0., 1.8e-9, 0., 0.], sd: [1., 1., 1., 1., 1e-6, 1., 1.] };
        let lam = g.lam(&[3., 0.4, 3., 0.4, 0.01, 1., 1.]);
        assert!(lam > 0.0 && lam < 1e-12);
        assert!(g.lam(&[3., 0.4, 3., 0.4, -1e3, 1., 1.]) > 1.0 - 1e-12);
        assert_eq!(g.lam(&[0., 0., 0., 0., 1e9, 0., 0.]), 1.0 / (1.0 + 30f64.exp()));
        let nan = gate([0.0; 7], f64::NAN);
        assert_eq!(nan.lam(&[0.0; 7]), 0.5);
    }

    #[test]
    fn linear_mix_is_kept_inside_the_unit_interval() {
        let a = [1.0f32, 0.0];
        let b = [0.0f32, 1.0];
        let r = linear(&a, &b, 0.25);
        assert!((r[0] - 0.25).abs() < 1e-6 && (r[1] - 0.75).abs() < 1e-6);
        assert!((linear(&a, &b, 2.0)[0] - 1.0).abs() < 1e-5);
        assert!((linear(&a, &b, -1.0)[1] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn switch_research_format_and_default() {
        let s = Switch::from_json(r#"{"switch": {"eng_Latn": "llm", "ace_Latn": "mix"}, "switch_default": "mix", "w": [0]}"#).unwrap();
        assert_eq!(s.choice(Some("eng_Latn")), Plan::Llm);
        assert_eq!(s.choice(Some("ace_Latn")), Plan::Mix);
        assert_eq!(s.choice(Some("xxx_Latn")), Plan::Mix);
        assert_eq!(s.choice(None), Plan::Mix);
        let s2 = Switch::from_json(r#"{"languages": {"a": "llm"}, "default": "llm"}"#).unwrap();
        assert_eq!(s2.choice(Some("zzz")), Plan::Llm);
        assert!(Switch::from_json(r#"{"switch": {"a": "fast"}}"#).is_err());
    }
}
