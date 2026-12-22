//! What the shared reader makes of a file.
//!
//! It reads the slides of a deck one after the other. A deck with much markup is given to it in runs
//! of its slides, several at the same time. A run is the whole package but for the list of the slides,
//! which names a part of them, so it is read as a deck of its own. The slides of all runs, one behind
//! the other, are what one reading of the deck gives, as long as the deck is sound. Where there is
//! anything to say about a run, where it has used up its share of a limit, or where slides of two
//! runs share what counts once, the deck is read in one go.
use super::{
    held::{self, Places},
    joined::{Joined, View},
};
use crate::{sheet_media::relations, threads};
use bytes::Bytes;
use office_oxide::{
    Document, DocumentFormat, DocumentIR,
    ir::{Section, SectionBreakType},
    options::ParseOptions,
    pptx::{PptxDocument, Slide},
};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};
use zip::ZipArchive;

/// The part with the list of the slides.
const LIST: &str = "ppt/presentation.xml";

/// The id that the list gives to each slide, and its part.
type Slides = Vec<(String, String)>;

/// Some of the slides of a deck, which stand together in it.
pub(super) struct Run {
    package: Joined<Bytes>,
    slides: Slides,
}

/// The runs that a deck is read in, or none if it is read in one go. Their lists and directories
/// stand behind the package, which ends where it did.
pub(super) fn runs(package: &mut Joined<Bytes>) -> Vec<Run> {
    let markup = |folders: &[&[u8]]| held::markup(package.view(), folders).unwrap_or(0);
    let others = markup(&[b"ppt/slideLayouts/", b"ppt/slideMasters/"]);
    let more = more(markup(&[b"ppt/slides/"]), others);
    split(package, 1 + threads::free(more))
}

/// How many runs more than one pay for a deck, by the markup of its slides and of its layouts and
/// masters, which each run reads again.
fn more(slides: u64, others: u64) -> usize {
    /// The markup of slides that pays for a run.
    const EACH: u64 = 32 << 10;
    /// So much may be read again in all, or as much as the slides have.
    const AGAIN: u64 = 4 << 20;
    let more = (slides / EACH).saturating_sub(1);
    let more = more.min(slides.max(AGAIN) / others.max(1));
    usize::try_from(more).unwrap_or(usize::MAX)
}

fn split(package: &mut Joined<Bytes>, count: usize) -> Vec<Run> {
    let lists = (count > 1).then(|| lists(package.view(), count)).flatten();
    let Some((places, lists)) = lists else {
        return Vec::new();
    };
    let (texts, slides): (Vec<_>, Vec<_>) = lists.into_iter().unzip();
    let packages = places.copies(package, &texts).into_iter();
    let runs = packages.zip(slides);
    runs.map(|(package, slides)| Run { package, slides })
        .collect()
}

/// The list of the presentation with the slides of each run alone.
fn lists(package: View<'_>, count: usize) -> Option<(Places, Vec<(String, Slides)>)> {
    let mut zip = ZipArchive::new(package).ok()?;
    let xml = crate::tree::text(&mut zip, LIST).ok()?;
    let mut parts = HashMap::new();
    for link in relations(&mut zip, LIST).ok()? {
        // An id that stands for two parts is for the shared reader to judge.
        let part = (link.kind == "slide").then_some(link.part);
        if parts.insert(link.id, part).is_some() {
            return None;
        }
    }
    let slides = listed(&xml, &parts)?;
    let mut sizes = Vec::with_capacity(slides.len());
    for (_, _, part) in &slides {
        let at = zip.index_for_name(part)?;
        sizes.push(zip.by_index_data(at).ok()?.size());
    }
    let runs = cut(&sizes, count);
    let (first, last) = (slides.first()?.0.start, slides.last()?.0.end);
    let list = |run: Range<usize>| {
        let run = &slides[run];
        let from = run.first().map_or(first, |(place, ..)| place.start);
        let to = run.last().map_or(first, |(place, ..)| place.end);
        let slides = run.iter().map(|(_, id, part)| (id.clone(), part.clone()));
        let text = [&xml[..first], &xml[from..to], &xml[last..]].concat();
        (text, slides.collect())
    };
    let lists: Vec<_> = runs.into_iter().map(list).collect();
    let one = HashMap::from([(LIST.to_owned(), String::new())]);
    let places = held::places(&mut zip, &one)?;
    (lists.len() > 1).then_some((places, lists))
}

