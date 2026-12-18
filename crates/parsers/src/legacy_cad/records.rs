//! Drawings of AutoCAD 2.0 to Release 9 (1984 to 1988): plain records without
//! handles, checksums or compression. The layout follows the descriptions that
//! <https://github.com/michal-josef-spacek> places in the public domain, one
//! repository for each release, such as CAD-Format-DWG-AC1003.
//!
//! The records become R12 DXF text, so placement, blocks and annotation take
//! the same path as in every other drawing. A record that is not used up to
//! its last byte was not understood. It is counted and left out.
use super::Normalized;
use doctwill_core::{Error, Result};
use std::{collections::HashMap, fmt::Display, io::Write, iter, ops::Range};

const REPEAT: u8 = 5;
const REPEAT_END: u8 = 6;
const LOAD: u8 = 10;
const BLOCK: u8 = 12;
const BLOCK_END: u8 = 13;
const INSERT: u8 = 14;
const ATTRIBUTE: u8 = 16;
const SEQUENCE_END: u8 = 17;
const JUMP: u8 = 18;
const POLYLINE: u8 = 19;
const VERTEX: u8 = 20;

#[derive(Clone, Copy)]
enum Field {
    /// Two coordinates at the elevation of the entity.
    Point,
    /// A point that has its own height if this option is set.
    Corner(u16),
    Real,
    Angle,
    Byte,
    Short,
    Text,
    /// Rows of the block and text style tables.
    Block,
    Style,
    /// The position of the record that opened a sequence.
    Owner,
    Unknown,
}

type Fields = &'static [(u16, Field)];

/// The DXF name of an entity, the fields it always has and those that exist if
/// their option is set, in stored order and with their DXF group codes.
fn layout(kind: u8) -> Option<(&'static str, Fields, Fields)> {
    use Field::*;
    Some(match kind {
        1 => ("LINE", &[(10, Point), (11, Point)], &[]),
        2 => ("POINT", &[(10, Point)], &[]),
        3 => ("CIRCLE", &[(10, Point), (40, Real)], &[]),
        4 => (
            "SHAPE",
            &[(10, Point), (40, Real), (2, Byte)],
            &[(50, Angle), (7, Style)],
        ),
        7 => (
            "TEXT",
            &[(10, Point), (40, Real), (1, Text)],
            &[
                (50, Angle),
                (41, Real),
                (51, Angle),
                (7, Style),
                (71, Byte),
                (72, Byte),
                (11, Point),
            ],
        ),
        8 => (
            "ARC",
            &[(10, Point), (40, Real), (50, Angle), (51, Angle)],
            &[],
        ),
        9 | 11 => (
            if kind == 9 { "TRACE" } else { "SOLID" },
            &[(10, Point), (11, Point), (12, Point), (13, Point)],
            &[],
        ),
        BLOCK => ("BLOCK", &[(10, Point)], &[]),
        BLOCK_END => ("ENDBLK", &[], &[]),
        INSERT => (
            "INSERT",
            &[(2, Block), (10, Point)],
            &[
                (41, Real),
                (42, Real),
                (50, Angle),
                (43, Real),
                (70, Short),
                (71, Short),
                (44, Real),
                (45, Real),
            ],
        ),
        15 | ATTRIBUTE => (
            if kind == 15 { "ATTDEF" } else { "ATTRIB" },
            if kind == 15 {
                &[
                    (10, Point),
                    (40, Real),
                    (1, Text),
                    (3, Text),
                    (2, Text),
                    (70, Byte),
                ]
            } else {
                &[(10, Point), (40, Real), (1, Text), (2, Text), (70, Byte)]
            },
            &[
                (0, Unknown),
                (50, Angle),
                (41, Real),
                (51, Angle),
                (7, Style),
                (71, Byte),
                (72, Byte),
                (11, Point),
            ],
        ),
        SEQUENCE_END => ("SEQEND", &[(0, Owner)], &[]),
        POLYLINE => ("POLYLINE", &[], &[(70, Byte), (40, Real), (41, Real)]),
        VERTEX => (
            "VERTEX",
            &[(10, Point)],
            &[(40, Real), (41, Real), (42, Real), (70, Byte), (50, Angle)],
        ),
        // Later releases store the line in space as an ordinary LINE.
        21 => ("LINE", &[(10, Corner(0)), (11, Corner(1))], &[]),
        22 => (
            "3DFACE",
            &[
                (10, Corner(0)),
                (11, Corner(1)),
                (12, Corner(2)),
                (13, Corner(3)),
            ],
            &[],
        ),
        23 => (
            "DIMENSION",
            &[(2, Block), (10, Point), (11, Point)],
            &[
                (12, Point),
                (70, Byte),
                (1, Text),
                (13, Point),
                (14, Point),
                (15, Point),
                (16, Point),
                (40, Real),
                (50, Angle),
            ],
        ),
        _ => return None,
    })
}

