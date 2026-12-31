//! Two sequential reads of actual cells. Never allocate the advertised worksheet rectangle.
use super::{
    bands::{self, Band, Bands, Bold, Hiding, Names, Writer},
    display::{self, Style, decoded},
    frames::Sides,
    merged_start::{Moved, Order, put_back, uncover},
    office::sheet_title,
    room::{self, End, Gauge, Lost, Merged},
    services::Session,
    sheet_links::{Catalog, Links},
    unseen::{Unseen, secret},
    usual_cells::{Next, Sheets},
    visibility::{Hidden, WorksheetIndex, worksheets},
    workbook::Template,
};
use calamine::{
    Cell, Data, DataRef, Dimensions, Reader, SheetType, SheetVisible, Xlsx, XlsxFormulaMetadata,
};
use doctwill_core::{Builder, Error, Limits, Result, invalid, scripts};
use ooxml_numfmt::{DateSystem, FormatOptions};
use serde_json::{Value, json};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, HashMap, HashSet},
    io::Cursor,
};

pub(super) type Book<'a> = Xlsx<Cursor<&'a [u8]>>;

/// The compatibility reader copies an array formula to every result cell.
/// With metadata only explicit formulas arrive. Expand shared templates,
/// which really are separate formulas, but leave array results as values.
#[derive(Default)]
struct Shared {
    /// By their number in the file: the area of the cells, a number that no other one has, and the
    /// formula. ISO 29500-1 §18.3.1.40: si links a cell to the master that contains the expression.
    /// Its range can begin at an overwritten cell.
    templates: HashMap<usize, (Dimensions, u32, Template)>,
    count: u32,
    missing: usize,
}

impl Shared {
    /// The formula of a cell, and the number of the template of which it is a copy like others, or 0.
    fn expression(
        &mut self,
        at: (u32, u32),
        formula: Option<XlsxFormulaMetadata>,
    ) -> Option<(String, u32)> {
        let formula = formula?;
        match formula {
            XlsxFormulaMetadata::Normal { formula } => return Some((formula, 0)),
            XlsxFormulaMetadata::Shared {
                shared_index,
                range: Some(area),
                formula,
            } => {
                self.count += 1;
                let template = Template::new(formula.clone(), at);
                self.templates
                    .insert(shared_index, (area, self.count, template));
                return Some((formula, 0));
            }
            XlsxFormulaMetadata::SharedDerived { shared_index } => {
                if let Some((area, number, template)) = self.templates.get(&shared_index)
                    && area.contains(at.0, at.1)
                {
                    let (formula, alike) = template.at(at);
                    return Some((formula, if alike { *number } else { 0 }));
                }
            }
            _ => (),
        }
        self.missing += 1;
        None
    }
}

pub(super) fn address(row: u32, mut col: u32) -> String {
    // From the end: ten digits and seven letters at most.
    let (mut text, mut at) = ([0; 17], 17);
    let mut put = |c: u8, more: u32| {
        at -= 1;
        text[at] = c + more as u8;
    };
    let mut row = row + 1;
    loop {
        put(b'0', row % 10);
        row /= 10;
        if row == 0 {
            break;
        }
    }
    loop {
        put(b'A', col % 26);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    str::from_utf8(&text[at..]).expect("ASCII").to_owned()
}

/// The place of a cell such as `$B$12`, from zero.
pub(super) fn position(text: &str) -> Option<(u32, u32)> {
    let text = text.trim().as_bytes();
    let mut i = usize::from(text.first() == Some(&b'$'));
    let mut column = 0u32;
    let start = i;
    while let Some(c) = text.get(i).filter(|c| c.is_ascii_alphabetic()) {
        column = column * 26 + u32::from(c.to_ascii_uppercase() - b'A') + 1;
        i += 1;
        if i - start > 3 {
            return None;
        }
    }
    i += usize::from(text.get(i) == Some(&b'$'));
    let row: u32 = std::str::from_utf8(text.get(i..)?).ok()?.parse().ok()?;
    (column > 0 && column <= 16_384 && (1..=1_048_576).contains(&row))
        .then(|| (row - 1, column - 1))
}

/// The place of an area such as `A6:G67`, or of a single cell.
pub(super) fn area(text: &str) -> Option<Dimensions> {
    let (first, last) = text.split_once(':').unwrap_or((text, text));
    let (start, end) = (position(first)?, position(last)?);
    // Some programs begin with the last corner.
    Some(Dimensions {
        start: (start.0.min(end.0), start.1.min(end.1)),
        end: (start.0.max(end.0), start.1.max(end.1)),
    })
}

fn value<'a>(cell: &'a DataRef<'_>) -> bands::Value<'a> {
    match cell {
        DataRef::String(text) => bands::Value::Text(text),
        DataRef::SharedString(text) => bands::Value::Text(text),
        DataRef::Int(n) => bands::Value::Number(*n as f64),
        DataRef::Float(n) => bands::Value::Number(*n),
        DataRef::DateTime(date) => bands::Value::Date(date.as_f64().to_bits()),
        DataRef::DateTimeIso(text) | DataRef::DurationIso(text) => {
            bands::Value::Date(bands::mark(text))
        }
        _ => bands::Value::Other,
    }
}

/// A cell with spaces only, or with a formula that returns an empty text, shows nothing.
pub(super) fn blank(cell: &DataRef<'_>) -> bool {
    match cell {
        DataRef::Empty => true,
        DataRef::String(text) => text.trim().is_empty(),
        DataRef::SharedString(text) => text.trim().is_empty(),
        _ => false,
    }
}

/// Whether a cell holds a number that is none, as `1e999` becomes.
fn endless(cell: &DataRef<'_>) -> bool {
    match cell {
        DataRef::Float(number) => !number.is_finite(),
        DataRef::DateTime(date) => !date.as_f64().is_finite(),
        _ => false,
    }
}

/// A cell with its place and the number of its style.
type Styled<'a> = ((u32, u32), (Cell<DataRef<'a>>, usize));

