// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! What the fields of a form show.
//!
//! A field is an annotation and no part of the content of its page, but a reader sees both as
//! one: a ticked box before its label, a name on the line behind "Surname". The runs of the
//! fields are made here and join those of the page before anything is decided about its lines,
//! columns and tables.
use crate::cache::MutexExt;
use crate::document::PdfDocument;
use crate::elements::PathContent;
use crate::error::Error;
use crate::geometry::Rect;
use crate::layout::TextSpan;
use crate::object::{Object, ObjectRef};
use crate::structure::{McidScope, Table};
use crate::utils::safe_float_cmp;
use beside::{is_tick, join_labels, Beside, Mark, Placed, Side};
use look::{take_value, Match};
use std::collections::HashMap;

mod beside;
mod comb;
mod grid;
mod look;
mod paint;
mod printed;
mod stacked;

pub(crate) use beside::letters;
pub(crate) use grid::drop_frames;
pub(crate) use paint::Space;

type Dict = HashMap<String, Object>;
pub(crate) type NamedFields = Vec<(String, Option<String>)>;
type Observe<'a> = &'a mut dyn FnMut(String, Option<&str>) -> bool;

/// Field flag constants from PDF Table 221.
pub mod field_flags {
    /// Field is read-only (bit 1)
    pub const READ_ONLY: u32 = 1;

    // Text field flags (PDF Table 228)

    /// Text field takes several lines (bit 13)
    pub const MULTILINE: u32 = 1 << 12;
    /// Text field is a password field (bit 14)
    pub const PASSWORD: u32 = 1 << 13;
    /// Text field has a cell for each letter (bit 25)
    pub const COMB: u32 = 1 << 24;

    // Button field flags (PDF Table 226)
    /// Button is a push button (bit 17)
    pub const PUSH_BUTTON: u32 = 1 << 16;

    // Choice field flags (PDF Table 230)
    /// Choice field shows one entry and not its list (bit 18)
    pub const COMBO: u32 = 1 << 17;
}

/// A box that is ticked and one that is not, as in the form fields of Word.
pub const TICKED: char = '☒';
pub const EMPTY: char = '☐';
/// The name of the font of what a field shows.
pub(crate) const FIELD_FONT: &str = "FormField";
/// A displayed answer a user can change on this page alone.
const ANSWER_FONT: &str = "FormAnswer";
/// The same for words that somebody typed onto a page that has no field there.
const NOTE_FONT: &str = "TypedNote";
/// The marked content of a field: a number above those that a file gives, and its object.
pub(crate) const FIELD_CONTENT: u32 = 1 << 30;
/// The degrees, counter-clockwise, by which a page that is painted turned was set upright. Its
/// fields have their new places then, and their appearances are still to be turned.
pub const TURNED: &str = "DocTwillTurned";
/// Fields that are read on a page, at most.
const MAX_FIELDS: usize = 20_000;
/// Buttons beside one that are searched for another laid over it, at most.
const MAX_OVER: usize = 50;
/// Lines of a note, at most, that is read like the value of a field. A longer one is a text of its
/// own.
const MAX_TYPED: usize = 3;
/// Bytes of the appearances that are read on a page, at most. The values stand for the others.
pub(crate) const MAX_LOOKS: usize = 1 << 24;

/// Whether this is a square that a page prints for someone to tick, ticked or not. It tells a reader
/// something without any word.
pub(crate) fn is_box(c: char) -> bool {
    matches!(
        c,
        '☐'..='☒' | '❏'..='❒' | '□' | '▢' | '◻' | '⬜' | '⊠' | '⌧' | '🗷' | '🗹' | '⮽'
    )
}

/// Whether this is a box to tick as the conversion writes them.
pub(crate) fn is_state(c: char) -> bool {
    matches!(c, TICKED | EMPTY)
}

/// Whether a text has a box to tick in it, as the conversion writes them. It asks for an answer or
/// gives one, and is no title.
pub fn has_box(text: &str) -> bool {
    text.contains([TICKED, EMPTY])
}

/// Whether a line begins with a box to tick: it is an item to choose.
pub fn begins_with_box(line: &str) -> bool {
    line.trim_start().starts_with(is_state)
}

/// Whether a line has two labels of a form or more, each with a colon and with room behind it for what
/// somebody writes there: "Signature: Date:". Such a line is no title.
pub fn is_labels(line: &str) -> bool {
    const COLONS: [char; 2] = [':', '：'];
    if !line.trim_end().ends_with(COLONS) {
        return false;
    }
    let labels = line.split_inclusive(COLONS).filter(|label| {
        let words: Vec<_> = label.trim_end_matches(COLONS).split_whitespace().collect();
        // "Part 4: The house:" is the title of a part.
        let part = words
            .last()
            .is_some_and(|w| w.chars().all(char::is_numeric));
        let named = words.concat().chars().filter(|c| c.is_alphabetic()).count() > 1;
        (1..=4).contains(&words.len()) && named && !part
    });
    labels.count() > 1
}

/// Whether a line ends in a box to tick. The words before it are what it asks, and nothing of the
/// next line belongs to them.
pub fn ends_in_box(line: &str) -> bool {
    // Most lines end in a letter, and are asked no more.
    !line.ends_with(|c: char| c.is_ascii_alphanumeric())
        && line.trim_end().ends_with([TICKED, EMPTY])
}

/// Whether a blank stands between two texts, the first of which ends with one character and the second
/// begins with the other, because one of these is a box to tick. It is a word of its own, however near
/// its label is.
pub fn parted_by_box(last: Option<char>, next: Option<char>) -> bool {
    let (Some(last), Some(next)) = (last, next) else {
        return false;
    };
    let closes = matches!(
        next,
        ')' | ']' | '/' | ',' | '.' | ';' | ':' | '?' | '!' | '、' | '。' | '，' | '）' | '：'
    );
    let opens = matches!(last, '(' | '[' | '/' | '（' | '【');
    is_state(last) && !next.is_whitespace() && !closes
        || is_state(next) && !last.is_whitespace() && !opens
}

