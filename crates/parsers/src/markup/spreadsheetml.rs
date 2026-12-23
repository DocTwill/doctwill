//! Excel 2003 XML SpreadsheetML (`urn:schemas-microsoft-com:office:spreadsheet`).
//!
//! Many ERP and reporting systems export workbooks in Excel 2003 XML (often with a `.xls`
//! extension). Reading them as structured worksheets keeps cell values, number formats,
//! dates, merged areas and sheet boundaries while leaving out style definitions and hidden
//! sheets, rows, columns, values and notes.
use crate::{
    bands::MAX_COLUMNS,
    display::{self, Style},
    office::sheet_title,
    visibility::left_out,
};
use calamine::DataRef;
use doctwill_core::{Builder, Error, Merge, Result, Source, scripts::Script};
use doctwill_renderers::Grid;
use ooxml_numfmt::{DateSystem, FormatOptions};
use roxmltree::Node;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) const NAMESPACE: &str = "urn:schemas-microsoft-com:office:spreadsheet";

type Element<'a> = Node<'a, 'a>;

fn local<'a>(node: Element<'a>) -> &'a str {
    node.tag_name().name()
}

fn attr<'a>(node: Element<'a>, key: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == key)
        .map(|a| a.value())
}

fn flagged(value: Option<&str>) -> bool {
    matches!(value.map(str::trim), Some("1" | "true" | "TRUE"))
}

fn parse_pos(value: Option<&str>) -> Option<usize> {
    value?.trim().parse::<usize>().ok().filter(|&n| n > 0)
}

fn parse_span(value: Option<&str>) -> usize {
    value
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(0)
        .min(MAX_COLUMNS as usize)
}

/// Map Excel 2003 SpreadsheetML named number formats to standard OOXML format codes.
pub(super) fn named_format(code: &str) -> &str {
    match code.trim() {
        "General" | "General Number" => "",
        "Fixed" => "0.00",
        "Standard" => "#,##0.00",
        "Percent" => "0.00%",
        "Scientific" => "0.00E+00",
        "Currency" => "$#,##0.00",
        "Euro Currency" => "€#,##0.00",
        "Short Date" | "Medium Date" | "Long Date" => "yyyy-mm-dd",
        "Short Time" => "hh:mm",
        "Medium Time" | "Long Time" => "hh:mm:ss",
        "General Date" => "yyyy-mm-dd hh:mm",
        "Yes/No" => "[=0]\"No\";[=1]\"Yes\";\"Yes\"",
        "True/False" => "[=0]\"False\";[=1]\"True\";\"True\"",
        "On/Off" => "[=0]\"Off\";[=1]\"On\";\"On\"",
        other => other,
    }
}

fn collect_styles<'a>(root: Element<'a>) -> HashMap<&'a str, Style> {
    let mut raw: HashMap<&'a str, (Option<&'a str>, Option<&'a str>)> = HashMap::new();
    for group in root.children().filter(|n| local(*n) == "Styles") {
        for style in group.children().filter(|n| local(*n) == "Style") {
            let Some(id) = attr(style, "ID") else {
                continue;
            };
            let parent = attr(style, "Parent");
            let format = style
                .children()
                .find(|n| local(*n) == "NumberFormat")
                .and_then(|n| attr(n, "Format"));
            raw.insert(id, (parent, format));
        }
    }
    let mut resolved = HashMap::with_capacity(raw.len());
    for &id in raw.keys() {
        let mut cur = Some(id);
        let mut fmt = None;
        for _ in 0..16 {
            let Some(name) = cur else {
                break;
            };
            let Some(&(parent, own)) = raw.get(name) else {
                break;
            };
            if own.is_some() {
                fmt = own;
                break;
            }
            cur = parent;
        }
        if let Some(code) = fmt {
            resolved.insert(id, Style::new(named_format(code), None));
        }
    }
    resolved
}

fn date_system(root: Element<'_>) -> DateSystem {
    for book in root.children().filter(|n| local(*n) == "ExcelWorkbook") {
        if book.children().any(|n| local(n) == "Date1904") {
            return DateSystem::Date1904;
        }
    }
    DateSystem::Date1900
}

