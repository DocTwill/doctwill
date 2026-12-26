//! OpenDocument text and presentations, and what spreadsheets share with them: the text of a
//! paragraph, styles that hide things, and elements that stand for many rows or columns.
use super::{
    bands::{LINE, MAX_COLUMNS},
    media::Pictures,
    picture_signs::{self, Sign},
    slide_feet::Feet,
    small_lists::{Inner, LONG},
    symbol_fonts::{Font, drawn, exists},
    without_text::{Shows, WithoutText, only_pictures, silent},
};
use crate::tree::{Node, NodeId};
use doctwill_core::{
    Builder, Error, Format, Kind, Limits, Merge, ParentCell, Result, Source, emphasis, invalid,
    marks, scripts::Script,
};
use doctwill_renderers::{Grid, Look, shows};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::num::IntErrorKind;

mod level;
mod lists;
mod slides;
mod split;
mod unstyled;
use lists::{Lists, Place};
use unstyled::{Is, Shared};

pub(super) type Element<'a> = Node<'a, 'a>;

/// A map of styles, and a set of them. Every paragraph and every piece of text asks for its own, so
/// the hash has to be a quick one.
type Map<K, V> = HashMap<K, V, foldhash::fast::RandomState>;
type Set<K> = HashSet<K, foldhash::fast::RandomState>;

/// Documents nest far less than this. The readers below call themselves for each level.
const NESTING: usize = 200;
/// One element can stand for any number of spaces. More than these only fill a line.
const SPACES: usize = 256;

#[inline]
pub(super) fn attr<'a>(node: Element<'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

pub(super) fn tag<'a>(node: Element<'a>) -> &'a str {
    node.tag_name().name()
}

/// How many rows or cells an element stands for, or covers.
/// How often a cell, a row or a column stands there, or how many of them it takes.
pub(super) fn count(node: Element<'_>, key: &str) -> Result<usize> {
    let count = attr(node, key).map_or(Some(1), times);
    count.ok_or_else(|| invalid("invalid OpenDocument repetition"))
}

/// Far more rows and columns than any table has, and few enough to be added up
const MOST: usize = u32::MAX as usize;

/// A number of repetitions. Some programs write 0 or less, which others read as 1.
pub(crate) fn times(text: &str) -> Option<usize> {
    match text.parse::<usize>() {
        Ok(count) => Some(count.max(1)),
        Err(error) if *error.kind() == IntErrorKind::PosOverflow => Some(MOST),
        Err(_) => {
            let less = text.strip_prefix('-')?;
            (!less.is_empty() && less.bytes().all(|sign| sign.is_ascii_digit())).then_some(1)
        }
    }
}

/// The level of a heading, from 1.
fn level_of(node: Element<'_>) -> u8 {
    let level = attr(node, "outline-level").and_then(|level| level.parse().ok());
    level.unwrap_or(1).clamp(1, 6)
}

/// Sections, fields and paragraphs can be hidden in the file itself, also by a condition.
fn vanishes(node: Element<'_>) -> bool {
    attr(node, "display") == Some("none") || attr(node, "is-hidden") == Some("true")
}

fn is_drawing(node: Element<'_>) -> bool {
    node.tag_name()
        .namespace()
        .is_some_and(|n| n.contains("drawing"))
}

/// ODF 1.3 gives drawing objects an accessible title and
/// description. Only these children belong to the drawing. A text:title
/// field is ordinary paragraph content.
fn description<'a>(node: Element<'a>) -> Option<&'a str> {
    if !matches!(tag(node), "title" | "desc")
        || !matches!(
            node.tag_name().namespace(),
            Some(
                "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
                    | "http://www.w3.org/2000/svg"
            )
        )
        || !node
            .parent_element()
            .is_some_and(|parent| is_drawing(parent) && !holds_text(parent))
    {
        return None;
    }
    let text = node.text()?.trim();
    crate::office::pictures::written(text).then_some(text)
}

/// Whether a frame is a text box and no picture. Its words stand in it, and no program shows what is
/// said about it, which can be a note of another program for itself.
fn holds_text(frame: Element<'_>) -> bool {
    let holds = |name: &str| frame.children().any(|child| tag(child) == name);
    holds("text-box")
        && !["image", "object", "object-ole"]
            .iter()
            .any(|name| holds(name))
}

/// The title and the description of the frame around a picture.
pub(super) fn described<'a>(image: Element<'a>) -> Vec<&'a str> {
    let frame = image.parent_element().filter(|n| tag(*n) == "frame");
    let words = frame.map(|frame| frame.children().filter_map(description).collect());
    let mut words: Vec<&str> = words.unwrap_or_default();
    words.dedup();
    words
}

/// What somebody wrote about a picture, as one text.
pub(super) fn words(image: Element<'_>) -> Option<String> {
    let words = described(image);
    (!words.is_empty()).then(|| words.join(". "))
}

/// The family of the style that a drawing names.
fn family(node: Element<'_>) -> &'static str {
    let named = node.attributes().find(|a| a.name() == "style-name");
    match named.and_then(|named| named.namespace()) {
        Some(space) if space.contains("presentation") => "presentation",
        _ => "graphic",
    }
}

/// Whether an element is or holds a picture.
fn holds_picture(node: Element<'_>) -> bool {
    node.descendants()
        .any(|n| tag(n) == "image" && is_drawing(n))
}

/// The pictures in what does not show. A frame or a group counts once, whatever it holds.
fn pictures_in(node: Element<'_>) -> usize {
    let (mut count, mut next) = (0usize, vec![node]);
    while let Some(node) = next.pop() {
        match tag(node) {
            // Nothing below a frame or group without a picture is one.
            "frame" | "g" | "image" if is_drawing(node) => {
                count += usize::from(holds_picture(node))
            }
            _ => next.extend(node.children().filter(|n| n.is_element())),
        }
    }
    count
}

fn nested(depth: usize) -> Result<()> {
    if depth > NESTING {
        return Err(Error::Limit("OpenDocument nesting", NESTING));
    }
    Ok(())
}

/// The rows or columns of a table, whether they are hidden, and whether they belong to its header.
/// Those of a table inside a cell are not among them.
pub(super) fn axis<'a>(
    table: Element<'a>,
    item: &'static str,
) -> impl Iterator<Item = (Element<'a>, bool, bool)> {
    let mut groups = vec![(table.children(), false, false)];
    std::iter::from_fn(move || {
        loop {
            let (nodes, hidden, header) = groups.last_mut()?;
            let (hidden, header) = (*hidden, *header);
            let Some(node) = nodes.next() else {
                groups.pop();
                continue;
            };
            let name = tag(node);
            if name == item {
                let shows = matches!(attr(node, "visibility"), None | Some("visible"));
                return Some((node, hidden || !shows, header));
            }
            if let Some(rest) = name.strip_prefix(item)
                && matches!(rest, "s" | "-group")
            {
                let collapsed = attr(node, "display") == Some("false");
                groups.push((node.children(), hidden || collapsed, header));
            } else if matches!(name, "table-header-rows" | "table-header-columns") {
                groups.push((node.children(), hidden, true));
            }
        }
    })
}

/// Rows or columns that do not show, as ranges in order. A range can be a million rows long.
#[derive(Default)]
pub(super) struct Runs(Vec<(usize, usize, usize)>);

impl Runs {
    pub fn push(&mut self, start: usize, end: usize) {
        let before = self.0.last().map_or(0, |run| run.2 + run.1 - run.0);
        self.0.push((start, end, before));
    }

    pub fn contains(&self, at: usize) -> bool {
        self.end(at).is_some()
    }

    /// The end of the range with this row or column.
    pub fn end(&self, at: usize) -> Option<usize> {
        let i = self.0.partition_point(|run| run.0 <= at);
        self.0[..i].last().map(|run| run.1).filter(|&end| at < end)
    }

    /// The index of a row or column among those that show.
    pub fn index(&self, at: usize) -> usize {
        let i = self.0.partition_point(|run| run.0 < at);
        at - self.0[..i]
            .last()
            .map_or(0, |run| run.2 + at.min(run.1) - run.0)
    }
}

/// The text of a paragraph while it is read.
#[derive(Default)]
struct Line {
    text: String,
    prose: bool,
    look: emphasis::Look,
    styled: Vec<(std::ops::Range<usize>, emphasis::Look)>,
    /// Whether a blank in the XML stands for a space here.
    open: bool,
    /// Whether the paragraph does not show
    hidden: bool,
    /// Whether the last text in it is hidden.
    concealing: bool,
    /// Where its first counter stands, such as the number of a table.
    counter: Option<usize>,
    /// The marks of the notes in a link, which stand after it
    marks: Option<String>,
    /// Whether the text at this place is raised or lowered, and the mark that stands open in `text`.
    script: Option<Script>,
    opened: Option<Script>,
    /// The symbol font of the text at this place, if it stands in one.
    face: Option<Face>,
}

impl Line {
    // Keep the original byte positions until heading and caption detection have finished.
    fn marked(&self) -> Cow<'_, str> {
        if self.styled.is_empty() {
            return Cow::Borrowed(&self.text);
        }
        let mut parts = Vec::new();
        let mut at = 0;
        for (range, look) in &self.styled {
            if at < range.start {
                parts.push(emphasis::Part::Words(
                    self.text[at..range.start].into(),
                    emphasis::Look::default(),
                ));
            }
            parts.push(emphasis::Part::Words(
                self.text[range.clone()].into(),
                *look,
            ));
            at = range.end;
        }
        parts.push(emphasis::Part::Words(
            self.text[at..].into(),
            emphasis::Look::default(),
        ));
        Cow::Owned(emphasis::join(parts))
    }

    fn apply(&mut self, signs: Signs<'_>) {
        if let Some(weight) = signs[0] {
            self.look.bold = heavy(weight);
        }
        if let Some(slant) = signs[1] {
            self.look.italic = matches!(slant, "italic" | "oblique");
        }
    }

    /// Closes the open mark of raised or lowered text and opens the one that the next text needs.
    fn turn(&mut self, script: Option<Script>) {
        let last = std::mem::replace(&mut self.opened, script);
        if last != script {
            self.text.extend(last.map(|script| script.marks()[1]));
            self.text.extend(script.map(|script| script.marks()[0]));
        }
    }

    fn push(&mut self, c: char, times: usize) {
        self.text.extend(std::iter::repeat_n(c, times));
        self.open = true;
    }

    /// Text of the XML. Its blanks and line breaks stand for one space.
    fn write(&mut self, data: &str) {
        match self.face {
            Some(face) => self.words(data, |text, word| text.push_str(&face.drawn(word))),
            None => self.words(data, String::push_str),
        }
    }

    fn words(&mut self, mut data: &str, put: impl Fn(&mut String, &str)) {
        let blank = |b| matches!(b, b' ' | b'\t' | b'\r' | b'\n');
        while !data.is_empty() {
            let end = data.bytes().position(blank).unwrap_or(data.len());
            if end > 0 {
                self.turn(self.script);
                let start = self.text.len();
                put(&mut self.text, &data[..end]);
                if self.look != emphasis::Look::default() && self.text.len() > start {
                    if let Some((range, last)) = self.styled.last_mut()
                        && *last == self.look
                        && self.text[range.end..start].trim().is_empty()
                        && !self.text[range.end..start].contains('\n')
                    {
                        range.end = self.text.len();
                    } else {
                        self.styled.push((start..self.text.len(), self.look));
                    }
                }
                self.open = true;
                self.concealing = false;
            }
            if end == data.len() {
                break;
            }
            if std::mem::take(&mut self.open) {
                self.text.push(' ');
            }
            data = &data[end + 1..];
        }
    }

    /// `Table 3: Sales`, where a field counts the tables right behind the first words.
    fn is_caption(&self) -> bool {
        self.counter.is_some_and(|at| {
            let label = self.text[..at].trim();
            label.contains(char::is_alphabetic)
                && !label.contains(|c: char| c.is_ascii_digit())
                && label.chars().count() <= 24
        })
    }
}

/// What a data style shows of a value.
#[derive(Default)]
struct Pattern<'a> {
    /// Whether it is one for texts. Any other leaves a text as it is.
    text: bool,
    /// The value or a part of it, and not only words that stand there for any value.
    value: bool,
    /// Other data styles that take its place under a condition, such as `value()>=0`.
    sections: Vec<(&'a str, &'a str)>,
}

impl<'a> Pattern<'a> {
    fn new(node: Element<'a>) -> Self {
        let mut pattern = Self {
            text: tag(node) == "text-style",
            ..Self::default()
        };
        for part in node.children().filter(|n| n.is_element()) {
            match tag(part) {
                "map" => {
                    let section = attr(part, "condition").zip(attr(part, "apply-style-name"));
                    pattern.sections.extend(section);
                }
                "text" | "fill-character" | "currency-symbol" | "text-properties" => {}
                _ => pattern.value = true,
            }
        }
        pattern
    }
}

/// Whether a number meets a condition such as `value()<=0`. One of another kind says nothing.
fn meets(condition: &str, n: f64) -> Option<bool> {
    let rule = condition.trim().strip_prefix("value()")?.trim_start();
    let end = rule.find(|c: char| !"<>=!".contains(c))?;
    let other: f64 = rule[end..].trim().parse().ok()?;
    Some(match &rule[..end] {
        "<" => n < other,
        "<=" => n <= other,
        ">" => n > other,
        ">=" => n >= other,
        "=" => n == other,
        "!=" | "<>" => n != other,
        _ => return None,
    })
}

/// What a style says about how its text or its cell looks: weight, slant, size, colour and place of
/// the text, and the colour behind it.
type Signs<'a> = [Option<&'a str>; 6];

/// The signs that a style gives itself.
fn signs(style: Element<'_>) -> Signs<'_> {
    let mut signs = Signs::default();
    for set in style.children() {
        let cell = tag(set) == "table-cell-properties";
        for sign in set.attributes() {
            let at = match sign.name() {
                "font-weight" => 0,
                "font-style" => 1,
                "font-size" => 2,
                "color" => 3,
                "text-align" => 4,
                "background-color" if cell => 5,
                _ => continue,
            };
            signs[at] = Some(sign.value());
        }
    }
    signs
}

/// Whether letters of this weight are bold.
fn heavy(weight: &str) -> bool {
    weight == "bold" || weight.parse().is_ok_and(|weight: u16| weight >= 600)
}

/// Fills in what the signs leave open.
fn complete<'a>(signs: &mut Signs<'a>, with: Signs<'a>) {
    for (sign, other) in signs.iter_mut().zip(with) {
        *sign = sign.or(other);
    }
}

/// A symbol font such as Wingdings, whose letters are signs.
#[derive(Clone, Copy)]
struct Face {
    font: Font,
    /// Whether it draws its signs for usual letters too, and not only for the codes of signs.
    letters: bool,
}

impl Face {
    /// The symbol font of a `style:font-face`, if it is one. A list begins with the font that is meant.
    fn of(node: Element<'_>) -> Option<Self> {
        let name = attr(node, "font-family")?.split([',', ';']).next()?;
        let name = name.trim_matches(['\'', '"', ' ']);
        Some(Self {
            font: Font::named(name)?,
            letters: exists(name) || attr(node, "font-charset") == Some("x-symbol"),
        })
    }

    fn drawn(self, text: &str) -> String {
        drawn(text, self.letters.then_some(self.font), Some(self.font))
    }
}