/// Of two buttons of like size that are laid over each other the page shows one box, and a tick if
/// one of them has it.
fn one_of_two(fields: &mut Vec<Field>) {
    let button = |field: &Field| matches!(field.shows, Shows::Button(_));
    let mut buttons: Vec<usize> = (0..fields.len()).filter(|&i| button(&fields[i])).collect();
    buttons.sort_by(|&a, &b| safe_float_cmp(fields[a].place.x, fields[b].place.x));
    let mut gone = vec![false; fields.len()];
    for (n, &i) in buttons.iter().enumerate() {
        for &k in buttons[n + 1..].iter().take(MAX_OVER) {
            let (a, b) = (fields[i].place, fields[k].place);
            if b.x > a.right() {
                break;
            }
            let like = |a: f32, b: f32| a < 3.0 * b && b < 3.0 * a;
            let over = a.contains_point(&b.center()) || b.contains_point(&a.center());
            if gone[i] || gone[k] || !over || !like(a.width, b.width) || !like(a.height, b.height) {
                continue;
            }
            gone[k] = true;
            if matches!(fields[k].shows, Shows::Button(true)) {
                fields[i].shows = Shows::Button(true);
            }
        }
    }
    let mut gone = gone.into_iter();
    fields.retain(|_| !gone.next().unwrap_or(false));
}

/// Put the words of a line of a note together again where the page prints none between them.
fn join_typed(fields: &mut Vec<Field>, has_word: impl Fn(&Rect) -> bool) {
    fields.dedup_by(|next, last| {
        let (a, b) = (last.place, next.place);
        let level = (a.y - b.y).abs() < 0.5 * a.height;
        if next.note.is_none() || next.note != last.note || !level {
            return false;
        }
        let between = Rect::from_points(a.right(), a.y, b.x.max(a.right()), a.y + a.height);
        let (Shows::Words(words), Shows::Words(more)) = (&mut last.shows, &next.shows) else {
            return false;
        };
        if has_word(&between) {
            return false;
        }
        words.text = format!("{} {}", words.text, more.text);
        words.across = Some((a.x, b.right()));
        last.place = Rect::from_points(
            a.x,
            a.y.min(b.y),
            b.right(),
            (a.y + a.height).max(b.y + b.height),
        );
        true
    });
}

/// Which of the boxes stand in their column so that no other one reaches into their height.
fn apart(boxes: &[Rect]) -> Vec<bool> {
    let column = |at: usize| (boxes[at].x / 6.0).round() as i32;
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| {
        let below = safe_float_cmp(boxes[a].y, boxes[b].y);
        column(a).cmp(&column(b)).then(below)
    });
    let mut apart = vec![true; boxes.len()];
    for pair in order.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if column(a) == column(b) && boxes[b].y < boxes[a].y + boxes[a].height {
            apart[a] = false;
            apart[b] = false;
        }
    }
    apart
}

/// Each line of a note goes into the line of the form beside it. Where two of them would meet in one,
/// all of its lines stay where they are painted.
fn part_lines(marks: &mut [Mark], line_of: impl Fn(&Mark) -> Option<f32>) {
    let notes = marks.chunk_by_mut(|a, b| a.note == b.note);
    for own in notes.filter(|own| own[0].note.is_some()) {
        let near = |a: f32, b: f32| (a - b).abs() < 1.0;
        let mut lines: Vec<(f32, f32)> = Vec::new();
        let meets = own.iter().any(|mark| {
            let (Some(line), painted) = (line_of(mark), mark.words.middle) else {
                return false;
            };
            let met = lines.iter().any(|l| near(l.0, line) && !near(l.1, painted));
            if lines.last() != Some(&(line, painted)) {
                lines.push((line, painted));
            }
            met
        });
        if meets {
            own.iter_mut().for_each(|mark| mark.side = Side::Alone);
        }
    }
}

/// Whether a run is what a field shows, or words that somebody typed onto the page.
pub fn is_field(run: &TextSpan) -> bool {
    run.font_name == FIELD_FONT || is_answer(run) || is_note(run)
}

/// Whether a displayed value is an independent editable answer.
pub fn is_answer(run: &TextSpan) -> bool {
    run.font_name == ANSWER_FONT
}

/// Whether a run is words that somebody typed onto a page that has no field there.
pub fn is_note(run: &TextSpan) -> bool {
    run.font_name == NOTE_FONT
}

/// Take the fields and notes out that stand above and below all words of the page itself. They are in
/// none of its columns and say nothing about them.
pub(crate) fn take_outside(spans: &mut Vec<TextSpan>) -> [Vec<TextSpan>; 2] {
    if !spans.iter().any(is_field) {
        return Default::default();
    }
    let level = |s: &TextSpan| s.rotation_degrees == 0.0;
    let own = |s: &&TextSpan| {
        !is_field(s) && level(s) && s.artifact_type.is_none() && !s.text.trim().is_empty()
    };
    let (low, high) = spans
        .iter()
        .filter(own)
        .fold((f32::MAX, f32::MIN), |(low, high), s| {
            (low.min(s.bbox.y), high.max(s.bbox.y + s.bbox.height))
        });
    if low > high {
        return Default::default();
    }
    let outside = |s: &TextSpan| is_field(s) && level(s);
    let above = spans.extract_if(.., |s| outside(s) && s.bbox.y >= high);
    let above = above.collect();
    let below = spans.extract_if(.., |s| outside(s) && s.bbox.y + s.bbox.height <= low);
    [above, below.collect()]
}

/// Where the words of a run begin, and these words. The box to tick before them is none of them: it
/// says nothing about whether they are running text, a list or the cells of a table.
pub(crate) fn words_of(run: &TextSpan) -> (f32, &str) {
    let (left, text) = (run.bbox.left(), run.text.trim_start());
    let words = text.strip_prefix(is_state).map(str::trim_start);
    let Some(words) = words.filter(|words| !words.is_empty()) else {
        return (left, text);
    };
    let known = run.char_widths.len() == run.text.chars().count();
    let room = run.char_widths.iter().take(if known { 2 } else { 0 });
    (left + room.sum::<f32>(), words)
}

/// Signs of an empty box with a shadow. On most pages they are the points of a list.
fn is_point(c: char) -> bool {
    matches!(c, '❏' | '❐' | '❑' | '❒')
}

