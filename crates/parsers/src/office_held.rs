//! The XML parts of a package, inflated once for all who read them.
//!
//! One pass looks at the encoding of a part, others at what it hides, at its pictures and at its
//! charts. Then the shared reader opens the package again. Each of them inflated the same part anew.
//! Here the parts are inflated in one go and written behind the file, stored plainly, with a new
//! directory that finds them there. The result is an ordinary package. It starts with the bytes of
//! the file, so every other entry stays where it is. A part that a pass has changed is put in the
//! place of the old one in the same way. The file itself is not moved for it, see [`Joined`].
//!
//! A part moves only when its length and its checksum are right and its two headers agree about them.
//! Any other entry stays as the file holds it. Whatever else a header says is copied, so a reader
//! that compares the two finds what it always found.
//!
//! The list of the styles that a document does not use is blank in the part that is held: no reader
//! asks for it, and in most documents it is longer than the styles themselves.
//!
//! Where nobody asked for the pictures, a photo gives way to a few bytes in the same manner. The
//! shared reader inflated every one, held it and made a copy for each place that shows it. So does a
//! metafile, once its own words are read, see [`Drawings`].
use super::joined::{Joined, View, Zip};
use crate::{long_sheets::SEARCHED, pdf_ahead::Helpers, pictures::Said, threads};
use bytes::Bytes;
use doctwill_core::Limits;
use flate2::{Decompress, FlushDecompress};
use libdeflater::Decompressor;
use memchr::{memchr, memchr_iter, memmem};
use office_oxide::ir::{DocumentIR, Element};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    thread,
};
use zip::CompressionMethod;

/// A larger part is inflated while it is read, never held whole.
const PART: usize = 8 << 20;
/// All parts that are held together.
const TOTAL: usize = 32 << 20;
/// A larger photo stays: the shared reader has rules of its own for it.
const PHOTO: usize = 64 << 20;
/// A longer list of links is not searched for the layout of its slide.
const LIST: usize = 1 << 20;
/// The lengths of a local header, of a record of the directory and of the record behind them, each
/// without its names and comments (APPNOTE 4.3.7, 4.3.12 and 4.3.16).
const LOCAL: usize = 30;
const RECORD: usize = 46;
const END: usize = 22;
/// General purpose flags. The sizes of an entry may follow its data; the two bits before that one
/// tell how hard the writer tried, and the last one that the name is UTF-8.
const FOLLOWS: u16 = 1 << 3;
const KNOWN: u16 = 0b110 | FOLLOWS | 1 << 11;

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// The start of the directory and of each of its records. Nothing for a package that is anything but
/// ordinary: with a comment, with bytes in front of it or behind it, or with a directory that says
/// less than it holds.
fn directory(bytes: View<'_>) -> Option<(usize, Vec<usize>)> {
    let end = bytes.len().checked_sub(END)?;
    let tail = bytes.get(end..bytes.len())?;
    let count = u16_at(tail, 10)?;
    let start = u32_at(tail, 16)? as usize;
    if !tail.starts_with(b"PK\x05\x06\0\0\0\0")
        || u16_at(tail, 8)? != count
        || u16_at(tail, 20)? != 0
        || start + u32_at(tail, 12)? as usize != end
        // Every offset in a new directory has 32 bits too.
        || bytes.len() > i32::MAX as usize
    {
        return None;
    }
    let (mut records, mut at) = (Vec::with_capacity(count.into()), start);
    for _ in 0..count {
        let record = bytes.get(at..at + RECORD)?;
        if !record.starts_with(b"PK\x01\x02") {
            return None;
        }
        records.push(at);
        at += RECORD;
        for field in [28, 30, 32] {
            at += usize::from(u16_at(record, field)?);
        }
    }
    (at == end).then_some((start, records))
}

fn name(bytes: View<'_>, record: usize) -> Option<&[u8]> {
    let record = bytes.rest(record)?;
    let length = usize::from(u16_at(record, 28)?);
    record.get(RECORD..RECORD + length)
}

/// The local header that a record names, with the name and the extra fields in it.
fn header(bytes: View<'_>, record: usize) -> Option<Range<usize>> {
    let start = u32_at(bytes.rest(record)?, 42)? as usize;
    let header = bytes.get(start..start + LOCAL)?;
    let more = usize::from(u16_at(header, 26)?) + usize::from(u16_at(header, 28)?);
    let end = start + LOCAL + more;
    (header.starts_with(b"PK\x03\x04") && end <= bytes.len()).then_some(start..end)
}

/// A package whose entries move behind it.
struct Growing<'a> {
    /// The piece that stays as it is, and the one that grows.
    file: &'a [u8],
    more: Vec<u8>,
    directory: Vec<u8>,
}

impl<'a> Growing<'a> {
    /// The directory begins at `start`. Later passes put parts behind these: `spare` is room for them,
    /// so that they find it without a new place for all that is here. It costs nothing until then.
    fn new(file: &'a [u8], mut more: Vec<u8>, start: usize, room: usize, spare: usize) -> Self {
        let old = View::new(file, &more[..]).rest(start);
        let directory = old.unwrap_or_default().to_vec();
        let room = room + directory.len();
        if more.capacity() - more.len() < room {
            more.reserve_exact(room + spare);
        }
        Self {
            file,
            more,
            directory,
        }
    }

    fn len(&self) -> usize {
        self.file.len() + self.more.len()
    }

    /// Repeat the header of an entry at the end. Tells where it stands now.
    fn header(&mut self, header: &Range<usize>) -> usize {
        let at = self.len();
        match header.start.checked_sub(self.file.len()) {
            Some(start) => (self.more).extend_from_within(start..start + header.len()),
            None => (self.more).extend_from_slice(&self.file[header.clone()]),
        }
        at
    }

    /// Another text for an entry with this record and this header.
    fn part(&mut self, record: usize, header: &Range<usize>, text: &[u8]) {
        let at = self.header(header);
        self.more.extend_from_slice(text);
        self.stored(record, at, crc32fast::hash(text), text.len());
    }

    /// Both headers of an entry that is now stored at `at`. The checksum and the sizes stand in one
    /// row in either of them, behind the flags, the method and the times.
    fn stored(&mut self, record: usize, at: usize, crc: u32, size: usize) {
        let record = &mut self.directory[record..][..RECORD];
        let flags = u16::from_le_bytes([record[8], record[9]]) & !FOLLOWS;
        record[8..10].copy_from_slice(&flags.to_le_bytes());
        record[10..12].fill(0);
        record[16..20].copy_from_slice(&crc.to_le_bytes());
        for field in [20, 24] {
            record[field..field + 4].copy_from_slice(&(size as u32).to_le_bytes());
        }
        record[42..46].copy_from_slice(&(at as u32).to_le_bytes());
        let header = &mut self.more[at - self.file.len()..][..LOCAL];
        header[6..10].copy_from_slice(&record[8..12]);
        header[14..26].copy_from_slice(&record[16..28]);
    }

    /// The directory behind the entries. More of them can follow, with a directory of their own.
    fn close(&mut self) {
        let start = (self.len() as u32).to_le_bytes();
        let end = self.directory.len() - END;
        self.directory[end + 16..end + 20].copy_from_slice(&start);
        self.more.extend_from_slice(&self.directory);
    }

    fn finish(mut self) -> Vec<u8> {
        self.close();
        self.more
    }
}

/// A part in the file.
struct Entry {
    /// Its record, counted from the start of the directory.
    record: usize,
    /// Its header, and the data right behind that.
    header: Range<usize>,
    deflated: bool,
    packed: usize,
    size: usize,
    crc: u32,
    /// Whether it is called a metafile.
    drawing: bool,
}

impl Entry {
    /// Its data as the file holds it.
    fn data<'a>(&self, bytes: View<'a>) -> &'a [u8] {
        let data = bytes.get(self.header.end..self.header.end + self.packed);
        data.unwrap_or_default()
    }
}

/// The parts of a package that are worth holding.
pub(super) struct Parts {
    entries: Vec<Entry>,
    directory: usize,
}

/// The XML parts, without those that no pass reads or reads only the start of. They can be long.
fn wanted(name: &[u8]) -> bool {
    const FOLDERS: [&[u8]; 4] = [
        b"customXml/",
        b"xl/pivotCache/",
        b"ppt/notesMasters/",
        b"ppt/handoutMasters/",
    ];
    const PARTS: [&[u8]; 7] = [
        b"xl/calcChain.xml",
        b"word/fontTable.xml",
        b"word/stylesWithEffects.xml",
        b"word/webSettings.xml",
        b"ppt/presProps.xml",
        b"ppt/tableStyles.xml",
        b"ppt/viewProps.xml",
    ];
    let ends = |end: &[u8]| {
        let start = name.len().checked_sub(end.len());
        start.is_some_and(|at| name[at..].eq_ignore_ascii_case(end))
    };
    (ends(b".xml") || ends(b".rels") || ends(b".vml"))
        && !FOLDERS.iter().any(|folder| name.starts_with(folder))
        && !PARTS.contains(&name)
}

/// The files in folders of this name that a list of links names.
fn links<'a>(list: &'a [u8], folder: &[u8]) -> impl Iterator<Item = &'a [u8]> {
    let values = list.split(|b| matches!(b, b'"' | b'\''));
    values.filter_map(move |value| {
        let slash = value.iter().rposition(|&b| b == b'/')?;
        value[..slash]
            .ends_with(folder)
            .then(|| &value[slash + 1..])
    })
}

/// The layouts and the theme that the slides and the list of them link to. A template brings a dozen
/// layouts, and nobody reads one that no slide uses.
fn used(bytes: View<'_>, directory: usize, records: &[usize]) -> HashSet<Vec<u8>> {
    let mut files = HashSet::new();
    let (mut inflate, mut list) = (Decompressor::new(), Vec::new());
    for &at in records {
        let name = name(bytes, at).unwrap_or_default();
        if !name.starts_with(b"ppt/slides/_rels/") && name != b"ppt/_rels/presentation.xml.rels" {
            continue;
        }
        let Some(entry) = entry(bytes, directory, at, LIST) else {
            continue;
        };
        let mut text = entry.data(bytes);
        if entry.deflated {
            list.resize(entry.size, 0);
            if inflate.deflate_decompress(text, &mut list) != Ok(entry.size) {
                continue;
            }
            text = &list;
        }
        for folder in [&b"slideLayouts"[..], b"theme"] {
            files.extend(links(text, folder).map(<[u8]>::to_vec));
        }
    }
    files
}

