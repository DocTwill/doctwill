//! Charts of DOCX and PPTX, written where their drawings stand.
//!
//! The Office reader lists the text of a chart part without its gaps and with
//! the categories of the first series only. In Word it drops a chart in a list
//! item or in compatibility markup. Give it a copy of the package in which a mark
//! stands for every chart, and exchange the marks in its output for the charts.
//!
//! In a deck from before 2007 a chart is an object of another program. The name of the object is a
//! mark there, see `ppt_charts`.
use super::{
    concealed::{Embedded, Lines, office_2007},
    load, part_text, read,
    tables::Chart,
};
use crate::{
    media_files::names,
    office::{
        held::{Places, places},
        joined::Zip,
        xml::Tags,
    },
    properties::charted,
    sheet_media::{attribute, links},
    visibility::{flagged, hides},
    xls_book::plots::Alone,
};
use doctwill_core::{Builder, Error, Format, Result, Source, invalid, marks};
use ooxml_numfmt::DateSystem;
use quick_xml::events::Event;
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
    io::{Cursor, Write},
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const CHART: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
/// The chart types of 2016 and later. The Office reader does not know them, so
/// the copy of a presentation declares them as ordinary charts.
const EXTENDED: &str = "application/vnd.ms-office.chartex+xml";
const ORDINARY: [(&str, &str); 2] = [
    (
        "http://schemas.microsoft.com/office/2014/relationships/chartEx",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart",
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2014/chartex",
        "http://schemas.openxmlformats.org/drawingml/2006/chart",
    ),
];

const EMPTY: &str = "<chartSpace/>";

/// The charts of one document, each waiting for its mark.
#[derive(Default)]
pub(crate) struct StandIns {
    mark: String,
    charts: Vec<Chart>,
    /// What each picture says about the trend lines of a chart, by its digest.
    fits: HashMap<String, Vec<String>>,
}

/// A run, or a fallback that repeats the choice before it for older readers.
#[derive(Default)]
struct Open {
    run: bool,
    start: usize,
    depth: usize,
    /// Hidden text hides its chart, be it by a setting or by a character style.
    own: String,
    marks: String,
}

/// Put a run with the marks of its charts before every run that draws one.
/// `marks` is keyed by relationship.
fn marked(xml: &str, marks: &HashMap<String, String>) -> Result<String> {
    // The reader does not count a byte order mark in its positions.
    let xml = xml.trim_start_matches('\u{feff}');
    let mut reader = Tags::new(xml, true);
    let mut depth = 0usize;
    let mut open: Vec<Open> = Vec::new();
    // The depth of a drawing that the author hid, with all that is in it.
    let mut concealed = None;
    let mut found = BTreeMap::new();
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(invalid)?;
        let tag = match &event {
            Event::Start(tag) | Event::Empty(tag) => tag,
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                concealed = concealed.filter(|drawing| *drawing != depth);
                if let Some(run) = open.pop_if(|o| o.depth == depth)
                    && !run.marks.is_empty()
                {
                    found.insert(run.start, run);
                }
                continue;
            }
            Event::Eof if depth == 0 => break,
            // A run without an end would lose its charts.
            Event::Eof => return Err(invalid("element without an end")),
            _ => continue,
        };
        let value = |name: &str| {
            let mut attributes = tag.attributes().flatten();
            let found = attributes.find(|a| a.key.local_name().as_ref() == name);
            found.map(|a| a.value)
        };
        let starts = matches!(event, Event::Start(_));
        let run = open.last_mut().filter(|o| o.run);
        match (tag.local_name().as_ref(), run) {
            (name @ ("r" | "Fallback"), _) if starts => open.push(Open {
                run: name == "r",
                start,
                depth,
                ..Default::default()
            }),
            ("rStyle" | "vanish", Some(run)) if run.depth + 2 == depth => {
                run.own += &format!("<{}/>", &**tag);
            }
            ("docPr", _) if value("hidden").as_deref().is_some_and(flagged) => {
                concealed = concealed.or(depth.checked_sub(1));
            }
            ("chart", Some(run)) if concealed.is_none() => {
                let mark = value("id").and_then(|id| marks.get(id.as_ref()));
                run.marks.extend(mark.map(String::as_str));
            }
            _ => (),
        }
        depth += usize::from(starts);
    }
    let mut text = String::with_capacity(xml.len());
    let mut from = 0;
    for (at, Open { own, marks, .. }) in found {
        text += &xml[from..at];
        from = at;
        // Other formatting would put signs around the mark. The Office reader
        // goes by these names, whatever prefix the document declares.
        text += &format!(
            "<w:r><w:rPr>{own}<w:b w:val=\"0\"/><w:i w:val=\"0\"/><w:strike w:val=\"0\"/>\
             <w:vertAlign w:val=\"baseline\"/></w:rPr><w:t>{marks}</w:t></w:r>"
        );
    }
    Ok(text + &xml[from..])
}

