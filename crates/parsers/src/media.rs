use crate::services::{
    Scope, Session,
    reading::{Look, Place},
};
use crate::{
    handed::Given,
    picture,
    pictures::{self, Page},
};
use doctwill_core::{Builder, Document, Error, Format, Kind, Result, Source, Table};
use image::{DynamicImage, metadata::Orientation};
use std::ops::Range;

pub(crate) const EARLY_JPEG: &str = "JPEG data ends early. Some rows may be missing.";

pub(crate) fn check_pixels(out: &Builder, w: u32, h: u32) -> Result<()> {
    picture::check(&out.limits, w, h)
}

/// A drawing may have no usable preview. An inventory can still report the
/// identified file, but a request for its pixels must get the decoding error.
pub fn standalone(out: &mut Builder, session: &mut Session, bytes: &[u8]) -> Result<()> {
    match process(out, session, Source::Document, bytes, true) {
        Err(Error::Unsupported(reason))
            if !session.media()
                && matches!(
                    pictures::identify(bytes),
                    Some(Format::Wmf | Format::Emf | Format::Eps)
                ) =>
        {
            session.incomplete = true;
            out.warn(format!("No text was read because {reason}."));
            Ok(())
        }
        result => result,
    }
}

fn process(
    out: &mut Builder,
    session: &mut Session,
    source: Source,
    bytes: &[u8],
    standalone: bool,
) -> Result<()> {
    if !standalone && session.scope == Scope::Pages && !session.hands() {
        return Ok(());
    }
    let seen = match session.hands() {
        // What OCR reads goes its whole way at each place, as nobody else keeps it.
        true => !session.ocr(),
        false => session.ocr() && bytes.len() <= out.limits.max_media_bytes,
    };
    let key = (!standalone && seen).then(|| doctwill_core::sha256(bytes));
    if let Some(key) = &key
        && session.came(out, key, &source)?
    {
        return Ok(());
    }
    session.met.extend(key.clone());
    let index = out.doc.readings.len();
    if let Some(key) = &key
        && !session.hands()
        && let Some(known) = session.known(key)
    {
        // The file was gone through before, and nothing in the picture has changed since.
        for warning in known.warnings {
            session.incomplete = true;
            out.warn(format!("{source:?}: {warning}"));
        }
        let mut place = Place::picture(source);
        place.skip = known.skip;
        session.read(out, Look::Drawn(&known.drawn), place)?;
        session.remember(out, Some(key.clone()), index);
        return Ok(());
    }
    if let Some(key) = &key
        && !session.hands()
        && session.ahead(out, &source, key, bytes)?
    {
        session.remember(out, Some(key.clone()), index);
        return Ok(());
    }
    // Where nobody asks for the pixels, the size that the file tells is enough.
    #[cfg(target_family = "wasm")]
    if !session.media() && pictures::identify(bytes) == Some(Format::Avif) {
        let (width, height) = match pictures::avif_size(bytes, &out.limits) {
            Err(error) if !standalone => return refused(out, session, &source, error),
            size => size?,
        };
        let mut place = Place::picture(source);
        if standalone {
            place.object = "file";
            out.field("width", width);
            out.field("height", height);
        }
        let mut page = Page::new(DynamicImage::default(), Orientation::NoTransforms);
        page.stored = (width, height);
        return present(out, session, page, place);
    }
    let mut pages = match pictures::decode(bytes, &out.limits) {
        Err(error) if !standalone => return refused(out, session, &source, error),
        pages => pages?,
    };
    let (n, more) = (pages.len(), pages.more);
    let multiple = session.media() && (n > 1 || more);
    if multiple && standalone {
        out.field("page_count", n);
    }
    let frames = std::iter::from_fn(|| pages.frame());
    for (i, (result, native)) in frames.take(if multiple { n } else { 1 }).enumerate() {
        let page = i + 1;
        let mut place = Place::picture(if multiple && standalone {
            Source::Page { page }
        } else {
            source.clone()
        });
        if standalone {
            place.object = "file";
        }
        if multiple {
            place.frame = Some(page);
        }
        match result {
            Ok(mut picture) => {
                if session.ocr() && i == 0 && doctwill_pdf::decoders::jpeg_ends_early(bytes) {
                    picture.warnings.push(EARLY_JPEG.into());
                }
                if i == 0 && standalone {
                    out.field("width", picture.stored.0);
                    out.field("height", picture.stored.1);
                }
                let told = key.as_ref().filter(|_| !multiple && !session.hands());
                let told = told.map(|key| (key, picture.warnings.clone()));
                present(out, session, picture, place)?;
                if let Some((key, warnings)) = told
                    && out.doc.readings.len() == index + 1
                {
                    session.decoded(key, warnings, out);
                }
            }
            Err(err) if multiple => {
                session.skipped_image(out, &place.source, format!("page {page}: {err}"))
            }
            Err(err) if !standalone && native && session.ocr() => {
                // Preserve the failed OCR reading. Native text has its own
                // provenance, placement, visibility and output limits.
                refused(out, session, &place.source, err)?;
                return native_text(out, session, source, bytes);
            }
            Err(err) if !standalone => return refused(out, session, &place.source, err),
            Err(err) => return Err(err),
        }
    }
    if !multiple || session.hands() {
        session.remember(out, key, index);
    }
    if more && session.media() {
        out.warn(format!(
            "Pages after {n} were not read: a picture file is read up to max_entries pages."
        ));
        session.incomplete = true;
    }
    Ok(())
}

