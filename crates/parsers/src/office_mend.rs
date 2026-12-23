//! What a part costs that the text of a file can do without, when it cannot be read: the formatting
//! that it held, and not the file.
//!
//! Some of these parts have a say in what shows. A style of Word or of an OpenDocument file can hide
//! the text that uses it, and a number format of Excel can hide a value. Where the definitions
//! cannot be read, the complete ones at the beginning of the part count, and the styles that the
//! program itself makes under a fixed name count as shown. What still has no definition counts as
//! hidden, and the notice says so.
use super::{
    encoding::needs_conversion,
    links,
    package::{Package, attribute},
    xml::Tags,
};
use crate::tree::{Document, Node, ParsingOptions};
use crate::{
    display::{Style, decoded},
    tree,
};
use doctwill_core::{Error, Format, Result, invalid};
use quick_xml::{escape::escape, events::Event};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io::{Cursor, Write},
    sync::LazyLock,
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

/// Why a first pass stops that met a file whose styles are missing or say nothing.
pub(super) const UNSTYLED: &str = "the style definitions cannot be read";
/// Why a first pass stops that could go on without a part that cannot be read.
pub(super) const SKIPPED: &str = "a part of the package cannot be read";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const LINKS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// A workbook has at most 65,490 cell formats (Excel specifications and limits).
const FORMATS: usize = 65_490;
/// A file that uses more styles without a definition is refused, as each of them takes memory here
/// for a few bytes of the file.
const STYLES: usize = 10_000;

/// Whether the text can be read without this part. `key` is its name in lower case.
pub(super) fn dispensable(format: Format, key: &str) -> bool {
    let within = |folder: &str| key.starts_with(folder) && !key[folder.len()..].contains('/');
    !match format {
        Format::Docx => key == "word/document.xml",
        Format::Pptx => {
            within("ppt/slides/")
                || key == "ppt/presentation.xml"
                || key == "ppt/_rels/presentation.xml.rels"
        }
        Format::Xlsx | Format::Xlsm => {
            within("xl/worksheets/")
                || matches!(
                    key,
                    "xl/workbook.xml" | "xl/_rels/workbook.xml.rels" | "xl/sharedstrings.xml"
                )
        }
        _ => matches!(key, "mimetype" | "content.xml" | "meta-inf/manifest.xml"),
    }
}

/// Whether the shared reader says that it went on without a damaged part. It says the same of a
/// document attached to this one, which it leaves closed because we ask for that.
pub(super) fn skipped(warning: &str) -> bool {
    warning.starts_with("skipped unreadable part") && !warning.contains("skipped embedded package")
}

/// Whether a package says that it has styles, and has none.
pub(super) fn unstyled(package: &mut Package<'_>, format: Format) -> bool {
    let mut missing = |part: &str, list: &str, declares: fn(&str) -> Option<String>| {
        let declared = match package.index_for_name(part) {
            Some(_) => None,
            None => tree::text(&mut package.zip, list).ok(),
        };
        let declared = declared.and_then(|list| declares(&list));
        declared.is_some_and(|name| package.index_for_name(&name).is_none())
    };
    match format {
        Format::Xlsx | Format::Xlsm => missing("xl/styles.xml", links::LINKS, |links| {
            related(links, "styles", "xl/")
        }),
        Format::Odt | Format::Ods | Format::Odp => {
            missing("styles.xml", "META-INF/manifest.xml", |list| {
                let listed = list.contains("\"styles.xml\"");
                listed.then(|| "styles.xml".into())
            })
        }
        _ => false,
    }
}

/// Whether the styles of a package can be read, and simply none of them applies.
pub(super) fn plain(source: &[u8], format: Format) -> bool {
    let Ok(mut zip) = ZipArchive::new(Cursor::new(source)) else {
        return false;
    };
    let mut read = |name: &str| tree::text(&mut zip, name).ok();
    let sound = |text: Option<String>| text.is_some_and(|text| tree::parse(&text).is_ok());
    match format {
        Format::Docx => {
            let links = read("word/_rels/document.xml.rels");
            let style = |links: &str| related(links, "styles", "word/");
            match links.as_deref().and_then(style) {
                Some(name) => sound(read(&name)),
                None => sound(links),
            }
        }
        _ => sound(read("styles.xml")),
    }
}

/// Puts something in the place of each part that cannot be read. `lost` are those that the package
/// holds no more, with what is left of the beginning of each. `None` when every part can be read.
pub(super) fn mend(
    source: &[u8],
    format: Format,
    lost: &HashMap<String, String>,
    faults: &mut Vec<String>,
    notes: &mut String,
) -> Result<Option<Vec<u8>>> {
    let Ok(mut zip) = ZipArchive::new(source.into()) else {
        return Ok(None);
    };
    let main = match format {
        Format::Docx => "word/document.xml",
        Format::Pptx => "ppt/presentation.xml",
        Format::Xlsx | Format::Xlsm => links::MAIN,
        _ => "content.xml",
    };
    // Nothing else makes up for the main part.
    let main_lost = matches!(
        tree::bytes(&mut zip, main),
        Err(Error::Invalid(_) | Error::Io(_))
    );
    if zip.has_duplicate_names() || main_lost {
        return Ok(None);
    }
    let mut parts = Parts {
        package: Package::new(zip),
        lost,
        parts: BTreeMap::new(),
        damaged: !faults.is_empty(),
        withheld: false,
        faults,
        notes,
    };
    match format {
        Format::Docx => {
            parts.lists(main, "wordprocessingml.document")?;
            parts.word()?;
        }
        Format::Pptx => {
            parts.lists(main, "presentationml.presentation")?;
            parts.slides();
        }
        Format::Xlsx | Format::Xlsm => {
            parts.lists(main, "spreadsheetml.sheet")?;
            parts.workbook()?;
        }
        _ => parts.open_document()?,
    }
    parts.others(format)?;
    if parts.withheld {
        let program = match format {
            Format::Docx => "Word",
            Format::Xlsx | Format::Xlsm => "Excel",
            _ => "LibreOffice",
        };
        *parts.notes += &format!(
            " To read what is left out, open the file in {program}, save it and read that copy."
        );
    }
    parts.write()
}

