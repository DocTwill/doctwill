//! Letters that are drawn as lines.
//!
//! A program can turn its letters into shapes and put their text behind them,
//! in the mode that paints nothing, so that the page can be searched. A person
//! reads the shapes, so this text shows. Other text in that mode does not,
//! whatever is drawn at its place. So a shape is asked for at the place of each
//! letter: one that stands out, no larger than a letter and as high as one. The
//! line of a chart is longer, and the dashes of a rule are lower.
use super::shape::{cells, on, Area, Clip, Grid, Point};
use super::{bits, stands_out, Ink, Mark, Run, Walk, ALL, ENOUGH, GLYPH};
use crate::content::graphics_state::Matrix;
use smallvec::SmallVec;

/// The largest letter, in heights of its font. Text is often put behind
/// letters in a font that is smaller than they are.
const TALL: f32 = 1.5;
const WIDE: f32 = 1.5;
/// The lowest one. Small letters without a stem are twice as high.
const LOW: f32 = 0.25;
/// How far beside its place a letter may be drawn.
const ASIDE: f32 = 0.25;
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
            let area = Area([x0 - size, y0 - size, x1 + size, y1 + size]);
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
                most: (run.count + 1) * PARTS,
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

    /// Of each glyph of a text, whether it is read. A text that is drawn for the
    /// most part is read as a whole, since the two are often not as wide as each
    /// other. Of another one the words are that are drawn, if they are half of it.
    /// Some words of a line that nobody sees lie at the figures of a chart.
    pub fn read(&self, walk: &Walk, index: usize) -> Vec<bool> {
        let run = &walk.runs[index];
        let mut read = vec![false; run.count];
        let Ok(text) = self.texts.binary_search_by_key(&index, |text| text.run) else {
            return read;
        };
        let letters = self.letters(&self.texts[text]);
        if letters.is_empty() || !walk.may(letters.len()) {
            return read;
        }
        let operands = walk.operands(run);
        let em = run.em;
        let mut glyphs = Vec::with_capacity(run.count);
        run.kind.write(operands, |glyph| {
            let text = run.kind.text(&glyph);
            let empty = text.as_ref().is_some_and(|text| text.chars().all(empty));
            if empty || run.kind.blank(&glyph) {
                glyphs.push(None);
                return;
            }
            let way = match run.kind.vertical() {
                true => glyph.step,
                false => glyph.width,
            };
            let (a, b) = (glyph.pen / em, (glyph.pen + way) / em);
            let place = [a.min(b) - ASIDE, a.max(b) + ASIDE];
            let flat = text.is_some_and(|text| !text.contains(char::is_alphanumeric));
            let near = at(&letters, place).iter().take_while(|_| walk.may(1));
            let high = |letter: &Area| letter.0[3] - letter.0[1] >= LOW;
            let drawn = near.into_iter().any(|letter| flat || high(letter));
            glyphs.push(Some((place, drawn)));
        });
        let whole = 0..run.count;
        let words = match drawn(&glyphs[..], &letters) {
            true => vec![whole],
            false => run.words(operands),
        };
        let mut shown = 0;
        for word in words {
            let places = &glyphs[word.clone()];
            if drawn(places, &letters) {
                shown += places.iter().flatten().count();
                read[word].fill(true);
            }
        }
        if shown * 2 < glyphs.iter().flatten().count() {
            read.fill(false);
        }
        read
    }

    /// The letters that are drawn at the place of a text, in their order along
    /// it. Parts that lie over each other are one letter.
    fn letters(&self, text: &Text) -> Vec<Area> {
        if self.unclear || text.strokes.len() >= text.most {
            return Vec::new();
        }
        let mut lines: Vec<(usize, Area)> = Vec::new();
        for (stroke, place) in &text.strokes {
            let stroke = &self.strokes[*stroke];
            if stroke.shows.count_ones() < ENOUGH || !text.small(&self.lines[stroke.line]) {
                continue;
            }
            match lines.last_mut() {
                Some((line, all)) if *line == stroke.line => *all = all.join(place),
                _ => lines.push((stroke.line, *place)),
            }
        }
        let mut parts: Vec<Area> = lines.into_iter().map(|(_, place)| place).collect();
        parts.retain(|place| text.fits(place));
        parts.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
        let mut letters: Vec<Area> = Vec::with_capacity(parts.len());
        for part in parts {
            if let Some(last) = letters.last_mut() {
                let wide = |area: &Area| area.0[2] - area.0[0];
                let both = last.join(&part);
                let over = last.0[2].min(part.0[2]) - part.0[0];
                if over >= 0.5 * wide(last).min(wide(&part)) && text.fits(&both) {
                    *last = both;
                    continue;
                }
            }
            letters.push(part);
        }
        letters.sort_by(|a, b| middle(a).total_cmp(&middle(b)));
        letters
    }
}

/// Whether a character leaves nothing to draw.
fn empty(c: char) -> bool {
    match c {
        '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}' => true,
        _ => c.is_whitespace(),
    }
}

/// The letters whose middles lie in a part of a line.
fn at(letters: &[Area], [from, to]: [f32; 2]) -> &[Area] {
    let first = letters.partition_point(|letter| middle(letter) < from);
    let count = letters[first..].partition_point(|letter| middle(letter) <= to);
    &letters[first..first + count]
}

/// Whether some glyphs, given by their places and whether one of the letters is
/// drawn there, are what is drawn. A letter is drawn for three of four then: a
/// text with more than that was added to. Where the drawn letters are wider than
/// those of the text, fewer of them lie along it, and where they are narrower,
/// the last glyphs have none at their place.
fn drawn(glyphs: &[Option<([f32; 2], bool)>], letters: &[Area]) -> bool {
    let places = || glyphs.iter().flatten();
    let (count, found) = (places().count(), places().filter(|glyph| glyph.1).count());
    let row = places().fold([f32::MAX, f32::MIN], |row, (place, _)| {
        [row[0].min(place[0]), row[1].max(place[1])]
    });
    let along = at(letters, row).len();
    found > 0 && found.min(along) * 2 >= count && found.max(along) * 4 >= count * 3
}

/// Where the middle of a letter lies along its line.
fn middle(letter: &Area) -> f32 {
    (letter.0[0] + letter.0[2]) / 2.0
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
