//! What the records of a legacy workbook say about what it shows: the number format and the weight
//! of its cells, the sheets, rows and columns that are hidden, and the places of its charts and
//! pictures, and the text in its drawings. office_oxide reads the values and leaves this aside.
//!
//! Both go through the same stream in the same way, so the sheets here stand in the order of its
//! sheets. A record that is cut short is never taken as a proof that something shows.
mod shapes;
use super::{
    bands::{DIGIT, Hiding, LINE},
    display::{self, Style},
    frames::{Frames, Sides},
    xls_pages::Page,
    xls_texts::{Fonts, Pieces, font_place},
};
use calamine::DataRef;
use office_oxide::cfb::CfbReader;
use ooxml_numfmt::FormatOptions;
use shapes::{Art, Caption, TEXTBOX, TXO};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    io::{Cursor, Seek, SeekFrom, Write},
};

const BOF: u16 = 0x0809;
const EOF: u16 = 0x000a;
pub(super) const CONTINUE: u16 = 0x003c;
/// BIFF8 has 256 columns.
const COLUMNS: usize = 256;

pub(super) fn word(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

pub(super) fn long(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// The next record. Of one that the end of the stream cuts short, what is left of it.
pub(super) fn record<'a>(stream: &'a [u8], at: &mut usize) -> Option<(u16, &'a [u8])> {
    let &[lo, hi, first, second] = stream.get(*at..)?.first_chunk()?;
    let tag = u16::from_le_bytes([lo, hi]);
    let size = u16::from_le_bytes([first, second]);
    let start = *at + 4;
    *at = stream.len().min(start + usize::from(size));
    Some((tag, &stream[start..*at]))
}

/// A record with the ones that continue it.
pub(super) fn whole<'a>(stream: &'a [u8], at: &mut usize, data: &'a [u8]) -> Cow<'a, [u8]> {
    let mut data = Cow::Borrowed(data);
    while word(stream, *at) == Some(CONTINUE)
        && let Some((_, more)) = record(stream, at)
    {
        data.to_mut().extend_from_slice(more);
    }
    data
}

/// The same compound file with other bytes at a place of one stream.
fn changed(file: Vec<u8>, name: &str, at: usize, bytes: &[u8]) -> Option<Vec<u8>> {
    let mut file = cfb::CompoundFile::open(Cursor::new(file)).ok()?;
    let mut stream = file.open_stream(name).ok()?;
    stream.seek(SeekFrom::Start(at as u64)).ok()?;
    stream.write_all(bytes).ok()?;
    stream.flush().ok()?;
    drop(stream);
    Some(file.into_inner().into_inner())
}

/// Excel 2–4 have a single sheet, Excel 5 and 95 a workbook with byte strings and Excel 97
/// onwards a workbook with Unicode strings.
#[derive(Clone, Copy, PartialEq)]
enum Biff {
    Single,
    Bytes,
    Unicode,
}

/// Packed rows have two column numbers with one entry per column in between
/// (MS-XLS 2.4.174–175). Check the length without ever walking a claimed span.
fn short_row(data: &[u8], width: usize) -> bool {
    let Some(first) = word(data, 2) else {
        return true;
    };
    let last = word(data, data.len() - 2).unwrap();
    last < first || data.len() != 6 + width * (usize::from(last - first) + 1)
}

/// An XLUnicodeString (MS-XLS 2.4.268) can change its character width at a Continue.
fn complete_string<'a>(mut text: &'a [u8], rest: &'a [u8], mut count: usize) -> bool {
    let mut at = 0;
    loop {
        let Some((&flags, bytes)) = text.split_first() else {
            return false;
        };
        let width = 1 + usize::from(flags & 1);
        if bytes.len() / width >= count {
            return true;
        }
        if !bytes.len().is_multiple_of(width) {
            return false;
        }
        count -= bytes.len() / width;
        let Some((CONTINUE, next)) = record(rest, &mut at) else {
            return false;
        };
        text = next;
    }
}

/// Characters stored as Latin-1 bytes or as UTF-16.
pub(super) fn characters(data: &[u8], count: usize, wide: bool) -> Option<String> {
    if !wide {
        return Some(data.get(..count)?.iter().copied().map(char::from).collect());
    }
    let pairs = data.get(..count.checked_mul(2)?)?.as_chunks::<2>().0;
    let units = pairs.iter().map(|&pair| u16::from_le_bytes(pair));
    Some(String::from_utf16_lossy(&units.collect::<Vec<_>>()))
}

/// The built-in number formats a workbook does not spell out.
pub(super) fn builtin(id: u16) -> Option<&'static str> {
    Some(match id {
        0 => "General",
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => "mm-dd-yy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "m/d/yy h:mm",
        37 => "#,##0 ;(#,##0)",
        38 => "#,##0 ;[Red](#,##0)",
        39 => "#,##0.00;(#,##0.00)",
        40 => "#,##0.00;[Red](#,##0.00)",
        41 => r#"_(* #,##0_);_(* (#,##0);_(* "-"_);_(@_)"#,
        42 => r#"_($* #,##0_);_($* (#,##0);_($* "-"_);_(@_)"#,
        43 => r#"_(* #,##0.00_);_(* (#,##0.00);_(* "-"??_);_(@_)"#,
        44 => r#"_($* #,##0.00_);_($* (#,##0.00);_($* "-"??_);_(@_)"#,
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mmss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => return None,
    })
}

/// The number formats that a workbook spells out, or nothing for one that cannot be read.
pub(super) type Codes = HashMap<u16, Option<String>>;

/// How cells of a number format show. Nothing when the file should say it and does not: such a
/// format could show nothing.
pub(super) fn style(id: u16, codes: &Codes) -> Option<Style> {
    /// The first number that Excel gives to a format of the user.
    const OWN: u16 = 164;
    let code = match (codes.get(&id), builtin(id)) {
        // Excel writes these two in the reader's order whatever the file says.
        (_, code) if matches!(id, 14 | 22) => code,
        (Some(code), _) => Some(code.as_deref()?),
        (None, None) if id >= OWN => return None,
        (None, code) => code,
    };
    Some(Style::new(code.unwrap_or("General"), Some(id.into())))
}

/// Whether cells of a format can keep to themselves what they hold.
fn hides(code: &str) -> bool {
    let (style, options) = (Style::new(code, None), FormatOptions::default());
    let values = [1.0, -1.0, 0.0].map(DataRef::Float);
    let mut values = values.into_iter().chain([DataRef::SharedString("x")]);
    values.any(|value| {
        display::text(&value, Some(&style), &options).is_empty()
            || display::masks(&value, Some(&style))
    })
}

/// Text of Excel 5 and before, in the code page of the file.
fn legacy(data: &[u8], count: usize, page: Page) -> Option<String> {
    data.get(..count).map(|bytes| page.letters(bytes))
}

/// Whether a record of a drawing holds others. Its head says so, and some programs forget that.
fn holds(head: u16, kind: u16) -> bool {
    head & 0xf == 0xf || matches!(kind, 0xf000..=0xf005)
}

/// The records of a drawing (MS-ODRAW 2.2.1): the number in the head of each, its kind and its
/// content. Those inside a container come one after the other.
struct Atoms<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Atoms<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }
}

impl<'a> Iterator for Atoms<'a> {
    type Item = (u16, u16, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let (head, kind) = (word(self.data, self.at)?, word(self.data, self.at + 2)?);
            let size = long(self.data, self.at + 4)? as usize;
            let start = self.at + 8;
            let container = holds(head, kind);
            self.at = match container {
                true => start,
                false => self.data.len().min(start.saturating_add(size)),
            };
            if !container {
                return Some((head >> 4, kind, &self.data[start..self.at]));
            }
        }
    }
}

/// A chart, a picture or another object on a sheet.
#[derive(Default)]
struct Object {
    /// The first and last column and the first and last row that it lies over: those of its
    /// outermost group, for a shape in a group.
    place: Option<[u16; 4]>,
    /// The actual top left cell, also for a shape that keeps its size.
    corner: Option<(u32, u32)>,
    /// The cell of the lower right corner.
    last: Option<(u32, u32)>,
    caption: Caption,
    /// The drawing on the sheet that it is part of, by the number of its shape: its outermost
    /// group, or itself. Nothing for an object without a drawing.
    whole: usize,
    /// The outermost of it and the groups around it that is hidden itself, if one is.
    hider: Option<usize>,
    /// The numbers of its pictures in the workbook, from 1.
    pictures: Vec<u32>,
    /// Its picture in a workbook before Excel 97, which keeps them with the objects.
    own: Option<Vec<u8>>,
    /// Where the records of its chart begin.
    chart: Option<usize>,
}

impl Object {
    fn drawn(&self) -> Drawn<'_> {
        Drawn {
            corners: [self.corner, self.last],
            hidden: self.hider.is_some(),
            description: self.caption.description.as_deref(),
            pictures: &self.pictures,
            chart: self.chart,
        }
    }
}

/// The drawing of a sheet (MS-ODRAW 2.2.13). Its records run on from one MSODRAWING record to the
/// next, each up to the shape that the OBJ after it stands for, so a group spans several of them.
/// Excel shows none of the shapes of a hidden group, and puts a shape of a group where its
/// outermost group lies.
#[derive(Default)]
struct Drawing {
    /// The bytes of the drawing read so far, and where its next record begins.
    read: usize,
    next: usize,
    /// The groups open there, the outermost first. The first one holds all shapes of the sheet and
    /// is no group of its own.
    groups: Vec<Group>,
    /// The shapes begun so far, which numbers them from 1.
    shapes: usize,
}

/// A group of shapes, as the shapes in it see it.
struct Group {
    /// Where its records end.
    end: usize,
    /// The number of its own shape, which comes first in it, once that has begun.
    number: Option<usize>,
    /// The outermost group that it is part of, with where that lies.
    whole: Option<(usize, Option<[u16; 4]>)>,
    corner: Option<(u32, u32)>,
    last: Option<(u32, u32)>,
    broken: bool,
    /// The outermost hidden group that it is part of.
    hider: Option<usize>,
}