/// The bytes of a record that are still to be read.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (value, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*value)
    }
    fn byte(&mut self) -> Option<u8> {
        self.take().map(|[value]| value)
    }
    fn short(&mut self) -> Option<u16> {
        self.take().map(u16::from_le_bytes)
    }
    fn long(&mut self) -> Option<usize> {
        self.take().map(|value| u32::from_le_bytes(value) as usize)
    }
    fn real(&mut self) -> Option<f64> {
        self.take()
            .map(f64::from_le_bytes)
            .filter(|v| v.is_finite())
    }
    fn text(&mut self) -> Option<&'a [u8]> {
        let size = self.short()?;
        let (text, rest) = self.0.split_at_checked(size.into())?;
        self.0 = rest;
        Some(terminated(text))
    }
}

/// Text ends at its first zero byte.
fn terminated(text: &[u8]) -> &[u8] {
    text.split(|byte| *byte == 0).next().unwrap_or_default()
}

struct Record<'a> {
    at: usize,
    kind: u8,
    erased: bool,
    mode: u8,
    body: &'a [u8],
}

impl<'a> Record<'a> {
    fn read(file: &'a [u8], at: usize, end: usize) -> Option<Self> {
        let bytes = file.get(at..end)?;
        let [kind, mode, low, high] = *bytes.first_chunk()?;
        Some(Self {
            at,
            kind: kind & 0x7f,
            erased: kind & 0x80 != 0,
            mode,
            body: bytes.get(4..u16::from_le_bytes([low, high]).into())?,
        })
    }
    fn end(&self) -> usize {
        self.at + 4 + self.body.len()
    }
}

struct Layer<'a> {
    name: &'a [u8],
    frozen: bool,
    // Negative while the layer is switched off.
    color: i16,
}

struct Style<'a> {
    name: &'a [u8],
    font: &'a [u8],
    big_font: &'a [u8],
}

struct Drawing<'a> {
    file: &'a [u8],
    model: Range<usize>,
    definitions: Range<usize>,
    // Entities that outgrew their place in the model.
    moved: Range<usize>,
    blocks: Vec<Vec<u8>>,
    // Table rows by the place of their definition. A block that was defined
    // again leaves its old definition behind, to which no row points.
    starts: HashMap<usize, usize>,
    layers: Vec<Layer<'a>>,
    styles: Vec<Style<'a>>,
    linetypes: Vec<&'a [u8]>,
}