/// A row of choices following a question distinguishes the empty
/// shadow-box glyphs from ordinary list bullets.
fn inline_choices(spans: &mut [TextSpan]) {
    if spans.len() > 20_000 {
        return;
    }
    let mut order: Vec<_> = (0..spans.len())
        .filter(|&i| {
            let s = &spans[i];
            !s.is_invisible
                && s.mcid.is_none()
                && !s.mirrored
                && s.wmode == 0
                && s.rotation_degrees == 0.
                && !s.text.trim().is_empty()
        })
        .collect();
    order.sort_by(|&a, &b| spans[a].bbox.y.total_cmp(&spans[b].bbox.y));
    let mut selected = Vec::new();
    for line in order
        .chunk_by_mut(|&a, &b| (spans[a].bbox.y - spans[b].bbox.y).abs() < 0.3 * spans[a].font_size)
    {
        line.sort_by(|&a, &b| spans[a].bbox.x.total_cmp(&spans[b].bbox.x));
        let Some(start) = line
            .iter()
            .position(|&i| spans[i].text.trim_end().ends_with(['?', '？', ':', '：']))
        else {
            continue;
        };
        let mut choices = vec![];
        for pair in line[start + 1..].windows(2) {
            let (point, word) = (&spans[pair[0]], &spans[pair[1]]);
            let gap = word.bbox.x - point.bbox.right();
            if point.text.trim().chars().count() == 1
                && point.text.contains(is_point)
                && word.text.contains(char::is_alphabetic)
                && word.text.split_whitespace().count() <= 4
                && !word.text.ends_with(['.', '?', '!'])
                && (-0.3 * point.font_size..2. * point.font_size).contains(&gap)
            {
                choices.push(pair[0]);
            }
        }
        if choices.len() >= 2 {
            selected.extend(choices);
        }
    }
    for i in selected {
        spans[i].text = EMPTY.to_string();
    }
}

/// Whether a word is a box to tick and nothing else.
pub(crate) fn is_lone_box(word: &str) -> bool {
    // Nearly every word is longer or a letter of one byte.
    if !matches!(word.len(), 3 | 4) {
        return false;
    }
    let mut chars = word.chars();
    chars.next().is_some_and(is_box) && chars.next().is_none()
}

/// The runs that a line of a form has around its fields, a letter apart at most. A label and what
/// is written behind it are read together, and so is a sentence with fields in it.
pub(crate) fn with_labels(spans: &[TextSpan]) -> Vec<Vec<usize>> {
    let is_field = |s: &TextSpan| is_field(s) && s.rotation_degrees == 0.0;
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, pair) in spans.windows(2).enumerate() {
        let (a, b) = (&pair[0], &pair[1]);
        let size = a.font_size.max(b.font_size);
        let gap = b.bbox.x - a.bbox.right();
        let joined = (is_field(a) || is_field(b))
            && a.rotation_degrees == b.rotation_degrees
            && (a.bbox.y - b.bbox.y).abs() <= 0.3 * size
            && (-0.5 * size..=size).contains(&gap);
        match groups.last_mut() {
            Some(group) if joined && group.last() == Some(&i) => group.push(i + 1),
            _ if joined => groups.push(vec![i, i + 1]),
            _ => {}
        }
    }
    groups
}

/// The marked content that stands for a field in the structure tree, which names the object of
/// the field and no content of the page (ISO 32000-1, 14.7.4.3).
pub(crate) fn field_content(widget: ObjectRef) -> Option<u32> {
    (widget.id < FIELD_CONTENT).then(|| FIELD_CONTENT + widget.id)
}

/// A field as a viewer shows it.
struct Field {
    place: Rect,
    answer: bool,
    /// Its marked content, if a structure tree can name it.
    content: Option<u32>,
    shows: Shows,
    /// The number of the note among those of the page, for words typed onto it without any field.
    note: Option<usize>,
}

enum Shows {
    /// A check box or a radio button, chosen or not.
    Button(bool),
    /// Words that somebody wrote or chose.
    Words(Words),
    /// The name of a push button.
    Caption(Words),
}

/// What a field shows, in one piece: the lines of a long text and the two halves of a signature
/// are read one after the other, and no word of the page comes between them.
#[derive(Clone, Debug, PartialEq)]
struct Words {
    text: String,
    /// The middle of the letters of the first line, and their size.
    middle: f32,
    size: f32,
    /// The middle of the letters of the last line.
    last: f32,
    /// Where they begin and end, if the appearance of the field paints them.
    across: Option<(f32, f32)>,
    /// Read from the glyphs of the appearance and not from a text of the file.
    painted: bool,
    /// The angle, the origin and the length of turned letters, which share no line with others.
    turned: Option<(f32, f32, f32, f32)>,
}

impl PdfDocument {
    /// A row of single-digit cells has to be read before neighboring
    /// digits could be taken for the two halves of a decimal amount.
    pub(super) fn join_printed_numbers(&self, page: usize, spans: &mut Vec<TextSpan>) {
        if comb::possible(spans) {
            let visible = self.on_page(page);
            let _ = self.with_paths(page, |paths| comb::join(spans, paths, visible));
        }
    }

