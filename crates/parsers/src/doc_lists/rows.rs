//! Where the rows of a table end their cells, and how the cells are filled. The shared reader counts
//! a column between any two places at which some row ends a cell, and hands on neither the places
//! nor the fills. So the rows are read once more here, to join the edges that a person takes for
//! one, and to tell a row of names on grey from the rows below it.
use super::{
    old,
    records::{self, Part, Piece, Text, each, long, part, word},
};
use crate::office::columns;
use office_oxide::{
    DocumentIR,
    cfb::CfbReader,
    ir::{Element, InlineContent, Table, TableCell},
};
use std::{io::Cursor, mem};

/// The shared reader takes edges this close, in twentieths of a point, for one.
const NEAR: i32 = 4;
/// It puts tables that lie deeper than this one into the last of these levels.
const DEPTH: usize = 15;
/// The most cells that it takes in a row of Word 6 and 95.
pub(super) const OLD_CELLS: usize = 63;

type Colour = [u8; 3];

/// The edges of a row, and for each cell what it says about a merge down and its fill.
#[derive(Default)]
struct Shape {
    edges: Vec<i32>,
    down: Vec<u16>,
    fills: Vec<Option<Colour>>,
    /// Whether a cell is one with that before it, for Word 6 and 95. Later versions take the edge
    /// between them away.
    joined: Vec<bool>,
    floating: bool,
}

const GOES_ON: u16 = 1;
const BEGINS: u16 = 3;

impl Shape {
    /// [MS-DOC] §2.9.317: the number of cells, one edge more, then twenty bytes for each cell.
    fn read(mut value: &[u8]) -> Option<Self> {
        let count = usize::from(records::take(&mut value, 1)?[0]);
        let edges = records::take(&mut value, 2 * (count + 1))?.as_chunks().0;
        let cells = value.as_chunks::<20>().0.iter().take(count);
        Some(Self {
            edges: edges
                .iter()
                .map(|&at| i16::from_le_bytes(at).into())
                .collect(),
            down: cells
                .filter_map(|cell| Some(word(cell, 0)? >> 5 & 3))
                .collect(),
            fills: vec![],
            joined: vec![],
            floating: false,
        })
    }

    /// The same of Word 6 and 95: ten bytes for each cell, which may be left out, and no cell that
    /// goes on in the row below. The shared reader takes no more cells than a row of Word can have.
    fn old(mut value: &[u8]) -> Option<Self> {
        let count = usize::from(records::take(&mut value, 1)?[0]);
        let edges = records::take(&mut value, 2 * (count + 1))?.as_chunks().0;
        let cells = value.as_chunks::<10>().0;
        let joined = |i: usize| i > 0 && cells.get(i).is_some_and(|cell| cell[0] & 2 != 0);
        (1..=OLD_CELLS).contains(&count).then(|| Self {
            edges: edges
                .iter()
                .map(|&at| i16::from_le_bytes(at).into())
                .collect(),
            down: vec![0; count],
            fills: vec![],
            joined: (0..count).map(joined).collect(),
            floating: false,
        })
    }

    /// The cells that a person sees, each by its number and with its left and right side.
    fn cells(&self) -> impl Iterator<Item = (usize, [i32; 2])> {
        let count = self.edges.len().saturating_sub(1);
        let alone = |&i: &usize| !self.joined.get(i).is_some_and(|&joined| joined);
        (0..count).filter(alone).map(move |i| {
            let next = (i + 1..count).find(alone).unwrap_or(count);
            (i, [self.edges[i], self.edges[next]])
        })
    }

    /// Takes the fills of the cells from one of them on.
    fn fill(&mut self, first: usize, fills: impl Iterator<Item = Option<Colour>>) {
        self.fills.resize(first, None);
        self.fills.extend(fills);
    }

    /// Whether it says something about each cell. The shared reader takes no other row.
    fn whole(&self) -> bool {
        self.down.len() + 1 == self.edges.len()
    }
}

/// The colours that Word 97 knows by their number, from one on.
const COLOURS: [Colour; 16] = [
    [0, 0, 0],
    [0, 0, 255],
    [0, 255, 255],
    [0, 255, 0],
    [255, 0, 255],
    [255, 0, 0],
    [255, 255, 0],
    [255, 255, 255],
    [0, 0, 128],
    [0, 128, 128],
    [0, 128, 0],
    [128, 0, 128],
    [128, 0, 0],
    [128, 128, 0],
    [128, 128, 128],
    [192, 192, 192],
];

