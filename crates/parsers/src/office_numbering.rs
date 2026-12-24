//! The automatic numbers of Word paragraphs.
//!
//! Word stores `3.1`, `(a)` or `第二條` as counters and a template. The shared
//! reader starts its own count in every list and omits the number of a heading
//! or a table cell, so a reference to that number has no target. This pass
//! counts as Word does and puts the number in front of its paragraph, between
//! two noncharacters that the renderer takes out again.
use super::package::{self, Edits, Package};
use super::xml::Tags;
use doctwill_core::{Error, Result};
use quick_xml::{
    escape::{escape, unescape},
    events::{BytesStart, Event},
    name::QName,
};
use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::{HashMap, HashSet},
    ops::Range,
};

pub(super) const OPEN: char = '\u{fdd0}';
pub(super) const CLOSE: char = '\u{fdd1}';
/// The label of a bullet in a run of mixed lists. No number is written this way.
pub(super) const BULLET: &str = "- ";
const LEVELS: usize = 9;
/// The longest chain of styles that is followed.
const STYLES: usize = 32;

/// Cell text with its automatic numbers. The shared reader puts a bullet in
/// front of every list paragraph of a cell.
pub(super) fn shown(text: &str) -> String {
    let bullet = format!("- {OPEN}");
    text.replace(&bullet, "").replace([OPEN, CLOSE], "")
}

/// The automatic numbers of a cell that holds no other text. A bullet is none.
pub(super) fn numbers(text: &str) -> String {
    shown(&text.replace(&format!("{OPEN}{BULLET}{CLOSE}"), ""))
}

/// Cell text as it was typed.
pub(super) fn typed(text: &str) -> String {
    let mut parts = text.split(OPEN);
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push_str(part.split_once(CLOSE).map_or(part, |(_, text)| text));
    }
    out
}

struct Level {
    start: u32,
    format: String,
    text: String,
    restart: Option<usize>,
    legal: bool,
    style: Option<String>,
    joined: bool,
    indent: Indent,
}
type Levels = [Option<Level>; LEVELS];

impl Level {
    /// The level whose tag was just read, up to its end. Each setting is the
    /// `val` of the first child of its name.
    fn read(xml: &mut Tags<'_>, empty: bool) -> Option<Self> {
        let mut values: HashMap<&str, Option<String>> = HashMap::new();
        let mut indent = Indent::default();
        if !empty {
            children(xml, |xml, tag, empty| {
                let name = tag.local_name();
                let name = match name.as_ref() {
                    "pPr" if !empty => {
                        return children(xml, |xml, tag, empty| {
                            if tag.local_name().as_ref() == "ind" {
                                indent = Indent::read(tag);
                            }
                            skip(xml, tag, empty)
                        });
                    }
                    "start" => "start",
                    "numFmt" => "numFmt",
                    "lvlText" => "lvlText",
                    "lvlRestart" => "lvlRestart",
                    "isLgl" => "isLgl",
                    "pStyle" => "pStyle",
                    "suff" => "suff",
                    _ => return skip(xml, tag, empty),
                };
                values.entry(name).or_insert_with(|| attribute(tag, "val"));
                skip(xml, tag, empty)
            })?;
        }
        let value = |name| values.get(name).cloned().flatten();
        let number = |name| value(name).and_then(|v| v.parse().ok());
        Some(Self {
            start: number("start").unwrap_or(0),
            format: value("numFmt").unwrap_or_else(|| "decimal".into()),
            text: value("lvlText").unwrap_or_default(),
            restart: number("lvlRestart").map(|n: u32| n as usize),
            legal: values.get("isLgl").is_some_and(|v| is_on(v.as_deref())),
            style: value("pStyle"),
            joined: value("suff").as_deref() == Some("nothing"),
            indent,
        })
    }
}

/// A list. It shares the levels and the counters of its template.
struct List {
    template: String,
    levels: Levels,
    starts: [Option<u32>; LEVELS],
}

/// The templates and the lists that a numbering part defines, and the list
/// styles that its templates take. Read as a stream: a tree of a large part
/// would take many times its size. `None` for markup that cannot be read.
struct Definitions {
    templates: HashMap<String, (Levels, Option<String>)>,
    lists: HashMap<String, List>,
    links: Vec<String>,
}

impl Definitions {
    fn read(numbering: &str) -> Option<Self> {
        let mut found = Self {
            templates: HashMap::new(),
            lists: HashMap::new(),
            links: Vec::new(),
        };
        let mut xml = Tags::new(numbering, true);
        let mut root = false;
        loop {
            match xml.read_event().ok()? {
                Event::Start(_) if !root => root = true,
                Event::Start(tag) => found.definition(&mut xml, &tag, false)?,
                Event::Empty(tag) if root => found.definition(&mut xml, &tag, true)?,
                Event::End(_) => root = false,
                // A document type may declare entities, which this pass does not expand.
                Event::DocType(_) => return None,
                Event::Eof => return Some(found),
                _ => {}
            }
        }
    }

