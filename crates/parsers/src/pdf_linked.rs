//! The addresses of links in the finished text of a PDF: `[price list](https://example.org/list)`.
//!
//! A page gives a link as an area over its words. The readers of tables compare and move the words of
//! their cells, so these come without an address, and so do some lines that were read a second time.
//! These addresses are put in last. The words under an area are found again by their letters, with
//! those beside them where they stand on the page more than once. They get the address if the page
//! shows these letters nowhere without it, and stay plain otherwise: a wrong address is worse than none.
use crate::pdf_marks::links_of;
use crate::pdf_raised::{Letters, end_of, whole};
use doctwill_core::{Block, Document, Kind, Source, marks};
use doctwill_pdf::{extractors::raised::letters, layout::TextSpan};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// Letters before and after the words that are looked for with them. The last ones take all of the
/// line on one side: rows can differ in their first cell alone.
const AROUND: [(usize, usize); 8] = [
    (14, 14),
    (14, 0),
    (0, 14),
    (7, 7),
    (7, 0),
    (0, 7),
    (usize::MAX, 0),
    (0, usize::MAX),
];
/// Space that divides a line into columns, or into the cells of a table, in em.
const PART: f32 = 1.;
/// The runs of one line stand on one height, up to this share of an em.
const LEVEL: f32 = 0.3;
/// Bytes to search for the links of one page, and what each place counts that is looked at.
const MAX_WORK: usize = 1 << 26;
const PLACE: usize = 1 << 7;
/// Letters of the longest address.
const MAX_ADDRESS: usize = 4096;
/// Letters of the longest words that are looked for with those beside them.
const MAX_WINDOW: usize = 4096;
/// Larger pages are drawings.
const MAX_RUNS: usize = 60_000;

/// A run of a page and where it leads.
pub type Run = (TextSpan, Option<Arc<str>>);

/// Words of a line that lead to one address.
struct Phrase {
    x: f32,
    em: f32,
    address: Arc<str>,
    words: String,
    /// Their letters in the text of the page, those of the part of the line that they stand in, and
    /// those of the line.
    at: Range<usize>,
    part: Range<usize>,
    line: Range<usize>,
}

/// The letters of a page line by line, and its links in the same order.
#[derive(Default)]
struct Page {
    text: String,
    /// Where the parts of the lines begin and end in the text.
    parts: Vec<Range<usize>>,
    phrases: Vec<Phrase>,
}

/// The links of the pages whose text lacks some of their addresses.
#[derive(Default)]
pub struct Linked(Vec<(usize, Page)>);

impl Page {
    fn of(runs: &[Run]) -> Self {
        let mut found = Self::default();
        let plain = |(span, _): &&Run| {
            let b = &span.bbox;
            let level = span.rotation_degrees == 0. && span.wmode == 0 && !span.mirrored;
            let known = [b.x, b.y, b.width, span.font_size];
            level && !span.is_invisible && known.iter().all(|v| v.is_finite())
        };
        // Words up the side of a sheet are shown too, each run for itself. An area over some of them says
        // nothing of its place in the run.
        for (span, _) in runs.iter().filter(|run| !run.0.is_invisible && !plain(run)) {
            found.line(&[&(span.clone(), None)]);
        }
        let mut runs: Vec<&Run> = runs.iter().filter(plain).collect();
        runs.sort_by(|a, b| b.0.bbox.y.total_cmp(&a.0.bbox.y));
        let level = |a: &&Run, b: &&Run| {
            let size = a.0.font_size.min(b.0.font_size);
            a.0.bbox.y - b.0.bbox.y <= LEVEL * size
        };
        for line in runs.chunk_by_mut(level) {
            line.sort_by(|a, b| a.0.bbox.x.total_cmp(&b.0.bbox.x));
            found.line(line);
        }
        found.phrases.retain(|phrase| !phrase.at.is_empty());
        found
    }

