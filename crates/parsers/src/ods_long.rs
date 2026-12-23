//! Spreadsheets whose body is longer than the bounds of a tree.
//!
//! The body of a spreadsheet is one tree, which has room for about 1.3 million cells. A longer one is
//! read from a copy that keeps to the bounds. The copy lacks cells that hold nothing and the rows of
//! hidden sheets. Where this is not enough, a sheet ends with the last row that fits, and a mark at
//! its start names the first one that is missing.
//!
//! What follows a sheet gets a part of the room, too, as with the other limits: up to an eighth of
//! what the sheet could have had. The copy is made in one go. So a sheet first takes all there is,
//! and gives rows back when something behind it needs them.
use crate::{
    long_sheets::{END, ROW, SEARCHED, Steps, end as marked},
    odf::Element,
    office::encoding::needs_conversion,
    room::{End, Limit},
    tree::{self, MAX_NODES},
    visibility::{Raw, local},
};
use doctwill_core::{Error, Limits, Result, cancel, invalid};
use quick_xml::{
    Reader, Writer,
    events::{BytesStart, Event},
};
use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Read, Seek, Write},
    ops::Range,
};
use zip::ZipArchive;

const BODY: &str = "content.xml";
/// The names of open elements take up no more than this.
const NAMES: usize = 1 << 20;
/// The limits that end a sheet here. The mark gives the number of one.
const LIMITS: [&str; 3] = ["xml_nodes", "xml_part_bytes", "max_archive_bytes"];
const NONE: Limit = (LIMITS[0], 0);

/// The body of a spreadsheet. `others` is the size of the other parts of its package.
pub(crate) fn text<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    limits: &Limits,
    others: u64,
) -> Result<String> {
    let part = zip.by_name(BODY).map_err(invalid)?;
    let (size, allowed) = (part.size(), tree::allowed(part.compressed_size()));
    drop(part);
    let most = limits.max_archive_bytes;
    let left = (most as u64).saturating_sub(others);
    let whole = match size <= left {
        true => tree::text(zip, BODY),
        false => Err(Error::Limit("max_archive_bytes", most)),
    };
    let limit = match allowed < left {
        true => ("xml_part_bytes", allowed as usize),
        false => ("max_archive_bytes", most),
    };
    let room = Room::new(allowed.min(left) as usize, limit);
    match &whole {
        Ok(xml) => match fit(xml, room)? {
            Some(short) => Ok(short),
            None => whole,
        },
        Err(Error::Limit(..)) if size <= (most as u64).saturating_mul(SEARCHED) => {
            let part = zip.by_name(BODY).map_err(invalid)?;
            // The checksum is compared by the read behind the last byte.
            let from = BufReader::with_capacity(256 << 10, part.take(size.saturating_add(1)));
            let short = shorten(from, room);
            cancel::check()?;
            match short {
                Ok(Some(short)) => Ok(short),
                _ => whole,
            }
        }
        _ => whole,
    }
}

/// A copy of a body with more nodes than a tree may have.
fn fit(xml: &str, room: Room) -> Result<Option<String>> {
    let xml = xml.as_bytes();
    let tags = memchr::memchr_iter(b'<', xml);
    // Each of them can stand for a text and an element, as in `a<b/>`.
    let most = MAX_NODES as usize;
    if xml.len() < 2 * most || tags.clone().count() * 2 < most {
        return Ok(None);
    }
    let nodes = tags.map(|at| {
        let text = at > 0 && xml[at - 1] != b'>';
        usize::from(text) + usize::from(xml.get(at + 1) != Some(&b'/'))
    });
    if nodes.sum::<usize>() < most {
        return Ok(None);
    }
    let short = shorten(xml, room);
    cancel::check()?;
    Ok(short.unwrap_or_default())
}

