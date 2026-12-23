//! The charts of a deck from before 2007. Each is an object of another program: Microsoft Graph, which
//! draws those of PowerPoint, or Excel ([MS-PPT] 2.10.27 and 2.10.34). The object is a file of its own
//! within the deck, and the slide shows a picture of it. Where the values of the chart can be read they
//! take the place of that picture, in the form of the charts of later decks.
use crate::{
    charts::StandIns,
    ppt_pictures::{inflated, records},
    ppt_tables::{Live, read_u32},
    room::Limit,
    xls_book::plots::{Alone, CHART, points},
};
use doctwill_core::Limits;
use flate2::read::ZlibDecoder;
use std::{borrow::Cow, collections::HashMap, io::Read};

const OBJECTS: u16 = 0x0409;
const EMBEDDED: u16 = 0x0FCC;
const OBJECT: u16 = 0x0FC3;
const STORAGE: u16 = 0x1011;
/// The name of the program is one of the strings of an object.
const STRING: u16 = 0x0FBA;
const PROGRAM: u16 = 2;
/// The slide shows what the object holds, and not an icon (`drawAspect`).
const CONTENT: u32 = 1;
/// The programs that draw charts by their numbers (`ExOleObjSubTypeEnum`): Excel, Graph, and Excel
/// with two more for its charts.
const PROGRAMS: [u32; 4] = [3, 4, 13, 14];

/// The charts among the objects of a deck. Each is read when a slide shows it.
pub(crate) struct Charts<'a> {
    kept: &'a mut StandIns,
    /// The numbers under which the files of the objects were saved, once a slide shows one.
    files: Option<HashMap<u32, u32>>,
    marks: HashMap<u32, Option<String>>,
    /// How many bytes all these files may still have, and one of them.
    bytes: usize,
    most: usize,
    /// What is left for the points of all charts.
    points: usize,
    limits: [Limit; 2],
    /// How many objects find no room, and the limit that the first one of them needs more of.
    lost: Option<(usize, Limit)>,
}

impl<'a> Charts<'a> {
    pub fn new(kept: &'a mut StandIns, limits: &Limits) -> Self {
        Self {
            kept,
            files: None,
            marks: HashMap::new(),
            bytes: limits.max_archive_bytes,
            most: limits.max_archive_bytes / 8,
            points: points(limits.max_cells),
            limits: [
                ("max_archive_bytes", limits.max_archive_bytes),
                ("max_cells", limits.max_cells),
            ],
            lost: None,
        }
    }

    /// How many objects were not read, and the limit that leaves no room for them. Their names say what
    /// they are.
    pub fn lost(self) -> Option<(usize, Limit)> {
        self.lost
    }

    fn lose(&mut self, limit: Limit) -> Option<String> {
        self.lost.get_or_insert((0, limit)).0 += 1;
        None
    }

    /// The mark of the chart that an object is. Nothing for all others.
    pub fn mark(&mut self, live: &Live<'_>, object: u32) -> Option<String> {
        if let Some(known) = self.marks.get(&object) {
            return known.clone();
        }
        let files = self.files.get_or_insert_with(|| files(live.document));
        let file = files.get(&object).copied();
        let mark = file.and_then(|file| self.read(live, file));
        self.marks.insert(object, mark.clone());
        mark
    }

    fn read(&mut self, live: &Live<'_>, file: u32) -> Option<String> {
        let (kind, instance, body) = live.saved(file)?;
        if kind != STORAGE {
            return None;
        }
        let [bytes, cells] = self.limits;
        let most = self.most.min(self.bytes);
        let mut file = Cow::Borrowed(body);
        let mut whole = true;
        if instance > 0 {
            // Its size stands in front of what is packed.
            let (size, packed) = body.split_first_chunk()?;
            let size = u32::from_le_bytes(*size) as usize;
            let plain = (size <= most).then(|| inflated(packed, size)).flatten();
            file = plain.map_or_else(
                || {
                    let mut plain = Vec::new();
                    let packed = ZlibDecoder::new(packed).take(most as u64 + 1);
                    whole = { packed }.read_to_end(&mut plain).is_ok();
                    plain.into()
                },
                Cow::Owned,
            );
        }
        self.bytes = self.bytes.saturating_sub(file.len());
        if file.len() > most {
            return self.lose(bytes);
        }
        let room = self.points.min(CHART);
        let mut left = room;
        let alone = Alone::read(&file, cells.1, &mut left).filter(|_| whole);
        self.points -= room - left;
        let alone = alone?;
        // Microsoft Graph and Excel draw no chart with more points than that.
        if alone.part.is_none() && room < CHART {
            return self.lose(cells);
        }
        self.kept.keep(alone)
    }
}

/// The objects that can be charts, by the numbers with which shapes name them.
fn files(document: &[u8]) -> HashMap<u32, u32> {
    let list = records(document).find(|record| record.2 == OBJECTS);
    let objects = records(list.map_or(&[], |record| record.3));
    let objects = objects.filter(|record| record.2 == EMBEDDED);
    let file = |object: &[u8]| {
        let own = records(object).find(|record| record.2 == OBJECT)?.3;
        let name = records(object).find(|record| (record.1, record.2) == (PROGRAM, STRING));
        let program = read_u32(own, 12)?;
        let draws = match name {
            None => program == 0,
            Some((.., name)) => {
                let letters: Vec<u8> = name.iter().copied().step_by(2).take(8).collect();
                letters == b"MSGraph." || letters.starts_with(b"Excel.")
            }
        };
        let shows = read_u32(own, 0)? == CONTENT && (draws || PROGRAMS.contains(&program));
        shows.then_some((read_u32(own, 8)?, read_u32(own, 16)?))
    };
    objects.filter_map(|record| file(record.3)).collect()
}