/// Whether the body of a file has the code of a sign in a symbol font, U+F020 to U+F0FF. The styles before
/// it have such codes for the bullets of lists.
fn has_signs(content: &str) -> bool {
    let content = content.as_bytes();
    let sign = |&at: &usize| matches!(content.get(at + 1), Some(0x80..=0x83));
    let last = memchr::memrchr_iter(0xEF, content).find(sign);
    last.is_some_and(|at| memchr::memmem::find(&content[at..], b"<office:body").is_none())
}

/// What a style itself says. Its parent says the rest.
struct Style<'a> {
    node: Element<'a>,
    parent: Option<&'a str>,
    hidden: Option<bool>,
    bold: Option<bool>,
    script: Option<Option<Script>>,
    face: Option<Option<Face>>,
    secret: Option<bool>,
    left: Option<bool>,
    right: Option<bool>,
    size: Option<f32>,
    cropped: Option<bool>,
    data: Option<&'a str>,
    list: Option<&'a str>,
}

/// What styles say, by their family, their name and what somebody asked for.
type Said<'a> = HashMap<(&'a str, &'a str, &'a str), Option<&'a str>>;

/// What the styles say about hidden and bold text, by style family and name.
#[derive(Default)]
pub(super) struct Styles<'a> {
    hidden: Set<(&'a str, &'a str)>,
    bold: Set<(&'a str, &'a str)>,
    all: Map<(&'a str, &'a str), Style<'a>>,
    /// How the styles look that were asked for, with what their parents say
    signs: RefCell<Map<(&'a str, &'a str), Signs<'a>>>,
    /// What the styles say under a name, each with its parents, as far as somebody has asked
    said: RefCell<Said<'a>>,
    /// Text styles that say where their text stands: raised, lowered, or on the line.
    scripts: Map<&'a str, Option<Script>>,
    /// The font of the text and paragraph styles that name one, in a file with a symbol font: this font,
    /// or None for any other.
    faces: Map<(&'a str, &'a str), Option<Face>>,
    /// Cell styles that show nothing at all on a protected sheet.
    secret: Set<&'a str>,
    /// Whether the cells of a style have a line at the left and at the right, if one of them is there.
    sides: Map<&'a str, (bool, bool)>,
    /// The heights of rows and the widths of columns below `bands::LINE`, in points.
    sizes: Map<(&'a str, &'a str), f32>,
    /// The data styles, and those of the cell styles.
    patterns: Map<&'a str, Pattern<'a>>,
    data: Map<&'a str, &'a str>,
    /// Layers of drawings that do not show (`draw:display="none"`)
    layers: Set<&'a str>,
    /// Pictures made transparent by style or fully covered on a slide.
    covered: Set<Element<'a>>,
    /// The width of the columns of a style, and their share of the table. 0 where it gives none
    widths: Map<&'a str, [f32; 2]>,
    /// Graphic styles whose `fo:clip` crops their picture.
    cropped: Set<&'a str>,
    /// Graphic styles whose `fo:clip` explicitly leaves their picture uncropped.
    uncropped: Set<&'a str>,
    /// Whether a `<style:default-style>` for graphic/presentation crops pictures by default.
    default_cropped: bool,
    /// With OCR, pictures in a paragraph stand apart from it, to be read.
    pub pictures: bool,
    /// The caller gets the pictures, or gives texts for them, and nobody reads them.
    pub hands: bool,
    /// The text has a sign for each picture that the caller gets.
    pub named: bool,
    /// Without OCR, embedded EMF/WMF metafiles can carry vector text of their own.
    pub metafiles: bool,
    /// Rendered text of embedded MathML formula subdocuments (`Object N/content.xml`).
    pub formulas: Option<&'a HashMap<String, String>>,
    lists: Lists<'a>,
    /// Paragraph styles that belong to no list. A heading of one has no number.
    unlisted: Set<&'a str>,
    notes: std::cell::RefCell<Notes>,
    /// Paragraphs and stretches of text that do not show.
    pub concealed: std::cell::Cell<usize>,
    /// Pictures that do not show; a frame or group counts once.
    pub unseen: std::cell::Cell<usize>,
    /// The number that the slide in hand shows, if one is in hand.
    number: std::cell::Cell<Option<usize>>,
}

/// A length such as `0.45cm` in points.
fn points(length: &str) -> Option<f32> {
    let unit = length.trim();
    let unit = unit.trim_start_matches(|c: char| !c.is_ascii_alphabetic());
    let unit = match unit {
        "cm" => 72.0 / 2.54,
        "mm" => 7.2 / 2.54,
        "in" => 72.0,
        "pt" => 1.0,
        "pc" => 12.0,
        "px" => 0.75,
        _ => return None,
    };
    parse_leading_number(length).map(|size| (size * unit) as f32)
}

/// Parse a leading finite floating-point number (including optional scientific
/// notation) from an ODF CSS length or percentage such as `"0.5cm"`, `"-1e-3in"`,
/// or `"0%"`. Returns `None` when malformed.
fn parse_leading_number(s: &str) -> Option<f64> {
    let bytes = s.trim().as_bytes();
    let mut i = 0;
    if bytes.get(i).is_some_and(|b| matches!(b, b'+' | b'-')) {
        i += 1;
    }
    let start_digits = i;
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let mut has_digits = i > start_digits;
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        let frac_start = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        has_digits |= i > frac_start;
    }
    if !has_digits {
        return None;
    }
    if bytes.get(i).is_some_and(|b| matches!(b, b'e' | b'E')) {
        let mut j = i + 1;
        if bytes.get(j).is_some_and(|b| matches!(b, b'+' | b'-')) {
            j += 1;
        }
        let exp_start = j;
        while bytes.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    s.trim()[..i].parse::<f64>().ok().filter(|v| v.is_finite())
}

/// What a `style:text-position` such as `super 58%`, `-33% 58%` or `0% 100%` makes of a text. One
/// that is moved by less than a sixth of its size stands on its line, as in Word files.
fn script(position: &str) -> Option<Script> {
    let place = position.split_whitespace().next().unwrap_or_default();
    match (place, parse_leading_number(place)) {
        ("super", _) => Some(Script::Raised),
        ("sub", _) => Some(Script::Lowered),
        (_, Some(percent)) if percent * 6.0 >= 100.0 => Some(Script::Raised),
        (_, Some(percent)) if percent * -6.0 >= 100.0 => Some(Script::Lowered),
        _ => None,
    }
}

/// The value of an attribute in a tag that begins `xml`, or in one that follows it.
fn value<'x>(xml: &'x [u8], key: &str) -> Option<&'x [u8]> {
    let rest = &xml[memchr::memmem::find(xml, key.as_bytes())? + key.len()..];
    let quote = *rest.first().filter(|quote| b"\"'".contains(quote))?;
    rest[1..].split(|&b| b == quote).next()
}

/// Whether the text needs one of the common styles that raise or lower it. Most files only have
/// those for the marks of notes, which stand around a note and nothing else.
fn raises(styles: &str, content: &str) -> bool {
    let styles = styles.as_bytes();
    let mut searches = 8;
    memchr::memmem::find_iter(styles, "text-position=").any(|at| {
        let place = value(&styles[at..], "text-position=");
        let place = place.and_then(|place| std::str::from_utf8(place).ok());
        place.and_then(script).is_some()
            && memchr::memmem::rfind(&styles[..at], b"<style:style ")
                .and_then(|start| value(&styles[start..at], "style:name="))
                .is_some_and(|name| {
                    let parent = [b"parent-style-name=\"", name, b"\""].concat();
                    words_in(content.as_bytes(), name, &mut searches)
                        || memchr::memmem::find(styles, &parent).is_some()
                })
    })
}

/// Whether words stand in a style, or in one that has it as its parent. After some `searches` the
/// answer is yes.
fn words_in(content: &[u8], style: &[u8], searches: &mut u8) -> bool {
    if *searches == 0 || style.is_empty() {
        return *searches == 0;
    }
    *searches -= 1;
    memchr::memmem::find_iter(content, style).any(|at| {
        let (before, after) = (&content[..at], &content[at + style.len()..]);
        if !before.ends_with(b"style-name=\"") || !after.starts_with(b"\"") {
            return false;
        }
        if !before.ends_with(b"parent-style-name=\"") {
            return !after[1..].starts_with(b"><text:note ");
        }
        memchr::memmem::rfind(before, b"<style:style ")
            .and_then(|start| value(&content[start..], "style:name="))
            .is_none_or(|own| words_in(content, own, searches))
    })
}

/// Whether an ODF `fo:clip` attribute crops a picture (any non-zero inset in `rect(...)`,
/// or any unparseable clip value — fail closed).
fn is_cropped_clip(clip: &str) -> bool {
    let clip = clip.trim();
    if clip.eq_ignore_ascii_case("auto") {
        return false;
    }
    let Some(inner) = clip
        .get(..5)
        .filter(|p| p.eq_ignore_ascii_case("rect("))
        .and_then(|_| clip[5..].strip_suffix(')'))
    else {
        return true;
    };
    let parts: Vec<&str> = if inner.contains(',') {
        inner.split(',').collect()
    } else {
        inner.split_whitespace().collect()
    };
    if parts.is_empty() || parts.len() > 4 {
        return true;
    }
    parts.into_iter().any(|part| {
        let part = part.trim();
        if part.eq_ignore_ascii_case("auto") {
            return false;
        }
        match parse_leading_number(part) {
            Some(v) => v.abs() > 1e-6,
            None => true,
        }
    })
}

/// Whether an ODF length attribute (`svg:width` / `svg:height`) specifies zero,
/// negative, or unparseable size (fail closed).
fn bad_or_zero_length(value: &str) -> bool {
    !matches!(parse_leading_number(value), Some(v) if v > 0.0)
}

fn is_scale_rel(value: &str) -> bool {
    let v = value.trim();
    v.eq_ignore_ascii_case("scale") || v.eq_ignore_ascii_case("scale-min")
}

/// Whether an ODF relative length attribute (`style:rel-width` / `style:rel-height`)
/// specifies zero, negative, or unparseable size (`"scale"` / `"scale-min"` keep the
/// other axis's ratio per ODF 1.3 §19.512).
fn bad_or_zero_rel(value: &str) -> bool {
    !is_scale_rel(value) && bad_or_zero_length(value)
}

fn is_metafile_href(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".emf")
        || lower.ends_with(".wmf")
        || lower.ends_with(".emz")
        || lower.ends_with(".wmz")
}

/// The pictures below an element that name a metafile, and its name.
fn metafiles<'a>(root: Element<'a>) -> Vec<(Element<'a>, &'a str)> {
    let images = root
        .descendants()
        .filter(|n| tag(*n) == "image" && is_drawing(*n));
    let named = images.filter_map(|n| Some((n, attr(n, "href")?.trim_start_matches("./"))));
    named.filter(|(_, href)| is_metafile_href(href)).collect()
}

/// Whether a `<draw:image>` stands inside a cropped, zero-sized, unparseably-sized,
/// or dimension-less `<draw:frame>` (fail closed).
fn frame_is_cut(node: Element<'_>, styles: &Styles<'_>) -> bool {
    let mut saw_frame = false;
    for ancestor in node.ancestors() {
        let kind = tag(ancestor);
        if matches!(kind, "body" | "page") {
            break;
        }
        if kind == "frame" {
            saw_frame = true;
            let width = attr(ancestor, "width");
            let rel_width = attr(ancestor, "rel-width");
            let height = attr(ancestor, "height");
            let rel_height = attr(ancestor, "rel-height");
            let bad_w = match (width, rel_width) {
                (None, None) => true,
                (w, rw) => w.is_some_and(bad_or_zero_length) || rw.is_some_and(bad_or_zero_rel),
            };
            let bad_h = match (height, rel_height) {
                (None, None) => true,
                (h, rh) => h.is_some_and(bad_or_zero_length) || rh.is_some_and(bad_or_zero_rel),
            };
            if bad_w
                || bad_h
                || (width.is_none()
                    && height.is_none()
                    && rel_width.is_some_and(is_scale_rel)
                    && rel_height.is_some_and(is_scale_rel))
            {
                return true;
            }
            let mut explicit_uncropped = false;
            for a in ancestor.attributes().filter(|a| a.name() == "style-name") {
                if styles.cropped.contains(a.value()) {
                    return true;
                }
                if styles.uncropped.contains(a.value()) {
                    explicit_uncropped = true;
                }
            }
            if styles.default_cropped && !explicit_uncropped {
                return true;
            }
        }
    }
    !saw_frame
}

/// Resolve an embedded MathML formula from `<draw:object xlink:href="...">` or an inline `<math>`.
fn object_formula<'a>(
    node: Element<'a>,
    formulas: Option<&'a HashMap<String, String>>,
) -> Option<std::borrow::Cow<'a, str>> {
    if let Some(href) = attr(node, "href")
        && let Some(map) = formulas
    {
        let key = href.trim_start_matches("./").trim_end_matches('/');
        if let Some(text) = map.get(key) {
            return Some(std::borrow::Cow::Borrowed(text.as_str()));
        }
    }
    let math = node.children().find(|n| {
        tag(*n) == "math"
            && n.tag_name()
                .namespace()
                .is_some_and(|ns| ns.contains("MathML"))
    })?;
    crate::markup::mathml_node(math).map(std::borrow::Cow::Owned)
}

/// External hyperlink targets that remain meaningful outside an OpenDocument package.
pub(super) fn link_target(href: &str) -> Option<String> {
    let url: String = href.trim().chars().filter(|c| !c.is_control()).collect();
    let (scheme, rest) = url.split_once(':')?;
    let allowed = [
        "http", "https", "mailto", "tel", "ftp", "ftps", "sms", "callto",
    ]
    .iter()
    .any(|s| scheme.eq_ignore_ascii_case(s));
    if !allowed || rest.is_empty() || rest == "//" {
        return None;
    }
    Some(url)
}

/// Whether the visible link text already states the address.
fn shown_is_target(shown: &str, target: &str) -> bool {
    if let Some(address) = target.strip_prefix("mailto:") {
        return address.eq_ignore_ascii_case(shown.strip_prefix("mailto:").unwrap_or(shown));
    }
    let shown = shown.strip_suffix('/').unwrap_or(shown);
    let target = target.strip_suffix('/').unwrap_or(target);
    shown == target
        || shown.starts_with("www.")
            && ["http://", "https://"]
                .iter()
                .any(|scheme| target.strip_prefix(scheme) == Some(shown))
}

/// The lines of a paragraph.
fn breaks(text: &str) -> String {
    text.replace('\n', &marks::own("  \n"))
}

/// Whether an element belongs to the text, as the link of some words and not that of a drawing does.
fn of_text(node: Element<'_>) -> bool {
    let name = node.tag_name();
    name.namespace().is_none_or(|n| n.contains("text"))
}

fn push_link(out: &mut String, label: &str, target: &str) {
    let shown = label.trim();
    if shown.is_empty() || shown.contains('\n') || shown_is_target(shown, target) {
        out.push_str(label);
        return;
    }
    let lead = label.len() - label.trim_start().len();
    let trail = label.len() - label.trim_end().len();
    out.push_str(&label[..lead]);
    marks::put(out, "[");
    out.push_str(shown);
    marks::put(out, &format!("]({})", marks::address(target)));
    out.push_str(&label[label.len() - trail..]);
}

