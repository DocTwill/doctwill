//! Slide shapes in the order the file declares.
//!
//! The shared reader sorts shapes by their upper left corner. That order cuts
//! through columns, parts a label from its value and puts every shape which
//! inherits its place from the layout last. The shape tree is the order that
//! PowerPoint lists as reading order and hands to screen readers. Without
//! positions the reader's stable sort keeps it. Where the places of two shapes
//! contradict it, the shapes are put into the order in which one reads them,
//! and so are the members of each group.
use super::package::{self, Edits, Package};
use super::scene::{self, Cover, Family, Head, Look, Scene, Shared, Title, UPRIGHT, from_right};
use super::xml::Tags;
use crate::picture_signs::Picture;
use crate::slide_heads;
use crate::slide_order::Order;
use crate::symbol_fonts::{self, Font};
use crate::threads;
use crate::tree::Node;
use crate::visibility::truth;
use doctwill_core::{Error, Result, invalid};
use memchr::memmem;
use quick_xml::{
    Reader,
    escape::escape,
    events::{BytesStart, Event},
};
use std::{
    cmp::Reverse,
    collections::HashMap,
    io::{BufRead, BufReader, Read},
    ops::Range,
    sync::OnceLock,
};

/// A slide that does not show and holds nothing.
pub(super) const EMPTY: &str = concat!(
    r#"<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" show="0">"#,
    "<p:cSld><p:spTree/></p:cSld></p:sld>"
);
/// Bytes on each side of an equals sign in which the name and the value of a flag stand.
const NEAR: usize = 64;
/// What a field for the number of its slide says of itself.
const NUMBERED: &str = r#"type="slidenum""#;
/// The deepest level of a line of a diagram. Deeper ones stand beside it.
const LEVELS: usize = 32;

/// What the slides of a presentation hide.
#[derive(Default)]
pub(super) struct Concealed {
    /// Shapes hidden on slides that show, and those of them that hold a picture.
    pub shapes: usize,
    pub pictures: usize,
    /// A slide counts as hidden because the file does not say clearly what shows.
    pub guessed: bool,
    pub covers: crate::office_cut::Covers,
    pub previews: HashMap<(usize, u32), String>,
}

/// The changed parts of a deck, and the pictures of each slide in the order of the deck.
type Arranged = (HashMap<String, String>, Vec<Vec<Picture>>);

/// What came of one part of a presentation.
#[derive(Default)]
struct Done {
    parts: HashMap<String, String>,
    skipped: Vec<String>,
    hidden: Concealed,
    /// The part as it was, if it plays a sound or a film.
    plays: Option<String>,
    /// Its placeholders stood there in the long form.
    long: bool,
    /// Free-standing labels of a notes page, with their location.
    labels: super::note_labels::Labels,
    /// The pictures that show on it.
    pictures: Vec<Picture>,
    previews: Vec<(u32, String)>,
}

/// For as many bytes of slides one more thread pays.
const EACH: u64 = 96 << 10;

/// Prepare every slide part, keeping only the ones needing a change.
/// `skipped` gets a warning for each slide too large to read, and for each one
/// that counts as hidden because nobody can tell what of it shows.
pub(super) fn arrange(
    package: &mut Package<'_>,
    skipped: &mut Vec<String>,
    hidden: &mut Concealed,
    media: &mut crate::media_files::Inventory,
    limits: &doctwill_core::Limits,
) -> Result<Arranged> {
    let (mut names, mut sizes) = (Vec::new(), Vec::new());
    for at in 0..package.len() {
        let Ok(part) = package.by_index_data(at) else {
            continue;
        };
        let Ok(name) = part.name() else { continue };
        if name.ends_with(".xml")
            && (name.starts_with("ppt/slides/")
                || name.starts_with("ppt/diagrams/")
                || name.starts_with("ppt/notesSlides/"))
        {
            sizes.push(part.size());
            names.push(name.into_owned());
        }
    }
    let numbers = OnceLock::new();
    let zip = &package.zip;
    let ask = |shared: &Shared, threads: usize, order: &[usize]| {
        let hand = || (Package::new(zip.clone()), Scene::new(shared));
        threads::each(order.len(), threads, hand, |(package, scene), at| {
            let name = &names[order[at]];
            let mut done = one(name.clone(), package, scene, &numbers, limits)?;
            done.pictures = scene.pictures.remove(name).unwrap_or_default();
            done.hidden.covers = std::mem::take(&mut scene.covers);
            done.previews = std::mem::take(&mut scene.previews);
            Ok::<_, Error>((done, package.broken, package.transcode))
        })
    };
    let shared = Shared::new(*limits);
    let size = sizes.iter().copied().fold(0, u64::saturating_add);
    let threads = usize::try_from(size / EACH).unwrap_or(usize::MAX);
    // Nobody waits at the end for a long slide if those come first.
    let plain: Vec<_> = (0..names.len()).collect();
    let mut order = plain.clone();
    if threads > 0 {
        order.sort_by_key(|&at| Reverse(sizes[at]));
    }
    let mut done = ask(&shared, threads, &order);
    if let Ok(done) = &mut done {
        let mut places: Vec<_> = order.iter().zip(done.drain(..)).collect();
        places.sort_unstable_by_key(|(at, _)| **at);
        done.extend(places.into_iter().map(|(_, one)| one));
    }
    // Too few pixels were left for the pictures of the slides, or one of these cannot be read: it
    // counts which slide comes first.
    if threads > 0 {
        match shared.again() {
            Some(shared) => done = ask(&shared, 0, &plain),
            None if done.is_err() => done = ask(&Shared::new(*limits), 0, &plain),
            None => {}
        }
    }
    let (mut parts, mut pictures) = (HashMap::new(), HashMap::new());
    let mut previews = HashMap::new();
    let mut long = false;
    let mut labels = HashMap::new();
    for (name, (done, broken, transcode)) in names.iter().zip(done?) {
        package.broken |= broken;
        package.transcode |= transcode;
        parts.extend(done.parts);
        skipped.extend(done.skipped);
        hidden.shapes += done.hidden.shapes;
        hidden.pictures += done.hidden.pictures;
        hidden.guessed |= done.hidden.guessed;
        hidden.covers.extend(done.hidden.covers);
        if !done.previews.is_empty() {
            previews.insert(name.clone(), done.previews);
        }
        long |= done.long;
        if !done.labels.is_empty() {
            labels.insert(name.clone(), done.labels);
        }
        if !done.pictures.is_empty() {
            pictures.insert(name.clone(), done.pictures);
        }
        if let Some(xml) = done.plays {
            media.slide(package, limits, name, &xml);
        }
    }
    super::note_labels::remove(package, &mut parts, &labels);
    // A program that writes placeholders in the long form does so in every part.
    if long {
        shorten_layouts(package, &mut parts);
    }
    let mut pages = Vec::new();
    if !pictures.is_empty()
        && let Some((_, order)) = super::silent::slide_parts(&mut package.zip)
    {
        let pictures = |part| pictures.get(part).cloned().unwrap_or_default();
        pages.extend(order.iter().map(pictures));
        if !previews.is_empty() {
            for (page, name) in order.iter().enumerate() {
                if let Some(labels) = previews.remove(name) {
                    hidden
                        .previews
                        .extend(labels.into_iter().map(|(id, label)| ((page, id), label)));
                }
            }
        }
    }
    Ok((parts, pages))
}

/// Prepare one part.
fn one(
    name: String,
    package: &mut Package<'_>,
    scene: &mut Scene<'_>,
    numbers: &OnceLock<HashMap<String, String>>,
    limits: &doctwill_core::Limits,
) -> Result<Done> {
    let mut done = Done::default();
    let Done {
        parts,
        skipped,
        hidden,
        previews: _,
        plays,
        long,
        pictures: _,
        labels,
    } = &mut done;
    let diagram = name.starts_with("ppt/diagrams/");
    let xml = match package::text(package, &name) {
        Err(error @ Error::Limit(..)) => {
            let step = if diagram {
                "Line breaks"
            } else {
                "Shape order"
            };
            skipped.push(format!("{step} of {name} skipped: {error}"));
            None
        }
        xml => xml?,
    };
    let short = xml.as_deref().and_then(package::shortened);
    let mut drawn = short.is_some();
    *long |= drawn;
    let xml = short.or(xml);
    let signs = xml.as_deref().and_then(draw_signs);
    drawn |= signs.is_some();
    let mut xml = signs.or(xml);
    if name.starts_with("ppt/slides/")
        && let Some(text) = &xml
        && memmem::find(text.as_bytes(), NUMBERED.as_bytes()).is_some()
    {
        let numbers = numbers.get_or_init(|| slide_numbers(package));
        let own = numbers.get(&name);
        if let Some(updated) = own.and_then(|own| number(text, own)) {
            (xml, drawn) = (Some(updated), true);
        }
    }
    if !name.starts_with("ppt/slides/") && !diagram {
        if let Some(mut text) = xml {
            let mut changed = drawn;
            if let Some(updated) = super::names::canonical(&text) {
                text = updated;
                changed = true;
            }
            if let Some(updated) = resolve_alternate_content(&text, limits)? {
                text = updated;
                changed = true;
            }
            if let Some(updated) = spoken(&text, &name, skipped, hidden) {
                text = updated;
                changed = true;
            }
            if let Some(updated) = enrich_slide_xml(&text, limits)? {
                text = updated;
                changed = true;
            }
            if let Some(updated) = note_boxes(&text, limits.max_archive_bytes, labels)? {
                text = updated;
                changed = true;
            }
            if changed {
                parts.insert(name, text);
            }
        }
        return Ok(done);
    }
    if diagram {
        if let Some(text) = xml {
            let updated = prepare_diagram(&text, limits, false)?;
            if let Some(updated) = updated.or(drawn.then_some(text)) {
                parts.insert(name, updated);
            }
        }
        return Ok(done);
    }
    *plays = (xml.as_ref())
        .filter(|xml| crate::media_files::plays(package, &name, xml))
        .cloned();
    if let Some(text) = xml {
        let has_ole = memmem::find(text.as_bytes(), b"oleObj").is_some();
        let zero_ole_spids = if has_ole {
            zero_size_ole_spids(&text)
        } else {
            Some(std::collections::HashSet::new())
        };
        let pictures = memmem::find(text.as_bytes(), b"buBlip").is_some();
        let needs_post = drawn || has_enrichment_candidate(&text) || has_ole || pictures;
        let backup = needs_post.then(|| text.clone());
        scene.enter(&name);
        let mut stage = Some((&mut *scene, &mut *package));
        if let Ok(updated) = prepare(text, &name, skipped, hidden, limits, &mut stage)? {
            let mut changed = drawn || updated.is_some();
            let mut body = updated.or(backup);
            if let Some(ref current) = body
                && let Some(enriched) = enrich_slide_xml(current, limits)?
            {
                body = Some(enriched);
                changed = true;
            }
            if pictures
                && let Some(ref current) = body
                && let Some(dotted) = super::bullets::dots(current)
            {
                body = Some(dotted);
                changed = true;
            }
            if let Some(ref current) = body
                && let Some(ref zero_spids) = zero_ole_spids
                && let Some((patched_slide, rels_path, patched_rels)) =
                    attach_vml_ole_previews(package, &name, current, zero_spids, limits)?
            {
                body = Some(patched_slide);
                parts.insert(rels_path, patched_rels);
                changed = true;
            }
            if changed && let Some(body) = body {
                parts.insert(name, ended(body));
            }
            return Ok(done);
        }
    }
    // A slide that cannot be followed stays as stored, for the shared reader to judge. That
    // one would tell what the slide hides.
    if conceals(package.by_name(&name).map_err(invalid)?)? {
        skipped.push(unclear(&name));
        hidden.guessed = true;
        parts.insert(name, EMPTY.into());
    }
    Ok(done)
}

/// The shared reader makes sure that a slide is whole. It looks for the closing tag in the last 64 KB,
/// at every byte from the front, which takes a tenth of its time for a deck. A slide that ends with
/// the tag shows it in a comment at the front too.
fn ended(mut slide: String) -> String {
    const TAIL: usize = 64 << 10;
    const TAG: &str = "<!--</sld>-->";
    let front = match slide.starts_with("<?xml ") {
        true => slide.find("?>").map(|end| end + 2),
        false => slide.starts_with('<').then_some(0),
    };
    if let Some(front) = front
        && slide.ends_with("</p:sld>")
        && slide.len() + TAG.len() <= TAIL
    {
        slide.insert_str(front, TAG);
    }
    slide
}

fn unclear(name: &str) -> String {
    format!("Left out {name}: it hides something, and cannot be read far enough to tell what.")
}

/// A page of notes without the shapes that it hides, or `None` when it hides none. Those with words are
/// added to `hidden`. Nothing is left of a page that hides something if nobody can tell what.
fn spoken(
    xml: &str,
    name: &str,
    skipped: &mut Vec<String>,
    hidden: &mut Concealed,
) -> Option<String> {
    if !xml.contains("hidden") {
        return None;
    }
    let Ok((found, _)) = scan(xml) else {
        let hides = conceals(xml.as_bytes()).unwrap_or(true);
        return hides.then(|| {
            skipped.push(unclear(name));
            EMPTY.to_owned()
        });
    };
    let edits = found.edits;
    let words = edits
        .iter()
        .filter(|(range, _)| worded(&xml[range.clone()], true));
    hidden.shapes += words.count();
    (!edits.is_empty()).then(|| package::splice(xml, edits))
}

