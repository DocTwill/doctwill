//! What a picture shows at the place of a text.
//!
//! A program can paint a scan over the text that was read from it. Such a text is seen,
//! though nothing of it shows, as the picture has the same words. A photo, a white sheet
//! or the new version of a page can lie over a text too, and then nobody sees it. Only the
//! pixels tell the two apart: where a picture shows a text, there is ink at its letters,
//! and little at its blanks and between its lines.
use super::shape::{cells, on, Area, Point};
use super::{Glyph, Ground, Near, Paint, Run, Seen, Walk, LAYER, SAME};
use std::collections::BTreeMap;

/// How far a place is from the paper that has ink, where 1 is from black to white.
const FAR: f32 = 0.2;
/// The part of the places in the letters of a text that have ink where a picture shows it,
/// and how much more ink there is than beside them.
const INK: f32 = 0.08;
const MORE: f32 = 2.5;
/// A place with less ink is empty.
const EMPTY: f32 = 0.02;
/// Fewer letters tell nothing. So many of a string, and of all under one picture, are
/// looked at.
const LETTERS: usize = 8;
const FEW: usize = 3;
const STRING: usize = 64;
const PICTURE: usize = 2000;
/// The rows of places between two lines, in heights of the font.
const BETWEEN: [f32; 2] = [-0.3, 0.9];

/// Texts and the pictures over each, by the sides of the last picture.
type Pictured<'a> = BTreeMap<[i64; 2], Vec<(usize, Vec<Near<'a>>)>>;

/// How many places of a picture have ink, and of how many: in the letters of a text, in its
/// blanks and between its lines.
#[derive(Clone, Copy, Default)]
struct Print {
    letters: usize,
    ink: [usize; 2],
    blanks: [usize; 2],
    between: [usize; 2],
}

impl Print {
    fn add(&mut self, other: &Self) {
        self.letters += other.letters;
        let pairs = [
            (&mut self.ink, other.ink),
            (&mut self.blanks, other.blanks),
            (&mut self.between, other.between),
        ];
        for (own, other) in pairs {
            own[0] += other[0];
            own[1] += other[1];
        }
    }

    fn part([ink, all]: [usize; 2]) -> f32 {
        ink as f32 / all.max(1) as f32
    }

    /// Whether the picture shows the text. Where lines are close, the one below reaches
    /// into the room between them, so the blanks can tell it as well.
    fn is_text(&self) -> bool {
        let ink = Self::part(self.ink);
        let less = |places: [usize; 2]| places[1] >= 9 * LETTERS && Self::part(places) * MORE < ink;
        self.letters >= LETTERS && ink >= INK && (less(self.between) || less(self.blanks))
    }

    /// Whether the picture has nothing at the place of the text. A few letters would leave ink
    /// at some of their places.
    fn is_empty(&self) -> bool {
        self.letters >= LETTERS && Self::part(self.ink) < EMPTY
            || self.letters >= FEW && self.ink[0] == 0
    }
}

impl Run {
    /// Six places beside a glyph, between its line and the next ones.
    fn beside(&self, glyph: &Glyph) -> [Point; 6] {
        std::array::from_fn(|i| {
            let (part, side) = (0.2 + 0.3 * (i % 3) as f32, BETWEEN[i / 3] * self.em);
            let point = match self.kind.vertical() {
                true => [side - 0.3 * self.em, glyph.pen + glyph.step * part],
                false => [glyph.pen + glyph.width * part, self.kind.rise + side],
            };
            on(&self.matrix, point)
        })
    }
}

/// Sampled points can fall on either side of a gap between two
/// pictures. Only treat adjacent strips as one opaque surface if
/// together they span the line, including ascenders and descenders.
fn continuous(pictures: &[Near], area: &Area) -> bool {
    let [l, b, r, t] = area.0;
    let mut next = b;
    let mut strips: Vec<_> = pictures
        .iter()
        .filter_map(|p| {
            let [left, bottom, right, top] = p.paint().area.0;
            (left <= l && r <= right).then_some((bottom, top))
        })
        .collect();
    strips.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (bottom, top) in strips {
        if bottom > next {
            break;
        }
        next = next.max(top);
        if next >= t {
            return true;
        }
    }
    false
}

