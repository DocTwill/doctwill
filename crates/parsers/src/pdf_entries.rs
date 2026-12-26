//! What stands between the entries of contents. The title of a part is a heading where its part begins.
//! In the contents it is a line, as the entries around it are. A line that ends with a number between
//! those of the entries around it is an entry as well.
use super::{contents::Order, gaps};
use doctwill_core::{Document, Kind, parts};
use doctwill_pdf::pipeline::converters::{number, written};
use std::{
    collections::{BTreeMap, HashSet},
    ops::{Range, RangeInclusive},
};

/// So many lines above an entry can be the titles of its part, of its chapter and of its section.
const TITLES: usize = 3;
/// So many lines between two entries can be entries too.
const LINES: usize = 8;
/// The most letters of such a line, in bytes.
const LINE: usize = 300;

/// What the contents on a page say of the text behind them.
#[derive(Default)]
pub(super) struct Contents {
    /// The lines that are titles of parts or entries, and no titles of the text.
    pub lines: HashSet<usize>,
    /// The words of the entries and the numbers of their pages.
    pub entries: Vec<(String, u32)>,
}

/// Mends the contents of a page. The lines of it that were headings are in bold type now. The name of a list
/// stays what it is.
pub(super) fn settle(
    doc: &mut Document,
    blocks: Range<usize>,
    pages: &dyn Fn() -> usize,
) -> Contents {
    let from = doc.blocks.get(blocks.start).map(|block| block.start);
    let view = from.map_or("", |from| &doc.content[from..]);
    // In an explicitly titled list even all the leaders can be short.
    let no_tabs = !view.contains('\t');
    let weak = || (view.contains("...") || view.contains("_____")) && gaps::named(view);
    if no_tabs && !weak() {
        return Contents::default();
    }
    let text = |i: usize| doc.block_text(&doc.blocks[i]).unwrap_or_default();
    let (mut order, mut entries) = (Order::default(), Vec::new());
    let mut lines = BTreeMap::new();
    for i in blocks.clone() {
        let page = if no_tabs {
            let Some((title, label)) = marked(text(i)) else {
                continue;
            };
            let page = number(label);
            if page.is_some() {
                lines.insert(i, format!("{title}\t{label}"));
            }
            page
        } else if written(text(i)) {
            text(i).rsplit_once('\t').and_then(|(_, page)| number(page))
        } else {
            None
        };
        if let Some((part, value)) = page {
            let beside = entries.last().is_none_or(|(last, _)| last + 1 == i);
            order.add(part, value, !beside);
            entries.push((i, value));
        }
    }
    let page = gaps::Page::new(view, pages, &[]);
    let contents = order.again * 2 <= order.values && page.lists(&order);
    // An excerpt can point beyond its last page. Even then, several rising
    // entries with tabs can confirm a leader between them. They cannot
    // promote headings or turn plain numbers into page references.
    let anchors = order.again + order.falls == 0 && order.different >= 3;
    if !anchors && (!contents || no_tabs) {
        return Contents::default();
    }
    // The final entry can point to a separate sheet without a page number.
    if anchors
        && let [.., (previous, _), (last, _)] = &entries[..]
        && previous + 1 == *last
        && last + 2 == blocks.end
        && let Some((title, label)) = marked(text(last + 1)).filter(|(_, s)| number(s).is_none())
    {
        lines.insert(last + 1, format!("{title}\t{label}"));
    }
    for pair in entries.clone().windows(2) {
        let [(last, before), (next, value)] = [pair[0], pair[1]];
        if !contents && next > last + 2 {
            continue;
        }
        let (Some(mut low), Some(high)) = (before, value) else {
            continue;
        };
        for i in (last + 1..next).filter(|_| next - last <= LINES + 1) {
            let words = text(i);
            let leaders = marked(words);
            if (contents || leaders.is_some())
                && let Some((line, value)) = entry(words, low..=high)
            {
                low = value;
                lines.insert(i, line);
                entries.push((i, Some(value)));
            } else if low < high
                && let Some((title, label)) = leaders.filter(|(_, label)| number(label).is_none())
            {
                lines.insert(i, format!("{title}\t{label}"));
            }
        }
    }
    if !contents {
        write(doc, &lines);
        return Contents::default();
    }
    for &(i, _) in &entries {
        if !lines.contains_key(&i)
            && let Some(line) = signed(text(i))
        {
            lines.insert(i, line);
        }
    }
    entries.sort_unstable();
    let named = |i: usize| gaps::name(text(i));
    let bold = |text: &str| text.starts_with("**") && text.ends_with("**");
    let title = |i: &usize| {
        let title = doc.blocks[*i].kind == Kind::Heading || bold(text(*i));
        title && !named(*i) && !lines.contains_key(i)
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
            // No other line there is a title of the text either: "21. **The Mill**".
            let line = |i: &usize| doc.blocks[*i].kind == Kind::Text && !named(*i);
            parts.extend((last + 1..next).filter(line));
        }
    }
    for &i in parts
        .iter()
        .filter(|i| doc.blocks[**i].kind == Kind::Heading)
    {
        let words = text(i).trim_start_matches(['#', ' ']);
        let sign = if words.contains('*') { "" } else { "**" };
        lines.insert(i, [sign, words, sign].concat());
    }
    parts.extend(lines.keys());
    let entries = entries.into_iter().filter_map(|(i, page)| {
        let line = lines.get(&i).map_or_else(|| text(i), String::as_str);
        Some((line.rsplit_once('\t')?.0.replace("**", ""), page?))
    });
    let entries = entries.collect();
    write(doc, &lines);
    Contents {
        lines: parts,
        entries,
    }
}

