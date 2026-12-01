//! What decoding reads: the next-token chances after a prompt and a path of tokens.

use std::sync::Arc;

use crate::Result;

/// A probability vector over the language model's token ids (all zeros where nothing has a chance).
pub type Row = Arc<[f32]>;

/// The rows after the text before the caret. `path`: the tokens decoded so far (the language model's ids).
pub trait Rows {
    fn row(&mut self, path: &[u32]) -> Result<Row>;

    /// The rows after several paths, in the order of `paths`: a source that can make several together does (the small model reads its
    /// weights once for a few), the others one after the other.
    fn rows(&mut self, paths: &[Vec<u32>]) -> Result<Vec<Row>> {
        paths.iter().map(|p| self.row(p)).collect()
    }

    /// Whether the row after this path is made already (asking for it costs nothing).
    fn cached(&self, _path: &[u32]) -> bool {
        false
    }

    /// The paths whose rows are made already.
    fn cached_paths(&self) -> Vec<Vec<u32>> {
        Vec::new()
    }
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

/// The first entry with the largest value (as NumPy's argmax; a NaN is skipped, and a row with no number in it gives 0).
pub fn argmax(row: &[f32]) -> usize {
    crate::simd::first_eq(row, crate::simd::max(row)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argmax_is_the_first_of_the_largest() {
        assert_eq!(argmax(&[0.1, 0.5, 0.2, 0.5, 0.0]), 1);
        assert_eq!(argmax(&[0.5]), 0);
        assert_eq!(argmax(&[]), 0);
        assert_eq!(argmax(&[f32::NEG_INFINITY; 5]), 0);
        let mut long = vec![0.0f32; 1000];
        long[777] = 0.3;
        long[900] = 0.3;
        assert_eq!(argmax(&long), 777);
        long[40] = f32::NAN;
        assert_eq!(argmax(&long), 777, "a NaN is skipped");
    }
}
