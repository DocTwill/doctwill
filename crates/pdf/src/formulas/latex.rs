//! A formula as LaTeX, with the commands of amsmath and amssymb only.
use super::signs::{greek, Alphabet, Class, Sign};
use super::tree::{is_function, Node, Row, Unit};

/// Functions that stand over their limits in a display.
const WITH_LIMITS: [&str; 11] = [
    "det", "gcd", "inf", "lim", "liminf", "limsup", "max", "min", "Pr", "sup", "injlim",
];

/// The LaTeX of a row, or `None` if a sign of it has no command: TeX would
/// stop there.
pub(super) fn write(row: &Row) -> Option<String> {
    let mut out = String::new();
    line(row, &mut out, true);
    known(&out).then(|| out.trim().to_owned())
}

/// Whether all letters outside of words are such that TeX has them.
fn known(latex: &str) -> bool {
    let mut parts = latex.split("\\text{");
    let first = parts.next().is_none_or(str::is_ascii);
    // Words hold no braces.
    first
        && parts.all(|part| {
            part.split_once('}')
                .is_some_and(|(_, rest)| rest.is_ascii())
        })
}

/// Whether the text ends in a command that a letter would become part of.
fn open_command(text: &str) -> bool {
    let letters = text
        .bytes()
        .rev()
        .take_while(u8::is_ascii_alphabetic)
        .count();
    letters > 0 && text[..text.len() - letters].ends_with('\\')
}

fn push(out: &mut String, part: &str) {
    if part.starts_with(char::is_alphabetic) && open_command(out) {
        out.push(' ');
    }
    out.push_str(part);
}

fn space(out: &mut String) {
    if !out.is_empty() && !out.ends_with([' ', '{', '[', '(']) {
        out.push(' ');
    }
}

fn braced(row: &Row) -> String {
    let mut inner = String::new();
    line(row, &mut inner, false);
    format!("{{{}}}", inner.trim())
}

/// A script: in braces, unless it is one letter or digit.
fn script(row: &Row) -> String {
    let text = braced(row);
    let single = text.len() == 3 && text.as_bytes()[1].is_ascii_alphanumeric();
    if single {
        text[1..2].to_owned()
    } else {
        text
    }
}

/// The command that gives a letter the shape of its alphabet.
fn command(alphabet: Alphabet) -> Option<&'static str> {
    Some(match alphabet {
        Alphabet::Italic => return None,
        Alphabet::BoldItalic => "\\boldsymbol",
        Alphabet::Roman => "\\mathrm",
        Alphabet::Bold => "\\mathbf",
        Alphabet::TextItalic | Alphabet::Word => "\\mathit",
        Alphabet::TextBoldItalic => "\\boldsymbol",
        Alphabet::Sans => "\\mathsf",
        Alphabet::Mono => "\\mathtt",
        Alphabet::Calligraphic => "\\mathcal",
        Alphabet::Script => "\\mathscr",
        Alphabet::Fraktur => "\\mathfrak",
        Alphabet::Blackboard => "\\mathbb",
    })
}

/// The command around a sign, if it needs one.
fn shape(sign: &Sign) -> Option<&'static str> {
    use Alphabet::*;
    let greek = sign.latex.starts_with('\\');
    match sign.class {
        Class::Letter => command(sign.alphabet),
        Class::Digit => match sign.alphabet {
            Bold | Blackboard | Sans | Mono | BoldItalic => command(sign.alphabet),
            _ => None,
        },
        Class::Ordinary if greek && matches!(sign.alphabet, BoldItalic | Bold) => {
            Some("\\boldsymbol")
        }
        _ => None,
    }
}

/// What a tall bracket is: the left or right one of a pair, or one alone.
#[derive(Clone, Copy, PartialEq)]
enum Fence {
    No,
    Left,
    Middle,
    Right,
    Alone,
}

