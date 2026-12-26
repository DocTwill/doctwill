//! Positioned lines and drawn boxes of one PDF page. Rules that compare pages
//! or look for captions read this view. It never changes the extracted text.
use doctwill_pdf::{
    elements::{LineCap, PathContent, PathOperation},
    layout::TextSpan,
    structure::McidScope,
};
use serde_json::{Value, json};
use std::sync::OnceLock;

/// Pages beyond these sizes are drawings or damaged. They give no evidence.
const MAX_SPANS: usize = 12_000;
const MAX_BOXES: usize = 20_000;
const MAX_LINES: usize = 2_000;
/// Glyphs without text looked at for one gap of a line.
const MAX_SCAN: usize = 4_096;
/// Borders to look at while the words of one page are joined to cells.
const MAX_BORDERS: usize = 4_000_000;
/// A box of this width or less is a line, in points.
const THIN: f32 = 2.5;
/// Degrees from which on a run is not level. A scanned page can be turned by a few.
const ASLANT: i32 = 10;
/// Runs of that kind to look at in one place of a page.
const MAX_ASLANT: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}
impl Area {
    pub fn join(self, o: Area) -> Area {
        Area {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }
    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }
}

/// Words that follow each other without a column gap or a drawn border.
#[derive(Debug)]
pub struct Cell {
    pub x0: f32,
    pub x1: f32,
    /// The size of its longest piece of text.
    pub size: f32,
    /// The font of that piece: the same number for the same name.
    pub face: u32,
    pub text: String,
    pub bold: bool,
    /// Marked-content number in the page stream, if the PDF is tagged.
    pub mark: Option<u32>,
}

#[derive(Debug)]
pub struct Line {
    pub y: f32,
    pub size: f32,
    pub cells: Vec<Cell>,
}
impl Line {
    pub fn text(&self) -> String {
        let cells: Vec<_> = self.cells.iter().map(|c| c.text.as_str()).collect();
        cells.join(" ")
    }
    pub fn area(&self) -> Area {
        let end = self.cells.iter().map(|c| c.x1);
        Area {
            x0: self.cells[0].x0,
            y0: self.y - self.size * 0.25,
            x1: end.fold(f32::NEG_INFINITY, f32::max),
            y1: self.y + self.size * 0.8,
        }
    }
}

/// Text of one writing direction with the drawings of the page. Text runs to
/// the right and y grows upwards, also for a table set sideways.
#[derive(Debug)]
pub struct Frame {
    pub turn: i32,
    pub width: f32,
    pub height: f32,
    /// From the top of the page to its bottom.
    pub lines: Vec<Line>,
    pub boxes: Vec<Area>,
    edges: [OnceLock<Vec<Area>>; 2],
}

/// A glyph without text on a line of the page.
#[derive(Clone, Copy, Debug)]
pub struct Blank {
    pub x0: f32,
    pub x1: f32,
    /// Its baseline.
    pub y: f32,
}

impl Blank {
    /// The glyphs of a page that the library reads as no letter, by their
    /// baselines and from left to right.
    pub fn of(chars: &[doctwill_pdf::layout::TextChar]) -> Vec<Self> {
        let mut out: Vec<Self> = chars
            .iter()
            .filter(|c| c.char == '\u{fffd}' && c.rotation_degrees == 0.)
            .map(|c| Self {
                x0: c.origin_x,
                x1: c.origin_x + c.advance_width.max(0.),
                y: c.origin_y,
            })
            .filter(|b| [b.x0, b.x1, b.y].iter().all(|v| v.is_finite()))
            .take(MAX_SPANS)
            .collect();
        out.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x0.total_cmp(&b.x0)));
        out
    }
}

/// A small colored mark at the end of a line on a map or a diagram.
/// A box used in a table seldom has oblique lines to other boxes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Marker {
    pub place: doctwill_pdf::geometry::Rect,
    pub linked: bool,
}

