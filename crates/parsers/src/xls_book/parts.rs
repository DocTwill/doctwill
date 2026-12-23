//! A package whose parts are stored as they are, one behind the other. They are read once and in
//! this process, so packing them would cost time and save nothing.
use doctwill_core::{Error, Result};
use std::io::Write;

/// The lengths of a header, of a record of the directory and of the record behind them (APPNOTE
/// 4.3.7, 4.3.12 and 4.3.16), without the name of the part.
const HEAD: usize = 30;
/// The first of January 1980, the earliest date that a package can have.
const DATE: u16 = 0x0021;

struct Part {
    name: String,
    /// Where its header begins, and where its content does.
    head: usize,
    start: usize,
    crc: u32,
    size: u32,
}

pub(super) struct Parts {
    bytes: Vec<u8>,
    list: Vec<Part>,
    /// How large all parts together may become.
    most: usize,
    /// Where the texts that cells share begin, when charts need them again.
    pub texts: Vec<u32>,
}

impl Parts {
    pub fn new(most: usize) -> Self {
        Self {
            bytes: Vec::new(),
            list: Vec::new(),
            most,
            texts: Vec::new(),
        }
    }

    /// Remembers that a shared text begins here.
    pub fn mark(&mut self) {
        self.texts.push(self.bytes.len() as u32);
    }

