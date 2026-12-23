//! What stands near a place of a page.
use super::signs::Class;
use super::walk::{Box4, Page};
use super::zones::Zone;
use std::collections::HashMap;

/// The signs and lines of a page by the squares that they touch.
pub(super) struct Near<'a> {
    page: &'a Page,
    /// The side of a square.
    step: f32,
    glyphs: HashMap<(i32, i32), Vec<usize>>,
    rules: HashMap<(i32, i32), Vec<usize>>,
}

/// How many squares one sign can lie in, and how many of them, and of the
/// signs in each, are looked at for one place.
const SQUARES: usize = 400;
const SIGNS: usize = 200;

impl<'a> Near<'a> {
    pub fn new(page: &'a Page, step: f32) -> Self {
        let mut near = Self {
            page,
            step: step.max(1.0),
            glyphs: HashMap::new(),
            rules: HashMap::new(),
        };
        for (at, glyph) in page.glyphs.iter().enumerate() {
            for square in near.squares(&glyph.ink) {
                near.glyphs.entry(square).or_default().push(at);
            }
        }
        for (at, rule) in page.rules.iter().enumerate() {
            for square in near.squares(rule) {
                near.rules.entry(square).or_default().push(at);
            }
        }
        near
    }

    fn squares(&self, area: &Box4) -> Vec<(i32, i32)> {
        let of = |v: f32| (v / self.step).floor().clamp(-1e6, 1e6) as i32;
        let (columns, rows) = (of(area[0])..=of(area[2]), of(area[1])..=of(area[3]));
        rows.flat_map(|row| columns.clone().map(move |column| (column, row)))
            .take(SQUARES)
            .collect()
    }

    /// The signs and the lines that touch an area.
    fn within(&self, area: &Box4) -> (Vec<usize>, Vec<usize>) {
        let touch = |other: &Box4| {
            other[0] < area[2] && other[2] > area[0] && other[1] < area[3] && other[3] > area[1]
        };
        let (mut glyphs, mut rules) = (Vec::new(), Vec::new());
        for square in self.squares(area) {
            let signs = self.glyphs.get(&square).into_iter().flatten().take(SIGNS);
            glyphs.extend(signs.filter(|&&g| touch(&self.page.glyphs[g].ink)));
            let lines = self.rules.get(&square).into_iter().flatten().take(SIGNS);
            rules.extend(lines.filter(|&&r| touch(&self.page.rules[r])));
        }
        for all in [&mut glyphs, &mut rules] {
            all.sort_unstable();
            all.dedup();
        }
        (glyphs, rules)
    }

