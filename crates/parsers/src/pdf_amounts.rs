//! A number can be printed in the spaces between a label and a value.
//! Keep the original runs for layout. Once the reader has selected
//! the rows, use their exact printed values to resolve local boundaries.
use doctwill_core::{Document, Kind, Source};
use doctwill_pdf::{
    extractors::text::{ArtifactType::Pagination, PaginationSubtype},
    layout::TextSpan,
};
use regex::Regex;
use std::{borrow::Cow, collections::HashMap, ops::Range, sync::LazyLock};

const MAX_FIELDS: usize = 100_000;
const MAX_RUNS: usize = 20_000;
static NUMBERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]+(?:[.,][0-9]+)*").unwrap());

/// Only the visible pieces of Markdown and HTML may participate in
/// an amount match. In particular the number in a destination can be
/// identical to the two numbers drawn elsewhere on the page.
fn visible(text: &str) -> impl Iterator<Item = (usize, &str)> {
    static MARK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\]\(|\]:|<[/!?a-z]|[a-z][a-z0-9+.-]*://|mailto:|tel:").unwrap()
    });
    let mut at = 0;
    std::iter::from_fn(move || {
        if at >= text.len() {
            return None;
        }
        let start = at;
        let Some(mark) = MARK.find_at(text, at) else {
            at = text.len();
            return Some((start, &text[start..]));
        };
        let rest = &text[mark.end()..];
        let skip = match mark.as_str() {
            "](" => through(rest, b')'),
            "]:" => rest.find('\n').unwrap_or(rest.len()),
            tag if tag.starts_with('<') => through(rest, b'>'),
            _ => rest.find(char::is_whitespace).unwrap_or(rest.len()),
        };
        at = mark.end() + skip;
        Some((start, &text[start..mark.start()]))
    })
}

/// Skip an entire tag or link destination, including quoted attributes,
/// escaped delimiters and balanced parentheses. A truncated destination
/// leaves no verified visible text after it.
fn through(rest: &str, close: u8) -> usize {
    let (mut depth, mut quote, mut escaped) = (0, None, false);
    for (i, b) in rest.bytes().enumerate() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        if close == b')' && b == b'\\' {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            continue;
        }
        if matches!(b, b'"' | b'\'')
            && (close == b'>' || i > 0 && rest.as_bytes()[i - 1].is_ascii_whitespace())
        {
            quote = Some(b);
        } else if close == b')' && b == b'(' {
            depth += 1;
        } else if b == close {
            if depth == 0 {
                return i + 1;
            }
            depth -= 1;
        }
    }
    rest.len()
}

#[derive(PartialEq)]
struct Gap {
    sign: String,
    left: String,
    right: String,
    separate: bool,
    unique: bool,
}

fn number(s: &str) -> bool {
    (2..=64).contains(&s.len())
        && s.as_bytes()[0].is_ascii_digit()
        && s.as_bytes()[s.len() - 1].is_ascii_digit()
        && s.bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'.' | b','))
}

