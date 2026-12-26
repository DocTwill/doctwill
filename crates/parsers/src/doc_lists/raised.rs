//! Raised, lowered, bold, italic and struck text in the notes, comments, headers, footers and boxes of
//! Word 97 files. The shared reader gives these stories as lines without any look. So the lines that
//! hold such text are kept from the stream, and found again in the finished document by what they say:
//! there a header stands in each of its sections, and a box where it is anchored. So are paragraphs of
//! the body in which the letters change their look too often for that reader.
use super::{
    contents,
    heads::switch,
    margins,
    records::{Part, Piece, Text, each, ends, long, pages, part, record, word},
    scripts::{SCRIPT, SHIFT},
    styled::{BOLD, SLANTED},
};
use doctwill_core::scripts::Script;
use memchr::memmem::Finder;
use office_oxide::{
    DocumentIR,
    ir::{Element, InlineContent, List, TextSpan, VerticalAlign},
};
use std::{collections::HashMap, mem::take, ops::Range};

/// So many lines with the same key are told apart. The key of a line in Greek is only its length.
const ALIKE: usize = 16;

/// How letters look.
#[derive(Clone, Copy, Default, PartialEq)]
struct Look {
    script: Option<Script>,
    deleted: bool,
    /// Bold, italic, struck out
    strong: [bool; 3],
}

/// The characters of a line without its blanks, and where those with a look are among them.
#[derive(Default)]
struct Line {
    signs: Vec<char>,
    links: Vec<(Range<usize>, String)>,
    copies: usize,
    scripts: Vec<(Range<usize>, Script)>,
    /// The bold ones, the italic ones, those that are struck out
    strong: [Vec<Range<usize>>; 3],
    /// It stands in the body.
    body: bool,
}

impl Line {
    fn has_look(&self) -> bool {
        !self.links.is_empty()
            || !self.scripts.is_empty()
            || self.strong.iter().any(|places| !places.is_empty())
    }
}

/// The marks around bold and italic text and around what is struck out, until the notes have their
/// places. As those of [`Script`], they are no text by the rules of Unicode.
const STRONG: [[char; 2]; 3] = [
    ['\u{fdd8}', '\u{fdd9}'],
    ['\u{fdda}', '\u{fddb}'],
    ['\u{fddc}', '\u{fddd}'],
];

/// `sprmCFStrike` and `sprmCFDStrike`. The first one follows on [`BOLD`] and [`SLANTED`].
const STRUCK: u16 = 0x0837;
const STRUCK_TWICE: u16 = 0x2a53;

/// Paragraphs of the body whose letters lose their looks for the shared reader. Nothing if they cannot
/// be read.
pub(super) struct Kept {
    /// Runs that need to be compared after symbol substitutions.
    places: Option<Places>,
    /// When fields have to be flattened, collect their targets first.
    before: Option<Raised>,
}

struct Places {
    /// Where they stand in the stream, in the order of the text, and how many bytes a character takes.
    places: Vec<(Range<usize>, usize)>,
    runs: Vec<(Range<usize>, Look)>,
}

impl Kept {
    /// `doc` is the stream while they still have them.
    pub fn read(
        doc: &[u8],
        table: &[u8],
        places: &[Range<usize>],
        fields: bool,
        stand: Option<char>,
    ) -> Self {
        let mut places = Self::find(doc, table, places, fields);
        let before = if fields {
            places.take().and_then(|places| {
                let mut reader = Reader::new(doc, stand);
                reader.capture = Some(Capture::default());
                reader.body(&places)?;
                reader.lines.uncertain = reader.capture.is_none_or(|capture| capture.incomplete);
                Some(reader.lines)
            })
        } else {
            None
        };
        Self { places, before }
    }