/// Where a sheet of the copy ends, if it lacks rows, and whether one of them held something. Nobody
/// knows which of them are hidden, so nothing may come to show there.
pub(super) fn end(table: Element<'_>) -> Option<(End, bool)> {
    let mark = table.first_child()?.pi()?;
    let mark = format!("{} {}", mark.target, mark.value?);
    let mut words = marked(&mark)?.split(' ');
    let mut number = || words.next()?.parse::<usize>().ok();
    let (row, lost, name, value) = (number()?, number()?, number()?, number()?);
    let end = End {
        row: row.checked_sub(1)? as u32,
        limit: (LIMITS.get(name)?, value),
    };
    Some((end, lost > 0))
}

/// The mark has the same length for every row. Row 0 stands for none.
fn mark(row: u32, lost: bool, (name, value): Limit) -> String {
    let name = LIMITS.iter().position(|limit| *limit == name);
    let (name, lost) = (name.unwrap_or_default(), u8::from(lost));
    format!("<?{} {row:010} {lost} {name} {value:020}?>", *END)
}

/// What a piece of the copy takes up.
#[derive(Clone, Copy, Default)]
struct Size {
    nodes: usize,
    bytes: usize,
}

impl Size {
    fn plus(self, more: Self) -> Self {
        Self {
            nodes: self.nodes + more.nodes,
            bytes: self.bytes + more.bytes,
        }
    }

    fn less(self, some: Self) -> Self {
        Self {
            nodes: self.nodes - some.nodes,
            bytes: self.bytes - some.bytes,
        }
    }
}

/// The most that the copy may take up, and the limit that bounds its bytes.
#[derive(Clone, Copy)]
struct Room {
    most: Size,
    limit: Limit,
}

impl Room {
    fn new(bytes: usize, limit: Limit) -> Self {
        let nodes = MAX_NODES as usize;
        Self {
            most: Size { nodes, bytes },
            limit,
        }
    }
}

/// A row that has found room. It may have to give it back.
struct Row {
    start: usize,
    bytes: u32,
    nodes: u32,
    /// Its number, from one
    at: u32,
    filled: bool,
}

impl Row {
    fn size(&self) -> Size {
        Size {
            nodes: self.nodes as usize,
            bytes: self.bytes as usize,
        }
    }
}

struct Sheet {
    /// Where its mark stands
    mark: usize,
    /// What it could have
    room: Size,
    rows: Vec<Row>,
    /// The places of the rows that went, the last one first
    gone: Vec<Range<usize>>,
    /// How many rows stay whatever follows. This is known once something follows.
    kept: usize,
    /// The limit that ends the sheet. It takes no more rows then.
    cut: Option<Limit>,
    /// The first row that is missing, and whether one of those held something
    lacking: Option<u32>,
    lost: bool,
}

/// The copy while it is made.
struct Copy {
    room: Room,
    used: Size,
    text: Vec<u8>,
    sheets: Vec<Sheet>,
    /// Those that got rows, in their order
    filled: Vec<usize>,
    /// Those that may have rows to give, the last one first, and what these take up
    givers: Vec<usize>,
    spare: Size,
}

impl Copy {
    fn beyond(&self, more: Size) -> Option<Limit> {
        let (used, most) = (self.used.plus(more), self.room.most);
        match used.nodes > most.nodes {
            true => Some(("xml_nodes", most.nodes)),
            false => (used.bytes > most.bytes).then_some(self.room.limit),
        }
    }

    /// Whether there is room for so much more, or the limit that is reached. Rows go that only stay
    /// as long as nothing else needs their room.
    fn fits(&mut self, more: Size) -> std::result::Result<(), Limit> {
        while let Some(limit) = self.beyond(more) {
            let Some(&giver) = self.givers.last() else {
                return Err(limit);
            };
            let sheet = &self.sheets[giver];
            if sheet.rows.len() <= sheet.kept {
                self.givers.pop();
            } else if let Some(size) = self.give(giver, limit) {
                self.spare = self.spare.less(size);
            }
        }
        Ok(())
    }

    /// Takes the last row of a sheet away.
    fn give(&mut self, sheet: usize, limit: Limit) -> Option<Size> {
        let sheet = &mut self.sheets[sheet];
        let row = sheet.rows.pop()?;
        sheet.cut.get_or_insert(limit);
        sheet.lacking = Some(row.at);
        sheet.lost |= row.filled;
        let end = row.start + row.bytes as usize;
        match sheet.gone.last_mut().filter(|place| place.start == end) {
            Some(place) => place.start = row.start,
            None => sheet.gone.push(row.start..end),
        }
        self.used = self.used.less(row.size());
        Some(row.size())
    }

