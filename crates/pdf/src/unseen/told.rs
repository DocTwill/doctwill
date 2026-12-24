//! Text that a page draws as pictures and tells in its tags.
//!
//! A program that may not embed a font can draw each piece of a line as a
//! picture: one colour, behind a mask that has the shape of the letters. The
//! structure element of the picture then holds its text (ISO 32000-1, 14.9.4).
//! Such a text is read if the mask shows as many shapes as the text has letters
//! and if letters painted there in the same colour would show. It is written over
//! the picture in the way of a text layer, so that every reader of the page finds
//! it.
use super::{
    cells, entry, name, near, on, Area, Blend, Colour, Drawn, Frame, Grid, Ink, Paint, Picture,
    Pixels, Run, Scope, Sequence, Source, State, Walk, ROOM as MEMORY,
};
use crate::content::graphics_state::Matrix;
use crate::document::PdfDocument;
use crate::extractors::images::colours;
use crate::object::{Object, ObjectRef};
use crate::structure::McidScope;
use crate::text::bidi::rtl_letter;
use crate::text::rtl_detector::is_right_joining_arabic;
use image::GrayImage;
use memchr::memmem;
use std::fmt::Write;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use unicode_normalization::char::is_combining_mark;

/// The font in which the texts of pictures are written.
pub const TOLD_FONT: &str = "Told";
/// The size of the letters and the height of their line, where a picture is as
/// high as a line of text.
const SIZE: f32 = 0.83;
const LINE: f32 = 0.21;
/// The width of each letter. The font of the reader has the same.
const WIDE: f32 = 0.5;
/// The room that a picture may have for each letter of its text, where 1 is a
/// letter of usual width. A single letter can stand in a picture much wider
/// than itself, and Arabic letters need little room. Of 28,351 such pictures in
/// public files each has between 0.15 and 3.2. The description of a drawing is
/// longer than that.
const ROOM: std::ops::RangeInclusive<f32> = 0.125..=4.0;
/// A mask is looked at in so many rows of pixels at most, each an eighth of a point
/// in a line of usual size. Finer lines are too faint to be read.
const ROWS: f32 = 96.0;
/// A mask with more pieces of shapes than this shows no letters: a line of text has
/// some ten thousand.
const PIECES: usize = 1 << 20;
/// The part of a picture's height that a letter has at least. Dots, dashes and
/// commas are lower. Arabic letters without a stem can be half as high as others.
const HIGH: [f32; 2] = [0.1, 0.2];
/// How many shapes a mask must show for three letters: some letters touch, and those
/// of Hindi are joined. Nearly all of the same pictures show one shape or more for
/// each letter, and in Arabic one for each piece of a word that hangs together.
const SHAPES: usize = 2;
const JOINED: usize = 1;
/// The pixels of the masks that are looked at in a document. Each page has the same share
/// of them, as pages are read side by side, between a least and a most. The public file
/// that needs most has 2,500 million, and the largest page 78 million.
const PIXELS: u64 = 1 << 33;
const SHARE: [u64; 2] = [1 << 22, 1 << 27];

/// The pixels of masks that a page of a document with so many pages may look at.
pub(super) fn share(pages: usize) -> usize {
    (PIXELS / pages.max(1) as u64).clamp(SHARE[0], SHARE[1]) as usize
}

/// A picture that can show letters.
#[derive(Clone, Copy)]
pub(super) struct Stencil {
    colour: Colour,
    mask: ObjectRef,
    /// The pixels of its mask from side to side and from top to bottom.
    count: [f32; 2],
}

/// The shapes that a mask shows: all, those as high as a letter of Arabic, and those
/// as high as other letters. And where the first and the last of them lie from side to
/// side, where 1 is its width.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Shapes {
    count: [usize; 3],
    ink: [f32; 2],
}

/// Such a picture at a place of the page.
pub(super) struct Told {
    /// A picture whose tag tells nothing. It may be none that can show letters.
    other: Option<ObjectRef>,
    /// Behind the operator that draws it.
    at: usize,
    /// From its unit square to the page.
    matrix: Matrix,
    text: Arc<str>,
    /// Where its letters begin and end in the unit square.
    ink: [f32; 2],
    /// The run that was judged in its place. None where no text is told.
    run: Option<usize>,
    /// Whether its sequence shows letters as well, so that the text is not the picture's.
    mixed: bool,
    /// Whether the tag tells words that the picture does not show for certain.
    unread: bool,
    /// How many paints there were before it.
    paints: usize,
}

