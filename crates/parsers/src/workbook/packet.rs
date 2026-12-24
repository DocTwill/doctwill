//! One passage with its evidence, and the bookkeeping that all passages of a workbook share.
use super::{
    Count, Measure,
    model::{Book, Cell, Kind},
    tally::Tally,
    words::spoken,
};
use crate::{
    spreadsheet::address,
    threads::{self, Crew},
};
use doctwill_core::{
    Sought, scripts, shorter_names,
    silent::{clear_around, clear_in, clear_json, without_forms},
};
use serde_json::{Map, Value, json};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{HashSet, VecDeque, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    mem::{replace, take},
    ops::Range,
    rc::Rc,
};

/// The most that one search unit holds, in the units of the caller's limit. An encoder averages
/// what it reads, so that a vector of a long passage is about nothing. The passage that a reader
/// gets is as long as the caller allows. The documentation promises 384, as for every format. The
/// units aim lower, for line ends come to what they are made of.
const PROMISED: usize = 384;
const UNIT: usize = 376;
/// The most that the names above a stretch take: half a unit, as for every format.
const NAMES: usize = PROMISED / 2;
/// How many lines of names are kept with their shorter ones, for the next search units.
const LINES: usize = 8;
/// What the fields of a packet take besides its text and its cells.
const FIXED: usize = 700;
/// What one cell takes besides its value and the name of its column.
pub(super) const CELL: usize = 20;

pub(super) fn letters(column: u32) -> String {
    let mut name = address(0, column);
    name.pop();
    name
}

pub(super) fn range(first: (u32, u32), last: (u32, u32)) -> String {
    if first == last {
        address(first.0, first.1)
    } else {
        format!("{}:{}", address(first.0, first.1), address(last.0, last.1))
    }
}

/// A cell of a packet: its sheet, its position there and the name of its column in the packet.
#[derive(Clone, Copy, Debug)]
pub struct CellRef {
    pub(super) sheet: u32,
    pub(super) cell: u32,
    pub(super) name: u32,
}

const UNNAMED: u32 = u32::MAX;

/// What a reader of a packet gets to know about one cell.
pub struct CellView<'a> {
    pub address: String,
    /// The stored value: plain digits, an ISO date or the text itself.
    pub value: Cow<'a, str>,
    /// What the sheet shows, where that is something else.
    pub shown: Option<&'a str>,
    /// The position of its column name in [`Packet::names`].
    pub name: Option<usize>,
    /// `cached` for the stored result of a formula, `missing` when there is none.
    pub source: Option<&'static str>,
}

/// A stretch of a passage, short enough for one vector.
#[derive(Clone, Debug, Default)]
pub struct Unit {
    /// What to search for: the words of the stretch below its titles and column names.
    pub text: String,
    /// The stretch itself, as bytes of the passage. The units of a passage cover all of it, except
    /// for long column names that it repeats from the first passage of its table.
    pub span: Range<usize>,
    /// The evidence for it, as positions in that of the packet.
    pub cites: Range<usize>,
    /// What a reader of the stretch alone would miss: the sheet and the titles above it, the names
    /// of its columns, and the label of a row that began before it.
    pub names: String,
    /// The first and the last cell, as row and column.
    pub(super) area: Option<[(u32, u32); 2]>,
    /// Whether the stretch shows its titles and names itself.
    pub(super) top: bool,
    /// A merged row label starts a new group here, even if two groups fit together.
    pub(super) group: bool,
    /// The title of the sheet as the text has it behind the name, if the table stands further down.
    pub(super) over: String,
}

/// A passage of a workbook and the evidence it stands on.
#[derive(Debug, Default)]
pub struct Packet {
    pub category: &'static str,
    pub kind: &'static str,
    pub context: Vec<String>,
    pub text: String,
    /// What to search for, where that is not the text itself.
    pub index: Option<String>,
    /// The same in parts, in the order of the passage. Empty when one vector is enough.
    pub units: Vec<Unit>,
    pub evidence: Vec<Value>,
    pub limitations: Vec<String>,
    /// The sheet of `cells`, for packets with data.
    pub sheet: Option<String>,
    pub cells: Vec<CellRef>,
    /// The part of the only cell, where its value is too long for one passage.
    pub part: Option<String>,
    pub names: Vec<String>,
    /// Further fields of `data`.
    pub data: Map<String, Value>,
    pub program: Option<Value>,
    pub nodes: Vec<Value>,
    /// The picture that all of the text below its first line was read in.
    pub(super) figure: Option<Value>,
    /// What the text, the index and the units start with, where other passages of the sheet do so
    /// as well.
    pub(super) lead: String,
    /// The title of the sheet as it stands behind that, if the table stands further down.
    pub(super) over: String,
    /// What the text and the whole packet take of the limits.
    pub(super) cost: (usize, usize),
}

/// Whether a text shows the title of the sheet that stands above another one as well: each part of it,
/// for others can stand between them there.
fn tells(text: &str, over: &str) -> bool {
    let mut parts = over.split(" › ").skip(1).peekable();
    parts.peek().is_some() && parts.all(|title| text.contains(&format!(" › {title}")))
}

impl Packet {
    /// The picture that the text was read in, with its place in the text in characters: all but the
    /// first line, which says on which sheet it stands.
    pub fn figure(&self) -> Option<Value> {
        let mut figure = self.figure.clone()?;
        let head = self.text.find('\n').map_or(0, |at| at + 1);
        let start = self.text[..head].chars().count();
        figure["span"] = json!([start, self.text.chars().count()]);
        Some(figure)
    }