    /// A child of the root, whose tag was just read, up to its end.
    fn definition(&mut self, xml: &mut Tags<'_>, tag: &BytesStart<'_>, empty: bool) -> Option<()> {
        let mut levels: Levels = Default::default();
        match tag.local_name().as_ref() {
            "abstractNum" => {
                let mut link = None;
                if !empty {
                    children(xml, |xml, child, empty| match child.local_name().as_ref() {
                        "lvl" => {
                            let i = attribute(child, "ilvl").as_deref().and_then(level);
                            let read = Level::read(xml, empty)?;
                            if let Some(i) = i {
                                levels[i] = Some(read);
                            }
                            Some(())
                        }
                        "numStyleLink" => {
                            link.get_or_insert_with(|| attribute(child, "val"));
                            skip(xml, child, empty)
                        }
                        _ => skip(xml, child, empty),
                    })?;
                }
                let link = link.flatten();
                if let Some(id) = attribute(tag, "abstractNumId") {
                    self.links.extend(link.clone());
                    self.templates.insert(id, (levels, link));
                }
            }
            "num" => {
                let mut template = None;
                let mut starts = [None; LEVELS];
                if !empty {
                    children(xml, |xml, child, empty| match child.local_name().as_ref() {
                        "abstractNumId" => {
                            template.get_or_insert_with(|| attribute(child, "val"));
                            skip(xml, child, empty)
                        }
                        "lvlOverride" => {
                            let i = attribute(child, "ilvl").as_deref().and_then(level);
                            let (mut lvl, mut start) = (None, None);
                            if !empty {
                                children(xml, |xml, inner, empty| {
                                    match inner.local_name().as_ref() {
                                        "lvl" if lvl.is_none() => {
                                            lvl = Some(Level::read(xml, empty)?);
                                            Some(())
                                        }
                                        "startOverride" => {
                                            start.get_or_insert_with(|| attribute(inner, "val"));
                                            skip(xml, inner, empty)
                                        }
                                        _ => skip(xml, inner, empty),
                                    }
                                })?;
                            }
                            if let Some(i) = i {
                                levels[i] = lvl;
                                starts[i] = start.flatten().and_then(|v| v.parse().ok());
                            }
                            Some(())
                        }
                        _ => skip(xml, child, empty),
                    })?;
                }
                if let (Some(id), Some(template)) = (attribute(tag, "numId"), template.flatten()) {
                    let list = List {
                        template,
                        levels,
                        starts,
                    };
                    self.lists.insert(id, list);
                }
            }
            _ => return skip(xml, tag, empty),
        }
        Some(())
    }
}

/// Hand each child of the element whose start tag was just read to `child`,
/// which reads on to the end of that child, up to the end of the element.
pub(super) fn children<'a>(
    xml: &mut Tags<'a>,
    mut child: impl FnMut(&mut Tags<'a>, &BytesStart<'a>, bool) -> Option<()>,
) -> Option<()> {
    loop {
        match xml.read_event().ok()? {
            Event::Start(tag) => child(xml, &tag, false)?,
            Event::Empty(tag) => child(xml, &tag, true)?,
            Event::End(_) => return Some(()),
            Event::Eof | Event::DocType(_) => return None,
            _ => {}
        }
    }
}

/// Read past an element whose tag was just read.
pub(super) fn skip(xml: &mut Tags<'_>, tag: &BytesStart<'_>, empty: bool) -> Option<()> {
    if !empty {
        xml.read_to_end(tag.name()).ok()?;
    }
    Some(())
}

/// An attribute by its local name, with its value as a tree reads it.
pub(super) fn attribute(tag: &BytesStart<'_>, name: &str) -> Option<String> {
    let mut attributes = tag.attributes().flatten();
    let found = attributes.find(|a| a.key.local_name().as_ref() == name)?;
    let value = found
        .value
        .replace("\r\n", "\n")
        .replace(['\t', '\n', '\r'], " ");
    Some(unescape(&value).ok()?.into_owned())
}
/// A switch without a value is on.
pub(super) fn is_on(value: Option<&str>) -> bool {
    !matches!(value, Some("0" | "false" | "off"))
}
fn level(text: &str) -> Option<usize> {
    text.parse().ok().filter(|&i| i < LEVELS)
}

/// Whether a style of this name or identifier is one of Word's headings, such
/// as `heading 1` or `Heading1`.
fn names_heading(name: &str) -> bool {
    let name = name.trim();
    let number = name.get(7..).and_then(|number| number.trim().parse().ok());
    number.is_some_and(|n: usize| (1..=LEVELS).contains(&n))
        && name[..7].eq_ignore_ascii_case("heading")
}

/// Where the first line of a paragraph begins, in twentieths of a point: the
/// left edge of the paragraph, and the first line measured from there.
#[derive(Clone, Copy, Default)]
struct Indent {
    left: Option<i32>,
    first: Option<i32>,
}

impl Indent {
    fn read(tag: &BytesStart<'_>) -> Self {
        let size = |name| twips(attribute(tag, name)?.trim());
        Self {
            left: size("start").or_else(|| size("left")),
            first: size("hanging")
                .map(i32::saturating_neg)
                .or_else(|| size("firstLine")),
        }
    }

    fn or(self, other: Self) -> Self {
        Self {
            left: self.left.or(other.left),
            first: self.first.or(other.first),
        }
    }

    fn place(self) -> i32 {
        let first = self.first.unwrap_or_default();
        self.left.unwrap_or_default().saturating_add(first)
    }
}

/// A measure in twentieths of a point. Files of the strict form name the unit.
fn twips(size: &str) -> Option<i32> {
    let number = size.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let unit = match &size[number.len()..] {
        "" => 1.,
        "pt" => 20.,
        "pc" | "pi" => 240.,
        "in" => 1440.,
        "cm" => 1440. / 2.54,
        "mm" => 144. / 2.54,
        _ => return None,
    };
    Some((number.parse::<f64>().ok()? * unit) as i32)
}

/// A paragraph of a list: which list, on which level, and where its number or
/// bullet stands. `label` is what to show; a bullet has none.
struct Item {
    list: String,
    level: usize,
    place: i32,
    label: Option<String>,
}

/// An item in its run: where the properties of its paragraph end, and how many
/// items it stands under.
struct Member {
    list: String,
    at: usize,
    depth: usize,
    bullet: bool,
}

