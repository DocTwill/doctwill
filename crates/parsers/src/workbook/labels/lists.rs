//! A word behind figures can be a remark about the current record
//! or the start of a separate list. Use the local run and its headings.
use super::{AROUND, Cell, Kind, Labels, Line, Table, cell_at, is_label};
use std::collections::HashSet;

#[derive(PartialEq)]
pub(super) enum Key {
    First,
    Own,
    Unknown,
}

/// A calculation using fields from both sides of a text field on
/// this row links them as one record. The text alone cannot name
/// the amounts to its right in that case.
pub(super) fn crosses(table: &Table<'_>, line: &Line<'_>, middle: u32) -> bool {
    let rest = &line.cells[line.cells.partition_point(|c| c.column <= middle)..];
    rest.iter().take(AROUND).any(|cell| {
        let Some(f) = table.sheet.formula(line.row, cell.column) else {
            return false;
        };
        let mut left = false;
        let mut right = false;
        for (token, _) in super::pieces(table.sheet.expression(f)) {
            if let super::Token::Place {
                sheet: None,
                first,
                last,
            } = token
            {
                for place in [first, last] {
                    if place.row.is_some_and(|a| a.at == line.row)
                        && let Some(c) = place.column
                    {
                        left |= c.at + 1 == middle;
                        right |= c.at > middle && c.at < cell.column;
                    }
                }
            }
        }
        left && right
    })
}

impl<'a> Labels<'a> {
    /// Use a leading key only when the calculation connects the two
    /// sides or a local run rules out a separate list.
    pub(super) fn leading(
        &self,
        table: &Table<'a>,
        keys: &[u32],
        line: &Line<'a>,
        middle: u32,
        column: u32,
    ) -> Option<String> {
        let [first] = keys else { return None };
        let f = table.sheet.formula(line.row, column)?;
        let reads = super::pieces(table.sheet.expression(f)).any(|(t, _)| match t {
            super::Token::Place {
                sheet: None,
                first,
                last,
            } => [first, last].iter().any(|c| {
                c.column.is_some_and(|a| a.at + 1 == middle)
                    && c.row.is_some_and(|a| a.at == line.row)
            }),
            _ => false,
        });
        if !reads {
            return None;
        }
        let key = cell_at(line, *first).filter(|c| is_label(c))?;
        Self::words(table.sheet, key)
    }

    pub(super) fn list(&self, table: &Table<'a>, at: usize, middle: &Cell, column: u32) -> Key {
        let lines = &table.lines;
        let sheet = table.sheet;
        let k = middle.column;
        let start = table.columns[0];
        if crosses(table, &lines[at], k) {
            return Key::First;
        }

        // Stop at a number, two consecutive blanks, or the neighborhood
        // limit. A single blank may be a separator within the list.
        let mut lo = at;
        let mut hi = at;
        for prev in (0..at).rev().take(AROUND) {
            if lines[lo].row > lines[prev].row + 2 {
                break;
            }
            if let Some(c) = cell_at(&lines[prev], k) {
                if c.kind != Kind::Text {
                    break;
                }
                if self.heads(c, Some(middle)) {
                    break;
                }
                lo = prev;
            }
        }
        for next in at + 1..(at + 1 + AROUND).min(lines.len()) {
            if lines[next].row > lines[hi].row + 2 {
                break;
            }
            if let Some(c) = cell_at(&lines[next], k) {
                if c.kind != Kind::Text || self.heads(c, Some(middle)) {
                    break;
                }
                hi = next;
            }
        }
        let mut distinct = HashSet::new();
        let mut gap = true;
        let mut left_only = 0;
        let mut right_only = 0;
        for l in &lines[lo..=hi] {
            let word = cell_at(l, k).filter(|c| c.kind == Kind::Text);
            if let Some(c) = word {
                distinct.insert(sheet.shown(c).trim());
                gap &= k > 0 && cell_at(l, k - 1).is_none();
            }
            let n = l.cells.partition_point(|c| c.column < k);
            let left = l.cells[..n]
                .iter()
                .rev()
                .take(AROUND)
                .any(|c| c.kind != Kind::Text);
            let right = l.cells[n..]
                .iter()
                .take(AROUND)
                .take_while(|c| c.column <= column)
                .any(|c| c.column > k && c.kind != Kind::Text);
            if left && !right && word.is_none() {
                left_only += 1
            }
            if right && !left {
                right_only += 1
            }
        }
        // A row number, date or year can precede the very first
        // text column. It is not an earlier list without its own words.
        let prior = &lines[at].cells[..lines[at].cells.partition_point(|c| c.column < k)];
        if distinct.len() >= 3
            && !prior.is_empty()
            && prior.len() <= AROUND
            && prior.iter().all(|c| c.kind != Kind::Text)
        {
            return Key::Own;
        }
        let mut own = false;
        for l in lines[..lo]
            .iter()
            .rev()
            .take(AROUND)
            .chain(lines[table.header.clone()].iter().rev())
        {
            let Some(head) = cell_at(l, k).filter(|c| c.kind == Kind::Text) else {
                continue;
            };
            // Skip earlier records containing an isolated text value.
            if !self.heads(head, None) && l.cells.iter().take(AROUND).any(|c| c.kind != Kind::Text)
            {
                continue;
            }
            let first =
                cell_at(l, start).is_some_and(|c| c.kind == Kind::Text && self.alike(c, head));
            let value_head = cell_at(l, column).filter(|c| c.kind == Kind::Text);
            let value = value_head.is_some_and(|c| self.alike(c, head));
            // A local header starting at this text field is stronger
            // than coincidental alignment with a list on the left.
            if value && !first && self.heads(head, None) {
                return Key::Own;
            }
            let mut names = HashSet::new();
            let again = l
                .cells
                .iter()
                .take(AROUND)
                .filter(|c| c.kind == Kind::Text)
                .any(|c| !names.insert(sheet.shown(c).trim()));
            if first && value && !again {
                return Key::First;
            }
            // A units line immediately below the field names can
            // repeat one word across every amount. Look above it.
            if again && !first && value && names.len() == 1 {
                continue;
            }
            // Repeated placeholders in amount columns identify no
            // list. Repeated headings must occur on opposite sides.
            let again = again
                && l.cells
                    .iter()
                    .take(AROUND)
                    .filter(|c| c.kind == Kind::Text && c.column < k)
                    .any(|a| {
                        l.cells.iter().take(AROUND).any(|b| {
                            b.kind == Kind::Text
                                && b.column >= k
                                && sheet.shown(a) == sheet.shown(b)
                        })
                    });
            // A lone heading over the label can start a separate list.
            // A differently styled heading above the amounts still counts.
            if again || (value_head.is_none() && cell_at(l, k + 1).is_none()) {
                own = true;
            }
            break;
        }
        if distinct.len() < 3 {
            return Key::Unknown;
        }
        if gap || own || left_only + right_only >= 2 {
            return Key::Own;
        }
        Key::Unknown
    }
}
