//! Tables that a page paints one column at a time.
//!
//! A producer can paint all names of a list first and all of its figures after them. In the order of
//! the paint the names are without their figures then, and these follow in a heap. Where the rows of a
//! column of figures stand on the lines of names, each one is read right behind its name, and so are
//! the texts of the columns beside it that are painted in the same way.
use super::{
    columns::worth,
    grow::{label, value},
    paint::{Cell, Group, Joint, Piece, Row},
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Rows of figures from here on are a column.
const LEAST: usize = 3;
/// Rows of text above the figures of a column, or below them, that can be its name and its last fields.
const HEADS: usize = 2;
/// How far two baselines of one line can be apart, in ems.
const LEVEL: f32 = 0.35;
/// How far the two lines of a name can stand above and below the figure between them, in ems.
const HALF: f32 = 0.9;
/// How far the next row of a column can stand below the one before it, in ems.
const FAR: f32 = 8.;
/// How far the next line of a text can stand below the one before it, in ems.
const CLOSE: f32 = 2.5;
/// How far the names of a list can step in, in ems.
const INDENT: f32 = 3.;
/// Letters of a figure at most, and of the fields of a column on average.
const SHORT: usize = 24;
const FIELD: usize = 40;
/// Letters of a line that is one of a text.
const LONG: usize = 80;
/// Columns of a table at most.
const COLUMNS: usize = 48;
/// How often the columns are looked at again, and how often without those that leave others behind.
const TRIES: usize = 4;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Figure,
    /// A dash or another sign, as in a field without a value.
    Sign,
    Text,
}

/// Whether a text has a leader, as before the number of a page.
fn leads(text: &str) -> bool {
    let mut run = 0;
    text.chars().any(|c| {
        run = match c {
            '…' => run + 3,
            '.' | '·' | '・' | '_' => run + 1,
            ' ' => run,
            _ => 0,
        };
        run > 2
    })
}

/// What a piece is: a figure has digits and no words, but it can have a sign, a currency or a unit. One
/// behind a colon has a name before that.
fn kind(p: &Piece) -> Kind {
    let signs = || p.bits.iter().flat_map(|b| b.text.chars());
    let count = |is: fn(char) -> bool| signs().take(SHORT + 1).filter(|&c| is(c)).count();
    let letters = count(char::is_alphabetic);
    if signs().nth(SHORT).is_none() && count(|c| c.is_ascii_digit()) > 0 {
        let text = p.text();
        let named = text.contains(": ") || text.ends_with(':');
        if !named && !leads(&text) && (letters == 0 || value(&text)) {
            return Kind::Figure;
        }
    }
    match letters == 0 && signs().nth(3).is_none() {
        true => Kind::Sign,
        false => Kind::Text,
    }
}

/// Whether two pieces stand in one column: they share an edge or the middle.
fn aligned(a: &Piece, b: &Piece) -> bool {
    let em = a.em.max(b.em);
    let near = |a: f32, b: f32| (a - b).abs() < 0.5 * em;
    near(a.x0, b.x0) || near(a.x1, b.x1) || near((a.x0 + a.x1) / 2., (b.x0 + b.x1) / 2.)
}

/// Whether one of some places, which are in order, stands within `reach` of `x`.
fn within(places: &[f32], x: f32, reach: f32) -> bool {
    let at = places.partition_point(|place| *place < x - reach);
    places.get(at).is_some_and(|place| *place <= x + reach)
}

/// The pieces of the text from the top.
struct Heights(Vec<usize>);

impl Heights {
    fn of(pieces: &[Piece], free: &[bool]) -> Self {
        let mut order: Vec<usize> = (0..pieces.len()).filter(|&at| free[at]).collect();
        order.sort_by(|&a, &b| pieces[b].y.total_cmp(&pieces[a].y));
        Self(order)
    }

    /// The pieces between two heights: none of them if they are more than a table has columns.
    fn between(&self, pieces: &[Piece], low: f32, high: f32) -> &[usize] {
        let from = self.0.partition_point(|&at| pieces[at].y > high);
        let own = &self.0[from..self.0.len().min(from + COLUMNS + 1)];
        let count = own.partition_point(|&at| pieces[at].y >= low);
        match count > COLUMNS {
            true => &[],
            false => &own[..count],
        }
    }
}

/// Where a row of a column is read.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// Where the page paints it.
    Own,
    /// Right behind a piece, as the next field of its row.
    Behind(usize),
    /// Right behind a piece, as the next line of its field.
    More(usize),
    /// Above or below a whole row, which begins with a piece.
    Above(usize),
    Below(usize),
}

/// Rows of pieces that the page paints one below the other: their numbers.
type Strip = Range<usize>;

/// The rows of a page by the order of the paint: pieces on one line, each to the right of the one
/// before it.
struct Rows {
    /// The pieces of each row, and the row of each piece.
    pieces: Vec<Range<usize>>,
    of: Vec<usize>,
    strips: Vec<Strip>,
    /// The strip of each row.
    strip: Vec<usize>,
}

impl Rows {
    fn new(pieces: &[Piece], kinds: &[Kind], free: &[bool], heights: &Heights) -> Self {
        // Another text between two figures is the name of the second one.
        let parted = |a: &Piece, b: &Piece| {
            let line = heights.between(pieces, b.y - LEVEL * b.em, b.y + LEVEL * b.em);
            line.iter().any(|&at| {
                let q = &pieces[at];
                kinds[at] == Kind::Text && q.x0 >= a.x1 - 0.3 * a.em && q.x1 <= b.x0 + 0.3 * b.em
            })
        };
        let mut rows: Vec<Range<usize>> = Vec::new();
        let mut strips: Vec<Strip> = Vec::new();
        let (mut of, mut strip) = (vec![usize::MAX; pieces.len()], Vec::new());
        let mut open = false;
        for (at, p) in pieces.iter().enumerate() {
            if !free[at] {
                open = false;
                continue;
            }
            let row = rows.last_mut().filter(|_| open);
            let (mut same, mut next) = (false, false);
            if let Some(row) = &row {
                let last = &pieces[row.end - 1];
                let (em, drop) = (last.em.max(p.em), last.y - p.y);
                same = drop.abs() < LEVEL * em && p.x0 > last.x1 - 0.3 * em && !parted(last, p);
                let first = &pieces[row.start];
                // A text that is wider than the figures above it on both sides is another one.
                let wider = kinds[at] == Kind::Text
                    && kinds[row.start] == Kind::Figure
                    && p.x0 < first.x0 - em
                    && p.x1 > last.x1 + em;
                let below = (0.6 * em..FAR * em).contains(&drop) && !wider;
                // The figures at the ends of bars stand anywhere.
                let bars =
                    || row.len() == 1 && kinds[at] == Kind::Figure && kinds[at - 1] == Kind::Figure;
                // The page can paint a whole header, then a column of
                // figures, then the labels to its left. Start the figures
                // afresh so that the prose above the header is not treated
                // as a long first part of this numeric column.
                let under_header = || {
                    if row.len() < 3
                        || kinds[row.start] != Kind::Text
                        || kinds[at] != Kind::Figure
                        || aligned(first, p)
                    {
                        return false;
                    }
                    heights
                        .between(pieces, p.y - LEVEL * em, p.y + LEVEL * em)
                        .iter()
                        .any(|&i| {
                            kinds[i] == Kind::Text
                                && pieces[i].x1 < p.x0
                                && aligned(first, &pieces[i])
                        })
                };
                let mut own = pieces[(*row).clone()].iter().take(COLUMNS);
                next = !same && below && (own.any(|q| aligned(q, p)) || bars()) && !under_header();
            }
            if let Some(row) = row.filter(|_| same) {
                row.end = at + 1;
            } else {
                let new = rows.len();
                rows.push(at..at + 1);
                match strips.last_mut().filter(|_| next) {
                    Some(strip) => strip.end = new + 1,
                    None => strips.push(new..new + 1),
                }
                strip.push(strips.len() - 1);
            }
            of[at] = rows.len() - 1;
            open = true;
        }
        Self {
            pieces: rows,
            of,
            strips,
            strip,
        }
    }

    fn kind(&self, row: usize, kinds: &[Kind]) -> Kind {
        let kinds = &kinds[self.pieces[row].clone()];
        match () {
            () if kinds.contains(&Kind::Text) => Kind::Text,
            () if kinds.contains(&Kind::Figure) => Kind::Figure,
            () => Kind::Sign,
        }
    }

    /// Whether a row is a figure, or begins with one and has few other fields, as the years in the head
    /// of a table do that ends with a total.
    fn figured(&self, row: usize, all: &[Kind]) -> bool {
        let own = &all[self.pieces[row].clone()];
        let figures = own.iter().filter(|kind| **kind == Kind::Figure).count();
        self.kind(row, all) == Kind::Figure || own[0] == Kind::Figure && figures * 3 > own.len() * 2
    }

