//! Formulas of a page as LaTeX, by rules.
//!
//! A PDF file holds a formula as glyphs at places. The fonts tell what each
//! sign is (`signs`, `face`), the places tell how they belong together
//! (`tree`), and the text around tells where a formula begins (`zones`).
use crate::document::PdfDocument;
pub use check::Doubt;
use signs::{Alphabet, Class};
use tree::{Node, Piece, Place, Unit};
use walk::{join, Box4, Page};
use zones::{Seen, Zone};

mod check;
mod display;
mod face;
mod latex;
mod near;
mod signs;
pub(crate) use signs::{mathabx, plain_sign};
mod tree;
mod type1;
mod walk;
mod zones;

/// A formula of a page.
#[derive(Clone, Debug)]
pub struct Formula {
    pub latex: String,
    /// Whether it stands on lines of its own.
    pub display: bool,
    /// The number of an equation, without its brackets.
    pub number: Option<String>,
    /// Left, bottom, right and top on the page.
    pub area: [f32; 4],
    /// Where its glyphs stand, for a comparison with other readers.
    pub places: Vec<[f32; 2]>,
    /// The characters of its glyphs as the fonts give them, in no order.
    pub signs: String,
    /// What speaks against this reading.
    pub doubts: Vec<Doubt>,
}

impl Formula {
    /// Whether nothing speaks against this reading. Of the formulas of papers
    /// that nobody had looked at, at least 95 of 100 such ones are right.
    pub fn is_sure(&self) -> bool {
        self.doubts.iter().all(|doubt| doubt.is_small())
    }
}

/// A part of a page.
#[derive(Clone, Debug)]
pub enum Part {
    /// Characters in the order in which they are read.
    Text(String),
    /// The characters of signs that belong together, in no order.
    Signs(String),
    Formula(Formula),
}

impl PdfDocument {
    /// The formulas of a page, in the order in which they were found.
    pub fn formulas(&self, page: usize) -> Vec<Formula> {
        let parts = self.formulas_in_text(page).into_iter();
        let formulas = parts.filter_map(|part| match part {
            Part::Formula(formula) => Some(formula),
            _ => None,
        });
        formulas.collect()
    }

    /// The formulas of a page and the text around them. Empty if it has none.
    pub fn formulas_in_text(&self, page: usize) -> Vec<Part> {
        let Some(mut page) = self.formula_glyphs(page) else {
            return Vec::new();
        };
        let (zones, seen) = zones::zones(&page);
        if zones.is_empty() {
            return Vec::new();
        }
        let slanted = |alphabet: Alphabet| {
            let glyphs = zones.iter().flat_map(|zone| &zone.glyphs);
            let signs = glyphs.filter_map(|&at| page.glyphs[at].form.sign.as_ref());
            let signs =
                signs.filter(|sign| sign.alphabet == alphabet && !sign.latex.starts_with('\\'));
            signs.filter(|sign| sign.class == Class::Letter).count()
        };
        let letters = slanted(Alphabet::Italic) > slanted(Alphabet::TextItalic);
        page.letters = letters;
        let mut parts = Vec::new();
        for seen in seen {
            match seen {
                Seen::Glyph(at) => {
                    let text = &page.glyphs[at].form.text;
                    match parts.last_mut() {
                        Some(Part::Text(last)) => last.push_str(text),
                        _ => parts.push(Part::Text(text.clone())),
                    }
                }
                Seen::Zone(at) => {
                    // A formula that goes on in the next line is one formula.
                    let rest = zones[at..].iter().take_while(|zone| zone.goes_on).count();
                    let chain = &zones[at..(at + rest + 1).min(zones.len())];
                    parts.push(match formula(&page, chain) {
                        Some(formula) => Part::Formula(formula),
                        None => Part::Signs(signs(&page, chain)),
                    });
                }
            }
        }
        parts
    }
}

/// The characters of some zones.
fn signs(page: &Page, zones: &[Zone]) -> String {
    let glyphs = zones
        .iter()
        .flat_map(|zone| zone.glyphs.iter().chain(&zone.number));
    glyphs
        .map(|&at| page.glyphs[at].form.text.as_str())
        .collect()
}

