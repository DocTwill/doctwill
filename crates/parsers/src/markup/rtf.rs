//! RTF as paragraphs, headings, lists, notes, links and tables.
mod above;
mod destinations;
mod table;
mod text;
mod unstyled;
use super::Plan;
use crate::mac_pages;
use crate::office::fields;
use crate::services::Session;
use above::Head;
use doctwill_core::{
    Builder, Error, Kind, Limits, Result, Source, invalid, marks,
    scripts::{self, Script},
};
use doctwill_renderers::shows;
use std::{collections::HashSet, ops::Range, rc::Rc};
use table::{Edge, MAX_COLUMNS, Shape, Table};
use text::{
    Font, Look, Run, charset, decode, prose, settle, sign, target, titled, words, words_of,
};
use unstyled::{Lines, Pieces, Shown};

/// Groups inside of each other. Word writes about twenty.
const MAX_DEPTH: usize = 10_000;
/// How deep fields can lie in the code of a button or an equation that shows their results.
const MAX_INNER: usize = 8;
/// Tables inside of each other, the same limit as for other markup.
const MAX_TABLES: usize = 24;
/// Entries of the table of colors. Word writes a few dozen.
const MAX_COLORS: usize = 4_096;

/// Beyond the state stack, count braces and keep the last real group's formatting. A hidden
/// run or a nonprinting destination can still begin here. Only its own closing brace (or the
/// matching switch in that same group) can end it, never a switch in a child.
#[derive(Default)]
struct Flattened {
    used: bool,
    depth: usize,
    skip: Option<usize>,
    hidden: Option<usize>,
    deleted: Option<usize>,
}

impl Flattened {
    fn open(&mut self) {
        self.used = true;
        self.depth += 1;
    }

    fn close(&mut self) {
        for start in [&mut self.skip, &mut self.hidden, &mut self.deleted] {
            if *start == Some(self.depth) {
                *start = None;
            }
        }
        self.depth -= 1;
    }

    fn control(&mut self, word: &str, on: bool, starred: bool) {
        let switch = |start: &mut Option<usize>, on| {
            if on {
                start.get_or_insert(self.depth);
            } else if *start == Some(self.depth) {
                *start = None;
            }
        };
        match word {
            _ if starred || destinations::known(word) => {
                self.skip.get_or_insert(self.depth);
            }
            "v" => switch(&mut self.hidden, on),
            "deleted" => switch(&mut self.deleted, on),
            "plain" => {
                switch(&mut self.hidden, false);
                switch(&mut self.deleted, false);
            }
            _ => {}
        }
    }

    fn concealed(&self) -> bool {
        self.hidden.is_some() || self.deleted.is_some()
    }
}

/// The words in a damaged style sheet: those of the entry that its first paragraph mark ends and
/// all after it.
#[derive(Default)]
struct Misplaced {
    open: bool,
    words: usize,
    /// The last character counted was a blank, or none was.
    blank: bool,
}

impl Misplaced {
    fn count(&mut self, text: &str) {
        for c in text.chars() {
            let blank = c.is_whitespace() || c == ';';
            if !blank && self.blank {
                self.words += 1;
            }
            self.blank = blank;
        }
    }
}

/// Where the text of a group belongs.
#[derive(Clone, Copy, Default, PartialEq)]
enum Place {
    #[default]
    Body,
    Skip,
    /// The ANSI fallback of an upr pair. Only its ud sibling is read.
    Alternate,
    /// A nonprinting destination. Count a group only if it contains text.
    Omitted,
    Concealed,
    Author,
    MathProperty,
    Symbol(usize),
    /// A drawing, of which only the text boxes are read.
    Shape,
    Fonts,
    Styles,
    Colors,
    Info,
    Title,
    /// The printed bullet or number of a list entry.
    Label,
    /// The instruction of a field, and the settings of a form field.
    Instruction,
    Form,
    /// The data of a picture, read only with OCR.
    Picture,
    /// A property of a shape, of which only the name and the value of one
    /// that hides the shape are kept.
    Property,
    Name,
    Value,
}

#[derive(Clone, Copy, Default)]
struct Paragraph {
    style: i32,
    outline: Option<i32>,
    /// The level of a list entry, and the indent of its left edge.
    level: usize,
    indent: i32,
    /// Which list it is in.
    list: i32,
    table: bool,
    nest: usize,
}

/// What ends together with a group.
#[derive(Clone, Copy, Default)]
enum End {
    #[default]
    Nothing,
    Omitted,
    Concealed,
    Field,
    Math,
    Flow(Part),
    Text(&'static str),
    Picture,
    Property,
    Object(usize, usize),
    Styles,
}

/// Text apart from the one around it.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// With the number of the mark in the text, or zero.
    Note(usize),
    Comment,
    /// The lines above a page, or below it
    Margin {
        above: bool,
        pages: Pages,
    },
    Frame,
    /// The table syntax survived, but the shape text destination did not.
    RecoveredTable,
}

/// The pages of a section that a header or a footer is for.
#[derive(Clone, Copy, PartialEq)]
enum Pages {
    /// All, or those on the right
    Most,
    Left,
    First,
}

/// A header or a footer that only some pages show.
struct Side {
    above: bool,
    pages: Pages,
    /// The number of its section
    section: usize,
    /// Its blocks among those above and below all pages
    blocks: Range<usize>,
}

#[derive(Clone, Copy)]
struct State {
    place: Place,
    /// The place of the two versions of a text, of which only one is read.
    both: Place,
    look: Look,
    shown: Shown,
    /// How far the text is moved up, in half points
    shift: i32,
    /// Explicit direct or character-style `\v` / `\v0` override on this group.
    char_hidden: Option<bool>,
    font: i32,
    /// Characters that stand for a Unicode character in old readers.
    skip: usize,
    paragraph: Paragraph,
    /// The row settings of a table inside of a cell.
    nested: bool,
    // The parent shape already has a modern representation, even if hidden.
    has_shape: bool,
    in_object: bool,
    cut_picture: bool,
    single_byte: bool,
    end: End,
}

/// Delimiter, matrix row and equation boundaries. Each can contain
/// further math objects. Property text never prints as another operand.
struct Math {
    child: &'static str,
    marks: [Option<char>; 3],
    started: bool,
}

#[derive(Default)]
struct ShapeProps {
    depth: usize,
    flow_idx: usize,
    frames_start: usize,
    hidden: bool,
    cropped: bool,
    left: Option<i32>,
    right: Option<i32>,
    top: Option<i32>,
    bottom: Option<i32>,
    gtext: Option<String>,
    gtext_off: bool,
    has_textbox: bool,
    /// What somebody wrote about it.
    words: Option<String>,
}

impl ShapeProps {
    fn zero_box(&self) -> bool {
        matches!((self.left, self.right), (Some(l), Some(r)) if r <= l)
            || matches!((self.top, self.bottom), (Some(t), Some(b)) if b <= t)
    }
}

#[derive(Default)]
struct Field {
    instruction: String,
    /// Its code without what is hidden and with what the fields in it show, and where the first of them
    /// stands.
    code: String,
    inner: Option<usize>,
    /// The same of its result, for a field in the code of another one.
    result: Option<String>,
    /// How deep the fields lie whose results are in these texts.
    depth: usize,
    veiled: bool,
    place: Place,
    shown: bool,
    /// The state of a check box or the chosen entry of a list.
    chosen: Option<i32>,
    default: i32,
    entries: Vec<String>,
    /// Where its results lead, once the first of them was met.
    link: Option<Option<usize>>,
}

impl Field {
    /// The name of a field with the number of the page or the count of pages
    fn numbers(&self) -> Option<&'static str> {
        let name = self.instruction.split_whitespace().next()?;
        ["PAGE", "NUMPAGES", "SECTIONPAGES"]
            .into_iter()
            .find(|known| name.eq_ignore_ascii_case(known))
    }
}

#[derive(Default)]
struct PictureBuf {
    bytes: Vec<u8>,
    half: Option<u8>,
    metafile: bool,
    cut: bool,
    hidden: bool,
    words: Option<String>,
}

enum Block {
    Table(Plan),
    /// With OCR (or without OCR for embedded EMF/WMF metafiles), a picture to
    /// read after the paragraph that holds it.
    Picture {
        bytes: Vec<u8>,
        cut: bool,
        /// What somebody wrote about it. Only its sign has these words.
        words: Option<String>,
    },
    Text {
        text: String,
        level: Option<u8>,
        /// The depth of an entry in a list.
        entry: Option<usize>,
    },
}

/// What Word keeps a style of paragraphs for, by its name.
#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    /// The title of the document
    Title,
    /// The title of a table or a picture, or an entry of the contents
    Other,
}

/// A sequence of paragraphs: the body, a note, a header or a text box.
#[derive(Default)]
struct Flow {
    runs: Vec<Run>,
    pieces: Pieces,
    label: String,
    /// The paragraph contains words withheld by \v.
    hidden_words: bool,
    /// Corrections to stored numbers, by list and level in this story.
    skipped: std::collections::HashMap<(i32, usize), Skipped>,
    tables: Vec<Table>,
    blocks: Vec<Block>,
    lines: Lines,
    /// Text boxes anchored in the paragraph being read.
    frames: Vec<Block>,
    /// The indents and levels of the list entries that hold the next one.
    nest: Vec<(i32, usize)>,
    /// A header or footer, or a part of one
    margin: bool,
    /// Whether the paragraph holds the number of its page, and the count of all pages
    numbered: (bool, bool),
}

struct Skipped {
    number: u32,
    count: u32,
    sign: char,
    width: usize,
}

impl Flow {
    /// The cached \listtext may still count an item whose words and paragraph mark
    /// are both hidden. Correct only consecutive decimal labels of the same form.
    /// An explicit restart or a number already adjusted by the writer ends the run.
    fn renumber(&mut self, paragraph: Paragraph, label: &str, hidden: bool) -> Option<String> {
        // RTF list overrides run from 1 through 2000. Bound the map even for broken files.
        if !(1..=2000).contains(&paragraph.list) || (!hidden && self.skipped.is_empty()) {
            return None;
        }
        let key = (paragraph.list, paragraph.level);
        let previous = self.skipped.remove(&key);
        if !crate::office::is_marker(label) {
            return None;
        }
        let (digits, suffix) = label.split_at(label.len() - 1);
        let number = digits.parse::<u32>().ok()?;
        let sign = suffix.chars().next()?;
        let previous = previous.filter(|old| old.sign == sign && number == old.number + 1);
        let count = previous.as_ref().map_or(0, |old| old.count) + u32::from(hidden);
        if count == 0 {
            return None;
        }
        let width = if digits.starts_with('0') {
            digits.len()
        } else {
            previous.map_or(0, |old| old.width)
        };
        self.skipped.insert(
            key,
            Skipped {
                number,
                count,
                sign,
                width,
            },
        );
        (!hidden).then(|| format!("{:0width$}{sign}", number - count))
    }
}