/// Items that follow each other. The shared reader begins a new list with each
/// list of Word, so that bullets under a number stand beside it. A run whose
/// items stand under those of another list goes to the reader as one list.
#[derive(Default)]
struct Run {
    /// The last item and those that it stands under.
    over: Vec<Item>,
    members: Vec<Member>,
    /// The paragraph just read is an item.
    goes_on: bool,
    /// The members of each run that holds more than one list.
    mixed: Vec<Vec<Member>>,
}

impl Run {
    /// How much further in an item of another list has to begin to stand under
    /// the one before it, in twentieths of a point. Word moves a level by a
    /// quarter of an inch, 360, or more. A third of that is no level to anybody
    /// who looks at the page.
    const STEP: i32 = 120;

    fn paragraph(&mut self) {
        if !std::mem::take(&mut self.goes_on) {
            self.end();
        }
    }

    /// A paragraph without a mark of its own does not stand between two items.
    fn pass(&mut self) {
        self.goes_on |= !self.members.is_empty();
    }

    fn add(&mut self, item: Item, at: usize) {
        // The levels of one list say how its items stand to each other, also
        // after items of another list. Between two lists only the page does.
        let goes_on = |over: &Item| over.list == item.list && over.level >= item.level;
        if let Some(i) = self.over.iter().rposition(goes_on) {
            self.over.truncate(i + 1);
        }
        while let Some(over) = self.over.last() {
            let depth = if over.list == item.list {
                item.level.cmp(&over.level)
            } else {
                match item.place.saturating_sub(over.place) {
                    step if step > Self::STEP => Ordering::Greater,
                    step if step < -Self::STEP => Ordering::Less,
                    _ => Ordering::Equal,
                }
            };
            if depth.is_gt() {
                break;
            }
            self.over.pop();
            if depth.is_eq() {
                break;
            }
        }
        let first = self.members.first();
        if self.over.is_empty() && first.is_some_and(|first| first.list != item.list) {
            self.end();
        }
        self.members.push(Member {
            list: item.list.clone(),
            at,
            depth: self.over.len(),
            bullet: item.label.is_none(),
        });
        self.over.push(item);
        self.goes_on = true;
    }

    fn end(&mut self) {
        self.over.clear();
        let members = std::mem::take(&mut self.members);
        if members.iter().any(|item| item.list != members[0].list) {
            self.mixed.push(members);
        }
    }
}

/// The run to insert at each numbered paragraph of `body`, or `None` when they
/// need more than `available` bytes. Items under those of another list also get
/// the place that the shared reader needs to keep them there.
/// `skipped` gets a warning for each part too large to read.
pub(super) fn markers(
    package: &mut Package<'_>,
    body: &str,
    mut available: u64,
    skipped: &mut Vec<String>,
    parts: &mut HashMap<String, String>,
) -> Result<Option<Edits>> {
    const NUMBERING: &str = "word/numbering.xml";
    const STYLES: &str = "word/styles.xml";
    let mut edits = Edits::new();
    let mut part =
        |package: &mut Package<'_>, name: &str, what: &str| match package::text(package, name) {
            Err(error @ Error::Limit(..)) => {
                skipped.push(format!("{what} of {name} skipped: {error}"));
                Ok(None)
            }
            Ok(Some(xml)) => {
                if let Some(rewritten) = super::names::canonical(&xml) {
                    parts.insert(name.to_owned(), rewritten.clone());
                    Ok(Some(rewritten))
                } else {
                    Ok(Some(xml))
                }
            }
            text => text,
        };
    let Some(numbering) = part(package, NUMBERING, "Automatic numbers")? else {
        return Ok(Some(edits));
    };
    let sheet = part(package, STYLES, "List styles")?.unwrap_or_default();
    let Some(definitions) = Definitions::read(&numbering) else {
        return Ok(Some(edits));
    };
    let mut lists = Lists::of(definitions, &sheet, body);
    if !lists.used(body) {
        return Ok(Some(edits));
    }
    let mut xml = reader(body);
    // A paragraph with a hidden mark shows its number once a text in it shows, and one that
    // ends a section once it holds anything at all.
    let mut waiting: Option<(usize, Properties)> = None;
    let mut hidden = false;
    let mut run = Run::default();
    let mut lines = Lines::default();
    while let Some(event) = next(&mut xml) {
        let (Event::Start(tag) | Event::Empty(tag)) = &event else {
            continue;
        };
        let filled = matches!(event, Event::Start(_));
        edits.extend(lines.read(body, tag, filled, xml.buffer_position() as usize));
        let shown = match tag.local_name().as_ref() {
            "pPr" if filled => {
                let paragraph = Properties::read(&mut xml, "pPr");
                let hides = paragraph.hidden;
                if hides || paragraph.removed {
                    run.pass();
                }
                let waits = hides || paragraph.breaks;
                let found = Some((xml.buffer_position() as usize, paragraph));
                if waits {
                    waiting = found;
                    None
                } else {
                    found
                }
            }
            name if waiting.as_ref().is_some_and(|(_, p)| match name {
                "t" => filled && !(hidden && p.hidden),
                "sym" | "tab" | "br" | "cr" | "noBreakHyphen" | "drawing" | "pict" | "object"
                | "oMath" | "footnoteReference" | "endnoteReference" => !p.hidden,
                _ => false,
            }) =>
            {
                waiting.take()
            }
            "trPr" if filled => {
                // The row bears the name of its properties without `Pr`.
                let row = tag.name().0.strip_suffix("Pr");
                if Properties::read(&mut xml, "trPr").removed
                    && let Some(row) = row
                {
                    let _ = xml.read_to_end(QName(row));
                }
                None
            }
            other => {
                match other {
                    // Text boxes are paragraphs of their own.
                    "p" => {
                        // The end of a section alone is not an item that shows no text.
                        if let Some((at, empty)) = waiting.take()
                            && !empty.hidden
                            && listed(&lists.styles, &empty)
                            && !belongs(body, at, "0", 0, &mut edits, &mut available)
                        {
                            return Ok(None);
                        }
                        run.paragraph();
                    }
                    "tc" | "txbxContent" => run.end(),
                    "r" => hidden = false,
                    "vanish" => hidden = is_on(setting(tag).as_deref()),
                    _ => {}
                }
                None
            }
        };
        let Some((at, paragraph)) = shown.filter(|(_, paragraph)| !paragraph.removed) else {
            continue;
        };
        let Some(item) = lists.next(&paragraph) else {
            continue;
        };
        if let Some(label) = &item.label
            && !show(body, at, label, &mut edits, &mut available)
        {
            return Ok(None);
        }
        if item.level == LEVELS || lists.heads(&paragraph) {
            // The shared reader takes all that follows an item in its list for
            // items too. The number is written, so a heading needs no list.
            run.end();
            if !belongs(body, at, "0", 0, &mut edits, &mut available) {
                return Ok(None);
            }
            continue;
        }
        lines.item = true;
        run.add(item, at);
    }
    run.end();
    for members in run.mixed {
        let list = escape(&members[0].list);
        for item in &members {
            if item.bullet && !show(body, item.at, BULLET, &mut edits, &mut available) {
                return Ok(None);
            }
            let depth = item.depth.min(LEVELS - 1);
            if !belongs(body, item.at, &list, depth, &mut edits, &mut available) {
                return Ok(None);
            }
        }
    }
    Ok(Some(edits))
}