/// The chart parts of a slide, and whether the author hid their frames.
fn frames(zip: &mut Zip<'_>, slide: &str) -> Result<Vec<(String, bool)>> {
    let mut charts = links(zip, slide, "chart")?;
    charts.extend(links(zip, slide, "chartEx")?);
    if charts.is_empty() {
        return Ok(Vec::new());
    }
    let xml = part_text(zip, slide)?;
    let doc = crate::tree::parse(&xml)?;
    let frames = doc.descendants().filter_map(|n| {
        let part = charts.get(attribute(n, "id")?)?;
        (n.tag_name().name() == "chart").then(|| (part.clone(), hides(n)))
    });
    Ok(frames.collect())
}

/// A package with marks where its charts stand.
pub(crate) enum Exchange {
    /// These parts take the place of the old ones.
    Parts(Places, HashMap<String, String>),
    /// A copy of a package that is not an ordinary one.
    Copy(Vec<u8>),
}

impl StandIns {
    /// Keep the original package, and so the plain listing, when a copy fails.
    pub fn prepare(&mut self, out: &mut Builder, zip: Zip<'_>, size: usize) -> Option<Exchange> {
        match self.exchange(out, zip, size) {
            Ok(copy) => copy,
            Err(error) => {
                self.charts.clear();
                charted(out, []);
                out.warn(format!("Chart tables skipped: {error}"));
                None
            }
        }
    }

