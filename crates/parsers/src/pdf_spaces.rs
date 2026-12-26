//! Words that a file writes one by one.
//!
//! A page need not draw a space between two words: many producers write each
//! word as a string of its own and move the pen on to the next (ISO 32000-1,
//! 9.4.3), condensed type by as little as a fifth of an em. The library takes
//! such a move for a space only beyond a fixed share of the font size, and
//! then joins the words of the line into one. The page says itself how wide
//! its spaces are: where it does part two words, by a space or by a move the
//! library takes, the letters stand a space apart. Where two letters of a line
//! stand that far apart, and clearly further than the letters inside its words
//! do, the text gets a space between them.
//!
//! The places of the glyphs must be sure for that. A line whose glyphs overlap
//! the one before them by more than kerning tucks a pair in keeps its text:
//! there the library has cut a ligature into its letters or put a glyph in the
//! wrong place, and the letters next to it stand off by as much as a space.
//! The library's runs can also hold places that drift away from the glyphs, so
//! a place found in the runs must stand apart among the glyphs as the page
//! draws them one by one as well. And a run takes a move of the pen that is
//! smaller than its own idea of a space into the width of the glyph before it;
//! a letter of the runs therefore ends where that letter of that font and size
//! usually ends on the page, never later. The widths of the runs hold the
//! character spacing (ISO 32000-1, 9.3.2), so a letter that the page always
//! draws with it, as a producer does that makes its word spaces that way,
//! usually ends later than its glyph, and the next run, placed where the
//! glyph ends, seems to overlap it. A line that seems unsure for that reason
//! is read again with the glyphs' own widths. Two digits stay together, since a number
//! drawn digit by digit is still one number, and scripts that write no spaces
//! between their words get none.
use super::pdf_signs::{Text, lines, spaced};
use doctwill_core::letters::Letter;
use doctwill_pdf::layout::{TextChar, TextSpan};
use doctwill_pdf::{NumberMap, PdfDocument};
use memchr::memmem;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Larger pages keep their text as it is.
const MAX_SPANS: usize = 20_000;
const MAX_CHARS: usize = 100_000;
const MAX_TEXT: usize = 1 << 18;
/// Bytes to search on one page.
const MAX_WORK: usize = 1 << 26;
/// How much further apart than the letters inside the words of their line,
/// as a share of the font size, two letters must stand at least: kerning
/// moves a pair by less.
const PART: f32 = 0.1;
/// How much narrower than the page's spaces, as a share of them, a gap may be
/// and still be a space: a producer that writes words one by one moves the
/// pen on by its space. A wider gap parts words all the more, so there is no
/// upper end; the glyphs one by one must show it as well.
const SPACE: f32 = 0.25;
/// How far, as a share of the font size, a glyph may overlap the one before
/// it on a sure line: kerning tucks a pair in by up to about an eighth of an
/// em, a ligature cut into its letters overlaps by a quarter and more.
const OVERLAP: f32 = 0.15;
/// Letters further apart than this many font sizes stand in different columns
/// or cells; the text keeps what the layout made of them.
const CUT: f32 = 2.;
/// How far the gaps within a word that is spread over cells differ, and how wide they are at least, as
/// shares of the font size.
const EVEN: f32 = 0.0025;
const SPREAD: f32 = 0.02;
/// Letters around a place that identify it.
const CONTEXT: usize = 8;
/// How near a glyph's origin and the origin of a letter of a run stand when
/// they are one place, in points: both come from the same reading of the
/// page, so only rounding parts them.
const ORIGIN: f32 = 0.01;
/// Lines that begin with the same letter at one place across the page. More
/// tell nothing new about its width, and each glyph there looks at all.
const LETTERS: usize = 256;

/// Punctuation that can end a word and take a word space after it.
fn closes_word(c: char) -> bool {
    matches!(
        c,
        ',' | '.' | ';' | ':' | ')' | ']' | '}' | '?' | '!' | '"' | '\'' | '”' | '’' | '»' | '›'
    )
}

