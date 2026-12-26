//! Read the two baselines of a fraction before they can be assigned to
//! separate paragraphs. Only visible spans contribute letters and digits.
use super::{ordinary, relation, replace, Box4};
use crate::extractors::raised::{Script, Scripts};
use crate::layout::TextSpan;
use std::sync::Arc;

/// Do not mark the numerator as an exponent of the sign before
/// the rule. The same goes for indices already placed inside it.
fn consumed(s: &Script, row: &TextSpan) -> bool {
    (s.bbox.x - row.bbox.x).abs() < 0.06 * row.font_size
        && (s.bbox.right() - row.bbox.right()).abs() < 0.06 * row.font_size
        && (s.bbox.y - row.bbox.y).abs() < 1.5 * row.font_size
        && s.shown == row.text
}

fn clear(runs: &mut [TextSpan], selected: &[usize], raised: &mut Option<Arc<Scripts>>) {
    if let Some(found) = raised {
        let inside = |s: &Script| selected.iter().any(|&i| consumed(s, &runs[i]));
        if found.runs.iter().any(inside) {
            Arc::make_mut(found).runs.retain(|s| !inside(s));
        }
    }
    for &i in selected {
        runs[i].text.clear();
    }
}

/// The reader has already aligned small type with its base. Use
/// the recorded rise of that very span to distinguish x² from x₂.
fn expression(row: &[&TextSpan], size: f32, baseline: f32, scripts: &[Script]) -> Option<String> {
    let mut written = String::new();
    let mut need = true;
    let mut sum = false;
    let mut script = false;
    for s in row {
        let text = s.text.trim();
        if !(0.85 * size..1.15 * size).contains(&s.font_size) {
            if need
                || script
                || !(0.45 * size..=0.82 * size).contains(&s.font_size)
                || !text.chars().all(char::is_alphanumeric)
                || text.len() > 8
            {
                return None;
            }
            let mut matched = scripts.iter().filter(|run| {
                let rise = (run.bbox.y - baseline) / size;
                consumed(run, s)
                    && if run.raised {
                        (0.08..0.75).contains(&rise)
                    } else {
                        (-0.6..-0.04).contains(&rise)
                    }
            });
            let run = matched.next()?;
            if matched.next().is_some() || run.mixed || run.before {
                return None;
            }
            let tag = if run.raised { "sup" } else { "sub" };
            written.push_str(&format!("<{tag}>{text}</{tag}>"));
            script = true;
            continue;
        }
        for part in text.split_whitespace() {
            let atom = if let Some(op) = part
                .chars()
                .next()
                .filter(|c| matches!(*c, '+' | '-' | '−'))
            {
                if need {
                    return None;
                }
                sum = true;
                written.push(' ');
                written.push(op);
                written.push(' ');
                need = true;
                &part[op.len_utf8()..]
            } else {
                part
            };
            if atom.is_empty() {
                continue;
            }
            if !need
                || !(atom.chars().all(|c| c.is_ascii_digit())
                    || atom.chars().count() == 1 && atom.starts_with(char::is_alphabetic))
            {
                return None;
            }
            written.push_str(atom);
            need = false;
            script = false;
        }
    }
    (!need).then(|| if sum { format!("({written})") } else { written })
}

/// A printed rule also establishes a fraction in ordinary type. Use
/// the page's path cache rather than decoding every formula glyph.
fn bar(path: &crate::elements::PathContent) -> Option<Box4> {
    use crate::elements::PathOperation::{LineTo, MoveTo, Rectangle};
    if path.unseen || path.artifact_type.is_some() || path.dash_pattern.is_some() {
        return None;
    }
    match path.operations.as_slice() {
        [Rectangle(..)] if path.bbox.width > path.bbox.height && path.bbox.height > 0. => {
            let r = path.bbox;
            Some([r.x, r.y, r.right(), r.y + r.height])
        }
        [MoveTo(x, y), LineTo(end, h)] if y == h => {
            let half = path.stroke_width.abs() * 0.5;
            Some([x.min(*end), y - half, x.max(*end), y + half])
        }
        _ => None,
    }
}

