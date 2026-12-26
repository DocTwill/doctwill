//! What stands where on a slide: the order in which one reads it, the title that no placeholder has, and
//! how much of the slide its pictures take.
use super::{
    Element, Signs, Styles, attr, complete, family, heavy, is_drawing, is_foot, points, tag, worded,
};
use crate::tree::NodeId;
use crate::{
    office::letters::wide,
    pdf_evidence::right_to_left,
    picture_signs::{LEAST, Picture},
    slide_heads,
    slide_order::{self, Letters, Node, Order, Side, Thing, beside, share},
    slide_titles::{self, Hand, Line},
};
use std::collections::HashMap;

/// How deep groups may stand in one another. What stands deeper keeps the order of the file.
const DEPTH: usize = 64;
/// The size of letters of which the file says nothing, and what stays free in a text box at both sides, in
/// points.
const USUAL: f32 = 18.0;
const FREE: f64 = 14.0;
/// How much of a text a picture above it covers that hides it.
const COVERED: f64 = 0.9;

/// How a slide is read.
#[derive(Default)]
pub(super) struct Slide<'a> {
    /// The parts of the slide and of its groups that are read in another order than the file has them in.
    members: HashMap<NodeId, Vec<Element<'a>>>,
    /// The paragraphs of its title that are still to come, each with how many of its lines the title
    /// takes, what those before them say, and what stands apart from these.
    head: HashMap<NodeId, usize>,
    sections: HashMap<NodeId, u8>,
    words: String,
    aside: Vec<Element<'a>>,
    /// Whether it shows a picture.
    pub pictures: bool,
}

impl<'a> Slide<'a> {
    pub fn new(page: Element<'a>, scene: &Scene<'a>, styles: &Styles<'a>) -> Self {
        let placed = scene.placed(styles);
        let observed = placed.is_none() || scene.parts.len() <= slide_heads::TEXTS;
        let (texts, from) = if observed {
            scene.observed(styles)
        } else {
            Default::default()
        };
        let title = placed.or_else(|| scene.plain(&texts, &from));
        let index = title.as_ref().map(|title| title.part);
        // A drawing may hold thousands of frames. Their visible text
        // still supplies the title, but no per-frame heading search.
        let heads = if texts.is_empty() || scene.parts.len() > slide_heads::TEXTS {
            Vec::new()
        } else {
            let titled: Vec<_> = texts
                .iter()
                .zip(&from)
                .map(|(text, (at, _))| {
                    if Some(*at) == index {
                        text.lines.len()
                    } else {
                        0
                    }
                })
                .collect();
            let shows: Vec<_> = scene
                .parts
                .iter()
                .filter(|part| part.shows && pictured(part.shape))
                .filter_map(|part| part.frame)
                .collect();
            let opens = || {
                let pages = page.parent().into_iter().flat_map(|p| p.children());
                let mut pages = pages.filter(|p| tag(*p) == "page");
                pages.next().is_some_and(|p| p.id() == page.id())
                    && pages.nth(slide_heads::SLIDES - 1).is_some()
            };
            slide_heads::heads(&texts, &titled, &shows, scene.size[1], opens)
        };
        let (mut order, heads) = if heads.is_empty() {
            let captions: Vec<_> = slide_heads::table_captions(&texts, scene.size[1])
                .into_iter()
                .map(|(at, grid)| (from[at].0, from[grid].0))
                .filter(|(at, _)| Some(*at) != index)
                .collect();
            let pairs = if captions.len() >= 2 {
                &captions[..]
            } else {
                &[]
            };
            (scene.order(styles, index, pairs), heads)
        } else {
            slide_heads::settle(
                &texts,
                |i| from[i].0,
                heads,
                |pairs| {
                    let order = scene.order(styles, index, pairs);
                    let read = order
                        .as_ref()
                        .map(slide_order::flat)
                        .unwrap_or_else(|| (0..scene.parts.len()).collect());
                    (order, read)
                },
            )
        };
        let mut slide = Self {
            pictures: (scene.parts.iter()).any(|part| part.shows && pictured(part.shape)),
            ..Self::default()
        };
        let level = 2 + u8::from(title.is_some());
        for head in heads {
            let lines = &texts[head.text].lines;
            let starts = &from[head.text].1.starts;
            let begin = lines[head.lines.start].at;
            let end = lines
                .get(head.lines.end)
                .map_or(starts.len(), |line| line.at);
            // Never promote a paragraph that also contains body text.
            if starts.get(begin).is_none_or(|&(_, split)| split > 0)
                || starts.get(end).is_some_and(|&(_, split)| split > 0)
            {
                continue;
            }
            for &(id, split) in &starts[begin..end] {
                if split == 0 {
                    slide.sections.insert(id, level);
                }
            }
        }
        if let Some(title) = title {
            let nodes = scene.nodes();
            let order = order.get_or_insert_with(|| slide_order::leading(&nodes, title.part));
            front(order, &nodes, title.part);
            slide.head = title.lines.into_iter().collect();
        }
        for (owner, members) in order.into_iter().flatten() {
            let owner = owner.map_or(page, |at| scene.parts[at].node);
            let members = members.into_iter().map(|at| scene.parts[at].node);
            slide.members.insert(owner.id(), members.collect());
        }
        slide
    }