struct Parts<'a> {
    package: Package<'a>,
    lost: &'a HashMap<String, String>,
    /// The new text of a part, or nothing for one that is left out.
    parts: BTreeMap<String, Option<String>>,
    /// The package itself is damaged, so that a part can be missing from it.
    damaged: bool,
    /// Something is left out that the file may show.
    withheld: bool,
    faults: &'a mut Vec<String>,
    notes: &'a mut String,
}

impl Parts<'_> {
    fn has(&self, name: &str) -> bool {
        self.package.index_for_name(name).is_some()
    }

    /// The text of a part, when it is well-formed and has this root. Another encoding than UTF-8 is
    /// left to the pass that converts it, and gives an empty text.
    fn sound(&mut self, name: &str, root: &str) -> Result<Option<String>> {
        if !self.has(name) {
            return Ok(None);
        }
        let bytes = match tree::bytes(&mut self.package.zip, name) {
            Err(error @ Error::Limit(..)) => return Err(error),
            Err(_) => return Ok(None),
            Ok(bytes) => bytes,
        };
        if needs_conversion(&bytes) {
            return Ok(Some(String::new()));
        }
        let Ok(text) = String::from_utf8(bytes) else {
            return Ok(None);
        };
        let sound = match tree::parse(&text) {
            Err(error @ Error::Limit(..)) => return Err(error),
            tree => tree.is_ok_and(|tree| {
                let name = tree.root_element().tag_name().name();
                root.is_empty() || name == root
            }),
        };
        Ok(sound.then_some(text))
    }

    /// The complete elements at the beginning of a part that cannot be read, down to `depth` levels
    /// below its root.
    fn rest(&mut self, name: &str, root: &str, depth: usize) -> Option<String> {
        let text = match self.lost.get(name) {
            Some(left) => outline(left, depth)?,
            None => {
                let bytes = tree::bytes(&mut self.package.zip, name).ok()?;
                let text = bytes.utf8_chunks().next()?.valid();
                outline(text, depth)?
            }
        };
        let tree = tree::parse(&text).ok()?;
        let name = tree.root_element().tag_name().name();
        (root.is_empty() || name == root).then_some(text)
    }

    /// Puts a text in the place of a part, and names the part if nothing has named it yet.
    fn replace(&mut self, name: &str, text: Option<String>) {
        if !self.lost.contains_key(name) {
            let what = match self.has(name) {
                true => "unreadable",
                false => "missing",
            };
            self.faults.push(format!("{what} {name}"));
        }
        self.parts.insert(name.to_owned(), text);
    }

    /// The lists that lead to the main part, which the programs always store under this name, and
    /// tell its kind. Where one of them can be read, it has to know that part.
    fn lists(&mut self, main: &str, kind: &str) -> Result<()> {
        let links = format!(
            "<Relationships xmlns=\"{LINKS}\"><Relationship Id=\"rId1\" \
             Type=\"{OFFICE}/officeDocument\" Target=\"{main}\"/></Relationships>"
        );
        let types = format!(
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package\
             .relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>\
             <Override PartName=\"/{main}\" ContentType=\"application/vnd.openxmlformats-\
             officedocument.{kind}.main+xml\"/></Types>"
        );
        let found = [
            self.sound("_rels/.rels", "Relationships")?,
            self.sound("[Content_Types].xml", "Types")?,
        ];
        let knows = |list: &Option<String>| list.as_ref().is_none_or(|list| list.contains(main));
        if found.iter().all(knows) {
            let names = ["_rels/.rels", "[Content_Types].xml"];
            for ((name, text), found) in names.into_iter().zip([links, types]).zip(found) {
                if found.is_none() {
                    self.replace(name, Some(text));
                }
            }
        }
        Ok(())
    }

    /// Any other part that is no XML although its name says so. Its complete elements count. One
    /// beyond the bounds of a tree is left as it is.
    fn others(&mut self, format: Format) -> Result<()> {
        let names: Vec<String> = self
            .package
            .file_names()
            .flatten()
            .map(Into::into)
            .collect();
        for name in names {
            let key = name.to_ascii_lowercase();
            let xml = key.ends_with(".xml") || key.ends_with(".rels");
            if xml
                && dispensable(format, &key)
                && !self.parts.contains_key(&name)
                && matches!(self.sound(&name, ""), Ok(None))
            {
                let text = self.rest(&name, "", 1);
                self.replace(&name, text);
            }
        }
        Ok(())
    }

    fn write(mut self) -> Result<Option<Vec<u8>>> {
        if self.parts.is_empty() {
            return Ok(None);
        }
        let mut output = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..self.package.len() {
            let file = self.package.by_index_raw(i).map_err(invalid)?;
            if !self.parts.contains_key(&*file.name().map_err(invalid)?) {
                output.raw_copy_file(file).map_err(invalid)?;
            }
        }
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (name, text) in self.parts {
            if let Some(text) = text {
                output.start_file(name, stored).map_err(invalid)?;
                output.write_all(text.as_bytes())?;
            }
        }
        Ok(Some(output.finish().map_err(invalid)?.into_inner()))
    }

    /// Says what was left out because nobody can tell whether it shows.
    fn left_out(&mut self, what: &str, reason: &str, names: &BTreeSet<String>) {
        if names.is_empty() {
            return;
        }
        self.withheld = true;
        let plain = |c: &char| !c.is_control();
        let brief = |name: &String| spoken(name).chars().filter(plain).take(40).collect();
        let mut list: Vec<String> = names.iter().take(5).map(brief).collect();
        if names.len() > list.len() {
            list.push(format!("and {} more", names.len() - list.len()));
        }
        *self.notes += &format!(
            " Left out {what} whose definition is lost, because {reason}: {}.",
            list.join(", ")
        );
    }

    // --------------------------------------------------------------------------------- Word

    fn word(&mut self) -> Result<()> {
        let links = self.word_links()?;
        if let Some(name) = related(&links, "styles", "word/")
            && self.sound(&name, "styles")?.is_none()
        {
            let left = self.rest(&name, "styles", 1);
            let (text, unknown) = stylesheet(left, self.word_styles()?)?;
            self.replace(&name, Some(text));
            self.left_out("text in a style", "a style can hide its text", &unknown);
        }
        if let Some(name) = related(&links, "numbering", "word/")
            && self.sound(&name, "numbering")?.is_none()
        {
            let left = self.rest(&name, "numbering", 1);
            let empty = || format!("<w:numbering xmlns:w=\"{WORD}\"></w:numbering>");
            self.replace(&name, Some(left.unwrap_or_else(empty)));
            self.notes.push_str(" Numbers of lists may be missing.");
        }
        Ok(())
    }

    /// The links of the document to its other parts. Where they cannot be read, the complete ones
    /// count, and those to the parts that every Word file names alike. The styles are among them.
    fn word_links(&mut self) -> Result<String> {
        const NAME: &str = "word/_rels/document.xml.rels";
        const ALIKE: [&str; 6] = [
            "styles",
            "numbering",
            "settings",
            "footnotes",
            "endnotes",
            "comments",
        ];
        if let Some(text) = self.sound(NAME, "Relationships")? {
            return Ok(text);
        }
        let left = self.rest(NAME, "Relationships", 1);
        let empty = || format!("<Relationships xmlns=\"{LINKS}\"></Relationships>");
        let mut text = left.unwrap_or_else(empty);
        let mut more = String::new();
        for kind in ALIKE {
            let there = self.has(&format!("word/{kind}.xml")) || self.damaged && kind == "styles";
            if there && related(&text, kind, "").is_none() {
                more += &format!(
                    "<Relationship xmlns=\"{LINKS}\" Id=\"mended-{kind}\" \
                     Type=\"{OFFICE}/{kind}\" Target=\"{kind}.xml\"/>"
                );
            }
        }
        if !more.is_empty() || self.has(NAME) {
            text = append(&text, &more);
            self.replace(NAME, Some(text.clone()));
            let notice = " Headers, footers, links and pictures may be missing.";
            self.notes.push_str(notice);
        }
        Ok(text)
    }

    /// The styles that the text of a Word file uses, by kind and ID.
    fn word_styles(&mut self) -> Result<BTreeSet<(&'static str, String)>> {
        const TEXT: [&str; 6] = [
            "document",
            "header",
            "footer",
            "footnotes",
            "endnotes",
            "comments",
        ];
        let names: Vec<String> = self
            .package
            .file_names()
            .flatten()
            .map(Into::into)
            .collect();
        let mut found = BTreeSet::new();
        for name in names {
            let own = name
                .strip_prefix("word/")
                .and_then(|n| n.strip_suffix(".xml"));
            let text = own.is_some_and(|own| {
                let own = own.trim_end_matches(|c: char| c.is_ascii_digit());
                TEXT.contains(&own)
            });
            let Ok(xml) = (match text {
                true => tree::text(&mut self.package.zip, &name),
                false => continue,
            }) else {
                continue;
            };
            let mut tags = Tags::new(&xml, false);
            while let Ok(event) = tags.read_event() {
                let tag = match event {
                    Event::Start(tag) | Event::Empty(tag) => tag,
                    Event::Eof => break,
                    _ => continue,
                };
                let kind = match tag.local_name().as_ref() {
                    "pStyle" => "paragraph",
                    "rStyle" => "character",
                    "tblStyle" => "table",
                    _ => continue,
                };
                found.extend(super::numbering::setting(&tag).map(|id| (kind, id)));
                if found.len() > STYLES {
                    return Err(Error::Limit("styles without a definition", STYLES));
                }
            }
        }
        Ok(found)
    }

    // --------------------------------------------------------------------------- PowerPoint

    /// A layout or a master gives a slide its look and a few words that stand on every slide. The
    /// slides keep their text without it, and what they hide they hide themselves. An empty one in
    /// its place keeps the way from a slide to its master.
    fn slides(&mut self) {
        let mut names: Vec<&String> = self.lost.keys().collect();
        names.sort_unstable();
        for name in names {
            let root = match name.split('/').collect::<Vec<_>>()[..] {
                ["ppt", "slideLayouts", file] if file.ends_with(".xml") => "sldLayout",
                ["ppt", "slideMasters", file] if file.ends_with(".xml") => "sldMaster",
                _ => continue,
            };
            let empty = format!(
                "<p:{root} xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">\
                 <p:cSld><p:spTree/></p:cSld></p:{root}>"
            );
            self.replace(name, Some(empty));
        }
    }

    // -------------------------------------------------------------------------------- Excel

    /// The number formats come first in their part. Where they can be read, it is known which values
    /// they can hide: in most workbooks none. A cell of an unknown format shows its value as stored,
    /// unless one of the formats of this workbook could hide it.
    fn workbook(&mut self) -> Result<()> {
        let Some(links) = self.sound(links::LINKS, "Relationships")? else {
            return Ok(());
        };
        let Some(name) = related(&links, "styles", "xl/") else {
            return Ok(());
        };
        if self.sound(&name, "styleSheet")?.is_some() {
            return Ok(());
        }
        let left = self.rest(&name, "styleSheet", 2);
        let text = left.unwrap_or_else(|| "<styleSheet></styleSheet>".into());
        let tree = tree::parse(&text)?;
        let groups = |name: &'static str| {
            let groups = tree.root_element().children();
            groups.filter(move |n| n.tag_name().name() == name)
        };
        let known = groups("cellXfs").flat_map(|n| n.children());
        let known = known.filter(|n| n.tag_name().name() == "xf").count();
        // After the last number format, the fonts begin.
        let settled = tree.root_element().children().filter(|n| n.is_element());
        let mut hides = [settled.count() < 2 && groups("fonts").count() == 0; 4];
        for format in groups("numFmts").flat_map(|n| n.children()) {
            let code = format.attribute("formatCode").unwrap_or_default();
            for (all, one) in hides
                .iter_mut()
                .zip(Style::new(&decoded(code), None).hides())
            {
                *all |= one;
            }
        }
        let shown = ["General", "-General", "General", "@"];
        let code = match hides {
            [false, false, false, false] => "General".to_owned(),
            _ => {
                let parts = shown.iter().zip(hides);
                let parts = parts.map(|(code, hidden)| if hidden { "" } else { code });
                parts.collect::<Vec<_>>().join(";")
            }
        };
        let used = self.cell_formats()?;
        let mut more = format!(
            "<numFmts><numFmt numFmtId=\"1000000\" formatCode=\"{code}\"/></numFmts><cellXfs>"
        );
        for i in known..used {
            // Cells that nobody has formatted have the first one.
            more += match i {
                0 => "<xf numFmtId=\"0\"/>",
                // On a protected sheet, the protection of a cell keeps its formula.
                _ => "<xf numFmtId=\"1000000\"><protection hidden=\"1\"/></xf>",
            };
        }
        more += "</cellXfs>";
        let text = append(&text, &more);
        self.replace(&name, Some(text.clone()));
        // The value reader looks for them here.
        self.parts.insert("xl/styles.xml".into(), Some(text));
        if used > known.max(1) {
            self.withheld = hides.contains(&true);
            *self.notes += match hides {
                [true, true, true, true] => {
                    " Left out the values of cells whose number format is lost, because a format \
                     can hide a value."
                }
                [false, false, false, false] => {
                    " Numbers and dates are shown as stored where the number format is lost."
                }
                _ => {
                    " Numbers and dates are shown as stored where the number format is lost, and \
                     values that a format of this workbook hides are left out there."
                }
            };
        }
        Ok(())
    }

    /// How many cell formats the sheets refer to.
    fn cell_formats(&mut self) -> Result<usize> {
        let names: Vec<String> = self
            .package
            .file_names()
            .flatten()
            .map(Into::into)
            .collect();
        let mut count = 1;
        for name in names
            .iter()
            .filter(|name| name.starts_with("xl/worksheets/"))
        {
            if !name.ends_with(".xml") {
                continue;
            }
            let bytes = tree::bytes(&mut self.package.zip, name)?;
            for at in memchr::memmem::find_iter(&bytes, b" s=") {
                let value = bytes.get(at + 4..).unwrap_or_default();
                let digits = value.iter().take_while(|b| b.is_ascii_digit());
                let id = digits.fold(0usize, |id, b| {
                    id.saturating_mul(10).saturating_add(usize::from(b - b'0'))
                });
                count = count.max(id.saturating_add(1).min(FORMATS));
            }
        }
        Ok(count)
    }

    // ------------------------------------------------------------------------- OpenDocument

    fn open_document(&mut self) -> Result<()> {
        const NAME: &str = "styles.xml";
        const SPACES: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
            xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
            xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
            xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
            xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\"";
        // A package that is damaged itself can have lost the styles without a word about them.
        let silent = !self.has(NAME) && !unstyled(&mut self.package, Format::Odt);
        if self.sound(NAME, "document-styles")?.is_some() || silent && !self.damaged {
            return Ok(());
        }
        let Some(content) = self.sound("content.xml", "document-content")? else {
            return Ok(());
        };
        let Ok(content) = tree::parse(&content) else {
            return Ok(());
        };
        let left = self.rest(NAME, "document-styles", 2);
        let empty = || format!("<office:document-styles {SPACES}></office:document-styles>");
        let text = left.unwrap_or_else(empty);
        let common = tree::parse(&text)?;
        let Undefined { styles, layers, .. } = Undefined::of(&common, &content)?;
        if silent && styles.is_empty() && layers.is_empty() {
            return Ok(());
        }
        let mut more = format!("<office:styles {SPACES}>");
        for (family, name) in &styles {
            let set = match *family {
                "table" => "<style:table-properties table:display=\"false\"/>",
                "table-cell" => {
                    "<style:table-cell-properties style:cell-protect=\"hidden-and-protected\"/>"
                }
                _ => "<style:text-properties text:display=\"none\"/>",
            };
            more += &format!(
                "<style:style style:name=\"{}\" style:family=\"{family}\">{set}</style:style>",
                escape(*name)
            );
        }
        more += &format!("</office:styles><office:master-styles {SPACES}><draw:layer-set>");
        for name in &layers {
            more += &format!(
                "<draw:layer draw:name=\"{}\" draw:display=\"none\"/>",
                escape(*name)
            );
        }
        more += "</draw:layer-set></office:master-styles>";
        self.replace(NAME, Some(append(&text, &more)));
        // A style of a cell hides something on a protected sheet only.
        let protected = content
            .descendants()
            .any(|n| attribute(n, "protected") == Some("true"));
        let told = styles
            .iter()
            .filter(|(family, _)| protected || *family != "table-cell");
        let told = told.map(|(_, name)| (*name).to_owned()).collect();
        self.left_out("text in a style", "a style can hide its text", &told);
        let layers = layers.into_iter().map(str::to_owned).collect();
        self.left_out("drawings on a layer", "a layer can be hidden", &layers);
        Ok(())
    }
}

