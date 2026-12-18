//! Source codes and CIDs of an embedded encoding CMap (ISO 32000-1 §9.7.5).
//! Keep the ranges rather than expanding them. The reader's glyph and width
//! lookups take a 16-bit code. Leave larger or ambiguous codespaces alone.
use crate::lexer::{token, Token};

#[derive(Debug)]
pub(crate) struct EncodingMap {
    width: [u8; 256],
    spaces: Vec<(u8, u16, u16)>,
    ranges: Vec<(u8, u16, u16, u16)>,
}

fn hex(data: &mut &[u8]) -> Option<(u32, u8)> {
    let (rest, Token::HexString(digits)) = token(data).ok()? else {
        return None;
    };
    *data = rest;
    let mut value = 0;
    let mut count = 0;
    for &d in digits.iter().filter(|b| !b.is_ascii_whitespace()) {
        count += 1;
        if count > 8 {
            return None;
        }
        value = value * 16 + (d as char).to_digit(16)?;
    }
    matches!(count, 2 | 4 | 6 | 8).then_some((value, count / 2))
}

fn number(data: &mut &[u8]) -> Option<u16> {
    let (rest, Token::Integer(value)) = token(data).ok()? else {
        return None;
    };
    *data = rest;
    u16::try_from(value).ok()
}

/// Operators are bare words. Ignore comments, literal strings and names.
fn word<'a>(data: &mut &'a [u8]) -> Option<&'a [u8]> {
    loop {
        let b = *data.first()?;
        if b == b'%' {
            *data = &data[data.iter().position(|&c| matches!(c, b'\r' | b'\n'))?..];
        } else if b.is_ascii_whitespace() || b == 0 {
            *data = &data[1..];
        } else if b.is_ascii_alphabetic() {
            let n = data
                .iter()
                .position(|&c| c.is_ascii_whitespace() || b"[]<>{}()/%".contains(&c))
                .unwrap_or(data.len());
            let (s, rest) = data.split_at(n);
            *data = rest;
            return Some(s);
        } else {
            let (rest, _) = token(data).ok()?;
            *data = rest;
        }
    }
}

impl EncodingMap {
    pub fn parse(mut data: &[u8]) -> Option<Self> {
        let mut map = Self {
            width: [0; 256],
            spaces: Vec::new(),
            ranges: Vec::new(),
        };
        let mut spaces = Vec::new();
        while let Some(op) = word(&mut data) {
            if op == b"endcmap" {
                break;
            }
            let end = match op {
                b"begincodespacerange" => b"endcodespacerange".as_slice(),
                b"begincidrange" => b"endcidrange",
                b"begincidchar" => b"endcidchar",
                _ => continue,
            };
            while let Some((start, size)) = hex(&mut data) {
                if size > 2 {
                    return None;
                }
                let (last, other) = if op == b"begincidchar" {
                    (start, size)
                } else {
                    hex(&mut data)?
                };
                if size != other || start > last || spaces.len() + map.ranges.len() >= 2 * (1 << 16)
                {
                    return None;
                }
                let start = u16::try_from(start).ok()?;
                let last = u16::try_from(last).ok()?;
                if op == b"begincodespacerange" {
                    spaces.push((size, start, last));
                } else {
                    let cid = number(&mut data)?;
                    cid.checked_add(last - start)?;
                    map.ranges.push((size, start, last, cid));
                }
            }
            if word(&mut data)? != end {
                return None;
            }
        }
        spaces.sort_unstable();
        let mut previous = None;
        for &(size, start, last) in &spaces {
            if previous.is_some_and(|end| end >= (size, start)) {
                return None;
            }
            previous = Some((size, last));
            let shift = (size - 1) * 8;
            for lead in (start >> shift)..=(last >> shift) {
                let width = &mut map.width[usize::from(lead)];
                if *width != 0 && *width != size {
                    return None;
                }
                *width = size;
            }
        }
        map.ranges.sort_unstable();
        previous = None;
        for &(size, start, last, _) in &map.ranges {
            let index = spaces.partition_point(|s| (s.0, s.2) < (size, start));
            let &(declared, lo, hi) = spaces.get(index)?;
            if size != declared
                || start < lo
                || last > hi
                || previous.is_some_and(|end| end >= (size, start))
            {
                return None;
            }
            previous = Some((size, last));
        }
        map.spaces = spaces;
        (!map.spaces.is_empty()).then_some(map)
    }

