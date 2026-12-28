#[path = "office_altchunk.rs"]
mod altchunk;
#[path = "office_boxes.rs"]
mod boxes;
#[path = "office_bullets.rs"]
pub(crate) mod bullets;
#[path = "office_columns.rs"]
mod columns;
#[path = "office_containers.rs"]
mod containers;
#[path = "office_decks.rs"]
mod decks;
#[path = "doc_lists/mod.rs"]
mod doc_lists;
#[path = "office_encoding.rs"]
pub(crate) mod encoding;
#[path = "office_fields.rs"]
pub(crate) mod fields;
#[path = "office_frames.rs"]
pub(crate) mod frames;
#[path = "office_heads.rs"]
mod heads;
#[path = "office_held.rs"]
pub(crate) mod held;
#[path = "office_joined.rs"]
pub(crate) mod joined;
#[path = "office_letters.rs"]
pub(crate) mod letters;
#[path = "office_links.rs"]
mod links;
#[path = "office_main.rs"]
pub(crate) mod main;
#[path = "office_margins.rs"]
pub(crate) mod margins;
#[path = "office_marks.rs"]
mod marks;
#[path = "office_math.rs"]
mod math;
#[path = "office_mend.rs"]
mod mend;
#[path = "office_names.rs"]
pub(crate) mod names;
#[path = "office_nesting.rs"]
mod nesting;
#[path = "office_notes.rs"]
mod notes;
#[path = "office_numbering.rs"]
pub(crate) mod numbering;
#[path = "office_opc.rs"]
mod opc;
#[path = "office_origins.rs"]
mod origins;
#[path = "office_package.rs"]
mod package;
#[path = "office_paper.rs"]
mod paper;
pub(crate) use package::{aligned, ampersands};
#[path = "office_note_labels.rs"]
mod note_labels;
#[path = "office_pictures.rs"]
pub(crate) mod pictures;
#[path = "office_references.rs"]
pub(crate) mod references;
#[path = "office_reports.rs"]
mod reports;
#[path = "office_salvage.rs"]
pub(crate) mod salvage;
#[path = "office_scene.rs"]
mod scene;
#[path = "office_silent.rs"]
mod silent;
#[path = "office_slides.rs"]
mod slides;
pub(crate) use slides::diagram_lines;
#[path = "office_strings.rs"]
mod strings;
#[path = "office_symbols.rs"]
mod symbols;
#[path = "office_text.rs"]
mod text;
pub(crate) use text::{evident, is_marker, target};
#[path = "office_titles.rs"]
mod titles;
#[path = "office_toggles.rs"]
mod toggles;
#[path = "office_unstyled.rs"]
mod unstyled;
pub(crate) use text::{comment_marker, note};
#[path = "office_word.rs"]
mod word;
#[path = "office_xml.rs"]
pub(crate) mod xml;
use crate::{
    charts::Exchange,
    picture_signs::{Sign, Signs},
    services::{Beside, Scope, Session},
};
use doctwill_core::marks::{own, parts, trim, words};
use doctwill_core::{Builder, Error, Format, Kind, Result, Source, invalid, scripts};
use doctwill_renderers::{Header, Look, shows};
use joined::Joined;
use office_oxide::{
    DocumentFormat as Office, DocumentIR,
    cfb::CfbReader,
    ir::{Element, Image, InlineContent, ParagraphAlignment, Section, TableCell, TextSpan},
    pptx::{BulletStyle, TextBody},
};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
    rc::Rc,
    sync::Arc,
};
use zip::ZipArchive;

/// A slide often needs several parts. Use the shared Office reader's
/// safety ceiling for ZIP entries, leaving OCR, media and batches alone.
pub(super) const PACKAGE_ENTRIES: usize = office_oxide::limits::DEFAULT_MAX_PACKAGE_ENTRIES;

pub(super) fn package_limit(limits: &doctwill_core::Limits) -> usize {
    // Respect existing Rust callers that assign a non-default max_entries.
    limits.max_package_entries.unwrap_or_else(|| {
        if limits.max_entries == doctwill_core::Limits::default().max_entries {
            PACKAGE_ENTRIES
        } else {
            limits.max_entries
        }
    })
}

/// The formats that are read here.
pub fn reads(format: Format) -> bool {
    matches!(
        format,
        Format::Docx
            | Format::Pptx
            | Format::Xlsx
            | Format::Xlsm
            | Format::Doc
            | Format::Ppt
            | Format::Pps
            | Format::Xls
            | Format::Odt
            | Format::Odp
            | Format::Ods
    )
}

pub fn parse(out: &mut Builder, bytes: bytes::Bytes, session: &mut Session) -> Result<()> {
    let legacy =
        out.doc.metadata.format == Format::Xls && bytes.starts_with(crate::xls_transfer::CFB);
    if !legacy && !bytes.starts_with(b"PK\x03\x04") {
        session.settled = true;
        return read(out, bytes, session, true);
    }
    session.settled = legacy;
    session.file = Some(bytes.clone());
    let before = out.doc.warnings.len();
    let result = read(out, bytes, session, true);
    let file = session.file.take().unwrap_or_default();
    match result {
        Err(error) if salvage::retry(&error, out, session) => {
            salvage::again(out, &file, session, before, error)
        }
        result => result,
    }
}

/// Hold the parts of a workbook in the buffer of its file: the readers of its cells want one piece. A
/// second hold on the buffer would copy it, so the file is found again in the new one.
fn together(file: bytes::Bytes, parts: &held::Parts, session: &mut Session) -> bytes::Bytes {
    let first = session
        .file
        .take_if(|first| first.as_ptr() == file.as_ptr());
    let length = first.map(|first| first.len());
    let bytes = bytes::Bytes::from(parts.hold_together(file));
    if let Some(length) = length {
        session.file = Some(bytes.slice(..length));
    }
    bytes
}

