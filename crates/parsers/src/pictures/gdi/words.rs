//! The text that a Windows metafile draws with its own text records. A record
//! holds its characters, in UTF-16 or in the code page of its font, the point
//! where they start and how far each one advances, so its words need no
//! recognizer. Runs of glyph numbers and runs in a symbol font do not say which
//! characters they draw: they are left out and counted.
use doctwill_core::scripts::{self, Script};
use tiny_skia::Point;

/// One run of text where the drawing puts it, in its pixels.
#[cfg_attr(test, derive(Clone))]
pub(super) struct Piece {
    pub text: String,
    /// Where its baseline starts.
    pub start: Point,
    /// The direction of its baseline, a unit vector.
    pub along: Point,
    /// How far its letters advance along the baseline.
    pub length: f32,
    /// The height of its letters.
    pub height: f32,
    /// Whether the file says how wide its letters are. Else the length is a guess.
    pub exact: bool,
}

/// What the records of a drawing say.
#[derive(Default)]
pub(crate) struct Words {
    /// Its lines in reading order, with marks around raised and lowered letters.
    pub lines: Vec<String>,
    /// The equations of trend lines and how well they fit, with marks around raised letters. None if
    /// the drawing holds a run that was left out.
    pub fits: Vec<String>,
    /// Runs that were left out because they do not say which characters they draw.
    pub unread: usize,
    /// The records stopped being readable before the end of the drawing.
    pub cut: bool,
    /// Runs that were left out because the drawing may hide them: a clip does not surely
    /// show them, they stand on their own colour, or something is painted over them.
    pub hidden: usize,
    /// Something of the drawing may not show: a crop or a clip leaves out what nobody can tell, or it
    /// cuts off a part of what the records fill.
    pub doubt: bool,
    /// A clip does not simply hold the whole drawing.
    pub clipped: bool,
    /// How many shapes the records fill. Letters that they draw as outlines are such shapes.
    pub filled: usize,
}

/// Angles closer than this, in degrees, are one direction of reading.
const SAME_ANGLE: f32 = 2.;
/// Baselines closer than this part of the lower letters belong to one line. A
/// superscript stands about a third of a letter higher.
const SAME_LINE: f32 = 0.5;
/// A gap wider than this part of the letters is a space. A space is about a
/// quarter of a letter, the gap between two letters of a word near nothing.
const SPACE: f32 = 0.15;

/// No equation is longer than this, not even one with the sixth power, the highest there is.
const MAX_FIT: usize = 256;

/// The lines of the runs: those that read in one direction together, along it,
/// line after line from the top. A run that repeats the text of the one before
/// over the same place, such as a shadow, counts once. `whole` says that no run was left out.
pub(super) fn lines(pieces: Vec<Piece>, whole: bool) -> Vec<String> {
    let mut groups: Vec<(f32, Vec<Piece>)> = Vec::new();
    for piece in pieces {
        if piece.text.trim().is_empty() || !piece.height.is_finite() || piece.height <= 0. {
            continue;
        }
        let angle = piece.along.y.atan2(piece.along.x).to_degrees();
        let near = |a: f32| {
            let d = (a - angle).rem_euclid(360.);
            d.min(360. - d) < SAME_ANGLE
        };
        match groups.iter_mut().find(|(a, _)| near(*a)) {
            Some((_, group)) => group.push(piece),
            None => groups.push((angle, vec![piece])),
        }
    }
    // Text that reads from left to right comes first, then the turned text.
    groups.sort_by(|a, b| {
        let tilt = |angle: f32| angle.abs().min(360. - angle.abs());
        tilt(a.0).total_cmp(&tilt(b.0))
    });
    let mut out = Vec::new();
    for (_, group) in groups {
        out.extend(group_lines(group, whole));
    }
    out
}

/// What Office draws beside the trend lines of a chart, such as `y = 0.05x² + 2` and `R² = 0.95`. Each
/// is a few runs, one after the other, and an exponent is a smaller one that stands higher.
pub(super) fn fits(pieces: &[Piece]) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = pieces;
    while let Some((first, more)) = rest.split_first() {
        rest = more;
        let text = first.text.trim_start();
        let equation = text.starts_with("y = ");
        if !equation && text != "R" || !(first.height > 0. && first.height.is_finite()) {
            continue;
        }
        let across = |run: &Piece| run.start.y * first.along.x - run.start.x * first.along.y;
        let from = |run: &Piece| run.start.x * first.along.x + run.start.y * first.along.y;
        let (size, base) = (first.height, across(first));
        let mut end = from(first) + first.length;
        let mut line = text.to_owned();
        while let Some((run, more)) = rest.split_first() {
            let higher = base - across(run);
            let near = |distance: f32| distance.abs() < SAME_LINE * size;
            if !near(from(run) - end) || !near(higher) || run.height > 1.1 * size {
                break;
            }
            if run.height < 0.9 * size && higher > 0. && !run.text.trim().is_empty() {
                line.push_str(&Script::Raised.mark(&run.text));
            } else {
                line.push_str(&run.text);
            }
            (rest, end) = (more, from(run) + run.length);
        }
        let line = line.trim_end();
        let whole = equation && line != "y =" || !equation && line.contains(" = ");
        if whole && line.len() <= MAX_FIT {
            found.push(line.to_owned());
        }
    }
    found
}