fn markers(paths: &[PathContent]) -> Vec<Marker> {
    if !(9..=4096).contains(&paths.len()) {
        return vec![];
    }
    let painted = |path: &&PathContent| {
        let b = path.bbox;
        !path.unseen
            && path.fill_color.is_some()
            && (2.0..=14.0).contains(&b.width)
            && (0.8 * b.width..1.25 * b.width).contains(&b.height)
    };
    let mut dots: Vec<_> = paths
        .iter()
        .filter(painted)
        .take(257)
        .map(|p| Marker {
            place: p.bbox,
            linked: false,
        })
        .collect();
    if !(6..=256).contains(&dots.len()) {
        return vec![];
    }
    let mut edges = 0;
    for path in paths
        .iter()
        .filter(|p| !p.unseen && p.stroke_color.is_some())
    {
        let [PathOperation::MoveTo(x, y), PathOperation::LineTo(u, v)] = path.operations.as_slice()
        else {
            continue;
        };
        let at = |a: f32, b: f32| {
            dots.iter().position(|dot| {
                let r = dot.place;
                let center = r.center();
                (center.x - a).abs() < 0.3 * r.width && (center.y - b).abs() < 0.3 * r.height
            })
        };
        if (x - u).abs() < 10. || (y - v).abs() < 10. {
            continue;
        }
        let (Some(a), Some(b)) = (at(*x, *y), at(*u, *v)) else {
            continue;
        };
        dots[a].linked = true;
        dots[b].linked = true;
        edges += 1;
    }
    if edges < 3 {
        return vec![];
    }
    dots
}

#[derive(Debug)]
pub struct Sheet {
    pub page: usize,
    width: f32,
    height: f32,
    pub frames: Vec<Frame>,
    pub(super) markers: Vec<Marker>,
    /// The glyphs without text of the page, as `Blank::of` gives them.
    pub blanks: Vec<Blank>,
    /// The runs that are not level, from the bottom up. None where most of the page is set so.
    aslant: Vec<Aslant>,
    /// Its upright lines that are drawn as level strokes, which are in no frame.
    strokes: Vec<Area>,
}

/// A run that is set sideways or aslant.
#[derive(Debug)]
pub struct Aslant {
    /// Where it begins.
    x: f32,
    y: f32,
    pub size: f32,
    pub words: String,
}

struct Piece<'a> {
    span: &'a TextSpan,
    x: f32,
    y: f32,
}

/// The box of a path whose edges all run along the axes.
fn upright(points: &[(f32, f32)]) -> Option<Area> {
    let straight = (2..=5).contains(&points.len())
        && points.iter().all(|p| p.0.is_finite() && p.1.is_finite())
        && points
            .windows(2)
            .all(|p| (p[0].0 - p[1].0).abs() < 0.6 || (p[0].1 - p[1].1).abs() < 0.6);
    if !straight {
        return None;
    }
    points
        .iter()
        .map(|p| Area {
            x0: p.0,
            y0: p.1,
            x1: p.0,
            y1: p.1,
        })
        .reduce(Area::join)
}

fn drawn(paths: &[PathContent]) -> Vec<Area> {
    let mut out = Vec::new();
    for path in paths {
        let mut points = Vec::new();
        for op in &path.operations {
            match *op {
                PathOperation::Rectangle(x, y, w, h) => {
                    out.extend(upright(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]));
                }
                PathOperation::MoveTo(x, y) => {
                    out.extend(upright(&points));
                    points.clear();
                    points.push((x, y));
                }
                // Six points already rule out a rectangle.
                PathOperation::LineTo(x, y) if points.len() < 6 => points.push((x, y)),
                PathOperation::CurveTo(..) => points.push((f32::NAN, f32::NAN)),
                PathOperation::LineTo(..) | PathOperation::ClosePath => (),
            }
        }
        out.extend(upright(&points));
        if out.len() > MAX_BOXES {
            return Vec::new();
        }
    }
    out
}

