//! Raised and lowered text in the notes, comments, headers, footers and text boxes of Word 97
//! files. The shared reader gives these stories as lines without any look. So the lines that hold
//! such text are kept from the stream, and found again in the finished document by what they say:
//! there a header stands in each of its sections, and a box where it is anchored.
use super::{
    contents, margins,
    records::{Part, Piece, Text, each, ends, long, pages, part, record, word},
    scripts::{SCRIPT, SHIFT},
};
use doctwill_core::scripts::{self, Script};
use memchr::memmem::Finder;
use office_oxide::{
    DocumentIR,
    ir::{Element, InlineContent, List, TextSpan, VerticalAlign},
};
use std::{collections::HashMap, ops::Range};

/// So many lines with the same key are told apart. The key of a line in Greek is only its length.
const ALIKE: usize = 16;

type Marks = Vec<(Range<usize>, Script)>;

/// The characters of a line without its blanks, and where the raised and lowered ones are among them.
#[derive(Default)]
struct Line {
    signs: Vec<char>,
    marks: Marks,
}

/// The lines of all stories but the body, by [`key`]. Empty when none holds raised or lowered text.
#[derive(Default)]
pub(super) struct Raised(HashMap<String, Vec<Line>>);

impl Raised {
    /// `doc` is the stream that the shared reader gets: hidden text has left it, and other
    /// characters stand in for the signs of symbol fonts and for the references to notes.
    pub fn read(doc: &[u8], table: &[u8]) -> Option<Self> {
        let body = long(doc, 0x4c)? as usize;
        let parts = ends(doc, table)?;
        // Most files have no other story than the body, or no such text in the others.
        if parts.len() < 2 {
            return None;
        }
        let text = Text::read(doc, table)?;
        let rest = |piece: &Piece| {
            let first = body.saturating_sub(piece.cp).min(piece.len);
            piece.at + first * piece.width..piece.at + piece.len * piece.width
        };
        let places = text
            .pieces
            .iter()
            .map(rest)
            .filter(|place| !place.is_empty());
        let place = places.reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))?;
        let runs = runs(doc, part(doc, table, 0xfa)?, place)?;
        if runs.is_empty() {
            return None;
        }
        let mut lines = Self::default();
        let mut line = Vec::new();
        let mut parts = parts.into_iter().peekable();
        // Whether each open field shows its result, and how many show nothing yet.
        let (mut fields, mut instructions) = (Vec::new(), 0);
        for piece in &text.pieces {
            let place = rest(piece);
            let mut run = runs.partition_point(|(run, _)| run.end <= place.start);
            for at in place.step_by(piece.width) {
                let cp = piece.cp + (at - piece.at) / piece.width;
                while parts.next_if(|&(_, end)| end <= cp).is_some() {}
                let unit = match piece.width {
                    1 => doc.get(at).map(|&byte| letter(byte)),
                    _ => word(doc, at),
                };
                while runs.get(run).is_some_and(|(run, _)| run.end <= at) {
                    run += 1;
                }
                let script = runs.get(run).filter(|(run, _)| run.start <= at);
                let kind = parts.peek().map(|(kind, _)| *kind);
                // As the shared reader takes them. It cuts foot and endnotes at their references.
                match unit? {
                    2 if matches!(kind, Some(Part::Footnote | Part::Endnote)) => {
                        lines.add(&mut line);
                    }
                    11 | 12 => lines.add(&mut line),
                    13 => {
                        lines.add(&mut line);
                        fields.clear();
                        instructions = 0;
                    }
                    19 => {
                        fields.push(false);
                        instructions += 1;
                    }
                    20 => {
                        if let Some(shows @ false) = fields.last_mut() {
                            *shows = true;
                            instructions -= 1;
                        }
                    }
                    21 => instructions -= usize::from(fields.pop() == Some(false)),
                    1 | 2 | 5 | 8 | 31 => {}
                    unit if instructions == 0 => {
                        let unit = match unit {
                            7 => 9,
                            30 => 0x2011,
                            unit => unit,
                        };
                        line.push((unit, script.map(|(_, script)| *script)));
                    }
                    _ => {}
                }
            }
        }
        lines.add(&mut line);
        let any = lines
            .0
            .values()
            .flatten()
            .any(|line| !line.marks.is_empty());
        any.then_some(lines)
    }

    /// Keep a line, given by its UTF-16 units and by what raises or lowers each.
    fn add(&mut self, units: &mut Vec<(u16, Option<Script>)>) {
        let (mut line, mut last, mut at) = (Line::default(), None, 0);
        for sign in char::decode_utf16(units.iter().map(|(unit, _)| *unit)) {
            let sign = sign.unwrap_or(char::REPLACEMENT_CHARACTER);
            let script = units[at].1;
            at += sign.len_utf16();
            if sign.is_whitespace() {
                // One that is not raised itself parts two marks.
                last = last.filter(|_| last == script);
                continue;
            }
            let end = line.signs.len() + 1;
            match (script, line.marks.last_mut()) {
                (Some(_), Some((place, _))) if last == script => place.end = end,
                (Some(script), _) => line.marks.push((end - 1..end, script)),
                (None, _) => {}
            }
            line.signs.push(sign);
            last = script;
        }
        units.clear();
        if line.signs.is_empty() {
            return;
        }
        let alike = self.0.entry(key(&line.signs)).or_default();
        let Some(known) = alike.iter_mut().find(|known| known.signs == line.signs) else {
            if alike.len() < ALIKE {
                alike.push(line);
            }
            return;
        };
        // Nothing tells later which of the two lines this is.
        if known.marks != line.marks {
            known.marks.clear();
        }
    }

    /// Put marks around the raised and lowered text of the finished document, while the characters
    /// that stand in for others are still there.
    pub fn mark(&self, ir: &mut DocumentIR) {
        self.each(ir, &mut |content| {
            let [InlineContent::Text(span)] = &mut content[..] else {
                return;
            };
            let signs = span.text.chars().filter(|c| !c.is_whitespace());
            let signs: Vec<_> = signs.collect();
            let same = |line: &&Line| {
                // The shared reader draws the characters of symbol fonts.
                let mut pairs = line.signs.iter().zip(&signs);
                pairs.all(|(own, sign)| own == sign || matches!(own, '\u{f000}'..='\u{f0ff}'))
            };
            let line = self
                .0
                .get(&key(&signs))
                .and_then(|alike| alike.iter().find(same));
            if let Some(line) = line.filter(|line| !line.marks.is_empty()) {
                span.text = marked(&span.text, &line.marks);
            }
        });
    }

    /// Turn the marks into looks, once the notes have their places.
    pub fn show(&self, ir: &mut DocumentIR) {
        self.each(ir, &mut |content| {
            let holds = |item: &InlineContent| matches!(item, InlineContent::Text(span) if scripts::marked(&span.text));
            if !content.iter().any(holds) {
                return;
            }
            for item in std::mem::take(content) {
                let InlineContent::Text(mut span) = item else {
                    content.push(item);
                    continue;
                };
                let text = std::mem::take(&mut span.text);
                content.extend(scripts::parts(&text).map(|(script, text)| {
                    InlineContent::Text(TextSpan {
                        text: text.into(),
                        vertical_align: script.map(|script| match script {
                            Script::Raised => VerticalAlign::Superscript,
                            Script::Lowered => VerticalAlign::Subscript,
                        }),
                        ..span.clone()
                    })
                }));
            }
        });
    }

    /// Call `f` with each paragraph of the stories.
    fn each(&self, ir: &mut DocumentIR, f: &mut impl FnMut(&mut Vec<InlineContent>)) {
        if self.0.is_empty() {
            return;
        }
        for section in &mut ir.sections {
            aside(&mut section.elements, f);
            for margin in margins(section) {
                contents(&mut margin.content, f);
            }
        }
    }
}