/// PDF streams already decoded by the page reader need no intermediate file.
pub(crate) fn pixels(
    out: &mut Builder,
    session: &mut Session,
    source: Source,
    image: DynamicImage,
) -> Result<()> {
    if let Err(error) = check_pixels(out, image.width(), image.height()) {
        return refused(out, session, &source, error);
    }
    present(
        out,
        session,
        Page::new(image, Orientation::NoTransforms),
        Place::picture(source),
    )
}

fn present(out: &mut Builder, session: &mut Session, page: Page, mut place: Place) -> Result<()> {
    let standalone = place.object == "file";
    let (w, h) = page.stored;
    let told = !session.only_told();
    for warning in page.warnings.into_iter().filter(|_| told) {
        session.incomplete = true;
        out.warn(format!("{:?}: {warning}", place.source));
    }
    let file = |out: &mut Builder, source| {
        // The dimensions of a file stand in the text without OCR.
        out.block(&format!("[Image {w} × {h}]"), Kind::Image, source, None)
    };
    let unread = "The file is a picture. OCR may be required to read text in it.";
    if !session.media() {
        // Standalone files still count as one picture without an export.
        session.count();
        if standalone {
            file(out, place.source)?;
            out.warn(unread.into());
        }
        return Ok(());
    }
    let image = picture::standard(page.image, page.turn);
    let all = standalone || place.frame.is_some() || session.wants_all();
    place.skip = small(image.dimensions(), all);
    if session.hands() {
        // The words of a chart are in the text already, so OCR does not get its picture.
        let skip = session.said().then_some(crate::handed::SAID);
        let skip = skip.or_else(|| idle(&image, all));
        let (blocks, readings) = (out.doc.blocks.len(), out.doc.readings.len());
        if !session.hand(out, &image, &place, skip)? && !session.ocr() {
            // A document stands without a picture. A file that is one does not.
            let most = out.limits.max_media_bytes;
            return match standalone {
                true => Err(Error::Limit("max_media_bytes", most)),
                false => Ok(()),
            };
        }
        if standalone && !session.ocr() {
            if out.doc.blocks.len() == blocks {
                file(out, place.source)?;
            }
            if out.doc.readings.len() == readings {
                out.warn(unread.into());
            }
            return Ok(());
        }
    }
    if !session.ocr() || !standalone && session.scope == Scope::Pages {
        return Ok(());
    }
    session.read(out, Look::Pixels(&image), place)?;
    Ok(())
}