impl<'a> Styles<'a> {
    pub fn new(content: Element<'a>, common: Option<Element<'a>>) -> Self {
        let mut all: Map<_, Style<'a>> = Map::default();
        let mut styles = Self::default();
        let decls = common.into_iter().chain([content]);
        let decls = decls.flat_map(|root| root.children());
        let decls = decls.filter(|n| tag(*n) == "font-face-decls");
        let symbols: Map<_, _> = decls
            .flat_map(|n| n.children())
            .filter_map(|node| Some((attr(node, "name")?, Face::of(node)?)))
            .collect();
        // Most files have such a font for the bullets of their lists, and no style of text with it.
        let mut faces = false;
        // Common styles have names of their own. The automatic ones beside them belong to masters.
        for (root, group) in [
            (common, "styles"),
            (Some(content), "styles"),
            (Some(content), "automatic-styles"),
        ] {
            let groups = root.into_iter().flat_map(|root| root.children());
            for style in groups
                .filter(|n| tag(*n) == group)
                .flat_map(|n| n.children())
            {
                if tag(style) == "default-style"
                    && matches!(attr(style, "family"), Some("graphic" | "presentation"))
                {
                    for set in style.children().filter(|n| tag(*n) == "graphic-properties") {
                        if let Some(clip) = attr(set, "clip") {
                            styles.default_cropped |= is_cropped_clip(clip);
                        }
                    }
                    continue;
                }
                if styles.lists.keep(style) {
                    continue;
                }
                let Some(name) = attr(style, "name") else {
                    continue;
                };
                let Some(family) = attr(style, "family") else {
                    if tag(style).ends_with("-style") {
                        styles.patterns.insert(name, Pattern::new(style));
                    }
                    continue;
                };
                let mut own = Style {
                    node: style,
                    parent: attr(style, "parent-style-name"),
                    hidden: None,
                    bold: None,
                    script: None,
                    face: None,
                    secret: None,
                    left: None,
                    right: None,
                    size: None,
                    cropped: None,
                    data: attr(style, "data-style-name"),
                    list: attr(style, "list-style-name"),
                };
                for set in style.children() {
                    let hidden = match tag(set) {
                        "table-properties" => attr(set, "display").map(|v| v == "false"),
                        "drawing-page-properties" => attr(set, "visibility").map(|v| v == "hidden"),
                        "table-row-properties" => {
                            own.size = attr(set, "row-height").and_then(points);
                            None
                        }
                        "table-column-properties" => {
                            own.size = attr(set, "column-width").and_then(points);
                            let share = attr(set, "rel-column-width")
                                .and_then(|share| share.trim_end_matches('*').parse().ok());
                            let widths = [own.size, share].map(|width: Option<f32>| {
                                width.filter(|w| (0. ..1e6).contains(w)).unwrap_or_default()
                            });
                            styles.widths.insert(name, widths);
                            None
                        }
                        "table-cell-properties" => {
                            own.secret = attr(set, "cell-protect")
                                .map(|v| v.split(' ').any(|v| v == "hidden-and-protected"));
                            // Such as `0.06pt solid #000000`, or `none`
                            let line = |side| {
                                let line = attr(set, side).or_else(|| attr(set, "border"));
                                line.map(|line| !line.split(' ').any(|word| word == "none"))
                            };
                            (own.left, own.right) = (line("border-left"), line("border-right"));
                            None
                        }
                        "text-properties" => {
                            let (mut weight, mut place, mut font) = (None, None, None);
                            let mut display = None;
                            // They have twenty attributes and more: one look at each.
                            for sign in set.attributes() {
                                let known = match sign.name() {
                                    "font-weight" => &mut weight,
                                    "text-position" => &mut place,
                                    "font-name" => &mut font,
                                    "display" => &mut display,
                                    _ => continue,
                                };
                                known.get_or_insert(sign.value());
                            }
                            own.bold = weight.map(heavy);
                            own.script = place.map(script);
                            if !symbols.is_empty() {
                                own.face = font.map(|name| symbols.get(name).copied());
                                faces |= matches!(own.face, Some(Some(_)));
                            }
                            display.map(|v| v == "none")
                        }
                        "graphic-properties" => {
                            if let Some(clip) = attr(set, "clip") {
                                own.cropped = Some(is_cropped_clip(clip));
                            }
                            None
                        }
                        _ => None,
                    };
                    own.hidden = own.hidden.or(hidden);
                }
                all.insert((family, name), own);
            }
        }
        // A layer hides all the drawings on it. Only the master styles define layers.
        let masters = [common, Some(content)].into_iter().flatten();
        let sets = masters
            .flat_map(|root| root.children())
            .filter(|n| tag(*n) == "master-styles")
            .flat_map(|n| n.children())
            .filter(|n| tag(*n) == "layer-set");
        for layer in sets
            .flat_map(|n| n.children())
            .filter(|n| tag(*n) == "layer")
        {
            if attr(layer, "display") == Some("none")
                && let Some(name) = attr(layer, "name")
            {
                styles.layers.insert(name);
            }
        }
        for &(family, name) in all.keys() {
            let (mut hidden, mut bold, mut next) = (None, None, Some(name));
            let (mut script, mut face) = (None, None);
            let (mut secret, mut cropped, mut data, mut list) = (None, None, None, None);
            let (mut size, mut left, mut right) = (None, None, None);
            // A chain of parents can be a circle in a damaged file.
            for _ in 0..32 {
                let Some(style) = next.and_then(|name| all.get(&(family, name))) else {
                    break;
                };
                hidden = hidden.or(style.hidden);
                bold = bold.or(style.bold);
                script = script.or(style.script);
                face = face.or(style.face);
                secret = secret.or(style.secret);
                size = size.or(style.size);
                left = left.or(style.left);
                right = right.or(style.right);
                cropped = cropped.or(style.cropped);
                data = data.or(style.data);
                list = list.or(style.list);
                next = style.parent;
            }
            if family == "table-cell" {
                styles
                    .secret
                    .extend(secret.filter(|&secret| secret).map(|_| name));
                styles.data.extend(data.map(|data| (name, data)));
                let sides = (left == Some(true), right == Some(true));
                if sides != (false, false) {
                    styles.sides.insert(name, sides);
                }
            }
            if matches!(family, "graphic" | "presentation") {
                if cropped == Some(true) {
                    styles.cropped.insert(name);
                } else if cropped == Some(false) {
                    styles.uncropped.insert(name);
                }
            }
            if hidden == Some(true) {
                styles.hidden.insert((family, name));
            }
            let size = size.filter(|&size| size < LINE);
            (styles.sizes).extend(size.map(|size| ((family, name), size)));
            if family == "paragraph" && list == Some("") {
                styles.unlisted.insert(name);
            }
            if bold == Some(true) {
                styles.bold.insert((family, name));
            }
            // A paragraph or a cell that is moved as a whole stands beside nothing.
            if family == "text" {
                styles.scripts.extend(script.map(|script| (name, script)));
            }
            if faces && matches!(family, "text" | "paragraph") {
                // Around a paragraph is no other font that it could take back.
                let face = face.filter(|face| face.is_some() || family == "text");
                (styles.faces).extend(face.map(|face| ((family, name), face)));
            }
        }
        styles.all = all;
        styles
    }

    fn conceal(&self) {
        self.concealed.set(self.concealed.get().saturating_add(1));
    }

    /// Whether an element does not show: hidden itself, or a drawing on a hidden layer.
    pub fn gone(&self, node: Element<'_>) -> bool {
        vanishes(node)
            || !self.covered.is_empty() && self.covered.contains(&node)
            || !self.layers.is_empty()
                && attr(node, "layer").is_some_and(|layer| self.layers.contains(layer))
    }

    /// Whether an element shows a picture.
    fn shows_picture(&self, node: Element<'_>) -> bool {
        let mut next = vec![node];
        while let Some(node) = next.pop() {
            if self.gone(node) {
                continue;
            }
            if tag(node) == "image" && is_drawing(node) {
                return true;
            }
            next.extend(node.children().filter(|n| n.is_element()));
        }
        false
    }

    /// Counts the pictures in what does not show.
    fn unseen(&self, node: Element<'_>) {
        let pictures = pictures_in(node);
        self.unseen.set(self.unseen.get().saturating_add(pictures));
    }

    /// The pictures of a drawing that show, in the order of the file. Those that do not show
    /// are counted.
    pub fn shown_pictures(&self, node: Element<'a>, found: &mut Vec<Element<'a>>) {
        let mut next = vec![node];
        while let Some(node) = next.pop() {
            if self.gone(node) {
                self.unseen(node);
            } else if tag(node) == "image" && is_drawing(node) {
                found.push(node);
            } else {
                next.extend(node.children().filter(|n| n.is_element()).rev());
            }
        }
    }

    /// A stretch of hidden text in a paragraph counts once.
    fn hide(&self, line: &mut Line) {
        if !std::mem::replace(&mut line.concealing, true) {
            self.conceal();
        }
    }

    /// Whether the style of an element hides it.
    pub fn hides(&self, family: &str, node: Element<'_>) -> bool {
        !self.hidden.is_empty()
            && attr(node, "style-name").is_some_and(|name| self.hidden.contains(&(family, name)))
    }

    /// The height of a row or the width of a column in points, if that is small.
    pub fn size(&self, family: &str, node: Element<'_>) -> Option<f32> {
        if self.sizes.is_empty() {
            return None;
        }
        (self.sizes.get(&(family, attr(node, "style-name")?))).copied()
    }

