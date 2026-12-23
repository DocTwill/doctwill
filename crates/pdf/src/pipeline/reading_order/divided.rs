//! Modified by DocTwill: how the last regions of a document were divided. The words of a page, in
//! which tables are looked for, and its Markdown divide the same runs.
use crate::extractors::forms::is_field;
use crate::layout::TextSpan;
use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

/// The groups of a region in reading order, each with the places of its runs.
pub(crate) type Groups = Vec<Vec<usize>>;

/// The last regions: the page, the print of the runs and the groups.
#[derive(Debug, Default)]
pub(crate) struct Divided(Mutex<VecDeque<(u32, u64, Groups)>>);

impl Divided {
    /// As many regions as several threads can have at a time.
    const MOST: usize = 64;
    /// Fewer runs are divided as fast as they are compared.
    const FEW: usize = 16;

    /// The groups of a region, which are made if nobody has asked for them. They are given away the
    /// second time, as nobody asks for a third.
    pub(crate) fn groups(
        &self,
        page: u32,
        runs: &[TextSpan],
        make: impl FnOnce() -> Groups,
    ) -> Groups {
        if runs.len() < Self::FEW {
            return make();
        }
        let print = print_of(runs);
        let last = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut kept = last();
        if let Some(at) = kept.iter().position(|k| (k.0, k.1) == (page, print)) {
            return kept.remove(at).map(|k| k.2).unwrap_or_default();
        }
        drop(kept);
        let groups = make();
        let mut kept = last();
        if kept.len() == Self::MOST {
            kept.pop_front();
        }
        kept.push_back((page, print, groups.clone()));
        groups
    }
}

/// A number made of all that the division reads of the runs: their texts, places and sizes, the places
/// of their letters, their order in the file, their direction, and whether they are fields.
fn print_of(runs: &[TextSpan]) -> u64 {
    let mut print = runs.len() as u64;
    let mut add = |part: u64| {
        let product = u128::from(print ^ part ^ 0x2d35_8dcc_aa6c_78a5) * 0x9e37_79b9_7f4a_7c15;
        print = product as u64 ^ (product >> 64) as u64;
    };
    let pair = |a: f32, b: f32| u64::from(a.to_bits()) << 32 | u64::from(b.to_bits());
    for run in runs {
        add((run.text.len() as u64) << 32 | run.char_x_offsets.len() as u64);
        for part in run.text.as_bytes().chunks(8) {
            let mut bytes = [0; 8];
            bytes[..part.len()].copy_from_slice(part);
            add(u64::from_le_bytes(bytes));
        }
        add(pair(run.bbox.x, run.bbox.y));
        add(pair(run.bbox.width, run.bbox.height));
        add(pair(run.font_size, run.rotation_degrees));
        add((run.sequence as u64) << 9 | u64::from(run.wmode) << 1 | u64::from(is_field(run)));
        for places in [&run.char_x_offsets, &run.char_widths] {
            add(places.len() as u64);
            let (pairs, last) = places.as_chunks::<2>();
            pairs.iter().for_each(|[a, b]| add(pair(*a, *b)));
            last.iter().for_each(|a| add(pair(*a, 0.)));
        }
    }
    print
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extractors::forms::FIELD_FONT;
    use crate::geometry::Rect;
    use std::cell::Cell;

    /// A page of two columns with a title, which differs a little with each number.
    fn page(number: usize) -> Vec<TextSpan> {
        let run = |i: usize| TextSpan {
            text: format!("words {} of a line", i * number % 7),
            bbox: Rect::new([72., 320.][i % 2], 700. - 12. * (i / 2) as f32, 200., 10.),
            font_size: 10.,
            sequence: i,
            char_x_offsets: vec![72. + i as f32, 80.],
            char_widths: vec![8., 8.5, 9.],
            ..TextSpan::default()
        };
        (0..40 + number % 3).map(run).collect()
    }

    #[test]
    fn a_region_is_divided_once_for_two_that_ask() {
        let (last, made) = (Divided::default(), Cell::new(0));
        let ask = |number: u32, runs: &[TextSpan]| {
            let make = || {
                made.set(made.get() + 1);
                vec![(0..runs.len()).rev().collect(), vec![made.get()]]
            };
            last.groups(number, runs, make)
        };
        let first = ask(1, &page(1));
        // Another page and other runs of the same page are regions of their own.
        assert_ne!(ask(2, &page(1)), first);
        assert_ne!(ask(1, &page(2)), first);
        assert_eq!(made.get(), 3);
        assert_eq!((ask(1, &page(1)), made.get()), (first.clone(), 3));
        // It is given away with that.
        assert_ne!(ask(1, &page(1)), first);
        assert_eq!(made.get(), 4);
        // Few runs are not kept, and of many regions only the last ones.
        ask(3, &page(1)[..5]);
        ask(3, &page(1)[..5]);
        assert_eq!(made.get(), 6);
        (10..200).for_each(|number| drop(ask(number, &page(1))));
        assert_eq!(last.0.lock().unwrap().len(), Divided::MOST);
    }

    #[test]
    fn each_thing_that_the_division_reads_changes_the_print() {
        let runs = page(1);
        let changes: [fn(&mut TextSpan); 15] = [
            |s| s.text.push(' '),
            |s| s.text = s.text.replace("words", "wordt"),
            |s| s.bbox.x += 0.1,
            |s| s.bbox.y -= 0.1,
            |s| s.bbox.width += 0.1,
            |s| s.bbox.height += 0.1,
            |s| s.font_size += 0.1,
            |s| s.rotation_degrees = 90.,
            |s| s.sequence += 1,
            |s| s.wmode = 1,
            |s| s.font_name = FIELD_FONT.to_owned(),
            |s| s.char_x_offsets[1] += 0.1,
            |s| s.char_widths[2] += 0.1,
            |s| s.char_widths.push(0.),
            |s| s.char_widths.swap(0, 1),
        ];
        let mut prints = vec![print_of(&runs), print_of(&runs[1..])];
        for change in changes {
            let mut runs = runs.clone();
            change(&mut runs[17]);
            prints.push(print_of(&runs));
        }
        let mut other = runs.clone();
        other.swap(3, 4);
        prints.push(print_of(&other));
        assert_eq!(print_of(&runs.clone()), prints[0]);
        let count = prints.len();
        prints.sort_unstable();
        prints.dedup();
        assert_eq!(prints.len(), count);
    }
}