/// The styles that can hide something and the layers that the content of an OpenDocument file uses
/// and nothing defines.
#[derive(Default)]
struct Undefined<'a> {
    known: HashSet<(&'a str, &'a str)>,
    styles: BTreeSet<(&'a str, &'a str)>,
    drawn: HashSet<&'a str>,
    layers: BTreeSet<&'a str>,
}

impl<'a> Undefined<'a> {
    fn of(common: &'a Document<'_>, content: &'a Document<'_>) -> Result<Self> {
        // These layers are in every drawing, and they show.
        let drawn = [
            "layout",
            "background",
            "backgroundobjects",
            "controls",
            "measurelines",
        ];
        let mut found = Self {
            drawn: drawn.into(),
            ..Self::default()
        };
        for (tree, own) in [(common, true), (content, false)] {
            for node in tree.descendants() {
                found.node(node, own);
                // Most of them are defined before they are used.
                if found.styles.len() + found.layers.len() > STYLES {
                    return Err(Error::Limit("styles without a definition", STYLES));
                }
            }
        }
        let (known, drawn) = (&found.known, &found.drawn);
        found.styles.retain(|style| !known.contains(style));
        found.layers.retain(|name| !drawn.contains(name));
        Ok(found)
    }

    fn uses(&mut self, family: &'a str, name: Option<&'a str>) {
        let hides = matches!(family, "paragraph" | "text" | "table" | "table-cell");
        if let Some(name) = name.filter(|_| hides)
            && !self.known.contains(&(family, name))
            && shipped(name).is_none()
        {
            self.styles.insert((family, name));
        }
    }

