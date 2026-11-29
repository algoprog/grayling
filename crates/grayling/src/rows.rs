//! What decoding reads: the next-token chances after a prompt and a path of tokens.

use std::sync::Arc;

use crate::Result;

/// A probability vector over the language model's token ids (all zeros where nothing has a chance).
pub type Row = Arc<[f32]>;

/// The rows after the text before the caret. `path`: the tokens decoded so far (the language model's ids).
pub trait Rows {
    fn row(&mut self, path: &[u32]) -> Result<Row>;
}

impl<F: FnMut(&[u32]) -> Result<Row>> Rows for F {
    fn row(&mut self, path: &[u32]) -> Result<Row> {
        self(path)
    }
}

/// Asked between steps: true when the request is no longer wanted.
pub type Cancel<'a> = &'a dyn Fn() -> bool;

/// The sum of some entries of a row, in double precision.
pub fn sum_at(row: &[f32], ids: &[u32]) -> f64 {
    ids.iter().map(|&i| row[i as usize] as f64).sum()
}

/// The first entry with the largest value (as NumPy's argmax).
pub fn argmax(row: &[f32]) -> usize {
    let mut best = 0;
    for (i, &v) in row.iter().enumerate() {
        if v > row[best] {
            best = i;
        }
    }
    best
}
