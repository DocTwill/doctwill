//! What the limits leave for the sheets of a workbook, and where a sheet ends that needs more.
//!
//! A file beyond a limit is no damaged file. It is read up to the limit, and a warning names the
//! first row that is missing. What stands behind a sheet that does not fit gets a part of the room
//! too: a small sheet behind a large one often says what that is about. A file that fits is never
//! cut.
use crate::sheet_links::Catalog;
use doctwill_core::{Builder, Error, Limits, Result};
use std::io::Cursor;
use zip::ZipArchive;

/// A limit by its name, with its value.
pub(super) type Limit = (&'static str, usize);

/// The first row that is missing, counted from zero, and the limit that this sheet needs more of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct End {
    pub row: u32,
    pub limit: Limit,
}

/// One measure of a sheet, such as its cells. The sheet may take all that is left. Where this is not
/// enough, it ends with the last row that leaves an eighth of it, or less if what follows the sheet
/// cannot need as much.
pub(super) struct Gauge {
    limit: Limit,
    /// What a sheet that does not fit may use up, and whether that is final.
    share: usize,
    known: bool,
    /// The bytes of the file, at least, behind each unit of what follows. None where a few bytes
    /// can stand for any number of units.
    each: Option<usize>,
    /// The first row beyond the share.
    row: Option<u32>,
}

impl Gauge {
    fn new(limit: Limit, used: usize, each: Option<usize>) -> Self {
        Self {
            limit,
            share: limit.1 - limit.1.saturating_sub(used) / 8,
            known: false,
            each,
            row: None,
        }
    }

    /// `used` is what the sheets before this one have taken.
    pub fn cells(limits: &Limits, used: usize) -> Self {
        // `<c><v>1</v></c>` is the shortest cell.
        Self::new(("max_cells", limits.max_cells), used, Some(15))
    }

    pub fn blocks(limits: &Limits, used: usize) -> Self {
        // A row with this cell.
        Self::new(("max_blocks", limits.max_blocks), used, Some(26))
    }

    pub fn bytes(limits: &Limits, used: usize) -> Self {
        // A cell can name a long text by its number.
        Self::new(("max_output_bytes", limits.max_output_bytes), used, None)
    }

    /// Whether so much leaves something for what follows, whatever that is.
    pub fn has(&self, used: usize) -> bool {
        used <= self.share
    }

    /// Where the sheet has to end, if the rows down to this one use up more than there is. `behind`
    /// is the size of what follows the sheet in the file.
    #[inline]
    pub fn end(&mut self, used: usize, row: u32, behind: &dyn Fn() -> usize) -> Option<End> {
        match self.has(used) {
            true => None,
            false => self.beyond(used, row, behind),
        }
    }

    fn beyond(&mut self, used: usize, row: u32, behind: &dyn Fn() -> usize) -> Option<End> {
        if !std::mem::replace(&mut self.known, true) {
            let needs = match (behind(), self.each) {
                (0, _) => 0,
                (bytes, Some(each)) => bytes / each,
                (_, None) => usize::MAX,
            };
            let most = self.limit.1 - self.share;
            self.share = self.limit.1 - needs.min(most);
            if self.has(used) {
                return None;
            }
        }
        self.row.get_or_insert(row);
        (used > self.limit.1).then(|| self.full(row))
    }

    /// The end of a sheet whose row at hand needs more than there is.
    pub fn full(&self, row: u32) -> End {
        End {
            row: self.row.unwrap_or(row),
            limit: self.limit,
        }
    }
}

/// The room for merged areas.
pub(super) struct Merged {
    /// How many places those of one sheet may cover.
    pub area: usize,
    /// How many rows without a cell of their own those of all sheets may still add to tables.
    pub rows: usize,
    /// How many areas found no room.
    pub lost: usize,
}

impl Merged {
    pub fn new(limits: &Limits) -> Self {
        Self {
            area: limits.max_cells,
            rows: limits.max_cells,
            lost: 0,
        }
    }
}

/// The limits that a document reaches while it is written. Others tell that a part is not to be
/// opened at all.
pub(super) fn reached(error: &Error) -> Option<Limit> {
    match *error {
        Error::Limit(name @ ("max_blocks" | "max_cells" | "max_output_bytes"), most) => {
            Some((name, most))
        }
        _ => None,
    }
}

