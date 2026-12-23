//! The numbers of a list where a viewer of Markdown would show others.
//!
//! It takes the number of the first item and counts on from there, whatever the items below say: `1.`,
//! `2.` and `5.` are shown as 1, 2 and 3. A number that does not follow from the one before it gets a
//! backslash and a paragraph of its own, `5\. five`, and the list goes on behind it. A search gets the
//! text as it was.
use doctwill_core::{Document, Format, Kind};

/// Gives each number a backslash that a viewer would show as another one.
pub fn mark(doc: &mut Document, limit: usize) {
    // These are the files' own text, and a person who writes Markdown writes `1.` before each item.
    if matches!(
        doc.metadata.format,
        Format::Md | Format::Txt | Format::Json | Format::Jsonl
    ) || !possible(&doc.content)
    {
        return;
    }
    let (edits, changed) = edits(doc);
    if edits.is_empty() || doc.content.len() + edits.len() > limit {
        return;
    }
    for at in changed {
        let block = &doc.blocks[at];
        let text = &doc.content[block.start..block.end];
        doc.unescaped.entry(at).or_insert_with(|| text.to_owned());
    }
    for block in &mut doc.blocks {
        block.start += edits.partition_point(|edit| edit.0 <= block.start);
        block.end += edits.partition_point(|edit| edit.0 < block.end);
    }
    let content = std::mem::take(&mut doc.content);
    doc.content.reserve(content.len() + edits.len());
    let mut from = 0;
    for (at, sign) in edits {
        doc.content.push_str(&content[from..at]);
        doc.content.push(sign);
        from = at;
    }
    doc.content.push_str(&content[from..]);
}

/// Whether a number can be wrong, by the first signs of each line. Few documents have one.
fn possible(content: &str) -> bool {
    if !numbered(content.as_bytes()) {
        return false;
    }
    let mut open: Vec<Item> = Vec::new();
    let (mut apart, mut start) = (true, 0);
    for end in memchr::memchr_iter(b'\n', content.as_bytes()).chain([content.len()]) {
        let line = &content[std::mem::replace(&mut start, end + 1)..end];
        let (length, column) = blanks(line, 0);
        let words = line[length..].trim_ascii_end();
        if words.is_empty() {
            apart = true;
            continue;
        }
        let apart = std::mem::take(&mut apart);
        let depth = open.iter().take_while(|i| column >= i.text).count();
        let base = depth.checked_sub(1).map_or(0, |at| open[at].text);
        let item = Marker::read(words, column)
            .filter(|_| column < base + 4)
            .filter(|item| apart || !open.is_empty() || item.first());
        let Some(item) = item else {
            if apart {
                open.truncate(depth);
            }
            continue;
        };
        let next = open.get(depth).filter(|open| open.sign == item.sign);
        let right = match next {
            _ if item.digits.is_empty() => true,
            Some(open) => item.digits == (open.shown + 1).to_string(),
            None if depth > 0 && !apart => item.digits == "1",
            None => item.digits == "0" || !item.digits.starts_with('0'),
        };
        if !right {
            return true;
        }
        open.truncate(depth);
        item.open(&mut open);
    }
    false
}

/// Whether an item with a number stands in the text.
fn numbered(content: &[u8]) -> bool {
    let ends = memchr::memchr_iter(b'\n', content);
    std::iter::once(0).chain(ends.map(|end| end + 1)).any(|at| {
        let mut rest = &content[at..];
        while let [b' ' | b'\t' | b'-' | b'*' | b'+', behind @ ..] = rest {
            rest = behind;
        }
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        digits > 0
            && matches!(
                rest[digits..],
                [b'.' | b')'] | [b'.' | b')', b' ' | b'\t' | b'\r' | b'\n', ..]
            )
    })
}

/// Where a line break or a backslash goes, and the blocks that hold one.
type Edits = (Vec<(usize, char)>, Vec<usize>);

