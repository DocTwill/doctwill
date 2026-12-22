//! The code page of an old workbook.
//!
//! Before Excel 97 every text of a workbook is stored as bytes in the code page that the file names.
//! `office_oxide` knows the pages of Windows for one byte a letter and two of the Macintosh, and
//! takes each byte of all others for a letter of Latin-1. Nothing is lost by that: the bytes can be
//! had back, and read again in the page that they are in.
use super::route::guess_encoding;
use encoding_rs::*;
use std::borrow::Cow;

/// So much text shows its encoding.
const ENOUGH: usize = 64 << 10;

/// The code page of the Macintosh for Central Europe, and its letters from 0x80 on. `encoding_rs`
/// does not have it, `office_oxide` does.
const CENTRAL: u16 = 10029;
const CENTRAL_LETTERS: &str = "ÄĀāÉĄÖÜáąČäčĆćéŹźĎíďĒēĖóėôöõúĚěü†°Ę£§•¶ß®©™ę¨≠ģĮįĪ≤≥īĶ∂∑łĻļĽľĹĺŅ\
    ņŃ¬√ńŇ∆«»…\u{a0}ňŐÕőŌ–—“”‘’÷◊ōŔŕŘ‹›řŖŗŠ‚„šŚśÁŤťÍŽžŪÓÔūŮÚůŰűŲųÝýķŻŁżĢˇ";

/// The encoding of a code page (MS-XLS 2.4.52), and whether `office_oxide` knows it too. Excel 2 to 4
/// number the pages of Windows and the Macintosh in a way of their own.
fn known(page: u16) -> Option<(&'static Encoding, bool)> {
    let (encoding, there) = match page {
        874 => (WINDOWS_874, true),
        866 => (IBM866, true),
        1250 => (WINDOWS_1250, true),
        1251 => (WINDOWS_1251, true),
        1252 => (WINDOWS_1252, true),
        1253 => (WINDOWS_1253, true),
        1254 => (WINDOWS_1254, true),
        1255 => (WINDOWS_1255, true),
        1256 => (WINDOWS_1256, true),
        1257 => (WINDOWS_1257, true),
        1258 => (WINDOWS_1258, true),
        10000 => (MACINTOSH, true),
        0x8000 => (MACINTOSH, false),
        0x8001 => (WINDOWS_1252, false),
        932 | 10001 => (SHIFT_JIS, false),
        936 | 10008 => (GBK, false),
        949 | 10003 => (EUC_KR, false),
        950 | 10002 => (BIG5, false),
        10007 => (X_MAC_CYRILLIC, false),
        20866 => (KOI8_R, false),
        21866 => (KOI8_U, false),
        65001 => (UTF_8, false),
        _ => return None,
    };
    Some((encoding, there))
}

/// How the bytes of a workbook become letters.
#[derive(Clone, Copy)]
pub(super) struct Page {
    /// Nothing for the one that has its letters here.
    encoding: Option<&'static Encoding>,
    /// Whether `office_oxide` reads the texts of the cells in this encoding.
    there: bool,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            encoding: Some(WINDOWS_1252),
            there: true,
        }
    }
}

impl Page {
    /// The page that the records of a workbook from before Excel 97 are in. Many programs forget to
    /// name it, or name one that does not exist. Then it is found as for a plain text without a
    /// word about its encoding.
    pub fn of(stream: &[u8]) -> Self {
        let mut texts = Vec::new();
        let mut at = 0;
        while let Some(head) = stream.get(at..at + 4) {
            let [tag, size] = [0, 2].map(|k| u16::from_le_bytes([head[k], head[k + 1]]));
            let end = stream.len().min(at + 4 + usize::from(size));
            let data = &stream[at + 4..end];
            at = end;
            // Where the letters of a record begin.
            let start = match tag {
                0x0042 => {
                    let page = data.first_chunk().map(|&page| u16::from_le_bytes(page));
                    match page.and_then(known) {
                        Some((encoding, there)) => {
                            let encoding = Some(encoding);
                            return Self { encoding, there };
                        }
                        None if page == Some(CENTRAL) => {
                            let (encoding, there) = (None, true);
                            return Self { encoding, there };
                        }
                        None => continue,
                    }
                }
                // LABEL, RSTRING, BOUNDSHEET, and STRING for the result of a formula
                0x0004 | 0x0204 | 0x00d6 => 8,
                0x0085 => 7,
                0x0207 => 2,
                0x0007 => 1,
                _ => continue,
            };
            let text = data.get(start..).unwrap_or_default();
            if !text.is_ascii() && texts.len() < ENOUGH {
                texts.extend_from_slice(text);
                texts.push(b'\n');
            }
        }
        match texts.is_empty() {
            true => Self::default(),
            false => Self {
                encoding: Some(guess_encoding(&texts)),
                there: false,
            },
        }
    }

