//! Charts drawn on visible worksheets, and visible chartsheets.
use super::{
    MAX_NESTING, child,
    concealed::{Lines, Workbook},
    load, one_line, part_text, read, sentence,
    tables::Chart,
};
use crate::{
    office::{pictures::written, sheet_title},
    room,
    sheet_media::{attribute, corner, links, moves_with_cells},
    spreadsheet::address,
    visibility::{Folds, Hidden, away, hides},
};
use doctwill_core::{Builder, Result, Source, invalid};
use office_oxide::core::markdown::escape_text;
use ooxml_numfmt::DateSystem;
use roxmltree::Node;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Cursor,
};
use zip::ZipArchive;

const WORKBOOK: &str = "xl/workbook.xml";

/// Charts of one workbook. Each part is read once.
pub(crate) struct Sheets<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    /// The hidden rows and columns of the sheets that series refer to.
    book: Workbook<'a, Cursor<&'a [u8]>>,
    dates: DateSystem,
    /// The sheets and drawings so far. A drawing belongs to one sheet.
    read: HashSet<String>,
    charts: HashMap<String, Option<Chart>>,
}

struct Frame {
    part: String,
    name: String,
    /// Alternative text written by the author.
    text: String,
    from: Option<(u32, u32)>,
    to: Option<(u32, u32)>,
}

impl Frame {
    /// Writes a chart in this place of a sheet. Gives the limit that leaves no room for it.
    fn write(&self, out: &mut Builder, sheet: &str, chart: &Chart) -> Result<Option<room::Limit>> {
        let source = Source::Sheet {
            sheet: sheet.into(),
            row: self.from.map(|(row, _)| row as usize + 1),
        };
        let place = self.place(sheet);
        room::whole(out, |out| chart.emit(out, &source, Some(&place), None))
    }

    /// The drawing and its cells in one phrase, such as `Chart 1, Sales!B2:H17.`
    fn place(&self, sheet: &str) -> String {
        let plain = sheet.starts_with(|c: char| c.is_ascii_alphabetic())
            && sheet
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_');
        let mut place = escape_text(&self.name);
        place += &if plain {
            format!(", {sheet}")
        } else {
            format!(", '{}'", sheet.replace('\'', "''"))
        };
        if let Some((row, column)) = self.from {
            place += &format!("!{}", address(row, column));
        }
        if let Some((row, column)) = self.to {
            place += &format!(":{}", address(row, column));
        }
        place.push('.');
        if !self.text.is_empty() {
            place += " Alt text: ";
            place += &sentence(escape_text(&self.text));
        }
        place
    }
}

/// `folds` is what hides a chart of this sheet besides the chart itself and the groups around it.
fn frame(
    node: Node<'_, '_>,
    charts: &BTreeMap<String, String>,
    folds: Option<&Folds>,
) -> Option<Frame> {
    let mut around = node.ancestors().take(MAX_NESTING);
    // The fallback repeats the choice for readers that do not know it.
    let ends = |name: &str| name.ends_with("Anchor") || name == "Fallback";
    let anchor = around.find(|n| ends(n.tag_name().name()))?;
    if anchor.tag_name().name() == "Fallback"
        || hides(node)
        || folds.is_some_and(|folds| folds.hide(moves_with_cells(anchor)))
    {
        return None;
    }
    let data = child(child(node, "graphic")?, "graphicData")?;
    let id = attribute(child(data, "chart")?, "id")?;
    let properties = child(node, "nvGraphicFramePr").and_then(|p| child(p, "cNvPr"));
    let property = |key| one_line(properties.and_then(|p| p.attribute(key)).unwrap_or(""));
    Some(Frame {
        part: charts.get(id)?.clone(),
        name: Some(property("name"))
            .filter(|n| !n.is_empty())
            .unwrap_or("Chart".into()),
        text: properties
            .and_then(|p| p.attribute("descr"))
            .filter(|s| written(s))
            .map(one_line)
            .unwrap_or_default(),
        from: corner(anchor, "from"),
        to: corner(anchor, "to"),
    })
}

/// A chart of a workbook from before 2007 that shows, with the part that was made of its records.
pub(crate) struct Old<'a> {
    pub part: &'a str,
    /// The texts that somebody put on it.
    pub notes: Vec<String>,
    /// The cells of its upper left and its lower right corner.
    pub corners: [Option<(u32, u32)>; 2],
    pub description: Option<&'a str>,
}

/// Writes such a chart. Gives the limit that leaves no room for it.
pub(crate) fn old(
    out: &mut Builder,
    sheet: &str,
    old: Old<'_>,
    dates: DateSystem,
    lines: &mut dyn Lines,
) -> Result<Option<room::Limit>> {
    let mut chart = match read(old.part, dates, lines) {
        Ok(chart) => chart,
        Err(error) => {
            out.warn(format!("A chart on sheet {sheet} skipped: {error}"));
            return Ok(None);
        }
    };
    chart.notes = old.notes;
    chart.blocks_told = true;
    let frame = Frame {
        part: String::new(),
        name: "Chart".into(),
        text: (old.description.filter(|text| written(text)))
            .map(one_line)
            .unwrap_or_default(),
        from: old.corners[0],
        to: old.corners[1],
    };
    frame.write(out, sheet, &chart)
}

