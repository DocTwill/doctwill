//! Two sequential reads of actual cells. Never allocate the advertised worksheet rectangle.
use super::{
    bands::{self, Band, Bands, Hiding, Names, Writer},
    display::{self, Style},
    office::sheet_title,
    room::{self, End, Gauge, Lost, Merged},
    services::Session,
    unseen::{Unseen, secret},
    visibility::{Hidden, WorksheetIndex, worksheets},
};
use calamine::{
    Data, DataRef, Dimensions, Reader, SheetType, SheetVisible, Xlsx, XlsxFormulaMetadata,
};
use doctwill_core::{Builder, Error, Limits, Result, invalid};
use ooxml_numfmt::{DateSystem, FormatOptions};
use serde_json::{Value, json};
use std::{
    cell::OnceCell,
    collections::{BTreeSet, HashMap, HashSet},
    io::Cursor,
};

type Book<'a> = Xlsx<Cursor<&'a [u8]>>;

/// The compatibility reader copies an array formula to every result cell.
/// With metadata only explicit formulas arrive. Expand shared templates,
/// which really are separate formulas, but leave array results as values.
#[derive(Default)]
struct Shared {
    templates: HashMap<usize, Template>,
    missing: usize,
}

struct Template {
    area: Dimensions,
    // ISO 29500-1 §18.3.1.40: si links a cell to the master that
    // contains the expression. Its range can begin at an overwritten cell.
    master: (u32, u32),
    formula: String,
}