impl Drawing {
    /// The object that the drawing records of one MSODRAWING record describe: the last shape
    /// begun in them.
    fn read(&mut self, data: &[u8], chart: bool) -> Object {
        let start = self.read;
        self.read += data.len();
        let mut object = Object::default();
        let mut shape_end = None;
        let mut shape = false;
        let mut malformed = false;
        let mut anchor = false;
        let mut client = false;
        // Whether the shape begun is the own shape of the innermost group.
        let mut own = false;
        while self.next < self.read {
            let at = self.next - start;
            let (Some(head), Some(kind), Some(size)) =
                (word(data, at), word(data, at + 2), long(data, at + 4))
            else {
                self.next = self.read;
                object.caption.broken = true;
                break;
            };
            while self
                .groups
                .last()
                .is_some_and(|group| group.end <= self.next)
            {
                self.groups.pop();
            }
            let begin = self.next + 8;
            let end = begin.saturating_add(size as usize);
            // A container holds the records after its head; a group is one.
            if holds(head, kind) {
                if kind == 0xf003 {
                    let outer = self.groups.last();
                    let broken =
                        head != 15 || outer.is_some_and(|group| group.broken || end > group.end);
                    let end = end.min(outer.map_or(usize::MAX, |group| group.end));
                    let (whole, hider) =
                        outer.map_or((None, None), |group| (group.whole, group.hider));
                    let number = None;
                    self.groups.push(Group {
                        end,
                        number,
                        whole,
                        hider,
                        corner: outer.and_then(|group| group.corner),
                        last: outer.and_then(|group| group.last),
                        broken,
                    });
                } else if kind == 0xf004 {
                    malformed = head != 15 || shape_end.is_some_and(|limit| self.next < limit);
                    shape_end = Some(end);
                    shape = false;
                    anchor = false;
                    client = false;
                }
                self.next = begin;
                continue;
            }
            // Nothing but a container runs on into the next MSODRAWING record.
            self.next = end.min(self.read);
            let data = &data[(at + 8).min(data.len())..(self.next - start)];
            let number = self.shapes;
            let depth = self.groups.len();
            match kind {
                // Each shape begins with its kind.
                0xf00a => {
                    self.shapes += 1;
                    let number = self.shapes;
                    let group = self.groups.last_mut();
                    own = group.as_ref().is_some_and(|group| group.number.is_none());
                    let corner = group.as_ref().and_then(|group| group.corner);
                    let last = group.as_ref().and_then(|group| group.last);
                    let broken = group.as_ref().is_some_and(|group| {
                        group.broken || shape_end.is_some_and(|end| end > group.end)
                    });
                    let (whole, hider) = match group {
                        Some(group) if own => {
                            group.number = Some(number);
                            // A group in the one of all shapes is a drawing of its own.
                            if depth > 1 && group.whole.is_none() {
                                group.whole = Some((number, None));
                            }
                            (group.whole, group.hider)
                        }
                        Some(group) => (group.whole, group.hider),
                        None => (None, None),
                    };
                    object = Object {
                        place: whole.and_then(|(_, place)| place),
                        corner,
                        last,
                        whole: whole.map_or(number, |(whole, _)| whole),
                        hider,
                        ..Object::default()
                    };
                    object.caption.broken =
                        broken || malformed || shape || head & 15 != 2 || data.len() != 8;
                    shape = true;
                    if long(data, 4).is_some_and(|flags| flags & 8 != 0) {
                        object.hider.get_or_insert(number);
                    }
                }
                // The properties of the shape
                0xf00b | 0xf121 | 0xf122 => {
                    malformed |= !shape;
                    let valid = object.properties(number, usize::from(head >> 4), data);
                    object.caption.broken |= valid.is_none() || head & 15 != 3;
                }
                // A child inherits its sheet anchor from the outermost group.
                0xf00f => {
                    object.caption.broken |=
                        anchor || head != 0 || data.len() != 16 || object.whole == number;
                    anchor = true;
                }
                // In a chart, coordinates are four signed offsets in chart units, never cells
                // (MS-XLS 2.5.191). An embedded chart supplies its own sheet anchor below.
                0xf010 if chart => {
                    object.caption.broken |=
                        anchor || head != 0 || object.whole != number || data.len() != 18;
                    anchor = true;
                }
                // The anchor of a shape on a sheet
                0xf010 => {
                    object.place =
                        word(data, 0).and_then(|flags| place(data.get(2..)?, flags & 2 != 0));
                    let left = word(data, 2);
                    let top = word(data, 6);
                    object.corner = top.zip(left).map(|(r, c)| (r.into(), c.into()));
                    let last = word(data, 14).zip(word(data, 10));
                    object.last = last.map(|(r, c)| (r.into(), c.into()));
                    object.caption.broken |= anchor
                        || head != 0
                        || word(data, 0).is_some_and(|flags| flags & 3 == 1)
                        || object.whole != number
                        || data.len() != 18
                        || object.place.is_none()
                        || word(data, 10).is_none_or(|c| usize::from(c) >= COLUMNS)
                        || left > word(data, 10)
                        || top > word(data, 14);
                    anchor = true;
                    if let (true, Some(group)) = (own, self.groups.last_mut())
                        && let Some((whole, place)) = &mut group.whole
                        && *whole == number
                    {
                        *place = object.place;
                        group.corner = object.corner;
                        group.last = object.last;
                    }
                }
                0xf011 => {
                    object.caption.broken |= client || head != 0 || size != 0 || end != self.read;
                    client = true;
                }
                _ => {}
            }
            object.caption.broken |= end > self.read || shape_end.is_some_and(|limit| end > limit);
            if own
                && depth > 1
                && let Some(group) = self.groups.last_mut()
            {
                group.hider = object.hider;
                group.broken |= object.caption.broken;
            }
        }
        // A client textbox, if present, occupies the eight remaining OfficeArt bytes of
        // this same shape. The intervening Obj is a BIFF record and takes no drawing space.
        object.caption.expects_text = shape_end == Some(self.read + TEXTBOX.len());
        object.caption.broken |= !client
            || !shape
            || !anchor
            || object.whole == 0
            || !(object.caption.expects_text || shape_end == Some(self.read));
        if own
            && self.groups.len() > 1
            && let Some(group) = self.groups.last_mut()
        {
            group.broken |= object.caption.broken;
        }
        object
    }
}

/// The cells that an object lies over, from its two corners.
fn place(corners: &[u8], keeps_size: bool) -> Option<[u16; 4]> {
    // One that keeps its size shows wherever it stands.
    if keeps_size {
        return Some([0, u16::MAX, 0, u16::MAX]);
    }
    let range = |first: usize, last: usize| {
        let (from, to) = (word(corners, first)?, word(corners, last)?);
        // One that ends on the edge of a cell does not lie over it.
        let edge = word(corners, last + 2)? == 0 && to > from;
        (from <= to).then(|| [from, to - u16::from(edge)])
    };
    let ([left, right], [top, bottom]) = (range(0, 8)?, range(4, 12)?);
    Some([left, right, top, bottom])
}

/// The file of a picture, from its entry in the workbook (MS-ODRAW 2.2.32). office_oxide gives it
/// without the checksums and sizes in front of it.
fn picture(entry: &[u8]) -> Option<&[u8]> {
    let name = usize::from(*entry.get(33)?);
    let blip = entry.get(36 + name..)?;
    let checksums = if word(blip, 0)? >> 4 & 1 == 1 { 32 } else { 16 };
    let rest = match word(blip, 2)? {
        // EMF, WMF and PICT
        0xf01a..=0xf01c => 34,
        _ => 1,
    };
    blip.get(8 + checksums + rest..)
}

/// The picture of an object in a workbook before Excel 97 (IMDATA) as an entry like those that later
/// workbooks have. One from a Macintosh is left out.
fn entry(data: &[u8]) -> Option<Vec<u8>> {
    let (kind, size) = (word(data, 0)?, long(data, 4)? as usize);
    let file = data.get(8..)?.get(..size)?;
    let (kind, head, file) = match kind {
        // A metafile. In front of it stands what the clipboard of Windows says of its size: how it
        // is counted, here in hundredths of a millimeter, the width and the height.
        2 if word(data, 2)? == 1 => {
            let (size, file) = file.split_at_checked(8)?;
            let side = |at| u32::from(word(size, at).filter(|_| size[0] == 8).unwrap_or(0)) * 360;
            let mut head = vec![0; 34];
            head[20..24].copy_from_slice(&side(2).to_le_bytes());
            head[24..28].copy_from_slice(&side(4).to_le_bytes());
            // It is not packed.
            head[32] = 0xfe;
            (0xf01b_u16, head, file)
        }
        // A bitmap
        9 => (0xf01f, vec![0xff], file),
        _ => return None,
    };
    let atom = |kind: u16, content: &[&[u8]]| {
        let size = content.iter().map(|part| part.len() as u32).sum::<u32>();
        let head = [&[0, 0], &kind.to_le_bytes()[..], &size.to_le_bytes()].concat();
        [&[&head[..]], content].concat().concat()
    };
    Some(atom(
        0xf007,
        &[&[0; 36], &atom(kind, &[&[0; 16], &head, file])],
    ))
}

/// The same with the parts that come before the file.
fn blip(entry: &[u8]) -> Option<Blip<'_>> {
    let file = picture(entry)?;
    let name = usize::from(*entry.get(33)?);
    let kind = word(entry, 36 + name + 2)?;
    let front = &entry[36 + name + 8..entry.len() - file.len()];
    let head = match kind {
        0xf01a..=0xf01c => front.len().checked_sub(34)?,
        _ => front.len(),
    };
    Some(Blip {
        kind,
        head: &front[head..],
        file,
    })
}

/// Excel writes at most 65,530 links for a sheet.
const LINKS: usize = 1 << 16;

/// What a sheet shows, as far as its records say it.
#[derive(Default)]
pub(super) struct Shown {
    /// Whether the sheet itself shows.
    pub open: Option<bool>,
    /// What the sheet hides without saying where. So none of its cells is told: one that shows
    /// cannot be told from one that does not.
    pub unclear: Option<&'static str>,
    /// The records of some rows or columns do not say whether they show. These count as hidden.
    pub lost: bool,
    /// One or more records of cells end before their values do.
    pub short_cells: bool,
    /// Formula records outside charts. Their text is read only when requested.
    pub formulas: usize,
    /// The rows that their own records hide, in ascending order.
    rows: Vec<u16>,
    /// Rows without a record of their own are hidden. Then these are the ones that show.
    others: bool,
    open_rows: Vec<u16>,
    columns: Vec<bool>,
    /// The columns that their records show. The others have the usual width, which can be none.
    open_columns: Vec<bool>,
    bare: bool,
    /// Rows that show and are lower than `bands::LINE`, in ascending order, each with its height in
    /// twentieths of a point, and the widths of all columns in parts of a digit, where the file has
    /// one below that size.
    low: Vec<(u16, u16)>,
    narrow: Vec<u16>,
    /// The empty cells between filled rows. Files from before Excel 5 have none here.
    frames: Frames,
    /// The charts, pictures and shapes with text.
    objects: Vec<Object>,
    /// What somebody wrote about cells.
    pub notes: Vec<Note>,
    /// The links on cells. No sound sheet has more of them than this many ([`LINKS`]).
    pub links: Vec<super::xls_book::Link>,
    /// Where the records of the sheet begin, and what kind of sheet they say it is.
    pub start: usize,
    pub kind: Option<u16>,
    /// A drawing and a note claim the same id. The note reader would otherwise print a
    /// shape (possibly a hidden one) as the text of the cell.
    pub disputed: HashSet<(u16, u16)>,
    /// VBA code name of this sheet (BIFF8 `CODENAME`, `0x01BA`).
    pub code_name: Option<String>,
    /// The row and column of each cell with a text in `Records::raised`, and its number there.
    raised: Vec<(u16, u16, u32)>,
    /// How many of the texts that cells share there are at least, for its cells name so many.
    texts: u32,
}

