//! The headers and footers of a Word document.
//!
//! Word shows the default header and footer of a section on its pages, the
//! first-page ones on its first page when the section has `w:titlePg`, and the
//! even-page ones when the settings have `w:evenAndOddHeaders`. A section that
//! names no part of a type shows the part of the section before it
//! (ECMA-376 §17.10.5). Each part that some page shows is read once, so that
//! it repeats nowhere: a header at the start of the first section that shows
//! it, a footer at the end of that section, as a footer stands below the text
//! of each page, and before the notes that end the document. Words that several
//! parts show are read once, where they first stand. The blocks of a part name
//! the header or footer as their source, split no paragraph and are never
//! headings.
use super::{
    frames, marks,
    numbering::{is_on, next, reader, setting},
    package::{self, Edits, Package},
    pictures, render,
    text::Writer,
};
use crate::{media_files::names, services::Session};
use doctwill_core::{Builder, Result, Source, sha256};
use office_oxide::ir::{Element, HeaderFooter, InlineContent, List, Paragraph, Section};
use quick_xml::events::{BytesStart, Event};
use std::collections::{HashMap, HashSet};

/// Headers and footers by name, with their new text, or none for one that has none.
type Parts = Vec<(String, Option<String>)>;

/// The parts of the document that some page shows, ready for the shared
/// reader: the text and pictures that Word hides there are taken out and
/// counted, and lines that only number their page are taken out. Returns
/// whether even pages have parts of their own, and each part that changed, or
/// that is missing or cannot be read and so has no text.
pub(super) fn prepare(
    package: &mut Package<'_>,
    document: &str,
    found: &mut super::word::Found,
    media: &mut crate::media_files::Inventory,
    limits: &doctwill_core::Limits,
    content: &mut super::containers::Content,
) -> Result<(bool, Parts)> {
    if !names(document, &["headerReference", "footerReference"]) {
        return Ok((false, Vec::new()));
    }
    let (links, settings) = links(package);
    let even = package::text(package, &settings)
        .ok()
        .flatten()
        .is_some_and(|settings| even_pages(&settings));
    let mut changed = Vec::new();
    for (name, source) in shown(document, &links, even) {
        let xml = match package::text(package, &name) {
            Ok(Some(xml)) => xml,
            Ok(None) => {
                changed.push((name, None));
                continue;
            }
            Err(_) => continue,
        };
        media.word(package, limits, &name, &xml, Some(source));
        let normal = super::names::canonical(&xml);
        let mut edited = normal.is_some();
        let xml = normal.unwrap_or(xml);
        let prepared = content.rewrite(package, &xml, super::nesting::candidate(&xml))?;
        edited |= prepared.is_some();
        let mut xml = prepared.unwrap_or(xml);
        let cut = crate::word_pictures::hidden(
            &found.styles,
            &xml,
            &mut found.pictures,
            &mut found.shapes,
        );
        if !cut.is_empty() {
            xml = package::splice(&xml, cut);
            edited = true;
        }
        let mut ff_cuts = super::word::form_fields(&xml);
        ff_cuts.extend(super::fields::codes(&xml));
        ff_cuts.extend(super::fields::outer_links(&xml));
        ff_cuts.extend(super::word::nested_links(&xml));
        ff_cuts.extend(found.symbols.edits(package, &xml));
        if !ff_cuts.is_empty() {
            xml = package::splice(&xml, ff_cuts);
            edited = true;
        }
        if let Some(concealed) = super::heads::conceal(&xml, &found.styles) {
            xml = concealed;
            edited = true;
        }
        let joined = marks::join(&xml, &mut found.hidden);
        edited |= joined.is_some();
        let mut xml = joined.unwrap_or(xml);
        let lines = page_lines(&xml);
        if !lines.is_empty() {
            xml = package::splice(&xml, lines);
            edited = true;
        }
        if edited {
            changed.push((name, Some(xml)));
        }
    }
    Ok((even, changed))
}

/// Whether the settings turn on parts of their own for even pages.
fn even_pages(settings: &str) -> bool {
    if !settings.contains("evenAndOddHeaders") {
        return false;
    }
    let mut xml = reader(settings);
    while let Some(event) = next(&mut xml) {
        if let Event::Start(tag) | Event::Empty(tag) = event
            && tag.local_name().as_ref() == "evenAndOddHeaders"
        {
            return is_on(setting(&tag).as_deref());
        }
    }
    false
}