#[derive(Default)]
struct TableEntry {
    id: i32,
    name: String,
    outline: Option<i32>,
    based_on: Option<i32>,
    hidden: Option<bool>,
    is_char: bool,
    seen: bool,
}

#[derive(Clone, Copy, Default)]
struct StyleDef {
    based_on: Option<i32>,
    hidden: Option<bool>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    limits: Limits,
    /// Table cells the document may still hold.
    left: usize,
    /// Bytes of text the document may still hold. A link can repeat a long
    /// target for a few bytes of the file.
    room: usize,
    state: State,
    stack: Vec<State>,
    flat: Flattened,
    starred: bool,
    /// Bytes not yet decoded, because a character can take two.
    raw: Vec<u8>,
    /// Bytes left to skip after a Unicode character.
    shadow: usize,
    /// The first half of a character outside of the basic plane.
    high: Option<u32>,
    page: u16,
    font: i32,
    fonts: std::collections::HashMap<i32, Font>,
    /// The entry of the font or style table being read.
    entry: TableEntry,
    styles: std::collections::HashMap<i32, i32>,
    style_defs: std::collections::HashMap<(bool, i32), StyleDef>,
    /// The styles of paragraphs that Word keeps for a purpose
    purposes: std::collections::HashMap<i32, Purpose>,
    hidden_styles: HashSet<(bool, i32)>,
    visible_styles: HashSet<(bool, i32)>,
    fields: Vec<Field>,
    links: Vec<String>,
    flows: Vec<Flow>,
    /// Whether the text of a paragraph stands in the middle, or at the right. Only the look of cells and
    /// of titles needs it, so it is not part of the state that each group copies.
    aligned: (bool, bool),
    /// Settings of the next cell, and the shape of rows at each depth.
    edge: Edge,
    shapes: Vec<Rc<Shape>>,
    /// A note mark stands before the next note.
    marked: bool,
    marks: usize,
    notes: Vec<Block>,
    // RTF 1.9.1 p. 193: the author and body are sibling destinations.
    author: String,
    comments: Vec<Block>,
    omitted: usize,
    omitted_text: bool,
    misplaced: Misplaced,
    hidden: usize,
    hiding: bool,
    recovered: bool,
    math: Vec<Math>,
    margins: Vec<Block>,
    heads: Vec<Head>,
    sides: Vec<Side>,
    /// The document has other headers on the left than on the right.
    facing: bool,
    /// Whether each section has another header on its first page, and the one that is being read
    first_pages: Vec<bool>,
    first_page: bool,
    /// Nothing was said yet about the section that is being read.
    new_section: bool,
    title: String,
    /// The table of colors, and the entry of it that is being read.
    colors: Vec<Option<[u8; 3]>>,
    color: Option<[u8; 3]>,
    problem: Option<String>,
    /// The picture being read (with OCR, or EMF/WMF metafiles without OCR).
    picture: Option<PictureBuf>,
    /// The name and value of the shape property being read.
    property: (String, String),
    /// Active shape property scopes (for WordArt/Watermark `gtextUNICODE` & `fHidden`).
    shape_props: Vec<ShapeProps>,
    reading: bool,
    /// Track metafile crops for native text, including a fallback after a failed render.
    metafiles: bool,
    /// The document holds a picture.
    pictures: bool,
}

/// Read an RTF file. Text the format hides or has deleted stays out; notes,
/// headers and footers follow the body.
pub(crate) fn rtf(out: &mut Builder, session: &mut Session, bytes: &[u8]) -> Result<()> {
    let start = bytes
        .iter()
        .position(|c| *c == b'{')
        .filter(|at| *at <= 64 && bytes[*at..].starts_with(b"{\\rtf"))
        .ok_or_else(|| invalid("not an RTF file"))?;
    let mut reader = Reader {
        bytes,
        at: start,
        limits: out.limits,
        left: out.limits.max_cells,
        room: out.limits.max_output_bytes,
        state: State {
            place: Place::Body,
            both: Place::Body,
            look: Look::default(),
            shown: Shown::default(),
            shift: 0,
            char_hidden: None,
            font: -1,
            skip: 1,
            paragraph: Paragraph::default(),
            nested: false,
            has_shape: false,
            in_object: false,
            cut_picture: false,
            single_byte: false,
            end: End::Nothing,
        },
        stack: vec![],
        flat: Flattened::default(),
        starred: false,
        raw: vec![],
        shadow: 0,
        high: None,
        page: 1252,
        font: -1,
        fonts: Default::default(),
        entry: TableEntry::default(),
        styles: Default::default(),
        style_defs: Default::default(),
        purposes: Default::default(),
        hidden_styles: Default::default(),
        visible_styles: Default::default(),
        fields: vec![],
        links: vec![],
        flows: vec![Flow::default()],
        aligned: (false, false),
        edge: Edge::default(),
        shapes: vec![Rc::default(); MAX_TABLES + 1],
        marked: false,
        marks: 0,
        notes: vec![],
        author: String::new(),
        comments: vec![],
        omitted: 0,
        omitted_text: false,
        misplaced: Misplaced::default(),
        hidden: 0,
        hiding: false,
        recovered: false,
        math: Vec::new(),
        margins: vec![],
        heads: vec![],
        sides: vec![],
        facing: false,
        first_pages: vec![],
        first_page: false,
        new_section: true,
        title: String::new(),
        colors: vec![],
        color: None,
        problem: None,
        picture: None,
        property: (String::new(), String::new()),
        shape_props: vec![],
        reading: session.media(),
        metafiles: memchr::memmem::find(bytes, b"emfblip").is_some()
            || memchr::memmem::find(bytes, b"wmetafile").is_some(),
        pictures: false,
    };
    if !reader.read()? {
        out.warn("The RTF text ends inside of a group and may be incomplete".into());
    }
    if reader.flat.used {
        out.warn("Deeply nested RTF groups were flattened.".into());
    }
    if let Some(problem) = reader.problem.take() {
        out.warn(problem);
    }
    crate::visibility::left_out(out, "text", reader.hidden);
    if reader.recovered {
        out.warn("Recovered an RTF table inside a drawing with a missing text box marker.".into());
    }
    if reader.omitted > 0 {
        out.warn(format!(
            "Text in {} unsupported RTF destination(s) was omitted.",
            reader.omitted
        ));
    }
    if reader.misplaced.words > 0 {
        out.warn(format!(
            "Left out {} words that stand in a damaged style sheet.",
            reader.misplaced.words
        ));
    }
    let title = reader
        .title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if !title.is_empty() {
        out.field("title", title);
    }
    let body = reader.flows.pop().map(|flow| {
        let mut blocks = flow.blocks;
        flow.lines.settle(&mut blocks, &reader.links);
        blocks
    });
    let mut seen = HashSet::new();
    let idle = reader.idle();
    let mut margins: Vec<_> = reader.margins.into_iter().map(Some).collect();
    for blocks in idle {
        margins[blocks].fill_with(|| None);
    }
    let mut body = above::join(
        body.unwrap_or_default(),
        &mut margins,
        reader.heads,
        &mut seen,
    );
    // The second line of a heading is empty since it joined the first. The blocks were known by number.
    body.retain(|block| !matches!(block, Block::Text { text, .. } if text.is_empty()));
    let margins = margins.into_iter().flatten();
    let parts = [
        body,
        reader.notes,
        reader.comments,
        margins
            .filter(|block| above::is_new(block, &mut seen))
            .collect(),
    ];
    if reader.metafiles {
        let mut cut = HashSet::new();
        for part in &parts {
            for block in part {
                if let Block::Picture {
                    bytes, cut: true, ..
                } = block
                {
                    cut.insert(doctwill_core::sha256(bytes));
                }
            }
        }
        session.cut = Some(Some(cut.into()));
    }
    for part in parts {
        write(out, session, part)?;
    }
    let had_hidden = !session.drawn_hidden.is_empty();
    if reader.metafiles {
        crate::media::drawn_report(out, session);
    }
    // With OCR its pictures were read, and their readings say what they gave.
    if reader.pictures
        && !session.ocr()
        && !had_hidden
        && crate::without_text::silent(&out.doc.content)
    {
        crate::without_text::pictures(out, "the document");
    }
    Ok(())
}

/// Whether a line above or below a page says no more than "Page 3 of 10". `counted` allows the
/// number of all pages.
fn numbers_its_page(text: &str, counted: bool) -> bool {
    let words = text.split(|c: char| !c.is_alphanumeric());
    let words = words.filter(|w| !counted || !w.chars().all(|c| c.is_ascii_digit()));
    crate::office::margins::only_numbers(&words.collect::<Vec<_>>().join(" "))
}

/// The words of a text, whatever its marks and spaces. A text without words stands for itself.
fn same(text: &str) -> String {
    let words = text.split(|c: char| !c.is_alphanumeric());
    let words = words.filter(|w| !w.is_empty()).collect::<Vec<_>>();
    if words.is_empty() {
        return text.trim().to_owned();
    }
    words.join(" ")
}

/// Whether a word says what nothing here reads: borders, widths and margins of cells, fonts of other
/// scripts, languages, spaces, editing sessions. In files from Word these are two of three words, so
/// their first letters tell them before they are compared with all others.
fn idle(word: &[u8]) -> bool {
    let Some((first, rest)) = word.split_first() else {
        return false;
    };
    let has = |start: &[u8]| rest.starts_with(start);
    match first {
        b'a' => matches!(rest, b"f" | b"fs" | b"lang" | b"djustright") || has(b"sp"),
        b'b' => has(b"rdr"),
        // `\clmrg` and `\clvmrg` merge cells, `\clcbpat` and `\clshdng` fill them.
        b'c' => {
            let cell = |of: &u8| b"Nbcfpstw".contains(of);
            let read = matches!(rest, b"lcbpat" | b"lshdng");
            has(b"lver")
                || has(b"l") && rest.get(1).is_some_and(cell) && !read
                || rest == b"harrsid"
        }
        b'f' => matches!(rest, b"cs" | b"i" | b"prq" | b"bidi" | b"aauto"),
        b'i' => rest == b"nsrsid",
        b'l' => has(b"ang") || has(b"tr") || rest == b"in",
        b'p' => rest == b"ararsid",
        b'r' => matches!(rest, b"i" | b"in" | b"sid") || has(b"tl"),
        b's' => matches!(rest, b"a" | b"b" | b"l"),
        b't' => rest == b"x",
        b'w' => has(b"idctl") || has(b"rap"),
        _ => false,
    }
}