fn fences(row: &[Unit]) -> Vec<Fence> {
    let mut found = vec![Fence::No; row.len()];
    let mut open: Vec<usize> = Vec::new();
    // A script may hang on the closing bracket.
    let bare = |unit: &Unit| match &unit.node {
        Node::Script {
            base: Some(base),
            limits: false,
            ..
        } => (base.tall(), base.class(), base.ink, base.size),
        _ => (unit.tall(), unit.class(), unit.ink, unit.size),
    };
    for (at, unit) in row.iter().enumerate() {
        let (tall, class, ink, size) = bare(unit);
        if !tall {
            continue;
        }
        let even = |i: &usize| {
            let (_, _, other, _) = bare(&row[*i]);
            (other[1] - ink[1]).abs() < 0.3 * size && (other[3] - ink[3]).abs() < 0.3 * size
        };
        let pair = open.iter().rposition(|i| {
            let other = bare(&row[*i]).1;
            even(i)
                && match class {
                    Class::Close => true,
                    Class::Ordinary => other == Class::Ordinary,
                    _ => false,
                }
        });
        found[at] = Fence::Alone;
        match pair {
            Some(pair) => {
                for bar in open.split_off(pair + 1) {
                    if row[bar].class() == Class::Ordinary {
                        found[bar] = Fence::Middle;
                    }
                }
                if let Some(left) = open.pop() {
                    found[left] = Fence::Left;
                    found[at] = Fence::Right;
                }
            }
            None if !matches!(unit.node, Node::Script { .. }) => open.push(at),
            None => {}
        }
    }
    found
}

fn line(row: &[Unit], out: &mut String, main: bool) {
    let fences = fences(row);
    let mut at = 0;
    let mut last: Option<&Unit> = None;
    while at < row.len() {
        let unit = &row[at];
        if let Some(last) = last {
            let gap = unit.x - last.end;
            if gap > 0.85 * unit.size.max(last.size) && main {
                space(out);
                out.push_str(if gap > 1.7 * unit.size {
                    "\\qquad "
                } else {
                    "\\quad "
                });
            }
        }
        // Letters of one shape share a command, and words a text.
        let mut next = at + 1;
        if let Some(text) = words(&row[at..]) {
            push(out, &text.0);
            next = at + text.1;
        } else if let Some(shape) = plain_sign(unit).and_then(shape) {
            let same = |unit: &Unit| plain_sign(unit).and_then(self::shape) == Some(shape);
            let mut inner = String::new();
            push(&mut inner, unit.latex());
            while next < row.len()
                && same(&row[next])
                && row[next].x - row[next - 1].end < 0.1 * unit.size
            {
                push(&mut inner, row[next].latex());
                next += 1;
            }
            push(out, &format!("{shape}{{{inner}}}"));
        } else {
            // A minus with nothing before it belongs to what follows.
            let alone = unit.class() == Class::Binary
                && match at.checked_sub(1) {
                    Some(before) => {
                        let class = row[before].class();
                        matches!(
                            class,
                            Class::Open | Class::Relation | Class::Binary | Class::Punctuation
                        ) || matches!(fences[before], Fence::Left | Fence::Middle)
                    }
                    None => true,
                };
            one(unit, fences[at], out, main && !alone);
            // The point within a number takes no space.
            let digit = |unit: &Unit| unit.class() == Class::Digit;
            let within = at > 0
                && digit(&row[at - 1])
                && row
                    .get(at + 1)
                    .is_some_and(|next| digit(next) && next.x - unit.end < 0.12 * unit.size);
            if within && unit.class() == Class::Punctuation && out.ends_with(' ') {
                out.pop();
            }
        }
        last = Some(&row[next - 1]);
        at = next;
    }
}

fn plain_sign(unit: &Unit) -> Option<&Sign> {
    match &unit.node {
        Node::Sign(sign) => Some(sign),
        _ => None,
    }
}

