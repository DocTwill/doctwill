//! Numbers that the library joins with a point.
//!
//! The library joins two runs of digits on a line into one number with a
//! decimal point between them when the second run has one or two digits and
//! stands 0.4 to 1.3 font sizes after the first with no other run between:
//! the integer and the cents of an amount written into two boxes of a form.
//! The point is not on the page. A year and a month written into two cells of
//! a table become a decimal number that way (`109 01` reads `109.01`). And
//! where a file takes the width of each glyph back with the character spacing
//! and moves the pen on by itself, the library sees runs without width, so
//! the digits of one number stand that far apart for it: `476` reads `4.76`.
//!
//! The library also puts its point where the page draws a sign of its own
//! between the digits that its runs hold elsewhere: `17–18` reads `– 17.18`.
//!
//! A point that the page does not draw is taken out of the runs, and out of
//! the text that the library made of them. What the page draws right after
//! the digit before the point decides. The next digit close by: one number.
//! The next digit further away, or a sign and then the next digit: two runs
//! with a space between them in the text. The sign is not put in, since the
//! runs may hold it elsewhere, and a sign read twice is no better than one
//! out of place. Anything else: the point stays. The glyphs come from the
//! page itself, glyph by glyph, and only for a page whose runs hold such a
//! point.
use doctwill_pdf::PdfDocument;
use doctwill_pdf::geometry::Rect;
use doctwill_pdf::layout::{TextChar, TextSpan};

/// The library puts a point only between runs at least this many font sizes
/// apart (pdf_oxide 0.3.78, `min_decimal_gap`), and the point gets all of
/// that room in its run; the point of a proportional font is narrower, so a
/// narrower point is the font's own.
const WIDE: f32 = 0.4;
/// Digits further apart than this share of the font size stand in two
/// numbers: the digits of one number follow each other without a gap, and a
/// space is about a quarter of an em wide.
const APART: f32 = 0.25;
/// Glyphs of one line stand on the same baseline, give or take this share
/// of the font size; a raised or lowered glyph stands a third of it away.
const BASELINE: f32 = 0.1;
/// Larger pages keep their runs as they are.
const MAX_SPANS: usize = 20_000;
const MAX_CHARS: usize = 100_000;
/// Glyphs looked at and chars moved on one page; the points after that stay.
const MAX_WORK: usize = 1 << 24;

/// What the page draws between two digits that the library joins with a
/// point.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drawn {
    /// The digits of one number.
    Close,
    /// Two numbers.
    Apart,
}

/// The points taken out of the runs of a page: the run and the char of the
/// digit after each, and what stands before that digit now.
#[derive(Default)]
pub(super) struct Points(Vec<((usize, usize), Drawn)>);

impl Points {
    /// The text that the library made of the runs, without the points that
    /// were taken out of them, where the text has them as the runs did.
    pub(super) fn text(&self, spans: &[TextSpan], text: String) -> String {
        if self.0.is_empty() {
            return text;
        }
        let marks: Vec<_> = self
            .0
            .iter()
            .map(|&(at, drawn)| (at, ".", if drawn == Drawn::Apart { " " } else { "" }))
            .collect();
        super::pdf_spaces::swap(spans, &text, &marks).unwrap_or(text)
    }
}

/// The library's own text of a page without the points that the page does
/// not draw.
pub(super) fn text(pdf: &PdfDocument, page: usize, text: String) -> String {
    let Ok((mut spans, _)) = pdf.layout_spans(page) else {
        return text;
    };
    mend(pdf, page, &mut spans).text(&spans, text)
}

/// Takes the points that the page does not draw out of the runs of a page.
pub(super) fn mend(pdf: &PdfDocument, page: usize, spans: &mut Vec<TextSpan>) -> Points {
    mend_with(spans, || pdf.extract_chars(page).ok())
}

/// The same with the glyphs of the page from `glyphs`, which is called only
/// for a page whose runs hold a point as wide as the library makes them.
fn mend_with(
    spans: &mut Vec<TextSpan>,
    glyphs: impl FnOnce() -> Option<std::sync::Arc<Vec<TextChar>>>,
) -> Points {
    mend_counted(spans, glyphs, &mut 0)
}