/// What somebody wrote about a cell.
pub(super) struct Note {
    pub cell: (u16, u16),
    /// Who wrote it, as files name them from Excel 97 on. The text often begins with that name too.
    pub author: Option<String>,
    pub text: String,
}

impl Hiding for Shown {
    fn row(&self, row: u32) -> bool {
        let open = || self.open_rows.binary_search_by_key(&row, |&row| row.into());
        self.hides(row) || self.others && open().is_err()
    }
    fn column(&self, column: u32) -> bool {
        self.columns.get(column as usize).copied().unwrap_or(false)
    }
    fn low(&self, row: u32) -> Option<f32> {
        let at = self.low.binary_search_by_key(&row, |&(row, _)| row.into());
        at.ok().map(|at| f32::from(self.low[at].1) / 20.0)
    }
    fn narrow(&self, column: u32) -> Option<f32> {
        let width = self.narrow.get(column as usize).copied()?;
        (width > 0).then(|| points(width))
    }
    fn lines(&self, row: u32, columns: &[u32]) -> usize {
        self.frames.lines(row, columns)
    }
}

/// The width of a column in points. The file counts it in parts of a digit.
fn points(width: u16) -> f32 {
    f32::from(width) / 256.0 * DIGIT
}

/// Number formats, fonts and XF records collected from a single-sheet BIFF2–4 stream.
#[derive(Default)]
struct SingleStyles {
    date1904: bool,
    fonts: Vec<bool>,
    looks: Vec<Option<(u16, u16)>>,
    codes: Codes,
    hides_any: bool,
}

impl Shown {
    /// Notes the styles of the empty cells in a record of cells, and that others are filled.
    fn note_cells(&mut self, tag: u16, data: &[u8]) {
        let (Some(row), Some(first)) = (word(data, 0), word(data, 2)) else {
            return;
        };
        let (row, first) = (u32::from(row), u32::from(first));
        match tag {
            // MULBLANK
            0x00be => {
                let (styles, _) = data[4..data.len() - 2].as_chunks();
                for (column, &style) in (first..).zip(styles) {
                    let style = u32::from(u16::from_le_bytes(style));
                    self.frames.cell((row, column), Some(style), false);
                }
            }
            // BLANK
            0x0201 => {
                let style = word(data, 4).map(u32::from);
                self.frames.cell((row, first), style, false);
            }
            _ => self.frames.cell((row, first), None, true),
        }
    }

    /// A note before Excel 97. A long text goes on in further records, which name no cell.
    fn note(&mut self, data: &[u8], page: Page) {
        let head = word(data, 0).zip(word(data, 2)).zip(word(data, 4));
        let Some((cell, size)) = head else {
            return;
        };
        let end = data.len().min(6 + usize::from(size));
        let text = page.letters(&data[6..end]);
        if cell.0 != u16::MAX {
            let author = None;
            self.notes.push(Note { cell, author, text });
        } else if let Some(note) = self.notes.last_mut() {
            note.text.push_str(&text);
        }
    }

    /// Reads the records of a sheet up to its end, or nothing if they do not come to one. In a file
    /// from before Excel 5 the number formats stand among them.
    fn read(
        stream: &[u8],
        at: &mut usize,
        (biff, page): (Biff, Page),
        chart: bool,
        mut single: Option<&mut SingleStyles>,
        fonts: &Fonts,
    ) -> Option<Self> {
        let mut sheet = Self::default();
        // Charts drawn on the sheet are records of their own between a BOF and an EOF.
        let mut depth = 0usize;
        let mut art = Art::new(chart, biff);
        let mut embedded = None;
        let mut formats = 0;
        loop {
            let start = *at;
            let (tag, data) = record(stream, at)?;
            // Most worksheet records are cells. For fixed values only the tag and the
            // actual record length matter. A formula needs its cached value, never the
            // expression. Packed rows also carry the first and last column numbers.
            if depth == 0 && !chart {
                let short = match tag {
                    0x00fd | 0x027e => Some(data.len() < 10), // LabelSst or RK
                    0x00bd => Some(short_row(data, 6)),       // MulRk
                    0x00be => Some(short_row(data, 2)),       // MulBlank
                    0x0201 => Some(data.len() < 6),           // Blank
                    0x0205 => Some(data.len() < 8),           // BoolErr
                    0x0203 | 0x0206 | 0x0406 => Some(data.len() < 14), // Number or Formula
                    0x0006 => Some(data.len() < if biff == Biff::Single { 15 } else { 14 }),
                    _ => None,
                };
                if let Some(short) = short {
                    sheet.formulas += usize::from(matches!(tag, 0x0006 | 0x0206 | 0x0406));
                    sheet.short_cells |= short;
                    if !short && biff != Biff::Single {
                        sheet.note_cells(tag, data);
                    }
                    if tag == 0x00fd
                        && let Some(text) = long(data, 6)
                    {
                        sheet.texts = sheet.texts.max(text.saturating_add(1));
                    }
                    continue;
                }
            }
            match tag {
                BOF => {
                    if depth == 0 && word(data, 2) == Some(0x0020) {
                        embedded = Some(Art::new(true, biff));
                        art.current.chart = Some(start);
                    }
                    depth += 1;
                }
                EOF if depth > 0 => {
                    depth -= 1;
                    if depth == 0
                        && let Some(chart) = embedded.take()
                    {
                        art.include(chart);
                    }
                }
                EOF => break,
                _ if depth > 0 => {
                    if depth == 1
                        && let Some(chart) = &mut embedded
                    {
                        chart.record(tag, data, stream, start, at, fonts);
                    }
                }
                // NOTE. Before Excel 97 it holds the text itself.
                0x001c if biff != Biff::Unicode => sheet.note(data, page),
                0x00ec | CONTINUE | 0x005d | 0x007f | TXO | 0x001c => {
                    art.record(tag, data, stream, start, at, fonts)
                }
                _ if chart => {}
                // ROW. Its height is never zero, and a zero means the usual one.
                0x0208 => sheet.hide_row(data, word(data, 12).map(|flags| flags & 0x20 != 0)),
                // Excel 2 has no flag for it.
                0x0008 => sheet.hide_row(data, word(data, 6).map(|size| size & 0x7fff == 0)),
                // DEFAULTROWHEIGHT, before the rows
                0x0225 => sheet.hide_others(word(data, 0).map(|flags| flags & 2 != 0)),
                0x0025 => sheet.hide_others(word(data, 0).map(|size| size & 0x7fff == 0)),
                // COLINFO. A column without a width does not show, whatever its flag says.
                0x007d => {
                    let hidden = match word(data, 4) {
                        Some(0) => Some(true),
                        _ => word(data, 8).map(|flags| flags & 1 != 0),
                    };
                    sheet.hide_columns(word(data, 0), word(data, 2), hidden);
                    sheet.narrow_columns(word(data, 0), word(data, 2), word(data, 4));
                }
                // STANDARDWIDTH, behind the cells
                0x0099 => sheet.bare = word(data, 0) == Some(0),
                // COLWIDTH of Excel 2
                0x0024 => {
                    let end = |at: usize| data.get(at).copied().map(u16::from);
                    sheet.hide_columns(end(0), end(1), word(data, 2).map(|width| width == 0));
                    sheet.narrow_columns(end(0), end(1), word(data, 2));
                }
                // DATEMODE, FONT, XF and FORMAT in single-sheet BIFF2–4 streams.
                0x0022 if biff == Biff::Single => {
                    if let Some(styles) = single.as_deref_mut() {
                        styles.date1904 = word(data, 0) == Some(1);
                    }
                }
                0x0231 if biff == Biff::Single => {
                    if let Some(styles) = single.as_deref_mut() {
                        styles
                            .fonts
                            .push(word(data, 2).is_some_and(|flags| flags & 1 != 0));
                    }
                }
                0x0243 | 0x0443 if biff == Biff::Single => {
                    if let Some(styles) = single.as_deref_mut() {
                        styles.looks.push(
                            data.first()
                                .zip(data.get(1))
                                .map(|(&font, &fmt)| (u16::from(font), u16::from(fmt))),
                        );
                    }
                }
                // HLINK (MS-XLS 2.4.140)
                0x01b8 if biff == Biff::Unicode && sheet.links.len() < LINKS => {
                    sheet.links.extend(super::xls_book::link(data));
                }
                // CODENAME (BIFF8)
                0x01ba if biff == Biff::Unicode => {
                    sheet.code_name = word(data, 0).zip(data.get(2)).and_then(|(count, &flags)| {
                        let text = data.get(3..).filter(|_| flags <= 1)?;
                        characters(text, count.into(), flags == 1)
                    });
                }
                // FORMAT. Sequential 0-based index in BIFF2–4; offset past OWN (164) so BIFF3/4
                // indices never collide with BIFF5/8 built-in format numbers (e.g. 14, 22).
                0x001e | 0x041e if biff == Biff::Single => {
                    let at = if tag == 0x001e { 0 } else { 2 };
                    let code = data
                        .get(at)
                        .and_then(|&count| legacy(&data[at + 1..], count.into(), page));
                    let hides_code =
                        (1..256).contains(&formats) && code.as_deref().is_none_or(hides);
                    if let Some(styles) = single.as_deref_mut() {
                        styles.hides_any |= hides_code;
                        if formats < 256 {
                            styles.codes.insert(164 + formats as u16, code);
                        }
                    } else if hides_code {
                        sheet.unclear.get_or_insert("values");
                    }
                    formats += 1;
                }
                // Excel 2 has three bytes of cell attributes and one byte of length.
                0x0001 if biff == Biff::Single => sheet.short_cells |= data.len() < 7,
                0x0002 | 0x0005 if biff == Biff::Single => sheet.short_cells |= data.len() < 9,
                0x0003 if biff == Biff::Single => sheet.short_cells |= data.len() < 15,
                0x0004 | 0x0007 if biff == Biff::Single => {
                    let at = if tag == 0x0004 { 7 } else { 0 };
                    sheet.short_cells |= data
                        .get(at)
                        .is_none_or(|&n| data.len() < at + 1 + usize::from(n));
                }
                // Label, RString or the String result of a formula.
                0x0204 | 0x00d6 | 0x0207 => {
                    let pos = if tag == 0x0207 { 0 } else { 6 };
                    sheet.short_cells |= word(data, pos).is_none_or(|count| {
                        let text = &data[pos + 2..];
                        match biff {
                            Biff::Unicode => !complete_string(text, &stream[*at..], count.into()),
                            _ => text.len() < usize::from(count),
                        }
                    });
                }
                _ => {}
            }
        }
        art.finish(&mut sheet);
        sheet.rows.sort_unstable();
        sheet.rows.dedup();
        let rows = &sheet.rows;
        sheet
            .open_rows
            .retain(|row| rows.binary_search(row).is_err());
        sheet.open_rows.sort_unstable();
        sheet.open_rows.dedup();
        sheet.low.sort_unstable();
        sheet.low.dedup_by_key(|&mut (row, _)| row);
        if sheet.bare {
            sheet.hide_other_columns();
        }
        sheet.frames.end_row();
        Some(sheet)
    }

