//! The shapes of a slide in the binary PowerPoint format: where each stands, and what the slide gives in
//! the order in which one reads it.
//!
//! The shared reader gives the texts of a slide in the order in which its shapes were drawn, and behind
//! them the tables that it finds in groups, the pictures and the names of embedded objects. Here each of
//! them comes to its shape, and the shapes come into the order of [`slide_order`]. Where a text of the
//! slide belongs to no shape for certain, all stay as they are.
use crate::{
    picture_signs::{LEAST, Picture},
    ppt_hidden::whole,
    ppt_lists::{Styles, Text},
    ppt_pictures::{
        CHILD_ANCHOR, CLIENT_ANCHOR, DG_CONTAINER, DRAWING, FSP, GROUP, GROUP_SPACE, PATRIARCH,
        SHAPE, covers, description, fill, mark, pib, properties, records, shape, sides_on_slide,
        tables,
    },
    ppt_tables::{read_i32, read_u32, shape_is_table, shape_wordart, wordart_paragraph},
    slide_heads,
    slide_order::{self, Letters, Node, Order, Side, Thing, beside, share},
    slide_titles::{self, Hand, LEVEL},
};
use office_oxide::{
    ir::{Element, Heading, Paragraph},
    ppt::{SlideText, TextRun},
};
use std::ops::Range;

pub(crate) mod ground;

const CLIENT_DATA: u16 = 0xF011;
const TEXT_BOX: u16 = 0xF00D;
const OBJECT_REFERENCE: u16 = 0x0BC1;
const PLACEHOLDER: u16 = 0x0BC3;
/// The placeholders of the date, the number, the foot and the head of a slide ([MS-PPT] 2.13.22).
const MARGINS: [u8; 4] = [7, 8, 9, 10];
/// How the lines of a text run ([MS-ODRAW] 2.3.21.8 `txflTextFlow`), and those that are upright and
/// follow one another from the right, as in books of East Asia.
const TEXT_FLOW: u16 = 0x0088;
const UPRIGHT: u32 = 1;
/// By how much a shape is turned.
const ROTATION: u16 = 0x0004;
/// How many units of a slide a point has, and how many stay free at both sides of a text box.
const POINT: f64 = 8.0;
const FREE: f64 = 115.0;
/// How deep groups may stand in one another. The shared reader goes less deep.
const DEPTH: usize = 64;
/// How often an object of a slide is compared with a shape that could hide it. Of a slide that asks for
/// more, no object is read.
const GLANCES: usize = 1 << 20;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Single,
    Group,
    /// A group whose members are the cells of a table.
    Table,
}

/// A shape of a slide.
pub(crate) struct Shape<'a> {
    /// The group that it stands in, by its place among the shapes.
    owner: Option<usize>,
    kind: Kind,
    /// Whether a flag of its own or of a group around it hides it.
    hidden: bool,
    /// Its left, top, right and bottom on the slide.
    frame: Option<[f64; 4]>,
    /// Its records. Those of a group are the ones of the shape that stands for it.
    body: &'a [u8],
    parts: Parts<'a>,
}

/// The records of a shape that say where it stands and what it holds.
#[derive(Clone, Copy, Default)]
struct Parts<'a> {
    form: Option<&'a [u8]>,
    /// Its place in its group, or on the slide.
    inner: Option<&'a [u8]>,
    outer: Option<&'a [u8]>,
    /// The space in which the members of a group count.
    space: Option<&'a [u8]>,
    data: Option<&'a [u8]>,
    text: Option<&'a [u8]>,
}

impl<'a> Parts<'a> {
    fn of(body: &'a [u8]) -> Self {
        let mut parts = Self::default();
        for (_, _, kind, data) in records(body) {
            let part = match kind {
                FSP => &mut parts.form,
                CHILD_ANCHOR => &mut parts.inner,
                CLIENT_ANCHOR => &mut parts.outer,
                GROUP_SPACE => &mut parts.space,
                CLIENT_DATA => &mut parts.data,
                TEXT_BOX => &mut parts.text,
                _ => continue,
            };
            // As in the shared reader, the first one counts.
            part.get_or_insert(data);
        }
        parts
    }

    /// A record of what PowerPoint adds to the shape.
    fn added(&self, kind: u16) -> Option<&'a [u8]> {
        child(self.data?, kind)
    }

    /// Where the shape stands on its slide. The members of a group count in its space.
    fn frame(&self, space: &Space) -> Option<[f64; 4]> {
        if let Some(data) = self.inner {
            return Some(space.put(sides(data)?));
        }
        Some(sides_on_slide(self.outer?, self.space)?.map(f64::from))
    }
}