/// The shared reader takes only the first body placeholder of a notes page. Give it
/// the paragraphs of all visible boxes in shape-tree order, after hidden shapes and
/// alternate renderings have been taken out. Leave an ordinary notes body alone.
fn note_boxes(
    xml: &str,
    limit: usize,
    labels: &mut super::note_labels::Labels,
) -> Result<Option<String>> {
    let doc = match crate::tree::parse(xml) {
        Ok(doc) => doc,
        Err(error @ Error::Limit(..)) => return Err(error),
        Err(_) => return Ok(None),
    };
    let mut trees = doc
        .descendants()
        .filter(|n| n.tag_name().name() == "spTree");
    let Some(tree) = trees.next().filter(|_| trees.next().is_none()) else {
        return Ok(None);
    };
    let mut fields = Edits::new();
    let mut boxes = Vec::new();
    let mut ordinary = 0;
    let mut stack = vec![tree.children()];
    while let Some(shapes) = stack.last_mut() {
        let Some(shape) = shapes.next() else {
            stack.pop();
            continue;
        };
        let kind = shape.tag_name().name();
        match kind {
            // Also follow the cells of a table, in the order of its rows.
            "grpSp" | "graphicFrame" | "graphic" | "graphicData" | "tbl" | "tr" => {
                stack.push(shape.children());
                continue;
            }
            "sp" | "cxnSp" | "tc" => {}
            _ => continue,
        }
        let role = shape
            .children()
            .find(|n| n.tag_name().name().starts_with("nv"))
            .and_then(|nv| nv.descendants().find(|n| n.tag_name().name() == "ph"))
            .and_then(|ph| ph.attribute("type"));
        if matches!(role, Some("sldImg" | "sldNum" | "dt" | "hdr" | "ftr")) {
            continue;
        }
        let Some(body) = shape.children().find(|n| n.tag_name().name() == "txBody") else {
            continue;
        };
        let named = stack.len() == 1 && kind == "sp" && role == Some("body");
        ordinary += usize::from(named);
        let mut words = false;
        for node in body.descendants() {
            match node.tag_name().name() {
                "fld"
                    if node.attribute("type").is_some_and(|t| {
                        t.eq_ignore_ascii_case("slidenum") || t.starts_with("datetime")
                    }) =>
                {
                    fields.push((node.range(), String::new()))
                }
                "t" if fields
                    .last()
                    .is_none_or(|(r, _)| node.range().start >= r.end) =>
                {
                    words |= node.text().is_some_and(|s| !s.trim().is_empty());
                }
                _ => {}
            }
        }
        if words {
            boxes.push((body, named));
        }
    }
    if boxes.is_empty() || ordinary == 1 && matches!(&boxes[..], [(_, true)]) {
        return Ok((!fields.is_empty()).then(|| package::splice(xml, fields)));
    }
    super::note_labels::record(tree, &boxes, labels);
    // Move just the text bodies, keeping the pictures and other shapes for the media pass.
    let Some(first) = tree.first_element_child().map(|n| n.range().start) else {
        return Ok(None);
    };
    let mut edits: Edits = boxes
        .iter()
        .map(|(body, _)| (body.range(), String::new()))
        .collect();
    let p = package::prefix(tree);
    let mut merged =
        format!(r#"<{p}sp><{p}nvSpPr><{p}nvPr><{p}ph type="body"/></{p}nvPr></{p}nvSpPr>"#,);
    // Keep the bindings of prefixes that were declared locally on a shape or group.
    let append = |node: Node<'_, '_>, out: &mut String| -> Result<()> {
        let range = node.range();
        let raw = &xml[range.clone()];
        let opening = raw.split('>').next().unwrap_or_default();
        let at = opening
            .find([' ', '\t', '\r', '\n', '/'])
            .unwrap_or(opening.len());
        out.push_str(&raw[..at]);
        for ns in node.namespaces() {
            let name = ns.name();
            if name == Some("xml")
                || tree.lookup_namespace_uri(name) == Some(ns.uri())
                || has_xmlns_decl(opening, name)
            {
                continue;
            }
            out.push_str(" xmlns");
            if let Some(name) = name {
                out.push(':');
                out.push_str(name);
            }
            out.push_str("=\"");
            out.push_str(&escape(ns.uri()));
            out.push('"');
            if out.len() > limit {
                return Err(Error::Limit("max_archive_bytes", limit));
            }
        }
        package::piece(xml, &fields, range.start + at..range.end, out);
        Ok(())
    };
    if let [(body, _)] = &boxes[..] {
        append(*body, &mut merged)?;
    } else {
        merged.push_str(&format!("<{p}txBody>"));
        for (body, _) in boxes {
            for line in body.children().filter(|n| n.tag_name().name() == "p") {
                append(line, &mut merged)?;
            }
        }
        merged.push_str(&format!("</{p}txBody>"));
    }
    merged.push_str(&format!("</{p}sp>"));
    edits.push((first..first, merged));
    let updated = package::splice(xml, edits);
    if updated.len() > limit {
        return Err(Error::Limit("max_archive_bytes", limit));
    }
    Ok(Some(updated))
}

/// The number that each slide shows, by the name of its part. Slides that do not show count too.
fn slide_numbers(package: &mut Package<'_>) -> HashMap<String, String> {
    let (first, parts) = super::silent::slide_parts(package).unwrap_or_default();
    let numbers = (0..).map(|place| first.saturating_add(place).to_string());
    parts.into_iter().zip(numbers).collect()
}

/// Give the layouts and masters their placeholders in the short form.
#[cold]
fn shorten_layouts(package: &mut Package<'_>, parts: &mut HashMap<String, String>) {
    let of_layout = |name: &str| {
        name.ends_with(".xml")
            && (name.starts_with("ppt/slideLayouts/") || name.starts_with("ppt/slideMasters/"))
    };
    let names = package.file_names().filter_map(|name| name.ok());
    let names: Vec<_> = names
        .filter(|name| of_layout(name))
        .map(|name| name.into_owned())
        .collect();
    for name in names {
        if let Ok(Some(xml)) = package::text(package, &name)
            && let Some(short) = package::shortened(&xml)
        {
            parts.insert(name, short);
        }
    }
}

/// A slide whose fields for its number show it. The words that the file keeps for such a field are those
/// of the last program that drew it. Google keeps the sign that stands for any number on a layout, `‹#›`,
/// and a slide that a program moved may keep its old number.
fn number(xml: &str, number: &str) -> Option<String> {
    let (mut edits, mut through) = (Edits::new(), 0);
    for at in memmem::find_iter(xml.as_bytes(), NUMBERED) {
        if at < through {
            continue;
        }
        let from = xml[..at].rfind('<')? + 1;
        through = at + xml[at..].find('<')?;
        let name = xml[from..at]
            .split(|c: char| c.is_ascii_whitespace())
            .next()?;
        let Some(prefix) = name.strip_suffix("fld").filter(|own| !own.contains('>')) else {
            continue;
        };
        let end = at + xml[at..].find(&format!("</{name}>"))?;
        through = end;
        let (open, close) = (format!("<{prefix}t>"), format!("</{prefix}t>"));
        let Some(start) = xml[at..end].find(&open) else {
            continue;
        };
        let start = at + start + open.len();
        let Some(words) = xml[start..end]
            .find(&close)
            .map(|length| start..start + length)
        else {
            continue;
        };
        // The digits of another script are the number too.
        let old = &xml[words.clone()];
        if old != number && !old.chars().any(|c| c.is_numeric() && !c.is_ascii_digit()) {
            edits.push((words, number.to_owned()));
        }
    }
    (!edits.is_empty()).then(|| package::splice(xml, edits))
}

/// A part of a deck with the signs that its symbol fonts draw, if it has text in such fonts. The font
/// that a run names for symbols (`a:sym`) draws the codes of signs alone: PowerPoint leaves it on the
/// letters typed after a sign.
pub(super) fn draw_signs(xml: &str) -> Option<String> {
    const FACE: &str = "typeface=\"";
    /// Every name of a symbol font has one of these. A deck names a font for each run, so a look
    /// at all the names would cost more than this.
    const NAMED: [&str; 2] = ["dings", "ymbol"];
    /// More text than this in symbol fonts, in one part, stays as it is: a sign takes up to four
    /// bytes in place of one.
    const ROOM: usize = 64 << 20;
    let bytes = xml.as_bytes();
    let drawn = |name: &str| {
        // Most parts name these fonts for bullets alone.
        memmem::find_iter(bytes, name).any(|at| {
            let before = &bytes[at.saturating_sub(40)..at];
            let start = before.iter().rposition(|&byte| byte == b'"');
            !start.is_some_and(|start| before[..start].ends_with(b"buFont typeface="))
        })
    };
    if !NAMED.into_iter().any(drawn) {
        return None;
    }
    let mut edits = Edits::new();
    let (mut room, mut through) = (ROOM, 0);
    for at in memmem::find_iter(xml.as_bytes(), FACE) {
        // Most parts name these fonts for bullets alone.
        let name = xml[at + FACE.len()..].split('"').next()?;
        if at < through || Font::named(name).is_none() || xml[..at].ends_with("buFont ") {
            continue;
        }
        let from = xml[..at].rfind('<')?;
        let Some((words, letters, signs)) = run_text(xml, from, &mut through) else {
            continue;
        };
        let raw = &xml[words.clone()];
        // A comment or the like within the words is none of them.
        let Some(old) = (quick_xml::escape::unescape(raw).ok()).filter(|_| !raw.contains('<'))
        else {
            continue;
        };
        room = room.checked_sub(raw.len())?;
        let new = symbol_fonts::drawn(&old, letters, signs);
        if new != old {
            edits.push((words, escape(&new).into_owned()));
        }
    }
    (!edits.is_empty()).then(|| package::splice(xml, edits))
}

/// Where the words of a run stand, and the symbol fonts that it names for letters and for signs. One
/// of these is the element at `from`. The run ends at `through`: no byte is read twice.
fn run_text(
    xml: &str,
    from: usize,
    through: &mut usize,
) -> Option<(Range<usize>, Option<Font>, Option<Font>)> {
    let mut reader = Reader::from_str(&xml[from..]);
    reader.config_mut().allow_unmatched_ends = true;
    let (mut letters, mut signs) = (None, None);
    let (mut properties, mut start, mut words) = (true, None, None);
    let mut depth = 0usize;
    loop {
        let before = from + reader.buffer_position() as usize;
        let Ok(event) = reader.read_event() else {
            *through = xml.len();
            return None;
        };
        let after = from + reader.buffer_position() as usize;
        *through = after;
        let (tag, open) = match &event {
            Event::Start(tag) => (tag, true),
            Event::Empty(tag) => (tag, false),
            Event::End(tag) => {
                let name = tag.local_name();
                match (depth, name.as_ref()) {
                    // The end of the properties of a run, and not of the end of a paragraph.
                    (0, "rPr") => properties = false,
                    (0, _) => break,
                    (1, "t") if !properties => words = start.take().map(|start| start..before),
                    _ => {}
                }
                depth = depth.saturating_sub(1);
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        if properties && depth == 0 {
            let face = tag.try_get_attribute("typeface").ok().flatten();
            let font = face.and_then(|face| Font::named(&face.value));
            match tag.local_name().as_ref() {
                "latin" => letters = font,
                "sym" => signs = font,
                _ => {}
            }
        } else if open && depth == 0 && tag.local_name().as_ref() == "t" {
            start = Some(after);
        }
        depth += usize::from(open);
    }
    words
        .filter(|_| letters.or(signs).is_some())
        .map(|words| (words, letters, signs))
}

/// Prepare a SmartArt data part (`word/diagrams/data*.xml` or `ppt/diagrams/data*.xml`):
/// reorder `<dgm:pt>` points into `<dgm:cxnLst>` `parOf` reading order, separate runs
/// across `<a:br/>` line breaks, put marks around raised and lowered text, for which the
/// shared reader has no place, apply slide XML enrichment (math, tabs, fields), and
/// for Word SmartArt flatten each `<a:p>` into its own `<dgm:t>` because
/// `office_oxide::docx::diagram_text_lines` matches `<dgm:t>` with `trim_text(true)`
/// and would otherwise glue runs and paragraphs together.
pub(super) fn prepare_diagram(
    xml: &str,
    limits: &doctwill_core::Limits,
    word: bool,
) -> Result<Option<String>> {
    let mut text = None;
    if let Some(updated) = resolve_alternate_content(xml, limits)? {
        text = Some(updated);
    }
    let current = text.as_deref().unwrap_or(xml);
    if let Some(updated) = diagram_scripts(current) {
        text = Some(updated);
    }
    let current = text.as_deref().unwrap_or(xml);
    if let Some(updated) = diagram_order(current, !word) {
        text = Some(updated);
    }
    let current = text.as_deref().unwrap_or(xml);
    if !word && let Some(updated) = diagram_breaks(current) {
        text = Some(updated);
    }
    let current = text.as_deref().unwrap_or(xml);
    if let Some(updated) = enrich_slide_xml(current, limits)? {
        text = Some(updated);
    }
    if word {
        let current = text.as_deref().unwrap_or(xml);
        if let Some(updated) = flatten_word_diagram_text(current) {
            text = Some(updated);
        }
    }
    Ok(text)
}

/// The lines of a diagram in the order of reading, without their levels: for a worksheet, which has no
/// reader of its own for them.
pub(crate) fn diagram_lines(xml: &str, limits: &doctwill_core::Limits) -> Result<Vec<String>> {
    let prepared = prepare_diagram(xml, limits, true)?;
    let doc = crate::tree::parse(prepared.as_deref().unwrap_or(xml))?;
    let named = |node: &Node<'_, '_>, name: &str| node.tag_name().name() == name;
    let points = doc.descendants().filter(|node| named(node, "pt"));
    let lines = points.flat_map(|point| point.children().filter(|node| named(node, "t")));
    let lines = lines.filter_map(|line| line.text()).map(str::trim);
    Ok(lines
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Flatten each `<dgm:t>` in a Word SmartArt data part into one `<dgm:t>` per
/// non-empty `<a:p>` paragraph with exact run spacing, `<a:br/>` -> space, and
/// `<a:tab/>` -> tab preserved before `office_oxide::docx::diagram_text_lines`
/// runs with `trim_text(true)`.
fn flatten_word_diagram_text(xml: &str) -> Option<String> {
    let doc = crate::tree::parse(xml).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "dataModel" {
        return None;
    }
    let mut edits = Edits::new();
    for node in root.descendants().filter(Node::is_element) {
        if node.tag_name().name() != "t"
            || !node
                .parent_element()
                .is_some_and(|p| p.tag_name().name() == "pt")
        {
            continue;
        }
        let mut paras: Vec<String> = Vec::new();
        for p in node
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "p")
        {
            let mut line = String::new();
            for ch in p.children().filter(Node::is_element) {
                match ch.tag_name().name() {
                    "r" | "fld" => {
                        for item in ch.children().filter(Node::is_element) {
                            match item.tag_name().name() {
                                "t" => line.push_str(item.text().unwrap_or_default()),
                                "tab" => line.push('\t'),
                                "br" => line.push(' '),
                                _ => {}
                            }
                        }
                    }
                    "br" if !line.is_empty() && !line.ends_with([' ', '\t']) => line.push(' '),
                    "tab" => line.push('\t'),
                    _ => {}
                }
            }
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                paras.push(trimmed.to_owned());
            }
        }
        if paras.is_empty() {
            continue;
        }
        let pfx = package::prefix(node);
        let mut replacement = String::new();
        for para in &paras {
            replacement.push('<');
            replacement.push_str(&pfx);
            replacement.push_str("t>");
            replacement.push_str(&escape(para));
            replacement.push_str("</");
            replacement.push_str(&pfx);
            replacement.push_str("t>");
        }
        edits.push((node.range(), replacement));
    }
    (!edits.is_empty()).then(|| package::splice(xml, edits))
}

/// Reorder `<dgm:pt>` elements inside `<dgm:ptLst>` into depth-first pre-order
/// following `<dgm:cxnLst>` `parOf` parent-child connections sorted by `srcOrd`
/// (ECMA-376 Part 1 §21.4.3). Never drops any point. With `levels`, each line of a
/// diagram with points below others gets a run in front that names its level, for
/// the lists of [`super::bullets::diagrams`].
fn diagram_order(xml: &str, levels: bool) -> Option<String> {
    if memmem::find(xml.as_bytes(), b"cxnLst").is_none()
        || memmem::find(xml.as_bytes(), b"ptLst").is_none()
    {
        return None;
    }
    let doc = crate::tree::parse(xml).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "dataModel" {
        return None;
    }
    let pt_lst = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "ptLst")?;
    let cxn_lst = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "cxnLst")?;
    let mut pts = Vec::new();
    for ch in pt_lst.children().filter(Node::is_element) {
        if ch.tag_name().name() != "pt" {
            return None;
        }
        pts.push(ch);
    }
    if pts.len() < 2 {
        return None;
    }
    let mut by_id: HashMap<&str, usize> = HashMap::with_capacity(pts.len());
    for (i, pt) in pts.iter().enumerate() {
        if let Some(id) = pt.attribute("modelId") {
            by_id.entry(id).or_insert(i);
        }
    }
    let mut children: HashMap<usize, Vec<(u32, usize, usize)>> = HashMap::new();
    let mut has_parent = vec![false; pts.len()];
    for (cxn_idx, cxn) in cxn_lst
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "cxn")
        .enumerate()
    {
        if !matches!(cxn.attribute("type"), None | Some("parOf")) {
            continue;
        }
        let (Some(src), Some(dest)) = (cxn.attribute("srcId"), cxn.attribute("destId")) else {
            continue;
        };
        let (Some(&s), Some(&d)) = (by_id.get(src), by_id.get(dest)) else {
            continue;
        };
        let ord = cxn
            .attribute("srcOrd")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        children.entry(s).or_default().push((ord, cxn_idx, d));
        has_parent[d] = true;
    }
    if children.is_empty() {
        return None;
    }
    for kids in children.values_mut() {
        kids.sort_unstable_by_key(|&(ord, cxn_idx, _)| (ord, cxn_idx));
    }
    // The lines of the points that belong to another one. The others are the diagram itself and what
    // stands between two points.
    let lines = pts.iter().zip(&has_parent);
    let lines = lines.map(|(pt, below)| match below {
        true if levels => point_lines(*pt),
        _ => Vec::new(),
    });
    let lines: Vec<_> = lines.collect();
    let mut visited = vec![false; pts.len()];
    let mut order = Vec::with_capacity(pts.len());
    let mut depths = vec![0usize; pts.len()];
    let mut dfs = |start: usize, visited: &mut [bool], order: &mut Vec<usize>| {
        let mut stack = vec![(start, 0)];
        while let Some((u, depth)) = stack.pop() {
            if visited[u] {
                continue;
            }
            visited[u] = true;
            depths[u] = depth;
            order.push(u);
            // Nothing shows that something hangs below a point without words.
            let below = depth + usize::from(!lines[u].is_empty());
            if let Some(kids) = children.get(&u) {
                for &(_, _, v) in kids.iter().rev() {
                    if !visited[v] {
                        stack.push((v, below));
                    }
                }
            }
        }
    };
    for (i, pt) in pts.iter().enumerate() {
        if pt.attribute("type") == Some("doc") && !visited[i] {
            dfs(i, &mut visited, &mut order);
        }
    }
    for i in 0..pts.len() {
        if !visited[i] && !has_parent[i] {
            dfs(i, &mut visited, &mut order);
        }
    }
    for i in 0..pts.len() {
        if !visited[i] {
            dfs(i, &mut visited, &mut order);
        }
    }
    let nested = (depths.iter().zip(&lines)).any(|(&depth, lines)| depth > 0 && !lines.is_empty());
    if !nested && order.iter().enumerate().all(|(pos, &idx)| pos == idx) {
        return None;
    }
    let span_start = pts[0].range().start;
    let span_end = pts[pts.len() - 1].range().end;
    let mut out = String::with_capacity(xml.len());
    out.push_str(&xml[..span_start]);
    let mut first = true;
    for idx in order {
        let mut from = pts[idx].range().start;
        for (n, words) in lines[idx].iter().enumerate().filter(|_| nested) {
            let level = (n == 0).then(|| depths[idx].min(LEVELS));
            let mark = super::bullets::level(std::mem::take(&mut first), level);
            let a = words.parent().map(package::prefix).unwrap_or_default();
            let at = words.range().start;
            out += &xml[from..at];
            out += &format!("<{a}r><{a}t>{mark}</{a}t></{a}r>");
            from = at;
        }
        out.push_str(&xml[from..pts[idx].range().end]);
    }
    out.push_str(&xml[span_end..]);
    Some(out)
}

