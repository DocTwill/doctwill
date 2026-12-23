//! The entries of a table of contents among the printed lines of a page.
use super::{
    clean_key,
    compose::{Part, displayed},
    paint::{Cell, Piece, Row},
};
use doctwill_pdf::pipeline::converters as contents;
pub(super) use doctwill_pdf::pipeline::converters::{unled, written};

/// Letters of a paragraph that tell its place in another view of its page.
const PLACED: usize = 12;
/// Letters of a label before the title of an entry, such as "SECTION 1.".
pub(super) const LABEL: usize = 24;
/// The lines that an entry can have, the one with the number of its page included.
const LINES: usize = 4;
/// Lines above and below a line that show how far the entries stand from each other.
const NEAR: usize = 12;

/// Whether a line ends with leaders and the number of a page.
pub(super) fn entry(pieces: &[&Piece]) -> bool {
    let bits = || pieces.iter().flat_map(|p| &p.bits);
    // Most lines end with a word.
    let last = bits().last();
    last.is_some_and(|b| contents::leaders(b.text.trim(), true).1)
        && bits()
            .fold((false, false), |row, b| {
                contents::leaders(b.text.trim(), row.0)
            })
            .1
}

/// The entries of a line that holds those of two columns, side by side. Another line stays whole.
pub(super) fn split<'a, 'b>(mut pieces: Vec<&'b Piece<'a>>) -> Vec<Vec<&'b Piece<'a>>> {
    let mut out = Vec::new();
    // Most lines end with a word.
    if pieces.len() > 1 && entry(&pieces) {
        let texts = |p: &&Piece<'a>| p.bits.iter().map(|b| b.text.trim()).collect();
        let texts: Vec<Vec<&str>> = pieces.iter().map(texts).collect();
        let ends = ends(&texts).into_iter().rev();
        out.extend(ends.map(|end| pieces.split_off(end)));
    }
    out.push(pieces);
    out.reverse();
    out
}

/// Where the next entry begins in a line that is given by the texts of its pieces: behind the number
/// of a page, with a word, and with a number behind leaders at the end of the line. The line is read
/// twice, however many pieces and entries it has.
fn ends(pieces: &[Vec<&str>]) -> Vec<usize> {
    // Whether the rest of the line from each piece on is an entry, told from its end: for a row of
    // leaders that begins there, and for one that has begun before.
    let mut state: Option<[bool; 2]> = None;
    let mut rest = vec![false; pieces.len()];
    for (piece, rest) in pieces.iter().zip(&mut rest).rev() {
        for text in piece.iter().rev() {
            let rows = [false, true].map(|before| contents::leaders(text, before));
            state = Some(rows.map(|(row, number)| match state {
                Some(state) => state[usize::from(row)],
                None => number,
            }));
        }
        *rest = state.is_some_and(|state| state[0]);
    }
    let named = |piece: &[&str]| piece.iter().any(|text| text.contains(char::is_alphabetic));
    let mut row = (false, false);
    let mut ends = Vec::new();
    for (at, piece) in pieces.iter().enumerate() {
        if row.1 && rest[at] && named(piece) {
            ends.push(at);
            row = (false, false);
        }
        row = (piece.iter()).fold(row, |row, text| contents::leaders(text, row.0));
    }
    ends
}

/// The title and the value of a line that is one entry.
pub(super) fn parts(pieces: &[&Piece]) -> Option<(String, String)> {
    let bits = pieces.iter().flat_map(|p| &p.bits);
    let mut title: String = bits.map(|b| b.text).collect();
    let mut values = contents::values(&title);
    let at = values.next().filter(|_| values.next().is_none())?;
    drop(values);
    let value = title.split_off(at);
    Some((title, value))
}

/// The words of a label that can stand before the title of an entry, without the number or the letter
/// at its end: "SECTION 1.", "Item 7A", "Annex B" or "2.1". A bare number has no words.
pub(super) fn label(text: &str) -> Option<&str> {
    let name = text.trim().trim_end_matches(['.', ':', ')', '–', '—', '-']);
    if name.len() > 4 * LABEL || name.chars().count() > LABEL || contents::entry(text) {
        return None;
    }
    let mark = name.rsplit(char::is_whitespace).next().unwrap_or("");
    let number = mark.strip_suffix(char::is_alphabetic).unwrap_or(mark);
    let counted = number.contains(char::is_numeric)
        && number.chars().all(|c| c.is_numeric() || ".-".contains(c));
    let roman = !mark.is_empty() && mark.chars().all(|c| "IVXLC".contains(c));
    let letter = !mark.is_empty() && number.is_empty();
    (counted || roman || letter).then(|| name[..name.len() - mark.len()].trim_end())
}

/// Whether the title of an entry can go on below a line: no value stands behind leaders in it, and it
/// does not end with a number that can be one of a page.
pub(super) fn open(pieces: &[&Piece]) -> bool {
    let texts: Vec<String> = pieces.iter().map(|piece| piece.text()).collect();
    let line = texts.join(" ");
    let text = line.trim_end();
    let rest = text.trim_end_matches(char::is_numeric);
    let point = rest.strip_suffix(['.', ',']);
    let part = point.is_some_and(|whole| whole.ends_with(char::is_numeric));
    contents::values(text).next().is_none() && (part || rest.len() == text.len())
}

