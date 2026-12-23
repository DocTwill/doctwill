//! The pictures and charts of an old workbook as the drawing parts of a new one.
use super::{Caps, LINKS, Relation, inside, parts::Parts, relations, spend};
use crate::xls_records::{Blip, Records, long, word};
use doctwill_core::{Error, Result};
use flate2::read::ZlibDecoder;
use std::{collections::HashMap, io::Read};

/// Excel holds no larger metafile. One that says otherwise only fills the memory.
const METAFILE: u64 = 64 << 20;
const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const SHAPES: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const CHARTS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";

/// The first bytes of a picture without a head of its own, which programs look for.
fn front(blip: &Blip<'_>, file: &[u8]) -> Option<Vec<u8>> {
    match blip.kind {
        // WMF: a head with the size of the picture, in twentieths of a point or a coarser unit
        0xf01b if !file.starts_with(b"\xd7\xcd\xc6\x9a") => {
            let side = |at| long(blip.head, at).map(|side| (side as i32).max(0) as u32);
            let (width, height) = (side(20)?, side(24)?);
            if width == 0 || height == 0 {
                return Some(Vec::new());
            }
            let mut unit = 1440;
            let scaled = |side: u32, unit: u32| u64::from(side) * u64::from(unit) / 914_400;
            while unit > 1 && scaled(width.max(height), unit) > i16::MAX as u64 {
                unit /= 2;
            }
            let [width, height] = [width, height].map(|side| scaled(side, unit) as u16);
            let words = [0xcdd7, 0x9ac6, 0, 0, 0, width, height, unit as u16, 0, 0];
            let sum = words.iter().fold(0, |sum, word| sum ^ word);
            let words = words.into_iter().chain([sum]);
            Some(words.flat_map(u16::to_le_bytes).collect())
        }
        // A bitmap: how long the file is and where its points begin
        0xf01f => {
            let size = long(file, 0)?;
            let (depth, used, entry) = match size {
                12 => (word(file, 10)?, 0, 3),
                40.. => (word(file, 14)?, long(file, 32)?, 4),
                _ => return None,
            };
            let masks = if size == 40 && long(file, 16)? == 3 {
                12
            } else {
                0
            };
            let colors = match (used, depth) {
                (0, 1..=8) => 1 << depth,
                (used, _) => used.min(256),
            };
            let start = 14 + size.checked_add(masks + colors * entry)?;
            let length = (file.len() as u32).checked_add(14)?;
            let words = [length, 0, start].map(u32::to_le_bytes);
            Some([b"BM", words.as_flattened()].concat())
        }
        // PICT: 512 bytes for the program that wrote it
        0xf01c => Some(vec![0; 512]),
        _ => Some(Vec::new()),
    }
}

pub(super) struct Art<'a> {
    records: &'a Records,
    blips: Vec<Option<Blip<'a>>>,
    /// The parts of the pictures that are written, by their numbers.
    files: HashMap<u32, Option<String>>,
    /// The numbers of the charts, by the places where their records begin.
    pub charts: HashMap<usize, usize>,
    /// How many pictures and charts there are on all sheets.
    count: usize,
}

impl<'a> Art<'a> {
    pub fn new(records: &'a Records) -> Self {
        Self {
            records,
            blips: records.blips(),
            files: HashMap::new(),
            charts: HashMap::new(),
            count: 0,
        }
    }

    /// The name of the part with a picture. It is written when the first drawing shows it.
    fn file(&mut self, parts: &mut Parts, number: u32) -> Result<Option<String>> {
        if let Some(known) = self.files.get(&number) {
            return Ok(known.clone());
        }
        let blip = (number as usize).checked_sub(1);
        let blip = blip.and_then(|at| self.blips.get(at)?.as_ref());
        let mut name = None;
        if let Some(blip) = blip {
            let mut plain = Vec::new();
            // A metafile is packed, unless its head says that it is not.
            let packed = matches!(blip.kind, 0xf01a..=0xf01c) && blip.head.get(32) != Some(&0xfe);
            let file = match packed {
                true => {
                    let reader = ZlibDecoder::new(blip.file).take(METAFILE);
                    let mut reader = reader;
                    // What can be read of a damaged one is kept.
                    _ = reader.read_to_end(&mut plain);
                    &plain[..]
                }
                false => blip.file,
            };
            if let Some(front) = front(blip, file).filter(|_| !file.is_empty()) {
                let ending = match blip.kind {
                    0xf01a => "emf",
                    0xf01b => "wmf",
                    0xf01c => "pict",
                    0xf01e => "png",
                    0xf01f => "bmp",
                    0xf029 => "tiff",
                    _ => "jpeg",
                };
                let part = format!("media/image{number}.{ending}");
                parts.add(format!("xl/{part}"), &[&front, file])?;
                name = Some(part);
            }
        }
        self.files.insert(number, name.clone());
        Ok(name)
    }