/// Put marks around the raised and lowered text of a diagram, see [`doctwill_core::scripts`].
fn diagram_scripts(xml: &str) -> Option<String> {
    memmem::find(xml.as_bytes(), b"baseline=")?;
    let doc = crate::tree::parse(xml).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "dataModel" {
        return None;
    }
    let mut edits = Edits::new();
    for run in root.descendants() {
        let look = run.children().find(|n| n.tag_name().name() == "rPr");
        let Some(script) = look.and_then(crate::charts::raised) else {
            continue;
        };
        for text in run.children().filter(|n| n.tag_name().name() == "t") {
            let words = text.children().filter(Node::is_text);
            edits.extend(words.map(|words| {
                let at = words.range();
                (at.clone(), script.mark(&xml[at]))
            }));
        }
    }
    (!edits.is_empty()).then(|| package::splice(xml, edits))
}

/// The first piece with words of each line of a point.
fn point_lines<'a, 'i>(point: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    fn named(node: &Node<'_, '_>, name: &str) -> bool {
        node.tag_name().name() == name
    }
    let words = |piece: &Node<'_, '_>| {
        let mut texts = piece.descendants().filter(|node| named(node, "t"));
        texts.any(|text| text.text().is_some_and(|text| !text.trim().is_empty()))
    };
    let body = point.children().find(|node| named(node, "t"));
    let lines = body.into_iter().flat_map(|body| body.children());
    let lines = lines.filter(|node| named(node, "p"));
    lines
        .filter_map(|line| line.children().find(words))
        .collect()
}

/// A SmartArt point is a DrawingML text body. The shared reader joins all
/// its runs within a paragraph, including runs separated by an explicit
/// line break. Put the separating space in the next run of that paragraph.
fn diagram_breaks(xml: &str) -> Option<String> {
    if !xml.contains("br") {
        return None;
    }
    let mut reader = Tags::new(xml, true);
    let mut out = String::new();
    let mut from = 0;
    let mut space = false;
    let mut root = true;
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag) if root => {
                if tag.local_name().as_ref() != "dataModel" {
                    return None;
                }
                root = false;
            }
            Event::Start(tag) if space && tag.local_name().as_ref() == "t" => {
                let at = reader.buffer_position() as usize;
                out.push_str(&xml[from..at]);
                out.push(' ');
                from = at;
                space = false;
            }
            Event::Start(tag) | Event::Empty(tag) if tag.local_name().as_ref() == "br" => {
                space = true;
            }
            Event::End(tag) if tag.local_name().as_ref() == "p" => space = false,
            Event::Eof => return (from != 0).then(|| out + &xml[from..]),
            _ => {}
        }
    }
}

/// The slide as the shared reader should see it, or `None` when nothing changes.
fn prepare(
    mut xml: String,
    name: &str,
    skipped: &mut Vec<String>,
    hidden: &mut Concealed,
    limits: &doctwill_core::Limits,
    stage: &mut Option<(&mut Scene<'_>, &mut Package<'_>)>,
) -> Result<quick_xml::Result<Option<String>>> {
    let loose = package::ampersands(&xml);
    let mut renamed = loose.is_some();
    xml = loose.unwrap_or(xml);
    let normal = super::names::canonical(&xml);
    renamed |= normal.is_some();
    xml = normal.unwrap_or(xml);
    if let Some(whole) = package::closed(&xml) {
        xml = whole;
        renamed = true;
    }
    if let Some(resolved) = resolve_alternate_content(&xml, limits)? {
        xml = resolved;
        renamed = true;
    }
    let quiet = quiet(&xml);
    if let Some((root, tag, _)) = &quiet {
        xml.replace_range(root.clone(), tag);
    }
    let updated = match slide(&xml, hidden, stage) {
        Ok(updated) => updated,
        Err(err) => return Ok(Err(err)),
    };
    if quiet.as_ref().is_some_and(|(_, _, guessed)| *guessed) {
        skipped.push(format!(
            "Left out {name}: it does not say clearly whether it shows."
        ));
        hidden.guessed = true;
    }
    Ok(Ok(updated.or((renamed || quiet.is_some()).then_some(xml))))
}

const DRAWING_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const DRAWING_STRICT_NS: &str = "http://purl.oclc.org/ooxml/drawingml/main";
const SLIDE_NS: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const SLIDE_STRICT_NS: &str = "http://purl.oclc.org/ooxml/presentationml/main";
const MC_NS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

fn understood_slide_mce_namespace(uri: &str) -> bool {
    matches!(
        uri,
        SLIDE_NS
            | SLIDE_STRICT_NS
            | DRAWING_NS
            | DRAWING_STRICT_NS
            | "http://schemas.microsoft.com/office/drawing/2010/main"
            | "http://schemas.microsoft.com/office/drawing/2014/main"
            | "http://schemas.microsoft.com/office/powerpoint/2010/main"
            | "http://schemas.microsoft.com/office/powerpoint/2012/main"
            | "http://schemas.microsoft.com/office/powerpoint/2015/09/main"
            | "http://schemas.microsoft.com/office/powerpoint/2016/06/main"
            | "http://schemas.microsoft.com/office/powerpoint/2017/10/main"
            | "http://schemas.microsoft.com/office/powerpoint/2018/08/main"
            | "http://schemas.openxmlformats.org/drawingml/2006/picture"
            | "http://purl.oclc.org/ooxml/drawingml/picture"
            | "http://schemas.openxmlformats.org/drawingml/2006/diagram"
            | "http://purl.oclc.org/ooxml/drawingml/diagram"
            | "http://schemas.openxmlformats.org/drawingml/2006/chart"
            | "http://purl.oclc.org/ooxml/drawingml/chart"
            | "http://schemas.microsoft.com/office/drawing/2007/8/2/chart"
            | "http://schemas.microsoft.com/office/drawing/2012/chart"
            | "http://schemas.microsoft.com/office/drawing/2014/chartex"
            | "http://schemas.microsoft.com/office/drawing/2015/9/8/chartex"
            | "http://schemas.microsoft.com/office/drawing/2015/10/21/chartex"
            | "http://schemas.microsoft.com/office/drawing/2016/5/9/chartex"
            | "http://schemas.microsoft.com/office/drawing/2016/5/10/chartex"
            | "http://schemas.microsoft.com/office/drawing/2016/5/11/chartex"
            | "http://schemas.microsoft.com/office/drawing/2016/5/12/chartex"
            | "http://schemas.microsoft.com/office/drawing/2016/5/13/chartex"
            | "http://schemas.microsoft.com/office/drawing/2016/5/14/chartex"
            | "http://schemas.openxmlformats.org/officeDocument/2006/math"
            | "http://purl.oclc.org/ooxml/officeDocument/math"
            | "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
            | "http://purl.oclc.org/ooxml/officeDocument/relationships"
    )
}

fn understood_slide_mce_prefix(branch: Node<'_, '_>, prefix: &str) -> bool {
    match branch.lookup_namespace_uri(Some(prefix)) {
        Some(uri) => understood_slide_mce_namespace(uri),
        None => matches!(
            prefix,
            "a14"
                | "a16"
                | "c14"
                | "c15"
                | "cx"
                | "cx1"
                | "cx2"
                | "cx3"
                | "cx4"
                | "cx5"
                | "cx6"
                | "cx7"
                | "cx8"
                | "p14"
                | "p15"
                | "p159"
        ),
    }
}

fn has_xmlns_decl(open_tag: &str, prefix: Option<&str>) -> bool {
    let needle = match prefix {
        Some(p) => format!("xmlns:{p}="),
        None => "xmlns=".to_owned(),
    };
    open_tag.match_indices(&needle).any(|(idx, _)| {
        idx > 0
            && open_tag
                .as_bytes()
                .get(idx - 1)
                .is_some_and(u8::is_ascii_whitespace)
    })
}

