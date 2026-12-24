//! The slide graph reads a handful of XML parts from bytes the loader
//! already owns. Keep the ZIP directory and current read in Rust, so opening a
//! deck does not build a Python ZipInfo object per image, layout and theme.
//! For packages with ambiguous names or damaged entries the Python reader
//! still makes the decision and gives its own error.
//!
//! What the graph is going to ask for is known from the start, so the parts are read while the
//! loader is still at its own work.
use super::shapes::{self, Link, Shape};
use bytes::Bytes;
use pyo3::{exceptions::PyValueError, prelude::*, pybacked::PyBackedBytes, types::PyBytes};
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
};
use zip::{ZipArchive, ZipReadOptions};

enum Data {
    Python(PyBackedBytes),
    Owned(Bytes),
}

impl AsRef<[u8]> for Data {
    fn as_ref(&self) -> &[u8] {
        match self {
            Data::Python(data) => data.as_ref(),
            Data::Owned(data) => data,
        }
    }
}

#[pyclass(module = "doctwill._native", name = "_DeckArchive")]
pub(super) struct Archive {
    zip: ZipArchive<Cursor<Data>>,
    original: Option<Bytes>,
    folded: HashMap<String, usize>,
    /// What was read before anybody asked for it, by the name of the part.
    ready: HashMap<String, Ready>,
}

/// The size of a slide, layout or master, what it says of its showing, and its shapes.
type Shapes = (usize, Option<String>, Vec<Shape>);
/// The size of the main part, and the links to the slides.
type Slides = (usize, Vec<Option<String>>);
/// The size of a list of links, and the links.
type Links = (usize, Vec<Link>);

enum Ready {
    Shapes(Shapes),
    Slides(Slides),
    Links(Links),
}

impl Ready {
    fn size(&self) -> usize {
        let (Self::Shapes((size, ..)) | Self::Slides((size, _)) | Self::Links((size, _))) = self;
        *size
    }

    /// What it takes beside the texts, which are never longer than the part.
    fn room(&self) -> usize {
        match self {
            Self::Shapes((.., shapes)) => Shape::room(shapes),
            _ => 0,
        }
    }
}

/// The package of a deck for the slide graph. Where it is unusual, Python reads the file itself.
pub(super) enum Package {
    Archive(Box<Archive>),
    File(Bytes),
}

impl Package {
    /// Share the bytes of the loader. They let zipfile read a part that is damaged.
    pub fn open(file: Bytes) -> Self {
        match Archive::open(Data::Owned(file.clone()), &file) {
            Some(mut archive) => {
                archive.original = Some(file);
                Self::Archive(Box::new(archive))
            }
            None => Self::File(file),
        }
    }

    /// The same with the parts that the graph will ask for.
    pub fn ahead(file: Bytes) -> Self {
        let mut package = Self::open(file);
        if let Self::Archive(archive) = &mut package {
            archive.look_ahead();
        }
        package
    }

    /// How much it holds: the file, and what was read ahead.
    pub fn bytes(&self) -> usize {
        match self {
            Self::Archive(archive) => {
                let ready = archive.ready.values();
                let ready: usize = ready.map(|ready| ready.size() + ready.room()).sum();
                archive.original.as_ref().map_or(0, Bytes::len) + ready
            }
            Self::File(file) => file.len(),
        }
    }

    pub fn into_python(self, py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        match self {
            Self::Archive(archive) => Ok(Bound::new(py, *archive)?.into_any()),
            Self::File(file) => Ok(PyBytes::new(py, &file).into_any()),
        }
    }
}

/// The part that a link of a part in `folder` leads to, if it is written in the usual way.
fn target(folder: &str, link: &Link) -> Option<String> {
    let (_, _, to, outside) = link;
    let mut names: Vec<&str> = match to.strip_prefix('/') {
        Some(_) => Vec::new(),
        None => folder.split('/').filter(|name| !name.is_empty()).collect(),
    };
    for name in to.split('/') {
        match name {
            "" | "." => {}
            ".." => drop(names.pop()?),
            name => names.push(name),
        }
    }
    (!outside && !names.is_empty()).then(|| names.join("/"))
}