    /// How many of some rows of figures make a column: two are enough where each has three figures.
    fn least(&self, mut rows: Range<usize>, all: &[Kind]) -> usize {
        let several = |row: usize| {
            let own = all[self.pieces[row].clone()].iter();
            own.filter(|kind| **kind == Kind::Figure).count() >= LEAST
        };
        if rows.all(several) { LEAST - 1 } else { LEAST }
    }

    /// The rows of a strip from its first figure to the last one, if most of them are figures and it
    /// has little other text.
    fn figures(&self, strip: usize, pieces: &[Piece], all: &[Kind]) -> Option<Range<usize>> {
        let own = self.strips[strip].clone();
        if own.len() < 2 {
            return None;
        }
        let kinds: Vec<Kind> = own.clone().map(|row| self.kind(row, all)).collect();
        let first = kinds.iter().position(|k| *k == Kind::Figure)?;
        let last = kinds.iter().rposition(|k| *k == Kind::Figure)?;
        let count = |kind| kinds[first..=last].iter().filter(|k| **k == kind).count();
        let (figures, texts) = (count(Kind::Figure), count(Kind::Text));
        let long = |&row: &usize| {
            let own = &pieces[self.pieces[row].clone()];
            let texts = own
                .iter()
                .flat_map(|p| p.bits.iter().map(|b| b.text.chars().count()));
            self.kind(row, all) == Kind::Text && texts.sum::<usize>() > FIELD
        };
        // Where rows have names of their own the strip is a list by itself, as a column of an index is.
        let named = |&row: &usize| {
            let own = &all[self.pieces[row].clone()];
            own[0] == Kind::Text && own.contains(&Kind::Figure)
        };
        let rows = || own.start + first..own.start + last + 1;
        if rows().any(|row| long(&row)) || own.clone().filter(named).count() >= LEAST {
            return None;
        }
        let around = first <= HEADS && kinds.len() - 1 - last <= HEADS.min(figures / 2);
        let enough = figures >= self.least(rows(), all);
        (enough && figures >= 2 * texts && around).then(rows)
    }
}

struct Page<'p, 'a> {
    pieces: &'p [Piece<'a>],
    kinds: Vec<Kind>,
    rows: Rows,
    heights: Heights,
    /// The rows of the figures of each strip that is a column of them.
    figures: Vec<Option<Range<usize>>>,
    place: Vec<Place>,
    joined: Vec<bool>,
}

/// The rows of a column and where they are read.
type Places = Vec<(usize, Place)>;

/// The last lines of the names of the lists that columns have asked for, by the first piece of each name.
type Feet = HashMap<usize, HashMap<usize, usize>>;

impl Page<'_, '_> {
    fn strip(&self, piece: usize) -> usize {
        self.rows.strip[self.rows.of[piece]]
    }

    fn kind(&self, row: usize) -> Kind {
        self.rows.kind(row, &self.kinds)
    }