impl<'a> Shape<'a> {
    /// The static text of a visible master can come from the master
    /// outline or WordArt. No placeholder, off-slide or hidden group
    /// may bring the words of a template back into the deck.
    pub(crate) fn fixed(&self, size: Option<[f64; 2]>) -> Option<&'a [u8]> {
        let [left, top, right, bottom] = self.frame?;
        let [width, height] = size?;
        let seen = 0. <= left
            && left < right
            && right <= width
            && 0. <= top
            && top < bottom
            && bottom <= height;
        (!self.hidden
            && self.kind == Kind::Single
            && seen
            && !crate::ppt_hidden::placeholder(self.body)
            && !crate::ppt_pictures::shape_zero_size(self.body))
        .then_some(self.body)
    }

    /// What kind of placeholder it is.
    fn role(&self) -> Option<u8> {
        self.parts.added(PLACEHOLDER)?.get(4).copied()
    }

    /// Whether it is the date, the number, the foot or the head of its slide.
    fn margin(&self) -> bool {
        self.role().is_some_and(|role| MARGINS.contains(&role))
    }

    /// Whether a master shows a margin of its slides here: in the placeholder for it, or where one of the
    /// `signs` for its words stands in a text.
    pub(crate) fn shows(&self, holder: u8, signs: &[u16]) -> bool {
        let mut text = records(self.parts.text.unwrap_or_default());
        !self.hidden
            && (self.role() == Some(holder) || text.any(|record| signs.contains(&record.2)))
    }

    /// The records of its text box, and what PowerPoint adds to the shape.
    pub(crate) fn text(&self) -> Option<(&'a [u8], &'a [u8])> {
        Some((self.parts.text?, self.parts.data.unwrap_or_default()))
    }
}

/// How the places in a group come to the slide.
#[derive(Clone, Copy)]
struct Space {
    scale: [f64; 2],
    shift: [f64; 2],
}

impl Space {
    const SLIDE: Self = Self {
        scale: [1.0; 2],
        shift: [0.0; 2],
    };

    /// The space of a group with this frame, whose members count in `inner`.
    fn group(frame: [f64; 4], inner: [f64; 4]) -> Self {
        let scale = [0, 1].map(|axis| {
            let counted = inner[axis + 2] - inner[axis];
            let own = frame[axis + 2] - frame[axis];
            if counted > 0.0 { own / counted } else { 1.0 }
        });
        let shift = [0, 1].map(|axis| frame[axis] - inner[axis] * scale[axis]);
        Self { scale, shift }
    }

    fn put(&self, [left, top, right, bottom]: [f64; 4]) -> [f64; 4] {
        let side = |value: f64, axis: usize| value * self.scale[axis] + self.shift[axis];
        [side(left, 0), side(top, 1), side(right, 0), side(bottom, 1)]
    }
}

pub(crate) fn child(holder: &[u8], kind: u16) -> Option<&[u8]> {
    records(holder)
        .find(|record| record.2 == kind)
        .map(|record| record.3)
}

fn sides(data: &[u8]) -> Option<[f64; 4]> {
    let side = |at: usize| read_i32(data, 4 * at).map(f64::from);
    Some([side(0)?, side(1)?, side(2)?, side(3)?])
}

/// The shapes of a slide in the order of the file, each group before its members.
pub(crate) fn shapes(slide: &[u8]) -> Vec<Shape<'_>> {
    let mut found = Vec::new();
    gather(slide, None, Space::SLIDE, false, DEPTH, &mut found);
    found
}

fn gather<'a>(
    holder: &'a [u8],
    owner: Option<usize>,
    space: Space,
    hidden: bool,
    depth: usize,
    found: &mut Vec<Shape<'a>>,
) {
    // The first shape of a group stands for the group and is listed already.
    let mut listed = owner.is_some();
    for (_, _, kind, body) in records(holder) {
        match kind {
            DRAWING | DG_CONTAINER if depth > 0 => {
                gather(body, owner, space, hidden, depth - 1, found);
            }
            GROUP if depth > 0 => {
                let own = child(body, SHAPE).unwrap_or_default();
                let parts = Parts::of(own);
                let flags = parts.form.and_then(|form| form.get(4));
                if flags.is_some_and(|flags| flags & PATRIARCH != 0) {
                    // It holds all shapes of the slide.
                    gather(body, None, space, hidden, depth - 1, found);
                    continue;
                }
                let place = parts.frame(&space);
                let within = match (place, parts.space.and_then(sides)) {
                    (Some(place), Some(inner)) => Space::group(place, inner),
                    _ => space,
                };
                let hidden = hidden || veiled(own);
                found.push(Shape {
                    owner,
                    kind: match shape_is_table(own) {
                        true => Kind::Table,
                        false => Kind::Group,
                    },
                    hidden,
                    frame: place,
                    body: own,
                    parts,
                });
                let at = found.len() - 1;
                gather(body, Some(at), within, hidden, depth - 1, found);
            }
            SHAPE if listed => listed = false,
            SHAPE => {
                let parts = Parts::of(body);
                found.push(Shape {
                    owner,
                    kind: Kind::Single,
                    hidden: hidden || veiled(body),
                    frame: parts.frame(&space),
                    body,
                    parts,
                });
            }
            _ => {}
        }
    }
}