/// The text of a heading with its marks.
fn heading_of(level: u8, text: &str) -> String {
    marks::own(&("#".repeat(level.into()) + " ")) + &text.replace('\n', " ")
}

/// What somebody wrote about a picture, unless a program did.
fn described(text: &str) -> Option<String> {
    crate::office::pictures::written(text).then(|| text.to_owned())
}

/// A label that counts, as it stands before its text. The bullet of the second level in Word is the
/// letter o of a font like Courier New.
fn counted(label: &str) -> Option<String> {
    let counts = label != "o" && label.chars().any(char::is_alphanumeric);
    counts.then(|| marks::own(&format!("{label} ")))
}

fn write(out: &mut Builder, session: &mut Session, blocks: Vec<Block>) -> Result<()> {
    // The depth of the list entry above.
    let mut above: Option<usize> = None;
    let mut blocks = blocks.into_iter().peekable();
    while let Some(block) = blocks.next() {
        let (text, level, entry) = match block {
            Block::Table(plan) => {
                plan.emit(out, None)?;
                above = None;
                continue;
            }
            Block::Picture { bytes, words, .. } => {
                let source = Source::Element {
                    element: out.doc.blocks.len() + 1,
                };
                if session.media() {
                    session.handed.words = words;
                    crate::media::embedded(out, session, source.clone(), &bytes)?;
                    session.handed.words = None;
                }
                crate::media::drawn(out, session, source, &bytes)?;
                above = None;
                continue;
            }
            Block::Text { text, level, entry } => (text, level, entry),
        };
        if !out.doc.content.is_empty() {
            out.append(if above.is_some() && entry.is_some() {
                "\n"
            } else {
                "\n\n"
            })?;
        }
        // An entry deeper than one level below the one above would read as code.
        let depth = entry.map(|depth| depth.min(above.map_or(0, |above| above + 1)));
        let is_entry = |block: &Block| matches!(block, Block::Text { entry: Some(_), .. });
        let beside = above.is_some() || blocks.peek().is_some_and(is_entry);
        above = depth;
        let start = out.start_block()?;
        let mut lead = "    ".repeat(depth.unwrap_or(0));
        // Viewers know no other label than a number, and let such lines run together. One that stands
        // alone is like the number of an article, as in Word files.
        let label = marks::leading(&text).filter(|_| depth.is_some() && beside);
        if label.is_some_and(|label| label != "- " && !crate::office::is_marker(label)) {
            lead += "- ";
        }
        let text = marks::own(&lead) + &text;
        let kind = if level.is_some() {
            Kind::Heading
        } else {
            Kind::Text
        };
        let source = Source::Element {
            element: out.doc.blocks.len() + 1,
        };
        out.finish_prose(start, &text, kind, source, level)?;
    }
    Ok(())
}