/// With OCR, the pictures that a drawing shows. A raster picture or an
/// underlay is a file of its own that the drawing links to, and an OLE frame
/// holds an object of another program: none of them is read. Each is named
/// by its layout and handle; the files it links to are never opened.
pub(crate) fn linked(out: &mut Builder, session: &mut Session) {
    // An object can show in several blocks, such as its text and its record:
    // each occurrence is one picture.
    let mut named = std::collections::HashSet::new();
    let found: Vec<(Source, String)> = out
        .doc
        .blocks
        .iter()
        .filter_map(|block| {
            let Source::Cad {
                entity, element, ..
            } = &block.source
            else {
                return None;
            };
            let shown = out
                .doc
                .content
                .get(block.start..block.end)
                .unwrap_or_default();
            let what = shown.split_once(' ').map_or("", |(_, rest)| rest).trim();
            let reason = match entity.as_str() {
                "IMAGE" => format!("it is the separate picture file {what}, which is not opened"),
                "PDFUNDERLAY" | "DWFUNDERLAY" | "DGNUNDERLAY" => {
                    format!("it is the separate file {what}, which is not opened")
                }
                "OLE2FRAME" => "it is an object of another program, which is not read".into(),
                _ => return None,
            };
            named
                .insert(*element)
                .then(|| (block.source.clone(), reason))
        })
        .collect();
    for (source, reason) in found {
        session.not_read(out, &source, reason);
    }
}

/// With OCR, what reads the pictures that a package holds by name: the
/// session and a way to take a part out of the package.
pub(crate) struct Pictures<'s, 'v, 'p> {
    pub session: &'s mut Session<'v>,
    pub parts: &'p mut dyn FnMut(&str) -> std::result::Result<Vec<u8>, String>,
}

impl Pictures<'_, '_, '_> {
    /// Read the picture in the part `name` at its place. A part that is not
    /// in the package, or past the size limit, is named as not read.
    pub fn part(&mut self, out: &mut Builder, name: &str, source: Source) -> Result<()> {
        match (self.parts)(name) {
            Ok(bytes) => embedded(out, self.session, source, &bytes),
            Err(reason) => {
                self.session.skipped_image(out, &source, reason);
                Ok(())
            }
        }
    }

    /// Read a picture written into the document as Base64.
    pub fn inline(&mut self, out: &mut Builder, base64: &str, source: Source) -> Result<()> {
        match unpacked(base64) {
            Some(bytes) => embedded(out, self.session, source, &bytes),
            None => {
                self.session
                    .skipped_image(out, &source, "the picture data is not Base64");
                Ok(())
            }
        }
    }
}

/// The bytes of a picture that is written into a text as Base64.
pub(crate) fn unpacked(base64: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let digits = base64.chars().filter(|c| !c.is_ascii_whitespace());
    let digits: String = digits.collect();
    let bytes = base64::engine::general_purpose::STANDARD.decode(digits);
    bytes.ok()
}

/// Why OCR is not asked for a small picture inside of a document. `all` asks for these too.
pub(crate) fn small((w, h): (u32, u32), all: bool) -> Option<&'static str> {
    let small = w < 48 || h < 20 || u64::from(w) * u64::from(h) < 4096;
    (small && !all)
        .then_some("it is narrower than 48 pixels, lower than 20 or smaller than 4,096 in all")
}

/// The same for any picture, also for one in which nothing can be text.
pub(crate) fn idle(image: &image::RgbImage, all: bool) -> Option<&'static str> {
    small(image.dimensions(), all).or_else(|| picture::no_text(image))
}

/// Gives a picture to the caller where nobody reads it. `words` are what somebody wrote about it. Whether
/// its sign stands in the text now and has these words: else the text goes on as without the pictures.
pub(crate) fn given(
    out: &mut Builder,
    session: &mut Session,
    source: &Source,
    words: Option<&str>,
    bytes: &[u8],
) -> Result<bool> {
    session.handed.words = words.map(str::to_owned);
    session.handed.signed = false;
    embedded(out, session, source.clone(), bytes)?;
    session.handed.words = None;
    Ok(session.handed.signed)
}

