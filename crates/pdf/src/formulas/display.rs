//! Assemble a displayed expression from text that already survived
//! the visibility pass, before table and column inference can split it.
use super::{face::family_of, Box4};
use crate::{document::PdfDocument, layout::TextSpan};

fn ordinary(s: &TextSpan) -> bool {
    s.mcid.is_none()
        && s.artifact_type.is_none()
        && !s.is_invisible
        && !s.mirrored
        && s.wmode == 0
        && s.rotation_degrees == 0.
        && !s.rtl_keep_order
        && !s.rtl_draw_logical
        && s.bbox.width > 0.0
        && s.font_size > 0.
}

fn replace(run: &mut TextSpan, text: String, right: f32) {
    run.text = text;
    run.bbox.width = right - run.bbox.x;
    // These glyphs now stand for a different number of characters.
    run.char_widths.clear();
    run.char_x_offsets.clear();
}

fn relation(c: char) -> bool {
    matches!(c, '=' | '≤' | '≥' | '≠' | '≈' | '≡' | '∈')
}

fn variable(run: &TextSpan) -> bool {
    run.text.len() <= 8
        && run.text.contains(char::is_alphabetic)
        && family_of(&run.font_name).is_some()
}

/// A repeated column of lone relations in a mathematical face
/// connects two expressions. It is not an independent table column.
fn equations(runs: &mut Vec<TextSpan>) -> Vec<String> {
    let mut rows = Vec::new();
    let mut start = 0;
    for line in
        runs.chunk_by(|a, b| (a.bbox.y - b.bbox.y).abs() < 0.1 * a.font_size.min(b.font_size))
    {
        let at = start;
        start += line.len();
        if !(3..=64).contains(&line.len()) || !line.iter().all(ordinary) {
            continue;
        }
        let mut signs = line
            .iter()
            .enumerate()
            .filter(|(_, s)| s.text.chars().count() == 1 && s.text.starts_with(relation));
        let Some((where_, sign)) = signs.next() else {
            continue;
        };
        let em = sign.font_size;
        if where_ == 0
            || where_ + 1 == line.len()
            || signs.next().is_some()
            || !line[..where_].iter().any(variable)
            || !line[where_ + 1..].iter().any(variable)
            || !line.windows(2).all(|pair| {
                let gap = pair[1].bbox.x - pair[0].bbox.right();
                (-0.15 * em..=5.0 * em).contains(&gap)
            })
            || line
                .iter()
                .any(|s| s.text.chars().filter(|c| c.is_alphabetic()).count() > 3)
        {
            continue;
        }
        rows.push((at, start, sign.bbox.x, sign.bbox.y, em));
    }
    let mut expressions = Vec::new();
    for group in rows.chunk_by(|a, b| {
        a.1 == b.0
            && (a.2 - b.2).abs() < 0.3 * a.4
            && (a.4 - b.4).abs() < 0.1 * a.4
            && (0.8 * a.4..=2.8 * a.4).contains(&(a.3 - b.3))
    }) {
        if group.len() < 2 {
            continue;
        }
        let mut lines = Vec::new();
        for &(start, end, _, _, em) in group {
            let row = &mut runs[start..end];
            let mut words = row[0].text.clone();
            for pair in row.windows(2) {
                let gap = pair[1].bbox.x - pair[0].bbox.right();
                if gap > 0.15 * em
                    && !words.ends_with(char::is_whitespace)
                    && !pair[1].text.starts_with(char::is_whitespace)
                {
                    words.push(' ');
                }
                words.push_str(&pair[1].text);
            }
            let right = row[row.len() - 1].bbox.right();
            replace(&mut row[0], words, right);
            for run in &mut row[1..] {
                run.text.clear();
            }
            lines.push(row[0].text.clone());
        }
        expressions.push(lines.join("\n"));
    }
    if !expressions.is_empty() {
        runs.retain(|s| !s.text.is_empty());
    }
    expressions
}

