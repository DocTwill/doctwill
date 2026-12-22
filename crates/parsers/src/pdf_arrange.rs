//! Decide in which order the painted blocks of a page are read.
//!
//! Columns of running text follow the paint order, which is the only witness
//! for the next column. Without parallel columns the position decides, as on
//! a form: from top to bottom, and from left to right where blocks share a band.
use doctwill_pdf::geometry::Rect;

pub(super) struct Unit {
    pub rect: Rect,
    pub lines: usize,
    pub chars: usize,
}

impl Unit {
    fn top(&self) -> f32 {
        self.rect.y + self.rect.height
    }
    fn right(&self) -> f32 {
        self.rect.x + self.rect.width
    }
    fn prose(&self) -> bool {
        self.lines >= 3 && self.chars / 25 >= self.lines
    }
    /// How far two blocks stand beside each other.
    fn beside(&self, other: &Unit) -> f32 {
        if self.right() > other.rect.x + 2. && other.right() > self.rect.x + 2. {
            return 0.;
        }
        self.top().min(other.top()) - self.rect.y.max(other.rect.y)
    }
}

/// How many lines of text stand beside another column of text. A page has few
/// blocks of text, and the first ones say enough of one with more.
pub(super) fn beside(units: &[Unit]) -> usize {
    let columns: Vec<&Unit> = units.iter().filter(|u| u.prose()).take(256).collect();
    let lines = columns.iter().map(|u| {
        let next = columns.iter().map(|v| u.beside(v)).fold(0., f32::max);
        (u.lines as f32 * (next / u.rect.height).min(1.)) as usize
    });
    lines.sum::<usize>() / 2
}

fn parallel(units: &[Unit]) -> bool {
    let prose: Vec<_> = units.iter().filter(|u| u.prose()).take(200).collect();
    prose
        .iter()
        .enumerate()
        .any(|(i, a)| prose[..i].iter().any(|b| a.beside(b) > 24.))
}

// The producer may have painted the page backwards. A step up belongs to the
// next column; only a few blocks, such as captions, are painted later.
fn plausible(units: &[Unit]) -> bool {
    let back = units
        .windows(2)
        .filter(|w| w[1].top() > w[0].top() + 2. && w[1].rect.x <= w[0].right() - 2.)
        .count();
    back <= 3 || back * 4 <= units.len()
}

// Running headers and footers stand alone in their band of the page.
fn margins(units: &[Unit], order: &mut Vec<usize>) {
    for bottom in [false, true] {
        let mut taken = Vec::new();
        while order.len() > 1 && taken.len() < 8 {
            let edge = |i: usize| {
                let u = &units[i];
                if bottom {
                    (u.rect.y, u.top())
                } else {
                    (-u.top(), -u.rect.y)
                }
            };
            let at = (0..order.len())
                .min_by(|&a, &b| edge(order[a]).0.total_cmp(&edge(order[b]).0))
                .unwrap_or(0);
            let i = order[at];
            let alone = order.iter().all(|&j| i == j || edge(j).0 > edge(i).1 - 1.);
            // A caption leads to the block painted next to it.
            let next = if bottom {
                at.checked_sub(1).map(|n| order[n])
            } else {
                order.get(at + 1).copied()
            };
            let near = next.is_some_and(|j| {
                edge(j).0 - edge(i).1 < 24.
                    && units[i].rect.x < units[j].right()
                    && units[j].rect.x < units[i].right()
            });
            let first = at == if bottom { order.len() - 1 } else { 0 };
            if !alone || units[i].lines > 3 || near && !first {
                break;
            }
            taken.push(order.remove(at));
        }
        if bottom {
            order.extend(taken.into_iter().rev());
        } else {
            order.splice(0..0, taken);
        }
    }
}

fn cut(units: &[Unit], mut set: Vec<usize>, depth: usize, out: &mut Vec<usize>) {
    for across in [false, true] {
        if set.len() < 2 || depth > 40 {
            break;
        }
        let range = |i: usize| {
            let u = &units[i];
            if across {
                (u.rect.x, u.right())
            } else {
                (-u.top(), -u.rect.y)
            }
        };
        set.sort_by(|&a, &b| range(a).0.total_cmp(&range(b).0));
        let mut bands: Vec<Vec<usize>> = Vec::new();
        let mut end = f32::MIN;
        for &i in &set {
            let (from, to) = range(i);
            if bands.is_empty() || from > end - 0.5 {
                bands.push(Vec::new());
            }
            bands.last_mut().unwrap().push(i);
            end = end.max(to);
        }
        if bands.len() > 1 {
            for band in bands {
                cut(units, band, depth + 1, out);
            }
            return;
        }
    }
    set.sort_by(|&a, &b| {
        let (a, b) = (&units[a], &units[b]);
        b.top()
            .total_cmp(&a.top())
            .then(a.rect.x.total_cmp(&b.rect.x))
    });
    out.extend(set);
}

/// Indices of the blocks, which are given in paint order.
pub(super) fn order(units: &[Unit]) -> Vec<usize> {
    let mut out: Vec<usize> = (0..units.len()).collect();
    if parallel(units) && plausible(units) {
        margins(units, &mut out);
        return out;
    }
    let mut sorted = Vec::with_capacity(units.len());
    cut(units, out, 0, &mut sorted);
    sorted
}

#[cfg(test)]
mod tests {
    use super::*;

    // A ruled table counts as a block of unlimited height without any prose.
    #[test]
    fn a_ruled_table_is_no_column_of_prose() {
        let unit = |x, y, width, height, lines, chars| Unit {
            rect: Rect {
                x,
                y,
                width,
                height,
            },
            lines,
            chars,
        };
        let units = [
            unit(50., 400., 240., 200., 18, 900),
            unit(310., 400., 240., 200., 18, 900),
            unit(50., 100., 500., 200., usize::MAX, 0),
            unit(50., 620., 500., 20., 1, 40),
        ];
        assert!(units[0].prose());
        assert!(!units[2].prose());
        // Only the title, painted last, moves to the top.
        assert_eq!(order(&units), [3, 0, 1, 2]);
    }
}