impl Stencil {
    /// None for a picture whose own pixels show something.
    fn new(doc: &PdfDocument, id: ObjectRef) -> Option<Self> {
        let picture = doc.load_object(id).ok()?;
        // A stencil has no colour of its own.
        let space = entry(doc, &picture, "ColorSpace").filter(|space| is_plain(doc, space));
        if space.is_none() || entry(doc, &picture, "ImageMask") == Some(Object::Boolean(true)) {
            return None;
        }
        let mask = picture.as_dict()?.get("SMask")?.as_reference()?;
        let count = Pixels::new(doc, doc.load_object(mask).ok()?.as_dict()?).count?;
        let count = Some(count).filter(|count| count.iter().all(|count| *count >= 1.0))?;
        let shown = colours(doc, id, [u32::MAX; 2], MEMORY).ok()?;
        let shown = shown.whole(doc)?.into_rgb8();
        let exact = |pixel: [u8; 3]| pixel.map(|part| f32::from(part) / 255.0);
        let (pixels, _) = shown.as_raw().as_chunks::<3>();
        let first = *pixels.first()?;
        let colour = exact(first);
        let is_like = |pixel: &[u8; 3]| *pixel == first || near(colour, exact(*pixel));
        pixels.iter().all(is_like).then_some(Self {
            colour,
            mask,
            count,
        })
    }
}

/// Whether each program shows the same colours for a colour space.
fn is_plain(doc: &PdfDocument, space: &Object) -> bool {
    let device = |space: &Object| matches!(space.as_name(), Some("DeviceRGB" | "DeviceGray"));
    device(space)
        || space.as_array().is_some_and(|parts| {
            let base = parts.get(1).and_then(|base| doc.resolve_object(base).ok());
            let indexed = parts.first().and_then(Object::as_name) == Some("Indexed");
            indexed && base.is_some_and(|base| device(&base))
        })
}

/// Whether a sign can be smaller than a letter, such as a dot or a dash, or a blank.
fn is_small(c: char) -> bool {
    !c.is_alphanumeric() && !"#$%&@".contains(c)
}

/// Whether the letters of a script are joined to each other, all or many.
fn joins(c: char) -> bool {
    matches!(c, '\u{600}'..='\u{109f}' | '\u{1800}'..='\u{18af}' | '\u{fb50}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}')
}

/// Whether a letter of the Arabic script can hang together with one beside it.
fn is_arabic(c: char) -> bool {
    matches!(
        c,
        '\u{620}'
            | '\u{622}'..='\u{63f}'
            | '\u{641}'..='\u{64a}'
            | '\u{66e}'..='\u{6d3}'
            | '\u{6d5}'
            | '\u{6ee}'
            | '\u{6ef}'
            | '\u{6fa}'..='\u{6ff}'
            | '\u{750}'..='\u{77f}'
            | '\u{8a0}'..='\u{8c9}'
    )
}

/// Whether a picture can show a text.
///
/// An Arabic letter hangs together with the next one, unless it is one of those that
/// never do.
fn can_show(text: &str, [all, low, high]: [usize; 3]) -> bool {
    let (mut shapes, mut arabic, mut joined) = (0, false, false);
    for c in text.chars().filter(|c| !is_combining_mark(*c)) {
        let (longer, letter) = (c == '\u{640}', is_arabic(c));
        arabic |= letter || matches!(c, '\u{600}'..='\u{6ff}' | '\u{fb50}'..='\u{fefc}');
        shapes += if longer || is_small(c) || letter && joined {
            0
        } else if joins(c) && !letter && !c.is_numeric() {
            JOINED
        } else {
            SHAPES
        };
        joined = longer || letter && !is_right_joining_arabic(c.into());
    }
    all > 0 && shapes <= 3 * if arabic { low } else { high }
}

/// Shapes that are found from the top to the bottom, each by the first piece of it.
#[derive(Default)]
struct Pieces {
    /// Another piece of the same shape, or itself. The first row of each and the one
    /// behind its last.
    pieces: Vec<(usize, usize, usize)>,
}

impl Pieces {
    fn first(&mut self, mut piece: usize) -> usize {
        while self.pieces[piece].0 != piece {
            let next = self.pieces[self.pieces[piece].0].0;
            self.pieces[piece].0 = next;
            piece = next;
        }
        piece
    }

    fn join(&mut self, one: usize, other: usize) {
        let (one, other) = (self.first(one), self.first(other));
        let (_, top, end) = self.pieces[other];
        self.pieces[other].0 = one;
        let first = &mut self.pieces[one];
        (first.1, first.2) = (first.1.min(top), first.2.max(end));
    }
}