    /// Append one line, and its links to the list.
    fn line(&mut self, runs: &[&Run]) {
        let start = (self.text.len(), self.phrases.len());
        let mut part = start;
        let mut right = f32::NEG_INFINITY;
        for (span, address) in runs {
            let b = &span.bbox;
            if b.x - right > PART * span.font_size {
                part = self.close(part);
            }
            right = right.max(b.x + b.width);
            let at = self.text.len();
            self.text.extend(letters(&span.text));
            let Some(address) = address else {
                continue;
            };
            let at = at..self.text.len();
            match self.phrases[part.1..].last_mut() {
                Some(last) if last.at.end == at.start && last.address == *address => {
                    last.at.end = at.end;
                    last.words.push_str(&span.text);
                }
                _ => self.phrases.push(Phrase {
                    x: b.x,
                    em: span.font_size.abs().clamp(1., 200.),
                    address: address.clone(),
                    words: span.text.clone(),
                    at,
                    part: 0..0,
                    line: 0..0,
                }),
            }
        }
        self.close(part);
        let line = start.0..self.text.len();
        for phrase in &mut self.phrases[start.1..] {
            phrase.line = line.clone();
        }
        if !line.is_empty() {
            self.text.push('\n');
        }
    }

    /// End a part of a line that begins here in the text, with its first link.
    fn close(&mut self, (start, first): (usize, usize)) -> (usize, usize) {
        let part = start..self.text.len();
        for phrase in &mut self.phrases[first..] {
            phrase.part = part.clone();
        }
        if !part.is_empty() {
            self.parts.push(part);
        }
        (self.text.len(), self.phrases.len())
    }

    /// Whether these letters are all of a part of a line.
    fn part(&self, range: &Range<usize>) -> bool {
        let at = self
            .parts
            .binary_search_by_key(&range.start, |part| part.start);
        at.is_ok_and(|at| self.parts[at] == *range)
    }

    /// Whether the words at this place lead to this address.
    fn leads(&self, at: &Range<usize>, address: &str) -> bool {
        let next = self
            .phrases
            .partition_point(|phrase| phrase.at.start <= at.start);
        let phrase = next.checked_sub(1).map(|last| &self.phrases[last]);
        phrase.is_some_and(|phrase| phrase.at.end >= at.end && *phrase.address == *address)
    }

    /// Where to look for a link, and whether its words have to be all of a cell there: alone, with the
    /// letters beside them in their part of the line, as a whole cell, and with the cells beside it.
    fn windows(&self, phrase: &Phrase) -> Vec<(Range<usize>, bool)> {
        let at = &phrase.at;
        let mut found = vec![(at.clone(), false)];
        for limit in [&phrase.part, &phrase.line] {
            for (before, after) in AROUND {
                let left = self.text[limit.start..at.start].char_indices();
                let left = left.rev().take(before).last();
                let left = left.map_or(at.start, |(place, _)| limit.start + place);
                let right = self.text[at.end..limit.end].char_indices().nth(after);
                let right = right.map_or(limit.end, |(place, _)| at.end + place);
                // Each window is looked for in the whole page.
                if right - left > MAX_WINDOW {
                    continue;
                }
                if !found.contains(&(left..right, false)) {
                    found.push((left..right, false));
                }
            }
            if *limit == phrase.part && *limit == *at {
                found.push((at.clone(), true));
            }
        }
        found
    }
}

/// The address of a link in a text that begins with the `](` behind its words.
pub(crate) fn address(text: &str) -> Option<&str> {
    let text = text.strip_prefix("](")?;
    let end = text
        .bytes()
        .take(MAX_ADDRESS)
        .position(|b| b == b')' || b <= b' ')?;
    let address = &text[..end];
    (text[end..].starts_with(')') && address.contains(':')).then_some(address)
}

/// Places of the content that lead to an address: where each begins, and its end.
type Places = BTreeMap<usize, (usize, Arc<str>)>;

/// The text of a page as it is written.
struct Text<'c> {
    content: &'c str,
    letters: Letters,
    /// The words that lead somewhere already, in their order.
    linked: Vec<Range<usize>>,
}

impl<'c> Text<'c> {
    fn of(content: &'c str, blocks: &[&Block]) -> Self {
        let mut linked = Vec::new();
        for block in blocks {
            let text = content.get(block.start..block.end).unwrap_or_default();
            let length = |words: &str, at| Some(address(&words[at..])?.len() + 3);
            let found = links_of(text, length, |_| false);
            linked.extend(
                found
                    .into_iter()
                    .map(|(words, _)| block.start + words.start..block.start + words.end),
            );
        }
        Self {
            content,
            letters: Letters::of(content, blocks),
            linked,
        }
    }

