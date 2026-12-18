//! GDI arc endpoints specify rays from the ellipse centre. Split the
//! sweep into cubic segments of at most a quarter turn.
use super::*;
use std::f32::consts::{FRAC_PI_2, TAU};

pub(super) enum Closure {
    Open,
    Chord,
    Pie,
    FromCurrent,
}

fn segment(pb: &mut PathBuilder, rect: Rect, start: f32, end: f32) {
    let (rx, ry) = (rect.width() * 0.5, rect.height() * 0.5);
    let (cx, cy) = (rect.x() + rx, rect.y() + ry);
    let k = 4. / 3. * ((end - start) / 4.).tan();
    let (s, c) = start.sin_cos();
    let (t, d) = end.sin_cos();
    pb.cubic_to(
        cx + rx * (c - k * s),
        cy + ry * (s + k * c),
        cx + rx * (d + k * t),
        cy + ry * (t - k * d),
        cx + rx * d,
        cy + ry * t,
    );
}

impl Drawing<'_> {
    pub(super) fn arc(
        &mut self,
        rect: Rect,
        from: Point,
        to: Point,
        closure: Closure,
    ) -> Result<()> {
        let (rx, ry) = (rect.width() * 0.5, rect.height() * 0.5);
        let (cx, cy) = (rect.x() + rx, rect.y() + ry);
        let angle = |p: Point| ((p.y - cy) / ry).atan2((p.x - cx) / rx);
        let start = angle(from);
        let end = angle(to);
        let direction = if self.dc.clockwise { 1. } else { -1. };
        let mut sweep = ((end - start) * direction).rem_euclid(TAU);
        if sweep == 0. {
            sweep = TAU;
        }
        let count = (sweep / FRAC_PI_2).ceil() as u32;
        let step = sweep * direction / count as f32;
        let mut pb = PathBuilder::new();
        let (x, y) = (cx + rx * start.cos(), cy + ry * start.sin());
        if matches!(closure, Closure::FromCurrent) {
            pb.move_to(self.dc.current.x, self.dc.current.y);
            pb.line_to(x, y);
            self.dc.current = Point::from_xy(cx + rx * end.cos(), cy + ry * end.sin());
        } else {
            pb.move_to(x, y);
        }
        for i in 0..count {
            segment(
                &mut pb,
                rect,
                start + i as f32 * step,
                start + (i + 1) as f32 * step,
            );
        }
        if matches!(closure, Closure::Pie) {
            pb.line_to(cx, cy);
        }
        let fill = matches!(closure, Closure::Pie | Closure::Chord);
        if fill {
            pb.close();
        }
        self.shape(pb.finish().ok_or_else(short)?, fill, true)
    }

    pub(super) fn round_rect(&mut self, rect: Rect, ellipse: Point) -> Result<()> {
        let w = ellipse.x.abs().min(rect.width());
        let h = ellipse.y.abs().min(rect.height());
        if w == 0. || h == 0. {
            return self.shape(PathBuilder::from_rect(rect), true, true);
        }
        let (x, y, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
        let mut pb = PathBuilder::new();
        pb.move_to(x + w * 0.5, y);
        for (i, (cx, cy)) in [(r - w, y), (r - w, b - h), (x, b - h), (x, y)]
            .into_iter()
            .enumerate()
        {
            let start = (i as f32 - 1.) * FRAC_PI_2;
            pb.line_to(
                cx + w * 0.5 * (1. + start.cos()),
                cy + h * 0.5 * (1. + start.sin()),
            );
            segment(
                &mut pb,
                Rect::from_xywh(cx, cy, w, h).ok_or_else(short)?,
                start,
                start + FRAC_PI_2,
            );
        }
        pb.close();
        self.shape(pb.finish().ok_or_else(short)?, true, true)
    }
}
