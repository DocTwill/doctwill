//! Carry a header between physical grids only when the page boundary,
//! column rules and row profiles agree. Never insert synthetic data cells.
use super::{counts_pages, ruled, titled};
use doctwill_core::{Builder, Kind, Result, Source};
use regex::{Captures, Regex};
use serde_json::{Value, json};
use std::sync::LazyLock;

static LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(?:table|tab\.|表)\s*([a-z]?\d+(?:[.-]\d+)*[a-z]?)\b").unwrap()
});
static RESUME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^[\s.:–—-]*[（(]?\s*(?:cont(?:inued|inuation|['’]?d)?\b|續|续)").unwrap()
});

/// The word for a table and its number at the start of a text. Few texts begin
/// so, and the pattern is built for the first that does.
pub(super) fn label(text: &str) -> Option<Captures<'_>> {
    let start = text.trim_start();
    let word = start.get(..3);
    let named =
        word.is_some_and(|word| word.eq_ignore_ascii_case("tab")) || start.starts_with('表');
    named.then(|| LABEL.captures(text)).flatten()
}

struct Tail {
    page: usize,
    table: usize,
    header_page: usize,
    label: Option<String>,
    axes: Vec<f32>,
    header: Vec<String>,
    profile: Vec<u8>,
    near_bottom: bool,
}

#[derive(Default)]
pub(super) struct Tracker {
    tail: Option<Tail>,
    label: Option<String>,
    pub links: Vec<Value>,
}

fn profile(row: &[String]) -> Vec<u8> {
    row.iter()
        .map(|v| {
            let digit = v.chars().any(char::is_numeric);
            let letter = v.chars().any(char::is_alphabetic);
            u8::from(digit) + 2 * u8::from(letter)
        })
        .collect()
}

impl Tracker {
    pub fn text(&mut self, text: &str) {
        let text = text.trim();
        if counts_pages(text) {
            return;
        }
        let id = label(text);
        self.label = id.as_ref().map(|m| m[1].to_ascii_lowercase());
        if let Some(t) = &self.tail {
            let matching = id
                .as_ref()
                .is_some_and(|m| t.label == self.label && RESUME.is_match(&text[m[0].len()..]));
            if !(matching || (id.is_none() && RESUME.is_match(text))) {
                self.tail = None;
            }
        }
    }

    pub fn emit(
        &mut self,
        out: &mut Builder,
        mut r: ruled::Region,
        page: usize,
        height: f32,
    ) -> Result<()> {
        if let Some(caption) = titled::lift(&mut r.fields, &mut r.merges) {
            self.text(&caption);
            out.prose(&caption, Kind::Caption, Source::Page { page }, None)?;
        }
        let prev = self.tail.take();
        let label = self.label.take();
        let table = out.doc.tables.len();
        let width = r.fields[0].len();
        let positions = r.column_rules;
        let ruled = !positions.is_empty();
        let simple = positions.len() == width + 1
            && (2..=96).contains(&width)
            && r.fields.len() >= 2
            && r.merges.is_empty();
        let first = &r.fields[0];
        let mut inherited = false;
        let mut header_page = page;
        let mut name = label.clone();
        if simple
            && let Some(t) = prev.as_ref()
            && t.page + 1 == page
            && positions.len() == t.axes.len()
            && positions
                .iter()
                .zip(&t.axes)
                .all(|(a, b)| (a - b).abs() <= 1.5)
            && (label.is_some()
                || ((t.label.is_some() || t.near_bottom)
                    && r.bbox.y + r.bbox.height > height * 0.65))
        {
            let repeated = first == &t.header;
            let data = profile(first);
            inherited = !repeated
                && data == t.profile
                && data.iter().filter(|&v| v & 1 == 1).count() >= 2
                && r.fields.iter().take(3).all(|v| profile(v) == data)
                && profile(&t.header) != data;
            if inherited || repeated {
                if inherited {
                    header_page = t.header_page;
                }
                name = label.or_else(|| t.label.clone());
                self.links.push(json!({"table":table,"previous":t.table,"page":page,"header_page":header_page,"inherited":inherited}));
            }
        }
        let header = if inherited {
            &prev.as_ref().unwrap().header
        } else {
            first
        };
        if simple
            && header.iter().all(|v| v.chars().any(char::is_alphabetic))
            && header.iter().map(String::len).sum::<usize>() <= 2048
        {
            self.tail = Some(Tail {
                page,
                table,
                header_page,
                label: name,
                axes: positions,
                header: header.clone(),
                profile: profile(r.fields.last().unwrap()),
                near_bottom: r.bbox.y < height * 0.22,
            });
        }
        let source = Source::Page { page };
        if !inherited
            && ruled
            && let Some(width) = panels(&r.fields, &r.merges)
        {
            let last = r.fields.len() - 1;
            for start in (0..r.fields[0].len()).step_by(width) {
                out.prose(&r.fields[0][start], Kind::Caption, source.clone(), None)?;
                let part: Vec<_> = r.fields[1..last]
                    .iter()
                    .map(|row| row[start..start + width].to_vec())
                    .collect();
                doctwill_renderers::headed_grid(out, &part, vec![], source.clone(), 1)?;
                out.prose(&r.fields[last][start], Kind::Text, source.clone(), None)?;
            }
            return Ok(());
        }
        if !inherited {
            return doctwill_renderers::grid(out, &r.fields, r.merges, source);
        }
        // Render the borrowed label once as context. The native cell array
        // retains the physical row numbers and includes every source value.
        let start_block = out.doc.blocks.len();
        doctwill_renderers::table_row(
            out,
            header.iter().map(String::as_str),
            width,
            true,
            source.clone(),
        )?;
        let mut cells = out.include_table_cells.then(Vec::new);
        for (i, row) in r.fields.iter().enumerate() {
            doctwill_renderers::table_row(
                out,
                row.iter().map(String::as_str),
                width,
                false,
                source.clone(),
            )?;
            if let Some(cells) = &mut cells {
                for (col, v) in row.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
                    cells.push(doctwill_core::TableCell::single(i + 1, col + 1, v));
                }
            }
        }
        out.doc.tables.push(doctwill_core::Table {
            source,
            start_block,
            end_block: out.doc.blocks.len(),
            columns: width,
            rows: r.fields.len(),
            headers: header.clone(),
            header_rows: vec![],
            header_table: None,
            cells,
            merges: vec![],
            range: None,
            parent_cell: None,
        });
        Ok(())
    }
}