/// Whether an entry is a layout or a theme of a presentation, or its links, that is not `used`.
fn spare(name: &[u8], used: &HashSet<Vec<u8>>) -> bool {
    let folders = [&b"ppt/slideLayouts/"[..], b"ppt/theme/"];
    let mut files = folders
        .iter()
        .filter_map(|folder| name.strip_prefix(*folder));
    files.next().is_some_and(|file| {
        let file = file.strip_prefix(b"_rels/").unwrap_or(file);
        !used.contains(file.strip_suffix(b".rels").unwrap_or(file))
    })
}

/// An entry of this size at most that can move, by its record. Its text is held, so it is no larger
/// than one that is read.
fn entry(bytes: View<'_>, directory: usize, at: usize, most: usize) -> Option<Entry> {
    let entry = any(bytes, directory, at, most)?;
    let allowed = crate::tree::allowed(entry.packed as u64);
    (entry.size as u64 <= allowed).then_some(entry)
}

/// The same for data that nobody holds. A drawing of a few lines packs to next to nothing.
fn any(bytes: View<'_>, directory: usize, at: usize, most: usize) -> Option<Entry> {
    let record = bytes.get(at..at + RECORD)?;
    let (flags, method) = (u16_at(record, 8)?, u16_at(record, 10)?);
    if !matches!(method, 0 | 8) || flags & !KNOWN != 0 {
        return None;
    }
    let crc = u32_at(record, 16)?;
    let (packed, size) = (u32_at(record, 20)?, u32_at(record, 24)?);
    if size as usize > most || method == 0 && packed != size {
        return None;
    }
    let header = header(bytes, at)?;
    let local = bytes.get(header.clone())?;
    let agree = [(14, crc), (18, packed), (22, size)]
        .into_iter()
        .all(|(at, value)| match u32_at(local, at) {
            Some(0) if flags & FOLLOWS != 0 => true,
            said => said == Some(value),
        });
    let packed = packed as usize;
    let sound = local[6..10] == record[8..12] && agree && header.end + packed <= directory;
    sound.then_some(Entry {
        record: at - directory,
        header,
        deflated: method == 8,
        packed,
        size: size as usize,
        crc,
        drawing: false,
    })
}

/// How long the XML parts in these folders are together, if the package is an ordinary one.
pub(super) fn markup(bytes: View<'_>, folders: &[&[u8]]) -> Option<u64> {
    let (_, records) = directory(bytes)?;
    let mut total = 0;
    for at in records {
        let name = name(bytes, at)?;
        if name.ends_with(b".xml") && folders.iter().any(|folder| name.starts_with(folder)) {
            total += u64::from(u32_at(bytes.rest(at)?, 24)?);
        }
    }
    Some(total)
}

/// The parts worth holding, if there are any.
pub(super) fn find(bytes: &[u8]) -> Option<Parts> {
    let bytes = View::from(bytes);
    let (directory, records) = directory(bytes)?;
    let mut total = 0;
    let used = used(bytes, directory, &records);
    let entries: Vec<_> = records
        .into_iter()
        .filter(|&at| name(bytes, at).is_some_and(|name| wanted(name) && !spare(name, &used)))
        .filter_map(|at| entry(bytes, directory, at, PART))
        .filter(|entry| {
            let fits = entry.deflated && total + entry.size <= TOTAL;
            total += if fits { entry.size } else { 0 };
            fits
        })
        .collect();
    (!entries.is_empty()).then_some(Parts { entries, directory })
}

impl Parts {
    /// The package with these parts stored behind the file.
    pub fn hold(&self, file: Bytes) -> Joined<Bytes> {
        // Most passes change some of these parts, and hardly any changes one twice.
        let spare = self.entries.iter().map(|e| e.size).sum();
        let more = self.behind(&file, Vec::new(), spare, self.threads());
        Joined::new(file, more.into())
    }

    /// The same package in one buffer, for readers that ask for that.
    pub fn hold_together(&self, file: Bytes) -> Vec<u8> {
        let directory = file.len() - self.directory;
        let mut whole = Vec::with_capacity(file.len() + self.room() + directory);
        whole.extend_from_slice(&file);
        drop(file);
        self.behind(&[], whole, 0, self.threads())
    }

    /// How many threads more pay for these parts.
    fn threads(&self) -> usize {
        const EACH: usize = 192 << 10;
        let sizes = self.entries.iter().map(|entry| entry.size);
        sizes.sum::<usize>() / EACH
    }

    fn room(&self) -> usize {
        let sizes = self.entries.iter().map(|e| e.header.len() + e.size);
        sizes.sum()
    }

    fn behind(&self, file: &[u8], more: Vec<u8>, spare: usize, threads: usize) -> Vec<u8> {
        let mut to = Growing::new(file, more, self.directory, self.room(), spare);
        let start = to.more.len();
        if threads > 0
            && let Some(sums) = self.at_once(file, &mut to.more, threads)
        {
            let mut at = file.len() + start;
            for (entry, crc) in self.entries.iter().zip(sums) {
                to.stored(entry.record, at, crc, entry.size);
                at += entry.header.len() + entry.size;
            }
            return to.finish();
        }
        to.more.truncate(start);
        let mut inflate = Decompressor::new();
        for entry in &self.entries {
            let at = to.header(&entry.header);
            let start = to.more.len();
            to.more.resize(start + entry.size, 0);
            let (more, part) = to.more.split_at_mut(start);
            let before = View::new(to.file, more);
            match self.inflate(entry, before, part, &mut inflate) {
                Some(crc) => to.stored(entry.record, at, crc, entry.size),
                None => to.more.truncate(at - to.file.len()),
            }
        }
        to.finish()
    }

    /// The headers and the parts one behind the other, by several threads. Their checksums, unless one
    /// of them is not whole: no gap is left for that one, so every part behind it has another place.
    fn at_once(&self, file: &[u8], more: &mut Vec<u8>, threads: usize) -> Option<Vec<u32>> {
        let start = more.len();
        more.resize(start + self.room(), 0);
        let (before, mut rest) = more.split_at_mut(start);
        let before = View::new(file, before);
        let mut places = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let (place, behind) = rest.split_at_mut(entry.header.len() + entry.size);
            places.push(Mutex::new(place));
            rest = behind;
        }
        let part = |inflate: &mut Decompressor, n: usize| {
            let entry = &self.entries[n];
            let mut place = places[n].lock().map_err(|_| ())?;
            let (header, part) = place.split_at_mut(entry.header.len());
            header.copy_from_slice(before.get(entry.header.clone()).ok_or(())?);
            self.inflate(entry, before, part, inflate).ok_or(())
        };
        threads::each(self.entries.len(), threads, Decompressor::new, part).ok()
    }

    /// A part as it is held, in the room for it, and its checksum. Nothing if it is not whole.
    fn inflate(
        &self,
        entry: &Entry,
        before: View<'_>,
        part: &mut [u8],
        inflate: &mut Decompressor,
    ) -> Option<u32> {
        let length = inflate.deflate_decompress(entry.data(before), part);
        if length != Ok(entry.size) || crc32fast::hash(part) != entry.crc {
            return None;
        }
        if name(before, self.directory + entry.record) == Some(b"word/styles.xml")
            && let Some(unused) = latent(part)
        {
            part[unused].fill(b' ');
            return Some(crc32fast::hash(part));
        }
        Some(entry.crc)
    }
}

/// The entries of the table that says how Word lists the styles it knows and the document does not have
/// (ISO 29500-1, 17.7.4.6). Nothing unless they are all of the plain form that every reader passes
/// over: a table with anything else in it stays as it is.
fn latent(styles: &[u8]) -> Option<Range<usize>> {
    const LONGEST: usize = 64 << 10;
    const ENTRY: &[u8] = b"<w:lsdException";
    const SAID: [&[u8]; 6] = [
        b"w:name=\"",
        b"w:locked=\"",
        b"w:semiHidden=\"",
        b"w:unhideWhenUsed=\"",
        b"w:qFormat=\"",
        b"w:uiPriority=\"",
    ];
    let space = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | b'\n');
    let from = memmem::find(styles, b"<w:latentStyles ")?;
    let start = from + memchr(b'>', &styles[from..])? + 1;
    let rest = &styles[start..styles.len().min(start + LONGEST)];
    let table = &rest[..memmem::find(rest, b"</w:latentStyles>")?];
    // Checked for all of them at once: no letter beyond ASCII, no reference and no control character.
    let plain = |ok, b: &u8| ok & (matches!(b, b' '..=b'~') & (*b != b'&') | space(b));
    let behind_a_tag = styles[..from].trim_ascii_end().ends_with(b">");
    if !behind_a_tag || styles[start - 2] == b'/' || !table.iter().fold(true, plain) {
        return None;
    }
    let (mut left, mut entries) = (table.trim_ascii_start(), 0);
    while !left.is_empty() {
        left = left.strip_prefix(ENTRY)?;
        entries += 1;
        let mut said = [false; SAID.len()];
        loop {
            let next = left.trim_ascii_start();
            if let Some(behind) = next.strip_prefix(b"/>") {
                left = behind.trim_ascii_start();
                break;
            }
            // Two letters tell which name it can be.
            let letters = next.get(2..4)?;
            let known = SAID.iter().position(|name| name[2..4] == *letters)?;
            let value = next.strip_prefix(SAID[known])?;
            // Two of one name, or two without a space between them, are not XML.
            if next.len() == left.len() || std::mem::replace(&mut said[known], true) {
                return None;
            }
            // Most values are one digit.
            left = &value[value.iter().position(|b| *b == b'"')? + 1..];
        }
    }
    // None within a value either.
    let tags = memchr_iter(b'<', table).count();
    (entries > 0 && tags == entries).then_some(start..start + table.len())
}

