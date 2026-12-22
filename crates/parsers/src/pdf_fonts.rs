//! The character maps of all fonts in a document, checked and corrected.
use super::pdf_cmap::Map;
use super::pdf_update::Update;
use doctwill_pdf::{
    PdfDocument,
    extractors::TextExtractor,
    object::{Object, ObjectRef},
};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use ttf_parser::{Face, GlyphId};

/// Codes to compare and bytes to append for one file. Equal maps count once. A
/// report with a hundred complete fonts needs a third of this.
const MAX_WORK: usize = 1 << 24;
/// Decoded bytes of maps to read, whatever they hold.
const MAX_BYTES: usize = 1 << 26;
/// Bytes of pages and forms to search for the names of their fonts.
const MAX_CONTENT: usize = 1 << 28;

/// The library needs only a moment to name the glyphs of a smaller program.
const MANY_NAMES: usize = 1000;
const LARGE_PROGRAM: usize = 1 << 15;
/// Names to keep for all fonts of a document.
const MAX_NAMES: usize = 1 << 20;
/// Pages to load fonts for before they are read. The library keeps the content
/// of so many pages and the fonts of many more.
const MAX_AHEAD: usize = 64;
/// Fonts that the library keeps, and sets of them that share a dictionary.
const KEPT_FONTS: usize = 512;
const KEPT_SETS: usize = 256;
/// Names in all these sets. More of them are in no set that it could keep.
const KEPT_NAMES: usize = KEPT_FONTS * KEPT_SETS;

/// Collects the ToUnicode streams of all fonts that pages, forms inside them
/// and the appearances of their annotations can use.
struct Fonts<'a> {
    pdf: &'a PdfDocument,
    /// Leave out fonts that have other names.
    names: Option<HashSet<String>>,
    seen: HashSet<ObjectRef>,
    /// Resources to look at, and whether a page itself has them.
    resources: Vec<(Object, bool)>,
    maps: Vec<ObjectRef>,
    /// The number of fonts, and the different sets of them in dictionaries by
    /// the names that they have there.
    fonts: usize,
    sets: HashMap<u64, HashSet<Vec<Option<ObjectRef>>>>,
    /// The number of names in these sets.
    set_names: usize,
    /// The names of fonts that only notes have. If two of them share one, or a
    /// note draws a form, then it matters which note is read first.
    noted: HashSet<String>,
    alike: bool,
    /// The forms, which can show text.
    forms: Vec<ObjectRef>,
    /// Glyphs can show text as well, with the fonts of their font.
    glyphs: bool,
    /// A form, a note or a glyph has fonts of its own.
    nested: bool,
    /// The first pages, up to the last one that brings a font with room for
    /// very many names of glyphs before there are nested fonts.
    ahead: usize,
}

