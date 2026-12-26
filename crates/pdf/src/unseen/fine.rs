//! What covers a text or lies under it and is no paint of its own: strips that are too thin to hide
//! a letter or to carry one, and letters that are larger than those of the text.
use super::light::Mark;
use super::shape::{cells, corners, count_cells, on, Area, Clip, Point, Shape};
use super::{bits, spaced_script, Glyph, Ground, Near, Paint, Run, Walk, ALL, GLYPH, LOOK};
use std::cmp::Reverse;
use std::collections::VecDeque;
use std::ops::Range;

/// How much larger than a text the letters are that it can stand on.
const LARGER: f32 = 1.2;
/// So many letters of one string are looked at as a ground, and so many strings with larger
/// letters near a text, among as many as the last number.
const SIGNS: usize = 256;
const TEXTS: usize = 64;
const NEAR: usize = 4096;
/// The rows and columns of points that are looked for in the place of a text, and how many of
/// them can stay free of what covers it: one of twenty.
const ROWS: usize = 12;
const FREE: usize = ROWS * ROWS / 20;
/// How far apart two strings of one word can stand, in heights of the font, how much larger
/// one of them can be, and how many strings on either side are looked at. A blank is wider.
const TOUCH: f32 = 0.2;
const ALIKE: f32 = 1.25;
const STRINGS: usize = 32;
/// The points of a letter that are looked at on strips. Half of them have to lie on one that
/// it stands out from. No two are in one row or one column, as strips are often even.
const POINTS: usize = 36;
const STEPS: [f32; 2] = [0.754_877_7, 0.569_840_3];

/// Something too thin to hide a letter or to carry one. Side by side, many of them can.
pub(super) struct Strip {
    /// Its area is that of the strip.
    pub clip: Clip,
    pub mark: Mark,
    /// How many paints lie under it.
    pub above: usize,
}

impl Strip {
    /// It as a paint, for the points of an area.
    pub(super) fn paint(&self, area: &Area) -> Paint {
        Paint {
            area: self.clip.area,
            shape: Shape::plain(self.clip.area),
            clip: self.clip.near(area),
            mark: self.mark,
            picture: None,
        }
    }
}

impl Run {
    /// Where its letters can lie, with their heads and feet.
    pub(super) fn place(&self) -> Area {
        let up = [self.matrix.c, self.matrix.d].map(|part| part * self.em);
        self.core.moved(up, -0.35).join(&self.core.moved(up, 0.45))
    }

    /// Whether its letters can hide smaller ones.
    fn is_cover(&self) -> bool {
        let mark = self.marks.first().filter(|_| self.fills && !self.layer);
        mark.is_some_and(|mark| mark.colour().is_some())
    }
}