    fn find(doc: &[u8], table: &[u8], places: &[Range<usize>], fields: bool) -> Option<Places> {
        let text = Text::read(doc, table)?;
        if fields {
            // All fields in the stream are flattened at once. Only the
            // body has recoverable links. Read in piece order, even if
            // a later piece stands earlier in the stream.
            let body = long(doc, 0x4c)? as usize;
            let places = text
                .pieces
                .iter()
                .take_while(|piece| piece.cp < body)
                .map(|piece| {
                    let len = piece.len.min(body - piece.cp);
                    (piece.at..piece.at + len * piece.width, piece.width)
                })
                .collect();
            return Some(Places {
                places,
                runs: runs(doc, part(doc, table, 0xfa)?, 0..doc.len())?,
            });
        }
        let pieces = text.pieces.iter();
        let mut pieces: Vec<_> = pieces.map(|piece| (piece.bytes(), piece.width)).collect();
        pieces.sort_unstable_by_key(|(bytes, _)| bytes.start);
        let width = |place: &Range<usize>| {
            let next = pieces.partition_point(|(bytes, _)| bytes.start <= place.start);
            let (bytes, width) = pieces.get(next.checked_sub(1)?)?;
            (place.end <= bytes.end).then(|| (place.clone(), *width))
        };
        let all = places.iter().cloned();
        let all = all.reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))?;
        Some(Places {
            places: places.iter().map(width).collect::<Option<_>>()?,
            runs: runs(doc, part(doc, table, 0xfa)?, all)?,
        })
    }
}

/// The lines of all stories but the body, and those of the body that are kept, by [`key`]. None if no
/// line holds text with a look.
#[derive(Default)]
pub(super) struct Raised {
    lines: HashMap<String, Vec<Line>>,
    /// How many lines of the body have a look, and how many of them were found again.
    body: usize,
    found: usize,
    links: usize,
    linked: usize,
    uncertain: bool,
}

/// A top-level hyperlink can be restored from its literal external
/// destination and a single, unambiguous visible result. Instructions
/// nested inside other fields are never visible text.
#[derive(Default)]
struct Capture {
    instruction: Vec<u16>,
    pending: Option<(usize, String)>,
    line: Vec<(Range<usize>, String)>,
    complex: bool,
    incomplete: bool,
}

impl Capture {
    fn start(&mut self, nested: bool) {
        self.complex = nested;
        if nested {
            self.incomplete = true;
        } else {
            self.instruction.clear();
            self.pending = None;
        }
    }

    fn result(&mut self, at: usize) {
        if self.complex {
            return;
        }
        let Ok(code) = String::from_utf16(&self.instruction) else {
            self.incomplete = true;
            return;
        };
        let Some((word, rest)) = code.trim_start().split_once(char::is_whitespace) else {
            return;
        };
        if !word.eq_ignore_ascii_case("HYPERLINK") {
            return;
        }
        let Some(rest) = rest.trim_start().strip_prefix('"') else {
            return;
        };
        let Some((address, _)) = rest.split_once('"') else {
            return;
        };
        self.pending = crate::office::target(address).map(|address| (at, address));
    }

    fn finish(&mut self, end: usize) {
        if let Some((start, address)) = self.pending.take()
            && !self.complex
            && start < end
        {
            self.line.push((start..end, address));
        }
    }
}

/// Goes over the characters of the stories as the shared reader does.
struct Reader<'a> {
    doc: &'a [u8],
    /// Stands in for the references to notes.
    stand: Option<char>,
    lines: Raised,
    line: Vec<(u16, Look)>,
    /// Whether each open field shows its result, and how many show nothing yet.
    fields: Vec<bool>,
    instructions: usize,
    capture: Option<Capture>,
}

impl<'a> Reader<'a> {
    fn new(doc: &'a [u8], stand: Option<char>) -> Self {
        Self {
            doc,
            stand,
            lines: Raised::default(),
            line: Vec::new(),
            fields: Vec::new(),
            instructions: 0,
            capture: None,
        }
    }

