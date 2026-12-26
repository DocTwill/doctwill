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
    /// Each stretch of three letters meets visible ink, without a solid bar.
    has_ink: bool,
    paper: f32,
    ink: [usize; 2],
    blanks: [usize; 2],
    between: [usize; 2],
}

/// A scan of a different article can have the same lines and word
/// boundaries. The rises and tails of letters must also agree with the
/// pixels. Count the unexpected strokes and the missing ones separately.
#[derive(Default)]
struct Strokes {
    expected: usize,
    matched: usize,
    bare: usize,
    extra: usize,
}

impl Strokes {
    fn see(&mut self, expected: bool, ink: bool) {
        if expected {
            self.expected += 1;
            self.matched += usize::from(ink);
        } else {
            self.bare += 1;
            self.extra += usize::from(ink);
        }
    }
    fn add(&mut self, other: &Self) {
        self.expected += other.expected;
        self.matched += other.matched;
        self.bare += other.bare;
        self.extra += other.extra;
    }
    fn agrees(&self) -> bool {
        self.expected >= LAYER / 10
            && self.bare >= LAYER / 2
            && self.matched * 4 >= self.expected * 3
            && self.extra * 8 <= self.bare
    }
}

/// A clipped article can agree everywhere except at one word. The same
/// rasterized letter must have the same spelling elsewhere in the image.
/// Compare the ink itself, without interpreting a glyph from the picture.
type Outlines = Vec<(u8, Vec<u64>)>;

fn corroborated(items: &[(usize, Area)], forms: &BTreeMap<usize, Outlines>) -> Vec<(usize, Area)> {
    let mut seen = BTreeMap::<&[u64], usize>::new();
    let mut letters = [0usize; 128];
    let mut same = BTreeMap::<(u8, &[u64]), usize>::new();
    for (index, _) in items {
        let Some(shapes) = forms.get(index) else {
            continue;
        };
        for (c, shape) in shapes {
            letters[*c as usize] += 1;
            *seen.entry(shape).or_default() += 1;
            *same.entry((*c, shape)).or_default() += 1;
        }
    }
    let mut accepted = Vec::new();
    let mut confirmed = 0;
    for &(index, area) in items {
        let Some(shapes) = forms.get(&index) else {
            continue;
        };
        let mut alone = 0;
        let agrees = shapes.iter().all(|(c, shape)| {
            let n = same[&(*c, shape.as_slice())];
            let uses = seen[shape.as_slice()];
            let printed = letters[*c as usize];
            if n == 1 {
                alone += 1;
                // A rare letter is possible in a word with other
                // confirmed letters, never a conflicting spelling.
                return uses == 1 && printed == 1 && alone == 1 && shapes.len() >= 3;
            }
            n * 2 > uses && n * 2 > printed
        });
        if agrees {
            confirmed += shapes.len() - alone;
            accepted.push((index, area));
        }
    }
    if confirmed < LAYER / 2 {
        accepted.clear();
    }
    accepted
}