impl<'a> Fonts<'a> {
    fn of(pdf: &'a PdfDocument, pages: usize, names: Option<HashSet<String>>) -> Self {
        let mut fonts = Self {
            pdf,
            names,
            seen: HashSet::new(),
            resources: Vec::new(),
            maps: Vec::new(),
            fonts: 0,
            sets: HashMap::new(),
            set_names: 0,
            noted: HashSet::new(),
            alike: false,
            forms: Vec::new(),
            glyphs: false,
            nested: false,
            ahead: 0,
        };
        for index in 0..pages {
            if let Ok(page) = pdf.get_page_for_debug(index) {
                fonts.page(index, &page);
            }
        }
        // Names have no order. Where a limit ends the work, it has to end at
        // the same place each time.
        fonts.maps.sort_unstable_by_key(|id| (id.id, id.r#gen));
        fonts
    }

    /// Follow a reference once. Direct objects are always new.
    fn open(&mut self, object: Option<&Object>) -> Option<Object> {
        let id = object?.as_reference();
        if id.is_some_and(|id| !self.seen.insert(id)) {
            return None;
        }
        let object = self.pdf.resolve_object(object?).ok();
        if matches!(object, Some(Object::Stream { .. })) {
            self.forms.extend(id);
        }
        object
    }

    fn resources(&mut self, owner: Option<&Object>, page: bool) {
        let entry = owner
            .and_then(Object::as_dict)
            .and_then(|d| d.get("Resources"));
        let entry = self.open(entry);
        self.resources.extend(entry.map(|entry| (entry, page)));
    }

    fn page(&mut self, index: usize, page: &Object) {
        let plain = !self.nested;
        self.resources(Some(page), true);
        self.follow(index, plain, false);
        let notes = page.as_dict().and_then(|page| page.get("Annots"));
        if let Some(Object::Array(notes)) = self.open(notes) {
            for note in &notes {
                self.appearance(note);
            }
        }
        self.follow(index, plain, true);
    }

    /// Look at the resources that were found, of a page or of its notes.
    fn follow(&mut self, index: usize, plain: bool, noted: bool) {
        while let Some((entry, page)) = self.resources.pop() {
            let Some(entry) = entry.as_dict() else {
                continue;
            };
            if let Some(Object::Dictionary(fonts)) = self.open(entry.get("Font")) {
                self.nested |= !page;
                self.keep(&fonts);
                for (name, entry) in &fonts {
                    if self.names.as_ref().is_some_and(|v| !v.contains(name)) {
                        continue;
                    }
                    let font = self.open(Some(entry));
                    self.resources(font.as_ref(), false);
                    let Some(font) = font.as_ref().and_then(Object::as_dict) else {
                        continue;
                    };
                    self.fonts += 1;
                    if noted {
                        let name = font.get("BaseFont").and_then(Object::as_name);
                        self.alike |= !self.noted.insert(name.unwrap_or_default().to_owned());
                    }
                    self.glyphs |= font.contains_key("Resources");
                    let map = font.get("ToUnicode").and_then(Object::as_reference);
                    self.maps.extend(map.filter(|id| self.seen.insert(*id)));
                    let large = || self.program(font).is_some_and(|size| size >= LARGE_PROGRAM);
                    if page && plain && index < MAX_AHEAD && large() {
                        self.ahead = index + 1;
                    }
                }
            }
            if let Some(Object::Dictionary(forms)) = self.open(entry.get("XObject")) {
                for form in forms.values() {
                    let id = form.as_reference();
                    if id.is_none_or(|id| self.pdf.is_form_xobject(id)) {
                        let form = self.open(Some(form));
                        self.resources(form.as_ref(), false);
                    }
                }
            }
        }
    }

    /// Keep the fonts of a dictionary in the order of their names.
    fn keep(&mut self, fonts: &HashMap<String, Object>) {
        if self.set_names > KEPT_NAMES {
            return;
        }
        let mut set: Vec<_> = fonts.iter().collect();
        set.sort_unstable_by_key(|(name, _)| name.as_str());
        let mut names = DefaultHasher::new();
        for (name, _) in &set {
            name.hash(&mut names);
        }
        let set = set.iter().map(|(_, font)| font.as_reference()).collect();
        if self.sets.entry(names.finish()).or_default().insert(set) {
            self.set_names += fonts.len();
        }
    }

    /// Whether the library finds the same fonts for a set whatever it has read
    /// before. For all sets with the same names it keeps only the last one that
    /// it had to load, and takes it for each one that looks the same. Where it
    /// did so, it has to look there again the next time, and finds the fonts of
    /// another set if one that looks different came in between.
    fn steady(&self) -> bool {
        let sets: usize = self.sets.values().map(HashSet::len).sum();
        if self.fonts > KEPT_FONTS || sets > KEPT_SETS || self.set_names > KEPT_NAMES || self.alike
        {
            return false;
        }
        let mut known = HashMap::new();
        let mut look = |id: &Option<ObjectRef>| {
            let id = (*id)?;
            *known.entry(id).or_insert_with(|| self.look_of(id))
        };
        let mut many = self.sets.values().filter(|sets| sets.len() > 2);
        many.all(|sets| {
            let looks = sets.iter().map(|set| set.iter().map(&mut look).collect());
            looks.collect::<HashSet<Vec<_>>>().len() == sets.len()
        })
    }

    /// Entries by which the library tells fonts apart. It compares more, so
    /// that fonts with the same look can still be different ones for it.
    fn look_of(&self, font: ObjectRef) -> Option<u64> {
        let font = self.pdf.load_object(font).ok()?;
        let entry = |key| font.as_dict().and_then(|font| font.get(key));
        let mut look = DefaultHasher::new();
        for key in ["BaseFont", "Subtype", "Encoding"] {
            entry(key).and_then(Object::as_name).hash(&mut look);
        }
        for key in ["FirstChar", "LastChar"] {
            entry(key).and_then(Object::as_integer).hash(&mut look);
        }
        let map = entry("ToUnicode").and_then(Object::as_reference);
        map.hash(&mut look);
        let items = |key| entry(key).and_then(Object::as_array).into_iter().flatten();
        for width in items("Widths") {
            let real = width.as_real().map(f64::to_bits);
            (width.as_integer(), real).hash(&mut look);
        }
        for inner in items("DescendantFonts").filter_map(Object::as_reference) {
            inner.hash(&mut look);
        }
        Some(look.finish())
    }

    /// The size of the embedded TrueType program.
    fn program(&self, font: &HashMap<String, Object>) -> Option<usize> {
        let open = |entry: Option<&Object>| self.pdf.resolve_object(entry?).ok();
        let inner = open(font.get("DescendantFonts"));
        let inner = inner.as_ref().and_then(Object::as_array);
        let inner = inner.and_then(|fonts| open(fonts.first()));
        let font = inner.as_ref().and_then(Object::as_dict).unwrap_or(font);
        let entries = open(font.get("FontDescriptor"))?;
        let Object::Stream { dict, data } = open(entries.as_dict()?.get("FontFile2"))? else {
            return None;
        };
        let size = open(dict.get("Length1")).and_then(|size| size.as_integer());
        let size = size.and_then(|size| usize::try_from(size).ok());
        Some(size.unwrap_or_default().max(data.len()))
    }

    /// The normal look is one form, or one for each state of a button.
    fn appearance(&mut self, note: &Object) {
        let note = self.open(Some(note));
        let looks = note.as_ref().and_then(Object::as_dict);
        let looks = self.open(looks.and_then(|note| note.get("AP")));
        let looks = looks.as_ref().and_then(Object::as_dict);
        match self.open(looks.and_then(|looks| looks.get("N"))) {
            Some(Object::Dictionary(states)) => {
                for state in states.values() {
                    let state = self.open(Some(state));
                    self.look(state.as_ref());
                }
            }
            look => self.look(look.as_ref()),
        }
    }

    fn look(&mut self, look: Option<&Object>) {
        let open = |entry: Option<&Object>| self.pdf.resolve_object(entry?).ok();
        let entries = open(look.and_then(|look| look.as_dict()?.get("Resources")));
        let forms = open(
            entries
                .as_ref()
                .and_then(|all| all.as_dict()?.get("XObject")),
        );
        let mut forms = forms.iter().filter_map(Object::as_dict).flatten();
        self.alike |= forms.any(|(_, form)| {
            let id = form.as_reference();
            id.is_none_or(|id| self.pdf.is_form_xobject(id))
        });
        self.resources(look, false);
    }
}

/// The names of all glyphs, as the library finds them one after the other. It
/// walks through the list of names again for every glyph.
fn glyph_names(program: &[u8]) -> Option<Vec<Option<String>>> {
    let face = Face::parse(program, 0).ok()?;
    let post = face.tables().post?;
    let names: Vec<&str> = post.names().collect();
    if names.len() < MANY_NAMES {
        return None;
    }
    let tables = face.raw_face().table_records.into_iter();
    let table = tables
        .filter(|table| table.tag.to_bytes() == *b"post")
        .last()?;
    // The number of glyphs and the place of each name follow the header.
    let table = program.get(table.offset as usize + 32..)?;
    let (count, places) = table.split_first_chunk()?;
    let places = places.as_chunks().0.iter().copied();
    let places = places.map(u16::from_be_bytes);
    let mut places = places.take(u16::from_be_bytes(*count).into());
    // The first places stand for the names of a common set.
    const COMMON: u16 = 258;
    let all = (0..face.number_of_glyphs()).map(|glyph| {
        let outlines = || face.tables().cff.as_ref()?.glyph_name(GlyphId(glyph));
        let name = match places.next().map(|place| place.checked_sub(COMMON)) {
            Some(Some(place)) => names.get(usize::from(place)).copied(),
            Some(None) => post.glyph_name(GlyphId(glyph)),
            None => None,
        };
        let name = name.or_else(outlines)?;
        (!name.is_empty() && name != ".notdef").then(|| name.to_owned())
    });
    Some(all.collect())
}

/// Leave the names of all glyphs where the library looks for them, before it
/// reads these pages. It needs time that grows with the square of their number:
/// one font with the characters of many scripts can take longer than the rest
/// of a long report.
///
/// The library takes one font for another if they differ in nothing that it
/// compares, and then the first one that it meets counts. So let it load the
/// fonts itself, page after page, as it does when it reads them.
pub(super) fn prepare(pdf: &PdfDocument, pages: usize) {
    let mut left = MAX_NAMES;
    let mut seen = HashSet::new();
    for index in 0..pages {
        let content = pdf.get_page_content_data(index);
        if !content.is_ok_and(|data| PdfDocument::may_contain_text_public(&data)) {
            continue;
        }
        let page = pdf.get_page_for_debug(index).ok();
        let page = page.as_ref().and_then(Object::as_dict);
        let Some(resources) = page.and_then(|page| page.get("Resources")) else {
            continue;
        };
        let mut reader = TextExtractor::new();
        // What fails here fails again when the page is read.
        let _ = pdf.load_fonts_public(resources, &mut reader);
        for (_, font) in reader.get_font_set() {
            if !seen.insert(Arc::as_ptr(&font)) || font.embedded_glyph_names.get().is_some() {
                continue;
            }
            let program = font.embedded_font_data.as_ref();
            let program = program.filter(|program| program.len() >= LARGE_PROGRAM);
            let Some(names) = program.and_then(|program| glyph_names(program)) else {
                continue;
            };
            let Some(rest) = left.checked_sub(names.len()) else {
                return;
            };
            left = rest;
            let known = names.iter().any(Option::is_some);
            let _ = font.embedded_glyph_names.set(known.then_some(names));
        }
    }
}

/// A document whose characters the library reads as the file defines them.
pub(super) struct Corrected {
    pub pdf: PdfDocument,
    /// Character maps that could not be verified.
    pub unverified: usize,
    /// Pages to prepare, once no other copy of the document is made.
    pub ahead: usize,
    /// Whether the document can safely be read ahead under the current
    /// limits on the number of cached fonts and resource sets.
    pub steady: bool,
}

pub(super) fn corrected(pdf: PdfDocument, pages: usize) -> Corrected {
    let fonts = Fonts::of(&pdf, pages, None);
    let steady = fonts.steady();
    let (maps, ahead) = (fonts.maps, fonts.ahead);
    let mut unverified = maps.len();
    let mut copy = None;
    if let Some(mut checked) = Checked::of(&pdf, &maps) {
        // Few files have so much to read. To search all pages for the fonts
        // that they show text with takes longer than to read the maps of the
        // others, so do it only here.
        if checked.unread > 0
            && !fonts.glyphs
            && let Some(maps) = shown(&checked.update, pages, &fonts.forms)
        {
            checked = Checked::of(&pdf, &maps).unwrap_or(checked);
        }
        unverified = checked.unverified + checked.unread;
        if checked.update.len() > 0 {
            copy = checked.update.open(pages);
            if copy.is_none() {
                unverified += checked.misread;
            }
        }
    }
    Corrected {
        pdf: copy.unwrap_or(pdf),
        unverified,
        ahead,
        steady,
    }
}

/// Some character maps and what became of them.
struct Checked<'a> {
    /// The maps that the library would misread, in a form that it can read.
    update: Update<'a>,
    misread: usize,
    unverified: usize,
    /// These are left because there is too much to read.
    unread: usize,
}

impl<'a> Checked<'a> {
    fn of(pdf: &'a PdfDocument, maps: &[ObjectRef]) -> Option<Self> {
        let mut update = Update::new(pdf)?;
        let (mut codes, mut bytes) = (0, 0);
        // Entries that the library will make of maps that stay unverified.
        let mut left = 0;
        let mut correct = HashSet::new();
        let (mut misread, mut unverified, mut unread) = (0, 0, 0);
        for (i, id) in maps.iter().enumerate() {
            let Some(data) = update.stream(*id) else {
                continue;
            };
            bytes += data.len();
            if bytes > MAX_BYTES {
                unread = maps.len() - i;
                break;
            }
            let digest = super::services::digest(&data);
            if correct.contains(&digest) {
                continue;
            }
            if codes + update.len() > MAX_WORK {
                unverified += 1;
                continue;
            }
            let map = Map::read(&data);
            codes += map.len();
            let expanded = map.expanded();
            if map.cut || expanded > MAX_WORK {
                unverified += 1;
                if left + expanded <= MAX_WORK {
                    left += expanded;
                } else {
                    // A few kilobytes can keep the library busy for hours. Let
                    // it read the font as one without a map.
                    update.replace_stream(*id, Vec::new());
                }
            } else if map.misread(&data) {
                update.replace_stream(*id, map.write());
                misread += 1;
            } else {
                correct.insert(digest);
            }
        }
        Some(Self {
            update,
            misread,
            unverified,
            unread,
        })
    }
}

/// The names of all fonts that a stream selects. None if only a reader of all
/// its operators can tell them.
fn select(data: &[u8], names: &mut HashSet<String>) -> Option<()> {
    let blank = |c: u8| c == 0 || c.is_ascii_whitespace();
    for end in memchr::memmem::find_iter(data, b"Tf") {
        let back = |end: usize, part: &dyn Fn(u8) -> bool| {
            let last = data[..end].iter().rposition(|c| !part(*c));
            last.map_or(0, |at| at + 1)
        };
        let size = back(end, &blank);
        let space = back(size, &|c| c.is_ascii_digit() || b"+-.".contains(&c));
        let name = back(space, &blank);
        let start = back(name, &|c| {
            c.is_ascii_graphic() && !b"()<>[]{}/%#".contains(&c)
        });
        if space == size || name == space || data[..start].last() != Some(&b'/') {
            return None;
        }
        names.insert(String::from_utf8_lossy(&data[start..name]).into_owned());
    }
    Some(())
}

/// The maps of the fonts that a page or a form selects by their names.
fn shown(update: &Update, pages: usize, forms: &[ObjectRef]) -> Option<Vec<ObjectRef>> {
    let pdf = update.pdf;
    let mut names = HashSet::new();
    let mut left = MAX_CONTENT;
    let pages_content = (0..pages).map(|i| pdf.get_page_content_data(i).ok());
    let forms = forms.iter().map(|id| update.stream(*id));
    for data in pages_content.chain(forms) {
        let data = data?;
        left = left.checked_sub(data.len())?;
        select(&data, &mut names)?;
    }
    Some(Fonts::of(pdf, pages, Some(names)).maps)
}

#[cfg(test)]
mod tests {
    use super::super::pdf_update::sample::{encrypted, pages, stream};
    use super::*;
    use doctwill_pdf::encryption::Algorithm;
    use std::collections::BTreeMap;

