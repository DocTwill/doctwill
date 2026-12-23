//! Large signs of a formula, set on the line that they belong to.
//!
//! The extension fonts of TeX give a big bracket, a root or a sum next to no
//! height: the sign hangs below the place where it is drawn. A formula puts
//! that place as high as it takes to bring the middle of the sign to the
//! middle of the line, so by its place a sum is a line above its formula.
use crate::layout::TextSpan;

/// The most signs that one run of them has.
const SIGNS: usize = 8;
/// A width that differs by less, in ems, is the same.
const SAME_WIDTH: f32 = 0.002;
/// The line of a sign that hangs is where its depth says up to this, in ems: a
/// small formula has its axis lower.
const LEVEL: f32 = 0.1;
/// Runs that are drawn on one line differ by less.
const SAME_LINE: f32 = 0.02;
/// The farthest that the next run of the line is from a sign, in ems. The
/// limits of a sum can be wider than the sum.
const REACH: f32 = 2.0;
/// Rows of runs are kept in steps of this height, in points.
const STEP: f32 = 1.0;
/// Runs that are looked at on each side of a sign.
const BESIDE: usize = 4;
/// How far below the place of a root the line of its number is, in ems, from
/// the small root to the largest one that has a glyph of its own.
const UNDER_ROOT: (f32, f32) = (0.5, 3.0);
/// The most rows that are looked through for it.
const ROWS: i64 = 64;

/// How far the line of a sign is below its place, in ems, for a sign of this
/// width. The widths and the depths are those of Computer Modern, which most
/// other extension fonts keep: the middle of the sign is on the axis of the
/// line, a quarter of an em above its letters' feet.
fn drop(sign: char, width: f32) -> Option<f32> {
    const BRACKET: [f32; 4] = [0.81, 1.11, 1.41, 1.71];
    const SUM: [f32; 2] = [0.75, 0.95];
    const INTEGRAL: [f32; 2] = [0.806, 1.361];
    let (widths, drops): (&[f32], &[f32]) = match sign {
        '(' | ')' => (&[0.458, 0.597, 0.736, 0.792], &BRACKET),
        '[' | ']' => (&[0.417, 0.472, 0.528, 0.583], &BRACKET),
        '⌈' | '⌉' | '⌊' | '⌋' => (&[0.472, 0.528, 0.583, 0.639], &BRACKET),
        '{' | '}' => (&[0.583, 0.667, 0.75, 0.806], &BRACKET),
        '⟨' | '⟩' | '〈' | '〉' => (&[0.472, 0.611, 0.75, 0.806], &BRACKET),
        '/' | '\\' => (&[0.578, 0.811, 1.044, 1.278], &BRACKET),
        '∑' => (&[1.056, 1.444], &SUM),
        '∏' | '∐' => (&[0.944, 1.278], &SUM),
        '∫' | '∮' => (&[0.472, 0.556], &INTEGRAL),
        '⋃' | '⋂' | '⨄' | '⨆' | '⋀' | '⋁' | '∪' | '∩' | '⊎' | '⊔' | '∧' | '∨' => {
            (&[0.833, 1.111], &SUM)
        }
        '⨀' | '⨁' | '⨂' | '⊙' | '⊕' | '⊗' => (&[1.111, 1.511], &SUM),
        _ => return None,
    };
    let at = widths.iter().position(|w| (w - width).abs() < SAME_WIDTH)?;
    drops.get(at).copied()
}

/// How far the line of a run of such signs is below its place, in points.
fn hangs(span: &TextSpan) -> Option<f32> {
    let text = span.text.trim();
    let em = span.font_size;
    let count = text.chars().take(SIGNS + 1).count();
    if count == 0 || count > SIGNS || span.wmode != 0 || span.rotation_degrees != 0.0 || em <= 0.0 {
        return None;
    }
    if count == 1 && text.len() == span.text.len() {
        return Some(drop(text.chars().next()?, span.bbox.width / em)? * em);
    }
    if span.char_widths.len() != span.text.chars().count() {
        return None;
    }
    // From the last sign to the first. The width of a sign holds a kern before
    // the next one, as in "∫∫": the last of equal signs shows their size.
    let mut last: Option<(char, f32)> = None;
    let signs = span.text.chars().rev().zip(span.char_widths.iter().rev());
    for (c, width) in signs {
        if c.is_whitespace() {
            continue;
        }
        let same = last.filter(|(sign, _)| *sign == c).map(|(_, drop)| drop);
        let one = drop(c, width / em).or(same)?;
        if last.is_some_and(|(_, drop)| drop != one) {
            return None;
        }
        last = Some((c, one));
    }
    last.map(|(_, drop)| drop * em)
}

