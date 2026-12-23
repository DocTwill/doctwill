//! Text boxes of Word 97 files that Word does not show. The texts of all boxes follow each other
//! in a story of their own, and the file names the shape of each ([MS-DOC] §2.9.106, FTXBXS). The
//! shared reader gives them all. But Word hides a shape by its own flag, with the group around
//! it, or with the character that it is anchored to. Where the file does not tell, the text stays
//! out.
use super::{
    pictures::escher_complete,
    records::{Part, State, long, part, word},
};
use crate::ppt_pictures::{FLAGS, FSP, GROUP, HIDDEN, PROPERTIES, SHAPE, properties, records};
use doctwill_core::Builder;
use office_oxide::{DocumentIR, ir::Element};
use std::collections::HashMap;

/// Where the file names the texts of the boxes and the places of the shapes ([MS-DOC] §2.8.27,
/// PlcfSpa), in the body and in the headers.
const PARTS: [(usize, usize); 2] = [(0x25a, 0x1da), (0x26a, 0x1e2)];
const DRAWING: u16 = 0xf002;
/// The property whose upper half is the number of the text of a shape ([MS-ODRAW] §2.3.21.1).
const TEXT: u16 = 0x80;
/// The flag of a shape that was deleted ([MS-ODRAW] §2.2.40).
const DELETED: u32 = 8;

#[derive(Default)]
pub(super) struct Boxes {
    states: [Option<Vec<State>>; 2],
    /// The last box whose words were left out.
    last: Option<(usize, usize)>,
    /// How many boxes with words Word hides, and whether it cannot be told of others.
    hidden: usize,
    lost: bool,
    /// The texts are still in the file, so all boxes leave the finished document.
    pub unchecked: bool,
}

impl Boxes {
    /// What Word does with the text of a box, or of any other story. `anchors` says what it does
    /// with the characters that shapes of the body and of the headers are anchored to. They stand
    /// before all boxes.
    pub fn state(
        &mut self,
        (doc, table): (&[u8], &[u8]),
        anchors: &[HashMap<usize, State>; 2],
        kind: Part,
        number: usize,
    ) -> State {
        let kind = match kind {
            Part::Box => 0,
            Part::HeaderBox => 1,
            _ => return State::Shown,
        };
        let read = || read(doc, table, kind, &anchors[kind]).unwrap_or_default();
        let states = self.states[kind].get_or_insert_with(read);
        states.get(number).copied().unwrap_or_default()
    }

    /// Words of a box are left out. Each box counts once.
    pub fn leave_out(&mut self, kind: Part, number: usize, state: State) {
        if self.last != Some((kind as usize, number)) {
            self.last = Some((kind as usize, number));
            self.hidden += usize::from(state == State::Hidden);
            self.lost |= state == State::Lost;
        }
    }

    /// The changed text could not be written into the file.
    pub fn fail_closed(&mut self) {
        self.unchecked |= self.last.is_some();
    }

    pub fn apply(mut self, ir: &mut DocumentIR, out: &mut Builder) {
        if self.unchecked {
            self.hidden = 0;
            for section in &mut ir.sections {
                let count = section.elements.len();
                let elements = &mut section.elements;
                elements.retain(|element| !matches!(element, Element::TextBox(_)));
                self.lost |= elements.len() < count;
            }
        }
        crate::visibility::left_out(out, "shapes", self.hidden);
        if self.lost {
            out.field("incomplete", true);
            out.warn(
                "Left out text boxes of a DOC file whose visibility could not be verified.".into(),
            );
        }
    }
}

