//! Where the letters of a text stand in its frame, as far as the markup says how large they are.
//!
//! The frame of a text on a slide says little about its place: a title of one line can stand in a frame
//! as high as half the slide.
use super::xml::Tags;
use crate::{
    slide_titles::{self, Line},
    visibility::truth,
};
use quick_xml::events::{BytesStart, Event};

/// English Metric Units in a hundredth of a point.
const UNIT: f64 = 127.0;
/// The height of a line, as a multiple of the size of its letters.
const LINE: f64 = 1.2;

/// A side of a frame, or its middle.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Start,
    Middle,
    End,
}

/// What is said of the lines of a level.
#[derive(Clone, Copy, Default)]
struct Level {
    /// The size of their letters in hundredths of a point, and whether these are bold.
    size: Option<i32>,
    bold: Option<bool>,
    /// The side that they lean to.
    lean: Option<Side>,
}

/// What is said of the letters of a text: by itself, by the placeholder that it fills, or for all texts.
#[derive(Clone, Copy, Default)]
pub(super) struct Style {
    levels: [Level; 9],
    /// What stays free in the frame on the left, on top, on the right and below.
    free: [Option<i32>; 4],
    anchor: Option<Side>,
    /// Whether a line goes on beyond the frame, and whether the lines run down.
    open: Option<bool>,
    down: Option<bool>,
}

impl Style {
    /// What a shape says before its first paragraph, or a list of styles.
    pub fn read(xml: &str) -> Self {
        let (mut style, mut level) = (Self::default(), 0);
        let mut tags = Tags::new(xml, false);
        while let Ok(event) = tags.read_event() {
            match event {
                Event::Start(tag) | Event::Empty(tag) => {
                    if tag.local_name().as_ref() == "p" {
                        break;
                    }
                    style.note(&tag, &mut level);
                }
                Event::Eof => break,
                _ => {}
            }
        }
        style
    }

    /// Take from an element what it says of a level or of the whole text.
    fn note(&mut self, tag: &BytesStart<'_>, level: &mut usize) {
        match tag.local_name().as_ref() {
            "bodyPr" => {
                self.free = ["lIns", "tIns", "rIns", "bIns"].map(|side| number(tag, side));
                self.anchor = side(tag, "anchor");
                self.open = value(tag, "wrap").map(|wrap| wrap == "none");
                self.down = value(tag, "vert").map(|lines| lines != "horz");
            }
            "defRPr" => {
                if let Some(own) = self.levels.get_mut(*level) {
                    own.size = number(tag, "sz").filter(|size| *size > 0);
                    own.bold = flag(tag, "b");
                }
            }
            name => {
                let own = name.strip_prefix("lvl");
                if let Some(own) = own.and_then(|own| own.strip_suffix("pPr")) {
                    *level = own.parse::<usize>().unwrap_or(0).wrapping_sub(1);
                    if let Some(own) = self.levels.get_mut(*level) {
                        own.lean = side(tag, "algn");
                    }
                }
            }
        }
    }

    /// This one, with what it does not say taken from `below`.
    pub fn over(mut self, below: &Self) -> Self {
        for (own, below) in self.levels.iter_mut().zip(below.levels) {
            own.size = own.size.or(below.size);
            own.bold = own.bold.or(below.bold);
            own.lean = own.lean.or(below.lean);
        }
        for (own, below) in self.free.iter_mut().zip(below.free) {
            *own = own.or(below);
        }
        self.anchor = self.anchor.or(below.anchor);
        self.open = self.open.or(below.open);
        self.down = self.down.or(below.down);
        self
    }
}

fn value(tag: &BytesStart<'_>, key: &str) -> Option<String> {
    let found = tag.try_get_attribute(key).ok().flatten()?;
    Some(found.value.trim().to_owned())
}

fn number(tag: &BytesStart<'_>, key: &str) -> Option<i32> {
    value(tag, key)?.parse().ok()
}

fn flag(tag: &BytesStart<'_>, key: &str) -> Option<bool> {
    truth(&value(tag, key)?)
}

fn side(tag: &BytesStart<'_>, key: &str) -> Option<Side> {
    Some(match &*value(tag, key)? {
        "ctr" => Side::Middle,
        "b" | "r" => Side::End,
        _ => Side::Start,
    })
}

/// How wide a letter is, as a share of its height.
fn wide(letter: char) -> f64 {
    match letter {
        '\u{2E80}'.. => 1.0,
        ' ' | 'i' | 'l' | 'j' | 't' | 'f' | 'r' | 'I' | '!' | '"' | '\'' | '(' | ')' | ','
        | '-' | '.' | '/' | ':' | ';' | '[' | '\\' | ']' | '`' | '|' => 0.3,
        _ if letter.is_uppercase() => 0.68,
        _ => 0.52,
    }
}