    /// Takes the character of this width at `at`. `kind` is the story, if it is not the body. Nothing
    /// if the stream ends before it.
    fn take(&mut self, at: usize, width: usize, kind: Option<Part>, look: Look) -> Option<()> {
        if look.deleted && kind.is_none() {
            return Some(());
        }
        let unit = match width {
            1 => self.doc.get(at).map(|&byte| letter(byte)),
            _ => word(self.doc, at),
        };
        let body = kind.is_none();
        // It cuts foot and endnotes at their references, and comments where each begins.
        match unit? {
            2 if matches!(kind, Some(Part::Footnote | Part::Endnote)) => self.end(body),
            5 if kind == Some(Part::Comment) => self.end(body),
            11 | 12 => self.end(body),
            unit @ (7 | 13) if body || unit == 13 => {
                self.end(body);
                self.fields.clear();
                self.instructions = 0;
            }
            19 => {
                if let Some(capture) = &mut self.capture {
                    capture.start(!self.fields.is_empty());
                }
                self.fields.push(false);
                self.instructions += 1;
            }
            20 => {
                if let Some(shows @ false) = self.fields.last_mut() {
                    *shows = true;
                    self.instructions -= 1;
                    if self.fields.len() == 1
                        && let Some(capture) = &mut self.capture
                    {
                        capture.result(self.line.len());
                    }
                }
            }
            21 => {
                if self.fields.len() == 1
                    && let Some(capture) = &mut self.capture
                {
                    capture.finish(self.line.len());
                }
                self.instructions -= usize::from(self.fields.pop() == Some(false));
            }
            1 | 2 | 5 | 8 | 31 => {}
            unit if self.instructions == 0 => {
                let unit = match unit {
                    7 => 9,
                    30 => 0x2011,
                    unit => unit,
                };
                self.line.push((unit, look));
            }
            unit if self.fields.len() == 1 => {
                if let Some(capture) = &mut self.capture {
                    if capture.instruction.len() < 8192 {
                        capture.instruction.push(unit);
                    } else {
                        capture.complex = true;
                        capture.incomplete = true;
                    }
                }
            }
            _ => {}
        }
        Some(())
    }

    fn end(&mut self, body: bool) {
        let links = self
            .capture
            .as_mut()
            .map(|capture| {
                capture.incomplete |= capture.pending.take().is_some();
                take(&mut capture.line)
            })
            .unwrap_or_default();
        self.lines.add(&mut self.line, self.stand, body, links);
    }

    /// The same for the paragraphs of the body.
    fn body(&mut self, kept: &Places) -> Option<()> {
        for (place, width) in &kept.places {
            let mut run = kept.runs.partition_point(|(run, _)| run.end <= place.start);
            for at in place.clone().step_by(*width) {
                self.take(at, *width, None, look_at(&kept.runs, &mut run, at))?;
            }
        }
        self.end(true);
        Some(())
    }

    /// The same for all other stories. Most files have none, or no letters with a look there.
    fn aside(&mut self, table: &[u8]) -> Option<()> {
        let doc = self.doc;
        let body = long(doc, 0x4c)? as usize;
        let parts = ends(doc, table)?;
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
        (self.fields, self.instructions) = (Vec::new(), 0);
        let mut parts = parts.into_iter().peekable();
        for piece in &text.pieces {
            let place = rest(piece);
            let mut run = runs.partition_point(|(run, _)| run.end <= place.start);
            for at in place.step_by(piece.width) {
                let cp = piece.cp + (at - piece.at) / piece.width;
                while parts.next_if(|&(_, end)| end <= cp).is_some() {}
                // Behind the last one stands nothing that shows.
                let kind = parts.peek().map_or(Part::Body, |(kind, _)| *kind);
                self.take(at, piece.width, Some(kind), look_at(&runs, &mut run, at))?;
            }
        }
        self.end(false);
        Some(())
    }
}

/// How the letter at this place looks. `run` goes on to its run, or to the next one.
fn look_at(runs: &[(Range<usize>, Look)], run: &mut usize, at: usize) -> Look {
    while runs.get(*run).is_some_and(|(run, _)| run.end <= at) {
        *run += 1;
    }
    let own = runs.get(*run).filter(|(run, _)| run.start <= at);
    own.map(|(_, look)| *look).unwrap_or_default()
}

