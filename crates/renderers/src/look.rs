//! How the cells of a table look, as far as that can set the names of its columns apart from the
//! values below them.
use foldhash::fast::FixedState;
use std::hash::{BuildHasher, Hash};

/// How a cell and the first text in it look. It says only whether another cell looks the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Look(u64);

impl Look {
    /// From signs such as whether the text is bold, and the colour of the cell.
    pub fn new(signs: impl Hash) -> Self {
        Self(FixedState::with_seed(0).hash_one(signs))
    }
}

/// Whether one can see something of a text.
pub fn shows(text: &str) -> bool {
    let empty = |c| {
        matches!(
            c,
            '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FEFF}'
        )
    };
    !text.chars().all(|c| c.is_whitespace() || empty(c))
}

/// Gives the looks of the cells in a row of a table, each with its column, from left to right. Rows
/// and columns are counted from 0. A cell without text has no look.
pub type Looks<'a> = &'a mut dyn FnMut(usize) -> Vec<(usize, Look)>;