    const WRAPPED: &str = "beginbfrange\n<01> <03> [<0033>\n<0035>\n<0030>]\nendbfrange";

    /// A page with three codes of a font that has this ToUnicode stream.
    fn file(cmap: &str, algorithm: Algorithm) -> Vec<u8> {
        let fonts = "/Resources<</Font<</F 5 0 R>>>>";
        let font = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/ToUnicode 6 2 R>>";
        let text = "BT /F 12 Tf 20 100 Td <010203> Tj ET";
        encrypted(algorithm, fonts, text, &[(5, font)], &[(6, 2, cmap)])
    }

    fn read(bytes: Vec<u8>) -> (String, usize, usize) {
        let size = bytes.len();
        let pdf = PdfDocument::from_bytes(bytes).unwrap();
        let Corrected {
            pdf, unverified, ..
        } = corrected(pdf, 1);
        let grown = pdf.source_bytes.len() - size;
        (
            pdf.extract_text(0).unwrap().trim().into(),
            grown,
            unverified,
        )
    }

    #[test]
    fn maps_are_corrected_under_every_cipher() {
        for algorithm in [
            Algorithm::RC4_40,
            Algorithm::Rc4_128,
            Algorithm::Aes128,
            Algorithm::Aes256,
        ] {
            let (text, grown, unverified) = read(file(WRAPPED, algorithm));
            assert_eq!((text.as_str(), unverified), ("350", 0), "{algorithm:?}");
            assert!(grown > 0);
        }
    }

