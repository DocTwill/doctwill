//! Passages of what is drawn on the sheets: texts, charts with their values, and text read in
//! pictures.
use super::labels::{Labels, Visibility};
use super::model::Sheet;
use super::packet::{CELL, Maker, Packet, node, range};
use super::parts::{self, Parts};
use super::rows::{clip, quote};
use crate::spreadsheet::{address, area};
use calamine::Dimensions;
use doctwill_core::{Block, Document, Kind, Source, is_amount, scripts};
use serde_json::{Value, json};
use std::collections::HashMap;

/// Markdown as the reader of a chart writes it, without its marks.
fn plain(markdown: &str) -> String {
    let mut text = String::with_capacity(markdown.len());
    let mut rest = markdown;
    while let Some(sign) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("<br>") {
            text.push(' ');
            rest = after;
            continue;
        }
        let after = &rest[sign.len_utf8()..];
        let escaped = (sign == '\\').then(|| after.chars().next()).flatten();
        let shown = escaped.filter(char::is_ascii_punctuation);
        text.push(shown.unwrap_or(sign));
        rest = shown.map_or(after, |_| &after[1..]);
    }
    text
}

fn line(row: &str) -> Option<String> {
    let row = row.trim().strip_prefix('|')?.strip_suffix('|')?;
    let rule = row.bytes().all(|b| matches!(b, b'-' | b':' | b'|' | b' '));
    (!rule).then(|| plain(row.trim()))
}

fn sheet_of(block: &Block) -> &str {
    match &block.source {
        Source::Sheet { sheet, .. } | Source::Cell { sheet, .. } => sheet,
        _ => "",
    }
}

/// The cells under a drawing, from the note that starts with its name and place.
fn place(note: &str) -> Option<&str> {
    let end = note.find(". ").unwrap_or(note.trim_end_matches('.').len());
    let (_, range) = note[..end].rsplit_once('!')?;
    let ok = range
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b':');
    (ok && !range.is_empty()).then_some(range)
}

/// The picture that a block was read from, as its position in `Document.readings`. Text that was
/// read in a picture can be a heading or a table like any other.
fn reading(block: &Block) -> Option<u64> {
    serde_json::to_value(block).ok()?.get("reading")?.as_u64()
}

fn is_read(block: &Block) -> bool {
    block.kind == Kind::Ocr || reading(block).is_some()
}

/// What text boxes, other shapes and controls say. Those of a sheet share a passage, and each is
/// cited by its own cell. An object that starts a macro has a passage with that macro, and a form
/// control linked to cells has a passage of its own, so neither is told here again.
pub(super) fn texts(maker: &mut Maker<'_>, sheet: &Sheet, id: &str) {
    let from = maker.packets.len();
    let head = clip(&sheet.name, 160);
    for shape in sheet
        .shapes
        .iter()
        .filter(|shape| shape.action.is_none() && shape.link.is_none() && shape.range.is_none())
    {
        let lines = shape.lines.iter().flat_map(|line| line.split('\n'));
        let mut lines: Vec<_> = lines
            .map(|line| scripts::tagged(line).into_owned())
            .collect();
        if lines.is_empty() {
            continue;
        }
        lines.iter().for_each(|line| maker.saw(line));
        if shape.is_picture() && !shape.sign {
            lines[0].insert_str(0, "Picture: ");
        }
        let texts = maker.pack(&head, &lines);
        for (n, (text, _)) in texts.into_iter().enumerate() {
            let mut evidence = json!({"id": maker.id(), "sheet": sheet.name});
            if let Some((row, column)) = shape.at {
                evidence["cell"] = json!(address(row, column));
            }
            if n > 0 {
                evidence["part"] = json!(n + 1);
            }
            let used = maker.count(&text) + 1;
            let proof = 2 * CELL + maker.count(&sheet.name);
            maker.packets.push(Packet {
                category: "prose",
                kind: "text",
                context: vec![sheet.name.clone()],
                units: maker.units_of(&text),
                text,
                evidence: vec![evidence],
                nodes: vec![node(
                    id,
                    "sheet",
                    &sheet.name,
                    "native",
                    json!({"sheet": sheet.name}),
                )],
                lead: head.clone(),
                cost: (used, 2 * used + proof),
                ..Default::default()
            });
        }
    }
    maker.join(from);
}