pub fn embedded(
    out: &mut Builder,
    session: &mut Session,
    source: Source,
    bytes: &[u8],
) -> Result<()> {
    session.handed.told = false;
    if session.full() {
        return Ok(());
    }
    if crate::office::held::gave_way(bytes) {
        let error = Error::Limit("max_archive_bytes", out.limits.max_archive_bytes);
        return refused(out, session, &source, error);
    }
    match process(out, session, source.clone(), bytes, false) {
        // The text has no room for the sign of a picture.
        Err(error @ Error::Limit(..)) if !session.ocr() => Err(error),
        Err(error) => refused(out, session, &source, error),
        Ok(()) => Ok(()),
    }
}

/// A picture of a document that cannot be read. The document stands without it.
pub(crate) fn refused(
    out: &mut Builder,
    session: &mut Session,
    source: &Source,
    error: Error,
) -> Result<()> {
    match error {
        Error::Io(error) if error.kind() == std::io::ErrorKind::Interrupted => {
            return Err(Error::Io(error));
        }
        error if session.ocr() => session.skipped_image(out, source, why(&error)),
        Error::Limit(limit, most) => session.too_large(source, limit, most),
        error => session.skipped_image(out, source, error),
    }
    Ok(())
}

/// What one picture part gave: its places in `readings`, and the pictures that the caller gets.
pub(crate) struct Known {
    readings: Range<usize>,
    given: Vec<Given>,
}

impl Known {
    /// Read a part for the first time and keep what it gives.
    pub(crate) fn first(
        out: &mut Builder,
        session: &mut Session,
        read: impl FnOnce(&mut Builder, &mut Session) -> Result<()>,
    ) -> Result<Self> {
        let first = out.doc.readings.len();
        session.handed.given.clear();
        read(out, session)?;
        Ok(Self {
            readings: first..out.doc.readings.len(),
            given: session.handed.given.clone(),
        })
    }
    /// The same part at one more place, without its bytes.
    pub(crate) fn again(
        &self,
        out: &mut Builder,
        session: &mut Session,
        source: &Source,
    ) -> Result<()> {
        for &given in &self.given {
            session.count();
            session.show(out, given, source)?;
        }
        if session.ocr()
            && self.readings.is_empty()
            && out.doc.readings.len() >= out.limits.max_entries
        {
            // Past that limit a picture is only counted.
            session.skipped_image(out, source, "past max_entries");
        }
        for first in self.readings.clone() {
            session.again(out, first, source);
        }
        Ok(())
    }
}

/// Without OCR, the text that a picture in Windows metafile format draws itself, also
/// where the picture is extracted:
/// the PDF that Office for Mac keeps in it, read as a PDF, or its text records.
/// It stands at the place of the picture as text read from it, and a reading
/// names the file itself as its reader. An identical picture at another place
/// has its text at the first one. A metafile that cannot be read stays a
/// picture without text, as it was.
pub(crate) fn drawn(
    out: &mut Builder,
    session: &mut Session,
    source: Source,
    bytes: &[u8],
) -> Result<()> {
    if std::mem::take(&mut session.handed.told) || session.ocr() {
        return Ok(());
    }
    native_text(out, session, source, bytes)
}

