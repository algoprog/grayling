//! Vector kernels with run-time dispatch: what the small model's forward pass spends its time in.
//!
//! x86_64 uses AVX2+FMA, and AVX-512F where it is faster (found with `is_x86_feature_detected!`, once); aarch64 uses NEON (always there);
//! everything else, wasm32 included, runs plain loops written so that the compiler vectorises them (with `+simd128` it does so there too).
//! `GRAYLING_SIMD=scalar|avx2|avx512` lowers the choice (for tests and for finding a problem).
//!
//! Matrices are row-major `f32`. The products are of the form `C = A · Wᵀ` with `W` as a linear layer holds it (`[out, in]`): the small
//! model's weights are used as they lie in the file, and each product picks its kernel by the number of rows of `A`:
//! a few rows (decoding: one token) read every row of `W` once and take its dot products with each row of `A` (no copy of `W`);
//! more rows (a prompt) pack `NR` rows of `W` into a panel and run a register-blocked outer-product kernel over all of `A`.

#![allow(clippy::too_many_arguments)]
// The kernels index several small arrays by the same row or lane number, which is what the loops mean.
#![allow(clippy::needless_range_loop)]
// AVX-512 intrinsics are stable from Rust 1.89 (the toolchain file pins 1.94); the workspace's `rust-version` of 1.88 should be 1.89.
#![allow(clippy::incompatible_msrv)]

use std::cell::RefCell;
use std::sync::OnceLock;

/// What the kernels run on.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Isa {
    Scalar,
    Neon,
    Avx2,
    Avx512,
}

impl Isa {
    pub fn name(self) -> &'static str {
        match self {
            Isa::Scalar => "scalar",
            Isa::Neon => "neon",
            Isa::Avx2 => "avx2+fma",
            Isa::Avx512 => "avx512f",
        }
    }
}

/// Every instruction set this computer has, the plainest first (what the tests compare).
pub fn available() -> Vec<Isa> {
    #[allow(unused_mut)]
    let mut v = vec![Isa::Scalar];
    #[cfg(target_arch = "aarch64")]
    v.push(Isa::Neon);
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
            v.push(Isa::Avx2);
            if is_x86_feature_detected!("avx512f") {
                v.push(Isa::Avx512);
            }
        }
    }
    v
}

/// The instruction set in use.
pub fn isa() -> Isa {
    static ISA: OnceLock<Isa> = OnceLock::new();
    *ISA.get_or_init(|| {
        let have = available();
        let best = *have.last().expect("scalar is always there");
        match std::env::var("GRAYLING_SIMD").ok().as_deref() {
            Some("scalar") => Isa::Scalar,
            Some("avx2") if have.contains(&Isa::Avx2) => Isa::Avx2,
            Some("avx512") if have.contains(&Isa::Avx512) => Isa::Avx512,
            _ => best,
        }
    })
}

/// Whether the autovectorised kernels may be compiled for AVX2.
#[cfg(target_arch = "x86_64")]
#[inline]
fn avx2() -> bool {
    cfg!(target_arch = "x86_64") && isa() >= Isa::Avx2
}