    /// How the style of an element looks, with what its parents say.
    fn signs(&self, family: &'static str, node: Element<'a>) -> Signs<'a> {
        attr(node, "style-name").map_or_else(Signs::default, |name| self.looks(family, name))
    }

    fn looks(&self, family: &'static str, name: &'a str) -> Signs<'a> {
        if let Some(found) = self.signs.borrow().get(&(family, name)) {
            return *found;
        }
        let (mut found, mut next) = (Signs::default(), Some(name));
        for _ in 0..32 {
            let Some(style) = next.and_then(|name| self.all.get(&(family, name))) else {
                break;
            };
            complete(&mut found, signs(style.node));
            next = style.parent;
        }
        self.signs.borrow_mut().insert((family, name), found);
        found
    }

    /// How the text of a drawing looks where it does not say so itself.
    fn drawn(&self, node: Element<'a>) -> Signs<'a> {
        let own = attr(node, "text-style-name");
        let mut signs = own.map_or_else(Signs::default, |name| self.looks("paragraph", name));
        complete(&mut signs, self.signs(family(node), node));
        signs
    }

    /// What the style of an element says under a name, or one of its parents.
    fn says(&self, family: &'static str, node: Element<'a>, key: &'static str) -> Option<&'a str> {
        let name = attr(node, "style-name")?;
        if let Some(found) = self.said.borrow().get(&(family, name, key)) {
            return *found;
        }
        let (mut found, mut next) = (None, Some(name));
        for _ in 0..32 {
            let Some(style) = next.and_then(|name| self.all.get(&(family, name))) else {
                break;
            };
            found = style.node.children().find_map(|set| attr(set, key));
            if found.is_some() {
                break;
            }
            next = style.parent;
        }
        self.said.borrow_mut().insert((family, name, key), found);
        found
    }

    /// The first text in a cell that one can see.
    fn first_text(&self, cell: Element<'a>) -> Option<Element<'a>> {
        let mut next = cell.first_child();
        while let Some(node) = next {
            if node.is_text() && node.text().is_some_and(shows) {
                return Some(node);
            }
            let open = node.is_element()
                && !matches!(tag(node), "table" | "note" | "annotation")
                && !self.gone(node);
            let inside = open.then(|| node.first_child()).flatten();
            let mut around = node.ancestors().take_while(|node| *node != cell);
            next = inside.or_else(|| around.find_map(|node| node.next_sibling()));
        }
        None
    }

    /// How a cell of a table and the first text in it look.
    fn look(&self, cell: Element<'a>) -> Option<Look> {
        let text = self.first_text(cell)?;
        let mut signs = Signs::default();
        for node in text.ancestors().take_while(|node| *node != cell) {
            match tag(node) {
                "span" => complete(&mut signs, self.signs("text", node)),
                "p" | "h" => complete(&mut signs, self.signs("paragraph", node)),
                _ => {}
            }
        }
        complete(&mut signs, self.signs("table-cell", cell));
        // What says no more than nothing
        let [text @ .., cell] = &mut signs;
        for sign in text {
            sign.take_if(|sign| matches!(*sign, "normal" | "start" | "left" | "#000000"));
        }
        cell.take_if(|sign| matches!(*sign, "transparent" | "#ffffff"));
        Some(Look::new(signs))
    }

    /// The font that the style of a paragraph or span names: a symbol font, or None for any other.
    #[inline]
    fn face(&self, family: &str, node: Element<'_>) -> Option<Option<Face>> {
        match self.faces.is_empty() {
            true => None,
            false => self.named_face(family, node),
        }
    }

    #[cold]
    fn named_face(&self, family: &str, node: Element<'_>) -> Option<Option<Face>> {
        let name = attr(node, "style-name")?;
        self.faces.get(&(family, name)).copied()
    }

    /// Whether the cells of a style have a line at the left and at the right.
    pub fn sides(&self, name: &str) -> (bool, bool) {
        self.sides.get(name).copied().unwrap_or_default()
    }

    pub fn is_bold(&self, family: &str, name: &str) -> bool {
        self.bold.contains(&(family, name))
    }

    /// Whether the cells of a style show nothing on a protected sheet: neither their formula nor
    /// its result.
    pub fn is_secret(&self, name: &str) -> bool {
        self.secret.contains(name)
    }

    /// Whether the cells of a style show something of a number, or of a text where there is none.
    /// A style can show nothing in its place, or other words. Nothing is known of a style that the
    /// file does not have.
    pub fn tells(&self, name: &str, number: Option<f64>) -> Option<bool> {
        let Some(data) = self.data.get(name) else {
            return Some(true);
        };
        let pattern = self.patterns.get(data)?;
        let Some(n) = number else {
            return Some(!pattern.text || pattern.value);
        };
        for (condition, section) in &pattern.sections {
            if meets(condition, n)? {
                return Some(self.patterns.get(section)?.value);
            }
        }
        Some(pattern.value)
    }

    /// The words of a link with its address. Programs cut a link in pieces, also in the middle of a word.
    /// This stands apart from `inline`, which calls itself for each element inside of another one and
    /// has to take little room on the stack.
    fn link(
        &self,
        child: Element<'a>,
        line: &mut Line,
        aside: &mut Vec<Element<'a>>,
        depth: usize,
    ) -> Result<()> {
        let leads = |node: Element<'a>| {
            let link = node.is_element() && tag(node) == "a" && of_text(node);
            let href = attr(node, "href").filter(|_| link && !self.gone(node));
            href.and_then(link_target)
        };
        let Some(target) = attr(child, "href").and_then(link_target) else {
            return self.inline(child, line, aside, depth + 1, false);
        };
        let same = |node: &Element<'a>| leads(*node).as_ref() == Some(&target);
        if child.prev_sibling().is_some_and(|last| same(&last)) {
            return Ok(());
        }
        let mut inner = Line {
            prose: line.prose,
            look: line.look,
            open: line.open,
            concealing: line.concealing,
            marks: Some(String::new()),
            script: line.script,
            face: line.face,
            ..Line::default()
        };
        let pieces = std::iter::successors(Some(child), |node| node.next_sibling());
        for piece in pieces.take_while(same) {
            self.inline(piece, &mut inner, aside, depth + 1, false)?;
        }
        // The marks of its text stand inside the link.
        inner.turn(None);
        line.turn(None);
        line.hidden |= inner.hidden;
        line.concealing = inner.concealing;
        line.open = inner.open;
        push_link(&mut line.text, &inner.marked(), &target);
        line.text.push_str(&inner.marks.unwrap_or_default());
        Ok(())
    }

    fn inline(
        &self,
        node: Element<'a>,
        line: &mut Line,
        aside: &mut Vec<Element<'a>>,
        depth: usize,
        links: bool,
    ) -> Result<()> {
        nested(depth)?;
        for child in node.children() {
            if child.is_text() {
                line.write(child.text().unwrap_or_default());
                continue;
            }
            if !child.is_element() {
                continue;
            }
            match tag(child) {
                // A mark in a paragraph that does not show
                "hidden-paragraph" => line.hidden |= vanishes(child),
                _ if self.gone(child) && holds_picture(child) => self.unseen(child),
                _ if self.gone(child) => self.hide(line),
                "s" => {
                    let spaces = attr(child, "c").and_then(|n| n.parse().ok()).unwrap_or(1);
                    line.push(' ', spaces.min(SPACES));
                }
                "tab" | "tab-stop" => line.push('\t', 1),
                "line-break" => {
                    line.turn(None);
                    line.push('\n', 1);
                }
                "note" if worded(child) => {
                    let mark = format!("[^{}]", self.notes.borrow_mut().label(child));
                    line.turn(None);
                    let mark = marks::own(&mark);
                    line.marks
                        .as_mut()
                        .unwrap_or(&mut line.text)
                        .push_str(&mark);
                    line.open = true;
                    aside.push(child);
                }
                "p" | "h" | "list" | "table" | "note" | "annotation" => aside.push(child),
                "image" if self.pictures || self.metafiles => aside.push(child),
                "span" if self.hides("text", child) => {
                    self.hide(line);
                    self.unseen(child);
                }
                "span" => {
                    let own = attr(child, "style-name").and_then(|name| self.scripts.get(name));
                    let around = (line.script, line.face, line.look);
                    if line.prose {
                        line.apply(self.signs("text", child));
                    }
                    line.script = own.copied().unwrap_or(line.script);
                    line.face = self.face("text", child).unwrap_or(line.face);
                    self.inline(child, line, aside, depth + 1, links)?;
                    (line.script, line.face, line.look) = around;
                }
                "object" => {
                    if let Some(formula) = object_formula(child, self.formulas) {
                        line.write(&formula);
                    }
                }
                "script" | "object-ole" | "binary-data" => (),
                // The name of a picture. The field with the title of the document shows.
                "title" | "desc"
                    if child
                        .tag_name()
                        .namespace()
                        .is_some_and(|n| n.contains("svg")) =>
                {
                    if description(child).is_some() {
                        aside.push(child);
                    }
                }
                // What the file holds for the number of a slide is that of the last program that drew it,
                // often a stand-in such as `<number>`.
                "page-number" if self.number.get().is_some() => {
                    let number = self.number.get().map(|number| number.to_string());
                    line.write(&number.unwrap_or_default());
                }
                "ruby-text" => {
                    line.push('(', 1);
                    self.inline(child, line, aside, depth + 1, false)?;
                    line.push(')', 1);
                }
                "a" if links && of_text(child) => self.link(child, line, aside, depth)?,
                // The label of a numbered heading
                "number" => {
                    self.inline(child, line, aside, depth + 1, false)?;
                    if std::mem::take(&mut line.open) {
                        line.text.push(' ');
                    }
                }
                name => {
                    if name == "sequence" {
                        line.counter.get_or_insert(line.text.len());
                    }
                    self.inline(child, line, aside, depth + 1, links)?;
                }
            }
        }
        Ok(())
    }

    /// The text that a paragraph shows. What stands apart from it, such as a note or the content of
    /// a text box, goes to `aside`.
    fn paragraph(
        &self,
        node: Element<'a>,
        aside: &mut Vec<Element<'a>>,
        depth: usize,
        links: bool,
    ) -> Result<Line> {
        self.read_line(node, aside, depth, links, false)
    }

    fn read_line(
        &self,
        node: Element<'a>,
        aside: &mut Vec<Element<'a>>,
        depth: usize,
        links: bool,
        prose: bool,
    ) -> Result<Line> {
        let mut line = Line {
            prose,
            face: self.face("paragraph", node).flatten(),
            ..Line::default()
        };
        if self.hides("paragraph", node) {
            self.conceal();
            self.unseen(node);
            line.hidden = true;
            return Ok(line);
        }
        let (known, before) = (aside.len(), self.concealed.get());
        let pictures = self.unseen.get();
        if prose {
            line.apply(self.signs("paragraph", node));
        }
        self.inline(node, &mut line, aside, depth, links)?;
        if line.hidden {
            // The paragraph counts once, whatever text it holds, and its pictures with it.
            self.concealed.set(before.saturating_add(1));
            self.unseen.set(pictures);
            self.unseen(node);
            aside.truncate(known);
            return Ok(Line {
                hidden: true,
                ..Line::default()
            });
        }
        line.text.truncate(line.text.trim_end().len());
        line.turn(None);
        Ok(line)
    }

    /// The number of a paragraph that shows, or `-` for a bullet. Every paragraph is asked once, in
    /// the order of the document, since each of them counts.
    fn label(&self, node: Element<'a>, place: Option<Place<'a>>) -> Option<Cow<'static, str>> {
        let label = match place {
            Some(place) => self.lists.label(place),
            None if tag(node) == "h" => {
                let level = attr(node, "outline-level").and_then(|n| n.parse::<usize>().ok());
                let listed = attr(node, "style-name").is_none_or(|n| !self.unlisted.contains(n));
                listed
                    .then(|| self.lists.heading(node, level.unwrap_or(1).max(1) - 1))
                    .flatten()
            }
            None => None,
        };
        // Some writers put the number itself into the paragraph.
        label.filter(|_| !node.children().any(|n| tag(n) == "number"))
    }

    /// The paragraphs of a cell or a text box. Tables, notes and comments go to `aside`.
    pub fn lines(
        &self,
        node: Element<'a>,
        lines: &mut Vec<String>,
        aside: &mut Vec<Element<'a>>,
        depth: usize,
        links: bool,
    ) -> Result<()> {
        self.placed_lines(node, None, lines, aside, depth, links)
    }

    /// The lines of a table in a cell if it is a small list, and the pictures and notes in it.
    fn list(
        &self,
        table: Element<'a>,
        limits: Limits,
        depth: usize,
    ) -> Result<Option<(String, Vec<Element<'a>>)>> {
        let is_table = |node: &Element| tag(*node) == "table";
        // With more tables inside it is none, and those would be read again for each table around them.
        if !is_table(&table)
            || table.descendants().skip(1).any(|node| is_table(&node))
            || self.hides("table", table)
        {
            return Ok(None);
        }
        let counted = (self.concealed.get(), self.unseen.get());
        let layout = Layout::new(self, table, limits, depth)?;
        let list = layout.list(self, table);
        if list.is_none() {
            // It is read again, as a table.
            self.concealed.set(counted.0);
            self.unseen.set(counted.1);
        }
        let aside = layout.aside.into_iter().map(|(.., node)| node);
        Ok(list.map(|list| (list, aside.collect())))
    }

    fn placed_lines(
        &self,
        node: Element<'a>,
        place: Option<Place<'a>>,
        lines: &mut Vec<String>,
        aside: &mut Vec<Element<'a>>,
        depth: usize,
        links: bool,
    ) -> Result<()> {
        nested(depth)?;
        match tag(node) {
            "p" | "h" => {
                let mut inside = Vec::new();
                let line = self.paragraph(node, &mut inside, depth + 1, links)?;
                let label = (!line.hidden).then(|| self.label(node, place)).flatten();
                lines.push(match label {
                    // A number can be all that a cell shows.
                    Some(label) if line.text.trim().is_empty() => match &*label {
                        "-" => String::new(),
                        _ => label.into_owned(),
                    },
                    Some(label) => format!("{label} {}", line.text),
                    None => line.text,
                });
                for node in inside {
                    self.placed_lines(node, None, lines, aside, depth + 1, links)?;
                }
            }
            "list" | "list-item" | "list-header" if !self.gone(node) => {
                let place = match tag(node) {
                    "list" => Some(self.lists.enter(node, place)),
                    _ => place,
                };
                for (child, place) in lists::within(node, place) {
                    self.placed_lines(child, place, lines, aside, depth + 1, links)?;
                }
            }
            "table" | "note" | "annotation" => aside.push(node),
            _ if self.gone(node) => (),
            "image" if self.pictures || self.metafiles => aside.push(node),
            "title" | "desc" => {
                if let Some(text) = description(node) {
                    lines.push(text.to_owned());
                }
            }
            _ => {
                for child in node.children().filter(|n| n.is_element()) {
                    self.placed_lines(child, None, lines, aside, depth + 1, links)?;
                }
            }
        }
        Ok(())
    }
}

/// Whether the shared styles have a say in what shows. They can be large, and most of them do not.
fn can_hide(styles: &str) -> bool {
    const KEY: &str = "display=";
    // The place that was reached, and the tag there with its name.
    let (mut reached, mut tag, mut name) = (0, 0, None);
    memchr::memmem::find_iter(styles.as_bytes(), KEY).any(|at| {
        if let Some(start) = styles[reached..at].rfind('<') {
            (tag, name) = (reached + start + 1, None);
        }
        reached = at;
        let given = styles[at + KEY.len()..].trim_start_matches(['"', '\'']);
        let sets: &[&str] = if given.starts_with("none") {
            &["text-properties", "layer"]
        } else if given.starts_with("false") {
            &["table-properties"]
        } else {
            return false;
        };
        let read = || {
            let name = styles[tag..at].split([' ', '\t', '\r', '\n']).next();
            name.and_then(|name| name.rsplit(':').next())
        };
        sets.contains(name.get_or_insert_with(|| read().unwrap_or_default()))
    })
}

/// Whether `styles.xml` defines any non-empty header or footer element
/// (excluding `<style:header-style>` / `<style:footer-style>` layout properties
/// and empty self-closing `<style:header/>` tags).
fn has_margins(styles: &str) -> bool {
    let styles = styles.as_bytes();
    ["header", "footer"].iter().any(|kind| {
        memchr::memmem::find_iter(styles, kind).any(|at| {
            let rest = &styles[at + kind.len()..];
            let ends: [&[u8]; 3] = [b">", b"-left>", b"-first>"];
            ends.iter().any(|end| rest.starts_with(end))
        })
    })
}

/// Master pages actually used by an OpenDocument text document (ODF 1.3 §16.9),
/// in first-seen order, including pages reached through `style:next-style-name`.
fn active_master_pages<'a>(
    content: Element<'a>,
    body: Element<'a>,
    shared: Element<'a>,
) -> Vec<Element<'a>> {
    let mut masters: Vec<(&'a str, Element<'a>)> = Vec::new();
    let mut by_name: HashMap<&'a str, Element<'a>> = HashMap::new();
    for group in shared.children().filter(|n| tag(*n) == "master-styles") {
        for master in group.children().filter(|n| tag(*n) == "master-page") {
            if let Some(name) = attr(master, "name") {
                masters.push((name, master));
                by_name.entry(name).or_insert(master);
            }
        }
    }
    if masters.is_empty() {
        return Vec::new();
    }
    let mut style_master: HashMap<&'a str, &'a str> = HashMap::new();
    let mut style_parent: HashMap<&'a str, &'a str> = HashMap::new();
    for (root, group) in [
        (shared, "styles"),
        (content, "styles"),
        (content, "automatic-styles"),
    ] {
        for set in root.children().filter(|n| tag(*n) == group) {
            for style in set.children().filter(|n| tag(*n) == "style") {
                let Some(name) = attr(style, "name") else {
                    continue;
                };
                if let Some(mp) = attr(style, "master-page-name").filter(|v| !v.is_empty()) {
                    style_master.insert(name, mp);
                }
                if let Some(parent) = attr(style, "parent-style-name").filter(|v| !v.is_empty()) {
                    style_parent.insert(name, parent);
                }
            }
        }
    }
    let resolve_master = |start: &'a str| -> Option<&'a str> {
        let mut cur = Some(start);
        for _ in 0..32 {
            let name = cur?;
            if let Some(&mp) = style_master.get(name) {
                return Some(mp);
            }
            cur = style_parent.get(name).copied();
        }
        None
    };

    let mut referenced: Vec<&'a str> = Vec::new();
    let mut first_seen = false;
    let mut first_has_master = false;
    for node in body.descendants() {
        if !matches!(tag(node), "p" | "h" | "table") {
            continue;
        }
        let mp = attr(node, "style-name").and_then(resolve_master);
        if !first_seen {
            first_seen = true;
            first_has_master = mp.is_some();
        }
        if let Some(name) = mp
            && !referenced.contains(&name)
        {
            referenced.push(name);
        }
    }

    let mut seeds: Vec<&'a str> = Vec::new();
    if !first_has_master || referenced.is_empty() {
        let default = if by_name.contains_key("Standard") {
            "Standard"
        } else {
            masters[0].0
        };
        seeds.push(default);
    }
    for name in referenced {
        if !seeds.contains(&name) {
            seeds.push(name);
        }
    }

    let mut active = Vec::new();
    let mut visited = HashSet::new();
    for seed in seeds {
        let mut cur = Some(seed);
        for _ in 0..32 {
            let Some(name) = cur else {
                break;
            };
            if !visited.insert(name) {
                break;
            }
            let Some(&master) = by_name.get(name) else {
                break;
            };
            active.push(master);
            cur = attr(master, "next-style-name").filter(|v| !v.is_empty());
        }
    }
    active
}

/// Whether a part of a slide is its header, its foot, its date or its number.
fn is_foot(node: Element<'_>) -> bool {
    tag(node) == "frame"
        && matches!(
            attr(node, "class"),
            Some("header" | "footer" | "date-time" | "page-number")
        )
}

/// The edge of a slide at which the lines of a class stand.
fn edge(class: &str) -> &'static str {
    if class == "header" {
        "header"
    } else {
        "footer"
    }
}

/// Whether a header/footer paragraph only displays a page number or page count.
fn is_page_number_line(node: Element<'_>) -> bool {
    const AROUND: &str = "page pages p pg of seite s side sida strana str página pág pagina pag стр страница 第 页 頁 sur de von z из di af av van";
    let mut has_field = false;
    let mut outside = String::new();
    let mut stack: Vec<(Element<'_>, bool)> = vec![(node, false)];
    while let Some((cur, inside_field)) = stack.pop() {
        if cur.is_text() {
            if !inside_field && let Some(text) = cur.text() {
                outside.push_str(text);
                outside.push(' ');
            }
            continue;
        }
        if !cur.is_element() {
            continue;
        }
        let name = tag(cur);
        if matches!(name, "note" | "annotation" | "frame" | "table") {
            return false;
        }
        let is_field = inside_field || matches!(name, "page-number" | "page-count");
        if matches!(name, "page-number" | "page-count") {
            has_field = true;
        }
        for child in cur.children().rev() {
            stack.push((child, is_field));
        }
    }
    if !has_field {
        return false;
    }
    outside
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !w.chars().all(|c| c.is_ascii_digit()))
        .all(|w| {
            let lower = w.to_lowercase();
            AROUND.split(' ').any(|a| a == lower)
        })
}