    /// `own` is whether the node stands in the part with the common styles.
    fn node(&mut self, node: Node<'a, '_>, own: bool) {
        let value = |name| attribute(node, name);
        let tag = node.tag_name().name();
        if tag == "layer" {
            self.drawn.extend(value("name"));
        } else if let Some(family) = value("family") {
            let parent = node.parent().map(|n| n.tag_name().name());
            if !own || parent == Some("styles") {
                self.known.extend(value("name").map(|name| (family, name)));
                self.uses(family, value("parent-style-name"));
            }
        } else if !own {
            // The words of a master and of a page header are in the other part.
            let family = match tag {
                "p" | "h" => "paragraph",
                "span" => "text",
                "table" => "table",
                "table-cell" | "covered-table-cell" => "table-cell",
                _ => "",
            };
            self.uses(family, value("style-name"));
            self.uses("table-cell", value("default-cell-style-name"));
            let layer = value("layer").filter(|name| !self.drawn.contains(name));
            self.layers.extend(layer);
        }
    }
}

/// The part that a relationship of this kind leads to, below `folder` unless its name is absolute.
fn related(links: &str, kind: &str, folder: &str) -> Option<String> {
    let tree = tree::parse(links).ok()?;
    let mut all = tree.root_element().children().filter(Node::is_element);
    let link = all.find(|n| {
        let own = n.attribute("Type").and_then(|t| t.rsplit('/').next());
        own == Some(kind) && n.attribute("TargetMode").is_none_or(|m| m == "Internal")
    })?;
    let target = link.attribute("Target")?;
    Some(match target.strip_prefix('/') {
        Some(absolute) => absolute.to_owned(),
        None => format!("{folder}{}", target.trim_start_matches("./")),
    })
}