impl Archive {
    fn open(data: Data, raw: &[u8]) -> Option<Self> {
        let zip = ZipArchive::new(Cursor::new(data)).ok()?;
        if zip.has_duplicate_names() || !zip.comment().is_empty() || zip.offset() != 0 {
            return None;
        }
        let mut folded = HashMap::new();
        let mut previous = None;
        for (i, name) in zip.file_names_raw().enumerate() {
            // Python decodes legacy names with its own code page and
            // interprets a null byte as the end of a name.
            if !name.is_ascii() || name.contains(&0) || name.contains(&b'\\') {
                return None;
            }
            // Only handle ordinary ZIP 2.0 entries in physical order.
            // The central header's byte 6 is the required ZIP version.
            let part = zip.by_index_data(i).ok()?;
            let header = usize::try_from(part.central_header_start()).ok()?;
            if *raw.get(header.checked_add(6)?)? > 20
                || part.flags().as_u16() & !0x80e != 0
                || previous.is_some_and(|pos| pos >= part.header_start())
                || part.name().ok()?.as_bytes() != name
            {
                return None;
            }
            previous = Some(part.header_start());
            if name.iter().any(u8::is_ascii_uppercase) {
                let key = std::str::from_utf8(name).ok()?.to_ascii_lowercase();
                folded.entry(key).or_insert(i);
            }
        }
        Some(Self {
            zip,
            original: None,
            folded,
            ready: HashMap::new(),
        })
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.zip.index_for_name_raw(name.as_bytes()).or_else(|| {
            // An exact lower-case name wins over a folded alias too.
            let lower = name.to_lowercase();
            self.zip
                .index_for_name_raw(lower.as_bytes())
                .or_else(|| self.folded.get(&lower).copied())
        })
    }

    fn read(&mut self, at: usize, limit: u64) -> Option<Vec<u8>> {
        // As in zipfile, the data must end before the next header.
        let end = if at + 1 < self.zip.len() {
            self.zip.by_index_data(at + 1).ok()?.header_start()
        } else {
            self.zip.central_directory_start()
        };
        let options = ZipReadOptions::new().enforce_header_consistency(true);
        let file = self.zip.by_index_with_options(at, options).ok()?;
        let size = file.size();
        if size > limit || file.data_start()?.checked_add(file.compressed_size())? > end {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(size.saturating_add(1))
            .read_to_end(&mut bytes)
            .ok()?;
        (bytes.len() as u64 == size).then_some(bytes)
    }

    fn shapes(&mut self, name: &str, limit: u64) -> Option<Shapes> {
        let bytes = self.read(self.index(name)?, limit)?;
        let (show, shapes) = shapes::of_slide(&bytes)?;
        Some((bytes.len(), show, shapes))
    }

    fn slides(&mut self, name: &str, limit: u64) -> Option<Slides> {
        let bytes = self.read(self.index(name)?, limit)?;
        Some((bytes.len(), shapes::slides(&bytes)?))
    }

    fn links(&mut self, name: &str, limit: u64) -> Option<Links> {
        let bytes = self.read(self.index(name)?, limit)?;
        Some((bytes.len(), shapes::links(&bytes)?))
    }

    /// What was read ahead of a part, for the first who asks.
    fn known(&mut self, name: &str, limit: u64) -> Option<Ready> {
        let ready = self.ready.remove(name)?;
        (ready.size() as u64 <= limit).then_some(ready)
    }

    /// Read what `_deck.py` is going to ask for: the slides, and the layout and master that give a
    /// place to a shape without one. What is not found this way is read when it is asked for.
    fn look_ahead(&mut self) {
        /// One deck in a thousand has more.
        const MOST: u64 = 32 << 20;
        let mut ahead = Ahead {
            archive: self,
            seen: HashSet::new(),
            left: MOST,
        };
        let Some(main) = ahead.linked("", "officeDocument") else {
            return;
        };
        let read = |own: &mut Self, name: &_, most| own.slides(name, most).map(Ready::Slides);
        let Some(Ready::Slides((_, slides))) = ahead.first(&main, read) else {
            return;
        };
        let slides = slides.clone();
        let Some((folder, links)) = ahead.links(&main) else {
            return;
        };
        let mut parts = HashMap::new();
        for link in links {
            if let Some(part) = target(folder, link) {
                parts.entry(link.0.clone()).or_insert(part);
            }
        }
        let read = |own: &mut Self, name: &_, most| own.shapes(name, most).map(Ready::Shapes);
        for id in slides.into_iter().flatten() {
            let mut part = parts.remove(&id);
            // The slide, its layout and the master of that.
            for next in ["slideLayout", "slideMaster", ""] {
                let Some(name) = part.take() else { break };
                let Some(Ready::Shapes((_, _, shapes))) = ahead.first(&name, read) else {
                    break;
                };
                if !next.is_empty() && shapes.iter().any(Shape::placeless) {
                    part = ahead.linked(&name, next);
                }
            }
        }
    }
}

struct Ahead<'a> {
    archive: &'a mut Archive,
    /// The parts that were looked at, whatever came of it, by their places in the directory.
    seen: HashSet<usize>,
    /// No more than this many bytes of parts are read ahead, together with the room for their shapes:
    /// all of that waits until the loader has read the last slide.
    left: u64,
}