/// Unicode gives a name to each section of a large delimiter.
/// A complete stack has one top and bottom on the same vertical.
fn fences(runs: &mut Vec<TextSpan>) -> bool {
    let mut pieces: Vec<_> = runs
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            ordinary(s)
                && s.text.chars().count() == 1
                && s.text
                    .starts_with(|c: char| ('\u{239b}'..='\u{23ad}').contains(&c))
        })
        .map(|(i, _)| i)
        .collect();
    if pieces.len() < 2 {
        return false;
    }
    pieces.sort_by(|&i, &j| runs[i].bbox.x.total_cmp(&runs[j].bbox.x));
    let mut changed = false;
    let mut at = 0;
    while at < pieces.len() {
        let begin = at;
        at += 1;
        while at < pieces.len()
            && (runs[pieces[begin]].bbox.x - runs[pieces[at]].bbox.x).abs() < 0.5
        {
            at += 1;
        }
        let group = &mut pieces[begin..at];
        if !(2..=32).contains(&group.len()) {
            continue;
        }
        group.sort_by(|&i, &j| runs[j].bbox.y.total_cmp(&runs[i].bbox.y));
        let (first, last) = (group[0], group[group.len() - 1]);
        let (mark, middle) = match (runs[first].text.as_str(), runs[last].text.as_str()) {
            ("⎛", "⎝") => ("(", "⎜"),
            ("⎞", "⎠") => (")", "⎟"),
            ("⎡", "⎣") => ("[", "⎢"),
            ("⎤", "⎦") => ("]", "⎥"),
            ("⎧", "⎩") => ("{", "⎨⎪"),
            ("⎫", "⎭") => ("}", "⎬⎪"),
            _ => continue,
        };
        if !group[1..group.len() - 1]
            .iter()
            .all(|&i| middle.contains(&runs[i].text))
            || !group.windows(2).all(|p| {
                let (a, b) = (&runs[p[0]], &runs[p[1]]);
                a.font_name == b.font_name
                    && (0.4 * a.font_size..=1.4 * a.font_size).contains(&(a.bbox.y - b.bbox.y))
            })
        {
            continue;
        }
        let nearby = runs.iter().any(|s| {
            s.text.contains(relation)
                && ordinary(s)
                && (runs[last].bbox.y..=runs[first].bbox.y).contains(&s.bbox.y)
                && (s.bbox.x - runs[first].bbox.x).abs() <= 16. * s.font_size
        });
        if !nearby {
            continue;
        }
        let left = matches!(mark, "(" | "[" | "{");
        let bracket = &runs[first];
        let edge = if left { &runs[first] } else { &runs[last] };
        // Attach the bracket to the nearest expression. A lone mark on
        // its own baseline can be dropped by the paragraph reader.
        let gap = |s: &TextSpan| {
            if left {
                s.bbox.x - bracket.bbox.right()
            } else {
                bracket.bbox.x - s.bbox.right()
            }
        };
        let neighbor = runs
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                ordinary(s)
                    && !s.text.is_empty()
                    && (s.bbox.y - edge.bbox.y).abs() <= 0.6 * edge.font_size
                    && (0.0..=2. * edge.font_size).contains(&gap(s))
            })
            .min_by(|(_, a), (_, b)| gap(a).total_cmp(&gap(b)));
        let Some((neighbor, _)) = neighbor else {
            continue;
        };
        let (x, right) = (bracket.bbox.x, bracket.bbox.right());
        let row = &mut runs[neighbor];
        if left {
            let end = row.bbox.right();
            row.bbox.x = x;
            replace(row, format!("{} {}", mark, row.text), end);
        } else {
            replace(row, format!("{} {}", row.text, mark), right);
        }
        for &i in group.iter() {
            runs[i].text.clear();
        }
        changed = true;
    }
    if changed {
        runs.retain(|s| !s.text.is_empty());
    }
    changed
}

/// A short bar, centered on one amount above and another below it,
/// immediately after a relation or binary operator on the formula axis.
fn fractions(runs: &mut Vec<TextSpan>, bars: &[Box4]) -> bool {
    if bars.len().saturating_mul(runs.len()) > 500_000 {
        return false;
    }
    let mut changed = false;
    for &[l, b, r, t] in bars {
        let center = (b + t) / 2.;
        let axis = |s: &TextSpan| {
            s.text
                .ends_with(|c| relation(c) || matches!(c, '+' | '-' | '−'))
        };
        let mut preceding = runs.iter().enumerate().filter(|(_, s)| {
            let em = s.font_size;
            ordinary(s)
                && axis(s)
                && (0.0..=1.2 * em).contains(&(l - s.bbox.right()))
                && ((center - s.bbox.y) / em - 0.25).abs() <= 0.12
        });
        let Some((at, anchor)) = preceding.next() else {
            continue;
        };
        let em = anchor.font_size;
        if preceding.next().is_some()
            || !(0.2 * em..=5. * em).contains(&(r - l))
            || t - b > 0.12 * em
        {
            continue;
        }
        let mut pieces = runs.iter().enumerate().filter(|(_, s)| {
            let x = s.bbox.x + s.bbox.width / 2.;
            (l..=r).contains(&x) && (s.bbox.y - center).abs() < 1.25 * em && !s.text.is_empty()
        });
        let Some((above, num)) = pieces.next() else {
            continue;
        };
        let Some((below, den)) = pieces.next() else {
            continue;
        };
        let good = |s: &TextSpan| {
            let text = s.text.trim();
            let value = text.chars().all(|c| c.is_ascii_digit())
                || text.chars().count() == 1 && variable(s);
            ordinary(s)
                && value
                && !text.is_empty()
                && (s.font_size - em).abs() < 0.15 * em
                && (s.bbox.x + s.bbox.right() - l - r).abs() < 0.32 * em
        };
        if pieces.next().is_some()
            || !good(num)
            || !good(den)
            || !(0.22 * em..0.8 * em).contains(&(num.bbox.y - center))
            || !(0.55 * em..1.25 * em).contains(&(center - den.bbox.y))
            || (num.bbox.width.max(den.bbox.width) - (r - l)).abs() > 0.15 * em
        {
            continue;
        }
        let words = format!(
            "{} {}/{}",
            anchor.text.trim_end(),
            num.text.trim(),
            den.text.trim()
        );
        replace(&mut runs[at], words, r);
        runs[above].text.clear();
        runs[below].text.clear();
        changed = true;
    }
    if changed {
        runs.retain(|s| !s.text.is_empty());
    }
    changed
}

impl PdfDocument {
    /// Keep printed equations together before measuring table columns.
    #[doc(hidden)]
    pub fn join_displays(&self, page: usize, runs: &mut Vec<TextSpan>) -> Option<Vec<String>> {
        if runs.len() > 8000
            || !runs.iter().any(|s| s.text.contains(relation))
            || !runs.iter().any(|s| {
                s.text
                    .contains(|c: char| ('\u{239b}'..='\u{23ad}').contains(&c))
                    || variable(s)
            })
            || self.follows_tags(page)
            || !self.get_annotations(page).is_ok_and(|a| a.is_empty())
        {
            return None;
        }
        let rows = equations(runs);
        let stacks = fences(runs);
        let bars = self
            .formula_glyphs(page)
            .is_some_and(|p| fractions(runs, &p.rules));
        (stacks || !rows.is_empty() || bars).then_some(rows)
    }
}