/// The lines of a text so far, with heights and widths in English Metric Units.
struct Lines {
    style: Style,
    /// How much of the size of the letters is left where a program made them fit.
    fit: f64,
    /// The width of the frame that the lines can take.
    room: f64,
    /// The height of the empty lines above the first letter, of the lines from there to the last one, and
    /// of the empty ones below.
    before: f64,
    high: f64,
    after: f64,
    across: f64,
    /// The side that the first line with letters leans to.
    lean: Option<Side>,
}

impl Lines {
    /// The size of the letters of a level that say nothing of it.
    fn usual(&self, level: usize) -> i32 {
        self.style.levels[level].size.unwrap_or(1800)
    }

    /// How many rows a line of this width takes.
    fn rows(&self, wide: f64) -> f64 {
        match self.style.open == Some(true) {
            true => 1.0,
            false => (wide / self.room - 0.02).ceil().max(1.0),
        }
    }

    /// Add a paragraph with these lines, each as wide as so many letters of the height 1. `filled` says
    /// whether one sees something of it.
    fn add(&mut self, widths: &[f64], size: i32, filled: bool, lean: Option<Side>) {
        let open = self.style.open == Some(true);
        let size = f64::from(size) * self.fit * UNIT;
        let (mut rows, mut across) = (0.0, 0.0_f64);
        for wide in widths {
            let wide = wide * size;
            rows += self.rows(wide);
            across = across.max(if open { wide } else { wide.min(self.room) });
        }
        let high = rows * size * LINE;
        if filled {
            self.across = self.across.max(across);
            self.lean.get_or_insert(lean.unwrap_or(Side::Start));
            self.high += std::mem::take(&mut self.after) + high;
        } else if self.lean.is_some() {
            self.after += high;
        } else {
            self.before += high;
        }
    }
}

/// A line in hand, up to a break or the end of its paragraph.
#[derive(Default)]
struct Hand {
    line: Line,
    /// The size of its largest letters, and how many of them are not bold and are.
    size: Option<i32>,
    heavy: [usize; 2],
    /// Whether another one stands above it in its paragraph.
    soft: bool,
}

impl Hand {
    fn new(at: usize, soft: bool) -> Self {
        let line = Line {
            at,
            formula: true,
            ..Line::default()
        };
        Self {
            line,
            soft,
            ..Self::default()
        }
    }

    /// Add it to those of its text if one sees something of it. It is as wide as so many letters of the
    /// height 1.
    fn end(self, wide: f64, lines: &Lines, said: &mut Vec<Line>) {
        let Some(size) = self.size.map(|size| f64::from(size) * lines.fit) else {
            return;
        };
        let line = Line {
            size: (size / 10.0).round() as u32,
            bold: self.heavy[1] > self.heavy[0],
            rows: lines.rows(wide * size * UNIT),
            ..self.line
        };
        slide_titles::add(said, line, self.soft);
    }
}

/// The lines of a text that show something.
#[derive(Default)]
pub(super) struct Said {
    pub lines: Vec<Line>,
    /// Where the first paragraph of all begins in the markup.
    pub from: usize,
    /// Whether the lines run down.
    pub down: bool,
}

/// The left, top, right and bottom of the letters in a text box with this markup, whose frame stands at
/// `frame`. `usual` holds where the box says nothing itself. It is the frame where nobody can tell.
pub(super) fn seen(shape: &str, usual: &Style, frame: [f64; 4]) -> [f64; 4] {
    read(shape, usual, frame, None)
}