    /// The parts of an element. Those of the slide and of its groups come as one reads them.
    pub fn parts(&self, holder: Element<'a>) -> Vec<Element<'a>> {
        match self.members.get(&holder.id()) {
            Some(members) => members.clone(),
            None => holder.children().filter(|n| n.is_element()).collect(),
        }
    }

    /// How many lines of a paragraph the title takes, if it is one of its own. Each one is asked once.
    pub fn heads(&mut self, line: Element<'a>) -> Option<usize> {
        match self.head.is_empty() {
            true => None,
            false => self.head.remove(&line.id()),
        }
    }

    pub fn section(&self, line: Element<'a>) -> Option<u8> {
        self.sections.get(&line.id()).copied()
    }

    /// Add a line to the title.
    pub fn say(&mut self, label: &str, line: &str, aside: Vec<Element<'a>>) {
        for word in label
            .split_whitespace()
            .chain(line.split('\n').map(str::trim))
        {
            if !self.words.is_empty() && !word.is_empty() {
                self.words.push(' ');
            }
            self.words.push_str(word);
        }
        self.aside.extend(aside);
    }

    /// Whether all lines of the title have come.
    pub fn headed(&self) -> bool {
        self.head.is_empty()
    }

    /// Take the lines of the title that have come, as one.
    pub fn title(&mut self) -> (String, Vec<Element<'a>>) {
        (
            std::mem::take(&mut self.words),
            std::mem::take(&mut self.aside),
        )
    }
}

/// Put a part, and the groups that it stands in, before all others.
fn front(order: &mut Order, nodes: &[Node], first: usize) {
    let mut next = Some(first);
    while let Some(at) = next {
        next = nodes[at].owner;
        if let Some(members) = order.get_mut(&next)
            && let Some(place) = members.iter().position(|&own| own == at)
        {
            members[..=place].rotate_right(1);
        }
    }
}

/// Whether a frame shows a picture. A table has one for programs that cannot draw it.
pub(super) fn pictured(shape: Element<'_>) -> bool {
    let holds = |name| shape.children().any(|n| tag(n) == name);
    tag(shape) == "frame" && holds("image") && !holds("table")
}

/// Certain picture occlusion in OpenDocument. Frames in a word processor
/// need a layout engine for absolute positions. On slides, siblings in
/// the same layer share coordinates and the file supplies a paint order.
pub(super) fn covered<'a>(
    body: Element<'a>,
    styles: &Styles<'a>,
    slides: bool,
) -> super::Set<Element<'a>> {
    let mut hidden = super::Set::default();
    let property = |n, key| attr(n, key).or_else(|| styles.says(family(n), n, key));
    let image = |n: Element| {
        pictured(n)
            && is_drawing(n)
            && !n
                .children()
                .any(|c| matches!(tag(c), "object" | "object-ole" | "text-box" | "plugin"))
    };
    for frame in body.descendants().filter(|n| image(*n)) {
        let opacity = property(frame, "image-opacity");
        if opacity.and_then(|v| v.trim().strip_suffix('%')?.parse::<f32>().ok()) == Some(0.) {
            hidden.insert(frame);
        }
    }
    if !slides {
        return hidden;
    }
    for page in body
        .descendants()
        .filter(|n| tag(*n) == "page" && is_drawing(*n))
    {
        // Even when it is covered initially an animated object can appear.
        if page
            .descendants()
            .any(|n| matches!(tag(n), "animations" | "animate" | "par" | "seq" | "set"))
        {
            continue;
        }
        let candidates = page
            .children()
            .enumerate()
            .filter(|(_, n)| is_drawing(*n) && tag(*n) == "rect" && !styles.gone(*n));
        let boxes: Vec<_> = candidates
            .filter_map(|(i, n)| {
                let ink = |key| property(n, key);
                if attr(n, "transform").is_some()
                    || ink("fill") != Some("solid")
                    || ink("fill-color").is_none()
                    || ink("opacity").is_some_and(|s| s != "100%")
                    || ink("opacity-name").is_some()
                    || ink("clip").is_some()
                    || attr(n, "corner-radius").is_some()
                {
                    return None;
                }
                Some((i, n, place(n)?.0))
            })
            .take(128)
            .collect();
        if boxes.is_empty() {
            continue;
        }
        for (i, n) in page.children().enumerate().filter(|(_, n)| image(*n)) {
            let Some(([a, b, c, d], false)) = place(n) else {
                continue;
            };
            if attr(n, "transform").is_some() || !(a < c && b < d) {
                continue;
            }
            let on_top = |above, pos| match (attr(n, "z-index"), attr(above, "z-index")) {
                (None, None) => pos > i,
                (Some(z), Some(w)) => z
                    .parse::<u32>()
                    .ok()
                    .zip(w.parse::<u32>().ok())
                    .is_some_and(|(z, w)| w > z),
                _ => false,
            };
            if boxes.iter().any(|&(j, top, [l, t, r, bottom])| {
                attr(n, "layer") == attr(top, "layer")
                    && on_top(top, j)
                    && l <= a
                    && t <= b
                    && c <= r
                    && d <= bottom
            }) {
                hidden.insert(n);
            }
        }
    }
    hidden
}

