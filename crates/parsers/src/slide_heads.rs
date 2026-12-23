//! The headings within a slide, as a poster has them: short lines that stand out, each above what it names.
//!
//! No slide says so of its texts. One sees it, because several lines that look alike each stand out from
//! the text below them. One that is alone is a line that somebody stressed, and on a slide of few words
//! the lines that stand out are names in a picture. A wrong heading is worse than none.
use crate::slide_titles::{ABOVE, LEVEL, Line, Text, address, larger, letters, words};
use doctwill_core::titles::caption;
use office_oxide::ir::{Element, Heading, InlineContent, Paragraph};
use std::ops::Range;

/// The most words and rows of a heading.
const WORDS: usize = 12;
const ROWS: f64 = 3.5;
/// How many words a slide with headings says beside its title.
const SPEAKS: usize = 40;
/// How many headings of a slide look alike.
const MANY: usize = 3;
/// How many times as many words as the heading the text below it has. A name below a name is no text.
const MORE: usize = 2;
/// How far below a heading its text begins at most, as a share of the height of the slide.
const NEAR: f64 = 0.12;
/// How much of the narrower one a heading and its text have in common, from side to side.
const COLUMN: f64 = 0.5;
/// The most texts of a slide that are looked at. One with more of them is a drawing.
const TEXTS: usize = 500;

/// A heading within a slide.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Head {
    /// The text that it stands in, and its lines there.
    pub text: usize,
    pub lines: Range<usize>,
    /// The text or the table below that it names, if that is one of its own.
    pub names: Option<usize>,
}

/// Lines that may be a heading.
struct Found {
    head: Head,
    /// Whether they are bold, and their size.
    look: (bool, u32),
    /// Whether one sees it by the text below them.
    sure: bool,
}

