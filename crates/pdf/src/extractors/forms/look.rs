//! The words that the appearance of a field paints, in the lines of its page.
//!
//! What a reader sees of a field is its appearance (ISO 32000-1, 12.5.5): a number with its
//! currency, a long text broken into lines, a signature with its day. The value of the field can
//! be written in another way, and it has no lines.
use super::beside::letters;
use super::{Dict, Words, TURNED};
use crate::content::graphics_state::Matrix;
use crate::document::PdfDocument;
use crate::geometry::Rect;
use crate::layout::TextSpan;
use crate::object::Object;
use crate::utils::safe_float_cmp;
use std::collections::HashMap;

/// A line of letters that the appearance of a field paints, in the order of painting.
#[derive(Clone, Debug)]
pub(super) struct Line {
    pub text: String,
    /// The text is that of the value of the field and not read from the glyphs.
    pub sure: bool,
    /// Its last word goes on in the next line.
    open: bool,
    /// The angle of the letters on the page, 0 for level ones.
    degrees: f32,
    /// The origin of the first letter on the page.
    from: (f32, f32),
    length: f32,
    size: f32,
}

/// A run of an appearance as it lies on the page.
pub(super) struct Run {
    text: String,
    degrees: f32,
    from: (f32, f32),
    length: f32,
    size: f32,
}

impl Run {
    /// The way to a point along the line of this run and up from it.
    fn way(&self, to: (f32, f32)) -> (f32, f32) {
        let (sin, cos) = self.degrees.to_radians().sin_cos();
        let (x, y) = (to.0 - self.from.0, to.1 - self.from.1);
        (x * cos + y * sin, y * cos - x * sin)
    }

    /// Whether it can be read inside of its field: what is outside of it is not painted, and one
    /// look for a whole page that several fields share is too small in each.
    fn shown(&self, place: &Rect) -> bool {
        let (sin, cos) = self.degrees.to_radians().sin_cos();
        let rise = 0.3 * self.size;
        let (x, y) = (self.from.0 - rise * sin, self.from.1 + rise * cos);
        let (ex, ey) = (x + self.length * cos, y + self.length * sin);
        let meets = |a: f32, b: f32, low: f32, high: f32| a.min(b) <= high && a.max(b) >= low;
        self.size >= 1.5
            && meets(x, ex, place.x, place.right())
            && meets(y, ey, place.y, place.y + place.height)
    }
}

impl PdfDocument {
    /// The lines that the appearance of a field shows inside of the field, as it paints them.
    /// Reads no more than `most` bytes, and takes away from it what it has read.
    pub(super) fn painted_lines(
        &self,
        page: usize,
        widget: &Dict,
        place: &Rect,
        most: &mut usize,
    ) -> Vec<Line> {
        let lines = self.painted_runs(page, widget, place, most);
        lines.into_iter().filter_map(line).collect()
    }

    /// Whether the look of a field can be read and paints no word: it is empty, or it has a ground and a
    /// frame alone.
    pub(super) fn is_blank(
        &self,
        page: usize,
        widget: &Dict,
        place: &Rect,
        most: &mut usize,
    ) -> bool {
        let Some((id, look)) = self.look_of(widget).filter(|_| *most > 0) else {
            return false;
        };
        let Ok(content) = self.decode_stream_with_encryption(&look, id) else {
            return false;
        };
        *most = most.saturating_sub(content.len());
        // Letters that nobody can read are letters.
        let blank =
            |run: &TextSpan| !run.text.is_empty() && run.text.chars().all(char::is_whitespace);
        let blank = !Self::may_contain_text(&content)
            || (self.appearance_runs(page, widget, most))
                .is_some_and(|(runs, _)| !runs.is_empty() && runs.iter().all(blank));
        let area = [place.x, place.y, place.right(), place.y + place.height];
        blank && !self.draws_value(widget, area, most)
    }