/// Punctuation that can open a word and take a word space before it.
fn opens_word(c: char) -> bool {
    matches!(c, '(' | '[' | '{' | '"' | '\'' | '“' | '‘' | '«' | '‹')
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum PunctBreak {
    /// A word space after the closing/separating punctuation `char`.
    After(char),
    /// A word space before the opening punctuation `char`.
    Before(char),
}

/// A glyph of a line: its character, where it begins and how wide it is if
/// that is known, its font size, and the mark that its letter has, if any.
struct Glyph {
    c: char,
    place: Option<(f32, f32)>,
    size: f32,
    mark: Option<usize>,
}

/// The letters of the runs by character, size and place: the font of each
/// and the bottom and top of its run.
type Letters = NumberMap<(char, u32, i64), Vec<(usize, f32, f32)>>;

/// The usual widths of the letters of the runs: the fonts and sizes of the
/// runs by number, and the width of each letter in each of them, the lower
/// middle of the widths that it has on the page, since a move taken into a
/// width only ever widens it.
#[derive(Default)]
struct Usual<'a> {
    fonts: HashMap<(&'a str, u32), usize>,
    widths: NumberMap<(usize, char), f32>,
    /// The glyphs' own widths, without the character spacing, if read.
    own: NumberMap<(usize, char), f32>,
}

impl<'a> Usual<'a> {
    /// The usual widths of the runs, and with the glyphs of the page, their
    /// own widths: the lower middle of the advances that the glyphs of a font,
    /// size and character have, which hold no character spacing. A glyph keeps
    /// no font of its own: its font is that of the run with a letter of its
    /// character and size on its origin. A glyph on no such letter, or on
    /// letters of two fonts, is left out.
    fn with(spans: &'a [TextSpan], chars: Option<&[TextChar]>) -> Self {
        let mut usual = Self::of(spans);
        let Some(chars) = chars else {
            return usual;
        };
        let place = |x: f32| (x / ORIGIN).round() as i64;
        let mut letters = Letters::default();
        for span in spans {
            let Some(font) = usual.font(span) else {
                continue;
            };
            if span.char_x_offsets.len() != span.text.chars().count() {
                continue;
            }
            let (low, high) = (span.bbox.y, span.bbox.y + span.bbox.height);
            for (c, &x) in span.text.chars().zip(&span.char_x_offsets) {
                if !c.is_whitespace() && x.is_finite() {
                    let same = letters
                        .entry((c, span.font_size.to_bits(), place(x)))
                        .or_default();
                    if same.len() < LETTERS {
                        same.push((font, low, high));
                    }
                }
            }
        }
        let mut own: NumberMap<(usize, char), Vec<f32>> = NumberMap::default();
        for c in chars {
            if c.char.is_whitespace() || !c.advance_width.is_finite() || c.advance_width <= 0. {
                continue;
            }
            let slack = c.font_size * 0.2;
            let mut fonts = (place(c.origin_x) - 1..=place(c.origin_x) + 1)
                .filter_map(|at| letters.get(&(c.char, c.font_size.to_bits(), at)))
                .flatten()
                .filter(|&&(_, low, high)| low - slack <= c.origin_y && c.origin_y <= high + slack)
                .map(|&(font, ..)| font);
            let Some(font) = fonts.next() else {
                continue;
            };
            if fonts.all(|other| other == font) {
                own.entry((font, c.char)).or_default().push(c.advance_width);
            }
        }
        usual.own = own
            .into_iter()
            .map(|(key, mut widths)| {
                let middle = (widths.len() - 1) / 2;
                (
                    key,
                    *widths.select_nth_unstable_by(middle, f32::total_cmp).1,
                )
            })
            .collect();
        usual
    }

    fn of(spans: &'a [TextSpan]) -> Self {
        let mut usual = Self::default();
        let mut widths: NumberMap<(usize, char), Vec<f32>> = NumberMap::default();
        for span in spans {
            let count = span.text.chars().count();
            if span.char_widths.len() != count || span.char_x_offsets.len() != count {
                continue;
            }
            let next = usual.fonts.len();
            let font = *usual.fonts.entry(Self::key(span)).or_insert(next);
            for (c, &width) in span.text.chars().zip(&span.char_widths) {
                if !c.is_whitespace() && width.is_finite() {
                    widths.entry((font, c)).or_default().push(width);
                }
            }
        }
        usual.widths = widths
            .into_iter()
            .map(|(key, mut widths)| {
                let middle = (widths.len() - 1) / 2;
                (
                    key,
                    *widths.select_nth_unstable_by(middle, f32::total_cmp).1,
                )
            })
            .collect();
        usual
    }

    fn key(span: &TextSpan) -> (&str, u32) {
        (span.font_name.as_str(), span.font_size.to_bits())
    }

    /// The number of the font and size of a run.
    fn font(&self, span: &TextSpan) -> Option<usize> {
        self.fonts.get(&Self::key(span)).copied()
    }

    /// The width of a letter of a run in that font, no wider than usual, nor
    /// than its glyph if its own width is known.
    fn width(&self, font: Option<usize>, c: char, width: f32) -> f32 {
        let Some(font) = font else {
            return width;
        };
        let usual = self
            .widths
            .get(&(font, c))
            .map_or(width, |&usual| width.min(usual));
        self.own
            .get(&(font, c))
            .map_or(usual, |&own| usual.min(own))
    }
}

/// The glyphs of the library's runs line by line, with the marks of the
/// letters that `marks` names by their run and char. A letter is no wider
/// than it usually is on the page.
fn runs(
    spans: &[TextSpan],
    marks: &HashMap<(usize, usize), usize>,
    chars: Option<&[TextChar]>,
) -> Vec<Vec<Glyph>> {
    let usual = Usual::with(spans, chars);
    let index: NumberMap<*const TextSpan, usize> = if marks.is_empty() {
        NumberMap::default()
    } else {
        spans
            .iter()
            .enumerate()
            .map(|(k, span)| (span as *const TextSpan, k))
            .collect()
    };
    lines(spans)
        .into_iter()
        .map(|line| {
            let mut glyphs = Vec::with_capacity(line.iter().map(|span| span.text.len()).sum());
            for span in line {
                let run = index.get(&(span as *const TextSpan)).copied();
                let font = usual.font(span);
                let count = span.text.chars().count();
                let known = span.char_x_offsets.len() == count && span.char_widths.len() == count;
                for (k, c) in span.text.chars().enumerate() {
                    let place = known.then(|| {
                        let width = usual.width(font, c, span.char_widths[k]);
                        (span.char_x_offsets[k], width)
                    });
                    let mark = run.and_then(|run| marks.get(&(run, k)).copied());
                    glyphs.push(Glyph {
                        c,
                        place,
                        size: span.font_size,
                        mark,
                    });
                }
            }
            glyphs
        })
        .collect()
}

/// The glyphs of the page one by one, line by line: those on one baseline,
/// from left to right.
fn drawn(chars: &[TextChar]) -> Vec<Vec<Glyph>> {
    let mut chars: Vec<&TextChar> = chars
        .iter()
        .filter(|c| {
            c.rotation_degrees.abs() < 1. && c.origin_x.is_finite() && c.origin_y.is_finite()
        })
        .collect();
    chars.sort_by(|a, b| b.origin_y.total_cmp(&a.origin_y));
    let mut rows: Vec<Vec<&TextChar>> = Vec::new();
    for c in chars {
        match rows.last_mut() {
            Some(row) if row[0].origin_y - c.origin_y < row[0].font_size * 0.2 => row.push(c),
            _ => rows.push(vec![c]),
        }
    }
    rows.into_iter()
        .map(|mut row| {
            row.sort_by(|a, b| a.origin_x.total_cmp(&b.origin_x));
            row.into_iter()
                .map(|c| Glyph {
                    c: c.char,
                    place: Some((c.origin_x, c.advance_width)),
                    size: c.font_size,
                    mark: None,
                })
                .collect()
        })
        .collect()
}

/// The letters and digits of a page line by line.
#[derive(Default)]
struct Page {
    letters: String,
    /// The letters that the pen parts from the one before them.
    parts: HashSet<usize>,
    /// Punctuation-adjacent word breaks keyed by the following letter offset.
    punct_parts: HashMap<usize, PunctBreak>,
    /// Letters that a wide gap parts from the one before them.
    cuts: Vec<usize>,
    /// Where each line ends in the letters, in order.
    ends: Vec<usize>,
    /// A line seemed unsure where its letters stand a space apart.
    unsure: bool,
    /// The marks of letters, by the letter.
    marks: HashMap<usize, usize>,
}

/// What a line of the page says about its gaps.
#[derive(Default)]
struct Line {
    /// Letters that follow another one with nothing between them on the
    /// page: where, how far the pen moved on in font sizes, and whether a
    /// space may go there.
    moves: Vec<(usize, f32, bool)>,
    /// Punctuation-adjacent gaps between two alphanumeric letters without an
    /// explicit space: following letter offset, break side/punct, gap in ems,
    /// and whether a space may go there.
    punct_moves: Vec<(usize, PunctBreak, f32, bool)>,
    /// Punctuation-adjacent boundaries separated by explicit whitespace on the
    /// page (used when confirming breaks on the glyph pass).
    punct_spaced: Vec<(usize, PunctBreak)>,
    /// How far apart the letters stand that a space parts, in font sizes.
    spaces: Vec<f32>,
    /// Letters that a space parts from the one before them.
    spaced: Vec<usize>,
    /// A glyph overlaps the one before it by more than kerning does.
    unsure: bool,
}

/// The middle value, or None if there is none.
fn median(values: &mut [f32]) -> Option<f32> {
    let middle = values.len() / 2;
    (!values.is_empty()).then(|| *values.select_nth_unstable_by(middle, f32::total_cmp).1)
}

/// In justified text a line written entirely by moves can be tighter
/// than the page's drawn spaces. Look for repeated word gaps separated
/// from the letter gaps by more than the spread of either group. A
/// single move may just be kerning. The glyph pass must still confirm
/// every proposed break, and the page still needs a measured space.
fn line_move_space(moves: &[(usize, f32, bool)], inside: f32, usual: f32) -> f32 {
    let mut widest = inside;
    let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
    let mut count = 0;
    for &(_, gap, open) in moves {
        if gap - inside < PART {
            widest = widest.max(gap);
        } else if open {
            low = low.min(gap);
            high = high.max(gap);
            count += 1;
        }
    }
    let separation = low - widest;
    if count > 1 && high <= usual && separation > high - low && separation > widest - inside {
        low
    } else {
        usual
    }
}

/// Whether the words of a line are spread over cells of one width, as the LaTeX package listings sets
/// code: the letters of a word stand apart by one gap, and those of another word by another gap. A gap
/// beside narrow letters is as wide as a space there, and tells nothing.
fn over_cells(moves: &[(usize, f32, bool)]) -> bool {
    let words = moves.chunk_by(|a, b| b.0 == a.0 + 1 && (b.1 - a.1).abs() <= EVEN);
    let gaps = words.filter(|word| word.len() > 2 && word[0].1 >= SPREAD);
    let ends = gaps
        .map(|word| word[0].1)
        .fold((f32::MAX, 0f32), |ends, gap| {
            (ends.0.min(gap), ends.1.max(gap))
        });
    ends.1 - ends.0 >= SPREAD
}

impl Page {
    /// The places of the page where the pen parts two words: for the
    /// library's runs by every test, for the glyphs one by one by their gap.
    fn of(glyphs: Vec<Vec<Glyph>>, runs: bool) -> Self {
        let mut page = Self::default();
        let mut found = Vec::new();
        for line in glyphs {
            found.push(page.line(&line));
            page.ends.push(page.letters.len());
            page.letters.push('\n');
        }
        let mut spaces: Vec<f32> = found
            .iter()
            .flat_map(|l| l.spaces.iter().copied())
            .collect();
        let space = median(&mut spaces);
        for line in found {
            page.mark(line, runs.then_some(space));
        }
        page
    }

    fn line(&mut self, line: &[Glyph]) -> Line {
        let mut found = Line::default();
        // The letter before with nothing between: itself, where its glyph
        // ends and its font size.
        let mut last: Option<(char, f32, f32)> = None;
        // The last letter: where it ends, its size, and whether only spaces
        // came after it.
        let mut spaced_from: Option<(f32, f32, bool)> = None;
        // The glyph before, of any kind: where it ends and its size.
        let mut glyph: Option<(f32, f32)> = None;
        // Punctuation-boundary tracking between two alphanumeric glyphs.
        let mut had_alnum = false;
        let mut seen_alnum: Option<char> = None;
        let mut prev_glyph: Option<(char, f32, f32)> = None;
        let mut saw_punct = false;
        let mut pending_before: Option<(char, f32)> = None;
        let mut pending_cut = false;
        let mut spaced_after_punct: Option<char> = None;
        let mut spaced_before_punct: Option<char> = None;
        for &Glyph {
            c,
            place,
            size: font_size,
            mark,
        } in line
        {
            // The widths hold the character spacing, so the rest of the way
            // to the next glyph is what the file moved the pen on.
            if let (Some((x, _)), Some((end, size))) = (place, glyph) {
                let em = size.max(font_size);
                let gap = (x - end) / em;
                if em > 0. && (-CUT..-OVERLAP).contains(&gap) {
                    found.unsure = true;
                }
            }
            glyph = place
                .map(|(x, width)| (x + width, font_size))
                .filter(|g| g.0.is_finite());
            if !c.is_letter_or_digit() {
                last = None;
                if let Some(from) = spaced_from.as_mut() {
                    from.2 = c.is_whitespace();
                    if !from.2 {
                        spaced_from = None;
                    }
                }
                if c.is_whitespace() {
                    if had_alnum
                        && spaced_after_punct.is_none()
                        && let Some((p, ..)) = prev_glyph
                        && closes_word(p)
                    {
                        spaced_after_punct = Some(p);
                    }
                    prev_glyph = None;
                    seen_alnum = None;
                    saw_punct = false;
                    pending_before = None;
                    spaced_before_punct = None;
                    continue;
                }
                if spaced_after_punct.is_some() || (had_alnum && prev_glyph.is_none()) {
                    if had_alnum && opens_word(c) && spaced_before_punct.is_none() {
                        spaced_before_punct = Some(c);
                    }
                    spaced_after_punct = None;
                } else if let (Some(before_alnum), Some((_, end, size)), Some((x, _))) =
                    (seen_alnum, prev_glyph, place)
                {
                    let em = size.max(font_size);
                    let gap = (x - end) / em;
                    if em > 0. && gap > CUT {
                        pending_cut = true;
                        seen_alnum = None;
                        saw_punct = false;
                        pending_before = None;
                        prev_glyph = place
                            .map(|(x, width)| (c, x + width, font_size))
                            .filter(|g| g.1.is_finite());
                        continue;
                    }
                    if opens_word(c)
                        && pending_before.is_none()
                        && em > 0.
                        && gap.is_finite()
                        && spaced(before_alnum)
                    {
                        pending_before = Some((c, gap));
                    }
                }
                saw_punct = seen_alnum.is_some();
                prev_glyph = place
                    .map(|(x, width)| (c, x + width, font_size))
                    .filter(|g| g.1.is_finite());
                continue;
            }
            let at = self.letters.len();
            self.letters.push(c);
            if let Some(mark) = mark {
                self.marks.insert(at, mark);
            }
            if pending_cut {
                self.cuts.push(at);
                pending_cut = false;
            }
            let Some((x, width)) = place else {
                last = None;
                spaced_from = None;
                seen_alnum = None;
                prev_glyph = None;
                saw_punct = false;
                pending_before = None;
                spaced_after_punct = None;
                spaced_before_punct = None;
                had_alnum = true;
                continue;
            };
            if let Some((end, size, true)) = spaced_from {
                found.spaced.push(at);
                let em = size.max(font_size);
                let gap = (x - end) / em;
                if em > 0. && gap.is_finite() && gap < CUT {
                    found.spaces.push(gap);
                }
            }
            if let Some((before, end, size)) = last {
                let em = size.max(font_size);
                let gap = (x - end) / em;
                if gap > CUT {
                    self.cuts.push(at);
                } else if em > 0. && gap.is_finite() {
                    let open = (before.is_letter() || c.is_letter()) && spaced(before) && spaced(c);
                    found.moves.push((at, gap, open));
                }
            } else if let Some(p) = spaced_after_punct.take() {
                found.punct_spaced.push((at, PunctBreak::After(p)));
            } else if let Some(p) = spaced_before_punct.take() {
                found.punct_spaced.push((at, PunctBreak::Before(p)));
            } else if saw_punct
                && let (Some(before_alnum), Some((p, end, size))) = (seen_alnum, prev_glyph)
            {
                let em = size.max(font_size);
                let gap = (x - end) / em;
                if em > 0. && gap > CUT {
                    self.cuts.push(at);
                } else {
                    let open = (before_alnum.is_letter() || c.is_letter())
                        && spaced(before_alnum)
                        && spaced(c);
                    if closes_word(p) && em > 0. && gap.is_finite() {
                        found
                            .punct_moves
                            .push((at, PunctBreak::After(p), gap, open));
                    }
                    if let Some((op, bgap)) = pending_before {
                        found
                            .punct_moves
                            .push((at, PunctBreak::Before(op), bgap, open));
                    }
                }
            }
            let end = x + width;
            last = end.is_finite().then_some((c, end, font_size));
            spaced_from = end.is_finite().then_some((end, font_size, false));
            had_alnum = true;
            seen_alnum = end.is_finite().then_some(c);
            prev_glyph = end.is_finite().then_some((c, end, font_size));
            saw_punct = false;
            pending_before = None;
            spaced_after_punct = None;
            spaced_before_punct = None;
        }
        found
    }

    /// The places of a line where the letters stand apart. With the width of
    /// the page's spaces, a sure line's letters that stand a space apart: as
    /// far as the spaces of the line, or of the page if the line has fewer
    /// than two. Without it, letters that stand apart at all or that a space
    /// parts.
    fn mark(&mut self, line: Line, page: Option<Option<f32>>) {
        if page.is_none() {
            self.parts.extend(&line.spaced);
            self.punct_parts.extend(line.punct_spaced);
            if over_cells(&line.moves) {
                return;
            }
        }
        let mut gaps: Vec<f32> = line.moves.iter().map(|m| m.1).collect();
        // Most letters of a line stand inside words.
        let Some(inside) = median(&mut gaps) else {
            return;
        };
        let space = match page {
            Some(page) => {
                let mut spaces = line.spaces;
                let space = if spaces.len() >= 2 {
                    median(&mut spaces)
                } else if spaces.is_empty() && !line.unsure {
                    page.map(|usual| line_move_space(&line.moves, inside, usual))
                } else {
                    page
                };
                match space.filter(|s| *s > 0.) {
                    Some(space) if line.unsure => {
                        self.unsure |= line.moves.iter().any(|&(_, gap, open)| {
                            open && gap - inside >= PART && gap * (1. + SPACE) >= space
                        }) || line.punct_moves.iter().any(|&(_, _, gap, open)| {
                            open && gap - inside >= PART && gap * (1. + SPACE) >= space
                        });
                        return;
                    }
                    Some(space) => Some(space),
                    None => return,
                }
            }
            None => None,
        };
        // A title across a gutter can have wider tracking than the
        // sentence beside it. Measure each uninterrupted part separately
        // when its own letters supply enough consistent advances.
        let segment = |at| self.cuts.partition_point(|&cut| cut <= at);
        for part in line.moves.chunk_by(|a, b| segment(a.0) == segment(b.0)) {
            let local = if part.len() >= 6 && part.len() < line.moves.len() {
                let mut gaps = part.iter().map(|m| m.1).collect::<Vec<_>>();
                median(&mut gaps).filter(|gap| {
                    *gap > inside
                        && gaps.iter().filter(|m| (**m - gap).abs() < 0.035).count() * 4
                            >= 3 * part.len()
                })
            } else {
                None
            };
            let own = local.unwrap_or(inside);
            for &(place, gap, open) in part {
                let spaced = space.is_none_or(|space| gap * (1. + SPACE) >= space);
                if open && gap - own >= PART && spaced {
                    self.parts.insert(place);
                }
            }
        }
        for (place, kind, gap, open) in line.punct_moves {
            let spaced = space.is_none_or(|space| gap * (1. + SPACE) >= space);
            if open && gap - inside >= PART && spaced {
                self.punct_parts.entry(place).or_insert(kind);
            }
        }
    }

    /// The letters of the line around a place, up to the wide gaps.
    fn part(&self, at: usize) -> (usize, usize) {
        // Looked up, not searched: one long line with a place at every word
        // costs its length, not its length squared.
        let line = self.ends.partition_point(|&end| end < at);
        let start = line.checked_sub(1).map_or(0, |i| self.ends[i] + 1);
        let end = self.ends.get(line).copied().unwrap_or(self.letters.len());
        let cut = self.cuts.partition_point(|&cut| cut <= at);
        let last = cut.checked_sub(1).map_or(0, |i| self.cuts[i]);
        let next = self.cuts.get(cut).copied().unwrap_or(usize::MAX);
        (start.max(last), end.min(next))
    }
}

/// Places in the text with the letters that surround this place of the page,
/// at least `context` of them, widening them until they are clear. Empty if
/// the page has the same letters elsewhere at a place that is not `like` it,
/// or the text has them more often.
fn search(
    page: &Page,
    found: &Text,
    at: usize,
    work: &mut usize,
    context: usize,
    like: impl Fn(usize) -> bool,
) -> Vec<usize> {
    let letters = &page.letters;
    let (start, end) = page.part(at);
    let left: Vec<_> = letters[start..at]
        .char_indices()
        .rev()
        .map(|(i, _)| start + i)
        .take(40)
        .collect();
    let right: Vec<_> = letters[at..end]
        .char_indices()
        .skip(1)
        .map(|(i, _)| at + i)
        .chain([end])
        .take(40)
        .collect();
    let mut size = 0;
    for width in [4, 8, 16, 40] {
        let (before, after) = (left.len().min(width), right.len().min(width));
        if before == 0 || before + after < context || before + after == size || *work > MAX_WORK {
            continue;
        }
        size = before + after;
        let (from, to) = (left[before - 1], right[after - 1]);
        let needle = &letters.as_bytes()[from..to];
        *work += letters.len() + found.letters.len();
        let mut count = 0;
        let mut clear = true;
        for other in memmem::find_iter(letters.as_bytes(), needle) {
            clear &= like(other + at - from);
            count += 1;
        }
        if !clear {
            continue;
        }
        let places: Vec<_> = memmem::find_iter(found.letters.as_bytes(), needle)
            .map(|other| other + at - from)
            .collect();
        if places.len() <= count {
            return places;
        }
    }
    Vec::new()
}

fn is_md_emphasis(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| matches!(b, b'*' | b'_' | b'`'))
}