    /// Leaves out the signs that no viewer shows, and says how many the passage had. The cells have
    /// lost theirs before.
    pub(super) fn clear(&mut self) -> usize {
        let units = self.units.iter_mut().map(|unit| &mut unit.span);
        let places = units.flat_map(|span| [&mut span.start, &mut span.end]);
        let count = clear_around(&mut self.text, places);
        let mut again = 0;
        for unit in &mut self.units {
            again += clear_in(&mut unit.text) + clear_in(&mut unit.names);
            if let Cow::Owned(words) = without_forms(&unit.text) {
                unit.text = words;
            }
        }
        let lists = self.context.iter_mut().chain(&mut self.names);
        let single = [&mut self.index, &mut self.sheet, &mut self.part]
            .into_iter()
            .flatten();
        again += lists.chain(single).map(clear_in).sum::<usize>();
        let values = self.evidence.iter_mut().chain(&mut self.nodes);
        let values = values
            .chain(self.data.values_mut())
            .chain(&mut self.program);
        again += values.map(clear_json).sum::<usize>();
        let words = self.index.as_deref().unwrap_or(&self.text);
        if let Cow::Owned(words) = without_forms(words) {
            self.index = Some(words);
        }
        match count {
            0 => again,
            _ => count,
        }
    }

    /// A text of this packet below another one of its sheet: without the name of the sheet, and
    /// without its title `over` if the other one shows it.
    fn rest<'t>(&self, text: &'t str, over: &str) -> Cow<'t, str> {
        let Some(rest) = text.strip_prefix(self.lead.as_str()) else {
            return text.into();
        };
        let rest = rest.strip_prefix('!').unwrap_or(rest);
        // The address of the cells can stand before the title.
        let cells = match rest.len() + self.lead.len() < text.len() {
            true => rest.find([' ', '\n']).unwrap_or(rest.len()),
            false => 0,
        };
        match rest[cells..].strip_prefix(over) {
            Some(below) if cells > 0 && !over.is_empty() => {
                format!("{}{below}", &rest[..cells]).into()
            }
            Some(below) if cells == 0 => title_of(below).into(),
            _ => title_of(rest).into(),
        }
    }

    fn absorb(&mut self, mut next: Packet) {
        let over = match tells(&self.text, &next.over) {
            true => std::mem::take(&mut next.over),
            false => String::new(),
        };
        if self.index.is_some() || next.index.is_some() {
            let mut index = self.index.take().unwrap_or_else(|| self.text.clone());
            index.push_str("\n\n");
            index.push_str(&next.rest(next.index.as_deref().unwrap_or(&next.text), &over));
            self.index = Some(index);
        }
        if !over.is_empty() {
            for unit in next.units.iter_mut().filter(|unit| unit.top) {
                (unit.top, unit.names) = (false, format!("{}{over}", next.lead));
            }
        }
        self.text.push_str("\n\n");
        let at = self.text.len();
        let rest = next.rest(&next.text, &over);
        let dropped = next.text.len() - rest.len();
        self.text.push_str(&rest);
        self.cost.0 += next.cost.0;
        self.cost.1 += next.cost.1;
        let cited = self.evidence.len();
        self.units.extend(next.units.into_iter().map(|unit| Unit {
            span: at + unit.span.start.saturating_sub(dropped)
                ..at + unit.span.end.saturating_sub(dropped),
            cites: unit.cites.start + cited..unit.cites.end + cited,
            ..unit
        }));
        let shift = self.names.len() as u32;
        self.cells.extend(next.cells.into_iter().map(|mut cell| {
            if cell.name != UNNAMED {
                cell.name += shift;
            }
            cell
        }));
        self.names.extend(next.names);
        self.evidence.extend(next.evidence);
        let lists = |own: &mut Value, mut more: Value| {
            if let (Some(own), Some(more)) = (own.as_array_mut(), more.as_array_mut()) {
                own.append(more);
            }
        };
        match (&mut self.program, next.program) {
            (Some(own), Some(mut more)) => {
                if more["partial"] == true {
                    own["partial"] = json!(true);
                }
                lists(&mut own["formulas"], more["formulas"].take());
            }
            (own, more) => *own = own.take().or(more),
        }
        for (key, more) in next.data {
            match self.data.get_mut(&key) {
                Some(own) => lists(own, more),
                None => _ = self.data.insert(key, more),
            }
        }
        for title in next.context {
            if !self.context.contains(&title) {
                self.context.push(title);
            }
        }
        for node in next.nodes {
            if !self.nodes.contains(&node) {
                self.nodes.push(node);
            }
        }
        for limit in next.limitations {
            if !self.limitations.contains(&limit) {
                self.limitations.push(limit);
            }
        }
    }
}

impl Book {
    pub(super) fn view(&self, entry: &CellRef) -> CellView<'_> {
        let sheet = &self.sheets[entry.sheet as usize];
        let cell = &sheet.cells[entry.cell as usize];
        let value = sheet.value(cell, self.dates);
        let shown = sheet.plain(cell);
        CellView {
            address: address(cell.row, cell.column),
            shown: (cell.kind != Kind::Missing && value != shown).then_some(shown),
            value,
            name: (entry.name != UNNAMED).then_some(entry.name as usize),
            source: match cell.kind {
                Kind::Missing => Some("missing"),
                _ if sheet.anchor(cell).is_some()
                    || sheet.formula(cell.row, cell.column).is_some() =>
                {
                    Some("cached")
                }
                _ => None,
            },
        }
    }

    /// The reference of a cell that belongs to this sheet.
    pub(super) fn refer(&self, sheet: usize, cell: &Cell, name: Option<usize>) -> CellRef {
        CellRef {
            sheet: sheet as u32,
            cell: self.sheets[sheet].position(cell) as u32,
            name: name.map_or(UNNAMED, |n| n as u32),
        }
    }
}

/// Where a part of a text begins in it.
pub(super) fn offset(text: &str, part: &str) -> usize {
    part.as_ptr() as usize - text.as_ptr() as usize
}

