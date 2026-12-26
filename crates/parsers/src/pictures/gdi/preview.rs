//! Visibility evidence for a PDF stored alongside an EMF's outlined text.
//! A chart marker or border can cross a clip elsewhere on the drawing.
//! Compare each PDF character with a distinct, wholly visible filled path.

use super::*;
use doctwill_pdf::{PdfDocument, layout::TextChar};
use sight::{Span, meet};
use tiny_skia::PathSegment;

// Bound the retained geometry, the comparison of cells with paths and
// the small coverage masks independently of the drawing's resolution.
const POINTS: usize = 65_536;
const PATHS: usize = 4096;
const GLYPHS: usize = 2048;
const PAIRS: usize = 1 << 21;
const SIDE: u32 = 12;

struct Paint {
    bounds: Span,
    // Strokes, clipped outlines and uncertain paint can obstruct a
    // character, but cannot establish that the character is present.
    fill: Option<(Path, FillRule, [u8; 3])>,
    border: Option<Border>,
}

struct Border {
    path: Path,
    radius: f32,
    interior: Option<Span>,
}

fn expanded([l, t, r, b]: Span, by: f32) -> Span {
    [l - by, t - by, r + by, b + by]
}

/// The box of a stroked path also contains the empty interior of a
/// frame. Reject a segment only when an axis or its supporting line
/// strictly separates it from the ink, including the pen's reach.
fn crosses(a: Point, b: Point, [l, t, r, d]: Span) -> bool {
    if a.x.max(b.x) < l || a.x.min(b.x) > r || a.y.max(b.y) < t || a.y.min(b.y) > d {
        return false;
    }
    let (x, y) = (f64::from(a.x), f64::from(a.y));
    let (dx, dy) = (f64::from(b.x) - x, f64::from(b.y) - y);
    let sides = [(l, t), (r, t), (r, d), (l, d)]
        .map(|(u, v)| dx * (f64::from(v) - y) - dy * (f64::from(u) - x));
    !sides.iter().all(|s| *s > 0.) && !sides.iter().all(|s| *s < 0.)
}

impl Border {
    fn touches(&self, ink: Span, work: &mut usize) -> Option<bool> {
        *work = work.checked_sub(self.path.len())?;
        let guard = expanded(ink, self.radius);
        let mut first = None;
        let mut last = None;
        for segment in self.path.segments() {
            let to = match segment {
                PathSegment::MoveTo(p) => {
                    first = Some(p);
                    last = Some(p);
                    continue;
                }
                PathSegment::LineTo(p) => p,
                PathSegment::Close => first?,
                // A curve's control box remains a possible obstruction.
                _ => return Some(true),
            };
            if crosses(last?, to, guard) {
                return Some(true);
            }
            last = Some(to);
        }
        Some(false)
    }
}

pub(super) struct Paths<'a> {
    pdf: &'a [u8],
    frame: Point,
    path: Option<PathBuilder>,
    ended: bool,
    room: usize,
    paints: Vec<Paint>,
}

impl<'a> Paths<'a> {
    pub(super) fn new(opened: &Opened, stand: Stand, pdf: &'a [u8]) -> Option<Self> {
        if !opened.framed
            || !opened.ends
            || opened.inconsistent
            || opened.dual
            || stand.crop.is_some()
            || !stand.covers.is_empty()
            || stand.dark
            || pdf.len() > 8 << 20
            || !opened
                .records
                .iter()
                .any(|(k, _)| matches!(k, 26 | 28..=30 | 67 | 75))
        {
            return None;
        }
        // The output rectangle in the public comment is in reference
        // device pixels. A later window transform applies to the paths.
        let mut comments = opened
            .records
            .iter()
            .filter(|(k, r)| *k == 70 && r.dword(16).ok() == Some(0x4000_0004));
        let (_, comment) = comments.next()?;
        let mut a = comment.pair(20).ok()?;
        let mut b = comment.pair(28).ok()?;
        opened.device.map_point(&mut a);
        opened.device.map_point(&mut b);
        let frame = opened.size;
        let fits = |start: f32, end: f32, extent: f32| {
            let tolerance = 1f32.min(0.01 * extent);
            start.abs() <= tolerance && (end - extent).abs() <= tolerance
        };
        if comments.next().is_some() || !fits(a.x, b.x, frame.x) || !fits(a.y, b.y, frame.y) {
            return None;
        }
        Some(Self {
            pdf,
            frame,
            path: None,
            ended: false,
            room: POINTS,
            paints: Vec::new(),
        })
    }

