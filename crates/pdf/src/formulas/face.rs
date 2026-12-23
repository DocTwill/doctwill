//! The fonts of a page: what their glyphs mean, and how far their ink reaches.
use super::signs::{
    character, digit, family, mathematical, named, numbered, own, Alphabet, Class, Sign,
};
use super::type1::Type1;
use crate::fonts::FontInfo;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

pub(super) struct Face {
    pub font: Arc<FontInfo>,
    /// The set of names in the table of signs, for a font that only formulas use.
    pub set: Option<&'static str>,
    pub alphabet: Alphabet,
    program: Option<Type1>,
    forms: RefCell<HashMap<(u16, usize), Rc<Form>>>,
}

/// A glyph of a font.
pub(super) struct Form {
    pub sign: Option<Sign>,
    /// The name that the font gives it.
    pub name: String,
    /// The characters that the font gives for it.
    pub text: String,
    /// Whether only formulas have it: by its font, or by itself.
    pub math: bool,
    /// Left, bottom, right and top of its ink at size one. `None` without ink.
    pub ink: Option<[f32; 4]>,
}

/// The name of a font without its size and the words for an upright text.
fn plain(name: &str) -> String {
    // "StandardSymL-Slant_167" is the font StandardSymL, slanted.
    let name = ["-slant_", "-extend_"]
        .iter()
        .fold(name, |name, mark| name.split(mark).next().unwrap_or(name));
    let ends = ["-regular", "-roman", "-book", "-normal"];
    let name = ends
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .unwrap_or(name);
    name.chars().filter(char::is_ascii_lowercase).collect()
}

/// The name of a font without the mark of a part of it: ABCDEF+.
fn own_name(base: &str) -> &str {
    match base.split_once('+') {
        Some((mark, rest)) if mark.len() == 6 => rest,
        _ => base,
    }
}

/// The font of formulas with this name.
pub(super) fn family_of(base: &str) -> Option<&'static str> {
    family(&plain(&own_name(base).to_ascii_lowercase())).map(|(name, _)| name)
}

impl Face {
    pub fn new(font: Arc<FontInfo>) -> Self {
        let name = own_name(&font.base_font).to_ascii_lowercase();
        let family = family(&plain(&name));
        let has = |parts: &[&str]| parts.iter().any(|part| name.contains(part));
        // "Medi" is the bold of the fonts of URW.
        let medi = name.contains("medi") && !name.contains("medium");
        let bold = medi || has(&["bold", "cmbx", "cmb10", "black", "heavy", "sfbx", "-bd"]);
        let program = font.embedded_font_data.as_deref();
        let program = program.filter(|data| data.starts_with(b"%!") || data.starts_with(b"\x80"));
        let program = program.and_then(|data| Type1::read(data));
        // A name need not say it: the file and the font itself do (ISO 32000-1, table 123).
        let told = font.flags.is_some_and(|flags| flags & 64 != 0)
            || program.as_ref().is_some_and(|font| font.slanted);
        let slanted = told
            || has(&[
                "ital", "obli", "cmti", "cmsl", "sfti", "sfsl", "slant", "-it",
            ]);
        let alphabet = match family {
            Some((_, family)) if bold && family.alphabet == Alphabet::Italic => {
                Alphabet::BoldItalic
            }
            Some((_, family)) => family.alphabet,
            None if has(&["cmtt", "sftt", "mono", "courier", "typewriter"]) => Alphabet::Mono,
            None if has(&["cmss", "sfss", "sans", "helvetica", "arial"]) => Alphabet::Sans,
            None if bold && slanted => Alphabet::TextBoldItalic,
            None if bold => Alphabet::Bold,
            None if slanted => Alphabet::TextItalic,
            None => Alphabet::Roman,
        };
        Self {
            set: family.map(|(name, _)| name),
            alphabet,
            program,
            forms: RefCell::default(),
            font,
        }
    }

    pub fn form(&self, code: u16, length: usize) -> Rc<Form> {
        if let Some(known) = self.forms.borrow().get(&(code, length)) {
            return Rc::clone(known);
        }
        let form = Rc::new(self.read(code, length));
        let mut forms = self.forms.borrow_mut();
        forms.insert((code, length), Rc::clone(&form));
        form
    }