/// The two edges of the outer run must agree on the location of
/// the trailing amount. Each run belongs to this line and its ink
/// must fit between the label and the trailing digits.
fn measured(a: &TextSpan, b: &TextSpan) -> Option<(String, Gap)> {
    let em = a.font_size.min(b.font_size);
    if !(em > 0. && b.bbox.width > 0. && b.bbox.x >= a.bbox.x && b.bbox.right() < a.bbox.right())
        || (a.bbox.y - b.bbox.y).abs() > 0.2 * em
        || b.split_boundary_before
        || b.blank_before == Some(true)
        || a.is_invisible != b.is_invisible
        || a.text.len() > 512
        || b.text.len() > 64
        || !a.text.ends_with(|c: char| c.is_ascii_digit())
    {
        return None;
    }
    let (before, last) = a.text.rsplit_once(char::is_whitespace)?;
    let sign = before.trim();
    let whole = number(&b.text) && number(last);
    let digits = |s: &str| !s.is_empty() && s.len() <= 64 && s.bytes().all(|c| c.is_ascii_digit());
    let fraction = || {
        b.text.strip_suffix(['.', ',']).is_some_and(digits) && digits(last)
            || last.strip_prefix(['.', ',']).is_some_and(digits) && digits(&b.text)
    };
    if sign.is_empty()
        || !before.ends_with(char::is_whitespace)
        || sign.ends_with(|c: char| c.is_numeric() || ".,-/".contains(c))
        || sign.chars().any(crate::pdf_evidence::right_to_left)
        || !whole && !fraction()
    {
        return None;
    }
    let plain = |s: &TextSpan| {
        s.font_size.is_finite()
            && s.bbox.y.is_finite()
            && s.bbox.right().is_finite()
            && s.rotation_degrees == 0.
            && s.wmode == 0
            && !s.mirrored
            && !s.rtl_draw_logical
            && !s.rtl_keep_order
            && s.rtl_place.is_none()
            && s.rtl_painted.is_none()
            && s.mcid.is_none()
            && matches!(
                s.artifact_type,
                None | Some(Pagination(PaginationSubtype::Guessed))
            )
            && s.char_widths.len() == s.text.chars().count()
            && s.char_widths.iter().all(|&w| w.is_finite() && w >= 0.)
    };
    if !plain(a) || !plain(b) {
        return None;
    }
    let (front, word) = a.char_widths.split_at(a.char_widths.len() - last.len());
    let end = a.bbox.x
        + a.char_widths[..before.trim_end().chars().count()]
            .iter()
            .sum::<f32>();
    let start = a.bbox.x + front.iter().sum::<f32>();
    let x = a.bbox.right() - word.iter().sum::<f32>();
    if end <= a.bbox.x
        || b.bbox.x < end - 0.1 * em
        || (start - x).abs() > 0.1 * em
        || (b.bbox.width - b.char_widths.iter().sum::<f32>()).abs() > 0.1 * em
        || b.bbox.right() > x.min(start) + 0.1 * em
    {
        return None;
    }
    let separate = b.bbox.right() + 0.15 * em < x.min(start);
    if whole != separate {
        return None;
    }
    // The tokeniser leaves a leading or trailing decimal mark outside
    // the number. The exact source punctuation is checked at the edit.
    let key = format!(
        "{}{}",
        last.trim_start_matches(['.', ',']),
        b.text.trim_end_matches(['.', ','])
    );
    Some((
        key,
        Gap {
            sign: sign.to_owned(),
            left: b.text.clone(),
            right: last.to_owned(),
            separate,
            unique: true,
        },
    ))
}

#[derive(Default)]
struct Page(HashMap<String, Option<Gap>>);

impl Page {
    fn of(spans: &[TextSpan], limit: usize) -> Option<Self> {
        if !(2..=MAX_RUNS).contains(&spans.len()) || limit == 0 {
            return None;
        }
        let mut fields: HashMap<String, Option<Gap>> = HashMap::new();
        let mut owners = HashMap::<&str, isize>::new();
        for runs in spans.windows(2) {
            let Some((key, gap)) = measured(&runs[0], &runs[1]) else {
                continue;
            };
            if fields.len() == limit {
                return None;
            }
            for part in [
                runs[0].text.split_whitespace().next_back()?,
                runs[1].text.as_str(),
            ] {
                *owners.entry(part.trim_matches(['.', ','])).or_default() += 1;
            }
            fields
                .entry(key)
                .and_modify(|known| {
                    if known.as_ref() != Some(&gap) {
                        *known = None;
                    }
                })
                .or_insert(Some(gap));
        }
        if fields.is_empty() {
            return None;
        }
        // A genuine occurrence elsewhere on the page, or incompatible
        // splits of the same digits, makes a text match ambiguous.
        for s in spans {
            for found in NUMBERS.find_iter(&s.text) {
                fields.remove(found.as_str());
                if let Some(n) = owners.get_mut(found.as_str()) {
                    *n -= 1;
                }
            }
        }
        for gap in fields.values_mut().flatten() {
            // A separate printed copy might be an unrelated number.
            // Keep the gap proof but don't swap independently used values.
            gap.unique = [&gap.left, &gap.right]
                .iter()
                .all(|part| owners.get(part.trim_matches(['.', ','])) == Some(&0));
        }
        (!fields.is_empty()).then_some(Self(fields))
    }