/// Normalized visible text signature of an ODT header or footer part, for deduplication.
fn margin_signature<'a>(part: Element<'a>, styles: &Styles<'a>) -> String {
    let mut words = String::new();
    let mut stack: Vec<Element<'a>> = part.children().rev().filter(|n| n.is_element()).collect();
    while let Some(node) = stack.pop() {
        if styles.gone(node) {
            continue;
        }
        match tag(node) {
            "p" | "h" => {
                if styles.hides("paragraph", node) || is_page_number_line(node) {
                    continue;
                }
                let mut aside = Vec::new();
                let before_c = styles.concealed.get();
                let before_u = styles.unseen.get();
                if let Ok(line) = styles.paragraph(node, &mut aside, 0, false)
                    && !line.text.trim().is_empty()
                {
                    words.push_str(line.text.trim());
                    words.push(' ');
                }
                styles.concealed.set(before_c);
                styles.unseen.set(before_u);
                for extra in aside.into_iter().rev() {
                    stack.push(extra);
                }
            }
            "table" if styles.hides("table", node) => continue,
            "table-row" if matches!(attr(node, "visibility"), Some(v) if v != "visible") => {
                continue;
            }
            "image" => {
                if let Some(href) = attr(node, "href") {
                    words.push_str("img:");
                    words.push_str(href);
                    words.push(' ');
                }
            }
            "notes" | "note-citation" | "tracked-changes" | "object" => continue,
            _ => {
                stack.extend(node.children().rev().filter(|n| n.is_element()));
            }
        }
    }
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Reads the body of any OpenDocument file. `common` is its part with the shared styles.
/// Parse a Flat OpenDocument XML document (`.fodt`, `.fods`, `.fodp`), where
/// styles, master pages, and body live in a single XML tree.
pub(crate) fn parse_flat(out: &mut Builder, format: Format, xml: &str) -> Result<()> {
    let original = out.doc.metadata.format;
    out.doc.metadata.format = format;
    let empty = HashMap::new();
    let result = parse(out, None, xml, xml, &empty, false);
    out.doc.metadata.format = original;
    result
}

