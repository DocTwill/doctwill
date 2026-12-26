//! A lighter private copy for the shared reader. It decodes the record of each run of characters
//! three times, with a copy of every property, and the style sheet twice. Word begins a new run
//! wherever the language changes, the font of another script or the day of a revision, so that most
//! runs differ from the one before in nothing that anybody reads. So do most paragraphs. Here they
//! become one run, and the records keep only what is read. No character moves, and no offset in the
//! text.
use super::records::{self, Piece, Text, each, long, part, record, word};
use memchr::memchr_iter;
use std::mem;

/// The size of a page of runs ([MS-DOC] §2.9.33 and §2.9.174).
pub(super) const PAGE: usize = 512;
/// The number of a page, and the page as it was.
pub(super) type Old = (usize, [u8; PAGE]);
/// A page of the stream as it was, and as it is now.
pub(super) type Change = [[u8; PAGE]; 2];
/// The shared reader skips a page with as many runs as this.
const DENSE: usize = 64;
/// So many pages at the start of the stream hold its header.
const HEADER: usize = 2;
/// The versions of Word whose header the shared reader takes as it is. Of others, it finds the
/// language by the fonts.
const VERSIONS: std::ops::RangeInclusive<u16> = 0x65..=0x200;

/// What the runs of a page are.
#[derive(Clone, Copy)]
enum Kind {
    /// Characters. The font of signs counts only where the text has some.
    Characters {
        signs: bool,
    },
    Paragraphs,
}

impl Kind {
    /// Whether the shared reader or a module beside this one asks for a property.
    fn asks(self, code: u16) -> bool {
        match (self, code) {
            // Deleted, new, data, bold, italic, struck out, capitals, hidden, special.
            (Self::Characters { .. }, 0x0800 | 0x0801 | 0x0806 | 0x0835..=0x0837) => true,
            (Self::Characters { .. }, 0x083a..=0x083c | 0x0855) => true,
            // Marked with a pen, underlined, colour, raised, struck out twice.
            (Self::Characters { .. }, 0x2a0c | 0x2a3e | 0x2a42 | 0x2a48 | 0x2a53) => true,
            // Shifted, style, size, colour.
            (Self::Characters { .. }, 0x4845 | 0x4a30 | 0x4a43 | 0x6870) => true,
            // The place of a picture or an object, an inserted sign.
            (Self::Characters { .. }, 0x6a03 | 0x6a09) => true,
            (Self::Characters { signs }, 0x4a51) => signs,
            // In a table, the end of a row or of an inner cell or row, the names of columns.
            (Self::Paragraphs, 0x2416 | 0x2417 | 0x244b | 0x244c | 0x3404 | 0x6649) => true,
            // The level in a list and in the outline, alignment, list, style.
            (Self::Paragraphs, 0x260a | 0x2640 | 0x2403 | 0x2461 | 0x460b | 0x4600) => true,
            // Paragraph-relative placement of a floating table.
            (Self::Paragraphs, 0x360d | 0x940f) => true,
            // More properties elsewhere, the cells of a row and their fills.
            (Self::Paragraphs, 0x6645 | 0x6646) => true,
            (Self::Paragraphs, 0xd608 | 0xd609 | 0xd60c | 0xd612 | 0xd616) => true,
            _ => false,
        }
    }

    /// The end of a row, or what may be one. It stays a run of its own.
    fn row(self, code: u16) -> bool {
        matches!(self, Self::Paragraphs)
            && matches!(code, 0x2417 | 0x244c | 0xd608 | 0x6645 | 0x6646)
    }

    /// The bytes that tell the place of the record of a run.
    fn width(self) -> usize {
        match self {
            Self::Characters { .. } => 1,
            Self::Paragraphs => 13,
        }
    }
}

/// The numbers of the pages that a list holds, for characters (`0xfa`) or paragraphs (`0x102`). They
/// stand behind the offsets where the runs of each begin.
fn numbers(doc: &[u8], table: &[u8], pair: usize) -> Option<Vec<usize>> {
    let index = part(doc, table, pair)?;
    let count = index.len().checked_sub(4)? / 8;
    let numbers = index.get(4 * (count + 1)..)?.as_chunks().0.iter();
    let numbers = numbers.take(count.min(doc.len() / PAGE));
    let number = |&number: &[u8; 4]| (u32::from_le_bytes(number) & 0x3f_ffff) as usize;
    Some(numbers.map(number).collect())
}