/// The text of one item goes on after the end of a page or column. The shared reader drops such
/// a break and joins the words around it, so a line ends there instead.
#[derive(Default)]
struct Lines {
    item: bool,
    begun: bool,
    broken: Option<(Range<usize>, String)>,
}

impl Lines {
    /// The edit for the last break, once text follows it. `end` is where `tag` ends.
    fn read(
        &mut self,
        body: &str,
        tag: &BytesStart<'_>,
        filled: bool,
        end: usize,
    ) -> Option<(Range<usize>, String)> {
        match tag.local_name().as_ref() {
            "p" => *self = Self::default(),
            "t" if filled && self.item => {
                self.begun = true;
                return self.broken.take();
            }
            "br" if self.begun && ends_page(tag) => {
                let start = body.get(..end)?.rfind('<')?;
                let line = format!("<{}{}>", tag.name().0, if filled { "" } else { "/" });
                self.broken = Some((start..end, line));
            }
            _ => {}
        }
        None
    }
}

fn ends_page(tag: &BytesStart<'_>) -> bool {
    tag.attributes().flatten().any(|a| {
        a.key.local_name().as_ref() == "type" && matches!(a.value.as_ref(), "page" | "column")
    })
}

/// The start of the tag that ends the properties of a paragraph at `at`, such
/// as `</w:pPr>`, and the prefix of its name.
fn closing(body: &str, at: usize) -> Option<(usize, &str)> {
    let (before, tag) = body.get(..at)?.rsplit_once("</")?;
    Some((before.len(), tag.split_once("pPr")?.0))
}

/// Put a label in front of the paragraph whose properties end at `at`. `false`
/// if `available` does not hold it.
fn show(body: &str, at: usize, label: &str, edits: &mut Edits, available: &mut u64) -> bool {
    let Some((_, prefix)) = closing(body, at) else {
        return true;
    };
    let run = format!(
        "<{prefix}r><{prefix}t xml:space=\"preserve\">{OPEN}{}{CLOSE}</{prefix}t></{prefix}r>",
        escape(label)
    );
    insert(edits, available, at, run)
}

/// Make the paragraph whose properties end at `at` an item of `list`, or of none
/// if that is `0`. The last setting counts, so the one it has may stay. `false`
/// if `available` does not hold it.
fn belongs(
    body: &str,
    at: usize,
    list: &str,
    level: usize,
    edits: &mut Edits,
    available: &mut u64,
) -> bool {
    let Some((end, prefix)) = closing(body, at) else {
        return true;
    };
    let place = format!(
        "<{prefix}numPr><{prefix}ilvl {prefix}val=\"{level}\"/>\
         <{prefix}numId {prefix}val=\"{list}\"/></{prefix}numPr>"
    );
    insert(edits, available, end, place)
}

fn insert(edits: &mut Edits, available: &mut u64, at: usize, text: String) -> bool {
    let left = available.checked_sub(text.len() as u64);
    *available = left.unwrap_or_default();
    edits.push((at..at, text));
    left.is_some()
}

pub(super) fn reader(xml: &str) -> Tags<'_> {
    Tags::new(xml, false)
}

/// The next event of the text as it stands. Copies for older readers and the
/// formatting from before a tracked change are passed over.
pub(super) fn next<'a>(xml: &mut Tags<'a>) -> Option<Event<'a>> {
    let passed = |name: &str| name == "Fallback" || name.ends_with("Change");
    loop {
        match xml.read_event().ok()? {
            Event::Start(tag) if passed(tag.local_name().as_ref()) => {
                xml.read_to_end(tag.name()).ok()?;
            }
            Event::Eof => return None,
            event => return Some(event),
        }
    }
}

