//! File dispatch and native parsers. Optional hooks run only when configured.
pub mod biff;
mod data;
mod ods;
mod office;
pub mod typed;
mod visibility;
pub mod worksheet;
pub use data::{Records, Rows};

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
use doctwill_core::{Builder, Format, Kind, Result, Source, invalid};
pub use services::{Answer, Judge, Recognizer, Services, Tesseract};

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
        let label = session.services.encoding.as_deref().unwrap_or("utf-8");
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
            for index in 0..msg.text_body_count() {
                if let Some(body) = msg.body_text(index) {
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
                Format::Html => {
                    let converter = htmd::HtmlToMarkdown::builder()
                        .skip_tags(vec!["script", "style", "head"])
                        .build();
                    let markdown = converter.convert(text)?;
                    out.block(&markdown, Kind::Text, Source::Document, None)?;
                }
                Format::Xml => {
                    let xml = roxmltree::Document::parse(text).map_err(invalid)?;
                    out.field("root_tag", xml.root_element().tag_name().name());
                    for (i, node) in xml.descendants().filter(|n| n.is_text()).enumerate() {
                        let value = node.text().unwrap_or_default().trim();
                        if !value.is_empty() {
                            let tag = node.parent_element().unwrap().tag_name().name();
                            out.block(
                                &format!("**{tag}**: {value}"),
                                Kind::Text,
                                Source::Element { element: i + 1 },
                                None,
                            )?;
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
    }
    Ok(())
}
