// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! CID to Unicode for the four Adobe collections in ISO 32000-1 §9.10.2.
//!
//! Use Adobe's PDF-to-Unicode resources (NOTICE), not a reverse index of
//! the Unicode-to-CID CMaps. Several glyphs can represent the same character,
//! and a single CID can stand for several Unicode scalars.
//!
//! The text files are the UTF-16BE destinations of Adobe-*-UCS2 in CID order,
//! starting at zero, 16 entries per line. Expand each bfrange by incrementing
//! its destination. A dash marks a gap. Only index collections actually used.

use std::sync::LazyLock;

mod adobe_arabic;

type Index = LazyLock<Vec<&'static str>>;
static JAPAN: Index = LazyLock::new(|| {
    include_str!("Adobe-Japan1-UCS2.txt")
        .split_ascii_whitespace()
        .collect()
});
static CHINA: Index = LazyLock::new(|| {
    include_str!("Adobe-GB1-UCS2.txt")
        .split_ascii_whitespace()
        .collect()
});
static TAIWAN: Index = LazyLock::new(|| {
    include_str!("Adobe-CNS1-UCS2.txt")
        .split_ascii_whitespace()
        .collect()
});
static KOREA: Index = LazyLock::new(|| {
    include_str!("Adobe-Korea1-UCS2.txt")
        .split_ascii_whitespace()
        .collect()
});

pub(super) fn lookup(ordering: &str, cid: u16) -> Option<String> {
    let table = match ordering {
        "Japan1" => &JAPAN,
        "GB1" => &CHINA,
        "CNS1" => &TAIWAN,
        "Korea1" => &KOREA,
        _ => return None,
    };
    let entry = table.get(usize::from(cid))?;
    if *entry == "-" || *entry == "fffd" {
        return None;
    }
    let units = entry
        .as_bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|unit| u16::from_str_radix(std::str::from_utf8(unit).ok()?, 16).ok());
    String::from_utf16(&units.collect::<Option<Vec<_>>>()?).ok()
}

fn scalar(ordering: &str, cid: u16) -> Option<u32> {
    let text = lookup(ordering, cid)?;
    let mut chars = text.chars();
    let first = chars.next()?;
    chars.next().is_none().then_some(first as u32)
}

/// Single-scalar mappings in Adobe-GB1.
pub fn lookup_adobe_gb1(cid: u16) -> Option<u32> {
    scalar("GB1", cid)
}

/// Single-scalar mappings in Adobe-Japan1.
pub fn lookup_adobe_japan1(cid: u16) -> Option<u32> {
    scalar("Japan1", cid)
}

/// Single-scalar mappings in Adobe-CNS1.
pub fn lookup_adobe_cns1(cid: u16) -> Option<u32> {
    scalar("CNS1", cid)
}

/// Single-scalar mappings in Adobe-Korea1.
pub fn lookup_adobe_korea1(cid: u16) -> Option<u32> {
    scalar("Korea1", cid)
}

/// Legacy API for the Arabic Unicode ranges. This does not identify a CID.
pub fn lookup_adobe_arabic(cid: u16) -> Option<u32> {
    adobe_arabic::lookup(cid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_destinations_are_utf16_strings() {
        assert_eq!(lookup_adobe_gb1(0x5620), Some(0x20087));
        assert_eq!(lookup_adobe_cns1(0x36b0), Some(0x200cc));
        assert_eq!(lookup_adobe_japan1(0x1dd9), Some(0x28cdd));
        assert_eq!(lookup("Korea1", 0x2072).as_deref(), Some("[10]"));
        assert_eq!(lookup("Japan1", 0x46d).as_deref(), Some("逢\u{e0100}"));
        assert_eq!(lookup("Japan1", u16::MAX), None);
        assert_eq!(lookup("Unregistered", 34), None);
    }

    #[test]
    fn test_adobe_gb1_ascii_from_cid() {
        // CID 34 maps to 'A' (U+0041), CID 91 maps to 'z' (U+007A)
        // Note: CIDs are indices in the character collection, not Unicode values
        assert_eq!(lookup_adobe_gb1(34), Some(0x41)); // CID 34 -> A
        assert_eq!(lookup_adobe_gb1(91), Some(0x7A)); // CID 91 -> z
    }

    #[test]
    fn test_adobe_japan1_ascii_from_cid() {
        // CID 34 maps to 'A' (U+0041)
        assert_eq!(lookup_adobe_japan1(34), Some(0x41)); // CID 34 -> A
        assert_eq!(lookup_adobe_japan1(91), Some(0x7A)); // CID 91 -> z
    }

    #[test]
    fn test_adobe_japan1_hiragana() {
        // Test Hiragana from CID
        assert_eq!(lookup_adobe_japan1(843), Some(0x3042)); // CID 843 -> あ
    }

    #[test]
    fn test_adobe_cns1_ascii_from_cid() {
        // CID 34 maps to 'A' (U+0041)
        assert_eq!(lookup_adobe_cns1(34), Some(0x41)); // CID 34 -> A
    }

    #[test]
    fn test_adobe_korea1_ascii_from_cid() {
        // CID 34 maps to 'A' (U+0041)
        assert_eq!(lookup_adobe_korea1(34), Some(0x41)); // CID 34 -> A
    }

    #[test]
    fn test_adobe_korea1_hangul() {
        // Test Hangul syllable from CID (from Adobe cid2code.txt)
        assert_eq!(lookup_adobe_korea1(1086), Some(0xAC00)); // CID 1086 -> 가
    }
}
