//! The text that a Windows metafile draws with its own text records. A record
//! holds its characters, in UTF-16 or in the code page of its font, the point
//! where they start and how far each one advances, so its words need no
//! recognizer. Runs of glyph numbers and runs in a symbol font do not say which
//! characters they draw: they are left out and counted.
use tiny_skia::Point;

/// One run of text where the drawing puts it, in its pixels.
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
    /// Runs that were left out because they do not say which characters they draw.
    pub unread: usize,
    /// The records stopped being readable before the end of the drawing.
    pub cut: bool,
    /// Something in the drawing may hide part of its text: a clip that does not
    /// simply hold the whole drawing, or letters in the colour they stand on.
    pub hidden: bool,
    /// Runs that were left out because they stand on their own colour.
    pub withheld: usize,
}

/// Angles closer than this, in degrees, are one direction of reading.
const SAME_ANGLE: f32 = 2.;
/// Baselines closer than this part of the lower letters belong to one line. A
/// superscript stands about a third of a letter higher.
const SAME_LINE: f32 = 0.5;
/// A gap wider than this part of the letters is a space. A space is about a
/// quarter of a letter, the gap between two letters of a word near nothing.
const SPACE: f32 = 0.15;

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
