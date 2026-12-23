//! Text beside much larger letters: a column of text at the side of a title, or the words that explain
//! a large number. One of its lines can stand at the height of the large letters, nearer to them than
//! their blank is wide. It goes on in the line below it all the same, and not in the letters.
use super::{Bit, Piece, join};
use doctwill_core::letters::Letter;

/// Text of this share of the size of the letters beside it can belong to their line.
const SIZE: f32 = 0.6;
/// The letters of a raised and a lowered mark at most.
const MARK: usize = 16;
/// Bits and signs of a text, and lines of about one height, that are looked at.
const NEAR: usize = 256;

/// The lines of a page from the lowest one: the first bit of each, as far as it matters, and its letters.
pub(super) struct Lines(Vec<Line>);

struct Line {
    y: f32,
    x0: f32,
    em: f32,
    axis: i8,
    letters: usize,
}

/// The bits of a line in runs of large and of small type.
fn runs<'p, 'a>(p: &'p Piece<'a>) -> impl Iterator<Item = &'p [Bit<'a>]> {
    let top = p.bits.iter().map(|b| b.em).fold(0., f32::max);
    (p.bits).chunk_by(move |a, b| (a.em < SIZE * top) == (b.em < SIZE * top))
}

fn letters(bits: &[Bit], is: fn(char) -> bool) -> usize {
    let signs = bits.iter().take(NEAR).flat_map(|b| b.text.chars());
    signs.take(NEAR).filter(|&c| is(c)).count()
}

impl Lines {
    pub(super) fn of(pieces: &[Piece]) -> Self {
        let line = |run: &[Bit]| Line {
            y: run[0].y,
            x0: run[0].x0,
            em: run[0].em,
            axis: run[0].axis,
            letters: letters(run, char::is_letter),
        };
        let mut lines: Vec<_> = pieces.iter().flat_map(runs).map(line).collect();
        lines.sort_by(|a, b| a.y.total_cmp(&b.y));
        Self(lines)
    }

    /// Whether `text` stands beside `large` letters: a line of the same block stands right above or
    /// below it, and the two have more letters than a mark that is raised and one that is lowered. One
    /// large letter begins the first word of a text, and a sign its item.
    fn beside(&self, large: &[Bit], text: &[Bit]) -> bool {
        let (b, own) = (&text[0], letters(text, char::is_letter));
        let base = large.iter().take(NEAR).filter(|l| b.em < SIZE * l.em);
        let signs = base.flat_map(|l| l.text.chars()).take(NEAR);
        if signs.filter(|c| c.is_letter_or_digit()).nth(1).is_none() {
            return false;
        }
        let from = self.0.partition_point(|l| l.y < b.y - 2.2 * b.em);
        let near = self.0[from..].iter().take(NEAR);
        near.take_while(|l| l.y <= b.y + 2.2 * b.em).any(|l| {
            l.axis == b.axis
                && (l.y - b.y).abs() > 0.6 * b.em
                && (l.em - b.em).abs() < 0.12 * b.em
                && (l.x0 - b.x0).abs() < 1.5 * b.em
                && l.letters + own > MARK
        })
    }

    /// Whether one of two pieces is text that stands beside the letters of the other one.
    pub(super) fn apart(&self, a: &Piece, b: &Piece) -> bool {
        let (text, large) = if a.em < b.em { (a, b) } else { (b, a) };
        text.em < SIZE * large.em && self.beside(&large.bits, &text.bits)
    }

