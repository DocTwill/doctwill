//! The marks that Word shows for footnotes and endnotes.
//!
//! A note takes the next number of its kind, in the format, from the start and
//! with the restarts that its section or the settings of the document state
//! (ECMA-376 Part 1, 17.11). Without them footnotes count 1, 2, 3 and endnotes
//! i, ii, iii from the start of the document. A reference that says that a
//! custom mark follows shows the text that follows it in its run instead, and
//! takes no number. Pages are those that the file marks: breaks of pages and
//! sections, and the breaks that Word recorded when it last laid out the text.
//!
//! A note or a comment shows only where text that shows refers to it. Files keep
//! some that nothing refers to any more, and some on deleted or hidden text.
use super::numbering::{is_on, number, setting};
use super::package::Edits;
use super::xml::Tags;
use crate::symbol_fonts::{Font, drawn, is_code};
use office_oxide::{
    DocumentIR,
    docx::{
        BlockElement, DocxDocument, HeaderFooterType, ParagraphContent, RunContent, StyleSheet,
    },
    ir::{Element, inline_to_text},
};
use quick_xml::{
    escape::unescape,
    events::{BytesStart, Event},
};
use std::collections::{HashMap, HashSet};

/// Footnotes come first, endnotes second, comments last.
const KINDS: [&str; 3] = ["footnote", "endnote", "comment"];
const FORMATS: [&str; 2] = ["decimal", "lowerRoman"];

/// Word takes no longer mark of the author's own. More text than that goes on after the note.
const LONGEST_MARK: usize = 10;

/// The ids of notes and comments, by kind.
pub(super) type Ids = [HashSet<u32>; 3];

/// The marks that the document shows, by kind of note and id, plus ids whose
/// only references were tracked-deleted (`<w:del>`, `<w:moveFrom>`, or a
/// tracked-deleted table row).
#[derive(Default)]
pub(super) struct Marks {
    pub(super) shown: [HashMap<u32, String>; 2],
    deleted_only: Ids,
    /// What the parts refer to, wherever the reference stands, where they were read.
    pub(super) referred: Option<Ids>,
}

/// What a section or the document says about the notes of one kind.
#[derive(Clone, Default)]
struct Settings {
    format: Option<String>,
    start: Option<u32>,
    restart: Option<String>,
}

impl Settings {
    /// Each setting that is not stated here is taken from `other`.
    fn or(&self, other: &Self) -> Self {
        Self {
            format: self.format.clone().or_else(|| other.format.clone()),
            start: self.start.or(other.start),
            restart: self.restart.clone().or_else(|| other.restart.clone()),
        }
    }

    /// The settings in a `footnotePr` or `endnotePr` whose start tag was just read.
    fn read(xml: &mut Tags<'_>) -> Option<Self> {
        let mut out = Self::default();
        let mut depth = 0usize;
        loop {
            match xml.read_event().ok()? {
                Event::Start(tag) => {
                    depth += 1;
                    out.note(&tag);
                }
                Event::Empty(tag) => out.note(&tag),
                Event::End(_) if depth == 0 => return Some(out),
                Event::End(_) => depth -= 1,
                Event::Eof => return None,
                _ => {}
            }
        }
    }

    fn note(&mut self, tag: &BytesStart<'_>) {
        match tag.local_name().as_ref() {
            "numFmt" => self.format = setting(tag),
            "numStart" => self.start = setting(tag).and_then(|v| v.trim().parse().ok()),
            "numRestart" => self.restart = setting(tag),
            _ => {}
        }
    }
}

/// The properties of a section that matter here.
#[derive(Default)]
struct Section {
    notes: [Settings; 2],
    /// It begins on a new page, as every section but a continuous one does.
    new_page: bool,
}