/// What a shape gives to the text of its slide.
#[derive(Default)]
struct Holds {
    /// Its texts among those of the slide.
    texts: Range<usize>,
    /// The words of its WordArt.
    art: Option<String>,
    /// Its place among the shapes with a picture, and the picture that it names.
    picture: Option<(usize, usize)>,
    /// What somebody wrote about that picture.
    description: Option<String>,
    /// Its place among the embedded objects of the shared reader, and the number of the object if
    /// somebody sees it.
    object: Option<(usize, Option<u32>)>,
    /// Its place among the tables of the shared reader, and the end of its cell texts.
    grid: Option<(usize, usize)>,
}

/// The title of a slide.
pub(crate) struct Title {
    shape: usize,
    /// Its place among the texts of the slide, or nothing if it is WordArt.
    pub text: Option<usize>,
    /// The unit of the text at which it ends, if other lines follow.
    pub end: Option<usize>,
}

/// A heading below the title.
pub(crate) struct Head {
    /// Its place among the texts of the slide.
    pub text: usize,
    /// Its units there.
    pub units: Range<usize>,
}

/// The texts that one sees on a slide, each with the shape that it stands in and its place among the texts
/// of the slide, or nothing if it is WordArt or a table.
#[derive(Default)]
struct Seen {
    all: Vec<slide_titles::Text>,
    from: Vec<(usize, Option<usize>)>,
}

impl Seen {
    /// The unit at which a line begins, or nothing behind the last one.
    fn unit(&self, text: usize, line: usize) -> Option<usize> {
        self.all[text].lines.get(line).map(|line| line.at)
    }

    /// The text that looks like the title of a slide of this `height`.
    fn title(&self, height: f64) -> Option<Title> {
        let (found, many) = slide_titles::title(&self.all, height)?;
        let (shape, text) = self.from[found];
        let end = self.unit(found, many);
        Some(Title { shape, text, end })
    }
}

/// What a slide gives, in the order in which one reads it.
pub(crate) struct Page {
    holds: Vec<Holds>,
    order: Vec<usize>,
    /// The shape whose WordArt is the title.
    head: Option<usize>,
    /// The pictures of its shapes, each by its place among them.
    pictures: Vec<Picture>,
}

/// A slide as the shared reader gives it, and what the file says of it.
pub(crate) struct Stage<'a> {
    pub records: &'a [u8],
    pub shapes: &'a [Shape<'a>],
    /// The texts of all shapes, and where those of each shape end.
    pub texts: &'a [Text<'a>],
    pub ends: &'a [usize],
    pub slide: &'a SlideText,
    /// The width and the height of all slides.
    pub size: Option<[f64; 2]>,
    /// Whether it is the title page of the deck.
    pub opens: bool,
    /// Whether the deck has WordArt.
    pub art: bool,
    /// What its master says of its texts.
    pub styles: &'a Styles,
    /// Which of its shapes are drawings that surely stand on a dark ground, if any are.
    pub dark: &'a [bool],
}