    /// The runs of these lines.
    pub(super) fn painted_runs(
        &self,
        page: usize,
        widget: &Dict,
        place: &Rect,
        most: &mut usize,
    ) -> Vec<Vec<Run>> {
        let Some((runs, form)) = self.appearance_runs(page, widget, most) else {
            return Vec::new();
        };
        let entry = |key| self.numbers(form.as_dict()?.get(key)?);
        let own = match entry("Matrix").as_deref() {
            Some(&[a, b, c, d, e, f]) => Matrix { a, b, c, d, e, f },
            _ => Matrix::identity(),
        };
        let turned = widget.get(TURNED).and_then(Object::as_integer);
        let (sin, cos) = (turned.unwrap_or(0) as f32).to_radians().sin_cos();
        let own = own.multiply(&Matrix {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            e: 0.0,
            f: 0.0,
        });
        // The box of the appearance is laid over the rectangle of the field.
        let area = match entry("BBox").as_deref() {
            Some(&[x0, y0, x1, y1]) => {
                let corners = [(x0, y0), (x0, y1), (x1, y0), (x1, y1)];
                let corners = corners.map(|(x, y)| own.transform_point(x, y));
                let x = corners.map(|c| c.x);
                let y = corners.map(|c| c.y);
                let low = |v: [f32; 4]| v.into_iter().fold(f32::INFINITY, f32::min);
                let high = |v: [f32; 4]| v.into_iter().fold(f32::NEG_INFINITY, f32::max);
                Rect::from_points(low(x), low(y), high(x), high(y))
            }
            _ => Rect::new(0.0, 0.0, place.width, place.height),
        };
        if !(area.width > 0.0 && area.height > 0.0) {
            return Vec::new();
        }
        let (wide, high) = (place.width / area.width, place.height / area.height);
        let at = |x: f32, y: f32| {
            let at = own.transform_point(x, y);
            (
                place.x + (at.x - area.x) * wide,
                place.y + (at.y - area.y) * high,
            )
        };
        let on_page = |run: &TextSpan, text: String, x: f32, wide: f32| {
            let (sin, cos) = run.rotation_degrees.to_radians().sin_cos();
            let y = run.bbox.y;
            let (from, right, up) = (at(x, y), at(x + cos, y + sin), at(x - sin, y + cos));
            let (along, across) = (
                (right.0 - from.0, right.1 - from.1),
                (up.0 - from.0, up.1 - from.1),
            );
            let degrees = along.1.atan2(along.0).to_degrees();
            let right_angle = (degrees / 90.0).round() * 90.0;
            let near = (degrees - right_angle).abs() < 5.0;
            Run {
                text,
                degrees: match right_angle {
                    -180.0 if near => 180.0,
                    _ if near => right_angle + 0.0,
                    _ => degrees,
                },
                from,
                length: wide * along.0.hypot(along.1),
                size: run.font_size * across.0.hypot(across.1),
            }
        };
        let words = |run: TextSpan| -> Vec<Run> {
            let words = at_blanks(&run).into_iter();
            words
                .map(|(text, left, right)| on_page(&run, text, left, right - left))
                .collect()
        };
        let mut lines: Vec<Vec<Run>> = Vec::new();
        for run in runs
            .into_iter()
            .filter(|run| run.wmode == 0)
            .flat_map(words)
        {
            if !run.shown(place) || run.text.trim().is_empty() {
                continue;
            }
            match lines.last_mut() {
                Some(line)
                    if line[0].degrees == run.degrees
                        && line[0].way(run.from).1.abs() < 0.4 * line[0].size.max(run.size) =>
                {
                    line.push(run);
                }
                _ => lines.push(vec![run]),
            }
        }
        lines
    }
}

/// The text of a run with its ends, or its parts where several blanks lie between them.
fn at_blanks(run: &TextSpan) -> Vec<(String, f32, f32)> {
    if run.rotation_degrees != 0.0 || !run.text.contains("  ") {
        return vec![(run.text.clone(), run.bbox.x, run.bbox.right())];
    }
    let edges = letters(run);
    let mut parts = Vec::new();
    let (mut part, mut from, mut blanks) = (String::new(), 0, 0);
    for (at, c) in run.text.chars().enumerate() {
        if c.is_whitespace() {
            blanks += 1;
            continue;
        }
        if blanks > 1 && !part.is_empty() {
            parts.push((std::mem::take(&mut part), edges[from], edges[at - blanks]));
        }
        if part.is_empty() {
            from = at;
        } else if blanks == 1 {
            part.push(' ');
        }
        blanks = 0;
        part.push(c);
    }
    parts.push((part, edges[from], edges[edges.len() - 1 - blanks]));
    parts
}