impl Section {
    /// The section whose `sectPr` start tag was just read.
    fn read(xml: &mut Tags<'_>) -> Option<Self> {
        let mut out = Self {
            new_page: true,
            ..Self::default()
        };
        loop {
            match xml.read_event().ok()? {
                Event::Start(tag) => match tag.local_name().as_ref() {
                    "footnotePr" => out.notes[0] = Settings::read(xml)?,
                    "endnotePr" => out.notes[1] = Settings::read(xml)?,
                    _ => {
                        xml.read_to_end(tag.name()).ok()?;
                    }
                },
                Event::Empty(tag) if tag.local_name().as_ref() == "type" => {
                    out.new_page = setting(&tag).as_deref() != Some("continuous");
                }
                Event::End(_) => return Some(out),
                Event::Eof => return None,
                _ => {}
            }
        }
    }
}

/// A reference to a note, where it stands.
struct Reference {
    kind: usize,
    id: u32,
    /// The text of a custom mark.
    custom: Option<String>,
    section: usize,
    breaks: usize,
}

/// The settings that the document states for each kind of note.
fn stated(settings: &str) -> [Settings; 2] {
    let mut out: [Settings; 2] = Default::default();
    let mut xml = Tags::new(settings, true);
    let mut depth = 0usize;
    loop {
        match xml.read_event() {
            Ok(Event::Start(tag)) => {
                let kind = KINDS[..2]
                    .iter()
                    .position(|kind| tag.local_name().as_ref() == format!("{kind}Pr"));
                match kind {
                    // Settings of the document are children of its root.
                    Some(kind) if depth == 1 => match Settings::read(&mut xml) {
                        Some(found) => out[kind] = found,
                        None => return Default::default(),
                    },
                    _ => depth += 1,
                }
            }
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) => return out,
            Err(_) => return Default::default(),
            _ => {}
        }
    }
}

/// The marks of the notes that the document part refers to, and the edits that
/// take the text of custom marks out of it: the writer puts each mark where the
/// reference stands. `extra_deleted` carries note ids that appeared only in
/// tracked-deleted table rows already stripped from `xml`. Nothing for markup
/// that cannot be read.
pub(super) fn marks(xml: &str, settings: &str, extra_deleted: &Ids) -> (Marks, Edits) {
    found(xml, settings, extra_deleted).unwrap_or_default()
}

/// The sign that a `w:sym` draws, unless it is unknown or blank.
fn sign(tag: &BytesStart<'_>) -> Option<String> {
    let font = attribute(tag, "font").and_then(|name| Font::named(&name));
    let code = u32::from_str_radix(&attribute(tag, "char")?, 16).ok()?;
    let sign = drawn(&char::from_u32(code)?.to_string(), font, font);
    let known = |c: char| !c.is_whitespace() && !is_code(c) && c != '\u{fffd}';
    sign.chars().all(known).then_some(sign)
}

/// Whether `marks` has something to find in a document part.
pub(super) fn any(xml: &str) -> bool {
    xml.contains("noteReference")
        || xml.contains("commentReference")
            && [":del ", ":del>", "moveFrom"]
                .iter()
                .any(|tag| xml.contains(tag))
}

