use super::{media, pdf_evidence, pdf_numbers, ruled, services::Session};
use doctwill_core::{Builder, Error, Kind, Result, Source, invalid};
use pdf_oxide::{
    PdfDocument,
    geometry::Rect,
    layout::TextSpan,
    rendering::{RenderOptions, render_page},
};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

#[path = "pdf_continuation.rs"]
mod continuation;

#[path = "pdf_row_order.rs"]
mod row_order;

static PAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:page\s*)?\d{1,5}(?:\s*(?:of|/)\s*\d{1,5})?$").unwrap());

fn render(pdf: &PdfDocument, page: usize, pixels: u64) -> Result<Vec<u8>> {
    let mut options = RenderOptions::default();
    options.dpi = 170;
    options.max_output_pixels = pixels.min(12_000_000);
    Ok(render_page(pdf, page, &options).map_err(invalid)?.data)
}

fn clean_key(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

// Locate the rendered paragraphs in the original spans. Match each occurrence
// only once. Font decoration and line wrapping change the rendered spelling.
struct Positions<'a> {
    spans: &'a [TextSpan],
    keys: Vec<String>,
    used: HashSet<usize>,
    prefixes: HashMap<char, Vec<usize>>,
}
impl<'a> Positions<'a> {
    fn new(spans: &'a [TextSpan]) -> Self {
        let keys: Vec<_> = spans.iter().map(|s| clean_key(&s.text)).collect();
        let mut prefixes: HashMap<char, Vec<usize>> = HashMap::new();
        for (i, key) in keys.iter().enumerate() {
            if let Some(c) = key.chars().next() {
                prefixes.entry(c).or_default().push(i);
            }
        }
        Self {
            keys,
            spans,
            used: HashSet::new(),
            prefixes,
        }
    }
    fn locate(&mut self, text: &str) -> Option<Rect> {
        let key = clean_key(text);
        let mut rest = key.as_str();
        let mut bounds: Option<Rect> = None;
        while let Some(c) = rest.chars().next() {
            let Some(candidates) = self.prefixes.get(&c) else {
                break;
            };
            let Some(&i) = candidates
                .iter()
                .find(|&&i| !self.used.contains(&i) && rest.starts_with(&self.keys[i]))
            else {
                break;
            };
            self.used.insert(i);
            let rect = self.spans[i].bbox;
            bounds = Some(bounds.map_or(rect, |b| b.union(&rect)));
            rest = &rest[self.keys[i].len()..];
        }
        bounds
    }
}

fn bbox(boxes: &mut Map<String, Value>, i: usize, rect: Rect, height: f32) {
    boxes.insert(
        i.to_string(),
        json!([
            rect.x,
            height - rect.y - rect.height,
            rect.x + rect.width,
            height - rect.y
        ]),
    );
}

fn garbled(text: &str) -> bool {
    let bad = text
        .chars()
        .filter(|c| matches!(c, '\u{fffd}' | '\u{e000}'..='\u{f8ff}'))
        .count();
    bad * 10 > text.chars().count() || text.matches("(cid:").count() >= 3
}

fn page_text(
    out: &mut Builder,
    spans: &[TextSpan],
    md: &str,
    paint_rows: bool,
    (page, height): (usize, f32),
    seen: &mut HashSet<(bool, String)>,
    boxes: &mut Map<String, Value>,
) -> Result<()> {
    let mut positions = Positions::new(spans);
    for paragraph in md.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        let location = positions.locate(paragraph);
        let title = paragraph.trim_start_matches('#');
        let depth = paragraph.len() - title.len();
        let level = if (1..=6).contains(&depth) && title.starts_with(' ') {
            Some(depth as u8)
        } else {
            None
        };
        if let Some(rect) = location
            && (rect.y < height * 0.075 || rect.y > height * 0.92)
            && paragraph.chars().count() < 140
        {
            let line = title.trim();
            if PAGE.is_match(line) && (line == page.to_string() || line.contains([' ', '/'])) {
                continue;
            }
            let key = (rect.y > height * 0.5, line.to_lowercase());
            if !seen.insert(key) && level.is_none() {
                let obvious = [
                    "internal",
                    "confidential",
                    "copyright",
                    "©",
                    "www.",
                    "all rights reserved",
                ]
                .iter()
                .any(|w| line.to_lowercase().contains(w));
                if obvious {
                    continue;
                }
            }
        }
        let kind = if level.is_some() {
            Kind::Heading
        } else if paragraph.starts_with('|')
            && (paragraph.contains("---") || paint_rows && paragraph.contains('\n'))
        {
            Kind::Table
        } else {
            Kind::Text
        };
        if let Some(rect) = location {
            bbox(boxes, out.doc.blocks.len(), rect, height);
        }
        out.block(paragraph, kind, Source::Page { page }, level)?;
    }
    Ok(())
}