fn collect_properties(out: &mut Builder, root: Element<'_>) {
    for props in root
        .children()
        .filter(|n| local(*n) == "DocumentProperties")
    {
        for child in props.children().filter(|n| n.is_element()) {
            let key = match local(child) {
                "Title" => "title",
                "Author" => "author",
                "Subject" => "subject",
                _ => continue,
            };
            if let Some(text) = child.text().map(str::trim).filter(|t| !t.is_empty()) {
                out.field(key, text);
            }
        }
    }
}

/// Whether an element with this name raises or lowers its text.
pub(super) fn script(name: &str) -> Option<Script> {
    match name {
        "Sup" => Some(Script::Raised),
        "Sub" => Some(Script::Lowered),
        _ => None,
    }
}

/// The text of a cell or a note, with marks around what stands higher or lower than the rest.
fn data_text(node: Element<'_>) -> String {
    let mut out = String::new();
    for desc in node.descendants() {
        if desc.is_text()
            && let Some(t) = desc.text()
        {
            let mut around = desc.ancestors().take_while(|parent| *parent != node);
            let script = around.find_map(|parent| script(local(parent)));
            match script.filter(|_| !t.trim().is_empty()) {
                Some(script) => out.push_str(&script.mark(t)),
                None => out.push_str(t),
            }
        }
    }
    out
}

fn is_hidden_sheet(sheet: Element<'_>) -> bool {
    sheet
        .children()
        .filter(|n| local(*n) == "WorksheetOptions")
        .flat_map(|opts| opts.children())
        .filter(|n| local(*n) == "Visible")
        .filter_map(|n| n.text())
        .any(|v| matches!(v.trim(), "SheetHidden" | "SheetVeryHidden"))
}

struct CellItem {
    col: usize,
    text: String,
    merge_down: usize,
    merge_across: usize,
}

#[derive(Default)]
struct Counts {
    sheets: usize,
    rows: usize,
    columns: usize,
    cells: usize,
    notes: usize,
}

pub(super) fn parse(out: &mut Builder, root: Element<'_>) -> Result<()> {
    collect_properties(out, root);
    let styles = collect_styles(root);
    let options = FormatOptions {
        date_system: date_system(root),
        ..Default::default()
    };
    let mut counts = Counts::default();
    let mut sheet_names: Vec<String> = Vec::new();
    let mut remaining = out.limits.max_cells;

    for (idx, sheet) in root
        .children()
        .filter(|n| local(*n) == "Worksheet")
        .enumerate()
    {
        if is_hidden_sheet(sheet) {
            counts.sheets += 1;
            continue;
        }
        let name = attr(sheet, "Name")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Sheet {}", idx + 1));
        sheet_names.push(name.clone());
        sheet_title(out, &name, false)?;

        let Some(table) = sheet.children().find(|n| local(*n) == "Table") else {
            continue;
        };
        read_table(
            out,
            &name,
            table,
            &styles,
            &options,
            &mut counts,
            &mut remaining,
        )?;
    }

    if !sheet_names.is_empty() {
        out.field("sheet_names", sheet_names);
    }
    left_out(out, "sheets", counts.sheets);
    left_out(out, "rows", counts.rows);
    left_out(out, "columns", counts.columns);
    left_out(out, "cells", counts.cells);
    left_out(out, "notes", counts.notes);
    Ok(())
}