/// True when `delim` is currently open on the line before `prefix`'s end, so
/// `delim` closes an active inline emphasis/code span rather than opening one.
fn delim_is_open(prefix: &str, delim: &str) -> bool {
    let line = prefix.rsplit('\n').next().unwrap_or(prefix);
    if delim == "**" {
        line.matches("**").count() % 2 == 1
    } else if delim.len() == 1 {
        let b = delim.as_bytes()[0];
        let count = if b == b'*' {
            line.replace("**", "")
                .bytes()
                .filter(|&x| x == b'*')
                .count()
        } else {
            line.bytes().filter(|&x| x == b).count()
        };
        count % 2 == 1
    } else {
        false
    }
}

/// Byte offset inside `gap` where a punctuation-adjacent word space belongs,
/// preserving inline Markdown emphasis delimiters (`**`, `*`, `_`, `` ` ``).
fn punct_insert_offset(text: &str, gap: std::ops::Range<usize>, kind: PunctBreak) -> Option<usize> {
    let slice = &text[gap.clone()];
    if slice.is_empty()
        || slice.chars().any(char::is_whitespace)
        || slice.contains("](")
        || slice.contains('|')
    {
        return None;
    }
    match kind {
        PunctBreak::After(p) => {
            let pos = slice.rfind(p)?;
            let after_pos = gap.start + pos + p.len_utf8();
            let tail = &text[after_pos..gap.end];
            if tail.is_empty() {
                Some(after_pos)
            } else if is_md_emphasis(tail) {
                if delim_is_open(&text[..after_pos], tail) {
                    Some(gap.end)
                } else {
                    Some(after_pos)
                }
            } else {
                None
            }
        }
        PunctBreak::Before(p) => {
            let pos = slice.find(p)?;
            let p_start = gap.start + pos;
            let head = &text[gap.start..p_start];
            if head.is_empty() {
                Some(gap.start)
            } else if is_md_emphasis(head) {
                if delim_is_open(&text[..gap.start], head) {
                    Some(p_start)
                } else {
                    Some(gap.start)
                }
            } else if head.chars().all(closes_word) {
                Some(p_start)
            } else {
                None
            }
        }
    }
}