fn native_text(
    out: &mut Builder,
    session: &mut Session,
    source: Source,
    bytes: &[u8],
) -> Result<()> {
    // Threads have read the words of most metafiles already. Only a few of their bytes are left.
    let drawings = session.drawings.clone();
    let ahead = drawings.as_ref().and_then(|drawings| drawings.find(bytes));
    // Photos and screenshots hold no text of their own. They are not hashed either.
    if out.doc.readings.len() >= out.limits.max_entries
        || (ahead.is_none() && !pictures::may_say(bytes))
    {
        return Ok(());
    }
    let words = ahead.as_ref().and_then(|ahead| ahead.words());
    if ahead.is_some() && words.is_none() {
        return Ok(());
    }
    // A digest takes longer than looking for words in a picture that has none. It is needed for
    // one with words, and to find such a picture again, which then has as many bytes.
    let size = ahead.as_ref().map_or(bytes.len(), |ahead| ahead.size());
    let digest = || words.map_or_else(|| doctwill_core::sha256(bytes), |w| w.sha256.clone());
    let dark = session.dark;
    let alike = session.drawn.get(&size);
    let known = alike.map(|alike| ((digest(), dark), alike));
    if let Some(&first) = known.as_ref().and_then(|(key, alike)| alike.get(key)) {
        let Some(first) = first else {
            return Ok(());
        };
        let mut reading = out.doc.readings[first].clone();
        reading.source = source;
        reading.start_block = out.doc.blocks.len();
        reading.end_block = reading.start_block;
        reading.status = doctwill_core::ReadStatus::Repeat;
        reading.same_as = Some(first);
        out.doc.readings.push(reading);
        return Ok(());
    }
    let key = known.map(|((key, _), _)| key);
    let read = |bytes: &[u8], crop, covers| match pictures::said(
        bytes,
        &out.limits,
        pictures::Stand { crop, dark, covers },
    ) {
        Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {
            Err(Error::Io(error))
        }
        found => Ok(found.ok().flatten()),
    };
    let found = match words {
        Some(_) => None,
        None => read(bytes, None, &[])?,
    };
    let found = found.as_ref().map(|(kind, said)| (*kind, said));
    let Some((kind, mut said)) = words.map(|words| (words.kind, &words.said)).or(found) else {
        return Ok(());
    };
    // A picture without words of its own withholds none: no notice, and the file stays whole.
    // Runs left out are words that may be seen, so they count.
    if said.nothing() {
        return Ok(());
    }
    let key = key.unwrap_or_else(digest);
    // Until its text is written it is one whose words are not told, wherever it stands again.
    let alike = session.drawn.entry(size).or_default();
    alike.insert((key.clone(), dark), None);
    // A picture that the file draws at no size gives no text at all, and one that it crops
    // that of the part that is left. Which those are is looked up once, at the first picture
    // with words, so that files without such pictures pay nothing for it.
    let package = session.package.take();
    let look =
        || crate::office_cut::cut(package.as_ref()?.view(), drawings.as_ref(), &session.covers);
    let cut = session.cut.get_or_insert_with(look);
    let part;
    if cut.as_ref().is_none_or(|cut| cut.pictures.contains(&key)) {
        let crop = cut.as_ref().and_then(|cut| cut.crops.get(&key));
        let whole = || match &ahead {
            Some(ahead) => ahead.bytes().map(Into::into),
            None => Some(std::borrow::Cow::Borrowed(bytes)),
        };
        let left = crop.and_then(|crop| Some((whole()?, *crop)));
        let covers = cut.as_ref().map_or(&[][..], |cut| cut.covers.areas(&key));
        let left = left.map(|(bytes, crop)| read(&bytes, Some(crop), covers));
        let Some((_, words)) = left.transpose()?.flatten() else {
            session.drawn_hidden.insert(key);
            return Ok(());
        };
        part = words;
        said = &part;
    }
    // Each run of text gives its words only where the drawing surely shows them. A PDF does
    // not say where its words stand in the drawing, so a clip that cuts something off or a hidden
    // run beside it leaves only the records' own words. Any other clip does so unless the records
    // fill a shape for each letter of the PDF.
    let (pdf, words) = match said {
        pictures::Said::Pdf(data, words) => (Some(data), words),
        pictures::Said::Lines(words) => (None, words),
    };
    let hidden = words.doubt || words.hidden > 0;
    let pdf = pdf.filter(|_| !hidden);
    if pdf.is_none() && words.lines.is_empty() && hidden && words.unread == 0 {
        session.drawn_hidden.insert(key);
        return Ok(());
    }
    let index = out.doc.readings.len();
    let start = out.doc.blocks.len();
    out.reading = Some(index);
    let shapes = words.clipped.then_some(words.filled);
    let written = match pdf {
        Some(data) => pdf_text(out, session.options, data, &source, shapes),
        None => Ok(true),
    };
    let shows = *written.as_ref().unwrap_or(&true);
    let written = written.and_then(|_| {
        if out.doc.blocks.len() == start && !words.lines.is_empty() {
            out.prose(&words.lines.join("\n"), Kind::Text, source.clone(), None)?;
            return Ok(true);
        }
        Ok(false)
    });
    out.reading = None;
    let records = written?;
    if records || pdf.is_none() {
        let left = &mut session.drawn_left;
        if words.unread > 0 {
            left.unread += words.unread;
            left.unread_in += 1;
        }
        if words.hidden > 0 {
            left.hidden += words.hidden;
            left.hidden_in += 1;
        }
        if words.cut && out.doc.blocks.len() > start {
            left.cut += 1;
        }
    }
    if out.doc.blocks.len() == start {
        if !shows {
            session.drawn_hidden.insert(key);
        }
        return Ok(());
    }
    // Where it stood before, it did not surely show its words.
    session.drawn_hidden.remove(&key);
    let name = match (records, kind) {
        (false, _) => "PDF in EMF",
        (true, Format::Svg) => "SVG text",
        (true, Format::Emf) => "EMF text records",
        (true, _) => "WMF text records",
    };
    out.doc.readings.push(doctwill_core::Reading {
        source,
        object: "picture".into(),
        start_block: start,
        end_block: out.doc.blocks.len(),
        status: doctwill_core::ReadStatus::Read,
        provider: "file".into(),
        model: name.into(),
        confidence: None,
        width: 0,
        height: 0,
        sha256: key.clone(),
        sent: Vec::new(),
        frame: None,
        same_as: None,
        reason: None,
        found: Default::default(),
    });
    let alike = session.drawn.entry(size).or_default();
    // Told once is told for every ground.
    alike.insert((key.clone(), !dark), Some(index));
    alike.insert((key, dark), Some(index));
    Ok(())
}

