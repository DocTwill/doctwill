//! Names of columns that stand above the page.
//!
//! A report of a statistics program has a table that runs over many pages, and the header of the page
//! repeats its title and the names of its columns. So the names are a table of their own in the file, and
//! the text begins with the values, in columns of the same widths. A reader sees one table.
use super::{super::Plan, Block, same};
use doctwill_core::Merge;
use std::{collections::HashSet, ops::Range};

/// A letterhead has a part at the left, one in the middle and one at the right. More columns that fit
/// those of the table below name them.
const COLUMNS: usize = 4;
/// Edges this close, in twentieths of a point, belong to one column.
const NEAR: f64 = 20.0;

/// The header of a page, if it ends with a table.
pub(super) struct Head {
    /// The first block of the text below it
    pub(super) below: usize,
    /// Its own blocks among those above and below all pages
    pub(super) blocks: Range<usize>,
}

/// The words of a block.
fn said(block: &Block) -> String {
    match block {
        Block::Text { text, .. } => same(text),
        Block::Table(plan) => {
            let cells = plan.rows.iter().flatten().map(|(_, text)| text.as_str());
            same(&cells.collect::<Vec<_>>().join(" "))
        }
        Block::Picture { .. } => String::new(),
    }
}

/// The words of a header, by which it is known again.
pub(super) fn words(head: &[Block]) -> Vec<String> {
    head.iter().map(said).collect()
}

/// Whether nothing above has the same words. Headers and footers of several sections often repeat, also
/// with another layout for the pages on the left and on the right.
pub(super) fn is_new(block: &Block, seen: &mut HashSet<String>) -> bool {
    match block {
        Block::Text { .. } => seen.insert(said(block)),
        Block::Table(plan) => {
            let words = said(block);
            !plan.nested.is_empty() || !words.is_empty() && seen.insert(words)
        }
        Block::Picture { .. } => true,
    }
}

/// Moves each header whose table names the columns of the first table below it in front of that table, and
/// makes one table of both.
pub(super) fn join(
    body: Vec<Block>,
    margins: &mut [Option<Block>],
    heads: Vec<Head>,
    seen: &mut HashSet<String>,
) -> Vec<Block> {
    let mut heads = heads.into_iter().peekable();
    let mut joined = Vec::with_capacity(body.len());
    for (at, mut block) in body.into_iter().enumerate() {
        let mut above = Vec::new();
        while let Some(head) = heads.next_if(|head| head.below <= at) {
            above.extend((head.below == at).then_some(head.blocks));
        }
        // A file can have any number of headers above one table: that one is read once.
        if let Block::Table(values) = &mut block
            && !above.is_empty()
            && values.headers == 0
            && !values.is_named()
        {
            let first = texts(values.rows.first());
            let fits = |head: &Range<usize>| {
                matches!(&margins[head.clone()], [.., Some(Block::Table(names))]
                    if values.has_columns_of(names) && names.names_columns(&first))
            };
            let named = above.into_iter().find(fits);
            if let Some((names, lines)) = named.and_then(|head| margins[head].split_last_mut()) {
                let lines = lines.iter_mut().filter_map(Option::take);
                joined.extend(lines.filter(|line| is_new(line, seen)));
                let names = names.take().inspect(|names| {
                    is_new(names, seen);
                });
                if let Some(Block::Table(names)) = names {
                    values.put_below(names);
                }
            }
        }
        joined.push(block);
    }
    joined
}

/// The cells of a row, each with its column.
fn texts(row: Option<&Vec<(usize, String)>>) -> Vec<(usize, String)> {
    let cells = row.into_iter().flatten();
    cells.map(|(column, text)| (*column, same(text))).collect()
}

impl Plan {
    /// Whether another table ends its columns where this one does.
    fn has_columns_of(&self, names: &Self) -> bool {
        let whole = |plan: &Self| plan.columns >= COLUMNS && plan.ends.len() == plan.columns;
        if self.columns != names.columns || !whole(self) || !whole(names) {
            return false;
        }
        let last = self.columns - 1;
        // Programs give the two tables widths that differ by a few percent.
        let scale = self.ends[last] / names.ends[last];
        let mut ends = self.ends.iter().zip(&names.ends);
        (0.9..1.1).contains(&scale) && ends.all(|(end, name)| (end - name * scale).abs() <= NEAR)
    }

    /// Whether its last row can name columns whose first row of values is `values`.
    fn names_columns(&self, values: &[(usize, String)]) -> bool {
        let names = texts(self.rows.iter().rfind(|row| !row.is_empty()));
        self.nested.is_empty() && names.len() * 2 >= self.columns && names != values
    }

    /// Puts the rows with the names of its columns above its own.
    fn put_below(&mut self, names: Self) {
        let rows = names.rows.len();
        let below = |merge: Merge| Merge {
            row: merge.row + rows,
            ..merge
        };
        let own = std::mem::replace(&mut self.spans, names.spans);
        self.spans.extend(own.into_iter().map(below));
        self.nested.iter_mut().for_each(|inner| inner.0 += rows);
        self.rows.splice(0..0, names.rows);
        self.more.splice(0..0, names.more);
        self.headers = rows;
    }
}
