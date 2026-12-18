//! A formula as a tree: what is calculated from what, and in which order.
use super::formula::{Corner, Token, tokens};

/// Parts inside of each other, so that no formula fills the stack. Excel allows 64 functions.
const DEEP: usize = 80;
/// Characters that Excel allows in a formula, of four bytes at most.
const CHARACTERS: usize = 8_192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Op {
    Range,
    Cross,
    Power,
    Times,
    Over,
    Plus,
    Minus,
    Join,
    Is,
    IsNot,
    Less,
    More,
    AtMost,
    AtLeast,
}

impl Op {
    /// How strongly it holds its two sides together.
    fn strength(self) -> u8 {
        match self {
            Op::Range => 8,
            Op::Cross => 7,
            Op::Power => 5,
            Op::Times | Op::Over => 4,
            Op::Plus | Op::Minus => 3,
            Op::Join => 2,
            _ => 1,
        }
    }
}

/// A sign binds more than a power does: `-2^2` is 4 in Excel.
const SIGN: u8 = 6;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Node<'a> {
    Number(&'a str),
    /// What stands between the quotes, where two quotes still mean one.
    Text(&'a str),
    Flag(bool),
    Error(&'a str),
    /// Values between curly brackets.
    Array(String),
    Place {
        sheet: Option<&'a str>,
        first: Corner,
        last: Corner,
    },
    Name {
        sheet: Option<&'a str>,
        name: &'a str,
    },
    Table(Option<&'a str>, &'a str),
    Call(&'a str, Vec<Node<'a>>),
    Sign(Box<Node<'a>>),
    Percent(Box<Node<'a>>),
    Pair(Op, Box<Node<'a>>, Box<Node<'a>>),
    /// Several areas as one.
    Union(Vec<Node<'a>>),
    /// Nothing between two commas.
    Empty,
}

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    at: usize,
    depth: usize,
    operands: usize,
    most: usize,
}

/// The parts of a formula in their order of calculation. Nothing for one that Excel would refuse,
/// and for one with more than `most` values.
pub(super) fn parse(formula: &str, most: usize) -> Option<Node<'_>> {
    if formula.len() > 4 * CHARACTERS {
        return None;
    }
    let mut parser = Parser {
        tokens: Vec::new(),
        at: 0,
        depth: 0,
        operands: 0,
        most,
    };
    let mut space = false;
    for token in tokens(formula) {
        if let Token::Mark(c) = token
            && c.is_whitespace()
        {
            space = true;
            continue;
        }
        let ends = |token: &Token<'_>| {
            matches!(
                token,
                Token::Place { .. } | Token::Name { .. } | Token::Table(..) | Token::Mark(')')
            )
        };
        let starts = matches!(
            token,
            Token::Place { .. }
                | Token::Name { .. }
                | Token::Table(..)
                | Token::Function(_)
                | Token::Mark('(')
        );
        // A space between two areas means the cells that they share.
        if space && starts && parser.tokens.last().is_some_and(ends) {
            parser.tokens.push(Token::Mark(' '));
        }
        space = false;
        parser.tokens.push(token);
    }
    let node = parser.expression(0)?;
    (parser.at == parser.tokens.len()).then_some(node)
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<Token<'a>> {
        self.tokens.get(self.at).copied()
    }

    fn takes(&mut self, mark: char) -> bool {
        let found = self.peek() == Some(Token::Mark(mark));
        self.at += usize::from(found);
        found
    }

    /// The operator that stands here, and how many marks it has.
    fn operator(&self) -> Option<(Op, usize)> {
        let Some(Token::Mark(mark)) = self.peek() else {
            return None;
        };
        let next = match self.tokens.get(self.at + 1) {
            Some(Token::Mark(next)) => Some(*next),
            _ => None,
        };
        Some(match (mark, next) {
            ('<', Some('>')) => (Op::IsNot, 2),
            ('<', Some('=')) => (Op::AtMost, 2),
            ('>', Some('=')) => (Op::AtLeast, 2),
            ('<', _) => (Op::Less, 1),
            ('>', _) => (Op::More, 1),
            ('=', _) => (Op::Is, 1),
            ('&', _) => (Op::Join, 1),
            ('+', _) => (Op::Plus, 1),
            ('-', _) => (Op::Minus, 1),
            ('*', _) => (Op::Times, 1),
            ('/', _) => (Op::Over, 1),
            ('^', _) => (Op::Power, 1),
            (' ', _) => (Op::Cross, 1),
            (':', _) => (Op::Range, 1),
            _ => return None,
        })
    }

    fn expression(&mut self, least: u8) -> Option<Node<'a>> {
        self.depth += 1;
        if self.depth > DEEP {
            return None;
        }
        let mut left = self.operand()?;
        while let Some((op, marks)) = self.operator()
            && op.strength() >= least
        {
            self.at += marks;
            let right = self.expression(op.strength() + 1)?;
            left = Node::Pair(op, Box::new(left), Box::new(right));
        }
        self.depth -= 1;
        Some(left)
    }

    fn operand(&mut self) -> Option<Node<'a>> {
        let token = self.peek()?;
        self.at += 1;
        self.operands += 1;
        if self.operands > self.most {
            return None;
        }
        let mut node = match token {
            Token::Number(number) => Node::Number(number),
            Token::Text(text) => {
                let inner = text.strip_prefix('"')?;
                Node::Text(inner.strip_suffix('"').unwrap_or(inner))
            }
            Token::Error(error) => Node::Error(error),
            Token::Place { sheet, first, last } => Node::Place { sheet, first, last },
            Token::Name { sheet: None, name } if name.eq_ignore_ascii_case("true") => {
                Node::Flag(true)
            }
            Token::Name { sheet: None, name } if name.eq_ignore_ascii_case("false") => {
                Node::Flag(false)
            }
            Token::Name { sheet, name } => Node::Name { sheet, name },
            Token::Table(sheet, table) => Node::Table(sheet, table),
            Token::Function(name) => Node::Call(name, self.arguments()?),
            // A plus before a value changes nothing.
            Token::Mark('+') => self.signed()?,
            Token::Mark('-') => Node::Sign(Box::new(self.signed()?)),
            // Excel takes the value of the same row here, which the area already says.
            Token::Mark('@') => self.signed()?,
            Token::Mark('(') => {
                let mut areas = vec![self.expression(0)?];
                while self.takes(',') {
                    areas.push(self.expression(0)?);
                }
                if !self.takes(')') {
                    return None;
                }
                match areas.len() {
                    1 => areas.pop()?,
                    _ => Node::Union(areas),
                }
            }
            Token::Mark('{') => self.array()?,
            Token::Mark(_) => return None,
        };
        let mut signs = 0;
        while self.takes('%') {
            node = Node::Percent(Box::new(node));
            signs += 1;
            if signs > DEEP {
                return None;
            }
        }
        // All cells that the result of a formula fills.
        self.takes('#');
        Some(node)
    }

    fn signed(&mut self) -> Option<Node<'a>> {
        self.expression(SIGN)
    }

    fn arguments(&mut self) -> Option<Vec<Node<'a>>> {
        if !self.takes('(') {
            return None;
        }
        let mut all = Vec::new();
        if self.takes(')') {
            return Some(all);
        }
        loop {
            all.push(match self.peek()? {
                Token::Mark(',' | ')') => Node::Empty,
                _ => self.expression(0)?,
            });
            if self.takes(')') {
                return Some(all);
            }
            if !self.takes(',') {
                return None;
            }
        }
    }

    fn array(&mut self) -> Option<Node<'a>> {
        let mut text = String::from("{");
        loop {
            let token = self.peek()?;
            self.at += 1;
            match token {
                Token::Mark('}') => break,
                Token::Mark(c @ (',' | ';')) => {
                    text.push(c);
                    text.push(' ');
                }
                Token::Mark(c @ ('-' | '+')) => text.push(c),
                Token::Number(part) | Token::Text(part) | Token::Error(part) => text.push_str(part),
                Token::Name { sheet: None, name } => text.push_str(name),
                _ => return None,
            }
            self.operands += 1;
            if self.operands > 2 * self.most {
                return None;
            }
        }
        text.push('}');
        Some(Node::Array(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_formulas_of_a_sane_size_have_a_tree() {
        for formula in [
            "", "A1+", "SUM(A1", "A1)", "{1,2", "*A1", "A1 B1 +", "(", "%", "A1 1",
        ] {
            assert_eq!(parse(formula, 100), None, "{formula}");
        }
        for (open, close) in [("(", ")"), ("ABS(", ")"), ("-", ""), ("", "%"), ("@", "")] {
            let deep = |n: usize| format!("{}A1{}", open.repeat(n), close.repeat(n));
            assert!(parse(&deep(64), 100).is_some(), "{open}{close}");
            assert_eq!(parse(&deep(4_000), 10_000), None, "{open}{close}");
        }
        let sum = |n: usize| vec!["1"; n].join("+");
        assert!(parse(&sum(100), 100).is_some());
        assert_eq!(parse(&sum(101), 100), None);
        assert_eq!(
            parse(&format!("{{{}}}", vec!["1"; 4_000].join(",")), 100),
            None
        );
        assert_eq!(parse(&"1".repeat(33_000), 100), None);
    }

    #[test]
    fn operators_bind_as_excel_does() {
        let same = |a: &str, b: &str| {
            let plain = |text: &str| format!("{:?}", parse(text, 100).unwrap());
            assert_eq!(plain(a), plain(b), "{a}");
        };
        same("1+2*3^4", "1+(2*(3^4))");
        same("2^3^4", "(2^3)^4");
        same("-2^2", "(-2)^2");
        same("1-2-3", "(1-2)-3");
        same("1&2+3=4&5", "(1&(2+3))=(4&5)");
        same("1<>2>=3", "(1<>2)>=3");
        same("A1:B2 B1:C3", "(A1:B2) (B1:C3)");
        same("+1", "1");
        same("5%%", "(5%)%");
    }
}