/// The label of a line that is one entry, and the title that stands beside it with a gap between them.
pub(super) fn labelled(pieces: &[&Piece]) -> Option<(String, String)> {
    let [first, title, ..] = pieces else {
        return None;
    };
    let (first, title) = (first.text(), title.text());
    (title.contains(char::is_alphabetic) && label(&first).is_some()).then_some((first, title))
}

/// The printed lines of a row that is one entry with a title of several lines: its label stands on the
/// first of them, and the number of the page on the last, each in a field of its own.
pub(super) fn printed<'a, 'b>(row: &'b Row<'a>) -> Option<Vec<Vec<&'b Piece<'a>>>> {
    let at = row.cells.iter().position(|cell| cell.lines.len() > 1)?;
    let title = &row.cells[at].lines;
    let (first, last) = title.first().zip(title.last())?;
    let on = |line: &Piece, cells: &[Cell]| {
        let level = |cell: &Cell| (cell.top() - line.y).abs() < 0.4 * line.em;
        cells
            .iter()
            .all(|cell| cell.lines.len() == 1 && level(cell))
    };
    let (before, after) = (&row.cells[..at], &row.cells[at + 1..]);
    let labels = before
        .iter()
        .all(|cell| label(&cell.lines[0].text()).is_some());
    let own = |cells: &'b [Cell<'a>]| cells.iter().flat_map(|cell| &cell.lines);
    let pieces: Vec<&Piece> = own(&row.cells).collect();
    if before.len() + after.len() == 0 || !on(first, before) || !on(last, after) || !labels {
        return None;
    }
    entry(&pieces).then(|| {
        let mut lines: Vec<Vec<&Piece>> = title.iter().map(|line| vec![line]).collect();
        lines[0].splice(..0, own(before));
        lines[title.len() - 1].extend(own(after));
        lines
    })
}

/// Whether the text around the entries of a reading follows on in a view of the page as well, letter
/// by letter. So the entries change nothing but themselves.
pub(super) fn spares(view: &str, parts: &[Part]) -> bool {
    let (view, mut at) = (clean_key(view), 0);
    let entry = |text: &&str| contents::written(text) || contents::entry(text);
    let others = parts.iter().filter_map(Part::text).filter(|t| !entry(t));
    let others = others.map(|text| clean_key(&displayed(text)));
    // The number of a page or a word at its margin tells nothing.
    let mut others = others.filter(|text| text.chars().take(PLACED).count() == PLACED);
    others.all(|text| {
        let found = view[at..].find(&text);
        at += found.map_or(0, |n| n + text.len());
        found.is_some()
    })
}

/// Whether a line of a view is one entry of a table of contents.
fn whole(line: &str) -> bool {
    contents::entry(line.trim_end_matches([' ', '|'])) && contents::values(line).count() == 1
}

/// How many lines of a view are one each.
pub(super) fn alone(view: &str) -> usize {
    view.lines().filter(|line| whole(line)).count()
}

/// Whether another view has the same lines in the same order, but for entries whose titles are several
/// lines of this one.
pub(super) fn joined(view: &str, other: &str) -> bool {
    let keys =
        |line: &str| Some((clean_key(line), line.to_owned())).filter(|line| !line.0.is_empty());
    let mut lines = view.lines().filter_map(keys);
    other.lines().filter_map(keys).all(|(key, text)| {
        let mut rest = key.as_str();
        while let Some(after) = lines.next().and_then(|(line, _)| rest.strip_prefix(&*line)) {
            rest = after;
            if rest.is_empty() || !whole(&text) {
                break;
            }
        }
        rest.is_empty()
    }) && lines.next().is_none()
}

/// The numbers of the pages in the order of their entries.
#[derive(Default)]
pub(super) struct Order {
    pub all: usize,
    /// The numbers that have a value, and how many different ones there are if they do not fall.
    pub values: usize,
    pub different: usize,
    pub falls: usize,
    /// Falls behind a line without a number, which can name a list of its own.
    pub again: usize,
    pub greatest: u32,
    /// Steps from one number to the next one after it.
    ones: usize,
    last: Option<(String, u32)>,
}

impl Order {
    pub fn add(&mut self, part: &str, value: Option<u32>, fresh: bool) {
        self.all += 1;
        let Some(value) = value else {
            self.last = None;
            return;
        };
        self.values += 1;
        self.greatest = self.greatest.max(value);
        match &self.last {
            Some((before, last)) if before == part => {
                self.falls += usize::from(value < *last && !fresh);
                self.again += usize::from(value < *last && fresh);
                self.different += usize::from(value > *last);
                self.ones += usize::from(value == last + 1);
            }
            _ => self.different += 1,
        }
        self.last = Some((part.to_owned(), value));
    }