    fn cuts<'a>(&'a self, text: &'a str) -> impl Iterator<Item = usize> + 'a {
        visible(text).flat_map(move |(offset, words)| {
            NUMBERS.find_iter(words).filter_map(move |m| {
                let gap = self.0.get(m.as_str())?.as_ref()?;
                let before = words[..m.start()].trim_end_matches([' ', '\t', '\u{a0}']);
                (gap.separate && before.ends_with(&gap.sign))
                    .then_some(offset + m.start() + gap.right.len())
            })
        })
    }

    /// The two strings painted in reverse can still have a space
    /// between them. Match the exact pair in the same cell or line,
    /// without crossing markup, another field, or a paragraph break.
    fn edits(&self, text: &str) -> Vec<(Range<usize>, String)> {
        let mut edits = Vec::new();
        for (offset, text) in visible(text) {
            let mut found = NUMBERS.find_iter(text).peekable();
            while let Some(first) = found.next() {
                let (gap, space, end) = if let Some(Some(gap)) = self.0.get(first.as_str()) {
                    (gap, "", first.end())
                } else {
                    let Some(next) = found.peek() else { break };
                    let space = &text[first.end()..next.start()];
                    if space.len() > 128
                        || !space.chars().all(|c| matches!(c, ' ' | '\t' | '\u{a0}'))
                        || first.len() + next.len() > 128
                    {
                        continue;
                    }
                    let key = format!("{}{}", first.as_str(), next.as_str());
                    let Some(Some(gap)) = self.0.get(&key) else {
                        continue;
                    };
                    (gap, space, next.end())
                };
                let leading = usize::from(gap.right.starts_with(['.', ',']));
                let trailing = usize::from(gap.left.ends_with(['.', ',']));
                let Some(from) = first.start().checked_sub(leading) else {
                    continue;
                };
                let range = from..end + trailing;
                let Some(printed) = text.get(range.clone()) else {
                    continue;
                };
                if !printed.starts_with(&gap.right) || !printed.ends_with(&gap.left) {
                    continue;
                }
                let before = text[..from].trim_end_matches([' ', '\t', '\u{a0}']);
                let Some(front) = before.strip_suffix(&gap.sign) else {
                    continue;
                };
                if front.ends_with(|c: char| c.is_alphanumeric() || "/_.-".contains(c))
                    || text[range.end..].starts_with(char::is_alphanumeric)
                {
                    continue;
                }
                if gap.unique {
                    let delimiter = if !gap.separate {
                        ""
                    } else if space.is_empty() {
                        " "
                    } else {
                        space
                    };
                    let value = format!("{}{delimiter}{}", gap.left, gap.right);
                    if printed != value {
                        edits.push((offset + range.start..offset + range.end, value));
                    }
                } else if space.is_empty() && gap.separate {
                    let at = offset + from + gap.right.len();
                    edits.push((at..at, " ".to_owned()));
                }
                if !space.is_empty() {
                    found.next();
                }
            }
        }
        edits
    }

    fn update(&self, text: &mut String) {
        let edits = self.edits(text);
        if edits.is_empty() {
            return;
        }
        let mut updated = String::with_capacity(text.len());
        let mut from = 0;
        for (range, value) in edits {
            updated.push_str(&text[from..range.start]);
            updated.push_str(&value);
            from = range.end;
        }
        updated.push_str(&text[from..]);
        *text = updated;
    }