/// The separate shapes that a mask shows at half opacity or more. Pixels that touch at
/// a corner belong together.
fn shapes(mask: &GrayImage) -> Shapes {
    let mut found = Pieces::default();
    // The pixels from one to another that hang together in the row above and in this
    // one, and their piece.
    let mut above: Vec<(usize, usize, usize)> = Vec::new();
    let mut runs = Vec::new();
    let wide = mask.width() as usize;
    let mut ink = [wide, 0];
    for (y, row) in mask.as_raw().chunks_exact(wide.max(1)).enumerate() {
        let mut from = 0;
        while let Some(clear) = row[from..].iter().position(|opacity| *opacity > 127) {
            let start = from + clear;
            let drawn = row[start..].iter().position(|opacity| *opacity < 128);
            from = drawn.map_or(wide, |drawn| start + drawn);
            runs.push((start, from, 0));
            ink = [ink[0].min(start), ink[1].max(from)];
            if found.pieces.len() + runs.len() > PIECES {
                return Shapes::default();
            }
        }
        let mut first = 0;
        for (start, end, piece) in &mut runs {
            *piece = found.pieces.len();
            found.pieces.push((*piece, y, y + 1));
            first += above[first..]
                .iter()
                .take_while(|run| run.1 < *start)
                .count();
            for run in above[first..].iter().take_while(|run| run.0 <= *end) {
                found.join(run.2, *piece);
            }
        }
        std::mem::swap(&mut above, &mut runs);
        runs.clear();
    }
    let pieces = found.pieces.iter().enumerate();
    let whole = pieces.filter(|(n, piece)| piece.0 == *n);
    let mut count = [0; 3];
    for (_, (_, top, end)) in whole {
        count[0] += 1;
        for (count, part) in count[1..].iter_mut().zip(HIGH) {
            *count += usize::from((end - top) as f32 >= part * mask.height() as f32);
        }
    }
    let ink = ink.map(|place| place as f32 / wide.max(1) as f32);
    Shapes { count, ink }
}

/// Letters of the page are looked for in so many parts of a picture from side to side, in
/// the middle of its height. A letter as large as those of a text lies in so many cells at
/// most.
const PARTS: usize = 8;
const BAND: [f32; 2] = [0.3, 0.7];
const MIDDLE: [f32; 2] = [0.25, 0.75];
const CELLS: usize = 16;

/// The ems between the pictures of two words. Pictures of one word touch, and in public
/// files those of two words stand 0.2 apart or more.
const APART: std::ops::RangeInclusive<f32> = 0.1..=1.0;

/// How many letters of usual width have room where a text stands.
fn room(text: &str) -> f32 {
    let blank = |c| matches!(c, ' ' | '\u{a0}');
    text.chars().map(|c| if blank(c) { 0.5 } else { 1.0 }).sum()
}

impl Told {
    /// Where another picture begins, in the unit square of this one, if both
    /// are in one line.
    fn beside(&self, other: &Self) -> Option<f32> {
        let m = &self.matrix;
        let (x, y) = (other.matrix.e - m.e, other.matrix.f - m.f);
        let size = m.a * m.d - m.b * m.c;
        let up = (m.a * y - m.b * x) / size;
        (up.abs() < 0.3).then_some((m.d * x - m.c * y) / size)
    }

    fn count(&self) -> f32 {
        self.text.chars().count() as f32
    }

    /// Where the text ends in the unit square if the margin behind it is as wide as
    /// one of its letters.
    fn end(&self) -> f32 {
        self.count() / (self.count() + 1.0)
    }

    /// Commands that write letters over a part of the picture. A blank is half as wide
    /// as a letter, by the font or else by the space between words.
    fn write(
        &self,
        font: &str,
        mode: u8,
        (codes, room): (&str, f32),
        [from, to]: [f32; 2],
    ) -> String {
        let wide = wide(&self.matrix);
        let stretch = 100.0 * (to - from) / (room * WIDE * wide);
        let less = WIDE / 2.0;
        format!(
            "BT /{font} 1 Tf {mode} Tr 0 Tc -{less} Tw 0 Ts {stretch} Tz \
             {wide} 0 0 {SIZE} {from} {LINE} Tm {codes} Tj ET"
        )
    }

    /// The room behind this picture where its text is the end of a word and no tag tells
    /// the blank before the next picture. `end` is where the room of the text ends.
    fn gap(&self, end: f32, next: &Self) -> Option<[f32; 2]> {
        let begin = self.beside(next)?;
        let blank = self.text.ends_with(char::is_whitespace);
        let blank = blank || next.text.starts_with(char::is_whitespace);
        let apart = APART.contains(&((begin - end) / wide(&self.matrix)));
        (apart && !blank).then_some([end, begin])
    }