/// The cells stand in a text behind the name of their sheet, which takes `lead` bytes, so that an
/// answer can name them.
pub(super) fn placed(text: &str, lead: usize, cells: &str) -> String {
    match text.split_at(lead) {
        ("", rest) => format!("{cells}\n{rest}").trim_end().to_owned(),
        (sheet, rest) => format!("{sheet}!{cells}{rest}"),
    }
}

/// Where a text can end that has room up to `end`: outside of raised text, unless it begins with it.
fn outside(text: &str, end: usize) -> usize {
    match scripts::border(text, end) {
        0 => end,
        border => border,
    }
}

/// What stands below the name of a sheet, without the sign or the line end between them.
fn title_of(rest: &str) -> &str {
    rest.trim_start_matches(" › ").trim_start_matches('\n')
}

/// Whether the sum of the words of a text proves that it keeps a limit, or is far enough from it.
fn proven((count, sure): (usize, bool), limit: usize) -> bool {
    count <= limit && (sure || count <= limit - limit / 4)
}

/// Two texts that differ only in their line ends and spaces say the same.
fn gist(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    let words = text.split_whitespace();
    words.for_each(|word| word.hash(&mut hasher));
    hasher.finish()
}

/// A unit that is not full yet.
#[derive(Default)]
pub(super) struct Open {
    text: String,
    /// What stands above its stretch.
    pub names: String,
    /// What the names above its words take.
    head: usize,
    /// What its words and its stretch of the passage take.
    used: [usize; 2],
    /// Whether the stretch begins where the passage does, and not at the first line.
    top: bool,
    span: Option<Range<usize>>,
}

impl Open {
    /// The unit also shows what stands above its first line.
    pub fn show_top(&mut self, cost: usize) {
        (self.top, self.used[1]) = (true, cost);
    }

    /// Adds a line of the passage with its words.
    pub fn add(&mut self, words: &str, cost: [usize; 2], place: Range<usize>) {
        if !self.text.is_empty() && !words.is_empty() {
            self.text.push('\n');
        }
        self.text.push_str(words);
        self.used = [self.used[0] + cost[0], self.used[1] + cost[1]];
        match &mut self.span {
            Some(span) => span.end = place.end,
            None => self.span = Some(if self.top { 0 } else { place.start }..place.end),
        }
    }

    pub fn end(self) -> Option<Unit> {
        Some(Unit {
            text: self.text,
            span: self.span?,
            cites: 0..1,
            names: self.names,
            area: None,
            top: self.top,
            group: false,
            over: String::new(),
        })
    }
}

/// Passages that were made apart from the others.
pub(super) struct Apart {
    packets: Vec<Packet>,
    /// The number before that of their first id, and that of the last one.
    ids: [usize; 2],
}

/// Gives the evidence of a passage ids that are higher or lower by as much as these two differ.
fn renumber(packet: &mut Packet, from: usize, to: usize) {
    for place in &mut packet.evidence {
        let id = place["id"].as_str().and_then(|id| id.strip_prefix('g'));
        if let Some(id) = id.and_then(|id| id.parse::<usize>().ok()) {
            place["id"] = format!("g{}", id + to - from).into();
        }
    }
}

/// Calls `run` with threads that help to make passages, where each of them can measure by itself.
pub(super) fn crew<'c, 'm, R>(
    size: usize,
    measure: Measure<'m>,
    run: impl FnOnce(&Crew<'_, 'c, Maker<'m>>) -> R,
) -> R {
    let maker = match measure {
        Measure::Own(_) => None,
        Measure::Each(make) => Some(move || Maker::new(size, Measure::Each(make))),
    };
    threads::crew(3, maker, run)
}

/// Builds the passages of one workbook within the limits of the caller.
pub(super) struct Maker<'m> {
    pub packets: Vec<Packet>,
    /// What the text of a passage can take, and a packet with all its evidence.
    pub size: usize,
    pub budget: usize,
    /// What the words of a search unit can take, and the stretch of the passage that it stands for.
    /// A token of a worksheet is half as long as one of prose, so that two units of amounts and
    /// codes are no more to read than one of sentences.
    pub unit: usize,
    pub stretch: usize,
    /// Whether there are tags around raised and lowered text.
    pub tagged: bool,
    measure: Rc<Count<'m>>,
    tally: Tally<'m>,
    /// The lines of names that the last search units asked for, the newest one first.
    sought: RefCell<VecDeque<Sought>>,
    ids: usize,
}

impl<'m> Maker<'m> {
    pub fn new(size: usize, counts: Measure<'m>) -> Self {
        let measure = counts.count();
        Self {
            packets: Vec::new(),
            size,
            budget: size.saturating_mul(8).max(4096).saturating_sub(FIXED),
            unit: UNIT.min(size),
            stretch: 2 * UNIT,
            tagged: false,
            tally: Tally::new(measure.clone()),
            sought: RefCell::default(),
            measure,
            ids: 0,
        }
    }

    /// Begin after the evidence identifiers of the row passages already made.
    pub fn reserve_ids(&mut self, ids: usize) {
        self.ids = ids;
    }

    pub fn id(&mut self) -> String {
        self.ids += 1;
        format!("g{}", self.ids)
    }

    /// The passages that `work` makes, as if so many ids had been given before. None of them stays here.
    pub fn apart(&mut self, ids: usize, work: impl FnOnce(&mut Self)) -> Apart {
        let own = (take(&mut self.packets), replace(&mut self.ids, ids));
        work(self);
        let ids = [ids, self.ids];
        let packets = replace(&mut self.packets, own.0);
        self.ids = own.1;
        Apart { packets, ids }
    }