fn ruled_page(
    out: &mut Builder,
    spans: &[TextSpan],
    regions: Vec<ruled::Region>,
    tracker: &mut continuation::Tracker,
    page: usize,
    height: f32,
    boxes: &mut Map<String, Value>,
) -> Result<()> {
    // Tables are already assigned to regions. Rejoin adjacent
    // fragments left in the surrounding text, using their original positions.
    // A separate cell or baseline must never supply part of the number.
    let mut items = Vec::new();
    let mut outside: Vec<_> = spans
        .iter()
        .filter(|s| {
            !s.text.trim().is_empty()
                && !regions
                    .iter()
                    .any(|r| r.bbox.contains_point(&s.bbox.center()))
        })
        .collect();
    super::pdf_flow::sort_lines(&mut outside);
    let mut rest = outside.into_iter().peekable();
    while let Some(span) = rest.next() {
        let mut prev = span;
        let mut rect = span.bbox;
        let mut value = span.text.trim().to_owned();
        while let Some(&next) = rest.peek() {
            let Some(space) = super::pdf_numbers::join_fragments(prev, next) else {
                break;
            };
            value.push_str(space);
            rect = rect.union(&next.bbox);
            value.push_str(next.text.trim());
            prev = next;
            rest.next();
        }
        items.push((rect, Some(value), None));
    }
    items.extend(regions.into_iter().map(|r| (r.bbox, None, Some(r))));
    items.sort_by(|a, b| b.0.y.total_cmp(&a.0.y).then(a.0.x.total_cmp(&b.0.x)));
    for (rect, text, region) in items {
        let idx = out.doc.blocks.len();
        if let Some(r) = region {
            tracker.emit(out, r, page, height)?;
        } else if let Some(s) = text {
            tracker.text(&s);
            out.block(&s, Kind::Text, Source::Page { page }, None)?;
        }
        for block in idx..out.doc.blocks.len() {
            bbox(boxes, block, rect, height);
        }
    }
    Ok(())
}