/// The title of a slide: the part that holds it, and its paragraphs with how many of their lines it takes.
struct Title {
    part: usize,
    lines: Vec<(NodeId, usize)>,
}

/// A text of a slide as one sees it: its lines, and where a line can begin, by the paragraph and the breaks
/// before it in that.
#[derive(Default)]
struct Read {
    lines: Vec<Line>,
    starts: Vec<(NodeId, usize)>,
}

impl Read {
    /// The paragraphs up to this line.
    fn head(&self, lines: &[Line], many: usize) -> Vec<(NodeId, usize)> {
        let (mut head, mut below) = (Vec::new(), self.starts.as_slice());
        let cut = lines.get(many).and_then(|line| self.starts.get(line.at));
        if let Some(line) = lines.get(many) {
            below = &below[..line.at];
        }
        let whole = below.iter().filter(|(_, breaks)| *breaks == 0);
        head.extend(whole.map(|&(line, _)| (line, usize::MAX)));
        if let Some((_, breaks @ 1..)) = cut
            && let Some(last) = head.last_mut()
        {
            last.1 = *breaks;
        }
        head
    }
}

/// A part of a slide, or of a group on it.
struct Part<'a> {
    node: Element<'a>,
    /// The drawing itself, which can stand in a link.
    shape: Element<'a>,
    owner: Option<usize>,
    group: bool,
    /// Its left, top, right and bottom on the slide in points, and whether it is turned.
    frame: Option<[f64; 4]>,
    turned: bool,
    /// Whether it shows and does not stand at the edge of every slide.
    shows: bool,
    says: bool,
}