    #[test]
    fn a_correct_file_is_not_copied() {
        let plain = WRAPPED.replace(">\n<", "> <");
        let (text, grown, unverified) = read(file(&plain, Algorithm::Aes128));
        assert_eq!((text.as_str(), grown, unverified), ("350", 0, 0));
    }

    #[test]
    fn a_copy_that_cannot_be_verified_is_not_used() {
        let pdf = PdfDocument::from_bytes(file(WRAPPED, Algorithm::Aes128)).unwrap();
        let size = pdf.source_bytes.len();
        let Corrected {
            pdf, unverified, ..
        } = corrected(pdf, 2);
        assert_eq!((pdf.source_bytes.len(), unverified), (size, 1));
    }

    #[test]
    fn notes_with_fonts_of_one_name_or_with_forms_need_the_order_of_pages() {
        let steady = |looks: [&str; 2]| {
            let look = |entries| stream(&format!("/Subtype/Form/Resources<<{entries}>>"), "");
            let note = |look| format!("/Annots[<</Subtype/Stamp/AP<</N {look} 0 R>>>>]");
            let page = |look| (note(look), String::new());
            corrected(pages(&[page(3), page(4)], &looks.map(look)), 2).steady
        };
        let font = |name: &str| format!("/Font<</F<</Type/Font/BaseFont/{name}>>>>");
        let (one, other) = (font("One"), font("Other"));
        assert!(steady([&one, &other]));
        assert!(!steady([&one, &one]));
        assert!(!steady([&one, "/XObject<</X 3 0 R>>"]));
    }

