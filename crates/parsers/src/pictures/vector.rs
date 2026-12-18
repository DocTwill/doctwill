//! Sizing, machine fonts, and the final white canvas shared by vector formats.
use super::{Page, check};
use crate::picture::TARGET_LINE;
use doctwill_core::{Error, Limits, Result, invalid};
use image::RgbImage;
use std::sync::{Arc, LazyLock};
use tiny_skia::{Color, Pixmap, Transform};

pub(super) static FONTS: LazyLock<Arc<fontdb::Database>> = LazyLock::new(|| {
    use fontdb::{Family, Query};
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let choose = |families: &[Family<'_>]| {
        db.query(&Query {
            families,
            ..Query::default()
        })
        .and_then(|id| db.face(id))
        .or_else(|| db.faces().next())
        .and_then(|face| face.families.first())
        .map(|(s, _)| s.clone())
        .unwrap_or_default()
    };
    let sans = choose(&[
        Family::SansSerif,
        Family::Name("Arial"),
        Family::Name("Liberation Sans"),
        Family::Name("DejaVu Sans"),
    ]);
    let serif = choose(&[
        Family::Serif,
        Family::Name("Times New Roman"),
        Family::Name("Liberation Serif"),
        Family::Name("DejaVu Serif"),
    ]);
    let mono = choose(&[
        Family::Monospace,
        Family::Name("Courier New"),
        Family::Name("Liberation Mono"),
        Family::Name("DejaVu Sans Mono"),
    ]);
    db.set_sans_serif_family(sans);
    db.set_serif_family(serif);
    db.set_monospace_family(mono);
    Arc::new(db)
});

/// Metric-compatible families used by Office readers when the original
/// Windows fonts are not installed.
pub(super) fn equivalent(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "arial" => Some("Liberation Sans"),
        "times new roman" => Some("Liberation Serif"),
        "courier new" => Some("Liberation Mono"),
        "calibri" => Some("Carlito"),
        "cambria" => Some("Caladea"),
        _ => None,
    }
}

/// The scan converter visits rows per edge and samples every filled
/// pixel. Bound both kinds of work even for a small compressed input.
pub(super) fn budget(limits: &Limits) -> u64 {
    limits
        .max_pixels
        .clamp(1_000_000, 32_000_000)
        .saturating_mul(4)
}

/// Count active edges in device rows, including implicit closes and the
/// control polygons of curves. A monotone zigzag can put every edge in
/// the same rows. Antialiasing many short spans on a wide row also costs
/// repeated walks over the coverage buffer.
pub(super) fn edge_cost(path: &tiny_skia::Path, transform: Transform, canvas: (u32, u32)) -> u64 {
    use tiny_skia::{PathSegment, Point};
    let Some(bounds) = path.bounds().transform(transform) else {
        return u64::MAX;
    };
    // Metafile regions can extend well past the visible page. The scan
    // converter visits only device rows and columns inside its canvas.
    let width = u64::from(canvas.0).min(bounds.width().ceil() as u64);
    let top = bounds.top().floor().max(0.);
    let rows = (bounds.bottom().ceil().min(canvas.1 as f32) - top).max(1.) as u64;
    let rate = |count: u64| count.saturating_mul(1 + count / 128 + width / 128);
    let n = path.points().len() as u64;
    // Short paths do not need a histogram. For very tall canvases
    // overestimate the number of edges instead of allocating by height.
    if n <= 32 || rows > 65536 {
        return rate(n).saturating_mul(rows);
    }
    let mut events = vec![0i32; rows as usize + 1];
    let y = |p: Point| transform.ky * p.x + transform.sy * p.y + transform.ty - top;
    let mut edge = |a: f32, b: f32| {
        if a != b {
            let start = (a.min(b).floor() as usize).min(rows as usize);
            let end = (a.max(b).ceil() as usize).min(rows as usize);
            events[start] += 1;
            events[end] -= 1;
        }
    };
    let (mut start, mut last) = (0., 0.);
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                edge(last, start);
                start = y(p);
                last = start;
            }
            PathSegment::LineTo(p) => {
                edge(last, y(p));
                last = y(p);
            }
            PathSegment::QuadTo(q, p) => {
                edge(last, y(q));
                edge(y(q), y(p));
                last = y(p);
            }
            PathSegment::CubicTo(a, b, p) => {
                edge(last, y(a));
                edge(y(a), y(b));
                edge(y(b), y(p));
                last = y(p);
            }
            PathSegment::Close => {
                edge(last, start);
                last = start;
            }
        }
    }
    edge(last, start);
    let mut active = 0;
    let mut total = n;
    for change in events {
        active += change;
        total = total.saturating_add(rate(active as u64));
    }
    total
}

