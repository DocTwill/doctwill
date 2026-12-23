//! A folio in a run of its own. Never infer that the title beside it is
//! furniture too. Match the printed number before looking at the Markdown.
use super::{
    APART, BAND, Margins, PLACE, QUAD, Row, Shown, alone, holds, label, plain, repeated, single,
    squeeze, value,
};
use doctwill_pdf::{PdfDocument, geometry::Rect, layout::TextSpan};

/// ISO 32000-1 §12.4.2. Use only explicit decimal ranges without prefixes.
/// Unsupported ranges stop the preceding one. An invalid tree supplies no
/// evidence. Only handle a flat number tree, without following child links.
#[derive(Default)]
pub(crate) struct Labels {
    pages: usize,
    ranges: Vec<(usize, Option<usize>)>,
}

impl Labels {
    pub fn new(pdf: &PdfDocument, pages: usize) -> Self {
        let mut labels = Self {
            pages,
            ranges: Vec::new(),
        };
        let _ = labels.read(pdf);
        labels
    }

    fn read(&mut self, pdf: &PdfDocument) -> Option<()> {
        let root = pdf.catalog().ok()?;
        let tree = pdf
            .resolve_object(root.as_dict()?.get("PageLabels")?)
            .ok()?;
        let tree = tree.as_dict()?;
        let nums = tree.get("Nums")?.as_array()?;
        let (pairs, tail) = nums.as_chunks::<2>();
        if tree.contains_key("Kids") || !tail.is_empty() || pairs.len() > self.pages {
            return None;
        }
        let mut ranges = Vec::new();
        for [key, entry] in pairs {
            let index = usize::try_from(key.as_integer()?).ok()?;
            if index >= self.pages || ranges.last().map_or(index != 0, |&(i, _)| index <= i) {
                return None;
            }
            let value = pdf.resolve_object(entry).ok()?;
            let dict = value.as_dict()?;
            let start = if dict.get("S").and_then(|s| s.as_name()) == Some("D")
                && dict.get("P").is_none_or(|p| p.as_string() == Some(b""))
            {
                match dict.get("St") {
                    Some(v) => usize::try_from(v.as_integer()?).ok().filter(|&i| i > 0),
                    None => Some(1),
                }
            } else {
                None
            };
            ranges.push((index, start));
        }
        self.ranges = ranges;
        Some(())
    }

    #[cfg(test)]
    pub fn of(pages: usize) -> Self {
        Self {
            pages,
            ..Self::default()
        }
    }

    /// The number of pages of the document.
    pub fn pages(&self) -> usize {
        self.pages
    }

    fn number(&self, page: usize) -> Option<usize> {
        let end = self.ranges.partition_point(|&(i, _)| i <= page);
        let &(index, start) = self.ranges.get(end.checked_sub(1)?)?;
        start?.checked_add(page - index)
    }
}

/// Just the number, and where its printed run stands. A bare number that
/// is common in the body is never cut from a larger block by text alone.
pub(super) struct Printed {
    pub header: bool,
    pub text: String,
    pub size: f32,
    rect: Rect,
    row: Option<String>,
    count: bool,
}

fn advancing(bands: &[Vec<(Rect, String)>], page: usize, run: &TextSpan, n: usize) -> bool {
    let b = run.bbox;
    [
        page.checked_sub(1).zip(n.checked_sub(1)),
        page.checked_add(1).zip(n.checked_add(1)),
    ]
    .into_iter()
    .flatten()
    .any(|(j, next)| {
        let Some(other) = bands.get(j) else {
            return false;
        };
        other.iter().any(|(r, text)| {
            (r.y - b.y).abs() <= PLACE
                && ((r.x - b.x).abs() <= PLACE || (r.x + r.width - b.x - b.width).abs() <= PLACE)
                && text.parse::<usize>() == Ok(next)
        })
    })
}