/// The same, and what the text says in each line.
pub(super) fn read(
    shape: &str,
    usual: &Style,
    frame: [f64; 4],
    mut said: Option<&mut Said>,
) -> [f64; 4] {
    let [left, top, right, bottom] = frame;
    let mut lines = Lines {
        style: Style::default(),
        fit: 1.0,
        room: 1.0,
        before: 0.0,
        high: 0.0,
        after: 0.0,
        across: 0.0,
        lean: None,
    };
    let mut free = [0.0; 4];
    let mut tags = Tags::new(shape, false);
    let (mut level, mut lean, mut begun, mut text) = (0, None, false, false);
    // The size of the run in hand, the largest one of the paragraph and that of its blanks, and the widths
    // of its lines.
    let (mut own, mut size, mut blank, mut widths) = (None, None, None, Vec::new());
    // The line for `said`, the weight of the run in hand, and how many formulas are open.
    let (mut hand, mut weight, mut formula) = (Hand::default(), None, 0usize);
    let mut from = 0;
    while let Ok(event) = tags.read_event() {
        let alone = matches!(event, Event::Empty(_));
        let start = std::mem::replace(&mut from, tags.buffer_position() as usize);
        match event {
            Event::Start(tag) | Event::Empty(tag) => match tag.local_name().as_ref() {
                "p" => {
                    if !std::mem::replace(&mut begun, true) {
                        lines.style = lines.style.over(usual);
                        let down = lines.style.down == Some(true);
                        match &mut said {
                            Some(said) => (said.from, said.down) = (start, down),
                            None if down => return frame,
                            None => {}
                        }
                        let [l, t, r, b] = lines.style.free;
                        free = [
                            l.or(Some(91_440)),
                            t.or(Some(45_720)),
                            r.or(Some(91_440)),
                            b,
                        ]
                        .map(|side| f64::from(side.unwrap_or(45_720)));
                        lines.room = (right - left - free[0] - free[2]).max(1.0);
                    }
                    (level, lean, size, blank) = (0, None, None, None);
                    widths.clear();
                    widths.push(0.0);
                    hand = Hand::new(start, false);
                    if alone {
                        lines.add(&widths, lines.usual(level), false, None);
                    }
                }
                "pPr" if begun => {
                    level = number(&tag, "lvl").map_or(0, |own| own.clamp(0, 8) as usize);
                    lean = side(&tag, "algn");
                }
                "r" | "fld" => (own, weight) = (None, None),
                "rPr" => {
                    let mut attributes = tag.attributes();
                    for attribute in attributes.with_checks(false).flatten() {
                        match attribute.key.as_ref() {
                            "sz" => {
                                own = attribute.value.trim().parse().ok().filter(|own| *own > 0)
                            }
                            "b" => weight = truth(&attribute.value),
                            _ => {}
                        }
                    }
                }
                "endParaRPr" => blank = number(&tag, "sz").filter(|size| *size > 0).or(blank),
                "br" => {
                    if let Some(said) = &mut said {
                        let next = Hand::new(start, hand.soft || hand.size.is_some());
                        let wide = widths.last().copied().unwrap_or_default();
                        std::mem::replace(&mut hand, next).end(wide, &lines, &mut said.lines);
                    }
                    widths.push(0.0);
                }
                "t" => text = true,
                "oMath" if !alone => formula += 1,
                "buChar" | "buAutoNum" | "buBlip" => hand.line.listed = true,
                "normAutofit" => {
                    let scale = number(&tag, "fontScale").filter(|scale| *scale > 0);
                    lines.fit = f64::from(scale.unwrap_or(100_000)) / 100_000.0;
                }
                _ if !begun => lines.style.note(&tag, &mut level),
                _ => {}
            },
            Event::Text(words) if text && begun => {
                if let Some(width) = widths.last_mut() {
                    *width += words.chars().map(wide).sum::<f64>();
                }
                if words.trim().is_empty() {
                    blank = own.or(blank);
                } else {
                    let own = Some(own.unwrap_or(lines.usual(level)));
                    size = size.max(own);
                    hand.size = hand.size.max(own);
                    hand.line.formula &= formula > 0;
                }
                if said.is_some() {
                    hand.line.text.push_str(&words);
                    let bold = weight.or(lines.style.levels[level].bold) == Some(true);
                    hand.heavy[usize::from(bold)] += words.len();
                }
            }
            // A sign that the markup names, such as `&amp;`.
            Event::GeneralRef(_) if text => {
                if let Some(width) = widths.last_mut() {
                    *width += wide('&');
                }
                hand.line.text.push('&');
            }
            Event::End(tag) => match tag.local_name().as_ref() {
                "t" => text = false,
                "oMath" => formula = formula.saturating_sub(1),
                "p" => {
                    let lean = lean.or(lines.style.levels[level].lean);
                    let high = size.or(blank).unwrap_or(lines.usual(level));
                    lines.add(&widths, high, size.is_some(), lean);
                    if let Some(said) = &mut said {
                        let wide = widths.last().copied().unwrap_or_default();
                        std::mem::take(&mut hand).end(wide, &lines, &mut said.lines);
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    let Some(lean) = lines.lean.filter(|_| lines.style.down != Some(true)) else {
        return frame;
    };
    let place = |side: Side, from: f64, to: f64, long: f64| match side {
        Side::Start => from,
        Side::Middle => (from + to - long) / 2.0,
        Side::End => to - long,
    };
    let across = lines.across.max(1.0);
    let x = place(lean, left + free[0], right - free[2], across);
    let anchor = lines.style.anchor.unwrap_or(Side::Start);
    let all = lines.before + lines.high + lines.after;
    let y = place(anchor, top + free[1], bottom - free[3], all) + lines.before;
    // What hangs out of the frame does not count.
    let seen = [
        x.max(left),
        y.max(top),
        (x + across).min(right),
        (y + lines.high).min(bottom),
    ];
    if seen[0] < seen[2] && seen[1] < seen[3] {
        seen
    } else {
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: [f64; 4] = [0.0, 0.0, 1_270_000.0, 1_270_000.0];

    fn shape(body: &str, paragraphs: &[&str]) -> String {
        format!(
            "<p:sp><p:txBody>{body}{}</p:txBody></p:sp>",
            paragraphs.concat()
        )
    }

    fn rounded(shape: &str, usual: &Style) -> [i32; 4] {
        seen(shape, usual, FRAME).map(|side| (side / 1270.0).round() as i32)
    }

    #[test]
    fn letters_stand_at_the_side_that_the_frame_says() {
        // Ten letters of 10 points: 52 points wide and 12 high, in a frame of 100 by 100 points.
        const ROW: &str = r#"<a:p><a:r><a:rPr sz="1000"/><a:t>aaaaaaaaaa</a:t></a:r></a:p>"#;
        const FREE: &str = r#"lIns="0" tIns="0" rIns="0" bIns="0""#;
        let body = |more: &str| format!("<a:bodyPr {FREE} {more}/>");
        let plain = Style::default();
        let top = shape(&body(""), &[ROW]);
        assert_eq!(rounded(&top, &plain), [0, 0, 520, 120]);
        let below = shape(&body(r#"anchor="b""#), &[ROW, ROW]);
        assert_eq!(rounded(&below, &plain), [0, 760, 520, 1000]);
        // Lines of nothing take room, as much as they say, and are not seen.
        const EMPTY: &str = r#"<a:p><a:endParaRPr sz="4000"/></a:p>"#;
        let empty = shape(&body(r#"anchor="ctr""#), &[EMPTY, ROW, ROW]);
        assert_eq!(rounded(&empty, &plain), [0, 620, 520, 860]);
        let blank = ROW.replace("aaaaaaaaaa", &" ".repeat(30));
        let empty = shape(&body(""), &["<a:p/>", &blank, ROW, EMPTY]);
        assert_eq!(rounded(&empty, &plain), [0, 336, 520, 456]);
        // A line that is wider than the frame goes on in the next one, unless the text says otherwise.
        let long = ROW
            .repeat(3)
            .replace("</a:t></a:r></a:p><a:p><a:r><a:rPr sz=\"1000\"/><a:t>", "");
        assert_eq!(
            rounded(&shape(&body(""), &[&long]), &plain),
            [0, 0, 1000, 240]
        );
        let open = shape(&body(r#"wrap="none""#), &[&long]);
        assert_eq!(rounded(&open, &plain), [0, 0, 1000, 120]);
        // Lines that run down, and a text without a letter.
        let down = shape(&body(r#"vert="vert270""#), &[ROW]);
        assert_eq!(rounded(&down, &plain), [0, 0, 1000, 1000]);
        assert_eq!(
            rounded(&shape(&body(""), &["<a:p/>"]), &plain),
            [0, 0, 1000, 1000]
        );
    }

    #[test]
    fn what_a_text_does_not_say_comes_from_its_placeholder() {
        let list = r#"<a:bodyPr lIns="0" tIns="0" rIns="0" bIns="0" anchor="ctr"/><a:lstStyle>
            <a:lvl1pPr algn="r"><a:defRPr sz="2000"/></a:lvl1pPr><a:lvl2pPr><a:defRPr sz="1000"/></a:lvl2pPr>
            </a:lstStyle>"#;
        let usual = Style::read(&shape(list, &["<a:p><a:pPr algn=\"l\"/></a:p>"]));
        let first = shape("<a:bodyPr/>", &["<a:p><a:r><a:t>aaaa</a:t></a:r></a:p>"]);
        assert_eq!(rounded(&first, &usual), [584, 380, 1000, 620]);
        let second = "<a:p><a:pPr lvl=\"1\" algn=\"ctr\"/><a:r><a:t>aaaa</a:t></a:r></a:p>";
        let second = shape(
            "<a:bodyPr><a:normAutofit fontScale=\"50000\"/></a:bodyPr>",
            &[second],
        );
        assert_eq!(rounded(&second, &usual), [448, 470, 552, 530]);
        let own =
            Style::read(r#"<a:bodyPr anchor="b"/><a:lvl2pPr><a:defRPr sz="700"/></a:lvl2pPr>"#);
        let both = own.over(&usual);
        assert!(both.anchor == Some(Side::End) && both.levels[1].size == Some(700));
        assert!(both.levels[0].size == Some(2000) && both.free == [Some(0); 4]);
    }
}