    /// Follow only paths whose complete geometry we know. In particular,
    /// a bitmap, native text run or change of world transform ends this proof.
    pub(super) fn record(&mut self, d: &Drawing, k: u32, r: Record) -> Option<()> {
        match k {
            1 | 13 | 14 | 18..=22 | 24 | 25 | 37..=40 | 48 | 49 | 52 | 57 | 58 | 82 | 95 => (),
            9..=12 | 17 | 28..=34 | 75 if self.path.is_none() => (),
            70 if r.0.get(12..16) == Some(b"GDIC") => (),
            98 if r.dword(8).ok()? == 1 => (),
            115 if r.dword(8).ok()? == 0 => (),
            59 if self.path.is_none() => {
                let t = d.matrix().ok()?;
                if t.kx != 0. || t.ky != 0. || t.sx <= 0. || t.sy <= 0. {
                    return None;
                }
                self.path = Some(PathBuilder::new());
                self.ended = false;
            }
            60 if self.path.is_some() && !self.ended => self.ended = true,
            61 if !self.ended => self.path.as_mut()?.close(),
            67 if self.ended => {
                self.path.take()?;
            }
            68 => self.path = None,
            27 if self.path.is_none() => (),
            27 | 54 if !self.ended => {
                self.room = self.room.checked_sub(1)?;
                let p = d.mapped(r.pair(8).ok()?).ok()?;
                let path = self.path.as_mut()?;
                if k == 27 {
                    path.move_to(p.x, p.y);
                } else if !path.is_empty() {
                    path.line_to(p.x, p.y);
                } else {
                    return None;
                }
            }
            5 | 6 | 88 | 89 if !self.ended => {
                self.room = self.room.checked_sub(r.dword(24).ok()? as usize)?;
                let path = self.path.as_mut()?;
                if path.is_empty() {
                    return None;
                }
                let (points, _) = d.points(k, r).ok()?;
                if matches!(k, 5 | 88) {
                    let (curves, left) = points.as_chunks::<3>();
                    if !left.is_empty() {
                        return None;
                    }
                    for [a, b, c] in curves {
                        path.cubic_to(a.x, a.y, b.x, b.y, c.x, c.y);
                    }
                } else {
                    for p in points {
                        path.line_to(p.x, p.y);
                    }
                }
            }
            62..=64 if self.ended => self.paint(d, k)?,
            _ => return None,
        }
        Some(())
    }

    fn paint(&mut self, d: &Drawing, k: u32) -> Option<()> {
        let path = self.path.take()?.finish()?;
        if self.paints.len() >= PATHS
            || path.len() > 512
            || d.dc.mix != 13
            || d.dc.pattern.is_some()
        {
            return None;
        }
        let b = path.bounds();
        let mut bounds = [b.left(), b.top(), b.right(), b.bottom()];
        let stroke = k != 62 && d.dc.pen.style & 15 != 5;
        let mut border = None;
        let fill = if stroke {
            let scale = d.matrix().ok()?.get_scale();
            let pixel = d.device.sx.max(d.device.sy);
            let width = (d.dc.pen.width.abs() * scale.0.max(scale.1)).max(pixel);
            let style = d.dc.pen.style;
            // Round or bevel joins stay within a half-width. Reserve
            // the full miter reach for pointed joins and a further half
            // pixel for device rounding.
            let reach = if style & 0xf000 == 0x2000 {
                d.dc.miter.max(1.)
            } else if style & 0x0f00 == 0x0100 || style & 15 == 6 {
                2.
            } else {
                1.
            };
            let radius = 0.5 * (width * reach + pixel);
            let interior = (k == 63 && d.dc.fill.is_some()).then_some(bounds);
            border = Some(Border {
                path,
                radius,
                interior,
            });
            bounds = expanded(bounds, radius);
            None
        } else if k == 64 {
            return Some(());
        } else if d.dc.meta.contains(bounds)
            && d.dc.shows.contains(bounds)
            && bounds[0] >= 0.
            && bounds[1] >= 0.
            && bounds[2] <= self.frame.x
            && bounds[3] <= self.frame.y
        {
            Some((path, d.dc.rule, level(d.dc.fill?)))
        } else {
            None
        };
        if !bounds.iter().all(|n| n.is_finite()) {
            return None;
        }
        self.paints.push(Paint {
            bounds,
            fill,
            border,
        });
        Some(())
    }

