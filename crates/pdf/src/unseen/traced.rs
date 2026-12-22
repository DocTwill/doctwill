//! Letters that are drawn as lines.
//!
//! A program can turn its letters into shapes and put their text behind them,
//! in the mode that paints nothing, so that the page can be searched. A person
//! reads the shapes, so this text shows. Other text in that mode does not,
//! whatever is drawn at its place. So a shape is asked for at the place of each
//! letter: one that stands out, no larger than a letter and as high as one. The
//! line of a chart is longer, and the dashes of a rule are lower. Then the
//! shapes must be those of its letters.
use super::alphabet::{self, Alphabet, Row, GAP, STROKES};
use super::shape::{cells, on, Area, Clip, Grid, Point};
use super::{bits, stands_out, Ink, Mark, Run, Walk, ALL, ENOUGH, GLYPH};
use crate::content::graphics_state::Matrix;
use smallvec::SmallVec;
use std::collections::HashMap;

/// The largest letter, in heights of its font. Text is often put behind
/// letters in a font that is smaller than they are.
const TALL: f32 = 1.5;
const WIDE: f32 = 1.5;
/// The lowest one. Small letters without a stem are twice as high.
const LOW: f32 = 0.25;
/// How far beside its place a letter may be drawn.
pub(super) const ASIDE: f32 = 0.25;
/// How far beside what is drawn a text may lie, in heights of its font, and how
/// much longer or shorter it may be, in parts of its length. Its font is often
/// another one.
const BESIDE: f32 = 3.0;
const MORE: f32 = 0.25;
/// How far apart a letter is drawn for a second time, in heights of its font. No
/// letter is as narrow.
const TWICE: f32 = 0.1;
/// The most parts of a letter. A hatch or the dots of a printed photo have
/// more at its place.
const PARTS: usize = 64;
/// Of a stroke that is being painted.
const NOW: usize = usize::MAX;

/// A line that may be a letter, or a part of one.
struct Stroke {
    /// The line that it is a piece of.
    line: usize,
    /// Nine points on it, and which of them stand out.
    spots: [Point; 9],
    shows: u16,
    /// How many paints there were when it was drawn.
    at: usize,
    /// Whether it is drawn with a pen and not filled.
    thin: bool,
}

/// A text that nothing paints.
struct Text {
    run: usize,
    /// Where its letters may be drawn on the page.
    area: Area,
    /// The height of its font there.
    size: f32,
    /// From the page to its own line: along it and up from it, in heights of
    /// the font.
    back: Matrix,
    /// How wide its letters are made.
    stretch: f32,
    /// What may be a letter of it, and where that is.
    strokes: Vec<(usize, Area)>,
    /// How many strokes a text like this can have.
    most: usize,
}

/// A letter that is drawn along a text: where it lies, and its strokes.
struct Letter {
    place: Area,
    strokes: SmallVec<[usize; 4]>,
}

/// The texts of a page that nothing paints, and what is drawn at their places.
pub(super) struct Traced {
    texts: Vec<Text>,
    /// The texts at each cell of the page.
    near: Grid,
    strokes: Vec<Stroke>,
    /// Where each line lies as a whole.
    lines: Vec<Area>,
    /// The ends of the last piece of a line.
    ends: [Point; 2],
    /// Whether the drawing is too large to tell which letters are drawn.
    pub unclear: bool,
}

/// Nine points at even distances along a line.
fn along(line: &[Point]) -> [Point; 9] {
    let length = |side: &[Point]| (side[1][0] - side[0][0]).hypot(side[1][1] - side[0][1]);
    let whole: f32 = line.windows(2).map(length).sum();
    let mut spots = [line[line.len() - 1]; 9];
    let (mut next, mut past) = (0, 0.0);
    for side in line.windows(2) {
        let long = length(side);
        while next < 9 && long > 0.0 {
            let part = ((next as f32 + 0.5) / 9.0 * whole - past) / long;
            if part.is_nan() || part > 1.0 {
                break;
            }
            spots[next] = [0, 1].map(|i| side[0][i] + (side[1][i] - side[0][i]) * part);
            next += 1;
        }
        past += long;
    }
    spots
}

