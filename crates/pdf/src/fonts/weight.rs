//! Whether the letters of a font are bold: by its name, by what its program
//! states, and by the letters themselves.
//!
//! The descriptor has /StemV too, but many writers only guess it: Ghostscript
//! gives 129 for Times-Roman, and in one file 252 for a regular font next to
//! 223 for a bold one. Of 40 fonts for which nothing else spoke, 34 were
//! regular. So it is not read.
use super::cff_encoding::parse_cff_weight;
use crate::layout::text_block::FontWeight;
use ttf_parser::{RawFace, Tag};

/// The bold faces of Computer Modern and of cm-super. A size follows: CMBX12.
const TEX: [&str; 12] = [
    "cmb", "cmbx", "cmbxsl", "cmbxti", "cmssbx", "cmmib", "cmbsy", "sfbi", "sfbl", "sfbx", "sfsx",
    "sfxc",
];

/// How far a Type 1 program is searched. /FontInfo stands at its beginning.
const HEADER: usize = 1 << 14;

/// The weight that a name states, in the words of the foundries.
pub(super) fn by_name(name: &str) -> Option<FontWeight> {
    let lower = name.to_lowercase();
    let has = |word: &str| lower.contains(word);
    if has("black") || has("heavy") {
        return Some(FontWeight::Black);
    }
    if has("extrabold") || has("ultrabold") {
        return Some(FontWeight::ExtraBold);
    }
    if has("semibold") || has("demibold") {
        return Some(FontWeight::SemiBold);
    }
    // URW calls the bold face of its Times NimbusRomNo9L-Medi. OCR-B is the
    // whole name of a regular face.
    let nimbus = has("nimbusrom") && has("-medi");
    let short = name.split('-').skip(1).any(short) && !has("ocr-b");
    if has("bold") || nimbus || short || tex(&lower) {
        return Some(FontWeight::Bold);
    }
    // A capital or a hyphen, unlike the middle of Academico.
    if (name.contains("Demi") || has("-demi")) && !has("demilight") {
        return Some(FontWeight::SemiBold);
    }
    if has("medium") {
        return Some(FontWeight::Medium);
    }
    if has("extralight") || has("ultralight") {
        return Some(FontWeight::ExtraLight);
    }
    if has("light") {
        return Some(FontWeight::Light);
    }
    has("thin").then_some(FontWeight::Thin)
}

/// The short forms after a hyphen: Bd, Blk and Hv, alone or before another one
/// (BdCn), B and Ultra, hundreds as in MuseoSans-700, and W6 to W9 of the
/// Japanese scale, where W6 is 600.
fn short(part: &str) -> bool {
    let heavy = ["Bd", "Blk", "Hv"].iter().any(|word| {
        part.strip_prefix(word)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_lowercase()))
    });
    let number = |rest: &[u8]| rest.first().is_none_or(|b| b.is_ascii_uppercase());
    match part.as_bytes() {
        b"B" | b"Ultra" | b"UltraItalic" | [b'W', b'6'..=b'9'] => true,
        [b'6'..=b'9', b'0', b'0', rest @ ..] => number(rest),
        _ => heavy,
    }
}

fn tex(lower: &str) -> bool {
    let face = lower.split_once('+').map_or(lower, |(_, face)| face);
    let family = face.trim_end_matches(|c: char| c.is_ascii_digit());
    family.len() < face.len() && TEX.contains(&family)
}

/// The strokes of bold letters are thicker than this part of the em. Of 2,400
/// fonts whose weight nothing stated, those that look regular have strokes of
/// up to 0.108 (Merriweather), and all but three that look bold 0.112 and more.
const BOLD: f32 = 0.11;

/// What a font program tells: the weight that it states, or else how thick it
/// draws its letters, if that can be measured.
pub(crate) type Told = Result<FontWeight, Option<f32>>;

pub(super) fn told(program: &[u8]) -> Told {
    by_program(program).ok_or_else(|| super::strokes::thickness(program))
}

/// The weight that the letters show, for a font of which nothing else speaks.
/// The discs and arrows of a symbol font have no weight.
pub(super) fn by_strokes(name: &str, thickness: f32) -> Option<FontWeight> {
    const SIGNS: [&str; 4] = ["symbol", "dings", "awesome", "icon"];
    let name = name.to_lowercase();
    if SIGNS.iter().any(|word| name.contains(word)) {
        return None;
    }
    (thickness > BOLD).then_some(FontWeight::Bold)
}

/// The weight that the program itself states. The bold mark of 'head' is no
/// proof: converters set it in regular fonts too.
fn by_program(program: &[u8]) -> Option<FontWeight> {
    // Type 1, as it is or in the segments of a PFB file.
    if matches!(program, [b'%', b'!', ..] | [0x80, 1, ..]) {
        let header = &program[..program.len().min(HEADER)];
        let at = memchr::memmem::find(header, b"/Weight")?;
        let word = header[at + 7..].trim_ascii_start().strip_prefix(b"(")?;
        let end = word.iter().position(|&b| b == b')')?;
        return by_name(&String::from_utf8_lossy(&word[..end]));
    }
    let face = RawFace::parse(program, 0).ok();
    let number = |table: &[u8; 4], at: usize| {
        let bytes = face?.table(Tag::from_bytes(table))?.get(at..at + 2)?;
        Some(u16::from_be_bytes([bytes[0], bytes[1]]))
    };
    // Old programs count from 1 to 9 instead, not all in the same way.
    let class = number(b"OS/2", 4).filter(|class| (100..=1000).contains(class));
    if let Some(class) = class {
        // Ghostscript writes 400 into every program that came without a class.
        // If the bold mark says otherwise, the two prove nothing.
        let marked = number(b"head", 44).is_some_and(|style| style & 1 != 0);
        let weight = FontWeight::from_pdf_value(class.into());
        return (class != 400 || !marked).then_some(weight);
    }
    by_name(&parse_cff_weight(program)?)
}