/// The places of the text, as byte offsets, where a space goes: the page
/// parts the letters there and the text joins them.
fn places(page: &Page, found: &Text, text: &str) -> BTreeSet<usize> {
    let mut parts: Vec<_> = page.parts.iter().copied().collect();
    parts.sort_unstable();
    let mut work = 0;
    let mut spaces = BTreeSet::new();
    for at in parts {
        for place in search(page, found, at, &mut work, CONTEXT, |p| {
            page.parts.contains(&p)
        }) {
            if found.gap(text, place).is_empty() {
                spaces.insert(found.places[place]);
            }
        }
    }
    let mut punct_parts: Vec<_> = page
        .punct_parts
        .iter()
        .map(|(&at, &kind)| (at, kind))
        .collect();
    punct_parts.sort_unstable_by_key(|&(at, _)| at);
    for (at, kind) in punct_parts {
        for place in search(page, found, at, &mut work, CONTEXT, |p| {
            page.punct_parts.get(&p) == Some(&kind)
        }) {
            if let Some(offset) = punct_insert_offset(text, found.gap(text, place), kind) {
                spaces.insert(offset);
            }
        }
    }
    spaces
}

/// The text of a page with a space between the words that the page parts and
/// the text joins. None if it joins none.
pub(super) fn restore(
    pdf: &PdfDocument,
    page: usize,
    spans: &[TextSpan],
    text: &str,
) -> Option<String> {
    mend(spans, text, || pdf.extract_chars(page).ok())
}

