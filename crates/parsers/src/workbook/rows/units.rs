//! What a search compares with a question: the words of a passage, cut into units.
//!
//! Whoever finds a unit reads the stretch of the passage that it stands for. So the stretch is
//! bounded as the words are, and a row that is longer is cut between its columns.
use super::{
    super::{
        model::{Cell, Kind},
        packet::{Maker, Open, Unit, offset},
    },
    Frame, REPEAT, Row, Under, clip, flat,
};
use doctwill_core::{SAME, is_amount};
use std::{iter, ops::Range};

/// Bytes of a column name that stands with a word.
const NAME: usize = 80;

fn starts_with_name(value: &str, name: &str) -> bool {
    name.is_empty()
        || value
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

/// A line below what stands above it.
fn below(above: &str, line: &str) -> String {
    match (above, line) {
        ("", text) | (text, "") => text.to_owned(),
        _ => format!("{above}\n{line}"),
    }
}

/// What stays together in a row that is cut: a column, or a part of a long text.
struct Piece {
    words: String,
    /// What the words and the stretch take.
    cost: [usize; 2],
    span: Range<usize>,
    column: usize,
}

/// What a search compares of a row.
struct Said {
    /// The words alone, and with the names of their columns where these were asked for.
    words: [String; 2],
    /// The filled columns, and whether the words already include the column name.
    columns: Vec<(usize, bool)>,
}

/// Adds a cell to the words of a row: the name of its column, if it has one, and its text, if that says
/// something.
fn put(words: &mut String, name: &str, text: Option<&str>) {
    if !words.is_empty() {
        words.push_str(" | ");
    }
    words.push_str(name);
    if let Some(text) = text {
        words.push_str(if name.is_empty() { "" } else { ": " });
        words.push_str(text);
    }
}

impl<'a> Frame<'a> {
    /// What a search should compare: titles, column names, labels and words. Plain amounts say
    /// nothing about the subject of a passage, and many of them drown the words that do. Neither do
    /// errors. Years, dates and numbers with a unit stay, as in the tables of other files.
    fn words(&self, row: &Row<'a>, named: bool) -> Said {
        let mut said = Said {
            words: Default::default(),
            columns: Vec::new(),
        };
        for &(i, cell) in &row.cells {
            let shown = self.table.sheet.shown(cell);
            if shown.is_empty() {
                continue;
            }
            let speaks = self.speaks(i, cell);
            let beside = i >= self.table.labels && !row.loose;
            if named {
                // Row labels are given without their column names. Keep those names once per
                // unit too, unless the value itself says the name ("Station 7").
                let says = speaks && (beside || starts_with_name(shown, self.sought(i)));
                said.columns.push((i, says));
            }
            if !speaks {
                continue;
            }
            let text = flat(shown);
            put(&mut said.words[0], "", Some(&text));
            if named {
                let name = if beside { self.sought(i) } else { "" };
                put(&mut said.words[1], name, Some(&text));
            }
        }
        said
    }

    /// The name of a column beside the words to search for.
    fn sought(&self, i: usize) -> &str {
        self.sought[i].get_or_init(|| self.book.typed(self.table.name(i, NAME)))
    }

    /// Whether the words of a row say what a cell holds. They do for labels, and for all that is no
    /// amount and no error.
    fn speaks(&self, i: usize, cell: &Cell) -> bool {
        let amount = match cell.kind {
            Kind::Error | Kind::Missing => true,
            // A compact date or time can look like a plain amount. Durations have no date serial.
            Kind::Date if crate::display::DAYS.contains(&cell.number) => false,
            _ => is_amount(self.table.sheet.shown(cell), i == 0),
        };
        !amount || i == 0 || i < self.table.labels
    }

    /// The names of the columns that these rows fill, side by side, or of those alone that no words with
    /// their name beside them come from.
    fn named(&self, rows: &[(&Row<'a>, &Said)], all: bool) -> String {
        let mut names = vec![None; self.table.columns.len()];
        let rows = rows.iter().filter(|(row, _)| !row.loose);
        for &(i, speaks) in rows.flat_map(|(_, said)| &said.columns) {
            names[i] = Some(names[i].unwrap_or(false) || speaks && !all);
        }
        let names = names.into_iter().enumerate();
        let names = names.filter(|&(_, said)| said == Some(false));
        let names = names
            .map(|(i, _)| self.sought(i))
            .filter(|name| !name.is_empty());
        names.collect::<Vec<_>>().join(" | ")
    }

    /// What one cell says, with the name of its column. The name stands also where the value does not.
    fn say(&self, i: usize, cell: &Cell, named: bool) -> String {
        let mut words = String::new();
        let shown = self.table.sheet.shown(cell);
        if !shown.is_empty() {
            let text = self.speaks(i, cell).then(|| flat(shown));
            let name = if named { self.sought(i) } else { "" };
            put(&mut words, name, text.as_deref());
        }
        words
    }

    /// What a row stands under: the titles, and the labels that are merged down to it and that its words
    /// leave out, unless a question above says them.
    pub(super) fn about(&self, row: &Row<'a>, under: &[Under]) -> String {
        let above = self.above(row.at, under);
        let [labels, _] = self.reaching(row, &above);
        above + &labels.concat()
    }

    /// The texts that are merged down to a row and that neither its words nor the line `above` say: its
    /// labels, and those behind them that are no amounts.
    fn reaching(&self, row: &Row<'a>, above: &str) -> [Vec<String>; 2] {
        let said = |text: &str| {
            let mut texts = above.split(" › ").flat_map(|text| text.split(" | "));
            texts.any(|said| said == text)
        };
        let mut texts = [Vec::new(), Vec::new()];
        let mut last = "";
        for place in &row.places {
            let text = &row.text[place.value.clone()];
            let text = text.strip_prefix(SAME).unwrap_or(text);
            // One that begins in this row is the cell itself or the next one to the left.
            let upto = row.cells.partition_point(|&(i, _)| i <= place.column);
            let own = upto.checked_sub(1).map(|at| row.cells[at].1);
            let own = own.is_some_and(|cell| flat(self.table.sheet.shown(cell)) == text);
            let label = place.column < self.table.labels;
            if !own && text != last && (label || !is_amount(text, false)) && !said(text) {
                texts[usize::from(!label)].push(format!(" › {text}"));
            }
            last = text;
        }
        texts
    }

    /// What a passage or a unit that begins with this row stands under: the titles, the labels, and the
    /// other texts that are merged down to it as far as a quarter of a unit has room for them.
    fn opening(&self, maker: &Maker<'_>, row: &Row<'a>, under: &[Under]) -> [String; 3] {
        let above = self.above(row.at, under);
        let [labels, others] = self.reaching(row, &above);
        let mut more = String::new();
        for text in others {
            if maker.line(&more) + maker.line(&text) > maker.unit / 4 {
                break;
            }
            more.push_str(&text);
        }
        [above, labels.concat(), more]
    }

    /// The first lines of a unit that begins with this row: what it stands under, and the names of its
    /// columns. Without room for all of that the labels stay and the titles go, that of the sheet first,
    /// which the other units of the table have as well.
    fn top(&self, maker: &Maker<'_>, row: &Row<'a>, under: &[Under], names: &str) -> String {
        let [titles, labels, others] = self.opening(maker, row, under);
        let about = titles + &labels;
        let heads = [format!("{about}{others}"), about.clone()].into_iter();
        let heads = heads.chain(self.fewer(&about));
        let heads = heads.chain([labels.trim_start_matches(" › ").to_owned()]);
        let mut heads = heads.map(|head| below(&head, names));
        heads
            .find(|head| maker.top(head).is_some())
            .unwrap_or_else(|| names.to_owned())
    }

    /// A line about this table with fewer titles, where there is no room for all: without that of the
    /// sheet, and with the nearest one alone.
    fn fewer(&self, about: &str) -> impl Iterator<Item = String> {
        let sheet = &about[..self.lead(about)];
        let nearer = (!self.shared.is_empty()).then(|| self.nearer(about));
        let last = self.titles.last().filter(|_| self.titles.len() > 1);
        let last = last.map(|title| format!("{sheet} › {title}{}", &about[self.head.len()..]));
        nearer.into_iter().chain(last)
    }

    /// The text to search for, as a whole and in units. Each unit starts with the titles and the
    /// column names, which are shortened to half of it. Where that is not possible, each word has its
    /// own name instead.
    /// `text` is the passage, `starts` says where its rows begin, and `first` whether it is the
    /// first one with these columns.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn index(
        &self,
        maker: &Maker<'_>,
        group: &[usize],
        names: &str,
        above: &str,
        under: &[Under],
        rows: &[Row<'a>],
        starts: &[usize],
        text: &str,
        first: bool,
    ) -> (String, Vec<Unit>) {
        // Names and titles take two thirds of a unit at most.
        let about = rows.first().map(|row| self.opening(maker, row, under));
        let about = about.map_or_else(|| above.to_owned(), |texts| texts.concat());
        let most = maker.line(&self.nearer(&about)) + 1;
        let most = (maker.unit * 2 / 3).saturating_sub(most);
        let most = most.clamp(maker.unit / 3, maker.unit / 2);
        let brief = (!self.paired).then(|| maker.shorter(names, most)).flatten();
        let whole = brief.as_deref() == Some(names);
        let mut index = below(&about, names);
        let top = &text[..starts.first().map_or(text.len(), |start| start - 1)];
        // The first unit with rows shows what stands above them. Long names are units of their own
        // instead, once for all passages of the table.
        let mut lead = maker.top(top);
        let mut units = Vec::new();
        if rows.is_empty() {
            units = maker.units_of(text);
        } else if let Some(at) = top.find('\n')
            && first
            && (!whole || lead.is_none())
        {
            let place = at + 1..top.len();
            units = maker.units(text, &self.head, &[(text[place.clone()].to_owned(), place)]);
            lead = None;
        }
        let mut said = Vec::with_capacity(rows.len());
        for row in rows {
            let own = self.words(row, brief.is_none());
            let [plain, named] = &own.words;
            if !plain.is_empty() {
                index.push('\n');
                index.push_str(plain);
            }
            let words = if brief.is_some() { plain } else { named };
            let cost = [maker.line(words), row.cost];
            said.push((own, cost));
        }
        let named = |from: usize, upto: usize, all: bool| {
            let said = said[from..upto].iter().map(|(own, _)| own);
            let rows: Vec<_> = rows[from..upto].iter().zip(said).collect();
            self.named(&rows, all)
        };
        // Where no line above its rows names the columns, a unit says the names of its amounts as well.
        let end = |mut open: Open, from: usize, upto: usize, starts_group| {
            if brief.is_none() {
                maker.name(&mut open, &named(from, upto, false));
            }
            let area = self.area(group, rows[from].row, rows[upto - 1].row);
            Some(Unit {
                area: Some(area),
                group: starts_group,
                ..open.end()?
            })
        };
        if self.paired && names != self.names(group) {
            maker.add_names(&mut index, &named(0, rows.len(), true), usize::MAX);
        }
        // The unit at hand and its first row.
        let mut open: Option<(Open, usize, bool)> = None;
        // The end of the rows that go together, as a question and its answers do.
        let mut together = 0;
        let mut stretch = 0;
        for (n, (row, &start)) in rows.iter().zip(starts).enumerate() {
            let (own, cost) = &said[n];
            let (words, cost) = (&own.words[usize::from(brief.is_none())], *cost);
            let mut all = cost;
            if n >= together {
                together = self.together(rows, n, under);
                let costs = said[n + 1..together].iter();
                all = costs.fold(cost, |all, (_, cost)| [all[0] + cost[0], all[1] + cost[1]]);
            }
            // A label merged down the first column names its own group of rows.
            // Keep short groups together so repeating the header stays bounded.
            let group = stretch >= maker.unit / 4
                && self.table.labels > 0
                && !self.table.merges.is_empty()
                && row.cells.first().is_some_and(|&(i, cell)| {
                    i == 0
                        && cell.kind == Kind::Text
                        && self
                            .table
                            .sheet
                            .merge(cell)
                            .is_some_and(|m| m.end.0 > cell.row)
                });
            let full = |open: &Open| group || !maker.takes(open, cost) || maker.stops(open, all);
            if let Some((open, from, started)) = open.take_if(|(open, ..)| full(open)) {
                units.extend(end(open, from, n, started));
            }
            let lead = lead.take();
            let (unit, ..) = open.get_or_insert_with(|| {
                stretch = 0;
                let brief = brief.as_deref().unwrap_or("");
                let mut open = maker.open(&self.top(maker, row, under, brief));
                // Where each value has its name beside it, the line of names says nothing new.
                let names = if self.paired { "" } else { names };
                open.names = below(&self.above(row.at, under), names);
                if let Some(lead) = lead {
                    open.show_top(lead);
                }
                (open, n, group)
            });
            if maker.takes(unit, cost) {
                stretch += cost[1];
                unit.add(words, cost, start..start + row.text.len());
            } else {
                open = None;
                let above = self.about(row, under);
                units.extend(self.slices(maker, row, &above, start, lead));
            }
        }
        if let Some((open, from, started)) = open {
            units.extend(end(open, from, rows.len(), started));
        }
        (index, units)
    }

    /// The end of the rows that go together from this one on: headings with what follows them, and a
    /// row with a value at the left with those that go on with it.
    fn together(&self, rows: &[Row<'a>], from: usize, under: &[Under]) -> usize {
        let headings = rows[from..].iter().take_while(|row| self.opens(row.at));
        let first = (from + headings.count()).min(rows.len() - 1);
        let more = rows[first + 1..].iter();
        let more = more.take_while(|row| self.goes_on(row.at, under) == Some(rows[first].at));
        first + 1 + more.count()
    }

    /// The units of a row that is longer than one. Each repeats the label of the row and has the
    /// names of its own columns. The row begins at `start` in its passage. With a `lead` the first
    /// unit shows what stands above the row as well, which takes that much.
    fn slices(
        &self,
        maker: &Maker<'_>,
        row: &Row<'a>,
        above: &str,
        start: usize,
        lead: Option<usize>,
    ) -> Vec<Unit> {
        let table = self.table;
        let labels = row.cells.iter().take_while(|&&(i, _)| i < table.labels);
        let names = labels.clone().filter_map(|&(i, cell)| {
            let name = self.sought(i);
            let shown = table.sheet.shown(cell);
            (!row.loose && !shown.is_empty() && !starts_with_name(shown, name)).then_some(name)
        });
        let names = names.collect::<Vec<_>>().join(" | ");
        let labels = labels.map(|&(_, cell)| clip(table.sheet.shown(cell), REPEAT));
        let label = labels.filter(|text| !text.is_empty()).collect::<Vec<_>>();
        let label = label.join(" | ");
        let whole = below(above, &label);
        // The label before the titles, where a unit has no room for both.
        let named = (!names.is_empty()).then(|| below(&below(above, &names), &label));
        let heads = named
            .into_iter()
            .chain(iter::once(whole.clone()))
            .chain(self.fewer(&whole));
        let heads = heads.chain([label]);
        let mut heads = heads.filter(|head| maker.line(head) * 2 <= maker.unit);
        let head = heads.next().unwrap_or_default();
        let room = [maker.unit - maker.line(&head), maker.stretch];
        let top = lead.is_some();
        let mut from = if top { 0 } else { start };
        let lead = lead.unwrap_or(0);
        let labels = if head.is_empty() { 0 } else { table.labels };
        let mut pieces = self.pieces(maker, row, labels, [room[0], room[1] - lead]);
        if let Some(first) = pieces.first_mut() {
            first.cost[1] += lead;
        }
        // Both limits at once: what a piece takes of a unit by the one that it takes more of.
        let weigh = |piece: &Piece| (piece.cost[0] * room[1]).max(piece.cost[1] * room[0]);
        let full = room[0] * room[1];
        let total: usize = pieces.iter().map(weigh).sum();
        let widest = pieces.iter().map(weigh).max().unwrap_or(0).min(full / 2);
        // As even as the columns allow, so that no unit is a leftover.
        let count = total.div_ceil((full - widest).max(1));
        let (mut units, mut first, mut used) = (Vec::new(), 0, 0);
        for n in 0..=pieces.len() {
            let next = pieces.get(n).map_or(full + 1, weigh);
            if n > first && (used * count >= total || used + next > full) {
                let own = &pieces[first..n];
                let words = own.iter().map(|piece| &*piece.words);
                let words: Vec<_> = words.filter(|words| !words.is_empty()).collect();
                let columns = [own[0].column, own[own.len() - 1].column];
                let end = start + own[own.len() - 1].span.end;
                // Where a name does not stand beside its value, it stands above the stretch.
                let mut names = if units.is_empty() { above } else { &whole }.to_owned();
                if let Some((first, common)) = self.shared_name
                    && columns[0] > first
                    && !units.is_empty()
                    && !row.loose
                {
                    // This excerpt can begin halfway across the group, after its full heading.
                    names = below(&names, common);
                }
                if !self.paired && !row.loose {
                    let line = (columns[0]..=columns[1]).map(|i| table.name(i, NAME));
                    let line: Vec<_> = line.collect();
                    if line.iter().any(|name| !name.is_empty()) {
                        names = below(&names, &line.join(" | "));
                    }
                }
                units.push(Unit {
                    text: below(&head, &words.join(" | ")),
                    span: from..end,
                    cites: 0..1,
                    names,
                    top: top && units.is_empty(),
                    group: false,
                    over: String::new(),
                    area: Some(self.area(&columns, row.row, row.row)),
                });
                from = start + pieces.get(n).map_or(end, |piece| piece.span.start);
                (first, used) = (n, 0);
            }
            used += next;
        }
        units
    }

    /// A row in pieces that fit into this room: its columns, and a long text between its sentences.
    /// Each unit repeats the short texts of the first columns, as many as `labels`.
    fn pieces(
        &self,
        maker: &Maker<'_>,
        row: &Row<'a>,
        labels: usize,
        room: [usize; 2],
    ) -> Vec<Piece> {
        let table = self.table;
        let mut pieces = Vec::new();
        for (n, place) in row.places.iter().enumerate() {
            let column = place.column;
            // Up to the next column, without the space before it.
            let end = match row.places.get(n + 1) {
                Some(next) => row.text[..next.start].trim_end().len(),
                None => row.text.len(),
            };
            let mut words = String::new();
            if let Ok(at) = row.cells.binary_search_by_key(&column, |&(i, _)| i) {
                let cell = row.cells[at].1;
                if column >= labels || table.sheet.plain(cell).len() > REPEAT {
                    words = self.say(column, cell, !row.loose);
                }
            }
            let span = place.start..end;
            let cost = [maker.line(&words), maker.line(&row.text[span.clone()])];
            if cost[0] <= room[0] && cost[1] <= room[1] {
                pieces.push(Piece {
                    words,
                    cost,
                    span,
                    column,
                });
                continue;
            }
            let mut name = String::new();
            if !row.loose && !table.names[column].is_empty() {
                name = self.book.typed(table.name(column, NAME)) + ": ";
            }
            let most = room[0].min(room[1]).saturating_sub(maker.line(&name) + 1);
            let value = &row.text[place.value.clone()];
            let mut parts = maker.cut(value, most.max(1)).into_iter().peekable();
            let mut from = span.start;
            while let Some(part) = parts.next() {
                let at = |part| place.value.start + offset(value, part);
                let words = format!("{name}{part}");
                let cost = [maker.line(&words); 2];
                let next = parts.peek().map(|next| at(next));
                let end = next.map_or(end, |_| at(part) + part.len());
                pieces.push(Piece {
                    words,
                    cost,
                    span: from..end,
                    column,
                });
                from = next.unwrap_or(end);
            }
        }
        pieces
    }
}
