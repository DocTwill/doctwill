//! Standalone export of the pixels that feed OCR, before any provider
//! shrinks a page, splits it into tiles or switches to a lossy encoding.
use crate::{pdf, picture, pictures, route};
use doctwill_core::{Error, Format, Limits, Result, invalid, quietly};
use std::borrow::Cow;

/// The name supplies diagnostics only. Borrow a picture directly from the
/// caller. The PDF reader takes ownership of its source for the page cache.
pub fn to_png(
    name: &str,
    data: Cow<'_, [u8]>,
    dpi: Option<u32>,
    limits: &Limits,
) -> Result<Vec<Vec<u8>>> {
    if data.len() > limits.max_input_bytes {
        return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
    }
    if data.is_empty() {
        return Err(invalid("to_png received an empty file"));
    }
    if dpi == Some(0) {
        return Err(invalid("dpi must be a positive integer"));
    }
    quietly(|| {
        let mut pages = Vec::new();
        let mut remaining = limits.max_output_bytes;
        let mut emit = |image| {
            let png = pictures::png::encode(&image)?;
            if png.len() > limits.max_media_bytes {
                return Err(Error::Limit("max_media_bytes", limits.max_media_bytes));
            }
            remaining = remaining
                .checked_sub(png.len())
                .ok_or(Error::Limit("max_output_bytes", limits.max_output_bytes))?;
            // The fast encoder reserves room for an incompressible image.
            // Keep only the encoded bytes across pages, even for blank scans.
            pages.push(png.into_boxed_slice().into_vec());
            Ok(())
        };
        let format = route::for_export(&data, *limits)?.format;
        if format == Format::Pdf {
            pdf::render_pages(data.into_owned(), name, dpi, limits, emit)?;
        } else if format.is_picture() || pictures::identify(&data) == Some(Format::Svg) {
            let images = pictures::decode(&data, limits)?;
            if images.more {
                return Err(Error::Limit("max_entries", limits.max_entries));
            }
            for image in images {
                doctwill_core::cancel::check()?;
                let page = image?;
                if doctwill_pdf::decoders::jpeg_ends_early(&data) {
                    return Err(invalid(crate::media::EARLY_JPEG));
                }
                // A bare list of PNGs cannot carry an incomplete reading.
                // Never return a drawing with missing records as complete.
                if !page.warnings.is_empty() {
                    return Err(invalid(format!(
                        "Incomplete {}. {}",
                        route::describe(pictures::identify(&data).unwrap_or(format)),
                        page.warnings.join(" ")
                    )));
                }
                emit(picture::standard(page.image, page.turn))?;
            }
        } else {
            return Err(Error::Unsupported(format!(
                "to_png takes pictures and PDF files, but the input is {}.",
                route::describe(format)
            )));
        }
        if pages.is_empty() {
            return Err(invalid("the file contains no pages"));
        }
        Ok(pages)
    })
    .unwrap_or_else(|_| Err(invalid("could not decode the picture or PDF page")))
}
