//! Outline text slots of decks in the binary PowerPoint format. In a `SlideListWithText` entry
//! ([MS-PPT] `SlideListWithTextContainer`) every `TextHeaderAtom` opens the slot of one outline
//! text, and a placeholder on the slide names its text by the number of that slot
//! (`OutlineTextRefAtom.index`). PowerPoint leaves a slot without a text atom when the shape keeps
//! its text itself, as decks saved by PowerPoint for Mac do with their titles. office_oxide numbers
//! the text atoms instead of the slots, so after such a slot every reference of the slide names the
//! text after the one it means and the last one names nothing: the body of the slide is left out
//! without a word. Apache POI gives a slot without text an empty text. `pad` does the same in a copy
//! of the file, an empty `TextCharsAtom` after each such header, and moves every stream offset behind
//! it ([MS-PPT] `CurrentUserAtom`, `UserEditAtom`, `PersistDirectoryAtom`), so both ways of
//! counting agree.
use doctwill_core::quietly;
use std::io::{Cursor, Read, Seek, Write};
use std::ops::Range;

const DOCUMENT: u16 = 0x03E8;
const SLIDE_PERSIST: u16 = 0x03F3;
const TEXT_HEADER: u16 = 0x0F9F;
const TEXT_CHARS: u16 = 0x0FA0;
const TEXT_BYTES: u16 = 0x0FA8;
const SLIDE_LIST: u16 = 0x0FF0;
const USER_EDIT: u16 = 0x0FF5;
const CURRENT_USER: u16 = 0x0FF6;
const PERSIST_DIRECTORY: u16 = 0x1772;
/// `CurrentUserAtom.headerToken` of a file that is not encrypted.
const CLEAR: u32 = 0xE391_C05F;
/// The token of an encrypted file, whose records are not read here.
const ENCRYPTED: u32 = 0xF3D1_C4DF;
/// An empty `TextCharsAtom`: version 0, instance 0, no characters.
const EMPTY_TEXT: [u8; 8] = [0, 0, 0xA0, 0x0F, 0, 0, 0, 0];
/// The size of a record header, by which every offset behind a new atom moves.
const HEADER: usize = 8;

struct Record {
    at: usize,
    container: bool,
    kind: u16,
    body: Range<usize>,
}

/// Valid records from the start of `range` until the first record that would run past `range.end`,
/// matching how `office_oxide` walks `SlideListWithText`, plus whether `range` was completely read.
fn records_prefix(data: &[u8], range: Range<usize>) -> (Vec<Record>, bool) {
    let mut out = Vec::new();
    let mut at = range.start;
    while at < range.end {
        let Some(head) = at
            .checked_add(HEADER)
            .filter(|&end| end <= range.end)
            .and_then(|end| data.get(at..end))
        else {
            return (out, false);
        };
        let word = u16::from_le_bytes([head[0], head[1]]);
        let kind = u16::from_le_bytes([head[2], head[3]]);
        let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let Some(end) = (at + HEADER)
            .checked_add(length)
            .filter(|&end| end <= range.end)
        else {
            return (out, false);
        };
        out.push(Record {
            at,
            container: word & 0xF == 0xF,
            kind,
            body: at + HEADER..end,
        });
        at = end;
    }
    (out, true)
}

/// The records that fill `range` exactly, or `None` when one runs past it: such a file is read as
/// it is.
fn records(data: &[u8], range: Range<usize>) -> Option<Vec<Record>> {
    let (out, complete) = records_prefix(data, range);
    complete.then_some(out)
}