impl Walk<'_> {
    /// Judge painted texts by the pictures at their places.
    pub(super) fn ask_pictures(&mut self) {
        if !self.pictured || self.traced.is_some() {
            return;
        }
        self.hide_unprinted();
    }

    /// What some pictures show at a text. None if their pixels cannot be had.
    fn print(&self, run: &Run, pictures: &[Near]) -> Option<Print> {
        // Never let a prefix decide the fate of the rest of a long line.
        if run.count > STRING {
            return None;
        }
        // A clipped mosaic can put many nearby records over each point.
        // Include the cost of testing the clip and cap the work before
        // sampling, even when a record consists entirely of blanks.
        let cost: usize = pictures.iter().map(|p| 1 + p.paint().points()).sum();
        let work = run.count.saturating_mul(PLACES * 2).saturating_mul(cost);
        if work > self.patience.get() / 4 || !self.may(work) {
            return None;
        }
        let (mut ink, mut blanks, mut between) = (Vec::new(), Vec::new(), Vec::new());
        let (mut letters, mut known) = (0, true);
        let pixel = |point: Point| {
            let mut pictures = pictures.iter().map(Near::paint);
            self.pixel(pictures.find(|paint| paint.holds(point))?, point)
        };
        // Beside the picture there is nothing to see.
        let held = |point: &Point| pictures.iter().any(|near| near.paint().holds(*point));
        run.kind.write(self.operands(run), |glyph| {
            if !known || letters == STRING || blanks.len() >= 9 * STRING {
                return;
            }
            let mut look = |points: &[Point], found: &mut Vec<f32>| {
                for point in points.iter().filter(|point| held(point)) {
                    match pixel(*point) {
                        Some([r, g, b]) => found.push(0.3 * r + 0.59 * g + 0.11 * b),
                        None => known = false,
                    }
                }
            };
            if run.kind.blank(&glyph) {
                return look(&run.spots(&glyph), &mut blanks);
            }
            // A dot or a dash can lie between the places.
            let text = run.kind.text(&glyph);
            if text.is_some_and(|text| !text.contains(char::is_alphanumeric)) {
                return;
            }
            letters += 1;
            look(&run.spots(&glyph), &mut ink);
            look(&run.beside(&glyph), &mut between);
        });
        // A small banner or strip through the middle is no evidence
        // about the portions of the letters that lie outside it.
        if !known || ink.len() != 9 * letters || between.len() != 6 * letters || !self.may(0) {
            return None;
        }
        let mut paper: Vec<f32> = between.iter().chain(&blanks).copied().collect();
        paper.sort_by(f32::total_cmp);
        let paper = paper.get(paper.len() / 2).copied()?;
        let count = |places: &[f32]| {
            let far = places.iter().filter(|light| (*light - paper).abs() > FAR);
            [far.count(), places.len()]
        };
        Some(Print {
            letters,
            ink: count(&ink),
            blanks: count(&blanks),
            between: count(&between),
        })
    }

    /// The pictures that lie over all of a text and let nothing through, the last one first.
    /// A scan can be painted in stripes, and through a clip that leaves places free. They are
    /// painted after `above` others. None if a stencil or a picture with a mask lies on them:
    /// the letters of many scans are one, over a picture of the empty paper. Nor may anything
    /// else lie there without `above`, such as a bar over a name.
    fn pictures_over(
        &self,
        index: usize,
        area: &Area,
        above: Option<usize>,
    ) -> Option<Vec<Near<'_>>> {
        let bare = above.is_none();
        let above = above.unwrap_or(0);
        let is_picture = |paint: &Paint| paint.picture.is_some() && self.is_dense(paint);
        let (cell, _) = cells(self.page, *area).next()?;
        let mut later = self.painted.at(cell);
        let mut later = later
            .by_ref()
            .take_while(|paint| *paint >= above && self.may(1));
        if !later.any(|paint| is_picture(&self.paints[paint])) {
            return None;
        }
        // A horizontal strip may end inside the line. Ask for the ink
        // between lines from the adjoining strips as well.
        let run = &self.runs[index];
        let padding = run.size() * 0.65;
        let [l, b, r, t] = area.0;
        let sample = Area([l - padding, b - padding, r + padding, t + padding]);
        let Ground(near) = self.ground(&sample);
        let mut pictures = Vec::new();
        for (turn, near) in near {
            let paint = near.paint();
            if turn < Ground::after(above) || paint.mark.alpha <= SAME {
                continue;
            }
            if !paint.meets(area) {
                if is_picture(paint) && paint.meets(&sample) {
                    pictures.push(near);
                }
                continue;
            }
            match paint.picture {
                Some(_) if self.is_dense(paint) => {}
                None if !bare => continue,
                _ => return None,
            }
            let covers = paint.covers(&sample);
            pictures.push(near);
            if covers {
                return Some(pictures);
            }
        }
        let points: usize = pictures.iter().map(|near| 1 + near.paint().points()).sum();
        let count = self.runs[index].count;
        let work = count.saturating_mul(9).saturating_mul(points);
        if points == 0 || work > self.patience.get() / 4 || !self.may(work) {
            return None;
        }
        if pictures.len() > 1 {
            let rise = 0.35 * run.size();
            if pictures.len() > STRING || !continuous(&pictures, &Area([l, b - rise, r, t + rise]))
            {
                return None;
            }
        }
        let mut spots = self.spots(index).into_iter().flatten();
        let held = |point| pictures.iter().any(|near| near.paint().holds(point));
        spots.all(held).then_some(pictures)
    }

    /// Texts under pictures, sorted by the pictures. The stripes of one are as wide as each
    /// other.
    fn pictured(&self, texts: impl Iterator<Item = (usize, Area, Option<usize>)>) -> Pictured<'_> {
        let mut under: Pictured = BTreeMap::new();
        for (index, area, above) in texts {
            if let Some(pictures) = self.pictures_over(index, &area, above) {
                let [x0, _, x1, _] = pictures[0].paint().area.0;
                let sides = [x0, x1].map(|x| x.round() as i64);
                under.entry(sides).or_default().push((index, pictures));
            }
        }
        under
    }

    /// Take away the painted texts under a picture that shows something else.
    fn hide_unprinted(&mut self) {
        let painted = self.runs.iter().enumerate();
        let painted = painted.filter(|(_, run)| !run.layer && !run.clips && run.core.size() > 0.0);
        let under = self.pictured(painted.map(|(index, run)| (index, run.core, Some(run.above))));
        let gone = under.into_values().flat_map(|texts| self.unprinted(&texts));
        for index in gone.collect::<Vec<_>>() {
            self.take_away(index);
        }
    }

    /// Ink and the blank beside it each need enough pixels of their own.
    /// A coarse thumbnail cannot disprove a scan's text layer.
    fn pixels_for_letters(&self, run: &Run, pictures: &[Near]) -> bool {
        let size = run.size() * 0.5;
        pictures
            .iter()
            .all(|p| self.over(p.paint(), size) == Some(Seen::Picture))
    }

    /// Those of some texts under a picture that it does not show.
    fn unprinted(&self, texts: &[(usize, Vec<Near>)]) -> Vec<usize> {
        let texts: Vec<_> = texts
            .iter()
            .filter(|(i, pictures)| self.pixels_for_letters(&self.runs[*i], pictures))
            .collect();
        let mut gone = Vec::new();
        let (mut all, mut prints) = (Print::default(), Vec::new());
        for (run, pictures) in &texts {
            if all.letters >= PICTURE {
                break;
            }
            let Some(print) = self.print(&self.runs[*run], pictures) else {
                return gone;
            };
            all.add(&print);
            prints.push(print);
        }
        let shows = all.is_text();
        // A few letters tell nothing but that their place is empty.
        if !shows && all.letters < LETTERS && !all.is_empty() {
            return gone;
        }
        let hides = |place: usize| match prints.get(place) {
            Some(print) if shows => print.is_empty(),
            Some(print) => !print.is_text(),
            // A run that could not be examined is not known to be hidden.
            None => false,
        };
        let hidden = texts.iter().enumerate();
        let hidden = hidden.filter(|(place, _)| hides(*place));
        gone.extend(hidden.map(|(_, (run, _))| *run));
        gone
    }

    /// Leave out what is no text layer, though it is not painted and lies over a picture: a few
    /// words at an empty place. The pictures of whole pages are not looked at for that, as it
    /// would take as much time as all the rest.
    pub(super) fn leave_empty_places(&self, scanned: &mut [Option<Vec<bool>>]) {
        let read = |read: &Vec<bool>| read.contains(&true);
        let layer = |(index, scanned): (usize, &Option<Vec<bool>>)| {
            scanned.as_ref().is_some_and(read).then_some(index)
        };
        let layer: Vec<_> = scanned.iter().enumerate().filter_map(layer).collect();
        let letters: usize = layer.iter().map(|run| self.runs[*run].count).sum();
        if letters >= LAYER {
            return;
        }
        for index in layer {
            let run = &self.runs[index];
            let print = self.pictures_over(index, &run.core, None);
            let print = print
                .filter(|pictures| self.pixels_for_letters(run, pictures))
                .and_then(|pictures| self.print(run, &pictures));
            if print.is_some_and(|print| print.is_empty()) {
                scanned[index] = Some(vec![false; run.count]);
            }
        }
    }
}

/// How many places of a picture are looked at for a letter.
const PLACES: usize = 15;