fn read(
    out: &mut Builder,
    file: bytes::Bytes,
    session: &mut Session,
    original: bool,
) -> Result<()> {
    #[cfg(test)]
    if file.as_ref() == b"PK\x03\x04test first pass" {
        panic!("failed before recovery");
    }
    let format = out.doc.metadata.format;
    let size = file.len();
    let mut bytes = Joined::from(file);
    let mut aligned: Option<Joined<_>> = None;
    let mut photos = None;
    let mut styled = false;
    let mut marks = notes::Marks::default();
    let mut chunks = altchunk::Chunks::default();
    let mut even = false;
    let mut floating = Vec::new();
    let mut master_bullets = Vec::new();
    // The pictures of each slide.
    let mut pages = Vec::new();
    let mut previews = HashMap::new();
    let mut references = references::References::new(&out.limits);
    let mut media = crate::media_files::Inventory::new(session);
    if matches!(
        format,
        Format::Xlsx
            | Format::Xlsm
            | Format::Docx
            | Format::Pptx
            | Format::Odt
            | Format::Odp
            | Format::Ods
    ) {
        let zip = ZipArchive::new(bytes.view()).map_err(invalid)?;
        let mut package = package::Package::new(zip);
        if crate::route::embedded(&bytes.file, package.offset()) {
            return Err(invalid("missing outer ZIP directory"));
        }
        let limit = package_limit(&out.limits);
        if package.len() > limit {
            return Err(Error::Limit("max_entries", limit));
        }
        let (mut unpacked, mut pictures) = (0u64, 0u64);
        // The body of a spreadsheet, of which a part can be enough
        let mut body = 0;
        let office = matches!(
            format,
            Format::Xlsx | Format::Xlsm | Format::Docx | Format::Pptx
        );
        let mut embedded = crate::properties::Embedded::default();
        let mut check = package.has_duplicate_names();
        let mut times = false;
        for i in 0..package.len() {
            // The central directory already gives the sizes and names.
            // Opening the local stream here would do that work twice.
            let part = package.by_index_data(i).map_err(invalid)?;
            let name = part.name_raw();
            // Check before the value reader can publish a sheet title.
            // A timestamp disagreement can surface on the last sheet.
            if original && matches!(format, Format::Xlsx | Format::Xlsm) {
                let time = |at: u64, start| {
                    (bytes.file)
                        .get(usize::try_from(at).ok()?..)?
                        .get(start..start + 4)
                };
                times |= time(part.header_start(), 10) != time(part.central_header_start(), 12);
            }
            embedded.member(format, name);
            if original && office && !check {
                check = opc::unusual(name);
            }
            unpacked = unpacked.saturating_add(part.size());
            if matches!(format, Format::Docx | Format::Pptx) && part.size() != 0 {
                references.part(name, (part.crc32(), part.size()));
            }
            if held::picture(name).is_some() {
                pictures = pictures.saturating_add(part.size());
            }
            if format == Format::Ods && name == b"content.xml" {
                body = part.size();
            }
        }
        embedded.publish(out);
        let most = out.limits.max_archive_bytes as u64;
        // Only a document or a slide deck is read together with its pictures.
        let crowded = unpacked > most && matches!(format, Format::Docx | Format::Pptx);
        let unpacked = unpacked - pictures + held::counted(pictures, &out.limits);
        let others = unpacked.saturating_sub(body);
        let part = (body > 0 && others < most).then_some(0);
        let full = Error::Limit("max_archive_bytes", out.limits.max_archive_bytes);
        let Some(remaining) = most.checked_sub(unpacked).or(part) else {
            if matches!(format, Format::Xlsx | Format::Xlsm)
                && let Ok(Some(copy)) = crate::long_sheets::shorten(&mut package.zip, &out.limits)
            {
                drop(package);
                drop(bytes);
                return read(out, copy.into(), session, original);
            }
            return Err(full);
        };
        let before = out.doc.warnings.len();
        // A damaged, unused local header can also look like a timestamp
        // mismatch. If the copy cannot be verified, keep the original
        // and let the normal reader check the parts it actually opens.
        if times && let Ok(Some(copy)) = package::align_times(&mut package, &bytes.file) {
            drop(package);
            drop(bytes);
            return read(out, copy.into(), session, true);
        }
        if original
            && let Some(main) = main::fixed(format)
            && package.index_for_name(main).is_none()
            && let Some(copy) = main::relocate(&mut package, main)?
        {
            drop(package);
            drop(bytes);
            return read(out, copy.into(), session, true);
        }
        // From here on several passes and the shared reader open the same parts.
        if office && let Some(parts) = held::find(&bytes.file) {
            drop(package);
            bytes = match format {
                Format::Docx | Format::Pptx => parts.hold(bytes.file),
                _ => together(bytes.file, &parts, session).into(),
            };
            // Without OCR or `extract_images` nobody looks at a photo.
            if !session.media() && matches!(format, Format::Docx | Format::Pptx) {
                photos = Some(held::Photos::look(&bytes, &out.limits));
            }
            if crowded {
                // Photos that nobody looks at give way. Of the others the first ones get the room.
                let fits = match &photos {
                    Some(photos) => {
                        let rest = photos.rest(&bytes).filter(|&rest| rest <= remaining);
                        rest.map(|_| bytes)
                    }
                    None => held::within(bytes, remaining),
                };
                let Some(fits) = fits else {
                    return Err(full);
                };
                bytes = fits;
            }
            let zip = ZipArchive::new(bytes.view()).map_err(invalid)?;
            package = package::Package::new(zip);
        } else if crowded {
            return Err(full);
        }
        check |= crate::properties::package(out, &mut package.zip);
        // A retry is bounded to one private copy, before any content
        // is emitted or a picture is sent to a provider.
        let mut budget = (original && unpacked <= most).then_some(remaining);
        macro_rules! recover {
            () => {
                if let Some(remaining) = budget.take() {
                    let warnings = out.doc.warnings.split_off(before);
                    if let Some(copy) = opc::repair(out, &mut package, remaining, office)? {
                        drop(package);
                        drop(bytes);
                        return read(out, copy.into(), session, false);
                    }
                    out.doc.warnings.extend(warnings);
                }
            };
        }
        // Changed parts take the place of the old ones for the passes that follow.
        macro_rules! exchange {
            ($parts:expr) => {
                let parts = $parts;
                // Keep the previous error order for parts awaiting a Unicode repair.
                if package.transcode && !parts.is_empty() {
                    aligned = Some(package::replace(&mut package, &parts)?.into());
                }
                if package.transcode {
                    recover!();
                } else if !parts.is_empty() {
                    let broken = package.broken
                        && !(format == Format::Pptx
                            && package::goes_on(&bytes.file[..size], &parts));
                    if let Some(places) = held::places(&mut package, &parts) {
                        drop(package);
                        // Stored media still refers to offsets in the original
                        // members. They are the same in the new package.
                        bytes = places.put(bytes, &parts);
                        let zip = ZipArchive::new(bytes.view()).map_err(invalid)?;
                        package = package::Package::new(zip);
                    } else {
                        aligned = Some(package::replace(&mut package, &parts)?.into());
                    }
                    package.broken = broken;
                }
            };
        }
        // A workbook can declare a different encoding in each table,
        // note or drawing. The worksheet index alone cannot detect it.
        if office && (check || session.book.is_some()) {
            recover!();
        }
        // Without its styles, a file would show what they hide.
        if !session.settled && mend::unstyled(&mut package, format) {
            return Err(invalid(mend::UNSTYLED));
        }
        if matches!(format, Format::Xlsx | Format::Xlsm) {
            let index = crate::visibility::index(package.zip.clone());
            if index.is_err() {
                recover!();
            }
            let mut index = index?;
            if let Some(names) = index.names.take() {
                let copy = names.copy(package.zip.clone())?;
                out.doc.warnings.truncate(before);
                out.doc.warnings.extend(names.warning());
                drop(package);
                drop(bytes);
                return read(out, copy.into(), session, original);
            }
            if index.sheets.values().any(|sheet| sheet.uses_strings)
                && let Some(part) = index.shared_part.as_ref()
                && strings::damaged(&mut package.zip, &bytes.file, part)?
            {
                let mut names: Vec<_> = index
                    .sheets
                    .iter()
                    .filter(|(_, sheet)| sheet.uses_strings)
                    .map(|(name, _)| name.as_str())
                    .collect();
                names.sort_unstable();
                out.warn(format!(
                    "Damaged shared strings for sheet {} ({part}). Some cell text may be missing or misplaced.",
                    names.join(", ")
                ));
                session.incomplete = true;
            }
            let result = crate::spreadsheet::xlsx(out, &bytes.file, index, session);
            // The value reader opens shared strings and styles after
            // checking sheet visibility. A different encoding there can
            // still prevent the workbook from opening.
            if matches!(result, Err(Error::Invalid(_)))
                && out.doc.blocks.is_empty()
                && out.doc.images.is_empty()
                && out.doc.readings.is_empty()
            {
                recover!();
            }
            // The description pass must see the same parts and visibility
            // decisions as the cell reader, including any XML conversion.
            if result.is_ok() && session.book.is_some() {
                session.recovered = Some(bytes.file);
            }
            return result;
        }
        let mut skipped = Vec::new();
        styled = format == Format::Docx && package.index_for_name("word/styles.xml").is_some();
        if format == Format::Docx {
            let mut found = word::Found::default();
            let parts = word::prepare(
                &mut package,
                remaining,
                out.limits.max_cells,
                out.limits.max_archive_bytes,
                &mut found,
                &mut media,
                &out.limits,
            )?;
            exchange!(parts);
            skipped.append(&mut found.skipped);
            skipped.extend(crate::symbol_fonts::left_out(&found.symbols.unknown));
            for name in found.lost {
                skipped.push(format!("Left out {name}: it is missing or cannot be read."));
                out.field("incomplete", true);
            }
            marks = found.marks;
            chunks = found.chunks;
            even = found.even;
            floating = found.floating;
            crate::visibility::left_out(out, "text", found.hidden);
            crate::visibility::left_out(out, "pictures", found.pictures);
            crate::visibility::left_out(out, "shapes", found.shapes);
            let nested = found.nested;
            if nested > 0 {
                out.warn(format!("Tables nested more than {} levels deep: {nested}. Their text was read as paragraphs of the cell around them.", nesting::DEPTH));
            }
        }
        if format == Format::Pptx {
            let mut hidden = slides::Concealed::default();
            let (parts, pictures) = slides::arrange(
                &mut package,
                &mut skipped,
                &mut hidden,
                &mut media,
                &out.limits,
            )?;
            pages = pictures;
            session.covers = hidden.covers;
            previews = hidden.previews;
            exchange!(parts);
            if session.notes.is_some() || session.options.include_slide_notes {
                master_bullets = bullets::notes_master(&mut package);
            }
            crate::visibility::left_out(out, "shapes", hidden.shapes);
            crate::visibility::left_out(out, "pictures", hidden.pictures);
            if hidden.guessed {
                out.field("incomplete", true);
            }
        }
        if package.broken && !session.settled && salvage::fresh(out, session) {
            return Err(invalid(mend::SKIPPED));
        }
        for warning in skipped {
            out.warn(warning);
        }
        if matches!(format, Format::Odt | Format::Odp | Format::Ods) {
            // The sizes were counted against the archive budget above. A body
            // beyond the bounds of a tree is refused, but a spreadsheet ends with
            // the last row within them. Common styles are left out.
            let xml = match format {
                Format::Ods => crate::ods::long::text(&mut package.zip, &out.limits, others),
                _ => crate::tree::text(&mut package.zip, "content.xml"),
            };
            if !xml
                .as_ref()
                .is_ok_and(|xml| !encoding::needs_conversion(xml.as_bytes()))
            {
                recover!();
            }
            let xml = xml?;
            let mut styles = String::new();
            let mut styles_untrusted = session.settled;
            if package.index_for_name("styles.xml").is_some() {
                let result = crate::tree::text(&mut package.zip, "styles.xml");
                if !result
                    .as_ref()
                    .is_ok_and(|xml| !encoding::needs_conversion(xml.as_bytes()))
                {
                    recover!();
                }
                match result {
                    // The rest of a part that breaks off could hide something.
                    Ok(text)
                        if !session.settled && !text.trim_end().ends_with("document-styles>") =>
                    {
                        return Err(invalid(mend::UNSTYLED));
                    }
                    Ok(text) => styles = text,
                    Err(error @ Error::Limit(..)) => {
                        out.warn(format!("styles.xml skipped: {error}"));
                        styles_untrusted = true;
                    }
                    Err(error) => return Err(error),
                }
            }
            if format == Format::Odp {
                media.odp(&mut package, &out.limits, &xml, &styles);
                media.report(out, session, &bytes);
            }
            let mut formulas = std::collections::HashMap::new();
            if matches!(format, Format::Odt | Format::Odp) {
                let mut candidates = Vec::new();
                for i in 0..package.len() {
                    if let Ok(part) = package.by_index_data(i)
                        && let Ok(name) = std::str::from_utf8(part.name_raw())
                        && let Some(folder) = name.strip_suffix("/content.xml")
                        && !folder.is_empty()
                        && folder != "."
                    {
                        candidates
                            .push((name.to_owned(), folder.trim_start_matches("./").to_owned()));
                    }
                }
                for (name, key) in candidates {
                    if let Ok(part_xml) = crate::tree::text(&mut package.zip, &name)
                        && part_xml.contains("http://www.w3.org/1998/Math/MathML")
                        && let Some(rendered) = crate::markup::mathml(&part_xml)
                    {
                        formulas.insert(key, rendered);
                    } else {
                        // A rendered MathML object is part of the page, not a
                        // separate document left out of the reading.
                        embedded.add("OpenDocument object");
                    }
                }
                embedded.publish(out);
            }
            let metafiles = matches!(format, Format::Odt | Format::Odp)
                && (0..package.len()).any(|i| {
                    package.by_index_data(i).is_ok_and(|part| {
                        let name = part.name_raw();
                        name.len() >= 4
                            && matches!(
                                name[name.len() - 4..].to_ascii_lowercase().as_slice(),
                                b".emf" | b".wmf" | b".emz" | b".wmz" | b".svg"
                            )
                    })
                });
            if !session.media()
                && !metafiles
                && !(format == Format::Odp && session.services.video.is_some())
            {
                return crate::odf::parse(
                    out,
                    None,
                    &xml,
                    &styles,
                    &formulas,
                    session.options.location_markers,
                );
            }
            // With OCR, the pictures the content names are read from the package,
            // together within max_archive_bytes.
            let limit = out.limits.max_archive_bytes;
            let mut left = limit.saturating_sub(xml.len() + styles.len());
            let mut parts = |name: &str| -> std::result::Result<Vec<u8>, String> {
                let gone = || format!("the picture {name} is not in the file");
                let part = package.by_name(name).map_err(|_| gone())?;
                let mut data = Vec::new();
                part.take(left as u64 + 1)
                    .read_to_end(&mut data)
                    .map_err(|_| gone())?;
                left = left.checked_sub(data.len()).ok_or_else(|| {
                    format!("the pictures are larger than max_archive_bytes ({limit}) allows")
                })?;
                Ok(data)
            };
            if metafiles && styles_untrusted {
                session.cut = Some(None);
            }
            let pictures = crate::media::Pictures {
                session,
                parts: &mut parts,
            };
            let markers = pictures.session.options.location_markers;
            return crate::odf::parse(out, Some(pictures), &xml, &styles, &formulas, markers);
        }
        // The chart reader needs a new directory only after a rewrite.
        let length = aligned.as_ref().unwrap_or(&bytes).len();
        let archive = if let Some(copy) = &aligned {
            ZipArchive::new(copy.view()).map_err(invalid)?
        } else {
            package.zip
        };
        match (session.charts.prepare(out, archive, length), aligned.take()) {
            (Some(Exchange::Copy(copy)), _) => aligned = Some(copy.into()),
            (Some(Exchange::Parts(places, parts)), Some(copy)) => {
                aligned = Some(places.put(copy, &parts));
            }
            (Some(Exchange::Parts(places, parts)), None) => bytes = places.put(bytes, &parts),
            (None, copy) => aligned = copy,
        }
    }
    if !matches!(format, Format::Docx | Format::Pptx) {
        crate::properties::compound(out, &bytes.file);
    }
    media.report(out, session, &bytes);
    let kind = match format {
        Format::Doc => Office::Doc,
        Format::Docx => Office::Docx,
        Format::Xls => Office::Xls,
        Format::Ppt | Format::Pps => Office::Ppt,
        Format::Pptx => Office::Pptx,
        _ => unreachable!(),
    };
    // An attached workbook is a separate source. Expanding its hidden
    // sheets into a Word paragraph destroys cell scope and inflates RAG inputs.
    let mut settings = office_oxide::options::ParseOptions::default();
    settings.limits.embedded_depth = 0;
    settings.limits.package_entries = package_limit(&out.limits);
    // The budget for text grows with the file, not with the parts that are held behind it.
    if matches!(kind, Office::Docx | Office::Pptx) {
        use office_oxide::limits::{TEXT_BUDGET_CHARS_PER_INPUT_BYTE, TEXT_BUDGET_FLOOR_CHARS};
        let scaled = (size as u64).saturating_mul(TEXT_BUDGET_CHARS_PER_INPUT_BYTE);
        let scaled = usize::try_from(scaled).unwrap_or(usize::MAX);
        let most = &mut settings.limits.text_chars;
        *most = (*most).min(scaled.max(TEXT_BUDGET_FLOOR_CHARS));
    }
    let mut workbook_stream = None;
    let records = match kind {
        Office::Xls => {
            let (records, clear, stream) =
                crate::xls_records::Records::workbook(&bytes.file, session.media(), true);
            aligned = clear.map(Joined::from);
            workbook_stream = stream;
            Some(records)
        }
        _ => None,
    };
    let mut package = aligned.unwrap_or(bytes);
    // The older formats are no packages: they stand in the first piece alone.
    let bytes = &mut package.file;
    let mut streams = None;
    if kind == Office::Ppt
        && let Ok(mut file) = CfbReader::new(Cursor::new(&bytes[..]))
    {
        if crate::ppt95::try_parse(out, &mut file, session)? {
            return Ok(());
        }
        streams = crate::ppt_pictures::streams(&mut file, true);
    }
    let mut shapes = crate::ppt_pictures::Shapes::read(streams.as_mut());
    if let Some(deck) = &mut streams
        && !crate::ppt_hidden::conceal(bytes, deck, std::mem::take(&mut shapes.covered), out)
    {
        return Ok(());
    }
    let mut labels =
        (kind == Office::Doc).then(|| doc_lists::Labels::read(bytes, out.limits.max_output_bytes));
    if let Some(labels) = &mut labels {
        let mut original = Vec::<u8>::from(std::mem::take(bytes));
        labels.conceal(&mut original, out)?;
        *bytes = original.into();
    }
    if let Some(old) = &streams
        && let Some(padded) = crate::ppt_outline::pad(bytes, &old.main)
    {
        *bytes = padded.into();
        streams = (CfbReader::new(Cursor::new(&bytes[..])).ok())
            .and_then(|mut file| crate::ppt_pictures::streams(&mut file, false));
    }
    if let Some(deck) = &streams
        && let Some((copy, texts)) = crate::ppt_runs::lighter(bytes, &deck.main)?
    {
        *bytes = copy.into();
        let texts = match texts {
            1 => "1 text".into(),
            _ => format!("{texts} texts"),
        };
        out.warn(format!(
            "Links and raised letters in {texts} were not read: the letters there change too often."
        ));
    }
    let (mut whole, mut guesses, mut runs) = (None, None, Vec::new());
    if matches!(kind, Office::Docx | Office::Pptx) && !session.media() {
        let length = package.more.len();
        (package, guesses) = held::thin(package, photos.take(), &out.limits, true);
        let thinned = package.more.len() > length;
        // While nobody else holds the package, it grows in its place.
        if kind == Office::Pptx {
            runs = decks::runs(&mut package);
        }
        whole = thinned.then(|| Joined::new(package.file.clone(), package.more.slice(..length)));
    }
    // Which metafiles the file crops or draws at no size is looked up when a picture first
    // has words. Other formats cannot say, so their metafiles give no text.
    session.cut = None;
    session.package = matches!(kind, Office::Docx | Office::Pptx).then(|| package.clone());
    let mut deck = (kind == Office::Pptx).then(|| package.clone());
    let doc_bytes = (kind == Office::Doc).then(|| package.file.clone());
    let xls_bytes = (kind == Office::Xls).then(|| package.file.clone());
    let formulas = records.as_ref().and_then(|records| {
        crate::xls_book::inventory::Inventory::new(
            out,
            &package.file,
            workbook_stream,
            records,
            session.options.include_formulas,
        )
    });
    let plotted = records.as_ref().is_some_and(|records| {
        let mut sheets = 0..records.sheets.len();
        sheets.any(|index| records.plotted(index).next().is_some())
    });
    let plotted = plotted.then(|| package.file.clone());
    let mut fixed = names::Fixed::default();
    let name = out.doc.metadata.filename.clone();
    let name = name.as_str();
    let old = |file| shapes.without(file);
    let mut document = names::open(package, runs, kind, &settings, name, old, &mut fixed);
    // The photos are looked at beside the reader. It tells what is wrong with a damaged one.
    if let Some(guesses) = guesses.as_mut() {
        references.short = std::mem::take(&mut guesses.short);
    }
    let checked = guesses.map(held::Guesses::check).transpose();
    session.drawings = checked.as_ref().ok().cloned().flatten().flatten();
    if let Err(photos) = checked
        && let Some(whole) = whole
    {
        let (package, mut guesses) = held::thin(whole, Some(photos), &out.limits, false);
        references.short = guesses
            .as_mut()
            .map(|g| std::mem::take(&mut g.short))
            .unwrap_or_default();
        session.drawings = guesses.and_then(|guesses| guesses.check().ok().flatten());
        session.package = Some(package.clone());
        deck = deck.map(|_| package.clone());
        fixed = names::Fixed::default();
        document = names::open(package, Vec::new(), kind, &settings, name, old, &mut fixed);
    }
    let mut document = document?;
    crate::visibility::left_out(out, "shapes", fixed.hidden);
    if !fixed.lost.is_empty() && !session.settled && salvage::fresh(out, session) {
        return Err(invalid(mend::SKIPPED));
    }
    for name in fixed.lost {
        out.warn(format!("Left out {name}: it cannot be read."));
        out.field("incomplete", true);
    }
    // A style can hide its text. Text whose styles are there and say nothing is not told before
    // they have been looked for.
    if styled
        && !session.settled
        && let Some(doc) = document.one().as_docx()
        && (doc.styles.as_ref()).is_none_or(|s| s.styles.is_empty() && s.doc_defaults.is_none())
    {
        return Err(invalid(mend::UNSTYLED));
    }
    if let Some(doc) = document.one().as_docx() {
        crate::visibility::left_out(out, "text", word::inherited(doc, even));
    }
    // The tables of a legacy workbook are written from its cells, see `xls`. It gets no tree of them.
    let outline = (document.one().as_xls()).and_then(crate::xls_outline::read);
    let mut ir = outline.unwrap_or_else(|| document.tree());
    let styled = match (document.one().as_docx(), &mut labels) {
        (Some(doc), _) => unstyled::Styled::of(doc, &ir.sections),
        (_, Some(labels)) => unstyled::Styled::old(labels.styles()),
        _ => unstyled::Styled::default(),
    };
    if let Some(doc) = document.one().as_docx() {
        let [notes, comments] = notes::withhold(doc, even, &marks, &mut ir);
        crate::visibility::left_out(out, "notes", notes);
        crate::visibility::left_out(out, "comments", comments);
        if let Some(file) = &session.package {
            crate::visibility::left_out(out, "text", paper::withhold(&mut ir, file, even));
        }
    }
    // The shared reader goes on without a part that it cannot read. More of it may be left.
    let skipped = ir.metadata.warnings.iter().any(|said| mend::skipped(said));
    if skipped && !session.settled && salvage::fresh(out, session) {
        return Err(invalid(mend::SKIPPED));
    }
    if let Some(labels) = labels {
        even = labels.even();
        session.cut = Some(labels.cut(document.one().as_doc()).map(Into::into));
        let bytes = doc_bytes.as_deref().unwrap_or_default();
        let floated = match session.media() {
            true => labels.floating(bytes),
            false => Vec::new(),
        };
        marks = labels.apply(&mut ir, out, bytes, &mut floating);
        if let Some(last) = ir.sections.last_mut() {
            last.elements.extend(floated);
        }
    }
    // The notes of each slide, for an index that reads them beside the text.
    let extras = session.options.include_slide_notes;
    let mut spoken = if session.notes.is_some() || extras {
        spoken(&document, &master_bullets)
    } else {
        Vec::new()
    };
    // Retain the shared comment parts without duplicating the comment text.
    let comments: Vec<_> = if extras {
        document.slides().map(|s| s.comment_parts.clone()).collect()
    } else {
        Vec::new()
    };
    let mut printed = std::collections::HashSet::new();
    let mut included = [0usize; 2];
    if let Some(streams) = streams {
        let mut charts = crate::ppt_charts::Charts::new(&mut session.charts, &out.limits);
        let deck = document.one().as_ppt();
        pages = crate::ppt_tables::apply(out, &streams, deck, &mut ir, &mut spoken, &mut charts);
        if let Some((count, limit)) = charts.lost() {
            crate::room::missing(out, "embedded object", "the deck", count, limit);
        }
        // The cells of tables are told by their text, so its signs are drawn after them.
        for section in &mut ir.sections {
            crate::symbol_fonts::draw(&mut section.elements);
        }
    }
    reports::remove(document.one(), &mut ir);
    let mut origins = Vec::new();
    for (slide, section) in document.slides().zip(&mut ir.sections) {
        let mut ids = origins::for_slide(slide, section);
        titles::raise(slide, section);
        bullets::apply(slide, section);
        bullets::diagrams(section, &mut ids);
        origins::tabulated(slide, section, &mut ids, out.limits.max_cells);
        crate::slide_heads::raise(&mut section.elements);
        origins.push(ids);
    }
    let mut shape_ids = Vec::new();
    let count = match kind {
        Office::Pptx => Some(document.slides().count()),
        _ => document.one().as_ppt().map(|deck| deck.slides.len()),
    };
    // Count the slides with nonblank notes before excluding hidden
    // slides and dropping the parsed deck. Notes never enter the body.
    if kind == Office::Pptx {
        use office_oxide::pptx::TextContent;
        // Shared notes parts can be arbitrarily large. Inspect each
        // body once even when several slides point to the same part.
        let mut seen = std::collections::HashMap::new();
        let notes = document
            .slides()
            .filter_map(|s| s.notes.as_ref())
            .filter(|body| {
                let key = std::sync::Arc::as_ptr(body);
                *seen.entry(key).or_insert_with(|| {
                    body.paragraphs
                        .iter()
                        .flat_map(|p| &p.content)
                        .any(|item| match item {
                            TextContent::Run(run) => !run.text.trim().is_empty(),
                            TextContent::Field(field) => !field.text.trim().is_empty(),
                            TextContent::LineBreak => false,
                        })
                })
            })
            .count();
        crate::visibility::left_out(out, "notes", notes);
        // Comments reach each slide as endnotes and stay out of the text
        // with the notes, so they are counted too. The shared reader keeps
        // only comments with words; a part several slides name counts once.
        let mut parts = std::collections::HashSet::new();
        let comments = document
            .slides()
            .flat_map(|s| &s.comment_parts)
            .filter(|part| parts.insert(std::sync::Arc::as_ptr(part).cast::<()>()))
            .map(|part| part.len())
            .sum();
        crate::visibility::left_out(out, "comments", comments);
    } else if let Some(deck) = document.one().as_ppt() {
        // MS-PPT Tx_TYPE_NOTES belongs to the notes body, unlike the
        // date, slide-number and header placeholders on the same page.
        let notes = deck
            .slides
            .iter()
            .filter(|slide| {
                slide.text_runs.iter().any(|run| {
                    run.text_type == office_oxide::ppt::TextType::Notes
                        && !run.text.trim().is_empty()
                })
            })
            .count();
        crate::visibility::left_out(out, "notes", notes);
    }
    if kind == Office::Ppt {
        session.cut = Some(shapes.cut(document.one().as_ppt()));
    }
    // Only legacy worksheets are read again, and the pictures of legacy slides are placed one slide
    // after the other. The rest is freed before writing.
    let document = matches!(kind, Office::Xls | Office::Ppt).then_some(document);
    let deck_pictures = {
        let slides = (document.as_ref()).and_then(|document| document.one().as_ppt());
        shapes.place(out, slides, &mut ir.sections)
    };
    let mut sheets = records
        .zip((document.as_ref()).and_then(|document| document.one().as_xls()))
        .map(|(records, book)| {
            crate::xls::Sheets::new(out, records, book, plotted, formulas, &mut ir.sections)
        });
    // The shared reader reports damage it read around only in its metadata.
    for warning in &ir.metadata.warnings {
        out.warn(warning.clone());
    }
    if ir.metadata.text_truncated {
        out.field("incomplete", true);
        out.warn("Part of the text could not be recovered from the file.".into());
    }
    let slides = count.is_some();
    if let Some(count) = count {
        out.field("slide_count", count);
    }
    let mut writer = text::Writer::new(matches!(kind, Office::Doc | Office::Docx), marks);
    writer.chunks = chunks;
    if matches!(kind, Office::Doc | Office::Docx) {
        let drawn = matches!(kind, Office::Docx);
        for section in &mut ir.sections {
            frames::open(&mut section.elements, drawn);
        }
        if let Some(last) = ir.sections.last_mut() {
            writer.set_aside(&mut last.elements);
        }
        heads::correct(&mut ir.sections);
        unstyled::find(&mut ir.sections, &styled);
        for section in &mut ir.sections {
            unstyled::paper(section);
        }
    }
    // Every position must still identify the same top-level table after
    // recovery, text box expansion and removal of invisible content.
    if !floating.is_empty()
        && ir
            .sections
            .iter()
            .filter(|section| !section.hidden)
            .flat_map(|section| &section.elements)
            .filter(|item| matches!(item, Element::Table(_)))
            .count()
            != floating.len()
    {
        floating.clear();
    }
    let mut floating = floating.into_iter();
    let mut element = 0;
    let word_breaks = session.options.location_markers && kind == Office::Docx;
    let mut logical_page = 1usize;
    let mut silent = silent::Silent::default();
    // A pass that failed may have left some notes.
    session.notes.iter_mut().for_each(Vec::clear);
    let mut heard = 0;
    // The first slide with a chart that found no room, how many there are, and the limit.
    let mut lost: Option<(usize, usize, crate::room::Limit)> = None;
    let mut feet = crate::slide_feet::Feet::default();
    // Where a slide has no place among them, the pictures of all of them are not known. The text of the
    // masters comes after the slides.
    let known = count == Some(pages.len());
    let shown = |(section, page): (&Section, _)| (!section.hidden).then_some(page);
    let mut signs = Signs::new((ir.sections.iter().zip(pages).map(shown)).filter(|_| known));
    let mut margins = margins::Margins::new(matches!(kind, Office::Doc | Office::Docx), even);
    for (index, mut section) in ir.sections.into_iter().enumerate() {
        if kind == Office::Ppt {
            // The shared reader gives the title of a slide the level of the deck.
            for element in &mut section.elements {
                if let Element::Heading(title) = element {
                    title.level = title.level.max(crate::slide_titles::LEVEL);
                }
            }
            // Each picture is named by its place among those of its slide. What OCR reads in the picture
            // of an object takes the place of its words, so the name of the object stands apart.
            let apart = |name: &str| session.ocr() && session.charts.named(name).is_none();
            origins.push(deck_pictures.put(index, &mut section.elements, apart));
        }
        margins.read(out, session, &mut writer, &mut section, index + 1)?;
        if matches!(kind, Office::Doc | Office::Docx) {
            text::entitle(&mut section.elements);
            text::continuations(&mut section.elements);
        }
        let shows = silent.note(&mut section, index + 1, slides);
        if section.hidden {
            // Hidden sheets and slides.
            match kind {
                Office::Xls => crate::visibility::left_out(out, "sheets", 1),
                Office::Ppt | Office::Pptx => crate::visibility::left_out(out, "slides", 1),
                _ => {}
            }
            continue;
        }
        if let Some(notes) = session.notes.as_mut()
            && let Some(text) = spoken.get(index)
            && !text.trim().is_empty()
        {
            heard += text.len();
            let limit = out.limits.max_output_bytes;
            if heard > limit {
                return Err(Error::Limit("max_output_bytes", limit));
            }
            notes.push((Beside::Slide(index + 1), text.to_string()));
        }
        if let Some(sheets) = &sheets
            && !sheets.strip(out, index, &mut section)
        {
            continue;
        }
        if slides {
            section.speaker_notes = None;
            section
                .elements
                .retain(|e| !matches!(e, Element::Endnote(_)));
        }
        if slides {
            pictures::unframe(&mut section.elements);
            if known
                && !previews.is_empty()
                && let Some(ids) = origins.get(index)
            {
                for (elem, id) in section.elements.iter_mut().zip(ids) {
                    if let (Element::Image(image), Some(id)) = (elem, id)
                        && image.alt_text.is_none()
                        && image.data.is_some()
                    {
                        image.alt_text = previews.remove(&(index, *id));
                    }
                }
            }
        }
        pictures::describe(&mut section.elements, slides);
        if count.is_some_and(|count| index < count) {
            feet.part(&mut section.elements, origins.get_mut(index));
        }
        let location = if count.is_some_and(|count| index >= count) {
            // Fixed text of the layouts and masters is on every slide.
            Some(Source::Document)
        } else if slides {
            if session.options.location_markers {
                out.mark("slide", index + 1);
            }
            Some(Source::Slide { slide: index + 1 })
        } else if kind == Office::Xls {
            let sheet = section
                .title
                .clone()
                .unwrap_or_else(|| format!("Sheet {}", index + 1));
            let markers = session.options.location_markers;
            let begin = out.place();
            if markers {
                out.mark("sheet", index + 1);
            }
            let title = |out: &mut _| sheet_title(out, &sheet, markers);
            let there = match &mut sheets {
                Some(sheets) => sheets.title(out, index, title)?,
                None => title(out).map(|()| true)?,
            };
            if !there {
                out.back(begin);
                break;
            }
            Some(Source::Sheet { sheet, row: None })
        } else {
            None
        };
        let run_in = if matches!(kind, Office::Docx | Office::Doc) {
            heads::run_in(&section)
        } else {
            Default::default()
        };
        let (before, aside) = (out.doc.blocks.len(), feet.blocks);
        let mut bare = 0;
        let mut ids = origins.get(index).into_iter().flatten();
        let holds = if writer.waits() {
            text::holds(&section.elements)
        } else {
            Vec::new()
        };
        for (at, item) in section.elements.into_iter().enumerate() {
            // A footer stands before the notes that end the document.
            if matches!(item, Element::Footnote(_) | Element::Endnote(_)) {
                margins.end(out, session, &mut writer)?;
            }
            element += 1;
            let floated_table = (!floating.as_slice().is_empty()
                && matches!(item, Element::Table(_))
                && floating.next() == Some(true))
            .then_some(out.doc.tables.len());
            // Word has logical page breaks, not authoritative print geometry.
            if word_breaks {
                let before = match &item {
                    Element::Paragraph(p) => p.page_break_before,
                    Element::Heading(h) => h.page_break_before,
                    Element::PageBreak => true,
                    _ => false,
                };
                if before && element > 1 {
                    logical_page += 1;
                    out.mark("page", logical_page);
                }
            }
            if let Some(sheets) = &mut sheets
                && matches!(item, Element::Table(_))
            {
                sheets.write(out, index)?;
                continue;
            }
            let source = location.clone().unwrap_or(Source::Element { element });
            if matches!(kind, Office::Pptx | Office::Docx) {
                references.visit(&source, &item);
            }
            if location.is_none() {
                let pictures = out.doc.pictures.get_or_insert_default();
                pictures.extend(pictures::holds(&item).then_some(element));
            }
            let start = out.doc.blocks.len();
            let id = ids.next().copied().flatten();
            session.dark = signs.dark(index, id);
            // An object that is a chart has its mark for a name.
            let name = match &item {
                Element::Image(image) if kind == Office::Ppt => image.alt_text.as_deref(),
                _ => None,
            };
            if let Some(chart) = name.and_then(|name| session.charts.named(name)) {
                if let Element::Image(Image {
                    data: Some(data), ..
                }) = &item
                {
                    let read = || crate::media::fits(out, data);
                    session.charts.fit(chart, data, read);
                }
                let write = |out: &mut _| session.charts.emit(chart, out, &source, None);
                match &mut lost {
                    Some((_, count, _)) => *count += 1,
                    None => {
                        lost = crate::room::whole(out, write)?.map(|limit| (index + 1, 1, limit))
                    }
                }
                // Its picture says the same. It is kept where pictures are, and nobody has to read it.
                if let Element::Image(Image {
                    data: Some(data), ..
                }) = &item
                {
                    let scope = std::mem::replace(&mut session.scope, Scope::Pages);
                    let kept = crate::media::embedded(out, session, source, data);
                    session.scope = scope;
                    kept?;
                }
            } else if slides
                && !session.ocr()
                && let Element::Image(image) = &item
            {
                let words = image.alt_text.clone();
                let sign = signs.of(index, id, words.as_deref());
                bare += picture(out, session, &mut writer, item, source, sign)?;
                if sign == Sign::Said {
                    // The words of a logo say nothing about a second slide.
                    let blocks = start..out.doc.blocks.len();
                    feet.again(index + 1, "picture", &words.unwrap_or_default(), blocks);
                }
            } else {
                let write = |out: &mut Builder| {
                    let mut item = item;
                    if let Some(title) = run_in.get(&at)
                        && let Element::Paragraph(p) = &mut item
                    {
                        out.prose(title, Kind::Heading, source.clone(), Some(2))?;
                        p.content.drain(..2);
                    }
                    render(out, session, &mut writer, item, source)
                };
                match &mut sheets {
                    Some(sheets) => sheets.beside(out, index, write)?,
                    None => write(out)?,
                }
            }
            if let Some(table) = floated_table
                && out.doc.tables.get(table).is_some_and(|table| {
                    table.source == (Source::Element { element }) && table.parent_cell.is_none()
                })
            {
                out.doc.floating_tables.push(table);
            }
            feet.element(index + 1, at, start..out.doc.blocks.len());
            if let Some(id) = id.filter(|_| kind == Office::Pptx)
                && out.doc.blocks.len() > start
            {
                // Element ranges include every paragraph in a text box and every row of a chart.
                shape_ids.resize(start, None);
                shape_ids.resize(out.doc.blocks.len(), Some(id));
            }
            while !holds.get(at).is_some_and(|&holds| holds)
                && let Some(note) = writer.called()
            {
                element += 1;
                render(out, session, &mut writer, note, Source::Element { element })?;
            }
        }
        if let Some(sheets) = &mut sheets {
            sheets.expressions(session.xls.as_deref_mut(), index);
            sheets.shapes(out, index)?;
            sheets.charts(out, index)?;
            sheets.notes(out, index, session.notes.as_mut());
        }
        margins.end(out, session, &mut writer)?;
        if kind == Office::Pptx {
            session.read_media(out, index + 1)?;
        }
        if slides && extras {
            let source = Source::Slide { slide: index + 1 };
            if let Some(note) = spoken.get(index).filter(|n| !n.trim().is_empty()) {
                out.prose("## Speaker notes", Kind::Heading, source.clone(), Some(2))?;
                out.prose(note, Kind::Text, source.clone(), None)?;
                included[0] += 1;
            }
            let mut first = true;
            for part in comments.get(index).into_iter().flatten() {
                if !printed.insert(std::sync::Arc::as_ptr(part).cast::<()>()) {
                    continue;
                }
                for comment in part.iter() {
                    if first {
                        out.prose("## Comments", Kind::Heading, source.clone(), Some(2))?;
                        first = false;
                    }
                    let name = comment.author.as_deref().filter(|s| !s.trim().is_empty());
                    let text = match name {
                        Some(name) => format!("{name} — {}", comment.text),
                        None => comment.text.clone(),
                    };
                    out.prose(&text, Kind::Text, source.clone(), None)?;
                    included[1] += 1;
                }
            }
        }
        // A slide that says only what the feet of others say has no text of its own.
        let own = out.doc.blocks.len() - before - bare - (feet.blocks - aside);
        if count.is_some_and(|count| index < count) && own == 0 {
            silent.slide(index + 1, shows);
        }
    }
    margins.end(out, session, &mut writer)?;
    if kind == Office::Docx {
        session.read_media(out, 0)?;
    }
    if slides && out.unsign() {
        shape_ids.clear();
    }
    if let Some((slide, count, limit)) = lost {
        let place = format!("slide {slide} and those behind it");
        crate::room::missing(out, "chart", &place, count, limit);
    }
    if extras
        && let Some(counts) = out
            .doc
            .metadata
            .fields
            .get_mut("hidden_content")
            .and_then(|v| v.as_object_mut())
    {
        for (key, shown) in ["notes", "comments"].into_iter().zip(included) {
            if let Some(count) = counts.get(key).and_then(|n| n.as_u64()) {
                if count <= shown as u64 {
                    counts.remove(key);
                } else {
                    counts.insert(key.into(), (count - shown as u64).into());
                }
            }
        }
        if counts.is_empty() {
            out.doc.metadata.fields.remove("hidden_content");
        }
    }
    feet.report(out);
    if !shape_ids.is_empty() {
        shape_ids.resize(out.doc.blocks.len(), None);
        out.field("block_shapes", shape_ids);
    }
    if let Some(sheets) = &mut sheets {
        sheets.report(out);
        if let Some(xls_bytes) = &xls_bytes {
            if session.options.include_workflows {
                sheets.workflows(out, xls_bytes, session.options.include_macro_source);
            } else {
                crate::workflows::count_xls(out, xls_bytes);
            }
        }
    }
    crate::media::drawn_report(out, session);
    if let Some(deck) = &deck {
        silent.backdrops(deck.view());
    }
    references.finish(out);
    silent.report(out, session, &mut writer, slides)
}

