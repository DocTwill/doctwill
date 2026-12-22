//! Tables that a plain text draws with signs. Programs print the results of a query in frames of
//! `+---+`, or with lines of `----` or `====` below the names of the columns, and people copy them.
use crate::{Lines, markdown};
use doctwill_core::{Builder, Kind, Result, Shown, Source, Table, TableCell, signs};
use std::{borrow::Cow, ops::Range};

/// No table that people read has more columns.
const WIDEST: usize = 100;

#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Level,
    Bar,
    Corner,
}

fn sign(c: char) -> Option<Sign> {
    Some(match c {
        '-' | '=' | '─' | '━' | '┄' | '┅' | '┈' | '┉' | '╌' | '╍' | '═' => {
            Sign::Level
        }
        '|' | '│' | '┃' | '┆' | '┇' | '┊' | '┋' | '╎' | '╏' | '║' => Sign::Bar,
        '+' | '┌'..='╋' | '╒'..='╰' => Sign::Corner,
        _ => return None,
    })
}

/// A line by its columns on the screen: an ideograph takes two of them, a mark on a letter none, and
/// a tab ends at the next stop.
struct Line<'a> {
    text: &'a str,
    /// Where each column begins, unless each of them is one byte
    at: Option<Vec<usize>>,
    /// The first column that is not blank
    indent: usize,
}

impl<'a> Line<'a> {
    fn new(text: &'a str) -> Self {
        let text = text.trim_end();
        if text.is_ascii() && !text.contains('\t') {
            let indent = text.len() - text.trim_start().len();
            let at = None;
            return Self { text, at, indent };
        }
        let mut at = Vec::with_capacity(text.len());
        for (start, c) in text.char_indices() {
            let columns = match c {
                '\t' => 8 - at.len() % 8,
                '\u{300}'..='\u{36f}' | '\u{200b}'..='\u{200f}' | '\u{fe00}'..='\u{fe0f}' => 0,
                '\u{1100}'..='\u{115f}'
                | '\u{2e80}'..='\u{a4cf}'
                | '\u{ac00}'..='\u{d7a3}'
                | '\u{f900}'..='\u{faff}'
                | '\u{fe30}'..='\u{fe6f}'
                | '\u{ff00}'..='\u{ff60}'
                | '\u{ffe0}'..='\u{ffe6}'
                | '\u{1f300}'..='\u{1faff}'
                | '\u{20000}'..='\u{3fffd}' => 2,
                _ => 1,
            };
            let end = start + c.len_utf8();
            at.extend((0..columns).map(|n| if n == 0 { start } else { end }));
        }
        let (at, indent) = (Some(at), 0);
        let line = Self { text, at, indent };
        let indent = (0..line.len()).find(|&column| !line.blank(column));
        let indent = indent.unwrap_or(0);
        Self { indent, ..line }
    }

    fn len(&self) -> usize {
        self.at.as_ref().map_or(self.text.len(), Vec::len)
    }

    /// The text of some columns, without the blanks around it
    fn part(&self, columns: Range<usize>) -> &'a str {
        let byte = |column: usize| match &self.at {
            Some(at) => at.get(column).copied().unwrap_or(self.text.len()),
            None => column.min(self.text.len()),
        };
        let bytes = byte(columns.start)..byte(columns.end);
        let text = self.text.get(bytes).unwrap_or_default();
        match self.at {
            None => text.trim_ascii(),
            Some(_) => text.trim(),
        }
    }

    fn blank(&self, column: usize) -> bool {
        match self.at {
            None => (self.text.as_bytes().get(column)).is_none_or(u8::is_ascii_whitespace),
            Some(_) => self.part(column..column + 1).is_empty(),
        }
    }

    fn sign(&self, column: usize) -> Option<Sign> {
        match self.at {
            None => sign(char::from(*self.text.as_bytes().get(column)?)),
            Some(_) => self.part(column..column + 1).chars().next().and_then(sign),
        }
    }
}

/// The places of the bars in a table. They can also stand at its sides.
struct Bars {
    places: Vec<usize>,
    left: bool,
    right: bool,
}

