//! Lower-cost readings of complete PDF content programs.
use super::{BROKEN, Checked, LARGE};
use crate::pdf_actual::{Lexer, Token};
use doctwill_pdf::{
    PdfDocument, extractors::TextExtractor, optional_content::compute_default_off_ocgs,
};

/// ISO 32000-1 7.4.5. Count the literal strings and the repeated bytes
/// before passing a RunLength stream to the unbounded decoder.
pub(super) fn runs(mut data: &[u8], mut left: usize) -> Checked<()> {
    while let Some((&tag, rest)) = data.split_first() {
        let n = usize::from(tag);
        let (take, size) = match n {
            128 => break,
            0..128 => (n + 1, n + 1),
            _ => (1, 257 - n),
        };
        data = rest.get(take..).ok_or(BROKEN)?;
        left = left.checked_sub(size).ok_or(LARGE)?;
    }
    Ok(())
}

/// ISO 32000-1 8.5. Only drop a complete painted path. Leave clipping
/// paths, matrices, marked content, text, inline images and state changes
/// intact. Never splice together bytes on opposite sides of a deletion.
pub(super) fn paths(data: &[u8]) -> Option<Vec<u8>> {
    let mut lexer = Lexer { data, at: 0 };
    let (mut begin, mut copied, mut path) = (0, 0, None);
    let (mut inside, mut clip) = (false, false);
    let mut output = Vec::new();
    let mut numbers = 0;
    while let Some(token) = lexer.next() {
        match token {
            Token::Number(_) => {
                numbers += 1;
                continue;
            }
            Token::Operator(op) => match op {
                b"BT" => inside = true,
                b"ET" => inside = false,
                b"W" | b"W*" => clip = true,
                b"m" | b"l" | b"c" | b"v" | b"y" | b"re" | b"h" if !inside => {
                    let want = match op {
                        b"h" => 0,
                        b"m" | b"l" => 2,
                        b"c" => 6,
                        _ => 4,
                    };
                    if numbers != want {
                        return None;
                    }
                    if matches!(op, b"m" | b"re") && path.is_none() {
                        path = Some(begin);
                    }
                    begin = lexer.at;
                    numbers = 0;
                    continue;
                }
                b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n"
                    if !inside =>
                {
                    if let Some(start) = path.take()
                        && !clip
                        && numbers == 0
                    {
                        output.extend_from_slice(&data[copied..start]);
                        copied = lexer.at;
                    }
                    clip = false;
                }
                _ => {}
            },
            // A dictionary or an array can contain names and tokens
            // which are operands of the next real operator.
            Token::Open => {
                let mut open = 1usize;
                while open > 0 {
                    match lexer.next()? {
                        Token::Open => open += 1,
                        Token::Close => open -= 1,
                        _ => (),
                    }
                }
            }
            _ => (),
        }
        path = None;
        begin = lexer.at;
        numbers = 0;
    }
    if copied == 0 {
        return None;
    }
    output.push(b'\n');
    output.extend_from_slice(&data[copied..]);
    Some(output)
}