/// The words of two clipped articles cannot both describe the same
/// print. Keep conflicting records out even when their middles coincide.
fn conflicting(items: &mut [(usize, Area)]) -> bool {
    items.sort_unstable_by(|a, b| a.1 .0[1].total_cmp(&b.1 .0[1]));
    for line in items.chunk_by_mut(|a, b| {
        let [_, y, _, top] = a.1 .0;
        let [_, z, _, end] = b.1 .0;
        z - y < (top - y).min(end - z) * 0.5
    }) {
        line.sort_unstable_by(|a, b| a.1 .0[0].total_cmp(&b.1 .0[0]));
        if line.windows(2).any(|pair| pair[0].1.meets(&pair[1].1)) {
            return true;
        }
    }
    false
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
        self.clipped_scans();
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
        let (mut missing, mut solid) = (0, 0);
        let has_ink = ink.as_chunks::<9>().0.iter().all(|samples| {
            let black = count(samples)[0];
            solid = if black == 9 { solid + 1 } else { 0 };
            if black > 0 {
                missing = 0;
            } else {
                missing += 1;
            }
            missing < FEW && solid < 2
        });
        Some(Print {
            letters,
            has_ink,
            paper,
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

    /// Sample the parts above and below the body of lower-case
    /// letters. These positions are relative to this run's own baseline.
    /// Leave scripts and directions without this evidence to OCR.
    fn strokes(&self, run: &Run, paint: &Paint, paper: f32) -> Option<Strokes> {
        if run.kind.vertical()
            || run.matrix.a <= 0.
            || run.matrix.d <= 0.
            || run.matrix.b != 0.
            || run.matrix.c != 0.
        {
            return None;
        }
        let work = run
            .count
            .saturating_mul(18)
            .saturating_mul(1 + paint.points());
        if work > self.patience.get() / 4 || !self.may(work) {
            return None;
        }
        let mut found = Strokes::default();
        let mut known = true;
        run.kind.write(self.operands(run), |glyph| {
            if !known || run.kind.blank(&glyph) {
                return;
            }
            let Some(text) = run.kind.text(&glyph) else {
                known = false;
                return;
            };
            let mut chars = text.chars();
            let Some(c) = chars.next() else {
                known = false;
                return;
            };
            if chars.next().is_some() || c.is_alphanumeric() && !c.is_ascii_alphabetic() {
                known = false;
                return;
            }
            if !c.is_ascii_alphabetic() {
                return;
            }
            let seen = |height: f32| -> Option<bool> {
                for k in 1..=9 {
                    let x = glyph.pen + glyph.width * (k as f32 / 10.);
                    let y = run.kind.rise + height * run.em;
                    let pt = on(&run.matrix, [x, y]);
                    if !paint.holds(pt) {
                        return None;
                    }
                    let [r, g, b] = self.pixel(paint, pt)?;
                    if (0.3 * r + 0.59 * g + 0.11 * b - paper).abs() > FAR {
                        return Some(true);
                    }
                }
                Some(false)
            };
            let high = c.is_ascii_uppercase() || "bdfhiklt".contains(c);
            let low = "gjpqy".contains(c);
            if let (Some(up), Some(down)) = (seen(0.63), seen(-0.09)) {
                found.see(high, up);
                found.see(low, down);
            } else {
                known = false;
            }
        });
        (known && self.may(0)).then_some(found)
    }

    /// Separate the printed glyphs at clear columns of paper. Keep
    /// the heights of their strokes relative to the same baseline.
    /// Touching or indistinct letters cannot establish this identity.
    fn outlines(&self, run: &Run, paint: &Paint, paper: f32) -> Option<Outlines> {
        let (id, picture) = self.picture_of(paint)?;
        let m = &picture.place;
        if m.b != 0. || m.c != 0. || m.a <= 0. || m.d <= 0. || run.em <= 0. {
            return None;
        }
        let shown = self.shown.borrow();
        let image = shown.get(&id)?.image.as_ref()?;
        let [width, height] = image.size;
        let mut letters = Vec::new();
        let (mut begin, mut end) = (f32::INFINITY, f32::NEG_INFINITY);
        let mut known = true;
        run.kind.write(self.operands(run), |g| {
            if !known || run.kind.blank(&g) {
                return;
            }
            let Some(text) = run.kind.text(&g) else {
                known = false;
                return;
            };
            let [c] = text.as_bytes() else {
                known = false;
                return;
            };
            if !c.is_ascii_alphabetic() || g.width <= 0. {
                known = false;
                return;
            }
            letters.push(*c);
            begin = begin.min(g.pen);
            end = end.max(g.pen + g.width);
        });
        if !known || letters.is_empty() {
            return None;
        }
        let along = |x| on(&run.matrix, [x, run.kind.rise]);
        let [x, y] = super::in_unit_square(m, along(begin));
        let [right, _] = super::in_unit_square(m, along(end));
        let em = run.size() / m.d * height as f32;
        let base = (1. - y) * height as f32;
        let start = (x * width as f32).floor().max(0.) as u32;
        let stop = (right * width as f32).ceil().min(width as f32) as u32;
        let top = (base - 0.83 * em).floor().max(0.) as u32;
        let bottom = (base + 0.25 * em).ceil().min(height as f32) as u32;
        let w = stop.checked_sub(start)? as usize;
        let h = bottom.checked_sub(top)? as usize;
        if !(8..=64).contains(&h)
            || w < letters.len() * 2
            || w > letters.len() * 64
            || !self.may(w * h * super::PIXEL)
        {
            return None;
        }
        let mut ink = Vec::with_capacity(w);
        for x in start..stop {
            let mut bits = 0u64;
            for y in top..bottom {
                let [r, g, b] = image.at(self.doc, x, y)?.map(f32::from);
                let light = (0.3 * r + 0.59 * g + 0.11 * b) / 255.;
                if (light - paper).abs() > 0.5 {
                    bits |= 1 << (y - top);
                }
            }
            ink.push(bits);
        }
        let parts = ink.split(|col| *col == 0).filter(|p| !p.is_empty());
        let mut forms = Vec::with_capacity(letters.len());
        let mut letters = letters.into_iter();
        for part in parts {
            forms.push((letters.next()?, part.to_vec()));
        }
        letters.next().is_none().then_some(forms)
    }

    /// A press clipping can keep the original article outside a clip and
    /// paint a scan of it instead. Require a whole block of matching ink
    /// and evidence local to each run. A different paint on top (including
    /// an opaque bar), a partial clip or a mask cannot qualify.
    fn clipped_scans(&mut self) {
        let none = |p: &[u16]| p.iter().all(|v| *v == 0);
        let mut groups = BTreeMap::new();
        let mut forms = BTreeMap::new();
        let mut total = 0;
        for (i, run) in self.runs.iter().enumerate() {
            let Some(clip) = run.clip.as_deref() else {
                continue;
            };
            if run.layer
                || run.clips
                || run.copy
                || run.bare.is_some()
                || run.masked
                || run.veil.is_some()
                || run.count == 0
                || run.count > STRING
                || self.too_small(run)
                || !run.cut.as_deref().is_some_and(none)
                || !run.points.as_deref().is_some_and(none)
            {
                continue;
            }
            let work = run.count.saturating_mul(9).saturating_mul(1 + clip.points);
            if work > self.patience.get() / 4 || !self.may(work) {
                break;
            }
            let spots = self.spots(i);
            let area = Area::around(spots.iter().flatten().copied());
            if !self.page.covers(&area) || spots.iter().flatten().any(|&p| clip.holds(p)) {
                continue;
            }
            let Some(pictures) = self.pictures_over(i, &area, None) else {
                continue;
            };
            let Some(top) = pictures.iter().find(|p| p.paint().meets(&area)) else {
                continue;
            };
            let top = top.paint();
            if !top.covers(&area) || self.over(top, run.size() * 0.5) != Some(Seen::Picture) {
                continue;
            }
            let Some((id, picture)) = self.picture_of(top) else {
                continue;
            };
            let m = &picture.place;
            let key = (
                id.id,
                id.r#gen,
                [m.a, m.b, m.c, m.d, m.e, m.f].map(f32::to_bits),
            );
            let Some(print) = self.print(run, &pictures) else {
                continue;
            };
            let (all, strokes, shown) = groups
                .entry(key)
                .or_insert_with(|| (Print::default(), Strokes::default(), Vec::new()));
            all.add(&print);
            // Do not let the words around an empty line vouch for it.
            if print.letters > 0
                && print.ink[1] == 9 * print.letters
                && (INK..0.9).contains(&Print::part(print.ink))
                && Print::part(print.between) <= EMPTY
                && Print::part(print.blanks) <= EMPTY
                && print.has_ink
            {
                if let Some(profile) = self.strokes(run, top, print.paper) {
                    strokes.add(&profile);
                    let missed = profile.expected - profile.matched + profile.extra;
                    if missed <= 1 + print.letters / 4 {
                        if let Some(ink) = self.outlines(run, top, print.paper) {
                            forms.insert(i, ink);
                        }
                        shown.push((i, area));
                    }
                }
            }
            total += run.count;
            if total >= 8 * PICTURE {
                break;
            }
        }
        for (all, strokes, mut shown) in groups.into_values() {
            if all.letters < LAYER
                || !all.is_text()
                || Print::part(all.between) > EMPTY
                || !strokes.agrees()
                || conflicting(&mut shown)
            {
                continue;
            }
            for (i, area) in corroborated(&shown, &forms) {
                let run = &mut self.runs[i];
                (run.points, run.cut, run.pale, run.core) = (None, None, None, area);
            }
        }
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
