//! The letters in files of the East Asian versions of Word 6 and 95. Each has two bytes, as in Word 97, but they are its
//! code in the page of the language and not in Unicode, for which the shared reader takes them.
use super::{
    old::{flat, may_hide, places},
    records::{long, old_fonts, word},
};
use encoding_rs::{BIG5, EUC_KR, Encoding, GBK, SHIFT_JIS, WINDOWS_1252};

/// The fields of the header that are read, before which no text begins.
const HEADER: usize = 0x194;

/// The page of the letters. The number at the start of a file tells it, or else its fonts or its language do.
fn page(doc: &[u8]) -> Option<&'static Encoding> {
    let named = match word(doc, 0)? {
        0xa697 => Some(SHIFT_JIS),
        0xa698 => Some(EUC_KR),
        0xa699 => Some(BIG5),
        _ => None,
    };
    let fonts = || {
        old_fonts(doc).into_iter().find_map(|set| match set {
            128 => Some(SHIFT_JIS),
            129 => Some(EUC_KR),
            134 => Some(GBK),
            136 => Some(BIG5),
            _ => None,
        })
    };
    named.or_else(fonts).or_else(|| language(doc))
}

fn language(doc: &[u8]) -> Option<&'static Encoding> {
    match word(doc, 6)? {
        0x0411 => Some(SHIFT_JIS),
        0x0412 => Some(EUC_KR),
        0x0804 | 0x1004 => Some(GBK),
        0x0404 | 0x0c04 | 0x1404 => Some(BIG5),
        _ => None,
    }
}

/// Word 2 mixes single- and double-byte letters. Recover only bytes
/// that the shared reader retained after hidden text and field codes
/// were removed. Its Windows single-byte mapping is reversible.
pub(super) fn old_page(doc: &[u8]) -> Option<&'static Encoding> {
    if !flat(doc) || word(doc, 0x14)? == 0x0100 {
        return None;
    }
    language(doc)
}

pub(super) fn old_text(text: &mut String, page: &'static Encoding) -> bool {
    if text.is_ascii() {
        return false;
    }
    let (bytes, _, bad) = WINDOWS_1252.encode(text);
    if bad {
        return true;
    }
    let (decoded, bad) = page.decode_without_bom_handling(&bytes);
    *text = decoded.into_owned();
    bad
}

/// The letter of a code in Unicode, if it is one there.
fn letter(page: &'static Encoding, code: u16) -> Option<u16> {
    let bytes = code.to_be_bytes();
    // A byte by itself is a Japanese letter of half the width, or a sign of the Windows of the West. Those of its
    // fonts have 0x10 before them.
    let (page, bytes) = match bytes {
        [0, 0xa1..=0xdf] if page == SHIFT_JIS => (page, &bytes[1..]),
        [0 | 0x10, _] => (WINDOWS_1252, &bytes[1..]),
        _ => (page, &bytes[..]),
    };
    let text = page.decode_without_bom_handling_and_without_replacement(bytes)?;
    let mut units = text.encode_utf16();
    units.next().filter(|_| units.next().is_none())
}

/// What a file says whose letters stay as they are.
const WRONG: &str = "The letters of this file from an East Asian version of Word could not be read. They can be wrong.";

/// What became of the letters.
#[derive(Default)]
pub(super) struct Turned {
    pub any: bool,
    said: Option<&'static str>,
    /// Whether its bytes can hide text. Those of the letters in Unicode can look like a property that does.
    pub hides: Option<bool>,
}

impl Turned {
    /// What there is to say of the letters. `kept` says whether the shared reader gets the new ones.
    pub fn said(&self, kept: bool) -> Option<&'static str> {
        self.said.or((self.any && !kept).then_some(WRONG))
    }
}

/// Puts the letters in Unicode in the place of their codes. They have two bytes there too, so nothing moves.
pub(super) fn turn(doc: &mut [u8]) -> Turned {
    let nothing = Turned::default();
    let wide = word(doc, 10).filter(|flags| !flat(doc) && flags & 0x1000 != 0);
    let Some((flags, mut places, last)) = wide.and_then(|flags| {
        let last = long(doc, 0x1c)? as usize;
        Some((flags, places(doc)?, last))
    }) else {
        return nothing;
    };
    // A damaged file can name a place twice, or its own header, or more text than there is. One that was not
    // saved fast says where the text ends too.
    places.retain(|place| place.start >= HEADER);
    places.sort_unstable_by_key(|place| place.start);
    if flags & 4 == 0 {
        for place in places.iter_mut().filter(|place| place.start < last) {
            place.end = place.end.min(last);
        }
    }
    let hides = Some(may_hide(doc));
    let page = page(doc);
    // The letters that were met, so that each code is looked up once.
    let mut known = vec![0_u16; 1 << 16];
    let (mut from, mut any, mut lost) = (0, false, false);
    for place in places {
        let start = place.start.max(from);
        let end = place.end.min(doc.len());
        from = from.max(end);
        let Some(text) = doc.get_mut(start..end) else {
            continue;
        };
        for unit in text.as_chunks_mut::<2>().0 {
            let code = u16::from_le_bytes(*unit);
            if code < 0x80 {
                continue;
            }
            let Some(page) = page else {
                return Turned {
                    any: true,
                    said: Some(WRONG),
                    hides,
                };
            };
            let new = &mut known[usize::from(code)];
            if *new == 0 {
                *new = letter(page, code).unwrap_or(0xfffd);
            }
            lost |= *new == 0xfffd;
            any = true;
            *unit = new.to_le_bytes();
        }
    }
    Turned {
        any,
        said: lost.then_some(
            "Some letters of this file from an East Asian version of Word are not known in its code page.",
        ),
        hides,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_becomes_the_letter_of_its_page() {
        for (page, code, text) in [
            (SHIFT_JIS, 0x8ac7, '管'),
            (SHIFT_JIS, 0xb1, 'ｱ'),
            (SHIFT_JIS, 0x99, '™'),
            (EUC_KR, 0xbbf5, '새'),
            (BIG5, 0xa662, '在'),
            (BIG5, 0xb7, '·'),
            (BIG5, 0x1092, '’'),
            (GBK, 0xd6d0, '中'),
        ] {
            assert_eq!(letter(page, code), Some(text as u16), "{code:x}");
        }
        // No letter, and one that is two in Unicode
        assert_eq!(letter(BIG5, 0xffff), None);
        assert_eq!(letter(BIG5, 0x8862), None);
    }
}