/// Read an unusually dense set of independent text objects with the
/// library's own font mapping, without doing whole-page layout. Only cut
/// at the end of a text object and outside any marked-content sequence.
/// Sorting or merging millions of spans together is far more expensive
/// than reading a small batch at a time.
pub(super) fn dense(pdf: &PdfDocument, index: usize, data: &[u8], limit: usize) -> Option<String> {
    let mut reader = TextExtractor::new();
    let resources = pdf.get_page_resources(index).ok()?;
    reader.set_resources(resources.clone());
    reader.set_document(pdf);
    reader.set_excluded_layers(compute_default_off_ocgs(pdf));
    pdf.load_fonts_public(&resources, &mut reader).ok()?;
    let mut lexer = Lexer { data, at: 0 };
    let mut output = String::new();
    let mut slanted = String::new();
    // A batch boundary has no typographic meaning. Carry the baseline
    // and end of the last run over to the next batch, just as on a line.
    let mut last: Option<(f32, f32, f32)> = None;
    let (mut begin, mut count, mut marked, mut depth) = (0, 0, 0usize, 0usize);
    let mut flush = |piece: &[u8]| {
        let mut spans = reader.extract_text_spans(piece).ok()?;
        let side = spans.extract_if(.., |s| s.is_slanted()).collect();
        for (_, line) in doctwill_pdf::layout::slanted_lines(side) {
            if output.len() + slanted.len() + line.len() + 1 > limit {
                return None;
            }
            slanted.push('\n');
            slanted.push_str(&line);
        }
        for span in spans {
            if span.text.trim().is_empty() {
                continue;
            }
            if output.len() + slanted.len() + span.text.len() + 1 > limit {
                return None;
            }
            let size = span.font_size.abs();
            let x = span.bbox.x;
            let y = span.bbox.y;
            if let Some((end, baseline, previous)) = last {
                let em = size.max(previous);
                if (baseline - y).abs() > 0.2 * em {
                    output.push('\n');
                } else if (x - end > 0.2 * em || x < end - em)
                    && !output.ends_with(char::is_whitespace)
                    && !span.text.starts_with(char::is_whitespace)
                {
                    output.push(' ');
                }
            }
            output.push_str(&span.text);
            last = Some((x + span.bbox.width, y, size));
        }
        Some(())
    };
    while let Some(token) = lexer.next() {
        match token {
            Token::Open => depth += 1,
            Token::Close => depth = depth.saturating_sub(1),
            Token::Operator(op) if depth == 0 => match op {
                b"BMC" | b"BDC" => marked += 1,
                b"EMC" => marked = marked.saturating_sub(1),
                b"ET" => count += 1,
                _ => (),
            },
            _ => (),
        }
        if count >= 256 && marked == 0 && depth == 0 {
            flush(&data[begin..lexer.at])?;
            begin = lexer.at;
            count = 0;
        }
        if lexer.at - begin > 4 << 20 {
            return None;
        }
    }
    flush(&data[begin..])?;
    output.push_str(&slanted);
    (!output.is_empty()).then_some(output)
}

/// ISO 32000-1 8.10. Every form invocation saves and restores graphics
/// state and clips to its box. Wrapping a form in another with the same
/// box, the identity transform, and no other operations or effects leaves
/// it unchanged. Shorten only chains that the text reader cannot reach.
pub(super) fn chain(
    update: &super::Update,
    page: &doctwill_pdf::object::Object,
    data: &[u8],
) -> Option<doctwill_pdf::object::Object> {
    use doctwill_pdf::object::Object;
    let pdf = update.pdf;
    let Object::Dictionary(mut resources) =
        pdf.resolve_object(page.as_dict()?.get("Resources")?).ok()?
    else {
        return None;
    };
    let first = only(data)?;
    let mut id = super::names(pdf, page)?.get(first)?.as_reference()?;
    let mut bbox = None;
    let mut left = super::CONTENT;
    for depth in 1..=super::DEPTH {
        let object = pdf.load_object(id).ok()?;
        let dict = object.as_dict()?;
        if dict.get("Subtype")?.as_name()? != "Form" || dict.get("Resources")?.as_dict().is_none() {
            return None;
        }
        if dict.keys().any(|name| {
            !matches!(
                name.as_str(),
                "Type"
                    | "Subtype"
                    | "FormType"
                    | "BBox"
                    | "Resources"
                    | "Length"
                    | "Filter"
                    | "DecodeParms"
            )
        }) {
            return None;
        }
        let bounds = dict.get("BBox")?;
        if bounds.as_array()?.len() != 4 || bbox.get_or_insert_with(|| bounds.clone()) != bounds {
            return None;
        }
        let body = super::decode(update, &object, Some(id), left).ok()?;
        left -= body.len();
        let Some(next) = only(&body) else {
            if depth <= 10
                || memchr::memmem::find(&body, b"BT").is_none()
                || memchr::memmem::find(&body, b"Do").is_some()
            {
                return None;
            }
            // The page draws nothing else.
            let form = [(first.to_owned(), Object::Reference(id))];
            resources.insert("XObject".into(), Object::Dictionary(form.into()));
            return Some(Object::Dictionary(resources));
        };
        id = super::names(pdf, &object)?.get(next)?.as_reference()?;
    }
    None
}

fn only(data: &[u8]) -> Option<&str> {
    let mut lexer = Lexer { data, at: 0 };
    let first = lexer.next()?;
    let save = matches!(first, Token::Operator(b"q"));
    let name = if save { lexer.next()? } else { first };
    let Token::Name(raw) = name else { return None };
    if raw.contains(&b'#') || !matches!(lexer.next(), Some(Token::Operator(b"Do"))) {
        return None;
    }
    if save && !matches!(lexer.next(), Some(Token::Operator(b"Q"))) {
        return None;
    }
    if lexer.next().is_some() {
        return None;
    }
    std::str::from_utf8(raw).ok()
}