/// The same with the glyphs of the page from `glyphs`, which is called only
/// for a page whose runs part words that the text joins, or that has a line
/// that seems unsure where its letters stand a space apart.
fn mend(
    spans: &[TextSpan],
    text: &str,
    glyphs: impl FnOnce() -> Option<std::sync::Arc<Vec<TextChar>>>,
) -> Option<String> {
    if spans.len() > MAX_SPANS || text.len() > MAX_TEXT {
        return None;
    }
    let page = Page::of(runs(spans, &HashMap::new(), None), true);
    if page.parts.is_empty() && page.punct_parts.is_empty() && !page.unsure {
        return None;
    }
    let found = Text::of(text);
    let mut spaces = places(&page, &found, text);
    if spaces.is_empty() && !page.unsure {
        return None;
    }
    let chars = glyphs()?;
    if chars.len() > MAX_CHARS {
        return None;
    }
    if page.unsure {
        let page = Page::of(runs(spans, &HashMap::new(), Some(&chars)), true);
        spaces = places(&page, &found, text);
        if spaces.is_empty() {
            return None;
        }
    }
    let drawn = places(&Page::of(drawn(&chars), false), &found, text);
    let spaces: Vec<usize> = spaces.intersection(&drawn).copied().collect();
    let mut new = String::with_capacity(text.len() + spaces.len());
    let mut last = 0;
    for &at in &spaces {
        new.push_str(&text[last..at]);
        new.push(' ');
        last = at;
    }
    new.push_str(&text[last..]);
    (!spaces.is_empty()).then_some(new)
}