/// What the properties of a paragraph, a table row or a style say.
#[derive(Default)]
pub(super) struct Properties {
    /// The style of a paragraph, or the one that a style is based on.
    style: Option<String>,
    list: Option<String>,
    level: Option<usize>,
    indent: Indent,
    /// It has an outline level, as headings do.
    outline: bool,
    /// A style has the name of a heading.
    heading: bool,
    /// A tracked change deletes the paragraph mark or the row, or the paragraph holds only the
    /// large first letters of the next one.
    pub(super) removed: bool,
    pub(super) hidden: bool,
    /// The paragraph ends a section.
    breaks: bool,
}

impl Properties {
    pub(super) fn read(xml: &mut Tags<'_>, end: &str) -> Self {
        let mut out = Self::default();
        while let Some(event) = next(xml) {
            match event {
                Event::Start(tag) | Event::Empty(tag) => match tag.local_name().as_ref() {
                    "pStyle" | "basedOn" => out.style = setting(&tag),
                    "numId" => out.list = setting(&tag),
                    // Each level below the last one says the same, that there is no number.
                    "ilvl" => {
                        out.level = setting(&tag).and_then(|i| i.parse().ok());
                        out.level = out.level.map(|i| i.min(LEVELS));
                    }
                    "sectPr" => out.breaks = true,
                    "ind" => out.indent = Indent::read(&tag),
                    "outlineLvl" => {
                        out.outline = setting(&tag).as_deref().and_then(level).is_some()
                    }
                    "name" => out.heading = setting(&tag).as_deref().is_some_and(names_heading),
                    "del" | "moveFrom" => out.removed = true,
                    "framePr" => out.removed |= drops_cap(&tag),
                    "vanish" => out.hidden = is_on(setting(&tag).as_deref()),
                    _ => {}
                },
                Event::End(tag) if tag.local_name().as_ref() == end => break,
                _ => {}
            }
        }
        out
    }
}

/// Whether a frame holds a drop cap: Word keeps the letters in a paragraph of their own.
fn drops_cap(frame: &BytesStart<'_>) -> bool {
    let mut attributes = frame.attributes().flatten();
    attributes.any(|a| {
        a.key.local_name().as_ref() == "dropCap" && matches!(a.value.as_ref(), "drop" | "margin")
    })
}

/// The `val` attribute.
pub(super) fn setting(tag: &BytesStart<'_>) -> Option<String> {
    let mut attributes = tag.attributes().flatten();
    let value = attributes
        .find(|a| a.key.local_name().as_ref() == "val")?
        .value;
    Some(unescape(&value).ok()?.into_owned())
}

/// The quoted value after each `name` in the markup and the text up to the next
/// one. This search takes a small part of the time that reading each element
/// would.
fn values<'a>(xml: &'a str, name: &'a str) -> impl Iterator<Item = (Cow<'a, str>, &'a str)> {
    after(xml, name).filter_map(|text| {
        let (_, text) = text.split_once(['"', '\''])?;
        let (value, rest) = text.split_once(['"', '\''])?;
        Some((unescape(value).ok()?, rest))
    })
}

/// The text after each `name` up to the next one, as `xml.split(name).skip(1)` gives it for
/// a name of ASCII that cannot overlap itself. The search looks for the first capital of the
/// name, which markup holds far less often than small letters.
fn after<'a>(xml: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
    debug_assert!(!name.is_empty() && name.is_ascii());
    let anchor = name
        .bytes()
        .position(|b| b.is_ascii_uppercase())
        .unwrap_or(0);
    let key = char::from(name.as_bytes()[anchor]);
    let mut starts = xml
        .match_indices(key)
        .filter_map(move |(at, _)| at.checked_sub(anchor))
        .filter(move |&start| xml.get(start..).is_some_and(|rest| rest.starts_with(name)))
        .peekable();
    std::iter::from_fn(move || {
        let start = starts.next()?;
        let end = starts.peek().copied().unwrap_or(xml.len());
        xml.get(start + name.len()..end)
    })
}

/// The styles with the given names and those that they are based on. A style
/// sheet has hundreds of others, which are not read.
fn styles(sheet: &str, mut names: Vec<String>) -> HashMap<String, Properties> {
    let sheet: HashMap<_, _> = values(sheet, "styleId=").collect();
    let mut styles = HashMap::new();
    while let Some(name) = names.pop() {
        if let Some(text) = sheet.get(name.as_str())
            && !styles.contains_key(&name)
        {
            let style = Properties::read(&mut reader(text), "style");
            names.extend(style.style.clone());
            styles.insert(name, style);
        }
    }
    styles
}

/// The paragraph styles of a document, to tell which paragraphs are items of
/// a list: a paragraph's own list wins, then the first along its styles, and
/// the list 0 ends one (ECMA-376 17.9.18).
pub(super) struct Listed(HashMap<String, Properties>);

impl Listed {
    pub(super) fn new(sheet: &str, body: &str) -> Self {
        let used = values(body, "pStyle").map(|(name, _)| name.into_owned());
        Self(styles(sheet, used.collect()))
    }

    pub(super) fn holds(&self, paragraph: &Properties) -> bool {
        listed(&self.0, paragraph)
    }
}

fn listed(styles: &HashMap<String, Properties>, paragraph: &Properties) -> bool {
    let mut list = paragraph.list.as_deref();
    let mut level = paragraph.level;
    let mut name = paragraph.style.as_deref();
    for _ in 0..STYLES {
        if list.is_some() && level.is_some() {
            break;
        }
        let Some(style) = name.and_then(|name| styles.get(name)) else {
            break;
        };
        list = list.or(style.list.as_deref());
        level = level.or(style.level);
        name = style.style.as_deref();
    }
    list.is_some_and(|id| id.trim() != "0") && level != Some(LEVELS)
}

