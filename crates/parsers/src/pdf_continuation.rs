//! Carry a header between physical grids only when the page boundary,
//! column rules and row profiles agree. Never insert synthetic data cells.
use super::{PAGE, ruled};
use doctwill_core::{Builder, Result, Source};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

static LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(?:table|tab\.|表)\s*([a-z]?\d+(?:[.-]\d+)*[a-z]?)\b").unwrap()
});
static RESUME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^[\s.:–—-]*[（(]?\s*(?:cont(?:inued|inuation|['’]?d)?\b|續|续)").unwrap()
});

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
    pub aligned: Vec<Value>,
    margin: Option<(usize, f32, Band)>,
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
        if PAGE.is_match(text) {
            return;
        }
        let id = LABEL.captures(text);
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
        r: ruled::Region,
        page: usize,
        height: f32,
    ) -> Result<()> {
        let prev = self.tail.take();
        let label = self.label.take();
        let table = out.doc.tables.len();
        let width = r.fields[0].len();
        let positions = r.column_rules;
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
            cells,
            merges: vec![],
            range: None,
            parent_cell: None,
        });
        Ok(())
    }
}

// For text-layer fragments with no drawn borders retain the repeated
// column starts at the outer page margins. A single numeric line, a normal
// two-column page and a column of page numbers cannot establish a table.
#[derive(Default)]
struct Band {
    columns: Vec<f32>,
    nearest: f32,
    limit: f32,
}

fn band(lines: &[&pdf_oxide::layout::TextSpan], height: f32, head: bool) -> Option<Band> {
    if !(9..=6000).contains(&lines.len()) || !height.is_finite() || height <= 0. {
        return None;
    }
    let mut offsets: Vec<(f32, f32)> = vec![];
    for line in
        lines.chunk_by(|a, b| (a.bbox.y - b.bbox.y).abs() < a.font_size.clamp(6., 18.) * 0.20)
    {
        let y = height - line[0].bbox.y;
        let d = if head { y } else { height - y };
        if d < height * 0.035 || d > height * 0.44 {
            continue;
        }
        let before = offsets.len();
        let mut end = f32::NEG_INFINITY;
        for span in line {
            if span.bbox.x - end >= span.font_size.clamp(6., 18.) * 0.7
                && span.text.chars().any(char::is_alphanumeric)
            {
                offsets.push((span.bbox.x, d));
            }
            end = end.max(span.bbox.x + span.bbox.width);
        }
        if offsets.len() - before < 3 {
            offsets.truncate(before)
        }
    }
    if offsets.len() < 9 {
        return None;
    }
    offsets.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut band = Band {
        nearest: height,
        ..Default::default()
    };
    let mut index = 0;
    while index < offsets.len() {
        let x = offsets[index].0;
        let mut n = 0;
        let mut min = height;
        let mut max = 0_f32;
        while index < offsets.len() && (offsets[index].0 - x).abs() < 2.5 {
            let y = offsets[index].1;
            min = min.min(y);
            max = max.max(y);
            n += 1;
            index += 1;
        }
        if n >= 3 && max - min >= 12. {
            band.columns.push(x);
            band.nearest = band.nearest.min(min);
            band.limit = band.limit.max(max);
        }
    }
    (band.columns.len() >= 3 && band.nearest < height * 0.20).then_some(band)
}

impl Tracker {
    pub fn geometry(&mut self, items: &[&pdf_oxide::layout::TextSpan], page: usize, height: f32) {
        if let Some((prior, prev_h, tail)) = self.margin.take()
            && page == prior + 1
            && (height - prev_h).abs() < 4.
            && let Some(head) = band(items, height, true)
        {
            let mut cols = vec![];
            for &x in &tail.columns {
                if cols.last().is_none_or(|&v| x - v >= 10.)
                    && head.columns.iter().any(|&v| (v - x).abs() <= 3.)
                {
                    cols.push(x);
                }
            }
            if cols.len() >= 3 && cols.last().unwrap() - cols[0] >= 80. {
                self.aligned.push(json!({"page":page,"columns":cols.len(),"prior_start":prev_h-tail.limit,"start":head.nearest,"end":head.limit}));
            }
        }
        self.margin = band(items, height, false).map(|b| (page, height, b));
    }
}