    fn first(&self, row: usize) -> &Piece<'_> {
        &self.pieces[self.rows.pieces[row].start]
    }

    /// How far a piece stands above another one, in ems of the two.
    fn height(&self, at: usize, other: usize) -> f32 {
        let (p, q) = (&self.pieces[at], &self.pieces[other]);
        2. * (q.y - p.y) / (p.em + q.em)
    }

    /// The pieces that stand on the line of another one.
    fn level(&self, at: usize) -> impl Iterator<Item = usize> {
        let p = &self.pieces[at];
        let own = self.heights.between(self.pieces, p.y - p.em, p.y + p.em);
        let level = move |&&other: &&usize| self.height(at, other).abs() <= LEVEL;
        own.iter().filter(level).copied()
    }

    /// The next piece to the left of another one among some pieces.
    fn left(&self, at: usize, among: impl Iterator<Item = usize>) -> Option<usize> {
        let x = |at: usize| self.pieces[at].x0;
        let among = among.filter(|&other| x(other) < x(at));
        among.max_by(|&a, &b| x(a).total_cmp(&x(b)))
    }

    /// The next piece to the right of another one on its line.
    fn right(&self, at: usize) -> Option<usize> {
        let x = |at: usize| self.pieces[at].x0;
        let among = self.level(at).filter(|&other| x(other) > x(at));
        among.min_by(|&a, &b| x(a).total_cmp(&x(b)))
    }

    /// Whether a piece ends before a row begins, and belongs to another strip.
    fn clear(&self, row: usize, left: usize) -> bool {
        let (a, b) = (&self.pieces[left], self.first(row));
        a.x1 <= b.x0 + 0.3 * a.em.max(b.em) && self.strip(left) != self.rows.strip[row]
    }

    /// The piece before a row on its line, if that belongs to another strip.
    fn level_name(&self, row: usize) -> Option<usize> {
        let first = self.rows.pieces[row].start;
        self.left(first, self.level(first))
            .filter(|&left| self.clear(row, left))
    }

    /// The piece behind which a row goes on: the one before it on its line, or the last line of the
    /// text that begins there.
    fn before(&self, row: usize) -> Option<usize> {
        self.level_name(row).map(|name| self.foot(name))
    }

    /// The first piece of the row below a piece if the text goes on there, as it is painted.
    fn goes_on(&self, at: usize) -> Option<usize> {
        let row = self.rows.pieces[self.rows.of[at]].clone();
        let (p, first, last) = (
            &self.pieces[at],
            &self.pieces[row.start],
            &self.pieces[row.end - 1],
        );
        let q = self
            .pieces
            .get(row.end)
            .filter(|_| self.rows.of[row.end] != usize::MAX)?;
        let em = p.em.max(q.em);
        let below = (0.6 * em..CLOSE * em).contains(&(p.y - q.y));
        let near = |x: f32| (q.x0 - x).abs() < INDENT * em;
        let same = (p.em - q.em).abs() <= 0.1 * em && self.kinds[at] == Kind::Text;
        if !below || !same || !near(p.x0) && !near(first.x0) {
            return None;
        }
        let (last, next) = (last.text(), q.text());
        let word = last
            .strip_suffix(['-', '\u{ad}'])
            .is_some_and(|w| w.ends_with(char::is_alphabetic));
        let start = next.chars().find(|c| c.is_alphanumeric());
        (word || start.is_some_and(char::is_lowercase)).then_some(row.end)
    }

    /// Whether a figure stands behind a piece on its line.
    fn has_figure(&self, at: usize) -> bool {
        self.right(at)
            .is_some_and(|next| self.kinds[next] == Kind::Figure)
    }

    /// Whether a row ends with a figure, or has one behind it on its line.
    fn valued(&self, row: usize) -> bool {
        let last = self.rows.pieces[row].end - 1;
        self.kinds[last] == Kind::Figure || self.has_figure(last)
    }

    /// The last line of a name that begins with a piece. A line with a figure of its own is a row.
    fn foot(&self, mut at: usize) -> usize {
        for _ in 0..HEADS {
            let next = self.goes_on(at).filter(|&next| {
                let own = |at: usize| self.place[self.rows.of[at]] == Place::Own;
                own(next) && own(at) && !self.valued(self.rows.of[next])
            });
            match next {
                Some(next) => at = next,
                None => break,
            }
        }
        at
    }

    /// The last lines of the names of a list whose lines without a figure all stand closer to the line
    /// above them than any line with one does, in letters of the same size. Nothing where they do not.
    fn feet(&self, strip: usize) -> HashMap<usize, usize> {
        let own = self.rows.strips[strip].clone();
        let (mut rows, mut lines) = (f32::MAX, f32::MIN);
        let mut feet = HashMap::new();
        let mut root: Option<usize> = None;
        for row in own.clone() {
            let p = self.first(row);
            let gap = || (self.first(row - 1).y - p.y) / p.em;
            if self.valued(row) {
                if row > own.start {
                    rows = rows.min(gap());
                }
                root = Some(row);
            } else if let Some(root) = root {
                let same = (self.first(root).em - p.em).abs() <= 0.1 * p.em;
                if !same || self.place[row] != Place::Own {
                    return HashMap::new();
                }
                lines = lines.max(gap());
                feet.insert(self.rows.pieces[root].start, self.rows.pieces[row].start);
            }
        }
        let apart = rows < f32::MAX && lines > 0.6 && lines < CLOSE && lines <= 0.8 * rows;
        if apart { feet } else { HashMap::new() }
    }

    /// The name of a row that stands a little above or below it, or its two lines if the row stands
    /// between them, the lower one first. Text on the line of the row is farther away than they are.
    fn beside(&self, row: usize, level: Option<usize>) -> Option<(usize, Option<usize>)> {
        let first = self.rows.pieces[row].start;
        let p = &self.pieces[first];
        let near = self.heights.between(self.pieces, p.y - p.em, p.y + p.em);
        let next = |side: f32| {
            let near = near.iter().copied().filter(|&other| {
                let height = side * self.height(first, other);
                height > LEVEL && height <= HALF
            });
            let next = self
                .left(first, near)
                .filter(|&left| self.clear(row, left))?;
            let own =
                self.place[self.rows.of[next]] == Place::Own && self.kinds[next] == Kind::Text;
            let nearer = |at: usize| self.pieces[at].x1 < self.pieces[next].x0;
            (own && level.is_none_or(nearer)).then_some(next)
        };
        match (next(1.), next(-1.)) {
            (Some(above), Some(below)) => {
                let rows = (self.rows.of[above], self.rows.of[below]);
                let one = rows.0 + 1 == rows.1 && self.strip(above) == self.strip(below);
                one.then_some((below, Some(above)))
            }
            (Some(one), None) | (None, Some(one)) => Some((one, None)),
            _ => None,
        }
    }

    /// Whether a name stands a little above or below a row, nearer to it than the text on its line.
    fn between(&self, row: usize) -> bool {
        self.beside(row, self.level_name(row)).is_some()
    }

    /// The names of the rows of a strip: the text before each one on its line, or beside it.
    fn names(&self, strip: usize) -> Vec<Option<usize>> {
        let own = self.rows.strips[strip].clone();
        let mut names: Vec<Option<usize>> = own.clone().map(|row| self.level_name(row)).collect();
        let beside = own
            .clone()
            .zip(&names)
            .map(|(row, name)| self.beside(row, *name));
        let beside: Vec<_> = beside.collect();
        // A line can name one row only.
        let mut taken: Vec<usize> = names.iter().copied().flatten().collect();
        for (name, other) in beside.iter().flatten() {
            taken.extend([*name].into_iter().chain(*other));
        }
        taken.sort_unstable();
        let once = |at: usize| {
            let from = taken.partition_point(|&other| other < at);
            taken.get(from + 1) != Some(&at)
        };
        let beside = beside.into_iter();
        let beside = beside.map(|b| b.filter(|b| once(b.0) && b.1.is_none_or(once)));
        let beside: Vec<_> = beside.collect();
        // Most figures of a table stand on the lines of their names, or as far from them as the others.
        let height = |(row, name): (usize, &Option<usize>)| {
            name.map(|name| self.height(self.rows.pieces[row].start, name))
        };
        let mut heights: Vec<f32> = own.clone().zip(&names).filter_map(height).collect();
        let level = heights.len();
        let one = beside
            .iter()
            .map(|b| b.and_then(|b| b.1.is_none().then_some(b.0)));
        let one: Vec<_> = one.collect();
        heights.extend(own.clone().zip(&one).filter_map(height));
        heights.sort_by(f32::total_cmp);
        let few = (heights.len() - level) * 4 <= level;
        let many = heights.len() >= 2 * LEAST;
        let middle = heights.get(heights.len() / 2).copied().unwrap_or(0.);
        for ((row, name), beside) in own.clone().zip(&mut names).zip(beside) {
            let Some((line, other)) = beside else {
                continue;
            };
            let same = |at: f32| (at - middle).abs() <= 0.5 * LEVEL;
            let even = || many && height((row, &Some(line))).is_some_and(same);
            if other.is_some() || few || even() {
                *name = Some(line);
            }
        }
        // The figure of a list to the left, or a line of a text there, names no row of a list that has
        // names of its own.
        let own: Vec<usize> = names.iter().copied().flatten().collect();
        let mut starts: Vec<f32> = own.iter().map(|&at| self.pieces[at].x0).collect();
        starts.sort_by(f32::total_cmp);
        let texts = own
            .iter()
            .filter(|&&at| self.kinds[at] == Kind::Text)
            .count();
        if let Some(start) = starts
            .get(starts.len() / 4)
            .filter(|_| texts * 2 > own.len())
        {
            for name in &mut names {
                *name = name.filter(|&at| {
                    self.pieces[at].x1 >= *start
                        || self.kinds[at] == Kind::Text && self.goes_on(at).is_none()
                });
            }
        }
        names
    }

    /// The first piece of the row in which a piece is read now.
    fn root(&self, mut piece: usize) -> Option<usize> {
        for _ in 0..COLUMNS {
            let row = self.rows.of[piece];
            match self.place[row] {
                Place::Behind(name) | Place::More(name) => piece = name,
                _ => return Some(self.rows.pieces[row].start),
            }
        }
        None
    }

    /// Whether a piece or one before it in its row names the row.
    fn named(&self, mut piece: usize) -> bool {
        for _ in 0..COLUMNS {
            if label(&self.pieces[piece].text()) {
                return true;
            }
            match self.place[self.rows.of[piece]] {
                Place::Behind(name) | Place::More(name) => piece = name,
                _ => return false,
            }
        }
        false
    }

    /// Where a row with this name is read. One above or below another row is read with that.
    fn position(&self, name: usize) -> Option<(usize, u8)> {
        let root = self.root(name)?;
        Some(match self.place[self.rows.of[root]] {
            Place::Above(at) => (at, 0),
            Place::Below(at) => (at, 2),
            _ => (root, 1),
        })
    }

    /// The parts of some rows that are read from the top to the foot once they are behind their names, and
    /// how many of them have one. A column can go through several lists, but each part is one.
    fn parts(&self, names: &[Option<usize>]) -> Option<Vec<(Range<usize>, usize)>> {
        let mut parts: Vec<(Range<usize>, usize)> = Vec::new();
        let mut last = None;
        for (row, name) in names.iter().enumerate() {
            let here = match name {
                Some(name) => Some(self.position(*name)?),
                None => None,
            };
            let back = here
                .zip(last)
                .is_some_and(|(here, last): ((usize, u8), (usize, u8))| {
                    here < last || here == last && here.1 == 1
                });
            match parts.last_mut().filter(|_| !back) {
                Some((part, _)) => part.end = row + 1,
                None => parts.push((row..row + 1, 0)),
            }
            if let (Some(_), Some((_, named))) = (here, parts.last_mut()) {
                *named += 1;
                last = here;
            }
        }
        Some(parts)
    }

    /// Whether a strip is a part of a longer column of text: lines of text stand close above or below
    /// it, painted right before or after it, and more of them than a name of the column has.
    fn surrounded(&self, strip: usize) -> bool {
        let own = &self.rows.strips[strip];
        let goes_on = |row: usize, a: usize, b: usize| {
            let (a, b) = (self.first(a), self.first(b));
            let em = a.em.max(b.em);
            self.kind(row) == Kind::Text
                && (0.6 * em..CLOSE * em).contains(&(a.y - b.y))
                && (a.x0 - b.x0).abs() < INDENT * em
        };
        let above = (own.start.saturating_sub(HEADS + 1)..own.start).rev();
        let above = above.take_while(|&row| goes_on(row, row, row + 1)).count();
        above > HEADS || own.end < self.rows.pieces.len() && goes_on(own.end, own.end - 1, own.end)
    }

    /// Whether a line begins and ends where the ones above and below it do, as in a text with even
    /// edges. Names that differ in a number only are as long as each other without that.
    fn even(&self, row: usize) -> bool {
        let edges = |row: usize| {
            let own = &self.rows.pieces[row];
            (self.pieces[own.start].x0, self.pieces[own.end - 1].x1)
        };
        let letters = |row: usize| {
            let pieces = self.pieces[self.rows.pieces[row].clone()].iter();
            let text: String = pieces.map(Piece::text).collect();
            text.chars()
                .filter(|c| c.is_alphabetic())
                .collect::<String>()
        };
        let own = &self.rows.strips[self.rows.strip[row]];
        let (p, (x0, x1)) = (self.first(row), edges(row));
        let same = |other: usize| {
            let (a, b) = edges(other);
            let far = (self.first(other).y - p.y).abs();
            (a - x0).abs().max((b - x1).abs()) < 0.25 * p.em && far < CLOSE * p.em
        };
        x1 - x0 >= 12. * p.em
            && row > own.start
            && row + 1 < own.end
            && [row - 1, row + 1]
                .into_iter()
                .all(|other| same(other) && letters(other) != letters(row))
    }

    /// Whether a line is full and the next one goes on with it: the first word there had no more room.
    fn flows(&self, row: usize, below: usize) -> bool {
        let next = self.goes_on(self.rows.pieces[row].start);
        let Some(next) = next.filter(|&next| self.rows.of[next] == below) else {
            return false;
        };
        let end = |row: usize| self.pieces[self.rows.pieces[row].end - 1].x1;
        let text = self.pieces[next].text();
        let word = text
            .split_whitespace()
            .next()
            .map_or(0, |word| word.chars().count());
        let (q, letters) = (&self.pieces[next], text.chars().count().max(1));
        let word = (q.x1 - q.x0) * (word + 1) as f32 / letters as f32;
        let own = &self.rows.strips[self.rows.strip[row]];
        let near = row.saturating_sub(HEADS).max(own.start)..(row + HEADS + 1).min(own.end);
        let near = near.filter(|&other| {
            let (p, q) = (self.first(row), self.first(other));
            (p.y - q.y).abs() <= CLOSE * p.em * row.abs_diff(other) as f32
        });
        end(row) + word > near.map(end).fold(f32::MIN, f32::max)
    }

    /// Whether more than one in four of some lines are running text: they are long, stand in the middle
    /// of a sentence, or have the edges of the lines next to them.
    fn prose(&self, lines: impl Iterator<Item = usize>) -> bool {
        let mut rows: Vec<usize> = lines.map(|at| self.rows.of[at]).collect();
        let all = rows.len();
        rows.sort_unstable();
        let lists = rows.chunk_by(|a, b| self.rows.strip[*a] == self.rows.strip[*b]);
        let between: usize = lists.map(|own| own[own.len() - 1] - own[0] + 1).sum();
        // In a list a line with a figure of its own is a row, and no part of the text of another one.
        let list = all * 2 >= between;
        let row_of = |row: usize| list && self.valued(row);
        let goes_on = |row: usize| {
            let next = self.goes_on(self.rows.pieces[row].start);
            next.is_some_and(|next| self.rows.of[next] == row + 1)
        };
        let on = rows.iter().filter(|&&row| {
            let above =
                row > 0 && goes_on(row - 1) && (!row_of(row - 1) || self.flows(row - 1, row));
            let below = goes_on(row) && (!row_of(row + 1) || self.flows(row, row + 1));
            let bits = self.pieces[self.rows.pieces[row].clone()]
                .iter()
                .flat_map(|p| &p.bits);
            let letters: usize = bits.map(|b| b.text.chars().count()).sum();
            above && below || letters >= LONG || self.even(row)
        });
        on.count() * 4 > all
    }

    /// Whether more than one in four figures stand beside a text that has the figure above it too. A name
    /// has one figure in a column.
    fn shared(&self, names: &[usize]) -> bool {
        let rows: Vec<usize> = names.iter().map(|&at| self.rows.of[at]).collect();
        let text = |a: usize, b: usize| {
            a < b && b <= a + COLUMNS && (a..b).all(|row| self.flows(row, row + 1))
        };
        let shared = rows.windows(2).filter(|rows| text(rows[0], rows[1]));
        shared.count() * 4 > rows.len()
    }

    /// Whether the names of a column have figures of their own below them, as the entries of an index do:
    /// again and again one of them is followed by a figure.
    fn listed(&self, names: &[usize]) -> bool {
        let rows = names.iter().map(|&at| self.kind(self.rows.of[at]));
        let kinds: Vec<Kind> = rows.collect();
        let after = kinds.windows(2);
        let after = after.filter(|k| k[0] == Kind::Text && k[1] == Kind::Figure);
        let count = after.count();
        count >= LEAST && count * 4 > kinds.len()
    }

    /// Whether the name of its column stands above a row that begins with a figure, painted before it.
    fn headed(&self, row: usize) -> bool {
        if row == 0 || self.kinds[self.rows.pieces[row].start] != Kind::Figure {
            return false;
        }
        let pieces = &self.pieces[self.rows.pieces[row - 1].clone()];
        let bits = pieces.iter().flat_map(|p| &p.bits);
        let letters: usize = bits.map(|b| b.text.chars().count()).sum();
        self.kind(row - 1) == Kind::Text && letters <= FIELD && self.heads_column(row - 1, row)
    }

    /// The keys of a table, if the pieces with which some rows begin are such ones: figures below each
    /// other that all rise or all fall.
    fn keys(&self, roots: &[usize]) -> Option<Vec<f64>> {
        let below = |own: &[usize]| self.rows.of[own[0]] + 1 == self.rows.of[own[1]];
        let keys = roots.iter().map(|&at| worth(&self.pieces[at].text()));
        let keys: Vec<f64> = keys.collect::<Option<_>>()?;
        let (rise, fall) = (|k: &[f64]| k[0] < k[1], |k: &[f64]| k[0] > k[1]);
        let ordered = keys.windows(2).all(rise) || keys.windows(2).all(fall);
        (ordered && roots.windows(2).all(below)).then_some(keys)
    }

    /// Whether a size or another number names each of some rows of figures: both columns have a name, no
    /// row lacks a figure, and the figures are no table with keys of its own like the other month of a
    /// calendar.
    fn keyed(&self, roots: &[usize], figures: &Range<usize>) -> bool {
        let name = |row: usize| {
            let p = &self.pieces[self.rows.pieces[row].start];
            let mut above = self.pieces[self.rows.pieces[row - 1].clone()].iter();
            above.find(|q| q.x0 < p.x1 && q.x1 > p.x0).map(|q| q.text())
        };
        let (first, last) = (self.rows.of[roots[0]], figures.start);
        if roots.len() != figures.len() || !self.headed(first) || !self.headed(last) {
            return false;
        }
        let own: Vec<usize> = figures
            .clone()
            .map(|row| self.rows.pieces[row].start)
            .collect();
        let whole = |keys: Vec<f64>| keys.iter().all(|key| key.fract() == 0.);
        self.keys(roots).is_some()
            && !self.keys(&own).is_some_and(whole)
            && name(first).is_none_or(|own| Some(own) != name(last))
    }

    /// Whether the fields of a strip are short.
    fn short(&self, strip: usize) -> bool {
        let own = self.rows.strips[strip].clone();
        let rows = &self.rows.pieces;
        let pieces = rows[own.start].start..rows[own.end - 1].end;
        let bits = self.pieces[pieces.clone()].iter().flat_map(|p| &p.bits);
        let letters: usize = bits.map(|b| b.text.chars().count()).sum();
        letters <= FIELD * pieces.len()
    }

    /// The row of a list from which on it stands below a row of another column. `at` is a row of the list
    /// that does.
    fn from(&self, at: usize, row: usize) -> usize {
        let (own, y) = (&self.rows.strips[self.rows.strip[at]], self.first(row).y);
        let below = |&other: &usize| {
            let first = self.first(other);
            self.place[other] == Place::Own && first.y < y - LEVEL * first.em
        };
        (own.start..at).rev().take_while(below).last().unwrap_or(at)
    }

    /// The last row of a list that stands above a row of another column. `at` is a row of the list that does.
    fn to(&self, at: usize, row: usize) -> usize {
        let (own, y) = (&self.rows.strips[self.rows.strip[at]], self.first(row).y);
        let above = |&other: &usize| {
            let first = self.first(other);
            self.place[other] == Place::Own && first.y > y + LEVEL * first.em
        };
        (at + 1..own.end).take_while(above).last().unwrap_or(at)
    }

    /// Where the rows of a column are read, each with the name that it has. One without a name goes on
    /// with the field above it, or it is a row by itself if it is `alone` or the first one.
    fn places(
        &self,
        rows: Range<usize>,
        names: &[Option<usize>],
        alone: &[bool],
    ) -> Option<Places> {
        let mut out: Places = Vec::with_capacity(rows.len());
        let start = |row: usize| self.rows.pieces[row].start;
        let mut below = None;
        for (row, name) in rows.clone().zip(names).rev() {
            if let Some(name) = name {
                below = Some(self.rows.of[self.root(*name)?]);
                out.push((row, Place::Behind(*name)));
            } else {
                let place = |at| Place::Above(start(self.from(at, row)));
                out.push((row, below.map_or(Place::Own, place)));
            }
        }
        out.reverse();
        let (mut above, mut last) = (None, None);
        for ((row, place), alone) in out.iter_mut().zip(alone) {
            match (&place, last) {
                (Place::Behind(name), _) => above = Some(self.rows.of[self.root(*name)?]),
                (_, Some(last)) if !alone => *place = Place::More(last),
                (Place::Own, _) => {
                    let below = |at| Place::Below(start(self.to(at, *row)));
                    *place = above.map_or(Place::Own, below);
                }
                _ => (),
            }
            last = Some(self.rows.pieces[*row].end - 1);
        }
        Some(out)
    }

    /// Where the rows of a column of figures are read: behind the names on their lines.
    fn values(&self, strip: usize, feet: &mut Feet) -> Option<Places> {
        let figures = self.figures[strip].clone()?;
        if self.surrounded(strip) {
            return None;
        }
        let own = self.rows.strips[strip].clone();
        let mut names = self.names(strip);
        let at = |row: usize| row - own.start;
        let bare = |row: usize| self.kind(row) == Kind::Figure;
        let alone: Vec<bool> = own.clone().map(bare).collect();
        let own_names = names[at(figures.start)..at(figures.end)].iter();
        let own_names: Vec<usize> = own_names.copied().flatten().collect();
        let without = figures
            .clone()
            .filter(|&row| alone[at(row)] && names[at(row)].is_none());
        // A sum can stand under its column without a name.
        if without.count() * 4 > figures.len() {
            return None;
        }
        // The name of the column stands behind those of the others, and not behind any other text.
        let strips: Vec<usize> = own_names.iter().map(|&at| self.strip(at)).collect();
        for name in &mut names[..at(figures.start)] {
            *name = name.filter(|&at| {
                self.place[self.rows.of[at]] != Place::Own || strips.contains(&self.strip(at))
            });
        }
        let named = own_names.iter().filter(|&&at| self.named(at)).count();
        // A text behind the figure that stands closer to it than the name does has it for its number,
        // unless that has a figure of its own, or is a sign as in the next column of a table.
        let letters = |at: usize| self.pieces[at].text().chars().count();
        let nearer = figures.clone().filter(|&row| {
            let own = self.rows.pieces[row].clone();
            let (first, last) = (&self.pieces[own.start], &self.pieces[own.end - 1]);
            let next = self.right(own.end - 1);
            next.is_some_and(|at| {
                let nearer = |name: usize| {
                    self.pieces[at].x0 - last.x1 < first.x0 - self.pieces[name].x1
                        && letters(at) * 2 > letters(name)
                };
                self.kinds[at] == Kind::Text
                    && !self.has_figure(at)
                    && names[row - self.rows.strips[strip].start].is_none_or(nearer)
            })
        });
        let nearer = nearer.count();
        // A text below the figures without a name stays where it is.
        let end = own.end
            - names[at(figures.end)..]
                .iter()
                .rev()
                .take_while(|n| n.is_none())
                .count();
        let mut parts = self.parts(&names[..at(end)])?;
        let least = self.rows.least(figures.clone(), &self.kinds);
        parts.retain(|part| part.1 >= least);
        let falls = parts.iter().map(|part| part.1).sum::<usize>() * 4 >= own_names.len() * 3;
        let roots: Option<Vec<usize>> = own_names.iter().map(|&at| self.root(at)).collect();
        let roots = roots?;
        let sound = own_names.len() >= least
            && nearer * 2 <= figures.len()
            && falls
            && (named * 4 >= own_names.len() * 3 || self.keyed(&roots, &figures));
        if !sound {
            return None;
        }
        if self.shared(&roots) || self.listed(&roots) || self.prose(roots.into_iter()) {
            return None;
        }
        for name in names.iter_mut().flatten() {
            let strip = self.strip(*name);
            let feet = feet.entry(strip).or_insert_with(|| self.feet(strip));
            let start = self.rows.pieces[self.rows.of[*name]].start;
            *name = feet
                .get(&start)
                .copied()
                .unwrap_or_else(|| self.foot(*name));
        }
        self.apart(own.start, &parts, &names, &alone)
    }

    /// Where the rows of the parts of a column are read that begins with a row.
    fn apart(
        &self,
        start: usize,
        parts: &[(Range<usize>, usize)],
        names: &[Option<usize>],
        alone: &[bool],
    ) -> Option<Places> {
        let mut out = Vec::with_capacity(names.len());
        for (part, _) in parts {
            let rows = start + part.start..start + part.end;
            out.extend(self.places(rows, &names[part.clone()], &alone[part.clone()])?);
        }
        Some(out)
    }

    /// Whether the piece to the right of a row is read right behind it.
    fn followed(&self, row: usize) -> bool {
        let own = self.rows.pieces[row].clone();
        let next = self.right(own.end - 1);
        next.is_some_and(|at| match self.place[self.rows.of[at]] {
            Place::Behind(name) => own.contains(&name),
            _ => false,
        })
    }

    /// Whether a strip stands to the left of the rows of another one, and neither above nor below them, as
    /// other names of the same table do.
    fn beside_rows(&self, strip: usize, column: usize) -> bool {
        let (own, rows) = (&self.rows.strips[strip], &self.rows.strips[column]);
        let (top, low) = (self.first(rows.start), self.first(rows.end - 1));
        let (first, last) = (self.first(own.start), self.first(own.end - 1));
        let right = &self.pieces[self.rows.pieces[own.start].end - 1];
        right.x1 <= top.x0 && first.y <= top.y + first.em && last.y >= low.y - last.em
    }

    /// Where the rows of a column of text are read that stands in the table of a column of figures:
    /// between that one and the names, or behind it. The two columns are painted one after the other, but
    /// for more names of that table, and have a text on nearly all lines of each other.
    fn texts(&self, strip: usize) -> Option<Places> {
        let own = self.rows.strips[strip].clone();
        if own.len() < LEAST || !self.short(strip) {
            return None;
        }
        let followed: Vec<bool> = own.clone().map(|row| self.followed(row)).collect();
        let inner = followed.iter().filter(|f| **f).count() * 2 >= own.len();
        // What is painted between two columns of one table: other columns of it, or more of its names.
        let between = |other: usize, of: &dyn Fn(usize) -> bool| {
            let (first, last) = (other.min(strip), other.max(strip));
            last - first <= COLUMNS && (first + 1..last).all(of)
        };
        let table = |at: usize| self.joined[at] || self.beside_rows(at, strip);
        let name = |row: usize| {
            self.before(row).filter(|&at| match inner {
                true => between(self.strip(at), &table),
                false => self.joined[self.strip(at)],
            })
        };
        let mut names: Vec<Option<usize>> = own.clone().map(name).collect();
        // The name of the column stands behind that of another one, which is painted by itself.
        for name in names.iter_mut().take(HEADS) {
            *name = name.filter(|&at| self.rows.strips[self.strip(at)].len() >= LEAST);
        }
        let heads = names.iter().take_while(|name| name.is_none()).count();
        let own_names: Vec<usize> = names.iter().copied().flatten().collect();
        let mut found: Vec<usize> = own_names.iter().map(|&at| self.strip(at)).collect();
        found.sort_unstable();
        let covers = found.chunk_by(|a, b| a == b).all(|own| {
            let other = own[0];
            own.len() * 5 >= self.rows.strips[other].len() * 4 && self.short(other)
        });
        let pieces = &self.rows.pieces;
        let parts = self.parts(&names)?;
        // The second one of two lists has only the first one before it, and its names differ.
        let next = |&other: &usize| between(other, &|at| self.joined[at]);
        let repeats = || {
            let texts: HashSet<String> = own.clone().map(|row| self.first(row).text()).collect();
            texts.len() * 2 <= own.len()
        };
        let sound = own_names.len() >= LEAST
            && own_names.len() * 5 >= (own.len() - heads) * 4
            && (!inner || found.iter().any(next) || repeats())
            && covers
            && heads <= HEADS
            && parts.iter().all(|part| part.1 >= LEAST)
            && !self.prose(pieces[own.start].start..pieces[own.end - 1].end);
        sound
            .then(|| self.apart(own.start, &parts, &names, &followed))
            .flatten()
    }

    /// Whether figures of other columns are left behind on the lines of a column.
    fn leaves(&self, strip: usize) -> bool {
        let own = self.rows.strips[strip].clone();
        let left = own.clone().filter(|&row| {
            let mut at = self.rows.pieces[row].end - 1;
            for _ in 0..COLUMNS {
                match self.right(at) {
                    Some(next) if self.kinds[next] != Kind::Text => at = next,
                    _ => return false,
                }
                let row = self.rows.of[at];
                if self.kinds[at] == Kind::Figure && self.place[row] == Place::Own {
                    return !self.between(row);
                }
            }
            false
        });
        left.count() * 4 > own.len()
    }

    fn join(&mut self, strip: usize, places: Places) {
        for (row, place) in places {
            self.place[row] = place;
        }
        self.joined[strip] = true;
    }

    /// Puts the columns behind their names, those of figures first.
    fn pair(&mut self, columns: &[usize], texts: &[usize], refused: &[bool]) {
        // Very many columns can stand beside one long list.
        let mut feet = Feet::new();
        for _ in 0..TRIES {
            let mut more = false;
            for &strip in columns.iter().chain(texts) {
                if self.joined[strip] || refused[strip] {
                    continue;
                }
                let places = match self.figures[strip] {
                    Some(_) => self.values(strip, &mut feet),
                    None => self.texts(strip),
                };
                if let Some(places) = places {
                    self.join(strip, places);
                    feet.remove(&strip);
                    more = true;
                }
            }
            if !more {
                break;
            }
        }
    }

    /// One or two figures of a table that are painted by themselves, as in a column with few values.
    /// They stand behind other figures, on the line of a name in the same list, or in the columns of
    /// the same table, whose names begin where theirs do.
    fn few(&mut self, columns: &[usize], few: &[usize], refused: &[bool]) {
        let joined = columns.iter().filter(|&&strip| self.joined[strip]);
        let (mut lefts, mut rights, mut starts) = (Vec::new(), Vec::new(), Vec::new());
        let mut lists = vec![false; self.rows.strips.len()];
        for &strip in joined {
            for row in self.figures[strip].clone().into_iter().flatten() {
                let own = self.rows.pieces[row].clone();
                let Some(root) = self.root(own.start).filter(|&root| root != own.start) else {
                    continue;
                };
                lefts.push(self.pieces[own.start].x0);
                rights.push(self.pieces[own.end - 1].x1);
                if self.kinds[root] == Kind::Text {
                    starts.push(self.pieces[root].x0);
                }
                lists[self.strip(root)] = true;
            }
        }
        for places in [&mut lefts, &mut rights, &mut starts] {
            places.sort_by(f32::total_cmp);
        }
        // Where another list begins between two figures, the second one is of that.
        let apart = |a: f32, b: f32| {
            let at = starts.partition_point(|start| *start < a);
            starts.get(at).is_some_and(|start| *start < b)
        };
        for &strip in few.iter().chain(columns) {
            let own = self.rows.strips[strip].clone();
            if self.joined[strip] || refused[strip] {
                continue;
            }
            let name = |row: usize| {
                let name = self.before(row).filter(|&at| self.named(at))?;
                if self.between(row) {
                    return None;
                }
                let root = self.root(name)?;
                let (first, end) = (self.first(row), self.rows.pieces[row].end - 1);
                let figure = self.kinds[name] != Kind::Text;
                let behind = figure
                    && self.place[self.rows.of[name]] != Place::Own
                    && !apart(self.pieces[name].x1, first.x0);
                let column = || {
                    let near = 0.3 * first.em;
                    let below = within(&lefts, first.x0, near)
                        || within(&rights, self.pieces[end].x1, near);
                    below && within(&starts, self.pieces[root].x0, INDENT * first.em)
                };
                (behind || lists[self.strip(root)] || column()).then_some(name)
            };
            let names: Vec<Option<usize>> = own.clone().map(name).collect();
            let named = names.iter().flatten().count();
            // A sum can stand under them without a name.
            let sum = usize::from(named >= HEADS && names.last() == Some(&None));
            if named > 0 && named < LEAST && named + sum == names.len() {
                let alone = vec![true; names.len()];
                if let Some(places) = self.places(own, &names, &alone) {
                    self.join(strip, places);
                }
            }
        }
    }

    /// The names of the columns of a table that stand on one line, but are painted each by itself above
    /// its own column: each is read behind the one to its left.
    fn heads(&mut self) {
        let mut heads: Vec<(f32, usize, usize)> = Vec::new();
        for strip in 0..self.rows.strips.len() {
            let own = self.rows.strips[strip].clone();
            let single =
                own.len() == 1 && !self.joined[strip] && self.joined.get(strip + 1) == Some(&true);
            let column = match single {
                true => self.rows.strips[strip + 1].clone(),
                false if self.joined[strip] => own.clone(),
                false => continue,
            };
            let named = column
                .clone()
                .find(|&row| matches!(self.place[row], Place::Behind(_)));
            let head = own.clone().take(HEADS).find(|&row| {
                self.kind(row) == Kind::Text
                    && matches!(self.place[row], Place::Own | Place::Above(_))
                    && named.is_some_and(|named| self.heads_column(row, named))
            });
            if let Some((head, named)) = head.zip(named) {
                heads.push((self.first(head).x0, head, named));
            }
        }
        heads.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut found: Vec<(usize, Option<usize>)> = Vec::with_capacity(heads.len());
        let mut known: HashSet<usize> = HashSet::new();
        for (_, head, named) in heads {
            let list = self
                .root(self.rows.pieces[named].start)
                .map(|root| self.rows.of[root]);
            // The head of the column to the left is found before this one.
            let name = self.level_name(head).filter(|&name| {
                let root = self.root(name).map(|root| self.rows.of[root]);
                known.contains(&self.rows.of[name])
                    || root.zip(list).is_some_and(|(root, list)| {
                        root < list && self.rows.strip[root] == self.rows.strip[list]
                    })
            });
            if name.is_some() {
                known.insert(head);
            }
            found.push((head, name));
        }
        // A line of names of which one belongs to no table is no row.
        let lone = found.iter().filter(|f| f.1.is_none());
        let mut lone: Vec<f32> = lone.map(|f| self.first(f.0).y).collect();
        lone.sort_by(f32::total_cmp);
        for (head, name) in found {
            let p = self.first(head);
            if let Some(name) = name.filter(|_| !within(&lone, p.y, LEVEL * p.em)) {
                self.place[head] = Place::Behind(name);
            }
        }
    }

    /// Whether a row stands close above a row of a column.
    fn heads_column(&self, row: usize, column: usize) -> bool {
        let edges = |row: usize| {
            let own = &self.rows.pieces[row];
            (self.pieces[own.start].x0, self.pieces[own.end - 1].x1)
        };
        let (p, q, (a0, a1), (b0, b1)) = (
            self.first(row),
            self.first(column),
            edges(row),
            edges(column),
        );
        let em = p.em.max(q.em);
        (0.6 * em..4.5 * em).contains(&(p.y - q.y))
            && a0 < b1 + INDENT * em
            && b0 < a1 + INDENT * em
    }
}