/// Every list of a document with its running counts.
struct Lists {
    templates: HashMap<String, (Levels, Option<String>)>,
    lists: HashMap<String, List>,
    /// The styles of the document that its paragraphs use.
    styles: HashMap<String, Properties>,
    counts: HashMap<String, [Option<u32>; LEVELS]>,
    begun: HashSet<String>,
}

impl Lists {
    fn of(definitions: Definitions, sheet: &str, body: &str) -> Self {
        let used = values(body, "pStyle");
        let mut names: Vec<_> = used.map(|(name, _)| name.into_owned()).collect();
        let Definitions {
            templates,
            lists,
            links,
        } = definitions;
        names.extend(links);
        Self {
            templates,
            lists,
            styles: styles(sheet, names),
            counts: HashMap::new(),
            begun: HashSet::new(),
        }
    }

    /// Whether `body` names two lists, or one that shows more than bullets, or
    /// styles with such lists. Most documents do not.
    fn used(&self, body: &str) -> bool {
        let styled = self.styles.values().filter_map(|s| s.list.as_deref());
        let named = values(body, "numId").map(|(id, _)| id);
        let mut seen = None;
        for id in styled.map(Cow::Borrowed).chain(named) {
            let Some(list) = self.lists.get(id.as_ref()) else {
                continue;
            };
            if seen.as_ref() == Some(&id) {
                continue;
            }
            let shared = self.templates.get(self.template(list));
            let shared = shared.into_iter().flat_map(|(levels, _)| levels);
            let mut levels = list.levels.iter().chain(shared).flatten();
            if seen.is_some() || levels.any(|level| level.format != "bullet") {
                return true;
            }
            seen = Some(id);
        }
        false
    }

    /// Whether the shared reader takes `paragraph` for a heading: by its outline
    /// level or that of its styles, or by the name of its style.
    fn heads(&self, paragraph: &Properties) -> bool {
        let Some(own) = paragraph.style.as_deref() else {
            return paragraph.outline;
        };
        let mut style = self.styles.get(own);
        let named = names_heading(own) || style.is_some_and(|style| style.heading);
        let mut found = paragraph.outline || named;
        for _ in 0..STYLES {
            let Some(this) = style.filter(|_| !found) else {
                break;
            };
            found = this.outline;
            let base = this.style.as_deref();
            style = base.and_then(|name| self.styles.get(name));
        }
        found
    }

    /// Count `paragraph` and return it as an item. Its label ends with the space
    /// that follows it, and is empty if the list shows neither a number nor a
    /// bullet. One below the last level is body text to Word: it has no label and
    /// does not count.
    fn next(&mut self, paragraph: &Properties) -> Option<Item> {
        // A direct setting wins over the style, and each half of it is
        // inherited on its own.
        let mut list = paragraph.list.as_deref();
        let mut inherited = None;
        let mut names = Vec::new();
        let mut name = paragraph.style.as_deref();
        while let Some(id) = name.filter(|_| names.len() < STYLES) {
            names.push(id);
            let Some(style) = self.styles.get(id) else {
                break;
            };
            list = list.or(style.list.as_deref());
            inherited = inherited.or(style.level);
            name = style.style.as_deref();
        }
        let (id, list) = self.lists.get_key_value(list?)?;
        let (key, (shared, _)) = self.templates.get_key_value(self.template(list))?;
        let get = |i: usize| list.levels[i].as_ref().or(shared[i].as_ref());
        // A level names the style that it numbers.
        let own = paragraph.level.or(inherited.filter(|&i| i == LEVELS));
        let depth = own.or_else(|| {
            let linked = |name: &&str| {
                (0..LEVELS).find(|&i| get(i).is_some_and(|l| l.style.as_deref() == Some(*name)))
            };
            names.iter().find_map(linked).or(inherited)
        });
        let depth = depth.unwrap_or(0);
        if depth == LEVELS {
            return Some(Item {
                list: id.clone(),
                level: LEVELS,
                place: 0,
                label: None,
            });
        }
        let this = get(depth)?;
        let start = |i: usize| list.starts[i].or(get(i).map(|l| l.start)).unwrap_or(1);
        let counts = self.counts.entry(key.clone()).or_default();
        // Lists of one template continue each other unless they set a start.
        if self.begun.insert(id.clone()) {
            for (count, start) in counts.iter_mut().zip(list.starts) {
                *count = count.filter(|_| start.is_none());
            }
        }
        for (i, count) in counts.iter_mut().enumerate() {
            if i < depth {
                count.get_or_insert_with(|| start(i));
            } else if i == depth {
                *count = Some(count.map_or_else(|| start(i), |n| n.saturating_add(1)));
            } else if get(i).and_then(|l| l.restart).is_none_or(|r| r > depth) {
                *count = None;
            }
        }
        if this.text.len() > 255 {
            return None;
        }
        // The indent of the level counts more than that of a style, unless the
        // style itself names the list.
        let mut indent = paragraph.indent;
        let mut named = paragraph.list.is_some();
        if named {
            indent = indent.or(this.indent);
        }
        for style in names.iter().filter_map(|name| self.styles.get(*name)) {
            indent = indent.or(style.indent);
            if !named && style.list.is_some() {
                named = true;
                indent = indent.or(this.indent);
            }
        }
        let item = |label| Item {
            list: id.clone(),
            level: depth,
            place: indent.place(),
            label,
        };
        if this.format == "bullet" {
            return Some(item(None));
        }
        let mut label = String::new();
        let mut text = this.text.chars().peekable();
        while let Some(c) = text.next() {
            let place = text.peek().and_then(|d| d.to_digit(10));
            let Some(i) = place.filter(|&d| c == '%' && d > 0) else {
                label.push(c);
                continue;
            };
            text.next();
            let i = i as usize - 1;
            let format = match get(i).map_or("decimal", |l| l.format.as_str()) {
                // Legal numbers are plain digits. Word keeps a leading zero in
                // them: `Section 1.01`.
                format @ ("bullet" | "none" | "decimalZero") => format,
                _ if this.legal => "decimal",
                format => format,
            };
            label.push_str(&number(counts[i].unwrap_or_else(|| start(i)), format));
        }
        // A symbol without a letter or digit is a bullet under another name.
        // The suffix `nothing` adds no character after the label (ECMA-376
        // 17.9.28), but a space that the label text itself ends with still
        // stands between it and the paragraph.
        let spaced = label.ends_with(char::is_whitespace);
        let label = label.trim();
        if !label.contains(char::is_alphanumeric) {
            return Some(item(Some(String::new())));
        }
        let gap = if this.joined && !spaced { "" } else { " " };
        Some(item(Some(format!("{label}{gap}"))))
    }