/// The same with more elements before the end tag of its root.
fn append(xml: &str, more: &str) -> String {
    let (body, end) = xml.split_at(xml.rfind("</").unwrap_or(xml.len()));
    format!("{body}{more}{end}")
}

/// The complete elements at the beginning of a part that breaks off or goes on as noise, down to
/// `depth` levels below its root, as a document of its own. Nothing after the first fault counts.
fn outline(xml: &str, depth: usize) -> Option<String> {
    // The places that a reader of XML names leave out a byte order mark.
    let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let mut end = xml.len();
    // Some faults show only in a tree, which says where they are. Nothing before that place has one.
    for _ in 0..3 {
        let text = cut(&xml[..end], depth)?;
        let options = ParsingOptions {
            nodes_limit: tree::MAX_NODES,
            ..ParsingOptions::default()
        };
        let place = match Document::parse_with_options(&text, options) {
            Ok(_) => return Some(text),
            Err(error) => error.pos(),
        };
        let lines = text.split_inclusive('\n').take(place.row as usize - 1);
        let line: usize = lines.map(str::len).sum();
        let before = text[line..].chars().take(place.col as usize - 1);
        end = (line + before.map(char::len_utf8).sum::<usize>()).min(end - 1);
        while !xml.is_char_boundary(end) {
            end -= 1;
        }
    }
    None
}