/// The header and footer parts of the document by relationship id, and the
/// name of its settings part.
fn links(package: &mut Package<'_>) -> (HashMap<String, String>, String) {
    let mut parts = HashMap::new();
    let mut settings = "word/settings.xml".to_owned();
    let Ok(Some(rels)) = package::text(package, "word/_rels/document.xml.rels") else {
        return (parts, settings);
    };
    let Ok(tree) = crate::tree::parse(&rels) else {
        return (parts, settings);
    };
    for link in tree.descendants() {
        if link.tag_name().name() != "Relationship"
            || link.attribute("TargetMode") == Some("External")
        {
            continue;
        }
        let (Some(id), Some(kind), Some(target)) = (
            link.attribute("Id"),
            link.attribute("Type"),
            link.attribute("Target"),
        ) else {
            continue;
        };
        if target.contains("..") {
            continue;
        }
        let name = match target.strip_prefix('/') {
            Some(whole) => whole.to_owned(),
            None => format!("word/{target}"),
        };
        if kind.ends_with("/header") || kind.ends_with("/footer") {
            parts.insert(id.to_owned(), name);
        } else if kind.ends_with("/settings") {
            settings = name;
        }
    }
    (parts, settings)
}

/// The part names that the sections show, in the order in which a section
/// first shows them. The properties of a section that a tracked change
/// replaced are passed over.
fn shown(document: &str, links: &HashMap<String, String>, even: bool) -> Vec<(String, Source)> {
    // The part in force for each kind and type: header or footer, then
    // default, first or even.
    let mut current: [[Option<&String>; 3]; 2] = Default::default();
    let mut shown: Vec<(String, Source)> = Vec::new();
    let mut number = 0;
    let mut seen = HashSet::new();
    let mut from = 0;
    // A scan that runs out of markup has already consumed the remainder.
    // Retrying at each nested start would read the same suffix repeatedly.
    while let Some(found) = memchr::memmem::find(&document.as_bytes()[from..], b"sectPr") {
        let at = from + found;
        from = at + "sectPr".len();
        let Some(tag) = opening(document, at) else {
            continue;
        };
        let after = document[from..].chars().next();
        if after.is_some_and(|c| c.is_alphanumeric()) {
            // sectPrChange holds the properties from before the change.
            if document[from..].starts_with("Change") {
                let Some(end) = closing(document, tag, "sectPrChange") else {
                    break;
                };
                from = end;
            }
            continue;
        }
        let Some(Sect { refs, title, end }) = section(document, tag) else {
            break;
        };
        from = from.max(end);
        for (header, kind, id) in refs {
            if let Some(name) = links.get(&id) {
                current[usize::from(!header)][kind] = Some(name);
            }
        }
        number += 1;
        for (side, parts) in current.into_iter().enumerate() {
            for (kind, part) in parts.into_iter().enumerate() {
                let shows = kind == 0 || (kind == 1 && title) || (kind == 2 && even);
                if let Some(part) = part.filter(|p| shows && seen.insert(*p)) {
                    let place = if side == 0 {
                        Source::Header { section: number }
                    } else {
                        Source::Footer { section: number }
                    };
                    shown.push((part.clone(), place));
                }
            }
        }
    }
    shown
}

/// The start of the tag whose name ends at `at`, when `at` is in a start tag
/// such as `<w:sectPr` and not in text or an end tag.
fn opening(document: &str, at: usize) -> Option<usize> {
    // Scan only a possible prefix. Mentions of sectPr in a long text
    // must not each search all the way back to its opening tag.
    let before = document[..at]
        .strip_suffix(':')
        .map_or(&document[..at], |prefix| {
            prefix.trim_end_matches(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '-'))
        });
    before.strip_suffix('<').map(str::len)
}