    /// Whether this row is hidden by a record of its own, and not only because all others are.
    pub fn hides(&self, row: u32) -> bool {
        let own = self.rows.binary_search_by_key(&row, |&row| row.into());
        own.is_ok()
    }

    /// The hidden columns, each run with its first and last one, counted from 1.
    pub fn hidden_columns(&self) -> impl Iterator<Item = (usize, usize)> {
        let mut at = 0;
        let runs = self.columns.chunk_by(|a, b| a == b);
        runs.filter_map(move |run| {
            let first = at + 1;
            at += run.len();
            run[0].then_some((first, at))
        })
    }

    fn hide_row(&mut self, data: &[u8], hidden: Option<bool>) {
        // The highest bit says that the row has the usual height.
        if let (Some(row), Some(size)) = (word(data, 0), word(data, 6))
            && size > 0
            && f32::from(size) < LINE * 20.0
        {
            self.low.push((row, size));
        }
        match (word(data, 0), hidden) {
            (None, _) => self.unclear = Some("rows or columns"),
            (Some(row), Some(false)) if self.others => self.open_rows.push(row),
            (Some(_), Some(false)) => {}
            (Some(row), _) => {
                self.lost |= hidden.is_none();
                self.rows.push(row);
            }
        }
    }

    fn hide_others(&mut self, hidden: Option<bool>) {
        self.lost |= hidden.is_none();
        self.others |= hidden.unwrap_or(true);
    }

    fn hide_columns(&mut self, first: Option<u16>, last: Option<u16>, hidden: Option<bool>) {
        let shows = hidden == Some(false);
        match (first.map(usize::from), last.map(usize::from)) {
            (Some(first), Some(last)) if first <= last => {
                self.lost |= hidden.is_none();
                let columns = match shows {
                    true => &mut self.open_columns,
                    false => &mut self.columns,
                };
                columns.resize(COLUMNS, false);
                if first < COLUMNS {
                    columns[first..=last.min(COLUMNS - 1)].fill(true);
                }
            }
            _ if shows => {}
            _ => self.unclear = Some("rows or columns"),
        }
    }

    /// Hides each column without a record that shows it, in a sheet whose usual width is none.
    fn hide_other_columns(&mut self) {
        self.columns.resize(COLUMNS, false);
        self.open_columns.resize(COLUMNS, false);
        for (hidden, open) in self.columns.iter_mut().zip(&self.open_columns) {
            *hidden |= !open;
        }
    }

    fn narrow_columns(&mut self, first: Option<u16>, last: Option<u16>, width: Option<u16>) {
        if let (Some(first), Some(last), Some(width)) = (first, last, width)
            && usize::from(first) < COLUMNS
            && first <= last
            && points(width) < LINE
        {
            self.narrow.resize(COLUMNS, 0);
            self.narrow[first.into()..=usize::from(last).min(COLUMNS - 1)].fill(width);
        }
    }

    /// Whether all of these rows are hidden.
    fn closed(&self, top: u16, bottom: u16) -> bool {
        let count = |rows: &[u16]| {
            let before = |row| rows.partition_point(|&own| u32::from(own) < row);
            before(u32::from(bottom) + 1).saturating_sub(before(top.into()))
        };
        match self.others {
            true => count(&self.open_rows) == 0,
            false => count(&self.rows) > usize::from(bottom.saturating_sub(top)),
        }
    }

    /// What keeps this chart or picture from somebody who opens the sheet, if anything: the whole
    /// drawing that it is part of, where the sheet hides it, or else the outermost hidden one of
    /// it and the groups around it.
    fn hider(&self, object: &Object) -> Option<usize> {
        let shows = match object.place {
            // Nobody knows whether it lies over hidden cells only.
            None => !(self.others || !self.rows.is_empty() || self.columns.contains(&true)),
            Some([left, right, top, bottom]) => {
                !(left..=right).all(|column| self.column(column.into()))
                    && !self.closed(top, bottom)
            }
        };
        match self.open == Some(true) && self.unclear.is_none() && shows {
            true => object.hider,
            false => Some(object.whole),
        }
    }
}

/// A picture or a chart as its sheet describes it.
pub(super) struct Drawn<'a> {
    /// The cells of its upper left and its lower right corner.
    pub corners: [Option<(u32, u32)>; 2],
    pub hidden: bool,
    pub description: Option<&'a str>,
    pub pictures: &'a [u32],
    pub chart: Option<usize>,
}

/// The file of a picture, with the number of its kind (MS-ODRAW 2.2.23) and what the workbook says
/// about its size.
pub(super) struct Blip<'a> {
    pub kind: u16,
    pub head: &'a [u8],
    pub file: &'a [u8],
}

/// What the records of a workbook say.
#[derive(Default)]
pub(super) struct Records {
    pub date1904: bool,
    /// For each XF its number format and whether its font is bold, or nothing for one that is cut
    /// short. Files from before Excel 5 have no such table here, for office_oxide gives their
    /// numbers as they are.
    pub looks: Option<Vec<Option<(u16, bool)>>>,
    pub codes: Codes,
    /// How office_oxide should have read the texts.
    pub page: Page,
    /// The sheets in the order of office_oxide. A workbook that cannot be followed has none.
    pub sheets: Vec<Shown>,
    /// The records end in the middle of a sheet or before the first one.
    pub cut: bool,
    /// The workbook shows none of its charts and pictures, or a gray box in the place of each, and
    /// whether that is a guess, because it does not say it clearly.
    undrawn: bool,
    pub unsure: bool,
    /// The texts of cells that have raised or lowered letters, by the numbers under which the cells
    /// name them, with marks around these letters.
    raised: HashMap<u32, String>,
    /// Where the record with the texts that cells share begins.
    table: Option<usize>,
    /// The names in the directory of a workbook, each with the place of its sheet among `sheets`.
    /// Nothing when the directory cannot be read.
    names: Option<Vec<(Option<String>, Option<usize>)>>,
    /// The drawing records that hold the pictures of all sheets. Behind the first ones, `shared` in
    /// number, come those that a workbook before Excel 97 keeps with its objects.
    store: Vec<u8>,
    shared: usize,
    /// VBA code name of the workbook itself (BIFF8 `CODENAME`, `0x01BA`).
    pub workbook_code_name: Option<String>,
    /// Whether any `BOUNDSHEET` declares an Excel 4.0 macro sheet (`dt == 1`).
    pub macro_sheets: bool,
}

impl Records {
    /// `pictures` tells whether the pictures are wanted.
    pub fn read(bytes: &[u8], pictures: bool) -> Self {
        Self::workbook(bytes, pictures, false).0
    }

    /// A standalone workbook can supply the clear input to the value
    /// reader too. Leave embedded chart sources on their original path.
    /// The same input has the number of its texts, which some programs do not write.
    pub fn workbook(
        bytes: &[u8],
        pictures: bool,
        standalone: bool,
    ) -> (Self, Option<Vec<u8>>, Option<Vec<u8>>) {
        let mut records = Self::default();
        // Before Excel 5 a file is one sheet and nothing else.
        if let (Some(0x0009 | 0x0209 | 0x0409), Some(..=16)) = (word(bytes, 0), word(bytes, 2)) {
            records.single(bytes);
            records.collect(pictures);
            return (records, None, None);
        }
        let stream = CfbReader::new(Cursor::new(bytes))
            .ok()
            .and_then(|mut file| {
                let names = ["Workbook", "Book"];
                let name = names.into_iter().find(|name| file.has_stream(name))?;
                Some((name, file.open_stream(name).ok()?))
            });
        let Some((name, mut stream)) = stream else {
            return (records, None, None);
        };
        let mut clear = if standalone {
            super::xls_filepass::open(bytes, &mut stream, name)
        } else {
            None
        };
        records.cut = records.follow(&stream, pictures, clear.is_some()).is_none();
        records.collect(pictures);
        if standalone && let Some((at, texts)) = records.uncounted(&stream) {
            let file = clear.as_deref().unwrap_or(bytes).to_vec();
            clear = changed(file, name, at, &texts.to_le_bytes()).or(clear);
        }
        // The typed reader and the formula inventory both need this exact
        // stream. If the container changed they must read the new one.
        let original = (standalone && clear.is_none()).then_some(stream);
        (records, clear, original)
    }

    /// How many texts the cells share, and where the stream says it, when they name more of them.
    fn uncounted(&self, stream: &[u8]) -> Option<(usize, u32)> {
        let mut at = self.table?;
        let place = at + 8;
        let said = long(stream, place)?;
        self.sheets.iter().find(|sheet| sheet.texts > said)?;
        let (_, data) = record(stream, &mut at)?;
        let texts = Pieces::new(stream, &mut at, data).texts();
        (texts > said).then_some((place, texts))
    }

    /// Puts the pictures that stand with their objects behind those that the workbook keeps for all
    /// sheets.
    fn collect(&mut self, wanted: bool) {
        self.shared = self.entries().count();
        let mut numbers = self.shared as u32 + 1..;
        for object in self.sheets.iter_mut().flat_map(|sheet| &mut sheet.objects) {
            if let Some(own) = object.own.take() {
                object.pictures.extend(numbers.next());
                if wanted {
                    self.store.extend(own);
                }
            }
        }
    }