/// Independent panels each have their own title and numeric summary,
/// with identical column names between. A shared row label or a span
/// crossing a panel boundary keeps the whole grid together.
fn panels(rows: &[Vec<String>], merges: &[doctwill_core::Merge]) -> Option<usize> {
    let [titles, labels, body @ .., summaries] = rows else {
        return None;
    };
    let width = merges.first()?.colspan;
    let count = titles.len().checked_div(width)?;
    if width < 2
        || count < 2
        || count * width != titles.len()
        || body.len() < 3
        || merges.len() != count * 2
        || rows.iter().any(|row| row.len() != titles.len())
        || !labels.iter().all(|s| s.contains(char::is_alphabetic))
        || labels.chunks(width).any(|p| p != &labels[..width])
        || !body
            .iter()
            .flatten()
            .all(|s| crate::ruled::subrows::amount(s))
    {
        return None;
    }
    for (i, m) in merges.iter().enumerate() {
        let c = i % count * width;
        let row = if i < count { 1 } else { rows.len() };
        if (m.row, m.column, m.rowspan, m.colspan) != (row, c + 1, 1, width)
            || titles[c].is_empty()
            || !summaries[c].contains(char::is_numeric)
            || !summaries[c].contains(char::is_alphabetic)
            || [titles, summaries]
                .iter()
                .any(|r| r[c + 1..c + width].iter().any(|s| !s.is_empty()))
        {
            return None;
        }
    }
    Some(width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_is_read_as_the_pattern_reads_it() {
        for text in [
            "Table 3",
            " \u{a0}TABLE 4.2a costs",
            "tab. 7",
            "Tab.7-1:",
            "表 5",
            "\n表5a ",
        ] {
            let found = label(text).map(|found| found[0].to_owned());
            assert!(found.is_some(), "{text}");
            assert_eq!(found, LABEL.captures(text).map(|found| found[0].to_owned()));
        }
        for text in ["", "ta", "tä 5", "Tablet 5", "The table 3", "tab 7", "圖 5"] {
            assert!(label(text).is_none() && !LABEL.is_match(text), "{text}");
        }
    }
}