/// The same, with the glyphs looked at and the runs and letters moved in `work`.
fn mend_counted(
    spans: &mut Vec<TextSpan>,
    glyphs: impl FnOnce() -> Option<std::sync::Arc<Vec<TextChar>>>,
    work: &mut usize,
) -> Points {
    let mut points = Points::default();
    if spans.len() > MAX_SPANS {
        return points;
    }
    let found = candidates(spans);
    if found.is_empty() {
        return points;
    }
    let Some(chars) = glyphs().filter(|chars| chars.len() <= MAX_CHARS) else {
        return points;
    };
    let glyphs = Glyphs::of(&chars);
    // The points that the page does not draw, by run: the char of each and
    // what the page draws there.
    let mut decided = Vec::new();
    for &(s, k, digits) in &found {
        if let Some(drawn) = drawn(&spans[s], k, digits, &glyphs, work) {
            decided.push((s, k, drawn));
        }
    }
    if decided.is_empty() {
        return points;
    }
    // The runs are put together again once, so that many points cost what
    // the runs hold.
    let mut out = Vec::with_capacity(spans.len() + decided.len());
    let mut next = decided.into_iter().peekable();
    for (s, span) in std::mem::take(spans).into_iter().enumerate() {
        let mut here = Vec::new();
        while let Some((_, k, drawn)) = next.next_if(|&(run, ..)| run == s) {
            here.push((k, drawn));
        }
        *work += 1;
        if here.is_empty() {
            out.push(span);
        } else {
            *work += span.char_widths.len();
            pieces(span, &here, &mut out, &mut points);
        }
    }
    *spans = out;
    points
}

/// The points of the runs between two digits as wide as the library makes
/// them: the run and the char of each, and the digits around it.
fn candidates(spans: &[TextSpan]) -> Vec<(usize, usize, (char, char))> {
    let mut found = Vec::new();
    for (s, span) in spans.iter().enumerate() {
        if !span.text.contains('.') || span.font_size.is_nan() || span.font_size <= 0. {
            continue;
        }
        let text: Vec<char> = span.text.chars().collect();
        if span.char_x_offsets.len() != text.len() || span.char_widths.len() != text.len() {
            continue;
        }
        for k in 1..text.len().saturating_sub(1) {
            if text[k] == '.'
                && text[k - 1].is_ascii_digit()
                && text[k + 1].is_ascii_digit()
                && span.char_widths[k] >= span.font_size * WIDE
            {
                found.push((s, k, (text[k - 1], text[k + 1])));
            }
        }
    }
    found
}

/// The glyphs of a page that have a place, from left to right.
struct Glyphs<'a>(Vec<&'a TextChar>);

impl<'a> Glyphs<'a> {
    fn of(chars: &'a [TextChar]) -> Self {
        let mut found: Vec<_> = chars
            .iter()
            .filter(|c| c.origin_x.is_finite() && c.origin_y.is_finite())
            .filter(|c| !doctwill_pdf::layout::is_slanted(c.rotation_degrees))
            .collect();
        found.sort_by(|a, b| a.origin_x.total_cmp(&b.origin_x));
        Self(found)
    }

    /// The glyphs that begin from `from` to `to`.
    fn within(&self, from: f32, to: f32) -> &[&'a TextChar] {
        let start = self.0.partition_point(|c| c.origin_x < from);
        let end = self.0.partition_point(|c| c.origin_x <= to);
        &self.0[start..end.max(start)]
    }
}

