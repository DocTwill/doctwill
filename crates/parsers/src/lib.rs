//! File dispatch and native parsers. Optional hooks run only when configured.
mod bands;
pub mod biff;
mod cad;
mod captions;
mod charts;
mod data;
mod data_cut;
mod data_tables;
mod digest;
mod display;
mod dxf;
mod edges;
#[cfg(test)]
mod effort;
mod folders;
mod frames;
mod handed;
mod item_numbers;
mod legacy_cad;
mod long_sheets;
mod mac_pages;
mod odf;
mod ods;
mod office;
mod office_cut;
pub mod typed;
mod visibility;
mod workflows;
pub mod worksheet;
mod xls;
#[doc(hidden)]
pub mod xls_book;
mod xls_filepass;
mod xls_flat;
mod xls_outline;
mod xls_package;
mod xls_pages;
mod xls_records;
mod xls_texts;
mod xls_transfer;
pub use cad::lettering;
pub use data::{Records, Rows};
#[doc(hidden)]
pub use digest::Digest;
#[doc(hidden)]
pub use markup::workbooks;
pub use media_files::client as video_client;
pub use media_files::{Clip, Statement, VideoAnswer, VideoReader};
#[doc(hidden)]
pub use pdf::{names_contents, page_table};
pub use picture_signs::unread as unread_pictures;
pub use picture_titles::picture_titles;
pub use services::{Beside, Scope};
#[doc(hidden)]
pub use threads::beside;
pub use unseen::unseen;
pub use visibility::sheet_names;

mod looks;
mod markup;
mod media;
mod media_files;
mod mend;
mod merged_start;
mod pdf;
mod pdf_accents;
mod pdf_actual;
mod pdf_ahead;
mod pdf_aligned;
mod pdf_break;
mod pdf_budget;
mod pdf_caption;
mod pdf_cmap;
mod pdf_divided;
mod pdf_evidence;
mod pdf_extent;
mod pdf_fields;
mod pdf_flow;
mod pdf_fonts;
mod pdf_formulas;
mod pdf_furniture;
mod pdf_glyphs;
mod pdf_held;
mod pdf_layers;
mod pdf_ligatures;
mod pdf_lines;
mod pdf_linked;
mod pdf_marks;
mod pdf_numbers;
mod pdf_parts;
mod pdf_points;
mod pdf_raised;
mod pdf_second;
mod pdf_sheet;
mod pdf_side;
mod pdf_signs;
mod pdf_spaces;
mod pdf_stars;
mod pdf_table_tags;
mod pdf_tags;
mod pdf_titles;
mod pdf_torn;
mod pdf_unseen;
mod pdf_update;
mod pdf_upright;
mod pdf_wrapped;
pub mod picture;
mod picture_signs;
mod picture_titles;
mod pictures;
mod powerbi;
#[doc(hidden)]
pub use powerbi::{
    ArchiveProjects, ModelRows, is_model_dir, project_input, referenced_sibling, standalone_model,
};
mod ppt95;
mod ppt_charts;
mod ppt_feet;
mod ppt_hidden;
mod ppt_lists;
mod ppt_outline;
mod ppt_pictures;
mod ppt_runs;
mod ppt_scene;
mod ppt_tables;
mod printed;
mod programs;
mod properties;
mod room;
pub mod route;
mod ruled;
mod salvage;
mod services;
mod sheet_links;
mod sheet_media;
mod sheet_shapes;
mod slide_feet;
mod slide_heads;
mod slide_order;
mod slide_titles;
mod small_lists;
mod spreadsheet;
mod spreadsheet_links;
mod symbol_fonts;
mod text_damage;
mod threads;
mod to_png;
mod tree;
mod uncached;
mod unread_pictures;
mod unseen;
mod usual;
mod usual_cells;
mod without_text;
mod word_pictures;
mod wordml;
pub mod workbook;
mod xml_salvage;
use doctwill_core::{Builder, Error, Format, Result, invalid};
pub use route::Route;
pub use services::{Answer, PictureRequest, Recognizer, Services, Tesseract};
pub use to_png::to_png;