/// Whether a picture is a metafile, or what is left of one.
fn draws(session: &Session, data: &[u8]) -> bool {
    let known = |drawings: &held::Drawings| drawings.find(data).is_some();
    crate::pictures::is_drawing(data) || session.drawings.as_ref().is_some_and(known)
}

/// A picture of a slide: its sign, and the words of a drawing that says them itself. The number of
/// signs that say nothing but that there is a picture.
fn picture(
    out: &mut Builder,
    session: &mut Session,
    writer: &mut text::Writer,
    mut item: Element,
    source: Source,
    sign: Sign,
) -> Result<usize> {
    let (mut drawing, mut words, mut linked) = (None, String::new(), false);
    let mut signed = false;
    if let Element::Image(image) = &mut item {
        let data = image.data.take();
        if let Some(data) = data.as_ref().filter(|_| session.hands()) {
            signed = crate::media::given(out, session, &source, image.alt_text.as_deref(), data)?;
        }
        drawing = data.filter(|data| draws(session, data));
        words = image.alt_text.clone().unwrap_or_default();
        linked = image.source_url.is_some();
    }
    if signed {
        if linked {
            // The address of a picture that lies elsewhere is a sign of its own.
            let address = writer.markdown(&mut item);
            out.prose(trim(&address), Kind::Text, source.clone(), None)?;
        }
        if let Some(data) = drawing {
            crate::media::drawn(out, session, source, &data)?;
        }
        return Ok(0);
    }
    let shown = writer.markdown(&mut item);
    let shown = trim(&shown);
    let before = out.doc.blocks.len();
    let mut signs = 0;
    if linked && !shown.is_empty() {
        // The address of a picture that lies elsewhere is a sign of its own.
        out.prose(shown, Kind::Text, source.clone(), None)?;
    } else if !words.is_empty() {
        out.picture(&words, shown, source.clone())?;
        signs = out.doc.blocks.len() - before;
    }
    let start = out.doc.blocks.len();
    if let Some(data) = drawing {
        crate::media::drawn(out, session, source.clone(), &data)?;
    }
    let bare = sign == Sign::Place && shown.is_empty() && out.doc.blocks.len() == start;
    if bare {
        out.picture("", "", source)?;
    }
    Ok(signs + usize::from(bare))
}