/// Reads the lines as a viewer does.
fn edits(doc: &Document) -> Edits {
    let (mut edits, mut changed) = (Vec::new(), Vec::new());
    let mut open: Vec<Item> = Vec::new();
    // Whether the line above is one of a paragraph, and whether that was an item.
    let (mut paragraph, mut freed) = (false, false);
    let mut fence = None;
    let mut lines = Lines::new(doc);
    while let Some(line) = lines.next() {
        if let Some((sign, length)) = fence {
            let run = same(line.words, sign);
            if run >= length && line.words[run..].trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if line.apart {
            (paragraph, freed) = (false, false);
        }
        let depth = open.iter().take_while(|i| line.column >= i.text).count();
        let base = depth.checked_sub(1).map_or(0, |at| open[at].text);
        if line.breaks() {
            fence = line.fence();
            open.truncate(depth);
            (paragraph, freed) = (false, false);
            continue;
        }
        let below = paragraph && depth == open.len();
        // Inside an item each line is one of the file, unless the writer broke a longer one.
        let nested = depth > 0 && !line.broken;
        let item = Marker::read(line.words, line.column)
            .filter(|_| line.column < base + 4)
            .filter(|item| !below || freed || nested || item.first());
        let Some(item) = item else {
            if !paragraph {
                open.truncate(depth);
                paragraph = true;
            }
            continue;
        };
        let above = !line.apart && below && !item.first();
        let sign = line.at + item.digits.len();
        let next = open.get(depth).filter(|open| open.sign == item.sign);
        let next = next.map(|open| open.shown + 1);
        let shown = next.or_else(|| item.digits.parse().ok()).unwrap_or(0);
        let right = item.digits.is_empty() || item.digits == shown.to_string();
        open.truncate(depth);
        if above {
            edits.push((line.start, '\n'));
            changed.push(line.block);
        }
        if right || holds(lines.clone(), item.text, base) {
            let at = open.len();
            let rest = item.open(&mut open);
            open[at].shown = shown;
            (paragraph, freed) = (!rest.is_empty(), false);
            continue;
        }
        if !line.apart && !above {
            edits.push((line.start, '\n'));
        }
        edits.push((sign, '\\'));
        changed.push(line.block);
        (paragraph, freed) = (true, true);
    }
    changed.dedup();
    (edits, changed)
}

/// Nobody writes more items into one line.
const DEEP: usize = 64;

/// An open item.
struct Item {
    /// The column at which its text begins. A line that begins there or behind it belongs to it.
    text: usize,
    /// The bullet, or the sign behind the number. Another one begins another list.
    sign: u8,
    shown: u64,
}

/// What stands in front of the text of an item.
struct Marker<'t> {
    digits: &'t str,
    sign: u8,
    text: usize,
    rest: &'t str,
    empty: bool,
}

impl<'t> Marker<'t> {
    fn read(words: &'t str, column: usize) -> Option<Self> {
        let count = words.bytes().take_while(u8::is_ascii_digit).count();
        let sign = *words.as_bytes().get(count)?;
        let known = match count {
            0 => matches!(sign, b'-' | b'*' | b'+'),
            1..=9 => matches!(sign, b'.' | b')'),
            _ => false,
        };
        if !known {
            return None;
        }
        let behind = &words[count + 1..];
        let end = column + count + 1;
        let (length, next) = blanks(behind, end);
        let rest = &behind[length..];
        let empty = rest.is_empty();
        if length == 0 && !empty {
            return None;
        }
        // More blanks are those of code.
        let text = match empty || next - end > 4 {
            true => end + 1,
            false => next,
        };
        let digits = &words[..count];
        Some(Self {
            digits,
            sign,
            text,
            rest,
            empty,
        })
    }

    /// Whether it begins a list right below the line of a paragraph.
    fn first(&self) -> bool {
        self.digits.is_empty() || self.digits == "1" && !self.empty
    }

