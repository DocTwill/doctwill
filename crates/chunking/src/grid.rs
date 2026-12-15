//! Read DocTwill's own escaped row markup one row at a time, never arbitrary input HTML.
use doctwill_core::{Error, Result};

#[derive(Default)]
pub(super) struct Rows {
    ends: Vec<usize>,
    labels: Vec<String>,
    group: Option<(usize, String)>,
}

impl Rows {
    pub fn render(&mut self, raw: &str, number: usize, budget: usize) -> Result<Option<String>> {
        let Some((_, rest)) = raw.split_once("<tr>") else {
            return Ok(None);
        };
        let Some((row, _)) = rest.split_once("</tr>") else {
            return Ok(None);
        };
        let fragment = format!("<tr>{}</tr>", row.replace("<br>", " "));
        let doc = roxmltree::Document::parse(&fragment)
            .map_err(|_| Error::Invalid("invalid rendered grid".into()))?;
        let mut column = 0;
        let mut line = String::new();
        if let Some((end, ref label)) = self.group
            && number <= end
            && !label.is_empty()
        {
            line.push_str(label);
        }
        for cell in doc.root_element().children().filter(|n| n.is_element()) {
            while self.ends.get(column).is_some_and(|end| *end >= number) {
                column += 1;
            }
            let span = |key| {
                cell.attribute(key)
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
            };
            let (w, h) = (span("colspan"), span("rowspan"));
            if w == 0 || h == 0 || w > 16384 || h > 1_048_576 {
                return Err(Error::Invalid("invalid grid range".into()));
            }
            let end = column + w;
            if self.ends.len() < end {
                self.ends.resize(end, 0);
                self.labels.resize(end, String::new())
            }
            self.ends[column..end].fill(number + h - 1);
            let value = cell.text().unwrap_or_default();
            let head = cell.tag_name().name() == "th";
            if head && !value.is_empty() && value.len() <= 128 {
                for label in &mut self.labels[column..end] {
                    if label.len() + value.len() <= 128 {
                        if !label.is_empty() {
                            label.push_str(" / ")
                        }
                        label.push_str(value);
                    }
                }
            }
            if !head && column == 0 && h > 1 && value.chars().count() <= budget / 4 {
                self.group = Some((number + h - 1, value.into()));
            }
            if !value.is_empty() || w > 1 || h > 1 {
                if !line.is_empty() {
                    line.push_str(" | ")
                }
                if !head
                    && w == 1
                    && !self.labels[column].is_empty()
                    && self.labels[column].chars().count() <= budget / 4
                {
                    line.push_str(&self.labels[column]);
                    line.push(' ');
                }
                line.push_str(&format!("R{number}C{}", column + 1));
                if w > 1 || h > 1 {
                    line.push_str(&format!(":R{}C{end}", number + h - 1))
                }
                line.push('=');
                line.push_str(value);
            }
            column = end;
        }
        Ok(Some(line))
    }
}
