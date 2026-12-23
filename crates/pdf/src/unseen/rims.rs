//! Painted letters that do not show themselves, but whose outlines do.
//!
//! A headline can have letters in the colour of its ground with a line around
//! each of them, and a program can paint the shape of a letter over the letter.
//! A person reads both. The letter tells its outline and its place, so the line
//! must be that very one: whatever else is drawn there says something else.
use super::shape::Point;
use super::traced::Traced;
use super::{Walk, ENOUGH, LOOK};
use crate::fonts::FontInfo;
use std::collections::HashMap;

/// How far a line may lie beside the outline of its letter on average, in
/// heights of the font. A thick rim runs outside of it.
const NEAR: f32 = 0.06;
/// The parts of a letter that are looked for. More are a hatch.
const PARTS: usize = 64;

/// A closed line of a glyph, as long as its last number says.
struct Outline(Vec<(Point, f32)>);

/// The outlines of the glyphs for the codes of each font.
type Known = HashMap<(*const FontInfo, u16, usize), Option<Vec<Outline>>>;

fn far(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl Outline {
    fn new(points: Vec<Point>) -> Option<Self> {
        let first = *points.first()?;
        let mut long = 0.0;
        let mut last = first;
        let points = points.into_iter().chain([first]).map(|point| {
            long += far(last, point);
            last = point;
            (point, long)
        });
        let new = Self(points.collect());
        (new.long() > 0.0).then_some(new)
    }

    fn long(&self) -> f32 {
        self.0.last().map_or(0.0, |(_, long)| *long)
    }

    fn holds(&self, other: &Self) -> bool {
        let around = |line: &Self| {
            let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
            for (point, _) in &line.0 {
                for i in 0..2 {
                    low[i] = low[i].min(point[i]);
                    high[i] = high[i].max(point[i]);
                }
            }
            (low, high)
        };
        let ((a, b), (c, d)) = (around(self), around(other));
        (0..2).all(|i| a[i] <= c[i] && d[i] <= b[i]) && self.long() > other.long()
    }

    /// The point at a place along the line, which goes on with its beginning.
    fn at(&self, place: f32) -> Point {
        let place = place.rem_euclid(self.long());
        let next = self.0.partition_point(|(_, at)| *at < place);
        let next = next.clamp(1, self.0.len() - 1);
        let ((a, from), (b, to)) = (self.0[next - 1], self.0[next]);
        let part = if to > from {
            (place - from) / (to - from)
        } else {
            0.0
        };
        [0, 1].map(|i| a[i] + (b[i] - a[i]) * part)
    }

    /// The place along the line that is nearest to a point.
    fn nearest(&self, to: Point) -> f32 {
        let mut best = (f32::MAX, 0.0);
        for side in self.0.windows(2) {
            let ((a, from), (b, end)) = (side[0], side[1]);
            let way = [b[0] - a[0], b[1] - a[1]];
            let long = way[0] * way[0] + way[1] * way[1];
            let part = (to[0] - a[0]) * way[0] + (to[1] - a[1]) * way[1];
            let part = if long > 0.0 {
                (part / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let away = far(to, [a[0] + way[0] * part, a[1] + way[1] * part]);
            if away < best.0 {
                best = (away, from + (end - from) * part);
            }
        }
        best.1
    }

    /// Whether nine points at even distances along a closed line are points of
    /// this one, wherever that line begins and whichever way it goes.
    fn is(&self, spots: &[Point; 9]) -> bool {
        let first = self.nearest(spots[0]);
        let step = self.long() / 9.0;
        [step, -step].into_iter().any(|step| {
            let spots = spots.iter().enumerate();
            let away = spots.map(|(i, spot)| far(*spot, self.at(first + step * i as f32)));
            away.sum::<f32>() <= 9.0 * NEAR
        })
    }
}

impl Traced {
    /// Of each glyph of some painted texts whether its outline is drawn at its
    /// place.
    pub(super) fn rims(
        &self,
        walk: &Walk,
        runs: impl Iterator<Item = usize>,
    ) -> HashMap<usize, Vec<bool>> {
        let (mut found, mut known) = (HashMap::new(), Known::new());
        for index in runs {
            let run = &walk.runs[index];
            let Some(lines) = self.lines_at(index).filter(|lines| !lines.is_empty()) else {
                continue;
            };
            let font = run.kind.font.as_deref();
            let Some(font) = font.filter(|_| !run.kind.vertical()) else {
                continue;
            };
            let points = run.points.as_deref().unwrap_or_default();
            let mut read = Vec::with_capacity(run.count);
            let mut fine = Vec::with_capacity(run.count);
            run.kind.write(walk.operands(run), |glyph| {
                let shows = points.get(read.len()).copied().unwrap_or_default();
                if shows.count_ones() >= ENOUGH || run.kind.blank(&glyph) {
                    read.push(false);
                    fine.push(true);
                    return;
                }
                let key = (std::ptr::from_ref(font), glyph.value, glyph.code.len());
                let outlines = known.entry(key).or_insert_with(|| {
                    let path = walk.may(LOOK).then(|| font.outline(key.1, key.2))??;
                    let lines = path.into_iter().filter_map(Outline::new);
                    Some(lines.collect())
                });
                let drawn = outlines.as_ref().is_some_and(|outlines| {
                    let along = |at: Point| {
                        let x = glyph.pen / run.em + at[0] * run.kind.stretch;
                        [x, at[1]]
                    };
                    drawn(outlines, &lines, along, walk)
                });
                read.push(drawn);
                fine.push(drawn);
            });
            // The outlines of a part of a word are those of another one.
            for word in run.words(walk.operands(run)) {
                if fine[word.clone()].contains(&false) {
                    read[word].fill(false);
                }
            }
            found.insert(index, read);
        }
        found
    }
}

/// Whether each outer line of a glyph is among some that are drawn. The inner
/// ones are filled by a thick rim.
fn drawn(
    outlines: &[Outline],
    lines: &[[Point; 9]],
    along: impl Fn(Point) -> Point,
    walk: &Walk,
) -> bool {
    if outlines.is_empty() || outlines.len() > PARTS {
        return false;
    }
    let within = |line: &Outline| outlines.iter().any(|other| other.holds(line));
    let outer = outlines.iter().filter(|line| !within(line));
    let mut outer = outer.map(|line| {
        let points = line.0.iter().map(|(point, _)| along(*point));
        Outline::new(points.collect())
    });
    outer.all(|line| {
        line.is_some_and(|line| {
            let mut lines = lines.iter().take_while(|_| walk.may(2 * line.0.len()));
            lines.any(|spots| line.is(spots))
        })
    })
}