    fn exchange(
        &mut self,
        out: &mut Builder,
        mut zip: Zip<'_>,
        size: usize,
    ) -> Result<Option<Exchange>> {
        let types = part_text(&mut zip, "[Content_Types].xml")?;
        if !names(&types, &[CHART, EXTENDED]) {
            return Ok(None);
        }
        let types = crate::tree::parse(&types)?;
        let mut document = "word/document.xml";
        let mut extended = false;
        let mut charts = HashMap::new();
        let mut skipped = Vec::new();
        let old = office_2007(&mut zip, &mut skipped);
        // Embedded workbooks, each read once for all the charts that refer to it.
        let budget = out.limits.max_archive_bytes as u64;
        let mut books = Embedded::new(zip.clone(), budget, out.limits.max_entries, old);
        // Whether every chart that uses a workbook gives its values.
        let mut told = BTreeMap::new();
        let embeds = (out.doc.metadata.fields).contains_key("embedded_package_types");
        for node in types.descendants() {
            let kind = node.attribute("ContentType").unwrap_or("");
            let Some(name) = node.attribute("PartName") else {
                continue;
            };
            let name = name.trim_start_matches('/');
            if kind.contains("word") && kind.ends_with(".main+xml") {
                document = name;
            }
            let chart = matches!(kind, CHART | EXTENDED) && zip.index_for_name(name).is_some();
            if !chart || charts.contains_key(name) {
                continue;
            }
            extended |= kind == EXTENDED;
            books.chart(name);
            let chart = load(&mut zip, name, DateSystem::Date1900, &mut books);
            let lost = books.skipped();
            if let Some(book) = embeds.then(|| books.workbook()).flatten() {
                let whole = |chart: &Chart| chart.tells() && chart.skipped.is_empty();
                *told.entry(book).or_insert(true) &=
                    lost.is_empty() && chart.as_ref().is_ok_and(whole);
            }
            skipped.extend(lost);
            let chart = chart
                .inspect_err(|error| out.warn(format!("{name} skipped: {error}")))
                .ok()
                .map(|mut chart| {
                    if out.doc.metadata.format == Format::Pptx {
                        chart.slide_part = Some(name.to_owned());
                        chart.blocks_told = true;
                    }
                    skipped.append(&mut chart.skipped);
                    self.charts.push(chart);
                    self.charts.len() - 1
                });
            charts.insert(name, chart);
        }
        for warning in skipped {
            out.warn(warning);
        }
        told.retain(|_, whole| *whole);
        charted(out, told.keys().map(String::as_str));
        if self.charts.is_empty() {
            return Ok(None);
        }
        // The digest of the directory, which holds a checksum of every part, does not occur
        // in one of them. The Office reader puts the word before the title of a chart. In Word
        // the mark is ordinary text, and a letter at its start would join it to a word in bold
        // print before it.
        let word = out.doc.metadata.format == Format::Docx;
        let directory = usize::try_from(zip.central_directory_start()).unwrap_or_default();
        let directory = zip.clone().into_inner().rest(directory).unwrap_or_default();
        let digest = format!("{}:", doctwill_core::sha256(directory));
        self.mark = format!("{}{digest}", if word { ";" } else { "Title: " });
        let charts = charts
            .into_iter()
            .filter_map(|(name, chart)| Some((name, chart?)));
        let mut parts: HashMap<String, String> = HashMap::new();
        if word {
            let charts: HashMap<_, _> = charts.collect();
            let mut ids = links(&mut zip, document, "chart")?;
            ids.extend(links(&mut zip, document, "chartEx")?);
            let mut marks = HashMap::new();
            for (id, part) in ids {
                if let Some(chart) = charts.get(part.as_str()) {
                    marks.insert(id, format!("{}{chart};", self.mark));
                    parts.insert(part, EMPTY.into());
                }
            }
            let xml = part_text(&mut zip, document)?;
            parts.insert(document.into(), marked(&xml, &marks)?);
        } else {
            parts.extend(charts.map(|(name, chart)| {
                let title = format!(
                    "<c:chartSpace xmlns:c=\"c\" xmlns:a=\"a\"><c:chart><c:title><c:tx><c:rich><a:p>\
                     <a:r><a:t>{digest}{chart};</a:t></a:r>\
                     </a:p></c:rich></c:tx></c:title></c:chart></c:chartSpace>"
                );
                (name.to_owned(), title)
            }));
            let names = zip.file_names().filter_map(|name| name.ok());
            let slides = names.filter(|name| name.starts_with("ppt/slides/"));
            let mut unseen = HashMap::new();
            for name in slides.map(|name| name.into_owned()).collect::<Vec<_>>() {
                let found = frames(&mut zip, &name);
                if let Err(error @ Error::Limit(..)) = &found {
                    out.warn(format!("Chart frames of {name} skipped: {error}"));
                }
                for (part, hidden) in found.unwrap_or_default() {
                    *unseen.entry(part).or_insert(true) &= hidden;
                }
                if extended {
                    let mut xml = part_text(&mut zip, &name)?;
                    for (from, to) in ORDINARY {
                        xml = xml.replace(from, to);
                    }
                    parts.insert(name, xml);
                }
            }
            unseen.retain(|_, hidden| *hidden);
            parts.extend(unseen.into_keys().map(|part| (part, EMPTY.into())));
        }
        // A chart that its own list of parts names twice, or that no part holds, stays out.
        if let Some(places) = places(&mut zip, &parts) {
            return Ok(Some(Exchange::Parts(places, parts)));
        }
        let mut copy = ZipWriter::new(Cursor::new(Vec::with_capacity(size)));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for i in 0..zip.len() {
            let file = zip.by_index(i).map_err(invalid)?;
            let name = file.name().map_err(invalid)?.into_owned();
            if let Some(content) = parts.get(&name) {
                copy.start_file(name, options).map_err(invalid)?;
                copy.write_all(content.as_bytes())?;
            } else {
                copy.raw_copy_file(file).map_err(invalid)?;
            }
        }
        let copy = copy.finish().map_err(invalid)?.into_inner();
        Ok(Some(Exchange::Copy(copy)))
    }