    /// The one sheet of a file from before Excel 5.
    fn single(&mut self, bytes: &[u8]) {
        let mut at = 0;
        let Some((_, head)) = record(bytes, &mut at) else {
            return;
        };
        // A worksheet or a macro sheet. Excel 4 can also bind several sheets together.
        if !matches!(word(head, 2), Some(0x0010 | 0x0040)) {
            return;
        }
        self.page = Page::of(bytes);
        let mut styles = SingleStyles::default();
        let (version, own) = ((Biff::Single, self.page), Some(&mut styles));
        let fonts = Fonts::default();
        let Some(mut sheet) = Shown::read(bytes, &mut at, version, false, own, &fonts) else {
            return;
        };
        self.date1904 = styles.date1904;
        if !styles.looks.is_empty() {
            let bold = |font: u16| styles.fonts.get(font_place(font)).copied().unwrap_or(false);
            let zero_is_custom = styles
                .codes
                .get(&164)
                .and_then(Option::as_deref)
                .is_some_and(|code| code.contains(';'));
            let looks = styles.looks.into_iter().map(|look| {
                look.map(|(font, fmt)| {
                    let id = if fmt == 0 && !zero_is_custom {
                        0
                    } else {
                        164 + fmt
                    };
                    (id, bold(font))
                })
            });
            self.codes = styles.codes;
            self.looks = Some(looks.collect());
        } else if styles.hides_any {
            sheet.unclear.get_or_insert("values");
        }
        sheet.open = Some(true);
        self.sheets.push(sheet);
    }

    /// Nothing when the records end early.
    fn follow(&mut self, stream: &[u8], pictures: bool, verified: bool) -> Option<()> {
        // BIFF8 begins with Excel 97. The records of Excel 5 and 95 differ in their texts.
        let wide = word(stream, 0)? == BOF && word(stream, 4)? == 0x0600;
        let (mut fonts, mut looks) = (Vec::new(), Vec::new());
        let mut sides = Vec::new();
        let mut raised = Fonts::default();
        if !wide {
            self.page = Page::of(stream);
        }
        let page = self.page;
        // Where each sheet begins, and whether it shows, if its entry says that.
        let (mut places, mut names) = (HashMap::new(), Vec::new());
        let (mut entries, mut all_show) = (0usize, true);
        let mut at = 0;
        loop {
            let (tag, data) = record(stream, &mut at)?;
            match tag {
                EOF => break,
                // FilePass stays intact in the record stream. Only the
                // separately verified copy has readable records after it.
                0x002f if !verified => return None,
                // DATEMODE
                0x0022 => self.date1904 = word(data, 0) == Some(1),
                // HIDEOBJ: all show, gray boxes, or none
                0x008d => {
                    let says = word(data, 0);
                    self.undrawn |= says != Some(0);
                    self.unsure |= !matches!(says, Some(0..=2));
                }
                // FONT
                0x0031 => {
                    fonts.push(word(data, 6).is_some_and(|weight| weight >= 700));
                    raised.add(data, None);
                }
                // SST
                0x00fc if wide => {
                    self.table = Some(at - data.len() - 4);
                    self.raised = raised.shared(Pieces::new(stream, &mut at, data));
                }
                // XF
                0x00e0 => {
                    looks.push(word(data, 0).zip(word(data, 2)));
                    // The kinds of the lines at the left and at the right, zero for none
                    sides.push(match wide {
                        true => word(data, 10).map(|lines| (lines & 0xf != 0, lines & 0xf0 != 0)),
                        false => {
                            word(data, 12).map(|lines| (lines & 0x38 != 0, lines & 0x1c0 != 0))
                        }
                    });
                }
                // FORMAT
                0x041e => {
                    if let Some(id) = word(data, 0) {
                        let code = match wide {
                            true => word(data, 2).zip(data.get(4)).and_then(|(count, &flags)| {
                                let text = data.get(5..).filter(|_| flags <= 1)?;
                                characters(text, count.into(), flags == 1)
                            }),
                            false => data
                                .get(2)
                                .and_then(|&count| legacy(&data[3..], count.into(), page)),
                        };
                        self.codes.insert(id, code);
                    }
                }
                // BOUNDSHEET
                0x0085 => {
                    if data.get(5) == Some(&1) {
                        self.macro_sheets = true;
                    }
                    let shows = data.get(4).map(|state| state & 3 == 0);
                    all_show &= shows == Some(true);
                    let place = long(data, 0).map(|place| place as usize);
                    if let Some(place) = place {
                        entries += 1;
                        let known = places.entry(place).or_insert(Some(true));
                        if *known == Some(true) {
                            *known = shows;
                        }
                    }
                    let name = data.get(6).and_then(|&count| match wide {
                        true => characters(data.get(8..)?, count.into(), data[7] & 1 != 0),
                        false => legacy(&data[7..], count.into(), page),
                    });
                    names.push((name, place));
                }
                // MSODRAWINGGROUP
                0x00eb if pictures => self.store.extend_from_slice(&whole(stream, &mut at, data)),
                // CODENAME (BIFF8 workbook module name, typically ThisWorkbook)
                0x01ba if wide => {
                    self.workbook_code_name =
                        word(data, 0).zip(data.get(2)).and_then(|(count, &flags)| {
                            let text = data.get(3..).filter(|_| flags <= 1)?;
                            characters(text, count.into(), flags == 1)
                        });
                }
                _ => {}
            }
        }
        let bold = |font: u16| fonts.get(font_place(font)).copied().unwrap_or(false);
        if !looks.is_empty() || !self.codes.is_empty() {
            let looks = looks.into_iter();
            let looks = looks.map(|look| look.map(|(font, format)| (format, bold(font))));
            self.looks = Some(looks.collect());
        }
        let sides: Sides = sides.into_iter().map(Option::unwrap_or_default).collect();
        let (mut starts, mut sheets, mut whole_file) = (0, Vec::new(), true);
        loop {
            let start = at;
            let Some((tag, data)) = record(stream, &mut at) else {
                break;
            };
            if tag != BOF {
                continue;
            }
            let kind = word(&whole(stream, &mut at, data), 2);
            let biff = if wide { Biff::Unicode } else { Biff::Bytes };
            let (version, chart) = ((biff, self.page), kind == Some(0x0020));
            let Some(sheet) = Shown::read(stream, &mut at, version, chart, None, &raised) else {
                whole_file = false;
                break;
            };
            starts += 1;
            // Worksheets, charts and macro sheets. A module of macros is no sheet.
            if matches!(kind, None | Some(0x0010 | 0x0020 | 0x0040)) {
                let raised = self.raised(&stream[start..at]);
                sheet.frames.look(|| sides.clone());
                let own = Shown {
                    kind,
                    raised,
                    ..sheet
                };
                sheets.push((start, own));
            }
        }
        let order = sheets.iter().enumerate();
        let order: HashMap<_, _> = order.map(|(at, &(start, _))| (start, at)).collect();
        let names = names.into_iter();
        let names = names.map(|(name, place)| (name, place.and_then(|at| order.get(&at).copied())));
        self.names = Some(names.collect());
        // A sheet that no entry points to shows if the entries say that all sheets do.
        let all_show = all_show && entries >= starts;
        let sheets = sheets.into_iter().map(|(start, sheet)| Shown {
            open: match places.get(&start) {
                Some(&known) => known,
                None => all_show.then_some(true),
            },
            start,
            ..sheet
        });
        self.sheets = sheets.collect();
        whole_file.then_some(())
    }

    /// The cells of a sheet that have one of the raised texts.
    fn raised(&self, sheet: &[u8]) -> Vec<(u16, u16, u32)> {
        let mut cells = Vec::new();
        let mut at = 0;
        while !self.raised.is_empty()
            && let Some((tag, data)) = record(sheet, &mut at)
        {
            // LABELSST
            if tag == 0x00fd
                && let (Some(row), Some(column)) = (word(data, 0), word(data, 2))
                && let Some(text) = long(data, 6).filter(|text| self.raised.contains_key(text))
            {
                cells.push((row, column, text));
            }
        }
        cells
    }

    /// The cells of a sheet with raised or lowered letters, and their texts with marks around these.
    pub fn marked(&self, sheet: usize) -> impl Iterator<Item = (usize, usize, &str)> {
        let cells = self.sheets.get(sheet).into_iter();
        let cells = cells.flat_map(|sheet| &sheet.raised);
        cells.filter_map(|&(row, column, text)| {
            Some((row.into(), column.into(), self.raised.get(&text)?.as_str()))
        })
    }

    /// The charts and pictures, each with its sheet and what keeps it from somebody who opens the
    /// sheet, if anything (`Shown::hider`).
    fn objects(&self) -> impl Iterator<Item = (usize, &Object, Option<usize>)> {
        (0..self.sheets.len()).flat_map(|at| {
            let objects = self.objects_on(at);
            objects.map(move |(object, hider)| (at, object, hider))
        })
    }

    fn objects_on(&self, index: usize) -> impl Iterator<Item = (&Object, Option<usize>)> {
        let (sheets, drawn) = (self.sheets.get(index).into_iter(), !self.undrawn);
        sheets.flat_map(move |sheet| {
            let objects = sheet.objects.iter();
            objects.map(move |object| match drawn {
                true => (object, sheet.hider(object)),
                false => (object, Some(object.whole)),
            })
        })
    }

    /// Whether the workbook shows its pictures and charts.
    pub fn undrawn(&self) -> bool {
        self.undrawn
    }