    /// Writes something that is no row. It has to stay, so any row can go for it. False if there is
    /// no room even so.
    fn frame(&mut self, event: Event<'_>, nodes: usize) -> Result<bool> {
        let start = self.text.len();
        Writer::new(&mut self.text).write_event(event)?;
        Ok(self.framed(start, nodes))
    }

    fn framed(&mut self, start: usize, nodes: usize) -> bool {
        let bytes = self.text.len() - start;
        let more = Size { nodes, bytes };
        while let Err(limit) = self.fits(more) {
            let Some(&last) = self.filled.last() else {
                return false;
            };
            if self.give(last, limit).is_none() {
                self.filled.pop();
            }
        }
        self.used = self.used.plus(more);
        true
    }

    /// Begins a sheet. Nobody reads the rows of one that does not show, so it ends at once.
    fn sheet(&mut self, tag: Event<'_>, shows: bool) -> Result<bool> {
        self.share();
        let start = self.text.len();
        Writer::new(&mut self.text).write_event(tag)?;
        let place = self.text.len();
        self.text.extend_from_slice(mark(0, false, NONE).as_bytes());
        let stays = self.framed(start, 2);
        self.sheets.push(Sheet {
            mark: place,
            room: self.room.most.less(self.used.less(self.spare)),
            rows: Vec::new(),
            gone: Vec::new(),
            kept: 0,
            cut: (!shows).then_some(NONE),
            lacking: None,
            lost: false,
        });
        Ok(stays)
    }

    /// Finds the rows of the last sheet that can go. An eighth of its room is for what follows it.
    fn share(&mut self) {
        let Some(sheet) = self.sheets.last_mut() else {
            return;
        };
        let (mut own, room) = (Size::default(), sheet.room);
        for row in &sheet.rows {
            own = own.plus(row.size());
        }
        let most = Size {
            nodes: room.nodes - room.nodes / 8,
            bytes: room.bytes - room.bytes / 8,
        };
        sheet.kept = sheet.rows.len();
        for row in sheet.rows.iter().rev() {
            if own.nodes <= most.nodes && own.bytes <= most.bytes {
                break;
            }
            sheet.kept -= 1;
            own = own.less(row.size());
            self.spare = self.spare.plus(row.size());
        }
        self.givers.push(self.sheets.len() - 1);
    }

    /// Whether nothing is to be learned from the other rows of the sheet at hand.
    fn done(&self) -> bool {
        (self.sheets.last()).is_some_and(|sheet| sheet.cut.is_some() && sheet.lost)
    }

    fn row(&mut self, line: &Line) {
        let Some(last) = self.sheets.len().checked_sub(1) else {
            return;
        };
        let at = u32::try_from(line.at).unwrap_or(u32::MAX);
        if self.sheets[last].cut.is_none() {
            let more = Size {
                nodes: line.nodes,
                bytes: line.text.len(),
            };
            let full = match line.long {
                true => Err(self.room.limit),
                false => self.fits(more),
            };
            match full {
                Ok(()) => {
                    let sheet = &mut self.sheets[last];
                    if sheet.rows.is_empty() {
                        self.filled.push(last);
                    }
                    sheet.rows.push(Row {
                        start: self.text.len(),
                        bytes: more.bytes as u32,
                        nodes: more.nodes as u32,
                        at,
                        filled: line.filled,
                    });
                    self.text.extend_from_slice(&line.text);
                    self.used = self.used.plus(more);
                    return;
                }
                Err(limit) => self.sheets[last].cut = Some(limit),
            }
        }
        self.sheets[last].lacking.get_or_insert(at);
        self.sheets[last].lost |= line.filled;
    }

