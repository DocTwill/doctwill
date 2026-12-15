//! Some publishers wrap a whole vector chart in a layout artifact. Recover
//! labels only within a bounded, visible placed graphic. No label/value
//! association is inferred from ordering or color.
use pdf_extract::content::{Content, Operation};
use pdf_oxide::{
    PdfDocument,
    extractors::TextExtractor,
    geometry::Rect,
    object::Object,
    optional_content::{check_ocg_excluded, compute_default_off_ocgs, resolve_bdc_properties},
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

// Some publishers leave the previous graphics save open until the next
// marked-content sequence. The bounding clip can occur after the legend.
// Accept only one distinct, axis-aligned rectangle in untransformed space.
fn figure_clip(ops: &[Operation]) -> Option<Rect> {
    let mut result: Option<Rect> = None;
    let mut transformed = false;
    let mut stack = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        match op.operator.as_str() {
            "cm" => transformed = true,
            "q" => stack.push(transformed),
            "Q" => transformed = stack.pop().unwrap_or(false),
            "W" | "W*" => {
                let rect = ops.get(i.checked_sub(1)?)?;
                if transformed || rect.operator != "re" || ops.get(i + 1)?.operator != "n" {
                    return None;
                }
                let [x, y, w, h] = rect.operands.as_slice() else {
                    return None;
                };
                let (x, y, width, height) = (
                    x.as_float().ok()?,
                    y.as_float().ok()?,
                    w.as_float().ok()?,
                    h.as_float().ok()?,
                );
                if ![x, y, width, height].iter().all(|v| v.is_finite())
                    || width < 40.
                    || height < 40.
                {
                    return None;
                }
                if let Some(old) = result
                    && (old.x != x || old.y != y || old.width != width || old.height != height)
                {
                    return None;
                }
                result = Some(Rect {
                    x,
                    y,
                    width,
                    height,
                });
            }
            _ => {}
        }
    }
    result
}

// Permit a named graphics state only when it explicitly paints opaque,
// unmasked text. Unknown resources and transparency must remain excluded.
fn opaque(pdf: &PdfDocument, resources: &Object, op: &Operation) -> Option<bool> {
    let name = std::str::from_utf8(op.operands.first()?.as_name().ok()?).ok()?;
    let resolve = |v: &Object| match v.as_reference() {
        Some(r) => pdf.load_object(r).ok(),
        None => Some(v.clone()),
    };
    let states = resolve(resources.as_dict()?.get("ExtGState")?)?;
    let state = resolve(states.as_dict()?.get(name)?)?;
    let d = state.as_dict()?;
    let full = |k: &str| {
        d.get(k)
            .is_some_and(|v| v.as_integer() == Some(1) || v.as_real() == Some(1.))
    };
    Some(
        full("ca")
            && full("CA")
            && d.get("SMask")?.as_name()? == "None"
            && d.get("BM")?.as_name()? == "Normal"
            && !d.contains_key("Font"),
    )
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
            "Do" | "BMC" | "BDC" | "BI" | "sh" | "Tr"
        )
    }) {
        return None;
    }
    let resources = pdf.get_page_resources(page).ok()?;
    let mut checked = std::collections::HashSet::new();
    for op in ops.iter().filter(|op| op.operator == "gs") {
        if checked.insert(op.operands.first()?.as_name().ok()?)
            && (checked.len() > 16 || !opaque(pdf, &resources, op)?)
        {
            return None;
        }
    }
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

// A document can have unrelated disabled layers. Require every layer
// referenced on this page to be a resolvable visible group. Reject
// unknown properties and membership expressions rather than guessing.
fn visible_layers(pdf: &PdfDocument, page: usize, ops: &[Operation]) -> bool {
    let off = compute_default_off_ocgs(pdf);
    let mut groups = ops.iter().filter(|op| tag(op, b"OC")).peekable();
    if groups.peek().is_none() {
        return off.is_empty();
    }
    let Ok(resources) = pdf.get_page_resources(page) else {
        return false;
    };
    groups.take(65).enumerate().all(|(index, op)| {
        if index >= 64 {
            return false;
        }
        let Some(name) = op
            .operands
            .get(1)
            .and_then(|o| o.as_name().ok())
            .and_then(|v| std::str::from_utf8(v).ok())
        else {
            return false;
        };
        let key = Object::Name(name.into());
        let Some(props) = resolve_bdc_properties(&key, Some(&resources), Some(pdf)) else {
            return false;
        };
        props.get("Type").and_then(Object::as_name) == Some("OCG")
            && props.get("Name").and_then(Object::as_string).is_some()
            && !check_ocg_excluded(&props, pdf, &off)
    })
}

pub fn charts(pdf: &PdfDocument, i: usize, data: &[u8], body: &str) -> Vec<Graphic> {
    if data.len() > 2_000_000 || !data.windows(10).any(|x| x == b"/PlacedPDF") {
        return vec![];
    }
    let Ok(content) = Content::decode(data) else {
        return vec![];
    };
    let ops = &content.operations;
    if ops.iter().any(|op| op.operator == "Tr") || !visible_layers(pdf, i, ops) {
        return vec![];
    }
    let mut found = Vec::new();
    let mut attempts = 0;
    for (idx, pair) in ops.windows(2).enumerate() {
        if !tag(&pair[1], b"PlacedPDF") {
            continue;
        }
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
        if !rest[..end]
            .iter()
            .any(|o| matches!(o.operator.as_str(), "Tj" | "TJ"))
        {
            continue;
        }
        let rect = if tag(&pair[0], b"Artifact") {
            bounds(&pair[0])
        } else if tag(&pair[0], b"Figure") {
            figure_clip(&rest[..end])
        } else {
            None
        };
        let Some(rect) = rect else {
            continue;
        };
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