    /// Put what the fields of a page show among its runs, and what somebody typed onto it. Returns
    /// the numbers of the notes that are read so.
    pub(crate) fn join_fields(
        &self,
        page: usize,
        spans: &mut Vec<TextSpan>,
        side: &mut Vec<TextSpan>,
    ) -> Vec<usize> {
        self.tell_free_boxes(page, spans);
        let mut fields = self.page_fields(page);
        let typed = fields.iter().filter_map(|field| field.note).collect();
        self.add_drawn_boxes(page, spans, &mut fields);
        if fields.is_empty() {
            let points = self.with_paths(page, |paths| printed::list_points(paths, spans));
            if let Some(points) = points.filter(|p| !p.is_empty()) {
                insert(spans, points);
            }
            beside::printed_choices(spans);
            return typed;
        }
        one_of_two(&mut fields);
        let named = self.tagged_fields(page);
        let mut beside = Beside::of(spans);
        join_typed(&mut fields, |between| beside.has_word(spans, between));
        let is_button = |field: &&Field| matches!(field.shows, Shows::Button(_));
        let buttons: Vec<Rect> = fields.iter().filter(is_button).map(|f| f.place).collect();
        let mut stacked = beside.stacked(spans, &buttons).into_iter();
        let mut free = apart(&buttons).into_iter();
        let mut marks = Vec::new();
        for Field {
            place,
            answer,
            content,
            shows,
            note,
        } in fields
        {
            let content = content.filter(|content| named.contains(content));
            let content = content.map(|content| (McidScope::Page(page as u32), content));
            let side = match shows {
                Shows::Button(_) => Side::Label,
                Shows::Words(_) => Side::Field,
                Shows::Caption(_) => Side::Alone,
            };
            let apart = side == Side::Label && free.next().unwrap_or(false);
            let words = match shows {
                Shows::Button(chosen) => {
                    let mut sign = if chosen { TICKED } else { EMPTY };
                    let word = stacked.next().flatten();
                    if beside.fill_box(spans, &place, &mut sign)
                        || word.is_some_and(|word| beside.name_box(spans, &word, sign))
                        || beside.name_box(spans, &place, sign)
                    {
                        continue;
                    }
                    let middle = place.y + place.height / 2.0;
                    Words {
                        text: sign.to_string(),
                        middle,
                        size: place.height.clamp(6.0, 12.0),
                        last: middle,
                        across: None,
                        painted: false,
                        turned: None,
                    }
                }
                Shows::Words(words) | Shows::Caption(words) => {
                    if beside.painted(spans, &place, &words.text) {
                        continue;
                    }
                    words
                }
            };
            marks.push(Mark {
                place,
                answer,
                words,
                content,
                side,
                note,
                room: None,
                apart,
            });
        }
        if beside.make_room(spans, &mut marks) {
            let order = spans.iter().map(|s| s.sequence).collect();
            renumber(spans, order);
            beside = Beside::of(spans);
        }
        part_lines(&mut marks, |mark| {
            let anchor = beside.anchor(spans, mark)?;
            Some(spans[anchor].bbox.y)
        });
        let on_page = self.on_page(page);
        let (buttons, marks): (Vec<_>, Vec<_>) =
            marks.into_iter().partition(|mark| mark.side == Side::Label);
        let place = |marks: Vec<Mark>, spans: &[TextSpan]| -> Vec<Placed> {
            let runs = marks.into_iter().map(|mark| beside.run(spans, mark));
            runs.filter(|(run, _)| on_page(run)).collect()
        };
        let mut runs = place(marks, spans);
        let apart = runs.extract_if(.., |(run, _)| run.is_slanted());
        side.extend(apart.map(|(run, _)| run));
        let signs = place(buttons, spans);
        runs.extend(join_labels(spans, signs));
        insert(spans, runs);
        spans.retain(|run| !run.text.is_empty());
        beside::printed_choices(spans);
        typed
    }

    /// Write □ for the signs ❏❐❑❒ where a page is a form. On other pages they are the points of a list, and say nothing. It is
    /// a form if there are places to write on. One with a tick has boxes anyway.
    fn tell_free_boxes(&self, page: usize, spans: &mut [TextSpan]) {
        const PLACES: usize = 3;
        let begins = |run: &TextSpan| run.text.trim_start().starts_with(is_point);
        let ticks = |run: &TextSpan| run.text.contains(crate::pipeline::converters::tick_box);
        if !spans.iter().any(begins) || spans.iter().any(ticks) {
            return;
        }
        let blanks = spans.iter().filter(|run| run.text.contains("___")).count();
        let frames = || {
            self.with_paths(page, |paths| printed::frames(paths, spans))
                .unwrap_or(0)
        };
        if blanks >= PLACES || frames() >= PLACES {
            for run in spans.iter_mut().filter(|run| run.text.contains(is_point)) {
                run.text = run.text.replace(is_point, "□");
            }
        } else {
            inline_choices(spans);
        }
    }

    /// Add the boxes that the page itself draws to its fields. A field at the same place is the box.
    fn add_drawn_boxes(&self, page: usize, spans: &[TextSpan], fields: &mut Vec<Field>) {
        let (printed, signs) = (printed::printed_boxes(spans), self.unread_signs(page));
        let find = |paths: &[PathContent], pictures: &[Rect]| {
            let mut squares = printed::squares(paths, &printed, &signs);
            let places: Vec<Rect> = squares.iter().map(|square| square.place).collect();
            if places.len() > 1 {
                let words = Beside::of(spans).stacked(spans, &places);
                let named = squares.iter_mut().zip(words);
                named.for_each(|(square, word)| square.named = word.is_some());
            }
            printed::see(&mut squares, pictures);
            let (round, squares) = squares.into_iter().partition(|square| square.round);
            let mut boxes = printed::boxes(squares, spans, paths);
            boxes.extend(printed::boxes(round, spans, paths));
            boxes
        };
        let boxes = self.with_paths(page, |paths| {
            let boxes = find(paths, &[]);
            if boxes.is_empty() && printed.is_empty() {
                return boxes;
            }
            // Few pages have boxes, and only for these it is asked what the list of paths leaves out.
            let small = self.small_paints(page, printed::PICTURE);
            let clear = printed::without(paths, &small.faint);
            match (&clear, &small.pictures[..]) {
                (None, []) => boxes,
                (clear, pictures) => find(clear.as_deref().unwrap_or(paths), pictures),
            }
        });
        for square in boxes.unwrap_or_default() {
            let at = square.place.center();
            if !fields.iter().any(|field| field.place.contains_point(&at)) {
                let place = Rect {
                    y: square.place.y + square.lift,
                    ..square.place
                };
                fields.push(Field {
                    place,
                    answer: false,
                    content: None,
                    shows: Shows::Button(square.marked),
                    note: None,
                });
            }
        }
    }

    /// Add the tables of boxes to tick that no line divides, where no other table was found.
    pub(crate) fn add_tables_of_boxes(
        &self,
        page: usize,
        spans: &[TextSpan],
        tables: &mut Vec<Table>,
    ) {
        let lone = |span: &&TextSpan| span.text.len() < 8 && is_lone_box(span.text.trim());
        if spans.iter().filter(lone).nth(3).is_none() {
            return;
        }
        let words = self.extract_table_word_spans(page).unwrap_or_default();
        for table in grid::tables(&words) {
            let meets = |other: &Table| {
                other
                    .bbox
                    .zip(table.bbox)
                    .is_none_or(|(a, b)| a.intersects(&b))
            };
            if !tables.iter().any(meets) {
                tables.push(table);
            }
        }
    }