pub(super) fn parse(
    out: &mut Builder,
    pictures: Option<Pictures<'_, '_, '_>>,
    content: &str,
    common: &str,
    formulas: &HashMap<String, String>,
    markers: bool,
) -> Result<()> {
    let format = out.doc.metadata.format;
    // Of the body nothing is left to read beyond the bounds. The common styles are left out.
    let tree = crate::tree::parse(content)?;
    let same = std::ptr::eq(content.as_ptr(), common.as_ptr()) && content.len() == common.len();
    let want_metafiles = matches!(format, Format::Odt | Format::Odp)
        && pictures.as_ref().is_some_and(|p| !p.session.ocr());
    let given = common;
    let outline = || match format {
        Format::Odt => lists::outline(content, given),
        _ => None,
    };
    // The questions that go through the text of the styles come last.
    let needed = format == Format::Odp
        || want_metafiles
        || format == Format::Odt && has_margins(common)
        || format == Format::Odt
            && (common.contains("font-weight") || common.contains("font-style"))
        || can_hide(common)
        || common.contains("image-opacity")
        || outline().is_some() && lists::unlisted(common)
        || format == Format::Ods && common.contains("hidden-and-protected")
        || raises(common, content)
        || format != Format::Ods && has_signs(content);
    let mut common = common;
    let mut shared = None;
    let mut styles_broken = false;
    if needed && !same && !common.is_empty() {
        match crate::tree::parse(common) {
            Ok(tree) => shared = Some(tree),
            Err(error) if crate::tree::exceeded(&error) => {
                out.warn(format!("styles.xml skipped: {error}"));
                common = "";
                styles_broken = true;
            }
            Err(_) => {
                styles_broken = true;
            }
        }
    }
    let shared_tree = if same { Some(&tree) } else { shared.as_ref() };
    let body = tree
        .descendants()
        .find(|n| tag(*n) == "body")
        .ok_or_else(|| invalid("missing ODF body"))?;
    let mut styles = Styles::new(
        tree.root_element(),
        shared_tree.map(|tree| tree.root_element()),
    );
    if matches!(format, Format::Odp | Format::Odt)
        && (content.contains("image-opacity")
            || common.contains("image-opacity")
            || format == Format::Odp && content.contains(":rect"))
    {
        styles.covered = slides::covered(body, &styles, format == Format::Odp);
    }
    styles.pictures = pictures.as_ref().is_some_and(|p| p.session.ocr());
    styles.hands = !styles.pictures && pictures.as_ref().is_some_and(|p| p.session.hands());
    styles.named =
        styles.hands && (pictures.as_ref()).is_some_and(|p| p.session.options.extract_images);
    styles.metafiles = want_metafiles;
    styles.formulas = (!formulas.is_empty()).then_some(formulas);
    if shared_tree.is_none() {
        styles.lists.unread(common, outline());
    }
    let mut cut_hrefs: HashSet<String> = HashSet::new();
    if want_metafiles {
        let mut cut = |found: Vec<(Element<'_>, &str)>, styles: &Styles<'_>| {
            let cut = found.into_iter().filter(|(n, _)| frame_is_cut(*n, styles));
            cut_hrefs.extend(cut.map(|(_, href)| href.to_owned()));
        };
        cut(metafiles(body), &styles);
        let shared = shared_tree.map(|tree| (tree, metafiles(tree.root_element())));
        if let Some((shared, found)) = shared.filter(|(_, found)| !found.is_empty()) {
            cut(found, &Styles::new(shared.root_element(), None));
        }
    }
    if format == Format::Ods {
        super::ods::parse(out, body, &styles, common, markers, pictures)?;
        crate::visibility::left_out(out, "text", styles.concealed.get());
        crate::visibility::left_out(out, "pictures", styles.unseen.get());
        return Ok(());
    }
    let mut reader = Reader {
        pictures,
        styles,
        master_styles: None,
        markers: markers && format == Format::Odp,
        comments: format == Format::Odt,
        masters: HashMap::new(),
        pages: HashMap::new(),
        decls: HashMap::new(),
        layouts: HashMap::new(),
        feet: Feet::default(),
        slide: 0,
        first: 1,
        scenes: HashMap::new(),
        read: Default::default(),
        signs: Default::default(),
        bare: 0,
        silent: WithoutText::default(),
        element: 0,
        margin: None,
        cut_hrefs,
        above: None,
        alone: None,
        later: Vec::new(),
        note: None,
        known: Map::default(),
        signed: HashSet::new(),
    };
    if want_metafiles && let Some(pictures) = reader.pictures.as_mut() {
        if styles_broken || pictures.session.cut.as_ref().is_some_and(Option::is_none) {
            pictures.session.cut = Some(None);
        } else {
            pictures.session.cut = Some(Some(Default::default()));
        }
    }
    if format == Format::Odp {
        if let Some(shared) = shared_tree {
            reader.master_styles = Some(Styles::new(shared.root_element(), None));
            for master in shared.descendants().filter(|n| tag(*n) == "master-page") {
                if let Some(name) = attr(master, "name") {
                    reader.masters.insert(name, master);
                }
            }
            for page in shared
                .descendants()
                .filter(|n| tag(*n) == "drawing-page-properties")
            {
                if let Some(name) = page.parent().and_then(|style| attr(style, "name")) {
                    reader.pages.insert(name, page);
                }
            }
            let first = body.descendants().find(|n| tag(*n) == "page");
            let first = first.and_then(|page| attr(page, "master-page-name"));
            let first = first.and_then(|name| reader.masters.get(name));
            let first = first.and_then(|master| attr(*master, "page-layout-name"));
            for layout in shared
                .descendants()
                .filter(|n| tag(*n) == "page-layout-properties")
            {
                let length = |key| attr(layout, key).and_then(points).map(f64::from);
                let name = layout.parent().and_then(|layout| attr(layout, "name"));
                if name.is_some() && name == first {
                    let number = attr(layout, "first-page-number").and_then(|n| n.parse().ok());
                    reader.first = number.unwrap_or(1);
                }
                if let Some(name) = name
                    && let (Some(width), Some(height)) =
                        (length("page-width"), length("page-height"))
                    && width.min(height) > 0.0
                {
                    reader.layouts.insert(name, [width, height]);
                }
            }
        }
        for page in tree
            .descendants()
            .filter(|n| tag(*n) == "drawing-page-properties")
        {
            if let Some(name) = page.parent().and_then(|style| attr(style, "name")) {
                reader.pages.insert(name, page);
            }
        }
        for node in body.descendants().filter(|n| n.is_element()) {
            let kind = match tag(node) {
                "header-decl" => "header",
                "footer-decl" => "footer",
                "date-time-decl" => "date-time",
                _ => continue,
            };
            if let Some(name) = attr(node, "name") {
                let text = node.text().unwrap_or_default().trim();
                if !text.is_empty() {
                    reader.decls.insert((kind, name), text);
                }
            }
        }
        if !reader.styles.pictures {
            // No program writes a page inside another one, and each would be looked through again with
            // all those around it.
            let parts = body.children().flat_map(|part| part.children());
            let pages = parts.filter(|n| tag(*n) == "page");
            let mut scenes = HashMap::new();
            let pictures = pages.map(|page| {
                let scene = (!reader.skips(page)).then(|| reader.scene(page))?;
                Some(scenes.entry(page.id()).or_insert(scene).pictures())
            });
            reader.signs = picture_signs::Signs::new(pictures);
            reader.scenes = scenes;
        }
    }
    let (odt_masters, mut margin_styles) =
        if let Some(shared) = shared_tree.filter(|_| format == Format::Odt) {
            let masters = active_master_pages(tree.root_element(), body, shared.root_element());
            let ms = (!masters.is_empty()).then(|| {
                let mut s = Styles::new(shared.root_element(), None);
                s.pictures = reader.styles.pictures;
                s.hands = reader.styles.hands;
                s.named = reader.styles.named;
                s.metafiles = reader.styles.metafiles;
                s.formulas = reader.styles.formulas;
                s
            });
            (masters, ms)
        } else {
            (Vec::new(), None)
        };
    let mut seen_margins: HashSet<String> = HashSet::new();
    if let Some(ms) = margin_styles.as_mut() {
        reader.emit_odt_margins(out, ms, &odt_masters, true, &mut seen_margins)?;
    }
    if format == Format::Odt {
        let shared = match shared_tree {
            Some(tree) => Shared::Read(tree.root_element()),
            None => Shared::Written(common),
        };
        reader.known = unstyled::find(body, &reader.styles, shared);
    }
    for node in body.children() {
        reader.block(out, node, 0)?;
    }
    reader.notes(out, 0)?;
    std::mem::take(&mut reader.feet).report(out);
    if let Some(ms) = margin_styles.as_mut() {
        reader.emit_odt_margins(out, ms, &odt_masters, false, &mut seen_margins)?;
        reader.styles.concealed.set(
            reader
                .styles
                .concealed
                .get()
                .saturating_add(ms.concealed.get()),
        );
        reader
            .styles
            .unseen
            .set(reader.styles.unseen.get().saturating_add(ms.unseen.get()));
    }
    if reader.slide > 0 {
        out.unsign();
        out.field("slide_count", reader.slide);
        (reader.silent).report(out, "in", "slide", !reader.styles.pictures);
    }
    if want_metafiles && let Some(pictures) = reader.pictures.as_mut() {
        crate::media::drawn_report(out, pictures.session);
    }
    // With OCR the pictures were read, and their readings say what they gave.
    if format == Format::Odt && !reader.styles.pictures {
        let doc = &out.doc;
        let says = |b: &&doctwill_core::Block| {
            b.kind != Kind::Image && !silent(doc.block_text(b).unwrap_or_default())
        };
        let (mut margins, mut body_says) = (false, false);
        for block in doc.blocks.iter().filter(says) {
            match block.source {
                Source::Header { .. } | Source::Footer { .. } => margins = true,
                _ => {
                    body_says = true;
                    break;
                }
            }
        }
        if !body_says && reader.styles.shows_picture(body) {
            only_pictures(out, margins, true);
        }
    }
    crate::visibility::left_out(out, "text", reader.styles.concealed.get());
    crate::visibility::left_out(out, "pictures", reader.styles.unseen.get());
    Ok(())
}

/// ODF 1.3 presentation:notes also holds thumbnails and page fields.
/// Count only text in the notes body, once for the owning page.
fn has_notes(page: Element<'_>) -> bool {
    let mut nodes: Vec<_> = page
        .children()
        .filter(|n| tag(*n) == "notes")
        .map(|n| (n, false))
        .collect();
    while let Some((node, paragraph)) = nodes.pop() {
        if node.is_text() {
            if paragraph && node.text().is_some_and(|text| !text.trim().is_empty()) {
                return true;
            }
            continue;
        }
        if matches!(
            tag(node),
            "annotation"
                | "page-thumbnail"
                | "page-number"
                | "date-time"
                | "header"
                | "footer"
                | "tracked-changes"
                | "object"
                | "image"
                | "binary-data"
                | "title"
                | "desc"
        ) || matches!(
            attr(node, "class"),
            Some("page-number" | "date-time" | "header" | "footer" | "page")
        ) || attr(node, "placeholder") == Some("true")
        {
            continue;
        }
        let paragraph = paragraph || matches!(tag(node), "p" | "h");
        nodes.extend(node.children().map(|n| (n, paragraph)));
    }
    false
}

/// The comments of a slide outside its notes that have words.
fn comments(page: Element<'_>) -> usize {
    let mut count = 0;
    let mut nodes: Vec<_> = page.children().filter(|n| n.is_element()).collect();
    while let Some(node) = nodes.pop() {
        match tag(node) {
            "notes" => {}
            "annotation" => count += usize::from(worded(node)),
            _ => nodes.extend(node.children().filter(|n| n.is_element())),
        }
    }
    count
}

/// Words in the paragraphs of a comment, a note or a frame. An author, a date or a number alone
/// are none.
fn worded(node: Element<'_>) -> bool {
    let mut nodes = vec![(node, false)];
    while let Some((node, paragraph)) = nodes.pop() {
        if node.is_text() {
            if paragraph && node.text().is_some_and(|text| !text.trim().is_empty()) {
                return true;
            }
            continue;
        }
        let paragraph = paragraph || matches!(tag(node), "p" | "h");
        nodes.extend(node.children().map(|n| (n, paragraph)));
    }
    false
}

/// Walks a text or a presentation in document order.
struct Reader<'a, 's, 'v, 'p> {
    /// With OCR, what reads the pictures at their place.
    pictures: Option<Pictures<'s, 'v, 'p>>,
    /// The frames whose description is in the sign of their picture.
    signed: HashSet<NodeId>,
    styles: Styles<'a>,
    master_styles: Option<Styles<'a>>,
    markers: bool,
    comments: bool,
    masters: HashMap<&'a str, Element<'a>>,
    pages: HashMap<&'a str, Element<'a>>,
    decls: HashMap<(&'static str, &'a str), &'a str>,
    /// The width and the height of the pages of a layout, in points
    layouts: HashMap<&'a str, [f64; 2]>,
    feet: Feet,
    slide: usize,
    /// The number that the first slide shows
    first: usize,
    /// The slides that are still to come, how the one in hand is read, and the pictures of all of them
    scenes: HashMap<NodeId, slides::Scene<'a>>,
    read: slides::Slide<'a>,
    signs: picture_signs::Signs,
    /// How many of these have a sign and no words, and the slides that say nothing
    bare: usize,
    silent: WithoutText,
    element: usize,
    margin: Option<Source>,
    cut_hrefs: HashSet<String>,
    /// The last entry of a list
    above: Option<Above>,
    /// The last list that was asked, and whether its only entry stands alone
    alone: Option<(NodeId, bool)>,
    /// Notes and comments of the entries of a list. They come after it, so that it stays whole.
    later: Vec<Element<'a>>,
    /// The label of a note whose first paragraph comes next
    note: Option<String>,
    /// The paragraphs of the body that are something else than the file says
    known: Map<NodeId, Is<'a>>,
}

/// The labels of notes. The file holds the mark that it shows for each of them.
#[derive(Default)]
struct Notes {
    labels: HashMap<NodeId, String>,
    /// How often each mark was given, and every label given
    given: HashMap<String, usize>,
    taken: HashSet<String>,
}

impl Notes {
    /// As in Word files, a later note with the same mark has it with a count, `1-2`.
    fn label(&mut self, note: Element<'_>) -> String {
        if let Some(label) = self.labels.get(&note.id()) {
            return label.clone();
        }
        let shown = note.children().filter(|n| tag(*n) == "note-citation");
        // The mark is plain text. An element in it could hide what it holds.
        let shown = shown.flat_map(|n| n.children().filter(|n| n.is_text()));
        let mut mark: String = shown.filter_map(|n| n.text()).collect();
        // A label ends at a bracket and holds no space.
        mark.retain(|c| !c.is_whitespace() && !"[]^".contains(c));
        if mark.is_empty() {
            mark = (self.labels.len() + 1).to_string();
        }
        let count = self.given.entry(mark.clone()).or_default();
        let mut label = mark.clone();
        loop {
            *count += 1;
            if *count > 1 {
                label = format!("{mark}-{count}");
            }
            if self.taken.insert(label.clone()) {
                break;
            }
        }
        self.labels.insert(note.id(), label.clone());
        label
    }
}

/// An entry that was written, while nothing else follows it.
#[derive(Clone, Copy)]
struct Above {
    list: usize,
    depth: usize,
    /// How many levels deeper its list has it
    shift: usize,
    /// Whether the entry has a further paragraph
    loose: bool,
    /// How many blocks there were behind it
    blocks: usize,
}

impl<'a> Reader<'a, '_, '_, '_> {
    fn source(&mut self, out: &Builder) -> Source {
        if let Some(margin) = &self.margin {
            return margin.clone();
        }
        self.element += 1;
        match out.doc.metadata.format {
            Format::Odp if self.slide > 0 => Source::Slide { slide: self.slide },
            _ => Source::Element {
                element: self.element,
            },
        }
    }

    fn emit_odt_margins(
        &mut self,
        out: &mut Builder,
        margin_styles: &mut Styles<'a>,
        masters: &[Element<'a>],
        is_header: bool,
        seen: &mut HashSet<String>,
    ) -> Result<()> {
        let tags: &[&str] = if is_header {
            &["header-first", "header", "header-left"]
        } else {
            &["footer-first", "footer", "footer-left"]
        };
        std::mem::swap(&mut self.styles, margin_styles);
        let result = (|| -> Result<()> {
            for (index, &master) in masters.iter().enumerate() {
                let section = index + 1;
                self.margin = Some(if is_header {
                    Source::Header { section }
                } else {
                    Source::Footer { section }
                });
                for &want in tags {
                    for part in master.children().filter(|n| tag(*n) == want) {
                        if attr(part, "display") == Some("false") {
                            continue;
                        }
                        let sig = margin_signature(part, &self.styles);
                        if !sig.is_empty() && !seen.insert(sig) {
                            continue;
                        }
                        for child in part.children().filter(|n| n.is_element()) {
                            self.block(out, child, 0)?;
                        }
                    }
                }
            }
            Ok(())
        })();
        self.margin = None;
        std::mem::swap(&mut self.styles, margin_styles);
        result
    }

    fn block(&mut self, out: &mut Builder, node: Element<'a>, depth: usize) -> Result<()> {
        let silent = |node| {
            matches!(
                tag(node),
                "list" | "soft-page-break" | "change" | "change-start" | "change-end"
            )
        };
        if !self.later.is_empty() && node.is_element() && !silent(node) {
            self.notes(out, depth)?;
        }
        // Sections and lists are transparent block containers. Every
        // child has its own visibility and can be visited iteratively,
        // without resetting the depth of recursive tables or text boxes.
        if matches!(tag(node), "section" | "list" | "list-item" | "list-header") {
            let mut stack = vec![(node, depth, None)];
            while let Some((part, level, place)) = stack.pop() {
                if matches!(tag(part), "p" | "h") {
                    if place.is_none() && !self.later.is_empty() {
                        self.notes(out, depth)?;
                    }
                    self.paragraph(out, part, depth, place)?;
                    continue;
                }
                if !matches!(tag(part), "section" | "list" | "list-item" | "list-header") {
                    self.block(out, part, depth)?;
                    continue;
                }
                if self.styles.gone(part) {
                    self.styles.conceal();
                    continue;
                }
                if level == NESTING {
                    const FLAT: &str =
                        "Deep OpenDocument sections or lists were flattened to keep their text.";
                    if !out.doc.warnings.iter().any(|w| w == FLAT) {
                        out.warn(FLAT.into());
                    }
                }
                let place = match tag(part) {
                    "list" => Some(self.styles.lists.enter(part, place)),
                    _ => place,
                };
                let next = stack.len();
                let parts = lists::within(part, place);
                stack.extend(parts.map(|(part, place)| (part, level + 1, place)));
                stack[next..].reverse();
            }
            return Ok(());
        }
        nested(depth)?;
        match tag(node) {
            "p" | "h" => return self.paragraph(out, node, depth, None),
            "table" => return self.table(out, node, None, depth),
            "annotation" => return self.comment(out, node, depth),
            // The number of a note is in its paragraph, and deleted text is not in the document.
            "notes" | "note-citation" | "tracked-changes" => return Ok(()),
            "note" => {
                self.note = self.styles.notes.borrow().labels.get(&node.id()).cloned();
                for child in node.children().filter(|n| n.is_element()) {
                    self.block(out, child, depth + 1)?;
                }
                self.note = None;
                return Ok(());
            }
            "object" => {
                if let Some(formula) = object_formula(node, self.styles.formulas) {
                    let source = self.source(out);
                    out.prose(&formula, Kind::Text, source, None)?;
                }
                return Ok(());
            }
            "image"
                if !self.styles.gone(node) && (self.styles.pictures || self.styles.metafiles) =>
            {
                return self.picture(out, node);
            }
            "page" => return self.page(out, node, depth),
            "title" | "desc" if !self.styles.gone(node) => {
                let signed = |frame: Element<'_>| self.signed.contains(&frame.id());
                if node.parent_element().is_some_and(signed) {
                    return Ok(());
                }
                if let Some(text) = description(node) {
                    let source = self.source(out);
                    out.prose(&breaks(text), Kind::Image, source, None)?;
                }
                return Ok(());
            }
            _ if self.styles.gone(node) => {
                // A picture, a shape, or a section of text, which stands for what it holds.
                match (is_drawing(node), holds_picture(node)) {
                    (true, true) => self.styles.unseen(node),
                    (true, false) => crate::visibility::left_out(out, "shapes", 1),
                    (false, _) => self.styles.conceal(),
                }
                return Ok(());
            }
            "frame" if self.slide > 0 && !self.styles.pictures && slides::pictured(node) => {
                return self.photo(out, node, depth);
            }
            _ => (),
        }
        for child in self.read.parts(node) {
            self.block(out, child, depth + 1)?;
        }
        Ok(())
    }

    /// A picture of a slide: its sign, and the words of a drawing that says them itself.
    fn photo(&mut self, out: &mut Builder, frame: Element<'a>, depth: usize) -> Result<()> {
        let mut words: Vec<&str> = frame.children().filter_map(description).collect();
        words.dedup();
        let words = (!words.is_empty()).then(|| words.join(". "));
        let id = Some(frame.id().get());
        let sign = (self.signs).of(self.slide - 1, id, words.as_deref());
        let source = self.source(out);
        let start = out.doc.blocks.len();
        if self.styles.hands {
            for child in frame.children().filter(|n| n.is_element()) {
                if description(child).is_none() {
                    self.block(out, child, depth + 1)?;
                }
            }
            let told = out.doc.blocks.len() > start && words.is_none();
            if told || self.signed.contains(&frame.id()) {
                return Ok(());
            }
        }
        if let Some(words) = &words {
            out.picture(words, &breaks(words), source.clone())?;
            // What somebody wrote about a picture shows on no slide.
            self.bare += out.doc.blocks.len() - start;
        }
        let own = out.doc.blocks.len();
        let rest = frame.children().filter(|n| n.is_element());
        for child in rest.filter(|_| !self.styles.hands).collect::<Vec<_>>() {
            if description(child).is_none() {
                self.block(out, child, depth + 1)?;
            }
        }
        if sign == Sign::Place && words.is_none() && out.doc.blocks.len() == own {
            out.picture("", "", source)?;
            self.bare += 1;
        }
        if sign == Sign::Said {
            // The words of a logo say nothing about a second slide.
            let words = words.unwrap_or_default();
            self.feet.again(self.slide, "picture", &words, start..own);
        }
        Ok(())
    }

    /// What stands where on a slide. Its size stands in the layout of its master.
    fn scene(&self, page: Element<'a>) -> slides::Scene<'a> {
        let master = attr(page, "master-page-name").and_then(|name| self.masters.get(name));
        let layout = master.and_then(|master| attr(*master, "page-layout-name"));
        let size = layout.and_then(|name| self.layouts.get(name)).copied();
        slides::Scene::new(page, &self.styles, size)
    }

    /// Whether a slide does not show.
    fn skips(&self, page: Element<'a>) -> bool {
        attr(page, "visibility") == Some("hidden") || self.styles.hides("drawing-page", page)
    }

    /// One slide: its title, the rest of its frames, and what stands at its edge.
    fn page(&mut self, out: &mut Builder, node: Element<'a>, depth: usize) -> Result<()> {
        self.slide += 1;
        let number = Some(self.first.saturating_add(self.slide - 1));
        for styles in std::iter::once(&self.styles).chain(&self.master_styles) {
            styles.number.set(number);
        }
        if out.doc.metadata.format == Format::Odp && has_notes(node) {
            crate::visibility::left_out(out, "notes", 1);
        }
        // Slides leave comments out, like their notes, and count them.
        if !self.comments {
            crate::visibility::left_out(out, "comments", comments(node));
        }
        if self.skips(node) {
            crate::visibility::left_out(out, "slides", 1);
            return Ok(());
        }
        if self.markers {
            out.mark("slide", self.slide);
        }
        let told = |own: &Self, out: &Builder| out.doc.blocks.len() - own.bare - own.feet.blocks;
        let before = told(self, out);
        let scene = self.scenes.remove(&node.id());
        let scene = scene.unwrap_or_else(|| self.scene(node));
        self.read = slides::Slide::new(node, &scene, &self.styles);
        for child in self.read.parts(node) {
            if !is_foot(child) {
                self.block(out, child, depth + 1)?;
            }
        }
        self.entitle(out, depth)?;
        // The feet can come from the master, whose elements have numbers of their own.
        let pictures = std::mem::take(&mut self.read).pictures;
        self.feet(out, node, depth + 1)?;
        if let Some(pictures) = &mut self.pictures {
            pictures.session.read_media(out, self.slide)?;
        }
        // A slide that says only what the feet of others say has no text of its own.
        if told(self, out) == before {
            let ground = self.styles.says("drawing-page", node, "fill");
            let shows = match pictures || ground == Some("bitmap") {
                true => Shows::Pictures,
                false => Shows::NoPicture,
            };
            self.silent.add(self.slide, shows);
        }
        Ok(())
    }

    /// A paragraph of the title, which takes so many of its lines. The rest is text.
    fn headline(
        &mut self,
        out: &mut Builder,
        text: &str,
        many: usize,
        label: Option<&str>,
        aside: Vec<Element<'a>>,
        depth: usize,
    ) -> Result<()> {
        let end = text.match_indices('\n').nth(many - 1);
        let (own, below) = text.split_at(end.map_or(text.len(), |end| end.0));
        let label = label.filter(|label| *label != "-");
        self.read.say(label.unwrap_or_default(), own, aside);
        if self.read.headed() {
            self.entitle(out, depth)?;
        }
        let below = below.trim();
        if !below.is_empty() {
            let source = self.source(out);
            out.prose(&breaks(below), Kind::Text, source, None)?;
        }
        Ok(())
    }

    /// Write the title of the slide, all lines of which have come, and then what stands apart from them.
    fn entitle(&mut self, out: &mut Builder, depth: usize) -> Result<()> {
        let (words, aside) = self.read.title();
        if !words.is_empty() {
            let source = self.source(out);
            let text = marks::own("## ") + &words;
            out.prose(&text, Kind::Heading, source, Some(2))?;
        }
        for node in aside {
            self.block(out, node, depth + 1)?;
        }
        Ok(())
    }

    /// A picture, by the part of the package that holds it or written in.
    fn picture(&mut self, out: &mut Builder, node: Element<'a>) -> Result<()> {
        if self.styles.hands {
            return self.hand(out, node);
        }
        if !self.styles.pictures {
            if !self.styles.metafiles {
                return Ok(());
            }
            let Some(raw) = attr(node, "href").filter(|h| !h.is_empty()) else {
                return Ok(());
            };
            if raw.contains(':') || raw.starts_with('/') || raw.contains("..") {
                return Ok(());
            }
            let name = raw.trim_start_matches("./");
            if !is_metafile_href(name) {
                return Ok(());
            }
            let is_cut = self.cut_hrefs.contains(name) || frame_is_cut(node, &self.styles);
            let source = self.source(out);
            let Some(pictures) = self.pictures.as_mut() else {
                return Ok(());
            };
            let Ok(bytes) = (pictures.parts)(name) else {
                return Ok(());
            };
            if !crate::pictures::is_metafile(&bytes) {
                return Ok(());
            }
            if is_cut && let Some(Some(cut)) = pictures.session.cut.as_mut() {
                cut.add(doctwill_core::sha256(&bytes), None);
            }
            return crate::media::drawn(out, pictures.session, source, &bytes);
        }
        // Beside a table in the same frame it is a copy for programs that cannot show the table.
        if node.parent().is_some_and(|frame| {
            tag(frame) == "frame" && frame.children().any(|n| tag(n) == "table")
        }) {
            return Ok(());
        }
        let source = self.source(out);
        let Some(pictures) = self.pictures.as_mut() else {
            return Ok(());
        };
        if let Some(name) = attr(node, "href").filter(|h| !h.is_empty()) {
            // A link to a file outside of the package is never followed.
            if name.contains(':') || name.starts_with('/') || name.contains("..") {
                let reason = format!("it is the separate file {name}, which is not opened");
                pictures.session.not_read(out, &source, reason);
                return Ok(());
            }
            return pictures.part(out, name.trim_start_matches("./"), source);
        }
        if let Some(data) = node.children().find(|n| tag(*n) == "binary-data") {
            return pictures.inline(out, data.text().unwrap_or_default(), source);
        }
        Ok(())
    }

    /// The same for a caller who gets it: its sign with the words of its frame, and what a drawing says itself.
    fn hand(&mut self, out: &mut Builder, node: Element<'a>) -> Result<()> {
        let source = self.source(out);
        let frame = node.parent_element().map(|frame| frame.id());
        let name = attr(node, "href").filter(|h| !h.is_empty());
        let is_cut =
            name.is_some_and(|name| self.cut_hrefs.contains(name.trim_start_matches("./")));
        let is_cut = is_cut || frame_is_cut(node, &self.styles);
        let Some(pictures) = self.pictures.as_mut() else {
            return Ok(());
        };
        let words = words(node);
        let Some(name) = name else {
            if let Some(data) = node.children().find(|n| tag(*n) == "binary-data") {
                pictures.session.handed.words = words;
                pictures.session.handed.signed = false;
                pictures.inline(out, data.text().unwrap_or_default(), source)?;
                pictures.session.handed.words = None;
                let signed = pictures.session.handed.signed;
                self.signed.extend(frame.filter(|_| signed));
            }
            return Ok(());
        };
        if name.contains(':') || name.starts_with('/') || name.contains("..") {
            let reason = format!("it is the separate file {name}, which is not opened");
            pictures.session.not_read(out, &source, reason);
            return Ok(());
        }
        let bytes = match (pictures.parts)(name.trim_start_matches("./")) {
            Ok(bytes) => bytes,
            Err(reason) => {
                pictures.session.skipped_image(out, &source, reason);
                return Ok(());
            }
        };
        if crate::media::given(out, pictures.session, &source, words.as_deref(), &bytes)? {
            // Its sign has the words of the frame.
            self.signed.extend(frame);
        }
        if !self.styles.metafiles || !crate::pictures::is_metafile(&bytes) {
            return Ok(());
        }
        if is_cut && let Some(Some(cut)) = pictures.session.cut.as_mut() {
            cut.add(doctwill_core::sha256(&bytes), None);
        }
        crate::media::drawn(out, pictures.session, source, &bytes)
    }

    fn paragraph(
        &mut self,
        out: &mut Builder,
        node: Element<'a>,
        depth: usize,
        place: Option<Place<'a>>,
    ) -> Result<()> {
        if self.margin.is_some() && is_page_number_line(node) {
            return Ok(());
        }
        // A head or a foot can stand in another file, with the same numbers for its paragraphs.
        let known = match self.margin {
            None => self.known.remove(&node.id()),
            Some(_) => None,
        };
        if matches!(known, Some(Is::GoesOn)) {
            // It was written with the heading above it. Its list still counts it.
            self.styles.label(node, place);
            return Ok(());
        }
        let mut aside = Vec::new();
        let mut level = match &known {
            Some(Is::Heading(own, _)) => Some(*own),
            None if tag(node) == "h" && self.margin.is_none() => Some(level_of(node)),
            _ => None,
        };
        if self.margin.is_none() && place.is_none() && level.is_none() {
            level = self.read.section(node);
        }
        let title = self.read.heads(node);
        let prose = level.is_none() && title.is_none();
        let mut line = self
            .styles
            .read_line(node, &mut aside, depth, true, prose)?;
        let label = (!line.hidden)
            .then(|| self.styles.label(node, place))
            .flatten();
        if let Some(Is::Heading(_, next)) = known {
            for node in next {
                let next = self.styles.paragraph(node, &mut aside, depth, true)?;
                line.text.push('\n');
                line.text.push_str(&next.text);
            }
        }
        if let Some(many) = title {
            return self.headline(out, &line.text, many, label.as_deref(), aside, depth);
        }
        let marked = line.marked();
        let text = marked.trim();
        match place {
            _ if text.is_empty() => (),
            _ if self.note.is_some() => {
                let mark = self.note.take().unwrap_or_default();
                let label = label.map_or(String::new(), |label| format!("{label} "));
                let text = marks::own(&format!("[^{mark}]: {label}")) + &breaks(text);
                let source = self.source(out);
                out.prose(&text, Kind::Text, source, None)?;
            }
            Some(place) if level.is_none() => {
                self.entry(out, node, place, label.as_deref(), text)?;
            }
            _ => {
                let source = self.source(out);
                let body = self.margin.is_none();
                let shown = label.filter(|label| level.map_or(body, |_| label != "-"));
                let label = shown.map_or(String::new(), |label| marks::own(&format!("{label} ")));
                if let Some(level) = level {
                    let hashes = "#".repeat(level as usize) + " ";
                    let text = marks::own(&hashes) + &label + &text.replace('\n', " ");
                    out.prose(&text, Kind::Heading, source, Some(level))?;
                } else {
                    let kind = if self.margin.is_none() && line.is_caption() {
                        Kind::Caption
                    } else {
                        Kind::Text
                    };
                    out.prose(&(label + &breaks(text)), kind, source, None)?;
                }
            }
        }
        for node in aside {
            if place.is_some() && matches!(tag(node), "note" | "annotation") {
                self.later.push(node);
            } else {
                self.block(out, node, depth + 1)?;
            }
        }
        Ok(())
    }

    /// The notes and comments of lists that have ended.
    fn notes(&mut self, out: &mut Builder, depth: usize) -> Result<()> {
        while !self.later.is_empty() {
            for node in std::mem::take(&mut self.later) {
                self.block(out, node, depth + 1)?;
            }
        }
        Ok(())
    }

    /// A paragraph of a list: an entry with its label, or a further paragraph below one.
    fn entry(
        &mut self,
        out: &mut Builder,
        node: Element<'a>,
        place: Place<'a>,
        label: Option<&str>,
        text: &str,
    ) -> Result<()> {
        let source = self.source(out);
        let above = self.above.filter(|a| a.blocks == out.doc.blocks.len());
        let depth = match (label, above) {
            // An entry deeper than one level below the one above would read as code.
            (Some(_), _) => place.level.min(above.map_or(0, |above| above.depth + 1)),
            // Behind a list in an entry its text goes on at the depth of the entry.
            (None, Some(above)) if above.list == place.list => {
                place.level.saturating_sub(above.shift).min(above.depth)
            }
            // The list shows no labels, or a table or a picture stands above.
            (None, _) => {
                return out.prose(&breaks(text), Kind::Text, source, None);
            }
        };
        if !out.doc.content.is_empty() {
            // Slides write each change of style as a list of its own, so entries stay together.
            let tight = above.is_some_and(|above| !above.loose) && label.is_some();
            out.append(if tight { "\n" } else { "\n\n" })?;
        }
        let start = out.start_block()?;
        const INDENT: &str = "    ";
        let lead = match label {
            // Viewers know no other label than a number, and let such lines run together.
            Some(label)
                if label != "-" && !crate::office::is_marker(label) && !self.is_alone(node) =>
            {
                format!("- {label} ")
            }
            Some(label) => format!("{label} "),
            None => INDENT.to_owned(),
        };
        let mut entry = marks::own(&(INDENT.repeat(depth) + &lead));
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                marks::put(&mut entry, "  \n");
                marks::put(&mut entry, &INDENT.repeat(depth + 1));
            }
            entry.push_str(line);
        }
        out.finish_prose(start, &entry, Kind::Text, source, None)?;
        self.above = Some(Above {
            list: place.list,
            depth,
            shift: place.level.saturating_sub(depth),
            loose: label.is_none(),
            blocks: out.doc.blocks.len(),
        });
        Ok(())
    }

    /// Whether an entry stands alone, like the number of an article, as in Word files.
    fn is_alone(&mut self, node: Element<'a>) -> bool {
        let Some(list) = lists::outermost(node) else {
            return true;
        };
        match self.alone {
            Some((id, alone)) if id == list.id() => alone,
            _ => {
                let alone = lists::is_alone(list);
                self.alone = Some((list.id(), alone));
                alone
            }
        }
    }

    /// A comment reads as it does in other documents. Slides leave comments out, like their notes.
    fn comment(&mut self, out: &mut Builder, node: Element<'a>, depth: usize) -> Result<()> {
        if !self.comments {
            return Ok(());
        }
        let (mut lines, mut aside) = (Vec::new(), Vec::new());
        for child in node.children().filter(|n| n.is_element()) {
            self.styles
                .lines(child, &mut lines, &mut aside, depth + 1, false)?;
        }
        let text = lines.join("\n\n");
        if !text.trim().is_empty() {
            let name = node
                .children()
                .find(|n| tag(*n) == "creator")
                .and_then(|n| n.text())
                .unwrap_or_default();
            let source = self.source(out);
            let text = crate::office::comment_marker(name) + " " + text.trim();
            out.prose(&text, Kind::Text, source, None)?;
        }
        Ok(())
    }

    /// What stands at the edge of a slide, behind its text: its own frames for a header, a foot, a date
    /// or its number, and then what it shows of its master.
    fn feet(&mut self, out: &mut Builder, page: Element<'a>, depth: usize) -> Result<()> {
        for frame in page.children().filter(|n| is_foot(*n)) {
            if self.styles.gone(frame) {
                self.block(out, frame, depth)?;
                continue;
            }
            let place = attr(frame, "class").map_or("footer", edge);
            let mut stack = vec![frame];
            while let Some(node) = stack.pop() {
                if self.styles.gone(node) {
                    continue;
                }
                if matches!(tag(node), "p" | "h") {
                    let text = self.styles.paragraph(node, &mut Vec::new(), 0, true)?.text;
                    let text = text.trim();
                    if !text.is_empty() {
                        self.feet.write(out, self.slide, place, text)?;
                    }
                } else {
                    stack.extend(node.children().rev().filter(|n| n.is_element()));
                }
            }
        }
        self.master(out, page)
    }

    /// Active slide header/footer/date-time declarations and static non-placeholder content of the
    /// slide's active master. The notes master and placeholder templates are not slide evidence.
    fn master(&mut self, out: &mut Builder, page: Element<'a>) -> Result<()> {
        let style = attr(page, "style-name").and_then(|key| self.pages.get(key));
        let disabled = |key| style.and_then(|p| attr(*p, key)) == Some("false");
        if disabled("background-objects-visible") {
            return Ok(());
        }
        let mut seen: HashSet<String> = HashSet::new();
        for (kind, use_attr, switch) in [
            ("header", "use-header-name", "display-header"),
            ("footer", "use-footer-name", "display-footer"),
            ("date-time", "use-date-time-name", "display-date-time"),
        ] {
            if !disabled(switch)
                && let Some(name) = attr(page, use_attr)
                && let Some(&text) = self.decls.get(&(kind, name))
                && seen.insert(text.to_owned())
            {
                self.feet.write(out, self.slide, edge(kind), text)?;
            }
        }
        let Some(master) = attr(page, "master-page-name").and_then(|key| self.masters.get(key))
        else {
            return Ok(());
        };
        let fallback = Styles::default();
        let styles = self.master_styles.as_ref().unwrap_or(&fallback);
        for frame in master.children().filter(|n| tag(*n) == "frame") {
            if styles.gone(frame) || attr(frame, "placeholder") == Some("true") {
                continue;
            }
            let allow = match attr(frame, "class") {
                Some("header") => !disabled("display-header"),
                Some("footer") => !disabled("display-footer"),
                Some("date-time") => !disabled("display-date-time"),
                None => true,
                Some(_) => false,
            };
            if !allow {
                continue;
            }
            let untyped = attr(frame, "class").is_none();
            let place = attr(frame, "class").map_or("footer", edge);
            let mut stack: Vec<Element<'a>> =
                frame.children().rev().filter(|n| n.is_element()).collect();
            while let Some(node) = stack.pop() {
                if styles.gone(node)
                    || matches!(
                        tag(node),
                        "notes" | "note-citation" | "tracked-changes" | "annotation"
                    )
                {
                    continue;
                }
                if matches!(tag(node), "p" | "h") {
                    if untyped && is_page_number_line(node) {
                        continue;
                    }
                    let text = styles.paragraph(node, &mut Vec::new(), 0, true)?.text;
                    let trimmed = text.trim();
                    let is_field_stub = trimmed.starts_with('<')
                        && trimmed.ends_with('>')
                        && !trimmed.contains(char::is_whitespace);
                    if !trimmed.is_empty()
                        && !(untyped && is_field_stub)
                        && seen.insert(trimmed.into())
                    {
                        self.feet.write(out, self.slide, place, trimmed)?;
                    }
                } else {
                    stack.extend(node.children().rev().filter(|n| n.is_element()));
                }
            }
        }
        Ok(())
    }

    fn table(
        &mut self,
        out: &mut Builder,
        node: Element<'a>,
        parent: Option<ParentCell>,
        depth: usize,
    ) -> Result<()> {
        nested(depth)?;
        if self.styles.hides("table", node) {
            crate::visibility::left_out(out, "tables", 1);
            return Ok(());
        }
        let mut layout = Layout::new(&self.styles, node, out.limits, depth)?;
        layout.level(&self.styles, node)?;
        crate::visibility::left_out(out, "rows", layout.concealed.0);
        crate::visibility::left_out(out, "columns", layout.concealed.1);
        let aside = std::mem::take(&mut layout.aside);
        let Layout {
            rows,
            hidden,
            size: (height, width),
            ..
        } = &layout;
        if *height == 0 || *width == 0 {
            return Ok(());
        }
        let source = self.source(out);
        let mut grid = Grid::new(out, source.clone(), *height, *width, layout.merges(), None)?;
        if layout.headers > 0 {
            grid.set_header_rows(layout.headers);
        }
        let mut left = *height;
        for row in rows {
            let mut fields = Vec::new();
            let mut budget = (out.limits.max_output_bytes).saturating_sub(out.doc.content.len());
            for (column, end, text, _) in &row.cells {
                let (start, end) = (hidden.1.index(*column), hidden.1.index(*end));
                if start == end || text.is_empty() {
                    continue;
                }
                budget = budget
                    .checked_sub((end - start).saturating_mul(text.len()))
                    .ok_or(Error::Limit(
                        "max_output_bytes",
                        out.limits.max_output_bytes,
                    ))?;
                fields.resize_with(start, String::new);
                fields.resize(end, text.clone());
            }
            for _ in 0..row.repeat.min(left) {
                grid.row(out, &fields, source.clone())?;
            }
            left -= row.repeat.min(left);
        }
        grid.finish_shown(out, &mut |row| layout.looks(&self.styles, node, row))?;
        let table_index = out.doc.tables.len() - 1;
        if parent.is_some() {
            out.doc.tables[table_index].parent_cell = parent;
        }
        for (row, column, node) in aside {
            if tag(node) == "table" {
                let parent = ParentCell {
                    table_index,
                    row: hidden.0.index(row) + 1,
                    column: hidden.1.index(column) + 1,
                };
                self.table(out, node, Some(parent), depth + 1)?;
            } else {
                self.block(out, node, depth + 1)?;
            }
        }
        Ok(())
    }
}