fn render(
    out: &mut Builder,
    session: &mut Session,
    writer: &mut text::Writer,
    mut item: Element,
    source: Source,
) -> Result<()> {
    if matches!(out.doc.metadata.format, Format::Docx | Format::Doc) {
        // Old Word can store a page-number placeholder as a single NUL.
        // Scope it to the last component of a numbered heading. General
        // control characters in damaged text still draw nothing.
        if out.doc.metadata.format == Format::Doc
            && let Element::Heading(heading) = &mut item
            && matches!(heading.content.last(), Some(InlineContent::Text(span)) if span.text.ends_with('\0'))
            && let Some(prefix) =
                office_oxide::ir::inline_to_text(&heading.content).strip_suffix('\0')
            && fields::numbered_prefix(prefix)
            && let Some(InlineContent::Text(span)) = heading.content.last_mut()
        {
            span.text.pop();
            span.text.push_str("(page)");
            if !out.doc.warnings.iter().any(|w| w == fields::PAGE_NOTICE) {
                out.warn(fields::PAGE_NOTICE.into());
            }
        }
        text::drop_controls(&mut item);
    }
    let mut drawing = None;
    let (kind, level) = match &mut item {
        Element::TextBox(frame) => {
            pictures::describe(&mut frame.content, false);
            for child in std::mem::take(&mut frame.content) {
                render(out, session, writer, child, source.clone())?;
            }
            return Ok(());
        }
        Element::Table(table) => {
            return render_table(out, session, writer, table, source, None, 0);
        }
        Element::Image(im) if session.ocr() => {
            if let Some(data) = &im.data {
                session.handed.words = im.alt_text.clone();
                crate::media::embedded(out, session, source.clone(), data)?;
                return crate::media::drawn(out, session, source, data);
            }
            (Kind::Image, None)
        }
        Element::Image(im) => {
            if let Some(data) = im.data.as_ref().filter(|_| session.hands())
                && crate::media::given(out, session, &source, im.alt_text.as_deref(), data)?
            {
                return crate::media::drawn(out, session, source, data);
            }
            // The writer takes the element, so a metafile keeps its bytes for its own text.
            drawing = im
                .data
                .as_ref()
                .filter(|data| draws(session, data))
                .cloned();
            (Kind::Text, None)
        }
        Element::Heading(h) => (Kind::Heading, Some(h.clamped_level())),
        _ => (Kind::Text, None),
    };
    let captions = text::captions(&item);
    let md = writer.markdown(&mut item);
    let (text, charts) = session.charts.cut(trim(&md));
    let (text, alt_chunks) = writer.chunks.cut(&text);
    let text = trim(&text);
    if !text.is_empty() {
        let captions = captions.unwrap_or_else(|| text::is_caption(&parts(text).0));
        let kind = if kind == Kind::Text && captions {
            Kind::Caption
        } else {
            kind
        };
        out.prose(text, kind, source.clone(), level)?;
    }
    for chunk in alt_chunks {
        writer.chunks.emit(chunk, out, session, &source, None)?;
    }
    for chart in charts {
        session.charts.emit(chart, out, &source, None)?;
    }
    // The picture's own text follows its description.
    if let Some(data) = drawing {
        crate::media::drawn(out, session, source, &data)?;
    }
    Ok(())
}