/// What is left of a photo that nobody looks at: its first bytes, its checksum and its length. So two
/// headers with the same words still differ if their photos do.
const START: usize = 16;
const LEFT: usize = START + 4 + 8;

/// Only recognize the short representations written by this pass. An
/// arbitrary 28-byte file does not identify another member of the package.
#[derive(Default)]
pub(crate) struct ShortPictures(HashMap<[u8; LEFT], crate::picture_signs::File>);

impl ShortPictures {
    pub fn original(&self, data: &[u8]) -> Option<crate::picture_signs::File> {
        let short: &[u8; LEFT] = data.try_into().ok()?;
        self.0.get(short).copied()
    }
}

fn left(photo: &[u8], crc: u32, size: usize) -> Option<[u8; LEFT]> {
    let mut left = [0; LEFT];
    left[..START].copy_from_slice(photo.get(..START)?);
    left[START..START + 4].copy_from_slice(&crc.to_le_bytes());
    left[START + 4..].copy_from_slice(&(size as u64).to_le_bytes());
    Some(left)
}

/// Whether this is a list of links where the shared reader finds pictures.
fn lists(name: &[u8]) -> bool {
    const LISTS: [&[u8]; 4] = [
        b"ppt/slides/_rels/",
        b"ppt/slideLayouts/_rels/",
        b"ppt/slideMasters/_rels/",
        b"word/_rels/",
    ];
    LISTS.iter().any(|folder| name.starts_with(folder))
}

/// The name of a picture or a film in its folder.
pub(crate) fn picture(name: &[u8]) -> Option<&[u8]> {
    let folders = [
        &b"ppt/media/"[..],
        b"word/media/",
        b"xl/media/",
        b"Pictures/",
    ];
    folders.iter().find_map(|folder| name.strip_prefix(*folder))
}

/// How much of the pictures of a package counts against `max_archive_bytes`. No reader holds them
/// together, or [`Photos::rest`] and [`within`] see to that. But somebody may look at each of them, and
/// that has to end.
pub(crate) fn counted(pictures: u64, limits: &Limits) -> u64 {
    let most = (limits.max_archive_bytes as u64).saturating_mul(SEARCHED);
    if pictures <= most { 0 } else { pictures }
}

/// The size of the pictures that the shared reader unpacks, without those that give way. It opens no
/// film, and no picture of a layout that no slide uses. Nothing if a list of links cannot tell.
fn rest(bytes: View<'_>, gone: &HashSet<usize>) -> Option<u64> {
    let (directory, records) = directory(bytes)?;
    let layouts = used(bytes, directory, &records);
    let (mut pictures, mut others) = (HashSet::new(), HashSet::new());
    let (mut inflate, mut room) = (Decompressor::new(), Vec::new());
    for &at in &records {
        let name = name(bytes, at)?;
        if !lists(name) {
            continue;
        }
        let list = entry(bytes, directory, at, PART)?;
        let list = list.whole(list.data(bytes), &mut inflate, &mut room)?;
        for tag in list.split(|&b| b == b'<') {
            let mut values = tag.split(|b| matches!(b, b'"' | b'\''));
            let shown = values.any(|value| value.ends_with(b"/image")) && !spare(name, &layouts);
            let files = if shown { &mut pictures } else { &mut others };
            files.extend(links(tag, b"media").map(<[u8]>::to_vec));
        }
    }
    let mut total = 0;
    for at in records {
        if let Some(file) = picture(name(bytes, at)?)
            && !gone.contains(&(at - directory))
            && (pictures.contains(file) || !others.contains(file))
        {
            total += u64::from(u32_at(bytes.rest(at)?, 24)?);
        }
    }
    Some(total)
}

/// The start of the directory, and the photos that a slide, a layout or a document links to. The
/// shared reader opens no others. The lists of links are read where they are held as plain text.
fn photos(bytes: View<'_>) -> Option<(usize, Vec<Entry>)> {
    const KINDS: [&[u8]; 11] = [
        b"png", b"jpg", b"jpeg", b"jpe", b"jfif", b"gif", b"bmp", b"tif", b"tiff", b"webp", b"svg",
    ];
    const DRAWINGS: [&[u8]; 5] = [b"emf", b"wmf", b"emz", b"wmz", b"svg"];
    let (directory, records) = directory(bytes)?;
    let mut linked = HashSet::new();
    for &at in &records {
        if lists(name(bytes, at)?)
            && let Some(list) = entry(bytes, directory, at, PART).filter(|list| !list.deflated)
        {
            linked.extend(links(list.data(bytes), b"media"));
        }
    }
    let photo = |at: usize| {
        let file = picture(name(bytes, at)?)?;
        let kind = file.rsplit(|&b| b == b'.').next()?;
        let one = |kinds: &[&[u8]]| kinds.iter().any(|known| kind.eq_ignore_ascii_case(known));
        let drawing = one(&DRAWINGS);
        let known = (drawing || one(&KINDS)) && linked.contains(file);
        let entry = known.then(|| any(bytes, directory, at, PHOTO)).flatten()?;
        Some(Entry { drawing, ..entry })
    };
    let photos: Vec<_> = records.into_iter().filter_map(photo).collect();
    (!photos.is_empty()).then_some((directory, photos))
}

/// What is left of the photos of a file. Threads look at them while the text is read: the photos make
/// up most of a large file.
pub(super) struct Photos(Arc<Album>);

struct Album {
    file: Bytes,
    limits: Limits,
    photos: Vec<Entry>,
    /// Nothing for a picture that stays: one that may hold text of its own under the name of a photo,
    /// and one that is not whole. The shared reader tells what is wrong with that.
    left: Vec<OnceLock<Option<[u8; LEFT]>>>,
    /// The metafiles among them, by what tells one from another.
    drawings: HashMap<(u32, usize), Spoken>,
    /// The first photo that nobody has taken yet.
    next: AtomicUsize,
}

/// A metafile: its place among the photos, and what it says as soon as a thread has read it.
struct Spoken {
    at: usize,
    words: OnceLock<Option<Words>>,
}

/// The words of a metafile, without any crop.
pub(crate) struct Words {
    pub kind: doctwill_core::Format,
    pub said: Said,
    pub sha256: String,
}

impl Album {
    fn look(&self) {
        let (mut inflate, mut room) = (Decompressor::new(), Vec::new());
        loop {
            let next = self.next.fetch_add(1, Relaxed);
            let Some((photo, place)) = self.photos.get(next).zip(self.left.get(next)) else {
                return;
            };
            let data = photo.data(self.file[..].into());
            // Somebody waits for each photo that is taken, and for the words of each metafile.
            let left = doctwill_core::quietly(|| photo.left(data, &mut inflate, &mut room));
            let left = left.unwrap_or_default();
            let _ = place.set(left);
            if let Some(drawing) = self.drawings.get(&photo.key()).filter(|_| photo.drawing) {
                let whole = left.map(|_| match photo.deflated {
                    true => &room[..photo.size],
                    false => data,
                });
                let read = || whole.and_then(|whole| Words::read(whole, &self.limits));
                let _ = drawing
                    .words
                    .set(doctwill_core::quietly(read).unwrap_or_default());
            }
        }
    }
}

impl Words {
    fn read(bytes: &[u8], limits: &Limits) -> Option<Self> {
        let (kind, said) = crate::pictures::said(bytes, limits, None).ok()??;
        (!said.nothing()).then(|| Self {
            kind,
            said,
            sha256: doctwill_core::sha256(bytes),
        })
    }
}

/// The metafiles of a package whose bytes gave way, by what is left of them. Threads read their words
/// beside the text of the file: a drawing can be larger than all of that.
#[derive(Clone)]
pub(crate) struct Drawings(Arc<Album>);

/// One of them.
pub(crate) struct Drawing<'a> {
    album: &'a Album,
    drawing: &'a Spoken,
}

impl Drawings {
    pub fn find(&self, left: &[u8]) -> Option<Drawing<'_>> {
        let left: &[u8; LEFT] = left.try_into().ok()?;
        let crc = u32_at(left, START)?;
        let size = u64::from_le_bytes(left[START + 4..].try_into().ok()?);
        let key = (crc, usize::try_from(size).ok()?);
        let drawing = self.0.drawings.get(&key)?;
        // Every photo is taken by now, but a thread may not be done with its last one.
        let same = self.0.left[drawing.at].wait().as_ref() == Some(left);
        same.then_some(Drawing {
            album: &self.0,
            drawing,
        })
    }
}

impl<'a> Drawing<'a> {
    pub fn size(&self) -> usize {
        self.album.photos[self.drawing.at].size
    }

    /// Nothing if it has no words of its own.
    pub fn words(&self) -> Option<&'a Words> {
        self.drawing.words.wait().as_ref()
    }

    /// Its own bytes, for the words that a crop leaves.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        let photo = &self.album.photos[self.drawing.at];
        let data = photo.data(self.album.file[..].into());
        let mut room = Vec::new();
        let whole = photo.whole(data, &mut Decompressor::new(), &mut room)?;
        Some(whole.to_vec())
    }
}

impl Entry {
    /// What tells one metafile from another.
    fn key(&self) -> (u32, usize) {
        (self.crc, self.size)
    }

    fn left(
        &self,
        data: &[u8],
        inflate: &mut Decompressor,
        room: &mut Vec<u8>,
    ) -> Option<[u8; LEFT]> {
        let photo = self.whole(data, inflate, room)?;
        let fits = match self.drawing {
            true => crate::pictures::is_drawing(photo),
            false => !crate::pictures::may_say(photo),
        };
        fits.then(|| left(photo, self.crc, self.size)).flatten()
    }