    #[test]
    fn fonts_that_the_library_forgets_need_the_order_of_pages() {
        let steady = |count: usize, shared: bool| {
            let font = |i| format!("/F<</Type/Font/BaseFont/F{i}>>");
            let name = |i| format!("/F{} 3 0 R", if shared { 0 } else { i });
            let page = |i| format!("/Resources<</Font<<{}{}>>>>", name(i), font(i));
            let all: Vec<_> = (0..count).map(|i| (page(i), String::new())).collect();
            let object = "<</Type/Font/BaseFont/Shared>>".to_owned();
            corrected(pages(&all, &[object]), count).steady
        };
        assert!(steady(KEPT_SETS, false));
        assert!(!steady(KEPT_SETS + 1, false));
        assert!(steady(KEPT_FONTS - 1, true));
        assert!(!steady(KEPT_FONTS, true));
    }

    /// Each page and its form use distinct fonts named F. Even when the
    /// read-ahead check is conservative, form metrics must be independent
    /// of page order.
    #[test]
    fn form_metrics_do_not_depend_on_page_order() {
        let font = |width: usize| {
            format!(
                "<</Type/Font/Subtype/Type1/BaseFont/Helvetica\
                 /FirstChar 65/LastChar 65/Widths[{width}]>>"
            )
        };
        // The widths of the letter in the fonts of the forms.
        let read = |widths: &[usize], order: &[usize]| {
            let count = widths.len();
            let form = |i| {
                let entries =
                    format!("/Subtype/Form/BBox[0 0 600 800]/Resources<</Font<</F {i} 0 R>>>>");
                stream(&entries, "BT /F 10 Tf 50 600 Td (AAA) Tj ET")
            };
            let mut objects: Vec<_> = (0..count).map(|i| form(3 + count + i)).collect();
            objects.extend(widths.iter().copied().map(font));
            objects.extend((0..count).map(|i| font(100 + i)));
            let page = |i| {
                let (form, font) = (3 + i, 3 + 2 * count + i);
                let entries = format!(
                    "/Resources<</Font<</F {font} 0 R/G {font} 0 R>>/XObject<</X {form} 0 R>>>>"
                );
                (
                    entries,
                    "BT /F 12 Tf 50 700 Td (AAA) Tj ET /X Do".to_owned(),
                )
            };
            let all: Vec<_> = (0..count).map(page).collect();
            let pdf = pages(&all, &objects);
            let read = |&page: &usize| {
                let spans = pdf.extract_spans(page).unwrap().into_iter();
                let spans = spans.map(|s| (s.text, s.bbox, s.char_x_offsets));
                (page, spans.collect::<Vec<_>>())
            };
            let found: BTreeMap<_, _> = order.iter().map(read).collect();
            (found, corrected(pages(&all, &objects), count).steady)
        };
        for (widths, steady) in [
            (&[700, 700, 700, 800][..], false),
            (&[700, 700, 800], false),
            (&[700, 800, 900, 1000], true),
            (&[700, 700], true),
        ] {
            let mut order: Vec<_> = (0..widths.len()).collect();
            let expected = read(widths, &order);
            order[1..].reverse();
            let found = read(widths, &order);
            assert_eq!(found.1, steady);
            assert_eq!(found, expected, "{widths:?}");
            for (page, width) in widths.iter().enumerate() {
                let spans = &found.0[&page];
                assert_eq!(spans.len(), 2);
                assert!((spans[1].1.width - *width as f32 * 0.03).abs() < 0.01);
            }
        }
    }

