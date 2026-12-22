//! The columns of a table whose rows have widths of their own.
//!
//! In a word processor each row can end its cells somewhere else: after a cell was dragged, or
//! because a program gave the headings other widths than the rows below. A person reads such rows
//! as one table. Taken as they are, their edges make columns that nobody sees: each text stands in
//! two of them, and a value stands below the heading beside its own as well.
use std::{collections::HashSet, mem};

/// Joins the edges of different rows that a person takes for one. `edges` holds those of all rows
/// in ascending order, `rows` where the cells of each row end. Two edges stay apart if a row has a
/// cell between them, or if one lies half as far from the edge that most rows have as a cell beside
/// them is wide. So the middle of each cell stays in its column. Of edges that are one, the first
/// remains.
pub(crate) fn join<R: Iterator<Item = f64>>(edges: &mut Vec<f64>, rows: impl Iterator<Item = R>) {
    // For each edge, the width of the narrowest cell beside it, and the rows that have it.
    let mut room = vec![f64::INFINITY; edges.len()];
    let mut users = vec![HashSet::new(); edges.len()];
    let (mut before, mut kinds) = (vec![], 0u32);
    for row in rows {
        let row: Vec<f64> = row.collect();
        if row == before {
            continue;
        }
        let (mut left, mut last) = (0., None);
        for &right in &row {
            let Some(at) = edges.partition_point(|&e| e <= right).checked_sub(1) else {
                continue;
            };
            for edge in [Some(at), last].into_iter().flatten() {
                room[edge] = room[edge].min(right - left);
            }
            users[at].insert(kinds);
            (left, last) = (right, Some(at));
        }
        kinds += 1;
        before = row;
    }
    // Edges that are one follow each other: the last of them, for the first, and the first, for
    // the last. The nearest are joined first. For the first also the one that most rows have.
    let mut last: Vec<usize> = (0..edges.len()).collect();
    let (mut first, mut most) = (last.clone(), last.clone());
    let uses: Vec<usize> = users.iter().map(HashSet::len).collect();
    let mut order: Vec<usize> = (1..edges.len()).collect();
    order.sort_by(|&a, &b| (edges[a] - edges[a - 1]).total_cmp(&(edges[b] - edges[b - 1])));
    let mut joined = vec![false; edges.len()];
    for right in order {
        let (left, end) = (first[right - 1], last[right]);
        let narrow = room[left].min(room[right]);
        let mut middle = most[left];
        if uses[most[right]] > uses[middle] {
            middle = most[right];
        }
        if (edges[end] - edges[middle]).max(edges[middle] - edges[left]) >= narrow / 2. {
            continue;
        }
        let (small, large) = if users[left].len() < users[right].len() {
            (left, right)
        } else {
            (right, left)
        };
        if users[small].iter().any(|row| users[large].contains(row)) {
            continue;
        }
        let (some, mut all) = (mem::take(&mut users[small]), mem::take(&mut users[large]));
        all.extend(some);
        users[left] = all;
        (room[left], most[left]) = (narrow, middle);
        (last[left], first[end]) = (end, left);
        joined[right] = true;
    }
    let mut joined = joined.into_iter();
    edges.retain(|_| !joined.next().unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(rows: &[&[f64]]) -> Vec<f64> {
        let mut edges = rows.concat();
        edges.sort_by(f64::total_cmp);
        edges.dedup();
        join(&mut edges, rows.iter().map(|row| row.iter().copied()));
        edges
    }

    #[test]
    fn rows_that_end_their_cells_a_little_apart_share_their_columns() {
        let rows: [&[f64]; 3] = [
            &[2250., 4500., 6750., 9000.],
            &[3000., 5000., 7000., 9000.],
            &[2900., 5100., 6800., 8900.],
        ];
        assert_eq!(joined(&rows), [2250., 4500., 6750., 8900.]);
    }

    #[test]
    fn a_cell_between_two_edges_keeps_them_apart() {
        // The second row has both edges, the third one near either of them.
        let rows: [&[f64]; 3] = [&[1000., 3000.], &[1000., 1100., 3000.], &[1050., 3000.]];
        assert_eq!(joined(&rows), [1000., 1050., 1100., 3000.]);
        let rows: [&[f64]; 3] = [&[3000., 9000.], &[1000., 2000., 3300., 9000.], &[9000.]];
        assert_eq!(joined(&rows), [1000., 2000., 3000., 9000.]);
    }

    #[test]
    fn an_edge_in_the_middle_of_a_cell_is_its_own() {
        let rows: [&[f64]; 2] = [&[3000., 6000.], &[2000., 4000., 6000.]];
        assert_eq!(joined(&rows), [2000., 3000., 4000., 6000.]);
        let rows: [&[f64]; 2] = [&[2999., 6000.], &[2000., 4000., 6000.]];
        assert_eq!(joined(&rows), [2000., 4000., 6000.]);
    }

    #[test]
    fn many_edges_near_each_other_do_not_become_one() {
        // Each lies near the next, but the first and the last are far apart.
        let rows: Vec<Vec<f64>> = (0..9)
            .map(|i| vec![1000. + 90. * f64::from(i), 3000.])
            .collect();
        let mut rows: Vec<&[f64]> = rows.iter().map(Vec::as_slice).collect();
        assert_eq!(joined(&rows), [1000., 1540., 3000.]);
        // More rows have the one in the middle, and the others lie near it on both sides.
        rows.push(&[1360., 3000.]);
        rows.push(&[3000.]);
        rows.push(&[1360., 3000.]);
        assert_eq!(joined(&rows), [1000., 3000.]);
    }

    #[test]
    fn edges_out_of_order_do_no_harm() {
        let rows: [&[f64]; 3] = [&[3000., 1000., 2000.], &[-50., 0., 0.], &[3010.]];
        assert_eq!(joined(&rows).first(), Some(&-50.));
    }
}