/// The pages of the stream that are one thing only. In a damaged file they can be more.
pub(super) fn single(doc: &[u8], table: &[u8]) -> Option<Vec<bool>> {
    let mut uses = uses(doc.len() / PAGE, &Text::read(doc, table)?);
    for pair in [0xfa, 0x102] {
        for number in numbers(doc, table, pair)? {
            *uses.get_mut(number)? += 1;
        }
    }
    Some(uses.into_iter().map(|uses| uses == 1).collect())
}

/// The changes of the stream, by its pages as they were. Of a page that changed twice, the first
/// counts.
pub(super) fn changes(doc: &[u8], old: impl IntoIterator<Item = Old>) -> Option<Vec<Change>> {
    let mut old: Vec<_> = old.into_iter().collect();
    old.sort_by_key(|(number, _)| *number);
    old.dedup_by_key(|(number, _)| *number);
    let change = |(number, old): Old| Some([old, *doc.get(number * PAGE..)?.first_chunk()?]);
    old.into_iter().map(change).collect()
}

/// Make the runs of the stream fewer. `dense` tells that pages with too many runs are divided for
/// the shared reader. Gives the pages that changed. The stream stays as it is unless every page is
/// sound and its runs follow those of the page before: in a damaged file the runs of one page can
/// cover those of others, and then it counts how many there are.
pub(super) fn lighten(doc: &mut [u8], table: &[u8], dense: bool) -> Option<Vec<Old>> {
    let text = Text::read(doc, table)?;
    // The shared reader draws only these characters in the font of their run.
    let signs = text.pieces.iter().any(|piece| {
        let bytes = doc.get(piece.bytes()).unwrap_or_default();
        let sign = |at: usize| at % 2 == 1 && bytes[at - 1] >= 0x20;
        piece.width == 2 && memchr_iter(0xf0, bytes).any(sign)
    });
    let fonts = !signs && VERSIONS.contains(&word(doc, 2)?) && long(doc, 0x116)? != 0;
    let numbers = |pair| numbers(doc, table, pair);
    let (characters, paragraphs) = (numbers(0xfa)?, numbers(0x102)?);
    // In a damaged file a page can be more than one thing.
    let mut uses = uses(doc.len() / PAGE, &text);
    for &number in characters.iter().chain(&paragraphs) {
        *uses.get_mut(number)? += 1;
    }
    // Where a piece of the text begins or ends, a paragraph goes on elsewhere, and behind the body
    // stand the notes and the headers.
    let ends = |piece: &Piece| [piece.at, piece.bytes().end];
    let mut edges: Vec<_> = text.pieces.iter().flat_map(ends).collect();
    let stories = records::ends(doc, table)?.into_iter();
    edges.extend(stories.filter_map(|(_, end)| Some(text.find(end)?.1.start)));
    edges.sort_unstable();
    let mut lighter = Vec::new();
    for (kind, numbers) in [
        (Kind::Characters { signs }, characters),
        (Kind::Paragraphs, paragraphs),
    ] {
        let mut last = 0;
        for number in numbers {
            let page = doc.get(number * PAGE..)?.first_chunk::<PAGE>()?;
            let count = usize::from(page[PAGE - 1]);
            let before = mem::replace(&mut last, long(page, 4 * count)?);
            if uses[number] != 1 || long(page, 0)? < before {
                return None;
            }
            let fewer = fewer(page, kind, &edges)?;
            if dense || count < DENSE {
                lighter.extend(fewer.map(|page| (number, page)));
            }
        }
    }
    if fonts && uses.first() == Some(&1) {
        let mut header = *doc.first_chunk::<PAGE>()?;
        header[0x116..0x11a].fill(0);
        lighter.push((0, header));
    }
    let change = |(number, page): (usize, [u8; PAGE])| {
        let old = doc.get_mut(number * PAGE..)?.first_chunk_mut()?;
        Some((number, mem::replace(old, page)))
    };
    lighter.into_iter().map(change).collect()
}

/// Change the pages where they stand in the file. Its sectors begin at multiples of their size. It
/// stays as it is unless it holds each of them exactly once.
pub(super) fn put(file: &mut [u8], mut changes: Vec<Change>) -> bool {
    changes.sort_unstable();
    let mut places = vec![None; changes.len()];
    for (at, sector) in file.as_chunks::<PAGE>().0.iter().enumerate() {
        if let Ok(i) = changes.binary_search_by(|[old, _]| old.cmp(sector))
            && places[i].replace(at).is_some()
        {
            return false;
        }
    }
    let Some(places) = places.into_iter().collect::<Option<Vec<_>>>() else {
        return false;
    };
    for (at, [_, new]) in places.into_iter().zip(changes) {
        file[at * PAGE..][..PAGE].copy_from_slice(&new);
    }
    true
}