impl Traced {
    pub fn new(walk: &Walk) -> Self {
        let mut new = Self {
            texts: Vec::new(),
            near: Grid::default(),
            strokes: Vec::new(),
            lines: Vec::new(),
            ends: [[f32::NAN; 2]; 2],
            unclear: false,
        };
        for (index, run) in walk.runs.iter().enumerate() {
            let none = |points: &Vec<u16>| points.iter().all(|points| *points == 0);
            if !run.layer || run.points.as_ref().is_some_and(none) {
                continue;
            }
            let size = run.size();
            let Area([x0, y0, x1, y1]) = run.core;
            let more = |from: f32, to: f32| BESIDE * size + MORE * (to - from);
            let (long, high) = (more(x0, x1), more(y0, y1));
            let area = Area([x0 - long, y0 - high, x1 + long, y1 + high]);
            for (cell, _) in cells(walk.page, area) {
                if !walk.may(1) {
                    break;
                }
                new.near.add(cell, new.texts.len());
            }
            new.texts.push(Text {
                run: index,
                area,
                size,
                back: back(run),
                stretch: run.kind.stretch.abs().max(1.0),
                strokes: Vec::new(),
                most: (run.count + 2 * BESIDE as usize) * PARTS,
            });
        }
        new
    }

    /// The line that a new one is a piece of. A thin line that starts or ends
    /// where the last one did goes on with it.
    fn line(&mut self, line: &[Point], area: Area, thin: bool) -> usize {
        let ends = [line[0], line[line.len() - 1]];
        let meet = |a: &Point, b: &Point| (0..2).all(|i| (a[i] - b[i]).abs() < 0.05);
        let goes_on = thin && ends.iter().any(|a| self.ends.iter().any(|b| meet(a, b)));
        self.ends = if thin { ends } else { [[f32::NAN; 2]; 2] };
        match self.lines.last_mut().filter(|_| goes_on) {
            Some(last) => *last = last.join(&area),
            None => self.lines.push(area),
        }
        self.lines.len() - 1
    }

    /// Of each glyph of some texts of a page, whether it is read. The others are
    /// not read at all.
    pub fn read(
        &self,
        walk: &Walk,
        runs: impl Iterator<Item = usize>,
    ) -> HashMap<usize, Vec<bool>> {
        let mut alphabet = Alphabet::default();
        let (mut texts, mut rows) = (Vec::new(), Vec::new());
        for run in runs {
            if let Some(row) = self.row(walk, run, &mut alphabet) {
                texts.push(run);
                rows.push(row);
            }
        }
        alphabet.read(&mut rows, |count| walk.may(count));
        let texts = texts.into_iter().zip(rows).map(|(run, mut row)| {
            // What is no letter goes with the one before it.
            row.letters.sort_by_key(|letter| letter.glyph);
            let mut letters = row.letters.iter().peekable();
            let mut last = letters.peek().is_some_and(|letter| letter.read);
            let glyphs = (0..walk.runs[run].count).map(|glyph| {
                if let Some(letter) = letters.next_if(|letter| letter.glyph == glyph) {
                    last = letter.read;
                }
                last
            });
            (run, glyphs.collect())
        });
        texts.collect()
    }