impl Stage<'_> {
    /// The slide in the order of reading, or nothing if the elements stand as they should, its title and
    /// the headings below that.
    pub(crate) fn page(&self) -> (Option<Page>, Option<Title>, Vec<Head>) {
        let holds = self.holds();
        let titled = self.texts.iter().any(|text| text.title() && text.says());
        let tables = || {
            holds
                .iter()
                .filter(|hold| hold.grid.is_some())
                .nth(1)
                .is_some()
        };
        let seen = if titled && !self.speaks(&holds) && !tables() {
            Seen::default()
        } else {
            self.seen(&holds)
        };
        let height = self.size()[1];
        let title = if titled { None } else { seen.title(height) };
        let heads = self.heads(&holds, &seen, title.as_ref());
        let captions: Vec<_> = if heads.is_empty() {
            slide_heads::table_captions(&seen.all, height)
                .into_iter()
                .map(|(at, grid)| (seen.from[at].0, seen.from[grid].0))
                .filter(|(at, _)| title.as_ref().is_none_or(|title| title.shape != *at))
                .collect()
        } else {
            Vec::new()
        };
        let ((order, first), heads) = slide_heads::settle(
            &seen.all,
            |text| seen.from[text].0,
            heads,
            |pairs| {
                let found = title.as_ref().map(|title| title.shape);
                let pairs = if captions.len() >= 2 {
                    &captions
                } else {
                    pairs
                };
                let read = self.order(&holds, found, pairs);
                let order = read.0.clone();
                (read, order)
            },
        );
        let heads = heads.iter().filter_map(|head| {
            let from = seen.unit(head.text, head.lines.start)?;
            let to = seen.unit(head.text, head.lines.end);
            Some(Head {
                text: seen.from[head.text].1?,
                units: from..to.unwrap_or(usize::MAX),
            })
        });
        let heads = heads.collect();
        let title = title.or_else(|| self.named(first?, &holds));
        (self.arranged(holds, order, title.as_ref()), title, heads)
    }

    /// Whether the slide has as many words as one with headings, which need two signs each at least. That
    /// is cheaper to tell than how they look.
    fn speaks(&self, holds: &[Holds]) -> bool {
        let art = holds
            .iter()
            .filter_map(|own| own.art.as_ref())
            .map(String::len);
        let texts = self.texts.iter().map(|text| text.len());
        texts.chain(art).map(|many| many.div_ceil(2)).sum::<usize>() >= slide_heads::SPEAKS
    }

    /// The headings below the title.
    fn heads(&self, holds: &[Holds], seen: &Seen, title: Option<&Title>) -> Vec<slide_heads::Head> {
        let Some(size) = self.size else {
            return Vec::new();
        };
        let titled = seen.all.iter().zip(&seen.from).map(|(text, (shape, own))| {
            let title = title.filter(|title| (title.shape, title.text) == (*shape, *own));
            match title.map(|title| title.end) {
                Some(Some(end)) => text.lines.partition_point(|line| line.at < end),
                Some(None) => text.lines.len(),
                None if own.is_some_and(|own| self.texts[own].title()) => {
                    slide_titles::within(&text.lines)
                }
                None => 0,
            }
        });
        let titled: Vec<usize> = titled.collect();
        let shows = self.shapes.iter().zip(holds).filter_map(|(shape, own)| {
            let shows = own.picture.is_some() || own.object.is_some();
            let frame = shape.frame.filter(|_| shows && !shape.hidden)?;
            (!beside(frame, size)).then_some(frame)
        });
        let shows: Vec<[f64; 4]> = shows.collect();
        slide_heads::heads(&seen.all, &titled, &shows, size[1], || self.opens)
    }

    fn arranged(
        &self,
        holds: Vec<Holds>,
        order: Vec<usize>,
        title: Option<&Title>,
    ) -> Option<Page> {
        let texts = |at: &usize| holds[*at].texts.clone();
        let more = (holds.iter()).any(|holds| {
            let Holds {
                art,
                picture,
                object,
                grid,
                ..
            } = holds;
            art.is_some() || picture.is_some() || object.is_some() || grid.is_some()
        });
        if !more && order.iter().flat_map(texts).is_sorted() {
            return None;
        }
        let size = self.size();
        let shapes = self.shapes.iter().zip(&holds).enumerate();
        let pictures = shapes.filter_map(|(at, (shape, own))| {
            let (id, number) = own.picture.filter(|_| !shape.hidden)?;
            Some(Picture {
                id: u32::try_from(id).ok()?,
                share: shape.frame.map_or(0.0, |frame| share(frame, size)),
                file: Some((u32::try_from(number).ok()?, 0)),
                dark: self.dark.get(at) == Some(&true),
            })
        });
        let pictures = pictures.collect();
        let head = title.filter(|title| title.text.is_none());
        Some(Page {
            holds,
            order,
            head: head.map(|title| title.shape),
            pictures,
        })
    }

    /// The title that this shape has in a placeholder for it. As the shared reader has it, the first
    /// paragraph is the title and the others are text, unless they are short and look alike.
    fn named(&self, shape: usize, holds: &[Holds]) -> Option<Title> {
        let mut own = holds[shape].texts.clone();
        let text = own.find(|&at| self.texts[at].title() && self.texts[at].says())?;
        let lines = self.texts[text].lines(self.styles, room(self.shapes[shape].frame?));
        let many = slide_titles::within(&lines);
        slide_titles::short(&lines[..many]).then(|| Title {
            shape,
            text: Some(text),
            end: lines.get(many).map(|line| line.at),
        })
    }

    /// The texts that one sees on the slide, if its size is known.
    fn seen(&self, holds: &[Holds]) -> Seen {
        let mut texts = Seen::default();
        let Some(size) = self.size else {
            return texts;
        };
        let grid = |at: usize| self.shapes[at].kind == Kind::Table || holds[at].grid.is_some();
        let mut within = vec![false; self.shapes.len()];
        for (at, (shape, own)) in self.shapes.iter().zip(holds).enumerate() {
            within[at] = (shape.owner).is_some_and(|owner| within[owner] || grid(owner));
            let shows = |frame: &[f64; 4]| !shape.hidden && !within[at] && !beside(*frame, size);
            let Some(seen) = shape.frame.filter(shows) else {
                continue;
            };
            let mut add = |lines, text| {
                texts.from.push((at, text));
                texts.all.push(slide_titles::Text {
                    lines,
                    seen,
                    level: level(shape.body),
                    body: false,
                });
            };
            if grid(at) {
                add(Vec::new(), None);
            } else if !shape.margin() {
                for text in own.texts.clone().filter(|&at| self.texts[at].says()) {
                    add(self.texts[text].lines(self.styles, room(seen)), Some(text));
                }
                if let Some(art) = &own.art {
                    add(drawn(art, seen), None);
                }
            }
        }
        texts
    }

    fn size(&self) -> [f64; 2] {
        self.size.unwrap_or_else(|| {
            let frames = self.shapes.iter().filter_map(|shape| shape.frame);
            frames.fold([1.0; 2], |[wide, high], [_, _, right, bottom]| {
                [wide.max(right), high.max(bottom)]
            })
        })
    }

    fn holds(&self) -> Vec<Holds> {
        let mut start = 0;
        let ends = self.ends.iter().map(|&end| Holds {
            texts: std::mem::replace(&mut start, end)..end,
            ..Holds::default()
        });
        let mut holds: Vec<Holds> = ends.collect();
        // The shared reader drops the pictures and objects of the groups that it takes for tables.
        let mut within = vec![false; holds.len()];
        if !self.slide.tables.is_empty() {
            self.grids(&mut holds, &mut within);
        }
        let single = || (0..self.shapes.len()).filter(|&at| !within[at]);
        let pictures: Vec<(usize, usize)> = single()
            .filter_map(|at| Some((at, pib(self.shapes[at].body)?)))
            .collect();
        let numbers = pictures.iter().map(|(_, number)| number);
        if numbers.eq(&self.slide.image_refs) {
            for (place, (at, number)) in pictures.into_iter().enumerate() {
                holds[at].picture = Some((place, number));
                holds[at].description = self.described(at);
            }
        }
        if !self.slide.ole_object_refs.is_empty() {
            let refers = |at: usize| {
                let own = self.shapes[at].parts.added(OBJECT_REFERENCE)?;
                Some((at, read_u32(own, 0)?))
            };
            let objects: Vec<(usize, u32)> = single().filter_map(refers).collect();
            if objects.len() == self.slide.ole_object_refs.len() {
                let (size, above) = (self.size(), self.above());
                let few = objects.len().saturating_mul(above.len()) <= GLANCES;
                for (place, (at, number)) in objects.into_iter().enumerate() {
                    let seen = few && self.sees(at, &above, size);
                    holds[at].object = Some((place, seen.then_some(number)));
                }
            }
        }
        if self.art {
            for (shape, holds) in self.shapes.iter().zip(&mut holds) {
                if !shape.hidden {
                    holds.art = shape_wordart(shape.body);
                }
            }
        }
        holds
    }

    /// The shapes that hide what stands wholly behind them, by their places and frames. An object is
    /// none, because one often sees through its picture.
    fn above(&self) -> Vec<(usize, [f64; 4])> {
        let hides = |shape: &Shape| {
            let added = |kind| shape.parts.added(kind).is_some();
            shape.kind == Kind::Single
                && !shape.hidden
                && !added(OBJECT_REFERENCE)
                && covers(shape.body, added(PLACEHOLDER))
        };
        let shapes = self.shapes.iter().enumerate();
        shapes
            .filter(|(_, shape)| hides(shape))
            .filter_map(|(at, shape)| Some((at, shape.frame?)))
            .collect()
    }

    /// Whether somebody sees a shape. A part of it on the slide is enough, if no later shape hides all
    /// of it.
    fn sees(&self, at: usize, above: &[(usize, [f64; 4])], size: [f64; 2]) -> bool {
        let shape = &self.shapes[at];
        let Some(frame) = shape.frame else {
            return !shape.hidden;
        };
        let [left, top, right, bottom] = frame;
        let under = |&(other, own): &(usize, [f64; 4])| {
            other > at && own[0] <= left && own[1] <= top && own[2] >= right && own[3] >= bottom
        };
        !shape.hidden && share(frame, size) > 0.0 && !above.iter().any(under)
    }

    /// What somebody wrote about the picture of a shape, if one sees that.
    fn described(&self, at: usize) -> Option<String> {
        let shape = &self.shapes[at];
        let away = |size| shape.frame.is_some_and(|frame| beside(frame, size));
        let shows = !shape.hidden && !self.size.is_some_and(away);
        shows.then(|| description(shape.body)).flatten()
    }

    /// Find the groups that the shared reader gives as tables: it does so in the order of the file, and
    /// with all their texts. `within` tells which shapes stand in one.
    fn grids(&self, holds: &mut [Holds], within: &mut [bool]) {
        let mut tables = self.slide.tables.iter().enumerate();
        let mut next = tables.next();
        for at in 0..self.shapes.len() {
            let Some((place, table)) = next else {
                return;
            };
            if self.shapes[at].kind == Kind::Single || within[at] {
                continue;
            }
            let inside = |other: &Shape| other.owner.is_some_and(|owner| owner >= at);
            let end = (at + 1..self.shapes.len())
                .find(|&other| !inside(&self.shapes[other]))
                .unwrap_or(self.shapes.len());
            let own = &self.texts[holds[at].texts.start..self.ends[end - 1]];
            let own = own.iter().filter(|text| text.len() > 0);
            let given = table.rows.iter().flatten().flatten();
            if own.clone().count() != given.clone().count() {
                continue;
            }
            let mut own: Vec<String> = own.map(Text::string).collect();
            let mut given: Vec<&str> = given.map(|run: &TextRun| run.text.as_str()).collect();
            own.sort_unstable();
            given.sort_unstable();
            if own == given {
                holds[at].grid = Some((place, self.ends[end - 1]));
                within[at..end].fill(true);
                next = tables.next();
            }
        }
    }

    /// Solver rules name the two end shapes and the connector. Its
    /// line decorations supply the direction (MS-ODRAW).
    fn arrows(&self, things: &[Option<Thing>]) -> Vec<(usize, usize)> {
        let solver = child(self.records, DRAWING)
            .and_then(|records| child(records, DG_CONTAINER))
            .and_then(|drawing| child(drawing, 0xf005));
        let Some(solver) = solver.filter(|data| {
            self.shapes.len() <= slide_order::FLOW_LIMIT
                && data.len() <= 32 * slide_order::FLOW_LIMIT
        }) else {
            return Vec::new();
        };
        // Repeated rules may reference the same long shape. Read its
        // properties only once and reject conflicting decorations.
        let reversed = |shape: &Shape| {
            if shape.hidden || read_u32(shape.parts.form?, 4)? & 0x100 == 0 || !whole(shape.body) {
                return None;
            }
            let mut ends = [None; 2];
            for (id, complex, value) in properties(tables(shape.body)) {
                if (0x01d0..=0x01d1).contains(&id) {
                    if complex || !matches!(value, 0 | 1 | 2 | 5) {
                        return None;
                    }
                    if ends[usize::from(id - 0x01d0)].replace(value != 0).is_some() {
                        return None;
                    }
                }
            }
            match ends.map(Option::unwrap_or_default) {
                [false, true] => Some(false),
                [true, false] => Some(true),
                _ => None,
            }
        };
        let mut ids = std::collections::HashMap::new();
        let mut directions = Vec::with_capacity(self.shapes.len());
        for (at, shape) in self.shapes.iter().enumerate() {
            if let Some(id) = shape.parts.form.and_then(|data| read_u32(data, 0)) {
                ids.entry(id)
                    .and_modify(|old| *old = None)
                    .or_insert(Some(at));
            }
            directions.push(reversed(shape));
        }
        records(solver)
            .filter_map(|(_, _, kind, rule)| {
                if kind != 0xf012 || rule.len() != 24 {
                    return None;
                }
                let located = |at| ids.get(&read_u32(rule, at)?).copied().flatten();
                let text = |at| {
                    let n = located(at)?;
                    let own = things[n]?;
                    (own.words && !own.picture && !own.title && self.shapes[n].kind == Kind::Single)
                        .then_some(n)
                };
                let (a, b) = (text(4)?, text(8)?);
                Some(if directions[located(12)?]? {
                    (b, a)
                } else {
                    (a, b)
                })
            })
            .collect()
    }

    /// The shapes in the order of reading, the first title before all others, and the shape of that.
    /// `found` is the shape of the one that no placeholder has, and `heads` are headings, each with the
    /// shape below it that it names.
    fn order(
        &self,
        holds: &[Holds],
        found: Option<usize>,
        heads: &[(usize, usize)],
    ) -> (Vec<usize>, Option<usize>) {
        let nodes = self.shapes.iter().zip(holds).map(|(shape, holds)| Node {
            owner: shape.owner,
            group: shape.kind == Kind::Group && holds.grid.is_none(),
        });
        let nodes: Vec<Node> = nodes.collect();
        let size = self.size();
        let mut things: Vec<Option<Thing>> = (self.shapes.iter().zip(holds))
            .map(|(shape, holds)| self.thing(shape, holds, size))
            .collect();
        if let Some(thing) = found.and_then(|at| things[at].as_mut()) {
            thing.title = true;
        }
        let side = self.side();
        let read = slide_order::order(&nodes, size, side, heads, |at| things[at], |_| None);
        let read = if heads.is_empty() {
            slide_order::directed(&nodes, read, &self.arrows(&things))
        } else {
            read
        };
        let mut order = Vec::with_capacity(nodes.len());
        match read {
            Some(read) => follow(&read, None, &nodes, &mut order),
            None => order.extend(0..nodes.len()),
        }
        let title = |at: &usize| match found {
            Some(found) => *at == found,
            None => {
                self.shapes[*at].owner.is_none() && things[*at].is_some_and(|thing| thing.title)
            }
        };
        let first = order.iter().position(title);
        if let Some(first) = first {
            order[..=first].rotate_right(1);
        }
        let first = first.map(|_| order[0]);
        (order, first)
    }

    /// The side from which one reads the slide.
    fn side(&self) -> Side {
        if !self.texts.iter().any(Text::foreign) {
            return Side::Left;
        }
        let flow = |shape: &Shape| {
            let tables = tables(shape.body);
            let flow = properties(tables).filter(|own| own.0 == TEXT_FLOW && !own.1);
            flow.last().map(|own| own.2)
        };
        let mut letters = Letters::default();
        let mut start = 0;
        for (shape, &end) in self.shapes.iter().zip(self.ends) {
            let own = &self.texts[std::mem::replace(&mut start, end)..end];
            // Turned lines of European letters have the same mark. They are read from the left.
            let upright = own.iter().any(Text::foreign) && flow(shape) == Some(UPRIGHT);
            for text in own {
                letters.count(text.string().chars(), upright && text.foreign(), false);
            }
        }
        letters.side()
    }

    /// What a shape is for the order of reading, if it says or shows something on the slide.
    fn thing(&self, shape: &Shape, holds: &Holds, size: [f64; 2]) -> Option<Thing> {
        if shape.hidden || shape.kind == Kind::Group && holds.grid.is_none() {
            return None;
        }
        let frame = shape.frame?;
        let table = shape.kind == Kind::Table || holds.grid.is_some();
        let texts = &self.texts[holds.texts.clone()];
        let says = texts.iter().any(Text::says);
        let object = holds.object.is_some();
        let words = says || table || object || holds.art.is_some();
        if shape.margin() {
            return None;
        }
        // Words hang out of a frame that has no height, and nobody knows how far.
        let [left, top, right, bottom] = frame;
        if says && (right <= left || bottom <= top) {
            return None;
        }
        let share = share(frame, size);
        if share <= 0.0 && beside(frame, size) {
            return None;
        }
        let shows = || holds.picture.is_some() || fill(shape.body).is_some();
        if !words && (share < LEAST || !shows()) {
            return None;
        }
        Some(Thing {
            frame,
            seen: frame,
            letters: frame,
            framed: false,
            words,
            picture: object || !words,
            title: texts.iter().any(|text| text.title() && text.says()),
        })
    }
}