impl<'a> Drawing<'a> {
    /// The header gives the place of each section and the size of each table
    /// row, so one reader serves every release.
    fn open(file: &'a [u8]) -> Option<Self> {
        // A signature of 12 bytes, 8 bytes of counts, then the places.
        let mut header = Cursor(file.get(20..)?);
        let section = |start: usize, size: usize| {
            let range = start..start.checked_add(size)?;
            file.get(range.clone()).map(|_| range)
        };
        let start = header.long()?;
        let model = section(start, header.long()?.checked_sub(start)?)?;
        let definitions = section(header.long()?, header.long()? & 0xff_ffff)?;
        let moved = match (header.long()?, header.long()? & 0xff_ffff) {
            // Release 2.10 states a size for a section it does not have.
            (0, _) => 0..0,
            (start, size) => section(start, size)?,
        };
        let mut table = |least: usize| {
            let (size, rows) = (header.short()?, header.short()?);
            header.short()?;
            let size = usize::from(size);
            let range = section(header.long()?, size.checked_mul(rows.into())?)?;
            (size >= least).then(|| file[range].chunks_exact(size))
        };
        let name = |row: &'a [u8]| terminated(&row[1..33]);
        let short = |row: &[u8], at: usize| i16::from_le_bytes([row[at], row[at + 1]]);

        let mut starts = HashMap::new();
        let mut blocks = Vec::new();
        for (index, row) in table(37)?.enumerate() {
            starts.insert(Cursor(&row[33..]).long()? & 0xff_ffff, index);
            let mut name = name(row).to_vec();
            // Dimensions and hatches share one name such as *D. Their place in
            // the table tells them apart.
            if name.starts_with(b"*") && !name.last().is_some_and(u8::is_ascii_digit) {
                name.extend(index.to_string().bytes());
            }
            blocks.push(name);
        }
        Some(Self {
            file,
            model,
            definitions,
            moved,
            blocks,
            starts,
            layers: table(37)?
                .map(|row| Layer {
                    name: name(row),
                    frozen: row[0] & 1 != 0,
                    color: short(row, 33),
                })
                .collect(),
            styles: table(130)?
                .map(|row| Style {
                    name: name(row),
                    font: terminated(&row[66..130]),
                    big_font: terminated(row.get(130..194).unwrap_or_default()),
                })
                .collect(),
            linetypes: table(33)?.map(name).collect(),
        })
    }

    /// Records in drawing order. An entity that outgrew its place leaves a
    /// jump to the end of the file, where a second jump leads back. A stream
    /// that breaks off ends with the position of the break.
    fn walk<'s>(
        &'s self,
        range: &Range<usize>,
        seen: &'s mut [bool],
    ) -> impl Iterator<Item = std::result::Result<Record<'a>, usize>> + 's {
        let (mut at, mut end) = (range.start, range.end);
        iter::from_fn(move || {
            loop {
                // Each record is read once, so a circle of jumps ends.
                if at >= end || std::mem::replace(&mut seen[at], true) {
                    return None;
                }
                let here = at;
                let Some(record) = Record::read(self.file, at, end) else {
                    end = at;
                    return Some(Err(here));
                };
                at = record.end();
                if record.kind != JUMP {
                    return Some(Ok(record));
                }
                let Some(target) = self.target(record.body) else {
                    end = at;
                    return Some(Err(here));
                };
                (at, end) = target;
            }
        })
    }

    /// The table row of a block definition.
    fn row(&self, record: &Record<'_>) -> Option<usize> {
        let start = record.at.checked_sub(self.definitions.start)?;
        self.starts.get(&start).copied()
    }

    fn target(&self, body: &[u8]) -> Option<(usize, usize)> {
        let address = Cursor(body).long()?;
        let (stream, at) = match address >> 24 {
            0x80 => (&self.moved, self.moved.start + (address & 0xff_ffff)),
            0 => (&self.model, address),
            _ => return None,
        };
        // A jump back can lead to the end of the model.
        (stream.start <= at && at <= stream.end).then_some((at, stream.end))
    }
}

struct Writer<'a> {
    drawing: &'a Drawing<'a>,
    text: Vec<u8>,
    // A polyline or an insert whose vertices or attributes follow.
    open: Option<u8>,
    foreign: bool,
    unread: usize,
    repeats: usize,
    broken: Option<usize>,
}