/// `Shd` in [MS-DOC]: the two colours of a cell and the pattern in which the first lies on the
/// second. The fills are only compared, so every pattern is half of both here.
fn shade(value: &[u8; 10]) -> Option<Colour> {
    let colour =
        |at: usize| (value[at + 3] == 0).then(|| [value[at], value[at + 1], value[at + 2]]);
    mix(colour(0), colour(4), word(value, 8)?)
}

/// `Shd80`: the same as Word 97 writes it.
fn old_shade(value: &[u8; 2]) -> Option<Colour> {
    let value = u16::from_le_bytes(*value);
    let colour = |number: u16| {
        let at = usize::from(number & 31).checked_sub(1)?;
        COLOURS.get(at).copied()
    };
    mix(colour(value), colour(value >> 5), value >> 10)
}

fn mix(front: Option<Colour>, back: Option<Colour>, pattern: u16) -> Option<Colour> {
    let front = front.unwrap_or_default();
    match pattern {
        0 => back,
        1 => Some(front),
        2..=0x3e => {
            let back = back.unwrap_or([255; 3]);
            Some(std::array::from_fn(|i| front[i].midpoint(back[i])))
        }
        _ => None,
    }
}

/// The end of a paragraph: in how many tables it stands, and the row that ends there.
#[derive(Default)]
struct End {
    start: u32,
    end: u32,
    depth: usize,
    row: Option<Shape>,
    uncertain_fill: bool,
    relative: bool,
    below: bool,
}

impl End {
    /// Takes over a list of properties. Gives the place of more of them in the Data stream.
    fn read(&mut self, list: &[u8]) -> Option<u32> {
        let (mut inside, mut depth, mut more) = (self.depth > 0, self.depth, None);
        let read = each(list, |code, place| {
            let value = &list[place];
            match code {
                0x2416 => inside = value[0] & 1 != 0,
                // sprmTPc and sprmTDyaAbs. A paragraph-relative
                // position with a positive offset is distinct from a
                // page or margin anchor and the reserved alignments.
                0x360d => self.relative = value[0] >> 4 & 3 == 2,
                0x940f => self.below = word(value, 0).is_some_and(|y| (y as i16) > 0),
                0x6649 => depth = long(value, 0).map_or(0, |depth| depth as usize),
                0x244c if value[0] & 1 != 0 => {
                    self.row.get_or_insert_default();
                }
                0xd608 => {
                    self.row = Some(Shape::read(value).unwrap_or_default());
                    // Horizontal merge flags can give one visible cell
                    // several different raw backgrounds.
                    let cells = value
                        .first()
                        .and_then(|&n| value.get(3 + 2 * usize::from(n)..));
                    self.uncertain_fill |= cells.is_none_or(|cells| {
                        cells
                            .as_chunks::<20>()
                            .0
                            .iter()
                            .any(|cell| cell[0] & 3 != 0)
                    });
                }
                0xd609 | 0xd612 | 0xd616 | 0xd60c => {
                    // Only clear or solid colors can prove invisibility.
                    // The average used for a patterned heading cannot.
                    self.uncertain_fill |= if code == 0xd609 {
                        let (cells, rest) = value.as_chunks::<2>();
                        !rest.is_empty() || cells.iter().any(|v| u16::from_le_bytes(*v) >> 10 > 1)
                    } else {
                        let (cells, rest) = value.as_chunks::<10>();
                        !rest.is_empty()
                            || cells
                                .iter()
                                .any(|v| word(v, 8).is_none_or(|pattern| pattern > 1))
                    };
                    let Some(row) = &mut self.row else { return };
                    let fills = value.as_chunks().0.iter().map(shade);
                    match code {
                        0xd612 => row.fill(0, fills),
                        0xd616 => row.fill(22, fills),
                        0xd60c => row.fill(44, fills),
                        // Later versions write this one for Word 97, beside the others.
                        _ if !row.fills.is_empty() => {}
                        _ => row.fill(0, value.as_chunks().0.iter().map(old_shade)),
                    }
                }
                0x6645 | 0x6646 => more = long(value, 0),
                0xd62d | 0xd62e | 0xd660 | 0xd670..=0xd672 | 0x7627 | 0x7628 | 0x5600 => {
                    self.uncertain_fill = true;
                }
                _ => {}
            }
        });
        if let Some(row) = &mut self.row {
            row.floating = read.is_some() && self.relative && self.below;
        }
        self.uncertain_fill |= read.is_none();
        let inside = inside || self.row.is_some();
        self.depth = if inside { depth.clamp(1, DEPTH) } else { 0 };
        more
    }

