//! The text that a Windows metafile draws with its own text records. A record
//! holds its characters, in UTF-16 or in the code page of its font, the point
//! where they start and how far each one advances, so its words need no
//! recognizer. Runs of glyph numbers and runs in a symbol font do not say which
//! characters they draw: they are left out and counted.
use doctwill_core::scripts::Script;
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
}

/// What the records of a drawing say.
#[derive(Default)]
pub(crate) struct Words {
    /// Its lines in reading order.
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
    /// A clip does not simply hold the whole drawing.
    pub doubt: bool,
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
/// over the same place, such as a shadow, counts once.
pub(super) fn lines(pieces: Vec<Piece>) -> Vec<String> {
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
        out.extend(group_lines(group));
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
struct Placed {
    text: String,
    from: f32,
    to: f32,
    across: f32,
    height: f32,
}

fn group_lines(group: Vec<Piece>) -> Vec<String> {
    let Some(first) = group.first() else {
        return Vec::new();
    };
    let along = first.along;
    let mut placed: Vec<Placed> = group
        .into_iter()
        .map(|p| {
            let from = p.start.x * along.x + p.start.y * along.y;
            Placed {
                from,
                to: from + p.length.max(0.),
                across: p.start.y * along.x - p.start.x * along.y,
                height: p.height,
                text: p.text,
            }
        })
        .collect();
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

    fn piece(text: &str, x: f32, y: f32, length: f32, height: f32) -> Piece {
        Piece {
            text: text.into(),
            start: Point::from_xy(x, y),
            along: Point::from_xy(1., 0.),
            length,
            height,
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
        assert_eq!(found, ["Gruppe 1", "Second2 line"]);
    }

    #[test]
    fn a_shadow_counts_once_and_turned_text_comes_last() {
        let up = |text: &str, y: f32| Piece {
            text: text.into(),
            start: Point::from_xy(5., y),
            along: Point::from_xy(0., -1.),
            length: 5.,
            height: 10.,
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