impl Writer<'_> {
    fn pair(&mut self, code: u16, value: impl Display) {
        writeln!(self.text, "{code}\n{value}").expect("memory");
    }
    fn real(&mut self, code: u16, value: f64) {
        // The debug form is exact and stays short for extreme numbers.
        self.pair(code, format_args!("{value:?}"));
    }
    /// A control character is written as a caret and a letter.
    fn string(&mut self, code: u16, value: &[u8]) {
        self.foreign |= !value.is_ascii();
        writeln!(self.text, "{code}").expect("memory");
        // The second byte of an East Asian character can look like a caret.
        let mut inside = false;
        for &byte in value {
            match byte {
                b'^' if !inside => self.text.extend(b"^ "),
                0..32 => self.text.extend([b'^', byte + 64]),
                _ => self.text.push(byte),
            }
            inside = byte >= 0x80 && !inside;
        }
        self.text.push(b'\n');
    }
    fn section(&mut self, name: &str) {
        self.pair(0, "SECTION");
        self.pair(2, name);
    }

    fn tables(&mut self) {
        let drawing = self.drawing;
        self.section("TABLES");
        self.pair(0, "TABLE");
        self.pair(2, "LAYER");
        for layer in &drawing.layers {
            self.pair(0, "LAYER");
            self.string(2, layer.name);
            self.pair(70, u8::from(layer.frozen));
            self.pair(62, layer.color);
        }
        self.pair(0, "ENDTAB");
        self.pair(0, "TABLE");
        self.pair(2, "STYLE");
        // A shape library is a row without a name.
        for style in drawing.styles.iter().filter(|style| !style.name.is_empty()) {
            self.pair(0, "STYLE");
            self.string(2, style.name);
            self.pair(70, 0);
            self.string(3, style.font);
            self.string(4, style.big_font);
        }
        self.pair(0, "ENDTAB");
        self.pair(0, "ENDSEC");
    }

    fn close(&mut self) {
        if self.open.take().is_some() {
            self.pair(0, "SEQEND");
        }
    }

    fn field(
        &mut self,
        body: &mut Cursor<'_>,
        code: u16,
        field: Field,
        options: u16,
        z: f64,
    ) -> Option<()> {
        let drawing = self.drawing;
        match field {
            Field::Point | Field::Corner(_) => {
                let (x, y) = (body.real()?, body.real()?);
                let z = match field {
                    Field::Corner(bit) if options >> bit & 1 != 0 => body.real()?,
                    _ => z,
                };
                for (axis, value) in (0..).step_by(10).zip([x, y, z]) {
                    self.real(code + axis, value);
                }
            }
            Field::Real => self.real(code, body.real()?),
            Field::Angle => self.real(code, body.real()?.to_degrees()),
            Field::Byte => self.pair(code, body.byte()?),
            Field::Short => self.pair(code, body.short()?),
            Field::Text => self.string(code, body.text()?),
            Field::Block => self.string(code, drawing.blocks.get(usize::from(body.short()?))?),
            Field::Style => {
                let style = drawing.styles.get(usize::from(body.byte()?))?;
                self.string(code, style.name);
            }
            Field::Owner => {
                body.long()?;
            }
            Field::Unknown => return None,
        }
        Some(())
    }

    fn entity(&mut self, record: &Record<'_>) -> Option<()> {
        let drawing = self.drawing;
        let (name, always, optional) = layout(record.kind)?;
        let mut body = Cursor(record.body);
        let layer = drawing.layers.get(usize::from(body.short()?))?;
        let options = body.short()?;
        self.pair(0, name);
        self.pair(5, format_args!("{:X}", record.at));
        self.string(8, layer.name);
        if record.mode & 1 != 0 {
            self.pair(62, body.byte()?);
        }
        if record.mode & 2 != 0 {
            let name = match body.byte()? {
                255 => b"BYBLOCK",
                index => *drawing.linetypes.get(usize::from(index))?,
            };
            self.string(6, name);
        }
        let z = if record.mode & 4 != 0 {
            body.real()?
        } else {
            0.
        };
        if record.mode & 8 != 0 {
            self.real(39, body.real()?);
        }
        let follows = record.kind == POLYLINE || record.kind == INSERT && record.mode & 0x80 != 0;
        if follows {
            self.pair(66, 1);
        }
        if record.kind == BLOCK {
            self.string(2, &drawing.blocks[drawing.row(record)?]);
        }
        for &(code, field) in always {
            self.field(&mut body, code, field, options, z)?;
        }
        for (bit, &(code, field)) in optional.iter().enumerate() {
            if options >> bit & 1 != 0 {
                self.field(&mut body, code, field, options, z)?;
            }
        }
        if !body.0.is_empty() {
            return None;
        }
        self.open = follows.then_some(record.kind).or(self.open);
        Some(())
    }

    /// One stream of records, inside block definitions or outside of them.
    fn stream(&mut self, definitions: bool, seen: &mut [bool], max: usize) -> Result<()> {
        let drawing = self.drawing;
        let range = if definitions {
            &drawing.definitions
        } else {
            &drawing.model
        };
        let (mut inside, mut replaced) = (false, false);
        for record in drawing.walk(range, seen) {
            let record = match record {
                Ok(record) => record,
                Err(at) => {
                    self.broken = Some(at);
                    break;
                }
            };
            if record.kind == BLOCK {
                replaced = definitions && drawing.row(&record).is_none();
            }
            if record.erased || replaced {
                continue;
            }
            let expected = match record.kind {
                VERTEX => self.open == Some(POLYLINE),
                ATTRIBUTE => self.open == Some(INSERT),
                SEQUENCE_END => self.open.is_some(),
                _ => {
                    self.close();
                    match record.kind {
                        BLOCK => definitions && !inside,
                        BLOCK_END => inside,
                        _ => inside == definitions,
                    }
                }
            };
            let before = self.text.len();
            let read = match record.kind {
                // The name of a shape library draws nothing.
                REPEAT | LOAD => Some(()),
                REPEAT_END => {
                    self.repeats += 1;
                    Some(())
                }
                _ if expected => self.entity(&record),
                _ => None,
            };
            if read.is_none() {
                self.text.truncate(before);
                self.unread += 1;
                continue;
            }
            match record.kind {
                BLOCK => inside = true,
                BLOCK_END => inside = false,
                SEQUENCE_END => self.open = None,
                _ => (),
            }
            if self.text.len() > max {
                return Err(Error::Limit("max_archive_bytes", max));
            }
        }
        self.close();
        if inside {
            self.pair(0, "ENDBLK");
        }
        Ok(())
    }
}