impl Bars {
    /// Reads a line such as `+---+---+` or `---|---`.
    fn new(line: &Line) -> Option<Self> {
        let first = line.indent;
        let mut places = Vec::new();
        for column in first..line.len() {
            match line.sign(column) {
                Some(Sign::Level) => {}
                Some(_) => places.push(column),
                None if matches!(line.part(column..column + 1), "" | ":") => {}
                None => return None,
            }
        }
        let bars = Self {
            left: places.first() == Some(&first),
            right: places.last().is_some_and(|last| last + 1 == line.len()),
            places,
        };
        let edges = bars.edges(line.len());
        // The ruler of the bits in a packet has a sign for each of them.
        let wide = |pair: &[usize]| {
            let mut columns = pair[0]..pair[1] - 1;
            columns.len() > 1 && columns.any(|column| line.sign(column) == Some(Sign::Level))
        };
        ((3..=WIDEST).contains(&edges.len()) && edges.windows(2).all(wide)).then_some(bars)
    }

    /// Where each cell begins, and where one would begin after the last of them
    fn edges(&self, length: usize) -> Vec<usize> {
        let mut edges = Vec::with_capacity(self.places.len() + 2);
        edges.extend((!self.left).then_some(0));
        edges.extend(self.places.iter().map(|place| place + 1));
        let end = self.places.last().map_or(0, |last| last + 2);
        edges.extend((!self.right).then_some(end.max(length + 1)));
        edges
    }

    fn cells<'a>(&self, line: &Line<'a>) -> Option<Vec<&'a str>> {
        let bar = |place: &usize| line.sign(*place) == Some(Sign::Bar);
        let left = !self.left || self.places.first() == Some(&line.indent);
        let right = !self.right || self.places.last().is_some_and(|p| p + 1 == line.len());
        (left && right && self.places.iter().all(bar)).then(|| {
            let edges = self.edges(line.len());
            let cells = edges.windows(2);
            cells.map(|pair| line.part(pair[0]..pair[1] - 1)).collect()
        })
    }

    /// The same for a line in a frame. Its bars can stand elsewhere, since not every program knows
    /// that an ideograph is wider than a letter.
    fn read<'a>(&self, line: &Line<'a>) -> Option<Vec<&'a str>> {
        let counted = || {
            line.at.as_ref()?;
            let bar = |c: char| sign(c) == Some(Sign::Bar);
            let inner = line.text.trim_start().strip_prefix(bar)?;
            let cells: Vec<_> = inner.strip_suffix(bar)?.split(bar).map(str::trim).collect();
            (cells.len() + 1 == self.places.len()).then_some(cells)
        };
        self.cells(line).or_else(counted)
    }

    /// Whether a line of signs reaches from the first bar to the last one.
    fn ends(&self, line: &Line) -> bool {
        self.places.first() == Some(&line.indent)
            && self
                .places
                .last()
                .is_some_and(|last| last + 1 == line.len())
            && signs(line)
    }

    /// Whether this line belongs to a frame, which has another one below the last row.
    fn closed(&self, line: &Line) -> bool {
        self.left && self.right && line.sign(line.indent) == Some(Sign::Corner)
    }
}

/// The columns below a line such as `----  ------`.
struct Columns(Vec<Range<usize>>);

impl Columns {
    fn new(line: &Line) -> Option<Self> {
        let mut columns: Vec<Range<usize>> = Vec::new();
        for at in line.indent..line.len() {
            match line.sign(at) {
                Some(Sign::Level) => match columns.last_mut() {
                    Some(last) if last.end == at => last.end += 1,
                    _ => columns.push(at..at + 1),
                },
                None if line.blank(at) => {}
                _ => return None,
            }
        }
        let long = columns.iter().any(|column| column.len() > 2);
        ((2..WIDEST).contains(&columns.len()) && long).then_some(Self(columns))
    }