    /// Its bytes, if they are what the directory says.
    fn whole<'a>(
        &self,
        data: &'a [u8],
        inflate: &mut Decompressor,
        room: &'a mut Vec<u8>,
    ) -> Option<&'a [u8]> {
        let mut photo = data;
        if self.deflated {
            if room.len() < self.size {
                room.resize(self.size, 0);
            }
            let room = &mut room[..self.size];
            if inflate.deflate_decompress(data, room) != Ok(self.size) {
                return None;
            }
            photo = room;
        }
        (crc32fast::hash(photo) == self.crc).then_some(photo)
    }

    /// What is left of it by its first bytes alone, if it is whole. Only for a kind that they tell: no
    /// such photo holds text of its own.
    fn guess(&self, data: &[u8], inflate: &mut Decompress) -> Option<[u8; LEFT]> {
        use doctwill_core::Format::{Emf, Gif, Jpeg, Png, Tiff, Wmf};
        /// So many bytes tell a metafile.
        const HEAD: usize = 48;
        let (short, long);
        let start: &[u8] = if self.drawing {
            long = self.start::<HEAD>(data, inflate)?;
            &long
        } else {
            short = self.start::<START>(data, inflate)?;
            &short
        };
        let known = match crate::pictures::identify(start) {
            Some(Gif | Jpeg | Png | Tiff) => !self.drawing,
            Some(Emf | Wmf) => self.drawing,
            _ => false,
        };
        known.then(|| left(start, self.crc, self.size)).flatten()
    }

    /// Its first bytes.
    fn start<const N: usize>(&self, data: &[u8], inflate: &mut Decompress) -> Option<[u8; N]> {
        if !self.deflated {
            return data.get(..N)?.try_into().ok();
        }
        let mut start = [0; N];
        inflate.reset(false);
        let done = inflate.decompress(data, &mut start, FlushDecompress::None);
        (done.is_ok() && inflate.total_out() == N as u64).then_some(start)
    }
}

impl Photos {
    /// For as many bytes one more thread pays.
    const EACH: usize = 512 << 10;

    /// The photos of a package that holds its lists of links.
    pub fn look(package: &Joined<Bytes>, limits: &Limits) -> Self {
        // No pass holds a photo or changes one, so they stand in the file.
        let size = package.file.len();
        let photos = photos(package.view()).map_or(Vec::new(), |(_, photos)| photos);
        let mut photos: Vec<_> = (photos.into_iter())
            .filter(|photo| photo.header.end + photo.packed <= size)
            .collect();
        // What is left of a metafile has to tell which one it was. Two that nobody can tell apart stay.
        let file = View::from(&package.file[..]);
        let (mut drawings, mut alike) = (HashMap::new(), HashSet::new());
        for (at, photo) in photos.iter().enumerate().filter(|(_, photo)| photo.drawing) {
            let first = *drawings.entry(photo.key()).or_insert(at);
            if photos[first].data(file) != photo.data(file) {
                alike.insert(photo.key());
            }
        }
        if !alike.is_empty() {
            photos.retain(|photo| !photo.drawing || !alike.contains(&photo.key()));
        }
        drawings.clear();
        for (at, photo) in photos.iter().enumerate().filter(|(_, photo)| photo.drawing) {
            drawings.entry(photo.key()).or_insert(at);
        }
        let drawings = drawings.into_iter();
        let drawings = drawings.map(|(key, at)| {
            let words = OnceLock::new();
            (key, Spoken { at, words })
        });
        // A photo that is stored takes hardly any time.
        let sizes = photos
            .iter()
            .map(|photo| match photo.deflated || photo.drawing {
                true => photo.size,
                false => photo.size / 16,
            });
        let wanted = (sizes.sum::<usize>() / Self::EACH).min(photos.len());
        let album = Arc::new(Album {
            file: package.file.clone(),
            limits: *limits,
            left: photos.iter().map(|_| OnceLock::new()).collect(),
            drawings: drawings.collect(),
            photos,
            next: AtomicUsize::new(0),
        });
        for _ in 0..wanted {
            let helper = Helpers::claim(1);
            if helper.0 == 0 {
                break;
            }
            let album = album.clone();
            let look = move || {
                let _helper = helper;
                album.look();
            };
            // Without a thread the reader looks at all photos alone.
            if thread::Builder::new().spawn(look).is_err() {
                break;
            }
        }
        Self(album)
    }

    /// The size of the pictures that the shared reader still unpacks. Waits for all looks.
    pub fn rest(&self, package: &Joined<Bytes>) -> Option<u64> {
        let album = &self.0;
        album.look();
        let photos = album.photos.iter().zip(&album.left);
        let gone = photos.filter(|(_, left)| left.wait().is_some());
        rest(
            package.view(),
            &gone.map(|(photo, _)| photo.record).collect(),
        )
    }

    fn find(&self, photo: &Entry) -> Option<usize> {
        let album = &self.0;
        let place = album
            .photos
            .binary_search_by_key(&photo.record, |p| p.record);
        place
            .ok()
            .filter(|&n| album.photos[n].header == photo.header)
    }
}

impl Drop for Photos {
    /// Nobody needs those that are not taken yet.
    fn drop(&mut self) {
        self.0.next.store(usize::MAX / 2, Relaxed);
    }
}

/// Photos that gave way before anybody had looked at all of their bytes.
pub(super) struct Guesses {
    pub short: ShortPictures,
    looked: Photos,
    /// The number of each and what is left of it.
    guessed: Vec<(usize, [u8; LEFT])>,
}

impl Guesses {
    /// The metafiles among them. Or the photos, if one of them is not what its first bytes say: it is
    /// damaged, and the shared reader has to see it as the file holds it. Waits for the threads that
    /// look at them.
    pub fn check(self) -> Result<Option<Drawings>, Photos> {
        let album = &self.looked.0;
        let drawn = !album.drawings.is_empty();
        if drawn || !self.guessed.is_empty() {
            album.look();
        }
        let right = |(n, left): &(usize, _)| *album.left[*n].wait() == Some(*left);
        if !self.guessed.iter().all(right) {
            return Err(self.looked);
        }
        Ok(drawn.then(|| Drawings(album.clone())))
    }
}

/// The package with a few bytes in the place of each photo. It starts with the package as it was. The
/// photos that are still being looked at are taken for whole if `guess` allows that.
pub(super) fn thin(
    package: Joined<Bytes>,
    looked: Option<Photos>,
    limits: &Limits,
    guess: bool,
) -> (Joined<Bytes>, Option<Guesses>) {
    // A repaired copy has its photos in other places.
    let looked = looked.filter(|looked| looked.0.file.as_ptr() == package.file.as_ptr());
    let looked = looked.unwrap_or_else(|| Photos::look(&package, limits));
    let Some((directory, photos)) = photos(package.view()) else {
        return (package, None);
    };
    if !guess {
        looked.0.look();
    }
    let room = photos.iter().map(|photo| photo.header.len() + LEFT).sum();
    let Joined { file, more, .. } = package;
    let mut to = Growing::new(&file, more.into(), directory, room, 0);
    let (mut inflate, mut room) = (Decompressor::new(), Vec::new());
    let (mut start, mut guessed) = (Decompress::new(false), Vec::new());
    let mut short = ShortPictures::default();
    for photo in &photos {
        let data = photo.data(View::new(to.file, &to.more));
        let place = looked.find(photo);
        // Only there somebody has read the words of a metafile.
        if photo.drawing && place.is_none() {
            continue;
        }
        let left = match place.and_then(|n| looked.0.left[n].get()) {
            Some(left) => *left,
            // Without a place a pass has linked it since. The others are looked at beside this.
            None => match place.filter(|_| guess).zip(photo.guess(data, &mut start)) {
                Some((n, left)) => {
                    guessed.push((n, left));
                    Some(left)
                }
                None => photo.left(data, &mut inflate, &mut room),
            },
        };
        if let Some(left) = left {
            short.0.insert(left, (photo.crc, photo.size as u64));
            let at = to.header(&photo.header);
            to.more.extend_from_slice(&left);
            to.stored(photo.record, at, crc32fast::hash(&left), LEFT);
        }
    }
    let more = to.finish();
    let package = Joined::new(file, more.into());
    (
        package,
        Some(Guesses {
            looked,
            guessed,
            short,
        }),
    )
}

/// The size of all pictures that the tree of a document holds, each as often as it is drawn.
pub(super) fn drawn(ir: &DocumentIR) -> u64 {
    let mut open = Vec::new();
    for section in &ir.sections {
        let margins = [
            &section.header,
            &section.first_page_header,
            &section.even_page_header,
            &section.footer,
            &section.first_page_footer,
            &section.even_page_footer,
        ];
        open.push(section.elements.as_slice());
        open.extend(margins.into_iter().flatten().map(|part| &part.content[..]));
    }
    let (mut total, mut lists) = (0u64, Vec::new());
    while let Some(elements) = open.pop() {
        for element in elements {
            match element {
                Element::Image(image) => {
                    let data = image.data.as_deref().unwrap_or_default();
                    total = total.saturating_add(data.len() as u64);
                }
                Element::TextBox(text) => open.push(&text.content),
                Element::Footnote(note) | Element::Endnote(note) => open.push(&note.content),
                Element::Table(table) => {
                    let cells = table.rows.iter().flat_map(|row| &row.cells);
                    open.extend(cells.map(|cell| cell.content.as_slice()));
                }
                Element::List(list) => lists.push(list),
                _ => {}
            }
        }
        while let Some(list) = lists.pop() {
            open.extend(list.items.iter().map(|item| item.content.as_slice()));
            lists.extend(list.items.iter().filter_map(|item| item.nested.as_ref()));
        }
    }
    total
}

/// The package with a sign in the place of each photo for which those before it leave no room. Nothing
/// if the other pictures have none.
pub(super) fn within(package: Joined<Bytes>, room: u64) -> Option<Joined<Bytes>> {
    let (directory, _) = directory(package.view())?;
    let photos = photos(package.view()).map_or(Vec::new(), |(_, photos)| photos);
    let gone = photos.iter().map(|photo| photo.record).collect();
    let mut left = room.checked_sub(rest(package.view(), &gone)?)?;
    let Joined { file, more, .. } = package;
    let mut to = Growing::new(&file, more.into(), directory, 0, 0);
    let mut inflate = Decompress::new(false);
    for photo in &photos {
        match left.checked_sub(photo.size as u64) {
            Some(rest) => left = rest,
            None => {
                let data = photo.data(View::new(to.file, &to.more));
                let start = photo.start::<START>(data, &mut inflate)?;
                let sign = self::left(&start, photo.crc, photo.size)?;
                let at = to.header(&photo.header);
                to.more.extend_from_slice(&sign);
                to.stored(photo.record, at, crc32fast::hash(&sign), LEFT);
            }
        }
    }
    let more = to.finish();
    Some(Joined::new(file, more.into()))
}

