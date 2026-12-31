//! HTML as Markdown blocks. Tables leave the converter as numbered slots and
//! come back through the shared grid renderer.
use super::{
    Node, Plan, citations, elements,
    lifted::{self, Lifted},
    lists,
    unseen::{self, Unseen},
    xhtml,
};
use crate::services::Session;
use doctwill_core::{
    Builder, Error, Format, Kind, Limits, Result, Source, invalid,
    marks::{Place, markdown, opens},
    plain::unescape,
    scripts,
};
use htmd::{
    Element, HtmlToMarkdown,
    element_handler::{HandlerResult, Handlers},
    node::Node as Dom,
};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

/// Cells still allowed, and the tables met so far.
type Tables = (usize, Vec<Option<Result<Plan>>>);
/// Pictures written into a page as `data:` addresses: their Base64 data,
/// and the number of pictures it shows from other addresses.
type Written = Arc<Mutex<Pictures>>;
/// What a page writes at the place of each of its pictures.
type Said = Arc<Mutex<Vec<String>>>;

#[derive(Default)]
struct Pictures {
    images: Vec<InlineImage>,
    linked: usize,
    /// Finish the surrounding link, emphasis or heading before inserting
    /// the separate paragraphs with its picture readings.
    defer: bool,
    /// The caller gets the pictures and nobody reads them: a sign stands in the line of each.
    signs: Option<Signs>,
}

struct InlineImage {
    data: String,
    alternative: Option<String>,
    /// It has a place of its own in the text. Any other one has its sign in the line, or none.
    slot: bool,
}

/// How a picture gets its sign while the page is converted.
#[derive(Clone)]
struct Signs {
    limits: Limits,
    /// Also the small ones.
    all: bool,
    /// Whether the caller gets the pictures, and not only gives what is read in them.
    shown: bool,
    readings: Option<Arc<HashMap<String, crate::Answer>>>,
}

/// What stands in the text for a picture of a page.
enum Shown {
    Sign(String),
    /// A place of its own for the text that the caller gives.
    Slot,
    Nothing,
}

impl Signs {
    fn of(&self, base64: &str) -> Shown {
        let bytes = crate::media::unpacked(base64);
        let named = bytes.and_then(|b| crate::handed::named(&b, &self.limits, self.all));
        let known = |id: &String| self.readings.as_ref().is_some_and(|r| r.contains_key(id));
        match named {
            Some((id, _)) if known(&id) => Shown::Slot,
            Some((id, true)) if self.shown => Shown::Sign(id),
            _ => Shown::Nothing,
        }
    }
}

/// The Base64 data of a `data:` address of a picture. Nothing else is
/// taken: a page is never a reason to download anything.
fn written(src: &str) -> Option<String> {
    let src = src.trim();
    let (head, data) = src.split_once(',')?;
    let head = head.to_ascii_lowercase();
    (head.starts_with("data:image/") && head.ends_with(";base64")).then(|| data.to_owned())
}

/// Use an inline lazy source only when no normal source is set. Do not
/// fetch a URL or choose between multiple responsive alternatives.
fn picture_source(image: &Node) -> Option<String> {
    if image.tag() == "video" {
        return image.attr("poster");
    }
    // Image submit controls display only src. Neither a form's submitted
    // value nor a responsive candidate is the label of its button.
    if image.tag() == "input" {
        return image.attr("src");
    }
    let src = image
        .attr("src")
        .filter(|s| !s.trim().is_empty())
        .or_else(|| image.attr("data-src"));
    src.or_else(|| {
        let set = image.attr("srcset")?;
        let mut parts = set.split_whitespace();
        let data = parts.next()?;
        if parts
            .next()
            .is_some_and(|scale| !scale.ends_with(['w', 'x']))
            || parts.next().is_some()
            || data.matches(',').count() != 1
        {
            return None;
        }
        Some(data.to_owned())
    })
}

/// With OCR, a picture written into the page gets a numbered slot, between
/// two U+0001, where it stands, to be read there. Any other picture is shown
/// as without OCR, and counted when it comes from another address.
fn slot(found: &Written, handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let src = picture_source(&Node::Html(el.node.clone()));
    let data = src.as_deref().and_then(written);
    let Ok(mut found) = found.lock() else {
        return elements::image(handlers, el);
    };
    let Some(data) = data else {
        let shown = elements::image(handlers, el);
        // A part of the same message is read where it stands.
        let part = src.as_deref().is_some_and(|a| {
            a.trim()
                .get(..4)
                .is_some_and(|s| s.eq_ignore_ascii_case("cid:"))
        });
        if shown.is_some() && src.is_some_and(|a| !a.trim().is_empty()) && !part {
            found.linked += 1;
        }
        return shown;
    };
    // A picture that the page keeps out of view, itself or by an element
    // that holds it, is shown as without OCR and not read: the rule that
    // hides text decides. So is the picture of a formula beside its MathML.
    if super::Node::Html(el.node.clone()).copy() {
        return elements::image(handlers, el);
    }
    if unseen::within(el.node) {
        return elements::image(handlers, el);
    }
    // A decoration is on the page too, so it is read. Only its
    // alternative text stays out, as without OCR.
    let alternative = if elements::announced(el) {
        elements::attribute(el.node, "alt").or_else(|| elements::attribute(el.node, "title"))
    } else {
        None
    };
    if let Some(signs) = &found.signs {
        let shown = match el.context.literal {
            true => Shown::Nothing,
            false => signs.of(&data),
        };
        let words = elements::label(alternative.as_deref().unwrap_or_default());
        let slot = matches!(shown, Shown::Slot);
        found.images.push(InlineImage {
            data,
            alternative,
            slot,
        });
        return match shown {
            Shown::Sign(id) => Some(format!("![{words}]({id}.png)").into()),
            Shown::Slot => Some(marker(found.images.len() - 1).into()),
            Shown::Nothing => elements::image(handlers, el),
        };
    }
    found.images.push(InlineImage {
        data,
        alternative,
        slot: true,
    });
    if found.defer {
        return Some(" ".into());
    }
    Some(marker(found.images.len() - 1).into())
}

fn marker(index: usize) -> String {
    format!("\n\n\u{1}{index}\u{1}\n\n")
}

/// The outermost wrapper owns the picture slots. Its regular handler
/// still chooses all Markdown punctuation and escapes the URL and title.
fn wrapper(found: &Written, handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    if matches!(el.tag, "p" | "div")
        && elements::attribute(el.node, "role").as_deref() != Some("heading")
    {
        return handlers.fallback(el);
    }
    // Moving a reading across a nested list can put two bullets together
    // and move the picture below the entire sublist.
    if el.tag == "li"
        && el
            .node
            .children()
            .iter()
            .any(|n| matches!(n.tag_name(), Some("ul" | "ol")))
    {
        return handlers.fallback(el);
    }
    let (start, nested) = {
        let mut pictures = found.lock().ok()?;
        let nested = pictures.defer;
        pictures.defer = true;
        (pictures.images.len(), nested)
    };
    let result = if el.tag == "a" {
        let mut body = handlers.walk_children_content(el.node, el.context);
        if body.trim().is_empty() {
            // Let the picture name an otherwise empty link. Once used as
            // the label, its alternative need not follow a failed reading.
            let mut pictures = found.lock().ok()?;
            for image in &mut pictures.images[start..] {
                if let Some(label) = image.alternative.take() {
                    if body.trim().is_empty() {
                        body.clear();
                    } else {
                        body.push(' ');
                    }
                    body.push_str(&markdown(&label, Place::Inside));
                }
            }
        }
        elements::linked(el, body)
    } else {
        handlers.fallback(el)
    };
    if nested {
        return result;
    }
    let mut pictures = found.lock().ok()?;
    pictures.defer = false;
    if pictures.images.len() == start {
        return result;
    }
    let mut result = result.unwrap_or_else(|| "".into());
    for i in start..pictures.images.len() {
        result.content.push_str(&marker(i));
    }
    Some(result)
}

