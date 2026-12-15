//! Some publishers wrap a whole vector chart in a layout artifact. Recover
//! labels only within a bounded, visible placed graphic. No label/value
//! association is inferred from ordering or color.
use pdf_extract::content::{Content, Operation};
use pdf_oxide::{
    PdfDocument, extractors::TextExtractor, geometry::Rect,
    optional_content::compute_default_off_ocgs,
};

fn tag(op: &Operation, name: &[u8]) -> bool {
    op.operator == "BDC" && op.operands.first().and_then(|v| v.as_name().ok()) == Some(name)
}

fn bounds(op: &Operation) -> Option<Rect> {
    let dict = op.operands.get(1)?.as_dict().ok()?;
    if dict.get(b"O").ok()?.as_name().ok()? != b"Layout" {
        return None;
    }
    let values = dict.get(b"BBox").ok()?.as_array().ok()?;
    let [x, y, right, top] = values.as_slice() else {
        return None;
    };
    let (x, y) = (x.as_float().ok()?, y.as_float().ok()?);
    let (width, height) = (right.as_float().ok()? - x, top.as_float().ok()? - y);
    (width.is_finite() && height.is_finite() && width >= 40. && height >= 40.).then_some(Rect {
        x,
        y,
        width,
        height,
    })
}

pub struct Graphic {
    pub rect: Rect,
    pub text: String,
    pub runs: Vec<(String, Rect)>,
}

fn labels(pdf: &PdfDocument, page: usize, ops: &[Operation], rect: Rect) -> Option<Graphic> {
    if !ops
        .iter()
        .any(|op| op.operator == "c" || op.operator == "re")
    {
        return None;
    }
    // Unsupported graphics states, nested content and external objects
    // are outside this narrow recovery path.
    if ops.iter().any(|op| {
        matches!(
            op.operator.as_str(),
            "gs" | "Do" | "BMC" | "BDC" | "BI" | "sh" | "Tr"
        )
    }) {
        return None;
    }
    let resources = pdf.get_page_resources(page).ok()?;
    let mut reader = TextExtractor::new();
    reader.set_resources(resources.clone());
    reader.set_document(pdf);
    pdf.load_fonts_public(&resources, &mut reader).ok()?;
    let content = Content { operations: ops }.encode().ok()?;
    let spans = reader.extract_text_spans(&content).ok()?;
    if spans.len() > 256 {
        return None;
    }
    let mut runs = Vec::new();
    let mut phrases = Vec::new();
    let mut values = Vec::new();
    for span in spans {
        let s = span.text.trim();
        if s.is_empty() {
            continue;
        }
        if !rect.contains_point(&span.bbox.center())
            || s.contains('\u{fffd}')
            || s.len() > 256
            || s.chars().any(char::is_control)
        {
            return None;
        }
        if let Some(v) = s.strip_suffix(['%', '％'])
            && v.trim().parse::<f64>().is_ok_and(f64::is_finite)
        {
            values.push(s.to_owned());
        } else if s.chars().any(char::is_alphabetic) {
            phrases.push(s.to_owned());
        } else {
            continue;
        }
        runs.push((s.to_owned(), span.bbox));
    }
    if values.len() < 2 || phrases.len() < 2 {
        return None;
    }
    let text = format!("{}\n{}", phrases.join(" · "), values.join(" · "));
    Some(Graphic { rect, text, runs })
}

pub fn charts(pdf: &PdfDocument, i: usize, data: &[u8], body: &str) -> Vec<Graphic> {
    if data.len() > 2_000_000
        || !data.windows(10).any(|x| x == b"/PlacedPDF")
        || !compute_default_off_ocgs(pdf).is_empty()
    {
        return vec![];
    }
    let Ok(content) = Content::decode(data) else {
        return vec![];
    };
    let ops = &content.operations;
    if ops.iter().any(|op| op.operator == "Tr" || tag(op, b"OC")) {
        return vec![];
    }
    let mut found = Vec::new();
    let mut attempts = 0;
    for (idx, pair) in ops.windows(2).enumerate() {
        if !tag(&pair[0], b"Artifact") || !tag(&pair[1], b"PlacedPDF") {
            continue;
        }
        let Some(rect) = bounds(&pair[0]) else {
            continue;
        };
        if attempts >= 16 {
            break;
        }
        attempts += 1;
        let rest = &ops[idx + 2..];
        let Some(end) = rest.iter().take(20_000).position(|op| op.operator == "EMC") else {
            continue;
        };
        if rest.get(end + 1).is_none_or(|op| op.operator != "EMC") {
            continue;
        }
        if let Some(graphic) = labels(pdf, i, &rest[..end], rect)
            && !graphic
                .runs
                .iter()
                .all(|(value, _)| body.contains(value.as_str()))
        {
            found.push(graphic);
        }
    }
    found
}