/// Evaluate ECMA-376 Part 3 `<mc:AlternateContent>` blocks in PowerPoint slides,
/// notes slides, and SmartArt data models: select the first `<mc:Choice>` whose
/// `Requires` prefixes all resolve to understood namespaces, otherwise `<mc:Fallback>`,
/// carrying over local `xmlns` declarations onto unwrapped child elements.
fn resolve_alternate_content(xml: &str, limits: &doctwill_core::Limits) -> Result<Option<String>> {
    if memmem::find(xml.as_bytes(), b"AlternateContent").is_none() {
        return Ok(None);
    }
    const MAX_PASSES: usize = 8;
    let mut owned: Option<String> = None;
    for _ in 0..MAX_PASSES {
        let current = owned.as_deref().unwrap_or(xml);
        if memmem::find(current.as_bytes(), b"AlternateContent").is_none() {
            break;
        }
        let doc = match crate::tree::parse(current) {
            Ok(doc) => doc,
            Err(error @ Error::Limit(..)) => return Err(error),
            Err(_) => break,
        };
        let mut edits = Edits::new();
        let mut through = 0usize;
        let mut extra = 0usize;
        for node in doc.descendants().filter(Node::is_element) {
            if node.range().start < through || !node.has_tag_name((MC_NS, "AlternateContent")) {
                continue;
            }
            let branches = || node.children().filter(Node::is_element);
            let supported = |branch: &Node<'_, '_>| {
                branch.has_tag_name((MC_NS, "Choice"))
                    && branch.attribute("Requires").is_some_and(|names| {
                        !names.trim().is_empty()
                            && names
                                .split_whitespace()
                                .all(|name| understood_slide_mce_prefix(*branch, name))
                    })
            };
            let selected = branches()
                .find(supported)
                .or_else(|| branches().find(|b| b.has_tag_name((MC_NS, "Fallback"))));
            let replacement = match selected {
                None => String::new(),
                Some(branch) => {
                    let mut all_children = branch.children();
                    let Some(first) = all_children.next() else {
                        through = node.range().end;
                        edits.push((node.range(), String::new()));
                        continue;
                    };
                    let last = all_children.next_back().unwrap_or(first);
                    let parent = node.parent();
                    let mut local_ns: Vec<(Option<&str>, &str)> = Vec::new();
                    let mut seen_prefixes: Vec<&str> = Vec::new();
                    let mut seen_default = false;
                    for ns in branch.namespaces() {
                        match ns.name() {
                            Some("xml") => continue,
                            Some(pfx) => {
                                if seen_prefixes.contains(&pfx) {
                                    continue;
                                }
                                seen_prefixes.push(pfx);
                                if parent.and_then(|p| p.lookup_namespace_uri(Some(pfx)))
                                    != Some(ns.uri())
                                {
                                    local_ns.push((Some(pfx), ns.uri()));
                                }
                            }
                            None => {
                                if seen_default {
                                    continue;
                                }
                                seen_default = true;
                                let parent_default = parent
                                    .and_then(|p| p.lookup_namespace_uri(None))
                                    .unwrap_or("");
                                if parent_default != ns.uri() {
                                    local_ns.push((None, ns.uri()));
                                }
                            }
                        }
                    }
                    if local_ns.is_empty() {
                        current[first.range().start..last.range().end].to_owned()
                    } else {
                        let mut out = String::with_capacity(last.range().end - first.range().start);
                        for ch in branch.children() {
                            if !ch.is_element() {
                                out.push_str(&current[ch.range()]);
                                continue;
                            }
                            let ch_xml = &current[ch.range()];
                            let Some(open_end) = ch_xml.find('>') else {
                                out.push_str(ch_xml);
                                continue;
                            };
                            let open_tag = &ch_xml[..open_end];
                            let name_end = open_tag[1..]
                                .find([' ', '\t', '\r', '\n', '/'])
                                .map_or(open_end, |i| i + 1);
                            let mut decls = String::new();
                            for &(pfx, uri) in &local_ns {
                                if !has_xmlns_decl(open_tag, pfx) {
                                    decls.push(' ');
                                    match pfx {
                                        Some(p) => {
                                            decls.push_str("xmlns:");
                                            decls.push_str(p);
                                        }
                                        None => decls.push_str("xmlns"),
                                    }
                                    decls.push_str("=\"");
                                    decls.push_str(&escape(uri));
                                    decls.push('"');
                                }
                            }
                            out.push_str(&ch_xml[..name_end]);
                            out.push_str(&decls);
                            out.push_str(&ch_xml[name_end..]);
                        }
                        out
                    }
                }
            };
            extra = extra.saturating_add(replacement.len().saturating_sub(node.range().len()));
            if current.len().saturating_add(extra) > limits.max_archive_bytes {
                return Err(Error::Limit("max_archive_bytes", limits.max_archive_bytes));
            }
            through = node.range().end;
            edits.push((node.range(), replacement));
        }
        if edits.is_empty() {
            break;
        }
        owned = Some(package::splice(current, edits));
    }
    Ok(owned)
}

fn drawing_node(node: Node<'_, '_>) -> bool {
    matches!(
        node.tag_name().namespace(),
        Some(DRAWING_NS | DRAWING_STRICT_NS)
    )
}

fn slide_node(node: Node<'_, '_>) -> bool {
    matches!(
        node.tag_name().namespace(),
        Some(SLIDE_NS | SLIDE_STRICT_NS)
    )
}

fn has_enrichment_candidate(xml: &str) -> bool {
    let bytes = xml.as_bytes();
    memmem::find(bytes, b"oMath").is_some()
        || memmem::find(bytes, b"hlinkClick").is_some()
        || super::containers::has_element_tag(xml, b"decorative")
        || memmem::find_iter(bytes, b"tab").any(|at| {
            matches!(bytes.get(at + 3), Some(b'/' | b'>'))
                && matches!(bytes[..at].last(), Some(b':' | b'<'))
        })
}

fn hlink_self_closing(hlink: Node<'_, '_>, xml: &str) -> Option<String> {
    let rid = hlink
        .attributes()
        .find(|a| a.name() == "id")
        .map(|a| a.value())?;
    if rid.is_empty() {
        return None;
    }
    if hlink
        .attribute("action")
        .is_some_and(|a| a.to_ascii_lowercase().starts_with("ppaction://"))
    {
        return None;
    }
    let raw = xml.get(hlink.range())?;
    let open_end = raw.find('>')?;
    if raw[..open_end].ends_with('/') {
        Some(raw[..=open_end].to_owned())
    } else {
        Some(format!("{}/>", &raw[..open_end]))
    }
}

fn shape_hlink_tag(sp: Node<'_, '_>, xml: &str) -> Option<String> {
    let nv = sp
        .children()
        .find(|n| n.is_element() && slide_node(*n) && n.tag_name().name() == "nvSpPr")?;
    let cnv = nv
        .children()
        .find(|n| n.is_element() && slide_node(*n) && n.tag_name().name() == "cNvPr")?;
    let hlink = cnv
        .children()
        .find(|n| n.is_element() && drawing_node(*n) && n.tag_name().name() == "hlinkClick")?;
    hlink_self_closing(hlink, xml)
}

fn math_run_hidden(run: Node<'_, '_>) -> bool {
    run.children()
        .filter(|c| c.is_element() && c.tag_name().name() == "rPr")
        .flat_map(|rpr| rpr.children())
        .any(|p| {
            p.is_element()
                && p.tag_name().name() == "vanish"
                && p.attribute("val")
                    .or_else(|| {
                        p.attributes()
                            .find(|a| a.name() == "val")
                            .map(|a| a.value())
                    })
                    .is_none_or(|v| truth(v) != Some(false))
        })
}

/// Format OMML equations (`<a14:m><m:oMathPara>`/`<m:oMath>`), preserve inline `<a:tab/>`
/// elements inside DrawingML paragraphs, and propagate shape-level `<p:cNvPr><a:hlinkClick>`
/// hyperlinks to text runs inside `<p:sp>` that lack their own run-level hyperlink.
fn enrich_slide_xml(xml: &str, limits: &doctwill_core::Limits) -> Result<Option<String>> {
    if !has_enrichment_candidate(xml) {
        return Ok(None);
    }
    let doc = match crate::tree::parse(xml) {
        Ok(doc) => doc,
        Err(error @ Error::Limit(..)) => return Err(error),
        Err(_) => return Ok(None),
    };
    let mut edits = Edits::new();
    let mut through = 0usize;
    let mut extra = 0usize;
    let mut charge = |added: usize| -> Result<()> {
        extra = extra.saturating_add(added);
        if xml.len().saturating_add(extra) > limits.max_archive_bytes {
            return Err(Error::Limit("max_archive_bytes", limits.max_archive_bytes));
        }
        Ok(())
    };

    for node in doc.descendants().filter(Node::is_element) {
        if node.range().start < through {
            continue;
        }
        let name = node.tag_name().name();
        if name == "cNvPr" && super::containers::is_decorative_props(node) {
            super::containers::blank_description_attrs(node, &mut edits);
            continue;
        }
        if matches!(name, "oMathPara" | "oMath") && super::math::is_math(node) {
            let Some(para) = node
                .ancestors()
                .skip(1)
                .find(|n| drawing_node(*n) && n.tag_name().name() == "p")
            else {
                continue;
            };
            let prefix = package::prefix(para);
            let target = node
                .parent_element()
                .filter(|p| {
                    p.tag_name().name() == "m"
                        && p.children()
                            .filter(Node::is_element)
                            .all(|c| super::math::is_math(c))
                })
                .unwrap_or(node);
            let formatted = if target == node {
                super::math::format(node, &math_run_hidden)
            } else {
                let parts: Vec<String> = target
                    .children()
                    .filter(|c| c.is_element() && super::math::is_math(*c))
                    .map(|c| super::math::format(c, &math_run_hidden))
                    .filter(|s| !s.is_empty())
                    .collect();
                parts.join(" ")
            };
            let replacement = if formatted.is_empty() {
                String::new()
            } else {
                format!(
                    "<{prefix}r><{prefix}t>{}</{prefix}t></{prefix}r>",
                    escape(&formatted)
                )
            };
            charge(replacement.len().saturating_sub(target.range().len()))?;
            through = target.range().end;
            edits.push((target.range(), replacement));
        } else if name == "tab"
            && drawing_node(node)
            && node
                .parent_element()
                .is_some_and(|p| drawing_node(p) && p.tag_name().name() == "p")
        {
            let prefix = package::prefix(node);
            let replacement = format!(
                "<{prefix}r><{prefix}t xml:space=\"preserve\">&#x9;</{prefix}t></{prefix}r>"
            );
            charge(replacement.len().saturating_sub(node.range().len()))?;
            through = node.range().end;
            edits.push((node.range(), replacement));
        } else if name == "fld"
            && drawing_node(node)
            && !node
                .attribute("type")
                .is_some_and(|t| t.eq_ignore_ascii_case("slidenum"))
            && let Some(t_node) = node
                .children()
                .find(|c| c.is_element() && drawing_node(*c) && c.tag_name().name() == "t")
            && !t_node.text().unwrap_or_default().is_empty()
        {
            let rpr = node
                .children()
                .find(|c| c.is_element() && drawing_node(*c) && c.tag_name().name() == "rPr");
            let own_hlink = rpr.and_then(|r| {
                r.children().find(|c| {
                    c.is_element() && drawing_node(*c) && c.tag_name().name() == "hlinkClick"
                })
            });
            let own_external = own_hlink.is_some_and(|h| {
                !h.attribute("action")
                    .is_some_and(|a| a.starts_with("ppaction://"))
                    && h.attributes()
                        .find(|a| a.name() == "id")
                        .is_some_and(|a| !a.value().is_empty())
            });
            let inherited = if own_hlink.is_none() {
                node.ancestors()
                    .skip(1)
                    .find(|a| a.is_element() && slide_node(*a) && a.tag_name().name() == "sp")
                    .and_then(|sp| shape_hlink_tag(sp, xml))
            } else {
                None
            };
            if own_external || inherited.is_some() {
                let prefix = package::prefix(node);
                let rpr_xml = match (rpr, inherited) {
                    (Some(r), None) => xml[r.range()].to_owned(),
                    (Some(r), Some(hlink_tag)) => {
                        let slice = &xml[r.range()];
                        if let Some(open) = slice.strip_suffix("/>") {
                            let qname = slice[1..]
                                .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                                .next()
                                .unwrap_or("a:rPr");
                            format!("{open}>{hlink_tag}</{qname}>")
                        } else if let Some(close_rel) = slice.rfind("</") {
                            format!("{}{hlink_tag}{}", &slice[..close_rel], &slice[close_rel..])
                        } else {
                            slice.to_owned()
                        }
                    }
                    (None, Some(hlink_tag)) => format!("<{prefix}rPr>{hlink_tag}</{prefix}rPr>"),
                    (None, None) => String::new(),
                };
                let replacement =
                    format!("<{prefix}r>{rpr_xml}{}</{prefix}r>", &xml[t_node.range()]);
                charge(replacement.len().saturating_sub(node.range().len()))?;
                through = node.range().end;
                edits.push((node.range(), replacement));
            }
        } else if name == "sp"
            && slide_node(node)
            && let Some(hlink_tag) = shape_hlink_tag(node, xml)
            && let Some(tx_body) = node
                .children()
                .find(|c| c.is_element() && slide_node(*c) && c.tag_name().name() == "txBody")
        {
            for run in tx_body
                .descendants()
                .filter(|n| n.is_element() && drawing_node(*n) && n.tag_name().name() == "r")
            {
                let has_text = run
                    .children()
                    .any(|c| c.is_element() && drawing_node(c) && c.tag_name().name() == "t");
                if !has_text {
                    continue;
                }
                if let Some(rpr) = run
                    .children()
                    .find(|c| c.is_element() && drawing_node(*c) && c.tag_name().name() == "rPr")
                {
                    let has_own_link = rpr.children().any(|c| {
                        c.is_element() && drawing_node(c) && c.tag_name().name() == "hlinkClick"
                    });
                    if has_own_link {
                        continue;
                    }
                    let slice = &xml[rpr.range()];
                    if let Some(open) = slice.strip_suffix("/>") {
                        let qname = slice[1..]
                            .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                            .next()
                            .unwrap_or("a:rPr");
                        let replacement = format!("{open}>{hlink_tag}</{qname}>");
                        charge(replacement.len().saturating_sub(slice.len()))?;
                        edits.push((rpr.range(), replacement));
                    } else if let Some(close_rel) = slice.rfind("</") {
                        let at = rpr.range().start + close_rel;
                        charge(hlink_tag.len())?;
                        edits.push((at..at, hlink_tag.clone()));
                    }
                } else {
                    let slice = &xml[run.range()];
                    if !slice.ends_with("/>")
                        && let Some(open_end) = slice.find('>')
                    {
                        let prefix = package::prefix(run);
                        let at = run.range().start + open_end + 1;
                        let insertion = format!("<{prefix}rPr>{hlink_tag}</{prefix}rPr>");
                        charge(insertion.len())?;
                        edits.push((at..at, insertion));
                    }
                }
            }
        }
    }
    Ok((!edits.is_empty()).then(|| package::splice(xml, edits)))
}

struct VmlPreview {
    target: String,
    cropped: bool,
    zero_size: bool,
}

fn vml_number(value: &str) -> Option<f64> {
    let value = value.trim();
    let end = value
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(value.len());
    value[..end].parse().ok()
}

fn vml_positive(value: Option<&str>) -> bool {
    value.is_some_and(|v| vml_number(v).is_some_and(|n| n > 0.0))
}

fn vml_style_props(style: &str) -> (bool, bool) {
    let mut hidden = false;
    let mut zero_size = false;
    for item in style.split(';') {
        let Some((k, v)) = item.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim().to_ascii_lowercase();
        match key.as_str() {
            "visibility" if val == "hidden" => hidden = true,
            "display" if val == "none" => hidden = true,
            "width" | "height" if vml_number(&val).is_some_and(|n| n <= 0.0) => zero_size = true,
            _ => {}
        }
    }
    (hidden, zero_size)
}