    /// What somebody typed onto a page that has no field there, and where. Its rectangle is often far
    /// larger than its letters, and these stand on the line of the form or a little above it.
    fn typed(
        &self,
        page: usize,
        note: &Dict,
        place: &Rect,
        looks: &mut usize,
        hidden: &mut usize,
    ) -> Vec<(Rect, Words)> {
        let lines = self.painted_runs(page, note, place, looks);
        if lines.len() > MAX_TYPED {
            return Vec::new();
        }
        let mut lines = look::typed_words(lines);
        let text = note.get("Contents").map(|text| self.resolve_object(text));
        let text = text.and_then(|text| Self::name_or_text(&text.ok()?));
        let text = text.filter(|text| !text.trim().is_empty());
        let same = text.as_ref().map(|text| take_value(&mut lines, text));
        // Whoever looks at the page reads the letters of the look, whatever the note says besides.
        let count = |text: &str| text.chars().filter(|c| !c.is_whitespace()).count();
        let shown = || lines.iter().map(|line| count(&line.text)).sum::<usize>();
        let withheld = match same {
            Some(Match::Same) => text.as_ref().is_some_and(|text| count(text) > shown()),
            _ => same == Some(Match::Other),
        };
        let own = same.is_none_or(|same| same != Match::Unread);
        // Each line at its own place, like the printed ones around it.
        let words: Vec<_> = if own {
            let words = look::whole_words(lines).into_iter();
            words.filter_map(look::in_one_piece).collect()
        } else {
            let mut words = look::in_one_piece(lines);
            if let (Some(words), Some(text)) = (&mut words, text) {
                words.text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                words.painted = false;
            }
            words.into_iter().collect()
        };
        let placed = |words: Words| {
            let ((left, right), size) = (words.across?, words.size);
            let (low, high) = (words.last - 0.8 * size, words.middle + 0.5 * size);
            Some((Rect::from_points(left, low, right, high), words))
        };
        let words = Vec::from_iter(words.into_iter().filter_map(placed));
        *hidden += usize::from(withheld && !words.is_empty());
        words
    }