pub fn parse(out: &mut Builder, bytes: Vec<u8>, session: &mut Session) -> Result<()> {
    // Reusing metrics across independent font dictionaries changed word
    // boundaries depending on batch order. Keep per-document caches only.
    static FONT_POLICY: std::sync::Once = std::sync::Once::new();
    FONT_POLICY.call_once(|| pdf_oxide::set_global_font_cache_capacity(0));
    let pdf = PdfDocument::from_bytes(bytes).map_err(invalid)?;
    let pages = pdf.page_count().map_err(invalid)?;
    out.field("page_count", pages);
    if pages > out.limits.max_blocks {
        return Err(Error::Limit("max_blocks", out.limits.max_blocks));
    }
    let mut seen = HashSet::new();
    let mut boxes = Map::new();
    let mut routes = Vec::new();
    let mut unread = Vec::new();
    let mut tracker = continuation::Tracker::default();
    let mut secondary = super::pdf_evidence::Secondary::default();
    let mut recovered = Vec::new();
    let mut restored = Vec::new();
    let mut review = Vec::new();
    let mut figure_text = Vec::new();
    let mut reflowed = Vec::new();
    let mut row_pages = Vec::new();
    let estimate = session.options.estimate_ocr && !session.media();
    let mut distinct = HashSet::new();
    let mut page_inputs = 0usize;
    // Bound repeated hashing of shared, compressed XObjects. Past the
    // budget, count placements separately (a conservative estimate).
    let mut budget = out.limits.max_media_bytes;
    for i in 0..pages {
        let page = i + 1;
        if session.options.location_markers {
            out.mark("page", page);
        }
        let source = Source::Page { page };
        let (x, y, x2, y2) = pdf.get_page_media_box(i).map_err(invalid)?;
        let mut spans = pdf.extract_spans(i).map_err(invalid)?;
        let turned = quarter_turn(&mut spans, pdf.get_page_rotation(i).unwrap_or(0));
        let height = if turned { x2 - x } else { y2 - y };
        // A ruled page is emitted from the positioned spans and grid.
        // Skip the competing Markdown and secondary renderers altogether
        // unless the OCR decision still needs the original text view.
        let cell_limit = out.limits.max_cells;
        let find_regions = || {
            pdf.extract_paths(i)
                .map(|mut paths| {
                    if turned {
                        turn_paths(&mut paths, height);
                    }
                    ruled::regions(&paths, &spans, cell_limit)
                })
                .unwrap_or_default()
        };
        let early_regions = (!session.ocr() && !estimate && !spans.is_empty()).then(find_regions);
        let direct_grid = early_regions.as_ref().is_some_and(|v| !v.is_empty());
        let md = if direct_grid {
            String::new()
        } else if turned {
            surface_lines(&spans, y2 - y)
        } else {
            match markdown_page(&pdf, i, &spans, &Default::default()) {
                Some(markdown) => preserve_text(&pdf, i, &spans, markdown),
                None => {
                    out.warn(format!(
                        "Page {page} used the PDF text layer without Markdown inference."
                    ));
                    pdf.extract_text(i).map_err(invalid)?
                }
            }
        };
        let stream = if !turned
            && (!md.is_empty() || direct_grid)
            && md.len() <= 24_000
            && !pdf.is_encrypted()
        {
            pdf.get_page_content_data(i).ok()
        } else {
            None
        };
        let mut md = if let Some(ref data) = stream
            && let Some(alt) = secondary.recover(&pdf, i, &spans, &md, data)
        {
            recovered.push(page);
            alt
        } else {
            md
        };

        let empty = !direct_grid && md.trim().is_empty();
        let mut pictures = Vec::new();
        if session.media() || session.options.image_references || estimate {
            match pdf.page_image_handles(i) {
                Ok(images) => pictures = images,
                Err(_) => {
                    session.incomplete = true;
                    out.warn(format!("Could not inspect page {page} images"));
                }
            }
        }
        let coverage = pictures
            .iter()
            .map(|p| p.bbox.width * p.bbox.height)
            .sum::<f32>()
            / ((x2 - x) * (y2 - y)).max(1.);
        let poor = (session.ocr() || estimate) && garbled(&md);
        let dominant = coverage >= 0.55
            && md
                .chars()
                .map(|c| if matches!(c, '一'..='鿿') { 3 } else { 1 })
                .sum::<usize>()
                < 200;
        let page_ocr = session.options.force_ocr || empty || poor || dominant;
        if estimate {
            if page_ocr {
                page_inputs += 1;
            } else {
                for pic in &pictures {
                    if pic.width < 48
                        || (pic.height >= 12
                            && (pic.height < 20
                                || u64::from(pic.width) * u64::from(pic.height) < 4096))
                    {
                        continue;
                    }
                    // A strip can join its neighbours, so its own hash
                    // cannot determine the identity of the final figure.
                    if pic.height >= 12
                        && pic.byte_size_compressed <= budget as u64
                        && let Ok(bytes) = pic.raw_compressed_bytes()
                    {
                        budget = budget.saturating_sub(bytes.len());
                        distinct.insert((pic.width, pic.height, super::services::digest(&bytes)));
                    } else {
                        page_inputs += 1;
                    }
                }
            }
        }
        let whole = session.ocr() && page_ocr;
        let mut read = false;
        let mut rendered = false;
        if whole {
            if out.limits.max_pixels == 0 {
                return Err(Error::Limit("max_pixels", 0));
            }
            let raster = render(&pdf, i, out.limits.max_pixels)?;
            let dims = image::ImageReader::new(std::io::Cursor::new(&raster))
                .with_guessed_format()?
                .into_dimensions()
                .map_err(invalid)?;
            let n = session.services.context_pages;
            let mut context = Vec::new();
            let mut bytes = 0usize;
            for j in i.saturating_sub(n)..(i + 1 + n).min(pages) {
                if i == j {
                    continue;
                }
                let neighbor = render(&pdf, j, out.limits.max_pixels.min(2_000_000))?;
                bytes = bytes.saturating_add(neighbor.len());
                if bytes > out.limits.max_media_bytes {
                    return Err(Error::Limit("max_media_bytes", out.limits.max_media_bytes));
                }
                context.push(neighbor);
            }
            if let Some(text) = session.image(out, &raster, dims, source.clone(), &context, true)? {
                bbox(
                    &mut boxes,
                    out.doc.blocks.len(),
                    Rect {
                        x,
                        y,
                        width: x2 - x,
                        height,
                    },
                    height,
                );
                out.block(&text, Kind::Ocr, source.clone(), None)?;
                if dominant && !empty && !poor && !clean_key(&text).contains(&clean_key(&md)) {
                    out.block(md.trim(), Kind::Text, source.clone(), None)?;
                }
                read = true;
            } else {
                unread.push(page);
            }
            rendered = true;
        }
        if !read && !empty {
            let page_start = out.doc.content.len();
            let mut regions = early_regions.unwrap_or_else(find_regions);
            let visual = super::pdf_flow::visual_order(&spans);
            let values = super::pdf_numbers::Values::positioned(&spans, visual.as_deref());
            if !turned && let Some(items) = visual.as_deref() {
                tracker.geometry(items, page, height);
                super::pdf_aligned::supplement(&mut regions, items, &md, cell_limit);
            }
            if regions.is_empty() {
                if !turned && super::pdf_numbers::restore(&spans, &mut md) > 0 {
                    restored.push(page);
                }
                if !turned
                    && let Some(ref ordered) = visual
                    && let Some(lines) = super::pdf_flow::recover(ordered, &md, x2 - x, &values)
                {
                    reflowed.push(page);
                    md = lines;
                }
                if !turned
                    && recovered.last() != Some(&page)
                    && let Some(alt) = secondary.reconcile(&pdf, i, &spans, &md, &values)
                {
                    recovered.push(page);
                    md = alt;
                }
                if recovered.last() != Some(&page)
                    && let Some(data) = stream.as_deref()
                    && let Some(alt) = secondary.interleaved(&pdf, i, &spans, &md, data)
                {
                    recovered.push(page);
                    md = alt;
                }
                if !turned {
                    if let Some(items) = visual.as_deref() {
                        super::pdf_fields::inline_numbers(&pdf, i, items, &mut md);
                    }
                    super::pdf_fields::repair(&spans, visual.as_deref(), &mut md);
                    if let Some(alt) = super::pdf_glyphs::recover(&pdf, i, &spans, &md) {
                        md = alt;
                        if reflowed.last() != Some(&page) {
                            reflowed.push(page);
                        }
                    }
                }
                let ordered = (!turned)
                    .then(|| row_order::recover(&spans, &md, &values))
                    .flatten();
                if ordered.is_some() {
                    row_pages.push(page);
                }
                page_text(
                    out,
                    &spans,
                    ordered.as_deref().unwrap_or(&md),
                    ordered.is_some(),
                    (page, height),
                    &mut seen,
                    &mut boxes,
                )?;
            } else {
                ruled_page(out, &spans, regions, &mut tracker, page, height, &mut boxes)?;
            }
            if let Some(ref data) = stream {
                for graphic in
                    super::pdf_figure::charts(&pdf, i, data, &out.doc.content[page_start..])
                {
                    let index = out.doc.blocks.len();
                    bbox(&mut boxes, index, graphic.rect, height);
                    out.block(&graphic.text, Kind::Text, Source::Page { page }, None)?;
                    let runs: Vec<_>=graphic.runs.into_iter().map(|(text,r)|json!({
                        "text":text,"bbox_pt":[r.x,height-r.y-r.height,r.x+r.width,height-r.y]
                    })).collect();
                    figure_text.push(json!({"page":page,"block_index":index,"runs":runs}));
                }
            }
            let missing = values.missing(&out.doc.content[page_start..]);
            if missing != 0 {
                review.push(json!({"page":page,"unmatched":missing}));
                out.warn(format!("Check page {page} against the original. The rendered text did not match {missing} numeric field(s)."));
            }
        } else if empty && !whole {
            out.warn(format!(
                "Page {page} has no text layer. OCR may be required."
            ));
        }
        if !rendered {
            if session.options.image_references && !session.media() {
                // Context and citations only need placement. Keep the
                // original pixel ceiling for callers requesting image data.
                for pic in pictures {
                    if pic.width < 12 && pic.height < 12 {
                        continue;
                    }
                    bbox(&mut boxes, out.doc.blocks.len(), pic.bbox, height);
                    out.block(
                        &format!("[Image {} × {}]", pic.width, pic.height),
                        Kind::Image,
                        source.clone(),
                        None,
                    )?;
                }
            } else if session.media() {
                extract_pictures(out, session, source, pictures, coverage)?;
            }
        }
        routes.push(if read {
            "ocr"
        } else if empty {
            "unread"
        } else {
            "native"
        });
    }
    if estimate {
        out.field("ocr_candidates", page_inputs + distinct.len());
    }
    out.field("page_routes", routes);
    if !tracker.aligned.is_empty() {
        out.field("aligned_table_margins", tracker.aligned);
    }
    if !tracker.links.is_empty() {
        out.field("table_continuations", tracker.links);
    }
    if !figure_text.is_empty() {
        out.field("figure_text", figure_text);
    }
    if !review.is_empty() {
        out.field("numeric_review", review);
    }
    if !row_pages.is_empty() {
        out.field("ordered_table_pages", row_pages);
    }
    if !reflowed.is_empty() {
        out.field("reflowed_pages", reflowed);
    }
    if !restored.is_empty() {
        out.field("restored_digit_pages", restored);
    }
    if !recovered.is_empty() {
        out.field("recovered_pages", recovered);
    }
    out.field("block_boxes", Value::Object(boxes));
    if !unread.is_empty() {
        out.field("unread_pages", unread);
    }
    Ok(())
}

