//! Raised and lowered text. The shared reader finds it only where the run itself says so, not in its
//! character style, and takes every text that is moved up or down for it. Word also moves a line to
//! its place in a form, or a few letters by half a point, and no reader sees a script there.
//! Both are settled in the properties of the runs, in the private copy of the stream.
use super::records::{Props, Text, each, long, part, properties, styles, word};
use memchr::memmem;
use std::{collections::HashSet, ops::Range};

/// sprmCIss, sprmCHpsPos, sprmCIstd and sprmCHps ([MS-DOC] §2.6.1).
pub(super) const SCRIPT: u16 = 0x2a48;
pub(super) const SHIFT: u16 = 0x4845;
const STYLE: u16 = 0x4a30;
const SIZE: u16 = 0x4a43;
/// Half points of text whose run states no size.
const USUAL: i32 = 24;
/// A script stands at least this part of its size off the line. Word raises its own by a third.
const PART: i32 = 6;
/// A raised mark or exponent has at most so many signs. A longer text was moved to its place.
const SIGNS: usize = 8;

/// A run that is only moved, with the place of the shift in the stream.
struct Moved {
    text: Range<usize>,
    up: bool,
    at: usize,
}

/// Settles which runs are raised or lowered. Tells whether the stream changed.
pub(super) fn settle(doc: &mut [u8], table: &[u8]) -> Option<bool> {
    let index = part(doc, table, 0xfa)?;
    let count = index.len().checked_sub(4)? / 8;
    let (styled, shifted) = (
        memmem::Finder::new(&STYLE.to_le_bytes()).into_owned(),
        memmem::Finder::new(&SHIFT.to_le_bytes()).into_owned(),
    );
    let mut known: Option<Vec<Props>> = None;
    let mut edits: Vec<(usize, [u8; 4])> = Vec::new();
    let mut moved: Vec<Moved> = Vec::new();
    // A shift that shows nothing stays away.
    let mut flat = Vec::new();
    for i in 0..count.min(doc.len() / 512) {
        let first = (long(index, (count + 1 + i) * 4)? & 0x3f_ffff) as usize * 512;
        let Some(page) = doc.get(first..first + 512) else {
            continue;
        };
        if styled.find(page).is_none() && shifted.find(page).is_none() {
            continue;
        }
        let runs = usize::from(page[511]);
        for run in 0..runs {
            let Some(at) = page
                .get((runs + 1) * 4 + run)
                .map(|&at| usize::from(at) * 2)
            else {
                break;
            };
            let Some(record) = page.get(at + 1..at + 1 + usize::from(page[at])) else {
                continue;
            };
            if at == 0 {
                continue;
            }
            let (mut script, mut shift, mut style, mut size) = (false, None, None, USUAL);
            let whole = each(record, |code, value| {
                let number = word(record, value.start).unwrap_or_default();
                match code {
                    SCRIPT => script = true,
                    SHIFT => shift = Some((i32::from(number as i16), value.start)),
                    STYLE => style = Some((number, value.start)),
                    SIZE => size = number.into(),
                    _ => {}
                }
            });
            if script || whole.is_none() {
                continue;
            }
            let place = first + at + 1;
            match (shift, style) {
                (Some((points, value)), _) if points != 0 => {
                    let text = long(page, run * 4)? as usize..long(page, run * 4 + 4)? as usize;
                    let at = place + value;
                    match points.abs() * PART >= size {
                        true => moved.push(Moved {
                            text,
                            up: points > 0,
                            at,
                        }),
                        false => flat.push(at),
                    }
                }
                (None, Some((id, value))) => {
                    let known = known.get_or_insert_with(|| {
                        let sheet = part(doc, table, 0xa2).unwrap_or_default();
                        styles(sheet, true, properties).unwrap_or_default()
                    });
                    let raised = known.get(usize::from(id)).and_then(|style| style.script());
                    if let Some(up) = raised {
                        let [low, high] = if up { 6i16 } else { -6 }.to_le_bytes();
                        let [code, group] = SHIFT.to_le_bytes();
                        edits.push((place + value - 2, [code, group, low, high]));
                    }
                }
                _ => {}
            }
        }
    }
    if !moved.is_empty() {
        let scripts = scripts(doc, table, &moved);
        // Runs with the same properties can share them.
        let shown: HashSet<usize> = (moved.iter().zip(&scripts))
            .filter_map(|(run, script)| script.then_some(run.at))
            .collect();
        flat.extend(
            moved
                .iter()
                .map(|run| run.at)
                .filter(|at| !shown.contains(at)),
        );
    }
    for &(at, bytes) in &edits {
        doc.get_mut(at..at + 4)?.copy_from_slice(&bytes);
    }
    for &at in &flat {
        doc.get_mut(at..at + 2)?.fill(0);
    }
    Some(!edits.is_empty() || !flat.is_empty())
}

