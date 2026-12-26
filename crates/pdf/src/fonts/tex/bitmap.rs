//! TeX bitmap fonts that have too few widths to tell their encoding.
//! Compare the actual pixels with a plain letter of this very font. Do
//! not use the result to infer any other character of the encoding.
use super::super::outline_edges::LOOK;
use super::{HashMap, Object, PdfDocument, UnicodeNormalization, HIGH};
use crate::content::{parse_content_stream, Operator};
use crate::decoders::FlateDecoder;
use crate::unseen::scan::Scan;

const LIMIT: usize = 16 << 10;

struct Mask {
    // One bit per pixel, starting at the left edge, top row first.
    rows: Vec<u128>,
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
}

fn samples(dict: &HashMap<String, Object>, data: &[u8]) -> Option<(Vec<u128>, usize)> {
    let get = |a: &str, b: &str| dict.get(a).or_else(|| dict.get(b));
    if !get("IM", "ImageMask")?.as_bool()?
        || get("BPC", "BitsPerComponent").is_some_and(|v| v.as_integer() != Some(1))
        || get("DP", "DecodeParms").is_some()
    {
        return None;
    }
    let w = usize::try_from(get("W", "Width")?.as_integer()?).ok()?;
    let h = usize::try_from(get("H", "Height")?.as_integer()?).ok()?;
    if !(1..=128).contains(&w) || !(1..=128).contains(&h) {
        return None;
    }
    let black = match get("D", "Decode") {
        None => false,
        Some(d) => match d.as_array()?.as_slice() {
            [Object::Integer(1), Object::Integer(0)] => true,
            [Object::Integer(0), Object::Integer(1)] => false,
            _ => return None,
        },
    };
    let stride = w.div_ceil(8);
    let bytes = stride * h;
    let decoded;
    let pixels = match get("F", "Filter") {
        None if data.len() == bytes => data,
        Some(f) if matches!(f.as_name()?, "Fl" | "FlateDecode") => {
            decoded = FlateDecoder::image(data, bytes)?;
            &decoded
        }
        _ => return None,
    };
    let rows = pixels
        .chunks_exact(stride)
        .map(|line| {
            let mut row = 0;
            for x in 0..w {
                if (line[x / 8] & (128 >> (x % 8)) != 0) == black {
                    row |= 1u128 << x;
                }
            }
            row
        })
        .collect();
    Some((rows, w))
}

impl Mask {
    fn read(doc: &PdfDocument, proc: &Object) -> Option<Self> {
        doc.glyph_steps.take(LOOK)?;
        let Object::Stream { dict, data } = doc.load_object(proc.as_reference()?).ok()? else {
            return None;
        };
        if data.len() > LIMIT || dict.contains_key("DecodeParms") {
            return None;
        }
        let mut buffer;
        let bytes = match dict.get("Filter") {
            None => data.as_ref(),
            Some(f) if matches!(f.as_name()?, "FlateDecode" | "Fl") => {
                buffer = vec![0; LIMIT];
                let len = libdeflater::Decompressor::new()
                    .zlib_decompress(&data, &mut buffer)
                    .ok()?;
                &buffer[..len]
            }
            _ => return None,
        };
        doc.glyph_steps.take(bytes.len())?;
        let mut scan = Scan::new(bytes);
        if scan.next()?.0 != b"d1" {
            return None;
        }
        let ops = parse_content_stream(&bytes[scan.at..]).ok()?;
        let (cm, image) = match ops.as_slice() {
            [Operator::SaveState, cm, image, Operator::RestoreState] | [cm, image] => (cm, image),
            _ => return None,
        };
        let Operator::Cm { a, b, c, d, e, f } = *cm else {
            return None;
        };
        let Operator::InlineImage { dict, data } = image else {
            return None;
        };
        if b != 0.0
            || c != 0.0
            || a <= 0.0
            || d <= 0.0
            || ![a, d, e, f].into_iter().all(f32::is_finite)
        {
            return None;
        }
        let (mut rows, width) = samples(dict, data)?;
        doc.glyph_steps.take(rows.len() * width)?;
        let dx = a / width as f32;
        let dy = d / rows.len() as f32;
        let bottom = rows.iter().rposition(|r| *r != 0)? + 1;
        let y = f + dy * (rows.len() - bottom) as f32;
        rows.truncate(bottom);
        rows.drain(..rows.iter().position(|r| *r != 0)?);
        Some(Self {
            rows,
            x: e,
            y,
            dx,
            dy,
        })
    }