/// Record `<p:oleObj spid="...">` values whose `<p:graphicFrame><p:xfrm>`,
/// enclosing `<p:grpSp><p:grpSpPr><a:xfrm>`, or `imgW`/`imgH` attributes have
/// zero or negative width/height before `prepare()` strips slide transform positions.
/// Returns `None` when the slide XML cannot be parsed so callers fail closed.
fn zero_size_ole_spids(slide_xml: &str) -> Option<std::collections::HashSet<String>> {
    let fixed = package::ampersands(slide_xml);
    let source = fixed.as_deref().unwrap_or(slide_xml);
    let doc = crate::tree::parse(source).ok()?;
    let mut out = std::collections::HashSet::new();
    let ext_zero = |xfrm: Node<'_, '_>| {
        xfrm.children()
            .find(|c| c.is_element() && c.tag_name().name() == "ext")
            .is_some_and(|ext| {
                ["cx", "cy"].iter().any(|k| {
                    ext.attribute(*k)
                        .and_then(vml_number)
                        .is_some_and(|n| n <= 0.0)
                })
            })
    };
    for ole in doc.descendants().filter(Node::is_element) {
        if !slide_node(ole) || ole.tag_name().name() != "oleObj" {
            continue;
        }
        let Some(spid) = ole.attribute("spid") else {
            continue;
        };
        let attr_zero = ["imgW", "imgH"].iter().any(|k| {
            ole.attribute(*k)
                .and_then(vml_number)
                .is_some_and(|n| n <= 0.0)
        });
        let ancestor_zero = ole.ancestors().skip(1).any(|a| {
            if !a.is_element() {
                return false;
            }
            match a.tag_name().name() {
                "graphicFrame" => a
                    .children()
                    .find(|c| c.is_element() && c.tag_name().name() == "xfrm")
                    .is_some_and(ext_zero),
                "grpSp" => a
                    .children()
                    .find(|c| c.is_element() && c.tag_name().name() == "grpSpPr")
                    .and_then(|pr| {
                        pr.children()
                            .find(|c| c.is_element() && c.tag_name().name() == "xfrm")
                    })
                    .is_some_and(ext_zero),
                _ => false,
            }
        });
        if attr_zero || ancestor_zero {
            out.insert(spid.to_owned());
        }
    }
    Some(out)
}

/// PowerPoint 2007 stores `<p:oleObj spid="...">` preview images in the slide's
/// `vmlDrawing*.vml` part rather than an inline `<p:pic>` child. Resolve each
/// visible VML preview matching an `<p:oleObj spid>` that lacks an inline `<a:blip>`,
/// attach it as `<p:pic>` + slide image relationship, and carry over VML crop and
/// zero-size flags so `office_cut` stays fail-closed on cropped/zero-size metafiles.
fn attach_vml_ole_previews(
    package: &mut Package<'_>,
    slide_part: &str,
    slide_xml: &str,
    zero_ole_spids: &std::collections::HashSet<String>,
    limits: &doctwill_core::Limits,
) -> Result<Option<(String, String, String)>> {
    if memmem::find(slide_xml.as_bytes(), b"oleObj").is_none() {
        return Ok(None);
    }
    let Ok(vml_links) = crate::sheet_media::links(&mut package.zip, slide_part, "vmlDrawing")
    else {
        return Ok(None);
    };
    if vml_links.is_empty() {
        return Ok(None);
    }
    let Some((dir, file)) = slide_part.rsplit_once('/') else {
        return Ok(None);
    };
    let rels_path = format!("{dir}/_rels/{file}.rels");
    let Ok(Some(rels_xml)) = package::text(package, &rels_path) else {
        return Ok(None);
    };
    let Some(rels_close) = rels_xml.rfind("</Relationships>") else {
        return Ok(None);
    };

    let mut previews: HashMap<String, VmlPreview> = HashMap::new();
    for vml_part in vml_links.values() {
        let Ok(Some(vml_xml)) = package::text(package, vml_part) else {
            continue;
        };
        let Ok(img_links) = crate::sheet_media::links(&mut package.zip, vml_part, "image") else {
            continue;
        };
        if img_links.is_empty() {
            continue;
        }
        let Ok(vdoc) = crate::tree::parse(&vml_xml) else {
            continue;
        };
        for shape in vdoc.descendants().filter(Node::is_element) {
            if !matches!(shape.tag_name().name(), "shape" | "rect") {
                continue;
            }
            let (mut hidden, mut zero_size) = (false, false);
            for anc in shape.ancestors().filter(|a| {
                a.is_element() && matches!(a.tag_name().name(), "shape" | "rect" | "group")
            }) {
                let (h, z) = anc
                    .attribute("style")
                    .map_or((false, false), vml_style_props);
                hidden |= h;
                zero_size |= z;
            }
            if hidden {
                continue;
            }
            let Some(img) = shape
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "imagedata")
            else {
                continue;
            };
            let Some(rid) = crate::sheet_media::attribute(img, "relid")
                .or_else(|| crate::sheet_media::attribute(img, "id"))
            else {
                continue;
            };
            let Some(media_part) = img_links.get(rid) else {
                continue;
            };
            let Some(rel_under_ppt) = media_part.strip_prefix("ppt/") else {
                continue;
            };
            if package.index_for_name(media_part).is_none() {
                continue;
            }
            let cropped = ["croptop", "cropbottom", "cropleft", "cropright"]
                .iter()
                .any(|k| vml_positive(img.attribute(*k)));
            let target = format!("../{rel_under_ppt}");
            for key in [
                shape.attribute("id"),
                crate::sheet_media::attribute(shape, "spid"),
            ]
            .into_iter()
            .flatten()
            {
                if !key.is_empty() {
                    previews.entry(key.to_owned()).or_insert(VmlPreview {
                        target: target.clone(),
                        cropped,
                        zero_size,
                    });
                }
            }
        }
    }
    if previews.is_empty() {
        return Ok(None);
    }

    let doc = match crate::tree::parse(slide_xml) {
        Ok(doc) => doc,
        Err(error @ Error::Limit(..)) => return Err(error),
        Err(_) => return Ok(None),
    };
    let root = doc.root_element();
    const DRAWING_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
    const DRAWING_STRICT_NS: &str = "http://purl.oclc.org/ooxml/drawingml/main";
    const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const REL_STRICT_NS: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";
    let (a_pfx, need_a_ns) = match root
        .lookup_prefix(DRAWING_NS)
        .or_else(|| root.lookup_prefix(DRAWING_STRICT_NS))
    {
        Some("") => (String::new(), false),
        Some(p) => (format!("{p}:"), false),
        None => ("a:".to_owned(), true),
    };
    let (r_pfx, need_r_ns) = match root
        .lookup_prefix(REL_NS)
        .or_else(|| root.lookup_prefix(REL_STRICT_NS))
        .filter(|p| !p.is_empty())
    {
        Some(p) => (format!("{p}:"), false),
        None => ("r:".to_owned(), true),
    };
    let img_rel_type = if rels_xml.contains("http://purl.oclc.org/ooxml/officeDocument/") {
        "http://purl.oclc.org/ooxml/officeDocument/relationships/image"
    } else {
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image"
    };

    let mut edits = Edits::new();
    let mut new_rels = String::new();
    let mut next_id = 0usize;
    let mut added_bytes = 0usize;

    for ole in doc.descendants().filter(Node::is_element) {
        if !slide_node(ole) || ole.tag_name().name() != "oleObj" {
            continue;
        }
        let Some(spid) = ole.attribute("spid") else {
            continue;
        };
        let Some(preview) = previews.get(spid) else {
            continue;
        };
        let graphic_data = ole
            .ancestors()
            .skip(1)
            .find(|n| n.is_element() && n.tag_name().name() == "graphicData");
        if graphic_data.is_some_and(|gd| {
            gd.descendants()
                .any(|d| d.is_element() && d.tag_name().name() == "blip")
        }) {
            continue;
        }
        let rid = loop {
            let candidate = format!("rIdDtOle{next_id}");
            next_id += 1;
            if !rels_xml.contains(&candidate) {
                break candidate;
            }
        };
        let rel_entry = format!(
            "<Relationship Id=\"{rid}\" Type=\"{img_rel_type}\" Target=\"{}\"/>",
            escape(&preview.target)
        );
        let p_pfx = package::prefix(ole);
        let mut extra_ns = String::new();
        if need_a_ns {
            extra_ns.push_str(" xmlns:a=\"");
            extra_ns.push_str(DRAWING_NS);
            extra_ns.push('"');
        }
        if need_r_ns {
            extra_ns.push_str(" xmlns:r=\"");
            extra_ns.push_str(REL_NS);
            extra_ns.push('"');
        }
        let src_rect = if preview.cropped {
            // All of it: how much is cut off is not carried over.
            format!("<{a_pfx}srcRect l=\"100000\"/>")
        } else {
            String::new()
        };
        let sp_pr = if preview.zero_size || zero_ole_spids.contains(spid) {
            format!(
                "<{p_pfx}spPr><{a_pfx}xfrm><{a_pfx}off x=\"0\" y=\"0\"/><{a_pfx}ext cx=\"0\" cy=\"0\"/></{a_pfx}xfrm></{p_pfx}spPr>"
            )
        } else {
            format!("<{p_pfx}spPr/>")
        };
        let pic_xml = format!(
            "<{p_pfx}pic{extra_ns}><{p_pfx}nvPicPr><{p_pfx}cNvPr id=\"0\" name=\"\"/><{p_pfx}cNvPicPr/><{p_pfx}nvPr/></{p_pfx}nvPicPr>\
             <{p_pfx}blipFill><{a_pfx}blip {r_pfx}embed=\"{rid}\"/>{src_rect}</{p_pfx}blipFill>{sp_pr}</{p_pfx}pic>"
        );
        added_bytes = added_bytes
            .saturating_add(pic_xml.len())
            .saturating_add(rel_entry.len());
        if slide_xml
            .len()
            .saturating_add(rels_xml.len())
            .saturating_add(added_bytes)
            > limits.max_archive_bytes
        {
            return Err(Error::Limit("max_archive_bytes", limits.max_archive_bytes));
        }
        let raw_ole = &slide_xml[ole.range()];
        if raw_ole.ends_with("/>") {
            let qname = raw_ole[1..]
                .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                .next()
                .unwrap_or("p:oleObj");
            let end_pos = ole.range().end;
            edits.push((end_pos - 2..end_pos, format!(">{pic_xml}</{qname}>")));
        } else if let Some(close_rel) = raw_ole.rfind("</") {
            let at = ole.range().start + close_rel;
            edits.push((at..at, pic_xml));
        } else {
            continue;
        }
        new_rels.push_str(&rel_entry);
    }

    if edits.is_empty() {
        return Ok(None);
    }
    let patched_slide = package::splice(slide_xml, edits);
    let mut patched_rels = String::with_capacity(rels_xml.len() + new_rels.len());
    patched_rels.push_str(&rels_xml[..rels_close]);
    patched_rels.push_str(&new_rels);
    patched_rels.push_str(&rels_xml[rels_close..]);
    Ok(Some((patched_slide, rels_path, patched_rels)))
}

/// Whether a slide says that it or a shape on it does not show. This looks at the bytes alone, so
/// that neither the size of the part nor its encoding or damage keeps it from an answer.
fn conceals(part: impl Read) -> Result<bool> {
    let mut part = BufReader::new(part);
    let mut near = Vec::new();
    loop {
        let next = part.fill_buf()?;
        let (read, last) = (next.len(), next.is_empty());
        // UTF-16 puts a zero beside each character of the markup.
        near.extend(next.iter().filter(|byte| **byte != 0));
        part.consume(read);
        let until = near.len().saturating_sub(if last { 0 } else { NEAR });
        let mut signs = near[..until].iter().enumerate();
        if signs.any(|(at, byte)| *byte == b'=' && hides(&near, at)) {
            return Ok(true);
        }
        if last {
            return Ok(false);
        }
        near.drain(..until.saturating_sub(NEAR));
    }
}

/// Whether the attribute around this equals sign hides what it stands on.
fn hides(markup: &[u8], at: usize) -> bool {
    let name = markup[at.saturating_sub(NEAR)..at].trim_ascii_end();
    let is = |word: &[u8]| {
        let before = name.strip_suffix(word).and_then(<[u8]>::last);
        before.is_some_and(u8::is_ascii_whitespace)
    };
    let slide = is(b"show");
    if !slide && !is(b"hidden") {
        return false;
    }
    let value = markup[at + 1..markup.len().min(at + NEAR)].trim_ascii_start();
    let value = match value {
        [quote, rest @ ..] => rest.split(|byte| byte == quote).next(),
        [] => None,
    };
    truth(&String::from_utf8_lossy(value.unwrap_or_default())) != Some(slide)
}

/// The root of a slide that does not show and says so in a way the shared reader does not know,
/// written in one that it knows. A value that is no truth value counts as hidden, and the last
/// part tells about it.
fn quiet(xml: &str) -> Option<(Range<usize>, String, bool)> {
    let mut reader = Reader::from_str(xml);
    loop {
        let start = reader.buffer_position() as usize;
        let (tag, end) = match reader.read_event().ok()? {
            Event::Start(tag) => (tag, ">"),
            Event::Empty(tag) => (tag, "/>"),
            Event::Eof => return None,
            _ => continue,
        };
        let mut attributes = tag.attributes().flatten();
        let show = attributes.find(|a| a.key.as_ref() == "show")?;
        let says = truth(&show.value);
        if says == Some(true) || matches!(&*show.value, "0" | "false") {
            return None;
        }
        let mut own = BytesStart::new(tag.name().as_ref().to_owned());
        let others = tag.attributes().flatten();
        own.extend_attributes(others.filter(|a| a.key.as_ref() != "show"));
        own.push_attribute(("show", "0"));
        let root = start..reader.buffer_position() as usize;
        return Some((root, format!("<{}{end}", &*own), says.is_none()));
    }
}

/// A shape of a slide.
#[derive(Default)]
pub(super) struct Shape {
    /// Where it stands in the part.
    pub span: Range<usize>,
    /// The number that an animation names it by, and where the element with it stands.
    pub id: Option<u32>,
    named: Range<usize>,
    /// The placeholder that it is, and its number in the layout.
    pub holder: Option<(Family, Option<u32>)>,
    /// How far it is turned, in 60,000ths of a degree, and whether it is mirrored across and over.
    pub turn: (i64, bool, bool),
    /// The left, top, width and height that the members of a group count in.
    pub inner: Option<[i64; 4]>,
    /// What it lays over the shapes below, whether that lets something through, and whether its own
    /// outline is a rectangle.
    pub cover: Cover,
    pub clear: bool,
    pub square: Option<bool>,
    /// Whether it says that it has a ground and an outline, and whether its style gives it them.
    painted: [Option<bool>; 2],
    styled: [bool; 2],
    pub table: bool,
    /// Where it says which placeholder it is.
    mark: Option<Range<usize>>,
    pub filled: bool,
    /// Where its text stands.
    body: Option<Range<usize>>,
    /// Where its properties as part of a slide begin, unless it is a placeholder.
    plain: Option<Range<usize>>,
    /// Whether it shows the number of its slide, and whether other words.
    pub number: bool,
    pub words: bool,
    pub kind: Kind,
    /// The shape that it stands in.
    pub owner: Option<usize>,
    /// The left, top, width and height that it sets itself.
    pub place: Option<[i64; 4]>,
    /// How far its own frame is read: `spPr`, then `xfrm` in it, and the corner and size.
    frame: Frame,
}