/// Reads a workbook that the shared reader does not know, or not well, by way of the package that it
/// is written as.
fn foreign(out: &mut Builder, bytes: &[u8], session: &mut services::Session) -> Result<()> {
    let format = out.doc.metadata.format;
    let name = std::path::Path::new(&out.doc.metadata.filename).file_stem();
    let name = name.unwrap_or_default().to_string_lossy().into_owned();
    let limits = &mut out.limits;
    let caps = xls_book::Caps {
        sheets: limits.max_entries,
        cells: limits.max_cells,
        merges: limits.max_cells,
        annotations: limits.max_cells,
        bytes: limits.max_archive_bytes,
        points: 0,
    };
    // The Excel 2 sheet is read through its in-memory package. Keep
    // its expressions there so a value-only view can count omissions
    // after hidden rows, columns and number formats have been applied.
    let formulas =
        format == Format::Xls || session.options.include_formulas || session.book.is_some();
    let book = match format {
        Format::Xls => xls_book::read(bytes, &caps, formulas),
        _ => markup::workbooks::read(bytes, format, &name, caps, formulas),
    };
    let book = match book {
        Err(Error::Limit("max_total_bytes", most)) => {
            return Err(Error::Limit("max_archive_bytes", most));
        }
        Err(Error::Limit("max_sheets", most)) => return Err(Error::Limit("max_entries", most)),
        Err(Error::Limit("max_merges" | "max_annotations", most)) => {
            return Err(Error::Limit("max_cells", most));
        }
        book => book?,
    };
    limits.max_archive_bytes -= book
        .package
        .len()
        .next_multiple_of(16)
        .min(limits.max_archive_bytes);
    for warning in book.warnings {
        out.warn(warning);
    }
    out.doc.metadata.format = Format::Xlsx;
    let result = office::parse(out, book.package.into(), session);
    if result.is_ok() && format == Format::Xls {
        // This route populated the regular worksheet inventory. An
        // empty direct BIFF inventory would mask it in passages.
        session.xls = None;
    }
    out.doc.metadata.format = format;
    result
}

/// A Markdown table cannot contain another. Mark the parent outside the
/// source spans so the rows, citations and reading indices stay intact.
fn table_locations(out: &mut Builder) -> Result<()> {
    let mut labels = std::collections::BTreeMap::new();
    for table in &out.doc.tables {
        if let Some(cell) = &table.parent_cell
            && table.start_block < table.end_block
        {
            labels.insert(table.start_block, cell);
        }
    }
    if labels.is_empty() {
        return Ok(());
    }
    let mut text = String::new();
    let mut from = 0;
    let mut shift = 0;
    for (index, b) in out.doc.blocks.iter_mut().enumerate() {
        if let Some(cell) = labels.get(&index) {
            let label = format!(
                "<!-- Table {}, row {}, column {} -->\n\n",
                cell.table_index + 1,
                cell.row,
                cell.column
            );
            shift += label.len();
            if out.doc.content.len().saturating_add(shift) > out.limits.max_output_bytes {
                return Err(doctwill_core::Error::Limit(
                    "max_output_bytes",
                    out.limits.max_output_bytes,
                ));
            }
            text.push_str(&out.doc.content[from..b.start]);
            text.push_str(&label);
            from = b.start;
        }
        b.start += shift;
        b.end += shift;
    }
    text.push_str(&out.doc.content[from..]);
    out.doc.content = text;
    Ok(())
}