impl Ahead<'_> {
    /// What a part says, if this is the first look at it: a part is read ahead once, whoever links
    /// to it and however its name is written.
    fn first(
        &mut self,
        name: &str,
        read: impl Fn(&mut Archive, &str, u64) -> Option<Ready>,
    ) -> Option<&Ready> {
        const PART: u64 = 64 << 20;
        let at = self.archive.index(name)?;
        if !self.seen.insert(at) {
            return None;
        }
        let size = self.archive.zip.by_index_data(at).ok()?.size();
        self.left = self.left.checked_sub(size)?;
        let found = read(self.archive, name, PART)?;
        self.left = self.left.saturating_sub(found.room() as u64);
        self.archive.ready.insert(name.into(), found);
        self.archive.ready.get(name)
    }

    /// The links of a part, and the folder that they start from.
    fn links<'a>(&mut self, part: &'a str) -> Option<(&'a str, &[Link])> {
        let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
        let within = if folder.is_empty() { "" } else { "/" };
        let list = format!("{folder}{within}_rels/{file}.rels");
        let read = |own: &mut Archive, name: &_, most| own.links(name, most).map(Ready::Links);
        match self.first(&list, read)? {
            Ready::Links((_, links)) => Some((folder, links)),
            _ => None,
        }
    }

    /// The part that the first link of this kind leads to.
    fn linked(&mut self, part: &str, kind: &str) -> Option<String> {
        const KINDS: [&str; 2] = [
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/",
            "http://purl.oclc.org/ooxml/officeDocument/relationships/",
        ];
        let (folder, links) = self.links(part)?;
        let mut links = links.iter();
        let link = links.find(|link| {
            let mut kinds = KINDS.iter().filter_map(|space| link.1.strip_prefix(space));
            kinds.any(|own| own == kind)
        })?;
        target(folder, link)
    }
}

#[pymethods]
impl Archive {
    #[new]
    fn new(py: Python<'_>, data: &Bound<'_, PyBytes>) -> PyResult<Self> {
        let raw = data.as_bytes();
        let owned = Data::Python(data.extract()?);
        crate::stream::detach(py, || Self::open(owned, raw))?
            .ok_or_else(|| PyValueError::new_err("Use the original ZIP reader"))
    }