/// A function written as plain loops, and a copy of it compiled for AVX2+FMA that is used when the computer has them (the compiler
/// vectorises both; the plain code must not use `mul_add`, which is a library call without the `fma` feature).
macro_rules! versioned {
    ($(#[$meta:meta])* pub fn $name:ident($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        $(#[$meta])*
        pub fn $name($($arg: $ty),*) $(-> $ret)? {
            #[inline(always)]
            fn body($($arg: $ty),*) $(-> $ret)? $body
            #[cfg(target_arch = "x86_64")]
            if avx2() {
                #[target_feature(enable = "avx2,fma")]
                unsafe fn fast($($arg: $ty),*) $(-> $ret)? {
                    body($($arg),*)
                }
                // SAFETY: `avx2()` is true only when the computer has AVX2 and FMA.
                return unsafe { fast($($arg),*) };
            }
            body($($arg),*)
        }
    };
}

// ---- elementwise and reductions ------------------------------------------------------------------------------------------------

versioned! {
    /// The dot product of two vectors of one length.
    pub fn dot(a: &[f32], b: &[f32]) -> f32 {
        let n = a.len().min(b.len());
        let (a, b) = (&a[..n], &b[..n]);
        let mut acc = [0f32; 16];
        let (ca, cb) = (a.chunks_exact(16), b.chunks_exact(16));
        let (ra, rb) = (ca.remainder(), cb.remainder());
        for (x, y) in ca.zip(cb) {
            for i in 0..16 {
                acc[i] += x[i] * y[i];
            }
        }
        let mut s = 0f32;
        for (x, y) in ra.iter().zip(rb) {
            s += x * y;
        }
        let mut t = [0f32; 8];
        for i in 0..8 {
            t[i] = acc[i] + acc[i + 8];
        }
        s + ((t[0] + t[4]) + (t[1] + t[5])) + ((t[2] + t[6]) + (t[3] + t[7]))
    }
}

versioned! {
    /// `y += alpha * x`.
    pub fn axpy(alpha: f32, x: &[f32], y: &mut [f32]) {
        for (y, x) in y.iter_mut().zip(x) {
            *y += alpha * x;
        }
    }
}

versioned! {
    /// `y += x`.
    pub fn add_assign(y: &mut [f32], x: &[f32]) {
        for (y, x) in y.iter_mut().zip(x) {
            *y += x;
        }
    }
}

versioned! {
    /// The largest value (a NaN is skipped; -inf for an empty slice).
    pub fn max(x: &[f32]) -> f32 {
        let mut m = [f32::NEG_INFINITY; 16];
        let c = x.chunks_exact(16);
        let r = c.remainder();
        for ch in c {
            for i in 0..16 {
                m[i] = if ch[i] > m[i] { ch[i] } else { m[i] };
            }
        }
        let mut best = f32::NEG_INFINITY;
        for v in m.iter().chain(r) {
            if *v > best {
                best = *v;
            }
        }
        best
    }
}

versioned! {
    /// The place of the first entry equal to `v`.
    pub fn first_eq(x: &[f32], v: f32) -> Option<usize> {
        let c = x.chunks_exact(32);
        let r = c.remainder();
        let mut at = 0;
        for ch in c {
            // one answer for the whole chunk, which the compiler makes a vector comparison
            if ch.iter().fold(false, |any, &e| any | (e == v)) {
                return ch.iter().position(|&e| e == v).map(|i| at + i);
            }
            at += 32;
        }
        r.iter().position(|&e| e == v).map(|i| at + i)
    }
}

versioned! {
    /// `(-sum(p ln p) over the entries that are normal numbers above 0, in double precision; the largest entry)`: the entropy and the
    /// largest chance of a distribution. The logarithms are single precision (about one part in 10^7 each); an entry that is not a
    /// normal number (it is below 1.2e-38) adds less than 1e-36 and is left out. Worked in blocks so that each loop is a simple one
    /// the compiler turns into vector code: the terms in single precision, then their sum in double precision.
    pub fn entropy_max(p: &[f32]) -> (f64, f32) {
        let mut acc = [0f64; 8];
        let mut best = [0f32; 8];
        let mut term = [0f32; 256];
        let mut h_rest = 0f64;
        for block in p.chunks(256) {
            let t = &mut term[..block.len()];
            for (o, &x) in t.iter_mut().zip(block) {
                *o = if x >= f32::MIN_POSITIVE { x * ln1(x) } else { 0.0 };
            }
            let c = t.chunks_exact(8);
            let rest = c.remainder();
            for o in c {
                for i in 0..8 {
                    acc[i] -= o[i] as f64;
                }
            }
            for &v in rest {
                h_rest -= v as f64;
            }
            let c = block.chunks_exact(8);
            let rest = c.remainder();
            for ch in c {
                for i in 0..8 {
                    best[i] = if ch[i] > best[i] { ch[i] } else { best[i] };
                }
            }
            for &x in rest {
                if x > best[0] {
                    best[0] = x;
                }
            }
        }
        let mut m = 0f32;
        for &b in &best {
            if b > m {
                m = b;
            }
        }
        (h_rest + ((acc[0] + acc[4]) + (acc[1] + acc[5])) + ((acc[2] + acc[6]) + (acc[3] + acc[7])), m)
    }
}

versioned! {
    /// The sum of an `f32` slice, accumulated in `f64`.
    pub fn sum_f64(x: &[f32]) -> f64 {
        let mut acc = [0f64; 8];
        let c = x.chunks_exact(8);
        let r = c.remainder();
        for ch in c {
            for i in 0..8 {
                acc[i] += ch[i] as f64;
            }
        }
        let mut s = 0f64;
        for v in r {
            s += *v as f64;
        }
        s + ((acc[0] + acc[4]) + (acc[1] + acc[5])) + ((acc[2] + acc[6]) + (acc[3] + acc[7]))
    }
}

versioned! {
    /// One row `x * rsqrt(mean(x²) + eps) * w`, as `RMSNorm` does.
    pub fn rms_norm(x: &[f32], w: &[f32], eps: f32, out: &mut [f32]) {
        let n = x.len();
        let mut acc = [0f32; 16];
        let c = x.chunks_exact(16);
        let r = c.remainder();
        for ch in c {
            for i in 0..16 {
                acc[i] += ch[i] * ch[i];
            }
        }
        let mut ss = 0f32;
        for v in r {
            ss += v * v;
        }
        let mut t = [0f32; 8];
        for i in 0..8 {
            t[i] = acc[i] + acc[i + 8];
        }
        ss += ((t[0] + t[4]) + (t[1] + t[5])) + ((t[2] + t[6]) + (t[3] + t[7]));
        let scale = 1.0 / (ss / n as f32 + eps).sqrt();
        for ((o, x), w) in out.iter_mut().zip(x).zip(w) {
            *o = x * scale * w;
        }
    }
}

versioned! {
    /// `out = a * b`.
    pub fn mul(out: &mut [f32], a: &[f32], b: &[f32]) {
        for ((o, a), b) in out.iter_mut().zip(a).zip(b) {
            *o = a * b;
        }
    }
}

versioned! {
    /// `y += a * b`.
    pub fn mul_acc(y: &mut [f32], a: &[f32], b: &[f32]) {
        for ((y, a), b) in y.iter_mut().zip(a).zip(b) {
            *y += a * b;
        }
    }
}

versioned! {
    /// `x = x * scale - shift` (the scores of an attention row, before their exponentials).
    pub fn scale_shift(x: &mut [f32], scale: f32, shift: f32) {
        for v in x.iter_mut() {
            *v = *v * scale - shift;
        }
    }
}

versioned! {
    /// `x *= scale`.
    pub fn scale(x: &mut [f32], scale: f32) {
        for v in x.iter_mut() {
            *v *= scale;
        }
    }
}

versioned! {
    /// `out = x - shift - sub` (the end of a log-softmax).
    pub fn shift_sub(x: &mut [f32], shift: f32, sub: f32) {
        for v in x.iter_mut() {
            *v = (*v - shift) - sub;
        }
    }
}

// ---- exp ----------------------------------------------------------------------------------------------------------------------

// Cephes' expf: x = n·ln2 + r with |r| <= ln2/2, e^r by a degree-6 polynomial, scaled by 2^n (about 1 ulp).
const LOG2E: f32 = std::f32::consts::LOG2_E;
const LN2_HI: f32 = 0.693_359_4;
const LN2_LO: f32 = -2.121_944_4e-4;
const EXP_P: [f32; 6] = [1.987_569_1e-4, 1.398_199_9e-3, 8.333_452e-3, 4.166_579_6e-2, 1.666_666_5e-1, 5e-1];
/// Below this e^x is below the smallest normal number: the result is 0.
const EXP_LOW: f32 = -87.336_54;
const EXP_HIGH: f32 = 88.376_26;
const ROUND_MAGIC: f32 = 12_582_912.0;

/// The plain-loop version (also what other targets run).
#[inline(always)]
fn exp1(x: f32) -> f32 {
    let xc = x.clamp(-88.0, EXP_HIGH);
    // round to nearest even by the magic-number trick: no `floor`, no library call, vectorises anywhere
    let fx = (xc * LOG2E + ROUND_MAGIC) - ROUND_MAGIC;
    let r = (xc - fx * LN2_HI) - fx * LN2_LO;
    let z = r * r;
    let mut y = EXP_P[0];
    for p in &EXP_P[1..] {
        y = y * r + p;
    }
    y = y * z + r + 1.0;
    let pow2 = f32::from_bits((((fx as i32) + 127) as u32) << 23);
    let v = y * pow2;
    if x < EXP_LOW { 0.0 } else { v }
}

/// Cephes' logf for a normal number above 0: x = m 2^e with m in [sqrt(1/2), sqrt(2)), ln(1 + (m - 1)) by a degree-8 polynomial.
#[inline(always)]
fn ln1(x: f32) -> f32 {
    const SQRT_HALF: f32 = 0.707_106_77;
    const LN2_HI_L: f32 = 0.693_359_4;
    const LN2_LO_L: f32 = -2.121_944_4e-4;
    const P: [f32; 9] = [
        7.037_683_6e-2,
        -1.151_461e-1,
        1.167_699_9e-1,
        -1.242_014_1e-1,
        1.424_932_3e-1,
        -1.666_805_8e-1,
        2.000_071_4e-1,
        -2.499_999_4e-1,
        3.333_333e-1,
    ];
    let bits = x.to_bits();
    let mut e = ((bits >> 23) & 0xff) as i32 - 126;
    let m = f32::from_bits((bits & 0x807f_ffff) | 0x3f00_0000); // x = m 2^e with m in [1/2, 1)
    let small = m < SQRT_HALF;
    let m = if small { m + m } else { m };
    e -= small as i32;
    let m = m - 1.0;
    let z = m * m;
    let mut y = P[0];
    for p in &P[1..] {
        y = y * m + p;
    }
    y = y * m * z;
    let fe = e as f32;
    y += fe * LN2_LO_L;
    y -= 0.5 * z;
    m + y + fe * LN2_HI_L
}

/// # Safety
/// `x` and `out` must be valid for `n` values (they may be the same place).
unsafe fn exp_plain(x: *const f32, out: *mut f32, n: usize) {
    for i in 0..n {
        // SAFETY: i < n
        unsafe { *out.add(i) = exp1(*x.add(i)) };
    }
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::*;
    use std::arch::x86_64::*;

    #[inline]
    #[target_feature(enable = "avx2,fma")]
    fn exp8(x: __m256) -> __m256 {
        let below = _mm256_cmp_ps::<_CMP_LT_OQ>(x, _mm256_set1_ps(EXP_LOW));
        let xc = _mm256_min_ps(_mm256_max_ps(x, _mm256_set1_ps(-88.0)), _mm256_set1_ps(EXP_HIGH));
        let fx = _mm256_round_ps::<{ _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC }>(_mm256_mul_ps(xc, _mm256_set1_ps(LOG2E)));
        let r = _mm256_fnmadd_ps(fx, _mm256_set1_ps(LN2_LO), _mm256_fnmadd_ps(fx, _mm256_set1_ps(LN2_HI), xc));
        let z = _mm256_mul_ps(r, r);
        let mut y = _mm256_set1_ps(EXP_P[0]);
        for p in &EXP_P[1..] {
            y = _mm256_fmadd_ps(y, r, _mm256_set1_ps(*p));
        }
        y = _mm256_fmadd_ps(y, z, _mm256_add_ps(r, _mm256_set1_ps(1.0)));
        let n = _mm256_slli_epi32::<23>(_mm256_add_epi32(_mm256_cvtps_epi32(fx), _mm256_set1_epi32(127)));
        _mm256_andnot_ps(below, _mm256_mul_ps(y, _mm256_castsi256_ps(n)))
    }

    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn exp_avx2(x: *const f32, out: *mut f32, n: usize) {
        let mut i = 0;
        // SAFETY: i + 8 <= n keeps the vector inside the values; the tail goes through a small buffer
        unsafe {
            while i + 8 <= n {
                _mm256_storeu_ps(out.add(i), exp8(_mm256_loadu_ps(x.add(i))));
                i += 8;
            }
            if i < n {
                let mut tmp = [0f32; 8];
                std::ptr::copy_nonoverlapping(x.add(i), tmp.as_mut_ptr(), n - i);
                _mm256_storeu_ps(tmp.as_mut_ptr(), exp8(_mm256_loadu_ps(tmp.as_ptr())));
                std::ptr::copy_nonoverlapping(tmp.as_ptr(), out.add(i), n - i);
            }
        }
    }

    #[inline]
    #[target_feature(enable = "avx512f")]
    fn exp16(x: __m512) -> __m512 {
        let below = _mm512_cmp_ps_mask::<_CMP_LT_OQ>(x, _mm512_set1_ps(EXP_LOW));
        let xc = _mm512_min_ps(_mm512_max_ps(x, _mm512_set1_ps(-88.0)), _mm512_set1_ps(EXP_HIGH));
        let fx = _mm512_roundscale_ps::<{ _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC }>(_mm512_mul_ps(xc, _mm512_set1_ps(LOG2E)));
        let r = _mm512_fnmadd_ps(fx, _mm512_set1_ps(LN2_LO), _mm512_fnmadd_ps(fx, _mm512_set1_ps(LN2_HI), xc));
        let z = _mm512_mul_ps(r, r);
        let mut y = _mm512_set1_ps(EXP_P[0]);
        for p in &EXP_P[1..] {
            y = _mm512_fmadd_ps(y, r, _mm512_set1_ps(*p));
        }
        y = _mm512_fmadd_ps(y, z, _mm512_add_ps(r, _mm512_set1_ps(1.0)));
        let n = _mm512_slli_epi32::<23>(_mm512_add_epi32(_mm512_cvtps_epi32(fx), _mm512_set1_epi32(127)));
        _mm512_maskz_mul_ps(!below, y, _mm512_castsi512_ps(n))
    }

    #[target_feature(enable = "avx512f")]
    pub unsafe fn exp_avx512(x: *const f32, out: *mut f32, n: usize) {
        let mut i = 0;
        // SAFETY: as for AVX2
        unsafe {
            while i + 16 <= n {
                _mm512_storeu_ps(out.add(i), exp16(_mm512_loadu_ps(x.add(i))));
                i += 16;
            }
            if i < n {
                let mut tmp = [0f32; 16];
                std::ptr::copy_nonoverlapping(x.add(i), tmp.as_mut_ptr(), n - i);
                _mm512_storeu_ps(tmp.as_mut_ptr(), exp16(_mm512_loadu_ps(tmp.as_ptr())));
                std::ptr::copy_nonoverlapping(tmp.as_ptr(), out.add(i), n - i);
            }
        }
    }
}

/// `out[i] = e^x[i]` (0 below -87.3, where the result is no longer a normal number).
pub fn exp_slice(x: &[f32], out: &mut [f32]) {
    exp_slice_with(isa(), x, out)
}

pub fn exp_slice_with(isa: Isa, x: &[f32], out: &mut [f32]) {
    assert_eq!(x.len(), out.len());
    // SAFETY: both are `n` long
    unsafe { exp_raw(isa, x.as_ptr(), out.as_mut_ptr(), x.len()) }
}

/// # Safety
/// `x` and `out` must be valid for `n` values; they may be the same place (each vector is loaded before it is stored).
unsafe fn exp_raw(isa: Isa, x: *const f32, out: *mut f32, n: usize) {
    // SAFETY: the caller's guarantee; an `Isa` that is chosen is one the computer has (`available`)
    unsafe {
        match isa {
            #[cfg(target_arch = "x86_64")]
            Isa::Avx512 => x86::exp_avx512(x, out, n),
            #[cfg(target_arch = "x86_64")]
            Isa::Avx2 => x86::exp_avx2(x, out, n),
            _ => exp_plain(x, out, n),
        }
    }
}

/// `e^x` of each element, in place.
pub fn exp_in_place(x: &mut [f32]) {
    // SAFETY: valid for its length; in place is allowed
    unsafe { exp_raw(isa(), x.as_ptr(), x.as_mut_ptr(), x.len()) }
}

/// `e^x` of each element as a new shared slice, written once into its final place (a `Vec` turned into an `Arc` is copied).
pub fn exp_shared(x: &[f32]) -> std::sync::Arc<[f32]> {
    let mut shared = std::sync::Arc::<[f32]>::new_uninit_slice(x.len());
    let out = std::sync::Arc::get_mut(&mut shared).expect("a new Arc is not shared");
    // SAFETY: `x` and `out` are both `x.len()` long, and `exp_raw` writes every one of the values before they are read as initialised
    unsafe {
        exp_raw(isa(), x.as_ptr(), out.as_mut_ptr().cast::<f32>(), x.len());
        shared.assume_init()
    }
}

/// `sum(e^(x - shift))` in double precision, without keeping the exponentials.
pub fn exp_shifted_sum(x: &[f32], shift: f32) -> f64 {
    let mut buf = [0f32; 1024];
    let mut total = 0f64;
    for chunk in x.chunks(buf.len()) {
        let b = &mut buf[..chunk.len()];
        for (o, v) in b.iter_mut().zip(chunk) {
            *o = v - shift;
        }
        exp_in_place(b);
        total += sum_f64(b);
    }
    total
}

versioned! {
    /// `neg_exp = -gate` (the first step of the SwiGLU activation).
    pub fn silu_mul_prep(gate: &[f32], neg_exp: &mut [f32]) {
        for (o, g) in neg_exp.iter_mut().zip(gate) {
            *o = -g;
        }
    }
}

versioned! {
    /// `out = gate / (1 + e) * up` where `e = exp(-gate)`.
    pub fn silu_mul_finish(gate: &[f32], e: &[f32], up: &[f32], out: &mut [f32]) {
        for (((o, g), e), u) in out.iter_mut().zip(gate).zip(e).zip(up) {
            *o = g / (1.0 + e) * u;
        }
    }
}

/// `out = silu(gate) * up` over equal lengths, `silu(x) = x * sigmoid(x)` (the exponentials are the vector kind: this runs over `T x ffn` values).
pub fn silu_mul(gate: &[f32], up: &[f32], out: &mut [f32]) {
    let mut e = [0f32; 512];
    let mut i = 0;
    while i < gate.len() {
        let n = (gate.len() - i).min(e.len());
        silu_mul_prep(&gate[i..i + n], &mut e[..n]);
        exp_in_place(&mut e[..n]);
        silu_mul_finish(&gate[i..i + n], &e[..n], &up[i..i + n], &mut out[i..i + n]);
        i += n;
    }
}

// ---- dot products of many rows with a few vectors ---------------------------------------------------------------------------------

/// `out[v * ldo + i] = dot(w[i * cols ..][..cols], xs[v * ldx ..][..cols])` for `i < rows`, `v < nv` (`nv` in 1..=4).
///
/// # Safety
/// The pointers must be valid for those reads and writes, and `out` must not overlap `w` or `xs`.
pub unsafe fn dot_rows_multi(w: *const f32, rows: usize, cols: usize, xs: *const f32, ldx: usize, nv: usize, out: *mut f32, ldo: usize) {
    unsafe { dot_rows_multi_with(isa(), w, rows, cols, xs, ldx, nv, out, ldo) }
}

/// # Safety
/// As [`dot_rows_multi`]; `isa` must be one of [`available`].
pub unsafe fn dot_rows_multi_with(
    isa: Isa,
    w: *const f32,
    rows: usize,
    cols: usize,
    xs: *const f32,
    ldx: usize,
    nv: usize,
    out: *mut f32,
    ldo: usize,
) {
    debug_assert!((1..=4).contains(&nv));
    // SAFETY (all arms): the caller's guarantee; the kernels are only chosen when the computer has what they need
    match isa {
        #[cfg(target_arch = "x86_64")]
        Isa::Avx512 => unsafe { x86_rows::rows_avx512(w, rows, cols, xs, ldx, nv, out, ldo) },
        #[cfg(target_arch = "x86_64")]
        Isa::Avx2 => unsafe { x86_rows::rows_avx2(w, rows, cols, xs, ldx, nv, out, ldo) },
        #[cfg(target_arch = "aarch64")]
        Isa::Neon => unsafe { neon::rows_neon(w, rows, cols, xs, ldx, nv, out, ldo) },
        _ => unsafe { rows_plain(w, rows, cols, xs, ldx, nv, out, ldo) },
    }
}

/// The product of every row of `w` (`cols` wide) with `x`: `out[i] = dot(row i, x)`; `rows` is `out.len()`.
pub fn dot_rows(w: &[f32], cols: usize, x: &[f32], out: &mut [f32]) {
    dot_rows_with(isa(), w, cols, x, out)
}

pub fn dot_rows_with(isa: Isa, w: &[f32], cols: usize, x: &[f32], out: &mut [f32]) {
    assert!(w.len() >= out.len() * cols && x.len() >= cols);
    // SAFETY: the lengths were checked, `out` is a separate slice
    unsafe { dot_rows_multi_with(isa, w.as_ptr(), out.len(), cols, x.as_ptr(), cols, 1, out.as_mut_ptr(), out.len()) }
}

unsafe fn rows_plain(w: *const f32, rows: usize, cols: usize, xs: *const f32, ldx: usize, nv: usize, out: *mut f32, ldo: usize) {
    for i in 0..rows {
        // SAFETY: the caller's guarantee
        let wr = unsafe { std::slice::from_raw_parts(w.add(i * cols), cols) };
        for v in 0..nv {
            // SAFETY: as above
            unsafe {
                let x = std::slice::from_raw_parts(xs.add(v * ldx), cols);
                *out.add(v * ldo + i) = dot_plain(wr, x);
            }
        }
    }
}

/// The reference sum (8 lanes), used by the scalar kernels.
#[inline(always)]
fn dot_plain(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0f32; 8];
    let (ca, cb) = (a.chunks_exact(8), b.chunks_exact(8));
    let (ra, rb) = (ca.remainder(), cb.remainder());
    for (x, y) in ca.zip(cb) {
        for i in 0..8 {
            acc[i] += x[i] * y[i];
        }
    }
    let mut s = 0f32;
    for (x, y) in ra.iter().zip(rb) {
        s += x * y;
    }
    s + ((acc[0] + acc[4]) + (acc[1] + acc[5])) + ((acc[2] + acc[6]) + (acc[3] + acc[7]))
}