/// A short leader before a page number, or a long dotted leader before a
/// short label in place of a number. Preserve ellipses in running text and
/// lines to write on outside a sequence of entries.
fn marked(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start_matches('#').trim();
    if text.len() > LINE || text.contains(['\n', '\t', '|']) {
        return None;
    }
    let at = text.find("...").or_else(|| text.find("_____"))?;
    let title = text[..at].trim_end();
    let rest = text[at..].trim_start_matches(['.', '_']);
    let label = rest.trim();
    if !title.contains(char::is_alphabetic) || title.ends_with([':', '：']) || label.is_empty() {
        return None;
    }
    let dots = text[at..].starts_with(".....");
    let words = label.split_whitespace().count();
    let named = dots
        && (1..=3).contains(&words)
        && label
            .chars()
            .all(|c| c.is_alphabetic() || c.is_whitespace());
    (named || number(label).is_some()).then_some((title, label))
}

/// An entry whose number stands only a blank or a few points behind its title, as it is written, and
/// that number if it is one of `pages`. "Chapter 1" has none, and neither has an entry with several.
fn entry(text: &str, pages: RangeInclusive<u32>) -> Option<(String, u32)> {
    let text = text.trim_start_matches('#').trim();
    let digits = |c: char| c.is_ascii_digit();
    let (_, last) = text.rsplit_once(char::is_whitespace)?;
    let page = last.trim_matches('*');
    if text.len() > LINE || text.contains(['\n', '\t']) || !page.chars().all(digits) {
        return None;
    }
    let value = page.parse().ok().filter(|page| pages.contains(page))?;
    let before = &text[..text.len() - last.len()];
    let mut title = before.trim_end_matches([' ', '.', '…', '·', '_']);
    // The point of "e. V." and "U.S." is none of the leaders.
    if title
        .rsplit(' ')
        .next()
        .is_some_and(|word| word.contains('.'))
    {
        title = &before[..title.len() + usize::from(before[title.len()..].starts_with('.'))];
    }
    let mut words = title.split_whitespace();
    let word = words.clone().next_back()?.trim_matches('*');
    let several = words.any(|word| word.parse().is_ok_and(|page| pages.contains(&page)));
    let row = title.contains("...") || title.ends_with([',', ';', '+', '&', '-', '–', '/']);
    if several || row || parts::names(word) || !title.contains(char::is_alphabetic) {
        return None;
    }
    Some((format!("{title}\t{last}"), value))
}

/// An entry whose leaders began the bold type of its number, `**The** *Mill***⇥7**`: the signs open it
/// right before the number.
fn signed(text: &str) -> Option<String> {
    let (title, page) = text.rsplit_once('\t')?;
    let signs = &page[page.trim_end_matches('*').len()..];
    let before = title.strip_suffix(signs)?;
    let open = !signs.is_empty() && !page.starts_with('*') && before.ends_with('*');
    open.then(|| format!("{before}\t{signs}{page}"))
}

/// Write some blocks as other lines, and move the blocks behind them to match.
fn write(doc: &mut Document, lines: &BTreeMap<usize, String>) {
    let Some((&first, _)) = lines.first_key_value() else {
        return;
    };
    let from = doc.blocks[first].start;
    let old = doc.content.split_off(from);
    // Where the text that is still to be copied begins, and how much shorter it is so far.
    let (mut at, mut less) = (from, 0isize);
    for (i, block) in doc.blocks.iter_mut().enumerate().skip(first) {
        let (start, end) = (block.start, block.end);
        block.start = start.saturating_add_signed(-less);
        if let Some(line) = lines.get(&i) {
            doc.content.push_str(&old[at - from..start - from]);
            doc.content.push_str(line);
            less += (end - start) as isize - line.len() as isize;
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
        let mut parts: Vec<usize> = parts.lines.into_iter().collect();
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
            "4. **The Weir**",
            "The Bridge\t31",
            "## Notes",
            "The miller has no notes.",
        ];
        let (texts, parts) = lines(&blocks);
        let mut want = blocks;
        (want[1], want[3], want[4]) = ("**Part I**", "**Part II**", "*The River*");
        assert_eq!(texts, want);
        assert_eq!(parts, [1, 3, 4, 7, 8]);
    }

    #[test]
    fn the_signs_of_bold_type_stand_at_the_words() {
        let blocks = [
            "# Contents",
            "**The** ***Mill*****\t7**",
            "**The Flood\t9**",
            "**The Dam**\t**12**",
            "***Boats*** *and Bridges\t14*",
        ];
        let mut want = blocks;
        want[1] = "**The** ***Mill***\t**7**";
        assert_eq!(lines(&blocks).0, want);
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
            assert!(parts.iter().all(|&i| blocks[i] == "d"), "{blocks:?}");
        }
    }

    #[test]
    fn a_line_with_a_number_between_two_pages_is_an_entry() {
        let blocks = [
            "# Contents",
            "The Mill\t4",
            "## 2 The River and its Bridges after the Flood 9",
            "**The Boats of the Miller .. 12**",
            "The Dam *(old)* **12**",
            "The Friends of the Mill e.V. . 14",
            "The Flood\t19",
            "Chapter 20",
            "The Nets\t21",
            // Two entries, an index and a year.
            "The Roof 22 The Barn 23",
            "Miller, Jane.....187, 23",
            "The Harvest of 1920",
            "The Bread\t25",
        ];
        let (texts, parts) = lines(&blocks);
        let mut want = blocks;
        want[2] = "2 The River and its Bridges after the Flood\t9";
        want[3] = "**The Boats of the Miller\t12**";
        want[4] = "The Dam *(old)*\t**12**";
        want[5] = "The Friends of the Mill e.V.\t14";
        assert_eq!(texts, want);
        // The others are no titles of the text either.
        assert_eq!(parts, [2, 3, 4, 5, 7, 9, 10, 11]);
    }
}