    /// Opens it and those that its text begins with, `- 1. one`, and gives the text behind them.
    fn open(self, open: &mut Vec<Item>) -> &'t str {
        let mut item = self;
        loop {
            open.push(Item {
                text: item.text,
                sign: item.sign,
                shown: item.digits.parse().unwrap_or(0),
            });
            match Self::read(item.rest, item.text).filter(|_| open.len() < DEEP) {
                Some(more) => item = more,
                None => return item.rest,
            }
        }
    }
}

/// Whether an item holds lines that would be code, or a part of its first line, without it.
fn holds(lines: Lines, text: usize, base: usize) -> bool {
    for line in lines {
        let begins = line.apart || line.breaks() || Marker::read(line.words, line.column).is_some();
        if line.column < text {
            if begins {
                return false;
            }
        } else if begins && line.column >= base + 4 {
            return true;
        }
        if line.fence().is_some() {
            return false;
        }
    }
    false
}

/// The bytes of the blanks at the start of a text, and the column behind them.
fn blanks(text: &str, mut column: usize) -> (usize, usize) {
    let mut length = 0;
    for b in text.bytes() {
        match b {
            b' ' => column += 1,
            b'\t' => column += 4 - column % 4,
            _ => break,
        }
        length += 1;
    }
    (length, column)
}

/// How often a text begins with this sign.
fn same(text: &str, sign: u8) -> usize {
    text.bytes().take_while(|b| *b == sign).count()
}

/// A line that is not blank.
struct Line<'d> {
    block: usize,
    /// Where it begins in the content, and where its first word does.
    start: usize,
    at: usize,
    column: usize,
    words: &'d str,
    /// A blank line stands above it.
    apart: bool,
    /// The line above goes on in this one: it ends with a hyphen, or with the mark that breaks a line
    /// of a paragraph.
    broken: bool,
    /// A heading, a table, a picture or a comment.
    other: bool,
}

impl Line<'_> {
    fn fence(&self) -> Option<(u8, usize)> {
        let sign = *self.words.as_bytes().first()?;
        let length = same(self.words, sign);
        (!self.other && matches!(sign, b'`' | b'~') && length > 2).then_some((sign, length))
    }

    /// Whether it ends a paragraph and is none itself.
    fn breaks(&self) -> bool {
        let drawn = |sign: u8| {
            matches!(sign, b'-' | b'*' | b'_')
                && self.words.bytes().filter(|b| *b == sign).count() > 2
                && self.words.bytes().all(|b| b == sign || b == b' ')
        };
        self.other
            || self.words.starts_with('>')
            || self.words.starts_with("<!--")
            || self.fence().is_some()
            || self.words.bytes().next().is_some_and(drawn)
    }
}

/// The lines of the text, and one for each block of another kind and for what stands between them.
#[derive(Clone)]
struct Lines<'d> {
    doc: &'d Document,
    block: usize,
    at: usize,
    apart: bool,
    broken: bool,
}

impl<'d> Lines<'d> {
    fn new(doc: &'d Document) -> Self {
        Self {
            doc,
            block: 0,
            at: 0,
            apart: true,
            broken: false,
        }
    }

    fn line(&mut self, start: usize, text: &'d str, other: bool) -> Line<'d> {
        let (length, column) = blanks(text, 0);
        Line {
            block: self.block,
            start,
            at: start + length,
            column,
            words: text[length..].trim_end(),
            apart: std::mem::take(&mut self.apart),
            broken: std::mem::replace(
                &mut self.broken,
                text.ends_with("  ") || text.trim_ascii_end().ends_with(['\\', '-', '–']),
            ),
            other,
        }
    }
}

impl<'d> Iterator for Lines<'d> {
    type Item = Line<'d>;