enum ControlTarget {
    Cells(usize, Dimensions),
    Hidden,
    Else,
}

fn control_target(
    labels: &Labels<'_>,
    parts: &Parts,
    index: usize,
    formula: &str,
) -> ControlTarget {
    let expr = formula.trim().trim_start_matches('=').trim();
    if expr.is_empty() {
        return ControlTarget::Else;
    }
    let check = |on: usize, dims: Dimensions| {
        if labels.visibility(on, dims) == Visibility::Hidden {
            ControlTarget::Hidden
        } else {
            ControlTarget::Cells(on, dims)
        }
    };
    if let Some(dims) = area(expr) {
        return check(index, dims);
    }
    let sheet_name = &labels.book.sheets[index].name;
    let resolved = parts::place(expr).or_else(|| {
        let named = parts.name(sheet_name, expr)?;
        if named.hidden {
            return Some((String::new(), Dimensions::default()));
        }
        named.place().filter(|_| !parts::moves(&named.text))
    });
    match resolved {
        Some((name, _)) if name.is_empty() || parts.hides(&name) => ControlTarget::Hidden,
        Some((name, dims)) => match labels.sheet(&name) {
            Some(on) => check(on, dims),
            None => ControlTarget::Else,
        },
        None => ControlTarget::Else,
    }
}

fn describe_link(labels: &Labels<'_>, index: usize, target: ControlTarget) -> String {
    let ControlTarget::Cells(on, dims) = target else {
        return match target {
            ControlTarget::Hidden => "a hidden cell".into(),
            _ => "another cell or formula".into(),
        };
    };
    let other = &labels.book.sheets[on];
    let mut place = range(dims.start, dims.end);
    if on != index {
        place = format!("{}!{place}", other.name);
    }
    let label = if dims.start == dims.end {
        labels.name(on, dims.start.0, dims.start.1).say()
    } else {
        None
    };
    let now = (dims.start == dims.end && !labels.hides(on, dims.start))
        .then(|| other.at(dims.start.0, dims.start.1))
        .flatten()
        .map(|cell| quote(other.shown(cell), 80))
        .filter(|s| !s.is_empty());
    let detail = match now {
        Some(val) => format!("{place}, now {val}"),
        None => place,
    };
    match label {
        Some(name) => format!("{name} ({detail})"),
        None => detail,
    }
}

fn describe_range(labels: &Labels<'_>, index: usize, target: ControlTarget) -> String {
    let ControlTarget::Cells(on, dims) = target else {
        return match target {
            ControlTarget::Hidden => "a hidden range".into(),
            _ => "another range".into(),
        };
    };
    let other = &labels.book.sheets[on];
    let mut place = range(dims.start, dims.end);
    if on != index {
        place = format!("{}!{place}", other.name);
    }
    let label = (dims.start.1 == dims.end.1)
        .then(|| labels.column(on, dims.start.1, dims.start.0, dims.end.0))
        .flatten();
    let mut values = Vec::new();
    let mut more = labels.visibility(on, dims) != Visibility::Visible;
    let mut row = dims.start.0;
    for seen in 0.. {
        let at = other.cells.partition_point(|cell| cell.row < row);
        let Some(next) = other.cells.get(at).filter(|cell| cell.row <= dims.end.0) else {
            break;
        };
        if seen == 256 || values.len() > 24 {
            more = true;
            break;
        }
        for cell in other.row(next.row, dims.start.1, dims.end.1) {
            if labels.hides(on, (cell.row, cell.column)) {
                continue;
            }
            let shown = quote(other.shown(cell), 80);
            if !shown.is_empty() {
                values.push(shown);
                if values.len() > 24 {
                    more = true;
                    break;
                }
            }
        }
        row = next.row + 1;
    }
    values.truncate(24);
    if more && !values.is_empty() {
        values.push("…".into());
    }
    let listed = values.join(", ");
    let place = match label {
        Some(name) => format!("{name} ({place})"),
        None => place,
    };
    if listed.is_empty() {
        place
    } else {
        format!("{place}: {listed}")
    }
}