    /// A missing local codespace may be inherited with usecmap. A valid
    /// three- or four-byte space also exceeds our CID index. Only reject
    /// a declared space when its own ranges are invalid or share a prefix.
    pub(crate) fn malformed_codespace(mut data: &[u8]) -> bool {
        let mut intervals = Vec::new();
        while let Some(op) = word(&mut data) {
            if op == b"endcmap" {
                break;
            }
            if op != b"begincodespacerange" {
                continue;
            }
            let before = intervals.len();
            while crate::lexer::skip_ws(data).starts_with(b"<") {
                let Some((lo, width)) = hex(&mut data) else {
                    return true;
                };
                let Some((hi, other)) = hex(&mut data) else {
                    return true;
                };
                if width != other || lo > hi {
                    return true;
                }
                // Left-align the prefix, filling the remaining bytes with
                // all possible suffixes. An overlap is a segmentation tie.
                let shift = 8 * (4 - width);
                intervals.push((lo << shift, (hi << shift) | ((1u32 << shift) - 1)));
                if intervals.len() > 2 * (1 << 16) {
                    return true;
                }
            }
            if intervals.len() == before || word(&mut data) != Some(b"endcodespacerange") {
                return true;
            }
        }
        intervals.sort_unstable();
        intervals.windows(2).any(|rs| rs[1].0 <= rs[0].1)
    }

    pub(crate) fn inherits(mut data: &[u8]) -> bool {
        while let Some(op) = word(&mut data) {
            match op {
                b"usecmap" => return true,
                b"endcmap" => break,
                _ => (),
            }
        }
        false
    }

    pub fn width(&self, lead: u8) -> u8 {
        self.width[usize::from(lead)]
    }

    /// The leading byte selects the source length, and the whole code
    /// must still be in a declared range at that length (§9.7.5).
    pub fn contains(&self, code: u16, width: usize) -> bool {
        let Ok(size) = u8::try_from(width) else {
            return false;
        };
        let i = self
            .spaces
            .partition_point(|&(w, _, end)| (w, end) < (size, code));
        self.spaces
            .get(i)
            .is_some_and(|&(w, start, _)| w == size && start <= code)
    }

    #[cfg(test)]
    pub fn cid(&self, code: u16) -> Option<u16> {
        self.cid_for_width(code, 0)
    }

