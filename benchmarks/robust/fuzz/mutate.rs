//! Changes that keep the outer form of a document, so that they reach the code behind its checksums and tables.
use libfuzzer_sys::fuzzer_mutate;
use regex::bytes::Regex;
use std::{
    io::{Cursor, Read, Write},
    sync::LazyLock,
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

/// Numbers at the edges of the types that a reader may put them in, references to cells, and no number at all.
const VALUES: [&str; 30] = [
    "", "0", "-1", "1", "2", "7", "127", "128", "255", "256", "32768", "65535", "65536", "1048577", "16777216",
    "2147483647", "2147483648", "-2147483648", "4294967295", "4294967296", "9223372036854775807",
    "18446744073709551616", "1e309", "-1e-320", "0.00000001", "NaN", "A1:XFD1048576", "ZZZZ99999999999", "&#0;", "é\u{20BB7}",
];

struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n.max(1)
    }
    fn pick<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[self.below(all.len())]
    }
    /// Mostly few, at times very many.
    fn times(&mut self) -> usize {
        *self.pick(&[1, 1, 2, 3, 10, 100, 1000, 5000, 20000])
    }
}

/// Deeper dictionaries and arrays than this end the process in the PDF library. That is reported, and the search
/// for other faults goes on below it.
const DEEPEST_PDF: usize = 1000;

/// A part again and again, up to a length that still fits into an input.
fn again(part: &[u8], times: usize) -> Vec<u8> {
    part.repeat(times.min((1 << 20) / part.len().max(1)))
}

pub fn any(data: &mut [u8], size: usize, max_size: usize, seed: u32) -> usize {
    let mut dice = Dice((u64::from(seed) << 1 | 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let raw = &data[..size];
    let room = max_size.saturating_sub(size).min(4096);
    let changed = if raw.starts_with(b"PK") {
        package(raw, room, &mut dice)
    } else if raw.starts_with(b"%PDF") {
        pdf(raw, room, &mut dice)
    } else if raw.starts_with(b"\xd0\xcf\x11\xe0") || raw.starts_with(b"AC10") {
        (dice.below(8) > 0 && size > 0).then(|| in_place(raw.to_vec(), &mut dice))
    } else {
        Some(text(raw.to_vec(), room, &mut dice))
    };
    let size = match changed {
        Some(new) if !new.is_empty() && new.len() <= max_size => {
            data[..new.len()].copy_from_slice(&new);
            new.len()
        }
        _ => fuzzer_mutate(data, size, max_size),
    };
    png_crc(&mut data[..size]);
    size
}

/// Each chunk of a PNG picture gets its right CRC again, as a program that changed the picture would write it, so that
/// a change reaches the decoder behind the check. (The zlib checksum inside is not checked by default.)
fn png_crc(data: &mut [u8]) {
    static TABLE: LazyLock<[u32; 256]> = LazyLock::new(|| {
        let mut table = [0u32; 256];
        for (n, entry) in table.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *entry = c;
        }
        table
    });
    if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return;
    }
    let mut at = 8;
    while at + 12 <= data.len() {
        let length = u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]) as usize;
        let Some(end) = (at + 8).checked_add(length).filter(|end| end + 4 <= data.len()) else {
            break;
        };
        let next = |c: u32, &b: &u8| TABLE[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
        let crc = !data[at + 4..end].iter().fold(!0u32, next);
        data[end..end + 4].copy_from_slice(&crc.to_be_bytes());
        at = end + 4;
    }
}

fn plain(mut raw: Vec<u8>, room: usize) -> Vec<u8> {
    let size = raw.len();
    raw.resize(size + room.max(16), 0);
    let max = raw.len();
    let size = fuzzer_mutate(&mut raw, size, max);
    raw.truncate(size);
    raw
}