    #[test]
    fn fonts_are_selected_by_the_name_before_the_operator() {
        let names = |text: &str| {
            let mut names = HashSet::new();
            select(text.as_bytes(), &mut names)?;
            let mut names: Vec<_> = names.into_iter().collect();
            names.sort();
            Some(names.join(" "))
        };
        let plain = "q BT /F12 10 Tf (a) Tj\n/TT0\n-1.5 Tf ET Q/A+b 8 Tf";
        assert_eq!(names(plain).as_deref(), Some("A+b F12 TT0"));
        assert_eq!(names("BT (no font) Tj ET").as_deref(), Some(""));
        for unclear in [
            "/F#31 10 Tf",
            "/F1 %10\n10 Tf",
            "/F1 Tf",
            "10 Tf",
            "Tf",
            "(/F1 10Tf) /F 1Tfx F2 1 Tf",
            "/F\u{e9} 10 Tf",
        ] {
            assert_eq!(names(unclear), None, "{unclear}");
        }
    }

    /// A TrueType program without outlines. Every glyph has a name.
    fn program(names: &[String]) -> Vec<u8> {
        let count = names.len() as u16;
        let mut head = vec![0; 54];
        head[..4].copy_from_slice(&[0, 1, 0, 0]);
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        let mut hhea = vec![0; 36];
        hhea[..4].copy_from_slice(&[0, 1, 0, 0]);
        let mut maxp = vec![0, 0, 0x50, 0];
        maxp.extend(count.to_be_bytes());
        let mut post = vec![0; 32];
        post[..4].copy_from_slice(&[0, 2, 0, 0]);
        post.extend(count.to_be_bytes());
        // The first two glyphs have common names, the rest names of their own
        // in the opposite order.
        post.extend([0, 3, 0, 17]);
        post.extend((2..count).flat_map(|glyph| (258 + count - 1 - glyph).to_be_bytes()));
        for name in names {
            post.push(name.len() as u8);
            post.extend(name.as_bytes());
        }
        let tables = [
            (b"head", head),
            (b"hhea", hhea),
            (b"maxp", maxp),
            (b"post", post),
        ];
        let mut out = vec![0, 1, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0];
        let mut start = 12 + 16 * tables.len() as u32;
        for (tag, table) in &tables {
            out.extend(*tag);
            out.extend([0; 4]);
            out.extend(start.to_be_bytes());
            out.extend((table.len() as u32).to_be_bytes());
            start += table.len() as u32;
        }
        out.extend(tables.into_iter().flat_map(|(_, table)| table));
        out
    }