    fn _original<'py>(&self, py: Python<'py>) -> Option<Bound<'py, PyBytes>> {
        self.original.as_ref().map(|data| PyBytes::new(py, data))
    }

    fn __contains__(&self, name: &str) -> bool {
        // Exact or already folded names are used when choosing whether
        // to unquote a relationship target.
        self.zip.index_for_name_raw(name.as_bytes()).is_some() || self.folded.contains_key(name)
    }

    fn read_part<'py>(
        &mut self,
        py: Python<'py>,
        name: &str,
        limit: u64,
    ) -> PyResult<Option<Bound<'py, PyBytes>>> {
        let Some(at) = self.index(name) else {
            return Ok(None);
        };
        let bytes = crate::stream::detach(py, || self.read(at, limit))?;
        Ok(bytes.map(|bytes| PyBytes::new(py, &bytes)))
    }

    /// The size of an XML part, and the part without what the slide graph never looks at. Nothing
    /// if a parser has to see the whole part.
    fn read_outline<'py>(
        &mut self,
        py: Python<'py>,
        name: &str,
        limit: u64,
    ) -> PyResult<Option<(usize, Bound<'py, PyBytes>)>> {
        let Some(at) = self.index(name) else {
            return Ok(None);
        };
        let result = crate::stream::detach(py, || {
            let bytes = self.read(at, limit)?;
            Some((bytes.len(), super::outline::outline(&bytes)?))
        })?;
        Ok(result.map(|(size, kept)| (size, PyBytes::new(py, &kept))))
    }

    /// The size of a slide, layout or master, whether it shows, and its shapes. Nothing if a parser
    /// has to see the part.
    fn read_shapes(&mut self, py: Python<'_>, name: &str, limit: u64) -> PyResult<Option<Shapes>> {
        crate::stream::detach(py, || match self.known(name, limit) {
            Some(Ready::Shapes(shapes)) => Some(shapes),
            _ => self.shapes(name, limit),
        })
    }

    /// The size of the main part, and the links to the slides. Nothing if a parser has to see it.
    fn read_slides(&mut self, py: Python<'_>, name: &str, limit: u64) -> PyResult<Option<Slides>> {
        crate::stream::detach(py, || match self.known(name, limit) {
            Some(Ready::Slides(slides)) => Some(slides),
            _ => self.slides(name, limit),
        })
    }

    /// The size of a list of links, and the links. Nothing if a parser has to see the list.
    fn read_links(&mut self, py: Python<'_>, name: &str, limit: u64) -> PyResult<Option<Links>> {
        crate::stream::detach(py, || match self.known(name, limit) {
            Some(Ready::Links(links)) => Some(links),
            _ => self.links(name, limit),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, io::Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    const TYPE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const NAMES: &str = r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

    fn links(all: &[(&str, &str, &str)]) -> String {
        let link = |(id, kind, to): &(&str, &str, &str)| {
            format!(r#"<Relationship Id="{id}" Type="{TYPE}/{kind}" Target="{to}"/>"#)
        };
        let all: String = all.iter().map(link).collect();
        format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{all}</Relationships>"#
        )
    }

    /// A slide, layout or master with a title that has a place of its own or none.
    fn with_title(root: &str, placed: bool) -> String {
        let place = if placed {
            r#"<a:xfrm><a:off x="1" y="2"/><a:ext cx="3" cy="4"/></a:xfrm>"#
        } else {
            ""
        };
        format!(
            r#"<p:{root} {NAMES}><p:cSld><p:spTree><p:sp><p:nvSpPr><p:cNvPr id="2" name="T"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr>{place}</p:spPr></p:sp></p:spTree></p:cSld></p:{root}>"#
        )
    }

    fn package(parts: &[(&str, String)]) -> Archive {
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in parts {
            out.start_file(*name, SimpleFileOptions::default()).unwrap();
            out.write_all(text.as_bytes()).unwrap();
        }
        let file = Bytes::from(out.finish().unwrap().into_inner());
        match Package::ahead(file) {
            Package::Archive(archive) => *archive,
            Package::File(_) => panic!("an unusual package"),
        }
    }

    /// Four slides. The second has no place for its title and stands in the list twice, the layout of
    /// the third is not there, and the fourth stands behind the same layout as the second.
    fn deck() -> Vec<(&'static str, String)> {
        let ids = ["s1", "s2", "s3", "s2", "s4", "s9"];
        let ids: String = (ids.iter().map(|id| format!(r#"<p:sldId r:id="{id}"/>"#))).collect();
        vec![
            (
                "_rels/.rels",
                links(&[("d", "officeDocument", "ppt/show.xml")]),
            ),
            (
                "ppt/show.xml",
                format!("<p:presentation {NAMES}><p:sldIdLst>{ids}</p:sldIdLst></p:presentation>"),
            ),
            (
                "ppt/_rels/show.xml.rels",
                links(&[
                    ("s1", "slide", "slides/one.xml"),
                    ("s2", "slide", "/ppt/slides/two.xml"),
                    ("s3", "slide", "./slides/three.xml"),
                    ("s4", "slide", "slides/../slides/four.xml"),
                ]),
            ),
            ("ppt/slides/one.xml", with_title("sld", true)),
            ("ppt/slides/two.xml", with_title("sld", false)),
            ("ppt/slides/three.xml", with_title("sld", false)),
            ("ppt/slides/four.xml", with_title("sld", false)),
            (
                "ppt/slides/_rels/one.xml.rels",
                links(&[("l", "slideLayout", "../layouts/unasked.xml")]),
            ),
            (
                "ppt/slides/_rels/two.xml.rels",
                links(&[
                    ("n", "notesSlide", "../n.xml"),
                    ("l", "slideLayout", "../layouts/a.xml"),
                ]),
            ),
            (
                "ppt/slides/_rels/three.xml.rels",
                links(&[("l", "slideLayout", "../layouts/gone.xml")]),
            ),
            (
                "ppt/slides/_rels/four.xml.rels",
                links(&[("l", "slideLayout", "../layouts/A.xml")]),
            ),
            ("ppt/layouts/unasked.xml", with_title("sldLayout", false)),
            ("ppt/layouts/a.xml", with_title("sldLayout", false)),
            (
                "ppt/layouts/_rels/a.xml.rels",
                links(&[("m", "slideMaster", "../masters/m.xml")]),
            ),
            ("ppt/masters/m.xml", with_title("sldMaster", true)),
        ]
    }

    #[test]
    fn a_link_leads_to_a_part() {
        for (folder, to, part) in [
            ("ppt", "slides/slide1.xml", Some("ppt/slides/slide1.xml")),
            ("ppt/slides", "../layouts/a.xml", Some("ppt/layouts/a.xml")),
            (
                "ppt/slides",
                "/ppt/./layouts//a.xml",
                Some("ppt/layouts/a.xml"),
            ),
            ("", "ppt/show.xml", Some("ppt/show.xml")),
            ("ppt", "../../show.xml", None),
            ("ppt", "..", None),
            ("ppt", "/", None),
        ] {
            let link = |outside| ("x".into(), String::new(), to.into(), outside);
            assert_eq!(
                target(folder, &link(false)).as_deref(),
                part,
                "{folder} {to}"
            );
            assert_eq!(target(folder, &link(true)), None);
        }
    }

    #[test]
    fn what_the_graph_asks_for_is_read_ahead() {
        let parts = deck();
        let mut ahead = package(&parts);
        let mut names: Vec<_> = ahead.ready.keys().cloned().collect();
        names.sort();
        let not = ["ppt/slides/_rels/one.xml.rels", "ppt/layouts/unasked.xml"];
        let mut wanted: Vec<_> = parts.iter().map(|part| part.0).collect();
        wanted.retain(|name| !not.contains(name));
        wanted.sort();
        assert_eq!(names, wanted);

        // What was read ahead is given once, and only where it is not too large.
        let size = with_title("sld", false).len();
        let title = |ready| match ready {
            Some(Ready::Shapes((size, _, shapes))) => {
                Some((size, shapes.len(), shapes[0].placeless()))
            }
            _ => None,
        };
        let known = ahead.known("ppt/slides/two.xml", size as u64);
        assert_eq!(title(known), Some((size, 1, true)));
        assert!(ahead.known("ppt/slides/two.xml", size as u64).is_none());
        assert!(
            ahead
                .known("ppt/slides/four.xml", size as u64 - 1)
                .is_none()
        );
        let again = ahead.shapes("ppt/slides/two.xml", size as u64);
        assert_eq!(title(again.map(Ready::Shapes)), Some((size, 1, true)));
    }

    #[test]
    fn a_part_is_read_ahead_once() {
        let count = Cell::new(0);
        let read = |archive: &mut Archive, name: &_, limit| {
            count.set(count.get() + 1);
            archive.shapes(name, limit).map(Ready::Shapes)
        };
        // Two thousand links to a slide that cannot be read, each with its name written in another way.
        let name = |n: usize| -> String {
            let letters = ('a'..='k').enumerate();
            let letters = letters.map(|(bit, c)| match n >> bit & 1 {
                1 => c.to_ascii_uppercase(),
                _ => c,
            });
            letters.collect()
        };
        let mut archive = package(&[(&name(0), "<no end".into())]);
        let mut ahead = Ahead {
            archive: &mut archive,
            seen: HashSet::new(),
            left: 100,
        };
        for n in 0..2000 {
            assert!(ahead.first(&name(n), read).is_none());
        }
        assert_eq!((count.get(), ahead.left), (1, 93));
    }

    #[test]
    fn so_many_shapes_wait_and_no_more() {
        // The shortest shapes that there are take most room.
        let shapes = "<p:sp/><p:grpSp><p:sp/></p:grpSp>".repeat(5000);
        let slide =
            format!("<p:sld {NAMES}><p:cSld><p:spTree>{shapes}</p:spTree></p:cSld></p:sld>");
        let parts = ["one", "two", "three"].map(|name| (name, slide.clone()));
        let mut archive = package(&parts);
        let (size, room) = (slide.len() as u64, 15_000 * size_of::<Shape>() as u64);
        let mut ahead = Ahead {
            archive: &mut archive,
            seen: HashSet::new(),
            left: 2 * size + room,
        };
        let read = |own: &mut Archive, name: &_, most| own.shapes(name, most).map(Ready::Shapes);
        assert!(ahead.first("one", read).is_some());
        assert_eq!(ahead.left, size);
        assert!(ahead.first("two", read).is_some());
        assert_eq!(ahead.left, 0);
        assert!(ahead.first("three", read).is_none());
        let Some(Ready::Shapes((.., shapes))) = archive.known("one", size) else {
            panic!("the part is there");
        };
        assert_eq!((shapes.len(), shapes.capacity()), (10_000, 10_000));
    }
}
