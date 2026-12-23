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

/// Whether nothing above has the same words. Headers and footers of several sections often repeat, also
/// with another layout for the pages on the left and on the right.
pub(super) fn is_new(block: &Block, seen: &mut HashSet<String>) -> bool {
    match block {
        Block::Text { text, .. } => seen.insert(same(text)),
        Block::Table(plan) => {
            let cells = plan.rows.iter().flatten().map(|(_, text)| text.as_str());
            let words = same(&cells.collect::<Vec<_>>().join(" "));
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
        while let Some(head) = heads.next_if(|head| head.below <= at) {
            let Some((names, lines)) = margins[head.blocks].split_last_mut() else {
                continue;
            };
            let fits = matches!((&block, &*names), (Block::Table(values), Some(Block::Table(names)))
                if head.below == at && values.is_named_by(names));
            if !fits {
                continue;
            }
            let lines = lines.iter_mut().filter_map(Option::take);
            joined.extend(lines.filter(|line| is_new(line, seen)));
            let names = names.take().inspect(|names| {
                is_new(names, seen);
            });
            if let (Block::Table(values), Some(Block::Table(names))) = (&mut block, names) {
                values.put_below(names);
            }
        }
        joined.push(block);
    }
    joined
}

impl Plan {
    /// Whether another table ends its columns where this one does, and only the other one names them.
    fn is_named_by(&self, names: &Self) -> bool {
        let whole = |plan: &Self| plan.columns >= COLUMNS && plan.ends.len() == plan.columns;
        if !whole(self) || !whole(names) || self.columns != names.columns {
            return false;
        }
        let last = self.columns - 1;
        // Programs give the two tables widths that differ by a few percent.
        let scale = self.ends[last] / names.ends[last];
        let mut ends = self.ends.iter().zip(&names.ends);
        let fits = (0.9..1.1).contains(&scale)
            && ends.all(|(end, name)| (end - name * scale).abs() <= NEAR);
        let row = |row: Option<&Vec<(usize, String)>>| -> Vec<_> {
            let cells = row.into_iter().flatten();
            cells.map(|(column, text)| (*column, same(text))).collect()
        };
        let above = row(names.rows.iter().rfind(|row| !row.is_empty()));
        fits && names.nested.is_empty()
            && above.len() * 2 >= names.columns
            && above != row(self.rows.first())
            && self.headers == 0
            && !self.is_named()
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