// A scanner can store one illustration as abutting image XObjects. Test
// the pixel floor on the assembled illustration, not on each individual band.
fn extract_pictures(
    out: &mut Builder,
    session: &mut Session,
    source: Source,
    pictures: Vec<pdf_oxide::extractors::images::PdfImageHandle<'_>>,
    coverage: f32,
) -> Result<()> {
    let mut bands = Vec::new();
    for pic in pictures {
        if pic.height < 12 && pic.width >= 48 {
            bands.push(pic);
            continue;
        }
        if !session.options.extract_images && (pic.width < 48 || pic.height < 20 || coverage >= 0.8)
        {
            continue;
        }
        if let Err(error) = media::check_pixels(out, pic.width, pic.height) {
            if !session.ocr() {
                return Err(error);
            }
            session.skipped_image(out, error);
            continue;
        }
        match pic.decode().and_then(|p| p.to_png_bytes()) {
            Ok(bytes) => media::embedded(out, session, source.clone(), &bytes)?,
            Err(_) => {
                session.skipped_image(out, "page image decode failed");
            }
        }
    }
    bands.sort_by(|a, b| {
        a.width
            .cmp(&b.width)
            .then(a.bbox.x.round().total_cmp(&b.bbox.x.round()))
            .then(b.bbox.y.total_cmp(&a.bbox.y))
    });
    let mut rest = bands.as_slice();
    while let Some(first) = rest.first() {
        let mut count = 1;
        let mut height = first.height;
        for pair in rest.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let gap = a.bbox.y - b.bbox.y - b.bbox.height;
            if b.width != first.width
                || (b.bbox.x - first.bbox.x).abs() > 0.5
                || (b.bbox.width - first.bbox.width).abs() > 0.5
                || b.bbox.height <= 0.0
                || b.bbox.y >= a.bbox.y
                || gap.abs() > 0.5
            {
                break;
            }
            height = height
                .checked_add(b.height)
                .ok_or_else(|| invalid("strip size overflow"))?;
            count += 1;
        }
        let group = &rest[..count];
        rest = &rest[count..];
        if !session.options.extract_images && height < 20 {
            continue;
        }
        if let Err(error) = media::check_pixels(out, first.width, height) {
            if !session.ocr() {
                return Err(error);
            }
            session.skipped_image(out, error);
            continue;
        }
        let mut canvas = image::RgbaImage::new(first.width, height);
        let mut y = 0;
        for part in group {
            if let Ok(tile) = part.decode().and_then(|v| v.to_dynamic_image()) {
                image::imageops::replace(&mut canvas, &tile, 0, y);
                y += i64::from(part.height);
            } else {
                session.skipped_image(out, "image strip could not be read");
                break;
            }
        }
        if y != i64::from(height) {
            continue;
        }
        let mut png = std::io::Cursor::new(Vec::new());
        canvas
            .write_to(&mut png, image::ImageFormat::Png)
            .map_err(invalid)?;
        media::embedded(out, session, source.clone(), png.get_ref())?;
    }
    Ok(())
}