    /// Whether some of these words lead somewhere.
    fn leads(&self, range: &Range<usize>) -> bool {
        let next = self
            .linked
            .partition_point(|words| words.end <= range.start);
        let next = self.linked.get(next);
        next.is_some_and(|words| words.start < range.end)
    }
}

/// Repeated link captions beside a spanning cell lose their left-hand
/// context on all but its first row. Accept a column only when its entire
/// printed sequence matches the rows of one HTML table, including each
/// neighboring value. A repeated caption without a link is ambiguous.
fn column_links(
    text: &Text,
    blocks: &[&Block],
    page: &Page,
    links: &mut Places,
    pending: &mut Vec<&Phrase>,
) {
    if page.phrases.len() < 2
        || !blocks.iter().any(|b| {
            b.kind == Kind::TableRow
                && text
                    .content
                    .get(b.start..b.end)
                    .is_some_and(|s| s.contains("rowspan="))
        })
    {
        return;
    }
    let mut columns: HashMap<&str, Vec<&Phrase>> = HashMap::new();
    for p in &page.phrases {
        if p.part == p.at && p.line != p.at {
            columns.entry(&page.text[p.at.clone()]).or_default().push(p);
        }
    }
    columns.retain(|_, phrases| phrases.len() >= 2);
    if columns.is_empty() {
        return;
    }
    let mut count: HashMap<&str, usize> = HashMap::new();
    for part in &page.parts {
        let word = &page.text[part.clone()];
        if columns.contains_key(word) {
            *count.entry(word).or_default() += 1;
        }
    }
    let mut work = 0;
    let mut assigned = HashSet::new();
    let found = &text.letters;
    let mut by_word: Vec<_> = columns.into_iter().collect();
    by_word.sort_unstable_by_key(|(_, p)| p[0].at.start);
    'columns: for (word, phrases) in by_word {
        if count.get(word) != Some(&phrases.len()) {
            continue;
        }
        let first = phrases[0];
        if phrases
            .iter()
            .any(|p| (p.x - first.x).abs() > LEVEL * p.em.min(first.em))
            || phrases.windows(2).any(|w| w[0].line == w[1].line)
        {
            continue;
        }
        work += found.text.len();
        if work > MAX_WORK {
            break;
        }
        let mut targets = Vec::new();
        for at in memchr::memmem::find_iter(found.text.as_bytes(), word.as_bytes()) {
            work += PLACE;
            if work > MAX_WORK {
                break 'columns;
            }
            let target = at..at + word.len();
            if whole(text.content, found, target.clone()) {
                targets.push(target);
            }
        }
        if targets.len() != phrases.len() {
            continue;
        }
        let mut places = Vec::new();
        let mut last = None;
        let mut spans = false;
        let matches = phrases.iter().zip(targets).all(|(phrase, target)| {
            let position = found.places[target.start];
            let block = blocks.partition_point(|b| b.end <= position);
            let Some(row) = blocks.get(block).filter(|b| b.kind == Kind::TableRow) else {
                return false;
            };
            if last.is_some_and(|n| n + 1 != block) {
                return false;
            }
            last = Some(block);
            let Some(raw) = text.content.get(row.start..row.end) else {
                return false;
            };
            let wide = raw.contains("rowspan=");
            spans |= wide;
            if !raw.contains("<td") {
                return false;
            }
            let start = found.places.partition_point(|i| *i < row.start);
            let end = found.places.partition_point(|i| *i < row.end);
            let output = found.text[start..end].trim_matches('\n');
            let printed = &page.text[phrase.line.clone()];
            let same = output == printed || wide && output.ends_with(printed);
            if !same || end.checked_sub(target.end) != Some(phrase.line.end - phrase.at.end) {
                return false;
            }
            let Some(place) = place(text, phrase, target) else {
                return false;
            };
            if let Some(place) = place {
                if links
                    .get(&place.start)
                    .is_some_and(|(_, a)| a != &phrase.address)
                {
                    return false;
                }
                places.push((place.start, (place.end, phrase.address.clone())));
            }
            true
        });
        if matches && spans {
            links.extend(places);
            assigned.extend(phrases.iter().map(|p| p.at.start));
        }
    }
    pending.retain(|p| !assigned.contains(&p.at.start));
}

