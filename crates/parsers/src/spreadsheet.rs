//! Two sequential reads of actual cells. Never allocate the advertised worksheet rectangle.
use super::{office::sheet_title, services::Session};
use calamine::{Data, DataRef, Dimensions, Reader, SheetType, SheetVisible, Xlsx};
use doctwill_core::{Builder, Error, Merge, Result, Source, invalid};
use doctwill_renderers::Grid;
use ooxml_numfmt::{DateSystem, FormatOptions, NumberFormat};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashSet},
    io::Cursor,
};

pub(super) fn address(row: u32, mut col: u32) -> String {
    let mut label = String::new();
    loop {
        label.insert(0, (b'A' + (col % 26) as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    format!("{label}{}", row + 1)
}

#[derive(Default)]
struct Band {
    rows: Vec<u32>,
    columns: BTreeSet<u32>,
    spans: Vec<Dimensions>,
    links: super::spreadsheet_links::Links,
}

// A trailing column or an entire row may consist of covered cells only.
// Start from occupied bands and grow through explicit merges. Uncovered
// blank rows still separate tables. Never expand the sheet dimension hint.
fn include_merges(
    mut bands: Vec<Band>,
    spans: Vec<Dimensions>,
    hidden: &super::visibility::Hidden,
    out: &Builder,
) -> Result<Vec<Band>> {
    if spans.is_empty() {
        return Ok(bands);
    }
    let mut budget = out.limits.max_cells;
    for span in spans {
        let ((r, c), (last, right)) = (span.start, span.end);
        if r > last || c > right || right >= 16384 || last >= 1_048_576 {
            return Err(invalid("invalid worksheet merge"));
        }
        if hidden.contains(r, c) {
            continue;
        }
        let i = bands.partition_point(|b| *b.rows.last().unwrap() < r);
        let Some(band) = bands.get_mut(i).filter(|b| b.rows[0] <= r) else {
            continue;
        };
        // Whole-axis formatting is common on templates. Preserve the
        // occupied part without materializing a million-row decoration.
        let mut span = span;
        if right == 16383 {
            span.end.1 = (*band.columns.last().unwrap()).max(c);
        }
        if last == 1_048_575 {
            span.end.0 = *band.rows.last().unwrap();
        }
        let area = ((span.end.0 - r + 1) as usize).saturating_mul((span.end.1 - c + 1) as usize);
        budget = budget
            .checked_sub(area)
            .ok_or(Error::Limit("max_cells", out.limits.max_cells))?;
        band.columns
            .extend((c..=span.end.1).filter(|&col| !hidden.contains(r, col)));
        band.spans.push(span);
    }
    let mut grouped: Vec<Band> = Vec::new();
    for mut band in bands {
        let end = band
            .spans
            .iter()
            .map(|s| s.end.0)
            .max()
            .unwrap_or(0)
            .max(*band.rows.last().unwrap());
        if let Some(left) = grouped.last_mut()
            && *left.rows.last().unwrap() + 1 >= band.rows[0]
        {
            left.columns.extend(band.columns);
            left.spans.append(&mut band.spans);
            left.links.append(band.links);
        } else {
            grouped.push(band);
        }
        let rows = &mut grouped.last_mut().unwrap().rows;
        let begin = *rows.last().unwrap() + 1;
        if begin <= end {
            if rows.len() + (end - begin + 1) as usize > out.limits.max_blocks {
                return Err(Error::Limit("max_blocks", out.limits.max_blocks));
            }
            rows.extend((begin..=end).filter(|&row| !hidden.row_hidden(row)));
        }
    }
    Ok(grouped)
}

impl Band {
    fn regions(&self) -> Vec<(u32, u32)> {
        let mut regions: Vec<(u32, u32)> = Vec::new();
        for &column in &self.columns {
            match regions.last_mut() {
                Some((_, last)) if column == *last + 1 => *last = column,
                _ => regions.push((column, column)),
            }
        }
        regions
    }
    fn grid(&self, out: &Builder, sheet: &str, left: u32, right: u32) -> Result<Grid> {
        let mut merges = Vec::new();
        for span in &self.spans {
            let ((r, c), (end, last)) = (span.start, span.end);
            if c < left || c > right {
                continue;
            }
            let Ok(start) = self.rows.binary_search(&r) else {
                continue;
            };
            let height = self.rows.partition_point(|n| *n <= end) - start;
            let width = (last.min(right) - c + 1) as usize;
            if height > 1 || width > 1 {
                merges.push(Merge {
                    row: start + 1,
                    column: (c - left + 1) as usize,
                    rowspan: height,
                    colspan: width,
                });
            }
        }
        let range = format!(
            "{}:{}",
            address(self.rows[0], left),
            address(*self.rows.last().unwrap(), right)
        );
        Grid::new(
            out,
            Source::Sheet {
                sheet: sheet.into(),
                row: None,
            },
            self.rows.len(),
            (right - left + 1) as usize,
            merges,
            Some(range),
        )
    }
}

fn value(cell: &DataRef<'_>, fmt: Option<&NumberFormat>, opts: &FormatOptions) -> String {
    let number = match cell {
        DataRef::DateTime(t) => Some(t.as_f64()),
        DataRef::Float(n) => Some(*n),
        DataRef::Int(n) => Some(*n as f64),
        _ => None,
    };
    if let (Some(n), Some(style)) = (number, fmt) {
        let rendered = style.format(n, opts);
        if !rendered.is_empty() {
            return rendered;
        }
    }
    if let DataRef::DateTime(t) = cell {
        let (y, m, d, h, min, sec, _) = t.to_ymd_hms_milli();
        return if h == 0 && min == 0 && sec == 0 {
            format!("{y:04}-{m:02}-{d:02}")
        } else {
            format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{sec:02}")
        };
    }
    Data::from(cell.clone()).to_string()
}

// Columns of the first region stream immediately. Other regions in the same
// row band are emitted after it, so siblings never interleave in Markdown.
fn row(
    out: &mut Builder,
    sheet: &str,
    n: u32,
    values: &[(u32, String)],
    regions: &[(u32, u32)],
    grid: &mut Grid,
    side: &mut [Vec<Vec<String>>],
) -> Result<()> {
    for (i, &(left, right)) in regions.iter().enumerate() {
        let lo = values.partition_point(|(c, _)| *c < left);
        let hi = values.partition_point(|(c, _)| *c <= right);
        let mut fields = Vec::new();
        for (c, v) in &values[lo..hi] {
            fields.resize_with((*c - left) as usize, String::new);
            fields.push(v.clone());
        }
        if i == 0 {
            grid.row(
                out,
                &fields,
                Source::Sheet {
                    sheet: sheet.into(),
                    row: Some(n as usize + 1),
                },
            )?;
        } else {
            side[i - 1].push(fields);
        }
    }
    Ok(())
}

pub fn xlsx(out: &mut Builder, bytes: Vec<u8>, session: &mut Session) -> Result<()> {
    let index = crate::visibility::worksheets(&bytes)?;
    let visibility = index.sheets;
    if index.repaired.is_some() {
        out.warn("Normalized a nonstandard worksheet visibility flag or incomplete dimension hint. Cell addresses are unchanged.".into());
        out.field("worksheet_metadata_repaired", true);
    }
    let value_bytes = index.repaired.as_ref().unwrap_or(&bytes);
    let filtered;
    let mut book = match Xlsx::new(Cursor::new(value_bytes)) {
        Ok(book) => book,
        Err(calamine::XlsxError::RelationshipNotFound) => {
            filtered = crate::visibility::without_unlinked_hidden(value_bytes)?
                .ok_or_else(|| invalid("unresolved worksheet relationship"))?;
            out.warn("Excluded hidden sheet declarations with no package relationship.".into());
            out.field("incomplete", true);
            Xlsx::new(Cursor::new(&filtered)).map_err(invalid)?
        }
        Err(err) => return Err(invalid(err)),
    };
    let opts = FormatOptions {
        date_system: if book.has_1904_epoch() {
            DateSystem::Date1904
        } else {
            DateSystem::Date1900
        },
        ..Default::default()
    };
    let names: Vec<_> = book
        .sheets_metadata()
        .iter()
        .filter(|s| s.visible == SheetVisible::Visible && s.typ == SheetType::WorkSheet)
        .map(|s| s.name.clone())
        .collect();
    if session.options.include_workflows {
        super::workflows::inspect(out, &bytes, &visibility, &names);
    }
    let mut worksheet_merges = serde_json::Map::new();
    let mut remaining = out.limits.max_cells;
    let mut row_links = Vec::new();
    let mut total = 0usize;
    let mut formulas = Vec::new();
    let mut missing = Vec::new();
    for (index, name) in names.iter().enumerate() {
        if session.options.location_markers {
            out.mark("sheet", index + 1);
        }
        sheet_title(out, name, session.options.location_markers)?;
        let hidden = visibility
            .get(name)
            .ok_or_else(|| invalid("missing worksheet relationship"))?;
        let mut bands: Vec<Band> = Vec::new();
        let mut uncached = HashSet::new();
        let mut cells = book.worksheet_cells_reader(name).map_err(invalid)?;
        let mut last = None;
        let mut inputs = super::spreadsheet_links::RowInputs::default();
        while let Some(cell) = cells.next_cell_with_formula().map_err(invalid)? {
            let (r, c) = cell.pos;
            if c >= 16384 || r >= 1_048_576 {
                return Err(invalid("cell outside spreadsheet bounds"));
            }
            if hidden.contains(r, c) {
                continue;
            }
            let empty = matches!(cell.value, DataRef::Empty);
            if let Some(f) = cell.formula.as_ref() {
                if empty {
                    uncached.insert((r, c));
                    if missing.len() < 1000 {
                        missing.push(format!("{name}!{}", address(r, c)));
                    }
                }
                if session.options.include_formulas {
                    if formulas.len() >= out.limits.max_blocks {
                        return Err(Error::Limit("max_blocks", out.limits.max_blocks));
                    }
                    formulas.push(json!({"sheet":name,"cell":address(r,c),"formula":format!("={}",f.trim_start_matches('=')),
                        "cached":if empty{None}else{Some(Data::from(cell.value.clone()).to_string())}}));
                }
            } else if empty {
                continue;
            }
            if last.is_some_and(|pos| pos >= (r, c)) {
                return Err(invalid("duplicate or disordered worksheet cells"));
            }
            if last.is_none_or(|(previous, _)| r > previous + 1) {
                bands.push(Band::default());
            }
            let band = bands.last_mut().unwrap();
            if band.rows.last() != Some(&r) {
                band.rows.push(r);
            }
            inputs.observe(&mut band.links, r, c, &cell.value, cell.formula.as_deref());
            band.columns.insert(c);
            last = Some((r, c));
            total += 1;
            if total > out.limits.max_cells {
                return Err(Error::Limit("max_cells", out.limits.max_cells));
            }
        }
        drop(cells);
        let spans = book.merge_cells_by_sheet_name(name).map_err(invalid)?;
        if session.options.include_table_cells && !spans.is_empty() {
            // Retain even empty template ranges outside an occupied band.
            // These do not represent new text and should not be indexed.
            let ranges: Vec<_> = spans
                .iter()
                .filter(|s| !hidden.contains(s.start.0, s.start.1))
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
        let bands = include_merges(bands, spans, hidden, out)?;
        let mut cells = book.worksheet_cells_reader(name).map_err(invalid)?;
        let formats: Vec<_> = cells
            .styles()
            .iter()
            .map(|s| {
                let f = s.number_format.as_ref()?;
                let code = if f.format_code.is_empty() {
                    ooxml_numfmt::format_code_from_id(f.format_id?)?
                } else {
                    &f.format_code
                };
                if code.eq_ignore_ascii_case("general") || code == "@" {
                    return None;
                }
                NumberFormat::parse(code).ok()
            })
            .collect();
        let mut next = cells.next_cell_with_style_id().map_err(invalid)?;
        let mut required = bands
            .iter()
            .map(|b| b.columns.len().saturating_mul(b.rows.len()))
            .fold(0usize, usize::saturating_add);
        for mut band in bands {
            let before = band.regions();
            let mut spacers = Vec::new();
            let mut left = before[0].0;
            for pair in before.windows(2) {
                let last = pair[0].1;
                let (right, end) = pair[1];
                if right == last + 2
                    && end - left < 256
                    && !hidden.contains(band.rows[0], last + 1)
                    && required.saturating_add(band.rows.len()) <= remaining
                    && let Some(rows) = band.links.rows(left, right, band.rows.len())
                {
                    required += band.rows.len();
                    spacers.push(last + 1);
                    row_links.push(
                        json!({"sheet":name,"label_column":left+1,"calculation_column":right+1,
                        "end_column":end+1,"rows":rows.iter().map(|r|r+1).collect::<Vec<_>>()}),
                    );
                } else {
                    left = right;
                }
            }
            band.columns.extend(spacers);
            required = required.saturating_sub(band.columns.len().saturating_mul(band.rows.len()));
            remaining = remaining
                .checked_sub(band.columns.len().saturating_mul(band.rows.len()))
                .ok_or(Error::Limit("max_cells", out.limits.max_cells))?;
            let regions = band.regions();
            let mut side = vec![vec![]; regions.len() - 1];
            let mut grid = band.grid(out, name, regions[0].0, regions[0].1)?;
            let mut budget = out.limits.max_output_bytes;
            for &r in &band.rows {
                let mut values = Vec::new();
                while let Some((cell, style)) = &next {
                    let (i, c) = cell.get_position();
                    if i > r {
                        break;
                    }
                    if i == r
                        && !hidden.contains(r, c)
                        && (!matches!(cell.get_value(), DataRef::Empty)
                            || uncached.contains(&(i, c)))
                    {
                        let text = if uncached.contains(&(i, c)) {
                            "[no cached result]".into()
                        } else {
                            value(
                                cell.get_value(),
                                formats.get(*style).and_then(Option::as_ref),
                                &opts,
                            )
                        };
                        budget = budget.checked_sub(text.len()).ok_or(Error::Limit(
                            "max_output_bytes",
                            out.limits.max_output_bytes,
                        ))?;
                        values.push((c, text));
                    }
                    next = cells.next_cell_with_style_id().map_err(invalid)?;
                }
                row(out, name, r, &values, &regions, &mut grid, &mut side)?;
            }
            grid.finish(out)?;
            for (region, fields) in regions[1..].iter().zip(side) {
                let mut grid = band.grid(out, name, region.0, region.1)?;
                for (&r, fields) in band.rows.iter().zip(fields) {
                    grid.row(
                        out,
                        &fields,
                        Source::Sheet {
                            sheet: name.clone(),
                            row: Some(r as usize + 1),
                        },
                    )?;
                }
                grid.finish(out)?;
            }
        }
    }
    if !row_links.is_empty() {
        out.field("linked_row_spacers", row_links);
    }
    if !missing.is_empty() {
        out.field("uncached_formulas", missing);
    }
    if session.options.include_formulas {
        out.field("formulas", Value::Array(formulas));
    }
    if session.media() {
        let mut package = zip::ZipArchive::new(Cursor::new(&bytes)).map_err(invalid)?;
        super::sheet_media::extract(out, session, &mut package, &names, &visibility)?;
    }
    if !worksheet_merges.is_empty() {
        out.field("worksheet_merges", Value::Object(worksheet_merges));
    }
    out.field("sheet_names", names);
    out.field("total_cells", total);
    Ok(())
}