    /// A list may take its template from a list style.
    fn template<'s>(&'s self, list: &'s List) -> &'s str {
        let link = self.templates.get(&list.template);
        let link = link.and_then(|(_, link)| link.as_deref());
        link.and_then(|name| self.styles.get(name)?.list.as_deref())
            .and_then(|id| self.lists.get(id))
            .map_or(&list.template, |target| &target.template)
    }
}

/// Write a counter the way its format asks for. A format without a rule here
/// keeps its value in plain digits.
pub(crate) fn number(n: u32, format: &str) -> String {
    written(n, format).unwrap_or_else(|| n.to_string())
}

/// A binary list must be able to distinguish decimal from a format we
/// cannot write. Both Word formats use the names of ECMA-376 §17.18.59.
pub(super) fn written(n: u32, format: &str) -> Option<String> {
    let one_of = |symbols: &str| {
        let index = (n as usize).checked_sub(1)?;
        symbols.chars().nth(index).map(String::from)
    };
    let digits = |symbols: &str| {
        let symbols: Vec<char> = symbols.chars().collect();
        let plain = n.to_string();
        Some(
            plain
                .bytes()
                .map(|b| symbols[(b - b'0') as usize])
                .collect(),
        )
    };
    match format {
        "decimal" => Some(n.to_string()),
        "ordinal" => {
            let suffix = match (n % 100, n % 10) {
                (11..=13, _) => "th",
                (_, 1) => "st",
                (_, 2) => "nd",
                (_, 3) => "rd",
                _ => "th",
            };
            Some(format!("{n}{suffix}"))
        }
        "none" | "bullet" => Some(String::new()),
        "decimalZero" => Some(format!("{n:02}")),
        // The marks of notes: *, †, ‡ and §, then each of them twice, and so on.
        "chicago" if (1..=400).contains(&n) => {
            let i = (n - 1) as usize;
            Some(["*", "†", "‡", "§"][i % 4].repeat(i / 4 + 1))
        }
        "lowerLetter" => letters(n),
        "upperLetter" => letters(n).map(|s| s.to_uppercase()),
        "lowerRoman" => roman(n).map(|s| s.to_lowercase()),
        "upperRoman" => roman(n),
        // Past 99 these two spell out the digits: 一○一.
        "chineseCounting" | "taiwaneseCounting" if n > 99 => digits("○一二三四五六七八九"),
        // chineseCountingThousand as Word writes it: 十 for 10 and 〇 for zero,
        // where the standard has 一十 and 零.
        "chineseCounting" | "taiwaneseCounting" | "chineseCountingThousand" => {
            counting(n, "〇一二三四五六七八九", "十百千", true)
        }
        "taiwaneseCountingThousand" => counting(n, "零一二三四五六七八九", "十百千", true),
        // 百一 where Chinese writes 一百〇一.
        "japaneseCounting" => counting(n, "〇一二三四五六七八九", "十百千", true).map(|text| {
            text.replace('〇', "")
                .replace("一十", "十")
                .replace("一百", "百")
                .replace("一千", "千")
        }),
        "ideographLegalTraditional" => counting(n, "零壹貳參肆伍陸柒捌玖", "拾佰仟", false),
        "chineseLegalSimplified" => counting(n, "零壹贰叁肆伍陆柒捌玖", "拾佰仟", false),
        "ideographDigital" => digits("〇一二三四五六七八九"),
        "taiwaneseDigital" => digits("○一二三四五六七八九"),
        "decimalFullWidth" | "decimalFullWidth2" => digits("０１２３４５６７８９"),
        "ideographTraditional" => one_of("甲乙丙丁戊己庚辛壬癸"),
        "ideographZodiac" => one_of("子丑寅卯辰巳午未申酉戌亥"),
        "decimalEnclosedCircle" | "decimalEnclosedCircleChinese" => one_of("①②③④⑤⑥⑦⑧⑨⑩⑪⑫⑬⑭⑮⑯⑰⑱⑲⑳"),
        _ => None,
    }
}

/// a to z, then aa to zz.
fn letters(n: u32) -> Option<String> {
    let i = n.checked_sub(1).filter(|&i| i < 26 * 30)?;
    let letter = char::from(b'a' + (i % 26) as u8);
    Some(letter.to_string().repeat(i as usize / 26 + 1))
}

fn roman(mut n: u32) -> Option<String> {
    const PARTS: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    if !(1..4000).contains(&n) {
        return None;
    }
    let mut out = String::new();
    for (size, symbol) in PARTS {
        while n >= size {
            out.push_str(symbol);
            n -= size;
        }
    }
    Some(out)
}