impl Walk<'_> {
    /// Keep a strip that is painted now.
    pub(super) fn strip(&mut self, area: Area, mark: Mark, clip: &Clip) {
        let area = area.common(&clip.area);
        let cells = count_cells(self.page, area);
        if cells > 0 && self.may(cells) {
            self.strips.push(Strip {
                clip: Clip {
                    area,
                    ..clip.clone()
                },
                mark,
                above: self.paints.len(),
            });
        }
    }

    /// The strips at the place of a text.
    fn strips_at(&self, core: &Area) -> Vec<usize> {
        let mut thin: Vec<usize> = Vec::new();
        for (cell, _) in cells(self.page, *core) {
            thin.extend(self.hatched.at(cell).take_while(|_| self.may(1)));
        }
        thin.sort_unstable();
        thin.dedup();
        thin.retain(|strip| self.strips[*strip].clip.area.meets(core));
        thin
    }

    /// The same with some strips, which are too thin to hide a letter, and with larger letters.
    fn fine_ground(&self, run: &Run, signs: &[Range<usize>], strips: &[usize]) -> Ground<'_> {
        let core = &run.core;
        let Ground(mut all) = self.ground(core);
        for strip in strips.iter().map(|index| &self.strips[*index]) {
            if self.may(strip.clip.points + 1) {
                all.push((
                    Ground::after(strip.above),
                    Near::Part(Box::new(strip.paint(core))),
                ));
            }
        }
        for (above, paint) in signs.iter().cloned().flat_map(|signs| &self.signs[signs]) {
            if paint.meets(core) && self.may(paint.points() + 1) {
                all.push((Ground::after(*above), Near::of(paint, core)));
            }
        }
        // What was drawn later lies above, also after the same paint.
        all.reverse();
        all.sort_by_key(|(turn, _)| Reverse(*turn));
        Ground(all)
    }

    /// The points of a text that stand out from all that is under it, also from
    /// larger letters and from strips. A few thin lines carry no letter, though one of
    /// them may lie at some of its points.
    pub(super) fn look_again(
        &mut self,
        run: &Run,
        spots: &[[Point; 9]],
        marks: &[Mark],
        before: Vec<u16>,
    ) -> Vec<u16> {
        self.note_strips();
        let signs = self.larger(run);
        let shows = |ground: &Ground<'_>, spot: Point| {
            let under = ground.shade(spot);
            marks.iter().any(|mark| under.shows(mark))
        };
        let cost = |ground: &Ground<'_>| -> usize {
            let points: usize = ground.paints().map(|paint| 1 + paint.points()).sum();
            points * spots.len()
        };
        let ground = self.fine_ground(run, &signs, &[]);
        if !self.may(9 * cost(&ground)) {
            return before;
        }
        let found = spots.iter();
        let mut found: Vec<_> = found
            .map(|spots| bits(spots, |spot| shows(&ground, spot)))
            .collect();
        let strips = self.strips_at(&run.core);
        if strips.is_empty() {
            return found;
        }
        let ground = self.fine_ground(run, &signs, &strips);
        if !self.may(POINTS * cost(&ground)) {
            return before;
        }
        let is_carried = |[start, _, along, _, _, _, up, ..]: &[Point; 9]| {
            let on_strips = (0..POINTS).filter(|at| {
                let [x, y] = STEPS.map(|step| ((*at as f32 + 0.5) * step).fract());
                let spot = |i: usize| start[i] + (along[i] - start[i]) * x + (up[i] - start[i]) * y;
                shows(&ground, [spot(0), spot(1)])
            });
            2 * on_strips.count() >= POINTS
        };
        let carried: Vec<bool> = spots.iter().map(is_carried).collect();
        // Most of a text speaks for all of it.
        let all = 2 * carried.iter().filter(|carried| **carried).count() >= spots.len();
        for (points, carried) in found.iter_mut().zip(carried) {
            if all || carried {
                *points = ALL;
            }
        }
        found
    }

    /// Take away the text that strips cover side by side which are drawn after it, or
    /// larger letters, such as the black square of a font of symbols. A hatch leaves some
    /// of its points free by chance, so they are looked for in all of its place.
    pub(super) fn hide_finely(&mut self) {
        self.note_strips();
        self.note_runs();
        let mut words = Vec::new();
        // The size of the largest letters that come after each text.
        let mut largest = vec![0.0f32; self.runs.len()];
        for index in (1..self.runs.len()).rev() {
            let sign = &self.runs[index];
            let own = if sign.is_cover() { sign.size() } else { 0.0 };
            largest[index - 1] = largest[index].max(own);
        }
        for (index, largest) in largest.into_iter().enumerate() {
            let run = &self.runs[index];
            if run.layer || run.core.size() <= 0.0 {
                continue;
            }
            let signs = match largest >= LARGER * run.size() {
                true => self.letters_over(index),
                false => Vec::new(),
            };
            let titled = signs.iter().all(|sign| self.is_written(*sign));
            let signs = signs.into_iter().map(|sign| self.letters_of(sign));
            let signs: Vec<_> = signs.collect();
            let run = &self.runs[index];
            let signs = signs.into_iter().flat_map(|signs| &self.signs[signs]);
            let covers =
                |(_, sign): &&(usize, Paint)| sign.opaque().is_some() && sign.meets(&run.core);
            let signs = signs.filter(covers);
            let mut covers: Vec<_> = signs.map(|(_, sign)| Near::of(sign, &run.core)).collect();
            let letters = covers.len();
            covers.extend(self.strips_over(run).into_iter().map(Near::part));
            let titled = titled && covers.len() == letters;
            let points: usize = covers.iter().map(|cover| 1 + cover.paint().points()).sum();
            if points == 0 || !self.may(ROWS * ROWS * points) {
                continue;
            }
            let Area([x0, y0, x1, y1]) = run.core;
            let part = |at: usize| (at as f32 + 0.5) / ROWS as f32;
            let free = (0..ROWS * ROWS).filter(|at| {
                let (x, y) = (part(at % ROWS), part(at / ROWS));
                let point = [x0 + (x1 - x0) * x, y0 + (y1 - y0) * y];
                !covers.iter().any(|cover| cover.paint().holds(point))
            });
            if free.count() > FREE {
                continue;
            }
            match titled {
                true => words.push(index),
                false => self.take_away(index),
            }
        }
        self.hide_words(&words);
    }

    pub(super) fn take_away(&mut self, index: usize) {
        let run = &mut self.runs[index];
        (run.points, run.pale) = (Some(vec![0; run.count]), None);
        run.cut = run.cut.is_some().then(|| vec![0; run.count]);
        run.core = Area::NONE;
    }

    /// Whether a text is written in letters, so that it hides what is under it by chance. The
    /// black square of a font of symbols can be there to hide it.
    fn is_written(&self, index: usize) -> bool {
        let run = &self.runs[index];
        let mut written = self.may(run.count);
        run.kind.write(self.operands(run), |glyph| {
            let sign = |c: char| !c.is_alphanumeric() && !c.is_ascii_punctuation();
            let text = run.kind.text(&glyph);
            let is_sign = text.is_none_or(|text| text.contains(sign));
            written &= run.kind.blank(&glyph) || !is_sign;
        });
        written
    }

    /// Take away some texts that lie under the letters of a title. Each letter of a word can
    /// be a string of its own, and a number says something else without one of them, as a 9
    /// does for 90. So a word of which no more than half is covered stays whole, and of
    /// another one nothing is left.
    fn hide_words(&mut self, hidden: &[usize]) {
        let mut done = 0;
        for &index in hidden {
            // The word of the text before it may hold this one.
            if index < done {
                continue;
            }
            let word = self.word_of(index);
            done = word.last().map_or(done, |(last, _)| last + 1);
            let letters = |hides: bool| -> usize {
                let word = word
                    .iter()
                    .filter(|(run, _)| hides == hidden.binary_search(run).is_ok());
                word.map(|(_, letters)| letters.len()).sum()
            };
            if letters(true) <= letters(false) {
                continue;
            }
            for (run, letters) in word {
                if letters.len() == self.runs[run].count {
                    self.take_away(run);
                    continue;
                }
                let run = &mut self.runs[run];
                let points = run.points.get_or_insert_with(|| vec![ALL; run.count]);
                points[letters].fill(0);
            }
        }
    }

    /// The strings that write one word, and which of the letters of each belong to it.
    fn word_of(&self, index: usize) -> Vec<(usize, Range<usize>)> {
        let mut word = VecDeque::from([(index, 0..self.runs[index].count)]);
        for index in (0..index).rev().take(STRINGS) {
            match self.goes_on_at(index, index + 1) {
                Some((letters, _)) => word.push_front((index, letters)),
                None => break,
            }
            if word[0].1.start > 0 {
                break;
            }
        }
        for index in (index..self.runs.len() - 1).take(STRINGS) {
            match self.goes_on_at(index, index + 1) {
                Some((_, letters)) => word.push_back((index + 1, letters)),
                None => break,
            }
            if word
                .back()
                .is_some_and(|(run, letters)| letters.end < self.runs[*run].count)
            {
                break;
            }
        }
        word.into()
    }

    /// The last letters of a string and the first ones of the next one, if these are parts of
    /// one word.
    fn goes_on_at(&self, index: usize, next: usize) -> Option<(Range<usize>, Range<usize>)> {
        let (run, next) = (&self.runs[index], &self.runs[next]);
        let seen = |run: &Run| !run.layer && !run.clips && self.may(run.count);
        let alike = 1.0 / ALIKE..=ALIKE;
        if run.frame != next.frame || !seen(run) || !seen(next) {
            return None;
        }
        if !alike.contains(&(next.size() / run.size())) {
            return None;
        }
        let ends = |run: &Run| {
            let extent = run.kind.extent(self.operands(run));
            [extent.low, extent.high].map(|along| on(&run.matrix, [along, run.kind.rise]))
        };
        let ([start, end], [next_start, next_end]) = (ends(run), ends(next));
        let near = |a: Point, b: Point| (a[0] - b[0]).hypot(a[1] - b[1]) <= TOUCH * run.size();
        // A line can run from the right to the left.
        if !near(end, next_start) && !near(start, next_end) {
            return None;
        }
        let last = run.words(self.operands(run)).pop()?;
        let first = next.words(self.operands(next)).into_iter().next()?;
        let word = |run: &Run, letters: &Range<usize>| {
            let (mut glyphs, mut word) = (0.., true);
            run.kind.write(self.operands(run), |glyph| {
                if glyphs.next().is_some_and(|glyph| letters.contains(&glyph)) {
                    let parts = |c: char| c.is_whitespace() || !spaced_script(c);
                    let text = run.kind.text(&glyph);
                    word &=
                        !run.kind.blank(&glyph) && !text.is_some_and(|text| text.contains(parts));
                }
            });
            word
        };
        (word(run, &last) && word(next, &first)).then_some((last, first))
    }

    /// The strips that are painted after a text and could cover all of it together.
    fn strips_over(&self, run: &Run) -> Vec<Paint> {
        let mut over: Vec<usize> = Vec::new();
        if run.strips < self.strips.len() {
            for (cell, _) in cells(self.page, run.core) {
                let later = self
                    .hatched
                    .at(cell)
                    .take_while(|strip| *strip >= run.strips);
                over.extend(later.take_while(|_| self.may(1)));
            }
        }
        over.sort_unstable();
        over.dedup();
        over.retain(|strip| self.strips[*strip].mark.colour().is_some());
        let inside = |strip: &usize| self.strips[*strip].clip.area.common(&run.core).size();
        if over.iter().map(inside).sum::<f32>() < 0.9 * run.core.size() {
            return Vec::new();
        }
        let strips = over.into_iter().map(|strip| &self.strips[strip]);
        let strips = strips.filter(|strip| strip.clip.area.meets(&run.core));
        strips.map(|strip| strip.paint(&run.core)).collect()
    }

    /// The larger texts that are painted after one and could cover all of it together.
    fn letters_over(&self, index: usize) -> Vec<usize> {
        let run = &self.runs[index];
        let mut over: Vec<usize> = Vec::new();
        for (cell, _) in cells(self.page, run.core) {
            let later = self.written.at(cell).take_while(|sign| *sign > index);
            let later = later.take_while(|_| self.may(1));
            over.extend(later.filter(|sign| {
                let sign = &self.runs[*sign];
                sign.size() >= LARGER * run.size() && sign.is_cover()
            }));
        }
        over.sort_unstable();
        over.dedup();
        let inside = |sign: &usize| self.runs[*sign].place().common(&run.core).size();
        if over.iter().map(inside).sum::<f32>() < 0.9 * run.core.size() {
            over.clear();
        }
        over
    }

    /// Bring the strips since the last call into their grid.
    fn note_strips(&mut self) {
        for (index, strip) in self.strips.iter().enumerate().skip(self.known_strips) {
            for (cell, _) in cells(self.page, strip.clip.area) {
                self.hatched.add(cell, index);
            }
        }
        self.known_strips = self.strips.len();
    }

    /// Look at the larger letters near a text, such as the triangle of a warning in
    /// a font of symbols, as paints. Gives those of each.
    fn larger(&mut self, run: &Run) -> Vec<Range<usize>> {
        self.note_runs();
        let mut near: Vec<usize> = Vec::new();
        let cells = cells(self.page, run.core).map(|(cell, _)| self.written.at(cell));
        for index in cells.flatten().take(NEAR).take_while(|_| self.may(1)) {
            let sign = &self.runs[index];
            let larger = !sign.marks.is_empty() && sign.size() >= LARGER * run.size();
            if larger && sign.place().meets(&run.core) && !near.contains(&index) {
                near.push(index);
                if near.len() == TEXTS {
                    break;
                }
            }
        }
        near.into_iter()
            .map(|index| self.letters_of(index))
            .collect()
    }

    /// The letters of a run among those that were looked at as paints.
    fn letters_of(&mut self, index: usize) -> Range<usize> {
        if let Some(known) = self.lettered.get(&index) {
            return known.clone();
        }
        let first = self.signs.len();
        let new = self.painted_letters(index);
        self.signs.extend(new);
        let new = first..self.signs.len();
        self.lettered.insert(index, new.clone());
        new
    }

    /// The letters of a run as paints, and how many paints lie under them. One
    /// without an outline in the file may be anywhere in its place.
    fn painted_letters(&self, index: usize) -> Vec<(usize, Paint)> {
        let run = &self.runs[index];
        let mark = run.marks.first().filter(|_| self.may(run.count * GLYPH));
        let Some(&(mut mark)) = mark else {
            return Vec::new();
        };
        if run.kind.coloured(self.doc) {
            mark = mark.unknown();
        }
        mark.partly |= !run.fills;
        let clip = || run.clip.as_deref().cloned().unwrap_or(Clip::new(self.page));
        let font = run.kind.font.as_deref().filter(|_| !run.kind.vertical());
        let letter = |glyph: &Glyph| {
            let text = run.kind.text(glyph);
            text.is_some_and(|text| text.contains(char::is_alphanumeric))
        };
        let mut found = Vec::new();
        run.kind.write(self.operands(run), |glyph| {
            if run.kind.blank(&glyph) || found.len() == SIGNS {
                return;
            }
            let place = |[x, y]: Point| {
                let x = glyph.pen + x * run.em * run.kind.stretch;
                on(&run.matrix, [x, run.kind.rise + y * run.em])
            };
            let outline = font.filter(|_| self.may(LOOK));
            let outline = outline.and_then(|font| font.outline(glyph.value, glyph.code.len()));
            let (lines, partly) = match outline {
                Some(lines) => (lines, false),
                // Most of the place of a letter is free.
                None if letter(&glyph) => return,
                None => {
                    let wide = glyph.width / (run.em * run.kind.stretch);
                    (vec![corners(Area([0.0, -0.3, wide, 1.0]))], true)
                }
            };
            let lines = lines
                .into_iter()
                .map(|line| line.into_iter().map(place).collect());
            let shape = Shape::new(lines.collect(), false);
            let clip = clip();
            let paint = Paint {
                area: shape.area.common(&clip.area),
                shape,
                clip,
                mark: Mark {
                    partly: partly || mark.partly,
                    ..mark
                },
                picture: None,
            };
            found.push((run.above, paint));
        });
        found
    }
}