// In a quarter-turned page the library has already moved the text origin
// into display coordinates. Its extents still follow the type baseline.
// Borders, unlike text, remain in PDF user space.
fn quarter_turn(spans: &mut [TextSpan], rotation: i32) -> bool {
    if rotation.rem_euclid(360) != 90 || spans.is_empty() {
        return false;
    }
    if 2 * spans
        .iter()
        .filter(|s| (s.rotation_degrees - 90.).abs() < 1.)
        .count()
        <= spans.len()
    {
        return false;
    }
    for span in spans {
        if (span.rotation_degrees - 90.).abs() > 1. {
            continue;
        }
        let rect = &mut span.bbox;
        rect.y += rect.height - rect.width * 0.25;
        std::mem::swap(&mut rect.width, &mut rect.height);
    }
    true
}

fn turn_paths(paths: &mut [pdf_oxide::elements::PathContent], height: f32) {
    use pdf_oxide::elements::PathOperation::*;
    for path in paths {
        for op in &mut path.operations {
            match op {
                MoveTo(x, y) | LineTo(x, y) => {
                    (*x, *y) = (*y, height - *x);
                }
                Rectangle(x, y, w, h) => {
                    (*x, *y, *w, *h) = (*y, height - *x - *w, *h, *w);
                }
                _ => (),
            }
        }
    }
}