    /// Keeps the chart of an object, and gives its mark. Nothing for one without a table.
    pub fn keep(&mut self, mut alone: Alone) -> Option<String> {
        let (part, notes) = (alone.part.take()?, std::mem::take(&mut alone.notes));
        let mut chart = read(&part, alone.dates, &mut alone.lines()).ok()?;
        if !chart.tells() {
            return None;
        }
        chart.notes.extend(notes);
        chart.blocks_told = true;
        if self.charts.is_empty() {
            self.mark = format!("{}:", doctwill_core::sha256(part.as_bytes()));
        }
        self.charts.push(chart);
        Some(format!("{}{};", self.mark, self.charts.len() - 1))
    }

    /// The chart that has this mark.
    pub fn named(&self, name: &str) -> Option<usize> {
        let number = name.strip_prefix(&self.mark)?.strip_suffix(';')?;
        number
            .parse()
            .ok()
            .filter(|&number| number < self.charts.len())
    }

    /// Adds what the picture of a chart says about its trend lines, where the file has no text for it.
    pub fn fit(&mut self, chart: usize, picture: &[u8], read: impl FnOnce() -> Vec<String>) {
        let chart = &mut self.charts[chart];
        let lines = std::mem::take(&mut chart.fitted);
        if lines > 0 {
            // Many charts can have one picture.
            let said = self.fits.entry(doctwill_core::sha256(picture));
            let said = said.or_insert_with(read);
            chart.notes.extend(said.iter().take(2 * lines).cloned());
        }
    }

    /// Take the marks out of rendered text. Returns the charts they stand for.
    pub fn cut<'t>(&self, text: &'t str) -> (Cow<'t, str>, Vec<usize>) {
        let mut found = Vec::new();
        if self.charts.is_empty() {
            return (text.into(), found);
        }
        let mut pieces = text.split(self.mark.as_str());
        let mut kept = pieces.next().unwrap_or("").to_owned();
        for piece in pieces {
            let (chart, mut rest) = piece.split_once(';').unwrap_or((piece, ""));
            found.extend(
                chart
                    .parse()
                    .ok()
                    .filter(|&n: &usize| n < self.charts.len()),
            );
            // A link around nothing but the mark goes with it, and so does its line.
            rest = marks::close_up(&mut kept, rest);
            if rest.is_empty() {
                continue;
            }
            if kept.is_empty() || kept.ends_with('\n') {
                rest = rest.trim_start_matches('\n');
            } else if !kept.ends_with(' ') && rest.starts_with(|c| !matches!(c, ' ' | '\n')) {
                // The drawing stood between two words.
                kept.push(' ');
            }
            kept.push_str(rest);
        }
        // Nothing but the Markdown signs of a heading or list around a mark.
        if !found.is_empty() && marks::bare(&kept) {
            kept.clear();
        }
        (kept.trim().to_owned().into(), found)
    }

    /// `parent` is the zero-based table and the one-based cell around the drawing.
    pub fn emit(
        &self,
        chart: usize,
        out: &mut Builder,
        source: &Source,
        parent: Option<(usize, usize, usize)>,
    ) -> Result<()> {
        self.charts[chart].emit(out, source, None, parent)
    }
}