/// Where a producer paints alternate columns in passes, each pass is a
/// sequence of partial rows. Distinct tables beside each other also start at
/// the top again, but their columns never interleave.
fn interleaved(pieces: &mut [Piece], free: &[bool]) -> bool {
    if pieces.len() < 4 * LEAST || !pieces.windows(2).any(|p| p[1].y - p[0].y > p[0].em) {
        return false;
    }
    let mut lines: Vec<Range<usize>> = Vec::new();
    for (i, p) in pieces.iter().enumerate() {
        if let Some(row) = lines.last_mut()
            && free[i]
            && free[row.start]
            && (pieces[row.start].y - p.y).abs() < LEVEL * p.em
            && p.x0 > pieces[i - 1].x1
        {
            row.end += 1;
        } else {
            lines.push(i..i + 1);
        }
    }
    let follows = |a: &Range<usize>, b: &Range<usize>| {
        let first = &pieces[a.start];
        let drop = (first.y - pieces[b.start].y) / first.em;
        (2..=COLUMNS / 2).contains(&a.len())
            && a.len() == b.len()
            && (0.65..FAR).contains(&drop)
            && pieces[a.clone()]
                .iter()
                .zip(&pieces[b.clone()])
                .all(|(a, b)| aligned(a, b))
    };
    let strips: Vec<_> = lines.chunk_by(follows).collect();
    let mut moved = false;
    let mut at = 0;
    while at + 1 < strips.len() {
        let first = strips[at];
        let mut end = at + 1;
        if first.len() >= LEAST {
            let a = &first[0];
            let overlaps = |b: &Range<usize>| {
                let left = pieces[a.start].x1.max(pieces[b.start].x1);
                let right = pieces[a.end - 1].x0.min(pieces[b.end - 1].x0);
                left < right
            };
            let matches = |strip: &[Range<usize>]| {
                strip.len() == first.len()
                    && overlaps(&strip[0])
                    && first.iter().zip(strip).all(|(a, b)| {
                        let p = &pieces[a.start];
                        (p.y - pieces[b.start].y).abs() < LEVEL * p.em
                    })
            };
            while end < strips.len() && matches(strips[end]) {
                end += 1;
            }
        }
        if end > at + 1
            && let Some(ordered) = alternating(&strips[at..end], pieces)
        {
            for (p, q) in pieces[first[0].start..].iter_mut().zip(ordered) {
                *p = q;
            }
            moved = true;
        }
        at = end;
    }
    moved
}

