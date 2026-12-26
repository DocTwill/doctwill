//! Corrections for the PDF library, as an update in memory.
//!
//! PDF allows a file to grow by appended objects that replace earlier ones.
//! Where the library would misread a part of a file, append the same content
//! in a form it reads correctly and open that copy. The file on disk, its
//! bytes and the hash reported to the caller stay those of the original.
use doctwill_pdf::{
    PdfDocument,
    encryption::{EncryptionHandler, EncryptionWriteHandler},
    object::{Dict, Object, ObjectRef},
};
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Cursor, Result, Write};

#[cfg(test)]
mod short_rc4;

/// So many bytes can be written for one document, or for a larger one eight times
/// its own. Its pages can share what they draw and list, and each page that is
/// written gets some of it for itself.
const MOST: usize = 512 << 20;

/// The first number for new objects. A file has at most 8,388,607 (ISO 32000-1,
/// Annex C), and one that is damaged names some that it does not have. None of
/// them may turn up as something else. The key of an encrypted object is made of
/// the three lowest bytes of its number, and these are no more.
const FIRST: u32 = 1 << 23;

/// Encrypted files open without a password or not at all.
struct Cipher {
    reader: EncryptionHandler,
    writer: EncryptionWriteHandler,
}

impl Cipher {
    /// None when the file encrypts nothing but its attachments.
    fn of(reader: EncryptionHandler) -> Option<Self> {
        let key = reader.encryption_key()?.to_vec();
        let writer = EncryptionWriteHandler::from_key(key, reader.algorithm(), true);
        Some(Self { reader, writer })
    }
}

/// Objects to append to a document.
pub(super) struct Update<'a> {
    pub pdf: &'a PdfDocument,
    cipher: Option<Cipher>,
    tail: Vec<u8>,
    offsets: BTreeMap<u32, (ObjectRef, usize)>,
    /// Where the data of each appended stream lies in the tail.
    streams: Vec<(ObjectRef, std::ops::Range<usize>)>,
    next: u32,
    /// Dictionaries that change once more with each page that names them. They
    /// are written at the end.
    open: BTreeMap<u32, (ObjectRef, Dict)>,
    /// The objects made of parts of others, by the address of their entries.
    apart: HashMap<usize, (Dict, ObjectRef)>,
    /// The contents of pages that were written, by two hashes.
    contents: HashMap<[u64; 2], ObjectRef>,
    /// An object was to be written in two ways.
    broken: bool,
}

impl<'a> Update<'a> {
    /// None when the key of an encrypted file is not known.
    pub fn new(pdf: &'a PdfDocument) -> Option<Self> {
        let cipher = match pdf.is_encrypted() {
            true => Cipher::of(pdf.update_cipher()?),
            false => None,
        };
        Some(Self {
            pdf,
            cipher,
            tail: Vec::new(),
            offsets: BTreeMap::new(),
            streams: Vec::new(),
            next: FIRST,
            open: BTreeMap::new(),
            apart: HashMap::new(),
            contents: HashMap::new(),
            broken: false,
        })
    }