#[cfg(target_arch = "x86_64")]
mod x86_rows {
    use std::arch::x86_64::*;

    #[inline]
    #[target_feature(enable = "avx2,fma")]
    fn hsum256(v: __m256) -> f32 {
        let s = _mm_add_ps(_mm256_castps256_ps128(v), _mm256_extractf128_ps::<1>(v));
        let s = _mm_add_ps(s, _mm_movehl_ps(s, s));
        _mm_cvtss_f32(_mm_add_ss(s, _mm_shuffle_ps::<1>(s, s)))
    }

    /// `R` rows of `w` times `NV` vectors; the tail of a row narrower than a vector is added in plain code.
    #[inline]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn group_avx2<const R: usize, const NV: usize>(
        w: *const f32,
        cols: usize,
        xs: *const f32,
        ldx: usize,
        out: *mut f32,
        ldo: usize,
    ) {
        let mut acc = [[_mm256_setzero_ps(); NV]; R];
        let mut j = 0;
        // SAFETY: j + 8 <= cols keeps every load inside its row
        unsafe {
            while j + 8 <= cols {
                let mut xv = [_mm256_setzero_ps(); NV];
                for v in 0..NV {
                    xv[v] = _mm256_loadu_ps(xs.add(v * ldx + j));
                }
                for r in 0..R {
                    let wv = _mm256_loadu_ps(w.add(r * cols + j));
                    for v in 0..NV {
                        acc[r][v] = _mm256_fmadd_ps(wv, xv[v], acc[r][v]);
                    }
                }
                j += 8;
            }
            for r in 0..R {
                for v in 0..NV {
                    let mut s = hsum256(acc[r][v]);
                    for t in j..cols {
                        s += *w.add(r * cols + t) * *xs.add(v * ldx + t);
                    }
                    *out.add(v * ldo + r) = s;
                }
            }
        }
    }

    #[inline]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn rows_nv_avx2<const NV: usize>(
        w: *const f32,
        rows: usize,
        cols: usize,
        xs: *const f32,
        ldx: usize,
        out: *mut f32,
        ldo: usize,
    ) {
        let mut i = 0;
        // SAFETY: the caller's guarantee covers rows i..i+R
        unsafe {
            if NV == 1 {
                while i + 4 <= rows {
                    group_avx2::<4, NV>(w.add(i * cols), cols, xs, ldx, out.add(i), ldo);
                    i += 4;
                }
            } else {
                while i + 2 <= rows {
                    group_avx2::<2, NV>(w.add(i * cols), cols, xs, ldx, out.add(i), ldo);
                    i += 2;
                }
            }
            while i < rows {
                group_avx2::<1, NV>(w.add(i * cols), cols, xs, ldx, out.add(i), ldo);
                i += 1;
            }
        }
    }

    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn rows_avx2(w: *const f32, rows: usize, cols: usize, xs: *const f32, ldx: usize, nv: usize, out: *mut f32, ldo: usize) {
        // SAFETY: the caller's guarantee
        unsafe {
            match nv {
                1 => rows_nv_avx2::<1>(w, rows, cols, xs, ldx, out, ldo),
                2 => rows_nv_avx2::<2>(w, rows, cols, xs, ldx, out, ldo),
                3 => rows_nv_avx2::<3>(w, rows, cols, xs, ldx, out, ldo),
                _ => rows_nv_avx2::<4>(w, rows, cols, xs, ldx, out, ldo),
            }
        }
    }

    #[inline]
    #[target_feature(enable = "avx512f")]
    unsafe fn group_avx512<const R: usize, const NV: usize>(
        w: *const f32,
        cols: usize,
        xs: *const f32,
        ldx: usize,
        out: *mut f32,
        ldo: usize,
    ) {
        let mut acc = [[_mm512_setzero_ps(); NV]; R];
        let mut j = 0;
        // SAFETY: j + 16 <= cols keeps every load inside its row; the tail uses a mask
        unsafe {
            while j + 16 <= cols {
                let mut xv = [_mm512_setzero_ps(); NV];
                for v in 0..NV {
                    xv[v] = _mm512_loadu_ps(xs.add(v * ldx + j));
                }
                for r in 0..R {
                    let wv = _mm512_loadu_ps(w.add(r * cols + j));
                    for v in 0..NV {
                        acc[r][v] = _mm512_fmadd_ps(wv, xv[v], acc[r][v]);
                    }
                }
                j += 16;
            }
            if j < cols {
                let m: __mmask16 = ((1u32 << (cols - j)) - 1) as u16;
                let mut xv = [_mm512_setzero_ps(); NV];
                for v in 0..NV {
                    xv[v] = _mm512_maskz_loadu_ps(m, xs.add(v * ldx + j));
                }
                for r in 0..R {
                    let wv = _mm512_maskz_loadu_ps(m, w.add(r * cols + j));
                    for v in 0..NV {
                        acc[r][v] = _mm512_fmadd_ps(wv, xv[v], acc[r][v]);
                    }
                }
            }
            for r in 0..R {
                for v in 0..NV {
                    *out.add(v * ldo + r) = _mm512_reduce_add_ps(acc[r][v]);
                }
            }
        }
    }

    #[inline]
    #[target_feature(enable = "avx512f")]
    unsafe fn rows_nv_avx512<const NV: usize>(
        w: *const f32,
        rows: usize,
        cols: usize,
        xs: *const f32,
        ldx: usize,
        out: *mut f32,
        ldo: usize,
    ) {
        let mut i = 0;
        // SAFETY: the caller's guarantee covers rows i..i+R
        unsafe {
            if NV == 1 {
                while i + 4 <= rows {
                    group_avx512::<4, NV>(w.add(i * cols), cols, xs, ldx, out.add(i), ldo);
                    i += 4;
                }
            } else {
                while i + 2 <= rows {
                    group_avx512::<2, NV>(w.add(i * cols), cols, xs, ldx, out.add(i), ldo);
                    i += 2;
                }
            }
            while i < rows {
                group_avx512::<1, NV>(w.add(i * cols), cols, xs, ldx, out.add(i), ldo);
                i += 1;
            }
        }
    }

    #[target_feature(enable = "avx512f")]
    pub unsafe fn rows_avx512(w: *const f32, rows: usize, cols: usize, xs: *const f32, ldx: usize, nv: usize, out: *mut f32, ldo: usize) {
        // SAFETY: the caller's guarantee
        unsafe {
            match nv {
                1 => rows_nv_avx512::<1>(w, rows, cols, xs, ldx, out, ldo),
                2 => rows_nv_avx512::<2>(w, rows, cols, xs, ldx, out, ldo),
                3 => rows_nv_avx512::<3>(w, rows, cols, xs, ldx, out, ldo),
                _ => rows_nv_avx512::<4>(w, rows, cols, xs, ldx, out, ldo),
            }
        }
    }
}