/// The text up to the last complete element within `depth` levels below the root, and the end tags
/// of those that are still open there.
fn cut(xml: &str, depth: usize) -> Option<String> {
    let mut tags = Tags::new(xml, false);
    let mut open: Vec<String> = Vec::new();
    let mut kept = None;
    loop {
        let event = tags.read_event();
        let at = tags.buffer_position() as usize;
        match event {
            Ok(Event::Start(tag)) => {
                if open.is_empty() && kept.is_some() || open.len() > 255 {
                    break;
                }
                open.push(tag.name().as_ref().to_owned());
                if open.len() == 1 {
                    kept = Some((at, 1));
                }
                continue;
            }
            Ok(Event::End(tag)) => {
                if open.last().is_none_or(|name| name != tag.name().as_ref()) {
                    break;
                }
                open.pop();
                if open.is_empty() {
                    return Some(xml[..at].to_owned());
                }
            }
            Ok(Event::Empty(_)) if !open.is_empty() => {}
            Ok(Event::Text(_) | Event::CData(_) | Event::GeneralRef(_)) => continue,
            Ok(Event::Decl(_) | Event::PI(_) | Event::Comment(_)) => continue,
            // A document type can give a name another meaning.
            _ => break,
        }
        if open.len() <= depth {
            kept = Some((at, open.len()));
        }
    }
    let (end, levels) = kept?;
    let mut text = xml[..end].to_owned();
    for name in open[..levels].iter().rev() {
        text += &format!("</{name}>");
    }
    Some(text)
}

// ------------------------------------------------------------------------------------ styles