fn read_table(
    out: &mut Builder,
    sheet: &str,
    table: Element<'_>,
    styles: &HashMap<&str, Style>,
    options: &FormatOptions,
    counts: &mut Counts,
    remaining: &mut usize,
) -> Result<()> {
    let max_cols = MAX_COLUMNS as usize;
    let mut hidden_cols: HashSet<usize> = HashSet::new();
    let mut col_styles: HashMap<usize, &str> = HashMap::new();
    let mut col_cursor = 1usize;
    let mut named = 0usize;
    for col in table.children().filter(|n| local(*n) == "Column") {
        if let Some(index) = parse_pos(attr(col, "Index")) {
            col_cursor = index;
        }
        let span = parse_span(attr(col, "Span"));
        let hidden = flagged(attr(col, "Hidden"));
        let style_id = attr(col, "StyleID");
        let end = col_cursor.saturating_add(span).min(max_cols);
        if hidden || style_id.is_some() {
            // Columns follow each other. To name all of them again and again only takes time.
            named += (end + 1).saturating_sub(col_cursor);
            if named > 64 * max_cols {
                return Err(Error::Limit("max_columns", max_cols));
            }
            for c in col_cursor..=end {
                if hidden {
                    hidden_cols.insert(c);
                }
                if let Some(id) = style_id {
                    col_styles.insert(c, id);
                }
            }
        }
        col_cursor = end.saturating_add(1);
    }

    let mut valued_hidden_cols: HashSet<usize> = HashSet::new();
    let mut visible_rows: BTreeMap<usize, Vec<CellItem>> = BTreeMap::new();
    let mut row_cursor = 1usize;
    let mut total_rows = 0usize;

    for row in table.children().filter(|n| local(*n) == "Row") {
        total_rows += 1;
        if total_rows > out.limits.max_blocks.saturating_mul(16).max(65_536) {
            return Err(Error::Limit("max_cells", out.limits.max_cells));
        }
        if let Some(index) = parse_pos(attr(row, "Index")) {
            row_cursor = index;
        }
        let row_hidden = flagged(attr(row, "Hidden"));
        let row_style = attr(row, "StyleID");
        let mut cell_cursor = 1usize;
        let mut row_cells: Vec<CellItem> = Vec::new();
        let mut hidden_row_valued = false;

        for cell in row.children().filter(|n| local(*n) == "Cell") {
            if let Some(index) = parse_pos(attr(cell, "Index")) {
                cell_cursor = index;
            }
            let merge_across = parse_span(attr(cell, "MergeAcross"));
            let merge_down = parse_span(attr(cell, "MergeDown"));
            let col = cell_cursor;
            cell_cursor = col.saturating_add(merge_across).saturating_add(1);
            if col > max_cols {
                continue;
            }
            if let Some(comment) = cell.children().find(|n| local(*n) == "Comment")
                && !data_text(comment).trim().is_empty()
            {
                counts.notes += 1;
            }
            let Some(data) = cell.children().find(|n| local(*n) == "Data") else {
                continue;
            };
            let raw = data_text(data);
            let kind = attr(data, "Type").unwrap_or("String");
            let value = match kind {
                "Number" => match raw.trim().parse::<f64>() {
                    Ok(n) if n.is_finite() => DataRef::Float(n),
                    _ => DataRef::String(raw),
                },
                "Boolean" => DataRef::Bool(matches!(raw.trim(), "1" | "true" | "TRUE")),
                "DateTime" => DataRef::DateTimeIso(raw.trim().to_owned()),
                _ => DataRef::String(raw),
            };
            let style = attr(cell, "StyleID")
                .or(row_style)
                .or_else(|| col_styles.get(&col).copied())
                .or(Some("Default"))
                .and_then(|id| styles.get(id));
            if display::masks(&value, style) {
                if !row_hidden && !hidden_cols.contains(&col) {
                    counts.cells += 1;
                }
                continue;
            }
            let shown = display::text(&value, style, options);
            let trimmed = shown.trim();
            if trimmed.is_empty() {
                continue;
            }
            if row_hidden {
                if !hidden_cols.contains(&col) {
                    hidden_row_valued = true;
                }
                continue;
            }
            if hidden_cols.contains(&col) {
                valued_hidden_cols.insert(col);
                continue;
            }
            row_cells.push(CellItem {
                col,
                text: trimmed.to_owned(),
                merge_down,
                merge_across,
            });
        }

        if row_hidden {
            if hidden_row_valued {
                counts.rows += 1;
            }
        } else if !row_cells.is_empty() {
            visible_rows
                .entry(row_cursor)
                .or_default()
                .extend(row_cells);
        }
        let span = parse_span(attr(row, "Span"));
        row_cursor = row_cursor.saturating_add(span).saturating_add(1);
    }

    counts.columns += valued_hidden_cols.len();
    if visible_rows.is_empty() {
        return Ok(());
    }

    // Group visible rows into contiguous non-empty table bands.
    let mut bands: Vec<Vec<(usize, Vec<CellItem>)>> = Vec::new();
    let mut current: Vec<(usize, Vec<CellItem>)> = Vec::new();
    let mut reach_row = 0usize;
    for (r, cells) in visible_rows {
        if !current.is_empty() && r > reach_row.saturating_add(1) {
            bands.push(std::mem::take(&mut current));
            reach_row = 0;
        }
        let max_down = cells.iter().map(|c| c.merge_down).max().unwrap_or(0);
        reach_row = reach_row.max(r.saturating_add(max_down));
        current.push((r, cells));
    }
    if !current.is_empty() {
        bands.push(current);
    }

    for band in bands {
        emit_band(out, sheet, band, &hidden_cols, remaining)?;
    }
    Ok(())
}