/// The same set of disjoint columns on every line, with measurements on
/// most lines. Text, an overprint and two shifted columns are inconclusive.
fn alternating<'a>(strips: &[&[Range<usize>]], pieces: &[Piece<'a>]) -> Option<Vec<Piece<'a>>> {
    let width: usize = strips.iter().map(|s| s[0].len()).sum();
    if width > COLUMNS {
        return None;
    }
    let mut ordered: Vec<Piece> = Vec::new();
    let mut numbers = 0;
    for row in 0..strips[0].len() {
        let mut cells: Vec<_> = strips
            .iter()
            .flat_map(|s| &pieces[s[row].clone()])
            .collect();
        cells.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        if cells.windows(2).any(|p| p[1].x0 - p[0].x1 < 0.35 * p[0].em)
            || cells.iter().zip(&ordered).any(|(a, b)| !aligned(a, b))
        {
            return None;
        }
        let figures = cells.iter().filter(|p| kind(p) == Kind::Figure).count();
        numbers += usize::from(figures >= 2 && figures < width);
        ordered.extend(cells.into_iter().cloned());
    }
    (numbers * 3 >= 2 * strips[0].len()).then_some(ordered)
}

/// The rows and pieces in the order in which they are read.
enum Step {
    Row(usize),
    Piece(usize),
}