    /// The letters of a text and the shapes along it, if there are any. A text
    /// that has something like a letter at the places of most of its letters is
    /// drawn as a whole, since the two are often not as wide as each other. Of
    /// another one the words are where there is something, if they are half of
    /// it. Some words of a line that nobody sees lie at the figures of a chart.
    fn row(&self, walk: &Walk, index: usize, alphabet: &mut Alphabet) -> Option<Row> {
        let run = &walk.runs[index];
        let text = self.texts.binary_search_by_key(&index, |text| text.run);
        let text = &self.texts[text.ok()?];
        let shapes = self.letters(text);
        if shapes.is_empty() || !walk.may(shapes.len()) {
            return None;
        }
        let operands = walk.operands(run);
        let em = run.em;
        let mut glyphs = Vec::with_capacity(run.count);
        let mut letters = Vec::with_capacity(run.count);
        let (mut word, mut end) = (0, None);
        run.kind.write(operands, |glyph| {
            let text = run.kind.text(&glyph);
            let empty = text.as_ref().is_some_and(|text| text.chars().all(empty));
            if empty || run.kind.blank(&glyph) {
                glyphs.push(None);
                end = None;
                return;
            }
            let way = match run.kind.vertical() {
                true => glyph.step,
                false => glyph.width,
            };
            let (a, b) = (glyph.pen / em, (glyph.pen + way) / em);
            let place = [a.min(b), a.max(b)];
            let wide = [place[0] - ASIDE, place[1] + ASIDE];
            let sign = text.as_ref().is_some_and(|text| !text.contains(tells));
            let near = at(&shapes, wide).iter().take_while(|_| walk.may(1));
            let high = |shape: &Letter| shape.place.0[3] - shape.place.0[1] >= LOW;
            let drawn = near.into_iter().any(|shape| sign || high(shape));
            let near = end.is_some_and(|end: f32| (a - end).abs() <= GAP);
            word += usize::from(!near);
            end = Some(b);
            letters.push(alphabet::Letter {
                glyph: glyphs.len(),
                word,
                parts: text.as_ref().is_some_and(|text| text.contains(parts)),
                id: match text {
                    Some(text) => alphabet.letter(&text),
                    None => alphabet.letter(&format!("{:?}", glyph.code)),
                },
                sign,
                place,
                drawn: false,
                read: false,
            });
            glyphs.push(Some((wide, drawn)));
        });
        let whole = 0..run.count;
        let words = match drawn(&glyphs[..], &shapes) {
            true => vec![whole],
            false => run.words(operands),
        };
        let words = words.into_iter();
        let words: Vec<_> = words
            .filter(|word| drawn(&glyphs[word.clone()], &shapes))
            .collect();
        let shown = words.iter().cloned().flat_map(|word| &glyphs[word]);
        if shown.flatten().count() * 2 >= letters.len() {
            let mut words = words.into_iter().peekable();
            for letter in &mut letters {
                while words.next_if(|word| word.end <= letter.glyph).is_some() {}
                letter.drawn = words
                    .peek()
                    .is_some_and(|word| word.contains(&letter.glyph));
            }
        }
        // Along the line, as the shapes are. A text may run against it, or go on
        // before the place where it began.
        letters.sort_by(|a, b| middle(a.place).total_cmp(&middle(b.place)));
        let shapes = united(&letters, shapes);
        let shapes = shapes.iter().map(|shape| {
            let [x0, _, x1, _] = shape.place.0;
            ([x0, x1], self.shape(text, shape, alphabet, walk))
        });
        let mut shapes: Vec<_> = shapes.collect();
        // A letter with a shadow or an edge is drawn twice.
        shapes.dedup_by(|new, last| new.1 == last.1 && middle(new.0) - middle(last.0) < TWICE);
        Some(Row::new(letters, shapes))
    }

    /// The number of the shape of a drawn letter, which is given by the points
    /// on its strokes.
    fn shape(&self, text: &Text, letter: &Letter, alphabet: &mut Alphabet, walk: &Walk) -> usize {
        let [x0, y0, x1, y1] = letter.place.0;
        let side = (x1 - x0).max(y1 - y0);
        let strokes = letter.strokes.iter().take(STROKES);
        let points = strokes.flat_map(|stroke| self.strokes[*stroke].spots);
        let points = points.flat_map(|point| {
            let [x, y] = on(&text.back, point);
            [(x - x0) / side, (y - y0) / side]
        });
        alphabet.shape(letter.strokes.len(), points, |count| walk.may(count))
    }