    /// The pictures and charts of a sheet, with what they and the groups around them say.
    pub fn drawn(&self, index: usize) -> impl Iterator<Item = Drawn<'_>> {
        let objects = self.sheets.get(index).map(|sheet| &sheet.objects);
        let objects = objects.into_iter().flatten();
        let objects = objects.filter(|o| !o.pictures.is_empty() || o.chart.is_some());
        objects.map(Object::drawn)
    }

    /// The charts that somebody who opens a sheet can see, and before them the sheet itself if it is
    /// one.
    pub fn plotted(&self, index: usize) -> impl Iterator<Item = Drawn<'_>> {
        let own = self.own_chart(index).map(|chart| Drawn {
            corners: [None, None],
            hidden: false,
            description: None,
            pictures: &[],
            chart: Some(chart),
        });
        let shown = self.objects_on(index).filter(|(_, hider)| hider.is_none());
        let shown = shown.filter(|(object, _)| object.chart.is_some());
        own.into_iter()
            .chain(shown.map(|(object, _)| object.drawn()))
    }

    /// Where the records of a sheet begin that is a chart itself.
    fn own_chart(&self, index: usize) -> Option<usize> {
        let sheet = self.sheets.get(index)?;
        (sheet.kind == Some(0x0020)).then_some(sheet.start)
    }

    /// Where the records of the charts of a sheet begin, for a sheet that is one its own first.
    pub fn charts_on(&self, index: usize) -> impl Iterator<Item = usize> {
        let drawn = self.drawn(index).filter_map(|drawn| drawn.chart);
        self.own_chart(index).into_iter().chain(drawn)
    }

    fn entries(&self) -> impl Iterator<Item = &[u8]> {
        let atoms = Atoms::new(&self.store);
        atoms.filter_map(|(_, kind, entry)| (kind == 0xf007).then_some(entry))
    }

    /// The pictures of the workbook. They are numbered from 1.
    pub fn blips(&self) -> Vec<Option<Blip<'_>>> {
        self.entries().map(blip).collect()
    }

    /// The pictures that somebody can see and that stand with their objects, each with its sheet.
    pub fn own_pictures(&self) -> Vec<(usize, &[u8])> {
        let own: Vec<_> = self.entries().skip(self.shared).map(picture).collect();
        let shown = self.objects().filter(|(.., hider)| hider.is_none());
        let shown = shown.flat_map(|(sheet, object, _)| {
            let numbers = object.pictures.iter();
            numbers.map(move |&number| (sheet, number as usize))
        });
        let shown = shown.filter_map(|(sheet, number)| {
            Some((sheet, (*own.get(number.checked_sub(self.shared + 1)?)?)?))
        });
        shown.collect()
    }

    /// How many drawings with a picture do not show on a sheet that does. A hidden group counts
    /// once, whatever it holds, and so does a drawing that the sheet hides by where it lies.
    pub fn unseen(&self) -> usize {
        let hidden = self.objects().filter(|&(at, object, hider)| {
            hider.is_some() && !object.pictures.is_empty() && self.sheets[at].open == Some(true)
        });
        // An object without a drawing counts by itself.
        let mut drawings = HashSet::new();
        hidden
            .filter(|&(at, _, hider)| hider == Some(0) || drawings.insert((at, hider)))
            .count()
    }

    /// The pictures that somebody can see, each with the first sheet that shows it.
    pub fn pictures(&self) -> HashMap<&[u8], usize> {
        let mut places = HashMap::new();
        for (sheet, object, _) in self.objects().filter(|(.., hider)| hider.is_none()) {
            for &number in &object.pictures {
                places.entry(number).or_insert(sheet);
            }
        }
        let mut pictures = HashMap::new();
        for (number, entry) in (1..).zip(self.entries()) {
            if let (Some(&sheet), Some(file)) = (places.get(&number), picture(entry)) {
                pictures.entry(file).or_insert(sheet);
            }
        }
        pictures
    }
}

/// The rows and columns that a sheet hides. Nothing for one whose records do not say it.
pub(super) type Cover = Option<Box<dyn Hiding>>;