/// Where each slide stands in the list of the presentation, its id and its part. Nothing for a list
/// that the shared reader may see in another way: it goes by the letters `r:id`, and by its own
/// rules for the names of parts.
fn listed(
    xml: &str,
    parts: &HashMap<String, Option<String>>,
) -> Option<Vec<(Range<usize>, String, String)>> {
    const END: &str = "</p:sldIdLst>";
    // Most of the part are the styles of text that follow the list.
    let end = xml.find(END)? + END.len();
    let head = format!("{}</p:presentation>", &xml[..end]);
    let doc = crate::tree::parse(&head).ok()?;
    let mut lists = doc.root_element().children();
    let list = lists.find(|node| node.tag_name().name() == "sldIdLst")?;
    let (mut slides, mut seen) = (Vec::new(), HashSet::new());
    for node in list.children().filter(|node| node.is_element()) {
        let place = node.range();
        let id = super::names::relationship(node, "id")?;
        let part = parts.get(id)?.as_ref()?;
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"/._-".contains(&b);
        if node.tag_name().name() != "sldId"
            || !xml[place.clone()].contains(" r:id=")
            || !part.bytes().all(plain)
            || !seen.insert(part.to_ascii_lowercase())
        {
            return None;
        }
        slides.push((place, id.to_owned(), part.clone()));
    }
    Some(slides)
}

/// Cut slides with these sizes into at most `count` runs that are about equally long.
fn cut(sizes: &[u64], count: usize) -> Vec<Range<usize>> {
    /// What a slide costs apart from its markup, in bytes of markup.
    const LEAST: u64 = 4 << 10;
    let count = count.min(sizes.len());
    let sizes = sizes.iter().map(|size| size.saturating_add(LEAST));
    let mut ends = Vec::with_capacity(sizes.len());
    ends.extend(sizes.scan(0_u64, |sum, size| {
        *sum = sum.saturating_add(size);
        Some(*sum)
    }));
    let total = ends.last().copied().unwrap_or(0);
    let (mut runs, mut from, mut done) = (Vec::with_capacity(count), 0, 0);
    for left in (1..=count).rev() {
        // Every run has a slide, also those behind this one. They share what a long one leaves.
        let most = ends.len() - (left - 1);
        let end = done + (total - done) / left as u64;
        let to = ends.partition_point(|&at| at < end) + 1;
        let to = if left == 1 {
            most
        } else {
            to.clamp(from + 1, most)
        };
        done = ends[to - 1];
        runs.push(from..to);
        from = to;
    }
    runs
}

impl Run {
    /// Its document and the tree of that, unless there is anything to say about them.
    fn read(&self, settings: &ParseOptions) -> Option<(Document, DocumentIR)> {
        let package = self.package.clone();
        let document = Document::from_reader_with(package, DocumentFormat::Pptx, settings).ok()?;
        let deck = document.as_pptx()?;
        let ids = deck.presentation.slides.iter().map(|slide| &slide.rel_id);
        let whole = deck.unreadable_parts.is_empty()
            && deck.unreadable_parts_omitted == 0
            && deck.slides.len() == self.slides.len()
            && ids.eq(self.slides.iter().map(|(id, _)| id));
        let tree = whole.then(|| document.to_ir())?;
        let sound = !tree.metadata.text_truncated && tree.metadata.warnings.is_empty();
        sound.then_some((document, tree))
    }

    /// The parts with the comments of its slides.
    fn comments(&self, document: &Document) -> Option<HashSet<String>> {
        let mut parts = HashSet::new();
        let slides = &document.as_pptx()?.slides;
        let with = |slide: &Slide| !slide.comment_parts.is_empty();
        if slides.iter().any(with) {
            let mut zip = ZipArchive::new(self.package.view()).ok()?;
            for ((_, part), _) in self.slides.iter().zip(slides).filter(|(_, s)| with(s)) {
                let links = relations(&mut zip, part).ok()?.into_iter();
                let links = links.filter(|link| link.kind == "comments");
                parts.extend(links.map(|link| link.part.to_ascii_lowercase()));
            }
        }
        Some(parts)
    }
}

/// The document that was made of a file. A deck that was read in runs has one for each of them.
pub(super) struct Read {
    first: Document,
    others: Vec<Document>,
    /// The tree of all runs.
    tree: Option<DocumentIR>,
}

impl From<Document> for Read {
    fn from(first: Document) -> Self {
        Self {
            first,
            others: Vec::new(),
            tree: None,
        }
    }
}