impl Reader<'_> {
    /// Read all groups. False if the file ends before the last one does.
    fn read(&mut self) -> Result<bool> {
        while let Some(&byte) = self.bytes.get(self.at) {
            self.at += 1;
            match byte {
                b'{' => self.open(),
                b'}' => {
                    self.close()?;
                    if self.stack.is_empty() {
                        break;
                    }
                }
                b'\\' => self.control()?,
                b'\r' | b'\n' | 0 => {}
                _ => {
                    let rest = &self.bytes[self.at - 1..];
                    let end = memchr::memchr3(b'{', b'}', b'\\', rest);
                    let signs = &rest[..end.unwrap_or(rest.len())];
                    self.at += signs.len() - 1;
                    // Ends of lines and zeros say nothing wherever they stand.
                    for line in signs.split(|byte| matches!(byte, b'\r' | b'\n' | 0)) {
                        self.signs(line);
                    }
                }
            }
        }
        let complete = self.stack.is_empty();
        while !self.stack.is_empty() {
            self.close()?;
        }
        self.flush();
        self.paragraph(0)?;
        Ok(complete)
    }

    fn open(&mut self) {
        self.flush();
        self.shadow = 0;
        if self.stack.len() >= MAX_DEPTH {
            self.flat.open();
            return;
        }
        self.stack.push(self.state);
        self.state.end = End::Nothing;
    }

    fn close(&mut self) -> Result<()> {
        self.flush();
        self.shadow = 0;
        self.starred = false;
        if self.flat.depth > 0 {
            self.flat.close();
            return Ok(());
        }
        if self
            .shape_props
            .last()
            .is_some_and(|shape| shape.depth == self.stack.len())
            && let Some(shape) = self.shape_props.pop()
        {
            let hidden = shape.hidden
                || self.state.place == Place::Concealed
                || self.state.look.hidden
                || self.state.look.deleted;
            let mut dropped_frames = false;
            if let Some(flow) = self.flows.get_mut(shape.flow_idx) {
                let start = shape.frames_start.min(flow.frames.len());
                if hidden {
                    if flow.frames.len() > start {
                        flow.frames.truncate(start);
                        dropped_frames = true;
                    }
                } else {
                    let gone = shape.cropped || shape.zero_box();
                    for block in &mut flow.frames[start..] {
                        if let Block::Picture { cut, words, .. } = block {
                            *cut |= gone;
                            if words.is_none() {
                                words.clone_from(&shape.words);
                            }
                        }
                    }
                }
            }
            if let Some(text) = shape.gtext {
                if hidden {
                    if matches!(self.state.end, End::Concealed) {
                        self.omitted_text = true;
                    } else {
                        self.hidden += 1;
                    }
                } else if !shape.gtext_off && !shape.has_textbox {
                    self.room = self.room.checked_sub(text.len()).ok_or(Error::Limit(
                        "max_output_bytes",
                        self.limits.max_output_bytes,
                    ))?;
                    self.flow().frames.push(Block::Text {
                        text,
                        level: None,
                        entry: None,
                    });
                }
            } else if dropped_frames {
                if matches!(self.state.end, End::Concealed) {
                    self.omitted_text = true;
                } else {
                    self.hidden += 1;
                }
            }
        }
        let mut hides = false;
        match self.state.end {
            End::Nothing => {}
            End::Omitted | End::Concealed => {
                if std::mem::take(&mut self.omitted_text) {
                    if matches!(self.state.end, End::Concealed) {
                        self.hidden += 1;
                    } else {
                        self.omitted += 1;
                    }
                }
            }
            End::Property => {
                // A shape with this property is neither displayed nor printed.
                let (name, value) = std::mem::take(&mut self.property);
                let name = name.trim();
                let val = value.trim();
                let is_crop = matches!(
                    name,
                    "cropFromTop" | "cropFromBottom" | "cropFromLeft" | "cropFromRight"
                );
                if let Some(pic) = self.picture.as_mut() {
                    if name == "fHidden" {
                        hides = val.parse::<i64>().is_ok_and(|value| value != 0);
                        if hides {
                            pic.hidden = true;
                        }
                    } else if is_crop && val.parse::<i64>() != Ok(0) {
                        pic.cut = true;
                    } else if name == "wzDescription" {
                        pic.words = described(val);
                    }
                } else if name == "fHidden" {
                    hides = val.parse::<i64>().is_ok_and(|value| value != 0);
                    if hides && let Some(shape) = self.shape_props.last_mut() {
                        shape.hidden = true;
                    }
                } else if is_crop && val.parse::<i64>() != Ok(0) {
                    if let Some(shape) = self.shape_props.last_mut() {
                        shape.cropped = true;
                    }
                } else if name == "wzDescription" {
                    if let Some(shape) = self.shape_props.last_mut() {
                        shape.words = described(val);
                    }
                } else if name == "fGtext" {
                    if val.parse::<i64>().is_ok_and(|value| value == 0)
                        && let Some(shape) = self.shape_props.last_mut()
                    {
                        shape.gtext_off = true;
                    }
                } else if name == "gtextUNICODE"
                    && !val.is_empty()
                    && !val.starts_with('\0')
                    && let Some(shape) = self.shape_props.last_mut()
                {
                    shape.gtext = Some(val.to_owned());
                }
            }
            End::Math => {
                if let Some(math) = self.math.pop()
                    && math.started
                    && let Some(c) = math.marks[2]
                {
                    self.put(c.encode_utf8(&mut [0; 4]));
                }
            }
            End::Text(text) => self.put(text),
            End::Field => self.field(),
            End::Flow(part) => self.leave(part)?,
            End::Picture => {
                if let Some(pic) = self.picture.take().filter(|p| !p.bytes.is_empty())
                    && !pic.hidden
                    && !self.state.look.hidden
                    && !self.state.look.deleted
                    && (self.reading || pic.metafile && crate::pictures::is_metafile(&pic.bytes))
                {
                    self.flow().frames.push(Block::Picture {
                        bytes: pic.bytes,
                        cut: pic.cut,
                        words: pic.words,
                    });
                }
            }
            End::Object(flow_idx, frames_start) => {
                if self.state.cut_picture
                    && let Some(flow) = self.flows.get_mut(flow_idx)
                {
                    let start = frames_start.min(flow.frames.len());
                    for block in &mut flow.frames[start..] {
                        if let Block::Picture { cut, .. } = block {
                            *cut = true;
                        }
                    }
                }
            }
            End::Styles => {
                if !self.entry.name.trim().is_empty() || self.entry.seen {
                    self.define();
                }
                self.resolve_hidden_styles();
            }
        }
        let ended_styles = matches!(self.state.end, End::Styles);
        if self.state.place == Place::Fonts || self.state.place == Place::Styles {
            // An entry can end with its group instead of a semicolon.
            if !self.entry.name.trim().is_empty() || self.entry.seen {
                self.define();
            }
        }
        if let Some(state) = self.stack.pop() {
            self.state = state;
        }
        if ended_styles
            && self.state.char_hidden.is_none()
            && self
                .hidden_styles
                .contains(&(false, self.state.paragraph.style))
        {
            self.state.look.hidden = true;
        }
        // Nothing that follows in a hidden shape shows: its text box neither.
        if hides {
            self.omit(true);
        }
        Ok(())
    }

    fn control(&mut self) -> Result<()> {
        let rest = &self.bytes[self.at..];
        let Some(&first) = rest.first() else {
            return Ok(());
        };
        if !first.is_ascii_alphabetic() {
            self.at += 1;
            match first {
                b'\'' => {
                    let digit = |i: usize| rest.get(i).and_then(|c| char::from(*c).to_digit(16));
                    if let (Some(a), Some(b)) = (digit(1), digit(2)) {
                        self.at += 2;
                        self.signs(&[(a * 16 + b) as u8]);
                    }
                }
                b'\\' | b'{' | b'}' => self.signs(&[first]),
                b'~' => self.sign(" "),
                b'_' => self.sign("-"),
                b'\r' | b'\n' if self.state.place == Place::Body => {
                    self.flush();
                    self.paragraph(self.depth())?;
                }
                b'*' => {
                    // Only the first word of a group names a destination to
                    // skip; some writers put the sign before any word.
                    let before = self.bytes[..self.at - 2]
                        .iter()
                        .rev()
                        .find(|c| !matches!(c, b'\r' | b'\n'));
                    self.starred = before == Some(&b'{');
                }
                // An optional hyphen is no part of its word.
                _ => {}
            }
            return Ok(());
        }
        let length = rest
            .iter()
            .take_while(|c| c.is_ascii_alphabetic())
            .take(32)
            .count();
        let word = &rest[..length];
        let minus = usize::from(rest.get(length) == Some(&b'-'));
        let digits = rest[length + minus..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .take(10)
            .count();
        let mut end = length;
        let mut number = None;
        if digits > 0 {
            let first = length + minus;
            end = first + digits;
            // Ten digits fit.
            let value = |sum: i64, c: &u8| 10 * sum + i64::from(c - b'0');
            let value = rest[first..end].iter().fold(0, value);
            number = Some(if minus > 0 { -value } else { value });
        }
        if rest.get(end) == Some(&b' ') {
            end += 1;
        }
        self.at += end;
        // Two of three words end here. They only end the text before them.
        let usual = !self.starred && self.flat.depth == 0 && self.state.place != Place::Alternate;
        if usual && idle(word) {
            self.flush();
            self.shadow = 0;
            self.high = None;
            return Ok(());
        }
        let word = std::str::from_utf8(word).map_err(invalid)?;
        let number = number.map(|n| n.clamp(i32::MIN.into(), i32::MAX.into()) as i32);
        let start = self.at - end - 1;
        let first = self.bytes[..start]
            .iter()
            .rev()
            .find(|&&b| !matches!(b, b'\r' | b'\n'))
            == Some(&b'{');
        self.word(word, number, first)
    }

    /// One byte of text.
    /// Signs that stand for themselves.
    fn signs(&mut self, signs: &[u8]) {
        if self.flat.skip.is_some() || self.state.place == Place::Picture && self.flat.concealed() {
            return;
        }
        // Those for old readers behind a sign in Unicode.
        let shadow = self.shadow.min(signs.len());
        self.shadow -= shadow;
        let signs = &signs[shadow..];
        match self.state.place {
            Place::Omitted | Place::Concealed => {
                self.omitted_text |= !signs.iter().all(u8::is_ascii_whitespace);
            }
            Place::Picture => {
                // Two hexadecimal digits a byte, up to the media limit.
                let room = self.limits.max_media_bytes;
                let reading = self.reading;
                let Some(pic) = self.picture.as_mut().filter(|pic| reading || pic.metafile) else {
                    return;
                };
                let digits = signs
                    .iter()
                    .filter_map(|sign| char::from(*sign).to_digit(16));
                for digit in digits {
                    match pic.half.take() {
                        Some(high) if pic.bytes.len() < room => {
                            pic.bytes.push(high << 4 | digit as u8);
                        }
                        Some(_) => {}
                        None => pic.half = Some(digit as u8),
                    }
                }
            }
            Place::Skip | Place::Alternate | Place::Shape | Place::Info | Place::Property => {}
            _ => self.raw.extend_from_slice(signs),
        }
    }

    /// A character with a name of its own.
    fn sign(&mut self, text: &str) {
        if self.shadow > 0 {
            self.shadow -= 1;
            return;
        }
        self.flush();
        self.put(text);
    }

    /// Decode the bytes since the last control word.
    fn flush(&mut self) {
        if self.raw.is_empty() {
            return;
        }
        let mut raw = std::mem::take(&mut self.raw);
        self.text(&raw);
        // The next text takes the same room.
        raw.clear();
        self.raw = raw;
    }

    fn text(&mut self, raw: &[u8]) {
        self.high = None;
        let font = match self.state.place {
            Place::Fonts => self.fonts.get(&self.entry.id),
            _ => self.fonts.get(&self.state.font),
        };
        if matches!(self.state.place, Place::Body | Place::Label)
            && let Some(signs) = font.and_then(Font::signs)
        {
            let text: String = raw.iter().map(|byte| sign(signs, *byte)).collect();
            return self.put(&text);
        }
        if raw.is_ascii() {
            return self.put(std::str::from_utf8(raw).unwrap_or_default());
        }
        let page = font.and_then(|font| font.page).unwrap_or(self.page);
        let (mut text, problem) = decode(page, raw);
        // The associated-font controls loch and hich explicitly mark
        // single-byte text. If a double-byte font cannot decode the
        // bytes, retain the file's ANSI text and report the contradiction.
        if problem.is_some()
            && self.state.single_byte
            && (matches!(page, 932 | 936 | 949 | 950 | 1361) || mac_pages::wide(page).is_some())
            && let (fallback, None) = decode(self.page, raw)
        {
            text = fallback;
        }
        // The bullets of a list often use a sign that no code page holds.
        if let Some(problem) = problem.filter(|_| self.state.place == Place::Body) {
            self.problem.get_or_insert(problem);
        }
        self.put(&text);
    }

    fn flow(&mut self) -> &mut Flow {
        self.flows.last_mut().expect("the body is always open")
    }

    /// Text in its place.
    fn put(&mut self, text: &str) {
        if self.flat.skip.is_some() {
            return;
        }
        let State {
            look, shown, shift, ..
        } = self.state;
        match self.state.place {
            Place::Omitted | Place::Concealed => self.omitted_text |= !text.trim().is_empty(),
            _ if self.flat.concealed()
                || self.state.place == Place::Body && (look.hidden || look.deleted) =>
            {
                if self.state.place == Place::Body && look.hidden && !text.trim().is_empty() {
                    self.flow().hidden_words = true;
                }
                if !self.hiding && !text.trim().is_empty() {
                    self.hidden += 1;
                    self.hiding = true;
                }
            }
            Place::MathProperty => {}
            Place::Symbol(slot) => {
                if let Some(math) = self.math.last_mut() {
                    math.marks[slot] = text.chars().next().filter(|c| !c.is_control());
                }
            }
            Place::Author => self.author.push_str(text),
            Place::Body => {
                self.hiding = false;
                if self.flows.len() == 1 && !text.trim().is_empty() {
                    // An orphan author must not attach to a later comment.
                    self.author.clear();
                }
                if let Some(field) = self.fields.last_mut() {
                    field.shown = true;
                }
                let size = i32::try_from(shown.size).unwrap_or(i32::MAX);
                let look = match shift {
                    0 => look,
                    _ if look.script.is_some() => look,
                    _ => Look {
                        moved: scripts::moved(shift, size),
                        ..look
                    },
                };
                let flow = self.flow();
                flow.pieces.add(text.len(), Some(shown));
                match flow.runs.last_mut() {
                    Some(run) if run.look == look => run.text.push_str(text),
                    _ => flow.runs.push(Run {
                        text: text.to_owned(),
                        look,
                    }),
                }
            }
            Place::Label if look.hidden || look.deleted => {}
            Place::Label => self.flow().label.push_str(text),
            Place::Title => self.title.push_str(text),
            Place::Instruction => {
                if let Some(field) = self.fields.last_mut() {
                    field.instruction.push_str(text);
                    if look.hidden || look.deleted {
                        field.veiled |= !text.trim().is_empty();
                    } else {
                        field
                            .result
                            .as_mut()
                            .unwrap_or(&mut field.code)
                            .push_str(text);
                    }
                }
            }
            Place::Form => {
                if let Some(field) = self.fields.last_mut() {
                    field.entries.push(text.to_owned());
                }
            }
            Place::Fonts | Place::Styles => {
                if self.state.place == Place::Styles && self.misplaced.open {
                    self.misplaced.count(text);
                }
                let mut parts = text.split(';');
                self.entry.name.push_str(parts.next().unwrap_or_default());
                for part in parts {
                    self.define();
                    self.entry.name.push_str(part);
                }
            }
            // Writers put the properties of a shape before its text box.
            Place::Name | Place::Value => {
                let (kept, limit) = match self.state.place {
                    Place::Name => (&mut self.property.0, 32),
                    _ => {
                        let limit = if self.property.0.trim() == "gtextUNICODE" {
                            4096
                        } else {
                            32
                        };
                        (&mut self.property.1, limit)
                    }
                };
                if kept.len() + text.len() > limit {
                    // Longer than a name or value that hides a shape: it
                    // matches none.
                    kept.clear();
                    kept.push('\0');
                } else {
                    kept.push_str(text);
                }
            }
            Place::Colors => {
                let room = MAX_COLORS.saturating_sub(self.colors.len());
                for _ in text.matches(';').take(room) {
                    self.colors.push(self.color.take());
                }
            }
            Place::Skip
            | Place::Alternate
            | Place::Shape
            | Place::Info
            | Place::Picture
            | Place::Property => {}
        }
    }

    /// End an entry of the font or style table.
    fn define(&mut self) {
        let entry = std::mem::take(&mut self.entry);
        if self.state.place == Place::Fonts {
            self.fonts.entry(entry.id).or_default().name = entry.name.trim().to_owned();
            return;
        }
        let name = entry.name.trim().to_ascii_lowercase();
        if entry.seen || !name.is_empty() {
            self.style_defs.insert(
                (entry.is_char, entry.id),
                StyleDef {
                    based_on: entry.based_on,
                    hidden: entry.hidden,
                },
            );
        }
        if entry.is_char {
            return;
        }
        let purpose = match name.as_str() {
            "title" => Some(Purpose::Title),
            "caption" | "table of figures" => Some(Purpose::Other),
            _ if name.starts_with("toc ") => Some(Purpose::Other),
            _ => None,
        };
        self.purposes
            .extend(purpose.map(|purpose| (entry.id, purpose)));
        let level = name
            .strip_prefix("heading ")
            .and_then(|n| n.split([' ', ',']).next()?.parse::<i32>().ok());
        if let Some(level) = level.map(|n| n - 1).or(entry.outline) {
            self.styles.insert(entry.id, level);
        }
    }

    /// Resolve `\v` / `\v0` across `\sbasedon` style chains after `\stylesheet` closes.
    fn resolve_hidden_styles(&mut self) {
        self.hidden_styles.clear();
        self.visible_styles.clear();
        for &(is_char, id) in self.style_defs.keys() {
            let mut next = Some((is_char, id));
            let mut hidden = None;
            for _ in 0..32 {
                let Some((kind, key)) = next else {
                    break;
                };
                let Some((resolved_kind, def)) = self
                    .style_defs
                    .get(&(kind, key))
                    .map(|d| (kind, d))
                    .or_else(|| {
                        kind.then(|| self.style_defs.get(&(false, key)).map(|d| (false, d)))
                            .flatten()
                    })
                else {
                    break;
                };
                if def.hidden.is_some() {
                    hidden = def.hidden;
                    break;
                }
                next = def
                    .based_on
                    .filter(|&parent| parent != key)
                    .map(|parent| (resolved_kind, parent));
            }
            match hidden {
                Some(true) => {
                    self.hidden_styles.insert((is_char, id));
                }
                Some(false) => {
                    self.visible_styles.insert((is_char, id));
                }
                None => {}
            }
        }
    }

    /// Depth of the paragraph in tables.
    fn depth(&self) -> usize {
        let paragraph = &self.state.paragraph;
        paragraph
            .nest
            .max(usize::from(paragraph.table))
            .min(MAX_TABLES)
    }

    fn word(&mut self, word: &str, number: Option<i32>, first: bool) -> Result<()> {
        let starred = std::mem::take(&mut self.starred);
        // The sign for old readers can be a word.
        let text = match word {
            "tab" => "\t",
            // Tabs that stand at an edge or in the middle of the page, whatever its width.
            "pmartabql" | "pmartabqc" | "pmartabqr" => "\t",
            "pindtabql" | "pindtabqc" | "pindtabqr" => "\t",
            "emdash" => "—",
            "endash" => "–",
            "bullet" => "•",
            "lquote" => "‘",
            "rquote" => "’",
            "ldblquote" => "“",
            "rdblquote" => "”",
            "emspace" | "enspace" | "qmspace" => " ",
            "line" | "lbr" => "\n",
            _ => "",
        };
        if !text.is_empty() {
            self.sign(text);
            return Ok(());
        }
        self.flush();
        if word != "u" {
            self.shadow = 0;
            self.high = None;
        }
        let value = number.unwrap_or(0);
        // The lexer must still consume binary payloads (which can contain braces), Unicode
        // escapes and their fallbacks. Never open a field, flow or other state without a place
        // on the stack to close it.
        if self.flat.depth > 0 && !matches!(word, "bin" | "u") {
            let theme = first && matches!(word, "themedata" | "colorschememapping");
            self.flat.control(word, number != Some(0), starred || theme);
            if matches!(word, "par" | "sect" | "page")
                && self.state.place == Place::Body
                && self.flat.skip.is_none()
                && !self.flat.concealed()
            {
                self.paragraph(self.depth())?;
            }
            return Ok(());
        }
        match word {
            // Binary data and skipped characters count in every place.
            "bin" => {
                let skip = usize::try_from(value).unwrap_or(0);
                let end = self.at.saturating_add(skip).min(self.bytes.len());
                if self.state.place == Place::Picture
                    && self.flat.skip.is_none()
                    && !self.flat.concealed()
                {
                    let room = self.limits.max_media_bytes;
                    if let Some(pic) = self.picture.as_mut()
                        && (self.reading || pic.metafile)
                    {
                        let take = (end - self.at).min(room.saturating_sub(pic.bytes.len()));
                        pic.bytes
                            .extend_from_slice(&self.bytes[self.at..self.at + take]);
                    }
                }
                self.at = end;
                return Ok(());
            }
            "u" => {
                self.unicode(value);
                return Ok(());
            }
            "uc" => {
                self.state.skip = value.clamp(0, 16) as usize;
                return Ok(());
            }
            _ => {}
        }
        // A nested group cannot reopen a skipped destination. In
        // particular a stray ud or fldrslt must not reveal its text.
        if self.state.place == Place::Skip {
            self.pictures |= word == "pict";
            return Ok(());
        }
        if self.state.place == Place::Alternate {
            self.state.place = if word == "ud" {
                self.state.both
            } else {
                Place::Skip
            };
            return Ok(());
        }
        if matches!(self.state.place, Place::Omitted | Place::Concealed) {
            if word == "sp"
                && self.state.place == Place::Concealed
                && self.shape_props.last().is_some_and(|shape| shape.hidden)
            {
                self.state.end = End::Property;
                self.state.place = Place::Property;
                return Ok(());
            }
            if matches!(
                word,
                "pict" | "objdata" | "nonshppict" | "shppict" | "sp" | "shprslt"
            ) {
                self.state.place = Place::Skip;
            }
            return Ok(());
        }
        // RTF 1.9.1 pp. 9–10, 167: a shape property is a group
        // beginning with sp and containing sn and sv. A stray formatting
        // control in prose must not discard the rest of the enclosing group.
        if word == "sp" && !first && !starred {
            return Ok(());
        }
        // Table Definitions (pp. 93–94) and shptxt (p. 167): the only
        // place for a table in a shape is its text box. If its opening
        // control was damaged, keep only rows and cells proven by the
        // table parser, never arbitrary property text or picture data.
        if word == "trowd" && self.state.place == Place::Shape {
            if self.state.look.hidden || self.state.look.deleted {
                self.omit(true);
                return Ok(());
            }
            self.enter(Part::RecoveredTable);
        }
        // A transfer can lose the optional-destination marker of the
        // theme. Its named group still contains encoded package data.
        if (first || starred) && matches!(word, "themedata" | "colorschememapping") {
            self.state.place = Place::Skip;
            return Ok(());
        }
        if self.destination(word) {
            return Ok(());
        }
        if self.state.place == Place::Styles && word == "cs" {
            self.entry.id = value;
            self.entry.is_char = true;
            self.entry.seen = true;
            return Ok(());
        }
        if starred {
            if self.state.place == Place::Body && !destinations::known(word) {
                self.omit(self.state.look.deleted || self.state.look.hidden);
            } else {
                self.state.place = Place::Skip;
            }
            return Ok(());
        }
        let on = number != Some(0);
        let place = self.state.place;
        match (place, word) {
            (_, "ansicpg") if value > 0 => self.page = value.min(65535) as u16,
            (_, "pc") => self.page = 437,
            (_, "pca") => self.page = 850,
            (_, "mac") => self.page = 10000,
            (_, "deff") => {
                self.font = value;
                self.state.font = value;
            }
            (Place::Picture, "emfblip" | "wmetafile") => {
                if let Some(pic) = self.picture.as_mut() {
                    pic.metafile = true;
                }
            }
            (Place::Picture, "piccropt" | "piccropb" | "piccropl" | "piccropr") if value != 0 => {
                if let Some(pic) = self.picture.as_mut() {
                    pic.cut = true;
                }
            }
            (
                Place::Picture,
                "picw" | "pich" | "picwgoal" | "pichgoal" | "picscalex" | "picscaley",
            ) if value <= 0 => {
                if let Some(pic) = self.picture.as_mut() {
                    pic.cut = true;
                }
            }
            (Place::Body, "objcropt" | "objcropb" | "objcropl" | "objcropr")
                if self.state.in_object && value != 0 =>
            {
                self.state.cut_picture = true;
            }
            (Place::Body, "objw" | "objh" | "objscalex" | "objscaley")
                if self.state.in_object && value <= 0 =>
            {
                self.state.cut_picture = true;
            }
            (Place::Shape | Place::Body, "shpleft" | "shpright" | "shptop" | "shpbottom") => {
                if let Some(shape) = self.shape_props.last_mut()
                    && (place == Place::Shape || shape.depth == self.stack.len())
                {
                    match word {
                        "shpleft" => shape.left = Some(value),
                        "shpright" => shape.right = Some(value),
                        "shptop" => shape.top = Some(value),
                        _ => shape.bottom = Some(value),
                    }
                }
            }
            (Place::Fonts, "f") => self.entry.id = value,
            (Place::Fonts, "fcharset") => {
                self.fonts.entry(self.entry.id).or_default().page = charset(value);
            }
            (Place::Fonts, "cpg") if value > 0 => {
                self.fonts.entry(self.entry.id).or_default().page = Some(value.min(65535) as u16);
            }
            (Place::Styles, "s") => {
                self.entry.id = value;
                self.entry.is_char = false;
                self.entry.seen = true;
            }
            (Place::Styles, "sbasedon") => {
                self.entry.based_on = number;
                self.entry.seen = true;
            }
            (Place::Styles, "v") => {
                self.entry.hidden = Some(on);
                self.entry.seen = true;
            }
            (Place::Styles, "plain") => {
                self.entry.hidden = None;
            }
            // A style sheet holds the formatting and the name of each style (RTF 1.9.1, Style
            // Sheet), never a paragraph mark: from one on, its text is the body of a damaged file,
            // left out with the entry that the mark ends.
            (Place::Styles, "par") => {
                if !self.misplaced.open {
                    self.misplaced.open = true;
                    self.misplaced.blank = true;
                    let entry = std::mem::take(&mut self.entry.name);
                    self.misplaced.count(&entry);
                }
                self.misplaced.blank = true;
            }
            (Place::Styles, "outlinelevel") => {
                self.entry.outline = number;
                self.entry.seen = true;
            }
            (Place::Form, "ffres") => {
                if let Some(field) = self.fields.last_mut() {
                    field.chosen = number.filter(|n| *n != 25);
                }
            }
            (Place::Form, "ffdefres") => {
                if let Some(field) = self.fields.last_mut() {
                    field.default = value;
                }
            }
            (_, "loch" | "hich") => self.state.single_byte = true,
            (_, "dbch") => self.state.single_byte = false,
            (_, "f") => self.state.font = value,
            (_, "b") => self.state.look.bold = on,
            (_, "i") => self.state.look.italic = on,
            (_, "strike" | "striked") => self.state.look.strike = on,
            (_, "fs") => self.state.shown.size = u32::try_from(value).unwrap_or(0),
            (_, "caps") => self.state.shown.capitals = on,
            (_, "ulnone") => self.state.shown.underlined = false,
            // `\ulc` is the color of the line.
            (_, _) if word.starts_with("ul") && word != "ulc" => self.state.shown.underlined = on,
            (_, "cf") => {
                let color = usize::try_from(value)
                    .ok()
                    .and_then(|at| self.colors.get(at));
                self.state.shown.color = color.copied().flatten();
            }
            (Place::Colors, "red" | "green" | "blue") => {
                let [red, green, blue] = self.color.get_or_insert_default();
                let part = match word {
                    "red" => red,
                    "green" => green,
                    _ => blue,
                };
                *part = value.clamp(0, 255) as u8;
            }
            (_, "v") => {
                self.state.char_hidden = Some(on);
                self.state.look.hidden = on;
            }
            (_, "cs") => {
                if self.hidden_styles.contains(&(true, value)) {
                    self.state.char_hidden = Some(true);
                    self.state.look.hidden = true;
                } else if self.visible_styles.contains(&(true, value)) {
                    self.state.char_hidden = Some(false);
                    self.state.look.hidden = false;
                }
            }
            (_, "deleted") => self.state.look.deleted = on,
            (_, "super") => self.state.look.script = on.then_some(Script::Raised),
            (_, "sub") => self.state.look.script = on.then_some(Script::Lowered),
            (_, "nosupersub") => self.state.look.script = None,
            (_, "up") => self.state.shift = number.unwrap_or(6),
            (_, "dn") => self.state.shift = number.unwrap_or(6).saturating_neg(),
            (_, "plain") => {
                // The link of a field result is no character format.
                self.state.char_hidden = None;
                self.state.look = Look {
                    link: self.state.look.link,
                    hidden: self
                        .hidden_styles
                        .contains(&(false, self.state.paragraph.style)),
                    ..Look::default()
                };
                self.state.shown = Shown::default();
                self.state.shift = 0;
                self.state.font = self.font;
                self.state.single_byte = false;
            }
            (Place::Body, _) => self.body(word, number)?,
            _ => {}
        }
        Ok(())
    }

    /// Words about paragraphs and tables, which only text of the body has.
    fn body(&mut self, word: &str, number: Option<i32>) -> Result<()> {
        let value = number.unwrap_or(0);
        match word {
            "pard" => {
                self.state.paragraph = Paragraph::default();
                self.aligned = (false, false);
                if self.state.char_hidden.is_none() {
                    self.state.look.hidden = self.hidden_styles.contains(&(false, 0));
                }
            }
            "s" => {
                self.state.paragraph.style = value;
                if self.state.char_hidden.is_none() {
                    self.state.look.hidden = self.hidden_styles.contains(&(false, value));
                }
            }
            "outlinelevel" => self.state.paragraph.outline = number,
            "ilvl" => self.state.paragraph.level = value.clamp(0, 8) as usize,
            "li" => self.state.paragraph.indent = value,
            "ls" => self.state.paragraph.list = value,
            "intbl" => self.state.paragraph.table = true,
            "itap" => {
                let next = value.clamp(0, MAX_TABLES as i32) as usize;
                let before = self.depth();
                let after = next
                    .max(usize::from(self.state.paragraph.table))
                    .min(MAX_TABLES);
                if before > 0 && after != before && !self.flow().runs.is_empty() {
                    self.paragraph(before)?;
                }
                self.state.paragraph.nest = next;
            }
            "par" | "sect" | "page" => {
                if self.flows.len() == 1 {
                    self.author.clear();
                }
                self.paragraph(self.depth())?;
                if word == "sect" && self.flows.len() == 1 {
                    self.first_pages.push(self.first_page);
                    self.new_section = true;
                }
            }
            "facingp" => self.facing = true,
            "titlepg" => (self.first_page, self.new_section) = (true, false),
            // Word also writes this behind a field, and inside of a header, where it says less.
            "sectd" if self.new_section && self.flows.len() == 1 => {
                (self.first_page, self.new_section) = (false, false);
            }
            "cell" => self.cell(1)?,
            "nestcell" => self.cell(self.depth().max(2))?,
            "row" => self.row(1)?,
            "nestrow" => self.row(self.depth().max(2))?,
            "chftn" => self.marked = self.flows.len() == 1,
            "chpgn" => self.flow().numbered.0 = true,
            "trowd" => {
                *self.shape() = Rc::default();
                self.edge = Edge::default();
            }
            // A row that was read shares its settings, so this can copy them.
            "trhdr" if !self.shape().header => Rc::make_mut(self.shape()).header = true,
            "clmrg" => self.edge.left = true,
            "clvmrg" => self.edge.above = true,
            "cellx" => {
                let edge = Edge {
                    right: value,
                    ..self.edge
                };
                let shape = self.shape();
                // Without `\trowd`, edges after a row are those of the next.
                if Rc::strong_count(shape) > 1 {
                    *shape = Rc::new(Shape {
                        header: shape.header,
                        ..Shape::default()
                    });
                }
                let shape = Rc::make_mut(shape);
                if shape.edges.len() < MAX_COLUMNS {
                    shape.edges.push(edge);
                }
                self.edge = Edge::default();
            }
            "ql" | "qj" => self.aligned = (false, false),
            "qc" => self.aligned = (true, false),
            "qr" => self.aligned = (false, true),
            "clcbpat" => self.edge.fill[0] = value,
            "clshdng" => self.edge.fill[1] = value,
            _ => {}
        }
        Ok(())
    }

    fn omit(&mut self, hidden: bool) {
        (self.state.place, self.state.end) = if hidden {
            (Place::Concealed, End::Concealed)
        } else {
            (Place::Omitted, End::Omitted)
        };
        self.omitted_text = false;
    }

    /// Words that send the text of their group to a place of its own.
    fn destination(&mut self, word: &str) -> bool {
        let place = self.state.place;
        let body = place == Place::Body;
        // Without OCR pictures are not read, but a document of pictures says so.
        self.pictures |= word == "pict";
        if body && let Some(math) = self.math.last_mut().filter(|m| m.child == word) {
            let separator = math.marks[usize::from(math.started)];
            math.started = true;
            if let Some(c) = separator {
                self.put(c.encode_utf8(&mut [0; 4]));
            }
        }
        let next = match word {
            // With OCR, a picture in the text is read. Its copy for old
            // readers, in `nonshppict`, is left out below, and so is a
            // picture in hidden (`\v`) or deleted text.
            "shppict" if self.reading || self.metafiles => return true,
            // A picture that floats beside the text is a property of its shape.
            "pict"
                if (self.reading || self.metafiles)
                    && self.picture.is_none()
                    && (matches!(place, Place::Body | Place::Shape)
                        || self.reading
                            && place == Place::Value
                            && self.property.0.trim() == "pib")
                    && !self.state.look.hidden
                    && !self.state.look.deleted =>
            {
                self.state.end = End::Picture;
                self.picture = Some(PictureBuf {
                    cut: self.state.cut_picture,
                    ..PictureBuf::default()
                });
                Place::Picture
            }
            "picprop" if place == Place::Picture => Place::Shape,
            "sp" if place == Place::Shape => {
                self.state.end = End::Property;
                Place::Property
            }
            "sn" if place == Place::Property => Place::Name,
            "sv" if place == Place::Property => Place::Value,
            // The annotation anchor can be hidden and can stand inside
            // a word. Read the separate story only once, at the end like
            // a Word comment. The reference and range ids print nothing.
            "atnid" if body && self.flows.len() == 1 => {
                self.author.clear();
                Place::Skip
            }
            "atnauthor" if body && self.flows.len() == 1 && !self.state.look.deleted => {
                self.author.clear();
                Place::Author
            }
            "annotation" if body => {
                if self.flows.len() == 1 && !self.state.look.deleted {
                    let hidden = self.state.look.hidden;
                    self.enter(Part::Comment);
                    // Word hides the anchor with v, then resets the
                    // comment's formatting with plain.
                    self.state.look.hidden = hidden;
                } else {
                    if self.flows.len() == 1 {
                        self.author.clear();
                    }
                    self.omit(self.state.look.deleted || self.state.look.hidden);
                }
                return true;
            }
            "atnid" | "atnauthor" | "atnref" | "atntime" | "atndate" | "atnparent" | "atnicn"
            | "atrfstart" | "atrfend" | "bkmkstart" | "bkmkend" => Place::Skip,
            // The object payload stays opaque. The cached result is
            // ordinary RTF. A background contains a shape, whose text
            // and pictures take the usual visibility checks.
            "object" if body => {
                self.state.in_object = true;
                self.state.end = End::Object(self.flows.len() - 1, self.flow().frames.len());
                place
            }
            "result" | "background" if body => place,
            "objclass" | "objname" | "objalias" | "objsect" | "objtime" | "tcn" | "shppict" => {
                Place::Skip
            }
            "shp" if body || place == Place::Shape => {
                self.state.has_shape = false;
                if self
                    .shape_props
                    .last()
                    .is_none_or(|shape| shape.depth < self.stack.len())
                {
                    let flow_idx = self.flows.len() - 1;
                    let frames_start = self.flows[flow_idx].frames.len();
                    self.shape_props.push(ShapeProps {
                        depth: self.stack.len(),
                        flow_idx,
                        frames_start,
                        ..ShapeProps::default()
                    });
                }
                place
            }
            "shprslt" if body && !self.state.has_shape => {
                // A legacy result is a fallback only when there was no
                // modern shape, never a second copy of a hidden one.
                if self.state.look.hidden || self.state.look.deleted {
                    self.omit(true);
                } else {
                    self.enter(Part::Frame);
                }
                return true;
            }
            "fonttbl" => Place::Fonts,
            "stylesheet" => {
                self.state.end = End::Styles;
                Place::Styles
            }
            "info" => Place::Info,
            "title" if place == Place::Info => Place::Title,
            "colortbl" => Place::Colors,
            "filetbl" | "revtbl" | "pict" | "nonshppict" | "nonesttables" | "shprslt" | "sp"
            | "objdata" | "pn" | "xe" | "tc" | "ftnsep" | "ftnsepc" | "aftnsep" | "aftnsepc"
            | "ftncn" | "aftncn" | "listtable" | "listoverridetable" | "list" | "listlevel"
            | "leveltext" | "levelnumbers" | "listname" | "listoverride" | "lfolevel" => {
                Place::Skip
            }
            "listtext" | "pntext" if body => {
                self.flow().label.clear();
                Place::Label
            }
            // A group of shapes contains another set of shape
            // instructions, each with its own visibility properties.
            "shpinst" | "shpgrp" | "do" if body || place == Place::Shape => {
                if word == "shpinst"
                    && let Some(shape) = self.stack.last_mut()
                {
                    shape.has_shape = true;
                }
                if self
                    .shape_props
                    .last()
                    .is_none_or(|shape| shape.depth < self.stack.len())
                {
                    let flow_idx = self.flows.len() - 1;
                    let frames_start = self.flows[flow_idx].frames.len();
                    self.shape_props.push(ShapeProps {
                        depth: self.stack.len(),
                        flow_idx,
                        frames_start,
                        ..ShapeProps::default()
                    });
                }
                Place::Shape
            }
            "shptxt" | "dptxbxtext" => {
                if place == Place::Shape {
                    if let Some(shape) = self.shape_props.last_mut() {
                        shape.has_textbox = true;
                    }
                    if self.state.look.hidden || self.state.look.deleted {
                        self.omit(self.state.look.deleted || self.state.look.hidden);
                    } else {
                        self.enter(Part::Frame);
                    }
                }
                return true;
            }
            "header" | "headerl" | "headerr" | "headerf" | "footer" | "footerl" | "footerr"
            | "footerf" => {
                if body {
                    let above = word.starts_with("header");
                    let pages = match word.as_bytes().last() {
                        Some(b'l') => Pages::Left,
                        Some(b'f') => Pages::First,
                        _ => Pages::Most,
                    };
                    self.enter(Part::Margin { above, pages });
                } else {
                    self.state.place = Place::Skip;
                }
                return true;
            }
            "footnote" => {
                let look = self.state.look;
                if body && !look.hidden && !look.deleted {
                    let mark = if std::mem::take(&mut self.marked) {
                        self.marks += 1;
                        let text = marks::own(&format!("[^{}]", self.marks));
                        self.flow().pieces.add(text.len(), None);
                        self.flow().runs.push(Run {
                            text,
                            look: Look::default(),
                        });
                        self.marks
                    } else {
                        0
                    };
                    self.enter(Part::Note(mark));
                } else if body {
                    self.omit(self.state.look.deleted || self.state.look.hidden);
                } else {
                    self.state.place = Place::Skip;
                }
                return true;
            }
            "field" => {
                self.state.end = End::Field;
                if place == Place::Instruction
                    && let Some(outer) = self.fields.last_mut()
                    && outer.result.is_none()
                {
                    outer.inner.get_or_insert(outer.code.len());
                }
                self.fields.push(Field {
                    place,
                    ..Field::default()
                });
                return true;
            }
            "fldinst" if !self.fields.is_empty() => Place::Instruction,
            "formfield" if place == Place::Instruction => Place::Form,
            "ffname" | "ffhelptext" | "ffstattext" | "ffdeftext" | "ffformat" | "ffentrymcr"
            | "ffexitmcr" | "datafield" => Place::Skip,
            "ffl" if place == Place::Form => Place::Form,
            "fldrslt" => {
                let Some(field) = self.fields.last_mut() else {
                    return true;
                };
                let margin = self.flows.last().is_some_and(|flow| flow.margin);
                if field.place == Place::Body && margin && field.numbers() == Some("PAGE") {
                    // It is the number of the page that was laid out last.
                    self.state.place = Place::Skip;
                    return true;
                }
                if field.place == Place::Body {
                    let links = &mut self.links;
                    let link = *field.link.get_or_insert_with(|| {
                        links.push(target(&field.instruction)?);
                        Some(links.len() - 1)
                    });
                    self.state.look.link = link.or(self.state.look.link);
                } else {
                    field.result.get_or_insert_default();
                }
                field.place
            }
            // Text twice, for old readers and in Unicode.
            "upr" => {
                self.state.both = place;
                Place::Alternate
            }
            "nesttableprops" => {
                self.state.nested = true;
                place
            }
            // Mathematics, pp. 115–118: mr holds ordinary RTF runs
            // within moMath. The property values and fallback image are
            // not a second equation. pntext and listtext are read above.
            // Delimiter defaults and separators are specified on
            // pp. 121, 123 and 128. Preserve blank explicit delimiters.
            "md" | "mmr" | "mm" | "meqArr" | "moMathPara" if body => {
                let (child, marks) = match word {
                    "md" => ("me", [Some('('), Some('|'), Some(')')]),
                    "mm" => ("mmr", [None, Some(' '), None]),
                    "mmr" => ("me", [Some('['), Some(' '), Some(']')]),
                    "meqArr" => ("me", [None, Some('\n'), None]),
                    _ => ("moMath", [None, Some('\n'), None]),
                };
                self.math.push(Math {
                    child,
                    marks,
                    started: false,
                });
                self.state.end = End::Math;
                place
            }
            "mdPr" if body => Place::MathProperty,
            "mbegChr" | "msepChr" | "mendChr" if place == Place::MathProperty => {
                let slot = match word {
                    "mbegChr" => 0,
                    "msepChr" => 1,
                    _ => 2,
                };
                if let Some(math) = self.math.last_mut() {
                    math.marks[slot] = None;
                }
                Place::Symbol(slot)
            }
            "mmath" | "moMath" | "mr" | "me" if body => place,
            "mmathPict" | "mmathPr" | "moMathParaPr" | "mrPr" | "mctrlPr" => Place::Skip,
            name if name.starts_with('m') && name.ends_with("Pr") && destinations::known(name) => {
                Place::Skip
            }
            "msup" | "msub" | "mden" if body => {
                let (start, end) = match word {
                    "msup" => ("^{", "}"),
                    "msub" => ("_{", "}"),
                    _ => ("/(", ")"),
                };
                self.put(start);
                self.state.end = End::Text(end);
                return true;
            }
            _ => return false,
        };
        self.state.place = next;
        true
    }

    /// The settings of rows at the depth of the paragraph.
    fn shape(&mut self) -> &mut Rc<Shape> {
        let depth = if self.state.nested {
            self.depth().max(2)
        } else {
            1
        };
        &mut self.shapes[depth.min(MAX_TABLES)]
    }

    fn unicode(&mut self, value: i32) {
        self.shadow = self.state.skip;
        let mut code = if value < 0 { value + 0x10000 } else { value } as u32;
        if let Some(high) = self.high.take()
            && (0xdc00..0xe000).contains(&code)
        {
            code = 0x10000 + ((high - 0xd800) << 10) + (code - 0xdc00);
        } else if (0xd800..0xdc00).contains(&code) {
            self.high = Some(code);
            return;
        }
        let mut c = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
        if (0xf020..=0xf0ff).contains(&code)
            && let Some(signs) = self.fonts.get(&self.state.font).and_then(Font::signs)
        {
            c = sign(signs, (code & 0xff) as u8);
        }
        if c != '\u{ad}' {
            self.put(c.encode_utf8(&mut [0; 4]));
        }
    }

    /// Start text apart from the one around it.
    fn enter(&mut self, part: Part) {
        self.state.place = Place::Body;
        self.state.look = Look {
            hidden: self.hidden_styles.contains(&(false, 0)),
            ..Look::default()
        };
        self.state.shown = Shown::default();
        self.state.shift = 0;
        self.state.char_hidden = None;
        self.state.paragraph = Paragraph::default();
        self.state.nested = false;
        self.state.in_object = false;
        self.state.end = End::Flow(part);
        let margin =
            matches!(part, Part::Margin { .. }) || part == Part::Frame && self.flow().margin;
        self.flows.push(Flow {
            margin,
            ..Flow::default()
        });
    }

    fn leave(&mut self, part: Part) -> Result<()> {
        self.paragraph(0)?;
        let mut blocks = self.flows.pop().unwrap_or_default().blocks;
        match part {
            Part::Comment => {
                let author = std::mem::take(&mut self.author);
                if !blocks.is_empty() {
                    if self.comments.len().saturating_add(blocks.len()) > self.limits.max_blocks {
                        return Err(Error::Limit("max_blocks", self.limits.max_blocks));
                    }
                    let marker = crate::office::comment_marker(&author);
                    self.room = self.room.checked_sub(marker.len()).ok_or(Error::Limit(
                        "max_output_bytes",
                        self.limits.max_output_bytes,
                    ))?;
                    if let Some(Block::Text { text, level, entry }) = blocks.first_mut() {
                        *level = None;
                        *entry = None;
                        text.insert_str(0, &format!("{marker} "));
                    } else {
                        blocks.insert(
                            0,
                            Block::Text {
                                text: marker,
                                level: None,
                                entry: None,
                            },
                        );
                    }
                    self.comments.append(&mut blocks);
                }
            }
            Part::Margin { above, pages } => {
                let start = self.margins.len();
                self.margins.append(&mut blocks);
                let blocks = start..self.margins.len();
                let shows = match pages {
                    Pages::Most => true,
                    Pages::Left => self.facing,
                    Pages::First => self.first_page,
                };
                if pages != Pages::Most {
                    self.sides.push(Side {
                        above,
                        pages,
                        section: self.first_pages.len(),
                        blocks: blocks.clone(),
                    });
                }
                if !above || !shows || self.flows.len() > 1 {
                    return Ok(());
                }
                // The names above a table do not name the rows of a section with another header, which
                // can begin right behind the last row.
                let words = |blocks: &Range<usize>| above::words(&self.margins[blocks.clone()]);
                if let Some(last) = self.heads.last()
                    && last.below == self.flows[0].blocks.len()
                    && words(&last.blocks) != words(&blocks)
                {
                    self.close_tables(0)?;
                }
                let body = &self.flows[0];
                if body.tables.iter().all(Table::is_loose)
                    && matches!(self.margins[blocks.clone()], [.., Block::Table(_)])
                {
                    let below = body.blocks.len();
                    self.heads.push(Head { below, blocks });
                }
            }
            Part::Frame => self.flow().frames.append(&mut blocks),
            Part::RecoveredTable => {
                blocks.retain(|block| matches!(block, Block::Table(_)));
                self.recovered |= !blocks.is_empty();
                self.flow().frames.append(&mut blocks);
            }
            Part::Note(mark) => {
                if let (1.., Some(Block::Text { text, .. })) = (mark, blocks.first_mut()) {
                    *text = marks::own(&format!("[^{mark}]: ")) + text;
                }
                self.notes.append(&mut blocks);
            }
        }
        Ok(())
    }

    /// The headers and footers that no page shows, by their blocks. Those for the left need a document with
    /// `\facingp`, and those for the first page a section with `\titlepg`: their own one, or one behind
    /// it that has none of its own.
    fn idle(&mut self) -> Vec<Range<usize>> {
        self.first_pages.push(self.first_page);
        // The next section with a first page of its own, from each one on.
        let mut next = vec![usize::MAX; self.first_pages.len() + 1];
        for section in (0..self.first_pages.len()).rev() {
            next[section] = if self.first_pages[section] {
                section
            } else {
                next[section + 1]
            };
        }
        // Where the next header and footer for a first page stand.
        let mut ends = [usize::MAX; 2];
        let mut idle = Vec::new();
        for side in self.sides.iter().rev() {
            let shows = match side.pages {
                Pages::Most => true,
                Pages::Left => self.facing,
                Pages::First => {
                    let end = &mut ends[usize::from(side.above)];
                    let end = std::mem::replace(end, side.section);
                    next[side.section] < end
                }
            };
            if !shows {
                idle.push(side.blocks.clone());
            }
        }
        idle
    }

    /// Show what a field without a result stands for.
    fn field(&mut self) {
        let Some(field) = self.fields.pop() else {
            return;
        };
        let flow = self.flows.last_mut().expect("the body is always open");
        if field.place == Place::Body {
            match field.numbers() {
                Some("PAGE") => flow.numbered.0 = true,
                Some(_) => flow.numbered.1 = true,
                None => {}
            }
        }
        let mut words = words(&field.instruction).into_iter();
        let text = match words.next().as_deref() {
            Some("FORMCHECKBOX") => match field.chosen.unwrap_or(field.default) {
                0 => "[ ] ".to_owned(),
                _ => "[x] ".to_owned(),
            },
            Some("FORMDROPDOWN") if !field.shown => {
                let chosen = usize::try_from(field.chosen.unwrap_or(field.default));
                let entry = chosen.ok().and_then(|at| field.entries.get(at));
                entry.cloned().unwrap_or_default()
            }
            Some("SYMBOL") if !field.shown => {
                let code = words.next().and_then(|code| code.parse::<u32>().ok());
                let font = words
                    .skip_while(|word| !word.eq_ignore_ascii_case("\\f"))
                    .nth(1);
                let font = font.map(|name| Font {
                    page: None,
                    name: name.trim().to_owned(),
                });
                match (code, font.as_ref().and_then(Font::signs)) {
                    (Some(code @ 0..=255), Some(signs)) => sign(signs, code as u8).to_string(),
                    (Some(code), None) => {
                        char::from_u32(code).map(String::from).unwrap_or_default()
                    }
                    _ => String::new(),
                }
            }
            _ if !field.shown => {
                // The text of buttons and equations stands in their code.
                let shown = match (field.result, field.inner) {
                    (Some(result), _) if !result.trim().is_empty() => Some(result),
                    (_, Some(inner)) => fields::format_outer_field(&field.code, inner),
                    _ => fields::format_visible_field(&field.code, true),
                };
                if field.place == Place::Instruction {
                    // It is part of the text of a button or an equation around this one.
                    if let Some(outer) = self.fields.last_mut() {
                        outer.veiled |= field.veiled;
                        outer.depth = outer.depth.max(field.depth + 1);
                        if let Some(shown) = shown.filter(|_| field.depth < MAX_INNER) {
                            let into = outer.result.as_mut().unwrap_or(&mut outer.code);
                            into.push_str(&shown);
                        }
                    }
                    return;
                }
                let Some(shown) = shown else {
                    return;
                };
                self.hidden += usize::from(field.veiled);
                shown
            }
            _ => return,
        };
        self.state.place = field.place;
        self.put(&text);
    }

    /// End a cell of the table at a depth.
    fn cell(&mut self, depth: usize) -> Result<()> {
        self.paragraph(depth)?;
        let flow = self.flow();
        while flow.tables.len() < depth {
            flow.tables.push(Table::default());
        }
        flow.tables[depth - 1].end_cell();
        Ok(())
    }

    /// End a row of the table at a depth, with the settings read last.
    fn row(&mut self, depth: usize) -> Result<()> {
        self.paragraph(depth)?;
        let shape = self.shapes[depth.min(MAX_TABLES)].clone();
        let flow = self.flow();
        while flow.tables.len() < depth {
            flow.tables.push(Table::default());
        }
        flow.tables[depth - 1].end_row(&shape);
        Ok(())
    }

    /// Finish the tables deeper than a depth. A table inside of another one
    /// goes to the cell that holds it.
    fn close_tables(&mut self, depth: usize) -> Result<()> {
        loop {
            let Self {
                flows,
                shapes,
                left,
                limits,
                ..
            } = self;
            let flow = flows.last_mut().expect("the body is always open");
            if flow.tables.len() <= depth {
                return Ok(());
            }
            let level = flow.tables.len();
            let mut table = flow.tables.pop().expect("a table is open");
            let mut texts = vec![];
            let mut plans = vec![];
            if let Some(cell) = table.loose() {
                texts.extend(cell.text.split('\n').map(str::to_owned));
                plans.extend(cell.nested);
            } else {
                table.end_row(&shapes[level.min(MAX_TABLES)]);
                plans.extend(table.plan(left, *limits)?);
            }
            match flow.tables.last_mut() {
                Some(parent) => {
                    for plan in plans {
                        match plan.list() {
                            Some(list) => texts.push(list),
                            None => parent.cell.nested.push(plan),
                        }
                    }
                    for text in texts.into_iter().filter(|t| !t.is_empty()) {
                        if !parent.cell.text.is_empty() {
                            parent.cell.text.push('\n');
                        }
                        parent.cell.text.push_str(&text);
                    }
                }
                None => {
                    flow.blocks.extend(plans.into_iter().map(Block::Table));
                    flow.blocks
                        .extend(texts.into_iter().filter(|t| !t.is_empty()).map(|text| {
                            Block::Text {
                                text,
                                level: None,
                                entry: None,
                            }
                        }));
                }
            }
        }
    }

    /// End a paragraph at a depth in tables.
    fn paragraph(&mut self, depth: usize) -> Result<()> {
        self.close_tables(depth)?;
        let paragraph = self.state.paragraph;
        let body = self.flows.len() == 1;
        let purpose = self.purposes.get(&paragraph.style).copied();
        let stated = paragraph
            .outline
            .or_else(|| self.styles.get(&paragraph.style).copied())
            .filter(|level| (0..9).contains(level));
        let title = body && stated.is_none() && purpose == Some(Purpose::Title);
        let heading = stated.or(title.then_some(0)).filter(|_| depth == 0);
        let flow = self.flows.last_mut().expect("the body is always open");
        // The line above or below a page is no heading.
        let heading = heading.filter(|_| !flow.margin);
        let mut runs = std::mem::take(&mut flow.runs);
        settle(&mut runs);
        let mut pieces = std::mem::take(&mut flow.pieces);
        let label = std::mem::take(&mut flow.label);
        let numbered = std::mem::take(&mut flow.numbered);
        let label = label.trim();
        let full = Error::Limit("max_output_bytes", self.limits.max_output_bytes);
        let text = match heading {
            _ if depth > 0 && runs.iter().all(|run| run.look.link.is_none()) => {
                Some(words_of(&runs))
            }
            _ if depth > 0 => titled(&runs, &self.links, self.room),
            Some(_) => titled(&runs, &self.links, self.room),
            None => prose(&runs, &self.links, self.room),
        };
        let room = text.as_ref().and_then(|t| self.room.checked_sub(t.len()));
        let (Some(mut text), Some(room)) = (text, room) else {
            return Err(full);
        };
        self.room = room;
        let hidden =
            std::mem::take(&mut flow.hidden_words) && self.state.look.hidden && text.is_empty();
        let adjusted = flow.renumber(paragraph, label, hidden);
        let label = adjusted.as_deref().unwrap_or(label);
        if flow.margin && numbered.0 && numbers_its_page(&text, numbered.1) {
            text.clear();
        }
        let frames = std::mem::take(&mut flow.frames);
        let listed = !text.is_empty() && !label.is_empty() && heading.is_none();
        if !text.is_empty() {
            if let Some(label) = counted(label) {
                text = label + &text;
            } else if listed {
                text = marks::own("- ") + &text;
            }
        }
        if depth > 0 {
            while flow.tables.len() < depth {
                flow.tables.push(Table::default());
            }
            let table = &mut flow.tables[depth - 1];
            if table.asks()
                && let Some(Run { look, .. }) = runs.iter().find(|run| shows(&run.text))
            {
                let (middle, right) = self.aligned;
                let text = [look.bold, look.italic, middle, right];
                table.cell.look = Some((text, [0; 2]));
            }
            let cell = &mut table.cell;
            let mut lines = vec![text];
            let mut pictures = Vec::new();
            for block in frames {
                match block {
                    Block::Text { text, .. } => lines.push(text),
                    Block::Table(plan) => match plan.list() {
                        Some(list) => lines.push(list),
                        None => cell.nested.push(plan),
                    },
                    // A picture in a cell is read before its table.
                    picture @ Block::Picture { .. } => pictures.push(picture),
                }
            }
            flow.blocks.extend(pictures);
            for text in lines.into_iter().filter(|text| !text.is_empty()) {
                if !cell.text.is_empty() {
                    cell.text.push('\n');
                }
                cell.text.push_str(&text);
            }
            return Ok(());
        }
        if !text.is_empty() {
            if flow.blocks.len() >= self.limits.max_blocks {
                return Err(Error::Limit("max_blocks", self.limits.max_blocks));
            }
            let level = heading.map(|level| level.min(5) as u8 + 1);
            let text = match level {
                Some(level) => heading_of(level, &text),
                None => text,
            };
            // Entries of several lists nest by their indent: levels count
            // inside of one list only.
            let key = (paragraph.indent, paragraph.level);
            let entry = listed.then(|| {
                while flow.nest.last().is_some_and(|above| *above > key) {
                    flow.nest.pop();
                }
                if flow.nest.last() != Some(&key) {
                    flow.nest.push(key);
                }
                flow.nest.len() - 1
            });
            if !listed {
                flow.nest.clear();
            }
            if body {
                let place = unstyled::Place {
                    block: flow.blocks.len(),
                    title,
                    other: purpose == Some(Purpose::Other),
                    centred: self.aligned.0,
                    list: usize::try_from(paragraph.list).unwrap_or(0),
                };
                let stated = heading.is_some();
                flow.lines.keep(place, stated, label, runs, &pieces);
            }
            flow.blocks.push(Block::Text { text, level, entry });
        }
        flow.blocks.extend(frames);
        // The next paragraph uses the same memory.
        pieces.clear();
        flow.pieces = pieces;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    /// A word that is read somewhere stands as text in the source, and the words that are passed over
    /// stand there as bytes.
    #[test]
    fn no_word_is_passed_over_that_is_read() {
        let sources = [
            include_str!("rtf.rs"),
            include_str!("rtf/destinations.rs"),
            include_str!("rtf/table.rs"),
            include_str!("rtf/text.rs"),
            include_str!("rtf/unstyled.rs"),
        ];
        let mut read = 0;
        for line in sources.iter().flat_map(|source| source.lines()) {
            let mut before = "";
            for (at, piece) in line.split('"').enumerate() {
                if at % 2 == 1 && !before.ends_with('b') {
                    assert!(
                        !super::idle(piece.as_bytes()),
                        "{piece} is read: {}",
                        line.trim()
                    );
                    read += 1;
                }
                before = piece;
            }
        }
        assert!(read > 200);
    }
}