    /// One of the texts that cells share, as the workbook has it.
    pub fn shared(&self, index: u32) -> String {
        let start = self.texts.get(index as usize);
        let rest = start.and_then(|&start| self.bytes.get(start as usize..));
        let rest = rest.unwrap_or_default();
        let end = rest.iter().position(|&byte| byte == b'<');
        let text = String::from_utf8_lossy(&rest[..end.unwrap_or_default()]);
        let mut plain = String::new();
        let mut rest = &*text;
        while let Some(at) = rest.find(['&', '_']) {
            plain.push_str(&rest[..at]);
            rest = &rest[at..];
            let named = [("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>')];
            let named = named.into_iter().find(|(name, _)| rest.starts_with(name));
            let (sign, size) = match named {
                Some((name, sign)) => (sign, name.len()),
                None if coded(rest.as_bytes()) => {
                    let code = u32::from_str_radix(&rest[2..6], 16).unwrap_or_default();
                    (char::from_u32(code).unwrap_or_default(), 7)
                }
                None => ('_', 1),
            };
            plain.push(sign);
            rest = &rest[size..];
        }
        plain + rest
    }

    /// Fails when the parts are larger than they may be.
    pub fn check(&self) -> Result<()> {
        // A package without the extension for large files ends at 4 GB.
        match self.bytes.len() > self.most.min(u32::MAX as usize - (64 << 20)) {
            true => Err(Error::Limit("max_total_bytes", self.most)),
            false => Ok(()),
        }
    }

    /// Begins a part. Everything written goes into it, up to `end`.
    pub fn begin(&mut self, name: String) {
        let head = self.bytes.len();
        self.bytes.resize(head + HEAD, 0);
        self.bytes.extend(name.as_bytes());
        self.list.push(Part {
            head,
            start: self.bytes.len(),
            name,
            crc: 0,
            size: 0,
        });
    }

    pub fn end(&mut self) -> Result<()> {
        self.check()?;
        let Some(part) = self.list.last_mut() else {
            return Ok(());
        };
        let content = &self.bytes[part.start..];
        part.crc = crc32fast::hash(content);
        part.size = content.len() as u32;
        let mut head = b"PK\x03\x04".to_vec();
        fields(&mut head, part);
        head.extend((part.name.len() as u16).to_le_bytes());
        head.extend([0; 2]);
        self.bytes[part.head..part.head + HEAD].copy_from_slice(&head);
        Ok(())
    }

    pub fn add(&mut self, name: String, content: &[&[u8]]) -> Result<()> {
        self.begin(name);
        content.iter().for_each(|piece| self.raw(piece));
        self.end()
    }

    pub fn raw(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    pub fn write(&mut self, text: std::fmt::Arguments<'_>) {
        // Nothing can go wrong while memory is written.
        _ = self.bytes.write_fmt(text);
    }

    /// Text between two tags, in the form of Excel: a sign that XML cannot hold has its number
    /// between `_x` and `_`, and so has the first sign of a text that only looks like that.
    pub fn text(&mut self, text: &str) {
        let mut from = 0;
        for (at, sign) in text.char_indices() {
            let word;
            let instead = match sign {
                '&' => "&amp;",
                '<' => "&lt;",
                '>' => "&gt;",
                '\t' | '\n' => continue,
                '\0'..' ' | '\u{fffe}' | '\u{ffff}' => {
                    word = format!("_x{:04X}_", u32::from(sign));
                    &word
                }
                '_' if coded(&text.as_bytes()[at..]) => "_x005F_",
                _ => continue,
            };
            self.raw(&text.as_bytes()[from..at]);
            self.raw(instead.as_bytes());
            from = at + sign.len_utf8();
        }
        self.raw(&text.as_bytes()[from..]);
    }

    /// The value of an attribute, without its quotes.
    pub fn value(&mut self, text: &str) {
        for sign in text.chars() {
            match sign {
                '&' => self.raw(b"&amp;"),
                '<' => self.raw(b"&lt;"),
                '>' => self.raw(b"&gt;"),
                '"' => self.raw(b"&quot;"),
                '\t' | '\n' | '\r' => self.write(format_args!("&#{};", u32::from(sign))),
                '\0'..' ' | '\u{fffe}' | '\u{ffff}' => self.raw("\u{fffd}".as_bytes()),
                _ => self.raw(sign.encode_utf8(&mut [0; 4]).as_bytes()),
            }
        }
    }

    /// What was written, when it is no package.
    pub fn alone(self) -> Vec<u8> {
        self.bytes
    }

    /// The content of the last part without the others.
    pub fn last(mut self) -> Vec<u8> {
        let start = self.list.last().map_or(0, |part| part.start);
        self.bytes.split_off(start)
    }

    pub fn finish(mut self) -> Result<Vec<u8>> {
        self.check()?;
        let start = self.bytes.len();
        for part in &self.list {
            let mut record = b"PK\x01\x02\x14\0".to_vec();
            fields(&mut record, part);
            record.extend((part.name.len() as u16).to_le_bytes());
            record.extend([0; 12]);
            record.extend((part.head as u32).to_le_bytes());
            self.bytes.extend(record);
            self.bytes.extend(part.name.as_bytes());
        }
        let size = (self.bytes.len() - start) as u32;
        let count = (self.list.len() as u16).to_le_bytes();
        self.raw(b"PK\x05\x06\0\0\0\0");
        self.raw(&[count, count].concat());
        self.raw(&[size.to_le_bytes(), (start as u32).to_le_bytes()].concat());
        self.raw(&[0; 2]);
        Ok(self.bytes)
    }
}

/// What a header and a record of the directory have in common: the version that can read the part,
/// how it is stored, its date, its checksum and its sizes.
fn fields(out: &mut Vec<u8>, part: &Part) {
    for word in [20, 0, 0, 0, DATE] {
        out.extend(u16::to_le_bytes(word));
    }
    for long in [part.crc, part.size, part.size] {
        out.extend(long.to_le_bytes());
    }
}

/// Whether a text begins like a sign in the form `_x000D_`.
fn coded(text: &[u8]) -> bool {
    matches!(text, [b'_', b'x', code @ .., ] if code.get(4) == Some(&b'_')
        && code[..4].iter().all(u8::is_ascii_hexdigit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Read};

    #[test]
    fn a_package_reads_back() {
        let mut parts = Parts::new(1 << 20);
        parts.add("a/one.xml".into(), &[b"<a>", b"</a>"]).unwrap();
        parts.begin("two".into());
        parts.mark();
        parts.text("a&b<c>\r\n\u{1}_x000D_ _x00_ _x000d");
        parts.raw(b"<!-- -->");
        assert_eq!(parts.shared(0), "a&b<c>\r\n\u{1}_x000D_ _x00_ _x000d");
        assert_eq!(parts.shared(1), "");
        parts.value("\"q\"\n\u{2}<");
        parts.end().unwrap();
        let file = parts.finish().unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(file)).unwrap();
        let mut read = |name| {
            let mut text = String::new();
            zip.by_name(name)
                .unwrap()
                .read_to_string(&mut text)
                .unwrap();
            text
        };
        assert_eq!(read("a/one.xml"), "<a></a>");
        assert_eq!(
            read("two"),
            "a&amp;b&lt;c&gt;_x000D_\n_x0001__x005F_x000D_ _x00_ _x000d<!-- -->&quot;q&quot;&#10;\u{fffd}&lt;"
        );
    }

    #[test]
    fn parts_end_at_their_limit() {
        let mut parts = Parts::new(100);
        parts.begin("one".into());
        parts.raw(&[b' '; 90]);
        assert!(matches!(
            parts.end(),
            Err(Error::Limit("max_total_bytes", 100))
        ));
    }
}