/// Whether this is what is left of a photo.
pub(crate) fn gave_way(photo: &[u8]) -> bool {
    let size = (photo.len() == LEFT).then(|| &photo[START + 4..]);
    let size = size.and_then(|size| Some(u64::from_le_bytes(size.try_into().ok()?)));
    size.is_some_and(|size| size > LEFT as u64)
}

/// Where the entries stand that changed parts take the place of.
pub(crate) struct Places {
    /// The record, counted from the start of the directory, the header and the name of each.
    entries: Vec<(usize, Range<usize>, String)>,
    directory: usize,
}

/// The entries with the names of these parts, if a package has them all and is an ordinary one that
/// needs no other change: every name is there once and in UTF-8, and every entry can be read.
pub(crate) fn places(zip: &mut Zip<'_>, parts: &HashMap<String, String>) -> Option<Places> {
    if zip.has_duplicate_names() {
        return None;
    }
    let bytes = zip.clone().into_inner();
    let (directory, _) = directory(bytes)?;
    let mut entries = Vec::with_capacity(parts.len());
    for i in 0..zip.len() {
        let file = zip.by_index_raw(i).ok()?;
        let name = file.name().ok()?;
        let plain = [CompressionMethod::Stored, CompressionMethod::Deflated];
        if file.encrypted()
            || name.as_bytes() != file.name_raw()
            || !plain.contains(&file.compression())
            || file.data_start()?.checked_add(file.compressed_size())? > directory as u64
        {
            return None;
        }
        if parts.contains_key(name.as_ref()) {
            let at = usize::try_from(file.central_header_start()).ok()?;
            // Sizes of 64 bits stand in an extra field.
            let record = bytes.rest(at)?;
            if [20, 24]
                .iter()
                .any(|field| u32_at(record, *field) == Some(u32::MAX))
            {
                return None;
            }
            let record = at.checked_sub(directory)?;
            entries.push((record, header(bytes, at)?, name.into_owned()));
        }
    }
    (entries.len() == parts.len()).then_some(Places { entries, directory })
}

impl Places {
    /// The package with the changed parts. The old ones are in its bytes, but no longer in its
    /// directory.
    pub fn put(&self, package: Joined<Bytes>, parts: &HashMap<String, String>) -> Joined<Bytes> {
        let texts = self.entries.iter();
        let room = texts.map(|(_, header, name)| header.len() + parts[name].len());
        let Joined { file, more, .. } = package;
        let mut to = Growing::new(&file, more.into(), self.directory, room.sum(), 0);
        for (record, header, name) in &self.entries {
            to.part(*record, header, parts[name].as_bytes());
        }
        let more = to.finish();
        Joined::new(file, more.into())
    }

    /// Copies of the package that have each another text in the place of these parts. They stand one
    /// behind the other and share all else. The package itself still ends where it did.
    pub fn copies(&self, package: &mut Joined<Bytes>, texts: &[String]) -> Vec<Joined<Bytes>> {
        let Joined { file, more, .. } = std::mem::take(package);
        let (own, directory) = (more.len(), file.len() + more.len() - self.directory);
        let headers: usize = self.entries.iter().map(|(_, header, _)| header.len()).sum();
        let sizes = texts
            .iter()
            .map(|text| headers + text.len() * self.entries.len());
        let room = sizes.map(|size| size + directory).sum();
        let mut to = Growing::new(&file, more.into(), self.directory, room, 0);
        let mut ends = Vec::with_capacity(texts.len());
        for text in texts {
            for (record, header, _) in &self.entries {
                to.part(*record, header, text.as_bytes());
            }
            to.close();
            ends.push(to.more.len());
        }
        let more = Bytes::from(to.more);
        *package = Joined::new(file.clone(), more.slice(..own));
        let copy = |end| Joined::new(file.clone(), more.slice(..end));
        ends.into_iter().map(copy).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Read, Write};
    use zip::{ZipArchive, ZipWriter, read::ZipReadOptions, write::SimpleFileOptions};

    fn package() -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let stored = packed.compression_method(CompressionMethod::Stored);
        for (name, body, options) in [
            ("[Content_Types].xml", "<Types/>".repeat(40), packed),
            (
                "word/document.xml",
                "<w:p>合計 12.5</w:p>".repeat(900),
                packed,
            ),
            ("word/media/image1.emf", "record".repeat(400), packed),
            ("word/styles.xml", "<w:style/>".repeat(70), packed),
            ("word/plain.xml", "<w:p/>".to_owned(), stored),
            ("customXml/item1.xml", "<x/>".repeat(300), packed),
            (
                "word/_rels/document.xml.rels",
                "<Relationships/>".repeat(9),
                packed,
            ),
            // The fills of a workbook take their colours from it.
            ("xl/theme/theme1.xml", "<a:srgbClr/>".repeat(90), packed),
        ] {
            zip.start_file(name, options).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn open(bytes: &[u8]) -> Zip<'_> {
        ZipArchive::new(bytes.into()).unwrap()
    }

    /// The two pieces of a package as one buffer.
    fn whole(package: &Joined<Bytes>) -> Vec<u8> {
        [&package.file[..], &package.more].concat()
    }

    /// The package that holds its parts. It is the same in two pieces and in one.
    fn hold(file: &[u8]) -> Vec<u8> {
        let parts = find(file).unwrap();
        let file = Bytes::copy_from_slice(file);
        let held = parts.hold(file.clone());
        assert_eq!(held.file.as_ptr(), file.as_ptr());
        let together = parts.hold_together(file);
        assert_eq!(whole(&held), together);
        together
    }

    /// The name, the bytes or the error of every entry, with both headers compared.
    fn told(bytes: &[u8]) -> Vec<(Vec<u8>, String, String)> {
        let mut zip = open(bytes);
        let read = |zip: &mut ZipArchive<_>, i, check| {
            let options = ZipReadOptions::new().enforce_header_consistency(check);
            let mut data = Vec::new();
            match zip.by_index_with_options(i, options) {
                Ok(mut part) => match part.read_to_end(&mut data) {
                    Ok(_) => String::from_utf8_lossy(&data).into_owned(),
                    Err(error) => error.to_string(),
                },
                Err(error) => error.to_string(),
            }
        };
        (0..zip.len())
            .map(|i| {
                let name = zip.by_index_data(i).unwrap().name_raw().to_vec();
                (name, read(&mut zip, i, false), read(&mut zip, i, true))
            })
            .collect()
    }

    /// The offset of the directory record of the entry `i`.
    fn record(bytes: &[u8], i: usize) -> usize {
        open(bytes).by_index_data(i).unwrap().central_header_start() as usize
    }

    #[test]
    fn xml_parts_stand_inflated_behind_the_untouched_file() {
        let file = package();
        let held = hold(&file);
        assert!(held.starts_with(&file));
        assert_eq!(told(&held), told(&file));
        let (old, mut new) = (open(&file), open(&held));
        for i in 0..old.len() {
            let (old, new) = (old.by_index_data(i).unwrap(), new.by_index_data(i).unwrap());
            let moved = matches!(i, 0 | 1 | 3 | 6 | 7);
            assert_eq!(
                new.compression() == CompressionMethod::Stored,
                moved || i == 4
            );
            assert_eq!(new.header_start() >= file.len() as u64, moved);
            assert_eq!((new.size(), new.crc32()), (old.size(), old.crc32()));
            assert_eq!(new.last_modified(), old.last_modified());
        }
        assert!(!new.has_overlapping_entries().unwrap());
        // Nothing is left to hold.
        assert!(find(&held).is_none());
    }

    #[test]
    fn several_threads_hold_what_one_does() {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for n in 0..60 {
            let words = format!("<w:p>{n} 合計</w:p>").repeat(1 + n * n * 9);
            let name = format!("word/part{n}.xml");
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(words.as_bytes()).unwrap();
        }
        let file = zip.finish().unwrap().into_inner();
        let parts = find(&file).unwrap();
        assert_eq!(parts.entries.len(), 60);
        assert!(parts.threads() > 2);
        // Whole, and with a part in the middle whose data or whose checksum is another.
        let data = parts.entries[33].header.end + 40;
        let sum = parts.directory + parts.entries[20].record + 16;
        for harm in [None, Some(data), Some(sum)] {
            let mut file = file.clone();
            if let Some(at) = harm {
                file[at] ^= 0x55;
            }
            let header = parts.entries[20].header.start + 14;
            file[header] = file[sum];
            let parts = find(&file).unwrap();
            let one = parts.behind(&file, Vec::new(), 0, 0);
            for threads in [1, 3] {
                let several = parts.at_once(&file, &mut Vec::new(), threads);
                assert_eq!(several.is_some(), harm.is_none());
                assert!(parts.behind(&file, Vec::new(), 0, threads) == one);
            }
            let whole = [&file[..], &one].concat();
            assert_eq!(told(&whole), told(&file));
        }
    }