/// The next cell that counts.
fn styled<'a>(
    cells: &mut Next<'_, (Cell<DataRef<'a>>, usize)>,
    counts: impl Fn(&(u32, u32), &DataRef<'_>) -> bool,
) -> Result<Option<Styled<'a>>> {
    while let Some((cell, style)) = cells()? {
        let at = cell.get_position();
        if counts(&at, cell.get_value()) {
            return Ok(Some((at, (cell, style))));
        }
    }
    Ok(None)
}

/// Reads which of these rows show bold text. The formula reader has no styles, so this reads the
/// sheet again, and only when a decision needs it.
fn bold_rows(
    book: &mut Book<'_>,
    usual: &Sheets<'_>,
    sheet: &str,
    hidden: &Hidden,
    moved: &Moved,
    mut bold: Bold,
) -> Result<Bold> {
    let Some(last) = bold.rows().into_iter().max() else {
        return Ok(bold);
    };
    let cells = usual.cells(book, sheet, hidden)?;
    let heavy: Vec<_> = cells
        .styles()
        .iter()
        .map(|style| style.font.as_ref().is_some_and(|font| font.is_bold()))
        .collect();
    cells.styled(|cells| {
        let mut read = || styled(cells, |_, value| !hidden.disordered || !blank(value));
        let mut order = Order::new(moved, hidden.disordered);
        while let Some(((r, c), (cell, style))) = order.next(&mut read)? {
            doctwill_core::cancel::check()?;
            if r > last {
                break;
            }
            if !blank(cell.get_value()) && !hidden.contains(r, c) {
                bold.add(r, heavy.get(style).is_some_and(|&heavy| heavy));
            }
        }
        Ok(bold)
    })
}

/// Only the value reader drops an unlinked declaration. The original
/// positions still govern named ranges, including ones on hidden sheets.
pub(super) fn open<'a>(
    bytes: &'a [u8],
    copy: &'a mut Vec<u8>,
) -> Result<(Book<'a>, Option<Vec<String>>)> {
    match Xlsx::new(Cursor::new(bytes)) {
        Err(error) => {
            let mut names = Vec::new();
            *copy = crate::visibility::without_unlinked(bytes, &mut names)?
                .ok_or_else(|| invalid(error))?;
            let book = Xlsx::new(Cursor::new(copy.as_slice())).map_err(invalid)?;
            Ok((book, Some(names)))
        }
        Ok(book) => Ok((book, None)),
    }
}

pub(super) fn options(book: &Book<'_>) -> FormatOptions {
    FormatOptions {
        date_system: if book.has_1904_epoch() {
            DateSystem::Date1904
        } else {
            DateSystem::Date1900
        },
        ..Default::default()
    }
}

pub(super) fn styles(styles: &[calamine::Style]) -> Vec<Style> {
    styles
        .iter()
        .map(|s| match &s.number_format {
            Some(f) => Style::new(&decoded(&f.format_code), f.format_id),
            None => Style::General,
        })
        .collect()
}

/// Whether cells in these styles have a line at the left and at the right.
fn sides(styles: &[calamine::Style]) -> Sides {
    let sides = styles.iter().map(|style| {
        let borders = style.borders.as_ref();
        borders.map_or((false, false), |borders| {
            (borders.left.is_visible(), borders.right.is_visible())
        })
    });
    sides.collect()
}

/// The merged areas of a sheet, and the number of those that cannot be read.
pub(super) fn merges(
    book: &mut Book<'_>,
    sheet: &str,
    hidden: &Hidden,
) -> Result<(Vec<Dimensions>, usize)> {
    match hidden.merges()? {
        Some(merges) => Ok(merges),
        // Too much follows the cells to keep it, so the sheet is read once more.
        None => Ok((book.merge_cells_by_sheet_name(sheet).map_err(invalid)?, 0)),
    }
}

/// What a document says before its workbook is read.
struct Before {
    fields: BTreeMap<String, Value>,
    warnings: usize,
}

impl Before {
    fn of(out: &Builder) -> Self {
        Self {
            fields: out.doc.metadata.fields.clone(),
            warnings: out.doc.warnings.len(),
        }
    }

    /// Forgets what was read since.
    fn restore(self, out: &mut Builder, session: &mut Session) {
        session.video = Default::default();
        session.handed.clear();
        let doc = &mut out.doc;
        doc.metadata.fields = self.fields;
        doc.warnings.truncate(self.warnings);
        (doc.content, doc.blocks) = Default::default();
        (doc.tables, doc.images) = Default::default();
        if session.book.is_some() {
            session.book = Some(crate::workbook::Book::new(out.limits.max_output_bytes));
        }
    }
}