/// Passages for visible form and ActiveX controls linked to worksheet cells or input ranges.
pub(super) fn controls(
    maker: &mut Maker<'_>,
    labels: &Labels<'_>,
    parts: &Parts,
    index: usize,
    id: &str,
) {
    let sheet = &labels.book.sheets[index];
    let from = maker.packets.len();
    let head = format!("{} › Controls", clip(&sheet.name, 160));
    for shape in sheet
        .shapes
        .iter()
        .filter(|shape| shape.link.is_some() || shape.range.is_some())
    {
        let kind = match shape.kind.as_deref() {
            Some("Checkbox") => "Check box",
            Some("Drop") => "Drop-down list",
            Some("List") => "List box",
            Some("Radio") => "Option button",
            Some("Scroll") => "Scroll bar",
            Some("Spin") => "Spin button",
            _ => "Control",
        };
        let label = shape.label();
        let title = if label.is_empty() {
            kind.to_owned()
        } else {
            format!("{kind} “{}”", quote(&label, 120))
        };
        let at = shape
            .at
            .map(|(row, column)| format!(" at {}", address(row, column)))
            .unwrap_or_default();
        let mut details = Vec::new();
        if let Some(fmla_range) = &shape.range {
            let target = control_target(labels, parts, index, fmla_range);
            details.push(format!(
                "options from {}",
                describe_range(labels, index, target)
            ));
        }
        if let Some(fmla_link) = &shape.link {
            let target = control_target(labels, parts, index, fmla_link);
            details.push(format!(
                "linked to {}",
                describe_link(labels, index, target)
            ));
        }
        if let Some(action) = &shape.action {
            let target = action.strip_prefix("[0]!").unwrap_or(action);
            details.push(format!("starts {}", quote(target, 120)));
        }
        let line = format!("{title}{at}: {}", details.join("; "));
        for (n, (text, _)) in maker.pack(&head, &[line]).into_iter().enumerate() {
            let mut evidence = json!({"id": maker.id(), "sheet": sheet.name});
            if let Some((row, column)) = shape.at {
                evidence["cell"] = json!(address(row, column));
            }
            if n > 0 {
                evidence["part"] = json!(n + 1);
            }
            let used = maker.count(&text) + 1;
            let proof = 2 * CELL + maker.count(&sheet.name);
            maker.packets.push(Packet {
                category: "prose",
                kind: "rule",
                context: vec![sheet.name.clone()],
                units: maker.units_of(&text),
                text,
                evidence: vec![evidence],
                nodes: vec![node(
                    id,
                    "sheet",
                    &sheet.name,
                    "native",
                    json!({"sheet": sheet.name}),
                )],
                lead: head.clone(),
                cost: (used, 2 * used + proof),
                ..Default::default()
            });
        }
    }
    maker.join(from);
}