    /// The cells of a line, behind the text on the left of all columns. Text can be longer than the
    /// line of signs above it, but none stands between two columns or runs through both.
    fn cells<'a>(&self, line: &Line<'a>) -> Option<Vec<&'a str>> {
        let columns = &self.0;
        let mut cells = vec![0..0; columns.len() + 1];
        let mut at = 0;
        while at < line.len() {
            if line.blank(at) {
                at += 1;
                continue;
            }
            // Two blanks end a text.
            let from = at;
            while at < line.len() && !(line.blank(at) && line.blank(at + 1)) {
                at += 1;
            }
            let mut text = from..at;
            for (i, column) in columns.iter().enumerate() {
                let gap = match i.checked_sub(1) {
                    Some(before) => columns[before].end..column.start,
                    None => column.start.saturating_sub(1)..column.start,
                };
                if text.start >= gap.start || text.end <= gap.end {
                    continue;
                }
                // Where columns are further apart, one blank parts two words, unless a column
                // begins behind it.
                let parts = |at: &usize| gap.len() < 3 || at + 1 == gap.end;
                match gap.clone().find(|at| line.blank(*at) && parts(at)) {
                    Some(blank) => {
                        self.put(&mut cells, text.start..blank)?;
                        text.start = blank + 1;
                    }
                    None if i == 0 => {}
                    None => return None,
                }
            }
            self.put(&mut cells, text)?;
        }
        Some(cells.into_iter().map(|cell| line.part(cell)).collect())
    }

    fn put(&self, cells: &mut [Range<usize>], text: Range<usize>) -> Option<()> {
        let columns = &self.0;
        let meets = |column: &Range<usize>| column.start < text.end && text.start < column.end;
        let cell = match columns.iter().position(meets) {
            Some(column) => column + 1,
            None if text.end <= columns.first()?.start => 0,
            None if text.start >= columns.last()?.end => columns.len(),
            None => return None,
        };
        let cell = &mut cells[cell];
        if cell.end == 0 {
            cell.start = text.start;
        }
        cell.end = text.end;
        Some(())
    }
}

/// The cells of one line, with the number of the line
type Cells<'a> = (usize, Vec<&'a str>);

struct Row<'a> {
    lines: Range<usize>,
    cells: Vec<String>,
    /// The last line of each cell
    last: Vec<&'a str>,
}

/// The words of a cell without the blanks that only place them, such as those of `$    12.50`.
fn words(text: &str) -> String {
    let blanks = |pair: &[u8]| pair == b"  ";
    match text.as_bytes().windows(2).any(blanks) {
        true => text.split_whitespace().collect::<Vec<_>>().join(" "),
        false => text.to_owned(),
    }
}

/// Whether a text goes on in the line below because its next word had no room.
fn wraps(above: &str, below: &str, width: usize) -> bool {
    let word = below.split(' ').next().unwrap_or_default();
    !above.is_empty() && above.chars().count() + 1 + word.chars().count() > width
}

impl<'a> Row<'a> {
    fn wraps(&self, cells: &[&str], widths: &[usize]) -> bool {
        let mut cells = cells.iter().zip(&self.last).zip(widths);
        cells.all(|((below, above), width)| below.is_empty() || wraps(above, below, *width))
    }

    fn add(&mut self, (line, cells): &Cells<'a>, widths: &[usize]) {
        for (i, below) in cells
            .iter()
            .enumerate()
            .filter(|(_, text)| !text.is_empty())
        {
            let (cell, above) = (&mut self.cells[i], self.last[i]);
            let ideograph = |c: Option<char>| c.is_some_and(|c| c >= '\u{2e80}');
            if above.is_empty() {
            } else if !wraps(above, below, widths[i]) {
                cell.push('\n');
            } else if !ideograph(above.chars().last()) || !ideograph(below.chars().next()) {
                cell.push(' ');
            }
            cell.push_str(&words(below));
            self.last[i] = below;
        }
        self.lines.end = line + 1;
    }

    /// Joins the lines of a group that belong to one row.
    fn read(
        group: &[Cells<'a>],
        widths: &[usize],
        goes_on: impl Fn(&Self, &[&str]) -> bool,
    ) -> Vec<Self> {
        let mut rows: Vec<Self> = Vec::new();
        for line in group {
            match rows.last_mut() {
                Some(row) if goes_on(row, &line.1) => row.add(line, widths),
                _ => rows.push(Self {
                    lines: line.0..line.0 + 1,
                    cells: line.1.iter().map(|text| words(text)).collect(),
                    last: line.1.clone(),
                }),
            }
        }
        rows
    }
}

pub(super) struct Drawn<'a> {
    pub lines: Range<usize>,
    /// So many of them were read as text before.
    above: usize,
    named: bool,
    rows: Vec<Row<'a>>,
}

