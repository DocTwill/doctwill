use super::{media, ruled, services::Session};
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
    (page, height): (usize, f32),
    session: &mut Session,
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
                if session
                    .judge("boilerplate", line)
                    .map_or(obvious, |p| p >= 0.7)
                {
                    continue;
                }
            }
        }
        let kind = if level.is_some() {
            Kind::Heading
        } else if paragraph.starts_with('|') && paragraph.contains("---") {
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
    page: usize,
    height: f32,
    boxes: &mut Map<String, Value>,
) -> Result<()> {
    let mut items: Vec<_> = spans
        .iter()
        .filter(|s| {
            !s.text.trim().is_empty()
                && !regions
                    .iter()
                    .any(|r| r.bbox.contains_point(&s.bbox.center()))
        })
        .map(|s| (s.bbox, Some(s.text.trim()), None))
        .collect();
    items.extend(regions.into_iter().map(|r| (r.bbox, None, Some(r))));
    items.sort_by(|a, b| b.0.y.total_cmp(&a.0.y).then(a.0.x.total_cmp(&b.0.x)));
    for (rect, text, region) in items {
        let idx = out.doc.blocks.len();
        if let Some(r) = region {
            doctwill_renderers::grid(out, &r.fields, r.merges, Source::Page { page })?;
        } else if let Some(s) = text {
            out.block(s, Kind::Text, Source::Page { page }, None)?;
        }
        for block in idx..out.doc.blocks.len() {
            bbox(boxes, block, rect, height);
        }
    }
    Ok(())
}

pub fn parse(out: &mut Builder, bytes: Vec<u8>, session: &mut Session) -> Result<()> {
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
    for i in 0..pages {
        let page = i + 1;
        let source = Source::Page { page };
        let (x, y, x2, y2) = pdf.get_page_media_box(i).map_err(invalid)?;
        let height = y2 - y;
        let spans = pdf.extract_spans(i).map_err(invalid)?;
        let md = pdf.to_markdown(i, &Default::default()).map_err(invalid)?;
        let empty = md.trim().is_empty();
        let mut pictures = Vec::new();
        if session.media() {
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
            / ((x2 - x) * height).max(1.);
        let poor = garbled(&md);
        let judge_bad = session.ocr()
            && !empty
            && !poor
            && session.judge("legibility", &md).is_some_and(|p| p < 0.8);
        let dominant = coverage >= 0.55
            && md
                .chars()
                .map(|c| if matches!(c, '一'..='鿿') { 3 } else { 1 })
                .sum::<usize>()
                < 200;
        let whole =
            session.ocr() && (session.options.force_ocr || empty || poor || judge_bad || dominant);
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
                if dominant
                    && !empty
                    && !poor
                    && !judge_bad
                    && !clean_key(&text).contains(&clean_key(&md))
                {
                    out.block(md.trim(), Kind::Text, source.clone(), None)?;
                }
                read = true;
            } else {
                unread.push(page);
            }
            rendered = true;
        }
        if !read && !empty {
            let regions = pdf
                .extract_paths(i)
                .map(|paths| ruled::regions(&paths, &spans, out.limits.max_cells))
                .unwrap_or_default();
            if regions.is_empty() {
                page_text(
                    out,
                    &spans,
                    &md,
                    (page, height),
                    session,
                    &mut seen,
                    &mut boxes,
                )?;
            } else {
                ruled_page(out, &spans, regions, page, height, &mut boxes)?;
            }
        } else if empty && !whole {
            out.warn(format!(
                "Page {page} has no text layer. OCR may be required."
            ));
        }
        if !rendered {
            for pic in pictures {
                if !session.options.extract_images
                    && (pic.width < 48 || pic.height < 20 || coverage >= 0.8)
                {
                    continue;
                }
                media::check_pixels(out, pic.width, pic.height)?;
                match pic.decode().and_then(|p| p.to_png_bytes()) {
                    Ok(bytes) => media::embedded(out, session, source.clone(), &bytes)?,
                    Err(_) => {
                        session.incomplete = true;
                        out.warn(format!("Page {page} image decode failed"));
                    }
                }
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
    out.field("page_routes", routes);
    out.field("block_boxes", Value::Object(boxes));
    if !unread.is_empty() {
        out.field("unread_pages", unread);
    }
    Ok(())
}
