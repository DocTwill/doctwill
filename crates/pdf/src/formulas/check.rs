//! What speaks against the structure that was read from a formula.
//!
//! A formula that is given as LaTeX must be right. The places of its signs tell
//! where the reading is a guess: a script as large as its letter, a bracket
//! without its partner, a bar that belongs to nothing.
use super::signs::{Alphabet, Class};
use super::tree::{is_function, Node, Place, Row, Unit};

/// Why a formula may be wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Doubt {
    /// A radical without its bar.
    Radical,
    /// A script that hangs on nothing, or on a sign that has none.
    Hanging,
    /// A script as large as what it hangs on.
    LargeScript,
    /// A script too far up, down or away.
    FarScript,
    /// A sign over or under another one that is no limit.
    Stacked,
    /// A tall bracket without a partner, or a piece of a sign without the
    /// others.
    Fence,
    /// Brackets that do not fit.
    Brackets,
    /// Rows of cells.
    Grid,
    /// Two parts over each other in brackets.
    Binomial,
    /// The name of an operator that no list has.
    Name,
    /// Words of a text.
    Words,
    /// A wide gap.
    Gap,
    /// The same with a comma, a word or a relation at each of them.
    Parts,
    /// A bar that belongs to nothing.
    Bar,
    /// A line over or under signs, or an accent over several.
    Line,
    /// An accent that may stand over a letter alone or over its index too.
    Index,
    /// Signs that lie over each other.
    Overlap,
    /// It begins or ends with a sign that wants another part.
    OpenEnd,
    /// Several lines under a sign.
    Lines,
    /// Next to it stands something close by that is no part of it.
    Touches,
    /// Something was left beside it that looks like a part of it.
    Left,
    /// It goes on in the next line.
    GoesOn,
    /// It begins with the mark or the number of an item.
    Item,
    /// Several parts that no sign joins.
    Loose,
}

impl Doubt {
    /// Whether a formula is right all the same, nearly always.
    pub(super) fn is_small(self) -> bool {
        matches!(self, Self::Binomial | Self::Line | Self::Name | Self::Parts)
    }
}

pub(super) struct Check {
    pub found: Vec<Doubt>,
    /// The bars that a part of the tree has used.
    pub bars: usize,
}

/// The pieces of large signs.
const PIECES: [&str; 8] = [
    "\\braceld",
    "\\bracelu",
    "\\bracerd",
    "\\braceru",
    "\\bracevert",
    "\\lhook",
    "\\rhook",
    "\\mapstochar",
];

/// Look through the tree of a formula.
pub(super) fn check(row: &Row, display: bool) -> Check {
    let mut check = Check {
        found: Vec::new(),
        bars: 0,
    };
    check.row(row, true);
    check.ends(row, display);
    check
}

fn base(unit: &Unit) -> &Unit {
    match &unit.node {
        Node::Script {
            base: Some(base), ..
        } => self::base(base),
        _ => unit,
    }
}

/// Whether a formula of several parts, side by side, is parted by this.
fn parts(unit: &Unit) -> bool {
    let own = base(unit);
    match &own.node {
        Node::Sign(sign) => matches!(sign.class, Class::Punctuation | Class::Relation),
        Node::Name(text, _) => !is_function(text) && text.len() > 1,
        _ => false,
    }
}

impl Check {
    fn add(&mut self, doubt: Doubt) {
        if !self.found.contains(&doubt) {
            self.found.push(doubt);
        }
    }

    fn ends(&mut self, row: &Row, display: bool) {
        let (Some(first), Some(last)) = (row.first(), row.last()) else {
            return;
        };
        let sign = |unit: &Unit| matches!(&unit.node, Node::Sign(_)).then(|| unit.class());
        let joins = |class| matches!(class, Some(Class::Relation | Class::Binary));
        let minus = matches!(
            first.latex(),
            "-" | "+" | "\\pm" | "\\mp" | "\\sim" | "\\approx" | "\\neg" | "*"
        );
        let only = row.len() == 1;
        let open = (joins(sign(first)) && !minus) || joins(sign(last));
        if open && !only && !display {
            self.add(Doubt::OpenEnd);
        }
        if sign(first) == Some(Class::Punctuation)
            || (sign(last) == Some(Class::Punctuation) && !display)
        {
            self.add(Doubt::OpenEnd);
        }
        // The mark or the number of an item of a list.
        let digits = row
            .iter()
            .take_while(|unit| unit.latex().starts_with(|c: char| c.is_ascii_digit()));
        let digits = digits.count();
        let stop = row.get(digits.max(1)).filter(|unit| unit.latex() == ".");
        // The number of a line of an algorithm has a colon and a gap behind it.
        let line = digits > 0
            && matches!(&row[digits..], [colon, next, ..] if colon.latex() == ":"
                && next.x - colon.end > 0.4 * next.size);
        let digit = first.latex().starts_with(|c: char| c.is_ascii_digit());
        let upright = |unit: &Unit| match &unit.node {
            Node::Name(text, _) => !is_function(text),
            Node::Sign(sign) => {
                sign.class == Class::Letter
                    && matches!(sign.alphabet, Alphabet::Roman | Alphabet::Bold)
            }
            _ => false,
        };
        // "(i)", "(a)" and "(H1)" are no part of a formula.
        let label = matches!(&row[..], [open, name, ..] if open.latex() == "(" && upright(name));
        let label = label && row.iter().take(4).any(|unit| unit.latex() == ")");
        if label
            || line
            || first.latex() == "\\bullet"
            || (digit && stop.is_some_and(|stop| stop.x > first.x && !self.decimal(row)))
        {
            self.add(Doubt::Item);
        }
    }