impl<'a> Sheets<'a> {
    /// `known` are the visible sheets that the reader scanned already, by name. `budget` is the
    /// size of the parts of other sheets that may be scanned for hidden rows and columns.
    pub fn open(
        bytes: &'a [u8],
        dates: DateSystem,
        known: &'a HashMap<String, Hidden>,
        budget: u64,
    ) -> Result<Self> {
        let zip = ZipArchive::new(Cursor::new(bytes)).map_err(invalid)?;
        Ok(Self {
            book: Workbook::new(zip.clone(), Some(known), budget),
            zip,
            dates,
            read: HashSet::new(),
            charts: HashMap::new(),
        })
    }

    fn frames(&mut self, part: &str, sheet: Option<&Hidden>) -> Result<Vec<Frame>> {
        let mut frames = Vec::new();
        if !self.read.insert(part.into()) {
            return Ok(frames);
        }
        let mut drawings: Vec<_> = links(&mut self.zip, part, "drawing")?
            .into_values()
            .collect();
        drawings.sort();
        let mut folds = None;
        for drawing in drawings {
            if !self.read.insert(drawing.clone()) {
                continue;
            }
            let mut charts = links(&mut self.zip, &drawing, "chart")?;
            charts.extend(links(&mut self.zip, &drawing, "chartEx")?);
            if charts.is_empty() {
                continue;
            }
            let xml = part_text(&mut self.zip, &drawing)?;
            let doc = crate::tree::parse(&xml)?;
            let folds = folds.get_or_insert_with(|| sheet.map(Hidden::folds_of_pictures));
            let nodes = doc
                .descendants()
                .filter(|n| n.tag_name().name() == "graphicFrame");
            frames.extend(nodes.filter_map(|n| frame(n, &charts, folds.as_ref())));
        }
        // Reading order on the sheet rather than the order of creation.
        frames.sort_by_key(|f| f.from);
        Ok(frames)
    }

    /// Write the charts of one sheet, or of a chartsheet, which hides none and is given as `None`.
    /// An unreadable drawing or chart part is reported and leaves the rest of the workbook intact.
    pub fn emit(
        &mut self,
        out: &mut Builder,
        sheet: &str,
        part: &str,
        hidden: Option<&Hidden>,
    ) -> Result<()> {
        let frames = self.frames(part, hidden).unwrap_or_else(|error| {
            out.warn(format!("Charts on sheet {sheet} skipped: {error}"));
            Vec::new()
        });
        let mut lost = None;
        for frame in frames {
            if !self.charts.contains_key(&frame.part) {
                let chart = load(&mut self.zip, &frame.part, self.dates, &mut self.book)
                    .inspect_err(|error| out.warn(format!("{} skipped: {error}", frame.part)));
                let mut chart = chart.ok();
                let skipped = chart
                    .iter_mut()
                    .flat_map(|c| std::mem::take(&mut c.skipped));
                for warning in skipped.chain(self.book.skipped()).collect::<Vec<_>>() {
                    out.warn(warning);
                }
                self.charts.insert(frame.part.clone(), chart);
            }
            let Some(Some(chart)) = self.charts.get(&frame.part) else {
                continue;
            };
            if let Some(limit) = frame.write(out, sheet, chart)? {
                lost.get_or_insert((0, limit)).0 += 1;
            }
        }
        if let Some((count, limit)) = lost {
            room::missing(out, "chart", &format!("sheet {sheet}"), count, limit);
        }
        Ok(())
    }

    /// The visible chartsheets by name and part.
    fn listed(&mut self) -> Result<Vec<(String, String)>> {
        let parts = links(&mut self.zip, WORKBOOK, "chartsheet")?;
        if parts.is_empty() {
            return Ok(Vec::new());
        }
        let xml = part_text(&mut self.zip, WORKBOOK)?;
        let doc = crate::tree::parse(&xml)?;
        let sheets = doc
            .descendants()
            .filter(|n| n.tag_name().name() == "sheet" && !away(n.attribute("state")));
        let sheet = |node| {
            let part = parts.get(attribute(node, "id")?)?;
            Some((node.attribute("name")?.to_owned(), part.clone()))
        };
        Ok(sheets.filter_map(sheet).collect())
    }

    /// Write the visible chartsheets, which hold a chart and no cells, after the
    /// worksheets so that those keep their numbers. Returns the names.
    pub fn chartsheets(
        &mut self,
        out: &mut Builder,
        worksheets: usize,
        markers: bool,
    ) -> Result<Vec<String>> {
        let sheets = self.listed().unwrap_or_else(|error| {
            out.warn(format!("Chartsheets skipped: {error}"));
            Vec::new()
        });
        let mut names = Vec::new();
        let mut lost = None;
        for (name, part) in sheets {
            let begin = out.place();
            if markers {
                out.mark("sheet", worksheets + names.len() + 1);
            }
            if let Some(limit) = room::whole(out, |out| sheet_title(out, &name, markers))? {
                out.back(begin);
                lost.get_or_insert((name, 0, limit)).1 += 1;
                continue;
            }
            self.emit(out, &name, &part, None)?;
            names.push(name);
        }
        if let Some((first, count, limit)) = lost {
            room::left_out(out, &first, count, limit);
        }
        Ok(names)
    }
}