    #[test]
    fn glyphs_have_the_names_that_the_library_finds() {
        let mut names: Vec<_> = (0..MANY_NAMES).map(|i| format!("uni{i:04X}")).collect();
        names[7] = ".notdef".into();
        let data = program(&names);
        let face = Face::parse(&data, 0).unwrap();
        let found = glyph_names(&data).unwrap();
        assert_eq!(found.len(), names.len());
        for (glyph, name) in found.iter().enumerate() {
            let known = face.glyph_name(GlyphId(glyph as u16));
            assert_eq!(name.as_deref(), known.filter(|name| *name != ".notdef"));
        }
        assert_eq!(found[1].as_deref(), Some("period"));
        assert_eq!(found[2].as_deref(), Some("uni03E5"));
        // A list that breaks off leaves the rest without a name.
        names[20] = String::new();
        let found = glyph_names(&program(&names)).map(|found| found.len());
        assert_eq!(found, None);
    }

    /// A page that shows three codes with each of two fonts. They have the same
    /// program, with many names, and widths of their own.
    fn wide() -> PdfDocument {
        let names: Vec<_> = (0..3 * MANY_NAMES)
            .map(|i| format!("uni{i:04X}glyph"))
            .collect();
        let data = program(&names);
        let hex: String = data.iter().map(|b| format!("{b:02X}")).collect();
        let font = |widths: u32| {
            format!(
                "<</Type/Font/Subtype/TrueType/BaseFont/Wide/FontDescriptor 6 0 R\
                 /Encoding/WinAnsiEncoding/FirstChar 65/LastChar 67/Widths {widths} 0 R>>"
            )
        };
        let more = "<</Type/FontDescriptor/FontName/Wide/Flags 32/FontFile2 7 0 R>>";
        let file = encrypted(
            Algorithm::Aes128,
            "/Resources<</Font<</F 5 0 R/G 8 0 R>>>>",
            "BT /F 12 Tf 20 100 Td (ABC) Tj /G 12 Tf 0 -40 Td (ABC) Tj ET",
            &[
                (5, &font(9)),
                (6, more),
                (8, &font(10)),
                (9, "[500 500 500]"),
                (10, "[900 900 900]"),
            ],
            &[(7, 0, &hex)],
        );
        // The sample holds text only. Say that the stream is written in digits.
        let pdf = PdfDocument::from_bytes(file).unwrap();
        let mut update = Update::new(&pdf).unwrap();
        let entries = [
            ("Filter", Object::Name("ASCIIHexDecode".into())),
            ("Length1", Object::Integer(data.len() as i64)),
        ];
        let stream = Object::Stream {
            dict: entries.map(|(key, value)| (key.to_owned(), value)).into(),
            data: hex.into_bytes().into(),
        };
        update.replace(ObjectRef::new(7, 0), &stream);
        update.open(1).unwrap()
    }