    fn read(&self, code: u16, length: usize) -> Form {
        let simple = self.font.subtype != "Type0";
        let byte = u8::try_from(code).ok().filter(|_| simple);
        let own = byte.and_then(|byte| self.font.diff_glyph_names.get(&byte).cloned());
        let own = own.or_else(|| {
            let names = &self.program.as_ref()?.names;
            names.get(&byte?).cloned()
        });
        let glyph = byte.and_then(|byte| self.font.glyph_of(byte));
        let own = own.or_else(|| self.font.embedded_glyph_name(glyph?).map(str::to_owned));
        let text = self.font.text_for_width(code.into(), length);
        let name = own.unwrap_or_default();
        let ink = match &self.program {
            Some(program) => program.ink(&name).map(Ok).unwrap_or(Err(())),
            None => glyph.ok_or(()).and_then(|glyph| self.outline(glyph)),
        };
        let blank = text.as_deref().is_some_and(|t| t.trim().is_empty()) && name != "minus";
        let single = text.as_deref().and_then(|text| {
            let mut letters = text.chars();
            letters.next().filter(|_| letters.next().is_none())
        });
        let special = numbered(&name).or(single).and_then(mathematical);
        let math = self.set.is_some() || special.is_some();
        let sign = match blank {
            true => None,
            false => self.sign(&name, text.as_deref(), special),
        };
        let ink = match (ink, &sign) {
            (Ok(ink), _) => Some(ink),
            (Err(()), Some(sign)) => Some(usual(sign, self.width(byte))),
            (Err(()), None) => None,
        };
        Form {
            sign,
            name,
            text: text.clone().unwrap_or_default(),
            math,
            ink,
        }
    }

    fn width(&self, byte: Option<u8>) -> f32 {
        let widths = byte.map(|byte| self.font.get_byte_to_width_table()[byte as usize]);
        widths.unwrap_or(500.0) * self.font.font_matrix_a
    }

    /// The extent of an outline in a TrueType or CFF program.
    fn outline(&self, glyph: u16) -> Result<[f32; 4], ()> {
        let data = self.font.embedded_font_data.as_deref().ok_or(())?;
        let face = ttf_parser::Face::parse(data, 0).map_err(|_| ())?;
        let unit = 1.0 / f32::from(face.units_per_em().max(1));
        let found = face
            .glyph_bounding_box(ttf_parser::GlyphId(glyph))
            .ok_or(())?;
        Ok([found.x_min, found.y_min, found.x_max, found.y_max].map(|v| f32::from(v) * unit))
    }

    fn sign(&self, name: &str, text: Option<&str>, special: Option<Sign>) -> Option<Sign> {
        let alphabet = self.alphabet;
        let sign = |class, latex: String| {
            Some(Sign {
                latex,
                class,
                alphabet,
            })
        };
        let told = |(class, latex, own): (Class, &str, Option<Alphabet>)| Sign {
            latex: latex.to_owned(),
            class,
            alphabet: own.unwrap_or(alphabet),
        };
        let set = self.set.unwrap_or("cmr");
        if let Some(found) = own(set, name) {
            return found.map(told);
        }
        let mut letters = name.chars();
        if let (Some(letter), None) = (letters.next(), letters.next()) {
            if letter.is_ascii_alphabetic() {
                return sign(Class::Letter, letter.to_string());
            }
        }
        if matches!(name, "ff" | "fi" | "fl" | "ffi" | "ffl") {
            return sign(Class::Letter, name.to_owned());
        }
        if let Some(digit) = digit(name) {
            return sign(Class::Digit, digit.to_string());
        }
        // Some fonts have a sign in several shapes: "summation.display".
        let base = name.split('.').next().unwrap_or(name);
        if let Some(found) = named(set, name).or_else(|| named(set, base)) {
            return found.map(told);
        }
        if special.is_some() {
            return special;
        }
        if let Some(c) = numbered(name) {
            let (class, latex) = character(c)?;
            return sign(class, latex);
        }
        let text = text?;
        let mut letters = text.chars();
        match (letters.next(), letters.next()) {
            (Some(c), None) => {
                let (class, latex) = character(c)?;
                sign(class, latex)
            }
            // Joined letters, as in the word "sufficient".
            _ if text.chars().all(char::is_alphabetic) => sign(Class::Letter, text.to_owned()),
            _ => None,
        }
    }
}

/// The ink of a sign whose outline the file does not give: as in most fonts.
fn usual(sign: &Sign, width: f32) -> [f32; 4] {
    let first = sign.latex.chars().next().unwrap_or('x');
    let (low, high) = match first {
        'g' | 'p' | 'q' | 'y' => (-0.2, 0.44),
        'j' => (-0.2, 0.66),
        'a' | 'c' | 'e' | 'm' | 'n' | 'o' | 'r' | 's' | 'u' | 'v' | 'w' | 'x' | 'z' => (0.0, 0.44),
        't' => (0.0, 0.6),
        '(' | ')' | '[' | ']' => (-0.22, 0.72),
        ',' | ';' => (-0.15, 0.1),
        '.' => (0.0, 0.1),
        '-' => (0.2, 0.3),
        '=' => (0.12, 0.4),
        '+' => (0.0, 0.5),
        _ => (0.0, 0.68),
    };
    [0.05 * width, low, 0.95 * width, high]
}