fn found(xml: &str, settings: &str, extra_deleted: &Ids) -> Option<(Marks, Edits)> {
    let stated = stated(settings);
    let mut reader = Tags::new(xml, false);
    let (mut references, mut sections, mut edits) = (Vec::new(), Vec::new(), Edits::new());
    let (mut section, mut breaks, mut deleted, mut paragraphs) = (0, 0, 0usize, 0usize);
    let mut ends_section = false;
    let mut live_ids = Ids::default();
    let mut deleted_ids = extra_deleted.clone();
    // The reference whose custom mark is being read, and whether a run with
    // its text has ended.
    let mut custom: Option<usize> = None;
    let mut marked = false;
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().ok()?;
        match &event {
            Event::Eof => break,
            Event::Start(tag) | Event::Empty(tag) => {
                let filled = matches!(event, Event::Start(_));
                let name = tag.local_name();
                match name.as_ref() {
                    // Formatting from before a change and copies for older readers.
                    name if filled && (name.ends_with("Change") || name == "Fallback") => {
                        reader.read_to_end(tag.name()).ok()?;
                    }
                    "sectPr" => {
                        sections.push(match filled {
                            true => Section::read(&mut reader)?,
                            false => Section {
                                new_page: true,
                                ..Section::default()
                            },
                        });
                        // A section ends with the paragraph whose properties hold it.
                        ends_section |= paragraphs > 0;
                    }
                    "p" if filled => paragraphs += 1,
                    "del" | "moveFrom" if filled => deleted += 1,
                    "lastRenderedPageBreak" => breaks += 1,
                    "br" if attribute(tag, "type").as_deref() == Some("page") => breaks += 1,
                    "pageBreakBefore" if is_on(setting(tag).as_deref()) => breaks += 1,
                    name @ ("footnoteReference" | "endnoteReference" | "commentReference") => {
                        let kind = KINDS.iter().position(|kind| name.starts_with(*kind))?;
                        let id = identity(tag);
                        if deleted > 0 {
                            deleted_ids[kind].insert(id);
                            continue;
                        }
                        live_ids[kind].insert(id);
                        if kind == 2 {
                            continue;
                        }
                        let follows = attribute(tag, "customMarkFollows");
                        let follows = follows.is_some_and(|v| is_on(Some(v.as_str())));
                        if follows {
                            custom = Some(references.len());
                            marked = false;
                        }
                        references.push(Reference {
                            kind,
                            id,
                            custom: follows.then(String::new),
                            section,
                            breaks,
                        });
                    }
                    "sym" if custom.is_some() => {
                        if filled {
                            reader.read_to_end(tag.name()).ok()?;
                        }
                        let end = reader.buffer_position() as usize;
                        let mark = custom.and_then(|index| references[index].custom.as_mut());
                        if let Some((mark, sign)) = mark.zip(sign(tag)) {
                            mark.push_str(&sign);
                            edits.push((start..end, String::new()));
                        }
                        marked = true;
                    }
                    "t" if filled => {
                        if let Some(index) = custom {
                            let text = reader.read_text(tag.name()).ok()?;
                            let text = unescape(&text).ok()?.into_owned();
                            let end = reader.buffer_position() as usize;
                            if text.chars().count() > LONGEST_MARK {
                                references[index].custom = None;
                                custom = None;
                                continue;
                            }
                            if let Some(mark) = &mut references[index].custom {
                                mark.push_str(&text);
                            }
                            marked |= !text.is_empty();
                            edits.push((start..end, String::new()));
                        }
                    }
                    _ => {}
                }
            }
            Event::End(tag) => match tag.local_name().as_ref() {
                "del" | "moveFrom" => deleted = deleted.saturating_sub(1),
                // The mark is the text of the run after the reference.
                "r" if marked => custom = None,
                "p" => {
                    custom = None;
                    paragraphs = paragraphs.saturating_sub(1);
                    if ends_section && paragraphs == 0 {
                        section += 1;
                        ends_section = false;
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    // The page of a note counts the breaks before it and the sections up to
    // its own that begin on a new page.
    let mut new_pages = vec![0usize; section + 1];
    for (i, count) in new_pages.iter_mut().enumerate().skip(1) {
        *count = usize::from(sections.get(i).is_none_or(|s| s.new_page));
    }
    for i in 1..new_pages.len() {
        new_pages[i] += new_pages[i - 1];
    }
    let mut marks = Marks::default();
    for (kind, shown) in marks.shown.iter_mut().enumerate() {
        // The next number and the section or page where its count began.
        let mut next: Option<(u32, Option<usize>)> = None;
        for reference in references.iter().filter(|r| r.kind == kind) {
            if shown.contains_key(&reference.id) {
                continue;
            }
            if let Some(mark) = &reference.custom {
                if !mark.is_empty() {
                    shown.insert(reference.id, mark.clone());
                }
                continue;
            }
            let own = sections
                .get(reference.section)
                .map(|s| s.notes[kind].clone());
            let settings = own.unwrap_or_default().or(&stated[kind]);
            let page = reference.breaks + new_pages[reference.section];
            let began = match settings.restart.as_deref() {
                Some("eachSect") => Some(reference.section),
                Some("eachPage") => Some(page),
                _ => None,
            };
            let n = match next {
                Some((n, at)) if at == began => n,
                _ => settings.start.unwrap_or(1),
            };
            let format = settings.format.as_deref().unwrap_or(FORMATS[kind]);
            shown.insert(reference.id, number(n, format));
            next = Some((n.saturating_add(1), began));
        }
    }
    for (kind, only) in marks.deleted_only.iter_mut().enumerate() {
        only.extend(deleted_ids[kind].difference(&live_ids[kind]));
    }
    Some((marks, edits))
}

/// The id of a note, or of a reference to it, as the shared reader takes it.
fn identity(tag: &BytesStart<'_>) -> u32 {
    let id = attribute(tag, "id").and_then(|id| id.trim().parse::<i64>().ok());
    id.map_or(0, |id| id.clamp(0, i64::from(u32::MAX)) as u32)
}

/// Add the notes and comments that a part refers to.
pub(super) fn refer(xml: &str, ids: &mut Ids) {
    for (kind, ids) in KINDS.iter().zip(ids) {
        let tag = format!("<w:{kind}Reference");
        for at in memchr::memmem::find_iter(xml.as_bytes(), tag.as_bytes()) {
            if let Ok(Event::Start(tag) | Event::Empty(tag)) =
                Tags::new(&xml[at..], false).read_event()
            {
                ids.insert(identity(&tag));
            }
        }
    }
}

/// Word 97 wrote the mark of a comment as hidden text, which hides the mark and not
/// the comment. The edits that let such marks show, so that the shared reader keeps
/// their place. A run that also holds text stays as it is.
pub(super) fn comment_marks(xml: &str) -> Edits {
    const HIDE: &str = "<w:vanish";
    let mut edits = Edits::new();
    if !xml.contains(HIDE) {
        return edits;
    }
    for (at, _) in xml.match_indices("<w:commentReference") {
        // The properties of a run are short.
        let from = (at.saturating_sub(4096)..at).find(|&i| xml.is_char_boundary(i));
        let head = &xml[from.unwrap_or(at)..at];
        let run = head.rfind("<w:r>").max(head.rfind("<w:r "));
        let (Some(run), Some(end)) = (run, xml[at..].find("</w:r>")) else {
            continue;
        };
        let head = &head[run..];
        if head.contains("</w:r>")
            || [head, &xml[at..at + end]]
                .iter()
                .any(|s| s.contains("<w:t"))
        {
            continue;
        }
        for (i, _) in head.match_indices(HIDE) {
            if let Some(len) = head[i..].find('>')
                && head[..i + len].ends_with('/')
            {
                let start = at - head.len() + i;
                edits.push((start..start + len + 1, String::new()));
            }
        }
    }
    edits
}

/// Which notes and comments the text that Word shows refers to.
struct References<'a> {
    styles: Option<&'a StyleSheet>,
    shown: Ids,
    /// Those that hidden text refers to.
    hidden: Ids,
    /// How many pieces of text showed and did not show so far, and how many had when the words
    /// that a comment is about began.
    pieces: [usize; 2],
    begun: HashMap<u32, [usize; 2]>,
}

impl References<'_> {
    fn read(&mut self, blocks: &[BlockElement], unseen: bool) {
        for block in blocks {
            let paragraph = match block {
                BlockElement::Paragraph(paragraph) => paragraph,
                BlockElement::Table(table) => {
                    for cell in table.rows.iter().flat_map(|row| &row.cells) {
                        self.read(&cell.content, unseen);
                    }
                    continue;
                }
            };
            let style = paragraph.properties.as_ref();
            let style = style.and_then(|p| p.style_id.as_deref());
            for part in &paragraph.content {
                let runs = match part {
                    ParagraphContent::Run(run) => std::slice::from_ref(run),
                    ParagraphContent::Hyperlink(link) => link.runs.as_slice(),
                };
                for run in runs {
                    let own = run.properties.as_ref();
                    let hides = |own| match self.styles {
                        Some(styles) => styles.effective_hidden(style, own),
                        None => own.and_then(|p| p.hidden) == Some(true),
                    };
                    let hidden = unseen || hides(own);
                    // The look of the mark of a comment says nothing about the comment.
                    let paragraph = unseen || hides(None);
                    for piece in &run.content {
                        match piece {
                            RunContent::Text(text) if text.trim().is_empty() => {}
                            RunContent::Text(_) | RunContent::Drawing(_) => {
                                self.pieces[usize::from(hidden)] += 1;
                            }
                            RunContent::TextBox(blocks) => self.read(blocks, hidden),
                            RunContent::FootnoteRef(id, _) => self.refer(0, *id, hidden),
                            RunContent::EndnoteRef(id, _) => self.refer(1, *id, hidden),
                            RunContent::CommentRangeStart(id) => {
                                self.begun.insert(*id, self.pieces);
                            }
                            RunContent::CommentRef(id) => {
                                // A comment on words of which none shows is hidden with them.
                                let words = self.begun.remove(id).is_some_and(|before| {
                                    self.pieces[0] == before[0] && self.pieces[1] > before[1]
                                });
                                self.refer(2, *id, paragraph || words);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    fn refer(&mut self, kind: usize, id: u32, hidden: bool) {
        let ids = if hidden {
            &mut self.hidden
        } else {
            &mut self.shown
        };
        ids[kind].insert(id);
    }
}

/// Take the footnotes, endnotes and comments that Word does not show out of the end of
/// `ir`. Gives how many notes and how many comments nothing refers to, or nothing that
/// shows. Those on deleted text go with it, uncounted as it is.
pub(super) fn withhold(
    doc: &DocxDocument,
    even: bool,
    marks: &Marks,
    ir: &mut DocumentIR,
) -> [usize; 2] {
    let notes = [&doc.footnotes, &doc.endnotes, &doc.comments];
    let mut counts = [0; 2];
    if notes.iter().all(|notes| notes.is_empty()) {
        return counts;
    }
    let mut found = References {
        styles: doc.styles.as_ref(),
        shown: Ids::default(),
        hidden: Ids::default(),
        pieces: [0; 2],
        begun: HashMap::new(),
    };
    found.read(&doc.body.elements, false);
    for part in &doc.headers_footers {
        let shows = part.active && (even || part.hf_type != HeaderFooterType::Even);
        found.read(&part.content, !shows);
    }
    // Notes can refer to others: those that show first, then the rest.
    let mut left: Vec<_> = (notes.iter().enumerate())
        .flat_map(|(kind, notes)| notes.iter().map(move |note| (kind, note)))
        .collect();
    loop {
        let (reached, rest): (Vec<_>, Vec<_>) =
            (left.into_iter()).partition(|(kind, note)| found.shown[*kind].contains(&note.id));
        left = rest;
        if reached.is_empty() {
            break;
        }
        for (_, note) in reached {
            found.read(&note.content, false);
        }
    }
    for (_, note) in &left {
        found.read(&note.content, true);
    }
    // A reference to a note that is not there means that the ids do not fit together. Then a
    // note that nothing refers to can be the one that is meant.
    let whole: [bool; 3] = std::array::from_fn(|kind| {
        let known: HashSet<u32> = notes[kind].iter().map(|note| note.id).collect();
        let referred = marks.referred.as_ref();
        referred.is_some_and(|ids| ids[kind].is_subset(&known))
    });
    let Some(last) = ir.sections.last_mut() else {
        return counts;
    };
    last.elements.retain(|element| {
        let (kind, note) = match element {
            Element::Footnote(note) => (0, note),
            Element::Endnote(note) => (1 + usize::from(super::text::is_comment(note)), note),
            _ => return true,
        };
        if found.shown[kind].contains(&note.id) {
            return true;
        }
        if marks.deleted_only[kind].contains(&note.id) {
            return false;
        }
        if !whole[kind] && !found.hidden[kind].contains(&note.id) {
            return true;
        }
        let filled = note.content.iter().any(|part| match part {
            Element::Paragraph(p) => !inline_to_text(&p.content).trim().is_empty(),
            _ => true,
        });
        counts[kind / 2] += usize::from(filled);
        false
    });
    counts
}

/// An attribute by its local name.
fn attribute(tag: &BytesStart<'_>, name: &str) -> Option<String> {
    let mut attributes = tag.attributes().flatten();
    let found = attributes.find(|a| a.key.local_name().as_ref() == name)?;
    Some(unescape(&found.value).ok()?.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(kind: &str, id: u32) -> String {
        format!(r#"<w:r><w:{kind}Reference w:id="{id}"/></w:r>"#)
    }

    fn shown(xml: &str, settings: &str) -> [Vec<(u32, String)>; 2] {
        let (marks, _) = marks(xml, settings, &Default::default());
        marks.shown.map(|kind| {
            let mut all: Vec<_> = kind.into_iter().collect();
            all.sort();
            all
        })
    }

    #[test]
    fn notes_count_in_the_format_and_from_the_start_of_their_section() {
        let section = r#"<w:sectPr><w:footnotePr><w:numFmt w:val="upperLetter"/><w:numStart w:val="3"/></w:footnotePr><w:type w:val="continuous"/></w:sectPr>"#;
        let body = format!(
            "<w:body><w:p>{}{}</w:p><w:p>{}</w:p>{section}</w:body>",
            note("footnote", 4),
            note("endnote", 9),
            note("footnote", 2)
        );
        let [footnotes, endnotes] = shown(&body, "");
        assert_eq!(footnotes, [(2, "D".into()), (4, "C".into())]);
        assert_eq!(endnotes, [(9, "i".into())]);
    }

    #[test]
    fn deleted_references_and_custom_marks_take_no_number() {
        let custom = r#"<w:r><w:footnoteReference w:customMarkFollows="1" w:id="5"/><w:t>&#8224;</w:t></w:r>"#;
        let deleted = format!("<w:del>{}</w:del>", note("footnote", 6));
        let body = format!("<w:p>{deleted}{custom}{}</w:p>", note("footnote", 7));
        let (marks, edits) = marks(&body, "", &Default::default());
        assert_eq!(marks.shown[0].get(&5).map(String::as_str), Some("†"));
        assert_eq!(marks.shown[0].get(&7).map(String::as_str), Some("1"));
        assert!(!marks.shown[0].contains_key(&6));
        assert!(marks.deleted_only[0].contains(&6));
        let (at, _) = &edits[0];
        assert_eq!(&body[at.clone()], "<w:t>&#8224;</w:t>");
    }

    #[test]
    fn settings_of_the_document_apply_where_a_section_states_none() {
        let settings = r#"<w:settings><w:footnotePr><w:numFmt w:val="chicago"/><w:numRestart w:val="eachPage"/></w:footnotePr></w:settings>"#;
        let body = format!(
            r#"<w:p>{}{}</w:p><w:p><w:pPr><w:pageBreakBefore/></w:pPr>{}</w:p>"#,
            note("footnote", 1),
            note("footnote", 2),
            note("footnote", 3)
        );
        let [footnotes, _] = shown(&body, settings);
        assert_eq!(
            footnotes,
            [(1, "*".into()), (2, "†".into()), (3, "*".into())]
        );
    }

    #[test]
    fn markup_that_cannot_be_read_gives_no_marks() {
        let custom = r#"<w:p><w:r><w:footnoteReference w:customMarkFollows="1" w:id="1"/><w:t>&bad;</w:t></w:r></w:p>"#;
        let (marks, edits) = marks(custom, "", &Default::default());
        assert!(marks.shown[0].is_empty() && edits.is_empty());
    }
}