fn long(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn put(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// Where an offset of the original stream lies after the new atoms at `slots`. An atom put at the
/// very start of a record moves that record too: it ends the container before it.
fn moved(slots: &[usize], offset: u32) -> Option<u32> {
    let before = slots.partition_point(|&slot| slot <= offset as usize);
    offset.checked_add(u32::try_from(before * HEADER).ok()?)
}

/// The stream with an empty text atom in every outline slot that has none, and where those atoms
/// stand in the original. `None` when no slot lacks its text, or the stream is not whole.
fn padded(stream: &[u8]) -> Option<(Vec<u8>, Vec<usize>)> {
    let top = records(stream, 0..stream.len())?;
    let mut slots = Vec::new();
    let mut grown = Vec::new();
    for document in top.iter().filter(|r| r.container && r.kind == DOCUMENT) {
        let inside = slots.len();
        for list in records(stream, document.body.clone())?
            .into_iter()
            .filter(|r| r.container && r.kind == SLIDE_LIST)
        {
            let before = slots.len();
            let mut open = None;
            let (items, complete) = records_prefix(stream, list.body.clone());
            for record in items {
                match record.kind {
                    TEXT_HEADER | SLIDE_PERSIST => {
                        slots.extend(open.take());
                        if record.kind == TEXT_HEADER {
                            open = Some(record.body.end);
                        }
                    }
                    TEXT_CHARS | TEXT_BYTES => open = None,
                    _ => {}
                }
            }
            if complete {
                slots.extend(open);
            }
            grown.push((list.at, slots.len() - before));
        }
        grown.push((document.at, slots.len() - inside));
    }
    if slots.is_empty() {
        return None;
    }
    let mut copy = stream.to_vec();
    for (at, added) in grown.into_iter().filter(|&(_, added)| added > 0) {
        let length = long(&copy, at + 4)?.checked_add(u32::try_from(added * HEADER).ok()?)?;
        put(&mut copy, at + 4, length);
    }
    for record in &top {
        match record.kind {
            // offsetLastEdit and offsetPersistDirectory.
            USER_EDIT if record.body.len() >= 16 => {
                for at in [record.body.start + 8, record.body.start + 12] {
                    let offset = moved(&slots, long(&copy, at)?)?;
                    put(&mut copy, at, offset);
                }
            }
            // Entries of a persist id (20 bits) and a count (12 bits), each followed by its offsets.
            PERSIST_DIRECTORY => {
                let mut at = record.body.start;
                while at < record.body.end {
                    let count = (long(&copy, at)? >> 20) as usize;
                    at += 4;
                    for _ in 0..count {
                        if at + 4 > record.body.end {
                            return None;
                        }
                        let offset = moved(&slots, long(&copy, at)?)?;
                        put(&mut copy, at, offset);
                        at += 4;
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::with_capacity(copy.len() + slots.len() * HEADER);
    let mut from = 0;
    for &slot in &slots {
        out.extend_from_slice(&copy[from..slot]);
        out.extend_from_slice(&EMPTY_TEXT);
        from = slot;
    }
    out.extend_from_slice(&copy[from..]);
    Some((out, slots))
}

fn read<F: Read + Seek>(file: &mut cfb::CompoundFile<F>, path: &str) -> Option<Vec<u8>> {
    let mut stream = file.open_stream(path).ok()?;
    let mut data = Vec::new();
    stream.read_to_end(&mut data).ok()?;
    Some(data)
}

type Held = cfb::CompoundFile<Cursor<Vec<u8>>>;

/// Streams below this size stand in one of their own, whose size the root entry of the file tells.
const SHORT: usize = 4096;

/// Whether a short stream of a compound file with so many bytes can grow. The library that writes such
/// files fills this one up to the size that its root entry states, which can be gigabytes in a damaged one.
pub(crate) fn grows<F>(file: &cfb::CompoundFile<F>, bytes: usize) -> bool {
    file.root_entry().len() <= bytes as u64
}

/// Give a stream other data. `grows` says whether a short one can take it.
fn write(file: &mut Held, path: &str, data: &[u8], grows: bool) -> Option<()> {
    if data.len() < SHORT && !grows {
        return None;
    }
    let mut stream = file.open_stream(path).ok()?;
    // The directory of a damaged file can give the stream more bytes than its sectors hold. Empty,
    // it gets new sectors, and nothing depends on that number.
    stream.set_len(0).ok()?;
    stream.write_all(data).ok()?;
    stream.flush().ok()
}

/// A copy of the deck, the paths of its main stream and of its `Current User`, and whether its short
/// streams can grow.
fn open(bytes: &[u8]) -> Option<(Held, [&'static str; 2], bool)> {
    let file = Held::open(Cursor::new(bytes.to_vec())).ok()?;
    let grows = grows(&file, bytes.len());
    let paths = if file.is_stream("/PP97_DUALSTORAGE/PowerPoint Document") {
        [
            "/PP97_DUALSTORAGE/PowerPoint Document",
            "/PP97_DUALSTORAGE/Current User",
        ]
    } else {
        ["/PowerPoint Document", "/Current User"]
    };
    Some((file, paths, grows))
}

/// What `work` makes of a copy of the deck. The library that writes compound files may panic over a
/// damaged one, which can still be read as it is.
fn rewritten(work: impl FnOnce() -> Option<Held>) -> Option<Vec<u8>> {
    let file = quietly(work).ok().flatten()?;
    Some(file.into_inner().into_inner())
}

/// A copy of the deck with another main stream, or `None` when the file cannot be rewritten safely.
pub(crate) fn replaced(bytes: &[u8], stream: &[u8]) -> Option<Vec<u8>> {
    rewritten(|| {
        let (mut file, [main, _], grows) = open(bytes)?;
        write(&mut file, main, stream, grows)?;
        file.flush().ok()?;
        Some(file)
    })
}

/// A copy of the deck in which every outline slot holds a text atom, or `None` when each one
/// already does or the file cannot be rewritten safely (encrypted, damaged): the shared reader then
/// reads the original as before. `stream` is the main stream of the deck.
pub(crate) fn pad(bytes: &[u8], stream: &[u8]) -> Option<Vec<u8>> {
    let (stream, slots) = padded(stream)?;
    rewritten(|| with_slots(bytes, &stream, &slots))
}

/// The deck with this main stream, in which everything behind each of `slots` has moved.
fn with_slots(bytes: &[u8], stream: &[u8], slots: &[usize]) -> Option<Held> {
    let (mut file, [main, user], grows) = open(bytes)?;
    // The offset of the current edit is moved only in the CurrentUserAtom of a clear file; without
    // one the shared reader looks for the last edit itself, which the new atoms do not hide.
    let current = read(&mut file, user)
        .filter(|data| data.len() >= 20 && u16::from_le_bytes([data[2], data[3]]) == CURRENT_USER);
    let token = current.as_deref().and_then(|data| long(data, 12));
    if token == Some(ENCRYPTED) {
        return None;
    }
    let current = current.filter(|_| token == Some(CLEAR));
    write(&mut file, main, stream, grows)?;
    if let Some(mut data) = current {
        let offset = moved(slots, long(&data, 16)?)?;
        put(&mut data, 16, offset);
        write(&mut file, user, &data, grows)?;
    }
    file.flush().ok()?;
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: u16, body: &[u8], version: u16) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    fn holder(kind: u16, children: &[Vec<u8>]) -> Vec<u8> {
        record(kind, &children.concat(), 0xF)
    }

    fn header(kind: u32) -> Vec<u8> {
        record(TEXT_HEADER, &kind.to_le_bytes(), 0)
    }

    fn chars(text: &str) -> Vec<u8> {
        let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        record(TEXT_CHARS, &units, 0)
    }

    /// A document whose slide list holds `entry`, a slide, a persist directory naming both and the
    /// edit that names the directory; with the offsets of the slide, the directory and the edit.
    fn deck(entry: &[Vec<u8>]) -> (Vec<u8>, [u32; 3]) {
        let mut persist = 2u32.to_le_bytes().to_vec();
        persist.extend_from_slice(&[0; 16]);
        let mut list = vec![record(SLIDE_PERSIST, &persist, 0)];
        list.extend_from_slice(entry);
        let document = holder(DOCUMENT, &[holder(SLIDE_LIST, &list)]);
        let slide = holder(0x03EE, &[record(0x0F9E, &1i32.to_le_bytes(), 0)]);
        let at_slide = document.len() as u32;
        let mut directory = (1u32 | 2 << 20).to_le_bytes().to_vec();
        directory.extend_from_slice(&0u32.to_le_bytes());
        directory.extend_from_slice(&at_slide.to_le_bytes());
        let directory = record(PERSIST_DIRECTORY, &directory, 0);
        let at_directory = at_slide + slide.len() as u32;
        let mut edit = vec![0; 8];
        edit.extend_from_slice(&0u32.to_le_bytes());
        edit.extend_from_slice(&at_directory.to_le_bytes());
        edit.extend_from_slice(&[1, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0]);
        let at_edit = at_directory + directory.len() as u32;
        let stream = [document, slide, directory, record(USER_EDIT, &edit, 0)].concat();
        (stream, [at_slide, at_directory, at_edit])
    }

    #[test]
    fn a_header_without_text_gets_an_empty_one_and_every_offset_behind_it_moves() {
        let (stream, [slide, directory, edit]) = deck(&[header(0), header(1), chars("Body words")]);
        let (out, slots) = padded(&stream).unwrap();
        assert_eq!(out.len(), stream.len() + 8);
        assert_eq!(slots.len(), 1);
        // The empty atom follows the title header, before the body header.
        assert_eq!(&out[slots[0]..slots[0] + 8], &EMPTY_TEXT);
        assert_eq!(&out[slots[0] + 8..slots[0] + 20], &header(1)[..]);
        // The containers grew, so the slide, the directory and the edit stand 8 bytes later.
        let top = records(&out, 0..out.len()).unwrap();
        let starts: Vec<_> = top.iter().map(|r| r.at as u32).collect();
        assert_eq!(starts, [0, slide + 8, directory + 8, edit + 8]);
        let list = &records(&out, top[0].body.clone()).unwrap()[0];
        assert_eq!(records(&out, list.body.clone()).unwrap().len(), 5);
        let at = top[2].body.start;
        assert_eq!(long(&out, at + 8), Some(slide + 8));
        assert_eq!(long(&out, at + 4), Some(0));
        assert_eq!(long(&out, top[3].body.start + 12), Some(directory + 8));
        assert_eq!(long(&out, top[3].body.start + 8), Some(0));
    }

    #[test]
    fn a_last_header_without_text_moves_the_record_after_its_document() {
        let (stream, [slide, _, _]) = deck(&[header(1), chars("Body"), header(4)]);
        let (out, slots) = padded(&stream).unwrap();
        // The atom closes the list and the document, where the slide began.
        assert_eq!(slots, [slide as usize]);
        let top = records(&out, 0..out.len()).unwrap();
        assert_eq!(top[1].at as u32, slide + 8);
        assert_eq!(long(&out, top[2].body.start + 8), Some(slide + 8));
    }

    #[test]
    fn slots_that_hold_their_text_leave_the_stream_alone() {
        let (stream, _) = deck(&[header(0), chars("Title"), header(1), chars("Body")]);
        assert!(padded(&stream).is_none());
        // Text bytes count as text, and a deck without a slide list has no slot.
        let (stream, _) = deck(&[header(0), record(TEXT_BYTES, b"Title", 0)]);
        assert!(padded(&stream).is_none());
        let empty = holder(DOCUMENT, &[]);
        assert!(padded(&empty).is_none());
    }

    /// A deck whose `Current User` is a short stream. Its root entry states the size `stated` for all short
    /// streams, if there is one.
    fn held(stream: &[u8], edit: u32, stated: Option<u64>) -> Vec<u8> {
        let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        let user = [0x14, CLEAR, edit, 0, 0].map(u32::to_le_bytes).concat();
        let streams = [
            ("/PowerPoint Document", stream.to_vec()),
            ("/Current User", record(CURRENT_USER, &user, 0)),
        ];
        for (name, data) in streams {
            file.create_stream(name).unwrap().write_all(&data).unwrap();
        }
        file.flush().unwrap();
        let mut bytes = file.into_inner().into_inner();
        if let Some(stated) = stated {
            let shift = u16::from_le_bytes([bytes[30], bytes[31]]);
            let root = (long(&bytes, 48).unwrap() as usize + 1) << shift;
            bytes[root + 120..root + 128].copy_from_slice(&stated.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn a_short_stream_does_not_grow_in_a_file_that_states_a_wrong_size_for_it() {
        let (mut stream, [.., edit]) = deck(&[header(0), header(1), chars("Body words")]);
        stream.extend(record(0, &[0; 2 * SHORT], 0));
        assert!(pad(&held(&stream, edit, None), &stream).is_some());
        // The library would fill the file up to that size, here with four gigabytes.
        let damaged = held(&stream, edit, Some(0xFF00_0200));
        assert!(pad(&damaged, &stream).is_none());
        // A long stream stands apart from the short ones.
        stream[4 * HEADER] ^= 1;
        assert!(replaced(&damaged, &stream).is_some());
        assert!(replaced(&damaged, &stream[..SHORT / 2]).is_none());
    }

    #[test]
    fn a_damaged_stream_is_left_to_the_shared_reader() {
        let (stream, _) = deck(&[header(0), header(1), chars("Body words")]);
        // Cut inside the edit, inside the slide list, and a container that claims too much.
        assert!(padded(&stream[..stream.len() - 3]).is_none());
        assert!(padded(&stream[..40]).is_none());
        let mut long_list = stream.clone();
        put(&mut long_list, 12, 0x7FFF_FFF0);
        assert!(padded(&long_list).is_none());
        // A directory whose count runs past its record.
        let (mut stream, [_, directory, _]) = deck(&[header(0), header(1), chars("Body")]);
        let at = directory as usize + 8;
        put(&mut stream, at, 1 | 9 << 20);
        assert!(padded(&stream).is_none());
        let (stream, _) = deck(&[header(0), header(1), chars("Body")]);
        assert!(pad(b"not a compound file", &stream).is_none());
    }
}
