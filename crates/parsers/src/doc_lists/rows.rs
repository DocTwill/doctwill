//! Where the rows of a table end their cells. The shared reader counts a column between any two
//! places at which some row does, and hands on none of them. So the rows are read once more here,
//! to join the edges that a person takes for one.
use super::records::{self, Part, Text, each, long, part, word};
use crate::office::columns;
use office_oxide::{
    DocumentIR,
    cfb::CfbReader,
    ir::{Element, Table},
};
use std::{io::Cursor, mem};

/// The shared reader takes edges this close, in twentieths of a point, for one.
const NEAR: i32 = 4;
/// It puts tables that lie deeper than this one into the last of these levels.
const DEPTH: usize = 15;

/// The edges of a row, and for each cell what it says about a merge down.
#[derive(Default)]
struct Shape {
    edges: Vec<i32>,
    down: Vec<u16>,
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
        })
    }

    /// Whether it says something about each cell. The shared reader takes no other row.
    fn whole(&self) -> bool {
        self.down.len() + 1 == self.edges.len()
    }
}

/// The end of a paragraph: in how many tables it stands, and the row that ends there.
#[derive(Default)]
struct End {
    start: u32,
    end: u32,
    depth: usize,
    row: Option<Shape>,
}

impl End {
    /// Takes over a list of properties. Gives the place of more of them in the Data stream.
    fn read(&mut self, list: &[u8]) -> Option<u32> {
        let (mut inside, mut depth, mut more) = (self.depth > 0, self.depth, None);
        each(list, |code, place| {
            let value = &list[place];
            match code {
                0x2416 => inside = value[0] & 1 != 0,
                0x6649 => depth = long(value, 0).map_or(0, |depth| depth as usize),
                0x244c if value[0] & 1 != 0 => {
                    self.row.get_or_insert_default();
                }
                0xd608 => self.row = Some(Shape::read(value).unwrap_or_default()),
                0x6645 | 0x6646 => more = long(value, 0),
                _ => {}
            }
        });
        let inside = inside || self.row.is_some();
        self.depth = if inside { depth.clamp(1, DEPTH) } else { 0 };
        more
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

/// The rows of a table, each with the tables that lie in its cells.
type Rows<'a> = Vec<(&'a Shape, Vec<Inner<'a>>)>;
struct Inner<'a>(Rows<'a>);

/// Groups the rows of the body into tables, as the shared reader does.
fn tables<'a>(ends: &'a [End], text: &Text, body: usize) -> Vec<Inner<'a>> {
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
    for piece in text.pieces.iter().take_while(|piece| piece.cp < body) {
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

/// Where each cell of the table begins and ends, if the rows are those from which the shared
/// reader made it.
fn places(table: &Table, rows: &Rows<'_>) -> Option<Vec<Vec<Option<[f64; 2]>>>> {
    if table.rows.len() != rows.len() {
        return None;
    }
    let whole = rows.iter().filter(|(row, _)| row.whole());
    let mut grid: Vec<i32> = whole
        .flat_map(|(row, _)| row.edges.iter().copied())
        .collect();
    grid.sort_unstable();
    grid.dedup_by(|next, first| *next - *first <= NEAR);
    let below = |edge: i32| grid.partition_point(|&at| at < edge);
    let mut places = vec![];
    // The merged cells that go on into the next row.
    let mut above: Vec<[i32; 2]> = vec![];
    for (row, (shape, _)) in table.rows.iter().zip(rows) {
        let (mut cells, mut here) = (row.cells.iter(), vec![]);
        let mut open = mem::take(&mut above).into_iter().peekable();
        for (i, sides) in shape.edges.windows(2).enumerate() {
            let (left, right) = (sides[0], sides[1]);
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
            let wide = if shape.whole() {
                (below(right) - below(left)).max(1)
            } else {
                1
            };
            if cells.next()?.col_span as usize != wide {
                return None;
            }
            here.push(Some([left.into(), right.into()]));
            if down == BEGINS {
                above.push([left, right]);
            }
        }
        if cells.next().is_some() {
            return None;
        }
        places.push(here);
    }
    Some(places)
}

fn inner(elements: &mut [Element]) -> impl Iterator<Item = &mut Table> {
    elements.iter_mut().filter_map(|element| match element {
        Element::Table(table) => Some(table),
        _ => None,
    })
}

fn settle(table: &mut Table, rows: &Rows<'_>) {
    if let Some(places) = places(table, rows) {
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

/// Whether a table, or one in its cells, has cells over more than one column.
fn merged(table: &Table) -> bool {
    let mut cells = table.rows.iter().flat_map(|row| &row.cells);
    cells.any(|cell| {
        let mut content = cell.content.iter();
        cell.col_span > 1 || content.any(|e| matches!(e, Element::Table(table) if merged(table)))
    })
}

/// Gives the tables of the body the columns that a person sees.
pub(super) fn level(ir: &mut DocumentIR, bytes: &[u8]) -> Option<()> {
    let sections = ir.sections.iter_mut();
    let found: Vec<_> = sections.flat_map(|s| inner(&mut s.elements)).collect();
    if !found.iter().any(|table| merged(table)) {
        return None;
    }
    let mut file = CfbReader::new(Cursor::new(bytes)).ok()?;
    let doc = file.open_stream("WordDocument").ok()?;
    if word(&doc, 0)? != 0xa5ec {
        return None;
    }
    let table = file.open_stream(records::table_name(&doc)?).ok()?;
    let data = file.open_stream("Data").unwrap_or_default();
    let ends = ends(&doc, &table, &data)?;
    let (_, body) = records::story(&doc, Part::Body)?;
    let tables = tables(&ends, &Text::read(&doc, &table)?, body);
    if tables.len() == found.len() {
        for (table, Inner(rows)) in found.into_iter().zip(&tables) {
            settle(table, rows);
        }
    }
    Some(())
}