    /// The decoded content of a stream in the document.
    pub fn stream(&self, id: ObjectRef) -> Option<Vec<u8>> {
        if !self.pdf.is_encrypted()
            && let Some(form) = self.pdf.known_form(id)
        {
            return Some(form.to_vec());
        }
        let object = self.pdf.load_object(id).ok()?;
        match &self.cipher {
            Some(cipher) => object.decode_stream_data_with_decryption(
                Some(&|data| cipher.reader.decrypt_stream(data, id.id, id.r#gen.into())),
                id.id,
                id.r#gen.into(),
            ),
            None => object.decode_stream_data(),
        }
        .ok()
    }

    /// Raw bytes before decoding with a smaller output limit. Direct
    /// streams have no object key.
    pub fn decrypted<'b>(
        &self,
        id: Option<ObjectRef>,
        data: &'b [u8],
    ) -> Option<std::borrow::Cow<'b, [u8]>> {
        match (&self.cipher, id) {
            (Some(cipher), Some(id)) => cipher
                .reader
                .decrypt_stream(data, id.id, id.r#gen.into())
                .ok()
                .map(Into::into),
            _ => Some(data.into()),
        }
    }

    /// Bytes to append so far.
    pub fn len(&self) -> usize {
        self.tail.len()
    }

    /// Whether no other page can be written.
    pub fn is_full(&self) -> bool {
        self.tail.len() > MOST.max(self.pdf.source_bytes.len().saturating_mul(8))
    }

    pub fn replace(&mut self, id: ObjectRef, object: &Object) {
        self.broken |= self.open.contains_key(&id.id);
        self.tail.push(b'\n');
        let start = self.pdf.source_bytes.len() + self.tail.len();
        self.offsets.insert(id.id, (id, start));
        // Writing to memory cannot fail.
        let _ = self.write(id, object);
    }

    pub fn replace_stream(&mut self, id: ObjectRef, data: Vec<u8>) {
        let dict = Default::default();
        self.replace(
            id,
            &Object::Stream {
                dict,
                data: data.into(),
            },
        );
    }

    /// The reference to a new object.
    pub fn add(&mut self, object: &Object) -> ObjectRef {
        let id = self.reserve();
        self.replace(id, object);
        id
    }

    fn reserve(&mut self) -> ObjectRef {
        // Those of an earlier update
        while self.pdf.lists_object(self.next) {
            self.next += 1;
        }
        self.next += 1;
        ObjectRef::new(self.next - 1, 0)
    }

    /// The content of a page. Many pages can have the same.
    pub fn content(&mut self, data: Vec<u8>) -> Object {
        let mut hash = DefaultHasher::new();
        data.hash(&mut hash);
        let first = hash.finish();
        hash.write_u8(1);
        let key = [first, hash.finish()];
        let id = self.contents.get(&key).copied().unwrap_or_else(|| {
            let dict = Default::default();
            let data = data.into();
            let id = self.add(&Object::Stream { dict, data });
            self.contents.insert(key, id);
            id
        });
        Object::Reference(id)
    }

    /// Make an object of a dictionary that stands in another one, a single one
    /// for all that share it. Pages can have their resources from the node above
    /// them.
    pub fn set_apart(&mut self, owner: &mut Dict, key: &str) {
        let Some(Object::Dictionary(own)) = owner.get(key) else {
            return;
        };
        let id = match self.apart.get(&own.address()) {
            Some((_, id)) => *id,
            None => {
                let own = own.clone();
                let id = self.reserve();
                self.open.insert(id.id, (id, own.clone()));
                self.apart.insert(own.address(), (own, id));
                id
            }
        };
        owner.insert(key.into(), Object::Reference(id));
    }

    /// Let a page or form draw these forms, too. Others can share the list of
    /// its forms, or all its resources, so nobody may use the new names in
    /// another way.
    pub fn let_draw(&mut self, owner: &mut Dict, forms: Vec<(String, ObjectRef)>) -> Option<()> {
        self.let_use(owner, "XObject", forms)
    }

    /// The same for objects of another kind, such as fonts.
    pub fn let_use(
        &mut self,
        owner: &mut Dict,
        kind: &str,
        objects: Vec<(String, ObjectRef)>,
    ) -> Option<()> {
        let own = owner.get_mut("Resources")?;
        let place = own.as_reference();
        let list = self.entries(own)?;
        let list = list.get(kind).and_then(Object::as_reference);
        let entries = match (list, place) {
            (Some(list), _) => self.change(list)?,
            (None, Some(place)) => part(self.change(place)?, kind)?,
            (None, None) => match own {
                Object::Dictionary(own) => part(own, kind)?,
                _ => return None,
            },
        };
        let objects = objects.into_iter();
        entries.extend(objects.map(|(name, id)| (name, Object::Reference(id))));
        Some(())
    }

    /// The entries of a dictionary as they are now.
    fn entries(&self, object: &Object) -> Option<Dict> {
        let known = |id: ObjectRef| Some(self.open.get(&id.id)?.1.clone());
        let known = object.as_reference().and_then(known);
        known.or_else(|| self.pdf.held(object).ok()?.entries().cloned())
    }

    /// A dictionary that is written once, however often it changes. None if it
    /// is none, or if another object was written in its place.
    fn change(&mut self, id: ObjectRef) -> Option<&mut Dict> {
        if !self.open.contains_key(&id.id) {
            let Object::Dictionary(entries) = self.pdf.load_object(id).ok()? else {
                return None;
            };
            if self.offsets.contains_key(&id.id) {
                return None;
            }
            self.open.insert(id.id, (id, entries));
        }
        self.open.get_mut(&id.id).map(|(_, entries)| entries)
    }

    fn write(&mut self, id: ObjectRef, object: &Object) -> Result<()> {
        let (number, generation) = (id.id, id.r#gen);
        writeln!(self.tail, "{number} {generation} obj")?;
        let seal = |text: &[u8]| match &self.cipher {
            Some(cipher) => cipher.writer.encrypt_string(text, number, generation),
            None => text.to_vec(),
        };
        let Object::Stream { dict, data } = object else {
            write_object(&mut self.tail, object, &seal)?;
            return self.tail.write_all(b"\nendobj\n");
        };
        let data = match &self.cipher {
            Some(cipher) => cipher.writer.encrypt_stream(data, number, generation),
            None => data.to_vec(),
        };
        let mut dict = dict.clone();
        dict.insert("Length".into(), Object::Integer(data.len() as i64));
        write_object(&mut self.tail, &Object::Dictionary(dict), &seal)?;
        self.tail.extend(b"\nstream\n");
        let start = self.tail.len();
        self.tail.extend(data);
        self.streams.push((id, start..self.tail.len()));
        self.tail.write_all(b"\nendstream\nendobj\n")
    }

    fn table(&mut self) -> Result<()> {
        // Without a usable table the library scans the file, and the last
        // definition of an object counts.
        let source = &self.pdf.source_bytes;
        let (Ok(previous), Some(trailer)) = (
            doctwill_pdf::xref::find_xref_offset(&mut Cursor::new(source)),
            self.pdf.trailer().as_dict(),
        ) else {
            return Ok(());
        };
        let start = source.len() + self.tail.len();
        let out = &mut self.tail;
        out.extend(b"xref\n");
        for (id, offset) in self.offsets.values() {
            write!(out, "{} 1\n{offset:010} {:05} n \n", id.id, id.r#gen)?;
        }
        write!(out, "trailer\n<</Size {}", self.next)?;
        for key in ["Root", "Info", "Encrypt", "ID"] {
            if let Some(value) = trailer.get(key) {
                write!(out, "/{key} ")?;
                write_object(out, value, &<[u8]>::to_vec)?;
            }
        }
        write!(out, "/Prev {previous}>>\nstartxref\n{start}\n%%EOF\n")
    }

    /// The corrected document, if it has the same pages and holds every
    /// appended stream.
    pub fn open(self, pages: usize) -> Option<PdfDocument> {
        self.reopen(pages, None)
    }

    /// Like `open`, for an update that writes no part of a font. What was read
    /// stays known, except for the objects that are written, and the first
    /// document forgets it.
    pub fn open_pages(self, pages: usize) -> Option<PdfDocument> {
        self.reopen(pages, Some(true))
    }

    /// Like `open_pages`, for an update of fonts.
    pub fn open_fonts(self, pages: usize) -> Option<PdfDocument> {
        self.reopen(pages, Some(false))
    }

    fn reopen(mut self, pages: usize, fonts: Option<bool>) -> Option<PdfDocument> {
        for (id, entries) in std::mem::take(&mut self.open).into_values() {
            self.replace(id, &Object::Dictionary(entries));
        }
        if self.broken {
            return None;
        }
        // A branch read up to the physical end would cease to resolve
        // when our first edit follows it. Keep its original child order.
        if let Some(id) = self.pdf.cut_page_branch()
            && !self.offsets.contains_key(&id.id)
        {
            self.replace(id, &self.pdf.load_object(id).ok()?);
        }
        // With a lost xref the page tree may only have been recovered
        // inside an object stream. Otherwise the next scan can mistake
        // the leaves we just wrote for the entire document.
        if self.pdf.xref_reconstructed()
            && let Some(tree) = super::pdf_upright::page_tree(self.pdf)
            && !self.pdf.lists_object(tree.id)
        {
            let catalog = self.pdf.trailer().as_dict()?.get("Root")?.as_reference()?;
            for id in [tree, catalog] {
                if !self.pdf.lists_object(id.id) && !self.offsets.contains_key(&id.id) {
                    let node = self.pdf.load_object(id).ok()?;
                    node.as_dict()?;
                    self.replace(id, &node);
                }
            }
        }
        self.table().ok()?;
        let copy = [&self.pdf.source_bytes[..], &self.tail].concat();
        let copy = PdfDocument::from_bytes(copy).ok()?;
        copy.inherit_page_checks(self.pdf);
        if let Some(fonts) = fonts {
            let written = self.offsets.keys().copied().collect();
            copy.take_over(self.pdf, &written, fonts);
        }
        let complete = copy.page_count().is_ok_and(|n| n == pages)
            && self.streams.iter().all(|(id, data)| {
                matches!(copy.load_object(*id), Ok(Object::Stream { data: stored, .. })
                    if stored[..] == self.tail[data.clone()])
            });
        complete.then_some(copy)
    }
}

/// The forms and pictures that stand in resources, or the objects of another kind.
fn part<'a>(resources: &'a mut Dict, kind: &str) -> Option<&'a mut Dict> {
    let list = resources.entry(kind.into());
    match list.or_insert_with(|| Object::Dictionary(Dict::default())) {
        Object::Dictionary(list) => Some(list),
        _ => None,
    }
}

fn write_object(out: &mut Vec<u8>, object: &Object, seal: &dyn Fn(&[u8]) -> Vec<u8>) -> Result<()> {
    match object {
        Object::Null => out.write_all(b"null"),
        Object::Boolean(v) => write!(out, "{v}"),
        Object::Integer(v) => write!(out, "{v}"),
        Object::Real(v) => write!(out, "{v}"),
        Object::Name(name) => {
            out.push(b'/');
            for &c in name.as_bytes() {
                if c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_' | b'+') {
                    out.push(c);
                } else {
                    write!(out, "#{c:02X}")?;
                }
            }
            Ok(())
        }
        Object::String(text) => {
            out.push(b'<');
            for c in seal(text) {
                write!(out, "{c:02X}")?;
            }
            out.push(b'>');
            Ok(())
        }
        Object::Array(items) => {
            out.push(b'[');
            for item in items {
                write_object(out, item, seal)?;
                out.push(b' ');
            }
            out.push(b']');
            Ok(())
        }
        Object::Dictionary(entries) | Object::Stream { dict: entries, .. } => {
            out.extend(b"<<");
            for (key, value) in entries {
                write_object(out, &Object::Name(key.clone()), seal)?;
                out.push(b' ');
                write_object(out, value, seal)?;
            }
            out.extend(b">>");
            Ok(())
        }
        Object::Reference(id) => write!(out, "{} {} R", id.id, id.r#gen),
    }
}

#[cfg(test)]
pub(super) mod sample {
    use super::*;
    use doctwill_pdf::encryption::{Algorithm, EncryptDictBuilder, compute_encryption_key};