/// The headings within a slide of this `height`. The first `titled` lines of each text are the title, and
/// `shows` are the frames of its pictures and charts.
pub(crate) fn heads(
    texts: &[Text],
    titled: &[usize],
    shows: &[[f64; 4]],
    height: f64,
) -> Vec<Head> {
    let own = |at: usize| titled[at]..texts[at].lines.len();
    let mut said = 0;
    let mut lines = (0..texts.len()).flat_map(|at| &texts[at].lines[own(at)]);
    let speaks = lines.any(|line| {
        said += words(&line.text);
        said >= SPEAKS
    });
    if !speaks || texts.len() > TEXTS {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (at, text) in texts.iter().enumerate().filter(|(_, text)| text.level) {
        let all = own(at);
        let mut from = all.start;
        while from < all.end {
            let to = from + alike(&text.lines[from..]);
            let (head, below) = (&text.lines[from..to], &text.lines[to..]);
            let named = from == all.start || stands_out(&head[0], &text.lines[from - 1]);
            if let Some(many) = says(head).filter(|_| named) {
                let mut add = |names, sure| {
                    found.push(Found {
                        head: Head {
                            text: at,
                            lines: from..to,
                            names,
                        },
                        look: (head[0].bold, head[0].size),
                        sure,
                    });
                };
                if let Some(next) = below.first() {
                    let more = &below[..alike(below)];
                    if stands_out(&head[0], next) {
                        add(None, count(more) >= MORE * many);
                    }
                } else if from == all.start {
                    let others = (texts.iter().enumerate())
                        .filter(|(other, text)| {
                            *other != at && own(*other).start == 0 || text.lines.is_empty()
                        })
                        .map(|(other, text)| (other, text.seen));
                    let shows = shows.iter().copied().enumerate();
                    match below_it(text.seen, others, height) {
                        Some(next) if texts[next].lines.is_empty() => {
                            add((!beside(texts, at, next)).then_some(next), false);
                        }
                        Some(next) => {
                            let lines = &texts[next].lines;
                            if stands_out(&head[0], &lines[0])
                                && count(lines) >= MORE * many
                                && !beside(texts, at, next)
                            {
                                add(Some(next), true);
                            }
                        }
                        None if below_it(text.seen, shows, height).is_some() => add(None, false),
                        None => {}
                    }
                }
            }
            from = to;
        }
    }
    // A text has one heading. Several above it are names in a picture.
    let alone = |found: &[Found]| {
        let mut named = vec![0; texts.len()];
        (found.iter().filter_map(|own| own.head.names)).for_each(|text| named[text] += 1);
        move |own: &Found| own.head.names.is_none_or(|text| named[text] < 2)
    };
    let sole = alone(&found);
    // A text that shrinks to its frame draws the same letters a little smaller.
    let mut looks: Vec<_> = (found.iter().filter(|own| own.sure && sole(own)))
        .map(|own| own.look)
        .collect();
    looks.sort_unstable();
    found.retain(|Found { look, .. }| {
        let (bold, size) = *look;
        let from = looks.partition_point(|own| *own < (bold, size - size / 10));
        let to = looks.partition_point(|own| *own <= (bold, size + size / 9));
        to - from >= MANY
    });
    let sole = alone(&found);
    found.retain(sole);
    found.into_iter().map(|own| own.head).collect()
}

/// How many of the first lines look alike.
fn alike(lines: &[Line]) -> usize {
    let same = |line: &&Line| (line.size, line.bold) == (lines[0].size, lines[0].bold);
    lines.iter().take_while(same).count()
}

fn count(lines: &[Line]) -> usize {
    lines.iter().map(|line| words(&line.text)).sum()
}

/// Whether a line is larger than another one, or bold where that is not.
fn stands_out(line: &Line, other: &Line) -> bool {
    larger(line.size, other.size, ABOVE) || line.bold && !other.bold && line.size >= other.size
}

/// How many words these lines have, if they can be a heading.
fn says(head: &[Line]) -> Option<usize> {
    let many = count(head);
    let rows: f64 = head.iter().map(|line| line.rows).sum();
    // A line that is bold at its beginning only is a point with its name.
    let plain = |line: &Line| {
        let named = line.bold && !line.end.1;
        !named && !line.listed && !line.formula && !address(&line.text)
    };
    let good = (1..=WORDS).contains(&many)
        && rows <= ROWS
        && head.iter().all(plain)
        && head.iter().any(|line| letters(&line.text))
        && !caption(&head[0].text);
    good.then_some(many)
}

/// Whether words stand beside a heading and above the text below it. They can name that text as well.
fn beside(texts: &[Text], head: usize, below: usize) -> bool {
    let [left, top, right, _] = texts[head].seen;
    let [from, bottom, to, _] = texts[below].seen;
    let there = |[a, b, c, d]: [f64; 4]| {
        (left.min(from)..right.max(to)).contains(&((a + c) / 2.0))
            && (top..bottom).contains(&((b + d) / 2.0))
    };
    (texts.iter().enumerate()).any(|(at, own)| {
        ![head, below].contains(&at)
            && there(own.seen)
            && own.lines.iter().any(|line| letters(&line.text))
    })
}

/// The nearest of these frames that stands below another one in its column.
fn below_it(
    [left, top, right, bottom]: [f64; 4],
    others: impl Iterator<Item = (usize, [f64; 4])>,
    height: f64,
) -> Option<usize> {
    let column = |own: &(usize, [f64; 4])| {
        let [from, begins, to, ends] = own.1;
        let shared = right.min(to) - left.max(from);
        shared >= COLUMN * (right - left).min(to - from)
            && begins >= (top + bottom) / 2.0
            && ends > bottom
    };
    let nearest =
        (others.filter(column)).min_by(|(_, one), (_, other)| one[1].total_cmp(&other[1]));
    nearest
        .filter(|(_, own)| own[1] - bottom <= NEAR * height)
        .map(|(at, _)| at)
}

/// The right margin that marks the first line of a heading and a line that goes on with it, in the units of
/// the file and as the shared reader gives it. No file has a negative one.
const FIRST: (&str, i32) = ("-6350", -10);
const NEXT: (&str, i32) = ("-12700", -20);

/// The properties that mark a paragraph as the first line of a heading or as one that goes on with it. What
/// they replace says how the paragraph looks, and a heading has no mark of a list.
pub(crate) fn mark(prefix: &str, first: bool) -> String {
    let (margin, _) = if first { FIRST } else { NEXT };
    format!("<{prefix}pPr marR=\"{margin}\"><{prefix}buNone/></{prefix}pPr>")
}

/// Make headings of the paragraphs of a slide that have a [`mark`]. They stand below the title.
pub(crate) fn raise(elements: &mut [Element]) {
    let level = LEVEL + u8::from(titled(elements));
    within(elements, level);
}

/// Whether a slide has a title, wherever it stands.
fn titled(elements: &[Element]) -> bool {
    elements.iter().any(|own| match own {
        Element::Heading(_) => true,
        Element::TextBox(frame) => titled(&frame.content),
        _ => false,
    })
}

fn within(elements: &mut [Element], level: u8) {
    // The heading in hand, which the next line may go on with.
    let mut hand: Option<usize> = None;
    for at in 0..elements.len() {
        let marked = match &mut elements[at] {
            Element::TextBox(frame) => {
                within(&mut frame.content, level);
                None
            }
            Element::Paragraph(Paragraph {
                indent_right_twips: Some(margin),
                content,
                ..
            }) if [FIRST.1, NEXT.1].contains(margin) => {
                Some((*margin == FIRST.1, std::mem::take(content)))
            }
            // An empty line ends nothing.
            Element::Paragraph(own) if own.content.is_empty() => continue,
            _ => None,
        };
        let Some((first, content)) = marked else {
            hand = None;
            continue;
        };
        if let Some(Element::Heading(head)) = hand
            .filter(|_| !first)
            .and_then(|hand| elements.get_mut(hand))
        {
            head.content.push(InlineContent::LineBreak);
            head.content.extend(content);
            continue;
        }
        elements[at] = Element::Heading(Heading {
            level,
            content,
            ..Heading::default()
        });
        hand = Some(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use office_oxide::ir::TextSpan;

    const HEIGHT: f64 = 100.0;
    /// Twenty words.
    const SAYS: &str = "one two three four five six seven eight nine ten one two three four five six seven eight nine ten";

    fn line(text: &str, size: u32, bold: bool) -> Line {
        Line {
            text: text.to_owned(),
            size,
            bold,
            end: (size, bold),
            rows: 1.0,
            ..Line::default()
        }
    }

    fn text(seen: [f64; 4], lines: Vec<Line>) -> Text {
        Text {
            lines,
            seen,
            level: true,
            body: false,
        }
    }

    /// Texts side by side, a line of these looks above each.
    fn columns(looks: &[(u32, bool)]) -> Vec<Text> {
        let all = looks.iter().enumerate().flat_map(|(n, &(size, bold))| {
            let left = 100.0 * n as f64;
            let head = text(
                [left, 10.0, left + 40.0, 15.0],
                vec![line("Methods", size, bold)],
            );
            let said = text(
                [left, 20.0, left + 80.0, 60.0],
                vec![line(SAYS, 180, false)],
            );
            [head, said]
        });
        all.collect()
    }

    fn found(texts: &[Text], shows: &[[f64; 4]]) -> Vec<(usize, Option<usize>)> {
        let heads = heads(texts, &vec![0; texts.len()], shows, HEIGHT);
        heads.iter().map(|head| (head.text, head.names)).collect()
    }

    #[test]
    fn three_lines_that_look_alike_are_headings() {
        let bold = (180, true);
        let all = vec![(0, Some(1)), (2, Some(3)), (4, Some(5))];
        assert_eq!(found(&columns(&[bold; 3]), &[]), all);
        assert_eq!(found(&columns(&[bold; 2]), &[]), []);
        // Larger by a seventh, or as large and not bold.
        assert_eq!(found(&columns(&[(207, false); 3]), &[]), all);
        assert_eq!(found(&columns(&[(206, false); 3]), &[]), []);
        // A tenth smaller or larger is alike, a fifth is not.
        let sizes = |last| columns(&[bold, (190, true), (last, true)]);
        assert_eq!(found(&sizes(200), &[]), all);
        assert_eq!(found(&sizes(216), &[]), []);
        assert_eq!(found(&columns(&[bold, bold, (180, false)]), &[]), []);
    }

    #[test]
    fn a_text_has_one_heading() {
        let mut texts = columns(&[(180, true); 4]);
        // The second one stands above the first text too.
        texts[2].seen = [40.0, 10.0, 80.0, 15.0];
        assert_eq!(found(&texts, &[]), []);
        texts[2].seen[2] = 59.0;
        texts[2].seen[0] = 60.0;
        let mut five = columns(&[(180, true); 5]);
        five[2].seen = [40.0, 10.0, 80.0, 15.0];
        assert_eq!(
            found(&five, &[]),
            [(4, Some(5)), (6, Some(7)), (8, Some(9))]
        );
        // One above it that looks like no other takes none away.
        five[2] = text([42.0, 2.0, 80.0, 8.0], vec![line("Room 4", 240, false)]);
        assert_eq!(found(&five, &[]).len(), 4);
    }

    #[test]
    fn a_heading_has_no_words_beside_it() {
        let mut texts = columns(&[(180, true); 4]);
        let all = [(0, Some(1)), (2, Some(3)), (4, Some(5)), (6, Some(7))];
        texts.push(text(
            [342.0, 10.0, 350.0, 15.0],
            vec![line("3", 140, false)],
        ));
        assert_eq!(found(&texts, &[]), all);
        texts[8].lines[0].text = "Criteria".to_owned();
        assert_eq!(found(&texts, &[]), all[..3]);
        // Above a table nobody can tell which of them names it.
        texts[7].lines.clear();
        assert_eq!(found(&texts, &[])[3], (6, None));
        texts.pop();
        assert_eq!(found(&texts, &[]), all);
    }

    #[test]
    fn a_line_that_is_bold_only_at_its_beginning_is_a_point() {
        let mut texts = columns(&[(180, true); 4]);
        texts[2].lines[0].end.1 = false;
        assert_eq!(
            found(&texts, &[]),
            [(0, Some(1)), (4, Some(5)), (6, Some(7))]
        );
        // Larger letters need not be bold.
        let mut large = columns(&[(240, false); 3]);
        large[0].lines[0].end.1 = true;
        assert_eq!(found(&large, &[]).len(), 3);
    }

    #[test]
    fn one_that_looks_like_the_headings_can_name_a_picture() {
        let mut texts = columns(&[(180, true); 4]);
        texts.pop();
        let all = [(0, Some(1)), (2, Some(3)), (4, Some(5)), (6, None)];
        assert_eq!(found(&texts, &[]), all[..3]);
        assert_eq!(found(&texts, &[[300.0, 20.0, 380.0, 60.0]]), all);
        // Too far below, or beside it.
        assert_eq!(found(&texts, &[[300.0, 28.0, 380.0, 60.0]]), all[..3]);
        assert_eq!(found(&texts, &[[330.0, 20.0, 390.0, 60.0]]), all[..3]);
        // A table is a text without lines.
        texts.push(text([300.0, 20.0, 380.0, 60.0], Vec::new()));
        assert_eq!(found(&texts, &[])[3], (6, Some(7)));
    }

    #[test]
    fn the_title_and_what_is_turned_are_no_headings() {
        let mut texts = columns(&[(180, true); 4]);
        let all = heads(&texts, &[1, 0, 0, 0, 0, 0, 0, 0], &[], HEIGHT);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].text, 2);
        texts[2].level = false;
        assert_eq!(found(&texts, &[]).len(), 3);
        assert_eq!(heads(&texts, &[1, 0, 0, 0, 0, 0, 0, 0], &[], HEIGHT), []);
    }

    #[test]
    fn paragraphs_with_the_mark_become_headings() {
        let paragraph = |words: &str, margin| {
            Element::Paragraph(Paragraph {
                content: vec![InlineContent::Text(TextSpan::plain(words))],
                indent_right_twips: margin,
                ..Paragraph::default()
            })
        };
        let shown = |elements: &[Element]| -> Vec<String> {
            let shown = elements.iter().map(|own| match own {
                Element::Heading(head) => format!("{} {}", head.level, head.content.len()),
                Element::Paragraph(own) => format!("p {}", own.content.len()),
                _ => String::new(),
            });
            shown.collect()
        };
        let (first, next) = (Some(FIRST.1), Some(NEXT.1));
        let mut all = [
            paragraph("one", first),
            Element::Paragraph(Paragraph::default()),
            paragraph("two", next),
            paragraph("three", first),
            paragraph("said", None),
            paragraph("four", next),
        ];
        raise(&mut all);
        assert_eq!(shown(&all), ["2 3", "p 0", "p 0", "2 1", "p 1", "2 1"]);
        let mut titled = [
            paragraph("one", first),
            Element::Heading(Heading::default()),
        ];
        raise(&mut titled);
        assert_eq!(shown(&titled)[0], "3 1");
        assert!(mark("a:", true).starts_with("<a:pPr marR=\"-6350\">"));
        assert_eq!([-6350 / 635, -12700 / 635], [FIRST.1, NEXT.1]);
    }
}