fn surface_lines(spans: &[TextSpan], width: f32) -> String {
    let mut ordered: Vec<_> = spans.iter().filter(|s| !s.text.trim().is_empty()).collect();
    // Rotation transforms the text origin, not the font metrics. Compare
    // baselines, not the bottoms of mixed-size glyphs (e.g. years and 月).
    let baseline = |s: &TextSpan| s.bbox.y + s.bbox.height * 0.25;
    ordered.sort_by(|a, b| baseline(b).total_cmp(&baseline(a)));
    let gutter = super::pdf_flow::panel_gutter(&ordered, width);
    let mut lines = String::new();
    let mut start = 0;
    while start < ordered.len() {
        let base = ordered[start];
        let mut end = start + 1;
        while end < ordered.len()
            && (baseline(ordered[end]) - baseline(base)).abs()
                < base.bbox.height.clamp(5., 15.) * 0.28
        {
            end += 1;
        }
        ordered[start..end].sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        if start > 0 {
            lines.push_str("\n\n");
        }
        for (i, s) in ordered[start..end].iter().enumerate() {
            if i > 0 {
                let prev = ordered[start + i - 1];
                if gutter.is_some_and(|mid| prev.bbox.x + prev.bbox.width <= mid && s.bbox.x >= mid)
                {
                    lines.push_str("\n\n");
                } else {
                    lines.push(' ');
                }
            }
            lines.push_str(s.text.trim());
        }
        start = end;
    }
    lines
}