    /// The copy without the rows that went.
    fn finish(self) -> Result<String> {
        let mut text = self.text;
        for sheet in &self.sheets {
            if let (Some(row), Some(limit)) = (sheet.lacking, sheet.cut) {
                let mark = mark(row, sheet.lost, limit);
                text[sheet.mark..][..mark.len()].copy_from_slice(mark.as_bytes());
            }
        }
        let (mut from, mut to) = (0, 0);
        let gone = self.sheets.iter().flat_map(|sheet| sheet.gone.iter().rev());
        for place in gone {
            text.copy_within(from..place.start, to);
            to += place.start - from;
            from = place.end;
        }
        text.copy_within(from.., to);
        text.truncate(text.len() - from + to);
        String::from_utf8(text).map_err(invalid)
    }
}

/// How many rows or cells an element stands for.
fn count(text: &str) -> Option<usize> {
    text.parse::<usize>().ok().map(|count| count.max(1))
}

/// The row before a cell that may hold nothing.
struct Before {
    bytes: usize,
    nodes: usize,
    filled: bool,
    /// How many cells that hold nothing stand there, with this one
    blank: usize,
}

/// The row at hand.
#[derive(Default)]
struct Line {
    text: Vec<u8>,
    nodes: usize,
    /// Its number, from one, and that of the next one
    at: usize,
    next: usize,
    /// It holds something, or a merged area reaches into it.
    filled: bool,
    /// It is longer than any real one, and its text is of no use.
    long: bool,
    /// Cells so far that hold nothing. They are only written when another one follows.
    blank: usize,
    name: String,
    /// The cell at hand holds nothing so far.
    open: Option<Before>,
}

impl Line {
    /// False if the row does not say how many it stands for.
    fn begin(&mut self, tag: &BytesStart<'_>) -> bool {
        let equal = Raw::of(tag).find(|(name, _)| local(name) == "number-rows-repeated");
        let Some(equal) = equal.map_or(Some(1), |(_, value)| count(value)) else {
            return false;
        };
        self.at = self.next;
        self.next = self.next.saturating_add(equal);
        self.text.clear();
        (self.nodes, self.blank) = (0, 0);
        (self.filled, self.long) = (false, false);
        true
    }

    fn add(&mut self, event: Event<'_>, nodes: usize) -> Result<()> {
        self.open = None;
        if !self.long {
            Writer::new(&mut self.text).write_event(event)?;
            self.nodes += nodes;
            self.long = self.text.len() > ROW;
        }
        Ok(())
    }

    /// Takes a cell, or the start of one. False if it does not say how many it stands for.
    fn cell(&mut self, tag: &BytesStart<'_>, event: Event<'_>) -> Result<bool> {
        let (mut equal, mut blank) = (1, true);
        for (name, value) in Raw::of(tag) {
            match local(name) {
                "number-columns-repeated" => match count(value) {
                    Some(n) => equal = n,
                    None => return Ok(false),
                },
                "style-name" | "content-validation-name" | "protect" | "protected" => (),
                "number-columns-spanned" | "number-rows-spanned" => blank &= value == "1",
                _ => blank = false,
            }
        }
        self.filled |= local(tag.name().as_ref()) == "covered-table-cell";
        if blank && self.blank == 0 {
            self.name.clear();
            self.name.push_str(tag.name().as_ref());
        }
        let before = blank.then(|| Before {
            bytes: self.text.len(),
            nodes: self.nodes,
            filled: self.filled,
            blank: self.blank.saturating_add(equal),
        });
        if let (Some(before), Event::Empty(_)) = (&before, &event) {
            self.blank = before.blank;
            return Ok(true);
        }
        self.filled = true;
        let (name, blank) = (&self.name, std::mem::take(&mut self.blank));
        if blank > 0 && !self.long {
            match blank {
                1 => write!(self.text, "<{name}/>")?,
                // The reader takes the attribute by this name, whatever stands in front of it.
                n => write!(self.text, "<{name} number-columns-repeated=\"{n}\"/>")?,
            }
            self.nodes += 1;
        }
        self.add(event, 1)?;
        self.open = before;
        Ok(true)
    }