impl Shape {
    /// Whether it is a placeholder for the title of the slide, with words.
    pub fn titled(&self) -> bool {
        self.filled && matches!(self.holder, Some((Family::Title, _)))
    }

    /// The edit that makes it a placeholder of this kind.
    fn become_holder(&self, xml: &str, kind: &str) -> Option<(Range<usize>, String)> {
        let own = self.mark.clone().or(self.plain.clone())?;
        let tag = &xml[own.clone()];
        let name = tag[1..]
            .split(|c: char| c.is_ascii_whitespace() || "/>".contains(c))
            .next();
        let name = name.unwrap_or_default();
        let prefix = name.trim_end_matches(char::is_alphanumeric);
        let mark = format!("<{prefix}ph type=\"{kind}\"/>");
        Some(match (&self.mark, tag.strip_suffix("/>")) {
            (Some(_), _) => (own, mark),
            (None, Some(open)) => (own, format!("{open}>{mark}</{name}>")),
            (None, None) => (own.end..own.end, mark),
        })
    }

    /// The picture standing in for an embedded object has no alternate
    /// text in the shared reader. The enclosing frame can have the
    /// author's own description. Object names and file paths are not it.
    pub fn preview(&self, xml: &str) -> Option<String> {
        let name = xml.get(self.named.clone())?;
        if !name.contains("descr") {
            return None;
        }
        let frame = xml.get(self.span.clone())?;
        if !frame.contains("oleObj") {
            return None;
        }
        let mut reader = Tags::new(name, true);
        let (Event::Start(tag) | Event::Empty(tag)) = reader.read_event().ok()? else {
            return None;
        };
        let label = super::numbering::attribute(&tag, "descr")?;
        if !super::pictures::written(&label) {
            return None;
        }
        let mut tags = Tags::new(frame, true);
        let (mut object, mut embed, mut image) = (false, false, false);
        loop {
            let tag = match tags.read_event().ok()? {
                Event::Start(tag) | Event::Empty(tag) => tag,
                Event::Eof => break,
                _ => continue,
            };
            let attr = |key| super::numbering::attribute(&tag, key);
            match tag.local_name().as_ref() {
                "oleObj" if object => return None,
                "oleObj" => {
                    object = true;
                    for side in ["imgW", "imgH"] {
                        if let Some(value) = attr(side)
                            && value.trim().parse::<u32>().ok()? == 0
                        {
                            return None;
                        }
                    }
                }
                "link" if object => return None,
                "embed" if object => embed = true,
                "blip" if object => image = attr("embed").is_some(),
                "cNvPr"
                    if attr("hidden")
                        .as_deref()
                        .is_some_and(crate::visibility::flagged) =>
                {
                    return None;
                }
                _ => {}
            }
        }
        (embed && image).then_some(label)
    }

    /// A plain picture with a known mapping to every side of its frame.
    pub fn stretched(&self, xml: &str) -> Option<crate::office_cut::Crop> {
        if self.square != Some(true)
            || !self.frame.stretched
            || self.frame.shifted
            || self.clear
            || self.turn != (0, false, false)
        {
            return None;
        }
        if self.frame.source == 0 {
            return Some([0.; 4]);
        }
        let mut reader = Tags::new(xml.get(self.frame.source..)?, true);
        let (Event::Start(tag) | Event::Empty(tag)) = reader.read_event().ok()? else {
            return None;
        };
        let sides = ["l", "t", "r", "b"].map(|key| super::numbering::attribute(&tag, key));
        if sides
            .iter()
            .flatten()
            .any(|v| v.trim_start().starts_with('-'))
        {
            return None;
        }
        let crop = crate::office_cut::crop(sides.each_ref().map(Option::as_deref))?;
        let [left, top, right, bottom] = crop;
        (left + right < 1. && top + bottom < 1.).then_some(crop)
    }

    /// Whether one sees its frame: a ground, or an outline.
    pub fn framed(&self) -> bool {
        let mut sides = self.painted.into_iter().zip(self.styled);
        sides.any(|(own, styled)| own.unwrap_or(styled))
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Kind {
    Text,
    Group,
    Picture,
    /// A connector, which says nothing.
    Line,
    /// A table, a chart, a diagram or an embedded object.
    #[default]
    Other,
}

#[derive(Default)]
struct Frame {
    properties: Option<usize>,
    transform: Option<usize>,
    corner: Option<Option<[i64; 2]>>,
    size: Option<Option<[i64; 2]>>,
    inner: [Option<[i64; 2]>; 2],
    /// Where the picture that fills it begins, and what is said of its outline.
    fill: Option<usize>,
    line: Option<usize>,
    stretched: bool,
    shifted: bool,
    /// Offset of srcRect in the slide XML. Zero when uncut.
    source: usize,
}

/// What an open element of the shape tree is to this pass.
enum Role {
    Other,
    Table,
    Row,
    /// A shape, with the lengths of the findings when it began, so that they can
    /// be taken back when it turns out to be hidden.
    Shape {
        hidden: Option<bool>,
        parent_shape: Option<usize>,
        undo: [usize; 7],
        /// How many pictures the slide had before it.
        blips: usize,
    },
    /// A child of a shape whose name begins with `nv`.
    Names,
    Transform,
    Holder,
    /// A field for the number of the slide.
    Number,
    Text(bool),
    /// The words of a shape, or else of a cell, a paragraph of them, and a run of that.
    Body(bool),
    Paragraph,
    Run,
    /// The look of a run, or of a line break: where its content begins, whether it says more, and
    /// how many pictures the slide had before it.
    Look(usize, bool, usize),
    /// The look of a box or a line: where its content begins, the first frame in it, and how many
    /// frames and pictures the slide had before it.
    Outline(usize, Option<Range<usize>>, [usize; 2]),
    /// What nobody asks for unless it holds a picture. A crop of that one counts everywhere.
    Idle(usize),
}

struct Open {
    start: usize,
    role: Role,
}

/// The findings of one slide.
#[derive(Default)]
pub(super) struct Slide {
    /// The innermost shape.
    current: Option<usize>,
    edits: Edits,
    positions: Edits,
    pub shapes: Vec<Shape>,
    count: usize,
    /// Hidden shapes, a group with all in it counting once.
    hidden: usize,
    /// Hidden shapes that hold a picture, counted as above.
    pictures: usize,
    /// The pictures met so far, and the frames.
    blips: usize,
    frames: usize,
    /// What neither the shared reader nor a later pass looks at: colours, outlines, fonts, and what
    /// follows the shapes. It makes up a third of the slides of most decks.
    idle: Edits,
    /// Whether some of its letters may run from the right to the left, or its lines down.
    backward: bool,
}

impl Slide {
    fn lengths(&self) -> [usize; 7] {
        let Self {
            current: _,
            edits,
            positions,
            shapes,
            count,
            hidden,
            pictures,
            blips: _,
            frames: _,
            idle,
            backward: _,
        } = self;
        [
            edits.len(),
            positions.len(),
            shapes.len(),
            *count,
            *hidden,
            *pictures,
            idle.len(),
        ]
    }

    fn undo(&mut self, [edits, positions, shapes, count, hidden, pictures, idle]: [usize; 7]) {
        self.edits.truncate(edits);
        self.positions.truncate(positions);
        self.shapes.truncate(shapes);
        self.count = count;
        self.hidden = hidden;
        self.pictures = pictures;
        self.idle.truncate(idle);
    }

    fn drop(&mut self, range: Range<usize>) {
        if !range.is_empty() {
            self.idle.push((range, String::new()));
        }
    }
}

/// A layout or a master without the shapes with words that it hides or that stand beside slides of this
/// `size`, or `None` when it has none. The shared reader takes the words of its other shapes, which stand
/// on every slide, and nothing else of it. `lost` is set when it hides something and cannot be read far
/// enough to tell what. Then nothing of it is left.
pub(super) fn visible(
    package: &mut Package<'_>,
    name: &str,
    xml: Option<&str>,
    size: Option<[f64; 2]>,
    lost: &mut bool,
) -> Option<String> {
    let hides = match xml {
        Some(xml) => {
            let hides = xml.contains("hidden");
            let size = size.filter(|size| scene::reaches_out(xml, *size));
            match (hides || size.is_some()).then(|| scan(xml)) {
                Some(Ok((found, _))) => {
                    let mut edits = found.edits;
                    edits.retain(|(range, _)| worded(&xml[range.clone()], false));
                    let aside = size.map(|size| scene::aside(xml, &found.shapes, size));
                    for own in aside.into_iter().flatten() {
                        if !edits.iter().any(|(range, _)| range.contains(&own.start)) {
                            edits.push((own, String::new()));
                        }
                    }
                    return (!edits.is_empty()).then(|| package::splice(xml, edits));
                }
                Some(Err(_)) if hides => conceals(xml.as_bytes()).unwrap_or(true),
                _ => false,
            }
        }
        None => conceals(package.by_name(name).ok()?).unwrap_or(true),
    };
    *lost |= hides;
    hides.then(|| EMPTY.to_owned())
}

/// Whether a piece of a tree of shapes holds a shape with words that is no placeholder, or any with words
/// if `placeholders` count too. The shared reader takes the words of such shapes from a layout or a
/// master, and nothing else of them: a placeholder there only prompts for the words of a slide.
fn worded(piece: &str, placeholders: bool) -> bool {
    let mut reader = Tags::new(piece, false);
    // For each open shape: whether it is a placeholder, and whether it has words.
    let mut shapes: Vec<(bool, bool)> = Vec::new();
    let mut text = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag)) | Ok(Event::Empty(tag)) => match tag.local_name().as_ref() {
                "sp" => shapes.push((false, false)),
                "ph" => shapes
                    .last_mut()
                    .into_iter()
                    .for_each(|shape| shape.0 = true),
                "t" => text = true,
                _ => {}
            },
            Ok(Event::Text(words)) if text && !words.trim().is_empty() => {
                shapes
                    .last_mut()
                    .into_iter()
                    .for_each(|shape| shape.1 = true);
            }
            Ok(Event::End(tag)) => match tag.local_name().as_ref() {
                "t" => text = false,
                "sp" if (shapes.pop())
                    .is_some_and(|(ph, words)| words && (placeholders || !ph)) =>
                {
                    return true;
                }
                _ => {}
            },
            Ok(Event::Eof) => return false,
            // What cannot be read could hold words.
            Err(_) => return true,
            Ok(_) => {}
        }
    }
}

/// The prefix of the break within a paragraph with which this markup begins, and its length.
fn soft_break(xml: &str) -> Option<(&str, usize)> {
    let tag = &xml[..xml.find('>')?];
    let name = tag.strip_prefix('<')?;
    let name = name
        .split(|c: char| c.is_ascii_whitespace() || c == '/')
        .next()?;
    let prefix = name
        .strip_suffix("br")
        .filter(|prefix| prefix.is_empty() || prefix.ends_with(':'))?;
    let end = match tag.ends_with('/') {
        true => tag.len() + 1,
        false => closed(xml, name)?,
    };
    Some((prefix, end))
}

/// Where the first element with this name ends. White space can stand behind the name (XML, 3.1).
fn closed(xml: &str, name: &str) -> Option<usize> {
    let close = format!("</{name}");
    let ends = memmem::find_iter(xml.as_bytes(), &close).map(|at| at + close.len());
    let mut ends = ends.filter_map(|at| {
        let rest = xml[at..].trim_ascii_start().strip_prefix('>')?;
        Some(xml.len() - rest.len())
    });
    ends.next()
}

/// The prefix of the paragraph with which this markup begins, and where its properties stand in it.
fn properties(xml: &str) -> Option<(&str, Range<usize>)> {
    let tag = &xml[..=xml.find('>')?];
    let prefix = tag.strip_prefix('<')?.strip_suffix("p>")?;
    let rest = xml[tag.len()..].trim_start();
    let start = xml.len() - rest.len();
    let name = format!("<{prefix}pPr");
    let own = rest.strip_prefix(&name);
    if !own
        .is_some_and(|own| own.starts_with(|c: char| c.is_ascii_whitespace() || "/>".contains(c)))
    {
        return Some((prefix, tag.len()..tag.len()));
    }
    let end = rest.find('>')? + 1;
    let end = match rest[..end].ends_with("/>") {
        true => end,
        false => {
            let close = format!("</{prefix}pPr>");
            rest.find(&close)? + close.len()
        }
    };
    Some((prefix, start..start + end))
}

/// Mark the lines of a heading within a text. What stands behind a break becomes a paragraph of its own if
/// it is the first line or the one below them, without a mark of a list.
fn entitle(xml: &str, head: &Head, edits: &mut Edits) {
    for (n, &at) in head.lines.iter().enumerate() {
        let own = &xml[at..];
        let (place, mark) = match (soft_break(own), properties(own)) {
            (Some((prefix, length)), _) if n == 0 => {
                let mark = slide_heads::mark(prefix, true);
                (0..length, format!("</{prefix}p><{prefix}p>{mark}"))
            }
            (None, Some((prefix, place))) => (place, slide_heads::mark(prefix, n == 0)),
            _ => continue,
        };
        edits.push((at + place.start..at + place.end, mark));
    }
    let below = head
        .below
        .and_then(|at| Some((at, soft_break(&xml[at..])?)));
    if let Some((at, (prefix, length))) = below {
        let next = format!("</{prefix}p><{prefix}p><{prefix}pPr><{prefix}buNone/></{prefix}pPr>");
        edits.push((at..at + length, next));
    }
}