/// Grid cells use their plain text, bypassing the HTML image handler.
/// Write image references into their cells. OCR passages still follow the table.
fn cell_pictures(node: &Node, found: &Written, slots: &mut String, cell: &mut String) {
    if node.tag() == "table" {
        return;
    }
    if node.hidden() || node.copy() {
        let lit = node.lit();
        return lit
            .iter()
            .for_each(|part| cell_pictures(part, found, slots, cell));
    }
    if let Node::Html(element) = node
        && elements::picture(element)
        && let Some(data) = picture_source(node).as_deref().and_then(written)
        && let Ok(mut pictures) = found.lock()
    {
        let shown = pictures.signs.as_ref().map(|signs| signs.of(&data));
        let slot = matches!(shown, None | Some(Shown::Slot));
        if let Some(Shown::Sign(id)) = shown {
            if !cell.is_empty() {
                cell.push(' ');
            }
            cell.push_str(&format!("![]({id}.png)"));
        } else if slot && !pictures.defer {
            slots.push_str(&marker(pictures.images.len()));
        }
        pictures.images.push(InlineImage {
            data,
            alternative: None,
            slot,
        });
    }
    for child in node.children() {
        cell_pictures(&child, found, slots, cell);
    }
}

/// The readers of pages that no document needs at the moment. To make one takes as long as to read a
/// short page.
static IDLE: Mutex<Vec<Kit>> = Mutex::new(Vec::new());

/// More threads than that rarely read pages at the same time.
const MOST_IDLE: usize = 8;

/// Reads the pages of one document: the document itself, or every HTML value inside of one. It keeps
/// nothing of a page, and what it needs goes on to the next document.
pub(super) struct Reader(Option<Kit>);