    /// The same from a list of Word 6 or 95, which knows no table in another one.
    fn old(list: &[u8], macintosh: bool) -> Self {
        let mut end = Self::default();
        let (mut inside, mut changed) = (false, false);
        old::each(list, macintosh, |code, value| match code {
            24 => inside = value[0] & 1 != 0,
            25 if value[0] & 1 != 0 => {
                end.row.get_or_insert_default();
            }
            190 => end.row = Some(Shape::old(value).unwrap_or_default()),
            191 => {
                if let Some(row) = &mut end.row {
                    row.fill(0, value.as_chunks().0.iter().map(old_shade));
                }
            }
            // Cells that are put in, taken out, moved, merged or split behind the definition
            194..=198 => changed = true,
            _ => {}
        });
        if changed && let Some(row) = &mut end.row {
            *row = Shape::default();
        }
        end.depth = usize::from(inside || end.row.is_some());
        end
    }
}

/// The ends of all paragraphs, in the order of the stream. `None` for a damaged file.
fn ends(doc: &[u8], table: &[u8], data: &[u8]) -> Option<Vec<End>> {
    let mut ends: Vec<End> = Vec::new();
    // Paragraphs can share their properties. Reading them again must not outgrow the file.
    let mut budget = 8 * doc.len();
    for page in records::pages(doc, part(doc, table, 0x102)?) {
        let page = page?;
        for i in 0..page[511].into() {
            let mut end = End {
                start: long(page, 4 * i)?,
                end: long(page, 4 * i + 4)?,
                ..End::default()
            };
            if end.start >= end.end || ends.last().is_some_and(|last| last.end > end.start) {
                return None;
            }
            let list = records::record(page, i, true)?;
            if let Some(at) = end.read(list.get(2..).unwrap_or_default()) {
                let list = data.get(at as usize..)?;
                let len = usize::from(word(list, 0)?);
                budget = budget.checked_sub(len)?;
                end.read(list.get(2..)?.get(..len)?);
            }
            ends.push(end);
        }
    }
    Some(ends)
}

/// Paragraph marks whose cells explicitly have white backgrounds.
/// Every mark, column and fill must agree within one text piece. Rows
/// with partial, merged or nested cells supply no visibility evidence.
pub(super) fn white_cells(doc: &[u8], table: &[u8], data: &[u8]) -> Option<Vec<u32>> {
    let text = Text::read(doc, table)?;
    if text.shares() || super::pale::styled(doc, table) {
        return None;
    }
    let body = long(doc, 0x4c)? as usize;
    let ends = ends(doc, table, data)?;
    let mut cells = Vec::new();
    let mut white = Vec::new();
    for piece in text.pieces.iter().take_while(|piece| piece.cp < body) {
        let stop = piece
            .at
            .checked_add(piece.len.min(body - piece.cp).checked_mul(piece.width)?)?;
        let first = ends.partition_point(|end| end.end as usize <= piece.at);
        cells.clear();
        for end in ends[first..]
            .iter()
            .take_while(|end| end.end as usize <= stop)
        {
            let at = (end.end as usize).checked_sub(piece.width)?;
            let mark = doc.get(at..end.end as usize)?;
            if end.depth != 1 || (end.start as usize) < piece.at || !matches!(mark, [7] | [7, 0]) {
                cells.clear();
                continue;
            }
            let Some(row) = &end.row else {
                cells.push(at as u32);
                continue;
            };
            if !end.uncertain_fill
                && row.whole()
                && row.down.len() == cells.len()
                && row.down.iter().all(|&merge| merge == 0)
                && row.fills.len() == cells.len()
            {
                for (&place, &fill) in cells.iter().zip(&row.fills) {
                    if fill == Some([255; 3]) {
                        white.push(place);
                    }
                }
            }
            cells.clear();
        }
    }
    white.sort_unstable();
    Some(white)
}

/// The same of a file of Word 6 or 95.
fn old_ends(doc: &[u8]) -> Option<Vec<End>> {
    let mut ends: Vec<End> = Vec::new();
    for (start, end, paragraph) in old::paragraph_lists(doc, End::old)? {
        if start >= end || ends.last().is_some_and(|last| last.end > start) {
            return None;
        }
        ends.push(End {
            start,
            end,
            ..paragraph
        });
    }
    Some(ends)
}

