//! File dispatch and native parsers. No subprocesses or Python runtime.
mod data;
mod ods;
mod office;
mod visibility;
pub use data::{Records, Rows};

use doctwill_core::{Builder, Document, Error, Format, Kind, Options, Result, Source, invalid};
use std::path::Path;

pub fn parse(name: &Path, bytes: Vec<u8>, options: Options) -> Result<Document> {
    let format = Format::detect(name)?;
    let mut out = Builder::new(name, format, &bytes, options.limits)?;
    match format {
        Format::Pdf => {
            let pdf = pdf_oxide::PdfDocument::from_bytes(bytes).map_err(invalid)?;
            let pages = pdf.page_count().map_err(invalid)?;
            out.field("page_count", pages);
            if pages > out.limits.max_blocks {
                return Err(Error::Limit("max_blocks", out.limits.max_blocks));
            }
            for index in 0..pages {
                let page = index + 1;
                let markdown = pdf
                    .to_markdown(index, &Default::default())
                    .map_err(invalid)?;
                if markdown.trim().is_empty() {
                    out.warn(format!(
                        "Page {page} has no extracted text. OCR may be required."
                    ));
                } else {
                    out.block(markdown.trim(), Kind::Text, Source::Page { page }, None)?;
                }
            }
        }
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
        | Format::Ods => office::parse(&mut out, bytes)?,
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
        Format::Csv | Format::Tsv => data::delimited(&mut out, &bytes, options)?,
        _ => {
            let text = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                .map_err(invalid)?;
            out.field("encoding", "utf-8");
            match format {
                Format::Txt | Format::Md => {
                    let normalized;
                    let text = if text.contains('\r') {
                        normalized = text.replace("\r\n", "\n").replace('\r', "\n");
                        &normalized
                    } else {
                        text
                    };
                    doctwill_layout::text(&mut out, text, format == Format::Md)?;
                }
                Format::Json | Format::Jsonl => data::json(&mut out, text, options.strict_jsonl)?,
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
    Ok(out.doc)
}
