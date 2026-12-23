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
    /// Bold, italic, struck out
    strong: [bool; 3],
}

/// The characters of a line without its blanks, and where those with a look are among them.
#[derive(Default)]
struct Line {
    signs: Vec<char>,
    scripts: Vec<(Range<usize>, Script)>,
    /// The bold ones, the italic ones, those that are struck out
    strong: [Vec<Range<usize>>; 3],
    /// It stands in the body.
    body: bool,
}

impl Line {
    fn has_look(&self) -> bool {
        !self.scripts.is_empty() || self.strong.iter().any(|places| !places.is_empty())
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
pub(super) struct Kept(Option<Places>);

struct Places {
    /// Where they stand in the stream, in the order of the text, and how many bytes a character takes.
    places: Vec<(Range<usize>, usize)>,
    runs: Vec<(Range<usize>, Look)>,
}

impl Kept {
    /// `doc` is the stream while they still have them.
    pub fn read(doc: &[u8], table: &[u8], places: &[Range<usize>]) -> Self {
        Self(Self::find(doc, table, places))
    }

    fn find(doc: &[u8], table: &[u8], places: &[Range<usize>]) -> Option<Places> {
        let text = Text::read(doc, table)?;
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
}

impl Reader<'_> {
    /// Takes the character of this width at `at`. `kind` is the story, if it is not the body. Nothing
    /// if the stream ends before it.
    fn take(&mut self, at: usize, width: usize, kind: Option<Part>, look: Look) -> Option<()> {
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
                self.fields.push(false);
                self.instructions += 1;
            }
            20 => {
                if let Some(shows @ false) = self.fields.last_mut() {
                    *shows = true;
                    self.instructions -= 1;
                }
            }
            21 => self.instructions -= usize::from(self.fields.pop() == Some(false)),
            1 | 2 | 5 | 8 | 31 => {}
            unit if self.instructions == 0 => {
                let unit = match unit {
                    7 => 9,
                    30 => 0x2011,
                    unit => unit,
                };
                self.line.push((unit, look));
            }
            _ => {}
        }
        Some(())
    }

    fn end(&mut self, body: bool) {
        self.lines.add(&mut self.line, self.stand, body);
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
    /// `doc` is the stream that the shared reader gets: hidden text has left it, and other
    /// characters stand in for the signs of symbol fonts and for the references to notes, for which
    /// it is `stand`.
    pub fn read(doc: &[u8], table: &[u8], stand: Option<char>, kept: Option<Kept>) -> Self {
        let mut reader = Reader {
            doc,
            stand,
            lines: Self::default(),
            line: Vec::new(),
            fields: Vec::new(),
            instructions: 0,
        };
        if let Some(Kept(kept)) = kept
            && kept.and_then(|kept| reader.body(&kept)).is_none()
        {
            // Then nobody can say how much is missing.
            reader.lines.body = usize::MAX;
            reader.line.clear();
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

    /// Keep a line, given by its UTF-16 units and by how each looks. Two notes meet at a character that
    /// stands in for a reference, so no look goes on behind it.
    fn add(&mut self, units: &mut Vec<(u16, Look)>, stand: Option<char>, body: bool) {
        let (mut line, mut last, mut at) = (Line::default(), None, 0);
        for sign in char::decode_utf16(units.iter().map(|(unit, _)| *unit)) {
            let sign = sign.unwrap_or(char::REPLACEMENT_CHARACTER);
            let Look { script, strong } = units[at].1;
            at += sign.len_utf16();
            let sign = drawn(sign);
            if sign.is_whitespace() {
                // One that is not raised itself parts two marks. Nobody sees whether it is bold.
                last = last.filter(|_| last == script);
                continue;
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
        line.body = body;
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
    pub fn mark(&mut self, ir: &mut DocumentIR) {
        let mut found = 0;
        self.each(ir, &mut |content| {
            let breaks = |item: Option<&InlineContent>| {
                item.is_none_or(|item| matches!(item, InlineContent::LineBreak))
            };
            for i in 0..content.len() {
                // One that is not a whole line has a look or a link beside it.
                if !breaks(content.get(i + 1)) || i > 0 && !breaks(content.get(i - 1)) {
                    continue;
                }
                let InlineContent::Text(span) = &mut content[i] else {
                    continue;
                };
                let signs = span.text.chars().filter(|c| !c.is_whitespace());
                let signs: Vec<_> = signs.collect();
                let same = |line: &&Line| {
                    // The shared reader shows what a letter of a symbol font looks like.
                    let mut pairs = line.signs.iter().zip(&signs);
                    pairs.all(|(own, sign)| own == sign || matches!(own, '\u{f000}'..='\u{f0ff}'))
                };
                let line = self.lines.get(&key(&signs));
                let line = line.and_then(|alike| alike.iter().find(same));
                if let Some(line) = line.filter(|line| line.has_look()) {
                    span.text = marked(&span.text, line);
                    found += usize::from(line.body);
                }
            }
        });
        self.found = found;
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
    let codes = [SCRIPT, SHIFT, BOLD, SLANTED, STRUCK, STRUCK_TWICE];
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
            each(record, |code, value| match code {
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
            let look = Look { script, strong };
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

/// The text with marks around the characters of a line that have a look, the blanks not counted.
fn marked(text: &str, line: &Line) -> String {
    let scripts = line.scripts.iter().map(|(place, script)| {
        let marks = script.marks().map(|mark| mark.chars().next());
        (place, marks.map(|mark| mark.unwrap_or_default()))
    });
    let strong = line.strong.iter().zip(STRONG);
    let strong = strong.flat_map(|(places, marks)| places.iter().map(move |place| (place, marks)));
    // Where each mark stands. Those that close come before those that open there.
    let mut marks: Vec<_> = scripts
        .chain(strong)
        .flat_map(|(place, [open, close])| [(place.end, false, close), (place.start, true, open)])
        .collect();
    marks.sort_by_key(|&(at, opens, _)| (at, opens));
    let (mut marks, mut n) = (marks.into_iter().peekable(), 0);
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