/// A row element, and the first and last column of each of its cells with their text and their place
/// in the file.
struct Row {
    repeat: usize,
    cells: Vec<(usize, usize, String, NodeId)>,
}

/// The grid of a table, in the rows and columns of the file. `size` counts only those that show.
struct Layout<'a> {
    rows: Vec<Row>,
    spans: Vec<[usize; 4]>,
    aside: Vec<(usize, usize, Element<'a>)>,
    /// Hidden rows and columns
    hidden: (Runs, Runs),
    /// How many hidden rows and how many hidden columns hold a value.
    concealed: (usize, usize),
    size: (usize, usize),
    headers: usize,
    /// Where the columns that show begin and end on the page, if that is known
    edges: Option<Vec<f64>>,
}

impl<'a> Layout<'a> {
    fn new(styles: &Styles<'a>, node: Element<'a>, limits: Limits, depth: usize) -> Result<Self> {
        nested(depth)?;
        let limit = limits.max_cells;
        let mut hidden = (Runs::default(), Runs::default());
        let mut at = 0usize;
        for (column, gone, _) in axis(node, "table-column") {
            let end = at.saturating_add(count(column, "number-columns-repeated")?);
            if gone {
                hidden.1.push(at, end);
            }
            at = end;
        }
        let (mut rows, mut spans, mut aside) = (Vec::new(), Vec::new(), Vec::new());
        let (mut concealed_rows, mut concealed_columns) = (0usize, HashSet::new());
        // For each column, the first row below the cell that reaches into it
        let mut covered: Vec<usize> = Vec::new();
        let (mut at, mut height, mut width, mut headers, mut steps) = (0usize, 0, 0, 0, 0);
        // The split cells, and whether the rows of the table can take theirs
        let (mut parts, mut whole) = (Vec::new(), None);
        for (row, gone, header) in axis(node, "table-row") {
            let repeat = count(row, "number-rows-repeated")?;
            let next = at.saturating_add(repeat);
            if gone {
                hidden.0.push(at, next);
            }
            steps += covered.len();
            if steps > limit {
                return Err(Error::Limit("max_cells", limit));
            }
            let mut cells = Vec::new();
            let (mut column, mut reach) = (0usize, 0);
            let mut filled = repeat == 1;
            let mut valued = false;
            for cell in row.children() {
                let n = match tag(cell) {
                    "table-cell" => count(cell, "number-columns-repeated")?,
                    "covered-table-cell" => {
                        column = column.saturating_add(count(cell, "number-columns-repeated")?);
                        continue;
                    }
                    _ => continue,
                };
                // Some writers leave out the cells that others cover.
                while covered.get(column).is_some_and(|&row| row > at) {
                    column += 1;
                }
                let split = if n > 1 || gone || hidden.1.contains(column) {
                    None
                } else {
                    split::table(styles, cell)
                        .filter(|_| *whole.get_or_insert_with(|| split::single(node)))
                };
                let (mut lines, mut inside) = (Vec::new(), Vec::new());
                let (before, pictures) = (styles.concealed.get(), styles.unseen.get());
                for child in cell
                    .children()
                    .filter(|n| n.is_element() && split.is_none())
                {
                    if let Some((list, aside)) = styles.list(child, limits, depth + 1)? {
                        lines.push(list);
                        inside.extend(aside);
                        continue;
                    }
                    styles.placed_lines(child, None, &mut lines, &mut inside, depth + 1, true)?;
                }
                lines.retain(|line| !line.trim().is_empty());
                let text = lines.join("\n").trim().to_owned();
                if gone || hidden.1.contains(column) {
                    // What a hidden row or column holds counts with it.
                    styles.concealed.set(before);
                    styles.unseen.set(pictures);
                    if !gone && !text.is_empty() {
                        concealed_columns.insert(column);
                    }
                }
                valued |= !text.is_empty();
                let mut wide = count(cell, "number-columns-spanned")?;
                let tall = count(cell, "number-rows-spanned")?;
                let spanned = wide > 1 || tall > 1;
                let blank = text.is_empty() && inside.is_empty() && split.is_none();
                let mut end = column.saturating_add(if spanned { wide } else { n });
                if blank && !spanned && n > 1 {
                    // An empty run at the end only fills the page.
                    column = end;
                    continue;
                }
                if end > MAX_COLUMNS as usize {
                    return Err(Error::Limit("table columns", MAX_COLUMNS as usize));
                }
                if spanned {
                    covered.resize(covered.len().max(end), 0);
                    if let Some(other) = (column + 1..end).find(|&c| covered[c] > at) {
                        (end, wide) = (other, other - column);
                    }
                    // A row that stands for several cannot reach into the next one.
                    let single = repeat == 1;
                    let bottom = if single {
                        at.saturating_add(tall)
                    } else {
                        next
                    };
                    covered[column..end].fill(bottom);
                    if single {
                        height = height.max(bottom);
                        if split.is_none() {
                            spans.push([at, column, tall, wide]);
                        }
                    } else if wide > 1 && !blank {
                        steps = steps.saturating_add(repeat.saturating_mul(wide));
                        if steps > limit {
                            return Err(Error::Limit("max_cells", limit));
                        }
                        spans.extend((at..next).map(|row| [row, column, 1, wide]));
                    }
                }
                filled |= !blank;
                reach = reach.max(end);
                if !gone && !hidden.1.contains(column) {
                    aside.extend(inside.into_iter().map(|node| (at, column, node)));
                }
                // The cells under a merge come next, each with an element of its own.
                let after = if spanned { column + 1 } else { end };
                if let Some(table) = split {
                    let grid = Layout::new(styles, table, limits, depth + 1)?;
                    parts.push(split::Part {
                        table,
                        grid,
                        row: at,
                        column,
                        tall,
                        wide: end - column,
                        counted: [
                            styles.concealed.get() - before,
                            styles.unseen.get() - pictures,
                        ],
                    });
                } else {
                    cells.push((column, after, text, cell.id()));
                }
                column = after;
            }
            if filled {
                height = height.max(next);
                width = width.max(reach);
            }
            if !gone {
                headers += if header { repeat } else { 0 };
                rows.push(Row { repeat, cells });
            } else if valued {
                concealed_rows = concealed_rows.saturating_add(repeat);
            }
            at = next;
        }
        let height = height.min(at);
        spans.retain(|span| !hidden.0.contains(span[0]) && !hidden.1.contains(span[1]));
        let mut layout = Self {
            size: (hidden.0.index(height), hidden.1.index(width)),
            rows,
            spans,
            aside,
            hidden,
            concealed: (concealed_rows, concealed_columns.len()),
            headers,
            edges: None,
        };
        if !parts.is_empty() {
            layout.join(styles, node, parts, limits)?;
        }
        Ok(layout)
    }