    /// The number of the id that `ahead` passages will have before the next one, if each of them takes one.
    pub fn after(&self, ahead: usize) -> usize {
        self.ids + ahead
    }

    /// Adds passages that were made apart. If other ids were given meanwhile than they were made
    /// for, they get the right ones. An id counts as part of the evidence, so nothing is added where
    /// the right ones are longer or shorter: whoever made them has to do it again.
    pub fn adopt(&mut self, mut apart: Apart) -> bool {
        let [before, last] = apart.ids;
        let end = self.ids + (last - before);
        if last > before && before != self.ids {
            let numbers = [before + 1, last, self.ids + 1, end];
            let digits = numbers.map(usize::ilog10);
            if digits.iter().any(|&n| n != digits[0]) {
                return false;
            }
            for packet in &mut apart.packets {
                renumber(packet, before, self.ids);
            }
        }
        self.ids = end;
        self.packets.append(&mut apart.packets);
        true
    }

    /// Note whether a text that is not that of a cell has tags around raised and lowered text.
    pub fn saw(&mut self, text: &str) {
        self.tagged |= matches!(scripts::untagged(text), Cow::Owned(_));
    }

    pub fn count(&self, text: &str) -> usize {
        self.tally.count(text)
    }

    /// The same for a text that others follow, so that the sum of all of them stands for the whole.
    /// It is measured itself where its words do not prove that it takes no more, as with the
    /// no-break spaces around the values of some sheets.
    pub fn whole(&self, text: &str) -> usize {
        match self.tally.total(text) {
            (count, true) => count,
            (count, false) => count.max((self.measure)(text)),
        }
    }

    /// A JSON string may be larger than the cell it describes. In
    /// particular each control code becomes a two- or six-byte escape.
    pub fn quoted(&self, text: &str) -> usize {
        if text.bytes().any(|b| b < 32 || matches!(b, b'"' | b'\\')) {
            let value = serde_json::to_string(text).expect("a string is JSON");
            self.count(&value)
        } else {
            self.count(text)
        }
    }

    /// What a long cell shows, in parts of this size. Where a raised text in it is longer than one of
    /// them, the parts have the `plain` form, for no part would have both of its tags.
    pub fn cell_parts<'t>(&self, shown: &'t str, plain: &'t str, room: usize) -> Vec<&'t str> {
        let parts = self.parts(shown, room);
        match parts.iter().all(|part| scripts::whole(part)) {
            true => parts,
            false => self.parts(plain, room),
        }
    }