/// The shapes of a level and all in them, as they are read. A table keeps the order of its cells.
fn follow(read: &Order, level: Option<usize>, nodes: &[Node], order: &mut Vec<usize>) {
    for &at in read.get(&level).into_iter().flatten() {
        order.push(at);
        if nodes[at].group {
            follow(read, Some(at), nodes, order);
        } else {
            let within = |other: &usize| nodes[*other].owner.is_some_and(|owner| owner >= at);
            order.extend((at + 1..nodes.len()).take_while(within));
        }
    }
}

/// Whether a shape is hidden, or can be because its flags are damaged.
fn veiled(body: &[u8]) -> bool {
    shape(body).1 || !whole(body)
}

/// How wide the rows of a text in this frame can be, in points.
fn room([left, _, right, _]: [f64; 4]) -> f64 {
    (right - left - FREE) / POINT
}

/// Whether the lines of a shape run across the slide.
fn level(body: &[u8]) -> bool {
    let tables = tables(body);
    !properties(tables)
        .any(|(id, complex, value)| !complex && value != 0 && matches!(id, ROTATION | TEXT_FLOW))
}

/// The lines of WordArt, whose letters fill its frame.
fn drawn(words: &str, [_, top, _, bottom]: [f64; 4]) -> Vec<slide_titles::Line> {
    let mut lines = Vec::new();
    let high = 100.0 * (bottom - top) / POINT / words.split('\n').count() as f64;
    for words in words.split('\n') {
        let mut hand = Hand::new(0);
        hand.line.formula = false;
        hand.say(words, high as i32, false);
        hand.end(1.0, |_| 1.0, &mut lines);
    }
    lines
}