/// What the page draws between the digits around the point at char `k` of a
/// run. None if it draws the point itself or anything but a sign there, if
/// the digits cannot be found among its glyphs, or once the work of the page
/// is done.
fn drawn(
    span: &TextSpan,
    k: usize,
    (first, second): (char, char),
    glyphs: &Glyphs,
    work: &mut usize,
) -> Option<Drawn> {
    let size = span.font_size;
    let (x0, x1) = (span.char_x_offsets[k - 1], span.char_x_offsets[k + 1]);
    let window = glyphs.within(x0.min(x1) - size, x0.max(x1) + size);
    *work += window.len();
    if *work > MAX_WORK {
        return None;
    }
    let (low, high) = (
        span.bbox.y - size * 0.5,
        span.bbox.y + span.bbox.height + size * 0.5,
    );
    let before = window
        .iter()
        .filter(|c| c.origin_y >= low && c.origin_y <= high)
        .filter(|c| c.char == first && (c.origin_x - x0).abs() < size)
        .min_by(|a, b| (a.origin_x - x0).abs().total_cmp(&(b.origin_x - x0).abs()))?;
    // What follows on its line, from left to right.
    let mut next = window.iter().filter(|c| {
        c.origin_x > before.origin_x
            && (c.origin_y - before.origin_y).abs() <= size * BASELINE
            && !c.char.is_whitespace()
    });
    let after = next.next()?;
    if after.char == second {
        let gap = (after.origin_x - before.origin_x - before.advance_width) / size;
        let drawn = if gap >= APART {
            Drawn::Apart
        } else {
            Drawn::Close
        };
        return gap.is_finite().then_some(drawn);
    }
    // A sign of the page between the digits parts them.
    let sign = after.char;
    let parted = sign != '.' && !sign.is_alphanumeric() && !sign.is_control();
    (parted && next.next()?.char == second).then_some(Drawn::Apart)
}