    /// The letters that are drawn at the place of a text, in their order along
    /// it. The parts of a letter lie over each other. One is drawn after the
    /// other, or they are filled: a page that was traced has its lines from top
    /// to bottom. The thin lines of a pattern are drawn at another time.
    fn letters(&self, text: &Text) -> Vec<Letter> {
        if self.unclear || text.strokes.len() >= text.most {
            return Vec::new();
        }
        let mut lines: Vec<(usize, Letter)> = Vec::new();
        for (index, place) in &text.strokes {
            let stroke = &self.strokes[*index];
            if stroke.shows.count_ones() < ENOUGH || !text.small(&self.lines[stroke.line]) {
                continue;
            }
            match lines.last_mut() {
                Some((line, all)) if *line == stroke.line => {
                    all.place = all.place.join(place);
                    all.strokes.push(*index);
                }
                _ => {
                    let letter = Letter {
                        place: *place,
                        strokes: SmallVec::from_slice(&[*index]),
                    };
                    lines.push((stroke.line, letter));
                }
            }
        }
        let parts = lines.into_iter().map(|(_, part)| part);
        let mut letters: Vec<Letter> = Vec::new();
        for part in parts.filter(|part| text.fits(&part.place)) {
            text.join(&mut letters, part, |_| true);
        }
        letters.sort_by(|a, b| a.place.0[0].total_cmp(&b.place.0[0]));
        let mut joined = Vec::with_capacity(letters.len());
        for part in letters {
            let filled = |part: &Letter| !self.strokes[part.strokes[0]].thin;
            text.join(&mut joined, part, filled);
        }
        for letter in &mut joined {
            letter.strokes.sort_unstable();
        }
        joined.sort_by(|a, b| a.middle().total_cmp(&b.middle()));
        joined
    }
}

impl Letter {
    /// Whether half of the narrower one of two parts lies over the other one.
    fn lies_over(&self, other: &Self) -> bool {
        let ([a0, _, a1, _], [b0, _, b1, _]) = (self.place.0, other.place.0);
        a1.min(b1) - a0.max(b0) >= 0.5 * (a1 - a0).min(b1 - b0)
    }

    /// Where its middle lies along its line.
    fn middle(&self) -> f32 {
        middle([self.place.0[0], self.place.0[2]])
    }
}

/// The middle of a part of a line.
pub(super) fn middle([from, to]: [f32; 2]) -> f32 {
    (from + to) / 2.0
}

/// Which of some things in their order along a line is nearest to a place.
pub(super) fn nearest<T>(things: &[T], at: f32, middle: impl Fn(&T) -> f32) -> usize {
    let next = things.partition_point(|thing| middle(thing) < at);
    let next = next.min(things.len() - 1);
    let last = next.saturating_sub(1);
    let far = |i: usize| (middle(&things[i]) - at).abs();
    if far(last) <= far(next) {
        last
    } else {
        next
    }
}

/// Some shapes, with all that lies at the place of a letter as one if the letter
/// has parts beside each other.
fn united(letters: &[alphabet::Letter], shapes: Vec<Letter>) -> Vec<Letter> {
    if !letters.iter().any(|letter| letter.parts) {
        return shapes;
    }
    let mut united: Vec<Letter> = Vec::with_capacity(shapes.len());
    let mut last = None;
    for shape in shapes {
        let at = shape.middle();
        let letter = &letters[nearest(letters, at, |letter| middle(letter.place))];
        let [from, to] = letter.place;
        let own = (letter.parts && from <= at && at <= to).then_some(letter.glyph);
        match united.last_mut().filter(|_| own.is_some() && own == last) {
            Some(letter) => {
                letter.place = letter.place.join(&shape.place);
                letter.strokes.extend_from_slice(&shape.strokes);
                letter.strokes.sort_unstable();
            }
            None => united.push(shape),
        }
        last = own;
    }
    united
}