/// What the picture of a chart says about its trend lines.
pub(crate) fn fits(out: &Builder, bytes: &[u8]) -> Vec<String> {
    match pictures::said(bytes, &out.limits, None) {
        Ok(Some((_, pictures::Said::Lines(words)))) => words.fits,
        _ => Vec::new(),
    }
}

/// What the metafile pictures of a document left out of their text, told once.
pub(crate) fn drawn_report(out: &mut Builder, session: &mut Session) {
    let left = std::mem::take(&mut session.drawn_left);
    let some = |n: usize, one: &str, many: &str| match n {
        1 => one.to_owned(),
        n => format!("{n} {many}"),
    };
    if left.unread > 0 {
        out.warn(format!(
            "Left out {} of text in {}: a symbol font or glyph numbers do not say which characters they draw.",
            some(left.unread, "1 run", "runs"),
            some(left.unread_in, "a picture", "pictures")
        ));
        session.incomplete = true;
    }
    if left.cut > 0 {
        out.warn(format!(
            "The text of {} ends early: the records could not be read to the end.",
            some(left.cut, "a picture", "pictures")
        ));
        session.incomplete = true;
    }
    if left.hidden > 0 {
        out.warn(format!(
            "Left out {} of text in {}: {} may be hidden.",
            some(left.hidden, "1 run", "runs"),
            some(left.hidden_in, "a picture", "pictures"),
            if left.hidden == 1 { "it" } else { "they" }
        ));
        session.incomplete = true;
    }
    let hidden = std::mem::take(&mut session.drawn_hidden).len();
    if hidden > 0 {
        out.warn(format!(
            "The text of {} is not read: parts of {} may be hidden.",
            some(hidden, "a picture", "pictures"),
            if hidden == 1 { "it" } else { "them" }
        ));
        session.incomplete = true;
    }
}