impl<'a> Drawn<'a> {
    /// A table from the lines between its rules. A line belongs to the row above if its first cell
    /// is empty, or the only one that is not, and its words had no room there. One of the two is
    /// enough if a rule stands after each row, and the empty cell if `parted`.
    fn new(
        groups: Vec<Vec<Cells<'a>>>,
        widths: &[usize],
        named: bool,
        parted: bool,
        lines: Range<usize>,
    ) -> Option<Self> {
        let (head, body) = groups.split_at(usize::from(named));
        let first = |cells: &[&str]| cells.first().is_some_and(|text| text.is_empty());
        let mut rows: Vec<Row> = Vec::new();
        for group in head {
            rows.extend(Row::read(group, widths, |_, _| true));
            let names = rows.iter_mut().flat_map(|row| &mut row.cells);
            names.for_each(|name| *name = name.replace('\n', " "));
        }
        let parted = parted || body.len() > 1;
        let wrapped = |row: &Row<'_>, cells: &[&str]| row.wraps(cells, widths);
        let whole = |group: &Vec<Cells<'a>>| Row::read(group, widths, wrapped).len() == 1;
        let whole = body.len() > 1 && body.iter().all(whole);
        for group in body {
            rows.extend(Row::read(group, widths, |row, cells| {
                // Values fill a narrow column as well, but then they fill the other ones too.
                let wraps = || row.wraps(cells, widths);
                let filled = cells.iter().filter(|text| !text.is_empty()).count();
                let open = || match body.len() {
                    0 | 1 => !parted && filled == 1,
                    _ => whole || filled < cells.len(),
                };
                match first(cells) {
                    true => parted || wraps(),
                    false => open() && wraps(),
                }
            }));
        }
        let filled = |row: &Row| row.cells.iter().any(|text| !text.is_empty());
        (rows.len() > 1 && rows.iter().filter(|row| filled(row)).count() > 1).then_some(Self {
            lines,
            above: 0,
            named,
            rows,
        })
    }

    /// Appends the table in Markdown, after an empty line.
    pub fn write(self, out: &mut Builder) -> Result<()> {
        let start_block = out.doc.blocks.len() - self.above;
        if let Some(first) = out.doc.blocks.get(start_block) {
            out.doc.content.truncate(first.start);
            out.truncate_blocks(start_block);
        }
        while !out.doc.content.is_empty() && !out.doc.content.ends_with("\n\n") {
            out.append("\n")?;
        }
        let columns = self.rows.first().map_or(0, |row| row.cells.len());
        let source = |lines: &Range<usize>| Source::Lines {
            first: lines.start + 1,
            last: lines.end,
        };
        let write = |out: &mut Builder, i: usize, row: &Row<'_>| {
            if i > 0 {
                out.append("\n")?;
            }
            let start = out.doc.content.len();
            out.append("|")?;
            for text in &row.cells {
                out.append(" ")?;
                out.append(&escape(text))?;
                out.append(" |")?;
            }
            let mut kind = Kind::TableRow;
            if i == 0 {
                kind = Kind::TableHeader;
                out.append("\n|")?;
                for _ in 0..columns {
                    out.append(" --- |")?;
                }
            }
            out.finish_block(start, kind, source(&row.lines), None)
        };
        let mut listed = out.include_table_cells.then(Vec::new);
        let (mut lines, mut full) = (self.lines.clone(), None);
        for (i, row) in self.rows.iter().enumerate() {
            let place = out.place();
            if let Err(error) = write(out, i, row) {
                if i == 0 {
                    return Err(error);
                }
                // The rows above are still a table.
                out.back(place);
                lines.end = self.rows[i - 1].lines.end;
                full = Some(error);
                break;
            }
            if let Some(listed) = &mut listed {
                let cells = (row.cells.iter().enumerate()).filter(|(_, text)| !text.is_empty());
                listed.extend(cells.map(|(at, text)| TableCell::single(i + 1, at + 1, text)));
            }
        }
        let names = self.rows.into_iter().next().filter(|_| self.named);
        out.doc.tables.push(Table {
            source: source(&lines),
            start_block,
            end_block: out.doc.blocks.len(),
            rows: out.doc.blocks.len() - start_block,
            columns,
            header_rows: names.iter().map(|_| 1).collect(),
            header_table: None,
            headers: names.map_or_else(Vec::new, |row| row.cells),
            merges: vec![],
            range: None,
            cells: listed,
            parent_cell: None,
        });
        full.map_or(Ok(()), Err)
    }
}