    fn next(&mut self) -> Option<Line<'d>> {
        let content = &self.doc.content;
        loop {
            let block = self.doc.blocks.get(self.block)?;
            if self.at < block.start {
                let between = content.get(self.at..block.start)?;
                self.at = block.start;
                if !between.trim().is_empty() {
                    self.apart = true;
                    let line = self.line(block.start, "", true);
                    self.apart = true;
                    return Some(line);
                }
                self.apart |= between.matches('\n').nth(1).is_some();
            }
            if self.at >= block.end {
                self.block += 1;
                continue;
            }
            let rest = content.get(self.at..block.end)?;
            let start = self.at;
            if block.kind != Kind::Text {
                let first = rest.split('\n').next().unwrap_or_default();
                let line = self.line(start, first, true);
                self.at = block.end;
                self.block += 1;
                return Some(line);
            }
            let end = memchr::memchr(b'\n', rest.as_bytes()).unwrap_or(rest.len());
            self.at = (start + end + 1).min(block.end);
            if rest[..end].trim().is_empty() {
                self.apart = true;
                continue;
            }
            return Some(self.line(start, &rest[..end], false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Builder, Limits, Source};

    fn document(blocks: &[&str], format: Format) -> Document {
        let path = std::path::Path::new("a.docx");
        let mut out = Builder::new(path, format, &[], Limits::default()).unwrap();
        for text in blocks {
            let (kind, level) = match text.as_bytes()[0] {
                b'#' => (Kind::Heading, Some(1)),
                b'|' => (Kind::Table, None),
                _ => (Kind::Text, None),
            };
            out.block(text, kind, Source::Document, level).unwrap();
        }
        out.doc
    }

    /// The Markdown of a document with these blocks, and what a search gets of it.
    fn read(blocks: &[&str], format: Format) -> (String, String) {
        let mut doc = document(blocks, format);
        mark(&mut doc, usize::MAX);
        let plain = (0..blocks.len()).map(|at| doc.plain_text(at).unwrap());
        let plain = plain.collect::<Vec<_>>().join("\n\n");
        let texts = doc.blocks.iter().map(|b| doc.block_text(b).unwrap());
        assert_eq!(texts.collect::<Vec<_>>().join("\n\n"), doc.content);
        (doc.content, plain)
    }

    fn markdown(blocks: &[&str]) -> String {
        let (markdown, plain) = read(blocks, Format::Docx);
        assert_eq!(plain, blocks.join("\n\n"));
        markdown
    }

    #[test]
    fn a_number_that_does_not_follow_gets_a_backslash() {
        for (blocks, wanted) in [
            (
                &["1. one", "2. two", "5. five", "6. six"][..],
                "1. one\n\n2. two\n\n5\\. five\n\n6. six",
            ),
            (
                &["1. one\n2. two\n5. five\n6. six\n9. nine\n12. twelve"],
                "1. one\n2. two\n\n5\\. five\n\n6. six\n\n9\\. nine\n\n12. twelve",
            ),
            // A list that begins again.
            (
                &["1) a\n2) b", "1) c\n2) d"],
                "1) a\n2) b\n\n1\\) c\n\n2) d",
            ),
            (&["01. a\n02. b"], "01\\. a\n\n02\\. b"),
            (&["007) a"], "007\\) a"),
            (
                &["3. a\n1. b\n- c\n4. d\n2. e\n1. f"],
                "3. a\n\n1\\. b\n- c\n4. d\n\n2\\. e\n1. f",
            ),
            (
                &["- 1. a\n  2. b\n  4. d\n- e"],
                "- 1. a\n  2. b\n\n  4\\. d\n- e",
            ),
            (
                &["1. a\n   1. x\n   4. y\n2. b"],
                "1. a\n   1. x\n\n   4\\. y\n2. b",
            ),
            // A list inside an item that begins with another number.
            (
                &["1. a\n   3. c\n   4. d\n2. b"],
                "1. a\n\n   3. c\n   4. d\n2. b",
            ),
            (
                &["1. a\n3. c\ngoes on\n   here\n4. d"],
                "1. a\n\n3\\. c\ngoes on\n   here\n\n4. d",
            ),
        ] {
            assert_eq!(markdown(blocks), wanted);
        }
    }

    #[test]
    fn a_number_that_a_viewer_shows_stays() {
        for blocks in [
            &["1. one", "2. two", "3. three"][..],
            &["7. seven\n8. eight"],
            &["0. zero\n1. one"],
            // Something else ends the list.
            &["1. one", "And so on.", "5. five"],
            &["1. one", "# Five", "5. five"],
            &["1. one", "| a |\n| --- |", "5. five"],
            &["1. one\n2) two\n- three\n4. four"],
            &["1. one\n- a\n- b\n2. two"],
            // The next line of a paragraph begins no list with such a number.
            &["As we saw in part\n5. of the book\n7. and later"],
            &["1. one", "5\\. five", "7. seven"],
            &[
                "1. In part  \n   5. of the book  \n   7. and later",
                "2. two",
            ],
            &["1. J Biol Chem 275(6):4199-\n   204. PMID: 5\n2. two"],
            &["```\n1. one\n5. five\n```", "2. two"],
            // Below it stands what would be code.
            &["1.  one\n5.  five\n    - a\n    - b"],
            &["1.  one\n5.  five", "    More of it"],
        ] {
            assert_eq!(markdown(blocks), blocks.join("\n\n"));
        }
        let own = ["1. one\n1. two\n1. three"];
        assert_eq!(read(&own, Format::Md).0, own[0]);
    }

    #[test]
    fn the_quick_look_misses_nothing() {
        const LINES: [&str; 12] = [
            "1. a", "2. b", "3. c", "1) d", "2) e", "- f", "- 1. g", "* 2. h", "01. i", "4.",
            "words", "",
        ];
        let mut state = 7_u64;
        let mut lot = |count: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) as usize % count
        };
        let (mut wrong, mut suspected) = (0, 0);
        for _ in 0..50_000 {
            let lines =
                (0..2 + lot(7)).map(|_| " ".repeat([0, 0, 2, 3, 6][lot(5)]) + LINES[lot(12)]);
            let text = lines.collect::<Vec<_>>().join("\n");
            let blocks: Vec<_> = text
                .split("\n\n")
                .filter(|t| !t.trim().is_empty())
                .collect();
            let doc = document(&blocks, Format::Docx);
            let changes = !edits(&doc).0.is_empty();
            assert!(!changes || possible(&doc.content), "{:?}", doc.content);
            wrong += usize::from(changes);
            suspected += usize::from(possible(&doc.content));
        }
        assert!(
            wrong > 10_000 && suspected < wrong * 2,
            "{wrong} {suspected}"
        );
    }