impl Raised {
    /// Direct vertical alignment from an old Word line, before matching
    /// it against the paragraphs the shared reader actually retained.
    pub fn old_line(&mut self, line: &mut Vec<(u16, Option<bool>)>, width: usize, body: bool) {
        let mut units = line
            .drain(..)
            .map(|(unit, raised)| {
                let unit = if width == 1 { letter(unit as u8) } else { unit };
                let script = raised.map(|up| if up { Script::Raised } else { Script::Lowered });
                (
                    unit,
                    Look {
                        script,
                        ..Look::default()
                    },
                )
            })
            .collect();
        self.add(&mut units, None, body, Vec::new());
    }

    /// `doc` is the stream that the shared reader gets: hidden text has left it, and other
    /// characters stand in for the signs of symbol fonts and for the references to notes, for which
    /// it is `stand`.
    pub fn read(doc: &[u8], table: &[u8], stand: Option<char>, kept: Option<Kept>) -> Self {
        let mut reader = Reader::new(doc, stand);
        if let Some(kept) = kept {
            if let Some(lines) = kept.before {
                reader.lines = lines;
            } else if kept
                .places
                .and_then(|places| reader.body(&places))
                .is_none()
            {
                reader.lines.body = usize::MAX;
                reader.line.clear();
            }
        }
        let _ = reader.aside(table);
        let mut lines = reader.lines;
        if !lines.lines.values().flatten().any(Line::has_look) {
            lines.lines.clear();
        }
        lines
    }

    /// Whether all lines of the body that have lost their looks have them again.
    pub fn whole(&self) -> bool {
        self.found >= self.body
    }

    pub fn all_links(&self) -> bool {
        self.links > 0 && self.linked == self.links && !self.uncertain
    }

    /// Keep a line, given by its UTF-16 units and by how each looks. Two notes meet at a character that
    /// stands in for a reference, so no look goes on behind it.
    fn add(
        &mut self,
        units: &mut Vec<(u16, Look)>,
        stand: Option<char>,
        body: bool,
        links: Vec<(Range<usize>, String)>,
    ) {
        let (mut line, mut last, mut at) = (Line::default(), None, 0);
        let mut offsets = Vec::new();
        for sign in char::decode_utf16(units.iter().map(|(unit, _)| *unit)) {
            let sign = sign.unwrap_or(char::REPLACEMENT_CHARACTER);
            let Look { script, strong, .. } = units[at].1;
            at += sign.len_utf16();
            let sign = drawn(sign);
            if sign.is_whitespace() {
                // One that is not raised itself parts two marks. Nobody sees whether it is bold.
                last = last.filter(|_| last == script);
                continue;
            }
            if !links.is_empty() {
                offsets.push(at - sign.len_utf16());
            }
            let end = line.signs.len() + 1;
            match (script, line.scripts.last_mut()) {
                (Some(_), Some((place, _))) if last == script => place.end = end,
                (Some(script), _) => line.scripts.push((end - 1..end, script)),
                (None, _) => {}
            }
            let strong = strong.map(|own| own && stand != Some(sign));
            for (places, _) in line.strong.iter_mut().zip(strong).filter(|(_, own)| *own) {
                match places.last_mut() {
                    Some(place) if place.end == end - 1 => place.end = end,
                    _ => places.push(end - 1..end),
                }
            }
            line.signs.push(sign);
            last = script;
        }
        units.clear();
        if line.signs.is_empty() {
            return;
        }
        for (range, address) in links {
            let sign = |at| offsets.partition_point(|offset| *offset < at);
            let range = sign(range.start)..sign(range.end);
            if !range.is_empty() {
                line.links.push((range, address));
                self.links += 1;
            }
        }
        line.body = body;
        line.copies = 1;
        if body && line.has_look() {
            self.body = self.body.saturating_add(1);
        }
        let alike = self.lines.entry(key(&line.signs)).or_default();
        let Some(known) = alike.iter_mut().find(|known| known.signs == line.signs) else {
            if alike.len() < ALIKE {
                alike.push(line);
            }
            return;
        };
        // Nothing tells later which of the two lines this is.
        known.copies += 1;
        if known.links != line.links {
            known.links.clear();
        }
        if known.scripts != line.scripts {
            known.scripts.clear();
        }
        for (known, places) in known.strong.iter_mut().zip(&line.strong) {
            if known != places {
                known.clear();
            }
        }
    }