/// Writes a text so that it stays the text of one cell.
fn escape(text: &str) -> Cow<'_, str> {
    if !text.contains(['\\', '|', '<', '&', '\n']) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len() + 8);
    for (i, c) in text.char_indices() {
        let rest = &text.as_bytes()[i + c.len_utf8()..];
        match c {
            '\\' => out.push_str("\\\\"),
            '|' => out.push_str("\\|"),
            '<' if signs::opens_tag(rest) => out.push_str("&lt;"),
            '&' if signs::opens_reference(rest) => out.push_str("&amp;"),
            '\n' => out.push_str("<br>"),
            _ => out.push(c),
        }
    }
    out.into()
}

/// Whether texts can be the names of columns: no number is one.
fn names(cells: &[&str]) -> bool {
    cells.iter().all(|text| Shown::of(text) != Shown::Number)
}

/// Whether a line holds nothing but signs.
fn signs(line: &Line) -> bool {
    line.len() > 0 && (line.indent..line.len()).all(|column| line.sign(column).is_some())
}

/// Whether a line can be one of signs alone. Most lines show with their last letter that they are
/// not. All signs that are no ASCII begin with the same byte.
fn ruled(text: &str) -> bool {
    let mut level = false;
    for byte in text.bytes().rev() {
        match byte {
            b' ' | b'\t' | b'|' | b'+' | b':' => {}
            b'-' | b'=' | 0xe2 | 0x80..=0xbf => level = true,
            _ => return false,
        }
    }
    level
}

/// Finds the tables of a text while its lines are read.
pub(super) struct Tables<'a> {
    text: &'a str,
    /// Before this line is a drawing that is no table.
    until: usize,
}