    const ID: &[u8] = b"sixteen byte key";

    /// A file of these objects. The first one is the catalog.
    pub fn plain(objects: &[String]) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut places = String::new();
        for (i, body) in objects.iter().enumerate() {
            places += &format!("{:010} 00000 n \n", out.len());
            write!(out, "{} 0 obj\n{body}\nendobj\n", i + 1).unwrap();
        }
        let (table, size) = (out.len(), objects.len() + 1);
        write!(
            out,
            "xref\n0 {size}\n0000000000 65535 f \n{places}trailer\n\
             <</Size {size}/Root 1 0 R>>\nstartxref\n{table}\n%%EOF\n"
        )
        .unwrap();
        out
    }

    pub fn open(objects: &[String]) -> PdfDocument {
        PdfDocument::from_bytes(plain(objects)).unwrap()
    }

    /// A file whose pages have these entries and contents. The objects follow
    /// with the number 3.
    pub fn pages(pages: &[(String, String)], objects: &[String]) -> PdfDocument {
        PdfDocument::from_bytes(file(pages, objects)).unwrap()
    }

    /// The bytes of such a file.
    pub fn file(pages: &[(String, String)], objects: &[String]) -> Vec<u8> {
        let first = 3 + objects.len();
        let kids = (0..pages.len()).map(|i| format!("{} 0 R ", first + 2 * i));
        let kids: String = kids.collect();
        let mut all = vec![
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            format!("<</Type/Pages/Kids[{kids}]/Count {}>>", pages.len()),
        ];
        all.extend_from_slice(objects);
        for (i, (entries, content)) in pages.iter().enumerate() {
            let contents = first + 2 * i + 1;
            all.push(format!(
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents {contents} 0 R{entries}>>"
            ));
            all.push(stream("", content));
        }
        plain(&all)
    }