fn axis(s: &TextSpan) -> bool {
    let text = s.text.trim_end();
    text.ends_with(|c| relation(c) || matches!(c, '+' | '-' | '−'))
        || text.ends_with(|c: char| c.is_ascii_digit()) && text.contains(relation)
}

/// A denominator must be below the operator, near its right edge.
/// Bound the search even on a page of tiny signs.
pub(super) fn possible(runs: &[TextSpan]) -> bool {
    runs.iter()
        .filter(|s| ordinary(s) && axis(s))
        .take(32)
        .any(|op| {
            let em = op.font_size;
            runs.iter().any(|s| {
                s.text.len() <= 24
                    && (0.2 * em..=0.95 * em).contains(&(op.bbox.y - s.bbox.y))
                    && (0.0..=4.0 * em).contains(&(s.bbox.x - op.bbox.right()))
            })
        })
}

pub(super) fn ruled(
    pdf: &super::PdfDocument,
    page: usize,
    runs: &mut Vec<TextSpan>,
    raised: &mut Option<Arc<Scripts>>,
) -> bool {
    pdf.with_paths(page, |paths| {
        let rules = paths.iter().filter_map(bar).take(1001).collect::<Vec<_>>();
        rules.len() <= 1000 && fractions(runs, &rules, raised)
    })
    .unwrap_or(false)
}

/// A thin rule just to the right of a relation or an arithmetic
/// operator. The longer of the two parts spans the rule, the shorter
/// is centered over it. Both inline and display styles have their
/// own size and baseline distances from the mathematical axis.
fn fractions(runs: &mut Vec<TextSpan>, bars: &[Box4], raised: &mut Option<Arc<Scripts>>) -> bool {
    let scripts = raised.as_ref().map_or(0, |s| s.runs.len());
    if bars
        .len()
        .saturating_mul(runs.len() + scripts.saturating_mul(32))
        > 1_000_000
    {
        return false;
    }
    let mut changed = false;
    for &[l, b, r, t] in bars {
        let center = (b + t) / 2.;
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
        let mut selected: Vec<_> = runs
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let x = s.bbox.x + s.bbox.width / 2.;
                ((l..=r).contains(&x)
                    && (s.bbox.y - center).abs() < 1.25 * em
                    && !s.text.is_empty())
                .then_some(i)
            })
            .take(25)
            .collect();
        if !(2..=24).contains(&selected.len())
            || !selected
                .iter()
                .all(|&i| ordinary(&runs[i]) && runs[i].mcid_scope == anchor.mcid_scope)
        {
            continue;
        }
        selected.sort_by(|&i, &j| {
            runs[j]
                .bbox
                .y
                .total_cmp(&runs[i].bbox.y)
                .then(runs[i].bbox.x.total_cmp(&runs[j].bbox.x))
        });
        let y = runs[selected[0]].bbox.y;
        let split = selected.partition_point(|&i| y - runs[i].bbox.y < 0.08 * em);
        if split == selected.len() {
            continue;
        }
        let (upper, lower) = selected.split_at(split);
        let z = runs[lower[0]].bbox.y;
        let inline = (0.49 * em..=0.76 * em).contains(&(center - z))
            && (y - anchor.bbox.y).abs() < 0.52 * em;
        let size = if inline { 0.70 * em } else { em };
        if !inline
            && (!(0.22 * em..0.8 * em).contains(&(y - center))
                || !(0.76 * em..1.25 * em).contains(&(center - z)))
        {
            continue;
        }
        let scripts = raised.as_ref().map_or(&[][..], |s| s.runs.as_slice());
        let part = |indexes: &[usize], base: f32| {
            let row: Vec<_> = indexes.iter().map(|&i| &runs[i]).collect();
            let left = row.first()?.bbox.x;
            let right = row.last()?.bbox.right();
            if (left + right - l - r).abs() > 0.28 * em
                || !row.iter().all(|s| (s.bbox.y - base).abs() < 0.08 * em)
                || !row.windows(2).all(|ss| {
                    (-0.05 * em..=0.5 * em).contains(&(ss[1].bbox.x - ss[0].bbox.right()))
                })
            {
                return None;
            }
            // The top of an inline fraction can have been snapped to
            // the surrounding baseline along with its own scripts.
            // Distinguish identical digits on opposite sides of the bar.
            let baseline = if inline && (base - anchor.bbox.y).abs() < 0.08 * em {
                center + 0.2 * size
            } else {
                base
            };
            Some((expression(&row, size, baseline, scripts)?, right - left))
        };
        let Some((num, w1)) = part(upper, y) else {
            continue;
        };
        let Some((den, w2)) = part(lower, z) else {
            continue;
        };
        if (w1.max(w2) - (r - l)).abs() > 0.16 * em {
            continue;
        }
        let words = format!("{} {num}/{den}", anchor.text.trim_end());
        replace(&mut runs[at], words, r);
        clear(runs, &selected, raised);
        changed = true;
    }
    if changed {
        runs.retain(|s| !s.text.is_empty());
    }
    changed
}