impl Read {
    /// Read a package, or all runs of its slides.
    pub fn new(
        package: Joined<Bytes>,
        runs: &[Run],
        kind: DocumentFormat,
        settings: &ParseOptions,
    ) -> office_oxide::Result<Self> {
        if let Some(read) = Self::together(runs, settings) {
            return Ok(read);
        }
        Document::from_reader_with(package, kind, settings).map(Self::from)
    }

    fn together(runs: &[Run], settings: &ParseOptions) -> Option<Self> {
        let count = runs.len();
        if count < 2 {
            return None;
        }
        // If no run comes to the end of its share, all of them together do not reach the limit.
        let mut share = settings.clone();
        share.limits.text_chars /= count;
        share.limits.package_bytes /= count as u64;
        let read = |_: &mut (), at: usize| runs[at].read(&share).ok_or(());
        let read = threads::each(count, count - 1, || (), read).ok()?;
        // A comment on two slides counts once.
        let mut comments = HashSet::new();
        for (run, (document, _)) in runs.iter().zip(&read) {
            let parts = run.comments(document)?;
            if !parts.is_disjoint(&comments) {
                return None;
            }
            comments.extend(parts);
        }
        // Pictures are left out from half of this memory on.
        let drawn = read.iter().map(|(_, tree)| held::drawn(tree));
        if drawn.fold(0, u64::saturating_add) > settings.limits.memory_bytes / 4 {
            return None;
        }
        Self::join(read)
    }

    /// The slides one behind the other, and behind them the fixed text of their layouts and masters.
    fn join(read: Vec<(Document, DocumentIR)>) -> Option<Self> {
        let (mut fixed, mut known): (Option<Section>, _) = (None, HashSet::new());
        let (mut documents, mut trees) = (Vec::new(), Vec::new());
        for (document, mut tree) in read {
            let deck = document.as_pptx()?;
            let texts = deck.master_static_text();
            if tree.sections.len() > deck.slides.len() {
                let mut last = tree.sections.pop()?;
                last.elements = unknown(texts, last.elements, &mut known)?;
                match &mut fixed {
                    Some(fixed) => fixed.elements.append(&mut last.elements),
                    None => fixed = Some(last),
                }
            } else if !texts.is_empty() {
                return None;
            }
            if tree.sections.len() != deck.slides.len() {
                return None;
            }
            documents.push(document);
            trees.push(tree);
        }
        let mut trees = trees.into_iter();
        let mut tree = trees.next()?;
        for mut other in trees {
            // Only the first slide of a deck starts without a new page.
            let first = other.sections.iter_mut().take(1);
            first.for_each(|section| section.break_type = SectionBreakType::NextPage);
            tree.sections.append(&mut other.sections);
        }
        tree.sections.extend(fixed);
        let mut documents = documents.into_iter();
        Some(Self {
            first: documents.next()?,
            others: documents.collect(),
            tree: Some(tree),
        })
    }

    /// The document of a file that was read in one go.
    pub fn one(&self) -> &Document {
        &self.first
    }

    /// The deck, or each run of its slides.
    pub fn decks(&self) -> impl Iterator<Item = &PptxDocument> {
        let all = std::iter::once(&self.first).chain(&self.others);
        all.filter_map(Document::as_pptx)
    }

    /// The slides of a deck in their order.
    pub fn slides(&self) -> impl Iterator<Item = &Slide> {
        self.decks().flat_map(|deck| &deck.slides)
    }

    /// How many texts of layouts and masters stand behind the slides.
    pub fn fixed(&self) -> usize {
        let texts = self.decks().flat_map(PptxDocument::master_static_text);
        texts.collect::<HashSet<_>>().len()
    }

    pub fn tree(&mut self) -> DocumentIR {
        self.tree.take().unwrap_or_else(|| self.first.to_ir())
    }
}

