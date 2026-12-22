//! Which paragraphs of an RTF file are headings, where its styles do not say it or say it of text. The
//! paragraphs of the body are kept as `looks` has to see them until all of them were read.
use super::{
    Block, counted, heading_of,
    text::{Run, prose, titled},
};
use crate::looks::{self, Kind, Line};
use doctwill_core::{marks, scripts::Script};
use std::ops::Range;

/// How characters are shown, beside what their `Look` says.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Shown {
    /// In half points.
    pub(super) size: u32,
    pub(super) underlined: bool,
    pub(super) capitals: bool,
    pub(super) color: Option<[u8; 3]>,
}

impl Default for Shown {
    fn default() -> Self {
        Self {
            // RTF 1.9.1, Font (Character) Formatting Properties: \fs
            size: 24,
            underlined: false,
            capitals: false,
            color: None,
        }
    }
}

/// The pieces of a paragraph: how long each is, and how it is shown. A mark that the reader adds, such
/// as that of a note, is no part of the text.
#[derive(Default)]
pub(super) struct Pieces(Vec<Piece>);

type Piece = (usize, Option<Shown>);

impl Pieces {
    pub(super) fn add(&mut self, length: usize, shown: Option<Shown>) {
        match self.0.last_mut() {
            Some((above, known)) if *known == shown => *above += length,
            _ => self.0.push((length, shown)),
        }
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

/// Call `add` for each part of a paragraph that looks the same. The pieces are cut where the runs are,
/// and in between.
fn parts<'a>(pieces: &[Piece], runs: &'a [Run], mut add: impl FnMut(&'a str, looks::Run)) {
    let mut pieces = pieces.iter();
    let (mut left, mut shown) = (0, None);
    for run in runs {
        let mut rest = run.text.as_str();
        while !rest.is_empty() {
            if left == 0 {
                let Some(piece) = pieces.next() else { return };
                (left, shown) = *piece;
                continue;
            }
            let (text, behind) = rest.split_at_checked(left).unwrap_or((rest, ""));
            (left, rest) = (left.saturating_sub(text.len()), behind);
            if let Some(shown) = shown {
                let look = looks::Run {
                    bold: run.look.bold,
                    italic: run.look.italic,
                    underlined: shown.underlined,
                    link: run.look.link.is_some(),
                    capitals: shown.capitals,
                    raised: run.look.script == Some(Script::Raised),
                    size: shown.size,
                    color: shown.color,
                };
                add(text, look);
            }
        }
    }
}

/// A paragraph with more bytes than this is no heading, unless the file says so.
const LONG: usize = 1_200;

/// What a paragraph is beside its text.
pub(super) struct Place {
    /// The number of its block
    pub(super) block: usize,
    /// It has the style that Word keeps for the title of the document.
    pub(super) title: bool,
    /// Its style is one for the title of a table, or for an entry of the contents.
    pub(super) other: bool,
    pub(super) centred: bool,
    /// Which list it is in
    pub(super) list: usize,
}

/// The paragraphs of the body, with their runs and pieces in a row. There can be a million of them.
#[derive(Default)]
pub(super) struct Lines {
    kept: Vec<Kept>,
    runs: Vec<Run>,
    pieces: Vec<Piece>,
    /// The long paragraphs, of which not all of the text is kept
    longs: Vec<Line<'static>>,
}

struct Kept {
    place: Place,
    label: String,
    long: bool,
    runs: Range<usize>,
    pieces: Range<usize>,
}

impl Lines {
    /// Keep a paragraph. A `stated` heading keeps what it says, however long it is.
    pub(super) fn keep(
        &mut self,
        place: Place,
        stated: bool,
        label: &str,
        runs: Vec<Run>,
        pieces: &Pieces,
    ) {
        let first = (self.runs.len(), self.pieces.len());
        let length: usize = runs.iter().map(|run| run.text.len()).sum();
        let long = length > LONG && !stated;
        if long {
            let mut line = Line::default();
            parts(&pieces.0, &runs, |text, look| line.add(text, look));
            self.longs.push(line);
        } else {
            self.runs.extend(runs);
            self.pieces.extend_from_slice(&pieces.0);
        }
        self.kept.push(Kept {
            place,
            label: label.to_owned(),
            long,
            runs: first.0..self.runs.len(),
            pieces: first.1..self.pieces.len(),
        });
    }

    /// Make text of the headings that are none, and headings of the paragraphs that are some.
    pub(super) fn settle(self, blocks: &mut Vec<Block>, links: &[String]) {
        let (mut kept, mut longs) = (self.kept.iter().peekable(), self.longs.into_iter());
        let (mut lines, mut places) = (Vec::new(), Vec::new());
        for (at, block) in blocks.iter().enumerate() {
            let mut own = None;
            let line = match block {
                Block::Table(_) => Line::new(Kind::Table),
                Block::Picture { .. } => Line::new(Kind::Picture),
                Block::Text { level, entry, .. } => {
                    own = kept.next_if(|kept| kept.place.block == at);
                    // The text of a box beside the body is none of its lines.
                    let Some(Kept { place, label, .. }) = own else {
                        continue;
                    };
                    let mut line = Line::new(match (level, entry) {
                        (Some(level), _) => Kind::Heading(*level),
                        (None, Some(depth)) => Kind::Entry(place.list, *depth),
                        (None, None) => Kind::Paragraph,
                    });
                    if let Some(kept) = own.filter(|kept| !kept.long) {
                        let pieces = &self.pieces[kept.pieces.clone()];
                        parts(pieces, &self.runs[kept.runs.clone()], |text, look| {
                            line.push(text, look);
                        });
                    } else if let Some(long) = longs.next() {
                        let kind = line.kind;
                        line = long;
                        line.kind = kind;
                    }
                    line.centred = place.centred;
                    line.other = place.other;
                    if !label.is_empty() {
                        let sign = if label == "o" { "•" } else { label };
                        line.number = Some(sign.into());
                    }
                    line
                }
            };
            if line.shows() {
                lines.push(line);
                places.push((at, own));
            }
        }
        let mut texts = looks::texts(&lines);
        let title = |own: &Option<&Kept>| own.is_some_and(|kept| kept.place.title);
        let mut first = 0;
        for row in places.chunk_by(|(_, one), (_, two)| title(one) && title(two)) {
            let end = first + row.len();
            if row.len() > looks::TITLES {
                texts.extend(first..end);
            }
            first = end;
        }
        for line in texts {
            let (at, Some(kept)) = places[line] else {
                continue;
            };
            let text = prose(&self.runs[kept.runs.clone()], links, usize::MAX).unwrap_or_default();
            let entry = (!kept.label.is_empty()).then_some(0);
            lines[line].kind = entry.map_or(Kind::Paragraph, |depth| Kind::Entry(0, depth));
            let label = counted(&kept.label).or_else(|| entry.map(|_| marks::own("- ")));
            blocks[at] = Block::Text {
                text: label.unwrap_or_default() + &text,
                level: None,
                entry,
            };
        }
        let mut above = None;
        for found in looks::headings(lines) {
            let (at, Some(kept)) = places[found.line] else {
                continue;
            };
            let words =
                titled(&self.runs[kept.runs.clone()], links, usize::MAX).unwrap_or_default();
            if let Some(first) = above.filter(|_| found.goes_on)
                && let Some(Block::Text { text, .. }) = blocks.get_mut::<usize>(first)
            {
                text.push(' ');
                text.push_str(&words.replace('\n', " "));
                if let Block::Text { text, .. } = &mut blocks[at] {
                    text.clear();
                }
                continue;
            }
            let label = counted(&kept.label).unwrap_or_default();
            blocks[at] = Block::Text {
                text: heading_of(found.level, &(label + &words)),
                level: Some(found.level),
                entry: None,
            };
            above = Some(at);
        }
        blocks.retain(|block| !matches!(block, Block::Text { text, .. } if text.is_empty()));
    }
}