    /// What somebody who looks at the page reads of a note or a stamp with the given text, and whether
    /// the letters are those of that text. A note without a look of its own gets one from the viewer.
    /// Nothing comes back, and `hidden` counts it, if the page shows nothing that can be the text.
    pub(crate) fn text_of_note(
        &self,
        page: usize,
        note: &Dict,
        text: Option<String>,
        looks: &mut usize,
        hidden: &mut usize,
    ) -> Option<(String, bool)> {
        let look = note.get("AP").and_then(|looks| {
            let looks = self.resolve_object(looks).ok()?;
            looks.as_dict()?.get("N").cloned()
        });
        let missing = |look: &Object| {
            let look = self.resolve_object(look);
            matches!(look, Ok(Object::Null) | Err(Error::ObjectNotFound(..)))
        };
        if look.is_none_or(|look| missing(&look)) {
            return text.map(|text| (text, true));
        }
        let place = self.numbers(note.get("Rect")?)?;
        let &[x0, y0, x1, y1] = &place[..] else {
            return None;
        };
        let place = Rect::from_points(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
        let mut lines = self.painted_lines(page, note, &place, looks);
        let Some(painted) = look::in_one_piece(lines.clone()).map(|words| words.text) else {
            let text = text?;
            if self.shows_text(page, note, &place, &text, looks) {
                return Some((text, true));
            }
            *hidden += 1;
            return None;
        };
        let Some(text) = text else {
            return Some((painted, false));
        };
        let letters = painted.chars().filter(|c| !c.is_whitespace()).count();
        let (said, own, all) = match take_value(&mut lines, &text) {
            Match::Unread => (text, true, true),
            Match::Other => (painted, false, false),
            // The rest of the text did not fit.
            Match::Same => {
                let mut ends = text.char_indices().filter(|(_, c)| !c.is_whitespace());
                let end = ends.nth(letters).map(|(next, _)| next);
                let said = &text[..end.unwrap_or(text.len())];
                (said.trim_end().to_owned(), true, end.is_none())
            }
        };
        // What a stamp says besides is a remark on it.
        let kind = note.get("Subtype").and_then(Object::as_name);
        let typed = kind.is_some_and(|kind| kind.eq_ignore_ascii_case("freetext"));
        *hidden += usize::from(typed && !all);
        Some((said, own))
    }

    /// Whether the look of a note shows its text, though no line of letters is read from it.
    fn shows_text(
        &self,
        page: usize,
        note: &Dict,
        place: &Rect,
        text: &str,
        looks: &mut usize,
    ) -> bool {
        let (x, y) = (place.x, place.y);
        let place = [x, y, x + place.width, y + place.height];
        let read = self.appearance_runs(page, note, looks);
        let runs = read.map(|(runs, _)| runs).unwrap_or_default();
        let letters = |text: &str| Vec::from_iter(text.chars().filter(|c| !c.is_whitespace()));
        let (across, down): (Vec<_>, Vec<_>) = runs.iter().partition(|run| run.wmode == 0);
        if across.iter().any(|run| !letters(&run.text).is_empty()) {
            // They lie outside of the note, or are too small.
            return false;
        }
        // Letters below each other are no line.
        let down = Vec::from_iter(down.iter().flat_map(|run| letters(&run.text)));
        match down.is_empty() {
            true => self.draws_words(note, place, looks),
            false => down == letters(text),
        }
    }

    /// The same text can occur every time in a field that is
    /// nevertheless filled separately on each page.
    fn independent(&self, widget: &Dict) -> bool {
        let free = |v: &Object| matches!(v.as_name(), Some("Tx" | "Ch"));
        if !self.at_field_entry(widget, "FT", free).unwrap_or(false) {
            return false;
        }
        let flags = self.at_field_entry(widget, "Ff", Object::as_integer);
        if flags.flatten().unwrap_or(0) as u32 & field_flags::READ_ONLY != 0 {
            return false;
        }
        // Multiple widgets of one field share an answer.
        widget.contains_key("T")
            || widget.contains_key("V")
            || !self
                .at_field_entry(widget, "Kids", |o| {
                    o.as_array().is_some_and(|a| a.len() > 1)
                })
                .unwrap_or(false)
    }

    /// What the fields in the margins of a page show, for the search for its running lines.
    pub(crate) fn fields_in_margins(
        &self,
        page: usize,
        in_margin: impl Fn(&Rect) -> bool,
    ) -> Vec<TextSpan> {
        let run = |field: Field| {
            if field.answer {
                return None;
            }
            let Shows::Words(words) = field.shows else {
                return None;
            };
            let (left, right) = words.across.unwrap_or((field.place.x, field.place.right()));
            words.turned.is_none().then(|| TextSpan {
                bbox: Rect::new(
                    left,
                    words.middle - 0.3 * words.size,
                    right - left,
                    words.size,
                ),
                font_size: words.size,
                text: words.text,
                ..TextSpan::default()
            })
        };
        let fields = self.fields_at(page, in_margin, None);
        fields.into_iter().filter_map(run).collect()
    }

    fn widget_place(&self, widget: &Dict) -> Option<Rect> {
        let place = self.numbers(widget.get("Rect")?)?;
        let &[x0, y0, x1, y1] = &place[..] else {
            return None;
        };
        let area = Rect::from_points(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
        let seen = area.width >= 0.1 && area.height >= 0.1;
        (seen && place.iter().all(|v| v.is_finite())).then_some(area)
    }

    /// Modified by DocTwill: ancestors contribute partial names in outermost-first order.
    /// A broken or cyclic ancestry cannot provide a reliable qualified name.
    fn field_name(&self, widget: &Dict) -> Option<String> {
        let mut parent = None;
        let mut parts = Vec::new();
        let mut bytes = 1024usize;
        for _ in 0..=10 {
            let field = match parent.as_deref() {
                Some(object) => Object::as_dict(object)?,
                None => widget,
            };
            if let Some(name) = field.get("T") {
                let name = self.held(name).ok()?;
                bytes = bytes.checked_sub(name.as_string()?.len())?;
                let text = Self::name_or_text(&name)?;
                if !text.trim().is_empty() {
                    parts.push(text);
                }
            }
            let Some(next) = field.get("Parent") else {
                parts.reverse();
                return (!parts.is_empty()).then(|| parts.join("."));
            };
            parent = Some(self.shared_object(next.as_reference()?).ok()?);
        }
        None
    }

    /// Keep the answers while reading their appearances. Drawing them a
    /// second time is expensive, especially for forms with many text boxes.
    fn page_fields(&self, page: usize) -> Vec<Field> {
        let mut named = NamedFields::new();
        let mut room = Some(256_usize << 10);
        let mut keep = |name: String, value: Option<&str>| {
            let size =
                size_of::<(String, Option<String>)>() + name.len() + value.map_or(0, str::len);
            room = room.and_then(|bytes| bytes.checked_sub(size));
            if room.is_some() {
                named.push((name, value.map(str::to_owned)));
            }
            room.is_some()
        };
        let fields = self.fields_at(page, |_| true, Some(&mut keep));
        if room.is_some() && !named.is_empty() {
            self.named_fields
                .lock_or_recover()
                .insert(page, std::sync::Arc::new(named));
        }
        fields
    }

    /// Visit the names and displayed answers of visible widgets. A large or
    /// evicted page goes through the same visibility and appearance checks.
    pub fn visible_fields(&self, page: usize, mut visit: impl FnMut(&str, Option<&str>) -> bool) {
        if self.without_fields.lock_or_recover().contains(&page) {
            return;
        }
        let cached = self.named_fields.lock_or_recover().get(&page).cloned();
        if let Some(named) = cached {
            for (name, value) in named.iter() {
                if !visit(name, value.as_deref()) {
                    break;
                }
            }
        } else {
            self.fields_at(page, |_| true, Some(&mut |name, value| visit(&name, value)));
        }
    }

    /// Publish only the projection that the reader uses for the page, never
    /// a raw stored answer, a choice's export code or a password.
    fn visible_answer<'a>(&self, widget: &Dict, shows: Option<&'a Shows>) -> Option<&'a str> {
        let kind = self.resolve_inherited_field_object(widget, "FT");
        let kind = kind.as_ref().and_then(Object::as_name);
        if !matches!(kind, Some("Tx" | "Ch" | "Btn")) {
            return None;
        }
        if kind == Some("Tx") {
            let flags = self.at_field_entry(widget, "Ff", Object::as_integer);
            if flags.flatten().unwrap_or(0) as u32 & field_flags::PASSWORD != 0 {
                return None;
            }
        }
        match shows? {
            Shows::Button(true) => Some("☒"),
            Shows::Button(false) => Some("☐"),
            Shows::Words(words) | Shows::Caption(words) => Some(words.text.as_str()),
        }
    }