/// The words of a note of one line, apart where somebody typed blanks up to the next place of the
/// form. Else its lines.
pub(super) fn typed_words(mut lines: Vec<Vec<Run>>) -> Vec<Line> {
    if let [only] = &mut lines[..] {
        if only.iter().all(|run| run.degrees == 0.0) {
            only.sort_by(|a, b| safe_float_cmp(a.from.0, b.from.0));
            let runs = std::mem::take(only);
            lines.clear();
            let mut end = f32::NEG_INFINITY;
            for run in runs {
                let near = run.from.0 - end <= run.size;
                end = end.max(run.from.0 + run.length);
                match lines.last_mut() {
                    Some(line) if near => line.push(run),
                    _ => lines.push(vec![run]),
                }
            }
        }
    }
    lines.into_iter().filter_map(line).collect()
}

fn line(runs: Vec<Run>) -> Option<Line> {
    let start = |run: &Run| runs[0].way(run.from).0;
    let mut order: Vec<_> = runs.iter().map(|run| (start(run), run)).collect();
    order.sort_by(|a, b| safe_float_cmp(a.0, b.0));
    let &(left, first) = order.first()?;
    let mut text = String::new();
    let mut end = left;
    for (from, run) in order {
        let near = from - end <= 0.15 * first.size;
        if !text.is_empty() && !near && !text.ends_with(' ') && !run.text.starts_with(' ') {
            text.push(' ');
        }
        text.push_str(&run.text);
        end = end.max(from + run.length);
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(Line {
        text,
        sure: false,
        open: false,
        degrees: first.degrees,
        from: first.from,
        length: end - left,
        size: first.size,
    })
}

/// The lines of a note, two of them together where a word goes on from one into the other.
pub(super) fn whole_words(lines: Vec<Line>) -> Vec<Vec<Line>> {
    let mut out: Vec<Vec<Line>> = Vec::with_capacity(lines.len());
    for line in lines {
        match out.last_mut() {
            Some(last) if last.last().is_some_and(|above| above.open) => last.push(line),
            _ => out.push(vec![line]),
        }
    }
    out
}

/// The lines of a field as one text, at the place of the first one.
pub(super) fn in_one_piece(lines: Vec<Line>) -> Option<Words> {
    let (first, last) = (lines.first()?.clone(), lines.last()?);
    let middle = |line: &Line| line.from.1 + 0.3 * line.size;
    let level = lines.iter().all(|line| line.degrees == 0.0);
    let left = lines
        .iter()
        .map(|line| line.from.0)
        .fold(f32::INFINITY, f32::min);
    let right = lines.iter().map(|line| line.from.0 + line.length);
    let right = right.fold(f32::NEG_INFINITY, f32::max);
    let length = lines.iter().map(|line| line.length).fold(0.0, f32::max);
    let mut text = String::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 && !lines[i - 1].open {
            text.push(' ');
        }
        text.push_str(&line.text);
    }
    Some(Words {
        text,
        middle: middle(&first),
        size: first.size,
        last: middle(last),
        across: level.then_some((left, right)),
        painted: !lines.iter().all(|line| line.sure),
        turned: (!level).then_some((first.degrees, first.from.0, first.from.1, length)),
    })
}

/// How the painted lines of a field agree with its value.
#[derive(Debug, PartialEq)]
pub(super) enum Match {
    /// The letters are those of the value, or of its beginning if more does not fit.
    Same,
    /// Other letters, each for one of the value: a font that does not tell which ones it paints.
    Unread,
    /// The value in another form, as a number with its currency.
    Other,
}

/// Whether each painted letter stands for one of the value, and always for the same: a font that does
/// not tell its letters. Another word of the same length can look so by chance, therefore the others
/// come again or lie as far from their letters as the last one did, or all of them are signs that no
/// word holds. A number or a date with other signs between its digits is what the page shows.
fn is_cipher(own: &[char], painted: &[char]) -> bool {
    if own.len() != painted.len() {
        return false;
    }
    let (mut there, mut back) = (HashMap::new(), HashMap::new());
    let (mut proofs, mut letters, mut signs, mut last) = (0, false, true, 0);
    for (&a, &b) in own.iter().zip(painted) {
        let first = !there.contains_key(&b);
        if *there.entry(b).or_insert(a) != a || *back.entry(a).or_insert(b) != b {
            return false;
        }
        let far = b as i64 - a as i64;
        if far != 0 {
            proofs += usize::from(!first || far == last);
            letters |= a.is_alphanumeric() || b.is_alphanumeric();
            signs &= a.is_alphanumeric() && !b.is_alphanumeric();
            last = far;
        }
    }
    letters && (signs || proofs >= 2)
}