/// Words of a text inside a formula, as "for all" and "ultra-rel", and how
/// many units they take.
fn words(row: &[Unit]) -> Option<(String, usize)> {
    let name = |unit: &Unit| match &unit.node {
        Node::Name(text, alphabet) => {
            let text_font = matches!(
                alphabet,
                Alphabet::Roman | Alphabet::TextItalic | Alphabet::Word
            );
            text_font.then(|| text.clone())
        }
        _ => None,
    };
    let mut text = name(row.first()?)?;
    let mut count = 1;
    while let Some(next) = row.get(count) {
        let gap = next.x - row[count - 1].end;
        let part = name(next).or_else(|| {
            let sign = plain_sign(next)?;
            let small = matches!(sign.class, Class::Letter | Class::Punctuation)
                && sign.alphabet == Alphabet::Roman;
            // A hyphen, for a minus is of another class.
            let goes_on = row.get(count + 1).and_then(name).is_some();
            let hyphen = sign.latex == "-" && sign.class == Class::Ordinary && goes_on;
            (small && !sign.latex.starts_with('\\') || hyphen).then(|| sign.latex.clone())
        });
        let Some(part) = part.filter(|_| gap < 0.75 * next.size) else {
            break;
        };
        if gap > 0.15 * next.size {
            text.push(' ');
        }
        text.push_str(&part);
        count += 1;
    }
    (count > 1 && text.contains([' ', '-'])).then(|| (format!("\\text{{{text}}}"), count))
}

fn one(unit: &Unit, fence: Fence, out: &mut String, main: bool) {
    match &unit.node {
        Node::Sign(sign) => {
            // A radical without its bar is a sign of its own.
            let latex = match sign.class {
                Class::Root => "\\surd",
                // An accent over nothing.
                Class::Accent => "\u{fffd}",
                Class::Letter => greek(&sign.latex).unwrap_or(&sign.latex),
                _ => sign.latex.as_str(),
            };
            let spaced = main && matches!(sign.class, Class::Relation | Class::Binary);
            match fence {
                Fence::No => {
                    // The two signs of ":=" stand together.
                    if latex == "=" && out.ends_with(": ") {
                        out.pop();
                    } else if spaced {
                        space(out);
                    }
                    push(out, latex);
                    if spaced || (main && sign.class == Class::Punctuation) {
                        out.push(' ');
                    }
                }
                Fence::Alone => push(out, &sized(unit, latex)),
                Fence::Left => push(out, &format!("\\left{latex}")),
                Fence::Middle => push(out, &format!("\\middle{latex}")),
                Fence::Right => push(out, &format!("\\right{latex}")),
            }
        }
        Node::Name(text, alphabet) => {
            let part = match alphabet {
                // The command of this one takes the number behind it.
                Alphabet::Roman if text == "mod" => "\\operatorname{mod}".to_owned(),
                Alphabet::Roman if is_function(text) => format!("\\{text}"),
                Alphabet::Roman if main && text.len() > 1 => format!("\\operatorname{{{text}}}"),
                other => format!("{}{{{text}}}", command(*other).unwrap_or("\\mathrm")),
            };
            push(out, &part);
        }
        Node::Fraction(over, under, bar) => {
            let name = if *bar { "\\frac" } else { "\\binom" };
            push(out, &format!("{name}{}{}", braced(over), braced(under)));
        }
        Node::Root(degree, body) => {
            let mut inner = String::new();
            line(degree, &mut inner, false);
            let degree = match inner.is_empty() {
                true => String::new(),
                false => format!("[{}]", inner.trim()),
            };
            push(out, &format!("\\sqrt{degree}{}", braced(body)));
        }
        Node::Accent(name, body) => {
            let body = braced(body);
            let bare = match body.as_str() {
                "{i}" => "{\\imath}",
                "{j}" => "{\\jmath}",
                body => body,
            };
            push(out, &format!("{name}{bare}"));
        }
        Node::Over(body) => push(out, &format!("\\overline{}", braced(body))),
        Node::Under(body) => push(out, &format!("\\underline{}", braced(body))),
        Node::Brace(body, up) => {
            let name = if *up { "\\overbrace" } else { "\\underbrace" };
            push(out, &format!("{name}{}", braced(body)));
        }
        Node::Script {
            base,
            sub,
            sup,
            limits,
        } => {
            scripted(base.as_deref(), sub, sup, *limits, fence, out, main);
        }
        Node::Grid { open, close, rows } if open.is_empty() && close.is_empty() && !main => {
            let rows: Vec<String> = rows
                .iter()
                .flatten()
                .map(|cell| {
                    let mut inner = String::new();
                    line(cell, &mut inner, false);
                    inner.trim().to_owned()
                })
                .collect();
            push(out, &format!("\\substack{{{}}}", rows.join(" \\\\ ")));
        }
        Node::Grid { open, close, rows } => grid(open, close, rows, out),
    }
}

