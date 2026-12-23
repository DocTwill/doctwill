//! Texts of a binary deck in which the letters change their look very often.
//!
//! For each line of a text, and for each piece of a line, the shared reader goes over all runs and links of
//! the text. No text of 316 public decks has more than 300 of them. One with 200,000 took it minutes. Of
//! such a deck it gets a copy in which these texts have no runs and no links. Their words stay, and so do
//! their lists and titles, because these come from the deck as it is, by going over each run once.
use crate::{
    ppt_hidden::{OUTLINE_REFERENCE, TEXT_BYTES, TEXT_CHARS},
    ppt_outline::replaced,
    ppt_pictures::record,
};
use doctwill_core::{Error, Result};
use std::{collections::HashMap, ops::Range};

const TEXT_STYLE: u16 = 0x0FA1;
const TEXT_LINK: u16 = 0x0FDF;
const OUTLINE: u16 = 0x0FF0;
/// The size of the shortest run.
const RUN: usize = 8;
/// A text with so few runs and links takes about as long as one without.
const FEW: u64 = 64;
/// Over how many runs and links the shared reader may go for one deck, which takes it less than a second.
/// The public decks need a thousandth of that.
const STEPS: usize = 1 << 30;

/// A text with more than a few runs and links.
struct Text {
    /// Unknown for one that stands in the outline.
    lines: Option<u64>,
    outline: bool,
    runs: u64,
    parts: Vec<Range<usize>>,
}

/// The texts for which the shared reader would need more than `room` steps, with the records of their
/// runs and links.
fn heavy(stream: &[u8], mut room: u64) -> Vec<Text> {
    let (mut texts, mut longest, mut named) = (Vec::<Text>::new(), 1, 1);
    let mut top = 0;
    while let Some((.., next)) = record(stream, top) {
        let mut names = HashMap::<_, u64>::new();
        let mut open = vec![(top..next, false)];
        while let Some((own, outline)) = open.pop() {
            let (mut at, mut told) = (own.start, false);
            while let Some((version, _, kind, body, next)) = record(&stream[..own.end], at) {
                match kind {
                    TEXT_CHARS | TEXT_BYTES | OUTLINE_REFERENCE => {
                        texts.pop_if(|text| text.runs <= FEW);
                        let mut lines = None;
                        if kind == OUTLINE_REFERENCE {
                            *names.entry(body.first_chunk::<4>()).or_default() += 1;
                        } else {
                            let ends = body.iter().filter(|&&sign| matches!(sign, 10 | 11 | 13));
                            lines = Some(1 + ends.count() as u64);
                            longest = longest.max(lines.filter(|_| outline).unwrap_or(1));
                        }
                        texts.push(Text {
                            lines,
                            outline,
                            runs: 0,
                            parts: Vec::new(),
                        });
                        told = true;
                    }
                    TEXT_STYLE | TEXT_LINK => {
                        if let Some(text) = texts.last_mut().filter(|_| told) {
                            text.runs += match kind {
                                TEXT_STYLE => (body.len() / RUN) as u64,
                                _ => 1,
                            };
                            text.parts.push(at..next);
                        }
                    }
                    _ if version == 0xF => open.push((at + 8..next, outline || kind == OUTLINE)),
                    _ => {}
                }
                at = next;
            }
            texts.pop_if(|text| text.runs <= FEW);
        }
        // Each shape that names a text of the outline has a copy of it.
        named = names.into_values().fold(named, u64::max);
        top = next;
    }
    texts.retain(|text| {
        let lines = text.lines.unwrap_or(longest);
        let copies = if text.outline { named } else { 1 };
        let steps = (lines + text.runs).saturating_mul(text.runs);
        let steps = steps.saturating_mul(copies);
        let fits = steps <= room;
        if fits {
            room -= steps;
        }
        !fits
    });
    texts
}

/// A copy of the deck for the shared reader and how many texts have no runs and no links in it, or `None`
/// if it can read the deck as it is. `stream` is the main stream of the deck.
pub(crate) fn lighter(bytes: &[u8], stream: &[u8]) -> Result<Option<(Vec<u8>, usize)>> {
    let texts = heavy(stream, STEPS as u64);
    if texts.is_empty() {
        return Ok(None);
    }
    let mut stream = stream.to_vec();
    for part in texts.iter().flat_map(|text| &text.parts) {
        // A record that no reader knows
        stream[part.start..part.start + 4].fill(0);
    }
    let copy =
        replaced(bytes, &stream).ok_or(Error::Limit("runs in the texts of a deck", STEPS))?;
    Ok(Some((copy, texts.len())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(kind: u16, body: &[u8], version: u16) -> Vec<u8> {
        let head = [version.to_le_bytes(), kind.to_le_bytes()].concat();
        [&head, &(body.len() as u32).to_le_bytes()[..], body].concat()
    }

    /// A text of so many lines and runs, in a slide or in the outline.
    fn text(lines: usize, runs: usize, holder: u16) -> Vec<u8> {
        let words = atom(TEXT_BYTES, "a\r".repeat(lines - 1).as_bytes(), 0);
        let style = atom(TEXT_STYLE, &vec![1; RUN * runs], 0);
        atom(holder, &[words, style].concat(), 0xF)
    }

    fn found(stream: &[u8], room: u64) -> Vec<(Option<u64>, u64)> {
        let texts = heavy(stream, room).into_iter();
        texts.map(|text| (text.lines, text.runs)).collect()
    }

    #[test]
    fn a_text_with_very_many_runs_is_told_and_others_have_what_is_left() {
        let slide = |lines, runs| atom(0x03EE, &text(lines, runs, 0xF00D), 0xF);
        let deck = [slide(100, 100), slide(1000, 3000), slide(1_000_000, 1)].concat();
        assert_eq!(found(&deck, 1 << 30), []);
        assert_eq!(found(&deck, 1 << 20), [(Some(1000), 3000)]);
        assert_eq!(found(&deck, 1000), [(Some(100), 100), (Some(1000), 3000)]);
        let parts = heavy(&deck, 1 << 20).remove(0).parts;
        assert_eq!(parts.len(), 1);
        assert_eq!(record(&deck, parts[0].start).unwrap().2, TEXT_STYLE);
        // What is cut ends with the file.
        for end in 0..deck.len().min(3000) {
            heavy(&deck[..end], 0);
        }
    }

    #[test]
    fn a_text_of_the_outline_counts_for_each_shape_that_names_it() {
        let outline = atom(0x03E8, &text(100, 100, OUTLINE), 0xF);
        let name = atom(OUTLINE_REFERENCE, &[0; 4], 0);
        let slide = |times| atom(0x03EE, &atom(0xF00D, &name.repeat(times), 0xF), 0xF);
        let one = [outline.clone(), slide(1), slide(1)].concat();
        assert_eq!(found(&one, 20_000), []);
        let twice = [outline.clone(), slide(2)].concat();
        assert_eq!(found(&twice, 20_000), [(Some(100), 100)]);
        // Runs beside a name go over the lines of the text in the outline.
        let own = [name, atom(TEXT_STYLE, &[1; 100 * RUN], 0)].concat();
        let own = atom(0x03EE, &atom(0xF00D, &own, 0xF), 0xF);
        assert_eq!(found(&[outline, own].concat(), 20_000), [(None, 100)]);
    }
}