    #[test]
    fn only_a_plain_table_of_unused_styles_is_blank() {
        const NAME: &str = "word/styles.xml";
        let entry = r#"<w:lsdException w:name="heading 1" w:uiPriority="9"/>"#;
        let table = |entries: &str| {
            format!(
                "<w:styles><w:docDefaults/><w:latentStyles w:count=\"2\">{entries}</w:latentStyles>\
                 <w:style w:styleId=\"A\"><w:name w:val=\"賬\"/></w:style></w:styles>"
            )
        };
        let read = |name: &str, styles: &str| {
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(styles.as_bytes()).unwrap();
            let file = zip.finish().unwrap().into_inner();
            told(&hold(&file)).remove(0).2
        };
        for entries in [
            entry.repeat(2),
            format!("\r\n  {entry}\n\t<w:lsdException\n w:locked=\"0\"  />\n"),
            entry.replace(
                " w:uiPriority",
                " w:semiHidden=\"1\" w:locked=\"\" w:qFormat=\"1\" w:unhideWhenUsed=\"1\" w:uiPriority",
            ),
        ] {
            let styles = table(&entries);
            assert_eq!(read(NAME, &styles), table(&" ".repeat(entries.len())));
            let lines = |styles: &str| styles.replace("><w:latent", ">\r\n  <w:latent");
            let blank = lines(&table(&" ".repeat(entries.len())));
            assert_eq!(read(NAME, &lines(&styles)), blank);
            let quoted = styles.replace("><w:latent", "=\"<w:latent");
            assert_eq!(read(NAME, &quoted), quoted);
            assert_eq!(read("word/other.xml", &styles), styles);
        }
        for entries in [
            "",
            " ",
            &format!("{entry}x"),
            &format!("{entry}<!-- -->"),
            &format!("{entry}<w:lsdException w:name=\"a\"></w:lsdException>"),
            &entry.replace("heading 1", "合計"),
            &entry.replace("heading 1", "a &amp; b"),
            &entry.replace("heading 1", "a < b"),
            &entry.replace("heading 1", "\u{1}"),
            &entry.replace("\" w:", "\"w:"),
            &entry.replace("w:uiPriority", "w:name"),
            &entry.replace("w:uiPriority", "w:vanish"),
            &entry.replace("w:uiPriority", "w:uiPriorities"),
            &entry.replace("w:uiPriority", "x:uiPriority"),
            &entry.replace("w:uiPriority=\"9\"", "w:u"),
            &entry.replace("w:uiPriority=\"9\"", "w:"),
            &entry.replace("\"9\"/>", "\"9/>"),
            &entry.replace("w:uiPriority", "xmlns:w"),
            &entry.replace("w:lsdException", "w:lsdExceptions"),
            &entry.replace("/>", ">"),
            &entry.replace("\"/>", ""),
            &entry.repeat(1300),
        ] {
            let styles = table(entries);
            assert_eq!(read(NAME, &styles), styles, "{entries:.200}");
        }
        let alone = table("").replace("\"></w:latentStyles>", "\"/>") + entry + "</w:latentStyles>";
        assert_eq!(read(NAME, &alone), alone);
    }