impl Page {
    /// The ranges of cell texts belonging to groups matched to the shared reader's tables.
    pub(crate) fn cell_texts(&self) -> impl Iterator<Item = (usize, Range<usize>)> {
        self.holds.iter().filter_map(|own| {
            let (table, end) = own.grid?;
            Some((table, own.texts.start..end))
        })
    }

    /// Put the elements of the slide into this order. `spans` tells for each of its texts which elements
    /// are its own, if that is known. `chart` gives an object that is a chart another name. Gives the
    /// pictures of the slide that have a place among them.
    pub(crate) fn arrange(
        self,
        elements: &mut Vec<Element>,
        spans: Option<&Vec<Option<Range<usize>>>>,
        mut chart: impl FnMut(u32) -> Option<String>,
    ) -> Vec<Picture> {
        // An embedded object comes as a picture without a file.
        let objects = elements.iter_mut().filter_map(|element| match element {
            Element::Image(own) if own.data.is_none() => Some(own),
            _ => None,
        });
        let mut objects: Vec<_> = objects.collect();
        for (place, number) in self.holds.iter().filter_map(|holds| holds.object) {
            if let Some(object) = objects.get_mut(place)
                && let Some(name) = number.and_then(&mut chart)
            {
                object.alt_text = Some(name);
            }
        }
        let Some(spans) = spans else {
            let behind = |own: &Element| matches!(own, Element::Image(_) | Element::Endnote(_));
            let at = elements.iter().position(behind).unwrap_or(elements.len());
            let art = self.holds.into_iter().filter_map(|holds| holds.art);
            elements.splice(at..at, art.map(wordart_paragraph));
            return Vec::new();
        };
        let mut parts: Vec<Option<Element>> = elements.drain(..).map(Some).collect();
        let places = |wanted: fn(&Element) -> bool| -> Vec<usize> {
            let own = |at: &usize| parts[*at].as_ref().is_some_and(wanted);
            (0..parts.len()).filter(own).collect()
        };
        let tables = places(|own| matches!(own, Element::Table(_)));
        let objects = places(|own| matches!(own, Element::Image(own) if own.data.is_none()));
        let mut holds = self.holds;
        for at in self.order {
            let own = std::mem::take(&mut holds[at]);
            for span in spans[own.texts].iter().flatten() {
                elements.extend(parts[span.clone()].iter_mut().filter_map(Option::take));
            }
            let art = own.art.map(wordart_paragraph);
            elements.extend(art.map(|mut art| match &mut art {
                Element::Paragraph(Paragraph { content, .. }) if self.head == Some(at) => {
                    Element::Heading(Heading {
                        level: LEVEL,
                        content: std::mem::take(content),
                        ..Heading::default()
                    })
                }
                _ => art,
            }));
            let table = own.grid.and_then(|(place, _)| tables.get(place));
            elements.extend(table.and_then(|&place| parts[place].take()));
            let object = own.object.and_then(|(place, _)| objects.get(place));
            let object = object.and_then(|&place| parts[place].take());
            match own.picture {
                Some((place, _)) => elements.push(mark(place, object, own.description)),
                None => elements.extend(object),
            }
        }
        elements.extend(parts.into_iter().flatten());
        self.pictures
    }
}