/// What stands on a slide, a group before its members, and how large the slide is.
pub(super) struct Scene<'a> {
    parts: Vec<Part<'a>>,
    size: [f64; 2],
}

impl<'a> Scene<'a> {
    pub fn new(page: Element<'a>, styles: &Styles<'a>, size: Option<[f64; 2]>) -> Self {
        let mut parts = Vec::new();
        gather(page, None, 0, styles, &mut parts);
        let size = size.unwrap_or_else(|| {
            let frames = parts.iter().filter_map(|part| part.frame);
            frames.fold([1.0; 2], |[wide, high], [_, _, right, bottom]| {
                [wide.max(right), high.max(bottom)]
            })
        });
        Self { parts, size }
    }

    /// Its pictures by the frames that hold them, for the signs that stand in their place.
    pub fn pictures(&self) -> Vec<Picture> {
        let holds = self.parts.iter().filter(|part| pictured(part.shape));
        let pictures = holds.map(|part| {
            let image = part.shape.children().find(|n| tag(*n) == "image");
            let file = image.and_then(|image| attr(image, "href"));
            let file = file.filter(|href| !href.is_empty());
            Picture {
                id: part.shape.id().get(),
                share: part.frame.map_or(0.0, |frame| share(frame, self.size)),
                file: file.map(|href| (crc32fast::hash(href.as_bytes()), href.len() as u64)),
                dark: false,
            }
        });
        pictures.collect()
    }

    fn nodes(&self) -> Vec<Node> {
        let nodes = self.parts.iter().map(|part| Node {
            owner: part.owner,
            group: part.group,
        });
        nodes.collect()
    }

    fn arrows(&self, styles: &Styles<'a>, title: Option<usize>) -> Vec<(usize, usize)> {
        if self.parts.len() > slide_order::FLOW_LIMIT
            || !self.parts.iter().any(|part| tag(part.shape) == "connector")
        {
            return Vec::new();
        }
        let mut ids = HashMap::new();
        for (at, part) in self.parts.iter().enumerate() {
            if let Some(id) = attr(part.shape, "id") {
                ids.entry(id)
                    .and_modify(|old| *old = None)
                    .or_insert(Some(at));
            }
        }
        let endpoint = |id: &str| {
            let at = ids.get(id.trim_start_matches('#')).copied().flatten()?;
            let part = &self.parts[at];
            (part.says
                && part.shows
                && !part.group
                && Some(at) != title
                && part.frame.is_none_or(|frame| !beside(frame, self.size)))
            .then_some(at)
        };
        self.parts
            .iter()
            .filter_map(|part| {
                let shape = part.shape;
                if !part.shows || tag(shape) != "connector" {
                    return None;
                }
                let style =
                    |name| attr(shape, name).or_else(|| styles.says("graphic", shape, name));
                if style("stroke") == Some("none")
                    || style("stroke-opacity")
                        .and_then(|v| v.trim().trim_end_matches('%').parse::<f32>().ok())
                        .is_some_and(|opacity| opacity <= 0.)
                {
                    return None;
                }
                let marker = |name| style(name).filter(|name| !name.is_empty() && *name != "none");
                let (a, b) = (
                    endpoint(attr(shape, "start-shape")?)?,
                    endpoint(attr(shape, "end-shape")?)?,
                );
                // A circle, square or other named ornament at one end
                // does not give a direction to the line.
                let pointed = |name: &str| {
                    name.split(|c: char| !c.is_ascii_alphabetic()).any(|word| {
                        ["arrow", "arrowhead", "triangle", "stealth"]
                            .iter()
                            .any(|kind| word.eq_ignore_ascii_case(kind))
                    })
                };
                match (marker("marker-start"), marker("marker-end")) {
                    (None, Some(name)) if pointed(name) => Some((a, b)),
                    (Some(name), None) if pointed(name) => Some((b, a)),
                    _ => None,
                }
            })
            .collect()
    }