/// The notes of each slide of a deck. A text atom of a binary one ends its paragraphs with `\r` and a
/// soft return with `\x0B`; blank lines say nothing. Its lists come with those of the slides.
fn spoken(document: &decks::Read, master: &[Option<BulletStyle>]) -> Vec<Rc<str>> {
    if document.one().as_pptx().is_some() {
        // Any number of slides can name one page of notes.
        let mut known: HashMap<_, Rc<str>> = HashMap::new();
        let notes = document.slides().map(|slide| slide.notes.as_ref());
        let mut spoken = |notes: &Arc<TextBody>| {
            let text = || bullets::spoken(notes, master).into();
            (known.entry(Arc::as_ptr(notes)).or_insert_with(text)).clone()
        };
        return notes
            .map(|notes| notes.map_or_else(Rc::default, &mut spoken))
            .collect();
    }
    let slides = (document.one().as_ppt()).map_or(&[][..], |deck| &deck.slides);
    let spoken = slides.iter().map(|slide| {
        let runs = slide.text_runs.iter();
        let runs = runs.filter(|run| run.text_type == office_oxide::ppt::TextType::Notes);
        let text: Vec<_> = runs.map(crate::ppt_lists::raised).collect();
        let lines = text
            .iter()
            .flat_map(|text| text.split(['\r', '\n', '\u{b}']));
        let lines: Vec<&str> = lines
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        scripts::tagged(&lines.join("\n")).into()
    });
    spoken.collect()
}