    /// A cell appears in the passage, its index, and the evidence.
    /// When escaping alone exhausts that share, cut on character
    /// boundaries so even runs of control characters stay recoverable.
    fn parts<'t>(&self, text: &'t str, room: usize) -> Vec<&'t str> {
        let allowance = (self.budget / 3)
            .saturating_sub(self.size.saturating_sub(room))
            .max(6);
        if !text.bytes().any(|b| b < 32 || matches!(b, b'"' | b'\\'))
            || self.quoted(text) <= allowance
        {
            return self.cut(text, room);
        }
        let mut pieces = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let mut bytes = 0;
            let mut end = 0;
            for c in rest.chars() {
                bytes += match c {
                    '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
                    '\0'..='\u{1f}' => 6,
                    _ => c.len_utf8(),
                };
                if bytes > allowance {
                    break;
                }
                end += c.len_utf8();
            }
            let n = self.tally.reach(&rest[..end], room);
            let n = outside(rest, n).max(rest.chars().next().unwrap().len_utf8());
            let (part, tail) = rest.split_at(n);
            pieces.push(part);
            rest = tail;
        }
        pieces
    }

    /// Include the extra separator spaces of a standard JSON serializer.
    /// This also leaves room when values require JSON escapes.
    pub fn proof(&self, value: &Value) -> usize {
        let text = value.to_string();
        self.count(&text) + text.bytes().filter(|&b| matches!(b, b',' | b':')).count()
    }

    /// Measure the actual stored and displayed cell fields, including
    /// JSON escapes. Reserve FIXED for the outer packet and document ID.
    pub fn fits_row(&self, book: &Book, packet: &Packet) -> bool {
        let mut spent = self.quoted(&packet.text)
            + self.quoted(packet.index.as_deref().unwrap_or(&packet.text));
        spent += packet
            .nodes
            .iter()
            .chain(&packet.evidence)
            .chain(packet.data.values())
            .chain(&packet.program)
            .map(|v| self.proof(v))
            .sum::<usize>();
        let Some(room) = self.budget.checked_sub(spent) else {
            return false;
        };
        let mut cells = Vec::new();
        let field = |text: &mut Vec<u8>, key: &str, value: &str| {
            text.extend_from_slice(key.as_bytes());
            serde_json::to_writer(text, value).expect("a string is JSON");
        };
        for entry in &packet.cells {
            let cell = book.view(entry);
            field(&mut cells, "{\"cell\": ", &cell.address);
            field(&mut cells, ", \"value\": ", &cell.value);
            if let Some(shown) = cell.shown {
                field(&mut cells, ", \"shown\": ", shown);
            }
            if let Some(i) = cell.name {
                field(&mut cells, ", \"field\": ", &packet.names[i]);
            }
            if let Some(source) = cell.source {
                field(&mut cells, ", \"value_source\": ", source);
            }
            cells.extend_from_slice(b"}, ");
        }
        self.within(std::str::from_utf8(&cells).expect("JSON is UTF-8"), room)
    }

    /// What a line takes with its end. One without anything takes nothing.
    pub fn line(&self, text: &str) -> usize {
        match text {
            "" => 0,
            _ => self.count(text) + 1,
        }
    }

    /// Whether a text keeps the limit.
    pub fn fits(&self, text: &str) -> bool {
        self.within(text, self.size)
    }

    /// Whether a text keeps a limit. Where its words do not prove it, the text is measured as a
    /// whole, unless it is far from the limit. Each unit of a limit has at least one byte.
    fn within(&self, text: &str, limit: usize) -> bool {
        if text.len() <= limit {
            return true;
        }
        proven(self.tally.total(text), limit) || (self.measure)(text) <= limit
    }

    /// The start of a text that keeps the limit for certain.
    pub fn start<'t>(&self, text: &'t str, limit: usize) -> &'t str {
        let mut room = limit;
        loop {
            let piece = text[..self.end(text, room)].trim_end();
            if room == 0 || self.within(piece, limit) {
                return piece;
            }
            room -= room.div_ceil(8);
        }
    }

    /// Puts lines below a head, as many as one passage holds, and says which lines each text has.
    /// A line that is too long goes on in the next text.
    pub fn pack(&self, head: &str, lines: &[String]) -> Vec<(String, Range<usize>)> {
        let taken = self.count(head) + 1;
        let (head, room) = match taken * 3 > self.size * 2 {
            true => ("", self.size),
            false => (head, self.size - taken),
        };
        let start = |body: &str| match head {
            "" => body.to_owned(),
            _ => format!("{head}\n{body}"),
        };
        let mut texts: Vec<(String, Range<usize>)> = Vec::new();
        let (mut text, mut used, mut from) = (String::new(), 0, 0);
        for (i, line) in lines.iter().enumerate() {
            let cost = self.count(line) + 1;
            if used > 0 && used + cost > room {
                texts.push((take(&mut text), from..i));
                used = 0;
            }
            if cost > room {
                let mut pieces = self.cut(line, room);
                let plain;
                if !pieces.iter().all(|piece| scripts::whole(piece)) {
                    plain = scripts::plain_of(line);
                    pieces = self.cut(&plain, room);
                }
                texts.extend(pieces.into_iter().map(|piece| (start(piece), i..i + 1)));
                continue;
            }
            if used == 0 {
                (text, from) = (start(line), i);
            } else {
                text.push('\n');
                text.push_str(line);
            }
            used += cost;
        }
        if used > 0 {
            texts.push((text, from..lines.len()));
        }
        texts
    }

    /// The most tokens of a passage.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Cuts text into pieces that take at most this much, at the end of a line, a sentence or a
    /// word.
    pub fn cut<'t>(&self, text: &'t str, room: usize) -> Vec<&'t str> {
        let mut pieces = Vec::new();
        let mut rest = text.trim();
        while !rest.is_empty() {
            let (piece, after) = rest.split_at(self.end(rest, room));
            if !piece.trim().is_empty() {
                pieces.push(piece.trim());
            }
            rest = after.trim_start();
        }
        pieces
    }

    /// Where the first piece of a text ends.
    fn end(&self, text: &str, room: usize) -> usize {
        let end = self.tally.reach(text, room);
        if end == text.len() {
            return end;
        }
        let head = &text[..end];
        let least = end / 2;
        let sentence = |(i, mark): (usize, &str)| {
            let next = text[i + mark.len()..].chars().next();
            let ends = mark.len() > 1 || next.is_none_or(char::is_whitespace);
            (ends && i >= least).then_some(i + mark.len())
        };
        let end = head
            .rfind('\n')
            .filter(|&i| i >= least)
            .or_else(|| {
                head.rmatch_indices(['.', '!', '?', '。', '！', '？', ';', '；'])
                    .take_while(|&(i, _)| i >= least)
                    .find_map(sentence)
            })
            .or_else(|| head.rfind(char::is_whitespace).filter(|&i| i >= least))
            .unwrap_or(end);
        outside(text, end).max(text.chars().next().map_or(1, char::len_utf8))
    }

    /// Cuts a passage into units below the same head. Each line has its words for a search and its
    /// place in the passage.
    pub fn units(&self, text: &str, head: &str, lines: &[(String, Range<usize>)]) -> Vec<Unit> {
        let words = |i: usize, _: &str| Cow::Borrowed(lines[i].0.as_str());
        self.units_with(text, head, lines, words)
    }

    /// The same for lines whose words depend on what their unit says already.
    pub fn units_with<'l>(
        &self,
        text: &str,
        head: &str,
        lines: &'l [(String, Range<usize>)],
        words: impl Fn(usize, &str) -> Cow<'l, str>,
    ) -> Vec<Unit> {
        let mut units = Vec::new();
        let mut open = self.open(head);
        // The first unit shows what stands above the lines as well, unless that is a line itself.
        let top = text[..lines.first().map_or(0, |(_, place)| place.start)].trim_end();
        let top = match self.top(top) {
            Some(cost) => {
                open.show_top(cost);
                None
            }
            None => Some(0..top.len()),
        };
        let lines = lines.iter().enumerate();
        let lines = lines.map(|(i, (_, place))| (Some(i), place));
        for (line, place) in top.iter().map(|place| (None, place)).chain(lines) {
            let own = &text[place.clone()];
            let say = |open: &Open| match line {
                Some(i) => words(i, &open.text),
                None => Cow::Owned(own.to_owned()),
            };
            let cost = |words: &str| {
                let used = self.line(words);
                [used, if words == own { used } else { self.line(own) }]
            };
            let mut said = say(&open);
            let mut used = cost(&said);
            if open.span.is_some() && !self.takes(&open, used) {
                units.extend(replace(&mut open, self.open(head)).end());
                if matches!(said, Cow::Owned(_)) {
                    said = say(&open);
                    used = cost(&said);
                }
            }
            if self.takes(&open, used) {
                open.add(&said, used, place.clone());
                continue;
            }
            // A line that is longer than a unit is cut as it stands in the passage.
            let room = (self.unit - open.used[0]).min(self.stretch - open.used[1]);
            for piece in self.cut(own, room.max(1)) {
                let at = place.start + offset(own, piece);
                open.add(piece, used, at..at + piece.len());
                units.extend(replace(&mut open, self.open(head)).end());
            }
        }
        units.extend(open.end());
        units
    }

    /// What a text takes that stands above the lines of a unit, if it leaves them room.
    pub fn top(&self, text: &str) -> Option<usize> {
        Some(self.line(text)).filter(|used| used * 3 <= self.unit * 2)
    }

    /// A unit without anything in it. It repeats what a reader of it alone would miss.
    pub fn open(&self, head: &str) -> Open {
        let mut open = Open {
            names: head.to_owned(),
            ..Default::default()
        };
        if let Some(used) = self.top(head) {
            (open.text, open.head, open.used[0]) = (head.to_owned(), used, used);
        }
        open
    }

    /// A line of column names that takes at most this much, shortened where it takes more. None
    /// without room for all of them.
    pub fn shorter(&self, names: &str, room: usize) -> Option<String> {
        let own: Vec<_> = names.split(" | ").collect();
        let fits = |names: &[String]| self.count(&names.join(" | ")) <= room;
        Some(shorter_names(&own, fits)?.join(" | "))
    }

    /// Adds names of columns to what is searched, in the room that the words of a unit leave.
    pub fn name(&self, open: &mut Open, names: &str) {
        let room = self.unit.saturating_sub(open.used[0] + 1);
        self.add_names(&mut open.text, names, room);
    }

    /// Adds names of columns to a text that is searched, each of their words once, in this much room.
    pub fn add_names(&self, text: &mut String, names: &str, room: usize) {
        // No unit has more room than this for them.
        let size = |line: &str| self.tally.up_to(line, self.unit);
        let mut known = self.sought.borrow_mut();
        let at = known.iter().position(|line| line.is(names));
        let line = at.and_then(|at| known.remove(at));
        if known.len() == LINES {
            known.pop_back();
        }
        known.push_front(line.unwrap_or_else(|| Sought::new(names, size)));
        let names = known[0].within(room, size);
        if !text.is_empty() && !names.is_empty() {
            text.push('\n');
        }
        text.push_str(names);
    }

    /// The names above a stretch as far as there is room, the nearest ones first. Those of the
    /// columns leave the titles above them up to a third of it. `over` is the title of the sheet.
    fn names(&self, names: &str, over: &str) -> String {
        if names.len() <= NAMES || self.count(names) <= NAMES {
            return names.to_owned();
        }
        if !over.is_empty() && names.contains(over) {
            return self.names(&names.replacen(over, "", 1), "");
        }
        let (titles, columns) = names.rsplit_once('\n').unwrap_or(("", names));
        let most = NAMES - 1 - self.line(titles).min(NAMES / 3);
        let brief = columns.contains(" | ").then(|| {
            let beside = self.shorter(columns, most);
            beside.or_else(|| self.shorter(columns, NAMES - 1))
        });
        let brief = brief.flatten();
        let columns = brief.as_deref().unwrap_or(columns);
        let mut room = NAMES;
        let mut lines = Vec::new();
        for (n, line) in [columns].into_iter().chain(titles.rsplit('\n')).enumerate() {
            let line = match self.line(line) {
                cost if cost <= room => Some(line.into()),
                _ if n > 0 => self.nearest(line, room),
                _ => None,
            };
            let line = line.filter(|line: &Cow<'_, str>| !line.is_empty());
            if let Some(line) = line {
                room -= self.line(&line);
                lines.push(line);
            }
        }
        lines.reverse();
        lines.join("\n")
    }

    /// A line of titles that has no room without the outer ones, up to the first one with which it has.
    /// The name of the sheet stays.
    fn nearest(&self, line: &str, room: usize) -> Option<Cow<'static, str>> {
        let (sheet, mut rest) = line.split_once(" › ")?;
        while let Some((_, nearer)) = rest.split_once(" › ") {
            let short = format!("{sheet} › {nearer}");
            if self.line(&short) <= room {
                return Some(short.into());
            }
            rest = nearer;
        }
        None
    }

    /// Adds the names that a text writes as one word in the words that people use for them, where
    /// there is room.
    fn speak(&self, text: &mut String, limit: usize) {
        let names = spoken(text);
        let whole = format!("{text}\n{names}");
        if !names.is_empty() && self.within(&whole, limit) {
            *text = whole;
        }
    }

    /// Whether a unit has room for more: for words, and for the stretch of the passage that says
    /// them. A hit shows its reader the stretch, so that nobody would find what is beyond.
    pub fn takes(&self, open: &Open, cost: [usize; 2]) -> bool {
        open.used[0] + cost[0] <= self.unit && open.used[1] + cost[1] <= self.stretch
    }

    /// Whether a unit ends before rows that go together and take this much: it has no room for all of
    /// them, the next one has, and at least half of it is full.
    pub fn stops(&self, open: &Open, cost: [usize; 2]) -> bool {
        let full = 2 * open.used[0] >= self.unit || 2 * open.used[1] >= self.stretch;
        let fits = open.head + cost[0] <= self.unit && cost[1] <= self.stretch;
        full && fits && !self.takes(open, cost)
    }

    /// Joins small passages of data that stand next to each other on one sheet, from this one on.
    pub fn join(&mut self, from: usize) {
        let mut joined: Vec<Packet> = Vec::new();
        for mut packet in self.packets.split_off(from) {
            let told = joined
                .last()
                .is_some_and(|last| tells(&last.text, &packet.over));
            let again = if told { self.count(&packet.over) } else { 0 };
            if let Some(last) = joined.last_mut()
                && last.kind == packet.kind
                && last.sheet == packet.sheet
                && last.cost.0 + packet.cost.0 < self.size + again
                && last.cost.1 + packet.cost.1 <= self.budget + 2 * again
            {
                packet.cost.0 = packet.cost.0.saturating_sub(again);
                packet.cost.1 = packet.cost.1.saturating_sub(2 * again);
                last.absorb(packet);
            } else {
                joined.push(packet);
            }
        }
        self.packets.extend(joined);
    }

    /// Completes the passages, on several threads where there is much of them.
    pub fn finish(&mut self, crew: &Crew<'_, '_, Self>) {
        /// So many bytes of text take a few milliseconds.
        const MUCH: usize = 1 << 17;
        let mut packets = take(&mut self.packets);
        let bytes: usize = packets.iter().map(|packet| packet.text.len()).sum();
        if bytes < MUCH || !crew.helps() {
            self.complete(&mut packets);
            self.packets = packets;
            return;
        }
        let (count, tagged) = (packets.len(), self.tagged);
        let mut parts = Vec::with_capacity(count.div_ceil(16));
        let mut packets = packets.into_iter();
        while packets.len() > 0 {
            let mut part: Vec<_> = packets.by_ref().take(16).collect();
            parts.push(crew.give(move |maker: &mut Self| {
                maker.tagged = tagged;
                maker.complete(&mut part);
                part
            }));
        }
        drop(packets);
        self.packets.reserve_exact(count);
        for part in parts {
            let part = crew.take(self, part);
            self.packets.extend(part);
        }
    }

    /// Gives every passage its units, and joins those that are short enough together.
    fn complete(&self, packets: &mut [Packet]) {
        for packet in &mut *packets {
            let formulas = packet.kind == "formula";
            if formulas && let Some(index) = &mut packet.index {
                self.speak(index, self.size);
            }
            self.limit(packet);
            let index = packet.index.as_deref().unwrap_or(&packet.text);
            let near =
                |text: &str| text.len() <= self.stretch || self.tally.fits(text, self.stretch);
            // Few words can stand for many rows of amounts, which are too much for one hit.
            if (index.len() <= self.unit || self.tally.fits(index, self.unit))
                && near(&packet.text)
                && !packet.units.iter().any(|unit| unit.group)
            {
                packet.units.clear();
                continue;
            }
            if packet.units.is_empty() {
                packet.units = self.units_of(&packet.text);
            }
            let promised = PROMISED.min(self.size);
            // With what each one takes, and whether it is known to keep the promise.
            let mut joined: Vec<(Unit, usize, bool)> = Vec::new();
            for unit in take(&mut packet.units) {
                let total = self.tally.total(&unit.text);
                let mut cost = total.0;
                let over = joined
                    .last()
                    .filter(|(last, ..)| tells(&last.text, &unit.over));
                let over = over.map_or("", |_| &*unit.over);
                if !over.is_empty() {
                    cost = cost.saturating_sub(self.count(over));
                }
                let both = joined.last().and_then(|(last, used, _)| {
                    let stretch = last.span.start..unit.span.end.max(last.span.end);
                    let short = *used + cost < self.unit && near(&packet.text[stretch]);
                    // Where the sum proves nothing the text is measured: a unit that breaks the
                    // promise loses its end, and no search finds the words there.
                    (short && !unit.group)
                        .then(|| format!("{}\n\n{}", last.text, packet.rest(&unit.text, over)))
                        .filter(|text| self.within(text, promised))
                });
                match (joined.last_mut(), both) {
                    (Some((last, used, keeps)), Some(text)) => {
                        last.text = text;
                        last.span.end = unit.span.end.max(last.span.end);
                        last.cites.end = unit.cites.end.max(last.cites.end);
                        *used += cost + 1;
                        *keeps = true;
                    }
                    // A unit that stands alone says the title above it itself.
                    _ => joined.push((unit, total.0, proven(total, promised))),
                }
            }
            let count = joined.len();
            let joined = joined.into_iter().map(|(unit, _, keeps)| (unit, keeps));
            let (mut units, keeps): (Vec<_>, Vec<_>) = joined.unzip();
            // Line ends and spaces between two units belong to the first, up to the last one.
            for n in 1..count {
                let start = units[n].span.start;
                let own = &mut units[n - 1].span;
                let between = packet.text.get(own.end..start).unwrap_or("");
                if between.trim().is_empty() {
                    own.end += between.char_indices().next_back().map_or(0, |(at, _)| at);
                }
            }
            let mut seen = HashSet::from([gist(index)]);
            let mut known = (String::new(), String::new());
            for (unit, mut keeps) in units.iter_mut().zip(keeps) {
                // A table below another one shows its own titles, but not the name of its sheet.
                if unit.top {
                    unit.names.clone_from(&packet.lead);
                }
                if unit.span.start == 0 {
                    unit.names.clear();
                }
                // Most units have the names of the one before.
                if unit.names != known.0 {
                    let names = self.names(&unit.names, &unit.over);
                    known = (take(&mut unit.names), names);
                }
                unit.names.clone_from(&known.1);
                // Rows without words have the same titles and names, so that only their cells tell
                // them apart. A search can do nothing with two units that say the same.
                if count > 1 && !seen.insert(gist(&unit.text)) {
                    keeps = false;
                    unit.text = match unit.area {
                        Some([first, last]) => {
                            let lead = match unit.text.starts_with(&packet.lead) {
                                true => packet.lead.len(),
                                false => 0,
                            };
                            placed(&unit.text, lead, &range(first, last))
                        }
                        None => format!("{}\n{}", unit.text, &packet.text[unit.span.clone()]),
                    };
                }
                if formulas {
                    self.speak(&mut unit.text, promised);
                }
                if (formulas || !keeps) && !self.within(&unit.text, promised) {
                    unit.text.truncate(self.start(&unit.text, promised).len());
                }
            }
            packet.units = units;
        }
        packets.iter_mut().for_each(|packet| self.searched(packet));
    }

    /// Raised and lowered text in the words to search for: `m2` and `10^3`, as people type them.
    fn searched(&self, packet: &mut Packet) {
        let typed = |text: &str, limit: usize| {
            if !self.tagged && !scripts::signed(text) {
                return None;
            }
            let Cow::Owned(typed) = scripts::typed_of(text) else {
                return None;
            };
            let fits = |text: &str| self.within(text, limit);
            if fits(&typed) {
                return Some(typed);
            }
            // `10^2` and `m2` can take more room than `10²` and `㎡`, but never more than a tag.
            let read = |text: &str| scripts::typed_of(text).into_owned();
            let view = |first| scripts::partly(text, first, read);
            scripts::fitted(scripts::costs(text), view, fits).or_else(|| {
                match scripts::untagged(text) {
                    Cow::Borrowed(_) => None,
                    Cow::Owned(marks) => Some(scripts::typed(&marks).into_owned()),
                }
            })
        };
        let index = typed(packet.index.as_deref().unwrap_or(&packet.text), self.size);
        packet.index = index.or(packet.index.take());
        for unit in &mut packet.units {
            if let Some(text) = typed(&unit.text, PROMISED.min(self.size)) {
                unit.text = text;
            }
        }
    }

    /// Holds the text of a packet and what to search for to the limit. The lines were counted one
    /// by one, and a tokenizer can need a little more for all of them.
    fn limit(&self, packet: &mut Packet) {
        if !self.fits(&packet.text) {
            let end = self.start(&packet.text, self.size).len();
            packet.text.truncate(end);
            packet.units.retain(|unit| unit.span.start < end);
            for unit in &mut packet.units {
                unit.span.end = unit.span.end.min(end);
            }
            packet.limitations.push(
                "The end of the text is left out, because it is longer than the limit.".into(),
            );
        }
        if let Some(index) = &mut packet.index
            && !self.fits(index)
        {
            index.truncate(self.start(index, self.size).len());
            packet
                .limitations
                .push("The index text has been shortened to fit the packet.".into());
        }
    }

    /// The units of a text that is searched for as it is. Its first line says what it is about.
    pub fn units_of(&self, text: &str) -> Vec<Unit> {
        let (mut lines, mut at) = (Vec::new(), 0);
        for line in text.split('\n') {
            lines.push((line.to_owned(), at..at + line.len()));
            at += line.len() + 1;
        }
        match lines.len() {
            1 => self.units(text, "", &lines),
            _ => self.units(text, &lines[0].0, &lines[1..]),
        }
    }
}