    /// How the cells with text in a row that shows look, each with its column, from left to right.
    fn looks(&self, styles: &Styles<'a>, table: Element<'a>, at: usize) -> Vec<(usize, Look)> {
        let rows = self.rows.iter();
        let row = rows
            .flat_map(|row| std::iter::repeat_n(row, row.repeat))
            .nth(at);
        let mut looks = Vec::new();
        for &(start, end, ref text, cell) in row.into_iter().flat_map(|row| &row.cells) {
            let columns = self.hidden.1.index(start)..self.hidden.1.index(end);
            if !text.is_empty()
                && !columns.is_empty()
                && let Some(cell) = table.document().get_node(cell)
                && let Some(look) = styles.look(cell)
            {
                looks.extend(columns.map(|column| (column, look)));
            }
        }
        looks.sort_by_key(|look| look.0);
        looks
    }

    /// The lines of the table if it is a small list, which hides nothing and has few cells.
    fn list(&self, styles: &Styles<'a>, table: Element<'a>) -> Option<String> {
        let (height, width) = self.size;
        if height > LONG || self.concealed != (0, 0) {
            return None;
        }
        let (mut rows, mut size) = (Vec::with_capacity(height), 0usize);
        for row in &self.rows {
            let repeat = row.repeat.min(height - rows.len());
            let mut line = Vec::new();
            for (start, end, text, _) in row.cells.iter().filter(|cell| !cell.2.is_empty()) {
                let columns = self.hidden.1.index(*start)..self.hidden.1.index(*end);
                let words = marks::words(text).len();
                size = size.saturating_add((words + 1) * columns.len() * repeat);
                if size > LONG {
                    return None;
                }
                line.extend(columns.map(|column| (column, text.clone())));
            }
            rows.extend(std::iter::repeat_n(line, repeat));
        }
        let inner = Inner {
            rows: &rows,
            columns: width,
            spans: &self.merges(),
            headers: self.headers,
        };
        inner.lines(&mut |row| self.looks(styles, table, row))
    }

    /// The merges as a reader sees them, without hidden rows and columns.
    fn merges(&self) -> Vec<Merge> {
        let (rows, columns) = &self.hidden;
        let (height, width) = self.size;
        let mut merges = Vec::with_capacity(self.spans.len());
        for &[row, column, tall, wide] in &self.spans {
            let (top, left) = (rows.index(row), columns.index(column));
            let merge = Merge {
                row: top + 1,
                column: left + 1,
                rowspan: rows.index(row.saturating_add(tall)).min(height) - top,
                colspan: columns.index(column + wide).min(width) - left,
            };
            if merge.rowspan > 1 || merge.colspan > 1 {
                merges.push(merge);
            }
        }
        merges
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Services;
    use std::{
        io::{Cursor, Write},
        path::Path,
        thread,
    };
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn load(name: &str, body: &str) -> Result<usize> {
        let mut package = ZipWriter::new(Cursor::new(Vec::new()));
        package
            .start_file("content.xml", SimpleFileOptions::default())
            .and_then(|()| Ok(write!(package, "<doc><body>{body}</body></doc>")?))
            .map_err(invalid)?;
        let bytes = package.finish().map_err(invalid)?.into_inner();
        let doc = Services::default().load(Path::new(name), bytes, Default::default())?;
        Ok(doc.tables.len())
    }

    #[test]
    fn styles_say_whether_they_can_hide_something() {
        for text in [
            "<s:text-properties t:display=\"none\"/>",
            "<s:text-properties\nfo:color='#000000' t:display='none'/>",
            "<s:text-properties t:display=\"true\" t:display=\"none\"/>",
            "<s:table-properties t:display=\"false\"/>",
            "<d:layer d:name=\"a\" d:display=\"none\">",
            "<a display=\"none\"/><s:layer/><text-properties display=\"none\"/>",
        ] {
            assert!(can_hide(text), "{text}");
        }
        for text in [
            "",
            "display=\"none\"",
            "<s:text-properties t:display=\"true\"/>",
            "<s:text-properties t:display=\"false\"/>",
            "<s:table-properties t:display=\"none\"/>",
            "<s:text-properties/><s:style s:display=\"none\"/>",
            "<s:text-properties/> t:layer display=\"none\"",
        ] {
            assert!(!can_hide(text), "{text}");
        }
        for text in [
            "display=",
            "display=\"none\" ",
            "<a display=\"none\"",
            "<a ",
        ] {
            let growth = crate::effort::growth(20_000, |times| {
                assert!(!can_hide(&format!("<a {}", text.repeat(times))));
            });
            assert!(growth < 10.0, "{text}: {growth}");
        }
    }

    #[test]
    fn a_format_tells_a_value_or_words_in_its_place() {
        let map = |condition: &str, name: &str| {
            format!("<map condition=\"{condition}\" apply-style-name=\"{name}\"/>")
        };
        let xml = [
            "<doc><automatic-styles><number-style name=\"words\"><text>***</text></number-style>"
                .into(),
            "<number-style name=\"digits\"><text>about </text><number/></number-style>".into(),
            "<currency-style name=\"sign\"><currency-symbol>€</currency-symbol></currency-style>"
                .into(),
            "<date-style name=\"month\"><month/></date-style>".into(),
            format!(
                "<text-style name=\"three\"><text-content/>{}{}</text-style>",
                map("value()&gt;0", "digits"),
                map("value() &lt;= -5", "words")
            ),
            format!(
                "<text-style name=\"closed\"><text>x</text>{}</text-style>",
                map("value()=1", "digits")
            ),
            format!(
                "<number-style name=\"odd\"><number/>{}</number-style>",
                map("is-true-formula()", "digits")
            ),
            format!(
                "<number-style name=\"torn\"><number/>{}</number-style>",
                map("value()!=0", "none")
            ),
        ]
        .into_iter()
        .chain(
            [
                "words", "digits", "sign", "month", "three", "closed", "odd", "torn", "none",
            ]
            .map(|name| {
                format!("<style family=\"table-cell\" name=\"{name}\" data-style-name=\"{name}\"/>")
            }),
        )
        .chain(["<style family=\"table-cell\" name=\"plain\"/>".into()])
        .chain(["<style family=\"table-cell\" name=\"heir\" parent-style-name=\"words\"/>".into()])
        .chain(["</automatic-styles></doc>".into()])
        .collect::<String>();
        let tree = crate::tree::Document::parse(&xml).unwrap();
        let styles = Styles::new(tree.root_element(), None);
        for (style, number, tells) in [
            ("plain", Some(5.0), Some(true)),
            ("words", Some(5.0), Some(false)),
            ("heir", Some(5.0), Some(false)),
            // A format for numbers leaves a text as it is.
            ("words", None, Some(true)),
            ("digits", Some(5.0), Some(true)),
            ("sign", Some(5.0), Some(false)),
            ("month", Some(45_000.0), Some(true)),
            ("three", Some(5.0), Some(true)),
            ("three", Some(-5.0), Some(false)),
            ("three", Some(-4.9), Some(true)),
            ("three", None, Some(true)),
            ("closed", Some(1.0), Some(true)),
            ("closed", Some(2.0), Some(false)),
            ("closed", None, Some(false)),
            // Nothing is known of another kind of condition, or of a style that is not there.
            ("odd", Some(5.0), None),
            ("torn", Some(5.0), None),
            ("torn", Some(0.0), Some(true)),
            ("none", Some(5.0), None),
        ] {
            assert_eq!(styles.tells(style, number), tells, "{style} {number:?}");
        }
    }

    /// The threads that read a batch have 2 MiB.
    #[test]
    fn nesting_fits_a_small_stack() {
        let forms = [
            "table><table-row><table-cell",
            "section",
            "list><list-item",
            "p><span><frame><text-box",
            "p><span",
        ];
        let read = move || {
            for form in forms {
                let open = format!("<{form}>");
                let close: String = (form.split("><").collect::<Vec<_>>().iter().rev())
                    .map(|name| format!("</{name}>"))
                    .collect();
                for name in ["a.odt", "a.odp", "a.ods"] {
                    for (depth, fits) in [(40, true), (5000, false)] {
                        let deep = format!("{}<p>x</p>{}", open.repeat(depth), close.repeat(depth));
                        let cell = (
                            "<table><table-row><table-cell>",
                            "</table-cell></table-row></table>",
                        );
                        let body = if name == "a.ods" {
                            format!("{}{deep}{}", cell.0, cell.1)
                        } else {
                            deep
                        };
                        let result = load(name, &body);
                        let read = fits
                            || name != "a.ods" && matches!(form, "section" | "list><list-item");
                        match result {
                            Ok(_) => assert!(read, "{form} {name} {depth}"),
                            Err(Error::Limit(..)) => assert!(!read, "{form} {name} {depth}"),
                            Err(error) => panic!("{form} {name} {depth}: {error}"),
                        }
                    }
                }
            }
        };
        // Without optimization the frames are so large that 40 tables inside each other need nearly 2 MiB.
        let stack = if cfg!(debug_assertions) {
            4 << 20
        } else {
            2 << 20
        };
        let worker = thread::Builder::new().stack_size(stack).spawn(read);
        worker.unwrap().join().unwrap();
    }
}