impl Printed {
    pub fn find(
        rows: &[Row],
        visible: Rect,
        pitch: f32,
        page: usize,
        labels: &Labels,
        margins: &Margins,
        header: bool,
    ) -> Option<Self> {
        let (row, next) = match rows {
            [first, second, ..] if header => (first, second),
            [.., second, first] => (first, second),
            _ => return None,
        };
        let distance = if header {
            visible.y + visible.height - row.y
        } else {
            row.y - visible.y
        };
        if !(0.0..=BAND * visible.height).contains(&distance)
            || !row.short()
            || label(&row.text).is_some()
        {
            return None;
        }
        let apart = (row.y - next.y).abs() > APART * pitch;
        let bands = margins.runs.as_slice();
        let middle = visible.y + visible.height / 2.;
        let first = *row.spans.first()?;
        let last = *row.spans.last()?;
        for run in [last, first] {
            let text = run.text.trim();
            if !text.bytes().any(|b| b.is_ascii_digit()) || !single(text) {
                continue;
            }
            let end = std::ptr::eq(run, last);
            if let [a, b, ..] = row.spans.as_slice() {
                let (a, b) = if end {
                    (row.spans[row.spans.len() - 2], last)
                } else {
                    (*a, *b)
                };
                if b.bbox.x - a.bbox.x - a.bbox.width < QUAD * row.size {
                    continue;
                }
            }
            // Abbreviations can also introduce a source or a note. A full
            // page word or an exact index / page count is stronger evidence.
            let named = text
                .split_once(char::is_whitespace)
                .is_some_and(|(word, _)| word.chars().all(char::is_alphabetic));
            let count = text.split_once('/').is_some_and(|(a, b)| {
                a.trim().parse::<usize>() == Ok(page + 1)
                    && b.trim().parse::<usize>() == Ok(labels.pages)
            });
            let numeric = text.parse::<usize>().ok().filter(|&n| n > 0);
            let established = end
                && numeric.is_some_and(|n| {
                    labels.number(page) == Some(n) || advancing(bands, page, run, n)
                });
            // An ordinal alone beside notes needs its own outside column.
            // It must also be a separate paragraph when the text is emitted.
            let corner = !header
                && end
                && numeric == Some(page + 1)
                && run.bbox.x >= visible.x + (1. - BAND) * visible.width
                && rows
                    .iter()
                    .filter(|r| r.y - visible.y <= BAND * visible.height)
                    .all(|r| {
                        r.spans.iter().all(|s| {
                            std::ptr::eq(*s, run)
                                || s.bbox.x + s.bbox.width + QUAD * row.size < run.bbox.x
                        })
                    });
            if corner || (apart && (named || count || established)) {
                // A value after a label can count on too. Only split a
                // running footer, keeping its first copy intact unless the
                // counter already ran before these words appeared.
                let running = || {
                    let prior = bands.get(..page).unwrap_or_default();
                    let continued = numeric.is_some_and(|n| advancing(prior, page, run, n));
                    repeated(margins, page, &[], middle, APART * pitch)
                        .iter()
                        .any(|c| c.mark.under(row) && (c.before || continued))
                };
                let split = named
                    || established
                        && (header
                            || row.spans.len() == 1
                            || row.marked()
                            || alone(&row.text)
                            || running());
                return Some(Self {
                    header,
                    text: text.to_owned(),
                    size: run.font_size,
                    rect: run.bbox,
                    row: split.then(|| row.text.clone()),
                    count,
                });
            }
        }
        None
    }

    /// The page number of a running line whose words stay: one that is the
    /// number of this page, that has a word that says so, or that `counts` on
    /// from page to page. Any other can be a value beside its label.
    pub fn of(row: &Row, page: usize, header: bool, counts: bool) -> Option<Self> {
        let folio = row.folio(page).filter(|f| f.apart)?;
        let text = row.text.get(folio.at)?.to_owned();
        let named = text.chars().filter(|c| c.is_alphabetic()).count() > 1;
        (counts || named || value(&text) == Some(page + 1)).then(|| Self {
            header,
            text,
            size: row.size,
            rect: folio.rect,
            row: Some(row.text.clone()),
            count: false,
        })
    }

    /// Whether it is a part of this line.
    pub fn within(&self, line: &Rect) -> bool {
        holds(line, &self.rect)
    }

    /// Both are the number at one place.
    pub fn stands(&self, other: &Self) -> bool {
        holds(&self.rect, &other.rect) || holds(&other.rect, &self.rect)
    }

    /// Take the number from the paragraph that has it, at `at`: alone, or at
    /// the end of its line that closes the paragraph, or at the start of the
    /// one that opens it.
    pub fn cut(&self, text: &str, at: Rect) -> Option<String> {
        // The run of a number can have a space at its end.
        let middle = Rect {
            x: self.rect.x + self.rect.width / 2.,
            width: 0.,
            ..self.rect
        };
        if !holds(&at, &middle) {
            return None;
        }
        let shown = plain(text);
        let dash = |c: char| matches!(c, '-' | '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{FF0D}');
        let tight = |text: &str| {
            let text = text.split_whitespace().collect::<String>();
            text.trim_matches(dash).to_owned()
        };
        let number = tight(&self.text);
        let whole = |text: &str| tight(&plain(text)) == number;
        if whole(text) {
            return Some(String::new());
        }
        let (said, row) = (squeeze(&shown), self.row.as_ref().map(|r| squeeze(r)));
        let shown = Shown::of(text);
        let line = |ends: fn(&str, &str) -> bool| {
            self.count || row.as_ref().is_some_and(|row| ends(&said, row))
        };
        // Consume a whole, possibly emphasized token, with the sign beside it.
        // Do not split a reference, link, larger number, or the markup of a
        // title.
        let letters = squeeze(&number).chars().count();
        let dashed = self.text.starts_with(dash);
        let sign = |c: char| c.is_whitespace() || matches!(c, '|' | '•' | '·') || dashed && dash(c);
        if line(|a, b| a.ends_with(b))
            && let Some(cut) = shown.before(letters)
            && whole(&text[cut..])
        {
            let (left, token) = (text[..cut].trim_end_matches(sign), &text[cut..]);
            // The emphasis of the whole line closes behind the number.
            let bare = token.trim_end_matches('*');
            let close = &token[bare.len()..];
            if close.is_empty() || bare.contains(close) {
                return Some(left.to_owned());
            }
            let empty = left.strip_suffix(close).map(|l| l.trim_end().to_owned());
            return Some(empty.unwrap_or_else(|| format!("{left}{close}")));
        }
        if line(|a, b| a.starts_with(b))
            && !text.starts_with('#')
            && let Some(cut) = shown.after(letters)
            && whole(&text[..cut])
        {
            let (token, right) = (&text[..cut], text[cut..].trim_start_matches(sign));
            let bare = token.trim_start_matches('*');
            let open = &token[..token.len() - bare.len()];
            if open.is_empty() || bare.contains(open) {
                return Some(right.to_owned());
            }
            let empty = right.strip_prefix(open).map(|r| r.trim_start().to_owned());
            return Some(empty.unwrap_or_else(|| format!("{open}{right}")));
        }
        None
    }
}