    /// Whether a number with a point begins the row, and no number of an item.
    fn decimal(&self, row: &[Unit]) -> bool {
        let digit = |unit: &Unit| unit.latex().starts_with(|c: char| c.is_ascii_digit());
        let at = row.iter().take_while(|unit| digit(unit)).count();
        row.get(at + 1)
            .is_some_and(|next| digit(next) && next.x - row[at].end < 0.1 * next.size)
    }

    fn row(&mut self, row: &[Unit], main: bool) {
        let mut open: Vec<String> = Vec::new();
        let mut last: Option<&Unit> = None;
        for unit in row {
            if let Some(last) = last {
                let size = unit.size.max(last.size);
                let gap = unit.x - last.end;
                if gap > 0.85 * size {
                    // The cells of a table without lines have nothing there.
                    self.add(if main && (parts(last) || parts(unit)) {
                        Doubt::Parts
                    } else {
                        Doubt::Gap
                    });
                }
                let into = (unit.ink[0].max(unit.x) - last.ink[2].min(last.end)) / size;
                if into < -0.3 {
                    self.add(Doubt::Overlap);
                }
            }
            last = Some(unit);
            let own = base(unit);
            match (own.class(), &own.node) {
                (Class::Open, Node::Sign(sign)) => open.push(sign.latex.clone()),
                (Class::Close, Node::Sign(sign)) if sign.latex != "!" => {
                    // Half open intervals have two different ones.
                    if open.pop().is_none() {
                        self.add(Doubt::Brackets);
                    }
                }
                _ => {}
            }
            self.unit(unit, main);
        }
        if !open.is_empty() {
            self.add(Doubt::Brackets);
        }
    }

    fn unit(&mut self, unit: &Unit, main: bool) {
        match &unit.node {
            Node::Sign(sign) => {
                if sign.class == Class::Root {
                    self.add(Doubt::Radical);
                }
                if PIECES.contains(&sign.latex.as_str()) {
                    self.add(Doubt::Fence);
                }
            }
            Node::Name(text, alphabet) => {
                let known = is_function(text) || text == "mod";
                if !known && *alphabet == Alphabet::Roman {
                    self.add(Doubt::Name);
                }
                if matches!(
                    alphabet,
                    Alphabet::TextItalic | Alphabet::Word | Alphabet::Roman
                ) && text.len() > 1
                    && !known
                    && main
                {
                    self.add(Doubt::Words);
                }
            }
            Node::Fraction(over, under, bar) => {
                self.bars += usize::from(*bar);
                if !bar {
                    self.add(Doubt::Binomial);
                }
                self.row(over, false);
                self.row(under, false);
            }
            Node::Root(degree, body) => {
                self.bars += 1;
                self.row(degree, false);
                self.row(body, false);
            }
            Node::Accent(name, body) => {
                let wide = matches!(name.as_str(), "\\widehat" | "\\widetilde");
                let index = body
                    .iter()
                    .any(|unit| matches!(unit.node, Node::Script { .. }));
                if index && wide {
                    self.add(Doubt::Index);
                }
                if body.len() > 1 {
                    self.add(Doubt::Line);
                }
                self.row(body, false);
            }
            Node::Over(body) | Node::Under(body) => {
                self.bars += 1;
                self.add(Doubt::Line);
                self.row(body, false);
            }
            Node::Brace(body, _) => {
                self.add(Doubt::Line);
                self.row(body, false);
            }
            Node::Script {
                base,
                sub,
                sup,
                limits,
            } => {
                self.script(base.as_deref(), sub, sup, *limits);
                if let Some(base) = base {
                    self.unit(base, false);
                }
                self.row(sub, false);
                self.row(sup, false);
            }
            Node::Grid { open, close, rows } => {
                self.add(if open.is_empty() && close.is_empty() {
                    Doubt::Lines
                } else {
                    Doubt::Grid
                });
                for cell in rows.iter().flatten() {
                    self.row(cell, main);
                }
            }
        }
    }

    fn script(&mut self, base: Option<&Unit>, sub: &Row, sup: &Row, limits: bool) {
        let Some(base) = base else {
            return self.add(Doubt::Hanging);
        };
        let own = self::base(base);
        let class = own.class();
        if limits {
            let sign = matches!(own.node, Node::Sign(_));
            let fits = class == Class::Large
                || matches!(own.node, Node::Brace(..))
                || (sign && class == Class::Relation);
            if !fits {
                self.add(Doubt::Stacked);
            }
            return;
        }
        if matches!(
            class,
            Class::Relation | Class::Binary | Class::Punctuation | Class::Open
        ) {
            let sign = matches!(own.node, Node::Sign(_));
            if sign {
                self.add(Doubt::Hanging);
            }
        }
        let size = own.size;
        let end = own.end.max(own.ink[2]);
        let largest = |row: &Row| row.iter().map(|unit| unit.size).fold(0.0, f32::max);
        for (row, up) in [(sub, false), (sup, true)] {
            let Some(first) = row.first() else { continue };
            let prime = first.latex() == "\\prime";
            if largest(row) > 0.88 * size {
                self.add(Doubt::LargeScript);
            }
            if let (Place::Base(at), Place::Base(y), false) = (own.place, first.place, prime) {
                let way = (y - at) / size * if up { 1.0 } else { -1.0 };
                let tall = own.high() / size;
                // The scripts of a tall sign stand at its upper and lower edge.
                if !(0.04..0.62 + (tall - 0.7).max(0.0)).contains(&way) {
                    self.add(Doubt::FarScript);
                }
            }
            if first.x - end > 0.25 * size {
                self.add(Doubt::FarScript);
            }
        }
    }
}