/// What Word does with the text of each box, in their order.
fn read(
    doc: &[u8],
    table: &[u8],
    kind: usize,
    anchors: &HashMap<usize, State>,
) -> Option<Vec<State>> {
    let (texts, spa) = (
        part(doc, table, PARTS[kind].0)?,
        part(doc, table, PARTS[kind].1)?,
    );
    let count = spa.len().checked_sub(4)? / 30;
    let mut places = HashMap::new();
    for i in 0..count {
        let anchor = anchors.get(&(long(spa, 4 * i)? as usize)).copied();
        let id = long(spa, 4 * (count + 1) + 26 * i)?;
        worst(&mut places, id, anchor.unwrap_or_default());
    }
    let shapes = shapes(drawing(part(doc, table, 0x22a)?, kind)?, &places)?;
    let (mut ids, mut numbers) = (HashMap::new(), HashMap::new());
    for (id, number, state) in shapes {
        worst(&mut ids, id, state);
        // Boxes that continue the text of another one have its number. So has the same box in the
        // header of a first page or of the even pages, also where Word does not use that header.
        let known = numbers.entry(number).or_insert(state);
        *known = together(*known, state);
    }
    let count = texts.len().checked_sub(4)? / 26;
    let states = (0..count).map(|i| {
        let entry = texts.get(4 * (count + 1) + 22 * i..)?;
        // Word ignores the text of a spare box, which the last one always is.
        if i + 1 == count || word(entry, 8)? != 0 {
            return Some(State::Deleted);
        }
        let own = ids.get(&long(entry, 14)?).copied();
        let state = match numbers.get(&(i as u32 + 1)) {
            Some(&state) => own.map_or(state, |own| together(own, state)),
            None => own.unwrap_or_default(),
        };
        Some(state)
    });
    states.collect()
}

/// What Word does with a text that two boxes have. One that is not there takes nothing from the other.
fn together(one: State, other: State) -> State {
    match (one, other) {
        (State::Deleted, state) | (state, State::Deleted) => state,
        _ => one.max(other),
    }
}

fn worst(states: &mut HashMap<u32, State>, key: u32, state: State) {
    let known = states.entry(key).or_insert(state);
    *known = state.max(*known);
}

/// The drawing of the body or of the headers ([MS-DOC] §2.9.172), without the shapes that were
/// deleted, which follow it.
fn drawing(all: &[u8], kind: usize) -> Option<&[u8]> {
    let mut rest = all.get(8 + long(all, 4)? as usize..)?;
    while let Some((&label, more)) = rest.split_first() {
        let end = (long(more, 4)? as usize).checked_add(8)?;
        let body = more.get(8..end)?;
        if word(more, 2)? == DRAWING && usize::from(label) == kind {
            let group = records(body).find(|record| record.2 == GROUP)?.3;
            return escher_complete(body).then_some(group);
        }
        rest = &more[end..];
    }
    None
}

/// The id of each shape in a drawing, the number of its text and what Word does with it. `None`
/// when a part of the drawing cannot be read.
fn shapes(drawing: &[u8], places: &HashMap<u32, State>) -> Option<Vec<(u32, u32, State)>> {
    let mut shapes = Vec::new();
    let mut groups = vec![(drawing, 0, State::Shown)];
    while let Some((group, depth, mut outer)) = groups.pop() {
        if !escher_complete(group) {
            return None;
        }
        let mut first = true;
        for (_, _, kind, body) in records(group) {
            match kind {
                SHAPE => {
                    let (id, number, mut state) = shape(body)?;
                    // The text names the places of the shapes in the drawing, and of the groups,
                    // but not of the shapes in a group.
                    if depth == usize::from(first) {
                        state = state.max(places.get(&id).copied().unwrap_or_default());
                    }
                    state = state.max(outer);
                    shapes.push((id, number, state));
                    // The first shape of a group stands for the group.
                    if first {
                        outer = state;
                    }
                    first = false;
                }
                _ if first => return None,
                GROUP => groups.push((body, depth + 1, outer)),
                _ => {}
            }
        }
    }
    Some(shapes)
}

/// The id of a shape, the number of its text, and what its own flags do with it.
fn shape(body: &[u8]) -> Option<(u32, u32, State)> {
    let about = records(body).find(|record| record.2 == FSP)?.3;
    let deleted = long(about, 4)? & DELETED != 0;
    let mut state = [State::Shown, State::Deleted][usize::from(deleted)];
    let mut number = 0;
    let tables = || records(body).filter(|record| PROPERTIES.contains(&record.2));
    // What is missing may hide the shape.
    if !escher_complete(body) || tables().any(|table| table.3.len() < 6 * usize::from(table.1)) {
        return None;
    }
    for (property, complex, value) in properties(tables()) {
        match property {
            TEXT => number = value >> 16,
            FLAGS if complex => return None,
            FLAGS if value & HIDDEN == HIDDEN => state = state.max(State::Hidden),
            _ => {}
        }
    }
    Some((long(about, 0)?, number, state))
}