impl<'a> Tables<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { text, until: 0 }
    }

    /// The table that begins in line `at`, or with names in the lines above it.
    #[inline]
    pub fn read(
        &mut self,
        out: &Builder,
        line: &'a str,
        at: usize,
        rest: &mut Lines<'a>,
    ) -> Option<Drawn<'a>> {
        let below = rest.peek().map_or("", |&(_, below)| below);
        let (top, under) = (ruled(line), ruled(below));
        if !top && !under || at < self.until {
            return None;
        }
        self.find(out, line, at, rest)
    }

    fn find(
        &mut self,
        out: &Builder,
        line: &'a str,
        at: usize,
        rest: &mut Lines<'a>,
    ) -> Option<Drawn<'a>> {
        if ruled(line) {
            let rule = Line::new(line);
            let table = match rule.sign(rule.indent) {
                Some(Sign::Corner) => self.framed(&Bars::new(&rule)?, vec![], at..at, rest),
                Some(Sign::Level) => spaced(&rule, at, rest),
                _ => None,
            };
            if table.is_some() || at < self.until {
                return table;
            }
        }
        let below = rest.peek()?.1;
        if !ruled(below) || line.trim().is_empty() {
            return None;
        }
        let rule = Line::new(below);
        let bars = Bars::new(&rule);
        if let Some(bars) = bars.as_ref().filter(|bars| !bars.closed(&rule)) {
            return barred(bars, line, at, rest);
        }
        // Names can take several lines. Those above this one were read as text.
        let start = line.as_ptr() as usize - self.text.as_ptr() as usize;
        let above = self.text.get(..start)?.rsplit('\n').skip(1).take(2);
        let above = above.zip(out.doc.blocks.iter().rev()).enumerate();
        let above = above.map_while(|(n, (text, block))| {
            let line = matches!(block.source, Source::Lines { first, .. } if first + n == at);
            (line && block.kind == Kind::Text).then_some(text)
        });
        let Some(bars) = bars else {
            return self.headed(&Columns::new(&rule)?, above, line, at, rest);
        };
        let mut head = vec![(at, bars.read(&Line::new(line))?)];
        let mut first = at;
        for text in above {
            let line = Line::new(text);
            if bars.ends(&line) {
                first -= 1;
                break;
            }
            let Some(cells) = bars.read(&line) else {
                break;
            };
            first -= 1;
            head.insert(0, (first, cells));
        }
        self.framed(&bars, head, first..at, rest)
    }

    /// A table in a frame, from the line below its names or from the one at its top. The lines
    /// `above` were read before.
    fn framed(
        &mut self,
        bars: &Bars,
        head: Vec<Cells<'a>>,
        above: Range<usize>,
        rest: &Lines<'a>,
    ) -> Option<Drawn<'a>> {
        let first = *bars.places.first().filter(|_| bars.left && bars.right)?;
        let mut groups = vec![head];
        let mut end = 0;
        // The line below the names can be drawn with other signs.
        let mut double = false;
        let mut goes_on = false;
        let mut lines = rest.clone();
        self.until = usize::MAX;
        for (i, text) in lines.by_ref() {
            // A page break leaves empty lines in a table.
            let line = Line::new(text);
            if line.len() == 0 {
                continue;
            }
            let open = groups.last_mut()?;
            if bars.ends(&line) && !open.is_empty() {
                // A line with more columns parts the rows above it as well, and what stands above
                // these is a title.
                let more = |at: usize| {
                    line.sign(at) == Some(Sign::Corner) && bars.places.binary_search(&at).is_err()
                };
                if (first..line.len()).any(more) {
                    end = open[0].0;
                    open.clear();
                    break;
                }
                end = i + 1;
                double |= groups.len() == 1 && text.contains(['=', '═']);
                groups.push(Vec::new());
                // No column goes on below such signs.
                if text.contains(['┴', '┻', '╧', '╨', '╩']) {
                    break;
                }
            } else if let Some(cells) = bars.read(&line) {
                open.push((i, cells));
            } else {
                // Another table can follow, but no other line of the same drawing.
                goes_on = line.sign(first).is_some() && !signs(&line);
                self.until = i;
                break;
            }
        }
        // Some drawings begin like a table, and some tables have cells that take several columns.
        if goes_on || groups.pop().is_none_or(|open| !open.is_empty()) {
            if goes_on {
                let drawn = |line: &str| Line::new(line).sign(first).is_some();
                let next = lines.find(|(_, line)| !drawn(line));
                self.until = next.map_or(usize::MAX, |(i, _)| i);
            }
            return None;
        }
        self.until = end;
        // The parts of a packet are drawn like this, side by side in one box.
        if groups.len() < 2 && groups.iter().flatten().count() < 3 {
            return None;
        }
        let named = groups.len() > 1 && (double || groups[0].iter().all(|(_, cells)| names(cells)));
        let widths = bars.places.windows(2);
        let widths: Vec<_> = widths.map(|pair| pair[1] - pair[0] - 3).collect();
        let table = Drawn::new(groups, &widths, named, false, above.start..end)?;
        let above = above.len();
        Some(Drawn { above, ..table })
    }

    /// A table with a line such as `----  ----` below the names of its columns. It ends at the next
    /// empty line, and a line that does not keep to the columns shows that it is none.
    fn headed(
        &mut self,
        columns: &Columns,
        above: impl Iterator<Item = &'a str>,
        line: &'a str,
        at: usize,
        rest: &Lines<'a>,
    ) -> Option<Drawn<'a>> {
        let cells =
            |text: &'a str| (columns.cells(&Line::new(text))).filter(|_| !text.contains('|'));
        let filled = |cells: &[&str]| cells.iter().any(|text| !text.is_empty());
        let mut head = vec![(at, cells(line)?)];
        let mut first = at;
        for text in above {
            if Columns::new(&Line::new(text)).is_some_and(|rule| rule.0 == columns.0) {
                first -= 1;
                break;
            }
            // A text in the first column alone is a title.
            let Some(names) = cells(text).filter(|cells| filled(&cells[2..]) && !ruled(text))
            else {
                break;
            };
            first -= 1;
            head.insert(0, (first, names));
        }
        let named = |i: usize| head.iter().any(|(_, cells)| !cells[i].is_empty());
        if !(1..=columns.0.len()).all(named) {
            return None;
        }
        let mut labels = usize::from(named(0));
        let (mut body, mut end) = (Vec::new(), at + 2);
        let lines = rest.clone().skip(1);
        for (i, text) in lines.take_while(|(_, line)| !line.trim().is_empty()) {
            let line = Line::new(text);
            let level = |column| line.blank(column) || line.sign(column) == Some(Sign::Level);
            if !(0..line.len()).all(level) {
                let Some(cells) = cells(text) else {
                    self.until = i;
                    return None;
                };
                // A sign on the left of all columns can end a table as well.
                if labels == 0 && !body.is_empty() && !filled(&cells[1..]) {
                    break;
                }
                labels += usize::from(!cells[0].is_empty());
                body.push((i, cells));
            }
            end = i + 1;
        }
        // Text on the left that few lines have names no rows.
        if labels > 0 && labels * 2 < body.len() {
            self.until = end;
            return None;
        }
        let table = columns.table(vec![head, body], true, false, first..end)?;
        let above = at - first;
        Some(Drawn { above, ..table })
    }
}