/// Digits with their units: 二十一, 一百零一. `short` writes 十 for 一十.
fn counting(n: u32, digits: &str, units: &str, short: bool) -> Option<String> {
    if !(1..10_000).contains(&n) {
        return None;
    }
    let digits: Vec<char> = digits.chars().collect();
    let units: Vec<char> = units.chars().collect();
    let mut out = String::new();
    let mut gap = false;
    for place in (0..4).rev() {
        let digit = n / 10u32.pow(place) % 10;
        if digit == 0 {
            gap = !out.is_empty();
            continue;
        }
        if gap {
            out.push(digits[0]);
            gap = false;
        }
        if !(short && digit == 1 && place == 1 && out.is_empty()) {
            out.push(digits[digit as usize]);
        }
        if place > 0 {
            out.push(units[place as usize - 1]);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::{after, number};

    #[test]
    fn the_search_by_capital_splits_as_split_does() {
        let markup = "<w:pStyle w:val=\"A\"/>pStylepStyle<x:pStyle/>\u{e9}pStyle\
                      <w:numId w:val='3'/>numIdnumId<w:style w:styleId=\"I\"/>styleId=styleId=";
        for name in ["pStyle", "numId", "styleId=", "w:val", "x"] {
            for end in 0..=markup.len() {
                let Some(text) = markup.get(..end) else {
                    continue;
                };
                let found: Vec<_> = after(text, name).collect();
                let split: Vec<_> = text.split(name).skip(1).collect();
                assert_eq!(found, split, "{name} in {text:?}");
            }
        }
    }

    #[test]
    fn a_counter_is_written_in_its_format() {
        for (format, n, expected) in [
            ("ordinal", 11, "11th"),
            ("ordinal", 112, "112th"),
            ("ordinal", 23, "23rd"),
            ("ordinal", 101, "101st"),
            ("ordinal", 42, "42nd"),
            ("decimalZero", 7, "07"),
            ("lowerLetter", 27, "aa"),
            ("upperRoman", 1994, "MCMXCIV"),
            ("taiwaneseCountingThousand", 10, "十"),
            ("taiwaneseCountingThousand", 21, "二十一"),
            ("taiwaneseCountingThousand", 305, "三百零五"),
            ("taiwaneseCounting", 20, "二十"),
            ("taiwaneseCounting", 101, "一○一"),
            ("ideographLegalTraditional", 1010, "壹仟零壹拾"),
            ("chineseLegalSimplified", 12, "壹拾贰"),
            ("japaneseCounting", 101, "百一"),
            ("ideographTraditional", 3, "丙"),
            ("decimalEnclosedCircle", 20, "⑳"),
            ("decimalFullWidth", 12, "１２"),
            ("none", 3, ""),
        ] {
            assert_eq!(number(n, format), expected, "{format}");
        }
    }

    /// The patterns of ECMA-376-1:2016, 17.18.59. Zeros are escaped because
    /// U+25CB and U+3007 look alike.
    #[test]
    fn a_counter_follows_the_patterns_of_the_standard() {
        let patterns: &[(&str, &[(u32, &str)])] = &[
            (
                "chineseCounting",
                &[
                    (10, "十"),
                    (11, "十一"),
                    (21, "二十一"),
                    (99, "九十九"),
                    (100, "一\u{25cb}\u{25cb}"),
                    (101, "一\u{25cb}一"),
                ],
            ),
            (
                "taiwaneseCounting",
                &[
                    (19, "十九"),
                    (100, "一\u{25cb}\u{25cb}"),
                    (101, "一\u{25cb}一"),
                ],
            ),
            (
                "taiwaneseCountingThousand",
                &[(10, "十"), (11, "十一"), (100, "一百"), (105, "一百零五")],
            ),
            ("taiwaneseDigital", &[(10, "一\u{25cb}"), (21, "二一")]),
            (
                "ideographDigital",
                &[(10, "一\u{3007}"), (20, "二\u{3007}")],
            ),
            (
                "chineseLegalSimplified",
                &[
                    (10, "壹拾"),
                    (21, "贰拾壹"),
                    (101, "壹佰零壹"),
                    (1005, "壹仟零伍"),
                ],
            ),
            ("ideographLegalTraditional", &[(10, "壹拾"), (21, "貳拾壹")]),
            (
                "japaneseCounting",
                &[(10, "十"), (11, "十一"), (21, "二十一")],
            ),
            ("ideographTraditional", &[(10, "癸"), (11, "11")]),
            (
                "ideographZodiac",
                &[(11, "\u{620c}"), (12, "亥"), (13, "13")],
            ),
            ("decimalEnclosedCircle", &[(20, "⑳"), (21, "21")]),
            ("decimalEnclosedCircleChinese", &[(20, "⑳"), (21, "21")]),
            ("decimalFullWidth", &[(10, "１０")]),
            ("decimalZero", &[(9, "09"), (10, "10")]),
            ("lowerLetter", &[(26, "z"), (27, "aa"), (53, "aaa")]),
            // Word departs from the standard here, and these follow Word.
            (
                "chineseCountingThousand",
                &[(10, "十"), (19, "十九"), (101, "一百\u{3007}一")],
            ),
            ("japaneseCounting", &[(101, "百一"), (1100, "千百")]),
        ];
        for (format, cases) in patterns {
            for &(n, expected) in *cases {
                assert_eq!(number(n, format), expected, "{format} {n}");
            }
        }
    }

    #[test]
    fn a_counter_without_a_written_form_keeps_its_digits() {
        for (format, n) in [
            ("hebrew1", 5),
            ("lowerRoman", 0),
            ("upperRoman", 4000),
            ("lowerLetter", u32::MAX),
            ("ideographTraditional", 11),
            ("decimalEnclosedCircle", 21),
            ("taiwaneseCountingThousand", 10_000),
        ] {
            assert_eq!(number(n, format), n.to_string(), "{format}");
        }
    }
}