/// Call `f` with each paragraph of the notes and boxes that stand among `elements`.
fn aside(elements: &mut [Element], f: &mut impl FnMut(&mut Vec<InlineContent>)) {
    for element in elements {
        match element {
            Element::TextBox(frame) => contents(&mut frame.content, f),
            Element::Footnote(note) | Element::Endnote(note) => contents(&mut note.content, f),
            Element::Table(table) => {
                for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                    aside(&mut cell.content, f);
                }
            }
            Element::List(list) => aside_items(list, f),
            _ => {}
        }
    }
}

fn aside_items(list: &mut List, f: &mut impl FnMut(&mut Vec<InlineContent>)) {
    for item in &mut list.items {
        aside(&mut item.content, f);
        if let Some(nested) = &mut item.nested {
            aside_items(nested, f);
        }
    }
}

/// The stretches of the stream in `place` whose own properties raise or lower them. Those of styles
/// are among them since `scripts::settle`.
fn runs(doc: &[u8], index: &[u8], place: Range<usize>) -> Option<Marks> {
    let finders = [SCRIPT, SHIFT].map(|code| Finder::new(&code.to_le_bytes()).into_owned());
    let mut runs = Vec::new();
    for (i, page) in pages(doc, index).enumerate().take(doc.len() / 512) {
        let (from, to) = (
            long(index, 4 * i)? as usize,
            long(index, 4 * i + 4)? as usize,
        );
        let named = |page: &&[u8]| finders.iter().any(|finder| finder.find(page).is_some());
        let Some(page) = page
            .filter(|_| from < place.end && place.start < to)
            .filter(named)
        else {
            continue;
        };
        for run in 0..usize::from(page[511]) {
            let stretch = long(page, 4 * run)? as usize..long(page, 4 * run + 4)? as usize;
            let Some(record) = record(page, run, false).filter(|_| !stretch.is_empty()) else {
                continue;
            };
            let (mut kind, mut height) = (0, 0);
            each(record, |code, value| match code {
                SCRIPT => kind = record[value.start],
                SHIFT => height = word(record, value.start).unwrap_or_default() as i16,
                _ => {}
            });
            let script = match (kind, height.signum()) {
                (1, _) | (0, 1) => Script::Raised,
                (2, _) | (0, -1) => Script::Lowered,
                _ => continue,
            };
            runs.push((stretch, script));
        }
    }
    runs.sort_unstable_by_key(|(run, _)| run.start);
    Some(runs)
}

/// A character of a text with one byte for each.
fn letter(byte: u8) -> u16 {
    if byte < 0x80 {
        return byte.into();
    }
    let bytes = [byte];
    let sign = encoding_rs::WINDOWS_1252
        .decode_without_bom_handling(&bytes)
        .0;
    sign.encode_utf16().next().unwrap_or_default()
}

/// The ASCII characters of a line, and the places of its others.
fn key(signs: &[char]) -> String {
    let signs = signs.iter();
    signs
        .map(|&c| if c.is_ascii() { c } else { '\x7f' })
        .collect()
}

/// The text with marks around these of its characters, the blanks not counted.
fn marked(text: &str, marks: &[(Range<usize>, Script)]) -> String {
    let mut out = String::with_capacity(text.len() + 6 * marks.len());
    let (mut marks, mut n) = (marks.iter().peekable(), 0);
    for c in text.chars() {
        if c.is_whitespace() {
            out.push(c);
            continue;
        }
        if let Some((place, script)) = marks.peek()
            && place.start == n
        {
            out.push_str(script.marks()[0]);
        }
        out.push(c);
        n += 1;
        if let Some((_, script)) = marks.next_if(|(place, _)| place.end == n) {
            out.push_str(script.marks()[1]);
        }
    }
    out
}