/// A bracket that is taller than its line without a partner.
fn sized(unit: &Unit, latex: &str) -> String {
    let high = unit.high() / unit.size;
    let size = match high {
        high if high < 1.3 => "\\big",
        high if high < 2.0 => "\\Big",
        high if high < 2.6 => "\\bigg",
        _ => "\\Bigg",
    };
    let side = match unit.class() {
        Class::Open => "l",
        Class::Close => "r",
        _ => "",
    };
    format!("{size}{side}{latex}")
}

fn scripted(
    base: Option<&Unit>,
    sub: &Row,
    sup: &Row,
    limits: bool,
    fence: Fence,
    out: &mut String,
    main: bool,
) {
    let Some(base) = base else {
        out.push_str("{}");
        return hang(sub, sup, out);
    };
    if limits {
        let mut inner = String::new();
        one(base, Fence::No, &mut inner, false);
        let inner = inner.trim();
        let large = match &base.node {
            Node::Sign(sign) => sign.class == Class::Large,
            Node::Name(text, _) => WITH_LIMITS.contains(&text.as_str()),
            Node::Brace(..) => true,
            _ => false,
        };
        let named = matches!(base.node, Node::Name(..)) && !large;
        if large {
            push(out, inner);
            return hang(sub, sup, out);
        }
        if named {
            let Node::Name(text, _) = &base.node else {
                return;
            };
            push(out, &format!("\\operatorname*{{{text}}}"));
            return hang(sub, sup, out);
        }
        let arrow = match inner {
            "\\rightarrow" | "\\longrightarrow" => Some("\\xrightarrow"),
            "\\leftarrow" | "\\longleftarrow" => Some("\\xleftarrow"),
            _ => None,
        };
        let relation = base.class() == Class::Relation && main;
        if relation {
            space(out);
        }
        if let Some(arrow) = arrow {
            // A bracket inside would end the option.
            let under = if sub.is_empty() {
                String::new()
            } else {
                format!("[{}]", braced(sub))
            };
            push(out, &format!("{arrow}{under}{}", braced(sup)));
        } else {
            let mut text = format!("{{{inner}}}");
            if !sup.is_empty() {
                text = format!("\\overset{}{text}", braced(sup));
            }
            if !sub.is_empty() {
                let whole = if sup.is_empty() {
                    text
                } else {
                    format!("{{{text}}}")
                };
                text = format!("\\underset{}{whole}", braced(sub));
            }
            push(out, &text);
        }
        if relation {
            out.push(' ');
        }
        return;
    }
    if let Node::Script { limits: false, .. } = &base.node {
        // The next index of a tensor, after the one before it.
        one(base, fence, out, false);
        out.push_str("{}");
        return hang(sub, sup, out);
    }
    let whole = matches!(
        base.node,
        Node::Fraction(..) | Node::Script { .. } | Node::Under(..)
    );
    if whole {
        out.push('{');
    }
    match plain_sign(base).and_then(shape) {
        Some(shape) => push(out, &format!("{shape}{{{}}}", base.latex())),
        None => one(base, fence, out, false),
    }
    if whole {
        out.push('}');
    }
    hang(sub, sup, out);
}

/// The scripts after their letter.
fn hang(sub: &Row, sup: &Row, out: &mut String) {
    let primes = sup
        .iter()
        .take_while(|unit| unit.latex() == "\\prime")
        .count();
    (0..primes).for_each(|_| out.push('\''));
    let index = if sub.is_empty() {
        String::new()
    } else {
        format!("_{}", script(sub))
    };
    // After a prime TeX takes the rest of the exponent only at once.
    if primes == 0 {
        out.push_str(&index);
    }
    if sup.len() > primes {
        let mut inner = String::new();
        line(&sup[primes..], &mut inner, false);
        let inner = inner.trim();
        let single = inner.len() == 1 && inner.as_bytes()[0].is_ascii_alphanumeric();
        out.push('^');
        match single {
            true => out.push_str(inner),
            false => out.push_str(&format!("{{{inner}}}")),
        }
    }
    if primes > 0 {
        out.push_str(&index);
    }
}