pub fn xlsx(
    out: &mut Builder,
    bytes: &bytes::Bytes,
    index: WorksheetIndex,
    session: &mut Session,
) -> Result<()> {
    let before = Before::of(out);
    let reason = match index.sheets.values().any(|sheet| sheet.odd) {
        true => None,
        false => match attempt(out, bytes, index, session) {
            Err(Error::Invalid(reason)) => Some(reason),
            done => return done,
        },
    };
    // A cell that cannot be read costs that cell, not the workbook.
    let index = worksheets(bytes)?;
    let (copy, lost) = match (crate::mend::mend(bytes, &index.sheets), reason) {
        (Ok(Some(mended)), _) => mended,
        (_, Some(reason)) => return Err(Error::Invalid(reason)),
        // The sheet only looked odd.
        (Ok(None), None) => return attempt(out, bytes, index, session),
        (Err(error), None) => return Err(error),
    };
    before.restore(out, session);
    for (sheet, count) in &lost {
        out.warn(match count {
            1 => format!("Left out a cell or formula of sheet {sheet} that cannot be read."),
            n => format!("Left out {n} cells or formulas of sheet {sheet} that cannot be read."),
        });
    }
    if !lost.is_empty() {
        out.field("incomplete", true);
    }
    let index = worksheets(&copy)?;
    attempt(out, &copy.into(), index, session)
}

/// Reads a workbook. Where the quick reader of usual cells gives up, all is read again without it.
fn attempt(
    out: &mut Builder,
    bytes: &bytes::Bytes,
    index: WorksheetIndex,
    session: &mut Session,
) -> Result<()> {
    let (before, gave_up) = (Before::of(out), Default::default());
    let done = read(out, bytes, index, session, &gave_up);
    if !gave_up.get() {
        return done;
    }
    before.restore(out, session);
    let mut index = worksheets(bytes)?;
    index
        .sheets
        .values_mut()
        .for_each(|sheet| sheet.cells = None);
    read(out, bytes, index, session, &gave_up)
}

