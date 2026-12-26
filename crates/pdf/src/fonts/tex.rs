//! Encoding evidence for TeX Type 3 fonts with numbered CharProcs.
//! Slots from the TeX OT1 and Cork vectors (TeX Live 7t.enc and ec.enc).
use crate::{document::PdfDocument, object::Object};
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

mod bitmap;

// Read the original array. Layout tolerates missing numbers and rounds
// widths to f32, either of which could manufacture an exact match here.
fn advances(
    doc: &PdfDocument,
    dict: &HashMap<String, Object>,
    slots: &[bool; 256],
) -> Option<[f64; 256]> {
    let first = u8::try_from(dict.get("FirstChar")?.as_integer()?).ok()?;
    let last = u8::try_from(dict.get("LastChar")?.as_integer()?).ok()?;
    let array = dict.get("Widths")?;
    let resolved = array.as_reference().and_then(|id| doc.load_object(id).ok());
    let widths = resolved.as_ref().unwrap_or(array).as_array()?;
    if widths.len() != usize::from(last.checked_sub(first)?) + 1 {
        return None;
    }
    let mut result = [0.0; 256];
    for (slot, value) in (first..=last).zip(widths) {
        let w = value
            .as_real()
            .or_else(|| value.as_integer().map(|n| n as f64))?;
        if !w.is_finite() || w < 0.0 {
            return None;
        }
        if slots[usize::from(slot)] {
            result[usize::from(slot)] = w;
        }
    }
    Some(result)
}

const HIGH: &str = concat!(
    "ĂĄĆČĎĚĘĞĹĽŁŃŇŊŐŔŘŚŠŞŤŢŰŮŸŹŽŻĲİđ§",
    "ăąćčďěęğĺľłńňŋőŕřśšşťţűůÿźžżĳ¡¿£",
    "ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖŒØÙÚÛÜÝÞẞ",
    "àáâãäåæçèéêëìíîïðñòóôõöœøùúûüýþß",
);

fn accent_base(c: char) -> Option<usize> {
    // In EC the overhanging caron and the two dots on narrow i can
    // enlarge the advance. They provide no evidence in either direction.
    if matches!(c, 'ď' | 'ľ' | 'ï') {
        return None;
    }
    let base = c.nfd().next()?;
    base.is_ascii_alphabetic().then_some(base as usize)
}

/// Modified by DocTwill: what the widths of a font tell about its slots above 127.
#[derive(Clone, Copy, PartialEq)]
enum High {
    Unknown,
    /// The letters that Latin-1, Latin-2 and Cork have in the same slots.
    Shared,
    /// Those that Cork has in the same slots as QX and TeXnANSI.
    Western,
    Cork,
}

const SHARED: &str = "ÁÂÄÇÉËÍÎÓÔÖÚÜÝáâäçéëíîóôöúüý";