fn piece(name: &str) -> Piece {
    match name {
        "vextendsingle" | "vextenddouble" | "arrowvertex" | "arrowvertexdbl" | "braceex" => {
            Piece::Part
        }
        "radicalvertex" => Piece::Part,
        _ if name.ends_with("tp") => Piece::Top,
        _ if name.ends_with("bt") => Piece::Bottom,
        _ if name.ends_with("mid") => Piece::Middle,
        _ if name.ends_with("ex") => Piece::Part,
        _ => Piece::Whole,
    }
}

/// The signs of a formula, or `None` if one of them is not known.
fn units(page: &Page, glyphs: &[usize]) -> Option<Vec<Unit>> {
    let units = glyphs.iter().map(|&at| {
        let glyph = &page.glyphs[at];
        let mut sign = zones::sign(glyph)?.clone();
        if page.letters && sign.alphabet == Alphabet::TextItalic {
            sign.alphabet = Alphabet::Word;
        }
        let set = page.faces[glyph.face].set;
        let extension = set.is_some_and(zones::is_extension);
        let high = glyph.ink[3] - glyph.ink[1];
        let centred = extension && sign.class != Class::Accent;
        let tall = high > 1.25 * glyph.size
            && matches!(sign.class, Class::Open | Class::Close | Class::Large);
        let place = match centred || tall {
            true => Place::Axis((glyph.ink[1] + glyph.ink[3]) / 2.0),
            false => Place::Base(glyph.y),
        };
        Some(Unit {
            node: Node::Sign(sign),
            ink: glyph.ink,
            x: glyph.x,
            end: glyph.end,
            place,
            size: glyph.size,
            piece: if extension {
                piece(&glyph.form.name)
            } else {
                Piece::Whole
            },
        })
    });
    units.collect()
}

fn formula(page: &Page, zones: &[Zone]) -> Option<Formula> {
    let first = zones.first()?;
    let (mut latex, mut area) = (String::new(), None::<Box4>);
    let mut mere = !first.display;
    let mut count = 0;
    let mut doubts = Vec::new();
    for zone in zones {
        let found = units(page, &zone.glyphs)?;
        let rules: Vec<_> = zone.rules.iter().map(|&at| page.rules[at]).collect();
        let ink = found
            .iter()
            .map(|unit| unit.ink)
            .chain(rules.iter().copied());
        area = ink.chain(area).reduce(join);
        mere &= plain(&found) && rules.is_empty();
        count += found.len();
        let (tree, bars) = tree::parse(found, rules);
        let check = check::check(&tree, first.display);
        doubts.extend(check.found);
        if check.bars < bars {
            doubts.push(Doubt::Bar);
        }
        if zone.left {
            doubts.push(Doubt::Left);
        }
        if zone.touches {
            doubts.push(Doubt::Touches);
        }
        let part = latex::write(&tree)?;
        latex = match latex.is_empty() {
            true => part,
            false => format!("{latex} {part}"),
        };
    }
    if latex.is_empty() || count < 2 || (mere && count < 3) || latex::is_pile(&latex) {
        return None;
    }
    let glyphs = zones.iter().flat_map(|zone| &zone.glyphs);
    // What stands in the font of a typewriter from end to end is code.
    if glyphs
        .clone()
        .all(|&at| page.faces[page.glyphs[at].face].alphabet == Alphabet::Mono)
    {
        return None;
    }
    let places = glyphs
        .map(|&at| [page.glyphs[at].x, page.glyphs[at].y])
        .collect();
    let number = first
        .number
        .iter()
        .filter_map(|&at| zones::sign(&page.glyphs[at]));
    let number: String = number.map(|sign| sign.latex.as_str()).collect();
    let number = number.trim_matches(['(', ')']).to_owned();
    if zones.len() > 1 {
        doubts.push(Doubt::GoesOn);
    }
    doubts.sort_unstable();
    doubts.dedup();
    Some(Formula {
        latex,
        display: first.display,
        number: (!number.is_empty()).then_some(number),
        area: area?,
        places,
        signs: signs(page, zones),
        doubts,
    })
}

/// A mere letter, sign or number is no formula.
fn plain(units: &[Unit]) -> bool {
    let digits = units
        .iter()
        .all(|unit| unit.class() == Class::Digit || matches!(unit.latex(), "." | ","));
    units.len() < 2 || digits
}