    /// If only an integer survived, accept the lookup only when its
    /// source length follows unambiguously from the codespace.
    pub fn cid_for_width(&self, code: u16, width: usize) -> Option<u16> {
        let width = if width == 0 {
            match (self.contains(code, 1), self.contains(code, 2)) {
                (true, false) => 1,
                (false, true) => 2,
                _ => return None,
            }
        } else {
            width
        };
        let width = u8::try_from(width).ok()?;
        let i = self.ranges.partition_point(|r| (r.0, r.2) < (width, code));
        let &(size, start, _, cid) = self.ranges.get(i)?;
        if size != width {
            return None;
        }
        cid.checked_add(code.checked_sub(start)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguish_a_malformed_codespace_from_one_we_cannot_index() {
        for good in [
            "/90ms-RKSJ-H usecmap",
            "begincodespacerange <20><7E><810000><81FFFF><91000000><91FFFFFF> endcodespacerange",
            "begincodespacerange <20><20> <0000><00ff> endcodespacerange begincidchar <20> 1 <20> 2 endcidchar",
        ]{
            assert!(EncodingMap::parse(good.as_bytes()).is_none());
            assert!(!EncodingMap::malformed_codespace(good.as_bytes()));
        }
        for bad in [
            "begincodespacerange <00><20> <0000><00ff> endcodespacerange",
            "begincodespacerange <20><7E><200000><20FFFF> endcodespacerange",
            "begincodespacerange <20><0021> endcodespacerange",
            "begincodespacerange <21><20> endcodespacerange",
            "begincodespacerange <21> endcodespacerange",
        ] {
            assert!(EncodingMap::malformed_codespace(bad.as_bytes()));
        }
    }

    #[test]
    fn disjoint_widths_and_checked_cids() {
        let map = EncodingMap::parse(
            b"% begincidrange\n /CMapName /Mixed def
            2 begincodespacerange <00><7F> <8100><81FF> endcodespacerange
            1 begincidchar <41> 72 endcidchar
            1 begincidrange <8102> <8109> 510 endcidrange endcmap",
        )
        .unwrap();
        assert_eq!(map.width(65), 1);
        assert_eq!(map.width(129), 2);
        assert_eq!(map.cid(65), Some(72));
        assert_eq!(map.cid(0x8101), None);
        assert_eq!(map.cid(0x8107), Some(515));
        for bad in [
            "begincodespacerange <00><ff><8000><8122> endcodespacerange",
            "begincodespacerange <0000><ffff> endcodespacerange begincidrange <0001><ffff> 4 endcidrange",
        ] {
            assert!(EncodingMap::parse(bad.as_bytes()).is_none());
        }
    }

    #[test]
    fn a_width_never_crosses_between_equal_numeric_codes() {
        use crate::document::tree_tests::from_objects;
        let stream = |body: &str| format!("<</Length {}>>\nstream\n{body}\nendstream", body.len());
        let domain = "2 begincodespacerange\n<20><20>\n<0000><00FF>\nendcodespacerange";
        for show in ["<20002020> Tj", "[<20> 0 <0020> 0 <20>] TJ"] {
            let content = format!("BT /F 10 Tf 20 210 Td 2 Tw {show} ET");
            let doc = from_objects(&[
                "<</Type/Catalog/Pages 2 0 R>>".into(),
                "<</Type/Pages/Count 1/Kids[3 0 R]>>".into(),
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 300]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>".into(),
                stream(&content),
                "<</Type/Font/Subtype/Type0/BaseFont/Orchid/Encoding 6 0 R/ToUnicode 7 0 R/DescendantFonts[<</Type/Font/Subtype/CIDFontType2/BaseFont/Orchid/W[1[300 700]]/W2[1[-600 150 880 -900 350 880]]/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>]>>".into(),
                stream(&format!("begincmap\n{domain}\n2 begincidchar\n<20> 1\n<0020> 2\nendcidchar\nendcmap")),
                stream(&format!("begincmap\n{domain}\n2 beginbfchar\n<20><03A8>\n<0020><03A9>\nendbfchar\nendcmap")),
            ]);
            let chars = doc.extract_chars(0).unwrap();
            assert_eq!(chars.iter().map(|c| c.char).collect::<String>(), "ΨΩΨ");
            for (c, origin) in chars.iter().zip([20.0, 25.0, 32.0]) {
                assert!((c.origin_x - origin).abs() < 0.01, "{}", c.origin_x);
            }
            let spans = doc.extract_spans(0).unwrap();
            assert_eq!(
                spans.iter().map(|s| s.text.as_str()).collect::<String>(),
                "ΨΩΨ"
            );
            let widths: Vec<_> = spans.iter().flat_map(|s| &s.char_widths).collect();
            assert_eq!(widths.len(), 3);
            for (w, expected) in widths.into_iter().zip([5.0, 7.0, 5.0]) {
                assert!((w - expected).abs() < 0.01, "{w}");
            }
            let object = doc
                .load_object(crate::object::ObjectRef::new(5, 0))
                .unwrap();
            let font = crate::fonts::FontInfo::from_dict(&object, &doc).unwrap();
            assert_eq!(font.vertical_for_code(32, 1).w1y, -600.0);
            assert_eq!(font.vertical_for_code(32, 2).w1y, -900.0);
        }
    }

    #[test]
    fn ambiguous_or_malformed_codespace_does_not_create_a_cid() {
        for data in [
            "begincodespacerange <00><20> <0000><00ff> endcodespacerange",
            "begincodespacerange <20><20> <0000><00ff> endcodespacerange begincidrange <20><0021> 1 endcidrange",
            "begincodespacerange <20><20> endcodespacerange begincidchar <0020> 2 endcidchar",
            "begincodespacerange <20><20> <0000><00ff> endcodespacerange begincidchar <20> 1 <20> 2 endcidchar",
        ] {
            assert!(EncodingMap::parse(data.as_bytes()).is_none(),"{data}");
        }
    }
}