/// The upright lines that are drawn as level strokes: shorter than their pen is wide.
fn strokes(paths: &[PathContent]) -> Vec<Area> {
    let wide = |path: &&PathContent| {
        path.stroke_color.is_some() && path.line_cap == LineCap::Butt && path.stroke_width > THIN
    };
    let stroke = |path: &PathContent| {
        let (pen, half) = (path.stroke_width, path.stroke_width / 2.);
        let level = move |a: &Area| a.height() < 0.6 && a.width() < pen;
        let across = move |a: Area| Area {
            y0: a.y0 - half,
            y1: a.y1 + half,
            ..a
        };
        let drawn = drawn(std::slice::from_ref(path));
        drawn.into_iter().filter(level).map(across)
    };
    let strokes = paths.iter().filter(wide).flat_map(stroke);
    strokes.take(MAX_BOXES).collect()
}

/// Drawn borders between two cells, sorted by position.
fn borders(boxes: &[Area]) -> Vec<Area> {
    let mut out = Vec::new();
    for b in boxes.iter().filter(|b| b.height() >= 6.) {
        if b.width() <= THIN {
            out.push(Area { x1: b.x0, ..*b });
        } else if b.width() >= 12. && b.height() >= 14. {
            out.push(Area { x1: b.x0, ..*b });
            out.push(Area { x0: b.x1, ..*b });
        }
    }
    out.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    out
}

/// The length of a span up to its last letter. Some fonts give a space or a
/// hyphen the width of the page, and the box then covers the next column.
fn length(span: &TextSpan) -> f32 {
    let (at, widths) = (&span.char_x_offsets, &span.char_widths);
    let count = span.text.trim_end().chars().count();
    let all = span.text.chars().count();
    if count > 0 && [at.len(), widths.len()] == [all, all] {
        let placed = at[count - 1] + widths[count - 1] - at[0];
        let length = placed.max(widths[..count].iter().sum());
        if length > 0. && span.bbox.width - length > span.font_size {
            return length;
        }
    }
    span.bbox.width
}

/// The widest part of the gap from `from` to `to` on the baseline `y` that no
/// glyph without text covers. Such a glyph, a letter that the font lacks or
/// that the file gives no text for, is printed like any other one.
fn open(blanks: &[Blank], from: f32, to: f32, y: f32, size: f32) -> f32 {
    let band = 0.35 * size;
    let start = blanks.partition_point(|b| b.y < y - band);
    let mut near: Vec<(f32, f32)> = blanks[start..]
        .iter()
        .take_while(|b| b.y <= y + band)
        .take(MAX_SCAN)
        .filter(|b| b.x1 > from && b.x0 < to)
        .map(|b| (b.x0, b.x1))
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut at, mut widest) = (from, 0f32);
    for (x0, x1) in near {
        if x1 > at {
            widest = widest.max(x0 - at);
            at = x1;
        }
    }
    widest.max(to - at)
}