/// The rows of a table, each with the tables that lie in its cells.
type Rows<'a> = Vec<(&'a Shape, Vec<Inner<'a>>)>;
struct Inner<'a>(Rows<'a>);

/// Groups the rows of the body into tables, as the shared reader does.
fn tables<'a>(ends: &'a [End], pieces: &[Piece], body: usize) -> Vec<Inner<'a>> {
    let mut tables = vec![];
    // The open tables from the outermost on: their rows, and the tables in the row to come.
    let mut open: Vec<(Rows<'a>, Vec<Inner<'a>>)> = vec![];
    let mut enter = |open: &mut Vec<(Rows<'a>, Vec<Inner<'a>>)>, depth: usize| {
        while open.len() > depth
            && let Some((rows, _)) = open.pop()
        {
            let around = open.last_mut().map_or(&mut tables, |(_, inner)| inner);
            around.push(Inner(rows));
        }
        open.resize_with(depth, Default::default);
    };
    for piece in pieces.iter().take_while(|piece| piece.cp < body) {
        let stop = piece.at + piece.len.min(body - piece.cp) * piece.width;
        let first = ends.partition_point(|end| end.end as usize <= piece.at);
        let here = ends[first..].iter();
        for end in here.take_while(|end| end.end as usize <= stop) {
            enter(&mut open, end.depth);
            if let (Some(row), Some((rows, inner))) = (&end.row, open.last_mut()) {
                rows.push((row, mem::take(inner)));
            }
        }
    }
    enter(&mut open, 0);
    tables
}

/// The places between which the shared reader counts a column.
struct Grid(Vec<i32>);

impl Grid {
    fn new(rows: &Rows<'_>) -> Self {
        let whole = rows.iter().filter(|(row, _)| row.whole());
        let mut grid: Vec<i32> = whole
            .flat_map(|(row, _)| row.edges.iter().copied())
            .collect();
        grid.sort_unstable();
        grid.dedup_by(|next, first| *next - *first <= NEAR);
        Self(grid)
    }

    /// How many columns a cell has between its sides.
    fn wide(&self, [left, right]: [i32; 2]) -> usize {
        let below = |edge: i32| self.0.partition_point(|&at| at < edge);
        (below(right).saturating_sub(below(left))).max(1)
    }
}

/// Makes one cell of those that a row of Word 6 or 95 merges. All but the first of them are empty. A
/// row in which one is not stays as it is.
fn join(table: &mut Table, rows: &Rows<'_>) {
    if table.rows.len() != rows.len() || !rows.iter().any(|(row, _)| row.joined.contains(&true)) {
        return;
    }
    let grid = Grid::new(rows);
    for (row, (shape, _)) in table.rows.iter_mut().zip(rows) {
        let mut cells = row.cells.iter().zip(&shape.joined);
        if row.cells.len() != shape.joined.len()
            || cells.any(|(cell, joined)| *joined && !empty(cell))
        {
            continue;
        }
        let mut joined = shape.joined.iter();
        row.cells.retain(|_| joined.next() == Some(&false));
        for (cell, (_, sides)) in row.cells.iter_mut().zip(shape.cells()) {
            cell.col_span = grid.wide(sides) as u32;
        }
    }
}

fn empty(cell: &TableCell) -> bool {
    cell.content.iter().all(|element| match element {
        Element::Paragraph(paragraph) => paragraph.content.iter().all(|part| match part {
            InlineContent::Text(text) => text.text.trim().is_empty(),
            InlineContent::LineBreak => true,
            _ => false,
        }),
        _ => false,
    })
}

/// For the cells of each row where they begin and end, and the fill of each cell of the table.
type Places = (Vec<Vec<Option<[f64; 2]>>>, Vec<Option<Colour>>);