// ---- C = A · Wᵀ ---------------------------------------------------------------------------------------------------------------------

/// A register-blocked kernel: `C[mr x nc] = A[mr x k] · B[k x NR]` where `B` is `NR` consecutive values on each of `k` rows, `ldb` floats
/// apart (a packed panel, or the columns of a matrix that is already laid out so).
struct Micro {
    mr: usize,
    nr: usize,
    /// From this many rows of `A` packing the panels beats taking dot products again for every four rows (measured: the crossover on a
    /// Zen 5 is about 64 rows for AVX-512, 100 to 130 for AVX2; the plain code never packs).
    gemm_min: usize,
    tile: unsafe fn(mr: usize, a: *const f32, lda: usize, bp: *const f32, ldb: usize, k: usize, c: *mut f32, ldc: usize, nc: usize),
    /// Packs the first part of a full panel (as many values of each row as a whole number of vector blocks) by transposing blocks in
    /// registers; returns how many values of each row it did. The rest, and a panel that is not full, is packed value by value.
    pack_blocks: Option<unsafe fn(w: *const f32, k: usize, bp: *mut f32) -> usize>,
}

fn micro(isa: Isa) -> Micro {
    match isa {
        #[cfg(target_arch = "x86_64")]
        Isa::Avx512 => Micro { mr: 8, nr: 32, gemm_min: 64, tile: x86_gemm::tile_avx512, pack_blocks: Some(x86_pack::pack_avx512) },
        #[cfg(target_arch = "x86_64")]
        Isa::Avx2 => Micro { mr: 6, nr: 16, gemm_min: 128, tile: x86_gemm::tile_avx2, pack_blocks: Some(x86_pack::pack_avx2) },
        #[cfg(target_arch = "aarch64")]
        Isa::Neon => Micro { mr: 8, nr: 8, gemm_min: 96, tile: neon::tile_neon, pack_blocks: None },
        _ => Micro { mr: 4, nr: 8, gemm_min: usize::MAX, tile: tile_plain, pack_blocks: None },
    }
}