    /// Takes the end of an element in a cell, or of the cell.
    fn end(&mut self, event: Event<'_>) -> Result<()> {
        let Some(before) = self.open.take() else {
            return self.add(event, 0);
        };
        self.text.truncate(before.bytes);
        (self.nodes, self.filled, self.blank) = (before.nodes, before.filled, before.blank);
        Ok(())
    }
}

/// What an open element is to the copy.
#[derive(Clone, Copy, PartialEq)]
enum Level {
    /// It stands above or beside the sheets.
    Outside,
    /// A sheet or a group of rows in it. Rows stand in it.
    Rows,
    /// Another part of a sheet
    Inside,
    Row,
    Cell,
    /// The copy lacks it with all it holds.
    Gone,
}

/// The names of the styles that hide a sheet, as far as they are known.
#[derive(Default)]
struct Hidden {
    names: HashSet<String>,
    /// The style at hand
    name: Option<String>,
}

impl Hidden {
    fn see(&mut self, name: &str, tag: &BytesStart<'_>) {
        match name {
            "style" => {
                let (mut own, mut table) = (None, false);
                for (name, value) in Raw::of(tag) {
                    match local(name) {
                        "name" => own = Some(value),
                        "family" => table = value == "table",
                        _ => (),
                    }
                }
                self.name = own.filter(|_| table).map(str::to_owned);
            }
            "table-properties" => {
                let hides = |(name, value)| local(name) == "display" && value == "false";
                if Raw::of(tag).any(hides) {
                    self.names.extend(self.name.take());
                }
            }
            _ => (),
        }
    }

    fn sheet(&self, tag: &BytesStart<'_>) -> bool {
        Raw::of(tag).any(|(name, value)| match local(name) {
            "display" => value == "false",
            "style-name" => self.names.contains(value),
            _ => false,
        })
    }
}