/// Sectors and records stay where they are. Only their contents and lengths change.
fn in_place(mut raw: Vec<u8>, dice: &mut Dice) -> Vec<u8> {
    for _ in 0..dice.below(6) + 1 {
        let at = dice.below(raw.len());
        let wide = *dice.pick(&[0u32, 1, 2, 0x7f, 0x80, 0xff, 0x100, 0x7fff, 0x8000, 0xffff, 0x10000, 0x7fff_ffff,
            0x8000_0000, 0xffff_fff0, 0xffff_fffe, 0xffff_ffff]);
        let some = raw.len() - at;
        match dice.below(7) {
            0 => raw[at] ^= 1 << dice.below(8),
            1 => raw[at] = dice.below(256) as u8,
            2 if some > 1 => raw[at..at + 2].copy_from_slice(&wide.to_le_bytes()[..2]),
            3 | 4 if some > 3 => raw[at..at + 4].copy_from_slice(&wide.to_le_bytes()),
            5 => {
                let n = (*dice.pick(&[4, 16, 64, 512])).min(some);
                let from = dice.below(raw.len() - n + 1);
                raw.copy_within(from..from + n, at);
            }
            _ => {
                let n = (*dice.pick(&[2, 4, 64, 512])).min(some);
                let byte = *dice.pick(&[0, 0xff]);
                raw[at..at + n].fill(byte);
            }
        }
    }
    raw
}

/// Put one of VALUES in the place of a number.
fn number(mut raw: Vec<u8>, dice: &mut Dice) -> Vec<u8> {
    let from = dice.below(raw.len());
    let digit = |b: &u8| b.is_ascii_digit() || *b == b'-' || *b == b'.';
    if let Some(at) = raw[from..].iter().position(u8::is_ascii_digit).map(|n| n + from) {
        let end = raw[at..].iter().position(|b| !digit(b)).map_or(raw.len(), |n| n + at);
        raw.splice(at..end, dice.pick(&VALUES).bytes());
    }
    raw
}

/// Open a bracket many times.
fn deep(mut raw: Vec<u8>, most: usize, dice: &mut Dice) -> Vec<u8> {
    let from = dice.below(raw.len());
    if let Some(at) = raw[from..].iter().position(|b| b"{[(<".contains(b)).map(|n| n + from) {
        let end = (at + dice.below(12) + 1).min(raw.len());
        let more = again(&raw[at..end], dice.times().min(most));
        raw.splice(at..at, more);
    }
    raw
}

/// Leave out, repeat or exchange lines.
fn lines(raw: &[u8], dice: &mut Dice) -> Vec<u8> {
    let mut all: Vec<&[u8]> = raw.split_inclusive(|b| *b == b'\n').collect();
    let (a, b) = (dice.below(all.len()), dice.below(all.len()));
    let end = (a + dice.below(8) + 1).min(all.len());
    match dice.below(4) {
        0 => drop(all.drain(a..end)),
        1 => {
            let size = all[a..end].iter().map(|l| l.len()).sum::<usize>().max(1);
            let more = all[a..end].repeat(dice.times().min((1 << 20) / size));
            all.splice(b..b, more);
        }
        2 => all.swap(a, b),
        _ => {
            let some: Vec<_> = all.drain(a..end).collect();
            let at = b.min(all.len());
            all.splice(at..at, some);
        }
    }
    all.concat()
}

fn text(raw: Vec<u8>, room: usize, dice: &mut Dice) -> Vec<u8> {
    if raw.is_empty() {
        return plain(raw, room);
    }
    match dice.below(12) {
        0..=3 => plain(raw, room),
        4 | 5 => number(raw, dice),
        6 => deep(raw, usize::MAX, dice),
        7 | 8 => lines(&raw, dice),
        _ => markup(&raw, dice).unwrap_or_else(|| plain(raw, room)),
    }
}

static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s-u)<(/?)([A-Za-z_][^\s/>]*)(?:[^<>"']|"[^"]*"|'[^']*')*?(/?)>"#).unwrap());
static ATTRIBUTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s-u)\s[\w:.-]+\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());