/// Compare painted lines with the value of their field, whose letters and blanks are right, while
/// those of a line are read from the glyphs. Lines of the same letters take its text.
pub(super) fn take_value(lines: &mut [Line], value: &str) -> Match {
    let letters =
        |text: &str| -> Vec<char> { text.chars().filter(|c| !c.is_whitespace()).collect() };
    let own = letters(value);
    let painted: Vec<char> = lines.iter().flat_map(|line| letters(&line.text)).collect();
    let sorted = |mut letters: Vec<char>| {
        letters.sort_unstable();
        letters
    };
    // Letters from right to left are painted in another order than they are read.
    let turned = lines.len() == 1 && value.chars().any(crate::text::bidi::rtl_letter);
    if turned && sorted(own.clone()) == sorted(painted.clone()) {
        lines[0].text = value.split_whitespace().collect::<Vec<_>>().join(" ");
        lines[0].sure = true;
        return Match::Same;
    }
    if !own.starts_with(&painted) {
        let strange =
            |c: &char| matches!(*c, '\u{FFFD}' | '\u{E000}'..='\u{F8FF}') || c.is_control();
        let unread = painted.iter().any(strange) || is_cipher(&own, &painted);
        return if unread { Match::Unread } else { Match::Other };
    }
    let mut rest = value.chars();
    for at in 0..lines.len() {
        // An address on the net goes on in the next line behind a stroke. Between two letters the value
        // has only lost the end of a paragraph.
        let on = rest.clone().next().is_some_and(|c| !c.is_whitespace());
        if let Some(above) = at.checked_sub(1).map(|above| &mut lines[above]) {
            let signs = [
                '/', '-', '\u{2010}', '\u{2013}', '\u{2014}', '?', '&', '=', '_',
            ];
            above.open = on && above.text.ends_with(signs);
        }
        let line = &mut lines[at];
        let mut missing = letters(&line.text).len();
        let mut text = String::with_capacity(line.text.len());
        while missing > 0 {
            let Some(c) = rest.next() else { break };
            missing -= usize::from(!c.is_whitespace());
            text.push(c);
        }
        line.text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        line.sure = true;
    }
    Match::Same
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(texts: &[&str]) -> Vec<Line> {
        let line = |text: &&str| Line {
            text: (*text).to_owned(),
            sure: false,
            open: false,
            degrees: 0.0,
            from: (0.0, 0.0),
            length: 50.0,
            size: 10.0,
        };
        texts.iter().map(line).collect()
    }

    #[test]
    fn a_value_gives_its_blanks_to_the_lines_that_paint_it() {
        let mut comb = lines(&["1 2 3 4"]);
        assert_eq!(take_value(&mut comb, "1234"), Match::Same);
        assert_eq!(comb[0].text, "1234");

        let mut two = lines(&["From Mondayto", "Friday, bu"]);
        assert_eq!(
            take_value(&mut two, "From Monday to\rFriday, but not on"),
            Match::Same
        );
        assert_eq!(
            [&two[0].text[..], &two[1].text],
            ["From Monday to", "Friday, bu"]
        );
    }

    #[test]
    fn a_number_can_be_painted_in_another_form_than_it_is_stored() {
        assert_eq!(take_value(&mut lines(&["$ 108"]), "107.86"), Match::Other);
        assert_eq!(
            take_value(&mut lines(&["03.05.2021"]), "2021.05.03"),
            Match::Other
        );
        assert_eq!(take_value(&mut lines(&["3,50"]), "3.50"), Match::Other);
    }

    #[test]
    fn another_word_of_the_same_length_is_what_the_page_shows() {
        for (painted, value) in [("Miller", "SECRET"), ("Smith", "Jones"), ("Smyth", "Smith")] {
            assert_eq!(take_value(&mut lines(&[painted]), value), Match::Other);
        }
        for (painted, value) in [
            ("M#ller", "Müller"),
            ("Tfdsfu", "Secret"),
            ("abcab", "Otto!"),
        ] {
            let found = take_value(&mut lines(&[painted]), value);
            let told = value != "Otto!";
            assert_eq!(
                found,
                if told { Match::Unread } else { Match::Other },
                "{value}"
            );
        }
    }
}