    /// The fields that a viewer shows on a page at the places asked for, with what they show.
    fn fields_at(
        &self,
        page: usize,
        wanted: impl Fn(&Rect) -> bool,
        mut record: Option<Observe<'_>>,
    ) -> Vec<Field> {
        if self.without_fields.lock_or_recover().contains(&page) {
            return Vec::new();
        }
        let entries = self.page(page).ok();
        let notes = entries
            .as_deref()
            .and_then(|page| self.resolve_object(page.as_dict()?.get("Annots")?).ok());
        let notes = notes.as_ref().and_then(Object::as_array);
        let (mut stale, mut any, mut looks, mut hidden) = (None, false, MAX_LOOKS, 0);
        let bounds = std::cell::LazyCell::new(|| self.get_page_visible_box(page).ok());
        let read = |(number, note): (usize, &Object)| -> Option<Vec<Field>> {
            let id = note.as_reference();
            let note = self.resolve_object(note).ok()?;
            let widget = note.as_dict()?;
            let kind = widget.get("Subtype")?.as_name()?;
            let typed = kind.eq_ignore_ascii_case("freetext");
            if !typed && !kind.eq_ignore_ascii_case("widget") {
                return None;
            }
            any = true;
            if self.annotation_is_hidden(widget) {
                hidden += usize::from(!typed && hidden < MAX_FIELDS && self.is_filled(widget));
                return None;
            }
            let place = self.widget_place(widget)?;
            if !wanted(&place) {
                return None;
            }
            if typed {
                let words = self.typed(page, widget, &place, &mut looks, &mut hidden);
                let words = words.into_iter();
                let field = |(place, words)| Field {
                    place,
                    answer: false,
                    content: None,
                    shows: Shows::Words(words),
                    note: Some(number),
                };
                return Some(words.map(field).collect());
            }
            let stale = *stale.get_or_insert_with(|| self.looks_are_stale());
            let shows = self.shows(page, widget, &place, stale, &mut looks, &mut hidden);
            if record.is_some() && number < MAX_FIELDS {
                let on_page = bounds.is_some_and(|(x0, y0, x1, y1)| {
                    place.x < x0.max(x1)
                        && place.right() > x0.min(x1)
                        && place.y < y0.max(y1)
                        && place.y + place.height > y0.min(y1)
                });
                if on_page {
                    if let (Some(visit), Some(name)) = (record.as_mut(), self.field_name(widget)) {
                        if !visit(name, self.visible_answer(widget, shows.as_ref())) {
                            record = None;
                        }
                    }
                }
            }
            let shows = shows?;
            Some(vec![Field {
                answer: matches!(shows, Shows::Words(_)) && self.independent(widget),
                shows,
                content: id.and_then(field_content),
                place,
                note: None,
            }])
        };
        let notes = notes.into_iter().flatten().enumerate();
        let fields = notes.filter_map(read).flatten().take(MAX_FIELDS).collect();
        if !any {
            self.without_fields.lock_or_recover().insert(page);
        }
        if hidden > 0 {
            // Not every call asks for all of them.
            let mut pages = self.hidden_fields.lock_or_recover();
            let known = pages.entry(page).or_default();
            *known = hidden.max(*known);
        }
        fields
    }

    /// How many fields of a page hold a value or a tick that a viewer does not show, and how many
    /// typed notes a text. They are known once the page is read.
    pub fn hidden_fields(&self, page: usize) -> usize {
        let hidden = [&self.hidden_fields, &self.hidden_notes];
        let hidden = hidden.map(|pages| pages.lock_or_recover().get(&page).copied());
        hidden.into_iter().flatten().sum()
    }

    /// Whether somebody wrote something into a field, chose an entry of it or ticked it.
    pub(crate) fn is_filled(&self, widget: &Dict) -> bool {
        let entry = |key| self.resolve_inherited_field_object(widget, key);
        match entry("FT").as_ref().and_then(Object::as_name) {
            Some("Btn") => self.has_states(widget) && self.button_is_chosen(widget),
            Some("Sig") => false,
            _ => entry("V").is_some_and(|value| match value {
                Object::Array(chosen) => !chosen.is_empty(),
                value => Self::name_or_text(&value).is_some_and(|text| !text.trim().is_empty()),
            }),
        }
    }

    /// Whether the catalog of the file has a form.
    pub(crate) fn has_form(&self) -> bool {
        *self.has_form.get_or_init(|| {
            let catalog = self.catalog().ok();
            let entries = catalog.as_ref().and_then(Object::as_dict);
            entries.is_some_and(|entries| entries.contains_key("AcroForm"))
        })
    }

    fn numbers(&self, list: &Object) -> Option<Vec<f32>> {
        let list = self.resolve_object(list).ok()?;
        let value = |part: &Object| match self.resolve_object(part).ok()? {
            Object::Integer(v) => Some(v as f32),
            Object::Real(v) => Some(v as f32),
            _ => None,
        };
        list.as_array()?.iter().map(value).collect()
    }

    /// Whether a viewer makes the appearances of the fields anew from their values.
    pub(crate) fn looks_are_stale(&self) -> bool {
        let entry = |dict: &Object, key: &str| self.resolve_object(dict.as_dict()?.get(key)?).ok();
        let form = self
            .catalog()
            .ok()
            .and_then(|root| entry(&root, "AcroForm"));
        let need = form.and_then(|form| entry(&form, "NeedAppearances"));
        matches!(need, Some(Object::Boolean(true)))
    }

    /// What a field shows. `looks` is what is left to read of the appearances, the long texts and the
    /// lists of choices of the page.
    fn shows(
        &self,
        page: usize,
        widget: &Dict,
        place: &Rect,
        stale: bool,
        looks: &mut usize,
        hidden: &mut usize,
    ) -> Option<Shows> {
        let entry = |key| self.resolve_inherited_field_object(widget, key);
        let kind = entry("FT");
        let kind = kind.as_ref().and_then(Object::as_name);
        let flags = entry("Ff").and_then(|flags| flags.as_integer());
        let flags = flags.unwrap_or(0) as u32;
        let value = match kind {
            Some("Tx") if flags & field_flags::PASSWORD != 0 => Some("********".to_owned()),
            Some("Btn") if flags & field_flags::PUSH_BUTTON == 0 && self.has_states(widget) => {
                return Some(Shows::Button(self.button_is_chosen(widget)));
            }
            Some("Btn") => (|| {
                let look = self.resolve_object(widget.get("MK")?).ok()?;
                Self::name_or_text(&self.resolve_object(look.as_dict()?.get("CA")?).ok()?)
            })(),
            Some("Ch") => self.extract_choice_display_text(widget, looks),
            Some("Sig") => None,
            _ => {
                // Thousands of fields can share one long text.
                let text = |value: &Object| {
                    let length = value.as_string().map_or(0, <[u8]>::len);
                    *looks = looks.checked_sub(length)?;
                    Self::name_or_text(value)
                };
                self.at_field_entry(widget, "V", text).flatten()
            }
        };
        let value = value.filter(|value| !value.trim().is_empty());
        let mut lines = self.painted_lines(page, widget, place, looks);
        // A viewer paints the look that the file has, and this one says nothing of the value.
        let given = value.is_some() && matches!(kind, Some("Tx" | "Ch"));
        if given && lines.is_empty() && !stale && self.is_blank(page, widget, place, looks) {
            *hidden += usize::from(*hidden < MAX_FIELDS);
            return None;
        }
        // The list of a choice shows entries that are not chosen, and a password no letters. The
        // letters of a word with a cell for each stand too far apart to be read as one.
        let own = field_flags::PASSWORD | field_flags::COMB;
        let own = kind == Some("Ch") && flags & field_flags::COMBO == 0
            || kind == Some("Tx") && flags & own != 0;
        if stale && value.is_none() && matches!(kind, Some("Tx" | "Ch")) {
            lines.clear();
        }
        if let Some(value) = &value {
            let seen = !lines.is_empty() && !own;
            let seen = seen.then(|| take_value(&mut lines, value));
            if !matches!(seen, Some(Match::Same)) && (stale || seen != Some(Match::Other)) {
                lines.clear();
            }
        }
        let words = look::in_one_piece(lines).or_else(|| {
            // A field for a long text can hold more than it shows.
            let text = Self::truncate_to_widget_capacity(value?.trim().to_owned(), place);
            let style = entry("DA").and_then(|style| Self::name_or_text(&style));
            let size = style.map(|style| Self::parse_font_size_from_da(&style));
            let size = size.filter(|size| *size > 0.0);
            let from_top = kind == Some("Tx") && flags & field_flags::MULTILINE != 0;
            Some(written(&text, place, size, from_top))
        })?;
        let mut letters = words.text.chars();
        let sign = letters.next().filter(|_| letters.next().is_none());
        Some(match (kind, sign) {
            (Some("Btn"), Some(sign))
                if flags & field_flags::PUSH_BUTTON == 0 && (is_box(sign) || is_tick(sign)) =>
            {
                Shows::Button(is_tick(sign))
            }
            (Some("Btn"), _) => Shows::Caption(words),
            _ => Shows::Words(words),
        })
    }