// A width coincidence is common even in unrelated scripts. Require
// more than one width, a base with different marks, and evidence against
// the other eight-bit alphabets in this font, including in small subsets.
// Modified by DocTwill: a page in German or French has a few letters with
// accents only. If the seven-bit half is Latin, one letter whose width no
// other alphabet has in its slot proves the letters that Latin encodings share.
fn high_letters(w: &[f64; 256]) -> High {
    let at = |c: u8| w[usize::from(c)];
    // In LGR these two are iota and lambda.
    let is_latin = at(b'i') > 0.0
        && at(b'i') == at(b'l')
        && at(b'n') > at(b'i')
        && (at(b'm') == 0.0 || at(b'm') > at(b'n'));
    let mut first_width = None;
    let mut distinct = false;
    let mut bases = [false; 128];
    let mut repeated = false;
    let mut excludes_lgr = false;
    let mut excludes_t5 = false;
    // In T2 the soft sign stands at FC. It is narrower than the letters at E4 and F6.
    let mut excludes_t2 = [0xe4, 0xf6]
        .iter()
        .any(|&c| at(c) > 0.0 && at(0xfc) > at(c));
    let mut shared = false;
    // Only Cork has such letters below C0.
    let mut own = Vec::new();
    for (slot, c) in (128..).zip(HIGH.chars()) {
        let Some(base) = accent_base(c) else { continue };
        if w[slot] == 0.0 || w[base] == 0.0 {
            continue;
        }
        if w[slot] != w[base] {
            return High::Unknown;
        }
        distinct |= *first_width.get_or_insert(w[base]) != w[base];
        repeated |= bases[base];
        bases[base] = true;
        shared |= SHARED.contains(c);
        if slot < 0xc0 {
            own.push(w[base]);
        }

        // In LGR these are forms of iota, epsilon, omicron or
        // upsilon. Lowercase e accents alone also match Greek epsilon.
        let differs = |b: u8| w[usize::from(b)] > 0.0 && w[usize::from(b)] != w[base];
        excludes_lgr |= match slot {
            0xc8..=0xcb => differs(b'i'),
            0xe0..=0xe3 => differs(b'e'),
            0xe4..=0xe5 | 0xec..=0xee => differs(b'o'),
            0xf4..=0xf6 => differs(b'u'),
            _ => false,
        };
        // The corresponding T5 slots build accents on i, o and u, and below C0 on a and e.
        excludes_t5 |= match slot {
            0x80..=0x90 => differs(b'A'),
            0x91..=0x9b => differs(b'E'),
            0xa0..=0xb0 => differs(b'a'),
            0xb1..=0xbb => differs(b'e'),
            0xc0 => differs(b'I'),
            0xe0 => differs(b'i'),
            0xc1..=0xcb => differs(b'O'),
            0xe1..=0xeb => differs(b'o'),
            0xd2..=0xd6 => differs(b'U'),
            0xf2..=0xf6 => differs(b'u'),
            _ => false,
        };
        // All three T2 vectors put the Cyrillic И through П here.
        // In particular the И/Й pair alone can repeat a single width.
        excludes_t2 |= match slot {
            0xc8..=0xcb => differs(b'N'),
            0xe8..=0xeb => differs(b'n'),
            0xcc..=0xcf => differs(b'M'),
            0xec..=0xee => differs(b'm'),
            _ => false,
        };
    }
    let is_own = own.len() > 2 && own.iter().any(|width| *width != own[0]);
    if is_latin && is_own && excludes_t5 {
        High::Cork
    } else if distinct && repeated && excludes_lgr && excludes_t5 && excludes_t2 {
        High::Western
    } else if is_latin && shared && excludes_t5 && excludes_t2 {
        High::Shared
    } else {
        High::Unknown
    }
}

fn extend_cork(w: &[f64; 256], text: &mut HashMap<u8, String>) {
    let high = high_letters(w);
    if high == High::Unknown {
        return;
    }
    // QX and TeXnANSI share many accented positions but have ø and Æ
    // where Cork has fi and fl, and dotless i/j where Cork has quotes.
    // Modified by DocTwill: they have œ, wider than two f, where Cork has ff, and
    // ÿ where it has ß. Latin-2 has a dot there, as narrow as an i.
    let [f, i, y] = b"fiy".map(|b| w[usize::from(b)]);
    let cork = high == High::Cork
        || (w[28] > 0.0 && w[28] == w[29])
        || (w[30] > 0.0 && w[30] == w[31])
        || (w[16] > 0.0 && w[16] == w[17] && i > 0.0 && w[16] != i)
        || (f > 0.0 && w[27] > f && w[27] <= 2.0 * f)
        || (i > 0.0 && w[255] > i && y > 0.0 && w[255] != y);
    for (code, c) in (128u8..=255).zip(HIGH.chars()) {
        // LaTeX uses slot D0 for both capital eth and D with stroke.
        if w[usize::from(code)] == 0.0 || code == 0xd0 {
            continue;
        }
        let has_base = accent_base(c).is_some_and(|b| w[b] > 0.0);
        let is_common = code >= 192 && has_base && (high == High::Western || SHARED.contains(c));
        if cork || is_common {
            let value = if code == 223 {
                "SS".to_owned()
            } else {
                c.to_string()
            };
            text.insert(code, value);
        }
    }
    if !cork {
        return;
    }
    // Slot 23 is a nonprinting compound-word mark, and 24 is a
    // fragment used for per mille. Neither is a standalone letter.
    const LOW: &str = "`´ˆ˜¨˝˚ˇ˘¯˙¸˛‚‹›“”„«»–—";
    for (code, c) in (0u8..).zip(LOW.chars()) {
        if w[usize::from(code)] > 0.0 {
            text.insert(code, c.to_string());
        }
    }
    for (code, s) in (25u8..).zip(["ı", "ȷ", "ff", "fi", "fl", "ffi", "ffl"]) {
        if w[usize::from(code)] > 0.0 {
            text.insert(code, s.to_owned());
        }
    }
    // The other printable slots are already in the common TeX table.
    for &code in b"\"$<>\\^_{|}~\x7f" {
        if w[usize::from(code)] > 0.0 {
            let c = if code == 127 { '-' } else { char::from(code) };
            text.insert(code, c.to_string());
        }
    }
}