/// A run on its line: the row of its feet, its ends, its feet.
struct Place {
    row: i64,
    left: f32,
    right: f32,
    feet: f32,
}

fn row(y: f32) -> i64 {
    (y / STEP).floor() as i64
}

/// The feet of the run next to `at` on its line, which may be `level` ems off.
fn beside(places: &[Place], at: &Place, em: f32, level: f32) -> Option<f32> {
    let level = (em * level).min(4.0 * STEP);
    let mut best: Option<(f32, f32)> = None;
    for key in row(at.feet - level)..=row(at.feet + level) {
        let from = places.partition_point(|p| (p.row, p.left) < (key, at.left));
        let near = places[..from].iter().rev().take(BESIDE);
        for p in near.chain(places[from..].iter().take(BESIDE)) {
            let gap = (at.left - p.right).max(p.left - at.right);
            if p.row == key
                && (p.feet - at.feet).abs() <= level
                && (-em * LEVEL..=em * REACH).contains(&gap)
                && best.is_none_or(|(least, _)| gap < least)
            {
                best = Some((gap, p.feet));
            }
        }
    }
    best.map(|(_, feet)| feet)
}

/// The feet of the run that a root covers: it begins where the sign ends.
fn covered(places: &[Place], root: &Place, em: f32) -> Option<f32> {
    let (near, far) = (em * UNDER_ROOT.0, em * UNDER_ROOT.1);
    let from = row(root.feet - far).max(row(root.feet).saturating_sub(ROWS));
    // The highest of the runs that begin there.
    (from..=row(root.feet - near)).rev().find_map(|key| {
        let at = places.partition_point(|p| (p.row, p.left) < (key, root.right - em * LEVEL));
        places[at..]
            .iter()
            .take(BESIDE)
            .take_while(|p| p.row == key && p.left <= root.right + em * LEVEL)
            .map(|p| p.feet)
            .find(|feet| (near..=far).contains(&(root.feet - feet)))
    })
}

/// Put each large sign that hangs from its place on the line of the run next
/// to it.
pub(super) fn set(spans: &mut [TextSpan]) {
    let root = |span: &TextSpan| span.text == "√" && span.wmode == 0 && span.font_size > 0.0;
    let hung: Vec<(usize, f32)> = spans
        .iter()
        .enumerate()
        .filter_map(|(i, span)| Some((i, hangs(span).or(root(span).then_some(0.0))?)))
        .collect();
    if hung.is_empty() {
        return;
    }
    let place = |span: &TextSpan, drop: f32| Place {
        row: row(span.bbox.y - drop),
        left: span.bbox.x,
        right: span.bbox.right(),
        feet: span.bbox.y - drop,
    };
    let mut signs = hung.iter().peekable();
    let mut places: Vec<Place> = Vec::with_capacity(spans.len());
    for (i, span) in spans.iter().enumerate() {
        let drop = signs.next_if(|sign| sign.0 == i).map(|sign| sign.1);
        let place = place(span, drop.unwrap_or(0.0));
        let known = place.left.is_finite() && place.right.is_finite() && place.feet.is_finite();
        if known && !span.text.trim().is_empty() && span.rotation_degrees == 0.0 {
            places.push(place);
        }
    }
    places.sort_unstable_by(|a, b| a.row.cmp(&b.row).then(a.left.total_cmp(&b.left)));
    for (i, drop) in hung {
        let em = spans[i].font_size;
        let own = place(&spans[i], 0.0);
        let line = place(&spans[i], drop);
        // A sign that stands with letters where it is drawn does not hang.
        if beside(&places, &own, em, SAME_LINE).is_some() {
            continue;
        }
        let feet = match drop > 0.0 {
            true => beside(&places, &line, em, LEVEL),
            false => covered(&places, &own, em),
        };
        if let Some(feet) = feet {
            spans[i].bbox.y = feet;
        }
    }
}
