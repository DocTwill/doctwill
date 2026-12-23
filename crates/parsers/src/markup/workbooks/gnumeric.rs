//! Workbooks of Gnumeric (`.gnumeric`): XML, packed by gzip as a rule. It holds no results of formulas.
use super::{
    elements::{self, Elements, attributes, count, flagged},
    loose::{Looks, Loose, Place, guessed},
};
use crate::{
    spreadsheet::area,
    workbook::formula::Template,
    xls_book::{
        Book, Caps,
        sheets::{Kind, Look, MAX_COLUMNS, MAX_ROWS, Sheets},
        spend,
    },
};
use doctwill_core::{
    Error, Result, invalid,
    scripts::{self, Script},
};
use quick_xml::events::BytesStart;
use std::{
    borrow::Cow,
    cmp::Reverse,
    collections::{BTreeSet, BinaryHeap, HashMap},
    io::Read,
};

/// What a cell takes in the package beside its formula, at least.
const CELL: usize = 32;

/// Whether the text begins with a workbook of this kind. Each version named its elements anew.
pub(super) fn begins(text: &str) -> bool {
    elements::begins(text, "Workbook", |space| {
        space.starts_with("http://www.gnumeric.org/")
            || space.starts_with("http://www.gnome.org/gnumeric/")
    })
}

/// The file without its packing, or what is there of it.
pub(super) fn unpacked(bytes: &[u8], most: usize) -> Result<Cow<'_, [u8]>> {
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Ok(bytes.into());
    }
    let mut out = Vec::new();
    let mut packed = flate2::read::GzDecoder::new(bytes).take((most as u64).saturating_add(1));
    // What comes in front of a damaged place stays.
    let _ = packed.read_to_end(&mut out);
    if out.len() > most {
        return Err(Error::Limit("max_total_bytes", most));
    }
    Ok(out.into())
}

/// Cells that look the same: their first and last row and their first and last column.
struct Region {
    rows: (u32, u32),
    columns: (u32, u32),
    look: Look,
    link: Option<String>,
}

/// The regions of a sheet, which are asked for one place after the other. They lie side by side.
struct Regions<'r> {
    list: &'r [Region],
    /// The next one to come, by its first row.
    next: usize,
    /// Those of the row by their first column, and all of them by their last row.
    open: BTreeSet<(u32, usize)>,
    ends: BinaryHeap<Reverse<(u32, u32, usize)>>,
}

impl<'r> Regions<'r> {
    fn new(list: &'r mut [Region]) -> Self {
        list.sort_by_key(|region| region.rows.0);
        Self {
            list,
            next: 0,
            open: BTreeSet::new(),
            ends: BinaryHeap::new(),
        }
    }

    fn at(&mut self, (row, column): Place) -> Option<usize> {
        while let Some(region) = self.list.get(self.next).filter(|it| it.rows.0 <= row) {
            let (first, last) = (region.columns.0, region.rows.1);
            self.open.insert((first, self.next));
            self.ends.push(Reverse((last, first, self.next)));
            self.next += 1;
        }
        while let Some(&Reverse((last, first, number))) = self.ends.peek()
            && last < row
        {
            self.ends.pop();
            self.open.remove(&(first, number));
        }
        let (_, number) = self.open.range(..=(column, usize::MAX)).next_back()?;
        (self.list[*number].columns.1 >= column).then_some(*number)
    }
}

/// What a file says about a sheet, before it is written.
struct Sheet {
    name: String,
    state: &'static str,
    protected: bool,
    regions: Vec<Region>,
    hidden_rows: Vec<(u32, u32)>,
    hidden_columns: Vec<(u32, u32)>,
    cells: Loose,
    merges: Vec<[u32; 4]>,
    notes: Vec<(Place, String)>,
    /// How many charts, pictures and other drawings it has.
    drawings: usize,
}

struct Walk<'t> {
    xml: Elements<'t>,
    book: Sheets,
    caps: Caps,
    looks: Looks,
    /// The formats that values bring with them, by their numbers from 1.
    formats: Vec<String>,
    /// The formulas that cells share, by the names that the file gives them.
    shared: HashMap<String, Template>,
    /// What the shared ones may still take.
    room: usize,
    gaps: u32,
    outside: usize,
    drawings: usize,
    date1904: bool,
}