fn read(
    out: &mut Builder,
    bytes: &bytes::Bytes,
    index: WorksheetIndex,
    session: &mut Session,
    gave_up: &std::cell::Cell<bool>,
) -> Result<()> {
    crate::visibility::left_out(out, "sheets", index.hidden);
    if index.guessed {
        out.warn("Left out a sheet: the workbook does not say clearly whether it shows.".into());
        out.field("incomplete", true);
    }
    if index.unsure {
        out.warn("Left out pictures, charts, text boxes and controls: the workbook does not say clearly whether they show.".into());
        out.field("incomplete", true);
    }
    let visibility = index.sheets;
    if index.metadata_repaired {
        out.warn("Normalized a nonstandard worksheet visibility flag or incomplete dimension hint. Cell addresses are unchanged.".into());
        out.field("worksheet_metadata_repaired", true);
    }
    let mut filtered = Vec::new();
    let package = index.repaired.as_deref().unwrap_or(bytes);
    let (mut book, missing) = open(package, &mut filtered)?;
    let usual = Sheets::new(package, index.shared_part, &visibility, &book, gave_up);
    if let Some(names) = missing {
        if names.is_empty() {
            out.warn("Excluded hidden sheet declarations with no package relationship.".into());
        } else {
            for name in names {
                out.warn(format!(
                    "Left out sheet {name} because its package relationship is missing."
                ));
            }
        }
        out.field("incomplete", true);
    }
    let opts = options(&book);
    for name in &index.damaged {
        out.warn(format!(
            "Left out sheet {name} because its data could not be read through the ZIP checksum."
        ));
        out.field("incomplete", true);
    }
    if let Some(first) = index.again.first() {
        out.warn(match index.again.len() {
            1 => format!("Left out sheet {first}: its cells are those of a sheet before it."),
            n => format!(
                "Left out {n} sheets, the first of them {first}: their cells are those of a sheet before them."
            ),
        });
        out.field("incomplete", true);
    }
    let again: HashSet<&str> = index.again.iter().map(String::as_str).collect();
    let concealed = book
        .sheets_metadata()
        .iter()
        .filter(|s| s.visible != SheetVisible::Visible && s.typ == SheetType::WorkSheet)
        .count();
    let mut names: Vec<_> = book
        .sheets_metadata()
        .iter()
        .filter(|s| s.visible == SheetVisible::Visible && s.typ == SheetType::WorkSheet)
        .filter(|s| !index.damaged.contains(&s.name) && !again.contains(s.name.as_str()))
        .map(|s| s.name.clone())
        .collect();
    let (mut shapes, whole) = super::sheet_shapes::read(out, bytes, session, &names, &visibility)?;
    if session.options.include_workflows {
        let named = session.book.is_some();
        super::workflows::inspect(
            out,
            bytes,
            &visibility,
            &names,
            &shapes,
            whole,
            named,
            session.options.include_macro_source,
        );
    } else if index.has_project {
        super::workflows::count(out, bytes);
    }
    // The signs of the pictures that a caller gets stand with the other objects of their sheet.
    let signed = session.hands() && !session.ocr();
    if signed {
        // The texts that the caller gives for them follow the sheets, as those of OCR do.
        session.handed.later = Some(Vec::new());
        let shapes = Some(&mut shapes[..]);
        pictures(out, session, bytes, (&names, &visibility), shapes)?;
    }
    let mut worksheet_merges = serde_json::Map::new();
    // The places that tables may still cover when they take in empty columns and rows.
    let mut remaining = out.limits.max_cells;
    let mut spare = out.limits.max_cells / 8;
    let mut merged = Merged::new(&out.limits);
    let mut lost = Lost::default();
    let mut row_links = Vec::new();
    let mut catalog = Catalog::new(&out.limits);
    let mut total = 0usize;
    let mut formulas = Vec::new();
    // Styles come after the formula records. Hold only coordinates until
    // we know which cells a viewer can see, including protected formulas.
    let mut positions = Vec::new();
    let mut visible_formulas = 0usize;
    let mut listed = true;
    let mut missing = Vec::new();
    let mut uncached = crate::uncached::Uncached::new(&out.limits);
    let budget = out.limits.max_archive_bytes as u64;
    let mut charts = super::charts::Sheets::open(bytes, opts.date_system, &visibility, budget)?;
    // The passages of a workbook hold its notes. Its text counts those of the cells that show.
    let mut notes = None;
    let mut noted = 0;
    let sides = OnceCell::new();
    let styles = OnceCell::new();
    let sizes = OnceCell::new();
    let parts = || {
        let part = |name| visibility.get(name).map_or("", |hidden| &hidden.part);
        room::behind(bytes, &names.iter().map(part).collect::<Vec<_>>())
    };
    let mut full = None;
    for (index, name) in names.iter().enumerate() {
        let begin = out.place();
        if session.options.location_markers {
            out.mark("sheet", index + 1);
        }
        let titled = |out: &mut _| sheet_title(out, name, session.options.location_markers);
        if let Some(limit) = room::whole(out, titled)? {
            if out.doc.blocks.is_empty() {
                return Err(Error::Limit(limit.0, limit.1));
            }
            out.back(begin);
            full = Some((index, limit));
            break;
        }
        let behind = || sizes.get_or_init(parts)[index];
        let hidden = visibility
            .get(name)
            .ok_or_else(|| invalid("missing worksheet relationship"))?;
        if session.options.location_markers {
            // Coordinates only. Never include the contents or names of hidden sheets.
            if index == 0 && concealed > 0 {
                out.append(&format!("\n\n<!-- Hidden sheets {concealed} -->"))?;
            }
            let mut rows = hidden.rows.iter().copied().collect::<Vec<_>>();
            rows.sort_unstable();
            let columns = hidden.columns.iter().collect::<Vec<_>>();
            for (kind, values) in [("rows", rows), ("columns", columns)] {
                if values.is_empty() {
                    continue;
                }
                let name = |n: u32| {
                    if kind == "rows" {
                        (n + 1).to_string()
                    } else {
                        let mut a = address(0, n);
                        a.pop();
                        a
                    }
                };
                out.append(&format!("\n\n<!-- Hidden {kind} "))?;
                let ranges = values.chunk_by(|l, r| *r == *l + 1);
                for (i, range) in ranges.enumerate() {
                    if i > 0 {
                        out.append(", ")?;
                    }
                    out.append(&name(range[0]))?;
                    if range.len() > 1 {
                        out.append("-")?;
                        out.append(&name(range[range.len() - 1]))?;
                    }
                }
                out.append(" -->")?;
            }
        }
        if hidden.unfinished {
            out.warn(format!(
                "Incomplete worksheet XML for sheet {name} ({}). Some notes, rules or merged areas may be missing.",
                hidden.part
            ));
            session.incomplete = true;
        }
        if let Some(book) = &mut session.book {
            book.sheet(name, hidden);
        }
        let shapes = std::mem::take(&mut shapes[index]);
        if hidden.unclear {
            out.warn(format!(
                "Left out the contents of sheet {name}: it hides rows or columns, and the file does not say which."
            ));
            out.field("incomplete", true);
            // What keeps its size shows, whatever cells are hidden.
            super::sheet_shapes::emit(out, session.book.as_mut(), name, shapes)?;
            continue;
        }
        if hidden.guessed {
            out.warn(format!(
                "Left out rows or columns of sheet {name}: the file does not say clearly whether they show."
            ));
            out.field("incomplete", true);
        }
        let (spans, unread) = merges(&mut book, name, hidden)?;
        if unread > 0 {
            out.warn(match unread {
                1 => format!("Ignored a merged area of sheet {name} whose place cannot be read."),
                n => {
                    format!("Ignored {n} merged areas of sheet {name} whose places cannot be read.")
                }
            });
        }
        let mut spans = bands::apart(out, name, spans);
        let moved = uncover(&mut spans, hidden);
        let mut bands = Bands::default();
        // Cells without a stored result, each with its formula.
        let mut open = HashMap::new();
        let mut empty_text = HashSet::new();
        // The formulas of this sheet, and its cells without a stored result.
        let (mut told, mut lacking) = (Vec::new(), Vec::new());
        // The first row with a formula that the list has no room for.
        let mut untold = None;
        let cells = usual.cells(&mut book, name, hidden)?;
        let look = || self::sides(cells.styles());
        hidden.frames.look(|| sides.get_or_init(look).clone());
        let mut places = Links::read(&hidden.rest, &hidden.relations);
        let mut last = None;
        let mut inputs = super::spreadsheet_links::RowInputs::default();
        let mut shared = Shared::default();
        let before = total;
        let mut gauge = Gauge::cells(&out.limits, total);
        let mut end = None;
        let mut order = Order::new(&moved, hidden.disordered);
        cells.formulas(|cells| {
            let mut read = || {
                while let Some(cell) = cells()? {
                    doctwill_core::cancel::check()?;
                    let (r, c) = cell.pos;
                    if c >= bands::MAX_COLUMNS || r >= bands::MAX_ROWS {
                        return Err(invalid("cell outside spreadsheet bounds"));
                    }
                    let formula = shared.expression(cell.pos, cell.formula);
                    if formula.is_none() && matches!(cell.value, DataRef::Empty) {
                        continue;
                    }
                    let above = last.replace(cell.pos);
                    if !hidden.disordered && above.is_some_and(|above| above >= cell.pos) {
                        return Err(invalid("duplicate or disordered worksheet cells"));
                    }
                    let array = formula.as_ref().and_then(|_| hidden.arrays.get(&cell.pos));
                    return Ok(Some((cell.pos, (cell.value, formula, array.copied()))));
                }
                Ok(None)
            };
            while let Some(((r, c), (content, formula, array))) = order.next(&mut read)? {
                let (formula, template) = formula.unzip();
                let empty = matches!(content, DataRef::Empty);
                let shows = !blank(&content) || empty && formula.is_some();
                if hidden.contains(r, c) {
                    if !shows {
                        continue;
                    }
                    bands.reached(r, hidden);
                    if hidden.row(r) {
                        bands.hidden_row(r);
                    } else {
                        bands.hidden_column(r, c);
                    }
                    continue;
                }
                if endless(&content) {
                    return Err(invalid("a cell holds a number that is none"));
                }
                if let Some(f) = formula.as_ref() {
                    if !shows {
                        empty_text.insert((r, c));
                    } else {
                        places.formula((r, c), f);
                    }
                    if let Some(book) = &mut session.book {
                        book.formula((r, c), f, array, template.unwrap_or(0));
                    }
                    if empty {
                        open.insert((r, c), uncached.beside(f));
                        if missing.len() + lacking.len() < 1000 {
                            lacking.push((r, c));
                        }
                    }
                    if session.book.is_none() && !session.options.include_formulas {
                        positions.push((r,c));
                    }
                    if session.options.include_formulas && !session.unlisted {
                        if formulas.len() + told.len() < out.limits.max_blocks {
                            let cached = || Data::from(content.clone()).to_string();
                            let cached = (!empty).then(|| scripts::plain(&cached()).into_owned());
                            let formula = format!("={}", f.trim_start_matches('='));
                            told.push(((r, c), json!({"sheet": name, "cell": address(r, c), "formula": formula, "cached": cached})));
                        } else {
                            untold.get_or_insert(r);
                        }
                    }
                }
                if !shows {
                    continue;
                }
                bands.reached(r, hidden);
                let band = bands.cell(r, c, value(&content));
                inputs.observe(&mut band.links, r, c, &content, formula.as_deref());
                total += 1;
                end = gauge.end(total, r, &behind);
                if end.is_some() {
                    break;
                }
            }
            Ok(())
        })?;
        put_back(&mut spans, &order.bare);
        if order.again > 0 {
            out.warn(match order.again {
                1 => {
                    format!("Ignored a cell of sheet {name} that the file states again further on.")
                }
                n => format!(
                    "Ignored {n} cells of sheet {name} that the file states again further on."
                ),
            });
        }
        let below = order.below.into_iter();
        let below = below.filter(|(_, (content, ..))| !blank(content));
        let below: Vec<_> = below.map(|(first, _)| first).collect();
        let end = end.or(hidden.end.map(|row| End {
            row,
            limit: ("max_archive_bytes", out.limits.max_archive_bytes),
        }));
        if session.book.is_some() || session.options.include_formulas {
            if shared.missing > 0 {
                out.warn(format!(
                    "{} shared formulas of sheet {name} have no matching template.",
                    shared.missing
                ));
            }
            if hidden.data_tables > 0 {
                out.warn(format!(
                    "Only stored results are available for {} what-if data tables of sheet {name}.",
                    hidden.data_tables
                ));
            }
        }
        let (rows, columns) = bands.concealed();
        crate::visibility::left_out(out, "rows", rows);
        crate::visibility::left_out(out, "columns", columns);
        let mut bands = bands.finish();
        if let Some(end) = end {
            bands::cut(&mut bands, end.row);
        }
        let bands = bands::merge(bands, spans.clone(), hidden, &mut merged)?;
        let bold = bands::undecided(&bands, hidden);
        let bold = bold_rows(&mut book, &usual, name, hidden, &moved, bold)?;
        let mut bands = bands::join(bands, hidden, &bold, &mut spare);
        let mut links = Vec::new();
        let mut required = bands
            .iter()
            .map(|b| b.area())
            .fold(0usize, usize::saturating_add);
        for band in &mut bands {
            let before = band.regions();
            let mut spacers = Vec::new();
            let mut left = before[0].left;
            for pair in before.windows(2) {
                let last = pair[0].right;
                let (right, end) = (pair[1].left, pair[1].right);
                if right == last + 2
                    && end - left < 256
                    && !hidden.column(last + 1)
                    && required.saturating_add(band.rows.len()) <= remaining
                    && let Some(rows) = band.links.rows(left, right, band.rows.len())
                {
                    required += band.rows.len();
                    spacers.push(last + 1);
                    links.push((left, right, end, rows.to_vec()));
                } else {
                    left = right;
                }
            }
            for column in spacers {
                band.bridge(column);
            }
        }
        bands::attach(&mut bands, hidden, remaining, &mut spare);
        remaining = bands
            .iter()
            .fold(remaining, |n, b| n.saturating_sub(b.area()));
        for (&from, &to) in &moved {
            places.follow(from, to);
        }
        let mut found = Found {
            links: places,
            name,
            hidden,
            open,
            empty_text,
            spans,
            moved,
            below,
            bands,
        };
        let ((unseen, held), end) = room::sheet(out, end, &mut catalog, |out, end, catalog| {
            if let Some(end) = end {
                found.cut(end.row);
            }
            // Passages are no blocks.
            if session.book.is_none()
                && let Some(full) = bands::fit(&mut found.bands, out, &behind)
            {
                found.cut(full.row);
                *end = Some(full);
            }
            let looks = (&styles, &opts);
            let written = found.write(out, session, &mut book, &usual, looks, catalog, &behind)?;
            if let (Err(_), Some(book)) = (&written, &mut session.book) {
                book.again();
            }
            Ok(written)
        })?;
        if let Some(book) = &mut session.book {
            book.continuations(&found.bands);
        }
        let Found { open, spans, .. } = found;
        // Where the sheet ends early, what its other rows hold does not count.
        let above = |row: u32| end.is_none_or(|end| row < end.row);
        if let Some(end) = end {
            told.retain(|((row, _), _)| above(*row));
            lacking.retain(|(row, _)| above(*row));
            if let Some(book) = &mut session.book {
                book.end(end.row);
            }
            total = before + held;
            lost.rows(name, end);
        }
        listed &= untold.is_none_or(|row| !above(row));
        for (left, right, end, rows) in links {
            let rows = rows.iter().filter(|&&row| above(row)).map(|row| row + 1);
            let rows: Vec<_> = rows.collect();
            if !rows.is_empty() {
                row_links.push(
                    json!({"sheet":name,"label_column":left+1,"calculation_column":right+1,
                    "end_column":end+1,"rows":rows}),
                );
            }
        }
        if session.options.include_table_cells && !spans.is_empty() {
            // Retain even empty template ranges outside an occupied band.
            // These do not represent new text and should not be indexed.
            let ranges: Vec<_> = spans
                .iter()
                .filter(|s| !hidden.contains(s.start.0, s.start.1) && above(s.start.0))
                .map(|s| {
                    Value::String(format!(
                        "{}:{}",
                        address(s.start.0, s.start.1),
                        address(s.end.0, s.end.1)
                    ))
                })
                .collect();
            worksheet_merges.insert(name.clone(), Value::Array(ranges));
        }
        unseen.report(out, name, session.book.is_none());
        // The styles came after the formulas, so the cells that hide them are known only now.
        // Without a list, the formulas of hidden cells count all the same.
        let untold = |position: (u32, u32)| unseen.formulas.contains(&position);
        let untold = match &session.book {
            Some(book) if session.unlisted => book.formulas().filter(|&at| untold(at)).count(),
            _ => told.iter().filter(|(at, _)| untold(*at)).count(),
        };
        if session.options.include_formulas {
            crate::visibility::left_out(out, "formulas", untold);
        }
        told.retain(|(position, _)| unseen.tells(*position));
        visible_formulas += told.len()
            + positions
                .drain(..)
                .filter(|&at| above(at.0) && unseen.tells(at))
                .count();
        for (position, formula) in &mut told {
            if let Some(words) = unseen.words.get(position) {
                formula["cached"] = words.as_str().into();
            } else if unseen.blank.contains(position) {
                formula["cached"] = "".into();
            }
        }
        let shows = |position: &&(u32, u32)| !unseen.cells.contains(position);
        let first = open.keys().filter(shows).min().copied();
        if let Some((r, c)) = first {
            uncached.add(name, || address(r, c), open.keys().filter(shows).count());
        }
        lacking.retain(|position| !unseen.cells.contains(position));
        formulas.extend(told.into_iter().map(|(_, formula)| formula));
        missing.extend(
            lacking
                .iter()
                .map(|&(r, c)| format!("{name}!{}", address(r, c))),
        );
        if let Some(book) = &mut session.book
            && !unseen.is_empty()
        {
            book.keep(unseen);
        }
        // Before the charts, for a chart begins a section of its own.
        super::sheet_shapes::emit(out, session.book.as_mut(), name, shapes)?;
        let drawn = out.doc.blocks.len();
        charts.emit(out, name, &hidden.part, Some(hidden))?;
        if let Some(book) = &mut session.book {
            book.drawn(drawn..out.doc.blocks.len());
        }
        // The text leaves out every note or threaded comment of the sheet; the passages hold
        // those of shown cells and lack those of hidden rows and columns. Each count tells what
        // its output lacks.
        if hidden.has_notes {
            let notes = notes.get_or_insert_with(|| crate::workbook::Notes::open(bytes));
            if let Some(notes) = notes {
                let passages = session.book.is_some();
                let cells = notes.cells(&hidden.part);
                noted += cells
                    .filter(|&(row, column)| !passages || hidden.contains(row, column))
                    .count();
            }
        }
    }
    crate::visibility::left_out(out, "notes", noted);
    let sheets = names.len();
    if let Some((index, limit)) = full {
        lost.sheets(&names[index], sheets - index, limit);
        names.truncate(index);
    }
    let chartsheets = charts.chartsheets(out, sheets, session.options.location_markers)?;
    if !row_links.is_empty() {
        out.field("linked_row_spacers", row_links);
    }
    if !missing.is_empty() {
        out.field("uncached_formulas", missing);
    }
    // The passages say it themselves.
    if session.book.is_none() {
        uncached.report(out);
    }
    if session.options.include_formulas && !session.unlisted {
        if !listed {
            out.warn(format!(
                "The list of formulas ends after {} of them: max_blocks ({}) is reached.",
                formulas.len(),
                out.limits.max_blocks
            ));
            out.field("incomplete", true);
        }
        out.field("formulas", Value::Array(formulas));
    }
    if session.media() && !signed {
        pictures(out, session, bytes, (&names, &visibility), None)?;
    }
    session.tell_later(out)?;
    session.read_media(out, 0)?;
    if merged.lost > 0 {
        let areas = match merged.lost {
            1 => "a merged area".to_owned(),
            n => format!("{n} merged areas"),
        };
        out.warn(format!(
            "The tables show {areas} as single cells: max_cells ({}) is reached.",
            out.limits.max_cells
        ));
    }
    lost.report(out);
    catalog.finish(out);
    if !worksheet_merges.is_empty() {
        out.field("worksheet_merges", Value::Object(worksheet_merges));
    }
    out.doc.programs.formulas = visible_formulas;
    if let Some(book) = &mut session.book {
        book.close(visibility, opts.date_system == DateSystem::Date1904);
    } else if index.may_have_queries {
        out.doc.programs.queries =
            crate::workbook::query_count(bytes, &names, visibility, out.limits.max_output_bytes);
    }
    out.field("sheet_names", [names, chartsheets].concat());
    out.field("total_cells", total);
    Ok(())
}