    /// Put marks around the text with a look in the finished document, while the characters that stand
    /// in for others are still there.
    pub fn mark(&mut self, ir: &mut DocumentIR, mut available: usize) {
        let breaks = |item: &InlineContent| matches!(item, InlineContent::LineBreak);
        let signs = |pieces: &[InlineContent]| {
            let mut signs = Vec::new();
            for item in pieces {
                let InlineContent::Text(span) = item else {
                    return None;
                };
                signs.extend(span.text.chars().filter(|c| !c.is_whitespace()));
            }
            Some(signs)
        };
        // The same words could appear in a header, a note or another
        // paragraph. Require exactly as many matching lines as there were
        // original copies with that destination before attaching a link.
        let mut copies: HashMap<&[char], isize> = self
            .lines
            .values()
            .flatten()
            .filter(|line| !line.links.is_empty())
            .map(|line| (line.signs.as_slice(), line.copies as isize))
            .collect();
        if !copies.is_empty() {
            self.each(ir, &mut |content| {
                for pieces in content.split(breaks) {
                    if let Some(line) = signs(pieces)
                        && let Some(left) = copies.get_mut(line.as_slice())
                    {
                        *left -= 1;
                    }
                }
            });
        }
        let (mut found, mut linked) = (0, 0);
        self.each(ir, &mut |content| {
            let mut original = take(content);
            for pieces in original.split_inclusive_mut(breaks) {
                let ended = pieces.last().is_some_and(breaks);
                let end = pieces.len() - usize::from(ended);
                let pieces = &mut pieces[..end];
                let matching = |signs: Vec<char>| {
                    let same = |line: &&Line| {
                        // A symbol substitution can carry emphasis, but
                        // cannot prove a hyperlink destination.
                        if !line.links.is_empty() {
                            return line.signs == signs && copies.get(signs.as_slice()) == Some(&0);
                        }
                        let mut pairs = line.signs.iter().zip(&signs);
                        pairs.all(|(own, sign)| {
                            own == sign || matches!(own, '\u{f000}'..='\u{f0ff}')
                        })
                    };
                    self.lines.get(&key(&signs))?.iter().find(same)
                };
                let line = signs(pieces).and_then(matching);
                if let Some(line) = line.filter(|line| line.has_look()) {
                    if restore(pieces, line, content, &mut available) {
                        linked += line.links.len();
                        found += usize::from(line.body);
                    }
                } else {
                    for piece in pieces {
                        content.push(std::mem::replace(piece, InlineContent::LineBreak));
                    }
                }
                if ended {
                    content.push(InlineContent::LineBreak);
                }
            }
        });
        self.found = found;
        self.linked = linked;
    }

    /// Turn the marks into looks, once the notes have their places.
    pub fn show(&self, ir: &mut DocumentIR) {
        self.each(ir, &mut |content| {
            let holds = |item: &InlineContent| matches!(item, InlineContent::Text(span) if span.text.contains(is_mark));
            if !content.iter().any(holds) {
                return;
            }
            for item in take(content) {
                match item {
                    InlineContent::Text(span) => shown(span, content),
                    item => content.push(item),
                }
            }
        });
    }