/// The width of the panels a product is cut into: the unit to split columns on between threads.
pub fn panel_width() -> usize {
    micro(isa()).nr
}

unsafe fn tile_plain(mr: usize, a: *const f32, lda: usize, bp: *const f32, ldb: usize, k: usize, c: *mut f32, ldc: usize, nc: usize) {
    const NR: usize = 8;
    let mut acc = [[0f32; NR]; 4];
    // SAFETY: the caller's guarantee (mr <= 4 rows of a, k panel rows, nc <= NR columns of c)
    unsafe {
        for p in 0..k {
            let b = std::slice::from_raw_parts(bp.add(p * ldb), NR);
            for i in 0..mr {
                let av = *a.add(i * lda + p);
                for j in 0..NR {
                    acc[i][j] += av * b[j];
                }
            }
        }
        for i in 0..mr {
            for j in 0..nc {
                *c.add(i * ldc + j) = acc[i][j];
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod x86_gemm {
    use std::arch::x86_64::*;

    #[inline]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn tile_avx2_n<const MR: usize>(
        a: *const f32,
        lda: usize,
        bp: *const f32,
        ldb: usize,
        k: usize,
        c: *mut f32,
        ldc: usize,
        nc: usize,
    ) {
        let mut acc = [[_mm256_setzero_ps(); 2]; MR];
        // SAFETY: the caller's guarantee: MR rows of a, a panel of k x 16, nc <= 16 columns of c
        unsafe {
            for p in 0..k {
                let b0 = _mm256_loadu_ps(bp.add(p * ldb));
                let b1 = _mm256_loadu_ps(bp.add(p * ldb + 8));
                for i in 0..MR {
                    let av = _mm256_broadcast_ss(&*a.add(i * lda + p));
                    acc[i][0] = _mm256_fmadd_ps(av, b0, acc[i][0]);
                    acc[i][1] = _mm256_fmadd_ps(av, b1, acc[i][1]);
                }
            }
            if nc == 16 {
                for i in 0..MR {
                    _mm256_storeu_ps(c.add(i * ldc), acc[i][0]);
                    _mm256_storeu_ps(c.add(i * ldc + 8), acc[i][1]);
                }
            } else {
                let mut tmp = [0f32; 16];
                for i in 0..MR {
                    _mm256_storeu_ps(tmp.as_mut_ptr(), acc[i][0]);
                    _mm256_storeu_ps(tmp.as_mut_ptr().add(8), acc[i][1]);
                    std::ptr::copy_nonoverlapping(tmp.as_ptr(), c.add(i * ldc), nc);
                }
            }
        }
    }

    #[target_feature(enable = "avx2,fma")]
    unsafe fn tile_avx2_dispatch(
        mr: usize,
        a: *const f32,
        lda: usize,
        bp: *const f32,
        ldb: usize,
        k: usize,
        c: *mut f32,
        ldc: usize,
        nc: usize,
    ) {
        // SAFETY: the caller's guarantee
        unsafe {
            match mr {
                1 => tile_avx2_n::<1>(a, lda, bp, ldb, k, c, ldc, nc),
                2 => tile_avx2_n::<2>(a, lda, bp, ldb, k, c, ldc, nc),
                3 => tile_avx2_n::<3>(a, lda, bp, ldb, k, c, ldc, nc),
                4 => tile_avx2_n::<4>(a, lda, bp, ldb, k, c, ldc, nc),
                5 => tile_avx2_n::<5>(a, lda, bp, ldb, k, c, ldc, nc),
                _ => tile_avx2_n::<6>(a, lda, bp, ldb, k, c, ldc, nc),
            }
        }
    }

    pub unsafe fn tile_avx2(
        mr: usize,
        a: *const f32,
        lda: usize,
        bp: *const f32,
        ldb: usize,
        k: usize,
        c: *mut f32,
        ldc: usize,
        nc: usize,
    ) {
        // SAFETY: only reached when the computer has AVX2 and FMA (`micro` is chosen from `available`)
        unsafe { tile_avx2_dispatch(mr, a, lda, bp, ldb, k, c, ldc, nc) }
    }

    #[inline]
    #[target_feature(enable = "avx512f")]
    unsafe fn tile_avx512_n<const MR: usize>(
        a: *const f32,
        lda: usize,
        bp: *const f32,
        ldb: usize,
        k: usize,
        c: *mut f32,
        ldc: usize,
        nc: usize,
    ) {
        let mut acc = [[_mm512_setzero_ps(); 2]; MR];
        // SAFETY: the caller's guarantee: MR rows of a, a panel of k x 32, nc <= 32 columns of c
        unsafe {
            for p in 0..k {
                let b0 = _mm512_loadu_ps(bp.add(p * ldb));
                let b1 = _mm512_loadu_ps(bp.add(p * ldb + 16));
                for i in 0..MR {
                    let av = _mm512_set1_ps(*a.add(i * lda + p));
                    acc[i][0] = _mm512_fmadd_ps(av, b0, acc[i][0]);
                    acc[i][1] = _mm512_fmadd_ps(av, b1, acc[i][1]);
                }
            }
            if nc == 32 {
                for i in 0..MR {
                    _mm512_storeu_ps(c.add(i * ldc), acc[i][0]);
                    _mm512_storeu_ps(c.add(i * ldc + 16), acc[i][1]);
                }
            } else {
                let mut tmp = [0f32; 32];
                for i in 0..MR {
                    _mm512_storeu_ps(tmp.as_mut_ptr(), acc[i][0]);
                    _mm512_storeu_ps(tmp.as_mut_ptr().add(16), acc[i][1]);
                    std::ptr::copy_nonoverlapping(tmp.as_ptr(), c.add(i * ldc), nc);
                }
            }
        }
    }

    #[target_feature(enable = "avx512f")]
    unsafe fn tile_avx512_dispatch(
        mr: usize,
        a: *const f32,
        lda: usize,
        bp: *const f32,
        ldb: usize,
        k: usize,
        c: *mut f32,
        ldc: usize,
        nc: usize,
    ) {
        // SAFETY: the caller's guarantee
        unsafe {
            match mr {
                1 => tile_avx512_n::<1>(a, lda, bp, ldb, k, c, ldc, nc),
                2 => tile_avx512_n::<2>(a, lda, bp, ldb, k, c, ldc, nc),
                3 => tile_avx512_n::<3>(a, lda, bp, ldb, k, c, ldc, nc),
                4 => tile_avx512_n::<4>(a, lda, bp, ldb, k, c, ldc, nc),
                5 => tile_avx512_n::<5>(a, lda, bp, ldb, k, c, ldc, nc),
                6 => tile_avx512_n::<6>(a, lda, bp, ldb, k, c, ldc, nc),
                7 => tile_avx512_n::<7>(a, lda, bp, ldb, k, c, ldc, nc),
                _ => tile_avx512_n::<8>(a, lda, bp, ldb, k, c, ldc, nc),
            }
        }
    }

    pub unsafe fn tile_avx512(
        mr: usize,
        a: *const f32,
        lda: usize,
        bp: *const f32,
        ldb: usize,
        k: usize,
        c: *mut f32,
        ldc: usize,
        nc: usize,
    ) {
        // SAFETY: only reached when the computer has AVX-512F
        unsafe { tile_avx512_dispatch(mr, a, lda, bp, ldb, k, c, ldc, nc) }
    }
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use std::arch::aarch64::*;

    #[inline]
    unsafe fn group_neon<const R: usize, const NV: usize>(
        w: *const f32,
        cols: usize,
        xs: *const f32,
        ldx: usize,
        out: *mut f32,
        ldo: usize,
    ) {
        // SAFETY: the caller's guarantee; NEON is part of every aarch64 target
        unsafe {
            let mut acc = [[vdupq_n_f32(0.0); NV]; R];
            let mut j = 0;
            while j + 4 <= cols {
                let mut xv = [vdupq_n_f32(0.0); NV];
                for v in 0..NV {
                    xv[v] = vld1q_f32(xs.add(v * ldx + j));
                }
                for r in 0..R {
                    let wv = vld1q_f32(w.add(r * cols + j));
                    for v in 0..NV {
                        acc[r][v] = vfmaq_f32(acc[r][v], wv, xv[v]);
                    }
                }
                j += 4;
            }
            for r in 0..R {
                for v in 0..NV {
                    let mut s = vaddvq_f32(acc[r][v]);
                    for t in j..cols {
                        s += *w.add(r * cols + t) * *xs.add(v * ldx + t);
                    }
                    *out.add(v * ldo + r) = s;
                }
            }
        }
    }

    #[inline]
    unsafe fn rows_nv<const NV: usize>(w: *const f32, rows: usize, cols: usize, xs: *const f32, ldx: usize, out: *mut f32, ldo: usize) {
        let mut i = 0;
        // SAFETY: the caller's guarantee
        unsafe {
            while i + 4 <= rows && NV <= 2 {
                group_neon::<4, NV>(w.add(i * cols), cols, xs, ldx, out.add(i), ldo);
                i += 4;
            }
            while i + 2 <= rows {
                group_neon::<2, NV>(w.add(i * cols), cols, xs, ldx, out.add(i), ldo);
                i += 2;
            }
            while i < rows {
                group_neon::<1, NV>(w.add(i * cols), cols, xs, ldx, out.add(i), ldo);
                i += 1;
            }
        }
    }

    pub unsafe fn rows_neon(w: *const f32, rows: usize, cols: usize, xs: *const f32, ldx: usize, nv: usize, out: *mut f32, ldo: usize) {
        // SAFETY: the caller's guarantee
        unsafe {
            match nv {
                1 => rows_nv::<1>(w, rows, cols, xs, ldx, out, ldo),
                2 => rows_nv::<2>(w, rows, cols, xs, ldx, out, ldo),
                3 => rows_nv::<3>(w, rows, cols, xs, ldx, out, ldo),
                _ => rows_nv::<4>(w, rows, cols, xs, ldx, out, ldo),
            }
        }
    }

    #[inline]
    unsafe fn tile_n<const MR: usize>(a: *const f32, lda: usize, bp: *const f32, ldb: usize, k: usize, c: *mut f32, ldc: usize, nc: usize) {
        // SAFETY: the caller's guarantee: MR rows of a, a panel of k x 8, nc <= 8 columns of c
        unsafe {
            let mut acc = [[vdupq_n_f32(0.0); 2]; MR];
            for p in 0..k {
                let b0 = vld1q_f32(bp.add(p * ldb));
                let b1 = vld1q_f32(bp.add(p * ldb + 4));
                for i in 0..MR {
                    let av = *a.add(i * lda + p);
                    acc[i][0] = vfmaq_n_f32(acc[i][0], b0, av);
                    acc[i][1] = vfmaq_n_f32(acc[i][1], b1, av);
                }
            }
            let mut tmp = [0f32; 8];
            for i in 0..MR {
                vst1q_f32(tmp.as_mut_ptr(), acc[i][0]);
                vst1q_f32(tmp.as_mut_ptr().add(4), acc[i][1]);
                std::ptr::copy_nonoverlapping(tmp.as_ptr(), c.add(i * ldc), nc);
            }
        }
    }

    pub unsafe fn tile_neon(
        mr: usize,
        a: *const f32,
        lda: usize,
        bp: *const f32,
        ldb: usize,
        k: usize,
        c: *mut f32,
        ldc: usize,
        nc: usize,
    ) {
        // SAFETY: the caller's guarantee
        unsafe {
            match mr {
                1 => tile_n::<1>(a, lda, bp, ldb, k, c, ldc, nc),
                2 => tile_n::<2>(a, lda, bp, ldb, k, c, ldc, nc),
                3 => tile_n::<3>(a, lda, bp, ldb, k, c, ldc, nc),
                4 => tile_n::<4>(a, lda, bp, ldb, k, c, ldc, nc),
                5 => tile_n::<5>(a, lda, bp, ldb, k, c, ldc, nc),
                6 => tile_n::<6>(a, lda, bp, ldb, k, c, ldc, nc),
                7 => tile_n::<7>(a, lda, bp, ldb, k, c, ldc, nc),
                _ => tile_n::<8>(a, lda, bp, ldb, k, c, ldc, nc),
            }
        }
    }
}

thread_local! {
    /// The packed panel of `W` of the product this thread is running.
    static PACK: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

/// Packs `nc <= nr` rows of `w` (each `k` long) into `bp` as `k` runs of `nr` values (the missing rows are zeros).
unsafe fn pack_panel(m: &Micro, w: *const f32, k: usize, nc: usize, bp: &mut [f32]) {
    let nr = m.nr;
    if nc < nr {
        bp[..k * nr].fill(0.0);
    }
    let mut p0 = 0;
    if let (Some(blocks), true) = (m.pack_blocks, nc == nr) {
        // SAFETY: a full panel of k values per row, and bp holds k * nr
        p0 = unsafe { blocks(w, k, bp.as_mut_ptr()) };
    }
    // The rest 16 values of every row at a time: the 16 lines of the panel they go to stay in the first-level cache while the rows go by.
    const STEP: usize = 16;
    while p0 < k {
        let len = STEP.min(k - p0);
        for j in 0..nc {
            // SAFETY: the caller's guarantee: nc rows of k values
            let row = unsafe { std::slice::from_raw_parts(w.add(j * k + p0), len) };
            for (i, v) in row.iter().enumerate() {
                bp[(p0 + i) * nr + j] = *v;
            }
        }
        p0 += len;
    }
}

#[cfg(target_arch = "x86_64")]
mod x86_pack {
    use std::arch::x86_64::*;

    /// 8 rows of 8 values transposed: `r[i]` in, column `i` out.
    #[inline]
    #[target_feature(enable = "avx2,fma")]
    fn transpose8(r: [__m256; 8]) -> [__m256; 8] {
        let t0 = _mm256_unpacklo_ps(r[0], r[1]);
        let t1 = _mm256_unpackhi_ps(r[0], r[1]);
        let t2 = _mm256_unpacklo_ps(r[2], r[3]);
        let t3 = _mm256_unpackhi_ps(r[2], r[3]);
        let t4 = _mm256_unpacklo_ps(r[4], r[5]);
        let t5 = _mm256_unpackhi_ps(r[4], r[5]);
        let t6 = _mm256_unpacklo_ps(r[6], r[7]);
        let t7 = _mm256_unpackhi_ps(r[6], r[7]);
        let u0 = _mm256_shuffle_ps::<0x44>(t0, t2);
        let u1 = _mm256_shuffle_ps::<0xEE>(t0, t2);
        let u2 = _mm256_shuffle_ps::<0x44>(t1, t3);
        let u3 = _mm256_shuffle_ps::<0xEE>(t1, t3);
        let u4 = _mm256_shuffle_ps::<0x44>(t4, t6);
        let u5 = _mm256_shuffle_ps::<0xEE>(t4, t6);
        let u6 = _mm256_shuffle_ps::<0x44>(t5, t7);
        let u7 = _mm256_shuffle_ps::<0xEE>(t5, t7);
        [
            _mm256_permute2f128_ps::<0x20>(u0, u4),
            _mm256_permute2f128_ps::<0x20>(u1, u5),
            _mm256_permute2f128_ps::<0x20>(u2, u6),
            _mm256_permute2f128_ps::<0x20>(u3, u7),
            _mm256_permute2f128_ps::<0x31>(u0, u4),
            _mm256_permute2f128_ps::<0x31>(u1, u5),
            _mm256_permute2f128_ps::<0x31>(u2, u6),
            _mm256_permute2f128_ps::<0x31>(u3, u7),
        ]
    }

    /// A full 16-row panel: blocks of 8 values of 16 rows.
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn pack_avx2(w: *const f32, k: usize, bp: *mut f32) -> usize {
        let mut p0 = 0;
        // SAFETY: p0 + 8 <= k keeps every load inside its row; the stores are rows p0..p0+8 of the panel
        unsafe {
            while p0 + 8 <= k {
                for j0 in [0usize, 8] {
                    let mut r = [_mm256_setzero_ps(); 8];
                    for (i, v) in r.iter_mut().enumerate() {
                        *v = _mm256_loadu_ps(w.add((j0 + i) * k + p0));
                    }
                    let c = transpose8(r);
                    for (i, v) in c.iter().enumerate() {
                        _mm256_storeu_ps(bp.add((p0 + i) * 16 + j0), *v);
                    }
                }
                p0 += 8;
            }
        }
        p0
    }

    /// 16 rows of 16 values transposed: `r[i]` in, column `i` out.
    #[inline]
    #[target_feature(enable = "avx512f")]
    fn transpose16(r: [__m512; 16]) -> [__m512; 16] {
        let mut t = [_mm512_setzero_ps(); 16];
        for i in 0..8 {
            t[2 * i] = _mm512_unpacklo_ps(r[2 * i], r[2 * i + 1]);
            t[2 * i + 1] = _mm512_unpackhi_ps(r[2 * i], r[2 * i + 1]);
        }
        // groups of four rows: u[4g + j] holds column j (of each 128-bit lane) of rows 4g..4g+3
        let mut u = [_mm512_setzero_ps(); 16];
        for g in 0..4 {
            let (a, b, c, d) = (
                _mm512_castps_pd(t[4 * g]),
                _mm512_castps_pd(t[4 * g + 1]),
                _mm512_castps_pd(t[4 * g + 2]),
                _mm512_castps_pd(t[4 * g + 3]),
            );
            u[4 * g] = _mm512_castpd_ps(_mm512_unpacklo_pd(a, c));
            u[4 * g + 1] = _mm512_castpd_ps(_mm512_unpackhi_pd(a, c));
            u[4 * g + 2] = _mm512_castpd_ps(_mm512_unpacklo_pd(b, d));
            u[4 * g + 3] = _mm512_castpd_ps(_mm512_unpackhi_pd(b, d));
        }
        // column 4L + j is lane L of the four groups' u[j]
        let mut out = [_mm512_setzero_ps(); 16];
        for j in 0..4 {
            let (a, b, c, d) = (u[j], u[4 + j], u[8 + j], u[12 + j]);
            let ab02 = _mm512_shuffle_f32x4::<0x88>(a, b);
            let ab13 = _mm512_shuffle_f32x4::<0xDD>(a, b);
            let cd02 = _mm512_shuffle_f32x4::<0x88>(c, d);
            let cd13 = _mm512_shuffle_f32x4::<0xDD>(c, d);
            out[j] = _mm512_shuffle_f32x4::<0x88>(ab02, cd02);
            out[4 + j] = _mm512_shuffle_f32x4::<0x88>(ab13, cd13);
            out[8 + j] = _mm512_shuffle_f32x4::<0xDD>(ab02, cd02);
            out[12 + j] = _mm512_shuffle_f32x4::<0xDD>(ab13, cd13);
        }
        out
    }

    /// A full 32-row panel: blocks of 16 values of 32 rows.
    #[target_feature(enable = "avx512f")]
    pub unsafe fn pack_avx512(w: *const f32, k: usize, bp: *mut f32) -> usize {
        let mut p0 = 0;
        // SAFETY: p0 + 16 <= k keeps every load inside its row; the stores are rows p0..p0+16 of the panel
        unsafe {
            while p0 + 16 <= k {
                for j0 in [0usize, 16] {
                    let mut r = [_mm512_setzero_ps(); 16];
                    for (i, v) in r.iter_mut().enumerate() {
                        *v = _mm512_loadu_ps(w.add((j0 + i) * k + p0));
                    }
                    let c = transpose16(r);
                    for (i, v) in c.iter().enumerate() {
                        _mm512_storeu_ps(bp.add((p0 + i) * 32 + j0), *v);
                    }
                }
                p0 += 16;
            }
        }
        p0
    }
}

/// Columns `n0..n1` of `C = A · Wᵀ`: `c[i * ldc + n] = dot(a[i * k ..][..k], w[n * k ..][..k])` for `i < t`, with `A` as `[t, k]`.
///
/// # Safety
/// `a` must hold `t * k` values, `w` rows up to `n1`, `c` the written cells; `c` must not overlap `a` or `w`; other threads may write other columns.
pub unsafe fn matmul_nt_cols(a: *const f32, t: usize, k: usize, w: *const f32, c: *mut f32, ldc: usize, n0: usize, n1: usize) {
    unsafe { matmul_nt_cols_with(isa(), a, t, k, w, c, ldc, n0, n1) }
}

/// # Safety
/// As [`matmul_nt_cols`]; `isa` must be one of [`available`].
pub unsafe fn matmul_nt_cols_with(
    isa: Isa,
    a: *const f32,
    t: usize,
    k: usize,
    w: *const f32,
    c: *mut f32,
    ldc: usize,
    n0: usize,
    n1: usize,
) {
    if t == 0 || n1 <= n0 {
        return;
    }
    // SAFETY (below): the caller's guarantee
    let m = micro(isa);
    if t < m.gemm_min {
        let mut v = 0;
        while v < t {
            let nv = (t - v).min(4);
            unsafe { dot_rows_multi_with(isa, w.add(n0 * k), n1 - n0, k, a.add(v * k), k, nv, c.add(v * ldc + n0), ldc) };
            v += nv;
        }
        return;
    }
    PACK.with(|buf| {
        let mut buf = buf.borrow_mut();
        if buf.len() < k * m.nr {
            buf.resize(k * m.nr, 0.0);
        }
        let mut n = n0;
        while n < n1 {
            let nc = (n1 - n).min(m.nr);
            unsafe {
                pack_panel(&m, w.add(n * k), k, nc, &mut buf);
                let mut i = 0;
                while i < t {
                    let mr = (t - i).min(m.mr);
                    (m.tile)(mr, a.add(i * k), k, buf.as_ptr(), m.nr, k, c.add(i * ldc + n), ldc, nc);
                    i += mr;
                }
            }
            n += nc;
        }
    });
}

/// Columns `n0..n1` of `C = A · B` for `A` `[t, k]` and `B` `[k, ..]` with `ldb` floats between its rows: `c[i * ldc + n]`.
///
/// # Safety
/// `a` must hold `t * k` values, `b` rows `0..k` up to column `n1`, `c` the written cells; `c` must not overlap `a` or `b`.
pub unsafe fn matmul_nn_cols(a: *const f32, t: usize, k: usize, b: *const f32, ldb: usize, c: *mut f32, ldc: usize, n0: usize, n1: usize) {
    unsafe { matmul_nn_cols_with(isa(), a, t, k, b, ldb, c, ldc, n0, n1) }
}

/// # Safety
/// As [`matmul_nn_cols`]; `isa` must be one of [`available`].
pub unsafe fn matmul_nn_cols_with(
    isa: Isa,
    a: *const f32,
    t: usize,
    k: usize,
    b: *const f32,
    ldb: usize,
    c: *mut f32,
    ldc: usize,
    n0: usize,
    n1: usize,
) {
    if t == 0 || n1 <= n0 {
        return;
    }
    let m = micro(isa);
    PACK.with(|buf| {
        let mut buf = buf.borrow_mut();
        let mut n = n0;
        while n < n1 {
            let nc = (n1 - n).min(m.nr);
            // SAFETY (below): the caller's guarantee; a full panel is read where it lies, a partial one is copied out zero-padded
            unsafe {
                let (bp, stride) = if nc == m.nr {
                    (b.add(n), ldb)
                } else {
                    if buf.len() < k * m.nr {
                        buf.resize(k * m.nr, 0.0);
                    }
                    buf[..k * m.nr].fill(0.0);
                    for p in 0..k {
                        std::ptr::copy_nonoverlapping(b.add(p * ldb + n), buf.as_mut_ptr().add(p * m.nr), nc);
                    }
                    (buf.as_ptr(), m.nr)
                };
                let mut i = 0;
                while i < t {
                    let mr = (t - i).min(m.mr);
                    (m.tile)(mr, a.add(i * k), k, bp, stride, k, c.add(i * ldc + n), ldc, nc);
                    i += mr;
                }
            }
            n += nc;
        }
    });
}

/// `C = A · Wᵀ` for `A` `[t, k]`, `W` `[n, k]`, `C` `[t, n]` (one thread).
pub fn matmul_nt(a: &[f32], t: usize, k: usize, w: &[f32], n: usize, c: &mut [f32]) {
    matmul_nt_with(isa(), a, t, k, w, n, c)
}

pub fn matmul_nt_with(isa: Isa, a: &[f32], t: usize, k: usize, w: &[f32], n: usize, c: &mut [f32]) {
    assert!(a.len() >= t * k && w.len() >= n * k && c.len() >= t * n);
    // SAFETY: the lengths were checked; `c` is a separate slice
    unsafe { matmul_nt_cols_with(isa, a.as_ptr(), t, k, w.as_ptr(), c.as_mut_ptr(), n, 0, n) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rnd(n: usize, seed: u64) -> Vec<f32> {
        let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                ((s >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
            })
            .collect()
    }

    fn naive(a: &[f32], t: usize, k: usize, w: &[f32], n: usize) -> Vec<f32> {
        let mut c = vec![0f32; t * n];
        for i in 0..t {
            for j in 0..n {
                c[i * n + j] = (0..k).map(|p| a[i * k + p] as f64 * w[j * k + p] as f64).sum::<f64>() as f32;
            }
        }
        c
    }

    #[test]
    fn entropy_and_largest_chance_match_the_double_precision_sum() {
        for n in [0usize, 1, 7, 8, 9, 255, 256, 257, 1000, 4099] {
            let raw = rnd(n, n as u64 + 3);
            let mut p: Vec<f32> = raw.iter().map(|x| (x * 9.0).exp()).collect();
            let total: f32 = p.iter().sum::<f32>().max(1e-30);
            p.iter_mut().for_each(|x| *x /= total);
            if n > 10 {
                p[3] = 0.0;
                p[n - 2] = 1e-39; // not a normal number: left out
                p[n / 2] = 3e-38;
            }
            let want: f64 = p.iter().filter(|&&x| x >= f32::MIN_POSITIVE).map(|&x| -(x as f64) * (x as f64).ln()).sum();
            let (h, m) = entropy_max(&p);
            assert!((h - want).abs() <= 1e-6 * want.abs().max(1e-3), "n {n}: {h} against {want}");
            assert_eq!(m, p.iter().copied().fold(0.0, f32::max), "n {n}");
        }
    }

    #[test]
    fn the_logarithm_is_close_over_the_normal_numbers() {
        let mut x = f32::MIN_POSITIVE;
        while x < 1e30 {
            let (got, want) = (ln1(x) as f64, (x as f64).ln());
            assert!((got - want).abs() <= 2e-7 * want.abs().max(1.0), "{x}: {got} against {want}");
            x *= 1.37;
        }
        for x in [0.5f32, 0.7070, 0.7075, 1.0, 1.0001, 2.0, 0.999_999] {
            assert!((ln1(x) as f64 - (x as f64).ln()).abs() <= 2e-7, "{x}");
        }
    }

    #[test]
    fn exponentials_into_a_shared_slice_and_the_first_of_equal_values() {
        let x = rnd(1003, 5).iter().map(|v| v * 40.0).collect::<Vec<f32>>();
        let shared = exp_shared(&x);
        let mut want = vec![0f32; x.len()];
        exp_slice(&x, &mut want);
        assert_eq!(&shared[..], &want[..]);
        assert!(exp_shared(&[]).is_empty());
        let mut v = vec![0.25f32; 100];
        assert_eq!(first_eq(&v, 0.25), Some(0));
        v[0] = f32::NEG_INFINITY;
        assert_eq!(first_eq(&v, 0.25), Some(1));
        assert_eq!(first_eq(&v, 0.5), None);
        v[77] = 0.5;
        v[90] = 0.5;
        assert_eq!(first_eq(&v, 0.5), Some(77));
        assert_eq!(first_eq(&[], 0.5), None);
        assert_eq!(first_eq(&[0.5; 3], 0.5), Some(0));
    }

    #[test]
    fn products_match_the_plain_sum_on_every_instruction_set() {
        for isa in available() {
            for &(t, k, n) in &[
                (1, 128, 37),
                (1, 5, 9),
                (2, 33, 8),
                (4, 384, 70),
                (3, 16, 1),
                (8, 24, 20),
                (9, 32, 33),
                (17, 100, 50),
                (250, 384, 96),
                (13, 7, 5),
                (70, 100, 50),
                (130, 33, 40),
            ] {
                let a = rnd(t * k, 1 + t as u64);
                let w = rnd(n * k, 2 + n as u64);
                let want = naive(&a, t, k, &w, n);
                let mut got = vec![0f32; t * n];
                matmul_nt_with(isa, &a, t, k, &w, n, &mut got);
                let err = got.iter().zip(&want).map(|(g, w)| (g - w).abs()).fold(0f32, f32::max);
                assert!(err < 2e-4, "{isa:?} t={t} k={k} n={n}: {err}");
                // columns in pieces give the same cells
                let mut parts = vec![0f32; t * n];
                let (mid, nr) = (n / 2, 8);
                let mid = mid / nr * nr;
                // SAFETY: the slices are as long as the call says
                unsafe {
                    matmul_nt_cols_with(isa, a.as_ptr(), t, k, w.as_ptr(), parts.as_mut_ptr(), n, 0, mid);
                    matmul_nt_cols_with(isa, a.as_ptr(), t, k, w.as_ptr(), parts.as_mut_ptr(), n, mid, n);
                }
                assert_eq!(parts, got, "{isa:?} t={t}: the same cells in two pieces");
            }
            let w = rnd(1001 * 128, 3);
            let x = rnd(128, 4);
            let mut out = vec![0f32; 1001];
            dot_rows_with(isa, &w, 128, &x, &mut out);
            let want = naive(&x, 1, 128, &w, 1001);
            assert!(out.iter().zip(&want).all(|(g, w)| (g - w).abs() < 1e-4), "{isa:?}");
        }
    }

    #[test]
    fn plain_products_of_a_matrix_in_place() {
        for isa in available() {
            for &(t, k, n, ldb) in &[(48usize, 70usize, 64usize, 64usize), (3, 9, 37, 40), (17, 130, 20, 20), (1, 5, 8, 8)] {
                let a = rnd(t * k, 11);
                let b = rnd(k * ldb, 12);
                let mut want = vec![0f32; t * n];
                for i in 0..t {
                    for j in 0..n {
                        want[i * n + j] = (0..k).map(|p| a[i * k + p] as f64 * b[p * ldb + j] as f64).sum::<f64>() as f32;
                    }
                }
                let mut got = vec![0f32; t * n];
                // SAFETY: the slices are as long as the call says
                unsafe { matmul_nn_cols_with(isa, a.as_ptr(), t, k, b.as_ptr(), ldb, got.as_mut_ptr(), n, 0, n) };
                let err = got.iter().zip(&want).map(|(g, w)| (g - w).abs()).fold(0f32, f32::max);
                assert!(err < 3e-4, "{isa:?} t={t} k={k} n={n}: {err}");
            }
        }
    }

    #[test]
    fn exp_is_close_to_the_true_value() {
        let x: Vec<f32> = (0..20_000).map(|i| -90.0 + i as f32 * 0.0049).chain([f32::NEG_INFINITY, -1e30, 0.0, 88.3]).collect();
        for isa in available() {
            let mut out = vec![0f32; x.len()];
            exp_slice_with(isa, &x, &mut out);
            for (v, o) in x.iter().zip(&out) {
                let want = (*v as f64).exp();
                if want < 1.2e-38 {
                    assert!(*o as f64 <= 1.2e-38, "{isa:?} {v}: {o}");
                } else if want < 1e38 {
                    assert!(((*o as f64 - want) / want).abs() < 4e-7, "{isa:?} exp({v}) = {o}, want {want}");
                }
            }
        }
        let mut one = [0.0f32];
        exp_in_place(&mut one);
        assert_eq!(one[0], 1.0);
    }

    #[test]
    fn reductions() {
        let x = rnd(1003, 5);
        assert_eq!(max(&x), x.iter().cloned().fold(f32::MIN, f32::max));
        assert_eq!(max(&[]), f32::NEG_INFINITY);
        assert_eq!(max(&[f32::NEG_INFINITY, f32::NEG_INFINITY]), f32::NEG_INFINITY);
        let want: f64 = x.iter().map(|v| *v as f64).sum();
        assert!((sum_f64(&x) - want).abs() < 1e-9);
        let y = rnd(1003, 6);
        let want: f64 = x.iter().zip(&y).map(|(a, b)| *a as f64 * *b as f64).sum();
        assert!((dot(&x, &y) as f64 - want).abs() < 1e-3);
        let mut z = y.clone();
        axpy(0.5, &x, &mut z);
        assert!(z.iter().zip(x.iter().zip(&y)).all(|(z, (x, y))| (*z - (y + 0.5 * x)).abs() < 1e-6));
        let shifted = exp_shifted_sum(&x, 1.0);
        let want: f64 = x.iter().map(|v| (*v as f64 - 1.0).exp()).sum();
        assert!(((shifted - want) / want).abs() < 1e-6);
    }

    #[test]
    fn silu_and_norm() {
        let g = rnd(777, 7).iter().map(|v| v * 8.0).collect::<Vec<_>>();
        let u = rnd(777, 8);
        let mut out = vec![0f32; 777];
        silu_mul(&g, &u, &mut out);
        for i in 0..777 {
            let want = g[i] as f64 / (1.0 + (-(g[i] as f64)).exp()) * u[i] as f64;
            assert!((out[i] as f64 - want).abs() < 2e-6, "{} {} {}", g[i], out[i], want);
        }
        let x = rnd(50, 9);
        let w = rnd(50, 10);
        let mut o = vec![0f32; 50];
        rms_norm(&x, &w, 1e-5, &mut o);
        let ms: f64 = x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / 50.0;
        for i in 0..50 {
            let want = x[i] as f64 / (ms + 1e-5).sqrt() * w[i] as f64;
            assert!((o[i] as f64 - want).abs() < 1e-5);
        }
    }
}
