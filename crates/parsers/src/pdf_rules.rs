//! Short horizontal rules matching a complete text run. Never infer a deletion
//! from the width of a table column or a substring of a repeated amount.
use doctwill_core::{Document, Kind, Source};
use doctwill_pdf::{
    elements::{PathContent, PathOperation},
    layout::TextSpan,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Rules(BTreeMap<usize, Vec<(String, bool)>>);

impl Rules {
    pub fn page(&mut self, page: usize, spans: &[TextSpan], paths: &[PathContent]) {
        use PathOperation::{LineTo, MoveTo, Rectangle};
        if paths.len() > 512 || spans.len().saturating_mul(paths.len()) > 100_000 {
            return;
        }
        for p in paths {
            if p.unseen
                || p.dash_pattern.is_some()
                || p.matrix.is_some()
                || p.artifact_type.is_some()
            {
                continue;
            }
            let (left, right, y, weight, ink) = match p.operations.as_slice() {
                &[MoveTo(a, y), LineTo(b, z)] if (y - z).abs() < 0.1 => {
                    (a.min(b), a.max(b), y, p.stroke_width, p.stroke_color)
                }
                &[Rectangle(x, y, w, h)] | &[Rectangle(x, y, w, h), PathOperation::ClosePath] => (
                    x.min(x + w),
                    x.max(x + w),
                    y + h / 2.,
                    h.abs(),
                    p.fill_color.or_else(|| {
                        p.stroke_color
                            .is_none()
                            .then(doctwill_pdf::layout::Color::black)
                    }),
                ),
                _ => continue,
            };
            if !ink.is_some_and(|c| c.r + c.g + c.b < 2.1) || right - left < 5. {
                continue;
            }
            if paths.iter().any(|q| {
                let r = q.bbox;
                r.height > 2.
                    && r.y <= y + 1.
                    && r.y + r.height >= y - 1.
                    && r.x <= right + 1.
                    && r.right() >= left - 1.
            }) {
                continue;
            }
            for run in spans {
                let r = run.bbox;
                let size = run.font_size;
                let level = (y - r.y) / size;
                let below = (-0.22..=-0.055).contains(&level);
                if !below && !(0.18..=0.46).contains(&level)
                    || !(0.0..=0.11).contains(&(weight / size))
                    || run.is_invisible
                    || run.rotation_degrees != 0.
                    || run.wmode != 0
                    || (r.x - left).abs() > size * 0.1
                    || (r.right() - right).abs() > size * 0.1
                    || run.text.len() > 256
                    || run.text.trim() != run.text
                    || !run
                        .text
                        .chars()
                        .all(|c| c.is_alphanumeric() || " .,%-$".contains(c))
                    || !run.text.chars().any(char::is_alphanumeric)
                {
                    continue;
                }
                let labels = self.0.entry(page).or_default();
                if labels.len() < 32 {
                    labels.push((run.text.clone(), below));
                }
            }
        }
    }
    pub fn finish(self, doc: &mut Document, limit: usize) {
        if self.0.is_empty() {
            return;
        }
        let mut labels = BTreeMap::new();
        for (i, b) in doc.blocks.iter().enumerate() {
            let Source::Page { page, .. } = b.source else {
                continue;
            };
            let Some(rules) = self.0.get(&page) else {
                continue;
            };
            let Some(text) = doc.block_text(b) else {
                continue;
            };
            for (word, below) in rules {
                for (at, _) in text.match_indices(word).take(2) {
                    let key = (page, word);
                    let found = b.kind == Kind::Text
                        && b.reading.is_none()
                        && !doc.unescaped.contains_key(&i)
                        && !text.contains(['[', '<', '~', '|'])
                        && (at == 0 || text[..at].ends_with(char::is_whitespace))
                        && (at + word.len() == text.len()
                            || text[at + word.len()..].starts_with(char::is_whitespace));
                    labels
                        .entry(key)
                        .and_modify(|v| *v = None)
                        .or_insert(found.then_some((b.start + at, *below)));
                }
            }
        }
        let edits: Vec<_> = labels
            .into_iter()
            .filter_map(|((_, word), at)| {
                let (at, below) = at?;
                Some((
                    at..at + word.len(),
                    if below {
                        format!("<u>{word}</u>")
                    } else {
                        format!("~~{word}~~")
                    },
                ))
            })
            .collect();
        if edits.len() <= limit.saturating_sub(doc.content.len()) / 7 {
            crate::pdf_divided::replace(
                doc,
                edits
                    .iter()
                    .map(|(at, word)| (at.clone(), word.as_str()))
                    .collect(),
            );
        }
    }
}