    pub fn stream(entries: &str, data: &str) -> String {
        let size = data.len();
        format!("<<{entries}/Length {size}>>\nstream\n{data}\nendstream")
    }

    /// A file with one page that opens without a password. Streams are given
    /// with their number and generation.
    pub fn encrypted(
        algorithm: Algorithm,
        page: &str,
        content: &str,
        objects: &[(u32, &str)],
        streams: &[(u32, u16, &str)],
    ) -> Vec<u8> {
        let build = EncryptDictBuilder::new(algorithm).owner_password(b"owner");
        let (lock, key) = build.build_with_key(ID).unwrap();
        let key = key.unwrap_or_else(|| {
            let (owner, bits) = (&lock.owner_password, lock.permissions);
            let size = algorithm.key_length();
            compute_encryption_key(b"", owner, bits, ID, lock.revision, size, true).unwrap()
        });
        let writer = EncryptionWriteHandler::from_key(key, algorithm, true);
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        let page =
            format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 300]/Contents 4 0 R{page}>>");
        let mut bodies = vec![
            (1, "<</Type/Catalog/Pages 2 0 R>>"),
            (2, "<</Type/Pages/Kids[3 0 R]/Count 1>>"),
            (3, page.as_str()),
        ];
        bodies.extend(objects);
        for (number, body) in bodies {
            offsets.push((number, 0, out.len()));
            write!(out, "{number} 0 obj\n{body}\nendobj\n").unwrap();
        }
        for &(number, generation, body) in [(4, 0, content)].iter().chain(streams) {
            offsets.push((number, generation, out.len()));
            let data = writer.encrypt_stream(body.as_bytes(), number, generation);
            let size = data.len();
            write!(
                out,
                "{number} {generation} obj\n<</Length {size}>>\nstream\n"
            )
            .unwrap();
            out.extend(data);
            out.extend(b"\nendstream\nendobj\n");
        }
        offsets.push((90, 0, out.len()));
        out.extend(b"90 0 obj\n");
        write_object(&mut out, &lock.to_object(), &<[u8]>::to_vec).unwrap();
        out.extend(b"\nendobj\n");
        let table = out.len();
        out.extend(b"xref\n0 1\n0000000000 65535 f \n");
        for (number, generation, offset) in offsets {
            write!(out, "{number} 1\n{offset:010} {generation:05} n \n").unwrap();
        }
        let id = Object::Array(vec![Object::String(ID.to_vec()); 2]);
        out.extend(b"trailer\n<</Size 91/Root 1 0 R/Encrypt 90 0 R/ID");
        write_object(&mut out, &id, &<[u8]>::to_vec).unwrap();
        write!(out, ">>\nstartxref\n{table}\n%%EOF\n").unwrap();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reopened_document_shows_what_was_written() {
        let page = |text: &str| {
            (
                "/Resources<</Font<</F 3 0 R>>>>".to_owned(),
                format!("BT /F 12 Tf 20 700 Td ({text}) Tj ET"),
            )
        };
        let font = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned();
        let read = |pdf: &PdfDocument| {
            [0, 1, 2].map(|index| {
                let span = pdf.extract_spans(index).unwrap().remove(0);
                (span.text, span.font_name)
            })
        };
        let shown = |texts: [&str; 3], font: &str| texts.map(|text| (text.into(), font.into()));
        let pdf = || {
            let pdf = sample::pages(
                &[page("one"), page("two"), page("three")],
                std::slice::from_ref(&font),
            );
            assert_eq!(read(&pdf), shown(["one", "two", "three"], "Helvetica"));
            pdf
        };
        let first = pdf();
        let mut update = Update::new(&first).unwrap();
        let Object::Dictionary(mut entries) = first.get_page(1).unwrap() else {
            panic!("no page");
        };
        let contents = update.add(&Object::Stream {
            dict: Default::default(),
            data: page("new").1.into_bytes().into(),
        });
        entries.insert("Contents".into(), Object::Reference(contents));
        let pages = crate::pdf_upright::page_ids(&first, 3).unwrap();
        update.replace(pages.get(1).unwrap(), &Object::Dictionary(entries));
        let second = update.open_pages(3).unwrap();
        assert_eq!(read(&second), shown(["one", "new", "three"], "Helvetica"));

        let mut update = Update::new(&second).unwrap();
        let mut entries = second.load_object(ObjectRef::new(3, 0)).unwrap();
        let Object::Dictionary(names) = &mut entries else {
            panic!("no font");
        };
        names.insert("BaseFont".into(), Object::Name("Courier-Bold".into()));
        update.replace(ObjectRef::new(3, 0), &entries);
        let third = update.open_fonts(3).unwrap();
        assert_eq!(read(&third), shown(["one", "new", "three"], "Courier-Bold"));
    }

