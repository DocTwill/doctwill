//! Workbooks that are text. Web programs write tables as Excel 2003 XML, as a web page or as a web
//! page with all its files, and name them `.xls`, because Excel opens them. For the reader of typed
//! tables they are written as a package of XLSX parts, as the old binary workbooks are.
mod formula;
mod page;
mod values;
mod xml;

pub(super) use page::{file_name, hidden_sheets};

use crate::{
    route,
    xls_book::{Book, Caps},
};
use doctwill_core::{Error, Format, Result, invalid};
use encoding_rs::Encoding;
use std::borrow::Cow;

/// The text of a file by its own mark, by what it says about itself, or as it looks, and what was
/// lost.
fn decoded(bytes: &[u8]) -> (Cow<'_, str>, Vec<String>) {
    let (text, name, bad) = match route::utf32_bom(bytes) {
        Some((name, little)) => {
            let (text, bad) = route::decode_utf32(bytes, little);
            (text.into(), name, bad)
        }
        None => {
            let mark = Encoding::for_bom(bytes).map(|(encoding, _)| encoding);
            let told = mark.or_else(|| super::declared(bytes));
            let encoding = told.unwrap_or_else(|| route::inferred(bytes).0);
            let (text, encoding, bad) = encoding.decode(bytes);
            (text, encoding.name(), bad)
        }
    };
    let lost = format!("Replaced bytes that are not valid in the encoding {name}.");
    (text, if bad { vec![lost] } else { Vec::new() })
}

/// A workbook that is text in one of these formats. `name` is that of the file, for a page that
/// does not name its sheet.
pub fn read(bytes: &[u8], format: Format, name: &str, caps: Caps, formulas: bool) -> Result<Book> {
    let (text, mut warnings) = match format {
        // Its parts have encodings of their own.
        Format::Eml => (Cow::Borrowed(""), Vec::new()),
        _ => decoded(bytes),
    };
    let (mut book, cut) = match format {
        Format::Html => (page::read(&text, name, caps)?, false),
        Format::Eml => page::archive(bytes, name, caps)?,
        Format::Xml if xml::is(&text) => {
            let first = xml::read(&text, caps, formulas);
            // XML ends at an ampersand that stands for itself, as in `R & D`, and at the name of a
            // sign that only HTML knows.
            let again = match &first {
                Ok((_, true)) | Err(Error::Invalid(_)) => {
                    let escaped = crate::office::ampersands(&text);
                    let named = super::xhtml::entities(escaped.as_deref().unwrap_or(&text));
                    named.map(|(text, _)| text).or(escaped)
                }
                _ => None,
            };
            match again {
                Some(text) => xml::read(&text, caps, formulas)?,
                None => first?,
            }
        }
        _ => return Err(invalid("the file holds no workbook")),
    };
    if cut {
        warnings.push("The workbook ends early. What follows is missing.".to_owned());
    }
    book.warnings.append(&mut warnings);
    Ok(book)
}
