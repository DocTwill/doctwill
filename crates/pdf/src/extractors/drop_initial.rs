//! A dropped initial belongs to the first line running alongside it, and one that
//! stands on that line has the size of its words.
//! In particular, that line is not a superscript of the large letter.
//! The page's character geometry stays as drawn. Only the reading-order
//! span is aligned with the body before script and layout detection.
use crate::layout::TextSpan;

// A bounded number of whole-page probes, even if every glyph is a
// separate large initial. The ordinary case needs one quick pass.
const MAX_PROBES: usize = 32;
/// How far the text beside an initial can reach under it, in sizes of its letters: the first words are
/// often set right at its edge, or a little closer to it.
const REACH: f32 = 0.25;
/// How far two runs on one line can stand from each other, in sizes of the letters.
const LEVEL: f32 = 0.1;
/// The height of a capital, in sizes of its letters.
const CAPITAL: f32 = 0.7;

fn upright(s: &TextSpan) -> bool {
    s.wmode == 0
        && s.rotation_degrees == 0.
        && s.text_rise == 0.
        && s.font_size > 0.
        && s.font_size.is_finite()
        && s.bbox.width > 0.
        && s.bbox.width.is_finite()
        && s.bbox.x.is_finite()
        && s.bbox.y.is_finite()
}

/// Whether a text can go on with the word that an initial begins. The first words of an article are
/// often set in capitals.
fn goes_on(text: &str) -> bool {
    let word = text.split(char::is_whitespace).next().unwrap_or(text);
    word.starts_with(char::is_lowercase)
        || word.starts_with(char::is_uppercase) && !word.contains(char::is_lowercase)
}

/// Whether nothing in the tags parts an initial from a line. They can give each a piece of its own,
/// but not only one of the two.
fn together(cap: &TextSpan, line: &TextSpan) -> bool {
    line.mcid_scope == cap.mcid_scope && line.mcid.is_some() == cap.mcid.is_some()
}

/// A drop cap may be drawn before the rest of the page or after the
/// paragraph, so use the uppermost indented baseline in its height.
fn first(cap: &TextSpan, spans: &[TextSpan], width: f32) -> Option<usize> {
    let edge = cap.bbox.x + width;
    let beside = |s: &TextSpan| s.bbox.x >= edge - REACH * s.font_size;
    let top = cap.bbox.y + cap.font_size;
    if !edge.is_finite() || !top.is_finite() {
        return None;
    }
    let mut upper: Option<usize> = None;
    let mut y = cap.bbox.y;
    for (i, s) in spans.iter().enumerate() {
        if s.bbox.y <= cap.bbox.y + LEVEL * s.font_size
            || s.bbox.y < y
            || s.bbox.y + s.font_size > top
            || !beside(s)
            || s.bbox.x - edge > s.font_size
            || (s.bbox.y == y && upper.is_some_and(|k| spans[k].bbox.x <= s.bbox.x))
            || !upright(s)
            || s.mcid_scope != cap.mcid_scope
            || s.text.trim().is_empty()
        {
            continue;
        }
        upper = Some(i);
        y = s.bbox.y;
    }
    let Some(i) = upper else {
        return raised(cap, spans).filter(|&i| beside(&spans[i]));
    };
    let line = &spans[i];
    if !together(cap, line) || !goes_on(&line.text) {
        return None;
    }
    // Require a second indented line, with distinct body ems.
    // A word already crossing the initial's column on either line
    // makes the proposed paragraph start ambiguous.
    let mut second = None;
    for s in spans {
        if std::ptr::eq(cap, s)
            || s.bbox.y < cap.bbox.y - LEVEL * s.font_size
            || s.bbox.y > y
            || s.mcid_scope != cap.mcid_scope
            || !upright(s)
        {
            continue;
        }
        if !beside(s)
            && s.bbox.x + s.bbox.width > cap.bbox.x
            && s.text.chars().any(char::is_alphanumeric)
        {
            return None;
        }
        if s.bbox.y + s.font_size <= y
            && s.font_size == line.font_size
            && beside(s)
            && s.bbox.x - edge <= s.font_size
            && (s.text.starts_with(char::is_alphabetic)
                || line.text.starts_with(char::is_lowercase)
                    && s.text.starts_with(char::is_numeric)
                    && s.text.contains(char::is_alphabetic))
        {
            second = Some(s.bbox.y.max(second.unwrap_or(s.bbox.y)));
        }
    }
    // The initial drops from this first line. Room for a whole extra
    // line above it suggests a display letter beside a block of text.
    let leading = y - second?;
    let above = CAPITAL * (cap.font_size - line.font_size) - (y - cap.bbox.y);
    (above < leading).then_some(i)
}