/// What each sheet of a workbook hides, by its name. Nothing when a name cannot be read.
pub(super) fn hiding(bytes: &[u8]) -> Option<Vec<(String, Cover)>> {
    let records = Records::read(bytes, false);
    let mut sheets: Vec<_> = records.sheets.into_iter().map(Some).collect();
    let covers = records.names?.into_iter().map(|(name, at)| {
        let sheet = at.and_then(|at| sheets[at].take());
        let sheet = sheet.filter(|sheet| sheet.unclear.is_none());
        Some((name?, sheet.map(|sheet| Box::new(sheet) as _)))
    });
    covers.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn entry(tag: u16, data: &[u8]) -> Vec<u8> {
        let size = (data.len() as u16).to_le_bytes();
        [&tag.to_le_bytes()[..], &size, data].concat()
    }

    fn words<const N: usize>(tag: u16, data: [u16; N]) -> Vec<u8> {
        entry(tag, &data.map(u16::to_le_bytes).concat())
    }

    fn bof(kind: u16) -> Vec<u8> {
        words(BOF, [0x0600, kind, 0, 0])
    }

    fn row(number: u16, flags: u16) -> Vec<u8> {
        words(0x0208, [number, 0, 0, 0, 0, 0, flags, 0])
    }

    fn column(first: u16, last: u16, width: u16, flags: u16) -> Vec<u8> {
        words(0x007d, [first, last, width, 0, flags, 0])
    }

    /// A workbook with these records at its head, and these sheets with the state of each.
    fn workbook(head: &[Vec<u8>], sheets: &[(u8, Vec<Vec<u8>>)]) -> Vec<u8> {
        let sheets = sheets
            .iter()
            .map(|(state, records)| (*state, records.concat()));
        let sheets: Vec<_> = sheets.collect();
        let mut stream = [bof(0x0005), head.concat()].concat();
        let mut place = stream.len() + 13 * sheets.len() + 4;
        for (n, (state, records)) in sheets.iter().enumerate() {
            let mut data = (place as u32).to_le_bytes().to_vec();
            data.extend([*state, 0, 1, 0, b'A' + n as u8]);
            stream.extend(entry(0x0085, &data));
            place += records.len();
        }
        stream.extend(entry(EOF, &[]));
        stream.extend(sheets.into_iter().flat_map(|(_, records)| records));
        compound(&stream)
    }

    fn compound(stream: &[u8]) -> Vec<u8> {
        let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        let mut book = file.create_stream("Workbook").unwrap();
        book.write_all(stream).unwrap();
        drop(book);
        file.flush().unwrap();
        file.into_inner().into_inner()
    }

    /// What a worksheet with these records shows.
    fn sheet(records: &[Vec<u8>]) -> Shown {
        let records = [&[bof(0x0010)], records, &[entry(EOF, &[])]].concat();
        let mut sheets = Records::read(&workbook(&[], &[(0, records)]), false).sheets;
        assert_eq!(sheets.len(), 1);
        sheets.remove(0)
    }

    fn hidden(count: u32, hides: impl Fn(u32) -> bool) -> Vec<u32> {
        (0..count).filter(|&line| hides(line)).collect()
    }

    #[test]
    fn cell_values_use_the_record_layout_of_their_version() {
        let short = |version, tag, data: &[u8]| {
            let stream = [entry(tag, data), entry(EOF, &[])].concat();
            let mut at = 0;
            let version = (version, Page::default());
            Shown::read(&stream, &mut at, version, false, None, &Fonts::default())
                .unwrap()
                .short_cells
        };
        for (tag, size) in [(2, 9), (3, 15), (5, 9), (6, 15), (0x206, 14), (0x406, 14)] {
            assert!(short(Biff::Single, tag, &vec![0; size - 1]));
            assert!(!short(Biff::Single, tag, &vec![0; size]));
        }
        let label = b"\0\0\0\0\0\0\0\x02ab";
        assert!(!short(Biff::Single, 4, label));
        assert!(short(Biff::Single, 4, &label[..9]));
        let label = b"\0\0\0\0\0\0\x02\0ab";
        assert!(!short(Biff::Bytes, 0x204, label));
        assert!(short(Biff::Bytes, 0x204, &label[..9]));
        // A string formula result switches width in the continuation.
        let text = b"\x02\0\0a";
        assert!(!sheet(&[entry(0x207, text), entry(CONTINUE, b"\x01\x34\x6c")]).short_cells);
        assert!(sheet(&[entry(0x207, text), entry(CONTINUE, b"\x01\x34")]).short_cells);
        assert!(sheet(&[entry(0x207, text), entry(0x0201, &[0; 6])]).short_cells);
        assert!(sheet(&[words(0xbd, [1, 0, 0, 0, 0, u16::MAX])]).short_cells);
    }

    #[test]
    fn thin_rows_and_columns_have_a_size() {
        let row = |row, size| words(0x0208, [row, 0, 0, size, 0, 0, 0, 0]);
        let shown = sheet(&[
            row(4, 119),
            row(1, 60),
            row(2, 0),
            row(3, 120),
            row(5, 0x8000 | 100),
            column(1, 2, 128, 0),
            column(3, 3, 400, 0),
            column(250, 900, 256, 0),
            column(9, 8, 1, 0),
        ]);
        let low = (0..9).filter_map(|row| Some((row, shown.low(row)?)));
        assert_eq!(low.collect::<Vec<_>>(), [(1, 3.0), (4, 5.95)]);
        let narrow = (0..240).filter_map(|column| Some((column, shown.narrow(column)?)));
        assert_eq!(narrow.collect::<Vec<_>>(), [(1, 2.625), (2, 2.625)]);
        assert_eq!((shown.narrow(255), shown.narrow(256)), (Some(5.25), None));
    }

    #[test]
    fn hidden_rows_and_columns() {
        let chart = [bof(0x0020), row(7, 0x20), entry(EOF, &[])].concat();
        let shown = sheet(&[
            row(1, 0x20),
            row(2, 0),
            column(3, 4, 2304, 1),
            chart,
            column(250, 300, 2304, 1),
        ]);
        assert_eq!(hidden(9, |row| shown.row(row)), [1]);
        assert_eq!(hidden(250, |column| shown.column(column)), [3, 4]);
        assert!(shown.column(255) && !shown.lost && shown.unclear.is_none());
        // Rows are hidden unless their record shows them.
        let shown = sheet(&[words(0x0225, [2, 0]), row(1, 0), row(3, 0x20), row(4, 0)]);
        assert_eq!(hidden(6, |row| shown.row(row)), [0, 2, 3, 5]);
    }

    #[test]
    fn a_column_without_a_width_does_not_show() {
        let columns = [(1, 0, 0), (2, 2304, 0), (3, 2304, 1), (4, 1, 0), (5, 0, 1)];
        let columns = columns.map(|(n, width, flags)| column(n, n, width, flags));
        // These rows have a height of zero. Only their flag counts.
        let shown = sheet(&[columns.concat(), row(0, 0), row(1, 0x20)]);
        assert_eq!(hidden(8, |column| shown.column(column)), [1, 3, 5]);
        assert_eq!(hidden(8, |row| shown.row(row)), [1]);
    }

    #[test]
    fn a_column_of_no_usual_width_shows_only_by_a_record_of_its_own() {
        let columns = || {
            [
                column(0, 1, 2304, 0),
                column(3, 3, 2304, 1),
                column(5, 5, 40, 0),
            ]
        };
        let closed = |records: &[Vec<u8>]| {
            let shown = sheet(records);
            assert!(!shown.lost && shown.unclear.is_none());
            hidden(8, |column| shown.column(column))
        };
        // The record stands behind the cells.
        let usual = |width: u16| [&columns()[..], &[words(0x0099, [width])]].concat();
        assert_eq!(closed(&usual(0)), [2, 3, 4, 6, 7]);
        assert_eq!(closed(&usual(1)), [3]);
        assert_eq!(closed(&columns()), [3]);
        assert_eq!(closed(&[words(0x0099, [0])]), (0..8).collect::<Vec<_>>());
        // One that is cut says nothing of the width.
        assert_eq!(closed(&[entry(0x0099, &[0])]), Vec::<u32>::new());
    }

    #[test]
    fn a_record_that_is_cut_proves_nothing() {
        // Rows and columns that can still be named count as hidden.
        let shown = sheet(&[words(0x0208, [2, 0, 0]), words(0x007d, [1, 2, 2304])]);
        assert!(shown.lost && shown.unclear.is_none());
        assert_eq!(hidden(5, |row| shown.row(row)), [2]);
        assert_eq!(hidden(5, |column| shown.column(column)), [1, 2]);
        let shown = sheet(&[entry(0x0225, &[0]), row(1, 0)]);
        assert!(shown.lost);
        assert_eq!(hidden(4, |row| shown.row(row)), [0, 2, 3]);
        // Others leave open what is hidden.
        for record in [
            entry(0x0208, &[2]),
            words(0x007d, [3]),
            column(4, 3, 2304, 1),
        ] {
            assert_eq!(sheet(&[record]).unclear, Some("rows or columns"));
        }
        // A record that hides nothing may say what it likes.
        assert_eq!(sheet(&[column(4, 3, 2304, 0)]).unclear, None);
    }

    #[test]
    fn a_sheet_shows_when_the_directory_says_so() {
        let records = || vec![bof(0x0010), entry(EOF, &[])];
        let open = |bytes: &[u8]| -> Vec<Option<bool>> {
            let sheets = Records::read(bytes, false).sheets;
            sheets.iter().map(|sheet| sheet.open).collect()
        };
        let states = [(0, records()), (1, records()), (2, records())];
        assert_eq!(
            open(&workbook(&[], &states)),
            [Some(true), Some(false), Some(false)]
        );
        // A module of macros is no sheet, and the sheets after it keep their own state.
        let module = vec![bof(0x0006), entry(EOF, &[])];
        let sheets = [(0, module), (1, records()), (0, records())];
        assert_eq!(open(&workbook(&[], &sheets)), [Some(false), Some(true)]);
        // One that no entry points to shows if every sheet does.
        let twice = [(0, [records(), records()].concat())];
        let astray = |state| entry(0x0085, &[9, 9, 9, 9, state, 0, 1, 0, b'X']);
        assert_eq!(open(&workbook(&[astray(0)], &twice)), [Some(true); 2]);
        assert_eq!(open(&workbook(&[astray(1)], &twice)), [Some(true), None]);
        assert_eq!(open(&workbook(&[], &twice)), [Some(true), None]);
        // An entry that is cut before the state leaves it open, also beside a good one.
        let start = |state: &[u8]| entry(0x0085, &[&[50, 0, 0, 0], state].concat());
        for (entries, expected) in [
            ([&[][..], &[0]], None),
            ([&[0], &[]], None),
            ([&[0], &[1]], Some(false)),
            ([&[1], &[0]], Some(false)),
            ([&[0], &[0]], Some(true)),
        ] {
            let head = [bof(0x0005), entries.map(start).concat(), entry(EOF, &[])].concat();
            let gap = entry(0x0000, &vec![0; 46 - head.len()]);
            let stream = [head, gap, records().concat()].concat();
            assert_eq!(open(&compound(&stream)), [expected]);
        }
        // A sheet that does not come to its end is none, and neither is what is no workbook.
        let sheets = [(0, records()), (0, vec![bof(0x0010), row(1, 0x20)])];
        assert_eq!(open(&workbook(&[], &sheets)), [Some(true)]);
        assert!(Records::read(&workbook(&[], &sheets), false).cut);
        assert!(!Records::read(&workbook(&[], &sheets[..1]), false).cut);
        assert!(open(b"not a workbook").is_empty() && open(&[]).is_empty());
        assert!(open(&compound(&bof(0x0005))).is_empty());
    }

    #[test]
    fn what_a_sheet_hides_is_known_by_its_name() {
        // The hidden rows of each sheet among the first five.
        let covers = |bytes: &[u8]| {
            let covers = hiding(bytes)?.into_iter().map(|(name, cover)| {
                let rows = cover.map(|cover| hidden(5, |row| cover.row(row)));
                (name, rows)
            });
            Some(covers.collect::<Vec<_>>())
        };
        let with = |records: Vec<Vec<u8>>| [vec![bof(0x0010)], records, vec![entry(EOF, &[])]];
        let sheets = [
            (0, with(vec![row(2, 0x20)]).concat()),
            (1, with(vec![row(3, 0x20), row(1, 0)]).concat()),
            // It does not say which row it hides.
            (0, with(vec![entry(0x0208, &[2])]).concat()),
            (0, vec![bof(0x0010), row(1, 0)]),
        ];
        let expected = [Some(vec![2]), Some(vec![3]), None, None];
        let expected = ["A", "B", "C", "D"]
            .map(str::to_owned)
            .into_iter()
            .zip(expected);
        assert_eq!(covers(&workbook(&[], &sheets)), Some(expected.collect()));
        // A name is cut short, the records are encrypted, or they end too early.
        let cut = entry(0x0085, &[9, 9, 9, 9, 0, 0, 5, 0, b'X']);
        for head in [cut, entry(0x002f, &[1, 0])] {
            assert_eq!(covers(&workbook(&[head], &sheets)), None);
        }
        assert_eq!(covers(&compound(&bof(0x0005))), None);
        // Excel 95 writes a name without a byte about its characters.
        let name = [&[70, 0, 0, 0, 0, 0, 6][..], b"L\xf6hne2"].concat();
        let head = [
            words(BOF, [0x0500, 5, 0, 0]),
            entry(0x0085, &name),
            entry(EOF, &[]),
        ]
        .concat();
        let gap = entry(0, &vec![0; 66 - head.len()]);
        let stream = [head, gap, sheets[0].1.concat()].concat();
        assert_eq!(
            covers(&compound(&stream)),
            Some(vec![("Löhne2".to_owned(), Some(vec![2]))])
        );
    }

    #[test]
    fn formats_that_cannot_be_read_are_known_as_such() {
        let code = |id: u16, text: &str, count: u16| {
            let data = [
                &id.to_le_bytes()[..],
                &count.to_le_bytes(),
                &[0],
                text.as_bytes(),
            ];
            entry(0x041e, &data.concat())
        };
        let head = [
            code(164, ";;;", 3),
            code(165, "0.0", 30),
            words(0x00e0, [0, 164]),
            words(0x00e0, [0]),
        ];
        let records = Records::read(&workbook(&head, &[]), false);
        assert_eq!(records.codes[&164].as_deref(), Some(";;;"));
        assert_eq!(records.codes[&165], None);
        assert_eq!(records.looks.unwrap(), [Some((164, false)), None]);
        // One of the workbook's own that it does not spell out could show nothing.
        let known = [99, 164, 165, 166].map(|id| style(id, &records.codes).is_some());
        assert_eq!(known, [true, true, false, false]);
    }

    #[test]
    fn files_from_before_excel_5() {
        let code = |text: &str| entry(0x001e, &[&[text.len() as u8], text.as_bytes()].concat());
        let usual = [
            "Standard",
            "0",
            "#,##0.00",
            "\"$\"#,##0 ;\\(\"$\"#,##0\\)",
            "0.00%",
            "0.00E+00",
            "m/d/yy",
            "h:mm AM/PM",
        ];
        let usual = usual.map(code).concat();
        let read = |kind: u16, records: &[Vec<u8>]| {
            let head = words(0x0009, [2, kind]);
            let bytes = [head, records.concat(), entry(EOF, &[])].concat();
            Records::read(&bytes, false).sheets.pop()
        };
        let rows = [0x8000, 255, 0].map(|size| [size, 0, 0, 0].map(u16::to_le_bytes).concat());
        let rows = (0u16..).zip(rows).map(|(n, rest)| {
            entry(
                0x0008,
                &[&[n.to_le_bytes(), [0; 2], [0; 2]].concat()[..], &rest].concat(),
            )
        });
        let rows = rows.collect::<Vec<_>>().concat();
        let shown = read(0x0010, &[usual.clone(), rows, entry(0x0024, &[2, 3, 0, 0])]).unwrap();
        assert!(shown.open == Some(true) && shown.unclear.is_none() && !shown.lost);
        assert_eq!(hidden(5, |row| shown.row(row)), [0, 2]);
        assert_eq!(hidden(5, |column| shown.column(column)), [2, 3]);
        // No cell says which format it has.
        let shown = read(0x0010, &[usual, code(";;;")]).unwrap();
        assert_eq!(shown.unclear, Some("values"));
        // Several sheets in one file
        assert!(read(0x0100, &[]).is_none());
    }

    fn atom(head: u16, kind: u16, data: &[u8]) -> Vec<u8> {
        let size = (data.len() as u32).to_le_bytes();
        [&head.to_le_bytes()[..], &kind.to_le_bytes(), &size, data].concat()
    }

    /// An object that lies over these cells, and has these properties.
    fn shape(anchor: [u16; 9], properties: &[(u16, u32)]) -> Vec<u8> {
        let table = properties.iter();
        let table: Vec<u8> = table
            .flat_map(|(id, value)| [&id.to_le_bytes()[..], &value.to_le_bytes()].concat())
            .collect();
        let anchor = anchor.map(u16::to_le_bytes).concat();
        let parts = [
            atom(0x04b2, 0xf00a, &[0; 8]),
            atom((properties.len() as u16) << 4 | 3, 0xf00b, &table),
            atom(0, 0xf010, &anchor),
            atom(0, 0xf011, &[]),
        ];
        let drawing = entry(0x00ec, &atom(0xf, 0xf004, &parts.concat()));
        [drawing, words(0x005d, [21, 18])].concat()
    }

    fn chart() -> Vec<u8> {
        [bof(0x0020), entry(EOF, &[])].concat()
    }

    #[test]
    fn charts_and_pictures_show_with_their_cells() {
        // Over the columns B to D and the rows 3 to 6, the last one up to its upper edge.
        let moves = [0, 1, 0, 2, 0, 3, 9, 6, 0];
        let stays = [2, 1, 0, 2, 0, 3, 9, 6, 0];
        let picture = |number| (0x4104, number);
        let objects = [
            [shape(moves, &[]), chart()].concat(),
            [shape(stays, &[]), chart()].concat(),
            [shape(stays, &[(0x03bf, 0x0002_0002)]), chart()].concat(),
            shape(moves, &[picture(1)]),
            shape(stays, &[picture(2), (0x4186, 3)]),
            // Its place is not known.
            [words(0x005d, [21, 18]), chart()].concat(),
        ]
        .concat();
        let read = |state: u8, records: &[Vec<u8>]| {
            let records = [&[bof(0x0010)], records, &[objects.clone(), entry(EOF, &[])]].concat();
            let records = Records::read(&workbook(&[], &[(state, records)]), false);
            let charts: Vec<_> = records.plotted(0).map(|drawn| drawn.chart).collect();
            let names = (records.charts_on(0)).zip(["moves", "stays", "closed", "somewhere"]);
            let names = names.filter(|(start, _)| charts.contains(&Some(*start)));
            let names: Vec<_> = names.map(|(_, name)| name).collect();
            let shown = records.objects().filter(|(.., hider)| hider.is_none());
            let pictures: Vec<_> = shown.flat_map(|(_, o, _)| o.pictures.clone()).collect();
            (names.join(" "), pictures, records.unseen())
        };
        let all = ("moves stays somewhere".to_owned(), vec![1, 2, 3], 0);
        let some = ("stays".to_owned(), vec![2, 3], 1);
        assert_eq!(read(0, &[]), all);
        // What stands on a hidden sheet counts with it.
        assert_eq!(read(1, &[]), (String::new(), vec![], 0));
        // With one of its rows still there the chart shows, though flat.
        let rows = [2, 3, 4, 5].map(|n| row(n, 0x20));
        let most = ("moves stays".to_owned(), vec![1, 2, 3], 0);
        assert_eq!(read(0, &rows[..3]), most);
        assert_eq!(read(0, &rows), some);
        assert_eq!(read(0, &[column(1, 3, 2304, 1)]), some);
        assert_eq!(read(0, &[column(0, 2, 2304, 1)]), most);
        let others = words(0x0225, [2, 0]);
        assert_eq!(read(0, &[others.clone(), row(9, 0)]), some);
        assert_eq!(read(0, &[others, row(4, 0)]), most);
        // Nothing shows on a sheet that leaves open what it hides.
        assert_eq!(read(0, &[entry(0x0208, &[2])]), (String::new(), vec![], 2));
    }

    #[test]
    fn a_workbook_can_hide_all_its_charts_and_pictures() {
        let stays = [2, 1, 0, 2, 0, 3, 9, 6, 0];
        let objects = [
            [shape(stays, &[]), chart()].concat(),
            shape(stays, &[(0x4104, 1)]),
            entry(EOF, &[]),
        ]
        .concat();
        let sheets = [(0, vec![bof(0x0010), objects])];
        for (says, shows, unsure) in [
            (None, true, false),
            (Some(&[0, 0][..]), true, false),
            // Gray boxes, none, a number that stands for nothing, and a record that is cut short
            (Some(&[1, 0]), false, false),
            (Some(&[2, 0]), false, false),
            (Some(&[3, 0]), false, true),
            (Some(&[0]), false, true),
        ] {
            let head: Vec<_> = says.map(|data| entry(0x008d, data)).into_iter().collect();
            let records = Records::read(&workbook(&head, &sheets), false);
            let pictures = records
                .objects()
                .filter(|(_, object, hider)| hider.is_none() && object.pictures == [1]);
            assert_eq!(pictures.count(), usize::from(shows), "{says:?}");
            assert_eq!(records.plotted(0).count(), usize::from(shows), "{says:?}");
            assert_eq!(records.unseen(), usize::from(!shows), "{says:?}");
            assert_eq!(records.unsure, unsure, "{says:?}");
        }
    }

    /// A shape of a drawing, as it stands in a group: with these properties, and an anchor on the
    /// sheet or one in its group.
    fn member(properties: &[(u16, u32)], anchor: Option<[u16; 9]>) -> Vec<u8> {
        let table = properties.iter();
        let table: Vec<u8> = table
            .flat_map(|(id, value)| [&id.to_le_bytes()[..], &value.to_le_bytes()].concat())
            .collect();
        let anchor = match anchor {
            Some(anchor) => atom(0, 0xf010, &anchor.map(u16::to_le_bytes).concat()),
            None => atom(0, 0xf00f, &[0; 16]),
        };
        let parts = [
            atom(0x04b2, 0xf00a, &[0; 8]),
            atom((properties.len() as u16) << 4 | 3, 0xf00b, &table),
            anchor,
            atom(0, 0xf011, &[]),
        ];
        atom(0xf, 0xf004, &parts.concat())
    }

    /// A group: its own shape first, then the shapes and groups in it.
    fn group(flags: u32, anchor: Option<[u16; 9]>, members: &[Vec<u8>]) -> Vec<u8> {
        let own = member(&[(0x03bf, flags)], anchor);
        atom(0xf, 0xf003, &[own, members.concat()].concat())
    }

    /// The records of a sheet's drawing, as Excel writes them: one MSODRAWING record up to each
    /// shape, and the OBJ that stands for it.
    fn drawn(shapes: &[Vec<u8>]) -> Vec<u8> {
        let all = atom(
            0xf,
            0xf004,
            &[
                atom(1, 0xf009, &[0; 16]),
                atom(2, 0xf00a, &[0, 0, 0, 0, 5, 0, 0, 0]),
            ]
            .concat(),
        );
        let root = atom(0xf, 0xf003, &[all, shapes.concat()].concat());
        let art = atom(0xf, 0xf002, &[atom(0, 0xf008, &[0; 8]), root].concat());
        // Where the data of each shape ends.
        let (mut cuts, mut at) = (vec![], 0);
        while at + 8 <= art.len() {
            let (head, kind) = (word(&art, at).unwrap(), word(&art, at + 2).unwrap());
            let size = long(&art, at + 4).unwrap() as usize;
            at += 8 + if head & 0xf == 0xf { 0 } else { size };
            if kind == 0xf011 {
                cuts.push(at);
            }
        }
        let mut from = 0;
        let records = cuts.into_iter().map(|cut| {
            let part = [entry(0x00ec, &art[from..cut]), words(0x005d, [21, 18])].concat();
            from = cut;
            part
        });
        records.collect::<Vec<_>>().concat()
    }

    #[test]
    fn a_shape_in_a_group_is_hidden_with_it_and_lies_where_it_lies() {
        let (stays, moves) = ([2, 1, 0, 2, 0, 3, 9, 6, 0], [0, 1, 0, 2, 0, 3, 9, 6, 0]);
        let picture = |number| member(&[(0x4104, number)], None);
        let first = drawn(&[
            member(&[(0x4104, 1)], Some(stays)),
            // A hidden group, and a group in it: one drawing that does not show.
            group(
                0x0002_0002,
                Some(stays),
                &[picture(2), group(0, None, &[picture(3)])],
            ),
            // Without the bit that says it is set, the flag hides nothing.
            group(0x0002, Some(stays), &[picture(4)]),
            // A shape hidden in a group that shows.
            group(
                0,
                Some(stays),
                &[
                    member(&[(0x4104, 5), (0x03bf, 0x0002_0002)], None),
                    picture(6),
                ],
            ),
        ]);
        // Over the rows 3 to 6 of the second sheet, which are hidden, and anywhere.
        let rows = [2, 3, 4, 5].map(|n| row(n, 0x20)).concat();
        let second = drawn(&[
            group(0, Some(moves), &[picture(7), picture(8)]),
            group(0, Some(stays), &[picture(9)]),
        ]);
        let sheet = |records: Vec<u8>| (0, vec![bof(0x0010), records, entry(EOF, &[])]);
        let book = workbook(&[], &[sheet(first), sheet([rows, second].concat())]);
        let records = Records::read(&book, false);
        let shown = records.objects().filter(|(.., hider)| hider.is_none());
        let pictures: Vec<_> = shown.flat_map(|(_, o, _)| o.pictures.clone()).collect();
        assert_eq!(pictures, [1, 4, 6, 9]);
        // The hidden group, the hidden shape, and the group over hidden rows.
        assert_eq!(records.unseen(), 3);
    }

    #[test]
    fn a_drawing_cut_short_or_nested_deep_is_read_once_without_panic() {
        let mut nested = member(&[(0x4104, 1)], None);
        for _ in 0..10_000 {
            nested = group(0, None, &[nested]);
        }
        let hidden = group(0x0002_0002, Some([2; 9]), &[nested]);
        let records = drawn(&[hidden]);
        let book = |records: &[u8]| {
            let sheet = (0, vec![bof(0x0010), records.to_vec(), entry(EOF, &[])]);
            Records::read(&workbook(&[], &[sheet]), false)
        };
        let whole = book(&records);
        assert_eq!(whole.unseen(), 1);
        assert_eq!(
            whole
                .objects()
                .filter(|(.., hider)| hider.is_none())
                .count(),
            0
        );
        for cut in (0..records.len()).step_by(records.len() / 64 + 1) {
            book(&records[..cut]).unseen();
        }
    }

    #[test]
    fn a_picture_is_known_by_the_sheet_that_shows_it() {
        // An entry holds 36 bytes, a name, and the picture with one or two checksums.
        let entry_of = |name: &[u8], head: u16, kind: u16, front: usize, file: &[u8]| {
            let mut about = [0; 36];
            about[33] = name.len() as u8;
            let blip = atom(head, kind, &[&vec![7; front], file].concat());
            atom(0x62, 0xf007, &[&about[..], name, &blip].concat())
        };
        let entries = [
            entry_of(b"", 0x6e00, 0xf01e, 17, b"a png"),
            entry_of(b"a name", 0x46b0, 0xf01d, 33, b"a jpeg"),
            entry_of(b"", 0x3d40, 0xf01a, 50, b"a metafile"),
            entry_of(b"", 0x6e00, 0xf01e, 17, b"one that no sheet shows"),
            entry_of(b"", 0x6e00, 0xf01e, 17, b"one on a hidden sheet"),
        ];
        let store = atom(0xf, 0xf000, &atom(0xf, 0xf001, &entries.concat()));
        let (front, back) = store.split_at(100);
        let head = [entry(0x00eb, front), entry(CONTINUE, back)];
        let shows = |numbers: &[u32]| {
            let shapes = numbers
                .iter()
                .map(|&number| shape([2; 9], &[(0x4104, number)]));
            [vec![bof(0x0010)], shapes.collect(), vec![entry(EOF, &[])]].concat()
        };
        let sheets = [
            (1, shows(&[1, 5])),
            (0, shows(&[2])),
            (0, shows(&[3, 2, 1, 9])),
        ];
        let records = Records::read(&workbook(&head, &sheets), true);
        let mut found: Vec<_> = records.pictures().into_iter().collect();
        found.sort();
        let expected: [(&[u8], usize); 3] = [(b"a jpeg", 1), (b"a metafile", 2), (b"a png", 2)];
        assert_eq!(found, expected);
        // Without a reader for pictures nobody asks, and none is kept.
        assert!(
            Records::read(&workbook(&head, &sheets), false)
                .pictures()
                .is_empty()
        );
    }
}