/// A copy of a body within so much room. Nothing where the copy would lack more than rows.
fn shorten(mut from: impl BufRead, room: Room) -> Result<Option<String>> {
    if needs_conversion(from.fill_buf()?) {
        return Ok(None);
    }
    let mut xml = Reader::from_reader(Steps { from, left: ROW });
    let mut copy = Copy {
        room,
        // The tree has a node above the first element.
        used: Size { nodes: 1, bytes: 0 },
        text: Vec::new(),
        sheets: Vec::new(),
        filled: Vec::new(),
        givers: Vec::new(),
        spare: Size::default(),
    };
    let (mut line, mut hidden) = (Line::default(), Hidden::default());
    let (mut levels, mut body) = (vec![Level::Outside], false);
    let (mut buffer, mut names) = (Vec::new(), 0);
    // Texts one after the other are one node.
    let mut words = false;
    loop {
        cancel::check()?;
        buffer.clear();
        xml.get_mut().left = ROW;
        let event = xml.read_event_into(&mut buffer).map_err(invalid)?;
        let Some(&level) = levels.last() else {
            return Ok(None);
        };
        let stays = match &event {
            Event::Eof => break,
            Event::DocType(_) => return Ok(None),
            // Nobody reads them, and texts around them are the same text.
            Event::Comment(_) | Event::PI(_) => continue,
            Event::Decl(_) => copy.frame(event.borrow(), 0)?,
            Event::Start(tag) | Event::Empty(tag) => {
                words = false;
                let empty = matches!(event, Event::Empty(_));
                let name = tag.name();
                let name = local(name.as_ref());
                let next = match (level, name) {
                    (Level::Gone, _) => Level::Gone,
                    (Level::Outside, "table") if body && !empty => Level::Rows,
                    // A list of source ranges, and copies of tables in other files
                    (Level::Outside, "consolidation" | "dde-links") => Level::Gone,
                    (Level::Outside, _) => Level::Outside,
                    (Level::Rows, "table-row") if copy.done() => Level::Gone,
                    (Level::Rows, "table-row") => Level::Row,
                    (Level::Rows, "table-rows" | "table-row-group" | "table-header-rows") => {
                        Level::Rows
                    }
                    (Level::Rows | Level::Inside, _) => Level::Inside,
                    (Level::Row, "table-cell" | "covered-table-cell") => Level::Cell,
                    (Level::Row, _) => Level::Gone,
                    (Level::Cell, _) => Level::Cell,
                };
                if !empty {
                    levels.push(next);
                    names += tag.name().as_ref().len();
                    if names + levels.len() > NAMES {
                        return Ok(None);
                    }
                }
                match (level, next) {
                    (_, Level::Gone) => true,
                    (_, Level::Row) => {
                        let known = line.begin(tag);
                        line.add(event.borrow(), 1)?;
                        if empty {
                            copy.row(&line);
                        }
                        known
                    }
                    (Level::Row, _) => line.cell(tag, event.borrow())?,
                    (Level::Cell, _) => {
                        line.add(event.borrow(), 1)?;
                        true
                    }
                    (Level::Outside, Level::Rows) => {
                        line.next = 1;
                        copy.sheet(event.borrow(), !hidden.sheet(tag))?
                    }
                    (Level::Outside, _) => {
                        body |= name == "body";
                        hidden.see(name, tag);
                        copy.frame(event.borrow(), 1)?
                    }
                    _ => copy.frame(event.borrow(), 1)?,
                }
            }
            Event::End(tag) => {
                words = false;
                levels.pop();
                names -= tag.name().as_ref().len();
                match level {
                    Level::Gone => true,
                    Level::Row => {
                        line.add(event.borrow(), 0)?;
                        copy.row(&line);
                        true
                    }
                    Level::Cell => {
                        line.end(event.borrow())?;
                        true
                    }
                    _ => copy.frame(event.borrow(), 0)?,
                }
            }
            // Around the first element stands nothing but blanks.
            Event::Text(_) if levels.len() == 1 => continue,
            Event::Text(_) | Event::CData(_) | Event::GeneralRef(_) => {
                let more = usize::from(!std::mem::replace(&mut words, true));
                match level {
                    Level::Cell => {
                        line.add(event.borrow(), more)?;
                        true
                    }
                    Level::Outside | Level::Inside => copy.frame(event.borrow(), more)?,
                    _ => true,
                }
            }
        };
        if !stays {
            return Ok(None);
        }
    }
    match levels.len() {
        1 if body => copy.finish().map(Some),
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPACES: &str = "xmlns:o=\"office\" xmlns:t=\"table\" xmlns:x=\"text\" xmlns:s=\"style\"";

    fn body(sheets: &str) -> String {
        format!(
            "<o:document-content {SPACES}><o:body><o:spreadsheet>{sheets}</o:spreadsheet></o:body>\
             </o:document-content>"
        )
    }

    fn room(nodes: usize, bytes: usize) -> Room {
        Room {
            most: Size { nodes, bytes },
            limit: ("xml_part_bytes", bytes),
        }
    }

    fn copy(xml: &str, nodes: usize, bytes: usize) -> Option<String> {
        let copy = shorten(xml.as_bytes(), room(nodes, bytes)).unwrap()?;
        let used = crate::tree::Document::parse(&copy).unwrap();
        assert!(used.descendants().count() <= nodes && copy.len() <= bytes);
        Some(copy)
    }

    /// The rows of a sheet and where it ends
    type Rows = (Vec<String>, Option<(End, bool)>);

    fn rows(copy: &str) -> Vec<Rows> {
        let tree = crate::tree::Document::parse(copy).unwrap();
        let sheets = (tree.descendants()).filter(|n| n.tag_name().name() == "table");
        let words = |sheet: Element<'_>| {
            let rows = (sheet.descendants()).filter(|n| n.tag_name().name() == "table-row");
            let words = rows.map(|row| {
                let words = row.descendants().filter(|n| n.is_text());
                words.filter_map(|n| n.text()).collect::<String>()
            });
            words.collect()
        };
        sheets.map(|sheet| (words(sheet), end(sheet))).collect()
    }

    fn numbered(name: &str, count: usize) -> String {
        let row =
            |n| format!("<t:table-row><t:table-cell><x:p>{n}</x:p></t:table-cell></t:table-row>");
        let rows: String = (1..=count).map(row).collect();
        format!("<t:table t:name=\"{name}\"><t:table-column/>{rows}</t:table>")
    }

    #[test]
    fn a_body_counts_as_the_tree_does() {
        let cells =
            "<t:table-cell><x:p>a&amp;b<![CDATA[c]]>d<!-- x -->e<x:s/>f</x:p>\n</t:table-cell>";
        let sheet = format!(
            "<t:table t:name=\"A\">\n<t:shapes><x:p>g</x:p>h</t:shapes><t:table-rows>\n\
             <t:table-row>{cells}<t:table-cell/><t:table-cell x:s=\"\"/>{cells}<t:table-cell/>\n</t:table-row>\
             <t:table-row/></t:table-rows>\n</t:table>\n<t:named-expressions/>"
        );
        let xml = format!("<?xml version=\"1.0\"?>\n{}\n", body(&sheet));
        let whole = copy(&xml, 1000, 10_000).unwrap();
        let tree = crate::tree::Document::parse(&whole).unwrap();
        let nodes = tree.descendants().count();
        assert_eq!(copy(&xml, nodes, whole.len()).as_deref(), Some(&*whole));
        let end = |copy: Option<String>| rows(&copy.unwrap())[0].1;
        assert_eq!(end(Some(whole.clone())), None);
        // The empty row makes room for one node, but not for two.
        let limit = ("xml_nodes", nodes - 1);
        assert_eq!(
            end(copy(&xml, nodes - 1, whole.len())),
            Some((End { row: 1, limit }, false))
        );
        let limit = ("xml_nodes", nodes - 2);
        assert_eq!(
            end(copy(&xml, nodes - 2, whole.len())),
            Some((End { row: 0, limit }, true))
        );
        let limit = ("xml_part_bytes", whole.len() - 20);
        assert_eq!(
            end(copy(&xml, nodes, whole.len() - 20)),
            Some((End { row: 0, limit }, true))
        );
    }

    #[test]
    fn what_follows_a_long_sheet_gets_an_eighth() {
        let sheets =
            numbered("A", 5) + &numbered("B", 1000) + &numbered("C", 5) + &numbered("D", 90);
        let xml = body(&(sheets + "<t:named-expressions/>"));
        let whole = rows(&copy(&xml, 100_000, 1 << 20).unwrap());
        assert_eq!(
            whole.iter().map(|sheet| sheet.0.len()).collect::<Vec<_>>(),
            [5, 1000, 5, 90]
        );
        assert!(whole.iter().all(|sheet| sheet.1.is_none()));
        // A row has four nodes, and there are 4 + 4 * 3 + 1 others.
        for (rooms, kept) in [
            (17 + 4 * 1100, [5, 1000, 5, 90]),
            // Only as many rows go as the others need.
            (17 + 4 * 1050, [5, 950, 5, 90]),
            (17 + 4 * 400, [5, 347, 5, 43]),
        ] {
            let found = rows(&copy(&xml, rooms, 1 << 20).unwrap());
            for ((rows, end), (kept, all)) in
                found.iter().zip(kept.into_iter().zip([5, 1000, 5, 90]))
            {
                let numbers: Vec<_> = (1..=kept).map(|n: usize| n.to_string()).collect();
                assert_eq!((rows, kept), (&numbers, rows.len()));
                let limit = ("xml_nodes", rooms);
                assert_eq!(
                    *end,
                    (kept < all).then_some((
                        End {
                            row: kept as u32,
                            limit
                        },
                        true
                    ))
                );
            }
        }
        // Nothing but rows can go.
        assert_eq!(
            rows(&copy(&xml, 17, 1 << 20).unwrap())[3].1.unwrap().0.row,
            0
        );
        assert_eq!(copy(&xml, 16, 1 << 20), None);
    }

    #[test]
    fn a_copy_lacks_only_the_last_rows_of_a_sheet_and_tells_it() {
        let gap = "<t:table-row t:visibility=\"collapse\"><t:table-cell/></t:table-row>";
        let covered = "<t:table-row><t:covered-table-cell></t:covered-table-cell></t:table-row>";
        let part = |name: &str, count| {
            let sheet = numbered(name, count);
            let (rows, end) = sheet.rsplit_once("</t:table>").unwrap();
            let group = rows.replacen("<t:table-row>", "<t:table-row-group><t:table-row>", 1);
            format!("{group}{gap}{gap}{covered}{gap}</t:table-row-group>{end}</t:table>")
        };
        let sheets = part("A", 40) + &part("B", 2) + &part("C", 60) + &part("D", 9);
        let xml = body(&(sheets + "<t:named-expressions/>"));
        let whole = copy(&xml, 10_000, 1 << 20).unwrap();
        let nodes = crate::tree::Document::parse(&whole).unwrap();
        let (nodes, all) = (nodes.descendants().count(), rows(&whole));
        let check = |nodes: usize, bytes: usize| {
            let Some(found) = copy(&xml, nodes, bytes) else {
                return false;
            };
            for ((found, end), (all, _)) in rows(&found).iter().zip(&all) {
                assert_eq!(found[..], all[..found.len()]);
                // The last row is empty, and so are the two above the merged area.
                let missing = all.len() - found.len();
                let told = end.map(|(end, lost)| (end.row as usize, lost));
                let right = (missing > 0).then_some((found.len(), missing > 1));
                assert_eq!(told, right, "{nodes} {bytes}");
            }
            true
        };
        // More room is never worse.
        let nodes: Vec<_> = (1..=nodes).map(|n| check(n, 1 << 20)).collect();
        let bytes = (1..=whole.len()).step_by(11).map(|n| check(10_000, n));
        for copies in [nodes, bytes.collect()] {
            assert!(copies.is_sorted() && copies.ends_with(&[true]) && !copies[0]);
        }
    }

    #[test]
    fn what_shows_nothing_takes_no_room() {
        let blank = "<t:table-cell/>".repeat(499) + "<t:table-cell></t:table-cell>";
        let cell = "<t:table-cell x:v=\"1\"/>";
        let sheets = format!(
            "<t:table t:display=\"false\"><t:table-row>{cell}</t:table-row></t:table><t:table>\
             <t:table-row><t:covered-table-cell t:style-name=\"a\" t:number-columns-repeated=\"3\"/>{blank}{cell}{blank}</t:table-row>\
             <t:table-row t:number-rows-repeated=\"7\">{blank}</t:table-row><t:table-row>{cell}</t:table-row></t:table>\
             <t:consolidation><t:table-row>{blank}</t:table-row></t:consolidation>"
        );
        let copy = copy(&body(&sheets), 16, 2_000).unwrap();
        let place = "<t:covered-table-cell number-columns-repeated=\"503\"/>";
        let rows = format!(
            "<t:table-row>{place}{cell}</t:table-row><t:table-row t:number-rows-repeated=\"7\"></t:table-row>\
             <t:table-row>{cell}</t:table-row></t:table>"
        );
        assert!(
            copy.contains(&rows) && !copy.contains("consolidation"),
            "{copy}"
        );
        assert_eq!(copy.matches(cell).count(), 2);
    }

    #[test]
    fn what_cannot_be_copied_stays_refused() {
        let good = numbered("A", 3);
        assert!(copy(&body(&good), 1000, 10_000).is_some());
        let deep = "<x:p>".repeat(NAMES / 4) + &"</x:p>".repeat(NAMES / 4);
        for bad in [
            good.replace(
                "<t:table-row>",
                "<t:table-row t:number-rows-repeated=\"-1\">",
            ),
            good.replace(
                "<t:table-cell>",
                "<t:table-cell t:number-columns-repeated=\"x\">",
            ),
            good.replace(">2<", &format!(">{deep}<")),
        ] {
            assert_eq!(
                shorten(body(&bad).as_bytes(), room(1000, 10_000)).unwrap(),
                None
            );
        }
        for torn in [&body(&good)[..200], "", "<a/>", "<!DOCTYPE a><a/>"] {
            assert!(!matches!(
                shorten(torn.as_bytes(), room(1000, 10_000)),
                Ok(Some(_))
            ));
        }
    }
}
