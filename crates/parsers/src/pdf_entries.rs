//! The titles of parts that stand between the entries of contents. Such a title is a heading where its
//! part begins. In the contents it is a line, as the entries around it are.
use super::{contents::Order, gaps};
use doctwill_core::{Document, Kind};
use doctwill_pdf::pipeline::converters::{number, written};
use std::{collections::HashSet, ops::Range};

/// So many lines above an entry can be the titles of its part, of its chapter and of its section.
const TITLES: usize = 3;

/// The lines of a page that are the titles of parts in its contents. Those that were headings are in
/// bold type now. The name of a list stays what it is.
pub(super) fn settle(
    doc: &mut Document,
    blocks: Range<usize>,
    pages: &dyn Fn() -> usize,
) -> HashSet<usize> {
    let from = doc.blocks.get(blocks.start).map(|block| block.start);
    let view = from.map_or("", |from| &doc.content[from..]);
    // Every entry has a tab.
    if !view.contains('\t') {
        return HashSet::new();
    }
    let text = |i: usize| doc.block_text(&doc.blocks[i]).unwrap_or_default();
    let (mut order, mut entries) = (Order::default(), Vec::new());
    for i in blocks.clone().filter(|i| written(text(*i))) {
        let page = text(i).rsplit_once('\t').and_then(|(_, page)| number(page));
        if let Some((part, value)) = page {
            let beside = entries.last().is_none_or(|(last, _)| last + 1 == i);
            order.add(part, value, !beside);
            entries.push((i, value));
        }
    }
    let page = gaps::Page::new(view, pages, &[]);
    if order.again * 2 > order.values || !page.lists(&order) {
        return HashSet::new();
    }
    let named = |i: usize| gaps::name(text(i));
    let bold = |text: &str| text.starts_with("**") && text.ends_with("**");
    let title = |i: &usize| {
        let title = doc.blocks[*i].kind == Kind::Heading || bold(text(*i));
        title && !named(*i)
    };
    // How many titles stand right above an entry.
    let above = |from: usize, entry: usize| {
        let lines = (from..entry).rev().take(TITLES);
        lines.take_while(title).count()
    };
    let mut parts = HashSet::new();
    // Those above the first entry stand below the name of the contents.
    let first = entries[0].0;
    let top = first - above(blocks.start, first);
    if top > blocks.start && named(top - 1) {
        parts.extend(top..first);
    }
    for pair in entries.windows(2) {
        let [(last, before), (next, value)] = [pair[0], pair[1]];
        // Where the numbers begin again, the title above them names a list of its own.
        let falls = before
            .zip(value)
            .is_some_and(|(before, value)| value < before);
        if !falls && next - last <= TITLES + 1 {
            parts.extend(next - above(last + 1, next)..next);
        }
    }
    let mut titles: Vec<usize> = parts.iter().copied().collect();
    titles.retain(|&i| doc.blocks[i].kind == Kind::Heading);
    titles.sort_unstable();
    plain(doc, &titles);
    parts
}

/// Write some headings as lines in bold type, and move the blocks behind them to match.
fn plain(doc: &mut Document, titles: &[usize]) {
    let Some(&first) = titles.first() else {
        return;
    };
    let from = doc.blocks[first].start;
    let old = doc.content.split_off(from);
    let mut titles = titles.iter().peekable();
    // Where the text that is still to be copied begins, and how much shorter it is so far.
    let (mut at, mut less) = (from, 0isize);
    for (i, block) in doc.blocks.iter_mut().enumerate().skip(first) {
        let (start, end) = (block.start, block.end);
        block.start = start.saturating_add_signed(-less);
        if titles.next_if(|title| **title == i).is_some() {
            doc.content.push_str(&old[at - from..start - from]);
            let words = old[start - from..end - from].trim_start_matches(['#', ' ']);
            let sign = if words.contains('*') { "" } else { "**" };
            let line = [sign, words, sign].concat();
            less += (end - start) as isize - line.len() as isize;
            doc.content.push_str(&line);
            at = end;
            (block.kind, block.level) = (Kind::Text, None);
        }
        block.end = end.saturating_add_signed(-less);
    }
    doc.content.push_str(&old[at - from..]);
}

#[cfg(test)]
mod tests {
    use super::settle;
    use doctwill_core::{Builder, Format, Kind, Limits, Source};
    use std::path::Path;

    fn lines(blocks: &[&str]) -> (Vec<String>, Vec<usize>) {
        let mut out = Builder::new(Path::new(""), Format::Pdf, &[], Limits::default()).unwrap();
        for text in blocks {
            let depth = text.bytes().take_while(|b| *b == b'#').count() as u8;
            let kind = if depth > 0 { Kind::Heading } else { Kind::Text };
            let level = (depth > 0).then_some(depth);
            out.block(text, kind, Source::Page { page: 1 }, level)
                .unwrap();
        }
        let parts = settle(&mut out.doc, 0..blocks.len(), &|| 400);
        let texts = out
            .doc
            .blocks
            .iter()
            .map(|b| out.doc.block_text(b).unwrap().to_owned());
        let mut parts: Vec<usize> = parts.into_iter().collect();
        parts.sort_unstable();
        (texts.collect(), parts)
    }

    #[test]
    fn a_title_of_a_part_between_entries_is_a_line() {
        let blocks = [
            "# Contents",
            "## Part I",
            "The Mill\t4",
            "## Part II",
            "### *The River*",
            "The Flood\t19",
            "The Boats\t23",
            "**Part III**",
            "The Bridge\t31",
            "## Notes",
            "The miller has no notes.",
        ];
        let (texts, parts) = lines(&blocks);
        let mut want = blocks;
        (want[1], want[3], want[4]) = ("**Part I**", "**Part II**", "*The River*");
        assert_eq!(texts, want);
        assert_eq!(parts, [1, 3, 4, 7]);
    }

    #[test]
    fn a_heading_between_other_lines_stays() {
        // The numbers begin again below the name of the next list.
        let lists = [
            "# Contents",
            "Mill\t4",
            "Flood\t9",
            "## Plates",
            "Dam\t3",
            "Boat\t8",
        ];
        // Prices rise and fall.
        let prices = [
            "Red\t40", "## White", "Dry\t35", "Old\t90", "## Sweet", "Port\t20",
        ];
        // Two entries are no contents.
        let two = ["# Contents", "Mill\t4", "## Part II", "Flood\t9"];
        // A text stands below them.
        let text = [
            "# Contents",
            "## Rules",
            "Mind the dam.",
            "A\t1",
            "B\t2",
            "## C",
            "d",
            "D\t4",
        ];
        for blocks in [&lists[..], &prices, &two, &text] {
            let (texts, parts) = lines(blocks);
            assert_eq!(texts, blocks);
            assert!(parts.is_empty(), "{blocks:?}");
        }
    }
}
