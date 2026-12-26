//! Footnotes, endnotes and comments of Word 97 files. The shared reader drops the characters that
//! refer to them, collects the notes at the end of the document, and takes a note whose author
//! chose its mark for more of the note before it. So a control character stands in the stream for
//! each reference, and for the paragraph mark that ends each note. In the finished document the
//! first become references again, and the others show where one note ends and the next begins.
use super::records::{Part, State, Text, long, part, story, word};
use super::{Marks, contents, symbols};
use office_oxide::{
    DocumentIR,
    ir::{
        CommentAnchor, Element, FootnoteRef, InlineContent, Note, Paragraph, TextSpan,
        inline_to_text,
    },
};
use std::{collections::HashMap, ops::Range};

/// A kind of note: where the file names its references, how many bytes it says about each, where
/// it names their texts, the story that holds these, and the character of a reference.
struct Kind(usize, usize, usize, Part, u16);

/// In the order of the kinds of a DOCX file.
const KINDS: [Kind; 3] = [
    Kind(0xaa, 2, 0xb2, Part::Footnote, 2),
    Kind(0x20a, 2, 0x212, Part::Endnote, 2),
    Kind(0xba, 30, 0xc2, Part::Comment, 5),
];
const COMMENTS: usize = 2;
/// What the shared reader calls a note of each kind.
const NAMES: [&str; 3] = ["footnote", "endnote", "comment"];
/// Word takes a mark of up to ten characters.
const LONGEST: usize = 10;

pub(super) struct Reference {
    /// The position of its first character in the text.
    pub cp: usize,
    pub state: State,
    /// How many characters from there on have the same properties, and the inserted symbol that
    /// these name.
    pub run: usize,
    pub symbol: Option<(u16, u16)>,
    kind: usize,
    index: usize,
    /// The mark that the author chose, instead of the next number.
    mark: Option<String>,
}

impl Reference {
    pub fn comments(&self) -> bool {
        self.kind == COMMENTS
    }
}

#[derive(Default)]
pub(super) struct Notes {
    pub text: Text,
    /// In the order of the text.
    pub references: Vec<Reference>,
    /// How many notes of each kind the file has, where they can be told apart.
    counts: [usize; 3],
    /// Stands for a reference and for the end of a note.
    stand: Option<char>,
    /// Early Word's automatic references already delimit individual notes.
    old: Vec<State>,
}

impl Notes {
    pub fn old(stand: u8, old: Vec<State>) -> Self {
        Self {
            counts: [old.len(), 0, 0],
            stand: Some(stand.into()),
            old,
            ..Self::default()
        }
    }

    /// `None` for a file without notes, or with a text that cannot be read.
    pub fn read(doc: &[u8], table: &[u8]) -> Option<Self> {
        if KINDS.iter().all(|kind| long(doc, kind.0 + 4) == Some(0)) {
            return None;
        }
        let mut notes = Self {
            text: Text::read(doc, table)?,
            ..Self::default()
        };
        let body = long(doc, 0x4c)? as usize;
        for (kind, &Kind(references, size, texts, _, sign)) in KINDS.iter().enumerate() {
            let list = part(doc, table, references)?;
            let count = list.len().saturating_sub(4) / (4 + size);
            if part(doc, table, texts)?.len() / 4 < count + 2 {
                continue;
            }
            notes.counts[kind] = count;
            for index in 0..count {
                let mut cp = long(list, 4 * index)? as usize;
                let own = kind != COMMENTS && word(list, 4 * (count + 1) + size * index) == Some(0);
                let is = |cp| notes.text.unit(doc, cp) == Some(sign);
                // Some files name the character after the one that refers to the note.
                if !own && !is(cp) && cp > 0 && is(cp - 1) {
                    cp -= 1;
                }
                if cp < body && (own || is(cp)) {
                    notes.references.push(Reference {
                        cp,
                        state: State::Lost,
                        run: 1,
                        symbol: None,
                        kind,
                        index,
                        mark: None,
                    });
                }
            }
        }
        notes.references.sort_by_key(|note| note.cp);
        notes.references.dedup_by_key(|note| note.cp);
        Some(notes)
    }