fn parse(out: &mut Builder, bytes: bytes::Bytes, session: &mut services::Session) -> Result<()> {
    #[cfg(test)]
    if bytes == b"Simulated internal reader failure"[..] {
        panic!("private document contents");
    }
    let options = session.options;
    let format = out.doc.metadata.format;
    let mut original_text = None;
    let bytes = if matches!(
        format,
        Format::Txt
            | Format::Md
            | Format::Csv
            | Format::Tsv
            | Format::Html
            | Format::Json
            | Format::Jsonl
            | Format::Xml
    ) {
        let bytes = Vec::from(bytes);
        let text = if session.services.encoding.is_none()
            && let Some((name, le)) = route::utf32_bom(&bytes)
        {
            out.field("encoding", name);
            let (text, errors) = route::decode_utf32(&bytes, le);
            if errors {
                return Err(invalid(format!("cannot decode {name}")));
            }
            text_damage::gaps(out, text.into_bytes())
        } else {
            let named = session
                .services
                .encoding
                .as_deref()
                .or_else(|| encoding_rs::Encoding::for_bom(&bytes).map(|(e, _)| e.name()));
            let declared = match named {
                None if matches!(format, Format::Html | Format::Xml) => markup::declared(&bytes),
                _ => None,
            };
            // Neither a mark, a declaration nor the caller names it: UTF-8 when
            // valid, otherwise the routing code's guess, which the caller is told.
            let (guessed, bad_bytes) = match (named, declared) {
                (None, None) => {
                    let (encoding, bad) = route::inferred(&bytes);
                    ((encoding != encoding_rs::UTF_8).then_some(encoding), bad)
                }
                _ => (None, 0),
            };
            if let Some(encoding) = guessed {
                if text_damage::binary(&bytes, encoding) {
                    return Err(invalid(
                        "too many binary control characters to infer a text encoding",
                    ));
                }
                out.warn(format!("Inferred text encoding {}", encoding.name()));
            }
            let label = named
                .or(declared.map(|e| e.name()))
                .or(guessed.map(|e| e.name()))
                .unwrap_or("utf-8");
            let encoding = encoding_rs::Encoding::for_label(label.as_bytes())
                .ok_or_else(|| doctwill_core::Error::Option(format!("unknown encoding {label}")))?;
            out.field("encoding", encoding.name().to_ascii_lowercase());
            let decoded = if bad_bytes != 0 {
                let unit = if bad_bytes == 1 { "byte" } else { "bytes" };
                out.warn(format!("Inferred UTF-8. Replaced {bad_bytes} invalid {unit} with the replacement character."));
                out.field("incomplete", true);
                String::from_utf8_lossy(&bytes).into_owned().into_bytes()
            } else if encoding == encoding_rs::UTF_8 {
                bytes
            } else {
                let (text, _, errors) = encoding.decode(&bytes);
                if errors && declared.is_none() && guessed.is_none() {
                    return Err(invalid(format!("cannot decode {label}")));
                }
                if errors {
                    out.warn(format!(
                        "Replaced bytes that are not valid in the {} encoding {}",
                        if declared.is_some() {
                            "declared"
                        } else {
                            "inferred"
                        },
                        encoding.name()
                    ));
                }
                if session.services.encoding.is_none() {
                    text_damage::mark(out, &bytes, &text);
                }
                let decoded = text.into_owned().into_bytes();
                if matches!(format, Format::Json | Format::Xml)
                    && guessed.is_some()
                    && !matches!(encoding.name(), "UTF-16LE" | "UTF-16BE")
                {
                    original_text = Some(bytes);
                }
                decoded
            };
            text_damage::gaps(out, decoded)
        };
        text.into()
    } else {
        bytes
    };
    match format {
        Format::Pbix | Format::Pbit | Format::Pbip | Format::Pbir | Format::Bim | Format::Tmdl => {
            powerbi::parse(out, &bytes, options.location_markers, false)?;
        }
        Format::Dxf | Format::Dwg => {
            cad::parse(out, bytes.into(), session.services.encoding.as_deref())?;
            if session.ocr() {
                media::linked(out, session);
            }
        }
        Format::Pdf => pdf::parse(out, bytes, session)?,
        f if f.is_picture() => media::standalone(out, session, &bytes)?,
        Format::Xls if xls_book::is_of_excel_2(&bytes) => match foreign(out, &bytes, session) {
            // The shared reader says what is wrong with a file that is cut.
            Err(Error::Invalid(_)) => office::parse(out, bytes, session)?,
            read => read?,
        },
        f if office::reads(f) => {
            let file = session.media().then(|| bytes.clone());
            office::parse(out, bytes, session).map_err(|error| {
                // All Office streams come from the bytes already in memory.
                // A failed checksum or decompression is a document error.
                match error {
                    doctwill_core::Error::Io(cause)
                        if cause.kind() != std::io::ErrorKind::Interrupted =>
                    {
                        invalid(cause)
                    }
                    other => other,
                }
            })?;
            if let Some(file) = file {
                unread_pictures::tell(out, session, &file);
            }
        }
        Format::Slk | Format::Dif | Format::Gnumeric => foreign(out, &bytes, session)?,
        Format::Eml => markup::mail(out, session, &bytes)?,
        Format::Rtf => markup::rtf(out, session, &bytes)?,
        Format::Csv | Format::Tsv => {
            data::delimited(out, &bytes, options, session.services.encoding.is_none())?
        }
        _ => {
            let body = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
            let recovered;
            let text = match std::str::from_utf8(body) {
                Ok(text) => text,
                Err(_)
                    if session.services.encoding.is_none()
                        && (matches!(format, Format::Txt | Format::Json | Format::Xml)
                            || format == Format::Jsonl && !options.strict_jsonl) =>
                {
                    recovered = salvage::utf8(out, body, 1);
                    &recovered
                }
                Err(error) => return Err(invalid(error)),
            };

            match format {
                Format::Txt | Format::Md => {
                    let normalized;
                    let text = if text.contains('\r') {
                        normalized = text.replace("\r\n", "\n").replace('\r', "\n");
                        &normalized
                    } else {
                        text
                    };
                    let end = if format == Format::Md {
                        let end = doctwill_layout::text(out, text, true)?;
                        properties::front_matter(out, text);
                        end
                    } else if let Some((text, margins)) = printed::clear(text) {
                        let end = doctwill_layout::text(out, &text, false)?;
                        out.field("page_furniture", margins);
                        end
                    } else {
                        doctwill_layout::text(out, text, false)?
                    };
                    if let Some(end) = end {
                        let limit = room::reached(&end.limit).ok_or(end.limit)?;
                        room::ends_after(out, "line", end.lines, limit)?;
                    }
                }
                Format::Json | Format::Jsonl => {
                    data::json(out, text, options.strict_jsonl, original_text.as_deref())?
                }
                Format::Html => {
                    markup::html_reading(out, Some(session), text)?;
                    if text.contains("MsoNormal")
                        && !text.contains("MsoEmail")
                        && !text.contains("divRplyFwdMsg")
                    {
                        wordml::hand_titles(out);
                    }
                }
                Format::Xml => markup::xml(out, text, original_text.as_deref())?,
                _ => unreachable!(),
            }
            // The XML or text reader keeps its original output even if
            // the optional drawing exceeds a separate rendering limit.
            if session.media()
                && (format == Format::Xml
                    || (format == Format::Txt
                        && Format::detect(std::path::Path::new(&out.doc.metadata.filename)).ok()
                            == Some(Format::Svg)))
                && pictures::identify(text.as_bytes()) == Some(Format::Svg)
            {
                media::embedded(
                    out,
                    session,
                    doctwill_core::Source::Document,
                    text.as_bytes(),
                )?;
            }
        }
    }
    captions::mark(&mut out.doc);
    item_numbers::mark(&mut out.doc, out.limits.max_output_bytes);
    if options.location_markers {
        table_locations(out)?;
    }
    without_text::file(out);
    properties::embedded_notice(out);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Error, Options};
    use std::path::Path;

    #[test]
    fn a_panicking_package_does_not_start_a_second_read() {
        let services = Services::default();
        let first = services.workbook(
            Path::new("any.xlsx"),
            b"PK\x03\x04test first pass".to_vec(),
            Options::default(),
            512,
            &str::len,
        );
        assert!(
            matches!(first, Err(Error::Invalid(reason)) if reason == "internal error while reading workbook")
        );
        let recovery =
            Services::recover_package(b"PK\x03\x04test recovery", Format::Xlsx, Default::default());
        assert!(
            matches!(recovery, Err(Error::Invalid(reason)) if reason == "internal error while reading package recovery")
        );
    }

    #[test]
    fn a_panicking_document_and_workbook_leave_the_next_read_intact() {
        let services = Services::default();
        let bytes = b"Simulated internal reader failure";
        let read =
            |data: &[u8]| services.load(Path::new("any.txt"), data.to_vec(), Options::default());
        assert!(
            matches!(read(bytes), Err(Error::Invalid(reason)) if reason == "internal error while reading txt")
        );
        let book = services.workbook(
            Path::new("any.xlsx"),
            bytes.to_vec(),
            Options::default(),
            512,
            &str::len,
        );
        assert!(
            matches!(book, Err(Error::Invalid(reason)) if reason == "internal error while reading workbook")
        );
        assert_eq!(read(b"unrelated").unwrap().content.trim(), "unrelated");
    }
}