/// How often the header and the text use each page of the stream.
fn uses(count: usize, text: &Text) -> Vec<i32> {
    let mut edges = vec![0i32; count + 2];
    edges[0] += 1;
    edges[HEADER.min(count + 1)] -= 1;
    for piece in text.pieces.iter().filter(|piece| piece.len > 0) {
        edges[(piece.at / PAGE).min(count + 1)] += 1;
        edges[piece.bytes().end.div_ceil(PAGE).min(count + 1)] -= 1;
    }
    let mut open = 0;
    let uses = edges[..count].iter().map(|edge| {
        open += edge;
        open
    });
    uses.collect()
}

/// The page with fewer runs and shorter records, or nothing where there is nothing to gain. `None` if
/// the page is not as it should be.
fn fewer(page: &[u8; PAGE], kind: Kind, edges: &[usize]) -> Option<Option<[u8; PAGE]>> {
    let (count, width) = (usize::from(page[PAGE - 1]), kind.width());
    let places = 4 * (count + 1);
    let above = places + count * width;
    let mut new = [0; PAGE];
    // The records stand at the end of the page, each at an even place.
    let mut free = PAGE - 1;
    // The new place of each record by its old one, and whether it may be the end of a row.
    let mut known = [None::<(u8, bool)>; 256];
    // Where each new record stands, and where its list does.
    let (mut records, mut kinds) = ([(0u8, 0usize, 0usize); 256], 0);
    let (mut runs, mut shown) = (0, [0; 256]);
    let (mut last, mut shorter) = (None, false);
    for i in 0..count {
        let start = long(page, 4 * i)?;
        if start >= long(page, 4 * i + 4)? {
            return None;
        }
        let old = *page.get(places + i * width)?;
        let (place, row) = match known[usize::from(old)] {
            Some(place) => place,
            None => {
                let (mut list, mut size, mut row) = ([0; PAGE], 0, false);
                if old != 0 {
                    let whole = record(page, i, width > 1)?;
                    if 2 * usize::from(old) < above || width > 1 && whole.len() < 2 {
                        return None;
                    }
                    // The number of its style stands before the properties of a paragraph.
                    let style = if width > 1 { 2 } else { 0 };
                    list[..style].copy_from_slice(&whole[..style]);
                    size = style;
                    let properties = &whole[style..];
                    each(properties, |code, value| {
                        if kind.asks(code) {
                            let long = usize::from(code >> 13 == 6) + usize::from(code == 0xd608);
                            let property = &properties[value.start - long - 2..value.end];
                            list[size..size + property.len()].copy_from_slice(property);
                            size += property.len();
                            row |= kind.row(code);
                        }
                    })?;
                    shorter |= size < whole.len();
                }
                let list = &list[..size];
                let same = |(_, from, to): &&(u8, usize, usize)| new[*from..*to] == *list;
                let place = match records[..kinds].iter().find(same) {
                    _ if size == 0 => 0,
                    Some((place, ..)) => *place,
                    None => {
                        // The length of a paragraph is counted in pairs of bytes with itself, or
                        // without itself behind a zero.
                        let head = if width > 1 && size % 2 == 0 { 2 } else { 1 };
                        free = free.checked_sub(size + head)? & !1;
                        let length = if width > 1 { size.div_ceil(2) } else { size };
                        new[free + head - 1] = length as u8;
                        let (from, to) = (free + head, free + head + size);
                        new[from..to].copy_from_slice(list);
                        let place = (free / 2) as u8;
                        records[kinds] = (place, from, to);
                        kinds += 1;
                        place
                    }
                };
                known[usize::from(old)] = Some((place, row));
                (place, row)
            }
        };
        let joins = last == Some((place, false));
        if !joins || edges.binary_search(&(start as usize)).is_ok() {
            // The offsets of the runs stand before the records, so there is room for them.
            (new.get_mut(4 * runs..4 * runs + 4)?).copy_from_slice(&start.to_le_bytes());
            shown[runs] = place;
            runs += 1;
            last = Some((place, row));
        }
    }
    let end = 4 * runs;
    if runs == count && !shorter || end + 4 + runs * width > free {
        return Some(None);
    }
    new[end..end + 4].copy_from_slice(&page[places - 4..places]);
    let descriptors = new[end + 4..].chunks_mut(width);
    for (descriptor, place) in descriptors.zip(&shown[..runs]) {
        descriptor.fill(0);
        descriptor[0] = *place;
    }
    new[PAGE - 1] = runs as u8;
    Some(Some(new))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of runs that follow each other from the place `from` on, each as long as said, with
    /// the lists of their properties.
    fn page(from: u32, runs: &[(u32, &[u8])], para: bool) -> [u8; PAGE] {
        let (mut page, width) = ([0; PAGE], if para { 13 } else { 1 });
        let (mut at, mut free) = (from, PAGE - 1);
        let mut known = std::collections::HashMap::new();
        for (i, &(size, list)) in runs.iter().enumerate() {
            page[4 * i..4 * i + 4].copy_from_slice(&at.to_le_bytes());
            at += size;
            let place = *known.entry(list).or_insert_with(|| {
                let head = 1 + usize::from(para && list.len() % 2 == 0);
                free = (free - list.len() - head) & !1;
                let half = if para {
                    list.len().div_ceil(2)
                } else {
                    list.len()
                };
                page[free + head - 1] = half as u8;
                page[free + head..free + head + list.len()].copy_from_slice(list);
                (free / 2) as u8
            });
            page[4 * (runs.len() + 1) + width * i] = if list.is_empty() { 0 } else { place };
        }
        page[4 * runs.len()..4 * runs.len() + 4].copy_from_slice(&at.to_le_bytes());
        assert!(4 * (runs.len() + 1) + width * runs.len() <= free);
        page[PAGE - 1] = runs.len() as u8;
        page
    }

    /// Where the runs of a page begin and end, with their lists.
    fn runs(page: &[u8; PAGE], para: bool) -> Vec<(u32, u32, Vec<u8>)> {
        let run = |i: usize| {
            let list = record(page, i, para).unwrap().to_vec();
            (
                long(page, 4 * i).unwrap(),
                long(page, 4 * i + 4).unwrap(),
                list,
            )
        };
        (0..page[PAGE - 1].into()).map(run).collect()
    }

    fn lighter(page: &[u8; PAGE], kind: Kind, edges: &[usize]) -> [u8; PAGE] {
        fewer(page, kind, edges).flatten().expect("a lighter page")
    }

    const PLAIN: Kind = Kind::Characters { signs: false };
    const BOLD: &[u8] = &[0x35, 0x08, 1];

    fn language(id: u8, rest: &[u8]) -> Vec<u8> {
        [&[0x6d, 0x48, id, 4], rest].concat()
    }

    #[test]
    fn runs_that_differ_in_nothing_that_is_read_become_one() {
        let (english, german) = (language(9, &[]), language(7, &[]));
        let (loud, laut) = (language(9, BOLD), language(7, BOLD));
        let all: [(u32, &[u8]); 5] = [
            (4, &english),
            (6, &german),
            (2, &loud),
            (8, &laut),
            (10, &english),
        ];
        let new = lighter(&page(2048, &all, false), PLAIN, &[]);
        let bold = BOLD.to_vec();
        let expected = [
            (2048, 2058, vec![]),
            (2058, 2068, bold),
            (2068, 2078, vec![]),
        ];
        assert_eq!(runs(&new, false), expected);
        // Nothing is gained a second time.
        assert_eq!(fewer(&new, PLAIN, &[]), Some(None));
    }

    #[test]
    fn the_font_of_signs_stays_where_the_text_has_some() {
        let font: &[u8] = &[0x51, 0x4a, 3, 0, 0x4f, 0x4a, 3, 0];
        let one = page(2048, &[(4, font), (4, &[])], false);
        let new = lighter(&one, Kind::Characters { signs: true }, &[]);
        assert_eq!(runs(&new, false)[0].2, font[..4]);
        assert_eq!(runs(&lighter(&one, PLAIN, &[]), false).len(), 1);
    }

    #[test]
    fn paragraphs_join_but_for_the_ends_of_rows_and_of_the_text() {
        // Style 1, in a table; the same with space above it; the end of a row.
        let cell: &[u8] = &[1, 0, 0x16, 0x24, 1];
        let apart: &[u8] = &[1, 0, 0x16, 0x24, 1, 0x13, 0xa4, 20, 0];
        let row: &[u8] = &[1, 0, 0x16, 0x24, 1, 0x17, 0x24, 1];
        let prose: &[u8] = &[2, 0];
        let all = [
            (4, cell),
            (4, apart),
            (2, row),
            (2, row),
            (6, prose),
            (6, prose),
            (6, prose),
        ];
        let new = lighter(&page(2048, &all, true), Kind::Paragraphs, &[2072]);
        let ends: Vec<_> = runs(&new, true)
            .into_iter()
            .map(|run| (run.1, run.2))
            .collect();
        let expected = [
            (2056, cell),
            (2058, row),
            (2060, row),
            (2072, prose),
            (2078, prose),
        ];
        assert_eq!(ends, expected.map(|(end, list)| (end, list.to_vec())));
    }

    #[test]
    fn pages_change_only_in_a_file_that_holds_each_of_them_once() {
        let page = |byte: u8| [byte; PAGE];
        let changes = || vec![[page(7), page(70)], [page(3), page(30)]];
        let file = |bytes: &[u8]| bytes.iter().flat_map(|&byte| page(byte)).collect();
        for (sectors, expected) in [
            (&[1, 3, 5, 7, 9][..], Some([1, 30, 5, 70, 9])),
            // One is missing, or stands there twice.
            (&[1, 3, 5, 9], None),
            (&[1, 3, 5, 7, 3], None),
        ] {
            let mut bytes: Vec<u8> = file(sectors);
            let expected: Option<Vec<u8>> = expected.map(|sectors| file(&sectors));
            assert_eq!(put(&mut bytes, changes()), expected.is_some());
            assert!(bytes == expected.unwrap_or_else(|| file(sectors)));
        }
        // Two pages that were the same have become different ones.
        let mut bytes: Vec<u8> = file(&[1, 7]);
        let twice = vec![[page(7), page(70)], [page(7), page(71)]];
        assert!(!put(&mut bytes, twice) && bytes == file(&[1, 7]));
    }

    #[test]
    fn a_damaged_page_is_none() {
        let list = language(9, &[]);
        let good = page(2048, &[(4, &list), (4, &[])], false);
        assert!(fewer(&good, PLAIN, &[]).flatten().is_some());
        // Runs in the wrong order, a record among the places, one that ends behind the page and one
        // with half a property.
        let mut order = good;
        order[4..8].copy_from_slice(&2000u32.to_le_bytes());
        let mut early = good;
        early[12] = 4;
        let mut long = good;
        long[usize::from(good[12]) * 2] = 200;
        let mut half = good;
        half[usize::from(good[12]) * 2] = 3;
        for page in [order, early, long, half] {
            assert!(fewer(&page, PLAIN, &[]).is_none());
        }
    }

    /// Any page at all keeps what is read of it, place by place.
    #[test]
    fn whatever_a_page_holds_its_places_keep_what_is_read() {
        let mut seed = 7u64;
        let mut next = |below: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % below
        };
        let codes = [
            (0x0835u16, 1),
            (0x083c, 1),
            (0x486d, 2),
            (0x4a4f, 2),
            (0x4a51, 2),
            (0x6870, 4),
            (0x2416, 1),
            (0x2417, 1),
            (0x6649, 4),
            (0xa413, 2),
            (0x2403, 1),
            (0x460b, 2),
        ];
        let mut changed = 0;
        for turn in 0..4000 {
            let para = turn % 2 == 1;
            let lists: Vec<Vec<u8>> = (0..1 + next(6))
                .map(|_| {
                    let mut list = if para { vec![next(3) as u8, 0] } else { vec![] };
                    for _ in 0..next(5) {
                        let (code, size) = codes[next(codes.len())];
                        list.extend(code.to_le_bytes());
                        list.extend((0..size).map(|_| next(2) as u8));
                    }
                    list
                })
                .collect();
            let count = 1 + next(if para { 14 } else { 40 });
            let all: Vec<(u32, &[u8])> = (0..count)
                .map(|_| (1 + next(9) as u32, lists[next(lists.len())].as_slice()))
                .collect();
            let mut old = page(2048, &all, para);
            // Every third page is damaged somewhere.
            if turn % 3 == 0 {
                old[next(PAGE)] = next(256) as u8;
            }
            let kind = if para { Kind::Paragraphs } else { PLAIN };
            let Some(Some(new)) = fewer(&old, kind, &[]) else {
                continue;
            };
            changed += 1;
            let read = |list: &[u8]| {
                let style = if para { 2.min(list.len()) } else { 0 };
                let mut kept = list[..style].to_vec();
                each(&list[style..], |code, value| {
                    if kind.asks(code) {
                        kept.extend(code.to_le_bytes());
                        kept.extend(&list[style..][value]);
                    }
                });
                kept
            };
            // Each old run lies in a new one with the same list, and no border is new.
            let (old, new) = (runs(&old, para), runs(&new, para));
            let borders: Vec<_> = old.iter().flat_map(|run| [run.0, run.1]).collect();
            assert!(
                new.iter()
                    .all(|run| borders.contains(&run.0) && borders.contains(&run.1))
            );
            for (start, end, list) in &old {
                let within = |run: &&(u32, u32, Vec<u8>)| run.0 <= *start && *end <= run.1;
                let place = new.iter().find(within).expect("a run at this place");
                assert_eq!(read(list), read(&place.2), "page {turn}, place {start}");
            }
        }
        assert!(changed > 2000, "{changed}");
    }
}