    /// Check each pixel of the base at its printed position, including
    /// side bearings. The mark must be separate and above the same ink.
    fn above(&self, base: &Self) -> Option<char> {
        let split = self.rows.len().checked_sub(base.rows.len())?;
        let (above, below) = self.rows.split_at(split);
        if *above.last()? != 0
            || base.rows.len() < 4
            || base.rows.contains(&0)
            || self.dx <= 0.0
            || self.dy <= 0.0
            || (self.dx - base.dx).abs() > self.dx * 0.001
            || (self.dy - base.dy).abs() > self.dy * 0.001
            || (self.y - base.y).abs() > self.dy * 0.1
        {
            return None;
        }
        let left = |rows: &[u128]| rows.iter().map(|r| r.trailing_zeros()).min();
        let l = left(below)?;
        let b = left(&base.rows)?;
        if l >= 128
            || (self.x + self.dx * l as f32 - base.x - base.dx * b as f32).abs() > self.dx * 0.1
            || !below.iter().zip(&base.rows).all(|(x, y)| x >> l == y >> b)
        {
            return None;
        }
        let body = below.iter().fold(0, |x, y| x | y);
        let ink = &above[..=above.iter().rposition(|r| *r != 0)?];
        let top = ink.iter().fold(0, |x, y| x | y);
        if body.count_ones() < 3
            || ink.len() * 3 > base.rows.len() * 2
            || top & body == 0
            || above.len() > base.rows.len()
        {
            return None;
        }
        accent(ink)
    }
}

// A single sloping stroke, a pair of dots or a peak. Dimensionless
// comparisons keep the same test at different printer resolutions.
fn accent(rows: &[u128]) -> Option<char> {
    if rows.len() < 2 || rows.contains(&0) {
        return None;
    }
    let runs = |bits: u128| (bits & !(bits << 1)).count_ones();
    let width = |bits: u128| 128 - bits.leading_zeros() - bits.trailing_zeros();
    let middle = |bits: u128| f32::from((2 * bits.trailing_zeros() + width(bits)) as u16) / 2.;
    let all = rows.iter().fold(0, |x, y| x | y);
    let top = rows[0];
    let foot = *rows.last()?;
    let lean = (middle(top) - middle(foot)) / rows.len() as f32;
    let single = |r: &u128| runs(*r) == 1;
    if runs(all) == 2 && lean.abs() < 0.3 && rows.iter().all(|r| runs(*r) == 2) {
        return Some('\u{308}');
    }
    if runs(all) != 1 {
        return None;
    }
    if rows.iter().all(single)
        && lean.abs() > 0.3
        && rows.windows(2).all(|r| {
            let step = middle(r[0]) - middle(r[1]);
            step * lean >= 0. && (r[0] | (r[0] << 1) | (r[0] >> 1)) & r[1] != 0
        })
    {
        return Some(if lean > 0. { '\u{301}' } else { '\u{300}' });
    }
    if single(&top)
        && runs(foot) == 2
        && lean.abs() < 0.3
        && width(foot) * 3 > width(top) * 4
        && rows
            .windows(2)
            .all(|r| width(r[0]) <= width(r[1]) && runs(r[0]) <= runs(r[1]))
    {
        return Some('\u{302}');
    }
    None
}

// In OT1, the accents can be separate glyphs. A known width
// pattern establishes the font. A small, raised picture with the
// right strokes establishes the mark. The existing text-position
// check decides whether and where the mark belongs on a letter.
pub(super) fn separate(
    doc: &PdfDocument,
    names: &HashMap<u8, String>,
    procedures: &HashMap<String, Object>,
    widths: &[f64; 256],
    text: &mut HashMap<u8, String>,
) {
    if doc.is_encrypted() {
        return;
    }
    for (code, mark, spacing) in [
        (18u8, '\u{300}', "`"),
        (19, '\u{301}', "´"),
        (94, '\u{302}', "ˆ"),
        (127, '\u{308}', "¨"),
    ] {
        let width = widths[usize::from(code)] as f32;
        if width <= 0. || text.contains_key(&code) {
            continue;
        }
        let Some(proc) = names.get(&code).and_then(|name| procedures.get(name)) else {
            continue;
        };
        let Some(mask) = Mask::read(doc, proc) else {
            continue;
        };
        if mask.y >= 0.5 * width
            && mask.y < 2. * width
            && mask.dy * mask.rows.len() as f32 <= width
            && accent(&mask.rows) == Some(mark)
        {
            text.insert(code, spacing.to_owned());
        }
    }
}

pub(super) fn extend(
    doc: &PdfDocument,
    names: &HashMap<u8, String>,
    procedures: &HashMap<String, Object>,
    widths: &[f64; 256],
    text: &mut HashMap<u8, String>,
) {
    if doc.is_encrypted() {
        return;
    }
    let read = |code| Mask::read(doc, procedures.get(names.get(&code)?)?);
    let mut bases = HashMap::new();
    for (code, c) in (128u8..=255).zip(HIGH.chars()) {
        let w = widths[usize::from(code)];
        if w <= 0. || text.contains_key(&code) {
            continue;
        }
        let mut nfd = c.nfd();
        let Some(base) = nfd.next().filter(char::is_ascii_alphabetic) else {
            continue;
        };
        let Some(mark @ ('\u{300}' | '\u{301}' | '\u{302}' | '\u{308}')) = nfd.next() else {
            continue;
        };
        if widths[base as usize] != w || nfd.next().is_some() {
            continue;
        }
        let Some(plain) = bases.entry(base).or_insert_with(|| read(base as u8)) else {
            continue;
        };
        if read(code).and_then(|mask| mask.above(plain)) == Some(mark) {
            text.insert(code, c.to_string());
        }
    }
}