    /// The order of reading, if the places contradict that of the file.
    fn order(
        &self,
        styles: &Styles<'a>,
        title: Option<usize>,
        heads: &[(usize, usize)],
    ) -> Option<Order> {
        let things = self.parts.iter().enumerate();
        let things: Vec<Option<Thing>> = things
            .map(|(at, part)| self.thing(styles, part, title == Some(at)))
            .collect();
        let side = self.side(styles);
        let nodes = self.nodes();
        let read = slide_order::order(&nodes, self.size, side, heads, |at| things[at], |_| None);
        if !heads.is_empty() {
            return read;
        }
        slide_order::directed(&nodes, read, &self.arrows(styles, title))
    }

    /// What a part is for the order of reading, if it says or shows something on the slide.
    fn thing(&self, styles: &Styles<'a>, part: &Part<'a>, title: bool) -> Option<Thing> {
        let frame = part.frame.filter(|_| part.shows && !part.group)?;
        let holds = |names: &[&str]| part.shape.children().any(|n| names.contains(&tag(n)));
        let object = holds(&["object", "object-ole"]);
        let words = part.says || object || holds(&["table"]);
        // Words hang out of a frame that has no height, and nobody knows how far.
        let [left, top, right, bottom] = frame;
        if part.says && (right <= left || bottom <= top) {
            return None;
        }
        let share = share(frame, self.size);
        if share <= 0.0 && beside(frame, self.size) {
            return None;
        }
        let fill = || styles.says(family(part.shape), part.shape, "fill");
        let shows = || pictured(part.shape) || fill() == Some("bitmap");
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
            title,
        })
    }

    /// The side from which one reads the slide.
    fn side(&self, styles: &Styles<'a>) -> Side {
        let lines = || {
            let says = self.parts.iter().filter(|part| part.shows && part.says);
            let lines = says.flat_map(|part| part.shape.descendants());
            lines.filter(|n| tag(*n) == "p").map(|line| {
                let text = line.descendants().filter(|n| n.is_text());
                (line, text.filter_map(|n| n.text()).flat_map(str::chars))
            })
        };
        if !lines().any(|(_, mut text)| text.any(right_to_left)) {
            return Side::Left;
        }
        let mut letters = Letters::default();
        for (line, text) in lines() {
            let way = styles.says("paragraph", line, "writing-mode");
            letters.count(text, false, way.is_some_and(|way| way.starts_with("rl")));
        }
        letters.side()
    }

    /// The title in a placeholder for it. Smaller lines below it are text.
    fn placed(&self, styles: &Styles<'a>) -> Option<Title> {
        let titled = self.parts.iter().enumerate().filter(|(_, part)| {
            let kind = attr(part.node, "class");
            part.owner.is_none() && part.shows && part.says && kind == Some("title")
        });
        let mut texts = titled.map(|(at, part)| (at, read(styles, part)));
        let (part, text) = texts.find(|(_, text)| !text.lines.is_empty())?;
        let many = match slide_titles::within(&text.lines) {
            many if slide_titles::short(&text.lines[..many]) => many,
            _ => text.lines.len(),
        };
        Some(Title {
            part,
            lines: text.head(&text.lines, many),
        })
    }

    /// Share a single pass over the visible frames between both heading levels.
    fn observed(&self, styles: &Styles<'a>) -> (Vec<slide_titles::Text>, Vec<(usize, Read)>) {
        let (mut texts, mut from) = (Vec::new(), Vec::new());
        for (at, part) in self.parts.iter().enumerate() {
            let shows = |frame: &[f64; 4]| part.shows && !beside(*frame, self.size);
            let Some(seen) = part.frame.filter(shows) else {
                continue;
            };
            let table = part.shape.children().any(|n| tag(n) == "table");
            if !table && !part.says {
                continue;
            }
            let mut text = match table {
                true => Read::default(),
                false => read(styles, part),
            };
            texts.push(slide_titles::Text {
                lines: std::mem::take(&mut text.lines),
                seen,
                level: !part.turned,
                body: attr(part.node, "class") == Some("outline"),
            });
            from.push((at, text));
        }
        (texts, from)
    }

    /// The text that looks like the title when no placeholder has one.
    fn plain(&self, texts: &[slide_titles::Text], from: &[(usize, Read)]) -> Option<Title> {
        let (found, many) = slide_titles::title(texts, self.size[1])?;
        let (part, text) = &from[found];
        let part = *part;
        // Nobody knows whether one sees what lies under a picture.
        let covers = |above: &Part| {
            let frame = above.frame.filter(|_| above.shows && pictured(above.shape));
            frame.is_some_and(|frame| under(texts[found].seen, frame, COVERED))
        };
        let covered = self.parts[part + 1..].iter().any(covers);
        (!covered).then(|| Title {
            part,
            lines: text.head(&texts[found].lines, many),
        })
    }
}