fn lines(mut pieces: Vec<Piece>, borders: &[Area], blanks: &[Blank]) -> Vec<Line> {
    pieces.sort_by(|a, b| b.y.total_cmp(&a.y));
    let mut out: Vec<Line> = Vec::new();
    let mut start = 0;
    let mut left = MAX_BORDERS;
    while start < pieces.len() {
        let top = &pieces[start];
        let count = pieces[start..]
            .iter()
            .take_while(|p| {
                let size = top.span.font_size.min(p.span.font_size);
                top.y - p.y <= (0.35 * size).clamp(1.5, 6.)
            })
            .count()
            .max(1);
        let y = top.y;
        let row = &mut pieces[start..start + count];
        row.sort_by(|a, b| a.x.total_cmp(&b.x));
        let mut line = Line {
            y,
            size: 0.,
            cells: Vec::new(),
        };
        let (mut spaced, mut longest) = (false, 0);
        for p in row {
            let (size, text) = (p.span.font_size, p.span.text.trim());
            let apart = spaced || p.span.text.starts_with(char::is_whitespace);
            spaced = p.span.text.ends_with(char::is_whitespace);
            let end = p.x + length(p.span);
            line.size = line.size.max(size);
            let mark = match p.span.mcid_scope {
                None | Some(McidScope::Page(_)) => p.span.mcid,
                Some(_) => None,
            };
            if let Some(last) = line.cells.last_mut() {
                let gap = p.x - last.x1;
                let mut cut = || {
                    let from = borders.partition_point(|b| b.x0 < last.x1 - 0.2 * size);
                    let near = borders[from..].iter().take(left);
                    near.take_while(|b| b.x0 < p.x + 0.2 * size).any(|b| {
                        left -= 1;
                        b.y0 < y + 0.3 * size && b.y1 > y + 0.3 * size
                    })
                };
                let most = size.max(5.) * 0.75;
                if (gap < most || open(blanks, last.x1, p.x, y, size) < most) && !cut() {
                    if gap > size * 0.12 || apart {
                        last.text.push(' ');
                    }
                    last.text.push_str(text);
                    last.x1 = last.x1.max(end);
                    if text.len() > longest {
                        (last.size, longest) = (size, text.len());
                        last.face = face(&p.span.font_name);
                    }
                    last.bold &= p.span.font_weight.is_bold();
                    last.mark = last.mark.or(mark);
                    continue;
                }
            }
            longest = text.len();
            line.cells.push(Cell {
                x0: p.x,
                x1: end,
                size,
                face: face(&p.span.font_name),
                text: text.to_owned(),
                bold: p.span.font_weight.is_bold(),
                mark,
            });
        }
        out.push(line);
        start += count;
    }
    if out.len() > MAX_LINES {
        out.clear();
    }
    out
}

/// A number for the name of a font, without the letters that name a part of it.
fn face(name: &str) -> u32 {
    let name = name.split_once('+').map_or(name, |(_, name)| name);
    let next = |hash: u32, byte: u8| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    name.bytes().fold(0x811c_9dc5, next)
}

fn quarter(span: &TextSpan, turned: bool) -> i32 {
    let angle = (span.rotation_degrees.round() as i32).rem_euclid(360);
    if turned && angle == 90 { 0 } else { angle }
}

impl Frame {
    fn new(
        spans: &[TextSpan],
        blanks: &[Blank],
        boxes: &[Area],
        turn: i32,
        (w, h): (f32, f32),
        turned: bool,
    ) -> Self {
        let place = |x: f32, y: f32| match turn {
            90 => (y, w - x),
            270 => (h - y, x),
            _ => (x, y),
        };
        let boxes: Vec<_> = boxes
            .iter()
            .map(|b| {
                let (p, q) = (place(b.x0, b.y0), place(b.x1, b.y1));
                Area {
                    x0: p.0.min(q.0),
                    y0: p.1.min(q.1),
                    x1: p.0.max(q.0),
                    y1: p.1.max(q.1),
                }
            })
            .collect();
        let pieces = spans
            .iter()
            .filter(|s| quarter(s, turned) == turn && !s.text.trim().is_empty())
            .filter(|s| {
                let b = &s.bbox;
                [b.x, b.y, b.width, s.font_size]
                    .iter()
                    .all(|v| v.is_finite())
            })
            .map(|span| {
                let (x, y) = place(span.bbox.x, span.bbox.y);
                Piece { span, x, y }
            })
            .collect();
        let (width, height) = if turn == 0 { (w, h) } else { (h, w) };
        Self {
            turn,
            width,
            height,
            lines: lines(
                pieces,
                &borders(&boxes),
                if turn == 0 { blanks } else { &[] },
            ),
            boxes,
            edges: Default::default(),
        }
    }