fn emit_band(
    out: &mut Builder,
    sheet: &str,
    band: Vec<(usize, Vec<CellItem>)>,
    hidden_cols: &HashSet<usize>,
    remaining: &mut usize,
) -> Result<()> {
    let min_col = band
        .iter()
        .flat_map(|(_, cells)| cells.iter().map(|c| c.col))
        .min()
        .unwrap_or(1);
    let max_col = band
        .iter()
        .flat_map(|(_, cells)| {
            cells.iter().map(|c| {
                c.col
                    .saturating_add(c.merge_across)
                    .min(MAX_COLUMNS as usize)
            })
        })
        .max()
        .unwrap_or(min_col);
    let cols: Vec<usize> = (min_col..=max_col)
        .filter(|c| !hidden_cols.contains(c))
        .collect();
    if cols.is_empty() {
        return Ok(());
    }
    let width = cols.len();
    let height = band.len();
    let area = height
        .checked_mul(width)
        .ok_or(Error::Limit("max_cells", out.limits.max_cells))?;
    *remaining = remaining
        .checked_sub(area)
        .ok_or(Error::Limit("max_cells", out.limits.max_cells))?;

    let col_map: HashMap<usize, usize> = cols.iter().enumerate().map(|(i, &c)| (c, i)).collect();
    let row_index: HashMap<usize, usize> =
        band.iter().enumerate().map(|(i, (r, _))| (*r, i)).collect();

    let mut occupied = vec![vec![false; width]; height];
    let mut grid_rows: Vec<Vec<String>> = vec![vec![String::new(); width]; height];
    let mut merges: Vec<Merge> = Vec::new();

    for (ri, (orig_r, cells)) in band.iter().enumerate() {
        for cell in cells {
            let Some(&ci) = col_map.get(&cell.col) else {
                continue;
            };
            if occupied[ri][ci] {
                continue;
            }
            // Count how many visible columns this cell's horizontal span covers.
            let mut colspan = 1usize;
            for offset in 1..=cell.merge_across {
                let target_col = cell.col.saturating_add(offset);
                if let Some(&next_ci) = col_map.get(&target_col) {
                    if next_ci == ci + colspan && !occupied[ri][next_ci] {
                        colspan += 1;
                    } else {
                        break;
                    }
                }
            }
            // Count how many visible rows in this band the vertical span covers.
            let mut rowspan = 1usize;
            for offset in 1..=cell.merge_down {
                let target_r = orig_r.saturating_add(offset);
                if let Some(&next_ri) = row_index.get(&target_r) {
                    if next_ri == ri + rowspan && (ci..ci + colspan).all(|c| !occupied[next_ri][c])
                    {
                        rowspan += 1;
                    } else {
                        break;
                    }
                }
            }
            for row_occ in &mut occupied[ri..ri + rowspan] {
                for slot in &mut row_occ[ci..ci + colspan] {
                    *slot = true;
                }
            }
            grid_rows[ri][ci].clone_from(&cell.text);
            if rowspan > 1 || colspan > 1 {
                merges.push(Merge {
                    row: ri + 1,
                    column: ci + 1,
                    rowspan,
                    colspan,
                });
            }
        }
    }

    let first_row = band[0].0;
    let source = Source::Sheet {
        sheet: sheet.to_owned(),
        row: Some(first_row),
    };
    let mut grid = Grid::new(out, source, height, width, merges, None)?;
    for (ri, (orig_r, _)) in band.iter().enumerate() {
        grid.row(
            out,
            &grid_rows[ri],
            Source::Sheet {
                sheet: sheet.to_owned(),
                row: Some(*orig_r),
            },
        )?;
    }
    grid.finish(out)?;
    doctwill_renderers::part_titles(out);
    Ok(())
}