/// Writes a part of the document as a whole or, where a limit is reached, not at all. Returns that
/// limit then.
pub(super) fn whole(
    out: &mut Builder,
    write: impl FnOnce(&mut Builder) -> Result<()>,
) -> Result<Option<Limit>> {
    let place = out.place();
    match write(out) {
        Ok(()) => Ok(None),
        Err(error) => match reached(&error) {
            Some(limit) => {
                out.back(place);
                Ok(Some(limit))
            }
            None => Err(error),
        },
    }
}

/// Writes a sheet, and again with fewer rows where a limit is reached. `write` ends the sheet above
/// the row that it is given, and may move that up. It returns the row at which it had to stop, and
/// then nothing of what it wrote stays.
pub(super) fn sheet<T>(
    out: &mut Builder,
    mut end: Option<End>,
    links: &mut Catalog,
    mut write: impl FnMut(
        &mut Builder,
        &mut Option<End>,
        &mut Catalog,
    ) -> Result<std::result::Result<T, End>>,
) -> Result<(T, Option<End>)> {
    let begin = out.place();
    let rewind = links.checkpoint();
    let mut tries = 0;
    loop {
        let over = match write(out, &mut end, links)? {
            Ok(done) => return Ok((done, end)),
            Err(over) => over,
        };
        // The rows above this one leave room for what follows. Should they not, no row is told.
        tries += 1;
        let row = if tries < 4 { over.row } else { 0 };
        end = Some(End { row, ..over });
        out.back(begin);
        rewind(links);
    }
}

/// What the sheets of a workbook have used, and what they lack.
pub(super) struct Budget {
    /// The cells of the sheets that are read, down to the row where each ends.
    pub cells: usize,
    /// The places that are left for the tables, with those that are empty.
    pub remaining: usize,
    /// How many of them may go to empty rows and columns that join two tables.
    pub spare: usize,
    pub merged: Merged,
    pub links: Catalog,
    pub lost: Lost,
}

impl Budget {
    pub fn new(limits: &Limits) -> Self {
        Self {
            cells: 0,
            remaining: limits.max_cells,
            spare: limits.max_cells / 8,
            merged: Merged::new(limits),
            links: Catalog::new(limits),
            lost: Lost::default(),
        }
    }
}

/// What a workbook lacks because a limit was reached. The warnings come at the end, for the sheets
/// of which nothing is read share one.
#[derive(Default)]
pub(super) struct Lost {
    sheets: Vec<(String, End)>,
    /// The first sheet that is left out, with its title, and how many there are.
    rest: Option<(String, usize, Limit)>,
}

impl Lost {
    pub fn rows(&mut self, sheet: &str, end: End) {
        self.sheets.push((sheet.to_owned(), end));
    }

    /// Writes the title of a sheet. Without room for it, this sheet and those behind it are left
    /// out, `count` of them, and the answer is false.
    pub fn title(
        &mut self,
        out: &mut Builder,
        name: &str,
        count: usize,
        write: impl FnOnce(&mut Builder) -> Result<()>,
    ) -> Result<bool> {
        let Some(limit) = whole(out, write)? else {
            return Ok(true);
        };
        if out.doc.blocks.is_empty() {
            return Err(Error::Limit(limit.0, limit.1));
        }
        self.sheets(name, count, limit);
        Ok(false)
    }

    /// The last sheets, none of which is read.
    pub fn sheets(&mut self, first: &str, count: usize, limit: Limit) {
        self.rest = Some((first.to_owned(), count, limit));
    }

    /// Whether something is missing.
    pub fn report(self, out: &mut Builder) -> bool {
        let any = !self.sheets.is_empty() || self.rest.is_some();
        // A sheet without any row left is told in one line with the others like it.
        let (empty, cut): (Vec<_>, Vec<_>) =
            self.sheets.into_iter().partition(|(_, end)| end.row == 0);
        for (sheet, end) in cut {
            out.warn(format!(
                "Left out the rows of sheet {sheet} from row {} on: {}.",
                end.row + 1,
                said(end.limit)
            ));
        }
        if let Some((sheet, end)) = empty.first() {
            let what = match empty.len() {
                1 => format!("all rows of sheet {sheet}"),
                n => format!("all rows of {n} sheets, the first of them {sheet}"),
            };
            out.warn(format!("Left out {what}: {}.", said(end.limit)));
        }
        if let Some((sheet, count, limit)) = self.rest {
            left_out(out, &sheet, count, limit);
        }
        if any {
            out.field("incomplete", true);
        }
        any
    }
}

fn said((name, most): Limit) -> String {
    format!("{name} ({most}) is reached")
}