    #[test]
    fn a_font_with_many_names_is_prepared() {
        let Corrected { pdf, ahead, .. } = corrected(wide(), 1);
        assert_eq!(ahead, 1);
        prepare(&pdf, ahead);
        let page = pdf.get_page_for_debug(0).unwrap();
        let resources = &page.as_dict().unwrap()["Resources"];
        let mut reader = TextExtractor::new();
        pdf.load_fonts_public(resources, &mut reader).unwrap();
        let (_, font) = &reader.get_font_set()[0];
        let known = font.embedded_glyph_names.get().unwrap().as_ref().unwrap();
        assert_eq!(known.len(), 3 * MANY_NAMES);
        assert_eq!(known[2].as_deref(), Some("uni0BB5glyph"));
    }

    #[test]
    fn a_prepared_page_reads_like_any_other() {
        let read = |pdf: &PdfDocument| {
            let spans = pdf.extract_spans(0).unwrap();
            let spans = spans.iter().map(|span| (span.text.clone(), span.bbox));
            spans.collect::<Vec<_>>()
        };
        let prepared = wide();
        prepare(&prepared, 1);
        let spans = read(&prepared);
        assert_eq!(spans, read(&wide()));
        // Each font keeps its own widths, whichever is loaded first.
        let widths: Vec<_> = spans.iter().map(|(_, area)| area.width).collect();
        assert!(
            matches!(widths[..], [a, b] if (a - 18.).abs() < 0.01 && (b - 32.4).abs() < 0.01),
            "{widths:?}"
        );
        for order in [[5, 8], [8, 5]] {
            let other = wide();
            for id in order {
                let font = Object::Reference(ObjectRef::new(id, 0));
                other.get_or_load_font_for_rendering(&font).unwrap();
            }
            assert_eq!(read(&other), spans);
        }
    }
}