    /// The pieces, with text beside large letters as pieces of its own.
    pub(super) fn part<'a>(&self, pieces: Vec<Piece<'a>>) -> Vec<Piece<'a>> {
        let mut out = Vec::with_capacity(pieces.len());
        for p in pieces {
            if runs(&p).nth(1).is_none() {
                out.push(p);
                continue;
            }
            let runs: Vec<_> = runs(&p).collect();
            let (mut cuts, mut at) = (vec![0], 0);
            for pair in runs.windows(2) {
                at += pair[0].len();
                let (large, text) = match pair[0][0].em < pair[1][0].em {
                    true => (pair[1], pair[0]),
                    false => (pair[0], pair[1]),
                };
                if self.beside(large, text) {
                    cuts.push(at);
                }
            }
            if cuts.len() == 1 {
                out.push(p);
                continue;
            }
            cuts.push(p.bits.len());
            for cut in cuts.windows(2) {
                out.extend(join(p.bits[cut[0]..cut[1]].to_vec()));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::{pieces, tests::run};
    use doctwill_pdf::layout::TextSpan;

    fn text(text: &str, x: f32, y: f32, em: f32, sequence: usize) -> TextSpan {
        let mut span = run(text, x, y, em / 2., sequence);
        (span.font_size, span.bbox.height) = (em, em);
        span
    }

    /// What stands on each line, in the order in which the lines are painted.
    fn lines(spans: &[TextSpan]) -> Vec<String> {
        let read = pieces(spans).unwrap();
        let words = |p: &super::Piece| p.bits.iter().map(|b| b.text).collect::<Vec<_>>().join("+");
        read.iter().map(words).collect()
    }

    const BLOCK: [&str; 3] = [
        "in costume, bring a lamp",
        "for the way home is long",
        "and dark",
    ];

    /// The second line of the block stands on the baseline of the title, the first one as high as a
    /// raised mark. The title is painted before the block, between its lines or behind it.
    #[test]
    fn a_block_beside_a_large_title_keeps_its_lines() {
        for at in 0..=BLOCK.len() {
            let mut spans: Vec<_> = (BLOCK.iter().enumerate())
                .map(|(i, line)| {
                    text(
                        line,
                        76.,
                        12. - 12. * i as f32,
                        10.,
                        i + usize::from(i >= at),
                    )
                })
                .collect();
            spans.insert(at, text("MUSIC", 0., 0., 30., at));
            let mut expected = BLOCK.to_vec();
            expected.insert(at, "MUSIC");
            assert_eq!(lines(&spans), expected);
        }
    }

    /// A block at the left of a large number, whose line is painted right before the number.
    #[test]
    fn a_block_before_a_large_number_keeps_its_lines() {
        let spans = [
            text("people lived in the town", 0., 12., 10., 0),
            text("at the end of the year", 0., 0., 10., 1),
            text("4,200", 112., 0., 30., 2),
        ];
        let expected = [
            "people lived in the town",
            "at the end of the year",
            "4,200",
        ];
        assert_eq!(lines(&spans), expected);
    }

    /// The mark of the title is painted apart from it. Behind the mark the title goes on from its own
    /// baseline, on which the second line of the block stands.
    #[test]
    fn a_block_beside_a_title_with_a_mark_keeps_its_lines() {
        let mut spans = vec![text("®", 75.5, 16., 12., 0)];
        for (i, line) in BLOCK.iter().enumerate() {
            spans.push(text(line, 92., 12. - 12. * i as f32, 10., i + 1));
        }
        spans.push(text("MUSIC", 0., 0., 30., 4));
        assert_eq!(lines(&spans), ["MUSIC+®", BLOCK[0], BLOCK[1], BLOCK[2]]);
    }

    /// Text that is no block beside large letters goes on in their line.
    #[test]
    fn a_single_text_stays_on_the_line_of_large_letters() {
        let label = |y| text("Summary of our initiatives", 33., y, 10., 1);
        let number = || text("06", 0., 0., 30., 0);
        // One line at either height, alone or with a text below it that is no part of its block: one
        // that begins at the margin, or a much smaller one.
        for y in [0., 9.] {
            let joined = "06+Summary of our initiatives";
            assert_eq!(lines(&[number(), label(y)]), [joined]);
            for below in [
                text("The next paragraph", 0., y - 14., 10., 2),
                text("See the notes", 33., y - 9., 6., 2),
            ] {
                let next = below.text.clone();
                assert_eq!(lines(&[number(), label(y), below]), [joined, &next]);
            }
        }
        // The first letter of a text is large, and its lines stand beside it.
        let spans = [
            text("T", 0., 0., 30., 0),
            text("he first line of the text", 15.5, 10., 10., 1),
            text("and the one on its baseline", 15.5, 0., 10., 2),
        ];
        assert_eq!(lines(&spans)[0], "T+he first line of the text");
        // A raised mark above a lowered one, and a text that is not much smaller than the letters.
        let spans = [
            text("CO", 0., 0., 30., 0),
            text("total", 30.5, 10., 10., 1),
            text("dry", 30.5, -4., 10., 2),
        ];
        assert_eq!(lines(&spans), ["CO+total", "dry"]);
        let spans = [
            text("Town and", 0., 0., 15., 0),
            text("country houses", 60.5, 0., 10., 1),
            text("country gardens", 60.5, -12., 10., 2),
        ];
        assert_eq!(lines(&spans)[0], "Town and+country houses");
    }
}
