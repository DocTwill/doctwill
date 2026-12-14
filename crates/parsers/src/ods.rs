//! Preserve ODS coordinates while skipping the repeated empty runs common in Calc files.
use super::office::{emit_row, sheet_title};
use doctwill_core::{Builder, Error, Result, invalid};
use roxmltree::Node;

fn attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}
fn repeat(node: Node<'_, '_>, key: &str) -> Result<usize> {
    attr(node, key)
        .unwrap_or("1")
        .parse::<usize>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| invalid("invalid ODS repetition"))
}

fn fields(node: Node<'_, '_>, limit: usize, output: usize) -> Result<Vec<String>> {
    let mut values = Vec::new();
    let mut column = 0usize;
    let mut size = 0usize;
    for cell in node
        .children()
        .filter(|n| matches!(n.tag_name().name(), "table-cell" | "covered-table-cell"))
    {
        let count = repeat(cell, "number-columns-repeated")?;
        let end = column
            .checked_add(count)
            .ok_or_else(|| invalid("ODS column overflow"))?;
        let mut text = cell
            .children()
            .filter(|n| n.tag_name().name() == "p")
            .map(|p| {
                p.descendants()
                    .filter(|n| n.is_text())
                    .filter_map(|n| n.text())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        if text.is_empty() {
            text = [
                "value",
                "string-value",
                "date-value",
                "boolean-value",
                "time-value",
            ]
            .iter()
            .find_map(|key| attr(cell, key))
            .unwrap_or_default()
            .to_owned();
        }
        if !text.is_empty() {
            if end > limit || end > 16384 {
                return Err(Error::Limit("ODS row cells", limit.min(16384)));
            }
            size = size.saturating_add(count.saturating_mul(text.len()));
            if size > output {
                return Err(Error::Limit("max_output_bytes", output));
            }
            values.resize_with(column, String::new);
            values.resize(end, text);
        }
        column = end;
    }
    Ok(values)
}

pub fn parse(out: &mut Builder, body: Node<'_, '_>) -> Result<()> {
    let mut names = Vec::new();
    let mut remaining = out.limits.max_cells;
    for table in body
        .descendants()
        .filter(|n| n.tag_name().name() == "table")
    {
        if attr(table, "display") == Some("false") {
            continue;
        }
        let name = attr(table, "name").unwrap_or("Sheet");
        names.push(name);
        sheet_title(out, name, false)?;
        let mut number = 0usize;
        let mut width = 0;
        let mut first = true;
        // Two walks of the XML tree avoid retaining an expanded worksheet.
        let rows = || {
            table
                .descendants()
                .filter(|n| n.tag_name().name() == "table-row")
        };
        for row in rows() {
            if matches!(attr(row, "visibility"), Some("collapse" | "filter")) {
                continue;
            }
            width =
                width.max(fields(row, out.limits.max_cells, out.limits.max_output_bytes)?.len());
        }
        for row in rows() {
            let count = repeat(row, "number-rows-repeated")?;
            let start = number;
            number = number
                .checked_add(count)
                .ok_or_else(|| invalid("ODS row overflow"))?;
            if matches!(attr(row, "visibility"), Some("collapse" | "filter")) {
                continue;
            }
            let values = fields(row, out.limits.max_cells, out.limits.max_output_bytes)?;
            if values.is_empty() {
                continue;
            }
            remaining = remaining
                .checked_sub(count.saturating_mul(width))
                .ok_or(Error::Limit("max_cells", out.limits.max_cells))?;
            for r in start..number {
                emit_row(out, name, r + 1, &values, width, first)?;
                first = false;
            }
        }
    }
    out.field("sheet_names", names);
    Ok(())
}