/// A mixed number without a bar. Two smaller digits stand in the same
/// horizontal space after a whole number and before more normal-size
/// text. A bare index or two unrelated columns cannot establish this.
pub(super) fn mixed(runs: &mut Vec<TextSpan>, raised: &mut Option<Arc<Scripts>>) -> bool {
    let mut matched = false;
    let mut work = 1_000_000usize;
    for i in 0..runs.len().saturating_sub(2) {
        let (left, top, right) = (&runs[i], &runs[i + 1], &runs[i + 2]);
        let Some(n) = top.text.parse::<u16>().ok().filter(|n| *n > 0) else {
            continue;
        };
        let em = left.font_size;
        if !left.text.ends_with(|c: char| c.is_ascii_digit())
            || !(0.45 * em..=0.78 * em).contains(&top.font_size)
            || !(0.04 * em..0.4 * em).contains(&(top.bbox.x - left.bbox.right()))
            || (top.bbox.y - left.bbox.y).abs() > 0.1 * em
            || !(0.0..=0.55 * em).contains(&(right.bbox.x - top.bbox.right()))
            || (right.bbox.y - left.bbox.y).abs() > 0.05 * em
            || right.font_size != em
            || !right.text.contains(char::is_alphabetic)
            || !(left.sequence < top.sequence && top.sequence < right.sequence)
            || ![left, top, right].iter().all(|s| {
                ordinary(s) && s.font_name == left.font_name && s.mcid_scope == left.mcid_scope
            })
        {
            continue;
        }
        let cost = runs.len() + raised.as_ref().map_or(0, |s| s.runs.len()) * 2;
        if cost > work {
            break;
        }
        work -= cost;
        let mut low = runs.iter().enumerate().filter(|(_, s)| {
            (0.22 * em..=0.46 * em).contains(&(left.bbox.y - s.bbox.y))
                && (s.bbox.x + s.bbox.right() - top.bbox.x - top.bbox.right()).abs() < 0.12 * em
                && !s.text.is_empty()
        });
        let Some((j, bottom)) = low.next() else {
            continue;
        };
        if low.next().is_some()
            || !ordinary(bottom)
            || bottom.font_name != left.font_name
            || bottom.mcid_scope != left.mcid_scope
            || bottom.font_size != top.font_size
            || bottom.sequence <= top.sequence
            || bottom.sequence >= right.sequence
            || !bottom.text.parse::<u16>().is_ok_and(|d| d > n)
        {
            continue;
        }
        let shown = format!("{} {}/{}", left.text, top.text, bottom.text);
        let edge = top.bbox.right().max(bottom.bbox.right());
        replace(&mut runs[i], shown, edge);
        clear(runs, &[i + 1, j], raised);
        matched = true;
    }
    if matched {
        runs.retain(|s| !s.text.is_empty());
    }
    matched
}