/// The text of the one page of a PDF inside a picture, as the PDF reader writes it,
/// block by block at the place of the picture. The rows of a table stay together. Nothing, and `false`, if
/// the PDF says much more than the `shapes` that the drawing fills beside it can be letters.
fn pdf_text(
    out: &mut Builder,
    options: doctwill_core::Options,
    data: &[u8],
    source: &Source,
    shapes: Option<usize>,
) -> Result<bool> {
    let services = crate::Services::default();
    let options = doctwill_core::Options {
        location_markers: false,
        ..options
    };
    let mut session = Session::new(&services, options);
    let mut inner = Builder::new(
        std::path::Path::new("picture.pdf"),
        Format::Pdf,
        data,
        out.limits,
    )?;
    inner.table_style = out.table_style;
    inner.include_table_cells = out.include_table_cells;
    match crate::pdf::parse(&mut inner, data.to_vec().into(), &mut session) {
        Ok(()) => (),
        Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {
            return Err(Error::Io(error));
        }
        Err(_) => return Ok(true),
    }
    if inner.doc.metadata.fields.get("page_count") != Some(&serde_json::Value::from(1u64)) {
        return Ok(true);
    }
    let mut tables = std::mem::take(&mut inner.doc.tables).into_iter().peekable();
    let doc = &inner.doc;
    // Two letters can be one shape, and a drawing fills others too.
    let letters = || doc.content.chars().filter(|c| c.is_alphanumeric()).count();
    if shapes.is_some_and(|shapes| 10 * shapes < 9 * letters()) {
        return Ok(false);
    }
    let mut next = 0;
    while let Some(block) = doc.blocks.get(next) {
        if let Some(table) = tables.next_if(|table| table.start_block == next) {
            next = table.end_block.max(next + 1);
            recorded(out, doc, table, source)?;
            continue;
        }
        let text = (doc.content.get(block.start..block.end)).unwrap_or_default();
        let text = text.trim();
        if block.kind == Kind::Table {
            // A page keeps such a table as text. Every other document has a record of each.
            doctwill_renderers::grid(out, &crate::pdf::rows(text), Vec::new(), source.clone())?;
        } else if !text.is_empty() {
            if block.kind == Kind::Heading {
                // The title of a drawing is none of the document around it.
                let title = text.trim_start_matches('#').replace("**", "");
                let title = format!("**{}**", title.trim());
                out.block(&title, Kind::Text, source.clone(), None)?;
            } else {
                out.block(text, block.kind, source.clone(), block.level)?;
            }
            if doc.unescaped.contains_key(&next) {
                out.escaped();
            }
        }
        next += 1;
    }
    Ok(true)
}

/// A table of the document inside a picture, with its record.
fn recorded(out: &mut Builder, doc: &Document, mut table: Table, source: &Source) -> Result<()> {
    let first = out.doc.blocks.len();
    let blocks = (doc.blocks.get(table.start_block..table.end_block)).unwrap_or_default();
    let mut at = None;
    for block in blocks {
        match at {
            // Whatever stands between two rows.
            Some(at) => out.append(doc.content.get(at..block.start).unwrap_or("\n"))?,
            None if !out.doc.content.is_empty() => out.append("\n\n")?,
            None => (),
        }
        let start = out.start_block()?;
        out.append((doc.content.get(block.start..block.end)).unwrap_or_default())?;
        out.finish_block(start, block.kind, source.clone(), block.level)?;
        at = Some(block.end);
    }
    if !blocks.is_empty() {
        table.source = source.clone();
        (table.start_block, table.end_block) = (first, out.doc.blocks.len());
        out.doc.tables.push(table);
    }
    Ok(())
}

/// Why a picture could not be read, in words for its place.
fn why(error: &Error) -> String {
    match error {
        Error::Invalid(reason) | Error::Unsupported(reason) => reason.clone(),
        Error::Limit(name @ "max_archive_bytes", limit) => {
            format!("the pictures are larger than {name} ({limit}) allows")
        }
        Error::Limit(name, limit) => format!("it is larger than {name} ({limit}) allows"),
        other => other.to_string(),
    }
}