/// Leave out, repeat, move or nest an element, or change one of its attributes.
fn markup(raw: &[u8], dice: &mut Dice) -> Option<Vec<u8>> {
    let from = dice.below(raw.len());
    let start = TAG.find_at(raw, from).or_else(|| TAG.find(raw))?.start();
    let first = TAG.captures_at(raw, start)?;
    let tag = first.get(0)?;
    let mut end = tag.end();
    if first[1].is_empty() && first[3].is_empty() {
        let mut depth = 0;
        for t in TAG.captures_iter(&raw[start..]).take(20_000).filter(|t| t[2] == first[2]) {
            if t[1].is_empty() && t[3].is_empty() {
                depth += 1;
            } else if !t[1].is_empty() {
                depth -= 1;
            }
            if depth == 0 {
                end = start + t.get(0)?.end();
                break;
            }
        }
    }
    let (head, element, tail) = (&raw[..start], &raw[start..end], &raw[end..]);
    Some(match dice.below(9) {
        0 => [head, tail].concat(),
        1 => [head, element, &again(element, dice.times()), tail].concat(),
        2 => {
            let close = [b"</", &first[2], b">"].concat();
            let n = dice.times();
            [head, &again(tag.as_bytes(), n), element, &again(&close, n), tail].concat()
        }
        3 => {
            let rest = [head, tail].concat();
            let at = TAG.find_at(&rest, dice.below(rest.len() + 1)).map_or(rest.len(), |t| t.start());
            [&rest[..at], element, &rest[at..]].concat()
        }
        4 => {
            let at = TAG.find_at(raw, dice.below(raw.len())).map_or(raw.len(), |t| t.start());
            [&raw[..at], element, &raw[at..]].concat()
        }
        5 => [head, &element[tag.len()..], tail].concat(),
        _ => {
            let all: Vec<_> = ATTRIBUTE.captures_iter(tag.as_bytes()).filter_map(|a| a.get(1).or(a.get(2))).collect();
            if all.is_empty() {
                return Some(number(raw.to_vec(), dice));
            }
            let value = dice.pick(&all).range();
            [head, &element[..value.start], dice.pick(&VALUES).as_bytes(), &element[value.end..], tail].concat()
        }
    })
}

fn package(raw: &[u8], room: usize, dice: &mut Dice) -> Option<Vec<u8>> {
    let mut archive = ZipArchive::new(Cursor::new(raw)).ok()?;
    let mut parts = Vec::new();
    for i in 0..archive.len().min(256) {
        let file = archive.by_index(i).ok()?;
        let name = file.name().ok()?.into_owned();
        let mut content = Vec::new();
        file.take(1 << 20).read_to_end(&mut content).ok()?;
        parts.push((name, content));
    }
    if parts.is_empty() {
        return None;
    }
    let (a, b) = (dice.below(parts.len()), dice.below(parts.len()));
    match dice.below(24) {
        0 => drop(parts.remove(a)),
        1 => parts[a].1 = parts[b].1.clone(),
        2 => {
            let name = parts[a].0.clone();
            parts[a].0 = std::mem::replace(&mut parts[b].0, name);
        }
        _ => {
            for _ in 0..*dice.pick(&[1, 1, 1, 2, 4]) {
                let i = dice.below(parts.len());
                let content = std::mem::take(&mut parts[i].1);
                parts[i].1 = text(content, room, dice);
            }
        }
    }
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, content) in parts {
        // Two parts with one name are refused by the writer. Then the bytes are changed as they are.
        out.start_file(name, stored).ok()?;
        out.write_all(&content).ok()?;
    }
    Some(out.finish().ok()?.into_inner())
}

static OBJECT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s-u)(?:^|\s)(\d{1,7}) \d{1,5} obj\b(.*?)\bendobj").unwrap());
static TRAILER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s-u)trailer\s*<<(.*?)>>\s*startxref").unwrap());
static REFERENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u)\b(\d{1,7}) \d{1,5} R\b").unwrap());
static LENGTH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u)/Length \d+(?: \d+ R)?").unwrap());