    #[test]
    fn a_file_cannot_make_it_slow() {
        let time = |of: &dyn Fn(usize) -> Document| {
            let docs = [2_500, 10_000].map(|count| (count, of(count)));
            let growth = crate::effort::growth(2_500, |count| {
                let doc = &docs.iter().find(|(of, _)| *of == count).unwrap().1;
                possible(&doc.content);
                edits(doc);
            });
            assert!(growth < 10.0, "{growth} {:?}", &docs[0].1.content[..40]);
        };
        for line in [
            "1. a\n",
            "9. a\n   more\n",
            "9. a\nmore\n",
            "- 1. a\n  3. b\n",
            "1. a\n5. b\n   1. c\n   4. d\n",
            "1. - 1. - 1. - 7. a\n",
            "1. ",
        ] {
            time(&|count| document(&[line.repeat(count).trim_end()], Format::Docx));
            time(&|count| document(&vec![line.trim_end(); count], Format::Docx));
        }
        // Each item holds all that come behind it.
        let deep = |count: usize| {
            let front = |n| "   ".repeat(n % 200);
            let lines = (0..count / 5).map(|n| format!("{0}1. a\n{0}5. a\n", front(n)));
            document(&[lines.collect::<String>().trim_end()], Format::Docx)
        };
        time(&deep);
    }
}
