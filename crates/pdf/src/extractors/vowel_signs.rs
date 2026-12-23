//! Vowel signs and tone marks that a file draws by themselves, in Thai, Lao and
//! the scripts of India and its neighbours.
//!
//! Such a glyph has no width. Word gives each glyph a show of its own and
//! rounds the moves of the pen between them, so that the next letter can begin
//! a little further left than the sign. By their places the sign would follow
//! that letter: "จงัหวดั" for "จังหวัด". In the order of the file it stands right.
use crate::layout::TextSpan;
use unicode_normalization::char::is_combining_mark;

/// What is drawn next begins at the end of a letter, up to this share of the em.
const NEAR: f32 = 0.2;
/// A glyph narrower than this share of the em has no width.
const NARROW: f32 = 0.1;
/// No letter carries more signs than this.
const SIGNS: usize = 8;

/// Whether a character is of one of these scripts.
fn of_these(c: char) -> bool {
    matches!(c, '\u{900}'..='\u{109f}' | '\u{1780}'..='\u{17ff}')
}

/// How far behind the end of a run the next one begins, as a share of the em, if
/// both stand on one line and are of one kind.
fn gap(run: &TextSpan, next: &TextSpan) -> Option<f32> {
    let em = run.font_size.max(next.font_size);
    let level = |run: &TextSpan| run.wmode == 0 && run.rotation_degrees == 0.;
    let beside = level(run)
        && level(next)
        && (next.bbox.y - run.bbox.y).abs() <= 0.5 * em
        && next.bbox.x >= run.bbox.x - NEAR * em;
    let alike = (next.mcid, next.color, next.is_invisible)
        == (run.mcid, run.color, run.is_invisible)
        && (&next.mcid_scope, &next.artifact_type) == (&run.mcid_scope, &run.artifact_type);
    (beside && alike).then(|| (next.bbox.x - run.bbox.right()) / em)
}

/// Moves the end of a run of `count` characters. Its last letter becomes wider
/// or narrower by that.
fn end_at(run: &mut TextSpan, count: usize, x: f32) {
    let room = x - run.bbox.right();
    run.bbox.width += room;
    run.char_x_offsets.clear();
    if run.char_widths.len() == count {
        let letter = |c: char| c != ' ' && !is_combining_mark(c);
        let back = run.text.chars().rev().take(SIGNS).position(letter);
        let width = &mut run.char_widths[count - 1 - back.unwrap_or(0)];
        *width = (*width + room).max(0.);
    }
}

/// Joins each glyph that has no width with the letter before it.
pub(super) fn join(spans: &mut Vec<TextSpan>) {
    let concerns = |run: &TextSpan| !run.text.is_ascii() && run.text.contains(of_these);
    if !spans.iter().any(concerns) {
        return;
    }
    let mut kept: Vec<TextSpan> = Vec::with_capacity(spans.len());
    // The number of characters of the last run.
    let mut count = 0;
    let mut rest = std::mem::take(spans).into_iter().peekable();
    while let Some(run) = rest.next() {
        let own = run.text.chars().count();
        let thin = run.bbox.width < NARROW * run.font_size;
        let signs = thin && own > 0 && run.text.chars().all(of_these);
        let touches = |last: &&mut TextSpan| {
            last.text.ends_with(of_these) && gap(last, &run).is_some_and(|gap| gap <= NEAR)
        };
        if let Some(last) = kept.last_mut().filter(|last| signs && touches(last)) {
            // The letter ends where the next one begins, and not behind the glyph itself.
            let end = last.bbox.right();
            let next = rest
                .peek()
                .filter(|next| gap(last, next).is_some_and(|gap| gap > -NEAR));
            let begin = next.map_or(end, |next| next.bbox.x);
            end_at(last, count, begin.min(run.bbox.right().max(end)));
            last.text.push_str(&run.text);
            if last.char_widths.len() == count {
                last.char_widths.resize(count + own, 0.);
            }
            count += own;
            continue;
        }
        count = own;
        kept.push(run);
    }
    *spans = kept;
}