/// No page or column ends inside a cell, and a drawn line has no text. The shared reader still
/// splits a paragraph there and would write a form feed.
fn drop_breaks(content: &mut Vec<Element>) {
    let drawn = |item: &Element| {
        matches!(
            item,
            Element::PageBreak | Element::ColumnBreak | Element::ThematicBreak
        )
    };
    content.retain(|item| !drawn(item));
    for item in content {
        if let Element::TextBox(frame) = item {
            drop_breaks(&mut frame.content);
        }
    }
}

/// Paragraphs of one cell are lines of one value, without a blank line between.
fn cell_text(ir: &DocumentIR) -> String {
    ir.plain_text().replace("\n\n", "\n")
}

/// How a cell of a table and the first text in it look. `header` says whether its row repeats at the
/// top of each page, or is the first one of a table in which that looks different.
fn look(cell: &TableCell, header: bool) -> Option<Look> {
    let fill = (cell.background_color).filter(|colour| *colour != [255; 3]);
    first_text(&cell.content, &|span, level, place| {
        let marks = (span.bold, span.italic, span.underline.is_some());
        let letters = (span.all_caps, span.small_caps, span.font_size_half_pt);
        let colour = span.color.filter(|colour| *colour != [0; 3]);
        let place = place.filter(|place| !matches!(place, ParagraphAlignment::Left));
        let place = place.map(std::mem::discriminant);
        Look::new((marks, letters, colour, level, place, fill, header))
    })
}