/// A run placed along the direction of its group: the start and end along the
/// baseline, and the baseline across it.
#[derive(Clone)]
struct Placed {
    text: String,
    from: f32,
    to: f32,
    /// Where the letters on the baseline end, before any that are raised or lowered.
    base: f32,
    across: f32,
    height: f32,
    exact: bool,
}

/// Put raised and lowered runs behind the letters that they belong to: a few smaller letters that
/// begin where the others end, off their baseline by a sixth of their own height or more. Office
/// draws an exponent so far above that it would be a line of its own. `whole` says that no run was
/// left out.
fn raise(group: &[Placed], whole: bool) -> Vec<Placed> {
    let mut runs: Vec<Placed> = Vec::with_capacity(group.len());
    // Where the runs of each baseline and height begin
    let row = |run: &Placed, from: f32| (run.across, run.height, from);
    let order = |a: &(f32, f32, f32), b: &(f32, f32, f32)| {
        (a.0.total_cmp(&b.0)).then(a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
    };
    let mut rows: Vec<_> = group.iter().map(|run| row(run, run.from)).collect();
    rows.sort_by(order);
    // The letters on the line that a mark could belong to, and the first run of their last mark
    let (mut line, mut last) = (0, None::<(&Placed, String)>);
    let mut at = 0;
    // A program draws the runs of a line one after the other.
    while let Some(run) = group.get(at) {
        let base = runs.get(line);
        let (Some(up), Some(base)) = (base.and_then(|base| base.raises(run)), base) else {
            (line, last) = (runs.len(), None);
            runs.push(run.clone());
            at += 1;
            continue;
        };
        // The runs that look the same, up to a word gap further on, are one text.
        let near = |a: f32, b: f32| (a - b).abs() <= SPACE * run.height;
        let (mut words, mut end, first) = (run.text.clone(), (run.from, run.to), at);
        at += 1;
        while let Some(next) = group.get(at)
            && near(next.across, run.across)
            && near(next.height, run.height)
            && (near(next.from, end.1) || (0. ..0.5 * run.height).contains(&(next.from - end.1)))
        {
            if !near(next.from, end.1) {
                words.push(' ');
            }
            words.push_str(&next.text);
            end = (next.from, next.to);
            at += 1;
        }
        let (from, to) = end;
        // The shadow of the last mark counts once.
        if last.as_ref().is_some_and(|(of, text)| {
            *text == words && near(of.from, run.from) && near(of.across, run.across)
        }) {
            continue;
        }
        // The sign of an exponent may be one of the runs that were left out. That shows as a gap, but
        // only where the file says how wide the letters before it are.
        let power = up && words.trim_start().starts_with(|c: char| c.is_ascii_digit());
        let sure = !power || whole || base.exact;
        let after = group.get(at).filter(|next| near(next.from, to));
        let after = after.and_then(|next| next.text.chars().next());
        // An equation draws its letters font by font: the `n` of `a₂ₙ` first, as it is in italics, and
        // then the 2. Half an index is a wrong one.
        let past = row(run, from + SPACE * run.height);
        let next = rows.partition_point(|other| order(other, &past).is_le());
        let gap = if whole && run.exact { 0.5 } else { 1. };
        let half = rows.get(next).is_some_and(|other| {
            (other.0, other.1) == (run.across, run.height) && other.2 - to < gap * run.height
        });
        let sure = sure && (after.is_some() || !half);
        // Letters between letters are an ornament elsewhere. These are smaller, as in `MoₓW`. Between
        // the marks of two notes can be a gap.
        let before = base.text.chars().next_back();
        let notes = words.replace(", ", ",");
        let notes = Some(notes).filter(|text| !text.contains(char::is_alphabetic));
        let mark = notes.as_deref().unwrap_or(&words);
        let attached = |before, after| scripts::attached(mark, before, after);
        if !(sure && (attached(before, None) || attached(None, after))) {
            runs.extend_from_slice(&group[first..at]);
            continue;
        }
        let script = match up {
            true => Script::Raised,
            false => Script::Lowered,
        };
        let (base, shown) = (&mut runs[line], words.trim());
        // A blank at an end of the run stays, outside of the mark.
        base.text
            .push_str(&words.replacen(shown, &script.mark(shown), 1));
        base.to = base.to.max(to);
        last = Some((run, words));
    }
    runs
}

impl Placed {
    /// Whether a run that begins where this one ends stands above its line, or below it.
    fn raises(&self, run: &Self) -> Option<bool> {
        let up = self.across - run.across;
        // On the axes of charts an exponent can stand as high as two thirds of the letters. What is
        // as far off as they are high is another line.
        let apart = up.abs() * 6. >= run.height && up.abs() < self.height;
        // An index and an exponent can stand one above the other.
        let mut ends = [self.to, self.base].into_iter();
        let touches = ends.any(|end| (run.from - end).abs() <= SPACE * self.height);
        (apart && touches && run.height < 0.9 * self.height).then_some(up > 0.)
    }
}

fn group_lines(group: Vec<Piece>, whole: bool) -> Vec<String> {
    let Some(first) = group.first() else {
        return Vec::new();
    };
    let along = first.along;
    let placed = group.into_iter().map(|p| {
        let from = p.start.x * along.x + p.start.y * along.y;
        let to = from + p.length.max(0.);
        Placed {
            from,
            to,
            base: to,
            across: p.start.y * along.x - p.start.x * along.y,
            height: p.height,
            text: p.text,
            exact: p.exact,
        }
    });
    let mut placed = raise(&placed.collect::<Vec<_>>(), whole);
    placed.sort_by(|a, b| {
        a.across
            .total_cmp(&b.across)
            .then(a.from.total_cmp(&b.from))
    });
    let mut lines: Vec<(f32, f32, Vec<Placed>)> = Vec::new();
    for run in placed {
        let joins = lines.last().is_some_and(|(across, height, _)| {
            (run.across - across).abs() <= SAME_LINE * height.min(run.height)
        });
        if joins && let Some((_, height, runs)) = lines.last_mut() {
            *height = height.max(run.height);
            runs.push(run);
        } else {
            lines.push((run.across, run.height, vec![run]));
        }
    }
    lines
        .into_iter()
        .filter_map(|(_, _, mut runs)| {
            runs.sort_by(|a, b| a.from.total_cmp(&b.from));
            let mut text = String::new();
            let mut last: Option<&Placed> = None;
            for run in &runs {
                if let Some(before) = last {
                    let size = before.height.max(run.height);
                    if run.text == before.text && (run.from - before.from).abs() < SPACE * size {
                        continue;
                    }
                    let gap = run.from - before.to;
                    let spaced = text.ends_with(char::is_whitespace)
                        || run.text.starts_with(char::is_whitespace);
                    if gap > SPACE * size && !spaced {
                        text.push(' ');
                    }
                }
                text.push_str(&run.text);
                last = Some(run);
            }
            let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
            (!line.is_empty()).then_some(line)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(pieces: Vec<Piece>) -> Vec<String> {
        super::lines(pieces, true)
    }

    fn piece(text: &str, x: f32, y: f32, length: f32, height: f32) -> Piece {
        Piece {
            text: text.into(),
            start: Point::from_xy(x, y),
            along: Point::from_xy(1., 0.),
            length,
            height,
            exact: true,
        }
    }

    #[test]
    fn runs_join_into_words_and_lines() {
        let found = lines(vec![
            piece("Gru", 10., 20., 15., 10.),
            piece("ppe", 25., 20., 15., 10.),
            piece("1", 46., 20., 5., 10.),
            piece("Second", 10., 40., 30., 10.),
            // A superscript a third of a letter higher stays on its line.
            piece("2", 41., 37., 3., 6.),
            piece("line", 50., 40., 18., 10.),
        ]);
        let raised = Script::Raised.mark("2");
        assert_eq!(found, ["Gruppe 1", &format!("Second{raised} line")]);
    }

    #[test]
    fn small_letters_off_the_baseline_are_raised_or_lowered() {
        let [raised, lowered] =
            [Script::Raised, Script::Lowered].map(|script| move |text: &str| script.mark(text));
        // As Office draws `10⁻⁶ kg CO₂.`: an exponent stands two fifths of a letter higher.
        let found = lines(vec![
            piece("10", 0., 40., 20., 20.),
            piece("-", 20., 32., 4., 13.),
            piece("6 ", 24., 32., 10., 13.),
            piece(" kg CO", 34., 40., 57., 20.),
            piece("2", 91., 43., 7., 13.),
            piece(".", 98., 40., 5., 20.),
            // Letters on the same line that stand a little higher
            piece("Costs", 130., 35., 40., 20.),
        ]);
        let exponent = raised("-6");
        assert_eq!(
            found,
            [format!("10{exponent} kg CO{}. Costs", lowered("2"))]
        );
        // An index below an exponent, letters that are as narrow as a shadow, and a shadow
        let found = lines(vec![
            piece("E", 0., 40., 12., 20.),
            piece("l", 12., 45., 3., 13.),
            piece("l", 15., 45., 3., 13.),
            piece("2", 12., 32., 7., 13.),
            piece("2", 12.5, 32.5, 7., 13.),
        ]);
        assert_eq!(found, [format!("E{}{}", lowered("ll"), raised("2"))]);
        // The shadow of a whole line
        let line = |by: f32| {
            [
                piece("SO", by, 40. + by, 24., 20.),
                piece("2", 24. + by, 43. + by, 7., 13.),
                piece(" and more", 31. + by, 40. + by, 80., 20.),
            ]
        };
        let found = lines(line(0.5).into_iter().chain(line(0.)).collect());
        assert_eq!(found, [format!("SO{} and more", lowered("2"))]);
        // A sixth of its letters and a little less, letters that are as large, words, and a gap
        let beside = |text: &str, x: f32, up: f32, height: f32| {
            lines(vec![
                piece("Load", 0., 40., 40., 20.),
                piece(text, x, 40. - up, 10., height),
                piece("s", 50., 40., 10., 20.),
            ])
        };
        assert_eq!(beside("2", 40., 2., 12.), [format!("Load{}s", raised("2"))]);
        assert_eq!(beside("2", 40., 1.9, 12.), ["Load2s"]);
        assert_eq!(beside("2", 40., 4., 18.), ["Load2s"]);
        assert_eq!(
            beside("2", 40., 19.9, 12.),
            [format!("Load{}s", raised("2"))]
        );
        assert_eq!(beside("2", 40., 20., 12.), ["2", "Load s"]);
        assert_eq!(beside("in May", 40., 4., 12.), ["Loadin Mays"]);
        assert_eq!(beside("2", 44., 4., 12.), ["Load 2s"]);
        // The mark of what stands behind it, and small letters between others
        let found = lines(vec![
            piece("at 20 ", 0., 40., 50., 20.),
            piece("o", 50., 32., 7., 13.),
            piece("C: Mo", 57., 40., 50., 20.),
            piece("x", 107., 43., 7., 13.),
            piece("W", 114., 40., 15., 20.),
        ]);
        let [o, x] = [raised("o"), lowered("x")];
        assert_eq!(found, [format!("at 20 {o}C: Mo{x}W")]);
        // Letters drawn one by one on whole pixels: a word, but not two, and none in part
        let index = |x: f32| {
            lines(vec![
                piece("T", 0., 40., 12., 20.),
                piece("i", 12., 43., 4., 13.),
                piece("n", 16., 42., 7., 13.),
                piece("a", x, 43., 6., 13.),
                piece(" = 30", 60., 40., 50., 20.),
            ])
        };
        assert_eq!(index(23.), [format!("T{} = 30", lowered("ina"))]);
        assert_eq!(index(27.), ["Tin a = 30"]);
        let found = lines(vec![
            piece("as in Lee", 0., 40., 90., 20.),
            piece("1,", 90., 33., 10., 13.),
            piece("2", 104., 33., 7., 13.),
        ]);
        assert_eq!(found, [format!("as in Lee{}", raised("1, 2"))]);
        // The blank behind an exponent can belong to its run.
        let found = lines(vec![
            piece("5 m", 0., 40., 30., 20.),
            piece("2 ", 30., 33., 10., 13.),
            piece("or", 40., 40., 20., 20.),
            piece(" 14", 60., 33., 17., 13.),
            piece("C", 77., 40., 14., 20.),
        ]);
        assert_eq!(found, [format!("5 m{} or {}C", raised("2"), raised("14"))]);
    }

    #[test]
    fn an_index_is_not_read_in_part() {
        // As an equation draws `a₂ₙ`: letters in italics first, and no widths
        let guess = |text: &str, x: f32, y: f32, height: f32| Piece {
            exact: false,
            ..piece(text, x, y, height * 0.5, height)
        };
        let [n, a, two] = [
            guess("n", 383., 480., 224.),
            guess("a", 58., 384., 384.),
            guess("2", 255., 480., 224.),
        ];
        let found = super::lines(vec![n, a.clone(), two.clone()], true);
        assert_eq!(found, ["a2n"]);
        let two = |x: f32| lines(vec![a.clone(), two.clone(), guess("n", x, 480., 224.)]);
        let lowered = |text: &str| Script::Lowered.mark(text);
        assert_eq!(two(383.), [format!("a{}", lowered("2n"))]);
        // Each letter with an index of its own
        let found = lines(vec![
            piece("(PPh", 0., 40., 40., 20.),
            piece("3", 40., 43., 7., 13.),
            piece(")", 47., 40., 6., 20.),
            piece("4", 53., 43., 7., 13.),
        ]);
        assert_eq!(found, [format!("(PPh{}){}", lowered("3"), lowered("4"))]);
    }

    #[test]
    fn an_exponent_that_may_have_lost_its_sign_is_none() {
        // The minus of `10⁻³` stands in a symbol font, whose letters nobody knows.
        let raised = |text: &str| format!("10{}", Script::Raised.mark(text));
        let power = |exact: bool, whole: bool, text: &str, x: f32| {
            let ten = Piece {
                exact,
                ..piece("10", 0., 40., 20., 20.)
            };
            super::lines(vec![ten, piece(text, x, 34., 7., 13.)], whole)
        };
        assert_eq!(power(true, false, "3", 26.), ["10 3"]);
        assert_eq!(power(true, false, "3", 20.), [raised("3")]);
        // The file does not say how wide the letters are.
        assert_eq!(power(false, false, "3", 20.), ["103"]);
        assert_eq!(power(false, true, "3", 20.), [raised("3")]);
        assert_eq!(power(false, false, "n", 20.), [raised("n")]);
    }

    #[test]
    fn a_shadow_counts_once_and_turned_text_comes_last() {
        let up = |text: &str, y: f32| Piece {
            text: text.into(),
            start: Point::from_xy(5., y),
            along: Point::from_xy(0., -1.),
            length: 5.,
            height: 10.,
            exact: true,
        };
        let found = lines(vec![
            up("B", 50.),
            piece("Title", 20., 10., 25., 10.),
            piece("Title", 20.5, 10.5, 25., 10.),
            up("A", 55.),
            up("C", 45.),
            piece(" ", 0., 0., 5., 10.),
        ]);
        assert_eq!(found, ["Title", "ABC"]);
    }

    #[test]
    fn an_equation_is_read_as_the_program_draws_it() {
        let raised = |text: &str| Script::Raised.mark(text);
        // Excel draws the exponent two fifths of a letter higher.
        let quadratic = |y: f32| {
            vec![
                piece("Rates", 0., y, 40., 20.),
                piece("y = 0.0527x", 476., y, 142., 23.),
                piece("2", 618., y - 9.4, 10., 15.),
                piece(" - 0.057x + 0.0195", 628., y, 200., 23.),
                piece("R", 591., y + 32., 17., 23.),
                piece("2", 608., y + 22.6, 10., 15.),
                piece(" = 0.9525", 618., y + 32., 90., 23.),
                piece("0", 88., 431., 10., 20.),
            ]
        };
        let equation = format!("y = 0.0527x{} - 0.057x + 0.0195", raised("2"));
        let fit = format!("R{} = 0.9525", raised("2"));
        assert_eq!(fits(&quadratic(83.)), [equation.clone(), fit.clone()]);
        // Two of them
        let two = [quadratic(83.), quadratic(300.)].concat();
        let pair = [equation, fit];
        assert_eq!(fits(&two), [&pair[..], &pair].concat());
        // Other texts, a piece that stands apart, and one without a size
        for others in [
            vec![
                piece("R", 0., 0., 9., 10.),
                piece("Revenue", 0., 20., 40., 10.),
            ],
            vec![
                piece("y = ", 0., 0., 20., 10.),
                piece("3", 90., 0., 5., 10.),
            ],
            vec![piece("y = 2x", 0., 0., 30., f32::NAN)],
            vec![piece("Rate = 3", 0., 0., 30., 10.)],
        ] {
            assert_eq!(fits(&others), [""; 0]);
        }
        let line = vec![piece("y = 2x + 1", 0., 0., 50., 10.)];
        assert_eq!(fits(&line), ["y = 2x + 1"]);
    }

    #[test]
    fn runs_without_size_or_text_say_nothing() {
        assert!(
            lines(vec![
                piece("x", 0., 0., 1., 0.),
                piece("  ", 0., 0., 1., 9.)
            ])
            .is_empty()
        );
        assert!(lines(vec![piece("x", 0., 0., 1., f32::NAN)]).is_empty());
    }
}