/// An initial can also stand on its first line and reach above it. Then the second line begins below
/// the letter.
fn raised(cap: &TextSpan, spans: &[TextSpan]) -> Option<usize> {
    let edge = cap.bbox.x + cap.bbox.width;
    let alike = |s: &TextSpan| upright(s) && s.mcid_scope == cap.mcid_scope;
    let i = spans.iter().position(|s| {
        (s.bbox.y - cap.bbox.y).abs() <= LEVEL * s.font_size
            && 2. * s.font_size <= cap.font_size
            && (s.bbox.x - edge).abs() <= s.font_size
            && s.text.starts_with(char::is_lowercase)
            && together(cap, s)
            && alike(s)
    })?;
    let size = spans[i].font_size;
    let below = |s: &TextSpan| {
        (0.8 * size..2.2 * size).contains(&(cap.bbox.y - s.bbox.y))
            && s.font_size == size
            && (s.bbox.x - cap.bbox.x).abs() < size
            && s.text.starts_with(char::is_alphanumeric)
            && alike(s)
    };
    spans.iter().any(below).then_some(i)
}

pub(super) fn place(spans: &mut [TextSpan]) {
    // Two lines of text must fit beside the initial. On most pages
    // there is no single uppercase letter large enough to consider.
    let mut smallest = f32::INFINITY;
    let mut largest = 0.0_f32;
    let capital = |s: &TextSpan| {
        let mut chars = s.text.chars();
        chars.next().is_some_and(char::is_uppercase) && chars.all(char::is_whitespace)
    };
    for s in spans.iter() {
        if s.font_size > 0.0 {
            smallest = smallest.min(s.font_size);
        }
        if s.font_size > largest && capital(s) {
            largest = s.font_size;
        }
    }
    if largest < smallest + smallest {
        return;
    }
    // A heading can be set in capitals one letter at a time. Probe
    // the largest letters first so the heading cannot exhaust the
    // budget before a larger drop cap drawn later in the stream.
    let mut candidates: Vec<usize> = Vec::new();
    for (i, cap) in spans.iter().enumerate() {
        if cap.font_size < smallest + smallest || !capital(cap) || !upright(cap) {
            continue;
        }
        let rank = candidates.partition_point(|&k| spans[k].font_size >= cap.font_size);
        if rank < MAX_PROBES {
            if candidates.len() == MAX_PROBES {
                candidates.pop();
            }
            candidates.insert(rank, i);
        }
    }
    for i in candidates {
        let cap = &spans[i];
        // A display face can include padding in the run of the capital.
        // Only remove it when the next word touches the actual glyph.
        let end = cap.text.trim_end().len();
        let padded = end != cap.text.len();
        let width = if padded {
            let Some(&advance) = cap.char_widths.first() else {
                continue;
            };
            advance
        } else {
            cap.bbox.width
        };
        let Some(j) = first(cap, spans, width) else {
            continue;
        };
        // Leave a gap that could hold the next body glyph to the
        // ordinary spacing rules. Smaller side bearings belong to the
        // initial, so the following glyph keeps its actual position.
        let distance = spans[j].bbox.x - cap.bbox.x;
        if !distance.is_finite() || distance <= 0. {
            continue;
        }
        if padded
            && (spans[j].bbox.y <= cap.bbox.y
                || distance - width > LEVEL * spans[j].font_size
                || !spans[j].text.starts_with(char::is_lowercase))
        {
            continue;
        }
        let width = match spans[j].char_widths.first() {
            Some(&advance) if distance - width < advance => distance,
            _ => width,
        };
        spans[i].text.truncate(end);
        spans[i].bbox.y = spans[j].bbox.y;
        spans[i].bbox.width = width;
        spans[i].char_widths.clear();
        spans[i].char_widths.push(width);
        spans[i].bbox.height = spans[j].font_size;
        spans[i].font_size = spans[j].font_size;
        spans[i].font_name = spans[j].font_name.clone();
        spans[i].font_weight = spans[j].font_weight;
        spans[i].is_italic = spans[j].is_italic;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    fn run(text: &str, x: f32, y: f32, size: f32, advance: f32) -> TextSpan {
        TextSpan {
            text: text.into(),
            bbox: Rect::new(x, y, advance * text.chars().count() as f32, size),
            font_size: size,
            char_widths: vec![advance; text.chars().count()],
            ..Default::default()
        }
    }

    #[test]
    fn a_dropped_initial_attaches_to_the_top_line_even_when_drawn_last() {
        let mut page = [
            run("море и небо", 76., 500., 10., 5.),
            run("ека бежит", 76., 513., 10., 5.),
            run("Р", 56., 500., 30., 18.),
        ];
        place(&mut page);
        assert_eq!(page[2].bbox.y, page[1].bbox.y);
        assert_eq!(page[2].bbox.x + page[2].bbox.width, page[1].bbox.x);
        assert_eq!(page[2].char_widths, [20.]);
        assert_eq!(page[0].bbox.y, 500.);
        assert_eq!(page[1].bbox.x, 76.);
    }

    #[test]
    fn an_isolated_heading_a_script_and_an_occupied_column_stay_put() {
        let cap = run("Z", 56., 500., 30., 18.);
        let top = run("eile", 76., 513., 10., 5.);
        let below = run("weiter", 76., 500., 10., 5.);
        let mut rising = top.clone();
        rising.text_rise = 0.3;
        let mut marked = top.clone();
        marked.mcid = Some(1);
        let mut turned = top.clone();
        turned.rotation_degrees = 90.;
        for mut page in [
            vec![cap.clone(), top.clone()],
            vec![cap.clone(), run("Text", 76., 513., 10., 5.), below.clone()],
            vec![
                cap.clone(),
                top.clone(),
                below.clone(),
                run("X", 61., 508., 9., 5.),
            ],
            vec![cap.clone(), top.clone(), run("Column", 155., 500., 10., 5.)],
            vec![cap.clone(), rising, below.clone()],
            vec![cap.clone(), marked, below.clone()],
            vec![cap.clone(), turned, below],
        ] {
            place(&mut page);
            assert_eq!(page[0].font_size, 30.);
            assert_eq!(page[0].bbox.y, 500.);
        }
    }

    #[test]
    fn the_text_can_begin_a_little_before_the_edge_of_the_initial() {
        for (left, placed) in [(63.99, true), (62., true), (59., false)] {
            let mut page = [
                run("C", 40., 100., 32., 24.),
                run("hina and", left, 115., 11., 6.),
                run("the river", left, 99.99, 11., 6.),
            ];
            place(&mut page);
            assert_eq!(page[0].bbox.y == 115., placed, "{left}");
            assert_eq!(page[0].bbox.width == left - 40., placed, "{left}");
        }
    }

    #[test]
    fn an_initial_can_rise_above_its_line_and_begin_a_word_in_capitals() {
        let below = run("the river", 64., 100., 11., 6.);
        // A letter of three lines has room for one more above two of them.
        for (size, text, placed) in [
            (40., "hina and", true),
            (56., "hina and", false),
            (32., "HINA and", true),
            (32., "Hina and", false),
        ] {
            let cap = run("C", 40., 100., size, 24.);
            let mut page = [cap, run(text, 64., 115., 11., 6.), below.clone()];
            place(&mut page);
            assert_eq!(page[0].bbox.y == 115., placed, "{size} {text}");
        }
    }

    #[test]
    fn the_tags_can_give_an_initial_a_piece_of_its_own() {
        for (own, placed) in [(Some(4), true), (None, false)] {
            let mut page = [
                run("C", 40., 100., 32., 24.),
                run("hina and", 64., 115., 11., 6.),
                run("the river", 64., 100., 11., 6.),
            ];
            (page[0].mcid, page[1].mcid, page[2].mcid) = (own, Some(5), Some(6));
            place(&mut page);
            assert_eq!(page[0].bbox.y == 115., placed);
            assert_eq!(page[0].mcid, own);
        }
    }

    #[test]
    fn an_initial_on_its_first_line_has_the_size_of_the_text() {
        let cap = run("J", 40., 115., 32., 16.);
        let line = run("uan and", 56., 115.2, 11., 6.);
        let below = run("the river", 40., 102., 11., 6.);
        let mut page = [cap.clone(), line.clone(), below.clone()];
        place(&mut page);
        assert_eq!((page[0].bbox.y, page[0].font_size), (115.2, 11.));
        // A letter that stands alone, one before another word and one beside a text keep their size.
        for others in [
            vec![line.clone()],
            vec![run(" and", 56., 115., 11., 6.), below.clone()],
            vec![line, run("the river", 56., 102., 11., 6.)],
        ] {
            let mut page = [vec![cap.clone()], others].concat();
            place(&mut page);
            assert_eq!(page[0].font_size, 32.);
        }
    }

    #[test]
    fn a_whole_glyphs_clearance_remains_a_gap() {
        let mut page = [
            run("Q", 40., 100., 32., 20.),
            run("slope", 68., 115., 11., 6.),
            run("rate", 68., 100., 11., 6.),
        ];
        place(&mut page);
        assert_eq!(page[0].bbox.y, 115.);
        assert_eq!(page[0].bbox.width, 20.);
    }

    #[test]
    fn a_heading_cannot_exhaust_the_budget_before_the_initial() {
        let mut page = vec![run("U", 36., 700., 22., 14.); MAX_PROBES + 1];
        page.push(run("L", 56., 500., 30., 18.));
        page.push(run("orem ipsum", 76., 513., 10., 5.));
        page.push(run("dolor sit", 76., 500., 10., 5.));
        place(&mut page);
        assert_eq!(page[MAX_PROBES + 1].bbox.y, 513.);
    }

    #[test]
    fn a_page_of_isolated_letters_is_bounded() {
        let mut page = vec![run("E", 50., 200., 48., 38.); 100_000];
        page.push(run("ordinary", 100., 220., 12., 6.));
        place(&mut page);
        assert!(page[..100_000].iter().all(|s| s.font_size == 48.));
    }
}