/// Whether a letter has parts beside each other. Many Chinese ones do, and the
/// syllables of Korean.
fn parts(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7ff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

/// Whether a character leaves nothing to draw.
fn empty(c: char) -> bool {
    match c {
        '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}' => true,
        _ => c.is_whitespace(),
    }
}

/// Whether a character tells something. So do those that a font gives its own
/// meaning, and those that nobody sees. Signs do not.
fn tells(c: char) -> bool {
    c.is_alphanumeric() || c >= '\u{e000}'
}

/// The letters whose middles lie in a part of a line.
fn at(letters: &[Letter], [from, to]: [f32; 2]) -> &[Letter] {
    let first = letters.partition_point(|letter| letter.middle() < from);
    let count = letters[first..].partition_point(|letter| letter.middle() <= to);
    &letters[first..first + count]
}

/// Whether some glyphs, given by their places and whether one of the letters is
/// drawn there, are what is drawn. A letter is drawn for three of four then: a
/// text with more than that was added to. Where the drawn letters are wider than
/// those of the text, fewer of them lie along it, and where they are narrower,
/// the last glyphs have none at their place.
fn drawn(glyphs: &[Option<([f32; 2], bool)>], letters: &[Letter]) -> bool {
    let places = || glyphs.iter().flatten();
    let (count, found) = (places().count(), places().filter(|glyph| glyph.1).count());
    let row = places().fold([f32::MAX, f32::MIN], |row, (place, _)| {
        [row[0].min(place[0]), row[1].max(place[1])]
    });
    let along = at(letters, row).len();
    found > 0 && found.min(along) * 2 >= count && found.max(along) * 4 >= count * 3
}

/// The way back from the page to the line of a text.
fn back(run: &Run) -> Matrix {
    let Matrix { a, b, c, d, e, f } = run.matrix;
    let size = a * d - b * c;
    let back = Matrix {
        a: d / size,
        b: -b / size,
        c: -c / size,
        d: a / size,
        e: (c * f - d * e) / size,
        f: (b * e - a * f) / size,
    };
    let unit = 1.0 / run.em;
    let line = match run.kind.vertical() {
        true => Matrix {
            a: 0.0,
            b: unit,
            c: unit,
            d: 0.0,
            e: 0.0,
            f: 0.5,
        },
        false => Matrix {
            a: unit,
            b: 0.0,
            c: 0.0,
            d: unit,
            e: 0.0,
            f: -run.kind.rise * unit,
        },
    };
    back.multiply(&line)
}

impl Walk<'_> {
    /// Note the lines of a path that may be parts of letters.
    pub(super) fn trace<'a>(
        &mut self,
        lines: impl IntoIterator<Item = &'a [Point]>,
        marks: &[Mark],
        thin: bool,
        clip: &Clip,
    ) {
        let inked = |(ink, alpha): &Mark| *ink != Ink::Nothing && *alpha > 0.0;
        let marks: SmallVec<[Mark; 2]> = marks.iter().copied().filter(inked).collect();
        if marks.is_empty() {
            return;
        }
        let Some(mut traced) = self.traced.take() else {
            return;
        };
        for line in lines {
            if line.len() < 2 || !self.may(line.len()) {
                continue;
            }
            let area = Area::around(line.iter().copied());
            let index = traced.line(line, area, thin);
            let [x0, y0, x1, y1] = area.0;
            let middle = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
            let Some((cell, _)) = cells(self.page, Area::around([middle])).next() else {
                continue;
            };
            let near = traced.near.at(cell).take_while(|_| self.may(1));
            let near: SmallVec<[usize; 8]> = near
                .filter(|text| {
                    let text = &traced.texts[*text];
                    text.area.holds(middle) && text.small(&area)
                })
                .collect();
            if near.is_empty() {
                continue;
            }
            let spots = along(line);
            let shows = self.stand_out(&spots, &area, &marks, clip);
            if shows.count_ones() < ENOUGH {
                continue;
            }
            for text in near {
                let text = &mut traced.texts[text];
                if text.strokes.len() >= text.most || !self.may(line.len() + GLYPH) {
                    continue;
                }
                let place = Area::around(line.iter().map(|point| on(&text.back, *point)));
                if text.fits(&place) {
                    text.strokes.push((traced.strokes.len(), place));
                }
            }
            traced.strokes.push(Stroke {
                line: index,
                spots,
                shows,
                at: NOW,
                thin,
            });
        }
        self.traced = Some(traced);
    }

    /// Which points of a line the clip leaves, and stand out from what lies
    /// under them.
    fn stand_out(&self, spots: &[Point; 9], area: &Area, marks: &[Mark], clip: &Clip) -> u16 {
        let mut shows = ALL;
        if !(self.may(clip.points) && clip.covers(area)) {
            let near = clip.near(area);
            if !self.may(9 * (near.points + 1)) {
                return 0;
            }
            shows = bits(spots, |spot| near.holds(spot));
        }
        let ground = self.ground(area);
        let points: usize = ground.paints().map(|paint| 1 + paint.points()).sum();
        if !self.may(9 * points) {
            return 0;
        }
        let stands_out = |spot| {
            let under = ground.colour(spot);
            under.is_none_or(|under| marks.iter().any(|mark| stands_out(*mark, under)))
        };
        shows & bits(spots, stands_out)
    }

    /// What was drawn at the places of the texts that nothing paints, without
    /// what a later paint covers.
    pub(super) fn into_traced(mut self) -> Option<Traced> {
        let mut traced = self.traced.take()?;
        for stroke in &mut traced.strokes {
            let area = Area::around(stroke.spots);
            for (cell, _) in cells(self.page, area) {
                for index in self.painted.at(cell) {
                    if index < stroke.at || !self.may(1) {
                        break;
                    }
                    let paint = &self.paints[index];
                    if paint.opaque().is_some() && paint.meets(&area) {
                        self.may(9 * (1 + paint.points()));
                        stroke.shows &= bits(&stroke.spots, |spot| !paint.holds(spot));
                    }
                }
            }
        }
        traced.unclear = !self.may(0);
        Some(traced)
    }

    /// What was noted last is painted by now. Any later paint may cover it.
    pub(super) fn painted(&mut self) {
        let Some(traced) = &mut self.traced else {
            return;
        };
        let new = traced.strokes.iter_mut().rev();
        for stroke in new.take_while(|stroke| stroke.at == NOW) {
            stroke.at = self.paints.len();
        }
    }
}