/// Find the words of these links of a page in a text. Returns those that it lacks.
fn find<'p>(
    text: &Text,
    page: &'p Page,
    phrases: Vec<&'p Phrase>,
    links: &mut Places,
) -> Vec<&'p Phrase> {
    let found = &text.letters;
    let mut work = 0;
    let mut rest = Vec::new();
    // What came of a window. Links that are alike share it.
    let mut known: HashMap<(&str, usize, bool, &str), bool> = HashMap::new();
    let places = |text: &str, wanted: &str| -> Vec<usize> {
        let places = memchr::memmem::find_iter(text.as_bytes(), wanted.as_bytes());
        places.collect()
    };
    for phrase in phrases {
        let mut told = false;
        for (window, cell) in page.windows(phrase) {
            let wanted = &page.text[window.clone()];
            let shift = phrase.at.start - window.start;
            let own = |at: usize| at + shift..at + shift + phrase.at.len();
            let key = (wanted, shift, cell, &*phrase.address);
            if let Some(&known) = known.get(&key) {
                told = known;
                if told {
                    break;
                }
                continue;
            }
            if work > MAX_WORK {
                return rest;
            }
            let shown = places(&page.text, wanted);
            let mut shown_here = shown
                .iter()
                .filter(|&&at| !cell || page.part(&(at..at + wanted.len())));
            let clear = shown_here.all(|&at| page.leads(&own(at), &phrase.address));
            work += page.text.len() + PLACE * shown.len();
            if clear {
                let here = places(&found.text, wanted);
                work += found.text.len() + PLACE * here.len();
                for at in here {
                    if cell && !whole(text.content, found, at..at + wanted.len()) {
                        continue;
                    }
                    if let Some(place) = place(text, phrase, own(at)) {
                        told = true;
                        if let Some(place) = place {
                            links
                                .entry(place.start)
                                .or_insert((place.end, phrase.address.clone()));
                        }
                    }
                }
            }
            known.insert(key, told);
            if told {
                break;
            }
        }
        if !told {
            rest.push(phrase);
        }
    }
    rest
}

/// The words of the content that have these letters. None if a mark of a table or the end of a line
/// parts them, and nothing to do if they lead somewhere already.
fn place(text: &Text, phrase: &Phrase, at: Range<usize>) -> Option<Option<Range<usize>>> {
    let content = text.content;
    let places = &text.letters.places;
    let mut start = places[at.start];
    let mut end = end_of(content, places[at.end - 1]);
    if text.leads(&(start..end)) {
        return Some(None);
    }
    // The signs at both ends of its words, as those of `(info@example.org)`.
    let sign = |c: &char| !c.is_alphanumeric() && !c.is_whitespace() && !"*_\\|<>[]&".contains(*c);
    let words = phrase.words.trim();
    for c in words
        .chars()
        .take_while(sign)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        match content[..start].ends_with(c) {
            true => start -= c.len_utf8(),
            false => break,
        }
    }
    let tail = words.chars().rev().take_while(sign).collect::<Vec<_>>();
    for c in tail.into_iter().rev() {
        match content[end..].starts_with(c) {
            true => end += c.len_utf8(),
            false => break,
        }
    }
    // Marks go around the words, or around none of them.
    for (open, close) in [
        ("<sup>", "</sup>"),
        ("<sub>", "</sub>"),
        ("**", "**"),
        ("*", "*"),
    ] {
        let inner = &content[start..end];
        let odd = match open {
            "*" => (inner.matches('*').count() - 2 * inner.matches("**").count()) % 2,
            "**" => inner.matches(open).count() % 2,
            _ => inner
                .matches(open)
                .count()
                .abs_diff(inner.matches(close).count()),
        };
        if odd > 0 {
            if content[end..].starts_with(close) {
                end += close.len();
            } else if content[..start].ends_with(open) {
                start -= open.len();
            } else {
                return None;
            }
        }
    }
    let inner = &content[start..end];
    let marked = ["](", "<t", "</t", "|", "\n"];
    let even = inner.matches('[').count() == inner.matches(']').count();
    (even && !marked.iter().any(|mark| inner.contains(mark))).then_some(Some(start..end))
}