/// Gives the first text that one can see, the level of its heading and its place in the line.
fn first_text<T>(
    content: &[Element],
    give: &impl Fn(&TextSpan, Option<u8>, Option<&ParagraphAlignment>) -> T,
) -> Option<T> {
    content.iter().find_map(|element| {
        let (line, level, place) = match element {
            Element::Paragraph(p) => (&p.content, None, p.alignment.as_ref()),
            Element::Heading(h) => (&h.content, Some(h.level), None),
            Element::List(list) => {
                let mut items = list.items.iter();
                return items.find_map(|item| first_text(&item.content, give));
            }
            _ => return None,
        };
        line.iter().find_map(|item| match item {
            InlineContent::Text(span) if shows(&span.text) => Some(give(span, level, place)),
            _ => None,
        })
    })
}

fn render_table(
    out: &mut Builder,
    session: &mut Session,
    writer: &mut text::Writer,
    table: &mut office_oxide::ir::Table,
    source: Source,
    parent: Option<doctwill_core::ParentCell>,
    depth: usize,
) -> Result<()> {
    if depth > nesting::DEPTH {
        return Err(Error::Limit("table nesting", nesting::DEPTH));
    }
    columns::level(table);
    let mut nested = Vec::new();
    let mut charts = Vec::new();
    let mut alt_chunks = Vec::new();
    let mut literals = std::collections::HashMap::new();
    let height = table.rows.len();
    let mut occupied = Vec::new();
    let mut grid = Vec::new();
    let mut merges = Vec::new();
    let mut looks: [Vec<_>; Header::LOOKS] = Default::default();
    for (r, row) in table.rows.iter_mut().enumerate() {
        let mut values = Vec::new();
        for cell in &mut row.cells {
            while occupied.get(values.len()).is_some_and(|&end| end > r) {
                values.push(String::new());
            }
            let column = values.len();
            let colspan = cell.col_span.max(1) as usize;
            let rowspan = (cell.row_span.max(1) as usize).min(height - r);
            let end = column.saturating_add(colspan);
            if height.saturating_mul(end) > out.limits.max_cells {
                return Err(Error::Limit("max_cells", out.limits.max_cells));
            }
            if columns::absent(cell) {
                values.resize_with(end, String::new);
                continue;
            }
            if colspan > 1 || rowspan > 1 {
                merges.push(doctwill_core::Merge {
                    row: r + 1,
                    column: column + 1,
                    rowspan,
                    colspan,
                });
                occupied.resize(occupied.len().max(end), 0);
                occupied[column..end].fill(r + rowspan);
            }
            if let Some(looks) = looks.get_mut(r) {
                looks.extend(look(cell, row.is_header).map(|look| (column, look)));
            }
            pictures::describe(&mut cell.content, false);
            for el in &mut cell.content {
                let mut sign = None;
                if let Element::Image(image) = el
                    && let Some(data) = &image.data
                {
                    if session.media() {
                        // The sign of a picture stands in its cell. What OCR reads stands before the table.
                        let aside = session.hands() && !session.ocr();
                        session.handed.aside = aside.then(Vec::new);
                        session.handed.words = image.alt_text.clone();
                        crate::media::embedded(out, session, source.clone(), data)?;
                        session.handed.words = None;
                        let signs = session.handed.aside.take().unwrap_or_default();
                        sign = (!signs.is_empty()).then(|| signs.join(" "));
                    }
                    crate::media::drawn(out, session, source.clone(), data)?;
                }
                if let Some(sign) = sign {
                    let line = vec![InlineContent::Text(TextSpan::plain(sign))];
                    *el = Element::Paragraph(office_oxide::ir::Paragraph {
                        content: line,
                        ..Default::default()
                    });
                }
            }
            drop_breaks(&mut cell.content);
            writer.cite(&mut cell.content);
            text::mark_scripts(&mut cell.content);
            let section = Section {
                elements: std::mem::take(&mut cell.content)
                    .into_iter()
                    .filter_map(|element| {
                        if matches!(element, Element::Table(_)) {
                            nested.push((r + 1, column + 1, element));
                            None
                        } else {
                            Some(element)
                        }
                    })
                    .collect(),
                ..Default::default()
            };
            let mut ir = DocumentIR {
                sections: vec![section],
                ..Default::default()
            };
            let has_links = text::has_cell_links(&ir.sections[0].elements);
            let plain_text = (has_links && out.include_table_cells).then(|| cell_text(&ir));
            let text = if has_links {
                if out.include_table_cells {
                    let mut linked = ir.clone();
                    text::link_cells(&mut linked.sections[0].elements);
                    cell_text(&linked)
                } else {
                    text::link_cells(&mut ir.sections[0].elements);
                    cell_text(&ir)
                }
            } else {
                cell_text(&ir)
            };
            let (text, found) = session.charts.cut(&text);
            charts.extend(found.into_iter().map(|chart| (r + 1, column + 1, chart)));
            let (text, found_chunks) = writer.chunks.cut(&text);
            alt_chunks.extend(
                found_chunks
                    .into_iter()
                    .map(|chunk| (r + 1, column + 1, chunk)),
            );
            if out.include_table_cells {
                let marked = plain_text
                    .as_deref()
                    .unwrap_or(&text)
                    .contains(numbering::OPEN);
                if matches!(out.doc.metadata.format, Format::Docx | Format::Doc)
                    && let Some(plain) = word::literal(&mut ir, marked)
                {
                    let (plain, _) = session.charts.cut(&plain);
                    let (plain, _) = writer.chunks.cut(&plain);
                    literals.insert((r + 1, column + 1), words(&plain).into_owned());
                } else if let Some(plain_text) = plain_text {
                    let (plain, _) = session.charts.cut(&plain_text);
                    let (plain, _) = writer.chunks.cut(&plain);
                    let plain = words(numbering::shown(&plain).trim()).into_owned();
                    literals.insert((r + 1, column + 1), plain);
                }
            }
            values.push(numbering::shown(&text).trim().to_owned());
            values.resize_with(end, String::new);
        }
        grid.push(values);
    }
    // On a slide a table without a word is a drawing or an empty form.
    let more = !(nested.is_empty() && charts.is_empty() && alt_chunks.is_empty());
    let says = more || grid.iter().flatten().any(|cell| !cell.is_empty());
    if !says && matches!(source, Source::Slide { .. }) {
        return Ok(());
    }
    let table_index = out.doc.tables.len();
    let mut looks = |row: usize| std::mem::take(&mut looks[row]);
    doctwill_renderers::shown_grid(out, &grid, merges, source.clone(), 0, Some(&mut looks))?;
    if let Some(table) = out.doc.tables.get_mut(table_index) {
        table.parent_cell = parent;
        if !literals.is_empty()
            && let Some(cells) = &mut table.cells
        {
            cells.retain_mut(|cell| {
                if let Some(plain) = literals.remove(&(cell.row, cell.column)) {
                    cell.text = plain;
                }
                !cell.text.is_empty() || cell.rowspan > 1 || cell.colspan > 1
            });
        }
        for (row, column, chart) in charts {
            let parent = Some((table_index, row, column));
            session.charts.emit(chart, out, &source, parent)?;
        }
        for (row, column, chunk) in alt_chunks {
            let parent = Some(doctwill_core::ParentCell {
                table_index,
                row,
                column,
            });
            writer.chunks.emit(chunk, out, session, &source, parent)?;
        }
        for (row, column, mut element) in nested {
            let Element::Table(child) = &mut element else {
                unreachable!()
            };
            let parent = doctwill_core::ParentCell {
                table_index,
                row,
                column,
            };
            render_table(
                out,
                session,
                writer,
                child,
                source.clone(),
                Some(parent),
                depth + 1,
            )?;
        }
    }
    Ok(())
}

pub(super) fn sheet_title(out: &mut Builder, name: &str, labeled: bool) -> Result<()> {
    let label = if labeled { "Sheet: " } else { "" };
    out.prose(
        &(own("# ") + label + name),
        Kind::Heading,
        Source::Sheet {
            sheet: name.into(),
            row: None,
        },
        Some(1),
    )
}
