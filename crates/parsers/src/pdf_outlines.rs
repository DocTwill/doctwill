//! Find possible outlined words beside native text. The contour geometry
//! identifies where to look, never which characters to emit.
use super::{Rect, TextSpan, render_at};
use crate::{media, picture, services::Session};
use doctwill_core::{Builder, Result, Source, quietly};
use doctwill_pdf::{
    PdfDocument,
    elements::{PathContent, PathOperation},
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const STEPS: usize = 512_000;
const LETTERS: usize = 12;
const LOOKS: usize = 4;
const FIGURES: usize = 24;
const STEPS_OF_DPI: [u32; 5] = [110, 150, 200, 300, 400];

/// Left, bottom, right and top in points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area([f32; 4]);

impl Area {
    const NONE: Self = Self([
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ]);

    fn of(rect: &Rect) -> Self {
        let (x, y) = (rect.x + rect.width, rect.y + rect.height);
        Self([rect.x.min(x), rect.y.min(y), rect.x.max(x), rect.y.max(y)])
    }
    fn rect(&self) -> Rect {
        let [l, b, r, t] = self.0;
        Rect::from_points(l, b, r, t)
    }
    fn add(&mut self, x: f32, y: f32) {
        let [l, b, r, t] = &mut self.0;
        (*l, *b, *r, *t) = (l.min(x), b.min(y), r.max(x), t.max(y));
    }
    fn join(&self, o: &Self) -> Self {
        let (a, b) = (self.0, o.0);
        Self([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ])
    }
    fn width(&self) -> f32 {
        self.0[2] - self.0[0]
    }
    fn height(&self) -> f32 {
        self.0[3] - self.0[1]
    }
    fn size(&self) -> f32 {
        self.width().max(0.) * self.height().max(0.)
    }
    fn wider(&self, x: f32, y: f32) -> Self {
        let [l, b, r, t] = self.0;
        Self([l - x, b - y, r + x, t + y])
    }
    fn meets(&self, o: &Self) -> bool {
        let (a, b) = (self.0, o.0);
        a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
    }
    fn common(&self, o: &Self) -> f32 {
        let (a, b) = (self.0, o.0);
        let (w, h) = (
            a[2].min(b[2]) - a[0].max(b[0]),
            a[3].min(b[3]) - a[1].max(b[1]),
        );
        w.max(0.) * h.max(0.)
    }
    /// The same shape with the page lying on its side, so that a line upwards runs to the right.
    fn turned(&self) -> Self {
        let [l, b, r, t] = self.0;
        Self([b, -r, t, -l])
    }
}

/// The outline of one letter, or of a part of it.
struct Letter {
    area: Area,
    steps: usize,
}

/// Each closed outline of the filled shapes that show.
fn letters(paths: &[PathContent]) -> Vec<Letter> {
    let mut found = Vec::new();
    for path in paths {
        // A fill with the default black ink can have neither colour
        // set. The path extractor omits unpainted clipping paths.
        let stroke_only = path.fill_color.is_none() && path.stroke_color.is_some();
        if path.unseen || stroke_only || path.operations.len() < 4 {
            continue;
        }
        let (mut area, mut steps) = (Area::NONE, 0);
        let mut close = |area: &mut Area, steps: &mut usize| {
            let (w, h) = (area.width(), area.height());
            if *steps >= 3 && (2.5..=60.).contains(&w.max(h)) && w > 0.2 && h > 0.2 {
                found.push(Letter {
                    area: *area,
                    steps: *steps,
                });
            }
            (*area, *steps) = (Area::NONE, 0);
        };
        for operation in &path.operations {
            match *operation {
                PathOperation::MoveTo(x, y) => {
                    close(&mut area, &mut steps);
                    area.add(x, y);
                }
                PathOperation::LineTo(x, y) => {
                    area.add(x, y);
                    steps += 1;
                }
                PathOperation::CurveTo(a, b, c, d, x, y) => {
                    // The middle of the curve is nearer to its edge than the points that bend it.
                    area.add((a + c) / 2., (b + d) / 2.);
                    area.add(x, y);
                    steps += 1;
                }
                // Bars in a plot can also have varied heights and widths.
                PathOperation::Rectangle(..) => close(&mut area, &mut steps),
                PathOperation::ClosePath => {}
            }
        }
        close(&mut area, &mut steps);
        if found.len() > 16_384 {
            return Vec::new();
        }
    }
    found
}

/// What a shape looks like, wherever it stands and however large it is.
type Form = (usize, i32);

struct Word {
    area: Area,
    letters: usize,
    /// The height of its letters.
    high: f32,
    forms: Vec<Form>,
}

/// Shapes that stand side by side like the letters of a word.
fn words(letters: &[Letter], turned: bool) -> Vec<Word> {
    let mut found: Vec<(Area, usize)> = (letters.iter())
        .map(|l| match turned {
            true => (l.area.turned(), l.steps),
            false => (l.area, l.steps),
        })
        .filter(|(a, _)| (2.5..=60.).contains(&a.height()))
        .collect();
    found.sort_by(|a, b| a.0.0[0].total_cmp(&b.0.0[0]));
    let row = |y: f32| (y / 8.).floor() as i32;
    let mut rows: HashMap<i32, Vec<usize>> = HashMap::new();
    for (i, (a, _)) in found.iter().enumerate() {
        rows.entry(row((a.0[1] + a.0[3]) / 2.)).or_default().push(i);
    }
    let mut next: Vec<Option<usize>> = vec![None; found.len()];
    let mut has = vec![false; found.len()];
    for (i, (a, _)) in found.iter().enumerate() {
        let high = a.height();
        let mut best: Option<usize> = None;
        for k in row(a.0[1] - 4.)..=row(a.0[3] + 4.) {
            let Some(row) = rows.get(&k) else { continue };
            // Bound coincident shapes and repeated paints in a single row.
            let rest = &row[row.partition_point(|&j| j <= i)..];
            for &j in rest.iter().take(32) {
                let b = &found[j].0;
                if b.0[0] > a.0[2] + 0.9 * high {
                    break;
                }
                let both = a.0[3].min(b.0[3]) - a.0[1].max(b.0[1]);
                let like = (1. / 3.0..=3.).contains(&(high / b.height()));
                if b.0[0] >= a.0[0] + 0.3 * a.width() && both >= 0.5 * high.min(b.height()) && like
                {
                    best = Some(best.map_or(j, |best| best.min(j)));
                    break;
                }
            }
        }
        if let Some(j) = best.filter(|&j| !has[j]) {
            next[i] = Some(j);
            has[j] = true;
        }
    }
    let mut words = Vec::new();
    for first in (0..found.len()).filter(|&i| !has[i]) {
        let chain: Vec<usize> = std::iter::successors(Some(first), |&i| next[i]).collect();
        if chain.len() < 3 {
            continue;
        }
        let forms: Vec<Form> = (chain.iter())
            .map(|&i| {
                let (a, steps) = &found[i];
                (*steps, (10. * a.width() / a.height()).round() as i32)
            })
            .collect();
        if forms.iter().collect::<HashSet<_>>().len() < 2 {
            continue;
        }
        let mut heights: Vec<f32> = chain.iter().map(|&i| found[i].0.height()).collect();
        heights.sort_unstable_by(f32::total_cmp);
        let area = chain
            .iter()
            .fold(Area::NONE, |area, &i| area.join(&found[i].0));
        words.push(Word {
            area: match turned {
                // Back to the page as it stands.
                true => Area([-area.0[3], area.0[0], -area.0[1], area.0[2]]),
                false => area,
            },
            letters: chain.len(),
            high: heights[heights.len() / 2],
            forms,
        });
    }
    words
}

/// A part of the page that is read as one picture.
pub(super) struct Drawing {
    area: Area,
    letters: usize,
    high: f32,
    forms: HashSet<Form>,
}

impl Drawing {
    fn join(&mut self, other: Self) {
        self.area = self.area.join(&other.area);
        self.letters += other.letters;
        self.high = self.high.min(other.high);
        self.forms.extend(other.forms);
    }
}

/// Puts together what touches, `near` says when.
fn cluster(all: &mut Vec<Drawing>, near: impl Fn(&Drawing, &Drawing) -> bool) {
    let mut i = 0;
    while i < all.len() {
        match (i + 1..all.len()).find(|&j| near(&all[i], &all[j])) {
            Some(j) => {
                let other = all.swap_remove(j);
                all[i].join(other);
                // It has grown, and can touch one that it did not before.
                i = 0;
            }
            None => i += 1,
        }
    }
}

/// The figures of a page with words that are drawn as shapes. `pictures` are the raster pictures on it.
pub(super) fn find(paths: &[PathContent], spans: &[TextSpan], page: Rect) -> Vec<Drawing> {
    let steps: usize = paths.iter().map(|p| p.operations.len()).sum();
    if !(LETTERS..=STEPS).contains(&steps) {
        return Vec::new();
    }
    let letters = letters(paths);
    if letters.len() < LETTERS {
        return Vec::new();
    }
    let page = Area::of(&page);

    let mut words: Vec<Word> = words(&letters, false);
    words.extend(self::words(&letters, true));
    // Keep the pairwise clustering and overlap test bounded on plans
    // and maps with thousands of small symbols.
    if words.is_empty() || words.len() > 128 || words.len().saturating_mul(spans.len()) > 1_000_000
    {
        return Vec::new();
    }
    let text: Vec<_> = spans.iter().map(|s| Area::of(&s.page_bbox())).collect();
    // Text that is there in letters, too, needs no reading. A mark behind it is not a word.
    words.retain(|word| {
        let size = word.area.size().max(0.01);
        let taken: f32 = text.iter().map(|s| word.area.common(s)).sum();
        taken < 0.3 * size && page.meets(&word.area)
    });
    if words.iter().map(|w| w.letters).sum::<usize>() < LETTERS {
        return Vec::new();
    }
    let mut found: Vec<Drawing> = (words.into_iter())
        .map(|word| Drawing {
            area: word.area,
            letters: word.letters,
            high: word.high,
            forms: word.forms.into_iter().collect(),
        })
        .collect();
    cluster(&mut found, |a, b| {
        let high = a.high.max(b.high).clamp(4., 24.);
        a.area.wider(3. * high, 2. * high).meets(&b.area)
    });
    cluster(&mut found, |a, b| {
        a.area.common(&b.area) > 0.1 * a.area.size().min(b.area.size())
    });
    found.retain(|d| {
        d.letters >= LETTERS
            && d.forms.len() >= LOOKS.max(d.letters.min(60) / 8)
            && d.forms.iter().map(|f| f.0).collect::<HashSet<_>>().len() >= 3
    });
    if found.len() > FIGURES {
        // A whole-page crop could contain unrelated text or images.
        return Vec::new();
    }
    for drawing in &mut found {
        // A little of the page around it, but nothing beyond its edge.
        // Leave room for ascenders and clipped serifs on either side.
        // A turned line also needs this margin across the short axis.
        let margin = (0.75 * drawing.high).clamp(5., 12.);
        let ([l, b, r, t], page) = (drawing.area.wider(margin, margin).0, page.0);
        drawing.area = Area([
            l.max(page[0]),
            b.max(page[1]),
            r.min(page[2]),
            t.min(page[3]),
        ]);
    }
    // In the order of reading: from top to bottom, then from left to right.
    found.sort_by(|a, b| {
        let key = |d: &Drawing| (-d.area.0[3], d.area.0[0]);
        let (a, b) = (key(a), key(b));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    });
    found
}

/// Render at most once per page. Reuse the regular picture path so a
/// repeated logo is recognized only once and every placement is retained.
pub(super) fn read(
    out: &mut Builder,
    session: &mut Session,
    source: &Source,
    (pdf, page): (&PdfDocument, usize),
    figures: &[Drawing],
    mut place: impl FnMut(Range<usize>, Rect),
) -> Result<()> {
    if figures.is_empty() {
        return Ok(());
    }
    let Ok((x0, y0, x1, y1)) = pdf.get_page_visible_box(page) else {
        return Ok(());
    };
    let visible = Rect::from_points(x0, y0, x1, y1);
    let turn = pdf.get_page_rotation(page).unwrap_or(0).rem_euclid(360);
    let pixels = out.limits.max_pixels.min(16_000_000);
    let dpi = resolution(figures, &visible, pixels);
    // Cropping an incomplete rendering could expose words behind an
    // omitted image. Keep the native reading and report the skipped part.
    let Ok(Ok((image, 0, 0))) = quietly(|| render_at(pdf, page, dpi, pixels)) else {
        session.skipped_image(
            out,
            source,
            "could not draw the outlined letters completely",
        );
        return Ok(());
    };
    for figure in figures {
        doctwill_core::cancel::check()?;
        if !session.hands() && out.doc.readings.len() >= out.limits.max_entries {
            session.skipped_image(out, source, "PDF picture count exceeds max_entries");
            break;
        }
        let first = out.doc.blocks.len();
        let crop = cut(&image, &figure.area, &visible, turn);
        media::pixels(out, session, source.clone(), crop.into())?;
        place(first..out.doc.blocks.len(), figure.area.rect());
    }
    Ok(())
}

/// The resolution at which the smallest words have lines that a model can read.
fn resolution(figures: &[Drawing], page: &Rect, most: u64) -> u32 {
    let high = figures.iter().map(|f| f.high).fold(f32::INFINITY, f32::min);
    // Half of the letters have no stem: a line is a little more than twice as high as they are.
    let wanted = 72. * picture::TARGET_LINE / (2.2 * high.max(1.));
    let mut steps = STEPS_OF_DPI.iter().copied();
    let dpi = steps
        .find(|step| *step as f32 >= wanted)
        .unwrap_or(STEPS_OF_DPI[STEPS_OF_DPI.len() - 1]);
    let pixels = (page.width / 72. * dpi as f32) * (page.height / 72. * dpi as f32);
    let most = most.min(16_000_000) as f32;
    match pixels > most {
        true => (dpi as f32 * (most / pixels).sqrt() * 0.99).max(36.) as u32,
        false => dpi,
    }
}

/// The pixels of a part of the page. `turn` is how far the page is turned to the right for its reader.
fn cut(image: &image::RgbImage, area: &Area, page: &Rect, turn: i32) -> image::RgbImage {
    let [l, b, r, t] = area.0;
    let (x0, y0, x1, y1) = (page.x, page.y, page.x + page.width, page.y + page.height);
    // From the left and from the top, as the reader sees the page.
    let ((left, right), (top, bottom), (w, h)) = match turn {
        90 => (
            (b - y0, t - y0),
            (l - x0, r - x0),
            (page.height, page.width),
        ),
        180 => (
            (x1 - r, x1 - l),
            (b - y0, t - y0),
            (page.width, page.height),
        ),
        270 => (
            (y1 - t, y1 - b),
            (x1 - r, x1 - l),
            (page.height, page.width),
        ),
        _ => (
            (l - x0, r - x0),
            (y1 - t, y1 - b),
            (page.width, page.height),
        ),
    };
    let (columns, rows) = image.dimensions();
    let (across, down) = (columns as f32 / w.max(1.), rows as f32 / h.max(1.));
    let from = |v: f32, scale: f32, most: u32| ((v * scale).floor().max(0.) as u32).min(most - 1);
    let to = |v: f32, scale: f32, most: u32| ((v * scale).ceil().max(1.) as u32).min(most);
    let (x, y) = (from(left, across, columns), from(top, down, rows));
    let (width, height) = (
        to(right, across, columns).saturating_sub(x).max(1),
        to(bottom, down, rows).saturating_sub(y).max(1),
    );
    image::imageops::crop_imm(image, x, y, width, height).to_image()
}