    /// Call `f` with each paragraph of the stories.
    fn each(&self, ir: &mut DocumentIR, f: &mut impl FnMut(&mut Vec<InlineContent>)) {
        if self.lines.is_empty() {
            return;
        }
        for section in &mut ir.sections {
            match self.body {
                0 => aside(&mut section.elements, f),
                _ => contents(&mut section.elements, f),
            }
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

/// The stretches of the stream in `place` whose own properties give them a look. What their styles say
/// is among them since `scripts::settle` and `styled::settle`.
fn runs(doc: &[u8], index: &[u8], place: Range<usize>) -> Option<Vec<(Range<usize>, Look)>> {
    let codes = [SCRIPT, SHIFT, BOLD, SLANTED, STRUCK, STRUCK_TWICE, 0x0800];
    let finders = codes.map(|code| Finder::new(&code.to_le_bytes()).into_owned());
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
            let (mut kind, mut height, mut strong, mut twice) = (0, 0, [false; 3], false);
            let mut deleted = false;
            each(record, |code, value| match code {
                0x0800 => deleted = record[value.start] != 0,
                SCRIPT => kind = record[value.start],
                SHIFT => height = word(record, value.start).unwrap_or_default() as i16,
                BOLD..=STRUCK => {
                    let own = &mut strong[usize::from(code - BOLD)];
                    *own = switch(record[value.start], *own);
                }
                STRUCK_TWICE => twice = record[value.start] != 0,
                _ => {}
            });
            strong[2] |= twice;
            let script = match (kind, height.signum()) {
                (1, _) | (0, 1) => Some(Script::Raised),
                (2, _) | (0, -1) => Some(Script::Lowered),
                _ => None,
            };
            let look = Look {
                script,
                strong,
                deleted,
            };
            if look != Look::default() {
                runs.push((stretch, look));
            }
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

/// A character of the font Symbol, which has the digits, the blank and most signs where ASCII has them.
fn drawn(sign: char) -> char {
    match sign {
        '\u{f022}' | '\u{f024}' | '\u{f027}' | '\u{f02a}' | '\u{f02d}' => sign,
        '\u{f020}'..='\u{f03f}' => char::from(sign as u8),
        _ => sign,
    }
}

/// The ASCII characters of a line, and the places of its others.
fn key(signs: &[char]) -> String {
    let signs = signs.iter();
    signs
        .map(|&c| if c.is_ascii() { c } else { '\x7f' })
        .collect()
}

/// Match the entire line, then cut each span only at its own link boundaries.
/// Both source styles and restored ones can continue across a hyperlink.
fn restore(
    pieces: &mut [InlineContent],
    line: &Line,
    out: &mut Vec<InlineContent>,
    available: &mut usize,
) -> bool {
    let mut complete = true;
    let mut offset = 0;
    let mut links = line.links.iter().peekable();
    for piece in pieces {
        let InlineContent::Text(span) = piece else {
            continue;
        };
        let text = take(&mut span.text);
        let mut emit = |part: &str, range: Range<usize>, url: Option<&str>| {
            if part.is_empty() {
                return;
            }
            let mut value = span.clone();
            value.text = marked(part, line, range);
            if let Some(url) = url {
                // Each change of look can create another copy of this
                // destination when the marked text is written as spans.
                let copies = 1 + value.text.matches(is_mark).count();
                let bytes = url.len().saturating_mul(copies);
                if let Some(left) = available.checked_sub(bytes) {
                    *available = left;
                    value.hyperlink = Some(url.to_owned());
                } else {
                    complete = false;
                }
            } else if let Some(existing) = &value.hyperlink {
                // The original reader can preserve one long link across
                // a whole paragraph. Avoid multiplying its URL by every
                // style change without bound. Retain the original link.
                let extra = existing
                    .len()
                    .saturating_mul(value.text.matches(is_mark).count());
                if let Some(left) = available.checked_sub(extra) {
                    *available = left;
                } else {
                    value.text = part.to_owned();
                    complete = false;
                }
            }
            out.push(InlineContent::Text(value));
        };
        let (mut start, mut first, mut active) = (0, offset, None);
        for (at, _) in text
            .char_indices()
            .filter(|(_, sign)| !sign.is_whitespace())
        {
            while links.next_if(|(range, _)| range.end <= offset).is_some() {}
            let current = links
                .peek()
                .copied()
                .filter(|(range, _)| range.start <= offset)
                .map(|(_, url)| url.as_str());
            if active != current {
                emit(&text[start..at], first..offset, active);
                (start, first, active) = (at, offset, current);
            }
            offset += 1;
        }
        emit(&text[start..], first..offset, active);
    }
    complete
}

/// The marks for one piece of the original line. Intersecting ranges
/// are found by position so many short links never rescan all the looks.
fn marked(text: &str, line: &Line, piece: Range<usize>) -> String {
    let from = line
        .scripts
        .partition_point(|(range, _)| range.end <= piece.start);
    let scripts = line.scripts[from..]
        .iter()
        .take_while(|(range, _)| range.start < piece.end)
        .map(|(place, script)| {
            let marks = script.marks().map(|mark| mark.chars().next());
            (place, marks.map(|mark| mark.unwrap_or_default()))
        });
    let strong = line.strong.iter().zip(STRONG);
    let strong = strong.flat_map(|(places, marks)| {
        let from = places.partition_point(|range| range.end <= piece.start);
        places[from..]
            .iter()
            .take_while(|range| range.start < piece.end)
            .map(move |place| (place, marks))
    });
    // Where each mark stands. Those that close come before those that open there.
    let mut marks: Vec<_> = scripts
        .chain(strong)
        .flat_map(|(place, [open, close])| {
            [
                (place.end.min(piece.end), false, close),
                (place.start.max(piece.start), true, open),
            ]
        })
        .collect();
    marks.sort_by_key(|&(at, opens, _)| (at, opens));
    let (mut marks, mut n) = (marks.into_iter().peekable(), piece.start);
    let mut out = String::with_capacity(text.len() + 4 * marks.len());
    for c in text.chars() {
        if !c.is_whitespace() {
            while let Some((.., mark)) = marks.next_if(|&(at, opens, _)| at == n && opens) {
                out.push(mark);
            }
            n += 1;
        }
        out.push(c);
        while let Some((.., mark)) = marks.next_if(|&(at, opens, _)| at == n && !opens) {
            out.push(mark);
        }
    }
    out
}

/// What a mark says about the letters behind it.
fn meant(mark: char, look: &mut Look) -> bool {
    for script in [Script::Raised, Script::Lowered] {
        let [open, close] = script.marks();
        if open.starts_with(mark) || close.starts_with(mark) {
            look.script = open.starts_with(mark).then_some(script);
            return true;
        }
    }
    for (own, [open, close]) in look.strong.iter_mut().zip(STRONG) {
        if [open, close].contains(&mark) {
            *own = mark == open;
            return true;
        }
    }
    false
}

fn is_mark(sign: char) -> bool {
    ('\u{fdd2}'..='\u{fddd}').contains(&sign) && meant(sign, &mut Look::default())
}

/// Puts each piece of a span with marks into `out`, as a span of its own with its look.
fn shown(mut span: TextSpan, out: &mut Vec<InlineContent>) {
    let text = take(&mut span.text);
    let mut look = Look::default();
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let at = rest.find(is_mark).unwrap_or(rest.len());
        let (piece, behind) = rest.split_at(at);
        if !piece.is_empty() {
            out.push(InlineContent::Text(TextSpan {
                text: piece.into(),
                bold: span.bold || look.strong[0],
                italic: span.italic || look.strong[1],
                strikethrough: span.strikethrough || look.strong[2],
                vertical_align: match look.script {
                    Some(Script::Raised) => Some(VerticalAlign::Superscript),
                    Some(Script::Lowered) => Some(VerticalAlign::Subscript),
                    None => span.vertical_align.clone(),
                },
                ..span.clone()
            }));
        }
        let mut signs = behind.chars();
        if let Some(mark) = signs.next() {
            meant(mark, &mut look);
        }
        rest = signs.as_str();
    }
}