    /// Put the control characters into the stream, once it is known what refers to the notes.
    pub fn stand_in(&mut self, doc: &mut [u8], table: &[u8]) -> Option<()> {
        // Most files have no text of notes, and their stream stays as it is.
        if [0x50, 0x5c, 0x60].map(|at| long(doc, at)) == [Some(0); 3] {
            return None;
        }
        let stand = *symbols::free(doc, &self.text)?.first()?;
        let (mut places, mut dropped) = (Vec::new(), Vec::new());
        let mut starts = [const { Vec::new() }; 3];
        for (kind, &Kind(_, _, texts, story_of, _)) in KINDS.iter().enumerate() {
            let ends = self.ends(doc, table, kind, texts, story_of);
            let Some(ends) = ends else {
                self.counts[kind] = 0;
                continue;
            };
            starts[kind] = ends.iter().map(|(start, _)| *start).collect();
            places.extend(ends.into_iter().map(|(_, end)| end));
        }
        let fonts = symbols::fonts(part(doc, table, 0x112)?);
        for note in &mut self.references {
            if note.state != State::Shown {
                continue;
            }
            let start = starts[note.kind].get(note.index);
            let (Some(&start), Some(place)) = (start, self.text.alone(doc, note.cp)) else {
                note.state = State::Lost;
                continue;
            };
            let sign = self.text.unit(doc, note.cp);
            if sign != Some(KINDS[note.kind].4) {
                // The mark stands at the start of the note again.
                let same = |i: &usize| {
                    let unit = self.text.unit(doc, note.cp + i);
                    unit.is_some_and(|unit| unit > 32)
                        && unit == self.text.unit(doc, start + i)
                        && self.text.alone(doc, note.cp + i).is_some()
                };
                let more = (1..note.run.min(LONGEST)).take_while(same).count();
                let range = note.cp..note.cp + 1 + more;
                note.mark = Some(match note.symbol {
                    Some((font, code)) => {
                        let sign = symbols::sign(&fonts, font, code);
                        sign.map_or_else(String::new, String::from)
                    }
                    None => self.text.read_out(doc, range.clone()),
                });
                dropped.extend(range.skip(1).filter_map(|cp| self.text.alone(doc, cp)));
            }
            places.push(place);
        }
        for place in places {
            let width = place.len();
            doc[place].copy_from_slice(&[stand, 0][..width]);
        }
        for place in dropped {
            let width = place.len();
            // An optional hyphen disappears without moving the text after it.
            doc[place].copy_from_slice(&[31, 0][..width]);
        }
        self.stand = Some(stand.into());
        Some(())
    }

    /// Where each note of a kind begins in the text, and the place of the mark that ends its last
    /// paragraph. `None` when they do not follow each other as they should.
    fn ends(
        &self,
        doc: &[u8],
        table: &[u8],
        kind: usize,
        texts: usize,
        story_of: Part,
    ) -> Option<Vec<(usize, Range<usize>)>> {
        let list = part(doc, table, texts)?;
        let (first, len) = story(doc, story_of)?;
        let mut start = first.checked_add(long(list, 0)? as usize)?;
        let mut ends = Vec::new();
        for index in 1..=self.counts[kind] {
            let end = first.checked_add(long(list, 4 * index)? as usize)?;
            if end <= start || end > first + len || self.text.unit(doc, end - 1) != Some(13) {
                return None;
            }
            ends.push((start, self.text.alone(doc, end - 1)?));
            start = end;
        }
        Some(ends)
    }

    pub fn stands(&self) -> bool {
        self.stand.is_some()
    }

    /// The character that stands in for the references to notes, and where one note ends.
    pub fn stand(&self) -> Option<char> {
        self.stand
    }