/// The text with what stands before marked letters of the runs put right: a
/// mark names the run and the char of a letter, what the text has before it
/// where it follows the runs, and what goes there instead. A letter is found
/// in the text by the letters around it on its line, which need to be clear
/// on the page; two of them do, since the marks say what stands before the
/// letter. None if nothing changes.
pub(super) fn swap(
    spans: &[TextSpan],
    text: &str,
    marks: &[((usize, usize), &str, &str)],
) -> Option<String> {
    if marks.is_empty() || spans.len() > MAX_SPANS || text.len() > MAX_TEXT {
        return None;
    }
    let index = marks
        .iter()
        .enumerate()
        .map(|(m, &(at, ..))| (at, m))
        .collect();
    let mut page = Page::default();
    for line in runs(spans, &index, None) {
        page.line(&line);
        page.ends.push(page.letters.len());
        page.letters.push('\n');
    }
    let found = Text::of(text);
    let mut work = 0;
    let mut changes = BTreeMap::new();
    let mut places: Vec<_> = page.marks.iter().map(|(&at, &m)| (at, m)).collect();
    places.sort_unstable();
    for (at, m) in places {
        let (_, from, to) = marks[m];
        let like = |p: usize| {
            page.marks
                .get(&p)
                .is_some_and(|&o| (marks[o].1, marks[o].2) == (from, to))
        };
        for place in search(&page, &found, at, &mut work, 2, like) {
            let gap = found.gap(text, place);
            if text[gap.clone()] == *from {
                changes.insert(gap.start, (gap.end, to));
            }
        }
    }
    if changes.is_empty() {
        return None;
    }
    let mut new = String::with_capacity(text.len());
    let mut last = 0;
    for (start, (end, to)) in changes {
        new.push_str(&text[last..start]);
        new.push_str(to);
        last = end;
    }
    new.push_str(&text[last..]);
    Some(new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_pdf::geometry::Rect;

    /// A run of 10 pt type whose glyphs are 5 pt wide and whose spaces 1.9
    /// pt, each moved on by the given share of an em after it.
    fn run(x: f32, y: f32, text: &str, moves: &[f32]) -> TextSpan {
        let mut offsets = Vec::new();
        let mut widths = Vec::new();
        let mut at = x;
        for (i, c) in text.chars().enumerate() {
            let width = if c == ' ' { 1.9 } else { 5. };
            offsets.push(at);
            widths.push(width);
            at += width + moves.get(i).copied().unwrap_or(0.) * 10.;
        }
        TextSpan {
            text: text.into(),
            bbox: Rect::new(x, y, at - x, 10.),
            font_size: 10.,
            char_x_offsets: offsets,
            char_widths: widths,
            ..TextSpan::default()
        }
    }

    /// The glyphs of runs one by one, where the runs put them.
    fn glyphs(spans: &[TextSpan]) -> Vec<TextChar> {
        let mut glyphs = Vec::new();
        for s in spans {
            for (k, c) in s.text.chars().enumerate() {
                let (Some(&x), Some(&width)) = (s.char_x_offsets.get(k), s.char_widths.get(k))
                else {
                    continue;
                };
                glyphs.push(TextChar {
                    char: c,
                    origin_x: x,
                    origin_y: s.bbox.y,
                    advance_width: width,
                    font_size: s.font_size,
                    ..TextChar::default()
                });
            }
        }
        glyphs
    }

    /// The text mended with the glyphs where the runs put them.
    fn restore(spans: &[TextSpan], text: &str) -> Option<String> {
        mend(spans, text, || Some(glyphs(spans).into()))
    }

    /// A line whose spaces say how wide the page's spaces are: 0.19 em.
    fn spaced(y: f32) -> TextSpan {
        run(50., y, "of the town", &[])
    }

    /// Moves of 0.19 em after the letters that end a word, none inside one.
    fn words(text: &str) -> Vec<f32> {
        let chars: Vec<char> = text.chars().collect();
        let mut moves = Vec::new();
        for (i, _) in chars.iter().enumerate() {
            let end = chars.get(i + 1).is_some_and(|c| c.is_uppercase());
            moves.push(if end { 0.19 } else { 0. });
        }
        moves
    }

    #[test]
    fn words_the_pen_parts_get_a_space() {
        // Each word begins with a capital here, to say where the pen moves on.
        let glued = "WeWorkedCloselyWithLeaders";
        let spans = [run(50., 700., glued, &words(glued)), spaced(680.)];
        let text = format!("Intro\n\n{glued}\n\nof the town");
        let restored = restore(&spans, &text);
        assert_eq!(
            restored.as_deref(),
            Some("Intro\n\nWe Worked Closely With Leaders\n\nof the town")
        );
        assert_eq!(restore(&spans, restored.as_deref().unwrap()), None);
    }

    #[test]
    fn repeated_tight_spaces_on_one_line_need_a_separate_group() {
        let text = "EarlySpringTides";
        let line = |first, second| {
            let mut steps = vec![0.; text.len()];
            steps[4] = first;
            steps[10] = second;
            run(50., 700., text, &steps)
        };
        let prose = format!("{text}\nof the town");
        assert_eq!(
            restore(&[line(0.12, 0.14), spaced(680.)], &prose).as_deref(),
            Some("Early Spring Tides\nof the town")
        );
        assert_eq!(restore(&[line(0.12, 0.), spaced(680.)], &prose), None);
        assert_eq!(restore(&[line(0.12, 0.14)], text), None);
        let mut noisy = line(0.12, 0.14);
        noisy.char_x_offsets[2] += 0.9;
        assert_eq!(restore(&[noisy, spaced(680.)], &prose), None);
    }

    /// Each word has as many cells as letters, and shares out the room that they leave.
    #[test]
    fn letters_spread_over_cells_stay_together() {
        let width = |c: char| match c {
            ' ' | '.' | '(' | ')' | 'f' | 't' => 2.8,
            'i' | 'l' => 2.2,
            'm' => 8.3,
            _ => 5.6,
        };
        // Without cells, the letters and the spaces stand side by side.
        let line = |y: f32, text: &str, cell: Option<f32>| {
            let mut run = run(50., y, text, &[]);
            let (mut at, mut k) = (50., 0);
            let chars: Vec<char> = text.chars().collect();
            for word in chars.chunk_by(|a, b| a.is_letter() && b.is_letter()) {
                let used: f32 = word.iter().copied().map(width).sum();
                let gap = cell.map_or(0., |cell| cell - used / word.len() as f32);
                for &c in word {
                    (run.char_x_offsets[k], run.char_widths[k]) = (at, width(c));
                    at += width(c) + gap;
                    k += 1;
                }
            }
            run
        };
        let usual = line(680., "title of the tall filter at the tent", None);
        for text in ["flag.called(little)", "limit(allowed.still)"] {
            let spans = [line(700., text, Some(6.)), usual.clone()];
            assert_eq!(restore(&spans, text), None, "{text}");
        }
    }

    #[test]
    fn letters_that_stand_alike_stay_together() {
        // Tracked capitals, kerning, digits, a script without spaces, and a
        // move on that the line makes everywhere.
        let tracked = "TRACKEDLETTERS";
        let spans = [
            run(50., 700., tracked, &[0.12; 14]),
            run(50., 680., "often", &[0.06, 0.06, 0., 0., 0.]),
            run(
                50.,
                660.,
                "Total 20231999",
                &[0., 0., 0., 0., 0., 0., 0., 0., 0., 0.3, 0., 0., 0.],
            ),
            run(50., 640., "研究資金", &[0., 0.3, 0.]),
            run(50., 620., "abab", &[0.2; 4]),
            spaced(600.),
        ];
        let text = "TRACKEDLETTERS\noften\nTotal 20231999\n研究資金\nabab\nof the town";
        assert_eq!(restore(&spans, text), None);
    }

    #[test]
    fn moves_that_the_runs_take_into_a_width_part_words() {
        // The library takes a move of the pen that is smaller than its idea of
        // a space into the width of the glyph before it.
        let glued = "WeKnowThenTheTown";
        let moves = words(glued);
        let drawn = run(50., 700., glued, &moves);
        let mut wide = drawn.clone();
        for (width, &move_on) in wide.char_widths.iter_mut().zip(&moves) {
            *width += move_on * 10.;
        }
        let text = format!("{glued}\nof the town");
        let spans = [wide, spaced(680.)];
        let page = [drawn, spaced(680.)];
        assert_eq!(
            mend(&spans, &text, || Some(glyphs(&page).into())).as_deref(),
            Some("We Know Then The Town\nof the town")
        );
        // Where the glyphs one by one stand close, the wide letters were only
        // wide.
        let touching = [run(50., 700., glued, &[]), spaced(680.)];
        assert_eq!(mend(&spans, &text, || Some(glyphs(&touching).into())), None);
    }

    #[test]
    fn gaps_wider_than_the_spaces_part_words_up_to_a_cut() {
        // A gap wider than the page's spaces parts words all the more, where
        // the glyphs show it; one of more than two font sizes is a gutter
        // between columns or cells, and the text keeps what the layout made of
        // it.
        let wide = "TwoWords";
        let mut moves = vec![0.; 8];
        moves[2] = 0.45;
        let spans = [run(50., 700., wide, &moves), spaced(680.)];
        assert_eq!(
            restore(&spans, "TwoWords\nof the town").as_deref(),
            Some("Two Words\nof the town")
        );
        moves[2] = 2.5;
        let spans = [run(50., 700., wide, &moves), spaced(680.)];
        assert_eq!(restore(&spans, "TwoWords\nof the town"), None);
    }

    #[test]
    fn gaps_unlike_the_spaces_of_the_page_stay() {
        // A gap much narrower than the page's spaces is kerning, not a space.
        let narrow = "TwoWords";
        let mut moves = vec![0.; 8];
        moves[2] = 0.11;
        let spans = [run(50., 700., narrow, &moves), spaced(680.)];
        assert_eq!(restore(&spans, "TwoWords\nof the town"), None);
        // A line whose glyphs overlap by more than kerning keeps its text,
        // even where the pen moves on by a space.
        let glued = "WeWorkedCloselyWithLeaders";
        let mut moves = words(glued);
        moves[20] = -0.3;
        let spans = [run(50., 700., glued, &moves), spaced(680.)];
        assert_eq!(restore(&spans, &format!("{glued}\nof the town")), None);
        // Nor does a page without any space say how wide its spaces are.
        let spans = [run(50., 700., glued, &words(glued))];
        assert_eq!(restore(&spans, glued), None);
    }

    #[test]
    fn places_that_the_glyphs_do_not_show_stay() {
        // The runs hold a move that the glyphs one by one do not make: the
        // library's places have drifted away from the glyphs.
        let glued = "WeWorkedCloselyWithLeaders";
        let spans = [run(50., 700., glued, &words(glued)), spaced(680.)];
        let touching = [run(50., 700., glued, &[]), spaced(680.)];
        let text = format!("{glued}\nof the town");
        assert_eq!(mend(&spans, &text, || Some(glyphs(&touching).into())), None);
        // A space that the page draws between them parts the words as well.
        let drawn = [
            run(50., 700., "We Worked Closely With Leaders", &[]),
            spaced(680.),
        ];
        assert_eq!(
            mend(&spans, &text, || Some(glyphs(&drawn).into())).as_deref(),
            Some("We Worked Closely With Leaders\nof the town")
        );
        // Without the glyphs nothing changes.
        assert_eq!(mend(&spans, &text, || None), None);
    }

    #[test]
    fn marked_places_are_put_right_where_the_text_has_them() {
        // The runs after a point was taken out of them: 476 and 109 01, with
        // the marks of the digits after the points.
        let spans = [
            run(50., 700., "Ruling 476 of", &[]),
            run(50., 680., "109", &[]),
            run(80., 680., "01", &[]),
        ];
        let marks = [((0, 8), ".", ""), ((2, 0), ".", " ")];
        assert_eq!(
            swap(&spans, "Ruling 4.76 of\n109.01", &marks).as_deref(),
            Some("Ruling 476 of\n109 01")
        );
        // A text that does not have the point there stays.
        assert_eq!(swap(&spans, "Ruling 476 of\n109 01", &marks), None);
        // The same letters elsewhere on the page without a mark keep the text.
        let twice = [run(50., 700., "476", &[]), run(50., 680., "476", &[])];
        assert_eq!(swap(&twice, "4.76\n4.76", &[((0, 1), ".", "")]), None);
    }

    #[test]
    fn unclear_places_stay_as_they_are() {
        // The same letters stand once apart and once together on the page,
        // and a text that has them more often than the page.
        let glued = "AlphaBetaGammaDelta";
        let spans = [
            run(50., 700., glued, &words(glued)),
            run(50., 680., glued, &[]),
            spaced(660.),
        ];
        assert_eq!(
            restore(
                &spans,
                "AlphaBetaGammaDelta\nAlphaBetaGammaDelta\nof the town"
            ),
            None
        );
        let spans = [run(50., 700., glued, &words(glued)), spaced(680.)];
        assert_eq!(
            restore(
                &spans,
                "AlphaBetaGammaDelta AlphaBetaGammaDelta\nof the town"
            ),
            None
        );
    }

    #[test]
    fn columns_and_links_keep_their_text() {
        // Letters of two columns on one line are far apart: the places stay
        // inside a column. The letters of a link target are not shown.
        let left = "WeWorkedTogether";
        let spans = [
            run(50., 700., left, &words(left)),
            run(300., 700., "Orywhich", &[]),
            spaced(680.),
        ];
        let text = "WeWorkedTogether\n\nOrywhich theory\n\nof the town";
        let restored = "We Worked Together\n\nOrywhich theory\n\nof the town";
        assert_eq!(restore(&spans, text).as_deref(), Some(restored));
        let glued = "WeWorkedCloselyWithLeaders";
        let spans = [run(50., 700., glued, &words(glued)), spaced(680.)];
        let link = "[Read](https://example.org/WeWorkedCloselyWithLeaders)\n\nof the town";
        assert_eq!(restore(&spans, link), None);
    }

    #[test]
    fn a_long_line_costs_its_length() {
        // One line with a place at every word: four times as long must cost
        // about four times as much to look up.
        let time = |n: usize| {
            let line = (0..n)
                .map(|i| Glyph {
                    c: if i % 5 == 4 { ' ' } else { 'a' },
                    place: Some((i as f32 * 6., 5.)),
                    size: 10.,
                    mark: None,
                })
                .collect();
            let page = Page::of(vec![line, Vec::new()], true);
            let start = std::time::Instant::now();
            for at in 0..page.letters.len() {
                assert!(page.part(at).1 <= page.letters.len());
            }
            start.elapsed()
        };
        let (small, large) = (time(50_000), time(200_000));
        let bound = small * 8 + std::time::Duration::from_millis(50);
        assert!(large < bound, "{small:?} for 50,000, {large:?} for 200,000");
    }

    #[test]
    fn odd_runs_end_cleanly() {
        let mut odd = run(
            50.,
            700.,
            "abcdefgh",
            &[0., f32::NAN, 0.3, 0., f32::INFINITY, 0., 0.],
        );
        odd.font_size = 0.;
        let short = TextSpan {
            text: "abc".into(),
            char_x_offsets: vec![1.],
            ..TextSpan::default()
        };
        let mut negative = spaced(680.);
        negative.font_size = -10.;
        assert_eq!(
            restore(&[odd, short, negative], "abcdefgh abc of the town"),
            None
        );
    }
}