/// The first and the last line of some that follow each other, within `most`.
fn lines(tag: &BytesStart<'_>, most: u32) -> Result<Option<(u32, u32)>> {
    let (mut first, mut many, mut hidden) = (0, 1, false);
    for attribute in attributes(tag) {
        match attribute? {
            ("No", number) => first = count(&number),
            ("Count", number) => many = count(&number).max(1),
            ("Hidden", flag) => hidden = flagged(&flag),
            _ => {}
        }
    }
    let last = first.saturating_add(many - 1).min(most - 1);
    Ok((hidden && first < most).then_some((first, last)))
}

/// A text with its raised and lowered letters, which the format of the value names by their bytes:
/// `@[superscript=1:4:6]`.
fn raised(text: String, format: &str) -> String {
    let mut marked = String::new();
    let mut from = 0;
    for part in format.split('[').skip(1) {
        let Some((name, rest)) = part.split_once('=') else {
            continue;
        };
        let script = match name {
            "superscript" => Script::Raised,
            "subscript" => Script::Lowered,
            _ => continue,
        };
        let mut numbers = rest
            .trim_end_matches(']')
            .split(':')
            .map(str::parse::<usize>);
        if let (Some(Ok(1)), Some(Ok(start)), Some(Ok(end))) =
            (numbers.next(), numbers.next(), numbers.next())
            && start >= from
            && let Some((before, letters)) = text.get(from..start).zip(text.get(start..end))
        {
            marked.push_str(before);
            marked.push_str(&script.mark(letters));
            from = end;
        }
    }
    if from == 0 {
        return text;
    }
    marked.push_str(&text[from..]);
    scripts::plain(&marked).into_owned()
}