    /// Drawn edges from side to side, from the top down. The top or the bottom
    /// edges of cells that touch each other make one edge, as do the pieces of
    /// a rule.
    pub fn edges(&self, top: bool) -> &[Area] {
        self.edges[usize::from(top)].get_or_init(|| {
            let at = |b: &Area| if top { b.y1 } else { b.y0 };
            let mut boxes: Vec<&Area> = self.boxes.iter().filter(|b| b.width() >= 8.).collect();
            boxes.sort_by(|a, b| at(b).total_cmp(&at(a)));
            let mut out = Vec::new();
            for level in boxes.chunk_by_mut(|a, b| at(a) - at(b) < 1.5) {
                level.sort_by(|a, b| a.x0.total_cmp(&b.x0));
                let y = at(level[0]);
                let mut edge: Option<Area> = None;
                for b in level {
                    match &mut edge {
                        Some(e) if b.x0 - e.x1 <= 8. => e.x1 = e.x1.max(b.x1),
                        _ => out.extend(edge.replace(Area {
                            y0: y,
                            y1: y,
                            ..**b
                        })),
                    }
                }
                out.extend(edge);
            }
            out
        })
    }
}

/// The runs of a page of level text that are not level, from the bottom up.
fn aslant(spans: &[TextSpan], turned: bool) -> Vec<Aslant> {
    let tilted = |s: &&TextSpan| (ASLANT..=360 - ASLANT).contains(&quarter(s, turned));
    let count = |s: &TextSpan| s.text.trim().len();
    let some: usize = spans.iter().filter(tilted).map(count).sum();
    if some == 0 || 2 * some > spans.iter().map(count).sum() {
        return Vec::new();
    }
    let runs = spans.iter().filter(tilted).map(|s| Aslant {
        x: s.bbox.x,
        y: s.bbox.y,
        size: s.font_size,
        words: s.text.clone(),
    });
    let mut runs: Vec<_> = runs
        .filter(|run| run.x.is_finite() && run.y.is_finite())
        .collect();
    runs.sort_by(|a, b| a.y.total_cmp(&b.y));
    runs
}

impl Sheet {
    pub fn new(
        page: usize,
        (width, height): (f32, f32),
        spans: &[TextSpan],
        blanks: &[Blank],
        paths: &[PathContent],
        turned: bool,
    ) -> Self {
        let (mut frames, mut tilted, mut across) = (Vec::new(), Vec::new(), Vec::new());
        if spans.len() <= MAX_SPANS && width.is_finite() && height.is_finite() {
            tilted = aslant(spans, turned);
            let boxes = drawn(paths);
            across = strokes(paths);
            for turn in [0, 90, 270] {
                let count = spans.iter().filter(|s| quarter(s, turned) == turn).count();
                // A few sideways words are a margin note or an axis title.
                if count >= if turn == 0 { 1 } else { 8 } {
                    let frame = Frame::new(spans, blanks, &boxes, turn, (width, height), turned);
                    frames.push(frame);
                }
            }
        }
        Self {
            page,
            width,
            height,
            frames,
            blanks: blanks.to_vec(),
            aslant: tilted,
            markers: markers(paths),
            strokes: across,
        }
    }

    /// The runs that are not level on a page of level text and begin in a place, measured from the bottom
    /// of the page.
    pub fn aslant(&self, place: Area) -> impl Iterator<Item = &Aslant> {
        let from = self.aslant.partition_point(|run| run.y < place.y0 - 1.);
        let runs = self.aslant[from..].iter().take(MAX_ASLANT);
        let runs = runs.take_while(move |run| run.y <= place.y1);
        runs.filter(move |run| (place.x0 - 1.5..=place.x1 + 1.5).contains(&run.x))
    }

    /// The upright lines and boxes of the page, as the file draws them.
    pub fn boxes(&self) -> &[Area] {
        let level = self.frames.iter().find(|f| f.turn == 0);
        level.map_or(&[], |f| &f.boxes)
    }