/// The slide with its shapes in order, or `None` when nothing changes. The
/// shapes that it hides are added to `hidden` if the slide itself shows.
fn slide(
    xml: &str,
    hidden: &mut Concealed,
    stage: &mut Option<(&mut Scene<'_>, &mut Package<'_>)>,
) -> quick_xml::Result<Option<String>> {
    let (found, shows) = scan(xml)?;
    let Slide {
        mut edits,
        mut positions,
        mut shapes,
        mut count,
        hidden: mut concealed,
        mut pictures,
        mut idle,
        backward,
        ..
    } = found;
    let (mut order, mut title, mut heads) = (None, None, Vec::new());
    if let Some((scene, package)) = stage {
        let look: Look = scene.look(package, xml, &shapes, backward);
        (order, title, heads) = (look.order, look.title, look.heads);
        for at in look.filled {
            // The shared reader passes over a box without words, but not one that somebody described and
            // that has no place for words.
            edits.extend(shapes[at].body.clone().map(|body| (body, String::new())));
            let named = shapes[at].named.clone();
            let tag = &xml[named.clone()];
            let name = tag.find(|c: char| c.is_ascii_whitespace() || "/>".contains(c));
            if let (Some(name), false) = (name, tag.contains("descr=")) {
                let place = named.start + name;
                edits.push((place..place, " descr=\" \"".to_owned()));
            }
        }
        for at in look.unseen {
            let shape = &mut shapes[at];
            match shape.kind {
                Kind::Picture => pictures += 1,
                _ => concealed += 1,
            }
            edits.push((shape.span.clone(), String::new()));
            // Nothing of it counts from here on.
            shape.filled = false;
            shape.mark = None;
            shape.number = false;
        }
    }
    if shows {
        hidden.shapes += concealed;
        hidden.pictures += pictures;
    }
    // The reader takes one title per slide and drops the text of every other
    // title placeholder. Those become plain text in their place.
    let read = order.iter().flat_map(Order::values).flatten().copied();
    let first = title.map(|title| title.at);
    let first = first.or_else(|| read.chain(0..shapes.len()).find(|&at| shapes[at].titled()));
    let marked = title.map(|title| (title, shapes[title.at].titled()));
    if let Some((Title { at, cut }, titled)) = marked
        && let Some(mark) = shapes[at].become_holder(xml, "title")
    {
        // The lines below the title become a box of their own, which says of itself what the whole one says.
        let shape = &shapes[at];
        if let (Some((from, below)), Some(body)) = (cut, &shape.body) {
            let mut own: Edits = (edits.iter().chain(&positions))
                .filter(|(range, _)| shape.span.start <= range.start && range.end <= from)
                .cloned()
                .collect();
            if let (true, Some(mark)) = (titled, &shape.mark) {
                own.push((mark.clone(), String::new()));
            }
            package::sort(&mut own);
            let end = xml[..body.end].rfind("</").unwrap_or(body.end);
            let mut next = xml[end..shape.span.end].to_owned();
            package::piece(xml, &own, shape.span.start..from, &mut next);
            let mut place = below..below;
            if let Some((prefix, length)) = soft_break(&xml[below..body.end]) {
                // What stands behind a break has no mark of a list.
                next = format!(
                    "</{prefix}p>{next}<{prefix}p><{prefix}pPr><{prefix}buNone/></{prefix}pPr>"
                );
                place.end += length;
            }
            edits.push((place, next));
            count += 1;
        }
        if !titled {
            edits.push(mark);
        }
    }
    heads.iter().for_each(|head| entitle(xml, head, &mut edits));
    for (at, shape) in shapes.iter().enumerate() {
        let title = matches!(shape.holder, Some((Family::Title, _))) && Some(at) != first;
        if let Some(mark) = shape.mark.clone().filter(|_| title) {
            edits.push((mark, String::new()));
        }
    }
    // A text box that shows the number of its slide and nothing else is what a placeholder for that
    // number is.
    for shape in shapes.iter().filter(|shape| shape.number && !shape.words) {
        if shape.holder.is_none() {
            edits.extend(shape.become_holder(xml, "sldNum"));
        }
    }
    if count > 1 {
        edits.append(&mut positions);
    }
    edits.append(&mut idle);
    Ok(match order {
        Some(order) => Some(ordered(xml, edits, &shapes, &order)),
        None => (!edits.is_empty()).then(|| package::splice(xml, edits)),
    })
}

/// The slide with its shapes in this order, after the edits.
fn ordered(xml: &str, mut edits: Edits, shapes: &[Shape], order: &Order) -> String {
    package::sort(&mut edits);
    let mut out = String::with_capacity(xml.len());
    // What is still to be written, the next one last: a piece of the slide, with the shape that it is.
    let mut todo = vec![(None, 0..xml.len(), true)];
    while let Some((at, piece, whole)) = todo.pop() {
        let Some(members) = order.get(&at).filter(|_| whole) else {
            package::piece(xml, &edits, piece, &mut out);
            continue;
        };
        // The members were found in the order of the file. Between them stands what is not theirs.
        let mut places = members.clone();
        places.sort_unstable();
        let mut from = piece.start;
        let first = todo.len();
        for (&place, &member) in places.iter().zip(members) {
            let old = &shapes[place].span;
            todo.push((None, from..old.start, false));
            todo.push((Some(member), shapes[member].span.clone(), true));
            from = old.end;
        }
        todo.push((None, from..piece.end, false));
        todo[first..].reverse();
    }
    out
}

/// What a tree of shapes holds, with the edits that take out its hidden shapes, and whether the
/// slide itself shows.
pub(super) fn scan(xml: &str) -> quick_xml::Result<(Slide, bool)> {
    // The slide is read as a stream: a tree of a large part would take many
    // times its size.
    let mut reader = Tags::new(xml, true);
    let mut found = Slide::default();
    let mut open: Vec<Open> = Vec::new();
    let mut tree = None;
    let mut shows = true;
    let mut behind = None;
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event()?;
        let end = reader.buffer_position() as usize;
        match event {
            Event::Eof => break,
            // The shared reader takes the last one.
            Event::Start(ref tag) | Event::Empty(ref tag)
                if tree == Some(false) && tag.local_name().as_ref() == "spTree" =>
            {
                return Err(odd());
            }
            Event::Start(ref tag) | Event::Empty(ref tag) if tree.is_none() => {
                if tag.local_name().as_ref() == "sld" {
                    let show = tag.try_get_attribute("show").ok().flatten();
                    shows = !show.is_some_and(|a| matches!(a.value.as_ref(), "0" | "false"));
                }
                if tag.local_name().as_ref() == "spTree" {
                    tree = Some(matches!(event, Event::Start(_)));
                    if tree == Some(true) {
                        open.push(Open {
                            start,
                            role: Role::Other,
                        });
                    }
                }
            }
            // Transitions, animations and what programs add for themselves.
            Event::End(ref tag) if tree == Some(false) => match tag.local_name().as_ref() {
                "cSld" => behind = Some(end),
                "sld" => {
                    let behind = behind.take().map(|at| at..start);
                    let plain = |range: &Range<usize>| !xml[range.clone()].contains("blip");
                    (behind.filter(plain).into_iter()).for_each(|range| found.drop(range));
                }
                _ => {}
            },
            _ if tree != Some(true) || open.is_empty() => {}
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                // The shared table reader counts only start tags. An empty
                // DrawingML cell occupies its own column and may start a span.
                // Preserve its attributes and let hidden-shape removal discard
                // this edit along with the rest of the frame.
                if matches!(event, Event::Empty(_))
                    && tag.local_name().as_ref() == "tc"
                    && matches!(open.last().map(|node| &node.role), Some(Role::Row))
                {
                    let close = format!("></{}>", tag.name().as_ref());
                    found.edits.push((end - 2..end, close));
                }
                let role = begin(&mut found, &mut open, tag, start..end);
                open.push(Open { start, role });
                if matches!(event, Event::Empty(_)) {
                    close(&mut found, &mut open, end..end);
                }
            }
            Event::End(_) => {
                close(&mut found, &mut open, start..end);
                if open.is_empty() {
                    tree = Some(false);
                }
            }
            Event::Text(text) => {
                // The letters of Hebrew, Arabic and their relatives begin with one of ten bytes.
                found.backward |= text.bytes().any(|byte| (0xD6..=0xDF).contains(&byte));
                shown(&mut open, !text.trim().is_empty());
            }
            Event::CData(text) => shown(&mut open, !text.trim().is_empty()),
            Event::GeneralRef(name) => {
                let character = name.resolve_char_ref()?;
                shown(&mut open, character.is_none_or(|c| !c.is_whitespace()));
            }
            _ => {}
        }
    }
    // An unclosed tree is malformed.
    if tree.is_none() || !open.is_empty() {
        return Err(odd());
    }
    Ok((found, shows))
}

/// A slide without one whole tree of shapes.
fn odd() -> quick_xml::Error {
    quick_xml::errors::IllFormedError::MissingEndTag("spTree".into()).into()
}

/// Note what a new element of the shape tree is.
fn begin(
    found: &mut Slide,
    open: &mut [Open],
    tag: &BytesStart<'_>,
    Range { start, end }: Range<usize>,
) -> Role {
    let name = tag.local_name();
    let name = name.as_ref();
    let parent = open.len() - 1;
    let attribute = |key: &str| {
        let mut attributes = tag.attributes();
        attributes.with_checks(false);
        let found = attributes.flatten().find(|a| a.key.as_ref() == key)?;
        let value = quick_xml::escape::unescape(&found.value);
        Some(
            value
                .unwrap_or(std::borrow::Cow::Borrowed(&found.value))
                .into_owned(),
        )
    };
    let sp = found.current;
    let role = match name {
        "sp" | "pic" | "graphicFrame" | "grpSp" | "cxnSp" => {
            let undo = found.lengths();
            found.count += usize::from(matches!(name, "sp" | "pic" | "graphicFrame"));
            found.shapes.push(Shape {
                kind: match name {
                    "sp" => Kind::Text,
                    "grpSp" => Kind::Group,
                    "pic" => Kind::Picture,
                    "cxnSp" => Kind::Line,
                    _ => Kind::Other,
                },
                owner: sp,
                ..Shape::default()
            });
            found.current = Some(found.shapes.len() - 1);
            Role::Shape {
                hidden: None,
                parent_shape: sp,
                undo,
                blips: found.blips,
            }
        }
        _ if name.starts_with("nv") && matches!(open[parent].role, Role::Shape { .. }) => {
            Role::Names
        }
        "cNvPr" if matches!(open[parent].role, Role::Names) => {
            // The eye icon of the Selection Pane. A hidden shape is not on the slide.
            if let Some(Open {
                role: Role::Shape { hidden, .. },
                ..
            }) = open.get_mut(parent.wrapping_sub(1))
                && hidden.is_none()
            {
                let value = attribute("hidden");
                *hidden = Some(value.as_deref().is_some_and(crate::visibility::flagged));
                if let Some(shape) = sp.and_then(|at| found.shapes.get_mut(at)) {
                    shape.id = attribute("id").and_then(|id| id.trim().parse().ok());
                    shape.named = start..end;
                }
            }
            Role::Other
        }
        "blip" => {
            found.blips += 1;
            Role::Other
        }
        "xfrm" => {
            found.frames += 1;
            if let Role::Outline(_, frame @ None, _) = &mut open[parent].role {
                *frame = Some(start..start);
            }
            Role::Transform
        }
        "spPr" | "style" if matches!(open[parent].role, Role::Shape { .. }) => {
            let shape = sp.and_then(|at| found.shapes.get(at));
            match shape.map(|shape| shape.kind) {
                Some(Kind::Text | Kind::Line) if name == "style" => Role::Idle(found.blips),
                Some(Kind::Text | Kind::Line) => {
                    Role::Outline(end, None, [found.frames, found.blips])
                }
                _ => Role::Other,
            }
        }
        "tbl" if sp.is_some_and(|at| found.shapes[at].kind == Kind::Other) => Role::Table,
        "tr" if matches!(open[parent].role, Role::Table) => Role::Row,
        "txBody" => Role::Body(matches!(open[parent].role, Role::Shape { .. })),
        "bodyPr" => {
            found.backward |= tag.attributes_raw().contains(UPRIGHT);
            Role::Other
        }
        "pPr" => {
            found.backward |= from_right(tag.attributes_raw());
            Role::Other
        }
        "p" if matches!(open[parent].role, Role::Body(_)) => Role::Paragraph,
        "r" if matches!(open[parent].role, Role::Paragraph) => Role::Run,
        "br" if matches!(open[parent].role, Role::Paragraph) => Role::Look(end, false, found.blips),
        "rPr" if matches!(open[parent].role, Role::Run) => Role::Look(end, false, found.blips),
        "endParaRPr" if matches!(open[parent].role, Role::Paragraph) => Role::Idle(found.blips),
        "tcPr" => Role::Idle(found.blips),
        "hlinkClick" => {
            if let Role::Look(_, more, _) = &mut open[parent].role {
                *more = true;
            }
            Role::Other
        }
        "latin" => {
            // The shared reader refuses a slide with a font that it cannot read.
            if let Role::Look(_, more, _) = &mut open[parent].role {
                let font = tag.try_get_attribute("typeface");
                let reads = font.is_ok_and(|font| font.is_none_or(|f| !f.value.contains('&')));
                *more |= !reads;
            }
            Role::Other
        }
        "nvPr" if matches!(open[parent].role, Role::Names) => {
            if let Some(shape) = sp.and_then(|at| found.shapes.get_mut(at)) {
                shape.plain = Some(start..end);
            }
            Role::Other
        }
        "ph" => {
            let family = Family::of(attribute("type").as_deref());
            if let Some(shape) = sp.and_then(|at| found.shapes.get_mut(at)) {
                shape.plain = None;
                let number = attribute("idx").and_then(|number| number.trim().parse().ok());
                shape.holder = Some((family, number));
            }
            Role::Holder
        }

        "fld" if attribute("type").as_deref() == Some("slidenum") => Role::Number,
        "t" => Role::Text(false),
        _ => Role::Other,
    };
    // The frame that a shape sets itself: the first `xfrm` of its first `spPr`. That of a table or
    // chart stands in the shape itself.
    if let Some(index) = sp {
        let owner = found.shapes[index].owner;
        let ground = owner.is_some_and(|owner| found.shapes[owner].painted[0] == Some(true));
        let shape = &mut found.shapes[index];
        let frame = &mut shape.frame;
        let at = open[parent].start;
        let direct = matches!(open[parent].role, Role::Shape { .. });
        let number = |key: &str| {
            let value = attribute(key)?;
            // The format limits a coordinate to far less than this.
            value.parse().ok().map(|n: i32| i64::from(n))
        };
        if name.ends_with("Fill") {
            let of = [frame.properties, frame.line].map(|start| start == Some(at));
            if let Some(part) = of.into_iter().position(|own| own) {
                shape.painted[part] = Some(match name {
                    "noFill" => false,
                    "grpFill" => ground,
                    _ => true,
                });
            }
        }
        match name {
            "spPr" | "grpSpPr" if direct && frame.properties.is_none() => {
                frame.properties = Some(start);
            }
            "xfrm" if (direct || frame.properties == Some(at)) && frame.transform.is_none() => {
                frame.transform = Some(start);
                let flag = |key: &str| attribute(key).as_deref().and_then(truth) == Some(true);
                shape.turn = (number("rot").unwrap_or(0), flag("flipH"), flag("flipV"));
            }
            "ln" if frame.properties == Some(at) => frame.line = Some(start),
            "fillRef" => shape.styled[0] = attribute("idx").as_deref() != Some("0"),
            "lnRef" => shape.styled[1] = attribute("idx").as_deref() != Some("0"),
            "tbl" => shape.table = true,
            "off" if frame.transform == Some(at) && frame.corner.is_none() => {
                frame.corner = Some(number("x").zip(number("y")).map(|(x, y)| [x, y]));
            }
            "ext" if frame.transform == Some(at) && frame.size.is_none() => {
                frame.size = Some(number("cx").zip(number("cy")).map(|(x, y)| [x, y]));
            }
            "chOff" if frame.transform == Some(at) => {
                frame.inner[0] = number("x").zip(number("y")).map(|(x, y)| [x, y]);
            }
            "chExt" if frame.transform == Some(at) => {
                frame.inner[1] = number("cx").zip(number("cy")).map(|(x, y)| [x, y]);
            }
            "solidFill" if frame.properties == Some(at) => shape.cover = Cover::Colour,
            "blipFill" if direct || frame.properties == Some(at) => frame.fill = Some(start),
            "stretch" if frame.fill == Some(at) => frame.stretched = true,
            "tile" if frame.fill == Some(at) => frame.shifted = true,
            "blip" if frame.fill == Some(at) => {
                let mut attributes = tag.attributes().flatten();
                let link = attributes.find(|a| a.key.local_name().as_ref() == "embed");
                shape.cover = link.map_or(Cover::Nothing, |a| Cover::Picture(a.value.into()));
            }
            "prstGeom" if frame.properties == Some(at) => {
                shape.square = Some(attribute("prst").as_deref() == Some("rect"));
            }
            "custGeom" if frame.properties == Some(at) => shape.square = Some(false),
            // A picture that is smaller than its frame.
            "srcRect" | "fillRect" => {
                if name == "srcRect" && frame.fill == Some(at) {
                    frame.shifted |= frame.source != 0;
                    frame.source = start;
                } else {
                    frame.shifted |= tag.attributes().next().is_some();
                }
                let within = |key: &str| {
                    let side = number(key).unwrap_or(0);
                    if name == "srcRect" {
                        side < 0
                    } else {
                        side > 0
                    }
                };
                shape.clear |= ["l", "t", "r", "b"].into_iter().any(within);
            }
            "clrChange" | "softEdge" => shape.clear = true,
            _ if name.starts_with("alpha") => shape.clear = true,
            _ => {}
        }
        if let (Some(Some([x, y])), Some(Some([width, height]))) = (frame.corner, frame.size) {
            shape.place = Some([x, y, width, height]);
        }
        if let [Some([x, y]), Some([width, height])] = frame.inner {
            shape.inner = Some([x, y, width, height]);
        }
    }
    role
}