    pub(super) fn supported(&self, limits: &Limits) -> Option<usize> {
        if self.path.is_some() || self.paints.is_empty() {
            return None;
        }
        let pdf = PdfDocument::from_bytes(self.pdf.to_vec()).ok()?;
        if pdf.is_encrypted()
            || pdf.xref_reconstructed()
            || pdf.incomplete_page_index()
            || pdf.page_count().ok()? != 1
            || pdf.get_page_rotation(0).ok()? != 0
        {
            return None;
        }
        let media = pdf.page_media_box(0).ok()??;
        if pdf.get_page_visible_box(0).ok()? != media {
            return None;
        }
        let (l, b, r, t) = media;
        let sx = self.frame.x / (r - l);
        let sy = self.frame.y / (t - b);
        if !(sx > 0. && sy > 0. && (sx - sy).abs() <= 0.02 * sx.min(sy)) {
            return None;
        }
        let checked = crate::pdf_budget::bounded(pdf, 1, limits.max_output_bytes).ok()?;
        if checked.actual
            || !checked.partial.is_empty()
            || !checked.skipped.is_empty()
            || checked.content > 2 << 20
        {
            return None;
        }
        let glyphs = checked.pdf.extract_chars(0).ok()?;
        if glyphs.len() > GLYPHS || glyphs.len().checked_mul(self.paints.len())? > PAIRS {
            return None;
        }
        let mut used = vec![false; self.paints.len()];
        let mut work = PAIRS;
        let mut count = 0;
        for glyph in glyphs.iter().filter(|g| !g.char.is_whitespace()) {
            let x = (glyph.origin_x - l) * sx;
            let y = (t - glyph.origin_y) * sy;
            let h = glyph.font_size * sy;
            let width = glyph.advance_width * sx;
            if glyph.rotation_degrees != 0.
                || !(width > 0. && h > 0. && h >= self.frame.x.max(self.frame.y) * sight::SMALL)
            {
                return None;
            }
            let cell = [x, y - h, x + width, y + 0.25 * h];
            let index = self.support(glyph, cell, h, &mut work)?;
            if std::mem::replace(&mut used[index], true) {
                return None;
            }
            count += 1;
        }
        (count > 0).then_some(count)
    }

    fn support(
        &self,
        glyph: &TextChar,
        cell: Span,
        height: f32,
        work: &mut usize,
    ) -> Option<usize> {
        let mut found = None;
        for (i, paint) in self.paints.iter().enumerate() {
            if meet(cell, paint.bounds).is_none() {
                continue;
            }
            if let Some(border) = &paint.border {
                if border
                    .interior
                    .is_some_and(|box_| meet(cell, box_).is_some())
                {
                    return None;
                }
                // Test the edges against the chosen ink below.
                continue;
            }
            // Any unresolved cut through this cell is a veto, regardless
            // of how many other paths could account for the letter.
            let (_, _, colour) = paint.fill.as_ref()?;
            let [l, t, r, b] = paint.bounds;
            let (w, h) = (r - l, b - t);
            if w <= 0.
                || h <= 0.
                || w > 1.5 * (cell[2] - cell[0])
                || h > 1.3 * height
                || !(cell[0]..cell[2]).contains(&((l + r) * 0.5))
                || !(cell[1]..cell[3]).contains(&((t + b) * 0.5))
                || glyph.char.is_alphanumeric() && h < 0.3 * height
            {
                continue;
            }
            if found.is_some() || colour.iter().all(|c| *c >= 60) {
                return None;
            }
            found = Some(i);
        }
        let i = found?;
        let chosen = &self.paints[i];
        let (path, rule, ink) = chosen.fill.as_ref()?;
        for (other, paint) in self.paints.iter().enumerate() {
            if i == other || meet(chosen.bounds, paint.bounds).is_none() {
                continue;
            }
            if let Some(border) = &paint.border {
                if border
                    .interior
                    .is_some_and(|area| meet(chosen.bounds, area).is_some())
                    || border.touches(chosen.bounds, work)?
                {
                    return None;
                }
                continue;
            }
            if other > i || near(*ink, paint.fill.as_ref()?.2) {
                return None;
            }
        }
        // A box around a retraced line or an empty compound path can
        // match a glyph's metrics. Require real ink inside that box.
        let [left, top, right, bottom] = chosen.bounds;
        let scale = SIDE as f32;
        let map = Transform::from_translate(-left, -top)
            .post_scale(scale / (right - left), scale / (bottom - top));
        if !map.is_valid() {
            return None;
        }
        let mut mask = Mask::new(SIDE, SIDE)?;
        mask.fill_path(path, *rule, true, map);
        let alpha: u32 = mask.data().iter().map(|&v| u32::from(v)).sum();
        let fraction = alpha as f32 / (255. * mask.data().len() as f32);
        let block = fraction >= 0.99 && (right - left).min(bottom - top) > 0.25 * height;
        // Scaling a box to the mask can turn a hairline into a solid bar.
        // In device space require at least a 1/8-em square of actual ink
        // for a letter or digit, even when its outer bounds fit perfectly.
        let area = fraction * (right - left) * (bottom - top);
        let tiny = glyph.char.is_alphanumeric() && area < (height / 8.).powi(2);
        (alpha > 0 && !block && !tiny).then_some(i)
    }
}
