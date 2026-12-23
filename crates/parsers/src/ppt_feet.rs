//! The date and the foot that a binary deck sets for the edge of its slides ([MS-PPT] 2.4.15.2).
//!
//! No shape of a slide holds these words. Its master has a place for each of them, and a slide shows them
//! there. The shared reader puts them behind the texts of every slide, as if they were its own. Here they
//! get their roles, and those that a slide does not show go away.
use crate::{
    ppt_hidden::{TEXT_CHARS, decode},
    ppt_pictures::{MASTER_OBJECTS, records, slide_master_ref},
    ppt_scene::{child, shapes},
    ppt_tables::{Listed, Live, read_u16, read_u32},
    visibility::left_out,
};
use doctwill_core::Builder;
use office_oxide::{
    DocumentIR,
    ir::{Element, InlineContent},
};
use std::collections::{HashMap, HashSet};

const DOCUMENT_ATOM: u16 = 0x03E9;
const SLIDE_ATOM: u16 = 0x03EF;
const STRING: u16 = 0x0FBA;
/// Headers and footers of a deck or of a slide, and their flags.
const HEADERS_FOOTERS: u16 = 0x0FD9;
const HEADERS_FOOTERS_ATOM: u16 = 0x0FDA;
/// Those for slides. Pages of notes have others.
const OF_SLIDES: u16 = 3;
/// The layout of a title slide ([MS-PPT] 2.13.25).
const TITLE_SLIDE: u32 = 0;
/// How many masters follow one another at most. Two do in a sound deck.
const MASTERS: usize = 8;

/// What stands at the edge of a slide.
struct Margin {
    role: &'static str,
    /// The string that holds its words, and the flags that show them.
    string: u16,
    flags: u16,
    /// Its placeholder on a master, and the signs in a text there for which its words come.
    holder: u8,
    signs: &'static [u16],
}

const MARGINS: [Margin; 2] = [
    Margin {
        role: "ftr",
        string: 2,
        flags: 0x20,
        holder: 9,
        signs: &[0x0FFA],
    },
    Margin {
        role: "dt",
        string: 0,
        flags: 5,
        holder: 7,
        signs: &[0x0FF7, 0x0FF8, 0x1015],
    },
];

type Shown = [bool; MARGINS.len()];

/// The words of each margin that a deck or a slide sets, if it sets any.
fn margins(body: &[u8]) -> Option<[String; MARGINS.len()]> {
    let own = records(body)
        .find(|record| record.2 == HEADERS_FOOTERS && record.1 == OF_SLIDES)?
        .3;
    let flags = child(own, HEADERS_FOOTERS_ATOM).and_then(|atom| read_u16(atom, 2));
    let flags = flags.unwrap_or(0);
    Some(MARGINS.map(|margin| {
        let strings = records(own)
            .filter(|_| flags & margin.flags == margin.flags)
            .filter(|record| record.2 == STRING && record.1 == margin.string);
        let words = strings.map(|record| decode(TEXT_CHARS, record.3).trim().to_owned());
        words
            .filter(|words| !words.is_empty())
            .last()
            .unwrap_or_default()
    }))
}

/// What the masters of a deck show at the edge of its slides.
struct Edges<'a> {
    masters: HashMap<u32, Listed<'a>>,
    /// Whether a title slide leaves out what the others have there.
    bare: bool,
    known: HashMap<u32, Option<Shown>>,
}

impl<'a> Edges<'a> {
    fn new(live: &Live<'a>) -> Self {
        let atom = child(live.document, DOCUMENT_ATOM).unwrap_or_default();
        let masters = live.list(1).into_iter().rev();
        Self {
            masters: masters.map(|master| (master.id, master)).collect(),
            bare: atom.get(37).is_some_and(|&omits| omits != 0),
            known: HashMap::new(),
        }
    }

    /// Which margins a slide shows. Nothing if the deck does not say it.
    fn of(&mut self, slide: &[u8]) -> Option<Shown> {
        let atom = child(slide, SLIDE_ATOM)?;
        let follows = read_u16(atom, 20)? & MASTER_OBJECTS != 0;
        if !follows || self.bare && read_u32(atom, 0)? == TITLE_SLIDE {
            return Some(Shown::default());
        }
        let master = read_u32(atom, 12)?;
        let known = self.known.entry(master);
        *known.or_insert_with(|| places(&self.masters, master))
    }
}

/// The margins that have a place on a master, or on one whose shapes it shows as well.
fn places(masters: &HashMap<u32, Listed>, master: u32) -> Option<Shown> {
    let mut own = masters.get(&master).filter(|own| !own.body.is_empty())?;
    let mut found = Shown::default();
    for _ in 0..MASTERS {
        for shape in shapes(own.body) {
            for (found, margin) in found.iter_mut().zip(&MARGINS) {
                *found |= shape.shows(margin.holder, margin.signs);
            }
        }
        let next = slide_master_ref(own.body, MASTER_OBJECTS);
        match next.and_then(|next| masters.get(&next)) {
            Some(next) => own = next,
            None => break,
        }
    }
    Some(found)
}

/// Give the words at the edge of each slide their roles, and leave out those that the slide does not show.
pub(crate) fn apply(out: &mut Builder, live: &Live, ir: &mut DocumentIR) {
    let common = margins(live.document);
    let (mut edges, mut unseen) = (None, HashSet::new());
    for (slide, section) in live.slides().into_iter().zip(&mut ir.sections) {
        let own = margins(slide.body);
        let Some(lines) = own.as_ref().or(common.as_ref()) else {
            continue;
        };
        if lines.iter().all(String::is_empty) {
            continue;
        }
        let shown = edges.get_or_insert_with(|| Edges::new(live)).of(slide.body);
        let elements = &mut section.elements;
        let mut end = elements.len();
        for (at, margin) in MARGINS.iter().enumerate().rev() {
            let words = &lines[at];
            let says = |element: &Element| {
                matches!(element, Element::Paragraph(line)
                    if matches!(line.content.as_slice(), [InlineContent::Text(own)] if own.text.trim() == words))
            };
            if words.is_empty() {
                continue;
            }
            let Some(place) = elements[..end].iter().rposition(says) else {
                continue;
            };
            end = place;
            if shown.is_some_and(|shown| !shown[at]) {
                elements.remove(place);
                unseen.insert(words.clone());
            } else if let Element::Paragraph(line) = &mut elements[place] {
                line.placeholder_role = Some(margin.role.to_owned());
            }
        }
    }
    left_out(out, "text", unseen.len());
}