impl Columns {
    /// The table below, without the column on the left if all lines leave it empty.
    fn table<'a>(
        &self,
        mut groups: Vec<Vec<Cells<'a>>>,
        named: bool,
        parted: bool,
        lines: Range<usize>,
    ) -> Option<Drawn<'a>> {
        let first = self.0.first()?.start;
        let mut widths: Vec<_> = self.0.iter().map(Range::len).collect();
        if groups
            .iter()
            .flatten()
            .all(|(_, cells)| cells[0].is_empty())
        {
            for (_, cells) in groups.iter_mut().flatten() {
                cells.remove(0);
            }
        } else {
            widths.insert(0, first.saturating_sub(1));
        }
        Drawn::new(groups, &widths, named, parted, lines)
    }
}

/// A table between lines such as `====  ====`, as reStructuredText has them. Another such line
/// stands below the names.
fn spaced<'a>(rule: &Line, at: usize, rest: &Lines<'a>) -> Option<Drawn<'a>> {
    let columns = Columns::new(rule)?;
    let mut groups: Vec<Vec<Cells>> = vec![Vec::new()];
    let mut lines = rest.clone().peekable();
    let end = loop {
        let (i, text) = lines.next()?;
        let line = Line::new(text);
        if line.len() == 0 {
            // Such a line below the first one ends a table that is no table.
            groups.iter().any(|group| !group.is_empty()).then_some(())?;
        } else if let Some(rule) = Columns::new(&line) {
            (rule.0 == columns.0).then_some(())?;
            let last = lines.peek().is_none_or(|(_, next)| next.trim().is_empty());
            if last || groups.len() > 1 {
                break i + 1;
            }
            groups.push(Vec::new());
        } else {
            let cells = columns.cells(&line).filter(|cells| cells[0].is_empty())?;
            groups.last_mut()?.push((i, cells));
        }
    };
    let named = groups.len() > 1;
    columns.table(groups, named, true, at..end)
}

/// A table with bars between its cells and a line such as `---+---` below the names.
fn barred<'a>(bars: &Bars, line: &'a str, at: usize, rest: &Lines<'a>) -> Option<Drawn<'a>> {
    let columns = bars.edges(0).len() - 1;
    let cells = |line: &Line<'a>| {
        let split = || Some(markdown::cells(line.text)).filter(|cells| cells.len() == columns);
        bars.cells(line).or_else(split)
    };
    let head = cells(&Line::new(line))?;
    let names = head.iter().filter(|text| !text.is_empty()).count();
    if signs(&Line::new(line)) || names + 1 < columns || names == 0 {
        return None;
    }
    let mut groups = vec![vec![(at, head)], vec![]];
    let mut end = at + 2;
    for (i, text) in rest.clone().skip(1) {
        let line = Line::new(text);
        if let Some(rule) = Bars::new(&line).filter(|_| signs(&line)) {
            // Cells that take several columns have no place in the rows.
            if rule.places != bars.places {
                return None;
            }
            groups.push(vec![]);
        } else {
            let Some(cells) = cells(&line).filter(|_| line.len() > 0) else {
                break;
            };
            groups.last_mut()?.push((i, cells));
        }
        end = i + 1;
    }
    groups.retain(|group| !group.is_empty());
    // Only lines between the rows show that a cell can take several lines.
    let widths = bars.edges(0);
    let widths = widths.windows(2).map(|pair| match groups.len() {
        ..3 => usize::MAX,
        _ => (pair[1] - pair[0]).saturating_sub(3),
    });
    let widths: Vec<_> = widths.collect();
    Drawn::new(groups, &widths, true, false, at..end)
}