/// Puts the pieces of a run into `out`: at the chars of `at`, the point
/// gives its room to the digit before it, or the run is parted there.
/// Records where the digit after each point stands now, and what stands
/// before it instead of the point.
fn pieces(span: TextSpan, at: &[(usize, Drawn)], out: &mut Vec<TextSpan>, points: &mut Points) {
    let end = span.bbox.x + span.bbox.width;
    let empty = || TextSpan {
        text: String::new(),
        char_x_offsets: Vec::new(),
        char_widths: Vec::new(),
        ..span.clone()
    };
    let mut piece = empty();
    let mut count = 0;
    let mut start = span.bbox.x;
    let mut at = at.iter().peekable();
    for (k, c) in span.text.chars().enumerate() {
        let drawn = at
            .next_if(|&&(point, _)| point == k)
            .map(|&(_, drawn)| drawn);
        match drawn {
            None => {
                piece.text.push(c);
                piece.char_x_offsets.push(span.char_x_offsets[k]);
                piece.char_widths.push(span.char_widths[k]);
                count += 1;
            }
            Some(Drawn::Apart) => {
                let ends = match (piece.char_x_offsets.last(), piece.char_widths.last()) {
                    (Some(x), Some(width)) => x + width,
                    _ => start,
                };
                piece.bbox =
                    Rect::new(start, span.bbox.y, (ends - start).max(0.), span.bbox.height);
                out.push(std::mem::replace(&mut piece, empty()));
                count = 0;
                start = span.char_x_offsets.get(k + 1).copied().unwrap_or(end);
                points.0.push(((out.len(), 0), Drawn::Apart));
            }
            Some(Drawn::Close) => {
                if let Some(width) = piece.char_widths.last_mut() {
                    *width += span.char_widths[k];
                }
                points.0.push(((out.len(), count), Drawn::Close));
            }
        }
    }
    piece.bbox = Rect::new(start, span.bbox.y, (end - start).max(0.), span.bbox.height);
    out.push(piece);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run of 10 pt digits 5 pt wide at the given places, with the widths
    /// given, on the line at y 700.
    fn run(text: &str, offsets: &[f32], widths: &[f32]) -> TextSpan {
        let end = offsets.last().unwrap() + widths.last().unwrap();
        TextSpan {
            text: text.into(),
            bbox: Rect::new(offsets[0], 700., end - offsets[0], 10.),
            font_size: 10.,
            char_x_offsets: offsets.to_vec(),
            char_widths: widths.to_vec(),
            ..TextSpan::default()
        }
    }

    /// Glyphs 5 pt wide on the baseline at y 702, one for each char given at
    /// the place given.
    fn glyphs(places: &[(char, f32)]) -> Vec<TextChar> {
        places
            .iter()
            .map(|&(c, x)| TextChar {
                char: c,
                origin_x: x,
                origin_y: 702.,
                advance_width: 5.,
                font_size: 10.,
                ..TextChar::default()
            })
            .collect()
    }

    #[test]
    fn digits_that_touch_stay_one_number() {
        // The runs were 4 without width and 76: the page draws 476.
        let mut spans = vec![run("4.76", &[100., 100., 105., 110.], &[0., 5., 5., 0.])];
        let page = glyphs(&[('4', 100.), ('7', 105.), ('6', 110.)]);
        let points = mend_with(&mut spans, || Some(page.into()));
        assert_eq!(spans[0].text, "476");
        assert_eq!(spans[0].char_x_offsets, [100., 105., 110.]);
        assert_eq!(spans[0].char_widths, [5., 5., 0.]);
        assert_eq!(points.0, [((0, 1), Drawn::Close)]);
    }

    #[test]
    fn digits_drawn_apart_part_the_run() {
        // A year and a month in two cells, 9.8 pt apart.
        let mut spans = vec![run(
            "109.01",
            &[100., 105., 110., 115., 124.8, 129.8],
            &[5., 5., 5., 9.8, 5., 5.],
        )];
        let page = glyphs(&[
            ('1', 100.),
            ('0', 105.),
            ('9', 110.),
            ('0', 124.8),
            ('1', 129.8),
        ]);
        let points = mend_with(&mut spans, || Some(page.into()));
        let texts: Vec<_> = spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["109", "01"]);
        assert_eq!(spans[1].bbox.x, 124.8);
        assert_eq!(spans[0].bbox.width, 15.);
        assert_eq!(points.0, [((1, 0), Drawn::Apart)]);
    }

    #[test]
    fn a_sign_of_the_page_between_the_digits_parts_them() {
        // The page draws 17–18. The runs put the dash before the 17, or lost
        // it, and the library put its point between the digits.
        let numbers = || {
            run(
                "17.18",
                &[100., 105., 110., 115.5, 120.5],
                &[5., 5., 5.5, 5., 5.],
            )
        };
        let page = || {
            glyphs(&[
                ('a', 80.),
                ('1', 100.),
                ('7', 105.),
                ('–', 110.),
                ('1', 115.5),
                ('8', 120.5),
            ])
        };
        let mut spans = vec![run("a –", &[80., 85., 110.], &[5., 2., 5.5]), numbers()];
        let points = mend_with(&mut spans, || Some(page().into()));
        let texts: Vec<_> = spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["a –", "17", "18"]);
        assert_eq!(points.0, [((2, 0), Drawn::Apart)]);
        let mut spans = vec![numbers()];
        let points = mend_with(&mut spans, || Some(page().into()));
        let texts: Vec<_> = spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["17", "18"]);
        assert_eq!(points.0, [((1, 0), Drawn::Apart)]);
    }

    #[test]
    fn the_glyph_after_the_digit_decides_where_the_runs_drift() {
        // The page draws 60 and its own point; the runs put the 0 one em too
        // far, after the point that the library made.
        let mut spans = vec![run(
            "6.0 .",
            &[100., 114., 121., 126., 128.],
            &[0., 7., 0., 2., 5.],
        )];
        let page = glyphs(&[('6', 100.), ('0', 105.), ('.', 110.)]);
        let points = mend_with(&mut spans, || Some(page.into()));
        assert_eq!(spans[0].text, "60 .");
        assert_eq!(points.0, [((0, 1), Drawn::Close)]);
    }

    #[test]
    fn only_the_line_of_the_digits_counts() {
        let numbers = || vec![run("1.2", &[100., 105., 110.], &[5., 5., 5.])];
        let glyph = |c: char, x: f32, y: f32| TextChar {
            origin_y: y,
            ..glyphs(&[(c, x)])[0].clone()
        };
        // A dash of the line above between the digits is no sign of theirs.
        let mut spans = numbers();
        let page = vec![
            glyph('1', 100., 702.),
            glyph('–', 105., 708.),
            glyph('2', 110., 702.),
        ];
        let points = mend_with(&mut spans, || Some(page.into()));
        assert_eq!(points.0, [((1, 0), Drawn::Apart)]);
        // A letter between the digits, or a sign that no digit follows, or the
        // point itself: the point stays.
        for page in [
            glyphs(&[('1', 100.), ('x', 105.), ('2', 110.)]),
            glyphs(&[('1', 100.), ('–', 105.), ('x', 110.)]),
            glyphs(&[('1', 100.), ('.', 105.), ('2', 110.)]),
        ] {
            let mut spans = numbers();
            assert!(mend_with(&mut spans, || Some(page.into())).0.is_empty());
            assert_eq!(spans[0].text, "1.2");
        }
    }

    #[test]
    fn points_that_the_page_draws_stay() {
        // A point of a monospaced font is as wide as the library's, and the
        // page draws it.
        let wide = || run("4.76", &[100., 105., 111., 116.], &[5., 6., 5., 5.]);
        let mut spans = vec![wide()];
        let page = glyphs(&[('4', 100.), ('.', 105.), ('7', 111.), ('6', 116.)]);
        assert!(mend_with(&mut spans, || Some(page.into())).0.is_empty());
        assert_eq!(spans[0].text, "4.76");
        // A narrow point is the font's own: the glyphs are not even read.
        let mut spans = vec![run("4.76", &[100., 105., 107., 112.], &[5., 2., 5., 5.])];
        let points = mend_with(&mut spans, || panic!("read the glyphs"));
        assert!(points.0.is_empty());
        // Without the glyphs nothing changes.
        let mut spans = vec![wide()];
        assert!(mend_with(&mut spans, || None).0.is_empty());
        assert_eq!(spans[0].text, "4.76");
    }

    #[test]
    fn several_points_in_runs_keep_their_places() {
        // Two numbers of one run, the first drawn apart, the second close.
        let mut spans = vec![
            run(
                "12.34 5.67",
                &[100., 105., 110., 119., 124., 129., 131., 131., 136., 141.],
                &[5., 5., 9., 5., 5., 2., 0., 5., 5., 5.],
            ),
            run("8.9", &[200., 200., 205.], &[0., 5., 5.]),
        ];
        let page = glyphs(&[
            ('1', 100.),
            ('2', 105.),
            ('3', 119.),
            ('4', 124.),
            ('5', 131.),
            ('6', 136.),
            ('7', 141.),
            ('8', 200.),
            ('9', 205.),
        ]);
        let mut points = mend_with(&mut spans, || Some(page.into())).0;
        points.sort_by_key(|p| p.0);
        let texts: Vec<_> = spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["12", "34 567", "89"]);
        assert_eq!(
            points,
            [
                ((1, 0), Drawn::Apart),
                ((1, 4), Drawn::Close),
                ((2, 1), Drawn::Close)
            ]
        );
    }

    #[test]
    fn many_points_cost_what_the_runs_hold() {
        // Runs full of points that the page does not draw, as a hostile page
        // writes them: four times as many cost four times as much.
        let steps = |n: usize| {
            let mut spans: Vec<_> = (0..n)
                .map(|i| {
                    let x = i as f32 * 20.;
                    run("1.2", &[x, x + 5., x + 10.], &[5., 5., 5.])
                })
                .collect();
            let places: Vec<_> = (0..n)
                .flat_map(|i| [('1', i as f32 * 20.), ('2', i as f32 * 20. + 10.)])
                .collect();
            let page = glyphs(&places);
            let mut work = 0;
            let points = mend_counted(&mut spans, || Some(page.into()), &mut work);
            assert_eq!((points.0.len(), spans.len()), (n, 2 * n));
            work
        };
        let (small, large) = (steps(4_000), steps(16_000));
        assert!(
            small >= 4_000 && large <= 4 * small + 100,
            "{small}, {large}"
        );
    }

    #[test]
    fn odd_runs_end_cleanly() {
        let odd = |size: f32, offsets: &[f32], widths: &[f32]| TextSpan {
            font_size: size,
            ..run("1.23", offsets, widths)
        };
        let mut spans = vec![
            odd(f32::NAN, &[0., 5., 10., 15.], &[5., 5., 5., 5.]),
            odd(0., &[0., 5., 10., 15.], &[5., 5., 5., 5.]),
            odd(10., &[0., 5.], &[5., 5.]),
            odd(10., &[f32::INFINITY, 5., f32::NAN, 15.], &[5., 9., 5., 5.]),
            run(".5.", &[0., 5., 10.], &[9., 9., 9.]),
        ];
        let page = glyphs(&[('1', f32::NAN), ('2', 10.), ('3', 15.)]);
        assert!(mend_with(&mut spans, || Some(page.into())).0.is_empty());
        assert_eq!(spans.len(), 5);
    }
}