impl Walk<'_> {
    fn workbook(&mut self) -> Result<()> {
        if self.xml.child()?.is_none() {
            return Err(invalid("the XML holds no workbook"));
        }
        while let Some(tag) = self.xml.child()? {
            match tag.local_name().as_ref() {
                "DateConvention" => self.date1904 |= self.xml.text()?.contains("1904"),
                "Calculation" => {
                    for attribute in attributes(&tag) {
                        if let ("DateConvention", name) = attribute? {
                            self.date1904 |= name.contains("1904");
                        }
                    }
                    self.xml.skip()?;
                }
                "Sheets" => {
                    while let Some(tag) = self.xml.child()? {
                        match tag.local_name().as_ref() {
                            "Sheet" => self.sheet(&tag)?,
                            _ => self.xml.skip()?,
                        }
                    }
                }
                _ => self.xml.skip()?,
            }
        }
        Ok(())
    }

    fn sheet(&mut self, tag: &BytesStart<'_>) -> Result<()> {
        let mut sheet = Sheet {
            name: String::new(),
            state: "visible",
            protected: false,
            regions: Vec::new(),
            hidden_rows: Vec::new(),
            hidden_columns: Vec::new(),
            cells: Loose::new(self.caps.cells),
            merges: Vec::new(),
            notes: Vec::new(),
            drawings: 0,
        };
        let read = self.fill(tag, &mut sheet);
        // Of a file that is cut the last sheet has what stands in front of the cut.
        if !matches!(read, Err(Error::Limit(..))) {
            self.write(sheet)?;
        }
        read
    }

    fn fill(&mut self, tag: &BytesStart<'_>, sheet: &mut Sheet) -> Result<()> {
        for attribute in attributes(tag) {
            match attribute? {
                ("Visibility", state) if state.ends_with("VERY_HIDDEN") => {
                    sheet.state = "veryHidden";
                }
                ("Visibility", state) if state.ends_with("HIDDEN") => sheet.state = "hidden",
                ("Protected", flag) => sheet.protected = flagged(&flag),
                _ => {}
            }
        }
        while let Some(tag) = self.xml.child()? {
            match tag.local_name().as_ref() {
                "Name" => sheet.name = self.xml.text()?,
                "Styles" => {
                    while let Some(tag) = self.xml.child()? {
                        sheet.regions.extend(self.region(&tag)?);
                    }
                }
                "Cols" => {
                    while let Some(tag) = self.xml.child()? {
                        sheet.hidden_columns.extend(lines(&tag, MAX_COLUMNS)?);
                        self.xml.skip()?;
                    }
                }
                "Rows" => {
                    while let Some(tag) = self.xml.child()? {
                        sheet.hidden_rows.extend(lines(&tag, MAX_ROWS)?);
                        self.xml.skip()?;
                    }
                }
                "Cells" => {
                    while let Some(tag) = self.xml.child()? {
                        self.cell(&tag, &mut sheet.cells)?;
                    }
                }
                "MergedRegions" => {
                    while self.xml.child()?.is_some() {
                        if let Some(place) = area(self.xml.text()?.trim()) {
                            let (start, end) = (place.start, place.end);
                            sheet.merges.push([start.0, end.0, start.1, end.1]);
                        }
                    }
                }
                "Objects" => {
                    while let Some(tag) = self.xml.child()? {
                        self.object(&tag, sheet)?;
                    }
                }
                _ => self.xml.skip()?,
            }
        }
        Ok(())
    }

    /// An area and how its cells look. None for one without a place in a sheet.
    fn region(&mut self, tag: &BytesStart<'_>) -> Result<Option<Region>> {
        let (mut rows, mut columns) = ((0, 0), (0, 0));
        for attribute in attributes(tag) {
            match attribute? {
                ("startRow", number) => rows.0 = count(&number),
                ("endRow", number) => rows.1 = count(&number),
                ("startCol", number) => columns.0 = count(&number),
                ("endCol", number) => columns.1 = count(&number),
                _ => {}
            }
        }
        let (mut look, mut link) = (Look::default(), None);
        while let Some(tag) = self.xml.child()? {
            if tag.local_name().as_ref() != "Style" {
                self.xml.skip()?;
                continue;
            }
            for attribute in attributes(&tag) {
                match attribute? {
                    ("Format", code) => look.format = usable(&code),
                    ("Hidden", flag) => look.secret = flagged(&flag),
                    _ => {}
                }
            }
            while let Some(tag) = self.xml.child()? {
                let name = tag.local_name();
                let (mut kind, mut target) = (Cow::Borrowed(""), Cow::Borrowed(""));
                for attribute in attributes(&tag) {
                    match (name.as_ref(), attribute?) {
                        ("Font", ("Bold", flag)) => look.bold = flagged(&flag),
                        ("HyperLink", ("type", text)) => kind = text,
                        ("HyperLink", ("target", text)) => target = text,
                        _ => {}
                    }
                }
                if !target.trim().is_empty() {
                    // A place in this workbook
                    let inside = if kind == "GnmHLinkCurWB" { "#" } else { "" };
                    link = Some(format!("{inside}{}", target.trim()));
                }
                self.xml.skip()?;
            }
        }
        let known = rows.0 <= rows.1 && columns.0 <= columns.1;
        Ok(known.then_some(Region {
            rows,
            columns,
            look,
            link,
        }))
    }

    fn cell(&mut self, tag: &BytesStart<'_>, cells: &mut Loose) -> Result<()> {
        let (mut place, mut kind) = ((0, 0), None);
        let (mut format, mut shared, mut area) = (None, None, (1, 1));
        for attribute in attributes(tag) {
            match attribute? {
                ("Row", number) => place.0 = count(&number),
                ("Col", number) => place.1 = count(&number),
                ("ValueType", number) => kind = Some(count(&number)),
                ("ValueFormat", code) => format = Some(code),
                ("ExprID", name) => shared = Some(name),
                ("Rows", number) => area.0 = count(&number),
                ("Cols", number) => area.1 = count(&number),
                _ => {}
            }
        }
        // The first versions put the text into an element of its own, beside the style of the cell.
        let text = self.xml.own("Content")?;
        if kind.is_none() {
            let formula: Option<Cow<'_, str>> = match (text.trim().strip_prefix('='), shared) {
                (Some(formula), name) => {
                    if let Some(name) = name {
                        let template = Template::new(formula.to_owned(), place);
                        self.shared.insert(name.into_owned(), template);
                    }
                    Some(Cow::from(formula))
                }
                (None, Some(name)) => {
                    let formula = self.shared.get(&*name).map(|formula| formula.at(place).0);
                    let formula = formula.filter(|text| spend(&mut self.room, text.len()));
                    // Without a text it shows nothing.
                    let Some(formula) = formula else {
                        return Ok(());
                    };
                    Some(formula.into())
                }
                (None, None) => None,
            };
            if let Some(formula) = formula {
                return self.spread(place, area, &formula, cells);
            }
        }
        let (kind, text) = match kind {
            Some(10) => return Ok(()),
            Some(20) => {
                let truth = flagged(&text);
                (Kind::Bool, Cow::from(if truth { "1" } else { "0" }))
            }
            Some(50) => (Kind::Error, text.into()),
            Some(60) => match &format {
                Some(format) => (Kind::Text, raised(text, format).into()),
                None => (Kind::Text, text.into()),
            },
            _ => guessed(text.into()),
        };
        if text.is_empty() {
            return Ok(());
        }
        let own = match format.as_deref().and_then(usable) {
            Some(code) if kind == Kind::Number => {
                if self.formats.last() != Some(&code) {
                    self.formats.push(code);
                }
                self.formats.len() as u32
            }
            _ => 0,
        };
        cells.add(place, kind, own, Some(&text), None)
    }

    /// Adds a cell with a formula. One formula for an area gives each cell of that a result, and the
    /// file names only the first one.
    fn spread(
        &mut self,
        (row, column): Place,
        (rows, columns): (u32, u32),
        formula: &str,
        cells: &mut Loose,
    ) -> Result<()> {
        let first = (row, column);
        cells.add(first, Kind::Number, 0, None, Some(formula))?;
        let rows = row..row.saturating_add(rows).min(MAX_ROWS);
        let columns = column..column.saturating_add(columns).min(MAX_COLUMNS);
        for row in rows {
            for column in columns.clone() {
                if (row, column) == first {
                    continue;
                }
                if !spend(&mut self.room, formula.len() + CELL) {
                    return Ok(());
                }
                cells.add((row, column), Kind::Number, 0, None, Some(formula))?;
            }
        }
        Ok(())
    }

    fn object(&mut self, tag: &BytesStart<'_>, sheet: &mut Sheet) -> Result<()> {
        if tag.local_name().as_ref() != "CellComment" {
            sheet.drawings += 1;
            return self.xml.skip();
        }
        let (mut place, mut note) = (None, String::new());
        for attribute in attributes(tag) {
            match attribute? {
                ("ObjectBound", name) => place = area(name.trim()).map(|place| place.start),
                ("Text", text) => note = text.into_owned(),
                _ => {}
            }
        }
        sheet.notes.extend(place.map(|place| (place, note)));
        self.xml.skip()
    }

    fn write(&mut self, mut sheet: Sheet) -> Result<()> {
        let book = &mut self.book;
        book.begin(std::mem::take(&mut sheet.name))?;
        book.state(sheet.state);
        if sheet.protected {
            book.protect();
        }
        for (first, last) in sheet.hidden_columns {
            book.hide_columns(first, last);
        }
        for region in &sheet.regions {
            if let Some(target) = &region.link {
                let ((top, bottom), (left, right)) = (region.rows, region.columns);
                if top < MAX_ROWS && left < MAX_COLUMNS {
                    let (bottom, right) = (bottom.min(MAX_ROWS - 1), right.min(MAX_COLUMNS - 1));
                    book.link([top, bottom, left, right], target)?;
                }
            }
        }
        for area in sheet.merges {
            book.merge(area)?;
        }
        for (place, note) in sheet.notes {
            book.note(place, note)?;
        }
        self.outside += sheet.cells.outside;
        self.drawings += sheet.drawings;
        let numbers = sheet.regions.iter().map(|region| region.look.clone());
        let numbers: HashMap<_, _> = numbers
            .map(|look| (look.clone(), self.looks.number(look)))
            .collect();
        let mut regions = Regions::new(&mut sheet.regions);
        let (looks, formats) = (&mut self.looks, &self.formats);
        let look = |place: Place, own: u32| {
            let region = regions.at(place).map(|number| &regions.list[number].look);
            match (region, own.checked_sub(1)) {
                // A value brings its format along for a cell that has none.
                (region, Some(own)) if region.is_none_or(|look| look.format.is_none()) => looks
                    .number(Look {
                        format: formats.get(own as usize).cloned(),
                        ..region.cloned().unwrap_or_default()
                    }),
                (Some(look), _) => numbers.get(look).copied().unwrap_or_default(),
                (None, _) => 0,
            }
        };
        sheet
            .cells
            .write(book, &mut sheet.hidden_rows, &mut self.gaps, look)
    }
}