    /// Two pages with the forms of an object, and two with those of the node
    /// above them.
    fn sharing() -> PdfDocument {
        let list = |first: &str| {
            let names = (0..100).map(|i| format!("/{first}{i} 7 0 R"));
            format!("<</XObject<<{}>>>>", names.collect::<String>())
        };
        let page = |more: &str| format!("<</Type/Page/Parent 2 0 R{more}>>");
        let node = format!("/MediaBox[0 0 600 800]/Resources{}", list("Of"));
        sample::open(&[
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            format!("<</Type/Pages/Kids[3 0 R 4 0 R 5 0 R 6 0 R]/Count 4{node}>>"),
            page("/Resources 8 0 R"),
            page(""),
            page("/Resources 8 0 R"),
            page(""),
            sample::stream("/Subtype/Form/BBox[0 0 9 9]", "0 0 9 9 re f"),
            list("In"),
        ])
    }

    fn entries(pdf: &PdfDocument, page: usize) -> Dict {
        pdf.get_page(page).unwrap().entries().unwrap().clone()
    }

    #[test]
    fn a_list_that_pages_share_is_written_once() {
        let pdf = sharing();
        let form = ObjectRef::new(7, 0);
        let mut update = Update::new(&pdf).unwrap();
        for index in 0..4 {
            let mut page = entries(&pdf, index);
            update.set_apart(&mut page, "Resources");
            let new = vec![(format!("New{index}"), form)];
            update.let_draw(&mut page, new).unwrap();
            update.replace(
                ObjectRef::new(3 + index as u32, 0),
                &Object::Dictionary(page),
            );
        }
        let copy = update.open_pages(4).unwrap();
        let added = &copy.source_bytes[pdf.source_bytes.len()..];
        let count = |name: &[u8]| memchr::memmem::find_iter(added, name).count();
        assert_eq!([count(b"/In99 "), count(b"/Of99 ")], [1, 1]);
        for index in 0..4 {
            let resources = copy.get_page_resources(index).unwrap();
            let list = resources.as_dict().unwrap()["XObject"].as_dict().unwrap();
            let new = [0, 1, 2, 3].map(|name| list.contains_key(&format!("New{name}")));
            let own = index % 2 == 0;
            assert_eq!(new, [own, !own, own, !own], "{index}");
            assert_eq!((list.len(), list.contains_key("In99")), (102, own));
        }
    }