/// The elements of the fixed texts that are not `known` yet. Each text has at least one element, in
/// the same order. Nothing if some are known and it is not clear which elements are theirs.
fn unknown(
    texts: Vec<String>,
    elements: Vec<office_oxide::ir::Element>,
    known: &mut HashSet<String>,
) -> Option<Vec<office_oxide::ir::Element>> {
    let count = texts.len();
    let new: Vec<bool> = texts.into_iter().map(|text| known.insert(text)).collect();
    if new.iter().all(|&new| new) {
        return Some(elements);
    }
    if new.iter().all(|&new| !new) {
        return Some(Vec::new());
    }
    let elements = (elements.len() == count).then_some(elements)?;
    let kept = elements.into_iter().zip(new).filter(|(_, new)| *new);
    Some(kept.map(|(element, _)| element).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    const SPACES: &str = r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

    type Parts = Vec<(String, String)>;

    /// A list of links: the kind and the target of each, with `rId1` for the first.
    fn links(parts: &mut Parts, name: &str, links: &[(&str, String)]) {
        const KIND: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
        let links = links.iter().enumerate().map(|(n, (kind, target))| {
            let id = n + 1;
            format!(r#"<Relationship Id="rId{id}" Type="{KIND}{kind}" Target="{target}"/>"#)
        });
        let space = "http://schemas.openxmlformats.org/package/2006/relationships";
        let links: String = links.collect();
        let text = format!(r#"<Relationships xmlns="{space}">{links}</Relationships>"#);
        parts.push((name.to_owned(), text));
    }

    fn shape(id: usize, holder: &str, words: &str) -> String {
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="S{id}"/><p:cNvSpPr/><p:nvPr>{holder}</p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:p><a:r><a:t>{words}</a:t></a:r></a:p></p:txBody></p:sp>"#
        )
    }

    fn page(tag: &str, said: &str, shapes: &str) -> String {
        format!("<p:{tag} {SPACES}{said}><p:cSld><p:spTree>{shapes}</p:spTree></p:cSld></p:{tag}>")
    }

    /// A deck of 13 slides. The third is hidden, the fifth hides its layout. The second and the last
    /// name the same notes. Layouts come in one after the other, and share a text.
    fn deck() -> Parts {
        const TITLE: &str = r#"<p:ph type="title"/>"#;
        let mut parts = Vec::new();
        links(
            &mut parts,
            "_rels/.rels",
            &[("officeDocument", "ppt/presentation.xml".to_owned())],
        );
        let types = "http://schemas.openxmlformats.org/package/2006/content-types";
        let kinds = [("rels", "xml"), ("xml", "xml"), ("png", "png")].map(|(end, kind)| {
            format!(r#"<Default Extension="{end}" ContentType="application/{kind}"/>"#)
        });
        let types = format!(r#"<Types xmlns="{types}">{}</Types>"#, kinds.concat());
        parts.push(("[Content_Types].xml".to_owned(), types));
        let slides = (1..=13).map(|n| ("slide", format!("slides/slide{n}.xml")));
        links(
            &mut parts,
            "ppt/_rels/presentation.xml.rels",
            &slides.collect::<Vec<_>>(),
        );
        let list = (1..=13).map(|n| format!(r#"<p:sldId id="{}" r:id="rId{n}"/>"#, 255 + n));
        let list: String = list.collect();
        let list = format!(
            r#"<p:presentation {SPACES}><p:sldIdLst>{list}</p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/></p:presentation>"#
        );
        parts.push((LIST.to_owned(), list));
        for n in 1..=13 {
            let words = format!("Words of slide {n}. ").repeat(n * 7 % 11 + 1);
            let said = match n {
                3 => r#" show="0""#,
                5 => r#" showMasterSp="0""#,
                _ => "",
            };
            let shapes = shape(2, TITLE, &format!("Title {n}")) + &shape(3, "", &words);
            parts.push((
                format!("ppt/slides/slide{n}.xml"),
                page("sld", said, &shapes),
            ));
            let layout = n / 4;
            let mut to = vec![(
                "slideLayout",
                format!("../slideLayouts/slideLayout{layout}.xml"),
            )];
            if matches!(n, 2 | 13) {
                to.push(("notesSlide", "../notesSlides/notesSlide1.xml".to_owned()));
            }
            links(
                &mut parts,
                &format!("ppt/slides/_rels/slide{n}.xml.rels"),
                &to,
            );
        }
        let body = r#"<p:ph type="body" idx="1"/>"#;
        parts.push((
            "ppt/notesSlides/notesSlide1.xml".to_owned(),
            page("notes", "", &shape(2, body, "Said aloud")),
        ));
        for n in 0..=3 {
            let own = shape(4, "", &format!("Layout {n}")) + &shape(5, "", "All layouts");
            let shapes = shape(3, TITLE, "Click to edit") + if n == 1 { "" } else { &own };
            parts.push((
                format!("ppt/slideLayouts/slideLayout{n}.xml"),
                page("sldLayout", "", &shapes),
            ));
            links(
                &mut parts,
                &format!("ppt/slideLayouts/_rels/slideLayout{n}.xml.rels"),
                &[("slideMaster", "../slideMasters/slideMaster1.xml".to_owned())],
            );
        }
        parts.push((
            "ppt/slideMasters/slideMaster1.xml".to_owned(),
            page("sldMaster", "", &shape(2, "", "Master")),
        ));
        parts
    }

    fn package(parts: &Parts) -> Joined<Bytes> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in parts {
            zip.start_file(&name[..], SimpleFileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner().into()
    }

    /// Another text for one part of a deck.
    fn change(parts: &mut Parts, name: &str, change: impl Fn(&str) -> String) {
        let part = parts.iter_mut().find(|(part, _)| part == name).unwrap();
        part.1 = change(&part.1);
    }

    /// What a reading gives: the tree, how many notes, comments and slides there are, and the texts
    /// of the layouts.
    fn told(read: office_oxide::Result<Read>) -> String {
        let mut read = match read {
            Ok(read) => read,
            Err(error) => return error.to_string(),
        };
        let slides = read.slides().map(|slide| {
            let comments = slide.comment_parts.iter().map(|part| part.len());
            (slide.hidden, slide.notes.is_some(), comments.sum::<usize>())
        });
        let slides: Vec<_> = slides.collect();
        let fixed = read.fixed();
        let tree = serde_json::to_string(&read.tree()).unwrap();
        format!("{slides:?} {fixed} {tree}")
    }

    /// Read a deck in runs and in one go. Whether the runs were enough, and what it says.
    fn both(package: &Joined<Bytes>, count: usize, settings: &ParseOptions) -> (bool, String) {
        let mut grown = package.clone();
        let runs = split(&mut grown, count);
        assert_eq!((&grown.file, &grown.more), (&package.file, &package.more));
        let read = |runs: &[Run]| Read::new(grown.clone(), runs, DocumentFormat::Pptx, settings);
        let whole = told(read(&[]));
        assert_eq!(told(read(&runs)), whole, "{count}");
        (Read::together(&runs, settings).is_some(), whole)
    }

    #[test]
    fn a_deck_in_runs_says_what_it_does_in_one_go() {
        let settings = ParseOptions::default();
        let deck = package(&deck());
        for count in [2, 3, 4, 7, 13, 50] {
            let (together, said) = both(&deck, count, &settings);
            assert!(together, "{count}");
            assert!(said.contains("Words of slide 13. ") && said.contains("Said aloud"));
            let order = ["Layout 0", "All layouts", "Master", "Layout 2", "Layout 3"];
            let places = order.map(|text| said.find(&format!("\"{text}\"")).unwrap());
            assert!(places.is_sorted(), "{places:?}");
            assert_eq!(said.matches("All layouts").count(), 1);
        }
        assert!(split(&mut deck.clone(), 1).is_empty());
    }

    #[test]
    fn what_is_wrong_or_shared_is_read_in_one_go() {
        let settings = ParseOptions::default();
        let rels = "ppt/_rels/presentation.xml.rels";
        let slide = "ppt/slides/slide9.xml";
        type Harm = fn(&str) -> String;
        let harms: [(&str, Harm); 9] = [
            // One slide twice, by its id and by its name.
            (LIST, |list| list.replace("rId13", "rId2")),
            (rels, |list| list.replace("slide13.xml", "Slide2.xml")),
            (rels, |list| list.replace("slide13.xml", "slide%32.xml")),
            // Slides without a link or without a part.
            (LIST, |list| list.replace(r#" r:id="rId4""#, "")),
            (LIST, |list| list.replace("rId4", "rId40")),
            (rels, |list| list.replace("slide7.xml", "slide70.xml")),
            // A slide that ends early, and a layout.
            (slide, |text| text[..text.len() / 2].to_owned()),
            (slide, |_| "no markup".to_owned()),
            ("ppt/slideLayouts/slideLayout2.xml", |text| {
                text[..text.len() / 2].to_owned()
            }),
        ];
        for (at, (name, harm)) in harms.into_iter().enumerate() {
            let mut parts = deck();
            change(&mut parts, name, harm);
            let (together, _) = both(&package(&parts), 4, &settings);
            assert!(!together, "{at}");
        }
        // Comments that slides of two runs name count once, those that only one names do not matter.
        for (slides, alone) in [([2, 12], false), ([6, 6], true)] {
            let mut parts = deck();
            for n in slides {
                let kind =
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments";
                let link = format!(
                    r#"<Relationship Id="rId9" Type="{kind}" Target="../comments/comment1.xml"/></Relationships>"#
                );
                let name = format!("ppt/slides/_rels/slide{n}.xml.rels");
                change(&mut parts, &name, |list| {
                    list.replace("</Relationships>", &link)
                });
            }
            parts.push((
                "ppt/comments/comment1.xml".to_owned(),
                format!(
                    r#"<p:cmLst {SPACES}><p:cm authorId="0" idx="1"><p:text>Why?</p:text></p:cm></p:cmLst>"#
                ),
            ));
            let (together, said) = both(&package(&parts), 4, &settings);
            assert_eq!(together, alone);
            assert!(said.contains("Why?"));
        }
    }

    #[test]
    fn limits_hold_for_all_runs_together() {
        let mut parts = deck();
        // Every slide has the same link with a long address, and the same picture.
        let address = "https://example.org/".to_owned() + &"path/".repeat(40);
        for n in 1..=13 {
            change(&mut parts, &format!("ppt/slides/slide{n}.xml"), |text| {
                let run = r#"<a:r><a:rPr><a:hlinkClick r:id="rId8"/></a:rPr><a:t>link</a:t></a:r>"#;
                let picture = r#"<p:pic><p:nvPicPr><p:cNvPr id="9" name="P"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId9"/></p:blipFill><p:spPr/></p:pic>"#;
                let text = text.replacen("</a:p>", &format!("{run}</a:p>"), 1);
                text.replace("</p:spTree>", &format!("{picture}</p:spTree>"))
            });
            let kind = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
            let more = format!(
                r#"<Relationship Id="rId8" Type="{kind}hyperlink" Target="{address}" TargetMode="External"/><Relationship Id="rId9" Type="{kind}image" Target="../media/image1.png"/></Relationships>"#
            );
            change(
                &mut parts,
                &format!("ppt/slides/_rels/slide{n}.xml.rels"),
                |list| list.replace("</Relationships>", &more),
            );
        }
        parts.push(("ppt/media/image1.png".to_owned(), "picture ".repeat(700)));
        let deck = package(&parts);
        let (mut enough, mut short) = (0, 0);
        let mut settings = ParseOptions::default();
        let whole = both(&deck, 4, &settings);
        assert!(whole.0);
        for at in 0..24 {
            let limits = [
                (400 << at, u64::MAX, u64::MAX),
                (usize::MAX, 9000 << at, u64::MAX),
                (usize::MAX, u64::MAX, 9000 << at),
            ];
            for (text_chars, memory_bytes, package_bytes) in limits {
                settings.limits.text_chars = text_chars;
                settings.limits.memory_bytes = memory_bytes;
                settings.limits.package_bytes = package_bytes;
                let (together, said) = both(&deck, 4, &settings);
                if together {
                    assert_eq!(said, whole.1);
                    enough += 1;
                } else {
                    short += 1;
                }
            }
        }
        assert!(enough > 9 && short > 9, "{enough} {short}");
    }

    #[test]
    fn more_runs_have_to_pay() {
        const K: u64 = 1 << 10;
        for (slides, others, runs) in [
            (0, 0, 0),
            (63 * K, 90 * K, 0),
            (64 * K, 90 * K, 1),
            (640 * K, 90 * K, 19),
            // A thousand layouts and a master with 30,000 shapes.
            (900 * K, 12_000 * K, 0),
            (900 * K, 2_000 * K, 2),
            (24_000 * K, 12_000 * K, 2),
        ] {
            assert_eq!(more(slides, others), runs, "{slides} {others}");
        }
    }

    #[test]
    fn runs_are_about_equally_long() {
        for (sizes, count, runs) in [
            (&[10_000; 8][..], 4, &[2, 2, 2, 2][..]),
            (&[90_000, 10, 10, 10, 10], 3, &[1, 2, 2]),
            (&[10, 10, 10, 10, 900_000], 3, &[3, 1, 1]),
            (&[10, 10, 10], 1, &[3]),
            (&[5, 5], 4, &[1, 1]),
            (&[u64::MAX, 7, u64::MAX], 3, &[1, 1, 1]),
            (&[u64::MAX, 7, 7, 7, 7], 2, &[1, 4]),
            (&[7], 4, &[1]),
            (&[], 4, &[]),
        ] {
            let found = cut(sizes, count);
            let ends = found.windows(2).all(|two| two[0].end == two[1].start);
            assert!(ends && found.first().is_none_or(|run| run.start == 0));
            assert_eq!(found.last().map_or(0, |run| run.end), sizes.len());
            let lengths: Vec<_> = found.iter().map(ExactSizeIterator::len).collect();
            assert_eq!(lengths, runs, "{sizes:?}");
        }
    }
}