/// The places and fills of the cells, if the rows are those from which the shared reader made them.
fn places(table: &Table, rows: &Rows<'_>) -> Option<Places> {
    if table.rows.len() != rows.len() {
        return None;
    }
    let grid = Grid::new(rows);
    let (mut places, mut fills) = (vec![], vec![]);
    // The merged cells that go on into the next row.
    let mut above: Vec<[i32; 2]> = vec![];
    for (row, (shape, _)) in table.rows.iter().zip(rows) {
        let (mut cells, mut here) = (row.cells.iter(), vec![]);
        let mut open = mem::take(&mut above).into_iter().peekable();
        for (i, [left, right]) in shape.cells() {
            if left > right {
                return None;
            }
            let down = if shape.whole() { shape.down[i] } else { 0 };
            if down == GOES_ON {
                while open.next_if(|merge| merge[0] + NEAR < left).is_some() {}
                let near =
                    |merge: &[i32; 2]| merge[0] - left <= NEAR && (merge[1] - right).abs() <= NEAR;
                if let Some(merge) = open.next_if(near) {
                    above.push(merge);
                    continue;
                }
            }
            let wide = shape.whole().then(|| grid.wide([left, right]));
            if cells.next()?.col_span as usize != wide.unwrap_or(1) {
                return None;
            }
            here.push(Some([left.into(), right.into()]));
            fills.push(shape.fills.get(i).copied().flatten());
            if down == BEGINS {
                above.push([left, right]);
            }
        }
        if cells.next().is_some() {
            return None;
        }
        places.push(here);
    }
    Some((places, fills))
}

fn inner(elements: &mut [Element]) -> impl Iterator<Item = &mut Table> {
    elements.iter_mut().filter_map(|element| match element {
        Element::Table(table) => Some(table),
        _ => None,
    })
}

fn settle(table: &mut Table, rows: &Rows<'_>) {
    join(table, rows);
    if let Some((places, fills)) = places(table, rows) {
        let cells = table.rows.iter_mut().flat_map(|row| &mut row.cells);
        cells
            .zip(fills)
            .for_each(|(cell, fill)| cell.background_color = fill);
        columns::settle(table, &places);
    }
    for (row, (_, found)) in table.rows.iter_mut().zip(rows) {
        let cells = row.cells.iter_mut();
        let inner: Vec<_> = cells.flat_map(|cell| inner(&mut cell.content)).collect();
        if inner.len() == found.len() {
            for (table, Inner(rows)) in inner.into_iter().zip(found) {
                settle(table, rows);
            }
        }
    }
}

/// Whether a table, or one in its cells, has several rows and columns.
fn grid(table: &Table) -> bool {
    let several = table.rows.len() > 1;
    let mut rows = table.rows.iter();
    rows.any(|row| {
        let wide = several && row.cells.len() > 1;
        wide || row.cells.iter().any(|cell| {
            let mut content = cell.content.iter();
            cell.col_span > 1 || content.any(|e| matches!(e, Element::Table(table) if grid(table)))
        })
    })
}

/// Gives the tables of the body the columns that a person sees, and their cells the fills. A row of
/// Word 6 or 95 that stands alone can hold cells that are one, so all tables of such a file are looked at.
pub(super) fn level(
    ir: &mut DocumentIR,
    bytes: &[u8],
    old: bool,
    floating: &mut Vec<bool>,
) -> Option<()> {
    let sections = ir.sections.iter_mut();
    let found: Vec<_> = sections.flat_map(|s| inner(&mut s.elements)).collect();
    let layout = old || found.iter().any(|table| grid(table));
    // A single row needs no column repair, but can still float. Only
    // look up such rows when the file can contain sprmTPc. The actual
    // property must be in the row's parsed property list below.
    if found.is_empty() || !layout && memchr::memmem::find(bytes, &[0x0d, 0x36]).is_none() {
        return None;
    }
    let mut file = CfbReader::new(Cursor::new(bytes)).ok()?;
    let doc = file.open_stream("WordDocument").ok()?;
    let (ends, pieces, body) = if old {
        let (pieces, body) = old::text(&doc)?;
        (old_ends(&doc)?, pieces, body)
    } else if word(&doc, 0)? == 0xa5ec {
        let table = file.open_stream(records::table_name(&doc)?).ok()?;
        let data = file.open_stream("Data").unwrap_or_default();
        let (_, body) = records::story(&doc, Part::Body)?;
        let ends = ends(&doc, &table, &data)?;
        (ends, Text::read(&doc, &table)?.pieces, body)
    } else {
        return None;
    };
    let tables = tables(&ends, &pieces, body);
    if tables.len() == found.len() {
        if !old
            && tables
                .iter()
                .any(|Inner(rows)| rows.first().is_some_and(|(shape, _)| shape.floating))
        {
            floating.extend(found.iter().zip(&tables).map(|(table, Inner(rows))| {
                !rows.is_empty()
                    && table.rows.len() == rows.len()
                    && rows.iter().all(|(shape, _)| shape.floating)
            }));
        }
        if layout {
            for (table, Inner(rows)) in found.into_iter().zip(&tables) {
                settle(table, rows);
            }
        }
    }
    Some(())
}