fn grid(open: &str, close: &str, rows: &[Vec<Row>], out: &mut String) {
    let wide = rows.iter().map(Vec::len).max().unwrap_or(0);
    let name = match (open, close) {
        ("(", ")") => Some("pmatrix"),
        ("[", "]") => Some("bmatrix"),
        ("|", "|") => Some("vmatrix"),
        ("\\|", "\\|") => Some("Vmatrix"),
        ("\\{", "\\}") => Some("Bmatrix"),
        ("\\{", "") if wide < 3 => Some("cases"),
        ("", "") => Some("matrix"),
        _ => None,
    };
    let cells = |row: &Vec<Row>| {
        let cells: Vec<String> = row
            .iter()
            .map(|cell| {
                let mut inner = String::new();
                line(cell, &mut inner, true);
                inner.trim().to_owned()
            })
            .collect();
        cells.join(" & ")
    };
    let rows: Vec<String> = rows.iter().map(cells).collect();
    let body = rows.join(" \\\\ ");
    let text = match name {
        Some(name) => format!("\\begin{{{name}}} {body} \\end{{{name}}}"),
        None => {
            let side = |bracket: &str| {
                if bracket.is_empty() {
                    ".".to_owned()
                } else {
                    bracket.to_owned()
                }
            };
            format!(
                "\\left{} \\begin{{matrix}} {body} \\end{{matrix}} \\right{}",
                side(open),
                side(close)
            )
        }
    };
    push(out, &text);
}

/// Whether more than four signs stand over each other, as the figures of a
/// drawing do. No formula has so many, and LaTeX sets what stands below several
/// times for each of them.
pub(super) fn is_pile(latex: &str) -> bool {
    // Of each open group, how many groups of a sign over another one begin
    // with it: two, one, or none.
    let mut open: Vec<u8> = Vec::new();
    let (mut deep, mut next) = (0, 0);
    let mut rest = latex;
    while let Some(letter) = rest.chars().next() {
        let mut length = letter.len_utf8();
        match letter {
            '\\' => {
                let name = rest[1..].len()
                    - rest[1..]
                        .trim_start_matches(|c: char| c.is_ascii_alphabetic())
                        .len();
                next = if matches!(&rest[1..1 + name], "overset" | "underset") {
                    2
                } else {
                    0
                };
                length = if name > 0 {
                    1 + name
                } else {
                    1 + rest[1..].chars().next().map_or(0, char::len_utf8)
                };
            }
            '{' => {
                deep += usize::from(next > 0);
                if deep > 4 {
                    return true;
                }
                open.push(next);
                next = 0;
            }
            '}' => {
                let last = open.pop().unwrap_or(0);
                deep -= usize::from(last > 0);
                next = last.saturating_sub(1);
            }
            _ => next = 0,
        }
        rest = &rest[length..];
    }
    false
}

#[cfg(test)]
mod tests {
    use super::is_pile;

    #[test]
    fn a_pile_of_signs_is_no_formula() {
        let mut pile = "1".to_owned();
        for count in 1..40 {
            pile = match count % 2 {
                0 => format!("\\overset{{1}}{{{pile}}}"),
                _ => format!("\\underset{{{pile}}}{{1}}"),
            };
            assert_eq!(is_pile(&pile), count > 4, "{pile}");
        }
        // Side by side they are none, nor are other groups.
        assert!(!is_pile(&"\\overset{a}{b}".repeat(50)));
        assert!(!is_pile(&("{".repeat(50) + "x" + &"}".repeat(50))));
        assert!(!is_pile(
            &("\\frac{1}{".repeat(20) + "\\overset{a}{b}{c}" + &"}".repeat(20))
        ));
        assert!(!is_pile("\\{\\overset\\} \\underset"));
    }
}