/// Seeds come from `qpdf --qdf`: no compressed stream, one table of objects. The table is written again.
fn pdf(raw: &[u8], room: usize, dice: &mut Dice) -> Option<Vec<u8>> {
    if dice.below(16) == 0 {
        return None;
    }
    let mut objects: Vec<(usize, Vec<u8>)> = OBJECT
        .captures_iter(raw)
        .filter_map(|c| Some((std::str::from_utf8(&c[1]).ok()?.parse().ok()?, c[2].to_vec())))
        .collect();
    let trailer = TRAILER.captures_iter(raw).last().map(|c| c[1].to_vec())?;
    if objects.is_empty() {
        return None;
    }
    let (a, b) = (dice.below(objects.len()), dice.below(objects.len()));
    match dice.below(24) {
        0 => drop(objects.remove(a)),
        1 => objects[a].1 = objects[b].1.clone(),
        _ => {
            for _ in 0..*dice.pick(&[1, 1, 1, 2, 4]) {
                let i = dice.below(objects.len());
                let other = objects[b].0.to_string();
                objects[i].1 = object(std::mem::take(&mut objects[i].1), &other, room, dice);
            }
        }
    }
    let mut out = b"%PDF-1.7\n%\xbf\xf7\xa2\xfe\n".to_vec();
    objects.sort_by_key(|o| o.0);
    objects.dedup_by_key(|o| o.0);
    let mut table = String::from("xref\n0 1\n0000000000 65535 f \n");
    for (id, body) in &objects {
        table.push_str(&format!("{id} 1\n{:010} 00000 n \n", out.len()));
        out.extend([id.to_string().as_bytes(), b" 0 obj", body, b"endobj\n"].concat());
    }
    let at = out.len();
    out.extend([table.as_bytes(), b"trailer <<", &trailer, b">>\nstartxref\n"].concat());
    out.extend(format!("{at}\n%%EOF\n").bytes());
    Some(out)
}

/// Change the dictionary of an object or the content of its stream, and give the stream its right length again.
fn object(body: Vec<u8>, other: &str, room: usize, dice: &mut Dice) -> Vec<u8> {
    let Some(at) = body.windows(7).position(|w| w == b"stream\n") else {
        return dictionary(body, other, room, dice);
    };
    let (head, stream) = body.split_at(at + 7);
    let Some(end) = stream.windows(9).rposition(|w| w == b"endstream") else {
        return dictionary(body, other, room, dice);
    };
    let (mut head, mut stream) = (head.to_vec(), stream[..end].to_vec());
    if dice.below(3) == 0 {
        head = dictionary(head, other, room, dice);
    } else if !stream.is_empty() {
        stream = match dice.below(8) {
            0..=2 => plain(stream, room),
            3 | 4 => number(stream, dice),
            5 => deep(stream, DEEPEST_PDF, dice),
            _ => lines(&stream, dice),
        };
    }
    if dice.below(16) > 0 {
        let length = format!("/Length {}", stream.len());
        head = LENGTH.replace(&head, length.as_bytes()).into_owned();
    }
    [&head, &stream, b"endstream\n".as_slice()].concat()
}

fn dictionary(body: Vec<u8>, other: &str, room: usize, dice: &mut Dice) -> Vec<u8> {
    if body.is_empty() {
        return plain(body, room);
    }
    match dice.below(8) {
        // A reference to some other object: a font that is a page, a page that is its own parent.
        0..=2 => {
            let all: Vec<_> = REFERENCE.captures_iter(&body).filter_map(|c| c.get(1)).map(|m| m.range()).collect();
            if all.is_empty() {
                return number(body, dice);
            }
            let place = dice.pick(&all).clone();
            [&body[..place.start], other.as_bytes(), &body[place.end..]].concat()
        }
        3 | 4 => number(body, dice),
        5 => deep(body, DEEPEST_PDF, dice),
        6 => lines(&body, dice),
        _ => plain(body, room),
    }
}