impl Linked {
    /// Keeps the links of a page whose `text` lacks an address. `linked` gives its `runs` and where
    /// they lead.
    pub fn read(
        &mut self,
        page: usize,
        addresses: &[String],
        text: &str,
        runs: &[TextSpan],
        linked: impl FnOnce(&[TextSpan]) -> Vec<Run>,
    ) {
        if addresses.is_empty() || runs.len() > MAX_RUNS {
            return;
        }
        let ends = text.match_indices("](");
        let shown: HashSet<&str> = ends.filter_map(|(at, _)| address(&text[at..])).collect();
        if !addresses.iter().all(|address| shown.contains(&**address)) {
            self.0.push((page, Page::of(&linked(runs))));
        }
    }

    /// Put the addresses into the text, up to `limit` bytes in all.
    pub fn mark(self, doc: &mut Document, limit: usize) {
        if self.0.is_empty() {
            return;
        }
        let mut blocks: BTreeMap<usize, Vec<&Block>> = BTreeMap::new();
        for block in &doc.blocks {
            let shown = !matches!(block.kind, Kind::Image | Kind::Ocr | Kind::Code);
            if let Source::Page { page } = block.source
                && shown
                && block.reading.is_none()
            {
                blocks.entry(page).or_default().push(block);
            }
        }
        let mut links = Places::new();
        for (page, own) in &self.0 {
            // A paragraph can go on from the page before.
            let before = page.checked_sub(1).and_then(|page| blocks.get(&page));
            let before = before.and_then(|blocks| {
                let last = blocks.iter().rposition(|block| block.kind == Kind::Text)?;
                Some(&blocks[last..=last])
            });
            let mut phrases: Vec<&Phrase> = own.phrases.iter().collect();
            for blocks in [blocks.get(page).map(Vec::as_slice), before]
                .into_iter()
                .flatten()
            {
                if !phrases.is_empty() {
                    let text = Text::of(&doc.content, blocks);
                    column_links(&text, blocks, own, &mut links, &mut phrases);
                    phrases = find(&text, own, phrases, &mut links);
                }
            }
        }
        write(doc, links, limit);
    }
}

/// Whether a word goes on from one of these characters to the other. Chinese and Japanese put no
/// space between two words.
fn goes_on(before: Option<char>, after: Option<char>) -> bool {
    let letter = |c: Option<char>| c.filter(|c| c.is_alphanumeric() && *c < '\u{2e80}');
    letter(before).is_some() && letter(after).is_some()
}