/// `sheets` has the id of the context node of each visible sheet.
pub(super) fn passages(maker: &mut Maker<'_>, document: &Document, sheets: &HashMap<&str, String>) {
    let charts = document.metadata.fields.get("charts");
    let mut records = charts.and_then(Value::as_array).map_or(&[][..], |all| all);
    let recordings: HashMap<_, _> = document
        .metadata
        .fields
        .get("media")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| Some((v["reading"].as_u64()?, v)))
        .collect();
    let blocks = &document.blocks;
    let text = |block: &Block| document.block_text(block).unwrap_or_default();
    let mut at = 0;
    while at < blocks.len() {
        let block = &blocks[at];
        let mut end = at + 1;
        if is_read(block) {
            let one = reading(block);
            // Each block of the old kind is a picture of its own.
            while one.is_some() && end < blocks.len() && reading(&blocks[end]) == one {
                end += 1;
            }
            if let Some((index, media)) = one.and_then(|n| Some((n, *recordings.get(&n)?))) {
                let r = &document.readings[index as usize];
                let kind = if r.object == "audio" {
                    "audio"
                } else {
                    "video"
                };
                let sheet = sheet_of(block);
                for (b, timing) in blocks[at..end]
                    .iter()
                    .zip(media["statements"].as_array().into_iter().flatten())
                {
                    for (line, _) in maker.pack("", &[text(b).to_owned()]) {
                        let mut evidence = serde_json::to_value(&b.source).unwrap_or_default();
                        evidence["id"] = json!(maker.id());
                        evidence["reading"] = json!(index);
                        evidence["shape"] = media["shape"].clone();
                        evidence["statement"] = timing["kind"].clone();
                        evidence["start_seconds"] = timing["start_seconds"].clone();
                        evidence["end_seconds"] = timing["end_seconds"].clone();
                        evidence["model_generated"] = json!(true);
                        evidence["model"] = json!(r.model);
                        evidence["provider"] = json!(r.provider);
                        maker.packets.push(Packet {
                            category: "media",
                            kind,
                            text: line,
                            evidence: vec![evidence],
                            context: vec![sheet.to_owned()],
                            nodes: scope(sheet, sheets),
                            ..Default::default()
                        });
                    }
                }
            } else {
                picture(maker, document, &blocks[at..end], one, sheets);
            }
        } else if block.kind == Kind::Heading && block.level == Some(2) {
            // All blocks of a chart have its place. The next heading starts another one.
            while end < blocks.len()
                && blocks[end].kind != Kind::Heading
                && blocks[end].source == block.source
                && !is_read(&blocks[end])
            {
                end += 1;
            }
            let title = plain(text(block).trim_start_matches('#').trim());
            blocks[at..end]
                .iter()
                .for_each(|block| maker.saw(text(block)));
            chart(
                maker,
                document,
                &blocks[at + 1..end],
                sheet_of(block),
                &title,
                record(&mut records, block, &title),
                sheets,
            );
        }
        at = end;
    }
}

/// The text that was read in one picture.
fn picture(
    maker: &mut Maker<'_>,
    document: &Document,
    blocks: &[Block],
    reading: Option<u64>,
    sheets: &HashMap<&str, String>,
) {
    let (sheet, source) = (sheet_of(&blocks[0]), &blocks[0].source);
    let lines: Vec<_> = blocks
        .iter()
        .flat_map(|block| {
            let text = document.block_text(block).unwrap_or_default();
            let table = matches!(block.kind, Kind::Table | Kind::TableHeader | Kind::TableRow);
            let lines = text.lines().filter_map(move |row| match table {
                true => line(row),
                false => Some(plain(row)),
            });
            lines.filter(|line| !line.trim().is_empty())
        })
        .collect();
    let texts = maker.pack(&format!("{} › picture", clip(sheet, 160)), &lines);
    for (n, (text, _)) in texts.into_iter().enumerate() {
        let id = maker.id();
        let mut evidence = json!({"id": id, "sheet": sheet, "source": source, "recognized": true});
        if let Some(reading) = reading {
            evidence["reading"] = json!(reading);
        }
        if n > 0 {
            evidence["part"] = json!(n + 1);
        }
        maker.packets.push(Packet {
            category: "media",
            kind: "image",
            context: vec![sheet.to_owned()],
            text,
            evidence: vec![evidence],
            nodes: scope(sheet, sheets),
            ..Default::default()
        });
    }
}

/// The record of the chart under this heading: the next one in its place whose title is in it, which
/// has no tags there. A chart that lacks one of the two never takes that of its neighbour.
fn record<'a>(records: &mut &'a [Value], heading: &Block, title: &str) -> Option<&'a Value> {
    let place = serde_json::to_value(&heading.source).ok()?;
    let spaces = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = spaces(&scripts::plain_of(title));
    let found = records.iter().position(|record| {
        let own = record["title"].as_str().unwrap_or_default();
        record["source"] == place && title.ends_with(&spaces(own))
    })?;
    let (taken, rest) = records.split_at(found + 1);
    *records = rest;
    taken.last()
}

fn scope(sheet: &str, sheets: &HashMap<&str, String>) -> Vec<Value> {
    sheets
        .get(sheet)
        .map(|id| node(id, "sheet", sheet, "native", json!({"sheet": sheet})))
        .into_iter()
        .collect()
}