/// The end of the element that starts at `start` with a name ending in
/// `local`, found by its end tag. `None` when it has none.
fn closing(document: &str, start: usize, local: &str) -> Option<usize> {
    let mut xml = reader(&document[start..]);
    let mut depth = 0usize;
    loop {
        match xml.read_event().ok()? {
            Event::Start(tag) if tag.local_name().as_ref() == local => depth += 1,
            Event::End(tag) if tag.local_name().as_ref() == local => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(start + xml.buffer_position() as usize);
                }
            }
            Event::Empty(tag) if depth == 0 && tag.local_name().as_ref() == local => {
                return Some(start + xml.buffer_position() as usize);
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// What section properties say about headers and footers.
struct Sect {
    /// Header or footer, default, first or even, and the relationship id.
    refs: Vec<(bool, usize, String)>,
    title: bool,
    /// Where the properties end.
    end: usize,
}

/// The section properties that start at `start`.
fn section(document: &str, start: usize) -> Option<Sect> {
    let mut xml = reader(&document[start..]);
    let (mut refs, mut title, mut depth) = (Vec::new(), false, 0usize);
    loop {
        let event = next(&mut xml)?;
        match event {
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                // The properties stand at level 1, what they say at level 2.
                let level = depth + 1;
                let empty = matches!(event, Event::Empty(_));
                if !empty {
                    depth += 1;
                }
                match tag.local_name().as_ref() {
                    "sectPr" if empty && level == 1 => {
                        let end = start + xml.buffer_position() as usize;
                        return Some(Sect { refs, title, end });
                    }
                    "headerReference" | "footerReference" if level == 2 => {
                        let header = tag.local_name().as_ref() == "headerReference";
                        let kind = match attribute(tag, "type").as_deref() {
                            Some("first") => 1,
                            Some("even") => 2,
                            _ => 0,
                        };
                        if let Some(id) = attribute(tag, "id") {
                            refs.push((header, kind, id));
                        }
                    }
                    "titlePg" if level == 2 => title = is_on(setting(tag).as_deref()),
                    _ => {}
                }
            }
            Event::End(_) => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    let end = start + xml.buffer_position() as usize;
                    return Some(Sect { refs, title, end });
                }
            }
            _ => {}
        }
    }
}

fn attribute(tag: &BytesStart<'_>, local: &str) -> Option<String> {
    let mut attributes = tag.attributes();
    attributes.with_checks(false);
    let found = attributes
        .flatten()
        .find(|a| a.key.local_name().as_ref() == local)?;
    Some(quick_xml::escape::unescape(&found.value).ok()?.into_owned())
}

/// What a field instruction numbers, whatever its switches.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Number {
    /// Not a page number.
    None,
    /// PAGE: the number of the page it stands on.
    Page,
    /// NUMPAGES or SECTIONPAGES: the pages of the document or section.
    Count,
}

/// The longest field name that `number` knows, SECTIONPAGES, and one letter
/// more, which shows that a name goes on.
const NAME: usize = "SECTIONPAGES".len() + 1;

fn number(instruction: &str) -> Number {
    let name: String = instruction
        .trim_start()
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .take(NAME)
        .collect();
    if name.eq_ignore_ascii_case("PAGE") {
        Number::Page
    } else if ["NUMPAGES", "SECTIONPAGES"]
        .iter()
        .any(|field| name.eq_ignore_ascii_case(field))
    {
        Number::Count
    } else {
        Number::None
    }
}

/// A paragraph being read for page numbers.
struct Line {
    start: usize,
    blank: String,
    /// It holds a page number field.
    page: bool,
    /// It holds a picture, a shape or another paragraph.
    nested: bool,
    /// Its text outside the results of page number fields.
    words: String,
    /// Where the stored results of its PAGE fields stand.
    pages: Vec<std::ops::Range<usize>>,
}

/// Add a piece of a field instruction to what is kept of it: the name
/// without the spaces before it, and no more letters than `number` reads. An
/// instruction can stand in very many pieces, and each piece then costs no
/// more than its own length.
fn keep(instruction: &mut String, piece: &str) {
    let piece = if instruction.is_empty() {
        piece.trim_start()
    } else {
        piece
    };
    let room = NAME.saturating_sub(instruction.chars().count());
    instruction.extend(piece.chars().take(room));
}

/// What open fields number where their results stand: the page, or the
/// count of pages.
#[derive(Clone, Copy, Default)]
struct Numbers {
    page: bool,
    count: bool,
}

impl Numbers {
    fn with(self, number: Number) -> Self {
        Self {
            page: self.page || number == Number::Page,
            count: self.count || number == Number::Count,
        }
    }
}

/// A complex field open in a paragraph.
struct Field {
    /// The start of its instruction, as `keep` keeps it.
    instruction: String,
    number: Number,
    /// Its result has begun.
    result: bool,
    /// What it and the fields around it number, so that a piece of text costs
    /// the same however many fields are open.
    numbers: Numbers,
}

/// Bring what the innermost field numbers up to date, after its instruction
/// or its result changed.
fn settle(fields: &mut [Field]) {
    if let Some((field, around)) = fields.split_last_mut() {
        let numbers = around.last().map_or_else(Numbers::default, |f| f.numbers);
        field.numbers = if field.result {
            numbers.with(field.number)
        } else {
            numbers
        };
    }
}