/// The pictures of the sheets. They add to the cells and must not cost them.
fn pictures(
    out: &mut Builder,
    session: &mut Session,
    bytes: &[u8],
    (names, sheets): (&[String], &HashMap<String, Hidden>),
    shapes: Option<&mut [Vec<super::sheet_shapes::Shape>]>,
) -> Result<()> {
    match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(mut package) => {
            super::sheet_media::extract(out, session, &mut package, names, sheets, shapes)
        }
        Err(error) => {
            session.incomplete = true;
            out.warn(format!("Workbook pictures skipped: {error}"));
            Ok(())
        }
    }
}

/// What the first reading of a sheet tells the second one, which writes its tables.
struct Found<'a> {
    name: &'a str,
    /// The links on its cells
    links: Links,
    hidden: &'a Hidden,
    /// Cells without a stored result, each with its formula.
    open: HashMap<(u32, u32), String>,
    /// Cells whose formula returns an empty text.
    empty_text: HashSet<(u32, u32)>,
    /// The merged areas, and where the first cells of those that begin hidden stand.
    spans: Vec<Dimensions>,
    moved: Moved,
    /// The first cells of those of them that have something else at the place of their text.
    below: Vec<(u32, u32)>,
    bands: Vec<Band>,
}

impl Found<'_> {
    /// Forgets the rows from this one on.
    fn cut(&mut self, end: u32) {
        self.open.retain(|(row, _), _| *row < end);
        self.empty_text.retain(|(row, _)| *row < end);
        self.below.retain(|first| self.moved[first].0 < end);
        bands::cut(&mut self.bands, end);
    }

    /// Writes the tables. Returns what they keep to themselves and how many cells they hold or,
    /// where a limit is reached, the row that the sheet has to end with. What is written is of no
    /// use then. All sheets share the `styles` of the workbook, which the first one reads.
    #[allow(clippy::too_many_arguments)]
    fn write(
        &self,
        out: &mut Builder,
        session: &mut Session,
        book: &mut Book<'_>,
        usual: &Sheets<'_>,
        (styles, opts): (&OnceCell<Vec<Style>>, &FormatOptions),
        catalog: &mut Catalog,
        behind: &dyn Fn() -> usize,
    ) -> Result<std::result::Result<(Unseen, usize), End>> {
        let cells = usual.cells(book, self.name, self.hidden)?;
        if let Some(book) = &mut session.book {
            book.looks(cells.styles());
        }
        let styles = styles.get_or_init(|| self::styles(cells.styles()));
        let mut unseen = Unseen::new(self.spans.clone(), secret(self.hidden, cells.styles()));
        self.below.iter().for_each(|&first| unseen.under(first));
        cells
            .styled(|cells| self.tables(out, session, cells, styles, unseen, opts, catalog, behind))
    }

    #[allow(clippy::too_many_arguments)]
    fn tables(
        &self,
        out: &mut Builder,
        session: &mut Session,
        cells: &mut Next<'_, (Cell<DataRef<'_>>, usize)>,
        styles: &[Style],
        mut unseen: Unseen,
        opts: &FormatOptions,
        catalog: &mut Catalog,
        behind: &dyn Fn() -> usize,
    ) -> Result<std::result::Result<(Unseen, usize), End>> {
        let (name, hidden) = (self.name, self.hidden);
        // Where the file states a cell again, the same one counts as in the first reading.
        let counts = |at: &(u32, u32), value: &DataRef<'_>| {
            !hidden.disordered
                || !matches!(value, DataRef::Empty)
                || self.open.contains_key(at)
                || self.empty_text.contains(at)
        };
        let mut read = || styled(cells, counts);
        let mut order = Order::new(&self.moved, hidden.disordered);
        let mut next = order.next(&mut read)?;
        let mut names = Names::default();
        let (mut held, mut empty) = (0, self.empty_text.len());
        let mut gauge = match &session.book {
            // It keeps positions in 32 bits.
            Some(book) => {
                let max_output_bytes = out.limits.max_output_bytes.min(u32::MAX as usize);
                let limits = Limits {
                    max_output_bytes,
                    ..out.limits
                };
                Gauge::bytes(&limits, book.used())
            }
            None => Gauge::bytes(&out.limits, out.doc.content.len()),
        };
        for band in &self.bands {
            if let Some(book) = &mut session.book {
                book.block(band, hidden);
            }
            let mut writer = match session.book {
                Some(_) => None,
                None => Some(Writer::new(out, name, band)?),
            };
            for &r in &band.rows {
                doctwill_core::cancel::check()?;
                let mut values = Vec::new();
                let mut room = out.limits.max_output_bytes;
                while let Some(((i, c), (cell, style))) = &next {
                    let (i, c) = (*i, *c);
                    if i > r {
                        break;
                    }
                    let formula = self.open.get(&(i, c));
                    let holds = !blank(cell.get_value()) || formula.is_some();
                    let value = formula.is_none().then(|| cell.get_value());
                    if !holds && self.empty_text.contains(&(i, c)) {
                        empty -= 1;
                        unseen.protect((i, c), *style);
                        unseen.below((i, c));
                    }
                    if i == r && holds && !hidden.contains(r, c) {
                        held += 1;
                        let text = unseen.text((r, c), value, *style, styles.get(*style), opts);
                        if let Some(mut text) = text {
                            if let Some(formula) = formula.filter(|_| unseen.tells((r, c))) {
                                text += formula;
                            }
                            if !self.links.is_empty() && unseen.tells((r, c)) {
                                self.links.record(catalog, name, (r, c), &text);
                            }
                            match &mut session.book {
                                Some(book) => {
                                    match unseen.words.get(&(r, c)) {
                                        Some(words) => {
                                            let words = DataRef::SharedString(words);
                                            book.cell((r, c), &words, *style, &text);
                                        }
                                        None => {
                                            let value = cell.get_value();
                                            let stored = book.cell((r, c), value, *style, &text);
                                            if let DataRef::DateTime(date) = value
                                                && !date.is_duration()
                                                && let Some(format) = styles.get(*style)
                                            {
                                                stored.compact_date =
                                                    format.compact_date(date.as_f64(), opts);
                                            }
                                        }
                                    }
                                    if let Some(end) = gauge.end(book.used(), r, behind) {
                                        return Ok(Err(end));
                                    }
                                }
                                None => {
                                    let look = styles.get(*style);
                                    let stored = value.filter(|_| out.include_table_cells);
                                    let stored = stored.and_then(|value| {
                                        display::stored(value, look, opts, &text)
                                    });
                                    let text = if out.plain_cells {
                                        text
                                    } else {
                                        self.links.on((r, c), text)
                                    };
                                    let Some(rest) = room.checked_sub(text.len()) else {
                                        return Ok(Err(gauge.full(r)));
                                    };
                                    room = rest;
                                    values.push((c, text, stored));
                                }
                            }
                        }
                    }
                    next = order.next(&mut read)?;
                }
                if let Some(writer) = &mut writer
                    && let Some(end) = writer.fits(out, &mut values, &mut gauge, r, behind)?
                {
                    return Ok(Err(end));
                }
            }
            if let Some(writer) = writer
                && let Some(end) = writer.ends(out, &mut names, &gauge)?
            {
                return Ok(Err(end));
            }
        }
        // There need not be any visible band after a formula returning "".
        while empty > 0 {
            let Some((position, (_, style))) = next else {
                break;
            };
            if self.empty_text.contains(&position) {
                empty -= 1;
                unseen.protect(position, style);
                unseen.below(position);
            }
            next = order.next(&mut read)?;
        }
        Ok(Ok((unseen, held)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_count_in_letters_and_from_one() {
        for (place, name) in [
            ((0, 0), "A1"),
            ((8, 25), "Z9"),
            ((9, 26), "AA10"),
            ((98, 51), "AZ99"),
            ((99, 52), "BA100"),
            ((0, 701), "ZZ1"),
            ((0, 702), "AAA1"),
            ((1_048_575, 16_383), "XFD1048576"),
            ((u32::MAX - 1, u32::MAX), "MWLQKWV4294967295"),
        ] {
            assert_eq!(address(place.0, place.1), name);
        }
        for column in 0..16_384 {
            let name = address(column / 7, column);
            assert_eq!(position(&name), Some((column / 7, column)), "{name}");
        }
    }
}