    #[test]
    fn every_update_has_numbers_of_its_own() {
        let whole = sharing().source_bytes.clone();
        let table = memchr::memmem::rfind(&whole, b"xref\n0 ").unwrap();
        for file in [&whole[..], &whole[..table]] {
            let mut pdf = PdfDocument::from_bytes(file.to_vec()).unwrap();
            let added = [1, 2, 3].map(|value| {
                let mut update = Update::new(&pdf).unwrap();
                let ids = [value, -value].map(|value| update.add(&Object::Integer(value)));
                pdf = update.open_pages(4).unwrap();
                ids
            });
            for (ids, value) in added.iter().zip(1..) {
                let found = ids.map(|id| pdf.load_object(id).unwrap());
                assert_eq!(found, [value, -value].map(Object::Integer));
            }
        }
    }

    #[test]
    fn no_object_is_written_in_two_ways() {
        let pdf = sharing();
        let list = ObjectRef::new(8, 0);
        let new = || vec![("New".to_owned(), ObjectRef::new(7, 0))];
        let mut page = entries(&pdf, 0);
        let mut update = Update::new(&pdf).unwrap();
        update.replace(list, &Object::Null);
        assert_eq!(update.let_draw(&mut page, new()), None);
        assert!(update.open_pages(4).is_some());
        let mut update = Update::new(&pdf).unwrap();
        assert_eq!(update.let_draw(&mut page, new()), Some(()));
        update.replace(list, &Object::Null);
        assert!(update.open_pages(4).is_none());
    }
}