impl Shared {
    fn expression(
        &mut self,
        at: (u32, u32),
        formula: Option<XlsxFormulaMetadata>,
    ) -> Option<String> {
        let formula = formula?;
        match formula {
            XlsxFormulaMetadata::Normal { formula } => return Some(formula),
            XlsxFormulaMetadata::Shared {
                shared_index,
                range: Some(area),
                formula,
            } => {
                self.templates.insert(
                    shared_index,
                    Template {
                        area,
                        master: at,
                        formula: formula.clone(),
                    },
                );
                return Some(formula);
            }
            XlsxFormulaMetadata::SharedDerived { shared_index } => {
                if let Some(template) = self.templates.get(&shared_index)
                    && template.area.contains(at.0, at.1)
                {
                    return Some(super::workbook::translated(
                        &template.formula,
                        template.master,
                        at,
                    ));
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

/// Which of these rows show bold text only. The formula reader has no styles, so this reads the
/// sheet again, and only when a decision needs it.
fn bold_rows(
    book: &mut Book<'_>,
    sheet: &str,
    hidden: &Hidden,
    rows: BTreeSet<u32>,
) -> Result<HashSet<u32>> {
    let mut bold: HashSet<u32> = rows.iter().copied().collect();
    let Some(&last) = rows.last() else {
        return Ok(bold);
    };
    let mut cells = book.worksheet_cells_reader(sheet).map_err(invalid)?;
    let heavy: Vec<_> = cells
        .styles()
        .iter()
        .map(|style| style.font.as_ref().is_some_and(|font| font.is_bold()))
        .collect();
    while let Some((cell, style)) = cells.next_cell_with_style_id().map_err(invalid)? {
        doctwill_core::cancel::check()?;
        let (r, c) = cell.get_position();
        if r > last {
            break;
        }
        if !blank(cell.get_value())
            && !heavy.get(style).is_some_and(|&heavy| heavy)
            && !hidden.contains(r, c)
        {
            bold.remove(&r);
        }
    }
    Ok(bold)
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
            Some(f) => Style::new(&f.format_code, f.format_id),
            None => Style::General,
        })
        .collect()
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

pub fn xlsx(
    out: &mut Builder,
    bytes: &bytes::Bytes,
    index: WorksheetIndex,
    session: &mut Session,
) -> Result<()> {
    let fields = out.doc.metadata.fields.clone();
    let warnings = out.doc.warnings.len();
    let reason = match index.sheets.values().any(|sheet| sheet.odd) {
        true => None,
        false => match read(out, bytes, index, session) {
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
        (Ok(None), None) => return read(out, bytes, index, session),
        (Err(error), None) => return Err(error),
    };
    session.video = Default::default();
    let doc = &mut out.doc;
    doc.metadata.fields = fields;
    doc.warnings.truncate(warnings);
    (doc.content, doc.blocks) = Default::default();
    (doc.tables, doc.images) = Default::default();
    if session.book.is_some() {
        session.book = Some(crate::workbook::Book::new(out.limits.max_output_bytes));
    }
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
    read(out, &copy.into(), index, session)
}

fn read(
    out: &mut Builder,
    bytes: &bytes::Bytes,
    index: WorksheetIndex,
    session: &mut Session,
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
    let (mut book, missing) = open(index.repaired.as_deref().unwrap_or(bytes), &mut filtered)?;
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
    let mut names: Vec<_> = book
        .sheets_metadata()
        .iter()
        .filter(|s| s.visible == SheetVisible::Visible && s.typ == SheetType::WorkSheet)
        .filter(|s| !index.damaged.contains(&s.name))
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
    }
    let mut worksheet_merges = serde_json::Map::new();
    // The places that tables may still cover when they take in empty columns and rows.
    let mut remaining = out.limits.max_cells;
    let mut spare = out.limits.max_cells / 8;
    let mut merged = Merged::new(&out.limits);
    let mut lost = Lost::default();
    let mut row_links = Vec::new();
    let mut total = 0usize;
    let mut formulas = Vec::new();
    let mut listed = true;
    let mut missing = Vec::new();
    let mut uncached = crate::uncached::Uncached::new(&out.limits);
    let budget = out.limits.max_archive_bytes as u64;
    let mut charts = super::charts::Sheets::open(bytes, opts.date_system, &visibility, budget)?;
    // The passages of a workbook hold its notes. Its text counts those of the cells that show.
    let mut notes = None;
    let mut noted = 0;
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
        let mut bands = Bands::default();
        // Cells without a stored result, each with its formula.
        let mut open = HashMap::new();
        let mut empty_text = HashSet::new();
        // The formulas of this sheet, and its cells without a stored result.
        let (mut told, mut lacking) = (Vec::new(), Vec::new());
        // The first row with a formula that the list has no room for.
        let mut untold = None;
        let mut cells = book.worksheet_cells_reader(name).map_err(invalid)?;
        let mut last = None;
        let mut inputs = super::spreadsheet_links::RowInputs::default();
        let mut shared = Shared::default();
        let before = total;
        let mut gauge = Gauge::cells(&out.limits, total);
        let mut end = None;
        while let Some(cell) = cells.next_cell_with_formula_metadata().map_err(invalid)? {
            doctwill_core::cancel::check()?;
            let (r, c) = cell.pos;
            if c >= bands::MAX_COLUMNS || r >= bands::MAX_ROWS {
                return Err(invalid("cell outside spreadsheet bounds"));
            }
            let empty = matches!(cell.value, DataRef::Empty);
            let formula = shared.expression(cell.pos, cell.formula);
            let shows = !blank(&cell.value) || empty && formula.is_some();
            if hidden.contains(r, c) {
                if !shows {
                    continue;
                }
                if hidden.row(r) {
                    bands.hidden_row(r);
                } else {
                    bands.hidden_column(r, c);
                }
                continue;
            }
            if endless(&cell.value) {
                return Err(invalid("a cell holds a number that is none"));
            }
            if let Some(f) = formula.as_ref() {
                if !shows {
                    empty_text.insert((r, c));
                }
                if let Some(book) = &mut session.book {
                    book.formula(r, c, f, hidden.arrays.get(&(r, c)).copied());
                }
                if empty {
                    open.insert((r, c), uncached.beside(f));
                    if missing.len() + lacking.len() < 1000 {
                        lacking.push((r, c));
                    }
                }
                if session.options.include_formulas && !session.unlisted {
                    if formulas.len() + told.len() < out.limits.max_blocks {
                        let cached = (!empty).then(|| Data::from(cell.value.clone()).to_string());
                        let formula = format!("={}", f.trim_start_matches('='));
                        told.push(((r, c), json!({"sheet": name, "cell": address(r, c), "formula": formula, "cached": cached})));
                    } else {
                        untold.get_or_insert(r);
                    }
                }
            } else if empty {
                continue;
            }
            if last.is_some_and(|pos| pos >= (r, c)) {
                return Err(invalid("duplicate or disordered worksheet cells"));
            }
            last = Some((r, c));
            if !shows {
                continue;
            }
            let band = bands.cell(r, c, value(&cell.value));
            inputs.observe(&mut band.links, r, c, &cell.value, formula.as_deref());
            total += 1;
            end = gauge.end(total, r, &behind);
            if end.is_some() {
                break;
            }
        }
        drop(cells);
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
        let (spans, unread) = merges(&mut book, name, hidden)?;
        if unread > 0 {
            out.warn(match unread {
                1 => format!("Ignored a merged area of sheet {name} whose place cannot be read."),
                n => {
                    format!("Ignored {n} merged areas of sheet {name} whose places cannot be read.")
                }
            });
        }
        let spans = bands::apart(out, name, spans);
        let (rows, columns) = bands.concealed();
        crate::visibility::left_out(out, "rows", rows);
        crate::visibility::left_out(out, "columns", columns);
        let mut bands = bands.finish();
        if let Some(end) = end {
            bands::cut(&mut bands, end.row);
        }
        let bands = bands::merge(bands, spans.clone(), hidden, &mut merged)?;
        let bold = bold_rows(&mut book, name, hidden, bands::undecided(&bands))?;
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
        let mut found = Found {
            name,
            hidden,
            open,
            empty_text,
            spans,
            bands,
        };
        let begin = out.place();
        let mut tries = 0;
        let (unseen, held) = loop {
            if let Some(end) = end {
                found.cut(end.row);
            }
            // Passages are no blocks.
            if session.book.is_none() {
                end = found.fit(out, &behind).or(end);
            }
            let written = found.write(out, session, &mut book, &opts, &behind)?;
            let over = match written {
                Ok(written) => break written,
                Err(over) => over,
            };
            // The rows above this one leave room for what follows. Should they not, nothing is told.
            tries += 1;
            let row = if tries < 4 { over.row } else { 0 };
            end = Some(End { row, ..over });
            out.back(begin);
            if let Some(book) = &mut session.book {
                book.again();
            }
        };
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
    if session.media() {
        // Pictures add to the cells and must not cost them.
        match zip::ZipArchive::new(Cursor::new(bytes)) {
            Ok(mut package) => {
                super::sheet_media::extract(out, session, &mut package, &names, &visibility)?
            }
            Err(error) => {
                session.incomplete = true;
                out.warn(format!("Workbook pictures skipped: {error}"));
            }
        }
    }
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
    if !worksheet_merges.is_empty() {
        out.field("worksheet_merges", Value::Object(worksheet_merges));
    }
    out.field("sheet_names", [names, chartsheets].concat());
    out.field("total_cells", total);
    if let Some(book) = &mut session.book {
        book.close(visibility, opts.date_system == DateSystem::Date1904);
    }
    Ok(())
}

/// What the first reading of a sheet tells the second one, which writes its tables.
struct Found<'a> {
    name: &'a str,
    hidden: &'a Hidden,
    /// Cells without a stored result, each with its formula.
    open: HashMap<(u32, u32), String>,
    /// Cells whose formula returns an empty text.
    empty_text: HashSet<(u32, u32)>,
    spans: Vec<Dimensions>,
    bands: Vec<Band>,
}

impl Found<'_> {
    /// Forgets the rows from this one on.
    fn cut(&mut self, end: u32) {
        self.open.retain(|(row, _), _| *row < end);
        self.empty_text.retain(|(row, _)| *row < end);
        bands::cut(&mut self.bands, end);
    }

    /// Leaves as many rows as there is room for blocks. Returns the end of the sheet if that is
    /// not all of them.
    fn fit(&mut self, out: &Builder, behind: &dyn Fn() -> usize) -> Option<End> {
        let mut end: Option<End> = None;
        // Without a cell that is gone, two tables can stand where one was, and need more blocks.
        for _ in 0..16 {
            let Some(next) = bands::blocks(&self.bands, out, behind) else {
                return end;
            };
            self.cut(next.row);
            end = Some(next);
        }
        self.cut(0);
        end.map(|end| End { row: 0, ..end })
    }

    /// Writes the tables. Returns what they keep to themselves and how many cells they hold or,
    /// where a limit is reached, the row that the sheet has to end with. What is written is of no
    /// use then.
    fn write(
        &self,
        out: &mut Builder,
        session: &mut Session,
        book: &mut Book<'_>,
        opts: &FormatOptions,
        behind: &dyn Fn() -> usize,
    ) -> Result<std::result::Result<(Unseen, usize), End>> {
        let (name, hidden) = (self.name, self.hidden);
        let mut cells = book.worksheet_cells_reader(name).map_err(invalid)?;
        if let Some(book) = &mut session.book {
            book.looks(cells.styles());
        }
        let styles = styles(cells.styles());
        let mut unseen = Unseen::new(self.spans.clone(), secret(hidden, cells.styles()));
        let mut next = cells.next_cell_with_style_id().map_err(invalid)?;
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
                while let Some((cell, style)) = &next {
                    let (i, c) = cell.get_position();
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
                            match &mut session.book {
                                Some(book) => {
                                    let used = book.used().saturating_add(text.len());
                                    if let Some(end) = gauge.end(used, r, behind) {
                                        return Ok(Err(end));
                                    }
                                    match unseen.words.get(&(r, c)) {
                                        Some(words) => {
                                            let words = DataRef::SharedString(words);
                                            book.cell((r, c), &words, *style, &text);
                                        }
                                        None => {
                                            book.cell((r, c), cell.get_value(), *style, &text);
                                        }
                                    }
                                }
                                None => {
                                    let Some(rest) = room.checked_sub(text.len()) else {
                                        return Ok(Err(gauge.full(r)));
                                    };
                                    room = rest;
                                    let look = styles.get(*style);
                                    let stored = value.filter(|_| out.include_table_cells);
                                    let stored = stored.and_then(|value| {
                                        display::stored(value, look, opts, &text)
                                    });
                                    values.push((c, text, stored));
                                }
                            }
                        }
                    }
                    next = cells.next_cell_with_style_id().map_err(invalid)?;
                }
                if let Some(writer) = &mut writer {
                    match writer.row(out, &mut values) {
                        Err(Error::Limit("max_output_bytes", _)) => return Ok(Err(gauge.full(r))),
                        done => done?,
                    }
                    let used = out.doc.content.len().saturating_add(writer.beside());
                    if let Some(end) = gauge.end(used, r, behind) {
                        return Ok(Err(end));
                    }
                }
            }
            if let Some(writer) = writer {
                match writer.finish(out, &mut names) {
                    Err(Error::Limit("max_output_bytes", _)) => {
                        let last = band.rows.last().copied().unwrap_or_default();
                        return Ok(Err(gauge.full(last)));
                    }
                    done => done?,
                }
            }
        }
        // There need not be any visible band after a formula returning "".
        while empty > 0 {
            let Some((cell, style)) = next else { break };
            let position = cell.get_position();
            if self.empty_text.contains(&position) {
                empty -= 1;
                unseen.protect(position, style);
                unseen.below(position);
            }
            next = cells.next_cell_with_style_id().map_err(invalid)?;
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
