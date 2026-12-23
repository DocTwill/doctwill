//! Added by DocTwill: the words of a page in the orders that the look for a table without lines
//! asks for. There are two such looks for many pages, and they differ only in how far the words
//! of one column can stand apart.
use super::{detect_page_columns, detect_rows, edge_row_ids, tables_of, RowCluster};
use super::{Table, TableDetectionConfig, TextSpan};
use std::borrow::Cow;
use std::cell::OnceCell;

/// The numbers in the order of [`crate::utils::safe_float_cmp`], each with its place: from the
/// smallest one on, equal ones as they stand, and what is no number at the end.
fn rising(numbers: impl Iterator<Item = f32>) -> Vec<(f32, usize)> {
    const SIGN: u32 = 1 << 31;
    let key = |(at, number): (usize, f32)| {
        // Zero has two signs. The bits of a number below it fall when it rises.
        let bits = (number + 0.0).to_bits();
        let bits = if bits < SIGN { bits | SIGN } else { !bits };
        let bits = if number.is_nan() { u32::MAX } else { bits };
        u64::from(bits) << 32 | at as u64
    };
    let number = |key: u64| {
        let bits = (key >> 32) as u32;
        f32::from_bits(if bits < SIGN { !bits } else { bits & !SIGN })
    };
    let mut keys: Vec<u64> = numbers.enumerate().map(key).collect();
    keys.sort_unstable();
    let each = keys.into_iter();
    each.map(|key| (number(key), key as u32 as usize)).collect()
}

/// The words of a page, or those of one of its columns.
pub(super) struct Words<'a> {
    pub spans: Cow<'a, [TextSpan]>,
    row_tolerance: f32,
    edges: OnceCell<Vec<(f32, usize)>>,
    middles: OnceCell<Vec<(f32, usize)>>,
    rows: OnceCell<Vec<RowCluster>>,
    row_ids: OnceCell<Vec<usize>>,
}

impl<'a> Words<'a> {
    pub fn new(spans: impl Into<Cow<'a, [TextSpan]>>, row_tolerance: f32) -> Self {
        Self {
            spans: spans.into(),
            row_tolerance,
            edges: OnceCell::new(),
            middles: OnceCell::new(),
            rows: OnceCell::new(),
            row_ids: OnceCell::new(),
        }
    }

    /// The left and the right edges of the words from left to right. The left one has twice the
    /// place of its word, and the right one has one more.
    pub fn edges(&self) -> &[(f32, usize)] {
        let both = |span: &TextSpan| [span.bbox.left(), span.bbox.right()];
        self.edges
            .get_or_init(|| rising(self.spans.iter().flat_map(both)))
    }

    /// The left edges from left to right, each with the place of its word.
    pub fn lefts(&self) -> impl Iterator<Item = (f32, usize)> + '_ {
        let left = self.edges().iter().filter(|(_, at)| at % 2 == 0);
        left.map(|&(x, at)| (x, at / 2))
    }

    /// The heights of the middles of the words from the lowest one on, each with the place of its
    /// word.
    pub fn middles(&self) -> &[(f32, usize)] {
        let middle = |span: &TextSpan| span.bbox.center().y;
        self.middles
            .get_or_init(|| rising(self.spans.iter().map(middle)))
    }

    /// The rows of [`detect_rows`].
    pub fn rows(&self) -> &[RowCluster] {
        self.rows
            .get_or_init(|| detect_rows(self, self.row_tolerance))
    }

    /// The rows of [`edge_row_ids`].
    pub fn row_ids(&self) -> &[usize] {
        self.row_ids
            .get_or_init(|| edge_row_ids(self, self.row_tolerance))
    }
}

/// The words of a page, parted into its columns when a look for tables asks for them.
pub struct PageWords<'a> {
    pub spans: &'a [TextSpan],
    row_tolerance: f32,
    columns: OnceCell<Vec<Words<'a>>>,
}

impl<'a> PageWords<'a> {
    /// The rows of the words are those of `config`, whatever a look asks for later.
    pub fn new(spans: &'a [TextSpan], config: &TableDetectionConfig) -> Self {
        Self {
            spans,
            row_tolerance: config.row_tolerance,
            columns: OnceCell::new(),
        }
    }

    /// The tables that the words form without any line. Each column of the page is looked at by
    /// itself: two columns of text are no table that is as wide as the page.
    pub fn tables(&self, config: &TableDetectionConfig) -> Vec<Table> {
        if !config.enabled || self.spans.is_empty() {
            return Vec::new();
        }
        let columns = self.columns.get_or_init(|| self.parted());
        columns
            .iter()
            .flat_map(|words| tables_of(words, config))
            .collect()
    }

    fn parted(&self) -> Vec<Words<'a>> {
        let columns = detect_page_columns(self.spans);
        if columns.len() <= 1 {
            return vec![Words::new(self.spans, self.row_tolerance)];
        }
        let inside = |&(from, to): &(f32, f32)| {
            let within = |span: &&TextSpan| {
                let center = span.bbox.x + span.bbox.width / 2.0;
                center >= from && center <= to
            };
            self.spans.iter().filter(within).cloned().collect()
        };
        let filled = columns
            .iter()
            .map(inside)
            .filter(|spans: &Vec<_>| !spans.is_empty());
        filled
            .map(|spans| Words::new(spans, self.row_tolerance))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_is_that_of_a_stable_sort() {
        let mut seed = 3u32;
        let mut next = |most: u32| {
            seed = (u64::from(seed) * 48_271 % 0x7fff_ffff) as u32;
            seed % most
        };
        let odd = [
            f32::NAN,
            -f32::NAN,
            f32::INFINITY,
            -f32::INFINITY,
            -0.0,
            0.0,
            f32::MIN_POSITIVE,
            -1e-42,
            f32::MAX,
            f32::MIN,
        ];
        for count in [0, 1, 2, 9, 200] {
            for _ in 0..200 {
                let number = |_| match next(4) {
                    0 => odd[next(10) as usize],
                    1 => next(7) as f32 - 3.0,
                    _ => next(20_000) as f32 * 0.37 - 900.0,
                };
                let numbers: Vec<f32> = (0..count).map(number).collect();
                let mut stable: Vec<usize> = (0..count).collect();
                stable.sort_by(|&a, &b| crate::utils::safe_float_cmp(numbers[a], numbers[b]));
                let found = rising(numbers.iter().copied());
                assert!(found.iter().map(|&(_, at)| at).eq(stable), "{numbers:?}");
                for (number, at) in found {
                    let as_given = numbers[at];
                    assert!(number == as_given || number.is_nan() && as_given.is_nan());
                }
            }
        }
    }
}