/// A header or footer is stored once and shown on many pages, and Word
/// computes its page numbers again on each of them. What the file stores is
/// the number of the page that was laid out last, wrong on every other page.
/// So the stored result of a PAGE field is taken out, and a line that only
/// numbers its page is left out: it holds a page number field, and its other
/// text holds no word but those of "Page 3 of 10", as for the page numbers
/// that the PDF reader leaves out. A paragraph with other words, a typed
/// number or a picture keeps them; the page counts of NUMPAGES and
/// SECTIONPAGES are the same on each page and stay.
fn page_lines(xml: &str) -> Edits {
    // Without fields there are no page numbers. An instruction can be split
    // over several runs, so the search is for the fields themselves.
    if !names(xml, &["fldSimple", "instrText"]) {
        return Edits::new();
    }
    let mut reader = reader(xml);
    let mut edits = Edits::new();
    let mut open: Vec<Line> = Vec::new();
    let mut fields: Vec<Field> = Vec::new();
    // What each simple field open in the paragraph numbers, with those around it.
    let mut simple: Vec<Numbers> = Vec::new();
    let (mut text, mut code, mut hidden, mut depth) = (false, false, false, 0usize);
    loop {
        let start = reader.buffer_position() as usize;
        let Ok(event) = reader.read_event() else {
            return Edits::new();
        };
        let end = reader.buffer_position() as usize;
        match event {
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                let filled = matches!(event, Event::Start(_));
                depth += usize::from(filled);
                match tag.local_name().as_ref() {
                    "p" => {
                        if let Some(line) = open.last_mut() {
                            line.nested = true;
                        }
                        if filled {
                            open.push(Line {
                                start,
                                blank: format!("<{}/>", tag.name().as_ref()),
                                page: false,
                                nested: false,
                                words: String::new(),
                                pages: Vec::new(),
                            });
                            fields.clear();
                            simple.clear();
                        }
                    }
                    "r" => hidden = false,
                    "vanish" => hidden = is_on(setting(tag).as_deref()),
                    "t" => text = filled,
                    "instrText" => code = filled,
                    "fldChar" => match attribute(tag, "fldCharType").as_deref() {
                        Some("begin") => fields.push(Field {
                            instruction: String::new(),
                            number: Number::None,
                            result: false,
                            numbers: fields.last().map_or_else(Numbers::default, |f| f.numbers),
                        }),
                        Some(boundary @ ("separate" | "end")) => {
                            // PAGE can still become PAGEREF until the last piece.
                            if let Some(field) = fields.last_mut()
                                && !field.result
                            {
                                field.number = number(&field.instruction);
                                field.result = true;
                                if let Some(line) = open.last_mut() {
                                    line.page |= field.number != Number::None;
                                }
                            }
                            if boundary == "end" {
                                fields.pop();
                            } else {
                                settle(&mut fields);
                            }
                        }
                        _ => {}
                    },
                    "fldSimple" => {
                        let kind = attribute(tag, "instr").map_or(Number::None, |i| number(&i));
                        if let Some(line) = open.last_mut() {
                            line.page |= kind != Number::None;
                        }
                        if filled {
                            let around = simple.last().copied().unwrap_or_default();
                            simple.push(around.with(kind));
                        }
                    }
                    "tab" | "br" | "cr" => {
                        if let Some(line) = open.last_mut() {
                            line.words.push(' ');
                        }
                    }
                    "drawing" | "pict" | "object" | "txbxContent" => {
                        if let Some(line) = open.last_mut() {
                            line.nested = true;
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(_) | Event::CData(_) | Event::GeneralRef(_) => {
                let Some(line) = open.last_mut() else {
                    continue;
                };
                // Compare decoded characters, but remove the original byte range.
                let escaped;
                let value = match &event {
                    Event::Text(t) => t.xml10_content(),
                    Event::CData(t) => t.xml10_content(),
                    Event::GeneralRef(name) => {
                        escaped = format!("&{};", name.xml10_content());
                        let Ok(value) = quick_xml::escape::unescape(&escaped) else {
                            return Edits::new();
                        };
                        value
                    }
                    _ => unreachable!(),
                };
                if code {
                    if let Some(field) = fields.last_mut() {
                        keep(&mut field.instruction, &value);
                    }
                } else if text && !hidden {
                    let open = fields.last().map_or_else(Numbers::default, |f| f.numbers);
                    let simple = simple.last().copied().unwrap_or_default();
                    if open.page || simple.page {
                        line.pages.push(start..end);
                    } else if !open.count && !simple.count {
                        line.words.push_str(&value);
                    }
                }
            }
            Event::End(ref tag) => {
                depth = match depth.checked_sub(1) {
                    Some(depth) => depth,
                    None => return Edits::new(),
                };
                match tag.local_name().as_ref() {
                    "p" => {
                        let Some(line) = open.pop() else {
                            return Edits::new();
                        };
                        if line.page && !line.nested && only_numbers(&line.words) {
                            edits.push((line.start..end, line.blank));
                        } else {
                            edits.extend(line.pages.into_iter().map(|at| (at, String::new())));
                        }
                        fields.clear();
                        simple.clear();
                    }
                    "t" => text = false,
                    "instrText" => code = false,
                    "fldSimple" => {
                        simple.pop();
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    // Markup that is not read to its end stays as it is.
    if open.is_empty() && depth == 0 {
        edits
    } else {
        Edits::new()
    }
}

/// The words of "Page 3 of 10" in common languages: English, French, German,
/// Spanish, Portuguese, Italian, Dutch, Swedish, Danish, Norwegian, Polish and
/// Russian. A line with any other word keeps it.
const AROUND: &str =
    "page of sur seite von página pagina de di van sida side av af strona страница из";

/// Whether the text around the page numbers of a line holds no word but those
/// of "Page 3 of 10".
pub(crate) fn only_numbers(words: &str) -> bool {
    words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .all(|w| {
            let w = w.to_lowercase();
            AROUND.split(' ').any(|a| a == w)
        })
}

/// The headers and footers read so far.
pub(super) struct Margins {
    word: bool,
    even: bool,
    /// What the parts read so far show.
    read: HashSet<Shows>,
    /// The footers of the section being read, with its number, for `end`.
    footers: Vec<(usize, Vec<Element>)>,
}

/// What a header or footer shows, whatever its layout: its words, and the
/// alternative text and bytes of its pictures. Parts that show the same are
/// read once, also when their paragraphs are laid out apart.
#[derive(PartialEq, Eq, Hash)]
struct Shows {
    words: String,
    pictures: Vec<(Option<String>, String)>,
}

impl Shows {
    fn of(content: &[Element]) -> Self {
        let mut words = String::new();
        let mut pictures = Vec::new();
        let mut open: Vec<&[Element]> = vec![content];
        let mut lists: Vec<&List> = Vec::new();
        let line = |words: &mut String, content: &[InlineContent]| {
            for item in content {
                match item {
                    InlineContent::Text(span) => words.push_str(&span.text),
                    _ => words.push(' '),
                }
            }
            words.push(' ');
        };
        loop {
            if let Some(list) = lists.pop() {
                for item in &list.items {
                    open.push(&item.content);
                    lists.extend(&item.nested);
                }
                continue;
            }
            let Some(elements) = open.pop() else {
                break;
            };
            for element in elements {
                match element {
                    Element::Heading(heading) => line(&mut words, &heading.content),
                    Element::Paragraph(paragraph) => line(&mut words, &paragraph.content),
                    Element::Table(table) => {
                        for row in &table.rows {
                            open.extend(row.cells.iter().map(|cell| cell.content.as_slice()));
                        }
                    }
                    Element::List(list) => lists.push(list),
                    Element::TextBox(text) => open.push(&text.content),
                    Element::Footnote(note) | Element::Endnote(note) => open.push(&note.content),
                    Element::CodeBlock(code) => {
                        words.push_str(&code.content);
                        words.push(' ');
                    }
                    Element::Image(image) => pictures.push((
                        image.alt_text.clone(),
                        image.data.as_deref().map(sha256).unwrap_or_default(),
                    )),
                    _ => {}
                }
            }
        }
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        Self { words, pictures }
    }
}

impl Margins {
    /// `word` for a Word document, `even` when its pages have parts of their
    /// own for even pages.
    pub(super) fn new(word: bool, even: bool) -> Self {
        Self {
            word,
            even,
            read: HashSet::new(),
            footers: Vec::new(),
        }
    }

    /// Write the headers that the section shows and that nothing read before
    /// showed, before its first element, and keep its footers for `end`. The
    /// shared reader gives a section only the parts that it names, and a
    /// first-page part only where some section shows it.
    pub(super) fn read(
        &mut self,
        out: &mut Builder,
        session: &mut Session,
        writer: &mut Writer,
        section: &mut Section,
        number: usize,
    ) -> Result<()> {
        if !self.word {
            return Ok(());
        }
        // A section that was passed over still ends before the next begins.
        self.end(out, session, writer)?;
        let even = |part: Option<HeaderFooter>| part.filter(|_| self.even);
        let parts = [
            (true, section.first_page_header.take()),
            (true, section.header.take()),
            (true, even(section.even_page_header.take())),
            (false, section.first_page_footer.take()),
            (false, section.footer.take()),
            (false, even(section.even_page_footer.take())),
        ];
        for (header, part) in parts {
            let Some(mut part) = part else {
                continue;
            };
            // The header of a section comes before its footer, so a footer
            // with the words of the header is not read again.
            if !self.read.insert(Shows::of(&part.content)) {
                continue;
            }
            frames::open(&mut part.content, true);
            pictures::describe(&mut part.content, false);
            plain(&mut part.content);
            if !header {
                self.footers.push((number, part.content));
                continue;
            }
            let source = Source::Header { section: number };
            write(out, session, writer, part.content, &source)?;
        }
        Ok(())
    }

    /// Write the footers of the section being read, in the order first page,
    /// default, even pages: after its text, and before the notes that end
    /// the document.
    pub(super) fn end(
        &mut self,
        out: &mut Builder,
        session: &mut Session,
        writer: &mut Writer,
    ) -> Result<()> {
        for (section, content) in std::mem::take(&mut self.footers) {
            write(out, session, writer, content, &Source::Footer { section })?;
        }
        Ok(())
    }
}

/// Write the blocks of a part, each with the comments on it.
fn write(
    out: &mut Builder,
    session: &mut Session,
    writer: &mut Writer,
    content: Vec<Element>,
    source: &Source,
) -> Result<()> {
    for element in content {
        render(out, session, writer, element, source.clone())?;
        while let Some(note) = writer.called() {
            render(out, session, writer, note, source.clone())?;
        }
    }
    Ok(())
}

/// Headings in a header or footer are text: the margins of a page are not a
/// part of its outline.
fn plain(content: &mut [Element]) {
    let mut open = vec![content];
    while let Some(elements) = open.pop() {
        for element in elements {
            match element {
                Element::Heading(heading) => {
                    let content = std::mem::take(&mut heading.content);
                    *element = Element::Paragraph(Paragraph {
                        content,
                        ..Default::default()
                    });
                }
                Element::TextBox(frame) => open.push(&mut frame.content),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

    fn part(paragraphs: &str) -> String {
        format!("<w:ftr {W}>{paragraphs}</w:ftr>")
    }

    fn field(instruction: &str, result: &str) -> String {
        format!(
            r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> {instruction} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>{result}</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#
        )
    }

    fn run(text: &str) -> String {
        format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
    }

    fn left(paragraph: &str) -> bool {
        let xml = part(paragraph);
        let edits = page_lines(&xml);
        !edits.is_empty() && package::splice(&xml, edits) == part("<w:p/>")
    }

    #[test]
    fn lines_that_only_number_their_page_go() {
        let page = field("PAGE", "3");
        let pages = field("NUMPAGES", "10");
        assert!(left(&format!(
            "<w:p>{}{page}{}{pages}</w:p>",
            run("Page "),
            run(" of ")
        )));
        assert!(left(&format!(
            "<w:p>{}{page}{}{pages}</w:p>",
            run("Seite "),
            run(" von ")
        )));
        assert!(left(&format!(
            "<w:p>{}{page}{}{pages}</w:p>",
            run("СТРАНИЦА "),
            run(" из ")
        )));
        assert!(left(&format!(
            "<w:p>{}{page}{}</w:p>",
            run("– "),
            run(" –")
        )));
        assert!(left(&format!(
            "<w:p>{}</w:p>",
            field("PAGE \\* roman", "iii")
        )));
        assert!(left(&format!(
            r#"<w:p>{}<w:fldSimple w:instr=" SECTIONPAGES ">{}</w:fldSimple></w:p>"#,
            run("PAGE / "),
            run("9")
        )));
        // A field whose result is empty, its instruction in two pieces.
        assert!(left(
            r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PA</w:instrText></w:r><w:r><w:instrText>GE</w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#
        ));
        // Hidden text is not shown, so it says nothing either.
        assert!(left(&format!(
            r#"<w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>draft</w:t></w:r>{page}</w:p>"#
        )));
    }

    /// The part after the edits.
    fn after(paragraph: &str) -> String {
        let xml = part(paragraph);
        package::splice(&xml, page_lines(&xml))
    }

    #[test]
    fn the_field_name_and_its_result_can_mix_references_text_and_cdata() {
        let page = field("&#x50;A<![CDATA[G]]>&#69;", "<![CDATA[1]]>&#50;");
        assert!(left(&format!("<w:p>{}{page}</w:p>", run("P&#97;ge "))));
        let keep = run("<![CDATA[Index]]>");
        assert_eq!(
            after(&format!("<w:p>{keep}{page}</w:p>")),
            part(&format!(
                "<w:p>{keep}{}</w:p>",
                field("&#x50;A<![CDATA[G]]>&#69;", "")
            ))
        );
        let cross = field("PAGE<![CDATA[REF]]> bookmark", "");
        let typed = format!("<w:p>{}{cross}</w:p>", run("Page"));
        assert_eq!(after(&typed), part(&typed));
    }

    #[test]
    fn lines_with_other_words_stay_without_the_number_of_one_page() {
        let page = field("PAGE", "3");
        let gone = field("PAGE", "");
        let pages = field("NUMPAGES", "10");
        let simple = |text: &str| {
            format!(
                r#"<w:fldSimple w:instr=" PAGE ">{}</w:fldSimple>"#,
                run(text)
            )
        };
        let boxed = |page: &str| {
            format!(
                "<w:p>{page}<w:r><w:pict><w:txbxContent><w:p>{}</w:p></w:txbxContent></w:pict></w:r></w:p>",
                run("Head office")
            )
        };
        for (kept, expected) in [
            (
                format!("<w:p>{}{page}</w:p>", run("Annual Report, ")),
                format!("<w:p>{}{gone}</w:p>", run("Annual Report, ")),
            ),
            (
                format!("<w:p>{}{page}</w:p>", run("Kapitel ")),
                format!("<w:p>{}{gone}</w:p>", run("Kapitel ")),
            ),
            (
                format!("<w:p>{}{page}{}</w:p>", run("Seite "), run(" Anhang")),
                format!("<w:p>{}{gone}{}</w:p>", run("Seite "), run(" Anhang")),
            ),
            // A typed number is a word.
            (
                format!("<w:p>{}{page}{}</w:p>", run("Page "), run(" of 10")),
                format!("<w:p>{}{gone}{}</w:p>", run("Page "), run(" of 10")),
            ),
            (
                format!("<w:p>{page}{}</w:p>", run("頁")),
                format!("<w:p>{gone}{}</w:p>", run("頁")),
            ),
            // The count of pages is the same on each page and stays.
            (
                format!(
                    "<w:p>{}{page}{}{pages}</w:p>",
                    run("Plan 2025, "),
                    run(" / ")
                ),
                format!(
                    "<w:p>{}{gone}{}{pages}</w:p>",
                    run("Plan 2025, "),
                    run(" / ")
                ),
            ),
            (
                format!("<w:p>{}{}</w:p>", run("Plan 2025, "), simple("3")),
                format!("<w:p>{}{}</w:p>", run("Plan 2025, "), simple("")),
            ),
            // A paragraph that holds a text box keeps it.
            (boxed(&page), boxed(&gone)),
        ] {
            assert_eq!(after(&kept), part(&expected), "{kept}");
        }
        // Neither a reference to another page nor typed numbers are page numbers.
        for kept in [
            format!(
                "<w:p>{}{}</w:p>",
                run("See page "),
                field("PAGEREF _Ref7", "4")
            ),
            format!("<w:p>{}</w:p>", run("Page 3 of 10")),
        ] {
            assert!(page_lines(&part(&kept)).is_empty(), "{kept}");
        }
    }

    #[test]
    fn damaged_markup_is_left_as_it_is() {
        let page = field("PAGE", "3");
        assert!(page_lines(&format!("<w:ftr {W}><w:p>{page}</w:ftr>")).is_empty());
        assert!(page_lines(&format!("<w:ftr {W}><w:p>{page}</w:p>")).is_empty());
    }

    #[test]
    fn an_instruction_in_many_pieces_keeps_no_more_than_a_name() {
        // An instruction that stands in 60,000 pieces keeps the letters that
        // can tell its name and no more.
        let mut instruction = String::new();
        for _ in 0..60_000 {
            keep(&mut instruction, "PAGEPAGE");
        }
        assert_eq!(instruction.len(), NAME);
        assert_eq!(number(&instruction), Number::None);
        // Spaces before the name, also in pieces of their own, are not kept.
        let mut instruction = String::new();
        for piece in [" ", "\t ", " PA", "GE", " \\* MERGEFORMAT "] {
            keep(&mut instruction, piece);
        }
        assert_eq!(number(&instruction), Number::Page);
        assert!(instruction.chars().count() <= NAME);
        // The longest name is read, and a name one letter longer is another.
        for (pieces, expected) in [
            (["SECTION", "PAGES", " "], Number::Count),
            (["SECTION", "PAGES", "X"], Number::None),
            (["  num", "pages", ""], Number::Count),
        ] {
            let mut instruction = String::new();
            for piece in pieces {
                keep(&mut instruction, piece);
            }
            assert_eq!(number(&instruction), expected, "{pieces:?}");
        }
    }

    #[test]
    fn fields_inside_fields_keep_what_they_number() {
        let page = field("PAGE", "3");
        let outer = |result: &str| {
            format!(
                r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> IF 1 = 1 </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{result}<w:r><w:fldChar w:fldCharType="end"/></w:r>"#
            )
        };
        // A page number in the result of another field is still the number of
        // one page; the words around it stay.
        let kept = format!(
            "<w:p>{}{}</w:p>",
            run("Annex "),
            outer(&(run("p. ") + &page))
        );
        let gone = format!(
            "<w:p>{}{}</w:p>",
            run("Annex "),
            outer(&(run("p. ") + &field("PAGE", "")))
        );
        assert_eq!(after(&kept), part(&gone));
        assert!(left(&format!(
            "<w:p>{}</w:p>",
            outer(&(run("Page ") + &page))
        )));
        // What stands in the result of a page field is the number of one page,
        // also a count of pages inside it.
        let counted = format!(
            r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{}<w:r><w:fldChar w:fldCharType="end"/></w:r>"#,
            field("NUMPAGES", "10")
        );
        assert!(left(&format!("<w:p>{}{counted}</w:p>", run("Page "))));
        // Text after many fields that stay open is read as words.
        let open = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> QUOTE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>x</w:t></w:r>"#
            .repeat(20_000);
        assert!(page_lines(&part(&format!("<w:p>{open}</w:p>"))).is_empty());
    }

    fn sect(refs: &str, title: bool) -> String {
        let title = if title { "<w:titlePg/>" } else { "" };
        format!("<w:sectPr>{refs}{title}</w:sectPr>")
    }

    fn reference(kind: &str, kind_type: &str, id: &str) -> String {
        format!(r#"<w:{kind}Reference w:type="{kind_type}" r:id="{id}"/>"#)
    }

    fn names(document: &str, even: bool) -> Vec<String> {
        let links = ["a", "b", "c", "d"]
            .iter()
            .map(|id| ((*id).to_owned(), format!("word/{id}.xml")))
            .collect();
        shown(document, &links, even)
            .into_iter()
            .map(|(n, _)| n[5..6].to_owned())
            .collect()
    }

    #[test]
    fn sections_show_their_parts_and_inherit_the_rest() {
        let first = format!(
            "<w:p><w:pPr>{}</w:pPr></w:p>",
            sect(
                &(reference("header", "default", "a") + &reference("header", "first", "b")),
                false
            )
        );
        let second = sect(&reference("footer", "even", "c"), true);
        let document = format!("<w:body>{first}<w:p/>{second}</w:body>");
        // The second section shows the first-page part of the first one.
        assert_eq!(names(&document, false), ["a", "b"]);
        assert_eq!(names(&document, true), ["a", "b", "c"]);
        // The properties from before a tracked change show nothing.
        let changed = format!(
            "<w:body>{}</w:body>",
            sect(
                &format!(
                    "{}<w:sectPrChange><w:sectPr>{}</w:sectPr></w:sectPrChange>",
                    reference("header", "default", "a"),
                    reference("header", "default", "d")
                ),
                false
            )
        );
        assert_eq!(names(&changed, false), ["a"]);
        // The name in text is not an element.
        let words = format!("<w:p><w:r><w:t>sectPr</w:t></w:r></w:p>{}", sect("", false));
        assert!(names(&words, true).is_empty());
        assert!(names("<w:sectPr>", true).is_empty());
    }

    #[test]
    fn unfinished_section_properties_are_scanned_once() {
        for name in ["sectPr", "sectPrChange"] {
            let input = format!(
                "{}{}",
                format!("<w:{name}>").repeat(25_000),
                reference("footer", "default", "a")
            );
            assert!(names(&input, true).is_empty());
        }
        let words = format!(
            "<w:t>{}</w:t>{}",
            "sectPr ".repeat(40_000),
            sect(&reference("header", "default", "a"), false)
        );
        assert_eq!(names(&words, false), ["a"]);
    }

    #[test]
    fn settings_turn_on_even_pages() {
        assert!(even_pages(&format!(
            "<w:settings {W}><w:evenAndOddHeaders/></w:settings>"
        )));
        assert!(!even_pages(&format!(
            r#"<w:settings {W}><w:evenAndOddHeaders w:val="0"/></w:settings>"#
        )));
        assert!(!even_pages(&format!("<w:settings {W}/>")));
    }
}