    fn spaced<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let mut cuts = self.cuts(text).peekable();
        if cuts.peek().is_none() {
            return Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(text.len());
        let mut from = 0;
        for to in cuts {
            out.push_str(&text[from..to]);
            out.push(' ');
            from = to;
        }
        out.push_str(&text[from..]);
        Cow::Owned(out)
    }
}

#[derive(Default)]
pub(super) struct Amounts {
    pages: HashMap<usize, Page>,
    count: usize,
}

impl Amounts {
    /// Let numeric validation see the same boundaries without changing
    /// the paragraphs used to recognise headings and running lines.
    pub fn read<'a>(&mut self, page: usize, spans: &[TextSpan], text: &'a str) -> Cow<'a, str> {
        let Some(fields) = Page::of(spans, MAX_FIELDS - self.count) else {
            return Cow::Borrowed(text);
        };
        self.count += fields.0.len();
        let shown = fields.spaced(text);
        self.pages.insert(page, fields);
        shown
    }

    /// All layout decisions are complete. The cells and the text
    /// of a table have separate copies of the same printed values.
    pub fn finish(self, doc: &mut Document, limit: usize) {
        if self.pages.is_empty() {
            return;
        }
        let fields = |source: &Source| match source {
            Source::Page { page } => self.pages.get(page),
            _ => None,
        };
        let mut edits = Vec::new();
        let mut room = limit.saturating_sub(doc.content.len());
        for block in &doc.blocks {
            if block.reading.is_some() || matches!(block.kind, Kind::Code | Kind::Image | Kind::Ocr)
            {
                continue;
            }
            if let Some(page) = fields(&block.source)
                && let Some(text) = doc.block_text(block)
            {
                for (at, value) in page.edits(text) {
                    let extra = value.len().saturating_sub(at.len());
                    if edits.len() == MAX_FIELDS || room < extra {
                        return;
                    }
                    room -= extra;
                    edits.push((block.start + at.start..block.start + at.end, value));
                }
            }
        }
        crate::pdf_divided::replace(
            doc,
            edits
                .iter()
                .map(|(range, value)| (range.clone(), value.as_str()))
                .collect(),
        );
        for table in &mut doc.tables {
            if let Some(page) = fields(&table.source) {
                let cells = table.cells.iter_mut().flatten().map(|c| &mut c.text);
                for text in table.headers.iter_mut().chain(cells) {
                    page.update(text);
                }
            }
        }
        for (&i, text) in &mut doc.unescaped {
            if let Some(page) = doc.blocks.get(i).and_then(|b| fields(&b.source)) {
                page.update(text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_amounts_only_with_a_measured_blank_after_a_currency_sign() {
        let run = |x, text: &str| TextSpan {
            text: text.into(),
            bbox: doctwill_pdf::geometry::Rect::new(x, 100., 5. * text.len() as f32, 10.),
            font_size: 10.,
            char_widths: vec![5.; text.len()],
            ..TextSpan::default()
        };
        let mut right = run(30., "$     436");
        let left = run(35., "72");
        assert!(measured(&right, &left).is_some());
        assert!(measured(&right, &run(45., "123")).is_none());
        assert!(measured(&right, &run(35., ",123")).is_none());
        assert!(measured(&run(30., "$     42."), &left).is_none());
        assert!(measured(&run(80., "436"), &left).is_none());
        right.char_widths.clear();
        assert!(measured(&right, &left).is_none());
    }

    #[test]
    fn amount_matching_is_limited_to_visible_text() {
        let page = Page(HashMap::from([(
            "39142".into(),
            Some(Gap {
                sign: "$".into(),
                left: "42".into(),
                right: "391".into(),
                separate: true,
                unique: true,
            }),
        )]));
        for link in [
            "[open](mailto:$39142@example.org)",
            "[open](https://example.org/?cost=$39142)",
            "[open](<a b/$39142>)",
            "[open](file(1)/ref=$39142)",
            "<a href=\"mailto:$39142@example.org\">open</a>",
            "<a href='https://example.org/?x=1&amp;y=$39142'>open</a>",
            "mailto:$39142@example.org",
            "https://example.org/?x=$39142",
        ] {
            let mut display = format!("{link} $39142");
            page.update(&mut display);
            assert_eq!(display, format!("{link} $42 391"));
            assert_eq!(
                page.spaced(&format!("{link} $39142")),
                format!("{link} $391 42")
            );
        }
        let mut linked = "[$39142](https://example.org?q=$39142) <a href=\"mailto:$39142@example.org\">$39142</a>".to_owned();
        page.update(&mut linked);
        assert_eq!(
            linked,
            "[$42 391](https://example.org?q=$39142) <a href=\"mailto:$39142@example.org\">$42 391</a>"
        );
        assert_eq!(page.spaced("[$39142](x)"), "[$391 42](x)");
        assert_eq!(
            page.spaced("<a href=\"https://example.org/\">$39142</a>"),
            "<a href=\"https://example.org/\">$391 42</a>"
        );
    }

    #[test]
    fn only_a_confirmed_rendered_token_can_be_split() {
        let run = |x, y, text: &str| TextSpan {
            text: text.into(),
            bbox: doctwill_pdf::geometry::Rect::new(x, y, 4. * text.len() as f32, 8.),
            font_size: 8.,
            char_widths: vec![4.; text.len()],
            ..TextSpan::default()
        };
        let outer = run(40., 120., "$       391");
        let inner = run(44., 120., "42");
        let page = Page::of(&[outer.clone(), inner.clone()], 10).unwrap();
        let mut link = "[details](https://example.org/?cost=$39142)".to_owned();
        let prior = link.clone();
        page.update(&mut link);
        assert_eq!(link, prior);
        assert_eq!(page.spaced("Supplies $ 39142"), "Supplies $ 391 42");
        for text in [
            "39142",
            "£ 39142",
            "$ 391420",
            "$ 39142.60",
            "$ 391 42",
            "https://example.org/$39142",
        ] {
            assert_eq!(page.spaced(text), text);
        }
        let literal = run(66., 112., "Order 39142");
        assert!(Page::of(&[outer.clone(), inner, literal], 10).is_none());
        assert!(Page::of(&[outer, run(44., 116., "42")], 10).is_none());
    }

    #[test]
    fn ambiguous_layout_evidence_does_not_authorize_an_amount_swap() {
        let outer = TextSpan {
            text: "$       345".into(),
            bbox: doctwill_pdf::geometry::Rect::new(40., 180., 44., 8.),
            font_size: 8.,
            char_widths: vec![4.; 11],
            ..TextSpan::default()
        };
        let inner = TextSpan {
            text: "62".into(),
            bbox: doctwill_pdf::geometry::Rect::new(44., 180., 8., 8.),
            font_size: 8.,
            char_widths: vec![4.; 2],
            ..TextSpan::default()
        };
        assert!(measured(&outer, &inner).is_some());
        let mut displaced = inner.clone();
        displaced.bbox.y -= 5.;
        let mut marked = inner.clone();
        marked.mcid = Some(2);
        let mut hidden = inner.clone();
        hidden.is_invisible = true;
        let mut separated = inner.clone();
        separated.split_boundary_before = true;
        let mut invalid = inner.clone();
        invalid.char_widths[1] = -1.;
        for run in [displaced, marked, hidden, separated, invalid] {
            assert!(measured(&outer, &run).is_none());
        }
        for explicit in [
            PaginationSubtype::Header,
            PaginationSubtype::Footer,
            PaginationSubtype::PageNumber,
        ] {
            let mut item = inner.clone();
            item.artifact_type = Some(Pagination(explicit));
            assert!(measured(&outer, &item).is_none());
        }
    }
}