    /// Bring the references and the ends of the notes back into the finished document. Gives the
    /// marks that the authors chose.
    pub fn place(&mut self, ir: &mut DocumentIR) -> Marks {
        let mut marks = Marks::default();
        let Some(stand) = self.stand else {
            self.counts = [0; 3];
            return marks;
        };
        let titles = ir.sections.iter_mut().map(|section| &mut section.title);
        for title in titles.chain([&mut ir.metadata.title]).flatten() {
            title.retain(|c| c != stand);
        }
        let mut found = [0; 4];
        for element in ir.sections.iter_mut().flat_map(|s| &mut s.elements) {
            let kind = kind_of(element).unwrap_or(3);
            if !self.old.is_empty() && kind == 0 {
                found[0] += 1;
            }
            contents(std::slice::from_mut(element), &mut |content| {
                for item in content {
                    if let InlineContent::Text(span) = item {
                        found[kind] += span.text.matches(stand).count();
                    }
                }
            });
        }
        for (kind, count) in self.counts.iter_mut().enumerate() {
            if *count != found[kind] {
                *count = 0;
            }
        }
        let later = self
            .references
            .iter()
            .filter(|note| note.state == State::Shown)
            .map(|note| (note.kind, note.index, note.mark.as_ref()));
        let earlier = self
            .old
            .iter()
            .enumerate()
            .filter(|(_, state)| **state == State::Shown)
            .map(|(index, _)| (0, index, None));
        let shown = later.chain(earlier);
        let whole = shown.clone().count() == found[3];
        let mut references = shown.map(|(kind, index, mark)| {
            if !whole || self.counts[kind] == 0 {
                return None;
            }
            let id = index as u32;
            if let Some(mark) = mark {
                marks.shown[kind].insert(id, mark.clone());
            }
            let reference = FootnoteRef {
                note_id: id,
                marker: None,
            };
            Some(match kind {
                0 => InlineContent::FootnoteRef(reference),
                1 => InlineContent::EndnoteRef(reference),
                _ => InlineContent::CommentRef(CommentAnchor { comment_id: id }),
            })
        });
        for section in &mut ir.sections {
            for element in &mut section.elements {
                let note = kind_of(element).is_some();
                contents(std::slice::from_mut(element), &mut |content| {
                    if !note {
                        cite(content, stand, &mut references);
                    }
                });
            }
            if !self.old.is_empty() {
                if self.counts[0] > 0 && whole {
                    for element in &mut section.elements {
                        if let Element::Footnote(note) = element {
                            note.marker = None;
                        }
                    }
                }
            } else {
                for (kind, &count) in self.counts.iter().enumerate() {
                    divide(&mut section.elements, stand, kind, count, whole);
                }
            }
        }
        marks
    }

    /// Take out the notes that only hidden or deleted text refers to. Gives the numbers of hidden
    /// notes and comments, and whether some of them could not be told from the others.
    pub fn withhold(&self, ir: &mut DocumentIR) -> ([usize; 2], bool) {
        let mut hidden = [0; 2];
        let gone = self.references.iter().filter_map(|note| match note.state {
            State::Hidden => Some(((note.kind, note.index), 1)),
            State::Deleted => Some(((note.kind, note.index), 0)),
            _ => None,
        });
        let gone: HashMap<_, _> = gone.collect();
        let old = self.old.iter().any(|state| *state != State::Shown);
        if gone.is_empty() && !old {
            return (hidden, false);
        }
        for section in &mut ir.sections {
            section.elements.retain(|element| {
                let (Some(kind), Element::Footnote(note) | Element::Endnote(note)) =
                    (kind_of(element), element)
                else {
                    return true;
                };
                let told = self.counts[kind] > 0;
                if old && kind == 0 {
                    // An omitted note can shift every following ID. If
                    // any reference is hidden, never guess its body.
                    if !told {
                        return false;
                    }
                    let state = self.old.get(note.id as usize).copied();
                    hidden[0] += usize::from(state == Some(State::Hidden));
                    return state == Some(State::Shown);
                }
                let count = gone.get(&(kind, note.id as usize)).filter(|_| told);
                hidden[usize::from(kind == COMMENTS)] += count.unwrap_or(&0);
                count.is_none()
            });
        }
        let mixed = |r: &Reference| r.state == State::Hidden && self.counts[r.kind] == 0;
        (
            hidden,
            old && self.counts[0] == 0 || self.references.iter().any(mixed),
        )
    }
}