/// A style sheet from the complete styles that are left of one, and the IDs of the styles in use
/// that nobody knows. Those hide their text.
fn stylesheet(
    left: Option<String>,
    used: BTreeSet<(&'static str, String)>,
) -> Result<(String, BTreeSet<String>)> {
    let empty = || format!("<w:styles xmlns:w=\"{WORD}\"></w:styles>");
    let text = left.unwrap_or_else(empty);
    let tree = tree::parse(&text)?;
    let space = tree.root_element().tag_name().namespace().unwrap_or(WORD);
    let styles = tree.root_element().children();
    let mut known = HashSet::new();
    let mut wanted: Vec<(&str, String)> = used.into_iter().collect();
    for style in styles.filter(|n| n.tag_name().name() == "style") {
        known.insert(attribute(style, "styleId").unwrap_or_default().to_owned());
        let kind = attribute(style, "type").unwrap_or("paragraph");
        let mut sets = style.children();
        let base = sets.find(|n| n.tag_name().name() == "basedOn");
        let base = base.and_then(|n| attribute(n, "val"));
        wanted.extend(base.map(|id| (kind, id.to_owned())));
    }
    let mut unknown = BTreeSet::new();
    let mut more = String::new();
    for (kind, id) in &wanted {
        if !known.insert(id.clone()) {
            continue;
        }
        let (name, rest) = match shipped(id) {
            Some(0) => (id.clone(), String::new()),
            Some(level) => (
                format!("heading {level}"),
                format!("<w:pPr><w:outlineLvl w:val=\"{}\"/></w:pPr>", level - 1),
            ),
            None => {
                unknown.insert(id.clone());
                (id.clone(), "<w:rPr><w:vanish/></w:rPr>".into())
            }
        };
        more += &format!(
            "<w:style xmlns:w=\"{space}\" w:type=\"{kind}\" w:styleId=\"{}\">\
             <w:name w:val=\"{}\"/>{rest}</w:style>",
            escape(id),
            escape(&name)
        );
    }
    Ok((append(&text, &more), unknown))
}

/// The name of a style as OpenDocument files write it, with its spaces: `Text_20_body`.
fn spoken(name: &str) -> String {
    let mut spoken = String::new();
    let mut rest = name;
    while let Some((before, after)) = rest.split_once('_') {
        spoken += before;
        let code = after
            .split_once('_')
            .filter(|(code, _)| (2..=4).contains(&code.len()));
        let letter = code.and_then(|(code, tail)| {
            let letter = char::from_u32(u32::from_str_radix(code, 16).ok()?)?;
            (!letter.is_control()).then_some((letter, tail))
        });
        (rest, _) = match letter {
            Some((letter, tail)) => (tail, spoken.push(letter)),
            None => (after, spoken.push('_')),
        };
    }
    spoken + rest
}

/// The level of a heading, or 0 for any other style that Word or LibreOffice itself makes. Word
/// makes an ID from the name in its own language and leaves out spaces and all letters that are not
/// ASCII: `berschrift1`. IDs such as `a3` and `12`, which other languages get, say nothing. The
/// styles of form fields (`z-TopofForm`) are the only ones that Word itself hides.
fn shipped(id: &str) -> Option<u8> {
    const HEADINGS: &str = "heading berschrift titre ttulo titolo kop rubrik overskrift nagwek \
        nadpis otsikko";
    // Without digits and without the ending of a style for single letters, such as `TitleChar`.
    const OTHERS: &str = "\
        accent acronymhtml addressee appendix aufzhlungszeichen bad balloontext beschriftung \
        bibliography bibliographyheading bijschrift blocktext bodytext bodytextfirstindent \
        bodytextindent booktitle bulletsymbols cabealho caption captioncharacters cita citation \
        closing colorfulgrid colorfullist colorfulshading comma comment commentreference \
        commentsubject commenttext contents contentsheading corpodeltesto corpodetexto \
        corpotesto corpsdetexte currency darklist date default defaultparagraphfont definition \
        descripcin didascalia documentmap drawing dropcaps emailsignature emphasis encabezado \
        endnote endnoteanchor endnotereference endnotesymbol endnotetext entte envelopeaddress \
        envelopereturn error example excelbuiltinnormal fett figure figureindex \
        figureindexheading firstlineindent followedhyperlink footer footerleft footerright \
        footnote footnoteanchor footnotereference footnotesymbol footnotetext framecontents \
        funotentext funotenzeichen fuzeile geenafstand good gridtable gridtablecolorful \
        gridtabledark gridtablelight grigliatabella grilledutableau hangingindent hashtag \
        header headerandfooter headerleft headerright hervorhebung horizontalline htmlacronym \
        htmladdress htmlcite htmlcode htmldefinition htmlkeyboard htmlpreformatted htmlsample \
        htmltypewriter htmlvariable hyperlink illustration index indexheading indexlink \
        indexseparator inhopg intenseemphasis intensequote intensereference internetlink \
        intestazione keinleerraum kommentartext kopfzeile koptekst legenda lgende lightgrid \
        lightlist lightshading lijstalinea linenumber linenumbering list listbullet listcont \
        listcontents listcontinue listenabsatz listend listennummer listenumros listepuces \
        listheading listindent listnumber listparagraph liststart listtable listtablecolorful \
        listtabledark listtablelight macrotext mainindexentry marginalia mediumgrid mediumlist \
        mediumshading mention messageheader nessunaspaziatura neutral nolist normal \
        normalindent normalweb nospacing note notedebasdepage noteheading numbering \
        numberingcont numberingend numberingstart numberingsymbols objectindex \
        objectindexheading ondertitel pagenumber paragrafoelenco paragraphedeliste \
        pargrafodalista percent pidipagina pieddepage piedepgina placeholder placeholdertext \
        plaintable plaintext plattetekst preformattedtext prrafodelista quotations quote result \
        revision rodap rubies salutation sansinterligne seitenzahl semespaamento sender \
        signature sinespaciado smarthyperlink smartlink sommario sottotitolo sourcetext \
        soustitre sprechblasentext standard standardweb status strong strongemphasis subtitle \
        subtleemphasis subtlereference subttulo sumrio tabelacomgrade tabellenraster \
        tabelraster tablaconcuadrcula table tableclassic tablecolorful tablecolumns \
        tablecontemporary tablecontents tabledeffects tableelegant tablegrid tablegridlight \
        tableheading tableindex tableindexheading tablelist tablenormal tableofauthorities \
        tableoffigures tableprofessional tablesimple tablesubtle tabletheme tableweb tdc \
        teletype text textbody textbodyindent textkrper textoindependiente title tm toaheading \
        toc tocheading unresolvedmention untertitel userentry userindex userindexheading \
        variable verticalnumberingsymbols visitedinternetlink voettekst warning";
    const ENDINGS: [&str; 6] = ["char", "zchn", "carattere", "car", "teken", "tegn"];
    static KNOWN: LazyLock<[HashSet<&str>; 2]> =
        LazyLock::new(|| [HEADINGS, OTHERS].map(|list| list.split_ascii_whitespace().collect()));
    let [headings, others] = &*KNOWN;
    let name = spoken(id).to_ascii_lowercase();
    let name = name.split("-accent").next().unwrap_or_default();
    let letters: String = name.chars().filter(char::is_ascii_lowercase).collect();
    let digits: String = name.chars().filter(char::is_ascii_digit).collect();
    if headings.contains(&*letters) {
        return Some(
            digits
                .parse()
                .ok()
                .filter(|n| (1..=9).contains(n))
                .unwrap_or(0),
        );
    }
    let short = ENDINGS.iter().find_map(|end| letters.strip_suffix(end));
    let known = others.contains(&*letters)
        || short.is_some_and(|name| others.contains(name) || headings.contains(name));
    known.then_some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_complete_elements_before_a_fault_count() {
        let whole = "<?xml version=\"1.0\"?><w:a xmlns:w=\"u\">\n<w:b i=\"1\"><w:c/></w:b><w:d/><w:b i=\"é\"/></w:a>";
        assert_eq!(outline(whole, 1).as_deref(), Some(whole));
        // Where the part breaks off, how deep the elements count, and what follows the last of them
        for (place, depth, end) in [
            ("é", 1, "<w:d/></w:a>"),
            ("<w:d/>", 1, "</w:b></w:a>"),
            ("</w:b>", 1, "<w:a xmlns:w=\"u\"></w:a>"),
            ("</w:b>", 2, "<w:c/></w:b></w:a>"),
        ] {
            let text = outline(whole.split_once(place).unwrap().0, depth).unwrap();
            assert!(text.ends_with(end), "{place} gives {text}");
        }
        // An element that looks complete and is no XML ends what counts.
        let odd = whole.replace("i=\"é\"", "i=\"é\" i=\"2\"");
        assert!(outline(&odd, 1).unwrap().ends_with("<w:d/></w:a>"));
        let odd = whole.replace("<w:d/>", "<x:d/>");
        assert!(outline(&odd, 1).unwrap().ends_with("</w:b></w:a>"));
        let odd = whole.replace("<w:d/>", "</w:d>");
        assert!(outline(&odd, 1).unwrap().ends_with("</w:b></w:a>"));
        for nothing in [
            "",
            "\u{1}\u{17} no markup",
            "<!DOCTYPE a []><a><b/></a>",
            "<a/>",
        ] {
            assert_eq!(outline(nothing, 1), None, "{nothing}");
        }
        // With a byte order mark in front it is the same.
        for text in [whole, &whole[..whole.len() - 9], &odd, "<\"é\">", ""] {
            assert_eq!(outline(&format!("\u{feff}{text}"), 1), outline(text, 1));
        }
    }

    #[test]
    fn a_style_without_a_definition_hides_its_text_unless_word_makes_it() {
        let used = [
            ("paragraph", "Heading2"),
            ("paragraph", "Quiet"),
            ("character", "TitleChar"),
            ("table", "GridTable4-Accent1"),
            ("paragraph", "Child"),
        ];
        let used = used.map(|(kind, id)| (kind, id.to_owned()));
        let left = r#"<w:styles xmlns:w="u"><w:style w:type="paragraph" w:styleId="Child"><w:basedOn w:val="Lost"/></w:style></w:styles>"#;
        let (sheet, unknown) = stylesheet(Some(left.into()), used.into()).unwrap();
        assert_eq!(unknown.into_iter().collect::<Vec<_>>(), ["Lost", "Quiet"]);
        assert!(tree::parse(&sheet).is_ok(), "{sheet}");
        for part in [
            r#"w:styleId="Heading2"><w:name w:val="heading 2"/><w:pPr><w:outlineLvl w:val="1"/>"#,
            r#"w:styleId="Quiet"><w:name w:val="Quiet"/><w:rPr><w:vanish/></w:rPr>"#,
            r#"w:styleId="TitleChar"><w:name w:val="TitleChar"/></w:style>"#,
            r#"w:type="table" w:styleId="GridTable4-Accent1"><w:name w:val="GridTable4-Accent1"/></w:style>"#,
        ] {
            assert!(sheet.contains(part), "{part} in {sheet}");
        }
        assert_eq!(sheet.matches("w:styleId=\"Child\"").count(), 1);
    }

    #[test]
    fn an_attached_document_is_no_damaged_part() {
        let said = "skipped unreadable part /word/charts/chart1.xml: XML error: tag not closed";
        assert!(skipped(said));
        let said = "skipped unreadable part /word/embeddings/Sheet1.xlsx: skipped embedded \
                    package: embedded more than 0 levels deep";
        assert!(!skipped(said));
        assert!(!skipped(
            "Part of the text could not be recovered from the file."
        ));
    }

    #[test]
    fn names_of_styles_that_the_programs_make() {
        for (id, level) in [
            ("Normal", 0),
            ("Heading3", 3),
            ("berschrift1", 1),
            ("Heading_20_2", 2),
            ("Heading1Char", 0),
            ("ListBullet2", 0),
            ("E-mailSignature", 0),
            ("TableClassic1", 0),
            ("ListTable3-Accent5", 0),
            ("TOC3", 0),
            ("Text_20_body", 0),
            ("Numbering_20_1_20_Cont.", 0),
        ] {
            assert_eq!(shipped(id), Some(level), "{id}");
        }
        for id in [
            "a3",
            "1",
            "12",
            "Quiet",
            "HeadingX",
            "z-TopofForm",
            "Hidden1",
            "_20_",
            "",
        ] {
            assert_eq!(shipped(id), None, "{id}");
        }
        assert_eq!(spoken("Very_20_quiet_5f_one_2"), "Very quiet_one_2");
    }
}