pub(super) fn extend(
    doc: &PdfDocument,
    dict: &HashMap<String, Object>,
    slots: &[bool; 256],
    names: &HashMap<u8, String>,
    procedures: &HashMap<String, Object>,
    dvips: bool,
    text: &mut HashMap<u8, String>,
) {
    let Some(w) = advances(doc, dict, slots) else {
        return;
    };
    if slots[128..].contains(&true) {
        if !dvips {
            extend_cork(&w, text);
        }
        bitmap::extend(doc, names, procedures, &w, text);
    } else if identifies_ot1(&w) {
        // OT1 27..31 are letters. A subset containing them also needs
        // the proven ligatures, which the shared-slot fallback omits.
        for (start, values) in [
            (11u8, &["ff", "fi", "fl", "ffi", "ffl", "ı"][..]),
            (25, &["ß", "æ", "œ", "ø", "Æ", "Œ", "Ø"][..]),
            (34, &["”"][..]),
            (92, &["“"][..]),
            (123, &["–", "—"][..]),
        ] {
            for (code, &value) in (start..).zip(values) {
                if w[usize::from(code)] > 0.0 {
                    text.insert(code, value.to_owned());
                }
            }
        }
        bitmap::separate(doc, names, procedures, &w, text);
        // Slot 36 can be either dollar or sterling in OT1.
    }
}

// TeX stores advances as multiples of 2^-20 em. A bitmap writer can
// round again, to a whole pixel or a decimal fraction. Each advance in
// a sum contributes at most half a unit of each rounding.
fn rounding(widths: &[f64], em: f64) -> f64 {
    let places = widths
        .iter()
        .filter(|w| w.fract() != 0.0)
        .map(|w| w.to_string().split_once('.').map_or(0, |(_, d)| d.len()))
        .max()
        .unwrap_or(0);
    (10_f64.powi(-(places as i32)) + em / f64::from(1 << 20)) / 2.0
}

fn identifies_ot1(w: &[f64; 256]) -> bool {
    // In proportional Computer Modern and Concrete the two-letter
    // ligatures extend f, and a second leading f adds the advance
    // ff - f. Cork has cedilla, ogonek and quotes at these positions.
    let [f, i, l, o] = b"filo".map(|b| w[usize::from(b)]);
    let [ff, fi, fl, ffi, ffl] = [w[11], w[12], w[13], w[14], w[15]];
    if f == 0.0
        || i == 0.0
        || o == 0.0
        || fi <= f.max(i).max(l)
        || fl < fi
        || ff <= fl
        || (ffi == 0.0 && ffl == 0.0)
    {
        return false;
    }
    // Uprights have equal fi/fl and ffi/ffl. In the italic design
    // fi is narrower, and ffi starts from the mean advance of fi and fl.
    if (l > 0.0 && (i < l || (i == l) != (fi == fl)))
        || (ffi > 0.0 && ffl > 0.0 && (ffi > ffl || (ffi == ffl) != (fi == fl)))
    {
        return false;
    }
    let em = 2.0 * o;
    let error = rounding(&[f, ff, fi, fl, ffi, ffl, o, w[124]], em);
    let extra = ff - f;
    if ff > 2.0 * f + 3.0 * error
        || (ffi > 0.0 && (ffi <= ff || (ffi - (fi + fl) / 2.0 - extra).abs() > 4.0 * error))
        || (ffl > 0.0 && (ffl <= ff || (ffl - fl - extra).abs() > 4.0 * error))
    {
        return false;
    }
    // Check all available companions. In these designs o occupies
    // one en. Typewriter and TeXnANSI may put a brace and bar at 123/124.
    (w[123] == 0.0 || w[123] == o)
        && (w[124] == 0.0 || (w[124] - em).abs() <= 3.0 * error)
        && (w[34] == 0.0 || w[92] == 0.0 || w[34] == w[92])
        && (w[16] == 0.0 || w[16] == i)
        && (w[28] == 0.0 || w[28] == o)
}