    /// The link to a chart.
    fn chart(&self, start: usize) -> Option<Relation<'static>> {
        let number = self.charts.get(&start)?;
        Some(inside("chart", format!("../charts/chart{number}.xml")))
    }

    /// Writes the drawing of a sheet. `chart` is where the records of the chart begin for a sheet
    /// that is one. False when nothing is drawn on the sheet.
    pub fn write(
        &mut self,
        parts: &mut Parts,
        number: usize,
        index: usize,
        chart: Option<usize>,
        caps: &Caps,
        room: &mut usize,
    ) -> Result<bool> {
        let mut anchors = Vec::new();
        let mut list: Vec<Relation<'static>> = Vec::new();
        let records = self.records;
        if let Some(chart) = chart.and_then(|start| self.chart(start)) {
            list.push(chart);
            anchors.push(([None, None], false, None, true));
        }
        for drawn in records.drawn(index) {
            let mut kinds = Vec::new();
            match drawn.chart {
                // Its picture, if it has one, is only a copy of it.
                Some(start) => kinds.extend(self.chart(start)),
                None => {
                    for &picture in drawn.pictures {
                        if let Some(part) = self.file(parts, picture)? {
                            kinds.push(inside("image", format!("../{part}")));
                        }
                    }
                }
            }
            self.count += kinds.len();
            if self.count > caps.annotations {
                return Err(Error::Limit("max_annotations", caps.annotations));
            }
            for relation in kinds {
                list.push(relation);
                let chart = drawn.chart.is_some();
                anchors.push((drawn.corners, drawn.hidden, drawn.description, chart));
            }
        }
        if list.is_empty() {
            return Ok(false);
        }
        parts.begin(format!("xl/drawings/drawing{number}.xml"));
        parts.write(format_args!(
            "<xdr:wsDr xmlns:xdr=\"{DRAWING}\" xmlns:a=\"{SHAPES}\" xmlns:r=\"{LINKS}\">"
        ));
        for ((corners, hidden, description, chart), id) in anchors.into_iter().zip(1..) {
            let anchor = match corners {
                [Some(_), Some(_)] => "twoCellAnchor",
                _ => "absoluteAnchor",
            };
            parts.write(format_args!("<xdr:{anchor}>"));
            if let [Some(first), Some(last)] = corners {
                for ((row, column), corner) in [(first, "from"), (last, "to")] {
                    parts.write(format_args!(
                        "<xdr:{corner}><xdr:col>{column}</xdr:col><xdr:row>{row}</xdr:row></xdr:{corner}>"
                    ));
                }
            }
            let (outer, inner) = match chart {
                true => ("graphicFrame", "nvGraphicFramePr"),
                false => ("pic", "nvPicPr"),
            };
            let flag = if hidden { "\" hidden=\"1" } else { "" };
            parts.write(format_args!(
                "<xdr:{outer}><xdr:{inner}><xdr:cNvPr id=\"{id}\" name=\"{flag}\""
            ));
            // One shape with several pictures has one description.
            if let Some(description) = description.filter(|text| spend(room, text.len())) {
                parts.raw(b" descr=\"");
                parts.value(description);
                parts.raw(b"\"");
            }
            parts.write(format_args!("/></xdr:{inner}>"));
            match chart {
                true => parts.write(format_args!(
                    "<a:graphic><a:graphicData uri=\"{CHARTS}\"><c:chart xmlns:c=\"{CHARTS}\" \
                     r:id=\"rId{id}\"/></a:graphicData></a:graphic>"
                )),
                false => parts.write(format_args!(
                    "<xdr:blipFill><a:blip r:embed=\"rId{id}\"/></xdr:blipFill>"
                )),
            }
            parts.write(format_args!("</xdr:{outer}></xdr:{anchor}>"));
        }
        parts.raw(b"</xdr:wsDr>");
        parts.end()?;
        relations(
            parts,
            format!("xl/drawings/_rels/drawing{number}.xml.rels"),
            &list,
        )?;
        Ok(true)
    }
}