    #[test]
    fn a_layout_or_theme_that_no_slide_uses_stays_packed() {
        let link = |target: &str| {
            format!(
                "<Relationships><Relationship Id=\"rId1\" Target=\"{target}\"/></Relationships>"
            )
        };
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, body) in [
            ("ppt/_rels/presentation.xml.rels", link("theme/theme1.xml")),
            (
                "ppt/slides/_rels/slide1.xml.rels",
                link("../slideLayouts/slideLayout2.xml"),
            ),
            (
                "ppt/slides/_rels/slide2.xml.rels",
                link("/ppt/slideLayouts/slideLayout11.xml"),
            ),
            ("ppt/slideLayouts/slideLayout1.xml", String::new()),
            ("ppt/slideLayouts/_rels/slideLayout1.xml.rels", link("a")),
            ("ppt/slideLayouts/slideLayout2.xml", String::new()),
            ("ppt/slideLayouts/_rels/slideLayout2.xml.rels", link("a")),
            ("ppt/slideLayouts/slideLayout11.xml", String::new()),
            ("ppt/slideMasters/slideMaster1.xml", String::new()),
            ("ppt/theme/theme1.xml", String::new()),
            ("ppt/theme/theme2.xml", String::new()),
            ("ppt/notesMasters/notesMaster1.xml", String::new()),
            ("ppt/viewProps.xml", String::new()),
        ] {
            zip.start_file(name, packed).unwrap();
            zip.write_all(format!("{body}{}", "<p:sp/>".repeat(90)).as_bytes())
                .unwrap();
        }
        let file = zip.finish().unwrap().into_inner();
        let held = hold(&file);
        assert_eq!(told(&held), told(&file));
        let zip = open(&held);
        let moved: Vec<_> = (0..zip.len())
            .map(|i| zip.by_index_data(i).unwrap())
            .filter(|part| part.header_start() >= file.len() as u64)
            .map(|part| String::from_utf8_lossy(part.name_raw()).into_owned())
            .collect();
        assert_eq!(
            moved,
            [
                "ppt/_rels/presentation.xml.rels",
                "ppt/slides/_rels/slide1.xml.rels",
                "ppt/slides/_rels/slide2.xml.rels",
                "ppt/slideLayouts/slideLayout2.xml",
                "ppt/slideLayouts/_rels/slideLayout2.xml.rels",
                "ppt/slideLayouts/slideLayout11.xml",
                "ppt/slideMasters/slideMaster1.xml",
                "ppt/theme/theme1.xml",
            ]
        );
    }

    #[test]
    fn a_part_in_doubt_stays_as_the_file_holds_it() {
        let file = package();
        let body = open(&file).by_index_raw(1).unwrap().data_start().unwrap() as usize;
        let (types, main) = (record(&file, 0), record(&file, 1));
        let local = |at: usize| u32_at(&file, at + 42).unwrap() as usize;
        let (first, second) = (local(types), local(main));
        for (what, edits) in [
            ("damaged data", vec![(body + 20, 0xff)]),
            ("another checksum", vec![(main + 16, 1), (second + 14, 1)]),
            ("another length", vec![(main + 24, 1), (second + 22, 1)]),
            ("a checksum in one header only", vec![(second + 14, 1)]),
            ("encrypted", vec![(main + 8, 1), (second + 6, 1)]),
            ("another method in the local header", vec![(second + 8, 0)]),
            ("no local header", vec![(second, 0)]),
            // These headers differ, but the data are sound: a strict reader still refuses the entry.
            ("another time", vec![(second + 10, 7)]),
            ("another name", vec![(second + LOCAL, b'W')]),
        ] {
            let mut copy = file.clone();
            for (at, value) in edits {
                copy[at] = value;
            }
            let held = hold(&copy);
            assert!(held.starts_with(&copy), "{what}");
            assert_eq!(told(&held), told(&copy), "{what}");
            let moved = open(&held).by_index_data(1).unwrap().header_start() as usize >= copy.len();
            assert_eq!(
                moved,
                what.starts_with("another time") || what.starts_with("another name")
            );
            assert!(open(&held).by_index_data(0).unwrap().header_start() as usize > first);
        }
    }

    #[test]
    fn sizes_that_follow_the_data_are_known_from_the_directory() {
        let mut zip = ZipWriter::new_stream(Vec::new());
        let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for name in ["xl/workbook.xml", "xl/worksheets/sheet1.xml"] {
            zip.start_file(name, packed).unwrap();
            zip.write_all(name.repeat(200).as_bytes()).unwrap();
        }
        let file = zip.finish().unwrap().into_inner();
        assert_ne!(u16_at(&file, 6).unwrap() & FOLLOWS, 0);
        let held = hold(&file);
        assert_eq!(told(&held), told(&file));
        assert!(told(&held).iter().all(|(name, loose, strict)| {
            loose == strict && loose.starts_with(std::str::from_utf8(name).unwrap())
        }));
        assert!(find(&held).is_none());
    }

    #[test]
    fn a_changed_part_takes_the_place_of_the_old_one() {
        let mut file = package();
        // The picture is damaged. Nothing here reads it, and whoever does still finds out.
        let image = open(&file).by_index_raw(2).unwrap().data_start().unwrap() as usize;
        file[image + 9] ^= 1;
        for file in [find(&file).unwrap().hold(file.clone().into()), file.into()] {
            let parts = HashMap::from([
                ("word/document.xml".to_owned(), "<w:p>甲</w:p>".to_owned()),
                ("customXml/item1.xml".to_owned(), String::new()),
            ]);
            let mut zip = ZipArchive::new(file.view()).unwrap();
            let places = places(&mut zip, &parts).unwrap();
            let new = places.put(file.clone(), &parts);
            // The file is not moved for it, and one buffer would hold the same.
            assert_eq!(new.file.as_ptr(), file.file.as_ptr());
            let (file, new) = (whole(&file), whole(&new));
            assert!(new.starts_with(&file));
            assert_eq!(whole(&places.put(file.clone().into(), &parts)), new);
            let mut expected = told(&file);
            for (name, loose, strict) in &mut expected {
                if let Some(text) = parts.get(std::str::from_utf8(name).unwrap()) {
                    (*loose, *strict) = (text.clone(), text.clone());
                }
            }
            assert!(expected[2].1.contains("checksum") || expected[2].1.contains("deflate"));
            assert_eq!(told(&new), expected);
            assert!(!open(&new).has_overlapping_entries().unwrap());
        }
    }

    #[test]
    fn copies_of_a_package_differ_in_one_part_and_share_the_rest() {
        let file = package();
        for file in [find(&file).unwrap().hold(file.clone().into()), file.into()] {
            let one = |text: &str| HashMap::from([("word/document.xml".to_owned(), text.into())]);
            let mut zip = ZipArchive::new(file.view()).unwrap();
            let places = places(&mut zip, &one("")).unwrap();
            let texts = ["<w:p>甲</w:p>", "", "<w:p/>"].map(String::from);
            let mut same = file.clone();
            let copies = places.copies(&mut same, &texts);
            assert_eq!(whole(&same), whole(&file));
            assert_eq!(copies.len(), texts.len());
            for (copy, text) in copies.iter().zip(&texts) {
                assert_eq!(copy.file.as_ptr(), file.file.as_ptr());
                assert_eq!(copy.more.as_ptr(), same.more.as_ptr());
                let expected = whole(&places.put(file.clone(), &one(text)));
                assert_eq!(told(&whole(copy)), told(&expected));
                assert!(!open(&whole(copy)).has_overlapping_entries().unwrap());
            }
        }
    }

    #[test]
    fn parts_change_places_only_in_an_ordinary_package() {
        let file = package();
        let one = |name: &str| HashMap::from([(name.to_owned(), String::new())]);
        let parts = one("word/styles.xml");
        assert!(places(&mut open(&file), &parts).is_some());
        assert!(places(&mut open(&file), &one("word/none.xml")).is_none());
        let front = [b"front", file.as_slice()].concat();
        assert!(places(&mut open(&front), &parts).is_none());
        // Encrypted, and compressed by an unknown method.
        for (field, local, value) in [(8, 6, 1), (10, 8, 99)] {
            let mut copy = file.clone();
            let at = record(&file, 2);
            copy[at + field] = value;
            copy[u32_at(&file, at + 42).unwrap() as usize + local] = value;
            assert!(places(&mut open(&copy), &parts).is_none());
        }
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

    /// A document that draws each of these files as often as it says.
    fn drawing(files: &[(&str, Vec<u8>, usize)]) -> Vec<u8> {
        const MAIN: &str = "http://schemas.openxmlformats.org/";
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut add = |name: &str, body: &[u8]| {
            zip.start_file(name, packed).unwrap();
            zip.write_all(body).unwrap();
        };
        let types = format!(
            "<Types xmlns='{MAIN}package/2006/content-types'>\
             <Default Extension='rels' ContentType='application/vnd.openxmlformats-package.relationships+xml'/>\
             <Default Extension='png' ContentType='image/png'/>\
             <Override PartName='/word/document.xml' ContentType='application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml'/>\
             </Types>"
        );
        add("[Content_Types].xml", types.as_bytes());
        let links = |links: String| {
            format!(
                "<Relationships xmlns='{MAIN}package/2006/relationships'>{links}</Relationships>"
            )
        };
        let link = |id: &str, kind: &str, target: &str| {
            format!(
                "<Relationship Id='{id}' Type='{MAIN}officeDocument/2006/relationships/{kind}' Target='{target}'/>"
            )
        };
        let main = links(link("a", "officeDocument", "word/document.xml"));
        add("_rels/.rels", main.as_bytes());
        let (mut body, mut targets) = (String::new(), String::new());
        for (name, data, times) in files {
            add(&format!("word/media/{name}"), data);
            if *times > 0 {
                targets += &link(name, "image", &format!("media/{name}"));
            }
            for _ in 0..*times {
                body += &format!(
                    "<w:p><w:r><w:drawing><wp:inline><wp:docPr id='1' name='p' descr='{name}'/>\
                     <a:graphic><a:graphicData uri='{MAIN}drawingml/2006/picture'><pic:pic>\
                     <pic:blipFill><a:blip r:embed='{name}'/></pic:blipFill>\
                     </pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
                );
            }
        }
        add("word/_rels/document.xml.rels", links(targets).as_bytes());
        let document = format!(
            "<w:document xmlns:w='{MAIN}wordprocessingml/2006/main' xmlns:a='{MAIN}drawingml/2006/main' \
             xmlns:wp='{MAIN}drawingml/2006/wordprocessingDrawing' xmlns:pic='{MAIN}drawingml/2006/picture' \
             xmlns:r='{MAIN}officeDocument/2006/relationships'><w:body>{body}</w:body></w:document>"
        );
        add("word/document.xml", document.as_bytes());
        zip.finish().unwrap().into_inner()
    }

    /// The bytes of every file in the media folder.
    fn media(bytes: &[u8]) -> Vec<std::io::Result<Vec<u8>>> {
        let mut zip = open(bytes);
        let names: Vec<_> = zip
            .file_names()
            .map(|name| name.unwrap().into_owned())
            .collect();
        let names = names.iter().filter(|name| name.starts_with("word/media/"));
        let read = names.map(|name| {
            let mut data = Vec::new();
            let mut file = zip.by_name(name).unwrap();
            file.read_to_end(&mut data).map(|_| data)
        });
        read.collect()
    }

    /// Only the first photos of a package.
    fn some(package: &Joined<Bytes>, count: usize) -> Photos {
        let Some((_, mut photos)) = photos(package.view()) else {
            panic!("no photos");
        };
        photos.truncate(count);
        Photos(Arc::new(Album {
            file: package.file.clone(),
            limits: Limits::default(),
            left: photos.iter().map(|_| OnceLock::new()).collect(),
            drawings: HashMap::new(),
            photos,
            next: AtomicUsize::new(0),
        }))
    }

    /// A metafile that writes these words.
    fn metafile(words: &str) -> Vec<u8> {
        let record = |kind: u32, body: &[u8]| {
            let size = (body.len() as u32 + 8).to_le_bytes();
            [&kind.to_le_bytes()[..], &size, body].concat()
        };
        let long =
            |numbers: &[u32]| -> Vec<u8> { numbers.iter().flat_map(|n| n.to_le_bytes()).collect() };
        let mut text: Vec<u8> = words.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let count = text.len() as u32 / 2;
        text.resize(text.len().next_multiple_of(4), 0);
        let steps = long(&vec![100; count as usize]);
        let at = 76 + text.len() as u32;
        let mut body = long(&[0, 0, 5000, 5000, 2, 0x3f80_0000, 0x3f80_0000]);
        body.extend(long(&[100, 100, count, 76, 0, 0, 0, 0, 0, at]));
        body.extend([text, steps].concat());
        let records = [record(84, &body), record(14, &long(&[0, 16, 20]))].concat();
        let mut head = long(&[0, 0, 5000, 5000, 0, 0, 10_000, 10_000]);
        head.extend(b" EMF");
        let whole = 88 + records.len() as u32;
        head.extend(long(&[0x10000, whole, 3, 1, 0, 0, 0, 1000, 1000, 300, 300]));
        head.resize(80, 0);
        [record(1, &head), records].concat()
    }

    #[test]
    fn the_words_of_a_metafile_are_read_before_its_bytes_give_way() {
        let [first, second, third] = ["Quay", "Mole", "Pier"].map(metafile);
        let silent = metafile("");
        let mut wrong = metafile("Dock");
        let length = wrong.len();
        wrong[length - 1] ^= 1;
        let file = drawing(&[
            ("a.emf", first.clone(), 1),
            ("b.EMF", second.clone(), 2),
            ("again.emf", first.clone(), 1),
            ("silent.emf", silent.clone(), 1),
            ("photo.emf", [PNG, &[7; 5000]].concat(), 1),
            ("called.png", third.clone(), 1),
            ("unused.emf", third.clone(), 0),
            ("empty.wmf", Vec::new(), 1),
        ]);
        let limits = Limits::default();
        let whole = Joined::from(hold(&file));
        let old = media(&self::whole(&whole));
        for (looked, guess) in [(true, true), (true, false), (false, true), (false, false)] {
            let looked = looked.then(|| Photos::look(&whole, &limits));
            let (thin, guesses) = super::thin(whole.clone(), looked, &limits, guess);
            let drawings = guesses.unwrap().check().ok().flatten().unwrap();
            let new = media(&self::whole(&thin));
            let said = |bytes: &std::io::Result<Vec<u8>>| {
                let bytes = bytes.as_ref().unwrap();
                let Some(drawing) = drawings.find(bytes) else {
                    return Err(bytes.clone());
                };
                assert_eq!(bytes.len(), LEFT);
                let words = drawing.words();
                if let Some(words) = words {
                    let bytes = drawing.bytes().unwrap();
                    assert_eq!(drawing.size(), bytes.len());
                    assert_eq!(words.sha256, doctwill_core::sha256(&bytes));
                }
                Ok(words.map(|words| match &words.said {
                    Said::Lines(words) => words.lines.join("|"),
                    Said::Pdf(..) => panic!("no PDF"),
                }))
            };
            let new: Vec<_> = new.iter().map(said).collect();
            let word = |word: &str| Ok(Some(word.to_owned()));
            let expected = [
                word("Quay"),
                word("Mole"),
                word("Quay"),
                Ok(None),
                Err(old[4].as_ref().unwrap().clone()),
                Err(third.clone()),
                Err(third.clone()),
                Err(Vec::new()),
            ];
            assert_eq!(new, expected);
            // Bytes that only look like what is left of one are no drawing.
            assert!(drawings.find(&[0; LEFT]).is_none() && drawings.find(&first).is_none());
        }
    }

    #[test]
    fn a_metafile_that_a_thread_still_looks_at_is_waited_for() {
        let limits = Limits::default();
        let file = hold(&drawing(&[("a.emf", metafile("Quay"), 1)]));
        let album = super::Photos::look(&Joined::from(file), &limits).0.clone();
        let crc = album.photos[0].crc;
        let left = super::left(&metafile("Quay"), crc, album.photos[0].size).unwrap();
        // The thread has taken it, and is slow.
        album.next.store(1, super::Relaxed);
        let slow = album.clone();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            slow.next.store(0, super::Relaxed);
            slow.look();
        });
        let drawings = super::Drawings(album);
        assert!(drawings.find(&left).unwrap().words().is_some());
        thread.join().unwrap();
    }

    #[test]
    fn a_metafile_that_is_damaged_or_cannot_be_told_from_another_stays() {
        let limits = Limits::default();
        // Four bytes at the end of a text give two files one checksum.
        let (first, mut second) = (metafile("Quay at noon"), metafile("Mole at noon"));
        let wanted = crc32fast::hash(&first);
        let free = second.len() - 4;
        let sum = |tail: u32, file: &mut Vec<u8>| {
            file[free..].copy_from_slice(&tail.to_le_bytes());
            crc32fast::hash(file)
        };
        // A checksum is linear in the bits of the last bytes.
        let zero = sum(0, &mut second);
        let mut rows: Vec<(u32, u32)> = (0..32)
            .map(|bit| (sum(1 << bit, &mut second) ^ zero, 1 << bit))
            .collect();
        let (mut left, mut tail) = (wanted ^ zero, 0);
        for bit in 0..32 {
            let at = (bit..32).find(|&n| rows[n].0 >> bit & 1 == 1).unwrap();
            rows.swap(bit, at);
            let own = rows[bit];
            for (n, row) in rows.iter_mut().enumerate() {
                if n != bit && row.0 >> bit & 1 == 1 {
                    *row = (row.0 ^ own.0, row.1 ^ own.1);
                }
            }
        }
        for (bit, row) in rows.iter().enumerate() {
            if left >> bit & 1 == 1 {
                (left, tail) = (left ^ row.0, tail ^ row.1);
            }
        }
        assert_eq!((left, sum(tail, &mut second)), (0, wanted));
        assert!(first != second && first.len() == second.len());
        let file = drawing(&[
            ("a.emf", first, 1),
            ("b.emf", second, 1),
            ("c.emf", metafile("Pier"), 1),
        ]);
        let whole = Joined::from(hold(&file));
        let (thin, guesses) = super::thin(whole.clone(), None, &limits, true);
        let drawings = guesses.unwrap().check().ok().flatten().unwrap();
        let (old, new) = (media(&self::whole(&whole)), media(&self::whole(&thin)));
        let same = |at: usize| old[at].as_ref().unwrap() == new[at].as_ref().unwrap();
        assert!(same(0) && same(1) && !same(2));
        assert!(drawings.find(new[2].as_ref().unwrap()).is_some());

        // Damage behind the first bytes is found after they were taken for a whole one.
        let words: String = (0..1500)
            .filter_map(|n| char::from_u32(0x4e00 + n * 7919 % 5000))
            .collect();
        let mut file = hold(&drawing(&[("a.emf", metafile(&words), 1)]));
        let start = open(&file)
            .by_name("word/media/a.emf")
            .unwrap()
            .data_start();
        file[start.unwrap() as usize + 1500] ^= 0x55;
        let whole = Joined::from(file);
        let (_, guesses) = super::thin(whole.clone(), None, &limits, true);
        let Err(photos) = guesses.unwrap().check() else {
            panic!("the damage is not found");
        };
        let (thin, guesses) = super::thin(whole.clone(), Some(photos), &limits, false);
        assert!(media(&self::whole(&thin))[0].is_err());
        let drawings = guesses.unwrap().check().ok().flatten();
        assert!(drawings.is_none_or(|drawings| drawings.find(&[0; LEFT]).is_none()));
    }

    #[test]
    fn a_photo_gives_way_to_its_first_bytes() {
        let photo = [PNG, &[7; 5000]].concat();
        let mut metafile = vec![0; 200];
        metafile[0] = 1;
        metafile[40..44].copy_from_slice(b" EMF");
        // Its first bytes stay whole.
        let mut random = 20_261_223_u32;
        let noise = std::iter::repeat_with(|| {
            random = random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (random >> 16) as u8
        });
        let noise: Vec<u8> = PNG.iter().copied().chain(noise.take(5000)).collect();
        let file = drawing(&[
            ("a.png", photo.clone(), 1),
            ("b.JPG", photo.clone(), 2),
            ("metafile.png", metafile.clone(), 1),
            ("unused.png", photo.clone(), 0),
            ("short.png", PNG.to_vec(), 1),
            ("clip.mp4", photo.clone(), 1),
            ("damaged.png", noise, 1),
        ]);
        // The lists of links are read where they are held.
        assert!(photos(file[..].into()).is_none());
        let mut file = hold(&file);
        let damaged = open(&file)
            .by_name("word/media/damaged.png")
            .unwrap()
            .data_start();
        file[damaged.unwrap() as usize + 3000] ^= 0x55;
        let thinned = |looked: &dyn Fn(&Joined<Bytes>) -> Option<Photos>| {
            let (file, limits) = (Joined::from(file.clone()), Limits::default());
            let old = whole(&thin(file.clone(), looked(&file), &limits, false).0);
            // One is damaged behind its first bytes. Who took it for whole finds that.
            let (thin, guesses) = super::thin(file.clone(), looked(&file), &limits, true);
            let wrong = guesses.unwrap().check().err();
            assert_eq!(wrong.is_some(), whole(&thin) != old);
            let guessed = wrong.is_some();
            assert_eq!(whole(&super::thin(file, wrong, &limits, false).0), old);
            (old, guessed)
        };
        let (new, guessed) = thinned(&|_| None);
        assert!(guessed);
        // It is the same with threads that began before, with photos that were not linked then, and
        // with those of another copy.
        assert_eq!(
            thinned(&|file| Some(Photos::look(file, &Limits::default()))),
            (new.clone(), true)
        );
        assert_eq!(thinned(&|file| Some(some(file, 2))), (new.clone(), false));
        assert_eq!(
            thinned(&|file| Some(some(&whole(file).into(), 9))),
            (new.clone(), true)
        );
        assert!(new.starts_with(&file));
        let rest = left(&photo, crc32fast::hash(&photo), photo.len()).unwrap();
        assert!(rest.starts_with(PNG) && rest.ends_with(&5008u64.to_le_bytes()));
        let (before, after) = (media(&file), media(&new));
        assert!(before[6].is_err() && after[6].is_err());
        let after: Vec<_> = after.into_iter().flatten().collect();
        let short = PNG.to_vec();
        assert_eq!(
            after,
            [
                rest.to_vec(),
                rest.to_vec(),
                metafile,
                photo.clone(),
                short,
                photo
            ]
        );
        assert!(!open(&new).has_overlapping_entries().unwrap());
        // Every other part is what it was.
        assert_eq!(told(&new)[..2], told(&file)[..2]);
    }

    #[test]
    fn what_is_left_of_photos_needs_no_room_in_the_shared_reader() {
        use office_oxide::{Document, DocumentFormat::Docx, options::ParseOptions};
        let photo = |byte| [PNG, &[byte; 1 << 20]].concat();
        let file = drawing(&[("a.png", photo(1), 2), ("b.png", photo(2), 1)]);
        let whole = find(&file).unwrap().hold(file.into());
        let (file, guesses) = thin(whole.clone(), None, &Limits::default(), true);
        assert!(guesses.unwrap().check().is_ok());
        let mut settings = ParseOptions::default();
        let one = photo(1).len() as u64;
        for (memory, room) in [(1 << 30, 3 * one), (4 << 20, one)] {
            settings.limits.memory_bytes = memory;
            let read = |file: &Joined<Bytes>| {
                let document = Document::from_reader_with(file.clone(), Docx, &settings);
                document.unwrap().to_ir()
            };
            let (old, new) = (read(&whole), read(&file));
            assert_eq!(drawn(&old), room);
            assert_eq!(old.metadata.warnings.is_empty(), room > one);
            assert_eq!(drawn(&new), 3 * LEFT as u64);
            assert!(new.metadata.warnings.is_empty());
            assert_eq!(new.to_markdown(), "*a.png*\n\n*a.png*\n\n*b.png*");
            assert!(old.to_markdown().starts_with(&new.to_markdown()));
        }
    }

    /// The pictures of a package that count, of 1 MiB each, and how many of them stay in a room.
    #[test]
    fn photos_for_which_there_is_no_room_give_way() {
        const ONE: u64 = 1 << 20;
        let photo = |byte| [PNG, &[byte; ONE as usize - 8]].concat();
        let odd = ("c.bin", photo(3), 1);
        let file = drawing(&[("a.png", photo(1), 2), ("b.png", photo(2), 1), odd]);
        let file = find(&file).unwrap().hold(file.into());
        let sizes = |file: &Joined<Bytes>| {
            let media = media(&whole(file)).into_iter();
            media.map(|part| part.unwrap().len()).collect::<Vec<_>>()
        };
        let all = sizes(&file);
        assert_eq!(all.iter().sum::<usize>() as u64, 3 * ONE);
        let looked = Photos::look(&file, &Limits::default());
        assert_eq!(looked.rest(&file), Some(ONE));
        for (room, stay) in [
            (3 * ONE, 2),
            (3 * ONE - 1, 1),
            (2 * ONE, 1),
            (2 * ONE - 1, 0),
            (ONE, 0),
        ] {
            let left = within(file.clone(), room).unwrap();
            let sizes = sizes(&left);
            let whole = sizes.iter().filter(|&&size| size as u64 == ONE);
            // The one that is no photo by its name always stays.
            assert_eq!(whole.count(), stay + 1, "{room}");
            assert!(sizes.iter().all(|&size| size as u64 == ONE || size == LEFT));
        }
        assert!(within(file, ONE - 1).is_none());
        assert!(!gave_way(PNG) && !gave_way(&[7; LEFT - 1]) && !gave_way(&[0; LEFT]));
        assert!(gave_way(&left(&photo(1), 7, ONE as usize).unwrap()));
    }

    #[test]
    fn a_film_does_not_count_unless_it_is_shown_as_a_picture() {
        const SLIDE: &str = "ppt/slides/_rels/slide1.xml.rels";
        let film = vec![7; 1 << 20];
        let link = |kind: &str, file: &str| {
            format!(
                "<Relationship Type=\"http://schemas/relationships/{kind}\" Target=\"../media/{file}\"/>"
            )
        };
        let count = |links: &[String]| {
            let list = format!("<Relationships>{}</Relationships>", links.concat());
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            let options = SimpleFileOptions::default();
            for (name, data) in [(SLIDE, list.as_bytes()), ("ppt/media/film1.mp4", &film)] {
                zip.start_file(name, options).unwrap();
                zip.write_all(data).unwrap();
            }
            let file = zip.finish().unwrap().into_inner();
            let file = find(&file).unwrap().hold(file.into());
            Photos::look(&file, &Limits::default()).rest(&file)
        };
        let all = Some(film.len() as u64);
        assert_eq!(
            count(&[link("video", "film1.mp4"), link("media", "film1.mp4")]),
            Some(0)
        );
        assert_eq!(
            count(&[link("video", "film1.mp4"), link("image", "film1.mp4")]),
            all
        );
        // Nobody knows who opens a part that no list names.
        assert_eq!(count(&[link("image", "image1.png")]), all);
    }

    #[test]
    fn an_unusual_package_is_left_alone() {
        let file = package();
        let end = file.len() - END;
        assert!(find(&[b"front", file.as_slice()].concat()).is_none());
        assert!(find(&[file.as_slice(), b"behind"].concat()).is_none());
        assert!(find(&file[..file.len() - 1]).is_none());
        // A directory that holds more records than the end of the package says.
        let mut copy = file.clone();
        copy[end + 8] -= 1;
        copy[end + 10] -= 1;
        assert!(find(&copy).is_none());
        assert!(find(b"").is_none());
    }
}