    /// The sign that a line nearly touches: it is drawn over it, or under it.
    pub fn touched(&self, rule: &Box4) -> Option<usize> {
        let room = 0.5 * self.step;
        let around = [rule[0], rule[1] - room, rule[2], rule[3] + room];
        let (glyphs, _) = self.within(&around);
        let gap = |&g: &usize| {
            let glyph = &self.page.glyphs[g];
            let (ink, size) = (glyph.ink, glyph.size);
            let middle = (ink[0] + ink[2]) / 2.0;
            let gap = if (ink[1] + ink[3]) / 2.0 < rule[1] {
                rule[1] - ink[3]
            } else {
                ink[1] - rule[3]
            };
            let covered = middle > rule[0] - 0.05 * size && middle < rule[2] + 0.05 * size;
            (covered && gap > -0.12 * size && gap < 0.3 * size).then_some((gap.max(0.0), g))
        };
        let gaps = glyphs.iter().filter_map(gap);
        gaps.min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, g)| g)
    }

    /// The larger sign that a small one, whose pen begins here, is a script
    /// of. `hangs` tells the signs whose baseline says nothing.
    pub fn base(&self, small: usize, hangs: impl Fn(usize) -> bool) -> Option<usize> {
        let glyph = &self.page.glyphs[small];
        let (x, y, size) = (glyph.x, glyph.y, glyph.size);
        let around = [
            x - 0.8 * size,
            y - 1.6 * size,
            x + 0.2 * size,
            y + 1.2 * size,
        ];
        let (glyphs, _) = self.within(&around);
        let off = |&g: &usize| {
            let base = &self.page.glyphs[g];
            let class = base.form.sign.as_ref()?.class;
            let across = (x - base.end) / base.size;
            let near = base.size > 1.15 * size && base.x < x && across > -0.15 && across < 0.3;
            if class == Class::Accent || !near {
                return None;
            }
            if hangs(g) {
                let (low, high) = (
                    base.ink[1] - 0.35 * base.size,
                    base.ink[3] + 0.1 * base.size,
                );
                return (y > low && y < high).then_some((across.abs(), g));
            }
            let up = (y - base.y) / base.size;
            let usual = (up - 0.4).abs().min((up + 0.2).abs());
            (up > -0.5 && up < 0.8).then_some((across.abs() + usual, g))
        };
        let offs = glyphs.iter().filter_map(off);
        offs.min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, g)| g)
    }

    /// The sign that an accent stands over.
    pub fn below(&self, accent: usize) -> Option<usize> {
        let ink = self.page.glyphs[accent].ink;
        let room = 0.8 * self.step;
        let (glyphs, _) = self.within(&[ink[0], ink[1] - room, ink[2], ink[3]]);
        let middle = (ink[0] + ink[2]) / 2.0;
        let gap = |&g: &usize| {
            let base = &self.page.glyphs[g];
            let class = base.form.sign.as_ref()?.class;
            let gap = (ink[1] - base.ink[3]) / base.size;
            let across = ((base.ink[0] + base.ink[2]) / 2.0 - middle).abs();
            let half = (ink[2] - ink[0]).max(base.ink[2] - base.ink[0]) / 2.0;
            let near = class != Class::Accent && gap > -0.25 && gap < 0.65 && across < half;
            near.then_some((gap.abs(), g))
        };
        let gaps = glyphs.iter().filter_map(gap);
        gaps.min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, g)| g)
    }

    /// The formulas beside which a sign or a line was left that looks like a
    /// part of them: inside, or small and close to one of their signs.
    pub fn left(&self, zones: &[Zone]) -> Vec<bool> {
        let mut owner = vec![usize::MAX; self.page.glyphs.len()];
        let mut lines = vec![usize::MAX; self.page.rules.len()];
        for (at, zone) in zones.iter().enumerate() {
            zone.glyphs
                .iter()
                .chain(&zone.number)
                .for_each(|&g| owner[g] = at);
            zone.rules.iter().for_each(|&r| lines[r] = at);
        }
        let left = |(at, zone): (usize, &Zone)| {
            zone.glyphs.iter().any(|&g| {
                let glyph = &self.page.glyphs[g];
                let room = 0.16 * zone.size;
                let ink = glyph.ink;
                let around = [
                    ink[0] - 0.4 * room,
                    ink[1] - room,
                    ink[2] + room,
                    ink[3] + room,
                ];
                let (glyphs, rules) = self.within(&around);
                let small = |&other: &usize| {
                    let sign = &self.page.glyphs[other];
                    let inside = {
                        let (x, y) = (
                            (sign.ink[0] + sign.ink[2]) / 2.0,
                            (sign.ink[1] + sign.ink[3]) / 2.0,
                        );
                        x > ink[0] && x < ink[2] && y > ink[1] && y < ink[3]
                    };
                    let class = sign.form.sign.as_ref().map(|sign| sign.class);
                    let large = glyph
                        .form
                        .sign
                        .as_ref()
                        .is_some_and(|sign| sign.class == Class::Large);
                    // The scripts of the lines above and below come near as well.
                    let off = (sign.y - zone.base) / zone.size;
                    let accent = class == Some(Class::Accent);
                    let own = accent || large || (off > -0.6 && off < 0.7);
                    let over =
                        || accent && self.below(other).is_some_and(|letter| owner[letter] == at);
                    let near = inside || (own && sign.size < 0.86 * zone.size) || over();
                    owner[other] != at && class.is_some() && near
                };
                let line = |&other: &usize| {
                    let rule = self.page.rules[other];
                    let middle = (ink[0] + ink[2]) / 2.0;
                    lines[other] != at && middle > rule[0] && middle < rule[2]
                };
                glyphs.iter().any(small) || rules.iter().any(line)
            })
        };
        zones.iter().enumerate().map(left).collect()
    }
}
