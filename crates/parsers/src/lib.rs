//! File dispatch and native parsers. Optional hooks run only when configured.
pub mod biff;
mod cad;
mod data;
mod dxf;
mod legacy_cad;
mod ods;
mod office;
pub mod typed;
mod visibility;
mod workflows;
pub mod worksheet;
pub use data::{Records, Rows};

mod markup;
mod media;
mod pdf;
mod pdf_aligned;
mod pdf_evidence;
mod pdf_fields;
mod pdf_figure;
mod pdf_flow;
mod pdf_glyphs;
mod pdf_numbers;
mod ruled;
mod services;
mod sheet_media;
mod spreadsheet;
mod spreadsheet_links;
use doctwill_core::{Builder, Format, Kind, Result, Source, invalid};
pub use services::{Answer, Recognizer, Services, Tesseract};

fn parse(out: &mut Builder, bytes: Vec<u8>, session: &mut services::Session) -> Result<()> {
    let options = session.options;
    let format = out.doc.metadata.format;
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
        let label = session
            .services
            .encoding
            .as_deref()
            .or_else(|| encoding_rs::Encoding::for_bom(&bytes).map(|(e, _)| e.name()))
            .unwrap_or("utf-8");
        let encoding = encoding_rs::Encoding::for_label(label.as_bytes())
            .ok_or_else(|| doctwill_core::Error::Option(format!("unknown encoding {label}")))?;
        out.field("encoding", encoding.name().to_ascii_lowercase());
        if encoding == encoding_rs::UTF_8 {
            bytes
        } else {
            let (text, _, errors) = encoding.decode(&bytes);
            if errors {
                return Err(invalid(format!("cannot decode {label}")));
            }
            text.into_owned().into_bytes()
        }
    } else {
        bytes
    };
    match format {
        Format::Dxf | Format::Dwg => cad::parse(out, bytes, session.services.encoding.as_deref())?,
        Format::Pdf => pdf::parse(out, bytes, session)?,
        Format::Png
        | Format::Jpeg
        | Format::Bmp
        | Format::Tiff
        | Format::Webp
        | Format::Gif
        | Format::Heic
        | Format::Avif => media::process(out, session, Source::Document, &bytes, true)?,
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
        | Format::Ods => office::parse(out, bytes, session)?,
        Format::Eml => {
            let msg = mail_parser::MessageParser::default()
                .parse(&bytes)
                .ok_or_else(|| invalid("invalid email"))?;
            out.field("attachment_count", msg.attachment_count());
            if let Some(subject) = msg.subject() {
                out.field("subject", subject);
                out.block(
                    &format!("# {subject}"),
                    Kind::Heading,
                    Source::Document,
                    Some(1),
                )?;
            }
            // For an HTML-only MIME part the text accessor strips tables.
            // Prefer its actual HTML body. Never process attachments or fetch remote content.
            for index in 0..msg.text_body_count() {
                if let Some(mail_parser::PartType::Html(body)) =
                    msg.text_part(index as u32).map(|p| &p.body)
                {
                    markup::html(out, body)?;
                } else if let Some(body) = msg.body_text(index) {
                    out.block(
                        body.trim(),
                        Kind::Text,
                        Source::Element { element: index + 1 },
                        None,
                    )?;
                }
            }
        }
        Format::Rtf => {
            let rtf = rtf_parser_tt::RtfDocument::from_bytes(&bytes).map_err(invalid)?;
            out.block(&rtf.get_text(), Kind::Text, Source::Document, None)?;
        }
        Format::Csv | Format::Tsv => data::delimited(out, &bytes, options)?,
        _ => {
            let text = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                .map_err(invalid)?;

            match format {
                Format::Txt | Format::Md => {
                    let normalized;
                    let text = if text.contains('\r') {
                        normalized = text.replace("\r\n", "\n").replace('\r', "\n");
                        &normalized
                    } else {
                        text
                    };
                    doctwill_layout::text(out, text, format == Format::Md)?;
                }
                Format::Json | Format::Jsonl => data::json(out, text, options.strict_jsonl)?,
                Format::Html => markup::html(out, text)?,
                Format::Xml => markup::xml(out, text)?,
                _ => unreachable!(),
            }
        }
    }
    Ok(())
}