/// The control polygon bounds the length of each curve. Move commands
/// start a new contour without adding the jump between contours.
pub(super) fn length(path: &tiny_skia::Path, t: Transform) -> f32 {
    use tiny_skia::{PathSegment, Point};
    let mut at = Point::zero();
    let mut start = at;
    let mut length = 0.;
    for segment in path.segments() {
        let mut line = |next: Point| {
            let (dx, dy) = (next.x - at.x, next.y - at.y);
            length += (dx * t.sx + dy * t.kx).hypot(dx * t.ky + dy * t.sy);
            at = next;
        };
        match segment {
            PathSegment::MoveTo(p) => {
                start = p;
                at = p;
            }
            PathSegment::LineTo(p) => line(p),
            PathSegment::QuadTo(q, p) => {
                line(q);
                line(p);
            }
            PathSegment::CubicTo(a, b, p) => {
                line(a);
                line(b);
                line(p);
            }
            PathSegment::Close => line(start),
        }
    }
    length
}

/// Even a horizontal centre line can generate edges as tall as the pen
/// at every join. Check this before allocating the expanded outline.
pub(super) fn pen_cost(path: &tiny_skia::Path, width: f32) -> u64 {
    let n = path.points().len() as u64;
    n.saturating_mul(1 + n / 128)
        .saturating_mul(width.ceil() as u64)
}

/// tiny-skia visits every device tile for every paint, including
/// shapes whose bounds intersect only one of those tiles.
pub(super) fn tiles(w: u32, h: u32) -> u64 {
    u64::from(w.div_ceil(8191)) * u64::from(h.div_ceil(8191))
}

/// The drawing size and smallest letter height in CSS pixels (96 per inch).
/// Like PDF pages, reach 42 pixels per line within the caller's pixel budget.
pub(super) fn canvas(
    width: f32,
    height: f32,
    line: f32,
    dpi: Option<u32>,
    limits: &Limits,
) -> Result<(Pixmap, Transform)> {
    if width <= 0. || height <= 0. || !width.is_finite() || !height.is_finite() {
        return Err(invalid("invalid drawing bounds"));
    }
    let auto = if line.is_finite() && line > 0. {
        (96. * TARGET_LINE / line).clamp(100., 600.)
    } else {
        200.
    };
    let scale = f64::from(dpi.map_or(auto, |n| n as f32)) / 96.;
    let area = f64::from(width) * f64::from(height);
    // A very long banner can fit the pixel limit yet require thousands
    // of raster tiles. Keep its aspect ratio within both bounds.
    let scale = scale
        .min((limits.max_pixels as f64 / area).sqrt())
        .min(65535. / f64::from(width.max(height)));
    let side = |n: f32| ((f64::from(n) * scale).floor() as u32).max(1);
    let (w, h) = (side(width), side(height));
    check(limits, w, h)?;
    let mut pixmap =
        Pixmap::new(w, h).ok_or(Error::Limit("max_pixels", limits.max_pixels as usize))?;
    pixmap.fill(Color::WHITE);
    Ok((
        pixmap,
        Transform::from_scale(w as f32 / width, h as f32 / height),
    ))
}

/// tiny-skia stores premultiplied RGBA. Paint any still-transparent
/// pixels onto the paper before dropping the fourth channel.
pub(super) fn finish(map: Pixmap, warnings: Vec<String>) -> Result<Page> {
    let (w, h) = (map.width(), map.height());
    let mut data = map.take();
    for i in 0..data.len() / 4 {
        let white = 255 - data[4 * i + 3];
        for c in 0..3 {
            data[3 * i + c] = data[4 * i + c].saturating_add(white);
        }
    }
    data.truncate(w as usize * h as usize * 3);
    let image = RgbImage::from_raw(w, h, data).ok_or_else(|| invalid("invalid drawing pixels"))?;
    Ok(Page {
        image: image.into(),
        turn: image::metadata::Orientation::NoTransforms,
        stored: (w, h),
        warnings,
    })
}