/// The end of the innermost open element, with the place of its closing tag.
fn close(found: &mut Slide, open: &mut Vec<Open>, tag: Range<usize>) {
    let Some(Open { start, role }) = open.pop() else {
        return;
    };
    let end = tag.end;
    // Restore the surrounding shape on pop. Searching all open XML
    // elements twice per tag is quadratic for deep non-shape markup.
    if let Role::Shape { parent_shape, .. } = role {
        if let Some(shape) = found.current.and_then(|at| found.shapes.get_mut(at)) {
            shape.span = start..end;
        }
        found.current = parent_shape;
    }
    match role {
        Role::Shape {
            hidden: Some(true),
            undo,
            blips,
            ..
        } => {
            found.undo(undo);
            match found.blips > blips {
                true => found.pictures += 1,
                false => found.hidden += 1,
            }
            found.edits.push((start..end, String::new()));
        }
        Role::Transform => {
            found.positions.push((start..end, String::new()));
            if let Some(Role::Outline(_, Some(frame), _)) = open.last_mut().map(|o| &mut o.role)
                && frame.start == start
            {
                frame.end = end;
            }
        }
        Role::Idle(blips) if found.blips == blips => found.drop(start..end),
        Role::Look(from, false, blips) if found.blips == blips => found.drop(from..tag.start),
        // A picture that fills a box can be all that a slide shows.
        Role::Outline(from, frame, [frames, blips]) if found.blips == blips => {
            let frame = frame.unwrap_or(tag.start..tag.start);
            // The shared reader takes the last frame, also one further inside.
            if found.frames - frames == usize::from(!frame.is_empty()) {
                found.drop(from..frame.start);
                found.drop(frame.end..tag.start);
            }
        }
        Role::Body(own) => {
            if let Some(shape) = found.current.and_then(|at| found.shapes.get_mut(at))
                && own
            {
                shape.body = Some(start..end);
            }
        }
        // A group or picture suspends the outer shape just as a nested text shape does.
        Role::Holder | Role::Text(true) => {
            let number = matches!(
                open.last(),
                Some(Open {
                    role: Role::Number,
                    ..
                })
            );
            if let Some(shape) = found.current.and_then(|at| found.shapes.get_mut(at))
                && shape.kind == Kind::Text
            {
                match role {
                    Role::Holder => shape.mark = Some(start..end),
                    _ => {
                        shape.filled = true;
                        shape.number |= number;
                        shape.words |= !number;
                    }
                }
            }
        }
        _ => {}
    }
}

/// Text that shows in the innermost element, if it is a text run.
fn shown(open: &mut [Open], visible: bool) {
    if let Some(Open {
        role: Role::Text(filled),
        ..
    }) = open.last_mut()
    {
        *filled |= visible;
    }
}

#[cfg(test)]
mod tests {
    use super::super::joined::View;
    use super::*;
    use std::io::{Cursor, Write};
    use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

    #[test]
    fn only_hidden_shapes_with_words_of_their_own_matter_on_a_layout() {
        let shape = |ph: &str, text: &str| {
            format!(
                "<p:sp><p:nvSpPr><p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"
            )
        };
        assert!(worded(&shape("", "Confidential"), false));
        let prompt = shape("<p:ph type=\"body\"/>", "Click to edit");
        assert!(!worded(&prompt, false) && worded(&prompt, true));
        assert!(!worded(&shape("", " "), true));
        assert!(!worded("<p:pic><p:nvPicPr/></p:pic>", true));
        let group = format!(
            "<p:grpSp>{}{}</p:grpSp>",
            shape("<p:ph/>", "Prompt"),
            shape("", "Words")
        );
        assert!(worded(&group, false));
    }

    #[test]
    fn long_slides_come_first_and_the_order_of_the_deck_still_counts() {
        let names: Vec<_> = (1..=9)
            .map(|n| format!("ppt/slides/slide{n}.xml"))
            .collect();
        let shape = "<p:sp><p:txBody><a:p><a:r><a:t>Words</a:t></a:r></a:p></p:txBody></p:sp>";
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (at, name) in names.iter().enumerate() {
            // Each slide is longer than the one before, and says in no clear way whether it shows.
            let shapes = shape.repeat(200 * at);
            zip.start_file(&name[..], SimpleFileOptions::default())
                .unwrap();
            write!(
                zip,
                "<p:sld show=\"{at}?\"><p:cSld><p:spTree>{shapes}</p:spTree></p:cSld></p:sld>"
            )
            .unwrap();
        }
        let file = zip.finish().unwrap().into_inner();
        let told = |file: &[u8]| {
            let mut package = Package::new(ZipArchive::new(View::from(file)).unwrap());
            let (mut skipped, mut hidden) = (Vec::new(), Concealed::default());
            let mut media = crate::media_files::Inventory::default();
            let limits = doctwill_core::Limits::default();
            let done = arrange(&mut package, &mut skipped, &mut hidden, &mut media, &limits);
            done.map(|_| skipped).map_err(|error| error.to_string())
        };
        let said = |name| format!("Left out {name}: it does not say clearly whether it shows.");
        assert_eq!(told(&file), Ok(names.iter().map(said).collect()));

        // Two slides are shorter than the directory says. The first of them is the shorter one.
        let mut wrong = file.clone();
        for name in [&names[2], &names[7]] {
            let at = memmem::rfind(&file, name.as_bytes()).unwrap() - 46;
            assert!(file[at..].starts_with(b"PK\x01\x02"));
            let size = at + 24..at + 28;
            let more = u32::from_le_bytes(file[size.clone()].try_into().unwrap()) + 1;
            wrong[size].copy_from_slice(&more.to_le_bytes());
        }
        let error = told(&wrong).unwrap_err();
        assert!(error.contains("slide3.xml"), "{error}");
    }

    #[test]
    fn nested_pictures_do_not_supply_a_title_and_the_outer_shape_resumes() {
        let first = r#"<sp><ph type="title"/><pic><t>caption</t></pic></sp>"#;
        let next = r#"<sp><ph type="title"/><grpSp/><t>章</t></sp>"#;
        let last = r#"<sp><ph type="title"/><t>Details</t></sp>"#;
        let xml = format!("<spTree>{first}{next}{last}</spTree>");
        let changed = slide(&xml, &mut Concealed::default(), &mut None);
        let changed = changed.unwrap().unwrap();
        assert_eq!(
            changed,
            format!(
                "<spTree><sp><pic><t>caption</t></pic></sp>{next}<sp><t>Details</t></sp></spTree>"
            )
        );
    }

    #[test]
    fn a_whole_slide_shows_its_end_at_the_front() {
        const TAG: &str = "<!--</sld>-->";
        let slide = |words: &str| format!("<p:sld><p:cSld>{words}</p:cSld></p:sld>");
        let head = "<?xml version=\"1.0\"?>\n";
        let body = slide("合計");
        assert_eq!(ended(body.clone()), format!("{TAG}{body}"));
        let front = head.trim_end();
        let shown = format!("{front}{TAG}\n{body}");
        assert_eq!(ended(format!("{head}{body}")), shown);
        for other in [
            body.replace("</p:sld>", ""),
            format!("{body}\n"),
            format!("\u{feff}{body}"),
            format!(" {head}{body}"),
            // The end of a longer one is all that is searched.
            slide(&"x".repeat(64 << 10)),
        ] {
            assert_eq!(ended(other.clone()), other);
        }
        // The front is searched as long as all of it is the end.
        let room = (64 << 10) - TAG.len() - slide("").len();
        assert!(ended(slide(&"x".repeat(room))).starts_with(TAG));
        assert!(!ended(slide(&"x".repeat(room + 1))).starts_with(TAG));
    }

    #[test]
    fn what_nobody_reads_is_cut_and_the_rest_stays() {
        let cut = |xml: &str| {
            let changed = slide(xml, &mut Concealed::default(), &mut None).unwrap();
            changed.unwrap_or_else(|| xml.to_owned())
        };
        let fill = r#"<a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill>"#;
        let place = r#"<a:xfrm rot="9"><a:off x="1" y="2"/><a:ext cx="3" cy="4"/></a:xfrm>"#;
        let picture = r#"<a:blipFill><a:blip r:embed="i"/></a:blipFill>"#;
        let deck = |sp: &str, body: &str, after: &str| {
            format!(
                "<p:sld><p:cSld><p:spTree>{sp}<p:txBody><a:bodyPr/>{body}</p:txBody></p:sp></p:spTree></p:cSld>{after}</p:sld>"
            )
        };
        let shape = |more: &str| format!("<p:sp><p:spPr>{more}</p:spPr>");
        let run =
            |more: &str| format!(r#"<a:p><a:r><a:rPr b="1">{more}</a:rPr><a:t>W</a:t></a:r>"#);
        // The last frame of a shape counts, and it stays.
        let sp = shape(&format!("{fill}{place}{fill}")).replace("</p:spPr>", "</p:spPr><p:style/>");
        let body = format!("{}<a:endParaRPr>{fill}</a:endParaRPr></a:p>", run(fill));
        assert_eq!(
            cut(&deck(&sp, &body, "<p:timing><p:tnLst/></p:timing>")),
            deck(&shape(place), &format!("{}</a:p>", run("")), "")
        );
        // Links, a font that the shared reader cannot read, pictures and a second frame stay.
        let link = format!(r#"{fill}<a:hlinkClick r:id="i"/>"#);
        let font = format!(r#"{fill}<a:latin typeface="&none;"/>"#);
        for look in [&link, &font, picture] {
            let xml = deck(&shape(place), &format!("{}</a:p>", run(look)), "");
            assert_eq!(cut(&xml), xml);
        }
        for more in [
            picture.to_owned(),
            format!("{place}<a:sp3d>{place}</a:sp3d>"),
        ] {
            let xml = deck(
                &shape(&more),
                "",
                &format!("<p:extLst>{picture}</p:extLst>"),
            );
            assert_eq!(cut(&xml), xml);
        }
    }

    #[test]
    fn deep_formatting_leaves_the_surrounding_shape_intact() {
        let before = "<format>".repeat(20_000);
        let after = "</format>".repeat(20_000);
        let title = r#"<ph type="title"/>"#;
        let xml = format!("<spTree><sp>{title}{before}<t>Résumé</t>{after}</sp></spTree>");
        let changed = slide(&xml, &mut Concealed::default(), &mut None);
        assert!(changed.unwrap().is_none());
    }

    #[test]
    fn a_flag_that_hides_is_found_wherever_it_stands() {
        let wide = |text: &str| -> Vec<u8> {
            let units = text.encode_utf16();
            units.flat_map(u16::to_be_bytes).collect()
        };
        for flag in [
            r#"<a hidden="1">"#,
            "<a b='2' hidden\n=\n'true'>",
            r#"<a hidden="maybe">"#,
            r#"<a hidden="">"#,
            r#"<a hidden="1"#,
            "<a hidden",
            r#"<p:sld show="0">"#,
            r#"<p:sld show="-1">"#,
        ] {
            let last = flag.ends_with("hidden");
            assert_eq!(conceals(flag.as_bytes()).unwrap(), !last, "{flag}");
            assert_eq!(conceals(&wide(flag)[..]).unwrap(), !last, "{flag}");
        }
        for flag in [
            r#"<a hidden="0" show="1">"#,
            r#"<a hidden = " FALSE " show='on'>"#,
            // Other attributes, and text.
            r#"<a showMasterSp="0" x:hidden="1" unhidden="1" hiddenBy="2" noshow="0">"#,
            "<a>hidden show 1 = 0</a>",
            "",
        ] {
            assert!(!conceals(flag.as_bytes()).unwrap(), "{flag}");
            assert!(!conceals(&wide(flag)[..]).unwrap(), "{flag}");
        }
        // Wherever the reader stops in between.
        let size = BufReader::new(&b""[..]).capacity();
        for at in size - 2 * NEAR..size + 2 {
            let hides = format!("{}<a hidden = '1'>{}", "=".repeat(at), "x".repeat(size));
            assert!(conceals(hides.as_bytes()).unwrap(), "{at}");
            let shows = hides.replace('1', "0");
            assert!(!conceals(shows.as_bytes()).unwrap(), "{at}");
        }
    }
}
