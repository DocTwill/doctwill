//! The marks that Word shows for footnotes and endnotes.
//!
//! A note takes the next number of its kind, in the format, from the start and
//! with the restarts that its section or the settings of the document state
//! (ECMA-376 Part 1, 17.11). Without them footnotes count 1, 2, 3 and endnotes
//! i, ii, iii from the start of the document. A reference that says that a
//! custom mark follows shows the text that follows it in its run instead, and
//! takes no number. Pages are those that the file marks: breaks of pages and
//! sections, and the breaks that Word recorded when it last laid out the text.
use super::numbering::{is_on, number, setting};
use super::package::Edits;
use super::xml::Tags;
use quick_xml::{
    escape::unescape,
    events::{BytesStart, Event},
};
use std::collections::{HashMap, HashSet};

/// Footnotes come first, endnotes second.
const KINDS: [&str; 2] = ["footnote", "endnote"];
const FORMATS: [&str; 2] = ["decimal", "lowerRoman"];

/// The marks that the document shows, by kind of note and id, plus ids whose
/// only references were tracked-deleted (`<w:del>`, `<w:moveFrom>`, or a
/// tracked-deleted table row).
#[derive(Default)]
pub(super) struct Marks {
    pub(super) shown: [HashMap<u32, String>; 2],
    pub(super) deleted_only: [HashSet<u32>; 2],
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
                let kind = KINDS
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
pub(super) fn marks(
    xml: &str,
    settings: &str,
    extra_deleted: &[HashSet<u32>; 2],
) -> (Marks, Edits) {
    found(xml, settings, extra_deleted).unwrap_or_default()
}

fn found(xml: &str, settings: &str, extra_deleted: &[HashSet<u32>; 2]) -> Option<(Marks, Edits)> {
    let has_extra = extra_deleted.iter().any(|set| !set.is_empty());
    if !xml.contains("noteReference") {
        if !has_extra {
            return None;
        }
        return Some((
            Marks {
                shown: Default::default(),
                deleted_only: extra_deleted.clone(),
            },
            Edits::new(),
        ));
    }
    let stated = stated(settings);
    let mut reader = Tags::new(xml, false);
    let (mut references, mut sections, mut edits) = (Vec::new(), Vec::new(), Edits::new());
    let (mut section, mut breaks, mut deleted, mut paragraphs) = (0, 0, 0usize, 0usize);
    let mut ends_section = false;
    let mut live_ids: [HashSet<u32>; 2] = Default::default();
    let mut deleted_ids: [HashSet<u32>; 2] = extra_deleted.clone();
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
                    "footnoteReference" | "endnoteReference" => {
                        let kind = usize::from(name.as_ref() == "endnoteReference");
                        let id = attribute(tag, "id").and_then(|id| id.trim().parse::<i64>().ok());
                        let id = id.map_or(0, |id| id.clamp(0, i64::from(u32::MAX)) as u32);
                        if deleted > 0 {
                            deleted_ids[kind].insert(id);
                            continue;
                        }
                        live_ids[kind].insert(id);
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
                    "t" if filled => {
                        if let Some(index) = custom {
                            let text = reader.read_text(tag.name()).ok()?;
                            let text = unescape(&text).ok()?.into_owned();
                            let end = reader.buffer_position() as usize;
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
        marks.deleted_only[kind] = deleted_ids[kind]
            .difference(&live_ids[kind])
            .copied()
            .collect();
    }
    Some((marks, edits))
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