    /// The same for its text and a blank `behind` it. In a line that runs to the left the
    /// places alone tell the blanks between words.
    fn layer(&self, font: &str, end: f32, turned: bool, behind: &str) -> String {
        let step = end / room(&self.text);
        let (text, from) = if turned {
            let text = self.text.trim_end();
            let from = room(&self.text) - room(text);
            (text.trim_start().to_owned(), from * step)
        } else {
            (format!("{}{behind}", self.text), 0.0)
        };
        let mut codes = "<".to_owned();
        for unit in text.encode_utf16() {
            let _ = write!(codes, "{unit:04X}");
        }
        codes.push('>');
        let own = room(&text);
        let place = [from, from + own * step];
        format!("q {} Q", self.write(font, 3, (&codes, own), place))
    }
}

/// How wide an upright letter as wide as high is in the unit square.
fn wide(matrix: &Matrix) -> f32 {
    SIZE * matrix.c.hypot(matrix.d) / matrix.a.hypot(matrix.b)
}

/// The number of a marked sequence, by the operands that open it.
fn number_of(doc: &PdfDocument, scope: &Scope, operands: &[u8]) -> Option<u32> {
    let Some(at) = memmem::find(operands, b"/MCID") else {
        return scope.property(doc, operands).id?.try_into().ok();
    };
    let digits = operands[at + 5..].trim_ascii_start();
    let length = digits.iter().take_while(|b| b.is_ascii_digit()).count();
    std::str::from_utf8(&digits[..length]).ok()?.parse().ok()
}