    /// Whether a button has a look for each state. One look for all of them shows none.
    fn has_states(&self, button: &Dict) -> bool {
        let one = |looks: &Object| matches!(looks, Object::Stream { .. });
        !self.at_looks(button, one).unwrap_or(false)
    }

    /// Look at the normal appearances of a field (ISO 32000-1, 12.5.5), of which it can have one for each
    /// of many states.
    fn at_looks<T>(&self, field: &Dict, look: impl FnOnce(&Object) -> T) -> Option<T> {
        let looks = self.held(field.get("AP")?).ok()?;
        let normal = self.held(looks.as_dict()?.get("N")?).ok()?;
        Some(look(&normal))
    }

    /// Whether a viewer shows this check box or radio button as chosen.
    ///
    /// All buttons of a group share the value of their field, so it does not tell which one is
    /// chosen. Each button names the state that is painted for it in `AS`, one of the appearances
    /// in its `AP` (ISO 32000-1, 12.5.5 and 12.7.4.2.3). One without a state of its own is chosen
    /// if the value of the field names an appearance of it.
    pub(crate) fn button_is_chosen(&self, button: &Dict) -> bool {
        let read = |entry: &Object| self.resolve_object(entry).ok();
        let own = |key: &str| Self::name_or_text(&read(button.get(key)?)?);
        let inherited = || Self::name_or_text(&self.resolve_inherited_field_object(button, "V")?);
        let state = own("AS").or_else(|| own("V"));
        let alone = state.is_some() || self.has_one_widget(button);
        let Some(state) = state.or_else(inherited) else {
            return false;
        };
        if state.is_empty() || state.eq_ignore_ascii_case("off") {
            return false;
        }
        // Of a state without an appearance nothing is painted.
        let painted = |looks: &Object| {
            let own = matches!(looks, Object::Dictionary(_)).then(|| looks.as_dict()?.get(&state));
            own.map(|look| {
                look.and_then(|look| self.held(look).ok())
                    .is_some_and(|look| matches!(*look, Object::Stream { .. }))
            })
        };
        self.at_looks(button, painted).flatten().unwrap_or(alone)
    }

    /// Whether no other button belongs to the field of this one.
    fn has_one_widget(&self, button: &Dict) -> bool {
        let kids = || {
            let field = self.held(button.get("Parent")?).ok()?;
            let kids = self.held(field.as_dict()?.get("Kids")?).ok()?;
            kids.as_array().map(Vec::len)
        };
        kids().is_none_or(|kids| kids < 2)
    }
}

/// The words of a field that has no look, in its middle or from its top on.
fn written(text: &str, place: &Rect, size: Option<f32>, from_top: bool) -> Words {
    let size = size.unwrap_or((0.7 * place.height).min(12.0));
    let size = size.clamp(4.0, 24.0);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let long = text.chars().count() as f32 * 0.5 * size > place.width;
    let middle = if from_top || long {
        place.y + place.height - 0.7 * size.min(place.height)
    } else {
        place.y + place.height / 2.0
    };
    Words {
        text,
        middle,
        size,
        last: middle,
        across: None,
        painted: false,
        turned: None,
    }
}

/// Put the runs of the fields among those of the page, each where the page itself would have
/// painted it: before or after the words beside it, and else at the end.
fn insert(spans: &mut Vec<TextSpan>, runs: Vec<Placed>) {
    let mut keys: Vec<usize> = spans.iter().map(|s| 3 * s.sequence + 1).collect();
    let mut places: Vec<usize> = (0..spans.len()).map(|i| 3 * i + 1).collect();
    for (_, beside) in &runs {
        let at = |n: usize, follows: bool| 3 * n + if follows { 0 } else { 2 };
        keys.push(beside.map_or(usize::MAX, |(i, follows)| at(spans[i].sequence, follows)));
        places.push(beside.map_or(usize::MAX, |(i, follows)| at(i, follows)));
    }
    spans.extend(runs.into_iter().map(|(run, _)| run));
    renumber(spans, keys);
    let mut all: Vec<_> = places.into_iter().zip(std::mem::take(spans)).collect();
    all.sort_by_key(|(place, _)| *place);
    spans.extend(all.into_iter().map(|(_, run)| run));
}

/// Number the runs of a page anew, in the order of the keys given for them.
fn renumber(spans: &mut [TextSpan], keys: Vec<usize>) {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by_key(|&i| keys[i]);
    for (n, i) in order.into_iter().enumerate() {
        spans[i].sequence = n;
    }
}