    /// Drawn edges from the top to the bottom of the upright page, from the
    /// left: those of `lines` alone, or of boxes too. The sides of cells below
    /// each other make one edge, as do the pieces of a line, with up to `gap`
    /// points between them.
    pub fn sides(&self, gap: f32, lines: bool) -> Vec<Area> {
        let drawn = self.boxes().iter().filter(|b| !lines || b.width() <= THIN);
        Self::joined(drawn, gap)
    }

    /// The same edges of lines and boxes, and lines that are drawn as level strokes.
    pub fn columns(&self, gap: f32) -> Vec<Area> {
        Self::joined(self.boxes().iter().chain(&self.strokes), gap)
    }

    fn joined<'a>(drawn: impl Iterator<Item = &'a Area>, gap: f32) -> Vec<Area> {
        let mut out = Vec::new();
        let drawn: Vec<Area> = drawn.copied().collect();
        for level in borders(&drawn).chunk_by_mut(|a, b| b.x0 - a.x0 < 1.5) {
            level.sort_by(|a, b| b.y1.total_cmp(&a.y1));
            let mut side: Option<Area> = None;
            for b in level {
                match &mut side {
                    Some(s) if s.y0 - b.y1 <= gap => s.y0 = s.y0.min(b.y0),
                    _ => out.extend(side.replace(*b)),
                }
            }
            out.extend(side);
        }
        out
    }

    /// A box in points from the top left corner of the page, like a block box.
    pub fn place(&self, frame: &Frame, a: Area) -> Value {
        let (w, h) = (self.width, self.height);
        let b = match frame.turn {
            90 => [w - a.y1, h - a.x1, w - a.y0, h - a.x0],
            270 => [a.y0, a.x0, a.y1, a.x1],
            _ => [a.x0, h - a.y1, a.x1, h - a.y0],
        };
        json!(b.map(|v| (f64::from(v) * 100.).round() / 100.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_drawn_as_wide_strokes_parts_columns_and_no_cells() {
        let stroke = |y: f32, pen: f32| {
            let mut path = PathContent::line(300., y, 300.4, y);
            path.stroke_width = pen;
            path
        };
        // Two pieces of a line below each other, a short underline of an ordinary pen, and a dot.
        let paths = [
            stroke(700., 40.),
            stroke(640., 80.),
            stroke(300., 1.),
            stroke(200., 5.),
        ];
        let span = TextSpan {
            text: "Text".into(),
            bbox: doctwill_pdf::geometry::Rect::new(60., 700., 20., 10.),
            font_size: 10.,
            ..Default::default()
        };
        let sheet = Sheet::new(1, (612., 792.), &[span], &[], &paths, false);
        let columns = sheet.columns(2.);
        let ends: Vec<_> = columns
            .iter()
            .map(|side| (side.x0, side.y0, side.y1))
            .collect();
        assert_eq!(ends, [(300., 600., 720.)]);
        assert_eq!(sheet.sides(2., false), []);
    }

    #[test]
    fn a_run_ends_behind_its_last_visible_letter() {
        let span = |text: &str, width, widths: &[f32]| TextSpan {
            text: text.into(),
            bbox: doctwill_pdf::geometry::Rect::new(60., 700., width, 10.),
            font_size: 10.,
            char_widths: widths.into(),
            char_x_offsets: (0..widths.len()).map(|i| 5. * i as f32).collect(),
            ..Default::default()
        };
        // The blank of some fonts is as wide as a column, or the page.
        assert_eq!(length(&span("Cost ", 137., &[5., 5., 5., 5., 117.])), 20.);
        assert_eq!(length(&span("15-", 2165., &[5.; 3])), 15.);
        assert_eq!(length(&span("Cost", 22., &[5.; 4])), 22.);
        assert_eq!(length(&span("Cost ", 137., &[])), 137.);
    }
}