/// Fails where so many bytes more would be too many.
pub(super) fn has(out: &Builder, bytes: usize) -> Result<()> {
    let most = out.limits.max_output_bytes;
    match out.doc.content.len().saturating_add(bytes) <= most {
        true => Ok(()),
        false => Err(Error::Limit("max_output_bytes", most)),
    }
}

/// Says that a file ends after so many of its rows, lines or records. Without one of them it is
/// refused.
pub(super) fn ends_after(out: &mut Builder, kind: &str, read: usize, limit: Limit) -> Result<()> {
    if out.doc.blocks.is_empty() {
        return Err(Error::Limit(limit.0, limit.1));
    }
    out.warn(format!(
        "Left out the {kind}s from {kind} {} on: {}.",
        read + 1,
        said(limit)
    ));
    out.field("incomplete", true);
    Ok(())
}

/// Says that a file ends before `what`, such as `the rows from row 7`.
pub(super) fn ends_before(out: &mut Builder, what: &str, limit: Limit) {
    out.warn(format!("Left out {what} on: {}.", said(limit)));
    out.field("incomplete", true);
}

/// Says that sheets are left out with their names.
pub(super) fn left_out(out: &mut Builder, first: &str, count: usize, limit: Limit) {
    let what = match count {
        1 => format!("sheet {first}"),
        n => format!("{n} sheets, the first of them {first}"),
    };
    out.warn(format!("Left out {what}: {}.", said(limit)));
    out.field("incomplete", true);
}

/// Says that some things are left out, such as the charts of a sheet.
pub(super) fn missing(out: &mut Builder, what: &str, place: &str, count: usize, limit: Limit) {
    let things = match (count, what) {
        (1, "embedded object") => format!("an {what}"),
        (1, _) => format!("a {what}"),
        (n, "text box") => format!("{n} text boxes"),
        (n, _) => format!("{n} {what}s"),
    };
    out.warn(format!("Left out {things} of {place}: {}.", said(limit)));
    out.field("incomplete", true);
}

/// The unpacked size of the sheets, drawings and charts of a workbook that a reader comes to after
/// each of these sheets.
pub(super) fn behind(bytes: &[u8], sheets: &[&str]) -> Vec<usize> {
    let Ok(mut package) = ZipArchive::new(Cursor::new(bytes)) else {
        return vec![usize::MAX; sheets.len()];
    };
    let mut size = 0u64;
    const DRAWN: [&str; 3] = ["xl/drawings/", "xl/charts/", "xl/chartsheets/"];
    for at in 0..package.len() {
        let drawn = |name: &str| DRAWN.iter().any(|folder| name.starts_with(folder));
        let part = package.by_index_raw(at).ok();
        let part = part.filter(|part| part.name().is_ok_and(|name| drawn(&name)));
        size = size.saturating_add(part.map_or(0, |part| part.size()));
    }
    let mut sizes: Vec<_> = (sheets.iter().rev())
        .map(|part| {
            let after = usize::try_from(size).unwrap_or(usize::MAX);
            let part = package.by_name(part.trim_start_matches('/'));
            size = size.saturating_add(part.map_or(u64::MAX, |part| part.size()));
            after
        })
        .collect();
    sizes.reverse();
    sizes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_that_fits_is_never_cut_and_another_leaves_room() {
        let limits = Limits {
            max_cells: 800,
            ..Limits::default()
        };
        // The row in which a sheet of ten cells in each row has to end.
        let end = |used: usize, rows: u32, behind: usize| {
            let mut gauge = Gauge::cells(&limits, used);
            (0..rows).find_map(|row| gauge.end(used + (row as usize + 1) * 10, row, &|| behind))
        };
        let at = |row| {
            Some(End {
                row,
                limit: ("max_cells", 800),
            })
        };
        assert_eq!(
            [end(0, 80, 0), end(0, 80, 1 << 20), end(300, 50, 1 << 20)],
            [None; 3]
        );
        // Nothing follows, then a little, then much.
        assert_eq!(
            [end(0, 81, 0), end(0, 81, 300), end(0, 81, 1 << 20)],
            [at(80), at(78), at(70)]
        );
        assert_eq!([end(400, 90, 0), end(400, 90, 1 << 20)], [at(40), at(35)]);
        // Nothing was left before it began.
        assert_eq!([end(800, 9, 1 << 20), end(900, 9, 0)], [at(0), at(0)]);
    }
}