impl Walk<'_> {
    /// A text layer may be paired with a picture of one colour. In this case
    /// the soft mask, not the colour samples, draws the letters. Only accept
    /// a whole line whose position, extent and number of letters agree with
    /// the ink. The ordinary checks for clipping and hidden layers still apply.
    /// A page with such a line tells of the masks beside it that it does not read.
    pub(super) fn masked_letters(&mut self, scanned: &mut [Option<Vec<bool>>]) {
        if !self.pictured {
            return;
        }
        let mut lines = std::collections::BTreeMap::<usize, Vec<usize>>::new();
        for (index, (run, found)) in self.runs.iter().zip(scanned.iter()).enumerate() {
            if !found.as_ref().is_some_and(|read| !read.contains(&true))
                || run.frame != 0
                || run.points.is_some()
                || run.core.size() <= 0.0
            {
                continue;
            }
            let ground = self.ground(&run.core);
            let Some((turn, top)) = ground.0.first() else {
                continue;
            };
            let paint = top.paint();
            let Some(picture) = &paint.picture else {
                continue;
            };
            let Source::Object(id) = picture.source else {
                continue;
            };
            let m = picture.place;
            // The advance of the last letter includes its side bearing. Allow
            // its very edge outside the picture, but not a whole glyph.
            let Area([left, bottom, right, top]) = run.core;
            let inset = (0.1 * run.size()).min((right - left) * 0.2);
            let inside = Area([left + inset, bottom, right - inset, top]);
            if paint.covers(&inside)
                && paint.mark.alone().is_some()
                && m.b == 0.0
                && m.c == 0.0
                && m.a > 0.0
                && (1.0..=1.5).contains(&(m.d / run.size()))
                && self.doc.is_small_masked_picture(id)
            {
                lines.entry(turn / 2).or_default().push(index);
            }
        }
        let mut reads = false;
        'lines: for (index, runs) in lines {
            let Some(Picture {
                source: Source::Object(id),
                place: m,
                ..
            }) = self.paints[index].picture.clone()
            else {
                continue;
            };
            let Some(stencil) = self.stencil(id) else {
                continue;
            };
            let Some(shown) = self.shapes(stencil, &m) else {
                continue;
            };
            let mut extent = Area::NONE;
            let mut text = String::new();
            for &i in &runs {
                let Some(letters) = self.glyphs(&self.runs[i..=i]) else {
                    break 'lines;
                };
                text += &letters.text;
                extent = extent.join(&self.runs[i].core);
            }
            let [start, end] = shown.ink.map(|x| m.e + x * m.a);
            let [left, _, right, _] = extent.0;
            // The fallback font of the text layer can be narrower than
            // the printed font. Require matching starts and enough ink
            // for the whole text, without accepting a dense texture.
            if !can_show(&text, shown.count)
                || shown.count[2] < 2
                || shown.count[2] > 2 * text.chars().count()
                || (start - left).abs() > m.d * WIDE
                || right > end + m.d * WIDE
                || end - start > 2.0 * (right - left)
            {
                continue;
            }
            // The top paint must be the picture alone, on a known
            // contrasting background. A later cover invalidates the match.
            let ground = self.ground(&extent);
            if ground.0.first().is_none_or(|(turn, _)| *turn / 2 != index) {
                continue;
            }
            let background = match ground.paints().nth(1) {
                None => super::WHITE,
                Some(paint) => {
                    let Some(colour) = paint.opaque().filter(|_| paint.covers(&extent)) else {
                        continue;
                    };
                    colour
                }
            };
            if !near(stencil.colour, background) && self.may(0) {
                reads = true;
                for i in runs {
                    if let Some(read) = &mut scanned[i] {
                        read.fill(true);
                    }
                }
            }
        }
        let unread = |(run, found): (&Run, &Option<Vec<bool>>)| {
            found.as_ref().is_some_and(|read| !read.contains(&true))
                && self.is_below_a_mask(run)
                && self.says(run)
        };
        if reads && self.runs.iter().zip(scanned.iter()).any(unread) {
            self.untold.set(true);
        }
    }

    /// Whether the last thing painted over a run is a picture with a soft mask.
    fn is_below_a_mask(&self, run: &Run) -> bool {
        let ground = self.ground(&run.core);
        let top = ground
            .0
            .first()
            .and_then(|(_, top)| top.paint().picture.as_ref());
        top.is_some_and(|picture| match picture.source {
            Source::Object(id) => self.doc.is_small_masked_picture(id),
            Source::Inline(..) | Source::Mask => false,
        })
    }

    /// Judge the text that the tags tell for a picture of the page.
    pub(super) fn tell(
        &mut self,
        state: &State,
        sequences: &mut [Sequence],
        operands: Range<usize>,
        at: usize,
    ) {
        let doc = self.doc;
        let content = Arc::clone(&self.frames[0].content);
        let scope = Rc::clone(&self.frames[0].scope);
        let id = name(&content[operands]).and_then(|name| scope.drawn(doc, &name));
        let Some(id) = id.filter(|id| doc.is_small_masked_picture(*id)) else {
            return;
        };
        let mut told = Told {
            other: None,
            at,
            matrix: state.matrix,
            text: "".into(),
            ink: [0.0; 2],
            run: None,
            mixed: false,
            unread: false,
            paints: self.paints.len(),
        };
        // The innermost sequence that has a number. The tags are asked before the picture is
        // unpacked: most of them tell nothing.
        let mut open = sequences.iter_mut().rev().take_while(|_| self.may(1));
        let open = open.find_map(|sequence| {
            let operands = &content[sequence.operands.clone()];
            let number = sequence.number;
            let number = number.unwrap_or_else(|| number_of(doc, &scope, operands));
            sequence.number = Some(number);
            number.map(|number| (sequence, number))
        });
        // An element can have several pictures. Its text is given once.
        let new = |text: &Arc<str>| {
            let last = self.given.as_ref();
            last.is_none_or(|last| !Arc::ptr_eq(last, text))
        };
        let open = open.and_then(|(sequence, number)| Some((sequence, self.tag(number)?)));
        let open = open.filter(|(_, text)| new(text));
        match open {
            None => told.other = Some(id),
            Some((sequence, text)) => {
                let Some(stencil) = self.stencil(id) else {
                    return;
                };
                // The end of a paragraph is told as a control character, and a sign of
                // private use has no meaning without its font.
                let private = |c| matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{fffd}');
                let words = text.trim_end_matches(char::is_control);
                told.text = words.replace(private, "").into();
                sequence.told.get_or_insert((self.told.len(), self.judged));
                if let Some(ink) = self.can_tell(state, stencil, id, &told.text) {
                    told.ink = ink;
                    told.run = self.judge(state, stencil.colour, &told);
                    if told.run.is_some() {
                        self.given = Some(text);
                        self.judged += 1;
                    }
                } else {
                    told.unread = told.text.contains(char::is_alphanumeric);
                }
            }
        }
        self.told.push(told);
    }

    fn stencil(&mut self, id: ObjectRef) -> Option<Stencil> {
        let known = self.stencils.entry(id);
        *known.or_insert_with(|| Stencil::new(self.doc, id))
    }

    /// What the tags tell for a marked sequence of the page.
    fn tag(&self, number: u32) -> Option<Arc<str>> {
        let tags = self.doc.actualtext_index()?;
        let text = tags
            .mcid_to_actual_text
            .get(&(McidScope::Page(self.index), number))?;
        Some(Arc::clone(text))
    }

    /// Where the letters of a picture lie from side to side, if it shows as many as a
    /// text has.
    fn can_tell(
        &mut self,
        state: &State,
        stencil: Stencil,
        id: ObjectRef,
        text: &str,
    ) -> Option<[f32; 2]> {
        let matrix = &state.matrix;
        let count = text.chars().count() as f32;
        let plain = |c: char| u32::from(c) < 0x10000 && !c.is_control();
        // The colour of a mix with the ground is not known.
        let can = state.blend == Blend::Normal
            && !state.around.mixed
            && matrix.a * matrix.d > matrix.b * matrix.c
            && ROOM.contains(&(count * WIDE * wide(matrix)))
            && text.chars().all(plain)
            && !text.trim().is_empty()
            && !(self.layers && self.is_absent(id));
        let shapes = can.then(|| self.shapes(stencil, matrix)).flatten()?;
        can_show(text, shapes.count).then_some(shapes.ink)
    }

    /// What a mask shows where it is drawn.
    fn shapes(&mut self, stencil: Stencil, matrix: &Matrix) -> Option<Shapes> {
        let Stencil { mask, count, .. } = stencil;
        let down = count[1].min(ROWS);
        let across = down * matrix.a.hypot(matrix.b) / matrix.c.hypot(matrix.d);
        let most = [across, down].map(|count| count.max(1.0) as u32);
        if let Some(known) = self.shapes.get(&(mask, most)) {
            return *known;
        }
        self.masks = self.masks.checked_sub((count[0] * count[1]) as usize)?;
        let look = colours(self.doc, mask, most, MEMORY).ok();
        let look = look.and_then(|look| look.whole(self.doc));
        let shown = look.map(|look| shapes(&look.into_luma8()));
        self.shapes.insert((mask, most), shown);
        shown
    }

    /// Paint the letters of a picture in its colour.
    fn judge(&mut self, state: &State, colour: Colour, told: &Told) -> Option<usize> {
        let letter = |c: char| if c.is_whitespace() { ' ' } else { 'x' };
        let letters = String::from_iter(told.text.chars().map(letter));
        let letters = (&format!("({letters})")[..], room(&letters));
        // The page may clip the margin away.
        let content = told.write("-", 0, letters, [0.0, told.end()]);
        let mut state = state.clone();
        state.fill = Ink::Colour(colour);
        // The picture's own mask takes the place of another one (11.6.5.2).
        state.mask = None;
        let (frame, run) = (self.frames.len(), self.runs.len());
        self.frames.push(Frame {
            content: Arc::new(content.into_bytes()),
            scope: Rc::default(),
            drawn: Drawn::Made,
        });
        let last = self.last.take();
        self.read(frame, state, 0);
        self.last = last;
        (self.runs.len() > run).then_some(run)
    }

    /// A sequence that shows letters as well is no picture of its text.
    pub(super) fn end_told(&mut self, sequence: &Sequence) {
        let Some((first, before)) = sequence.told else {
            return;
        };
        if self.runs.len() - sequence.runs > self.judged - before {
            // Sequences lie in each other, so that the ranges that remain do not meet.
            while self.mixed.pop_if(|mixed| mixed.start >= first).is_some() {}
            self.mixed.push(first..self.told.len());
        }
    }

    /// What to write behind the pictures whose text shows, and with which font.
    pub(super) fn written(
        &mut self,
        missing: &mut [Option<Vec<bool>>],
    ) -> Option<(String, Vec<(Range<usize>, Vec<u8>)>)> {
        for mixed in std::mem::take(&mut self.mixed) {
            for told in &mut self.told[mixed] {
                (told.mixed, told.unread) = (true, false);
            }
        }
        let tells = |told: &Told| told.run.is_some() || told.unread;
        if !self.told.iter().any(tells) {
            return None;
        }
        // The others count only beside these.
        let mut told = std::mem::take(&mut self.told);
        let mut shows = |id| self.stencil(id).is_some();
        told.retain(|told| told.other.is_none_or(&mut shows));
        self.told = told;
        let given = self.letters(missing);
        // Nothing is lost where the page has letters in the middle of such a picture.
        let mut unread = self.told.iter().filter(|told| told.unread);
        if unread.any(|told| 2 * self.covered(told, MIDDLE, &given) < PARTS) {
            self.untold.set(true);
        }
        let (mut found, font) = (Vec::new(), self.new_font());
        let ends = self.ends();
        let mut first = 0;
        for line in self.told.chunk_by(|told, next| told.beside(next).is_some()) {
            let letters = || line.iter().flat_map(|told| told.text.chars());
            let left = letters().filter(|c| rtl_letter(*c)).count();
            let turned = left > 0 && 2 * left > letters().filter(|c| c.is_alphabetic()).count();
            for (n, (told, end)) in line.iter().zip(&ends[first..]).enumerate() {
                // What does not show was never a text of the page.
                let shows = |run: &usize| missing[*run].take().is_none() && !told.mixed;
                let Some(run) = told.run.filter(shows) else {
                    continue;
                };
                // The picture is the shadow of letters that the page has, or a light
                // around them.
                if 2 * self.covered(told, told.ink, &given) >= PARTS {
                    continue;
                }
                if self.is_under(told, run) {
                    self.untold.set(true);
                } else {
                    let gap = line.get(n + 1).and_then(|next| told.gap(*end, next));
                    let blank = gap.is_some_and(|gap| self.covered(told, gap, &given) == 0);
                    let behind = if blank { " " } else { "" };
                    let text = told.layer(&font, *end, turned, behind);
                    found.push((told.at..told.at, text.into_bytes()));
                }
            }
            first += line.len();
        }
        (!found.is_empty()).then_some((font, found))
    }

    /// A name that the page has for no font.
    fn new_font(&self) -> String {
        let fonts = self.frames[0].scope.part(self.doc, "Font");
        let known = |name: &String| {
            fonts
                .as_dict()
                .is_some_and(|fonts| fonts.contains_key(name))
        };
        let mut names = (0..).map(|n: usize| format!("{TOLD_FONT}{n}"));
        names.find(|name| !known(name)).unwrap_or_default()
    }

    /// Where the text of each picture ends in its unit square.
    ///
    /// A picture has a margin behind its text, and there the next one begins.
    /// The margin is as wide as a letter of the text is on average, or wider by
    /// a blank that the tags do not tell. Where more pictures of a page say so, a
    /// text ends where the next one begins.
    fn ends(&self) -> Vec<f32> {
        let next = |index: usize| {
            let told = &self.told[index];
            let around = [index.wrapping_sub(1), index + 1].into_iter();
            let around = around.filter_map(|other| told.beside(self.told.get(other)?));
            let around = around.filter(|begin| (0.3..1.0).contains(begin));
            around.reduce(f32::min)
        };
        let next: Vec<_> = (0..self.told.len()).map(next).collect();
        let (mut one, mut more) = (0, 0);
        for (told, next) in self.told.iter().zip(&next) {
            let margin = next.map_or(0.0, |next| (1.0 - next) / next * told.count());
            one += usize::from((0.9..=1.1).contains(&margin));
            more += usize::from(margin > 1.1);
        }
        let told = self.told.iter().zip(next);
        let ends = told.map(|(told, next)| {
            let next = next.unwrap_or(1.0);
            if one >= more {
                told.end().min(next)
            } else {
                next
            }
        });
        ends.collect()
    }

    /// The letters that the page itself gives, by the places where they stand.
    fn letters(&self, missing: &[Option<Vec<bool>>]) -> (Grid, Vec<Area>) {
        let (mut grid, mut areas) = (Grid::default(), Vec::new());
        let mut judged = self.told.iter().filter_map(|told| told.run).peekable();
        for (index, run) in self.runs.iter().enumerate() {
            if judged.next_if_eq(&index).is_some() || !self.may(run.count) {
                continue;
            }
            let mut glyphs = 0..;
            run.kind.write(self.operands(run), |glyph| {
                let gone = missing[index].as_ref().zip(glyphs.next());
                if run.kind.blank(&glyph) || gone.is_some_and(|(gone, n)| gone[n]) {
                    return;
                }
                let area = Area::around(run.spots(&glyph));
                for (cell, _) in cells(self.page, area).take(CELLS) {
                    grid.add(cell, areas.len());
                }
                areas.push(area);
            });
        }
        (grid, areas)
    }

    /// How many parts of a picture letters of the page stand in, from one place in its unit
    /// square to another.
    fn covered(
        &self,
        told: &Told,
        [from, to]: [f32; 2],
        (grid, areas): &(Grid, Vec<Area>),
    ) -> usize {
        let covered = |part: &usize| {
            let x = from + (to - from) * (*part as f32 + 0.5) / PARTS as f32;
            let line = Area::around(BAND.map(|y| on(&told.matrix, [x, y])));
            cells(self.page, line).any(|(cell, _)| {
                let mut near = grid.at(cell).take_while(|_| self.may(1));
                near.any(|letter| areas[letter].meets(&line))
            })
        };
        (0..PARTS).filter(covered).count()
    }

    /// Whether something was painted over a picture whose colour the drawing does
    /// not tell: another picture, a shading or a pattern. Pictures of letters may
    /// touch each other.
    fn is_under(&self, told: &Told, run: usize) -> bool {
        let core = &self.runs[run].core;
        let letters = |picture: &Picture| match picture.source {
            Source::Object(id) => self.stencils.get(&id).is_some_and(Option::is_some),
            _ => false,
        };
        let covers = |paint: &Paint| {
            (paint.mark.ink == Ink::Unknown || paint.mark.partly)
                && !paint.picture.as_ref().is_some_and(letters)
                && paint.meets(core)
        };
        let mut places = cells(self.page, *core);
        places.any(|(cell, _)| {
            let later = self.painted.at(cell);
            let mut later = later.take_while(|index| *index >= told.paints && self.may(1));
            later.any(|index| covers(&self.paints[index]))
        }) || !self.may(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    /// A mask with eight by eight pixels for each sign.
    fn mask(rows: &[&str]) -> GrayImage {
        let sign = |x: u32, y: u32| rows[y as usize / 8].as_bytes()[x as usize / 8];
        GrayImage::from_fn(8 * rows[0].len() as u32, 8 * rows.len() as u32, |x, y| {
            Luma([match sign(x, y) {
                b'#' => 255,
                b'+' => 127,
                _ => 0,
            }])
        })
    }

    #[test]
    fn a_mask_shows_the_shapes_that_hang_together() {
        // An H, an O with a stroke that touches it at a corner, a dot, and one that is too faint.
        let drawn = mask(&[
            "#.#.###....+",
            "#.#.#.#....+",
            "###.#.#....+",
            "#.#.###....+",
            "#.#....#...+",
            "#.#....#.#.+",
        ]);
        assert_eq!(shapes(&drawn).count, [3, 3, 2]);
        assert_eq!(shapes(&drawn).ink, [0.0, 10.0 / 12.0]);
        // Strokes that meet at the foot, and four that meet in the middle.
        let drawn = mask(&["#.#.#..#", "#.#.#..#", "###.####", "....#..#"]);
        assert_eq!(shapes(&drawn).count, [2; 3]);
        let drawn = mask(&["#...#", ".#.#.", "..#..", ".#.#.", "#...#"]);
        assert_eq!(shapes(&drawn).count, [1; 3]);
        assert_eq!(shapes(&mask(&["....", "...."])).count, [0; 3]);
        // Every second pixel of a row is drawn: no letters have so many pieces.
        let drawn = |high| GrayImage::from_fn(40_000, high, |x, _| Luma([255 * (x % 2) as u8]));
        assert_eq!(shapes(&drawn(50)).count, [20_000; 3]);
        assert_eq!(shapes(&drawn(60)).count, [0; 3]);
    }

    #[test]
    fn a_text_needs_a_shape_for_most_of_its_letters() {
        let shows = |text, high| can_show(text, [40, 40, high]);
        assert!(shows("harbour", 7) && shows("harbour", 5) && !shows("harbour", 4));
        assert!(shows("SJNTxxJ12Ux1xxxxxx", 12));
        // Letters that are joined, a letter with its accent, and signs that are lower.
        assert!(shows("\u{915}\u{92e}\u{932}", 1) && !shows("\u{915}\u{92e}\u{932}\u{928}", 1));
        assert!(shows("e\u{301}te\u{301}", 2) && !shows("e\u{301}te\u{301}", 1));
        assert!(can_show(". . .", [3, 0, 0]) && !can_show(". . .", [0; 3]));
        assert!(can_show("\u{60c}", [1, 0, 0]) && can_show("\u{2013} 5", [2, 1, 1]));
    }

    #[test]
    fn an_arabic_word_shows_the_pieces_that_hang_together() {
        let shows = |text, low| can_show(text, [40, low, 0]);
        // One piece, and the same with a drawn out stroke and marks.
        assert!(shows("\u{644}\u{644}\u{62d}\u{62f}", 1));
        assert!(shows(
            "\u{644}\u{640}\u{64e}\u{644}\u{640}\u{640}\u{62d}\u{62f}",
            1
        ));
        // Six pieces and a small letter: nothing joins behind alef and reh.
        let word = "\u{627}\u{644}\u{625}\u{62c}\u{631}\u{627}\u{621}\u{627}\u{62a}";
        assert!(shows(word, 7) && shows(word, 5) && !shows(word, 4));
        // Persian.
        let word = "\u{6a9}\u{62a}\u{627}\u{628}\u{6cc}\u{6af}\u{686}";
        assert!(shows(word, 2) && !shows(word, 1));
        // Digits stand apart.
        assert!(
            shows("\u{662}\u{660}\u{660}\u{663}", 3) && !shows("\u{662}\u{660}\u{660}\u{663}", 2)
        );
    }
}