/// The style and the level of the list that something stands in.
type List<'a> = (Option<&'a str>, usize);

/// The lines of a text.
fn read<'a>(styles: &Styles<'a>, part: &Part<'a>) -> Read {
    let room = part.frame.map_or(1.0, |[left, _, right, _]| right - left);
    let room = (room - FREE).max(1.0);
    let base = styles.drawn(part.shape);
    let mut text = Read::default();
    let mut open: Vec<(_, Option<List>)> = vec![(part.shape, None)];
    while let Some((node, list)) = open.pop() {
        if styles.gone(node) || matches!(tag(node), "table" | "annotation") {
            continue;
        }
        if matches!(tag(node), "p" | "h") {
            let header = node.parent().is_some_and(|over| tag(over) == "list-header");
            let marked = |(style, level)| !header && styles.lists.marked(style, level);
            paragraph(
                styles,
                node,
                base,
                room,
                list.is_some_and(marked),
                &mut text,
            );
            continue;
        }
        let list = match tag(node) {
            "list" => {
                let own = attr(node, "style-name");
                let (outer, level) = list.map_or((None, 0), |(outer, level)| (outer, level + 1));
                Some((own.or(outer), level))
            }
            _ => list,
        };
        let inner = node.children().rev().filter(|n| n.is_element());
        open.extend(inner.map(|n| (n, list)));
    }
    text
}

/// Add the lines of a paragraph to its text. `base` is what its drawing says of its letters, and `room`
/// how wide a line can be, in points.
fn paragraph<'a>(
    styles: &Styles<'a>,
    line: Element<'a>,
    base: Signs<'a>,
    room: f64,
    listed: bool,
    text: &mut Read,
) {
    let mut hand = Hand::new(text.starts.len());
    text.starts.push((line.id(), 0));
    if styles.hides("paragraph", line) {
        return;
    }
    hand.line.formula = false;
    hand.line.listed = listed;
    let mut look = styles.signs("paragraph", line);
    complete(&mut look, base);
    let (mut across, mut breaks) = (0.0, 0);
    let end = |hand: Hand, across: f64, lines: &mut _| {
        hand.end(1.0, |_| (across / room - 0.02).ceil().max(1.0), lines);
    };
    let mut open = vec![(line, look)];
    while let Some((node, mut look)) = open.pop() {
        if node.is_text() {
            let words = node.text().unwrap_or_default();
            let size = look[2].and_then(points).unwrap_or(USUAL);
            hand.say(words, (100.0 * size) as i32, look[0].is_some_and(heavy));
            across += words.chars().map(wide).sum::<f64>() * f64::from(size);
            continue;
        }
        match tag(node) {
            "s" | "tab" => hand.say(" ", 0, false),
            "line-break" => {
                breaks += 1;
                let mut next = hand.below(text.starts.len());
                next.line.formula = false;
                text.starts.push((line.id(), breaks));
                let hand = std::mem::replace(&mut hand, next);
                end(hand, std::mem::take(&mut across), &mut text.lines);
            }
            "note" | "annotation" | "frame" => continue,
            _ if styles.gone(node) || styles.hides("text", node) => continue,
            "span" => {
                let mut own = styles.signs("text", node);
                complete(&mut own, look);
                look = own;
            }
            _ => {}
        }
        open.extend(node.children().rev().map(|n| (n, look)));
    }
    end(hand, across, &mut text.lines);
}

