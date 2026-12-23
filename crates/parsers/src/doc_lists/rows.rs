//! Where the rows of a table end their cells, and how the cells are filled. The shared reader counts
//! a column between any two places at which some row ends a cell, and hands on neither the places
//! nor the fills. So the rows are read once more here, to join the edges that a person takes for
//! one, and to tell a row of names on grey from the rows below it.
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

type Colour = [u8; 3];

/// The edges of a row, and for each cell what it says about a merge down and its fill.
#[derive(Default)]
struct Shape {
    edges: Vec<i32>,
    down: Vec<u16>,
    fills: Vec<Option<Colour>>,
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
                0xd609 | 0xd612 | 0xd616 | 0xd60c => {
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

/// For the cells of each row where they begin and end, and the fill of each cell of the table.
type Places = (Vec<Vec<Option<[f64; 2]>>>, Vec<Option<Colour>>);

/// The places and fills of the cells, if the rows are those from which the shared reader made them.
fn places(table: &Table, rows: &Rows<'_>) -> Option<Places> {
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
    let (mut places, mut fills) = (vec![], vec![]);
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

/// Gives the tables of the body the columns that a person sees, and their cells the fills.
pub(super) fn level(ir: &mut DocumentIR, bytes: &[u8]) -> Option<()> {
    let sections = ir.sections.iter_mut();
    let found: Vec<_> = sections.flat_map(|s| inner(&mut s.elements)).collect();
    if !found.iter().any(|table| grid(table)) {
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