#[cfg(test)]
thread_local! {
    static CONVERSIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Reader {
    pub(super) fn new(limits: Limits) -> Self {
        let kit = IDLE.try_lock().ok().and_then(|mut idle| {
            let at = idle.iter().rposition(|kit| kit.limits == limits)?;
            Some(idle.swap_remove(at))
        });
        Self(Some(kit.unwrap_or_else(|| Kit::build(limits, None))))
    }

    /// With OCR: the pictures written into the page are read where they stand.
    pub(super) fn reading(limits: Limits) -> Self {
        Self(Some(Kit::build(limits, Some(Written::default()))))
    }

    /// For a caller who gets the pictures: each of them has its sign in the text.
    fn signing(signs: Signs) -> Self {
        let limits = signs.limits;
        let written = Pictures {
            signs: Some(signs),
            ..Pictures::default()
        };
        let written = Arc::new(Mutex::new(written));
        Self(Some(Kit::build(limits, Some(written))))
    }

    /// Convert one document or fragment. `left` is the number of table cells
    /// the whole document may still hold.
    pub(super) fn read(
        &self,
        text: &str,
        limits: Limits,
        left: &mut usize,
        links: Option<&mut citations::Html>,
    ) -> Result<Page> {
        let kit = self.0.as_ref().ok_or_else(|| invalid("pages"))?;
        kit.read(text, limits, left, links)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let Some(kit) = self.0.take().filter(|kit| kit.written.is_none()) else {
            return;
        };
        // A page that stopped at a limit leaves its tables. After a panic nothing is sure.
        match kit.tables.lock() {
            Ok(mut tables) if !std::thread::panicking() => *tables = (0, Vec::new()),
            _ => return,
        }
        if let Ok(mut idle) = IDLE.try_lock() {
            if idle.len() == MOST_IDLE {
                idle.remove(0);
            }
            idle.push(kit);
        }
    }
}

/// A converter with the places where it leaves what it finds.
struct Kit {
    converter: HtmlToMarkdown,
    limits: Limits,
    tables: Arc<Mutex<Tables>>,
    /// The pictures shown in the page being converted, and what stands for each of them.
    pictures: Arc<AtomicUsize>,
    said: Said,
    /// With OCR, the pictures written into the page.
    written: Option<Written>,
}

impl Kit {
    fn build(limits: Limits, written: Option<Written>) -> Self {
        let tables = Arc::new(Mutex::new((0, Vec::new())));
        let pictures = Arc::new(AtomicUsize::new(0));
        let said = Said::default();
        let converter = converter(limits, &tables, (&pictures, &said), &written, &[], &[]);
        Self {
            converter,
            limits,
            tables,
            pictures,
            said,
            written,
        }
    }

    fn read(
        &self,
        text: &str,
        limits: Limits,
        left: &mut usize,
        mut links: Option<&mut citations::Html>,
    ) -> Result<Page> {
        let (text, changes) = super::shallow::prepare(text);
        let text = match changes.buttons {
            true => elements::parted(text),
            false => text,
        };
        #[cfg(test)]
        CONVERSIONS.set(CONVERSIONS.get() + 1);
        let tree = self.converter.html_to_tree(&text)?;
        // What nothing on the page can show is left out of all that reads it.
        let mut unseen = Unseen::find(&tree.root(), changes.styled.then_some(&*text));
        let _page = unseen.enter();
        let mut lifted = Lifted::find(&tree.root(), &text);
        let _lifts = lifted.enter();
        walk(tree.root(), |node| match &mut links {
            Some(links) => links.visit(node, limits.max_blocks),
            None => Ok(()),
        })?;
        let head = tree.root().find(|n| n.tag_name() == Some("head"));
        let stated = head.as_ref().map(stated).unwrap_or_default();
        let title = head
            .and_then(|head| head.find(|n| n.tag_name() == Some("title")))
            .map(|node| Node::Html(node).value(&mut vec![]))
            .transpose()?
            .unwrap_or_default()
            .replace('\n', " ");
        self.lock()?.0 = *left;
        self.pictures.store(0, Ordering::Relaxed);
        self.said()?.clear();
        let skipping;
        let converter = if unseen.tags.is_empty() && lifted.tags.is_empty() {
            &self.converter
        } else {
            skipping = converter(
                self.limits,
                &self.tables,
                (&self.pictures, &self.said),
                &self.written,
                &lifted.tags,
                &unseen.tags,
            );
            &skipping
        };
        let text = converter.convert(&tree)?;
        let mut text = scripts::tagged(&text).into_owned();
        if changes.beside {
            text = elements::joined(text);
        }
        // A hint where a word may break is not part of the word.
        if text.contains('\u{ad}') {
            text = text.replace('\u{ad}', "");
        }
        let (rest, tables) = std::mem::take(&mut *self.lock()?);
        *left = rest;
        let pictures = match &self.written {
            Some(found) => std::mem::take(&mut *found.lock().map_err(|_| invalid("pictures"))?),
            None => Pictures::default(),
        };
        Ok(Page {
            changes,
            title,
            stated,
            text,
            tables,
            pictures: self.pictures.load(Ordering::Relaxed),
            said: std::mem::take(&mut *self.said()?),
            written: pictures.images,
            linked: pictures.linked,
            unseen: std::mem::take(&mut unseen.counts),
            loading: unseen.loading,
        })
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Tables>> {
        self.tables
            .lock()
            .map_err(|_| invalid("invalid table collector"))
    }

    fn said(&self) -> Result<std::sync::MutexGuard<'_, Vec<String>>> {
        let said = self.said.lock();
        said.map_err(|_| invalid("invalid picture collector"))
    }
}

/// Visits each node of a page, and keeps recursive readers away from excessively deep documents.
pub(super) fn walk<'a>(root: Dom<'a>, mut visit: impl FnMut(&Dom<'a>) -> Result<()>) -> Result<()> {
    let (mut node, mut depth) = (root, 0);
    loop {
        visit(&node)?;
        if let Some(child) = node.first_child() {
            if depth >= 160 {
                return Err(Error::Limit("markup_depth", 160));
            }
            depth += 1;
            node = child;
            continue;
        }
        // Leave each element whose content is done.
        loop {
            if let Some(next) = node.next_sibling() {
                node = next;
                break;
            }
            if depth == 0 {
                return Ok(());
            }
            depth -= 1;
            node = node
                .parent()
                .ok_or_else(|| invalid("invalid HTML parent"))?;
        }
    }
}

/// The names of a `meta` element that say what the documents of other formats say about themselves,
/// from HTML, Open Graph and Dublin Core. The first name of a property that a page uses counts.
const STATED: [(&str, &str); 13] = [
    ("description", "description"),
    ("og:description", "description"),
    ("dc.description", "description"),
    ("author", "author"),
    ("dc.creator", "author"),
    ("keywords", "keywords"),
    ("article:published_time", "created"),
    ("dcterms.created", "created"),
    ("dc.date", "created"),
    ("date", "created"),
    ("article:modified_time", "modified"),
    ("dcterms.modified", "modified"),
    ("og:updated_time", "modified"),
];

/// What the head of a page says about it, apart from its title.
fn stated(head: &htmd::node::Node) -> Vec<(&'static str, String)> {
    let mut found: [Option<String>; STATED.len()] = Default::default();
    let mut next = head.first_child();
    while let Some(node) = next {
        next = node.next_sibling();
        if node.tag_name() != Some("meta") {
            continue;
        }
        let Some(name) = node.attr("name").or_else(|| node.attr("property")) else {
            continue;
        };
        let at = STATED
            .iter()
            .position(|(known, _)| name.trim().eq_ignore_ascii_case(known));
        if let Some(value) = at.map(|at| &mut found[at]).filter(|value| value.is_none()) {
            *value = node
                .attr("content")
                .filter(|text| !text.trim().is_empty())
                .map(|t| t.to_string());
        }
    }
    let known = STATED.iter().zip(found);
    known
        .filter_map(|(&(_, key), value)| Some((key, value?)))
        .collect()
}

/// Bound one figure while its table or picture still has a slot. The normal handlers
/// keep the text, emphasis and visibility of its caption. A group of several objects
/// or further prose gives no unambiguous pair.
fn figure(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let mut result = handlers.fallback(el)?;
    if !result.content.contains(['\0', '\u{1}']) {
        return Some(result);
    }
    let nodes = el.node.children();
    let mut tags = nodes.iter().filter(|node| node.tag_name().is_some());
    let (Some(first), Some(last), None) = (tags.next(), tags.next(), tags.next()) else {
        return Some(result);
    };
    // A link, paragraph or other wrapper can hold the object itself. The blocks
    // written below still have to be exactly one table or one picture reading.
    let (side, caption) = match (first.tag_name(), last.tag_name()) {
        (Some("figcaption"), Some("figcaption")) => return Some(result),
        (Some("figcaption"), _) => ("above", Node::Html(first)),
        (_, Some("figcaption")) => ("below", Node::Html(last)),
        _ => return Some(result),
    };
    // An empty caption must not annex a note from inside the wrapper.
    if !caption.hidden()
        && caption
            .value(&mut Vec::new())
            .is_ok_and(|s| !s.trim().is_empty())
        && !nodes
            .iter()
            .any(|node| node.text().is_some_and(|s| !s.trim().is_empty()))
    {
        result.content = format!("\0{side}\0{}\0end\0", result.content);
    }
    Some(result)
}

/// A figure's only other block must be the caption. Give it the same element as its
/// table or picture, just as for the caption written inside a table.
fn caption(out: &mut Builder, first: usize, above: bool) {
    let end = out.doc.blocks.len();
    if end < first + 2 {
        return;
    }
    let (title, shown) = if above {
        (first, first + 1..end)
    } else {
        (end - 1, first..end - 1)
    };
    if out.doc.blocks[title].kind != Kind::Text {
        return;
    }
    let blocks = &out.doc.blocks[shown.clone()];
    let picture = blocks[0].reading.is_some()
        && blocks
            .iter()
            .all(|block| block.reading == blocks[0].reading);
    let table = out.doc.tables.last().is_some_and(|t| {
        t.start_block == shown.start && t.end_block == shown.end && t.parent_cell.is_none()
    });
    if picture || table {
        out.doc.blocks[title].source = blocks[0].source.clone();
        out.doc.blocks[title].kind = Kind::Caption;
    }
}

/// The converter of a reader, which raises and lowers the text of elements of the tags `lifted`, and
/// passes over those of the tags `skipped` that nothing on the page being read can show.
fn converter(
    limits: Limits,
    tables: &Arc<Mutex<Tables>>,
    (pictures, said): (&Arc<AtomicUsize>, &Said),
    written: &Option<Written>,
    lifted: &[&'static str],
    skipped: &[String],
) -> HtmlToMarkdown {
    let store = tables.clone();
    let shown = pictures.clone();
    let said = said.clone();
    let found = written.clone();
    let in_table = written.clone();
    let mut builder = elements::register(HtmlToMarkdown::builder())
        // Nothing here runs scripts, so the text for that case applies.
        .scripting_enabled(false)
        .add_handler(vec!["figure"], figure)
        .add_handler(
            vec!["img", "input", "video"],
            move |handlers: &dyn Handlers, el: &Element| {
                if !elements::picture(el.node) || el.tag == "video" && found.is_none() {
                    return handlers.fallback(el);
                }
                let picture = match &found {
                    Some(found) => slot(found, handlers, el),
                    None => elements::image(handlers, el),
                };
                // With OCR a slot stands at the place of a picture, and no words.
                let slots = |found: &Written| found.lock().is_ok_and(|found| found.signs.is_none());
                if !found.as_ref().is_some_and(slots)
                    && let (Some(picture), Ok(mut said)) = (&picture, said.lock())
                {
                    said.push(picture.content.trim().to_owned());
                }
                if picture.is_some() {
                    shown.fetch_add(1, Ordering::Relaxed);
                }
                if el.tag == "video" {
                    // Keep the existing fallback text and links after the poster.
                    let mut body = handlers.fallback(el)?;
                    if let Some(picture) = picture {
                        body.content.insert_str(0, &picture.content);
                    }
                    return Some(body);
                }
                picture
            },
        )
        .add_handler(
            // The elements that hold the copy of a formula for the eye.
            vec!["span", "nobr"],
            |handlers: &dyn Handlers, el: &Element| {
                if Node::Html(el.node.clone()).copy() {
                    None
                } else if let Some(label) = lists::inline_label(el.node) {
                    Some(label.into())
                } else {
                    handlers.fallback(el)
                }
            },
        )
        .add_handler(
            vec!["table"],
            move |handlers: &dyn Handlers, el: &Element| {
                let node = Node::Html(el.node.clone());
                if node.hidden() {
                    return None;
                }
                if elements::arranges(&node) {
                    return Some(elements::arranged(handlers, el.node).into());
                }
                let mut state: std::sync::MutexGuard<Tables> =
                    store.lock().expect("per-document table collector");
                let mut pictures = String::new();
                let plan = match &in_table {
                    Some(found) => Plan::lay(
                        &node,
                        &mut state.0,
                        limits,
                        0,
                        &mut |cell, value| cell_pictures(cell, found, &mut pictures, value),
                        &mut |cell, _, (row, around)| {
                            (*row < super::Header::LOOKS).then(|| cell.look(around))?
                        },
                    ),
                    None => Plan::build(&node, &mut state.0, limits, 0),
                };
                let index = state.1.len();
                state.1.push(Some(plan));
                // HTML5 replaces or drops raw NUL and its character reference.
                let mut slots = format!("\n\n\0{index}\0\n\n");
                slots.push_str(&pictures);
                Some(slots.into())
            },
        );
    let apart = |found: &Written| found.lock().is_ok_and(|found| found.signs.is_none());
    if let Some(found) = written.clone().filter(apart) {
        builder = builder.add_handler(
            vec![
                "a", "em", "strong", "i", "b", "s", "del", "strike", "h1", "h2", "h3", "h4", "h5",
                "h6", "li", "dt", "p", "div", "sub", "sup", "q", "rt",
            ],
            move |handlers: &dyn Handlers, el: &Element| wrapper(&found, handlers, el),
        );
    }
    if !lifted.is_empty() {
        builder = builder.add_handler(lifted.to_vec(), elements::lift);
    }
    if !skipped.is_empty() {
        // What nothing on the page can show is passed over, whatever its tag.
        builder = builder.add_handler(
            skipped.iter().map(String::as_str).collect(),
            |handlers: &dyn Handlers, el: &Element| {
                if !Node::Html(el.node.clone()).hidden() {
                    return handlers.fallback(el);
                }
                // Only what shows itself again in it is read.
                let shown: String = unseen::islands(el.node)
                    .iter()
                    .filter_map(|island| handlers.handle(island, el.context))
                    .map(|part| part.content)
                    .collect();
                if shown.is_empty() {
                    None
                } else {
                    Some(shown.into())
                }
            },
        );
    }
    builder.build()
}

/// The end of the warning for the hidden parts of the pages of a document.
const UNSEEN: &str = " of the page that nothing on it shows.";
/// The warning for a page that shows none of its words until a script runs.
pub(super) const LOADING: &str =
    "The page hides all its text until a script shows it; it was read whole.";

/// The number of parts in the warning for hidden parts.
fn unseen_count(warning: &str) -> Option<usize> {
    let words = warning.strip_prefix("Left out ")?;
    words.split(' ').next()?.parse().ok()
}

/// Report hidden content once, including pictures held in other MIME parts.
pub(super) fn note_hidden(out: &mut Builder, counts: &[(&'static str, usize)]) {
    let mut parts: usize = counts.iter().map(|(_, count)| count).sum();
    if parts == 0 {
        return;
    }
    for &(kind, count) in counts {
        crate::visibility::left_out(out, kind, count);
    }
    let warnings = &mut out.doc.warnings;
    let before = warnings.iter().position(|w| {
        w.starts_with("Left out ") && w.ends_with(UNSEEN) && unseen_count(w).is_some()
    });
    if let Some(at) = before {
        parts = parts.saturating_add(unseen_count(&warnings[at]).unwrap_or(0));
        warnings.remove(at);
    }
    out.warn(left_out(parts));
}

/// The warning for so many hidden parts.
pub(super) fn left_out(parts: usize) -> String {
    let plural = if parts == 1 { "" } else { "s" };
    format!("Left out {parts} hidden part{plural}{UNSEEN}")
}

/// Markdown with a numbered slot, between two NUL characters, for each table.
pub(super) struct Page {
    changes: super::shallow::Changes,
    title: String,
    /// What else its head says about it
    stated: Vec<(&'static str, String)>,
    text: String,
    tables: Vec<Option<Result<Plan>>>,
    pictures: usize,
    /// Without OCR, what the page writes at the place of each picture.
    said: Vec<String>,
    /// With OCR, the pictures written into the page, by slot, and the
    /// number of pictures it shows from other addresses.
    written: Vec<InlineImage>,
    linked: usize,
    /// What the page leaves out because nothing on it can show it, by kind, and whether it hides
    /// all of its words until a script shows them.
    unseen: Vec<(&'static str, usize)>,
    loading: bool,
}

/// What a page shows to a reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shows {
    Words,
    /// Pictures without words, and nothing else.
    Pictures,
    /// Pictures, and nothing but what somebody wrote about them, which shows on no page.
    Described,
    Nothing,
}

impl Page {
    /// Whether the page has words, or only pictures without words of their
    /// own. Such a picture is written `![](address)`, as signs in the text of
    /// a page are escaped; a table counts as words.
    pub(crate) fn shows(&self) -> Shows {
        if self.text.contains('\0') {
            return Shows::Words;
        }
        let mut rest = String::new();
        let mut text = self.text.as_str();
        while let Some(at) = text.find("![](") {
            let Some(end) = text[at..].find(')') else {
                break;
            };
            rest.push_str(&text[..at]);
            text = &text[at + end + 1..];
        }
        rest.push_str(text);
        match (crate::without_text::silent(&rest), self.pictures > 0) {
            (false, true)
                if crate::without_text::described(std::iter::once(&*self.text), &self.said) =>
            {
                Shows::Described
            }
            (false, _) => Shows::Words,
            (true, true) => Shows::Pictures,
            (true, false) => Shows::Nothing,
        }
    }

    /// Count what the page leaves out because nothing on it can show it, and say so once.
    /// One warning says it for all pages of a document.
    pub(super) fn note_unseen(&self, out: &mut Builder) {
        for notice in self.changes.notices() {
            out.warn(notice);
        }
        if self.loading {
            if !out.doc.warnings.iter().any(|w| w == LOADING) {
                out.warn(LOADING.into());
            }
            return;
        }
        note_hidden(out, &self.unseen);
    }

    /// The whole content, if it is a single line.
    pub(super) fn line(&self) -> Option<Cow<'_, str>> {
        let text = self.text.trim();
        (!text.contains(['\0', '\n'])).then(|| plain(text))
    }

    pub(super) fn write(self, out: &mut Builder) -> Result<()> {
        self.write_reading(out, None)
    }

    /// Write the page; with OCR, read its pictures where they stand.
    pub(super) fn write_reading(
        mut self,
        out: &mut Builder,
        mut session: Option<&mut Session>,
    ) -> Result<()> {
        if let Some(session) = session.as_deref_mut() {
            session.linked(self.linked);
        }
        let text = std::mem::take(&mut self.text);
        let mut pieces = text.split('\0');
        let mut figure = None;
        while let Some(part) = pieces.next() {
            // Picture slots exist only when OCR reads; then U+0001 is nothing else.
            let shown: Vec<&str> = match session {
                Some(_) => part.split('\u{1}').collect(),
                None => vec![part],
            };
            for (n, part) in shown.into_iter().enumerate() {
                if n % 2 == 1 {
                    let image = part
                        .parse::<usize>()
                        .ok()
                        .and_then(|i| self.written.get(i))
                        .ok_or_else(|| invalid("invalid HTML picture slot"))?;
                    if let Some(session) = session.as_deref_mut() {
                        let source = Source::Element {
                            element: out.doc.blocks.len() + 1,
                        };
                        let mut pictures = crate::media::Pictures {
                            session,
                            parts: &mut |name: &str| {
                                Err(format!("the picture {name} is not in the file"))
                            },
                        };
                        let index = out.doc.readings.len();
                        pictures.session.handed.words = image.alternative.clone();
                        pictures.inline(out, &image.data, source.clone())?;
                        let said = pictures.session.handed.words.take().is_none();
                        // An alternative belongs to the page. Preserve it
                        // if the picture produced no reading of its own. One
                        // placeholder often stands for many pictures: what
                        // counts for a repeat is what the first one gave.
                        let readings = &out.doc.readings;
                        let read = pictures.session.ocr()
                            && readings[index..].iter().any(|r| {
                                let first = r.same_as.and_then(|i| readings.get(i)).unwrap_or(r);
                                matches!(first.status, doctwill_core::ReadStatus::Read)
                            });
                        if let Some(alt) = &image.alternative
                            && !read
                            && !said
                        {
                            out.prose(alt, Kind::Text, source, None)?;
                        }
                    }
                    continue;
                }
                let part = beside(part);
                if !part.is_empty() {
                    if !out.doc.content.is_empty() {
                        out.append("\n\n")?
                    }
                    prose(out, part)?;
                }
            }
            if let Some(slot) = pieces.next() {
                match slot {
                    "above" | "below" => {
                        figure = Some((out.doc.blocks.len(), slot == "above"));
                        continue;
                    }
                    "end" => {
                        if let Some((first, above)) = figure.take() {
                            caption(out, first, above);
                        }
                        continue;
                    }
                    _ => {}
                }
                let i = slot.parse::<usize>().map_err(invalid)?;
                let table = self
                    .tables
                    .get_mut(i)
                    .and_then(Option::take)
                    .ok_or_else(|| invalid("invalid HTML table slot"))??;
                table.emit(out, None)?;
            }
        }
        Ok(())
    }
}

/// Text beside a table, without the quote marks and bullets around the table
/// itself: a grid always starts at the left edge.
fn beside(mut part: &str) -> &str {
    let bare = |line: &str| line[marks(line)..].trim().is_empty();
    while let Some((first, rest)) = part.split_once('\n')
        && bare(first)
    {
        part = rest;
    }
    while let Some((rest, last)) = part.rsplit_once('\n')
        && bare(last)
    {
        part = rest;
    }
    if bare(part) { "" } else { part }
}

/// Length of the next sign that only nests a line: a space, a quote mark, a
/// bullet, a number or the colon of a definition.
fn sign(text: &str) -> usize {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if text.starts_with([' ', '>']) {
        1
    } else if text.starts_with(": ") {
        2
    } else if text.starts_with("*   ") {
        4
    } else if digits > 0 && text[digits..].starts_with(". ") {
        digits + 2
    } else {
        0
    }
}

/// Length of all signs that nest a line.
pub(super) fn marks(line: &str) -> usize {
    let mut at = 0;
    loop {
        match sign(&line[at..]) {
            0 => return at,
            length => at += length,
        }
    }
}

/// Spaces at the start of a line that no list around it accounts for, such as
/// the rest of a list that a table has ended. `nests` holds the columns where
/// the text of the open list entries begins.
fn stray(line: &str, nests: &mut Vec<usize>) -> usize {
    let spaces = |text: &str| text.len() - text.trim_start_matches(' ').len();
    let indent = spaces(line);
    nests.retain(|column| *column <= indent);
    let stray = indent - nests.last().copied().unwrap_or(0);
    let mut at = indent;
    loop {
        match sign(&line[at..]) {
            0 => return stray,
            1 => at += 1,
            length => {
                at += length;
                at += spaces(&line[at..]);
                nests.push(at - stray);
            }
        }
    }
}

/// Length of the signs that make a line a heading.
pub(super) fn hashes(line: &str) -> usize {
    let count = line.bytes().take_while(|c| *c == b'#').count();
    if (1..=6).contains(&count) && line[count..].starts_with(' ') {
        count + 1
    } else {
        0
    }
}

/// Length of the code span at the start of the text.
fn span(text: &str) -> Option<usize> {
    let ticks = text.bytes().take_while(|c| *c == b'`').count();
    let mut at = ticks;
    while let Some(next) = text[at..].find('`') {
        at += next;
        let run = text[at..].bytes().take_while(|c| *c == b'`').count();
        at += run;
        if run == ticks {
            return Some(at);
        }
    }
    None
}

/// Whether the text after an ampersand makes it a character reference.
fn reference(text: &str) -> bool {
    let name = text.bytes().take(33).position(|c| c == b';');
    name.is_some_and(|end| {
        let name = text[..end].strip_prefix('#').unwrap_or(&text[..end]);
        !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric())
    })
}

/// Signs next to each other that could begin or end emphasis or code.
struct Run {
    at: usize,
    end: usize,
    sign: char,
    escaped: bool,
    opens: bool,
    closes: bool,
    keep: bool,
}

/// Drop the escapes a paragraph can do without, so that `AT\&T`, `snake\_case`
/// and `\[1\]` read and search as their page shows them. An escape stays where
/// its sign would begin a block or tag, pair up with another one or make a
/// link.
pub(super) fn plain(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let mut drops: Vec<usize> = vec![];
    let mut runs: Vec<Run> = vec![];
    // Brackets that are open: where each stands, whether it begins a line and whether it is one of the
    // page. The others begin a link or a picture.
    let mut brackets: Vec<(usize, bool, bool)> = vec![];
    // False once no code span or no link ends in the rest of the text.
    let (mut spans, mut links) = (true, true);
    // The marks that are open here, and whether one was at the start of the line. An item of a list
    // would end them.
    let (mut look, mut marked) = (0, false);
    let mut last = None;
    let (mut line, mut start) = (0, marks(text));
    let mut at = start;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let length = match c {
            '\n' => {
                line = at + 1;
                start = line + marks(&rest[1..]);
                marked = look != 0;
                Some(start - at)
            }
            '`' if spans => {
                let length = span(rest);
                spans = length.is_some();
                length
            }
            ']' if links && rest[1..].starts_with('(') => {
                let length = rest.find(')').map(|end| end + 1);
                links = length.is_some();
                if links {
                    // A bracket of the page that stays open inside of a link needs its backslash.
                    while brackets.pop().is_some_and(|(_, _, typed)| typed) {}
                }
                length
            }
            _ => None,
        };
        if let Some(length) = length {
            at += length;
            last = Some(c);
            continue;
        }
        let escaped = c == '\\' && rest[1..].starts_with(|c: char| c.is_ascii_punctuation());
        let width = 1 + usize::from(escaped);
        let sign = if escaped {
            char::from(rest.as_bytes()[1])
        } else {
            c
        };
        let first = at == start;
        let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
        if matches!(sign, '*' | '_' | '~' | '`') {
            let mut end = at + width;
            while text[end..].starts_with(&rest[..width]) {
                end += width;
            }
            if !escaped && sign != '`' {
                look ^= end - at;
            }
            let next = text[end..].chars().next();
            // The rules of CommonMark for signs beside words and punctuation.
            let point = |c: Option<char>| !space(c) && !c.is_some_and(char::is_alphanumeric);
            let left = !space(next) && (!point(next) || space(last) || point(last));
            let right = !space(last) && (!point(last) || space(next) || point(next));
            let word = sign == '_';
            runs.push(Run {
                at,
                end,
                sign,
                escaped,
                opens: sign == '`' || left && (!word || !right || point(last)),
                closes: sign == '`' || right && (!word || !left || point(next)),
                // A bullet, a line across the page or the start of a listing.
                keep: first
                    && (space(next) && sign != '~' && sign != '`'
                        || end - at > 2 * width && !matches!(sign, '*' | '_')),
            });
            last = Some(sign);
            at = end;
            continue;
        }
        match sign {
            '[' if !escaped => brackets.push((at, first, false)),
            ']' if !escaped => {
                brackets.pop_if(|(_, _, typed)| !*typed);
            }
            _ => {}
        }
        if escaped {
            let after = &rest[2..];
            let next = after.chars().next();
            let keep = match sign {
                '\\' => next.is_none_or(|c| c == '\n' || c.is_ascii_punctuation()),
                '&' => reference(after),
                '[' => {
                    brackets.push((at, first, true));
                    true
                }
                ']' => match brackets.pop() {
                    // It would end the link around it.
                    Some(link @ (_, _, false)) => {
                        brackets.push(link);
                        true
                    }
                    Some((_, first, _))
                        if matches!(next, Some('(' | '[')) || first && next == Some(':') =>
                    {
                        true
                    }
                    opened => {
                        drops.extend(opened.map(|(at, ..)| at));
                        false
                    }
                },
                // Typed lists read as lists, but no list begins with a year or a date.
                '.' | ')' if (1..10).contains(&(at - start)) => {
                    let number = text[start..at].bytes().all(|b| b.is_ascii_digit());
                    let inside = !text[line..start].trim_matches([' ', '>']).is_empty();
                    let words = text[start..].split('\n').next().filter(|_| number);
                    let words = words.and_then(unescape);
                    words.is_some_and(|words| opens(&words, inside || marked))
                }
                '$' | '.' | ')' => false,
                // A minus sign begins none either.
                '-' => {
                    let words = after.trim_start_matches(' ');
                    first && (marked || !words.starts_with(char::is_alphabetic))
                }
                '+' | '>' => first,
                '=' => {
                    first
                        && after
                            .lines()
                            .next()
                            .is_none_or(|l| l.trim_matches('=').is_empty())
                }
                '#' => {
                    first
                        || after.trim_start_matches('#').starts_with('\n')
                        || after.trim_matches('#').is_empty()
                }
                _ => true,
            };
            if !keep {
                drops.push(at);
            }
        }
        last = Some(sign);
        at += width.max(sign.len_utf8());
    }
    let open = brackets.into_iter().filter(|(_, _, typed)| *typed);
    drops.extend(open.map(|(at, ..)| at));
    for sign in ['*', '_', '~', '`'] {
        let mut open = false;
        for run in runs.iter_mut().filter(|run| run.sign == sign) {
            run.keep |= open && run.closes;
            open |= run.opens;
        }
        let mut close = false;
        for run in runs.iter_mut().rev().filter(|run| run.sign == sign) {
            run.keep |= close && run.opens;
            close |= run.closes;
        }
    }
    for run in runs.iter().filter(|run| run.escaped && !run.keep) {
        drops.extend((run.at..run.end).step_by(2));
    }
    drops.sort_unstable();
    let mut result = String::with_capacity(text.len());
    let mut from = 0;
    for drop in drops {
        result.push_str(&text[from..drop]);
        from = drop + 1;
    }
    result.push_str(&text[from..]);
    Cow::Owned(result)
}

/// Write Markdown with one block for each line.
fn prose(out: &mut Builder, text: &str) -> Result<()> {
    let mut nests = vec![];
    // The signs that close the listing around a line, and its indentation.
    let (mut fence, mut shift) = ("", 0);
    let mut gap = true;
    let mut rest = text;
    while !rest.is_empty() {
        let next = |from: usize| rest[from..].find('\n').map_or(rest.len(), |i| from + i + 1);
        let mut end = next(0);
        let value = rest[..end].trim_end_matches('\n');
        let body = value[marks(value)..].trim_end();
        let ticks = body.bytes().take_while(|c| *c == b'`').count();
        if !fence.is_empty() || ticks > 2 && !body[ticks..].contains('`') {
            if fence.is_empty() {
                fence = &body[..ticks];
                shift = stray(value, &mut nests);
            } else if body == fence {
                fence = "";
            }
            let blank = value.trim_start_matches(' ').len();
            write(
                out,
                &value[shift.min(value.len() - blank)..],
                Kind::Code,
                None,
            )?;
            out.append(&rest[value.len()..end])?;
            gap = false;
            rest = &rest[end..];
            continue;
        }
        // A paragraph goes on after a line break.
        while rest[..end].ends_with("  \n") && end < rest.len() {
            end = next(end);
        }
        let part = plain(&rest[..end]);
        let mut lines = part.split('\n').enumerate().peekable();
        while let Some((i, line)) = lines.next() {
            let (signs, words) = line.split_at(marks(line));
            let words = words.trim();
            let signs = if signs.trim().is_empty() && words.is_empty() {
                ""
            } else {
                &signs[stray(line, &mut nests)..]
            };
            let level = if signs.is_empty() { hashes(words) } else { 0 };
            let value = if words.is_empty() {
                signs.trim_end().to_owned()
            } else if level > 0 && i > 0 {
                // Only a line of its own is a heading.
                format!("\\{words}")
            } else {
                format!("{signs}{words}")
            };
            if !value.is_empty() {
                match u8::try_from(level) {
                    Ok(level @ 2..) if i == 0 => {
                        write(out, &value, Kind::Heading, Some(level - 1))?;
                    }
                    _ => write(out, &value, Kind::Text, None)?,
                }
            }
            let Some((_, below)) = lines.peek() else {
                break;
            };
            if !value.is_empty() {
                let below = below[marks(below)..].trim();
                let more = line.ends_with("  ") && !words.is_empty() && !below.is_empty();
                out.append(if more { "  \n" } else { "\n" })?;
            } else if !gap {
                out.append("\n")?;
            }
            gap = value.is_empty();
        }
        rest = &rest[end..];
    }
    Ok(())
}

/// Write one line. Signs that only nest an empty line are no block.
fn write(out: &mut Builder, value: &str, kind: Kind, level: Option<u8>) -> Result<()> {
    // Pages fill gaps with spaces that must not break. Here nothing breaks.
    let value = value.replace('\u{a0}', " ");
    if value.trim_matches([' ', '>']).is_empty() {
        return out.append(&value);
    }
    let start = out.start_block()?;
    out.append(&value)?;
    let source = Source::Element {
        element: out.doc.blocks.len() + 1,
    };
    out.finish_block(start, kind, source, level)?;
    if kind != Kind::Code {
        out.escaped();
    }
    Ok(())
}

/// The text of a page as HTML, also if it is XHTML.
fn markup(text: &str) -> Cow<'_, str> {
    if text.trim_start().starts_with("<?xml") || text.contains(xhtml::NAMESPACE) {
        xhtml::rewrite(text, &[]).map_or(Cow::Borrowed(text), Cow::Owned)
    } else {
        Cow::Borrowed(text)
    }
}

/// Whether a table of a page can tell by the places of its values what they are, by its tags alone:
/// two rows of several cells, and a row of three or a merged cell. Most tables in mails only place
/// the parts of the page.
fn may_place(page: &str) -> bool {
    // For each open table: its rows of several cells, the cells of the last row, a wide row or merge
    let (mut open, mut at) = (Vec::<(usize, usize, bool)>::new(), 0);
    while let Some(found) = page[at..].find('<') {
        at += found + 1;
        let tag = &page[at..];
        if tag.starts_with("!--") {
            at += tag.find("-->").unwrap_or(tag.len());
            continue;
        }
        let tag = tag[..tag.find('<').unwrap_or(tag.len())].to_ascii_lowercase();
        let name = tag.split(|c: char| !c.is_ascii_alphabetic() && c != '/');
        match (
            name.map(|n| n.trim_end_matches('/')).next(),
            open.last_mut(),
        ) {
            (Some("table"), _) => open.push((0, 0, false)),
            (Some("/table"), _) => drop(open.pop()),
            (Some("tr"), Some((_, cells, _))) => *cells = 0,
            (Some("td" | "th"), Some((rows, cells, wide))) => {
                let tag = tag.split('>').next();
                *cells += 1;
                *rows += usize::from(*cells == 2);
                *wide |= *cells > 2 || tag.is_some_and(|tag| tag.contains("span"));
                if *wide && *rows > 1 {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// What an HTML part of a message says.
struct Told {
    words: HashSet<String>,
    /// Whether a table in it tells by the places of its values what they are.
    table: bool,
    /// The numbers with a raised or lowered one right behind them, as a text without the difference
    /// has them: `103` for `10³`.
    joined: HashSet<String>,
}

/// Compares the HTML versions of a message with the plain ones. A version can hold others, so each
/// part is read once.
pub(super) struct Versions {
    limits: Limits,
    /// So many cells can the tables of all parts still have.
    left: usize,
    reader: Option<Reader>,
    places: HashMap<usize, bool>,
    told: HashMap<usize, Option<Told>>,
    /// Keep at most one prepared page until this message's alternatives have been chosen.
    prepared: Option<(usize, Page)>,
}

impl Versions {
    pub(super) fn new(limits: Limits) -> Self {
        Self {
            limits,
            left: limits.max_cells,
            reader: None,
            places: HashMap::new(),
            told: HashMap::new(),
            prepared: None,
        }
    }

    pub(super) fn into_prepared(self) -> Option<(usize, Page)> {
        self.prepared
    }

    /// Whether the HTML version, these numbered parts, says more than the plain one, `said`: a table in
    /// it tells by the places of its values what they are, or it raises a figure that the plain one
    /// joins to the number before it, and few words are missing. In plain text the cells of a table are
    /// just words one after the other. Gives the number of words that are missing.
    pub(super) fn tell_more(&mut self, pages: &[(usize, &str)], said: &str) -> Option<usize> {
        let mut may = false;
        for &(id, page) in pages {
            let more = || may_place(page) || lifted::may(page);
            may |= *self.places.entry(id).or_insert_with(more);
        }
        if !may {
            return None;
        }
        for &(id, page) in pages {
            if !self.told.contains_key(&id) {
                let told = self.read(id, page);
                self.told.insert(id, told);
            }
        }
        let told = pages.iter().map(|(id, _)| self.told.get(id)?.as_ref());
        let told = told.collect::<Option<Vec<_>>>()?;
        let found: HashSet<&String> = told.iter().flat_map(|told| &told.words).collect();
        let mut wanted = HashSet::new();
        // Addresses, which an HTML version keeps in its links
        for part in said.split_whitespace().filter(|p| !p.contains("://")) {
            words(part, &mut wanted);
        }
        let missing = wanted.iter().filter(|word| !found.contains(word)).count();
        let few = missing * 10 <= wanted.len() || wanted.len() * 2 <= found.len();
        let mut numbers = said.split_whitespace().map(number);
        let joins = numbers.any(|number| told.iter().any(|told| told.joined.contains(number)));
        (few && (joins || told.iter().any(|told| told.table))).then_some(missing)
    }

    fn read(&mut self, id: usize, page: &str) -> Option<Told> {
        let reader = (self.reader).get_or_insert_with(|| Reader::new(self.limits));
        let text = markup(page);
        let page = reader.read(&text, self.limits, &mut self.left, None).ok()?;
        let mut told = Told {
            words: HashSet::new(),
            table: false,
            joined: HashSet::new(),
        };
        told.add(&scripts::untagged(&page.text));
        for plan in page.tables.iter().flatten() {
            let plan = plan.as_ref().ok()?;
            told.table |= plan.places();
            plan.texts(&mut |text| told.add(text));
        }
        // A page with local references needs another walk to collect its anchors.
        if (told.table || !told.joined.is_empty()) && !text.contains('#') {
            self.prepared = Some((id, page));
        }
        Some(told)
    }
}

impl Told {
    /// Add a text of the page, with marks around its raised and lowered parts.
    fn add(&mut self, text: &str) {
        words(text, &mut self.words);
        if !scripts::marked(text) {
            return;
        }
        let figure = |c: char| c.is_ascii_digit();
        for word in scripts::words(text).filter(|word| scripts::marked(word)) {
            let raised = scripts::parts(word).zip(scripts::parts(word).skip(1));
            let joined = raised.into_iter().any(|((_, before), (script, part))| {
                let part = part.trim_start_matches(['+', '-', '−', '–']);
                script.is_some() && before.ends_with(figure) && part.starts_with(figure)
            });
            // What the plain version has for it is no word that is missing here.
            let bare = scripts::bare(word);
            words(&bare, &mut self.words);
            if joined {
                self.joined.insert(number(&bare).to_owned());
            }
        }
    }
}

/// A word without the signs around it, such as brackets, stars and the end of a sentence.
fn number(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

/// Collects the words of a text in small letters, and each sign of a script without spaces.
fn words(text: &str, found: &mut HashSet<String>) {
    let mut word = String::new();
    for c in text.chars().chain([' ']) {
        if c.is_alphanumeric() && c < '\u{2e80}' {
            word.extend(c.to_lowercase());
            continue;
        }
        if !word.is_empty() {
            found.insert(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() {
            found.insert(c.into());
        }
    }
}

pub(crate) fn html(out: &mut Builder, text: &str) -> Result<Shows> {
    html_reading(out, None, text)
}

/// Gives the pictures that are written into a page to the caller. Their signs stand in the text already.
fn give(out: &mut Builder, session: &mut Session, written: Vec<InlineImage>) -> Result<()> {
    let element = out.doc.blocks.len().max(1);
    for image in written {
        session.handed.words = image.alternative;
        session.handed.aside = Some(Vec::new());
        let mut pictures = crate::media::Pictures {
            session,
            parts: &mut |name: &str| Err(format!("the picture {name} is not in the file")),
        };
        pictures.inline(out, &image.data, Source::Element { element })?;
        session.handed.words = None;
        session.handed.aside = None;
    }
    Ok(())
}

/// HTML; with OCR, the pictures written into it as `data:` addresses are
/// read where they stand. A picture that is only linked is never fetched.
pub(crate) fn html_reading(
    out: &mut Builder,
    session: Option<&mut Session>,
    text: &str,
) -> Result<Shows> {
    let mut text = markup(text);
    let mut session = session.filter(|s| s.media());
    if session.is_some() && text.contains('\u{1}') {
        // U+0001 marks the place of a picture here; a page never shows it.
        text = Cow::Owned(text.replace('\u{1}', ""));
    }
    let mut left = out.limits.max_cells;
    let mut links = text.contains('#').then(citations::Html::default);
    let signs = session.as_ref().filter(|session| !session.ocr());
    let signs = signs.map(|session| Signs {
        limits: out.limits,
        all: session.wants_all(),
        shown: session.options.extract_images,
        readings: session.services.readings.clone(),
    });
    let signing = signs.is_some();
    let reader = match (&session, signs) {
        (_, Some(signs)) => Reader::signing(signs),
        (Some(_), None) => Reader::reading(out.limits),
        (None, None) => Reader::new(out.limits),
    };
    let mut page = reader.read(&text, out.limits, &mut left, links.as_mut())?;
    page.note_unseen(out);
    // The subject of a message stands above a title inside of it.
    let mail = out.doc.metadata.format == Format::Eml;
    if !page.title.is_empty() && !mail {
        out.field("title", page.title.as_str());
    }
    if !mail {
        let stated = page
            .stated
            .iter()
            .map(|(key, value)| (*key, value.as_str()));
        crate::properties::publish(
            out,
            [("title", page.title.as_str())].into_iter().chain(stated),
        );
    }
    let shows = page.shows();
    // A page that only shows pictures, such as a scan, has no text to give,
    // as a PDF page of pictures has none. A message keeps them: its subject
    // and sender stand around them. With OCR, a picture written into a page
    // is a slot, so such a page only shows pictures from other addresses,
    // which are never fetched: OCR counts them.
    if shows == Shows::Pictures && !mail {
        match &mut session {
            Some(session) if session.ocr() => session.linked(page.linked),
            _ => crate::without_text::pictures(out, "the document"),
        }
        let stands = page.text.contains('\u{1}') || page.text.contains("](img-");
        if !signing || !stands {
            return Ok(shows);
        }
    }
    let ocr = session.as_ref().is_some_and(|session| session.ocr());
    let mut rest = Vec::new();
    if signing {
        for image in &mut page.written {
            if !image.slot {
                let data = std::mem::take(&mut image.data);
                let alternative = image.alternative.take();
                rest.push(InlineImage {
                    data,
                    alternative,
                    slot: false,
                });
            }
        }
    }
    page.write_reading(out, session.as_deref_mut())?;
    if let Some(session) = session {
        give(out, session, rest)?;
    }
    if let Some(links) = links {
        links.finish(out);
    }
    if shows == Shows::Described && !mail && !ocr {
        crate::without_text::pictures(out, "the document");
    }
    Ok(shows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selected_html_mail_body_is_converted_once() {
        let mail = concat!(
            "Subject: Inventory\r\nMIME-Version: 1.0\r\n",
            "Content-Type: multipart/alternative; boundary=part\r\n\r\n",
            "--part\r\nContent-Type: text/plain\r\n\r\nSite Pumps Valves East 3 5 West 4 2\r\n",
            "--part\r\nContent-Type: text/html\r\n\r\n",
            "<p hidden>Private</p><table><tr><th>Site<th>Pumps<th>Valves",
            "<tr><td>East<td>3<td>5<tr><td>West<td>4<td>2</table>\r\n",
            "--part--\r\n",
        );
        CONVERSIONS.set(0);
        let doc = crate::Services::default()
            .load(
                std::path::Path::new("inventory.eml"),
                mail.as_bytes().to_vec(),
                Default::default(),
            )
            .unwrap();
        assert_eq!(doc.tables.len(), 1);
        assert_eq!(doc.content.matches("East").count(), 1);
        assert!(!doc.content.contains("Private"));
        assert_eq!(CONVERSIONS.get(), 1);
    }

    fn read(page: &str, limits: Limits) -> Result<doctwill_core::Document> {
        let path = std::path::Path::new("a.html");
        let mut out = Builder::new(path, Format::Html, page.as_bytes(), limits)?;
        html(&mut out, page)?;
        Ok(out.doc)
    }

    #[test]
    fn a_reader_takes_nothing_from_one_document_to_the_next() {
        let limits = Limits::default();
        let few = Limits {
            max_cells: 3,
            ..limits
        };
        let table = "<p>One</p><table><tr><th>a<th>b<tr><td>1<td>2</table><img src=a.png alt=Pump>";
        let fresh = |page: &str, limits| {
            // More pages at once than there are idle readers.
            let busy: Vec<Reader> = (0..=MOST_IDLE).map(|_| Reader::new(limits)).collect();
            let told = read(page, limits).map(|doc| doc.content);
            drop(busy);
            told
        };
        let first = fresh(table, limits).unwrap();
        assert!(first.contains("Pump"), "{first}");
        for _ in 0..3 {
            assert_eq!(read(table, limits).unwrap().content, first);
            // The table does not fit, and what was read of it goes.
            assert!(read(&format!("{table}{table}"), few).is_err());
            assert_eq!(
                read("<p>Two</p>", few).unwrap().content,
                fresh("<p>Two</p>", few).unwrap()
            );
        }
        let idle = IDLE.lock().unwrap();
        assert!(!idle.is_empty() && idle.len() <= MOST_IDLE);
    }
}