/// Whether so much of a frame lies under another one.
fn under([a, b, c, d]: [f64; 4], [p, q, r, s]: [f64; 4], least: f64) -> bool {
    let shared = (c.min(r) - a.max(p)).max(0.0) * (d.min(s) - b.max(q)).max(0.0);
    shared >= least * ((c - a) * (d - b)).max(1.0)
}

fn gather<'a>(
    holder: Element<'a>,
    owner: Option<usize>,
    depth: usize,
    styles: &Styles<'a>,
    parts: &mut Vec<Part<'a>>,
) {
    for node in holder.children().filter(|n| n.is_element()) {
        let linked = tag(node) == "a" && is_drawing(node);
        let inner = node.children().find(|n| is_drawing(*n));
        let shape = inner.filter(|_| linked).unwrap_or(node);
        let shows = is_drawing(shape) && !styles.gone(node) && !styles.gone(shape);
        let group = shows && tag(node) == "g" && depth < DEPTH;
        let place = if shows && !group { place(shape) } else { None };
        parts.push(Part {
            node,
            shape,
            owner,
            group,
            frame: place.map(|place| place.0),
            turned: place.is_some_and(|place| place.1),
            shows: shows && !is_foot(node),
            says: shows && !group && worded(shape),
        });
        if group {
            gather(node, Some(parts.len() - 1), depth + 1, styles, parts);
        }
    }
}

/// Where a drawing stands on its slide in points, and whether it is turned.
fn place(node: Element<'_>) -> Option<([f64; 4], bool)> {
    let length = |key| attr(node, key).and_then(points).map(f64::from);
    if matches!(tag(node), "line" | "connector" | "measure") {
        let [a, b, c, d] = [length("x1")?, length("y1")?, length("x2")?, length("y2")?];
        return Some(([a.min(c), b.min(d), a.max(c), b.max(d)], false));
    }
    let (wide, high) = (length("width")?, length("height")?);
    match attr(node, "transform") {
        Some(steps) => {
            let (left, top) = (length("x").unwrap_or(0.0), length("y").unwrap_or(0.0));
            moved(steps, [left, top, left + wide, top + high])
        }
        None => {
            let (left, top) = (length("x")?, length("y")?);
            Some(([left, top, left + wide, top + high], false))
        }
    }
}

/// The frame around a drawing that is turned and moved, step by step (ODF 1.3 part 3, 19.228).
fn moved(steps: &str, [left, top, right, bottom]: [f64; 4]) -> Option<([f64; 4], bool)> {
    let mut corners = [[left, top], [right, top], [left, bottom], [right, bottom]];
    let mut angle = 0.0;
    for step in steps.split(')').filter(|step| !step.trim().is_empty()) {
        let (name, given) = step.split_once('(')?;
        let mut given = given.split([' ', ',']).filter(|value| !value.is_empty());
        match name.trim() {
            "translate" => {
                let mut length = || given.next().map(|value| points(value).map(f64::from));
                let (across, down) = (length()??, length().unwrap_or(Some(0.0))?);
                corners = corners.map(|[x, y]| [x + across, y + down]);
            }
            "rotate" => {
                let turn: f64 = given.next()?.parse().ok()?;
                let (sin, cos) = turn.sin_cos();
                corners = corners.map(|[x, y]| [x * cos + y * sin, y * cos - x * sin]);
                angle += turn;
            }
            "skewX" | "skewY" => {}
            _ => return None,
        }
    }
    let edge = |axis: usize, pick: fn(f64, f64) -> f64| {
        let sides = corners.iter().map(|corner| corner[axis]);
        sides.reduce(pick).unwrap_or(0.0)
    };
    let frame = [
        edge(0, f64::min),
        edge(1, f64::min),
        edge(0, f64::max),
        edge(1, f64::max),
    ];
    Some((frame, angle.sin().abs() > 0.01 || angle.cos() < 0.0))
}