/// Which of the moved runs read as raised or lowered: a few signs beside others that stay on their
/// line. Word splits a mark such as `[1]` into several runs.
fn scripts(doc: &[u8], table: &[u8], moved: &[Moved]) -> Vec<bool> {
    let Some(text) = Text::read(doc, table) else {
        return vec![true; moved.len()];
    };
    let pieces = text.pieces.iter();
    let mut pieces: Vec<_> = pieces
        .map(|piece| (piece.at..piece.at + piece.len * piece.width, piece.width))
        .collect();
    pieces.sort_unstable_by_key(|(place, _)| place.start);
    let mut found = Vec::with_capacity(moved.len());
    while let Some(first) = moved.get(found.len()) {
        let mut place = first.text.clone();
        let rest = moved[found.len() + 1..].iter();
        let joined = rest.take_while(|next| {
            let joins = next.up == first.up && next.text.start == place.end;
            if joins {
                place.end = next.text.end;
            }
            joins
        });
        let count = 1 + joined.count();
        let piece = pieces.partition_point(|(piece, _)| piece.end <= place.start);
        let piece = pieces.get(piece);
        let piece = piece.filter(|(piece, _)| piece.start <= place.start && place.end <= piece.end);
        found.resize(
            found.len() + count,
            // A text in several pieces is left as it is.
            piece.is_none_or(|(piece, width)| attached(doc, piece, place, *width)),
        );
    }
    found
}

/// Whether the text at `place` is short, without a gap, and touches other text of its line.
fn attached(doc: &[u8], piece: &Range<usize>, place: Range<usize>, width: usize) -> bool {
    // Control characters end a line, a cell or a field.
    let printed = |at: usize| {
        let unit = match width {
            1 => doc.get(at).map(|&byte| u16::from(byte)),
            _ => word(doc, at),
        };
        unit.is_some_and(|unit| unit > 32 && unit != 0xa0)
    };
    let mut signs = place.clone().step_by(width).map(printed);
    let count = place.len() / width;
    let first = signs.by_ref().take_while(|printed| !printed).count();
    let shown = 1 + signs.by_ref().take_while(|printed| *printed).count();
    first < count
        && shown <= SIGNS
        && signs.all(|printed| !printed)
        && (place.start >= piece.start + width && printed(place.start - width)
            || place.end < piece.end && printed(place.end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_moved_runs_cost_what_they_hold() {
        const RUNS: usize = 40;
        let time = |pages: usize| {
            let (first, mut index) = (2, Vec::new());
            let mut doc = vec![0; 512 * first];
            for i in 0..=pages {
                index.extend(((i * RUNS) as u32).to_le_bytes());
            }
            for i in 0..pages {
                index.extend(((first + i) as u32).to_le_bytes());
                // Each run is moved up by six points, in properties of its own.
                let mut page = [0; 512];
                for run in 0..RUNS {
                    let at = 510 - 6 * (run + 1);
                    page[run * 4..run * 4 + 4]
                        .copy_from_slice(&((i * RUNS + run) as u32).to_le_bytes());
                    page[(RUNS + 1) * 4 + run] = (at / 2) as u8;
                    page[at] = 4;
                    page[at + 1..at + 3].copy_from_slice(&SHIFT.to_le_bytes());
                    page[at + 3] = 12;
                }
                page[RUNS * 4..RUNS * 4 + 4]
                    .copy_from_slice(&(((i + 1) * RUNS) as u32).to_le_bytes());
                page[511] = RUNS as u8;
                doc.extend(page);
            }
            doc[0xfe..0x102].copy_from_slice(&(index.len() as u32).to_le_bytes());
            // Other programs can stop one try for a while.
            let tries = (0..3).map(|_| {
                let mut doc = doc.clone();
                let start = std::time::Instant::now();
                assert_eq!(settle(&mut doc, &index), Some(false));
                start.elapsed()
            });
            tries.min().unwrap()
        };
        let (small, large) = (time(1_500), time(6_000));
        let bound = small * 8 + std::time::Duration::from_millis(500);
        assert!(large < bound, "{small:?} for 60,000, {large:?} for 240,000");
    }
}