    /// Whether they count the rows, as the numbers of a list do.
    pub fn counts(&self) -> bool {
        self.ones + 1 >= self.values
    }
}

/// Where a printed line stands, how its letters look, and whether it ends an entry.
pub(super) struct Place {
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub em: f32,
    pub bold: bool,
    pub entry: bool,
}

pub(super) trait Printed {
    fn place(&self) -> Place;
}

/// Whether a line goes on with the title of an entry that a line above it begins. The number of the
/// page stands at the end of the last one, and the lines of a title stand closer to each other than
/// two entries do.
pub(super) fn goes_on(lines: &[impl Printed], at: usize) -> bool {
    let end = lines.len().min(at + LINES - 1);
    let Some(last) = (at..end).find(|&i| lines[i].place().entry) else {
        return false;
    };
    let from = at.saturating_sub(NEAR);
    let near: Vec<Place> = lines[from..lines.len().min(at + NEAR + 1)]
        .iter()
        .map(Printed::place)
        .collect();
    let steps = near.windows(2).filter(|w| w[0].entry);
    let steps = steps.map(|w| w[0].y - w[1].y).filter(|&step| step > 0.);
    let apart = steps.fold(f32::MAX, f32::min);
    apart < f32::MAX
        && near[at - from - 1..=last - from].windows(2).all(|w| {
            let (a, b) = (&w[0], &w[1]);
            let em = a.em.max(b.em);
            !a.entry
                && (0.45 * em..0.9 * apart).contains(&(a.y - b.y))
                && (a.em - b.em).abs() < 0.08 * em
                && (a.x0 - 0.5 * em..a.x1).contains(&b.x0)
                && a.bold == b.bold
        })
}

/// Whether a view names contents, or most of its lines are entries.
pub(super) fn shown(view: &str) -> bool {
    super::gaps::named(view)
        || contents::listed(view.lines().filter(|line| !line.trim().is_empty()))
}

#[cfg(test)]
mod tests {
    use super::{contents, ends, label};

    /// The same told piece by piece, as it was before: the first end behind which an entry stands, and
    /// again for the rest.
    fn slowly(pieces: &[Vec<&str>]) -> Vec<usize> {
        let entry = |pieces: &[Vec<&str>]| {
            let row = |row: (bool, bool), text: &&str| contents::leaders(text, row.0);
            pieces.iter().flatten().fold((false, false), row).1
        };
        let named = |piece: &[&str]| piece.concat().contains(char::is_alphabetic);
        let (mut from, mut out) = (0, Vec::new());
        while entry(&pieces[from..])
            && let Some(end) = (from + 1..pieces.len()).find(|&end| {
                named(&pieces[end]) && entry(&pieces[from..end]) && entry(&pieces[end..])
            })
        {
            out.push(end);
            from = end;
        }
        out
    }

    #[test]
    fn the_label_of_an_entry_ends_with_its_number_or_its_letter() {
        for (text, name) in [
            ("SECTION 1.", "SECTION"),
            ("ITEM 7A.", "ITEM"),
            ("Table 12:", "Table"),
            ("Annex B", "Annex"),
            ("Part IV", "Part"),
            ("Figure 3-2", "Figure"),
            ("2.1", ""),
        ] {
            assert_eq!(label(text), Some(name), "{text}");
        }
        for text in [
            "Annex",
            "The Mill",
            "Q3",
            "Contents",
            "",
            "The Mill ...... 12",
        ] {
            assert_eq!(label(text), None, "{text}");
        }
        assert_eq!(label("The nine villages by the river 9"), None);
    }

    #[test]
    fn the_entries_of_one_line_are_parted() {
        let line = |texts: &[&'static str]| texts.iter().map(|t| vec![*t]).collect::<Vec<_>>();
        let two = ["The Mill", ".......", "12", "The Oven", "......... 14"];
        assert_eq!(ends(&line(&two)), [3]);
        let three = [
            "The Mill ...... 12",
            "The Oven ...... 14",
            "Bread ........ xii",
        ];
        assert_eq!(ends(&line(&three)), [1, 2]);
        assert!(ends(&line(&two[..3])).is_empty());
        // The words behind the last number belong to no entry.
        assert!(ends(&line(&["The Mill ..... 12", "The Oven"])).is_empty());
    }

    #[test]
    fn all_short_lines_are_parted_as_piece_by_piece() {
        let texts = [
            "Mill",
            "......",
            "...",
            "12",
            "xii",
            "The Oven ..... 14",
            "3 .....",
        ];
        for length in 1..=5 {
            for number in 0..texts.len().pow(length) {
                let digit = |at| texts[number / texts.len().pow(at) % texts.len()];
                let mut pieces: Vec<Vec<&str>> = (0..length).map(|at| vec![digit(at)]).collect();
                assert_eq!(ends(&pieces), slowly(&pieces), "{pieces:?}");
                // A piece can have several bits.
                if let Some(second) = (length > 2).then(|| pieces.remove(1)) {
                    pieces[0].extend(second);
                    assert_eq!(ends(&pieces), slowly(&pieces), "{pieces:?}");
                }
            }
        }
    }
}