/// Write the links into the content, and move the blocks with it.
fn write(doc: &mut Document, links: Places, limit: usize) {
    if links.is_empty() {
        return;
    }
    let content = std::mem::take(&mut doc.content);
    let mut out = String::with_capacity(content.len() + links.len() * 60);
    // Where each link ends, before and now.
    let mut ends: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    let mut links = links.into_iter().peekable();
    while let Some((start, (mut end, address))) = links.next() {
        // The lines of one phrase have an area each.
        while let Some((_, (last, _))) = links.next_if(|(next, (_, other))| {
            let gap = content.get(end..*next);
            *other == address && gap.is_some_and(|gap| gap.trim_matches(' ').is_empty())
        }) {
            end = last;
        }
        let words = &content[start.min(end)..end];
        let cut = goes_on(content[..start].chars().next_back(), words.chars().next())
            || goes_on(words.chars().next_back(), content[end..].chars().next());
        let address = marks::address(&address).replace('|', "%7C");
        if start < at || cut || out.len() + content.len() - at + address.len() + 4 > limit {
            continue;
        }
        let block = doc.blocks.partition_point(|block| block.end <= start);
        let html = doc.blocks.get(block).is_some_and(|block| {
            matches!(block.kind, Kind::TableRow | Kind::TableHeader | Kind::Table)
                && block.start <= start
                && end <= block.end
                && content[block.start..block.end].starts_with('<')
        });
        if html {
            use doctwill_core::plain::{ANCHOR, LABEL};
            let Some(href) = doctwill_renderers::html_address(&address) else {
                continue;
            };
            let extra = ANCHOR.len() + href.len() + LABEL.len() + 4;
            if out.len() + content.len() - at + extra > limit {
                continue;
            }
            out.push_str(&content[at..start]);
            out.extend([ANCHOR, &href, LABEL, words, "</a>"]);
        } else {
            out.push_str(&content[at..start]);
            out.push_str(&format!("[{words}]({address})"));
        }
        at = end;
        ends.push((end, out.len()));
    }
    out.push_str(&content[at..]);
    // An edge of a block is before or behind all of a link.
    let moved = |edge: usize| match ends.partition_point(|(end, _)| *end <= edge) {
        0 => edge,
        last => ends[last - 1].1 + (edge - ends[last - 1].0),
    };
    for block in &mut doc.blocks {
        (block.start, block.end) = (moved(block.start), moved(block.end));
    }
    doc.content = out;
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Builder, Format};
    use doctwill_pdf::geometry::Rect;
    use std::path::Path;

    /// A run of ten points, each letter five points wide.
    fn run(x: f32, y: f32, text: &str, address: &str) -> Run {
        let span = TextSpan {
            text: text.into(),
            bbox: Rect::new(x, y, 5. * text.len() as f32, 10.),
            font_size: 10.,
            ..Default::default()
        };
        (span, (!address.is_empty()).then(|| address.into()))
    }

    /// The text of a page of these blocks once its links are written.
    fn linked(blocks: &[&str], runs: &[Run]) -> (String, Vec<String>) {
        let path = Path::new("links.pdf");
        let mut out = Builder::new(path, Format::Pdf, &[], Default::default()).unwrap();
        for text in blocks {
            let source = Source::Page { page: 1 };
            out.block(text, Kind::Text, source, None).unwrap();
        }
        let mut found = Linked::default();
        let spans: Vec<TextSpan> = runs.iter().map(|(span, _)| span.clone()).collect();
        let addresses: Vec<String> = runs
            .iter()
            .flat_map(|(_, to)| to.as_deref().map(String::from))
            .collect();
        let text = out.doc.content.clone();
        found.read(1, &addresses, &text, &spans, |_| runs.to_vec());
        found.mark(&mut out.doc, usize::MAX);
        let blocks = out.doc.blocks.iter();
        let blocks = blocks.map(|b| out.doc.content[b.start..b.end].to_owned());
        (out.doc.content.clone(), blocks.collect())
    }

    #[test]
    fn a_link_ends_with_its_line() {
        let to = "https://example.org/a";
        let runs = [run(10., 100., "Harbour", to), run(10., 60., "Fees", to)];
        let (_, blocks) = linked(&["Harbour", "Fees"], &runs);
        let links = [
            "[Harbour](https://example.org/a)",
            "[Fees](https://example.org/a)",
        ];
        assert_eq!(blocks, links);
        // The words of one line with a space between them make one link.
        let runs = [run(10., 100., "Harbour", to), run(48., 100., "fees", to)];
        let (text, _) = linked(&["See Harbour fees here"], &runs);
        assert_eq!(
            text.trim(),
            "See [Harbour fees](https://example.org/a) here"
        );
    }

    #[test]
    fn words_up_the_side_of_the_sheet_get_no_address_of_the_text() {
        let to = "https://example.org/a";
        let mut side = run(590., 300., "Rules of the bay", "");
        side.0.rotation_degrees = 90.;
        let runs = [
            run(10., 100., "Rules", to),
            run(60., 100., "2013", ""),
            side,
        ];
        let (_, blocks) = linked(&["Rules 2013", "Rules of the bay"], &runs);
        assert_eq!(blocks[1], "Rules of the bay");
    }

    #[test]
    fn words_that_lead_somewhere_get_no_second_address() {
        let to = "https://example.org/a";
        let long = "very ".repeat(200);
        for words in ["[PDF] rules", "rules [4]", long.trim()] {
            let text = format!("Read [{words}](https://example.org/a) today | Fees |");
            let runs = [
                run(10., 100., words, to),
                run(9000., 100., "Fees", "https://example.org/b"),
            ];
            let (text, _) = linked(&[&text], &runs);
            assert_eq!(
                text.matches("](https://example.org/a)").count(),
                1,
                "{text}"
            );
            assert!(text.contains("[Fees](https://example.org/b)"), "{text}");
        }
    }
}