impl Text {
    /// Add a part to some letters: to the last ones, if it lies over them and
    /// something holds for both, else as one more letter.
    fn join(&self, letters: &mut Vec<Letter>, mut part: Letter, holds: impl Fn(&Letter) -> bool) {
        while let Some(mut last) = letters.pop() {
            let both = last.place.join(&part.place);
            let one = last.lies_over(&part)
                && last.strokes.len() + part.strokes.len() <= PARTS
                && self.fits(&both)
                && holds(&last)
                && holds(&part);
            if !one {
                letters.push(last);
                break;
            }
            last.strokes.append(&mut part.strokes);
            part = Letter {
                place: both,
                strokes: last.strokes,
            };
        }
        letters.push(part);
    }

    /// Whether a line on the page is no longer than a letter, in any direction.
    fn small(&self, line: &Area) -> bool {
        let [x0, y0, x1, y1] = line.0;
        (x1 - x0).hypot(y1 - y0) <= (TALL + WIDE) * self.stretch * self.size
    }

    /// Whether a part of the line of the text is one letter.
    fn fits(&self, place: &Area) -> bool {
        let [x0, y0, x1, y1] = place.0;
        let up = (y0 + y1) / 2.0;
        x1 - x0 <= WIDE * self.stretch && y1 - y0 <= TALL && (-0.35..=1.1).contains(&up)
    }
}