fn header_line(header: &str) -> Option<String> {
    (!header.is_empty()).then(|| header.to_owned())
}

fn chart(
    maker: &mut Maker<'_>,
    document: &Document,
    blocks: &[Block],
    sheet: &str,
    title: &str,
    record: Option<&Value>,
    sheets: &HashMap<&str, String>,
) {
    let text = |block: &Block| document.block_text(block).unwrap_or_default();
    // The first text says where the chart is and where its values come from.
    let (mut notes, mut lines, mut header) = (Vec::new(), Vec::new(), String::new());
    for block in blocks {
        match block.kind {
            Kind::TableHeader => {
                let names = text(block).lines().find_map(line).unwrap_or_default();
                match header.is_empty() {
                    true => header = names,
                    false => lines.push(names),
                }
            }
            Kind::Table | Kind::TableRow => lines.extend(text(block).lines().filter_map(line)),
            _ => notes.push(plain(text(block))),
        }
    }
    let range = notes
        .first()
        .and_then(|note| place(note))
        .map(str::to_owned);
    let mut nodes = scope(sheet, sheets);
    let mut source = json!({"sheet": sheet, "chart": title});
    if let Some(range) = &range {
        source["range"] = json!(range);
    }
    let id = maker.id();
    nodes.push(node(&id, "chart", title, "native", source.clone()));
    let mut data = serde_json::Map::new();
    if let Some(record) = record {
        let mut chart = serde_json::Map::new();
        for key in ["kind", "title", "series"] {
            chart.insert(key.into(), record[key].clone());
        }
        let mut seen = std::collections::HashSet::new();
        let series = record["series"].as_array().into_iter().flatten();
        for range in series.flat_map(|s| [&s["categories"], &s["values"], &s["sizes"]]) {
            let Some(range) = range.as_str().filter(|r| !r.is_empty()) else {
                continue;
            };
            if seen.insert(range.to_owned()) && seen.len() <= 24 {
                let (on, cells) = range.rsplit_once('!').unwrap_or((sheet, range));
                let on = on.trim_matches('\'').replace("''", "'");
                let id = maker.id();
                let source = json!({"sheet": on, "range": cells.replace('$', "")});
                nodes.push(node(&id, "range", range, "plots", source));
            }
        }
        data.insert("chart".into(), Value::Object(chart));
    }
    let head = format!("{} › {title}", clip(sheet, 160));
    let above = match header.is_empty() {
        true => head.clone(),
        false => format!("{head}\n{header}"),
    };
    // The words of the chart are what to search for, not its amounts.
    let words: Vec<_> = lines
        .iter()
        .map(|line| {
            let cells = line.split(" | ").enumerate();
            let cells = cells.filter(|(i, cell)| *i == 0 || !is_amount(cell, false));
            cells.map(|(_, cell)| cell).collect::<Vec<_>>().join(" | ")
        })
        .collect();
    let mut first = notes.clone();
    first.extend(header_line(&header));
    let notes_room = maker.size / 2;
    let mut texts: Vec<(String, std::ops::Range<usize>)> = Vec::new();
    match maker.count(&head)
        + notes
            .iter()
            .map(|note| maker.count(note) + 1)
            .sum::<usize>()
        <= notes_room
    {
        true => {
            let top = std::iter::once(head.clone())
                .chain(first)
                .collect::<Vec<_>>()
                .join("\n");
            match lines.is_empty() {
                true => texts.push((top, 0..0)),
                false => {
                    let room = maker.count(&top) + 1;
                    let mut used = room;
                    let many = lines
                        .iter()
                        .take_while(|line| {
                            used += maker.count(line) + 1;
                            used <= maker.size
                        })
                        .count();
                    texts.push((format!("{top}\n{}", lines[..many].join("\n")), 0..many));
                    if many < lines.len() {
                        let more = maker.pack(&above, &lines[many..]).into_iter();
                        texts.extend(
                            more.map(|(text, range)| (text, range.start + many..range.end + many)),
                        );
                    }
                }
            }
        }
        false => {
            texts.extend(
                maker
                    .pack(&head, &notes)
                    .into_iter()
                    .map(|(text, _)| (text, 0..0)),
            );
            texts.extend(maker.pack(&above, &lines));
        }
    }
    let count = texts.len();
    for (n, (text, range)) in texts.into_iter().enumerate() {
        // The same lines, each with its place, and the rows without their amounts.
        let (mut index, mut units) = (None, Vec::new());
        if !range.is_empty() {
            let rows = text.split('\n').count().saturating_sub(range.len());
            let (mut at, mut found) = (0, Vec::new());
            for (i, line) in text.split('\n').enumerate() {
                let place = at..at + line.len();
                at += line.len() + 1;
                let words = i
                    .checked_sub(rows)
                    .map_or(line, |i| &words[range.start + i]);
                found.push((words.to_owned(), place));
            }
            let all: Vec<_> = found.iter().map(|(line, _)| line.as_str()).collect();
            index = Some(all.join("\n"));
            let skip = usize::from(n == 0 || found[0].0 == head);
            units = maker.units(&text, &above, &found[skip.min(found.len() - 1)..]);
        }
        let mut evidence = source.clone();
        evidence["id"] = json!(id);
        if count > 1 {
            evidence["part"] = json!(n + 1);
            evidence["parts"] = json!(count);
        }
        maker.packets.push(Packet {
            category: "media",
            kind: "chart",
            context: vec![sheet.to_owned(), title.to_owned()],
            text,
            index,
            units,
            evidence: vec![evidence],
            sheet: Some(sheet.to_owned()),
            data: if n == 0 {
                data.clone()
            } else {
                Default::default()
            },
            nodes: nodes.clone(),
            ..Default::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbook::Measure;
    use doctwill_core::{Builder, Format, Limits};

    #[test]
    fn a_heading_inside_a_picture_is_no_chart() {
        let mut out = Builder::new(
            "book.xlsx".as_ref(),
            Format::Xlsx,
            b"book",
            Limits::default(),
        )
        .unwrap();
        let mut charts = Vec::new();
        for (n, title) in ["Rain", "Snow"].into_iter().enumerate() {
            let place = Source::Sheet {
                sheet: "Data".into(),
                row: Some(n + 1),
            };
            let cell = Source::Cell {
                sheet: "Data".into(),
                row: n + 1,
                column: 3,
            };
            out.block(
                &format!("## Line chart: {title}"),
                Kind::Heading,
                place.clone(),
                Some(2),
            )
            .unwrap();
            out.block(
                &format!("Chart {n}, Data!B2:C9."),
                Kind::Text,
                place.clone(),
                None,
            )
            .unwrap();
            // A picture beside the chart, with a heading of the same form.
            out.block(&format!("## Seen {n}\nby hand"), Kind::Ocr, cell, None)
                .unwrap();
            charts.push(json!({"kind": ["line"], "title": title, "source": place,
                "series": [{"name": title, "values": format!("Data!$A${n}")}]}));
        }
        // A heading without a record keeps its text and takes nobody's series.
        let place = Source::Sheet {
            sheet: "Data".into(),
            row: None,
        };
        out.block("## Pie chart: Wind", Kind::Heading, place, Some(2))
            .unwrap();
        out.field("charts", charts);
        let words = |text: &str| text.split_whitespace().count();
        let mut maker = Maker::new(4096, Measure::Own(&words));
        passages(&mut maker, &out.doc, &HashMap::new());
        let said: Vec<_> = maker
            .packets
            .iter()
            .map(|packet| {
                let first = packet.text.lines().nth(usize::from(packet.kind == "image"));
                let values =
                    &packet.data.get("chart").unwrap_or(&Value::Null)["series"][0]["values"];
                (packet.kind, first.unwrap(), values.as_str())
            })
            .collect();
        assert_eq!(
            said,
            [
                ("chart", "Data › Line chart: Rain", Some("Data!$A$0")),
                ("image", "## Seen 0", None),
                ("chart", "Data › Line chart: Snow", Some("Data!$A$1")),
                ("image", "## Seen 1", None),
                ("chart", "Data › Pie chart: Wind", None),
            ]
        );
    }
}