// pdf_oxide 0.3.78 slices a lone pipe as though it had two delimiters.
// Bypass the converter for explicit lone pipes. It can also synthesize
// one during reflow, so isolate that optional conversion from the rest
// of the document. The page can still be read from the text layer.
fn markdown_page(
    pdf: &PdfDocument,
    page: usize,
    spans: &[TextSpan],
    options: &pdf_oxide::converters::ConversionOptions,
) -> Option<String> {
    if spans.iter().any(|s| s.text.trim() == "|") {
        return None;
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pdf.to_markdown(page, options)
    }))
    .ok()?
    .ok()
}

// Markdown layout inference can lose fields on dense forms. Select the
// alternative native text view only if it preserves more original content.
// Counts are per page so repeated digits on other pages cannot hide a loss.
fn preserve_text(pdf: &PdfDocument, page: usize, spans: &[TextSpan], md: String) -> String {
    let mut expected = HashMap::new();
    let mut total = 0usize;
    for span in spans {
        for c in span.text.chars().filter(|c| c.is_alphanumeric()) {
            *expected.entry(c).or_insert(0usize) += 1;
            total += 1;
        }
    }
    let missing = |text: &str| {
        let mut left = expected.clone();
        let mut lost = total;
        for c in text.chars() {
            if let Some(n) = left.get_mut(&c)
                && *n > 0
            {
                *n -= 1;
                lost -= 1;
            }
        }
        lost
    };
    let lost = missing(&md);
    // A table inferred from alignment can separate a form's field
    // numbers from their labels or discard them. Compare the same
    // rendered page without inferred tables before accepting a loss.
    if md.contains("|---") && md.len() <= 64_000 {
        use super::pdf_numbers::{form_labels, matches};
        let labels = form_labels(spans);
        if labels.len() >= 3 {
            let kept = matches(&labels, &md);
            let alt = pdf_oxide::converters::ConversionOptions {
                extract_tables: false,
                ..Default::default()
            };
            if kept + 2 <= labels.len()
                && let Some(plain) = markdown_page(pdf, page, spans, &alt)
                && matches(&labels, &plain) >= kept + 2
                && missing(&plain) <= lost
                && super::pdf_evidence::keeps_words(&md, &plain)
            {
                return plain;
            }
        }
    }
    // A missing currency symbol changes the meaning of a number.
    // Prefer a complete reading of the same text layer if it recovers
    // positioned amounts and retains the other values and words.
    let currency = |c: char| matches!(c, '€' | '£' | '¥' | '$');
    if spans
        .iter()
        .flat_map(|s| s.text.chars())
        .filter(|&c| currency(c))
        .count()
        > md.chars().filter(|&c| currency(c)).count()
        && !md.contains("](")
        && let Ok(text) = pdf.extract_text(page)
        && missing(&text) <= lost
        && super::pdf_evidence::keeps_words(&md, &text)
    {
        let positions = super::pdf_flow::visual_order(spans);
        let values = super::pdf_numbers::Values::positioned(spans, positions.as_deref());
        if values.improves(&md, &text)
            && super::pdf_numbers::Values::in_text(&md).missing(&text) == 0
        {
            return text.trim().to_string();
        }
    }
    let nums = super::pdf_evidence::NumberShape::of(&md);
    let check_runs =
        nums.digits >= 80 && nums.isolated >= 10 && md.chars().any(|c| matches!(c, '一'..='鿿'));
    let check_missing = lost >= 4 && lost * 100 >= total;
    if !check_runs && !check_missing {
        return md;
    }
    if let Ok(text) = pdf.extract_text(page)
        && ((check_missing && missing(&text) * 2 < lost)
            || (check_runs
                && nums.fragmented_against(&super::pdf_evidence::NumberShape::of(&text))
                && missing(&text) <= lost + 1))
    {
        return text
            .lines()
            .map(str::trim_end)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
    }
    md
}