/// The pieces in the order of the paint, but the rows of columns that are painted by themselves behind
/// the names on their lines, and whether there are such columns. `free` tells which pieces belong to the
/// text of the page, and `pages` whether some figures are the numbers of pages in contents, which are
/// read by other rules.
pub(super) fn paired<'a>(
    mut pieces: Vec<Piece<'a>>,
    free: impl Fn(&Piece<'a>) -> bool,
    pages: impl Fn(&[String]) -> bool,
) -> (Vec<Piece<'a>>, bool) {
    let free: Vec<bool> = pieces.iter().map(|p| p.level() && free(p)).collect();
    let reordered = interleaved(&mut pieces, &free);
    let kinds: Vec<Kind> = pieces.iter().map(kind).collect();
    let heights = Heights::of(&pieces, &free);
    let rows = Rows::new(&pieces, &kinds, &free, &heights);
    let figures = |strip: usize| {
        let figures = rows.figures(strip, &pieces, &kinds)?;
        let texts = figures.clone().map(|row| {
            let own = &pieces[rows.pieces[row].clone()];
            own.iter().map(|p| p.text() + " ").collect::<String>()
        });
        (!pages(&texts.collect::<Vec<_>>())).then_some(figures)
    };
    let figures: Vec<Option<Range<usize>>> = (0..rows.strips.len()).map(figures).collect();
    if figures.iter().all(Option::is_none) {
        return (pieces, reordered);
    }
    // From the left, so that a column finds the one before it with its names.
    let left = |strip: usize| {
        let own = rows.strips[strip].clone();
        let edges = own.map(|row| pieces[rows.pieces[row].start].x0);
        edges.fold(f32::MAX, f32::min)
    };
    let sorted = |chosen: &dyn Fn(usize) -> bool| {
        let chosen = (0..rows.strips.len()).filter(|&strip| chosen(strip));
        let mut chosen: Vec<(f32, usize)> = chosen.map(|strip| (left(strip), strip)).collect();
        chosen.sort_by(|a, b| a.0.total_cmp(&b.0));
        chosen.into_iter().map(|c| c.1).collect::<Vec<usize>>()
    };
    let columns = sorted(&|strip| figures[strip].is_some());
    let few = sorted(&|strip| {
        let own = rows.strips[strip].clone();
        own.len() < LEAST && own.into_iter().all(|row| rows.figured(row, &kinds))
    });
    let texts: Vec<usize> = (0..figures.len())
        .filter(|&strip| figures[strip].is_none())
        .collect();
    let (count, strips) = (rows.pieces.len(), rows.strips.len());
    let mut page = Page {
        pieces: &pieces,
        heights,
        kinds,
        rows,
        figures,
        place: vec![Place::Own; count],
        joined: vec![false; strips],
    };
    // A column that leaves others behind would tear their rows: it stays with them.
    let mut refused = vec![false; strips];
    for round in 0.. {
        page.place.fill(Place::Own);
        page.joined.fill(false);
        page.pair(&columns, &texts, &refused);
        if !page.joined.contains(&true) || round == TRIES {
            return (pieces, reordered);
        }
        page.few(&columns, &few, &refused);
        let mut left = false;
        for &strip in columns.iter().filter(|&&strip| page.joined[strip]) {
            refused[strip] = page.leaves(strip);
            left |= refused[strip];
        }
        if !left {
            break;
        }
    }
    page.heads();
    let Page { rows, place, .. } = page;
    let mut behind: Vec<Vec<usize>> = vec![Vec::new(); pieces.len()];
    let (mut above, mut below) = (behind.clone(), behind.clone());
    for (row, place) in place.iter().enumerate() {
        match *place {
            Place::Own => (),
            Place::Behind(at) | Place::More(at) => behind[at].push(row),
            Place::Above(at) => above[at].push(row),
            Place::Below(at) => below[at].push(row),
        }
    }
    let first = |row: &usize| &pieces[rows.pieces[*row].start];
    for rows in &mut behind {
        let key = |row: &usize| (!matches!(place[*row], Place::More(_)), first(row).x0);
        rows.sort_by(|a, b| {
            let (a, b) = (key(a), key(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        });
    }
    for rows in above.iter_mut().chain(&mut below) {
        rows.sort_by(|a, b| first(b).y.total_cmp(&first(a).y));
    }
    let mut order = Vec::with_capacity(pieces.len());
    let mut next: Vec<Step> = Vec::new();
    for (at, &free) in free.iter().enumerate() {
        if !free {
            order.push(at);
            continue;
        }
        let row = rows.of[at];
        if place[row] != Place::Own || rows.pieces[row].start != at {
            continue;
        }
        next.push(Step::Row(row));
        while let Some(step) = next.pop() {
            match step {
                Step::Row(row) => {
                    let own = rows.pieces[row].clone();
                    let (above, below) = (&above[own.start], &below[own.start]);
                    next.extend(below.iter().rev().map(|&row| Step::Row(row)));
                    next.extend(own.rev().map(Step::Piece));
                    next.extend(above.iter().rev().map(|&row| Step::Row(row)));
                }
                Step::Piece(at) => {
                    order.push(at);
                    next.extend(behind[at].iter().rev().map(|&row| Step::Row(row)));
                }
            }
        }
    }
    // Rows that wait for each other would be lost.
    if order.len() != pieces.len() {
        return (pieces, reordered);
    }
    let named = |row: usize| rows.pieces[row].clone().any(|at| !behind[at].is_empty());
    let joint = |at: usize| match free[at] && rows.pieces[rows.of[at]].start == at {
        true => match place[rows.of[at]] {
            Place::Behind(_) => Joint::Behind,
            Place::Above(_) | Place::Below(_) => Joint::Row,
            Place::Own if named(rows.of[at]) => Joint::Name,
            Place::Own | Place::More(_) => Joint::Painted,
        },
        false => Joint::Painted,
    };
    let joints: Vec<Joint> = (0..pieces.len()).map(joint).collect();
    let mut left: Vec<Option<Piece>> = pieces.into_iter().map(Some).collect();
    let pieces = order.into_iter().filter_map(|at| {
        let mut piece = left[at].take()?;
        piece.joint = joints[at];
        Some(piece)
    });
    (pieces.collect(), true)
}

/// Separate rows of times whose columns were painted in turn, with the
/// labels of the services printed in a strip before or after them.
pub(super) fn timetables<'a>(
    pieces: &[Piece<'a>],
    mut ordinary: impl FnMut(Vec<Piece<'a>>) -> Vec<Group<'a>>,
) -> Option<Vec<Group<'a>>> {
    let clock = |p: &Piece| {
        if !p.level() || !p.bits.iter().any(|b| b.text.contains(':')) {
            return false;
        }
        let text = p.text();
        let Some((hour, minute)) = text.split_once(':') else {
            return false;
        };
        (1..=2).contains(&hour.len())
            && minute.len() == 2
            && hour
                .bytes()
                .chain(minute.bytes())
                .all(|b| b.is_ascii_digit())
            && minute.as_bytes()[0] < b'6'
    };
    let mut groups = Vec::new();
    let (mut start, mut at) = (0, 0);
    while at < pieces.len() {
        if !clock(&pieces[at]) {
            at += 1;
            continue;
        }
        let from = at;
        while at < pieces.len() && clock(&pieces[at]) {
            at += 1;
        }
        if at - from < 8 {
            continue;
        }
        if let Some((range, group)) = timetable(pieces, start, from..at) {
            if start < range.start {
                groups.extend(ordinary(pieces[start..range.start].to_vec()));
            }
            groups.push(group);
            start = range.end;
            at = start;
        }
    }
    if groups.is_empty() {
        return None;
    }
    if start < pieces.len() {
        groups.extend(ordinary(pieces[start..].to_vec()));
    }
    Some(groups)
}

fn timetable<'a>(
    pieces: &[Piece<'a>],
    start: usize,
    times: Range<usize>,
) -> Option<(Range<usize>, Group<'a>)> {
    let mut sorted: Vec<_> = pieces[times.clone()].iter().collect();
    sorted.sort_by(|a, b| b.y.total_cmp(&a.y));
    let em = sorted[0].em;
    let mut rows = Vec::new();
    for line in sorted.chunk_by_mut(|a, b| a.y - b.y < LEVEL * em) {
        line.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        if !(2..=COLUMNS).contains(&line.len())
            || line.windows(2).any(|p| p[1].x0 - p[0].x1 < 0.6 * em)
        {
            return None;
        }
        let cells = line.iter().map(|&p| Cell::of(vec![p.clone()])).collect();
        rows.push(Row { cells });
    }
    let first = &rows.first()?.cells;
    if rows.len() < 4
        || rows.iter().any(|row| {
            row.cells.len() != first.len()
                || row
                    .cells
                    .iter()
                    .zip(first)
                    .any(|(a, b)| !aligned(&a.lines[0], &b.lines[0]))
        })
    {
        return None;
    }
    let step = rows
        .windows(2)
        .map(|r| r[0].top() - r[1].top())
        .fold(f32::MAX, f32::min);
    if !(0.75 * em..3.3 * em).contains(&step) {
        return None;
    }
    let mut blocks = Vec::new();
    let mut offset = 0;
    for block in rows.chunk_by(|a, b| a.top() - b.top() < 1.5 * step) {
        if block.len() < 2
            || block
                .windows(2)
                .any(|r| r[0].top() - r[1].top() > 1.2 * step)
        {
            return None;
        }
        let mid = (block[0].top() + block.last()?.top()) / 2.;
        blocks.push((offset, block.len(), mid));
        offset += block.len();
    }
    if blocks.len() < 2 {
        return None;
    }
    let labels = |range: Range<usize>| {
        let labels = pieces.get(range.clone())?;
        let x = labels.first()?.x0;
        for (label, (_, _, mid)) in labels.iter().zip(&blocks) {
            if !label.level()
                || (label.x0 - x).abs() > LEVEL * em
                || label.x1 > first[0].x0 - em
                || (label.y - mid).abs() > LEVEL * em
                || !label.text().contains(char::is_alphabetic)
            {
                return None;
            }
        }
        Some(range)
    };
    let before = times
        .start
        .checked_sub(blocks.len())
        .filter(|&i| i >= start)
        .and_then(|i| labels(i..times.start));
    let after = labels(times.end..times.end + blocks.len());
    let names = match (before, after) {
        (Some(labels), None) | (None, Some(labels)) => labels,
        _ => return None,
    };
    for (p, (row, count, _)) in pieces[names.clone()].iter().zip(blocks) {
        let mut cell = Cell::of(vec![p.clone()]);
        cell.rows = count;
        rows[row].cells.insert(0, cell);
    }
    let range = names.start.min(times.start)..names.end.max(times.end);
    Some((range, Group::of(0, rows)))
}

#[cfg(test)]
mod tests {
    use super::super::paint::{pieces_over, tests::run};

    /// The texts of a page in their order, if columns went behind the names on their lines. The lines of
    /// a column stand 14 points apart, and a letter is 5 points wide. Each column has its place and the
    /// line on which it begins.
    fn read(columns: &[(&[&str], f32, f32)]) -> Option<String> {
        let mut spans = Vec::new();
        for (own, x, line) in columns {
            for (i, text) in own.iter().enumerate() {
                let y = 700. - 14. * (line + i as f32);
                spans.push(run(text, *x, y, 5., spans.len()));
            }
        }
        let pieces = pieces_over(&spans, &[], false).unwrap();
        let (pieces, paired) = super::paired(pieces, |_| true, |_| false);
        let texts: Vec<String> = pieces.iter().map(|p| p.text()).collect();
        paired.then(|| texts.join(" "))
    }

    #[test]
    fn two_columns_of_an_index_are_no_table() {
        let west = [
            "Bakers",
            "V, 2, 37-58",
            "Carters",
            "V, 3, 37-59",
            "Coopers",
            "V, 4, 37-60",
            "Millers",
            "V, 5, 37-61",
            "Tanners",
            "V, 6, 37-62",
            "Weavers",
            "V, 7, 37-63",
        ];
        let years = [
            "1972: II, 3, 31-4",
            "1973: II, 5, 41-2",
            "1974: III, 1, 41-4",
            "1975: III, 3, 11-8",
            "1976: III, 5, 18-8",
            "1977: IV, 1, 34-6",
        ];
        assert_eq!(read(&[(&west, 72., 0.), (&years, 300., 3.)]), None);
        // The numbers of pages stand below the word that they belong to.
        let words = [
            "Canada 61:24",
            "67:24 77:2",
            "78:8, 9 79:7",
            "Capital 5:9",
            "81:4 94:19",
            "Care 1:7",
            "3:19, 21, 23",
            "4:2, 3, 5, 8",
            "Cases 7:24",
            "18:12, 15 19:4",
        ];
        let pages = [
            "92:9, 12, 14",
            "93:9, 10, 14",
            "94:2, 6, 22",
            "95:4, 7, 8",
            "96:20, 24",
            "98:8, 12",
        ];
        assert_eq!(read(&[(&words, 72., 0.), (&pages, 300., 1.)]), None);
        // A page and its line look like a time, which can name a row. Here each column has its own words.
        let left = [
            "38:19", "92:5", "17:8", "23:12", "10:20", "11:11", "7:16", "49:3", "21:14", "8:25",
        ];
        let words = ["thing", "things", "third"];
        let first = ["15:15", "10:10", "4:9"];
        let more = ["16:2", "22:10", "28:25", "37:5", "58:11", "62:20", "90:7"];
        let index: [(&[&str], f32, f32); 11] = [
            (&left, 72., 0.),
            (&words[..1], 300., 0.),
            (&first[..1], 340., 0.),
            (&more[..3], 300., 1.),
            (&words[1..2], 300., 4.),
            (&first[1..2], 340., 4.),
            (&more[3..5], 300., 5.),
            (&words[2..], 300., 7.),
            (&first[2..], 340., 7.),
            (&more[5..], 300., 8.),
            (&["The end"], 72., 12.),
        ];
        assert_eq!(read(&index), None);
        let names = ["Bakers", "Carters", "Coopers"];
        let rows = "Bakers 12 Carters 9 Coopers 31";
        let found = read(&[(&names, 72., 0.), (&["12", "9", "31"], 300., 0.)]);
        assert_eq!(found.as_deref(), Some(rows));
    }

    #[test]
    fn more_names_of_a_table_are_painted_before_its_last_columns() {
        let names = [
            "Oak", "Ash", "Elm", "Fir", "Yew", "Box", "Bay", "Fig", "Sloe",
        ];
        let days = [
            "3/4/2016", "5/4/2016", "9/5/2016", "2/6/2016", "7/6/2016", "8/7/2016", "1/8/2016",
            "4/8/2016", "6/9/2016",
        ];
        let places = [
            "Pego", "Atzubia", "Pego", "Bolbaite", "Chella", "Pego", "Eslida", "Tales", "Pego",
        ];
        let counts = ["22", "15", "8", "15", "17", "7", "21", "15", "18"];
        let columns: [(&[&str], f32, f32); 7] = [
            (&names[..3], 72., 0.),
            (&days[..6], 160., 0.),
            (&names[3..6], 72., 3.),
            (&names[6..], 72., 6.),
            (&days[6..], 160., 6.),
            (&places, 260., 0.),
            (&counts, 360., 0.),
        ];
        let rows = (0..9).map(|n| [names[n], days[n], places[n], counts[n]].join(" "));
        assert_eq!(read(&columns), Some(rows.collect::<Vec<_>>().join(" ")));
        // The right half can be painted first. Its column of a few words again and again names no rows.
        let kinds = ["Leaf", "Leaf", "Leaf", "Fruit", "Fruit", "Fruit"];
        let halves: [(&[&str], f32, f32); 4] = [
            (&kinds, 260., 0.),
            (&counts[..6], 360., 0.),
            (&names[..6], 72., 0.),
            (&days[..6], 160., 0.),
        ];
        let rows = (0..6).map(|n| [names[n], days[n], kinds[n], counts[n]].join(" "));
        assert_eq!(read(&halves), Some(rows.collect::<Vec<_>>().join(" ")));
        // The names of a second list are no column of the first one.
        let (first, second) = (["19", "3", "36"], ["5", "28", "23"]);
        let lists: [(&[&str], f32, f32); 4] = [
            (&first, 160., 0.),
            (&names[..3], 72., 0.),
            (&second, 360., 0.),
            (&names[3..6], 260., 0.),
        ];
        let apart = "Oak 19 Ash 3 Elm 36 Fir 5 Yew 28 Box 23";
        assert_eq!(read(&lists).as_deref(), Some(apart));
    }

    #[test]
    fn a_figure_behind_a_second_name_on_the_line_of_a_form_belongs_to_that() {
        let names = ["Purpose of the grant", "Amount in total", "Amount paid"];
        let columns: [(&[&str], f32, f32); 4] = [
            (&names, 72., 0.),
            (&["Amount of notes"], 300., 2.),
            (&["6", "4,171", "3,204"], 200., 0.),
            (&["967"], 420., 2.),
        ];
        let form =
            "Purpose of the grant 6 Amount in total 4,171 Amount paid 3,204 Amount of notes 967";
        assert_eq!(read(&columns).as_deref(), Some(form));
    }

    #[test]
    fn a_figure_between_the_two_lines_of_a_name_is_not_in_the_table_to_the_left() {
        let names = ["Bakery", "Cooking", "Dairy", "Fishing"];
        let (hours, parts) = (["2", "5", "3", "8"], ["11%", "27%", "16%", "46%"]);
        let columns: [(&[&str], f32, f32); 9] = [
            (&names, 72., 0.),
            (&hours, 180., 0.),
            (&parts, 240., 0.),
            (&["Living near"], 300., -0.45),
            (&["the harbour"], 300., 0.45),
            (&["61.5"], 480., 0.),
            (&["Living near"], 300., 1.55),
            (&["the station"], 300., 2.45),
            (&["38.5"], 430., 2.),
        ];
        let table = "Bakery 2 11% Cooking 5 27% Dairy 3 16% Fishing 8 46%";
        let chart = "Living near the harbour 61.5 Living near the station 38.5";
        assert_eq!(read(&columns), Some(format!("{table} {chart}")));
    }
}