pub(super) fn node(id: &str, kind: &str, title: &str, signal: &str, source: Value) -> Value {
    json!({"id": id, "kind": kind, "title": title, "source": source, "signal": signal})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passages_are_the_same_from_several_threads() {
        let packets = || {
            (0..400).map(|n| {
                let line = |at: usize| match (n + at) % 7 {
                    0 => format!("Sheet{n}!A{at}: total<sup>{at}</sup> of SalesByRegion"),
                    _ => format!("{at} | pump {} | {}.50", (n * at) % 13, at * 37),
                };
                let text: Vec<_> = (0..n % 150).map(line).collect();
                Packet {
                    kind: ["row", "formula"][n % 2],
                    index: (n % 3 == 0).then(|| text.join(" ")),
                    text: text.join("\n"),
                    ..Default::default()
                }
            })
        };
        let finished = |counts: Measure<'_>| {
            crew(600, counts, |crew| {
                let mut maker = Maker::new(600, counts);
                maker.tagged = true;
                maker.packets = packets().collect();
                maker.finish(crew);
                format!("{:?}", maker.packets)
            })
        };
        let count = |text: &str| text.len().div_ceil(4);
        let one = finished(Measure::Own(&count));
        for part in [
            "units: [Unit",
            "The end of the text is left out",
            "The index text",
        ] {
            assert!(one.contains(part), "{part}");
        }
        assert!(one == finished(Measure::Each(&|| Box::new(count))));
    }

    #[test]
    fn passages_that_were_made_apart_get_the_ids_that_are_next() {
        let count = |text: &str| text.len();
        let mut maker = Maker::new(600, Measure::Own(&count));
        let add = |maker: &mut Maker<'_>, ids: usize| {
            for _ in 0..ids {
                let evidence = vec![json!({"id": maker.id(), "sheet": "g7"})];
                maker.packets.push(Packet {
                    evidence,
                    ..Default::default()
                });
            }
        };
        add(&mut maker, 2);
        // They were made for the ids after so many, and are so many.
        let mut adopt = |ids: usize, count: usize| {
            let apart = maker.apart(ids, |maker| add(maker, count));
            let packets = maker.packets.len();
            let done = maker.adopt(apart);
            assert_eq!(maker.packets.len(), packets + if done { count } else { 0 });
            done
        };
        assert!(adopt(2, 1) && adopt(8, 1) && adopt(0, 2) && adopt(5, 0));
        // The others are as long, or nothing is added.
        assert!(!adopt(9, 1) && !adopt(8, 2) && !adopt(99, 1) && adopt(5, 3));
        assert!(!adopt(8, 1) && !adopt(8, 2) && adopt(12, 1) && adopt(9, 1));
        assert!(!adopt(98, 2) && adopt(98, 1) && !adopt(99, 1));
        let packets = maker.packets.iter().enumerate();
        for (n, packet) in packets {
            assert_eq!(
                packet.evidence[0],
                json!({"id": format!("g{}", n + 1), "sheet": "g7"})
            );
        }
        assert_eq!((maker.packets.len(), maker.after(3)), (12, 15));
    }
}