/// Which kind of note the shared reader gives as `element`.
fn kind_of(element: &Element) -> Option<usize> {
    match element {
        Element::Footnote(_) => Some(0),
        Element::Endnote(note) => {
            let name = note.marker.as_deref().unwrap_or(NAMES[1]);
            Some(1 + usize::from(name.eq_ignore_ascii_case(NAMES[COMMENTS])))
        }
        _ => None,
    }
}

/// Put the next of `references` in the place of each character that stands for one.
fn cite(
    content: &mut Vec<InlineContent>,
    stand: char,
    references: &mut impl Iterator<Item = Option<InlineContent>>,
) {
    let stands = |item: &InlineContent| matches!(item, InlineContent::Text(span) if span.text.contains(stand));
    if !content.iter().any(stands) {
        return;
    }
    for item in std::mem::take(content) {
        let InlineContent::Text(span) = item else {
            content.push(item);
            continue;
        };
        for (i, text) in span.text.split(stand).enumerate() {
            if i > 0 {
                content.extend(references.next().flatten());
            }
            if !text.is_empty() {
                content.push(InlineContent::Text(TextSpan {
                    text: text.into(),
                    ..span.clone()
                }));
            }
        }
    }
}

/// Divide what the shared reader gives as notes of a kind into the `count` notes of the file.
/// Without a count only the characters that stand for their ends go.
fn divide(elements: &mut Vec<Element>, stand: char, kind: usize, count: usize, labels: bool) {
    let Some(first) = elements.iter().position(|e| kind_of(e) == Some(kind)) else {
        return;
    };
    let mut notes = Vec::new();
    let mut text = String::new();
    let mut told = Vec::new();
    elements.retain_mut(|element| {
        if kind_of(element) == Some(kind)
            && let Element::Footnote(note) | Element::Endnote(note) = element
        {
            told.push(std::mem::take(note));
            return false;
        }
        true
    });
    let make = |id: usize, text: &str, note: &Note| Note {
        id: id as u32,
        content: (text.lines().filter(|line| !line.trim().is_empty()))
            .map(|line| {
                Element::Paragraph(Paragraph {
                    content: vec![InlineContent::Text(TextSpan::plain(line))],
                    ..Default::default()
                })
            })
            .collect(),
        marker: match kind {
            COMMENTS => Some("Comment".into()),
            _ if labels && count > 0 => None,
            _ => note.marker.clone(),
        },
        author: note.author.clone(),
    };
    for note in &told {
        let lines = note.content.iter().map(|element| match element {
            Element::Paragraph(paragraph) => inline_to_text(&paragraph.content),
            _ => String::new(),
        });
        let said = lines.collect::<Vec<_>>().join("\n");
        if count == 0 {
            notes.push(make(note.id as usize, &said.replace(stand, "\n"), note));
            continue;
        }
        for (i, part) in said.split(stand).enumerate() {
            if i > 0 {
                notes.push(make(notes.len(), &text, note));
                text.clear();
            }
            text.push_str(part);
        }
        text.push('\n');
    }
    notes.retain(|note| !note.content.is_empty());
    let element = |note| match kind {
        0 => Element::Footnote(note),
        _ => Element::Endnote(note),
    };
    elements.splice(first..first, notes.into_iter().map(element));
}