    /// The letters of these bytes.
    pub fn letters(self, bytes: &[u8]) -> String {
        let letter = |&byte: &u8| match byte.checked_sub(0x80) {
            None => Some(byte.into()),
            Some(at) => CENTRAL_LETTERS.chars().nth(at.into()),
        };
        match self.encoding {
            Some(encoding) => encoding.decode_without_bom_handling(bytes).0.into(),
            None => bytes.iter().filter_map(letter).collect(),
        }
    }

    /// The text that `office_oxide` was to read.
    pub fn text(self, read: &str) -> Cow<'_, str> {
        if self.there || read.is_ascii() {
            return Cow::Borrowed(read);
        }
        let mut bytes = Vec::with_capacity(read.len());
        for letter in read.chars() {
            // Without a page it takes that of Western Windows, which differs from Latin-1 in a few.
            match u8::try_from(u32::from(letter)) {
                Ok(byte) => bytes.push(byte),
                Err(_) => {
                    let mut buffer = [0; 4];
                    let (byte, ..) = WINDOWS_1252.encode(letter.encode_utf8(&mut buffer));
                    bytes.extend_from_slice(&byte);
                }
            }
        }
        Cow::Owned(self.letters(&bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(tag: u16, data: &[u8]) -> Vec<u8> {
        let size = data.len() as u16;
        [&tag.to_le_bytes()[..], &size.to_le_bytes(), data].concat()
    }

    fn label(text: &[u8]) -> Vec<u8> {
        let size = (text.len() as u16).to_le_bytes();
        record(0x0204, &[&[0; 6], &size[..], text].concat())
    }

    /// What `office_oxide` makes of bytes in a page that it does not know, and without a page.
    fn raw(bytes: &[u8]) -> String {
        bytes.iter().map(|&byte| char::from(byte)).collect()
    }

    fn western(bytes: &[u8]) -> String {
        WINDOWS_1252.decode_without_bom_handling(bytes).0.into()
    }

    #[test]
    fn a_page_that_the_library_does_not_know_is_read_again() {
        for (page, encoding, text) in [
            (932, SHIFT_JIS, "ボルトは小屋にあります"),
            (936, GBK, "螺丝在仓库里"),
            (949, EUC_KR, "볼트는 창고에 있습니다"),
            (950, BIG5, "螺絲在倉庫裡"),
            (0x8001, WINDOWS_1252, "“Größe” – 3 €"),
            (0x8000, MACINTOSH, "Größe"),
            (10007, X_MAC_CYRILLIC, "Болты"),
        ] {
            let bytes = encoding.encode(text).0;
            let stream = [record(0x0042, &u16::to_le_bytes(page)), label(&bytes)].concat();
            let page = Page::of(&stream);
            assert_eq!(page.letters(&bytes), text);
            assert_eq!(page.text(&raw(&bytes)), text);
            assert_eq!(page.text("Bolt 12"), "Bolt 12");
        }
    }

    #[test]
    fn the_macintosh_of_central_europe() {
        assert_eq!(CENTRAL_LETTERS.chars().count(), 128);
        let bytes = b"\xfcadowno\xe6\x8d, \x84rkusz, Bolt";
        let stream = [record(0x0042, &10029u16.to_le_bytes()), label(bytes)].concat();
        let page = Page::of(&stream);
        assert_eq!(page.letters(bytes), "Ładowność, Ąrkusz, Bolt");
        assert_eq!(page.letters(b"\x80\xca\xff"), "Ä\u{a0}ˇ");
    }

    /// The library has read these, so nothing is read again.
    #[test]
    fn a_page_that_the_library_knows_stays() {
        for page in [1250u16, 1251, 1252, 1255, 874, 866, 10000, 10029] {
            let stream = [record(0x0042, &page.to_le_bytes()), label(b"\xcf\xf0\xe8")].concat();
            assert_eq!(Page::of(&stream).text("При"), "При");
        }
        let cyrillic = [record(0x0042, &1251u16.to_le_bytes()), label(b"\xcf")].concat();
        assert_eq!(Page::of(&cyrillic).letters(b"\xcf\xf0\xe8"), "При");
        assert_eq!(Page::of(&label(b"Bolt")).text("Bolt"), "Bolt");
    }

    /// Without a page, or with one that nobody knows, the texts show it.
    #[test]
    fn a_page_that_is_not_named_is_found() {
        for (encoding, text) in [
            (WINDOWS_1251, "Болты лежат в сарае, а гайки на полке"),
            (WINDOWS_1252, "Die Größe der Brücke überrascht – für 3 €"),
            (
                SHIFT_JIS,
                "ボルトは小屋にあります。ナットは棚の上にあります",
            ),
        ] {
            let bytes = encoding.encode(text).0;
            let page = Page::of(&label(&bytes));
            assert_eq!(page.text(&western(&bytes)), text);
            // 1200 stands for UTF-16, which these records never hold.
            let page = Page::of(&[record(0x0042, &1200u16.to_le_bytes()), label(&bytes)].concat());
            assert_eq!(page.text(&raw(&bytes)), text);
        }
    }
}