/// Convert an early drawing, or return nothing if its header does not describe
/// this file.
pub(super) fn normalize(
    file: &[u8],
    encoding: Option<&str>,
    max: usize,
) -> Result<Option<Normalized>> {
    let Some(drawing) = Drawing::open(file) else {
        return Ok(None);
    };
    let mut out = Writer {
        drawing: &drawing,
        text: Vec::new(),
        open: None,
        foreign: false,
        unread: 0,
        repeats: 0,
        broken: None,
    };
    let mut seen = vec![false; file.len()];
    out.section("HEADER");
    out.pair(9, "$ACADVER");
    out.pair(1, "AC1009");
    if encoding.is_none() {
        out.pair(9, "$DWGCODEPAGE");
        out.pair(3, "dos437");
    }
    out.pair(0, "ENDSEC");
    out.tables();
    out.section("BLOCKS");
    out.stream(true, &mut seen, max)?;
    out.pair(0, "ENDSEC");
    out.section("ENTITIES");
    out.stream(false, &mut seen, max)?;
    out.pair(0, "ENDSEC");
    out.pair(0, "EOF");

    let mut warnings = Vec::new();
    if let Some(at) = out.broken {
        warnings.push(format!(
            "The records of the drawing break off at byte {at}. What follows was not read."
        ));
    }
    if out.unread > 0 {
        warnings.push(format!(
            "Records with an unknown layout were left out: {}.",
            out.unread
        ));
    }
    if out.repeats > 0 {
        warnings.push(format!(
            "Repeated groups were read once, without their copies: {}.",
            out.repeats
        ));
    }
    let partial = !warnings.is_empty();
    if out.foreign && encoding.is_none() {
        warnings.push(
            "Drawings of this age do not name their code page. Text outside ASCII was read as DOS code page 437. Pass encoding to read it differently."
                .into(),
        );
    }
    Ok(Some(Normalized {
        dxf: out.text,
        method: "early DWG records",
        partial,
        positions: true,
        warnings,
    }))
}