/// The code of a number format that says something. One of a text with styles inside is none.
fn usable(code: &str) -> Option<String> {
    let known = !code.is_empty() && !code.eq_ignore_ascii_case("general");
    (known && !(code.starts_with('@') && code.len() > 1)).then(|| code.to_owned())
}

/// The workbook, and whether it ends early.
pub(super) fn read(text: &str, caps: Caps) -> Result<(Book, bool)> {
    let mut walk = Walk {
        xml: Elements::new(text),
        book: Sheets::new(caps),
        caps,
        looks: Looks::new(),
        formats: Vec::new(),
        shared: HashMap::new(),
        room: caps.bytes / 8,
        gaps: super::GAPS,
        outside: 0,
        drawings: 0,
        date1904: false,
    };
    let cut = match walk.workbook() {
        Err(Error::Invalid(_)) if walk.book.len() > 0 => true,
        result => result.map(|()| false)?,
    };
    let mut book = walk.book.finish(&walk.looks.list, walk.date1904)?;
    book.warnings.extend(super::beyond(walk.outside));
    if walk.drawings > 0 {
        let them = if walk.drawings == 1 {
            "1 drawing"
        } else {
            &format!("{} drawings", walk.drawings)
        };
        book.warnings.push(format!(
            "The charts, pictures and shapes of a Gnumeric workbook are not read: {them}."
        ));
    }
    Ok((book, cut))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raised_letters_are_named_by_their_bytes() {
        let read = |text: &str, format: &str| raised(text.to_owned(), format);
        assert_eq!(read("10 m2", "@[superscript=1:4:5]"), "10 m²");
        assert_eq!(
            read(
                "é2 H2O",
                "@[bold=1:0:3][superscript=1:2:3][subscript=1:5:6]"
            ),
            "é² H₂O"
        );
        // It is told as switched off.
        assert_eq!(read("m2", "@[superscript=0:1:2]"), "m2");
        for format in [
            "@[superscript=1:1:2]",
            "@[superscript=1:9:12]",
            "@[superscript=1:3:2]",
            "@[superscript",
            "@[",
        ] {
            assert_eq!(read("é2", format), "é2", "{format}");
        }
    }

    #[test]
    fn regions_are_found_from_place_to_place() {
        let region = |rows, columns, format: &str| Region {
            rows,
            columns,
            look: Look {
                format: Some(format.into()),
                ..Look::default()
            },
            link: None,
        };
        let mut list = [
            region((2, 3), (0, 9), "c"),
            region((0, 1), (0, 0), "a"),
            region((0, 5), (20, 20), "d"),
            region((0, 1), (1, 3), "b"),
        ];
        let mut regions = Regions::new(&mut list);
        let mut at = |place| {
            let number = regions.at(place)?;
            regions.list[number].look.format.clone()
        };
        let found = [
            (0, 0),
            (0, 2),
            (0, 4),
            (1, 0),
            (1, 20),
            (2, 5),
            (3, 0),
            (4, 0),
            (4, 20),
            (9, 20),
        ]
        .map(&mut at);
        let known = found.map(|found| found.unwrap_or_default());
        assert_eq!(known, ["a", "b", "", "a", "d", "c", "c", "", "d", ""]);
    }
}