/// The slot whose character is the name of a glyph.
pub(super) fn slot_of(name: &str) -> Option<u8> {
    match name.as_bytes() {
        [slot] => Some(*slot),
        [b'#', _, _] => u8::from_str_radix(name.get(1..)?, 16).ok(),
        _ => None,
    }
}

/// The sign that TeX's letters for formulas have in a slot, besides the letters themselves.
fn formula_sign(slot: u8) -> Option<char> {
    const GREEK: &str = "ΓΔΘΛΞΠΣΥΦΨΩαβγδϵζηθικλμνξπρστυϕχψωεϑϖϱςφ";
    match slot {
        ..=0x27 => GREEK.chars().nth(slot.into()),
        b'0'..=b'9' | b'<' | b'>' => Some(slot.into()),
        b':' => Some('.'),
        b';' => Some(','),
        b'=' => Some('/'),
        b'?' => Some('⋆'),
        b'@' => Some('∂'),
        b'`' => Some('ℓ'),
        _ => None,
    }
}

/// Modified by DocTwill: the signs of a bitmap font whose glyphs are named by the character of
/// their slot, /a and /3 and /, as old versions of dvips do. Distiller writes /#0C for a control
/// character. The letters are names of glyphs as well, and only the others need this.
pub(super) fn signs_by_name(
    names: &HashMap<u8, String>,
    width: impl Fn(u8) -> Option<f32>,
    is_of_formulas: bool,
) -> HashMap<u8, String> {
    let slots: HashMap<u8, u8> = names
        .iter()
        .filter_map(|(code, name)| Some((*code, slot_of(name)?)))
        .collect();
    let letters = || slots.iter().filter(|(_, slot)| slot.is_ascii_alphabetic());
    // Numbers of glyphs, also those with the letters A to F, do not stand at their own codes.
    if letters().any(|(code, slot)| code != slot) {
        return HashMap::new();
    }
    // Distiller moves some signs to the first codes, but no letters.
    let has_letters = letters().count() > 1;
    // The letters of formulas have other signs in these places, and no digits.
    let has = |c: u8| slots.values().any(|slot| *slot == c);
    let is_text = (b'0'..=b'9').any(has) || b",-.()".iter().filter(|c| has(**c)).count() > 1;
    // A joined letter is nearly as wide as its letters side by side. A cedilla, which another
    // encoding has there, is not, and neither is an arrow of a typewriter.
    const JOINED: [&str; 5] = ["ff", "fi", "fl", "ffi", "ffl"];
    let joined = |code: u8, slot: u8| {
        let text = JOINED.get(usize::from(slot.checked_sub(11)?))?;
        let letters: Option<Vec<f32>> = text.bytes().map(&width).collect();
        let share = width(code)? / letters?.iter().sum::<f32>();
        (0.85..=1.06).contains(&share).then_some(*text)
    };
    let has_joined = slots
        .iter()
        .any(|(code, slot)| joined(*code, *slot).is_some());
    let text = |code: u8, slot: u8| match slot {
        _ if is_of_formulas => formula_sign(slot).map(String::from),
        b'0'..=b'9' => Some(char::from(slot).to_string()),
        _ if !is_text => None,
        b'!'
        | b'#'
        | b'%'
        | b'&'
        | b'('..=b'/'
        | b':'
        | b';'
        | b'='
        | b'?'
        | b'@'
        | b'['
        | b']' => Some(char::from(slot).to_string()),
        b'\'' => Some("’".into()),
        b'`' => Some("‘".into()),
        b'"' if has_joined => Some("”".into()),
        b'\\' if has_joined => Some("“".into()),
        b'{' if has_joined => Some("–".into()),
        b'|' if has_joined => Some("—".into()),
        _ => joined(code, slot).map(str::to_owned),
    };
    let known = slots
        .iter()
        .filter(|(code, slot)| has_letters || code == slot);
    known
        .filter_map(|(code, slot)| Some((*code, text(*code, *slot)?)))
        .collect()
}
