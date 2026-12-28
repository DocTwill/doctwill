//! A bounded static subset. Refuse active content and resource graphs
//! before usvg constructs a tree or attempts to resolve any reference.
use super::{
    Page,
    vector::{FONTS, canvas, finish},
};
use doctwill_core::{Error, Limits, Result, invalid};
use resvg::usvg::{self, Node};
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

fn smallest(group: &usvg::Group) -> f32 {
    let mut min = f32::INFINITY;
    for node in group.children() {
        match node {
            Node::Group(g) => min = min.min(smallest(g)),
            Node::Text(t) => {
                let matrix = t.abs_transform();
                let height = matrix.sy.hypot(matrix.kx);
                for span in t
                    .chunks()
                    .iter()
                    .flat_map(|c| c.spans())
                    .filter(|s| s.is_visible())
                {
                    min = min.min(height * span.font_size().get());
                }
            }
            _ => (),
        }
    }
    min
}

fn unsupported(reason: &str) -> Error {
    Error::Unsupported(format!("SVG not rendered: {reason}"))
}

/// Bound XML parsing itself before any DOM, attribute index or CSS work.
fn xml_bounds(text: &str, limits: &Limits) -> Result<()> {
    use quick_xml::{Reader, events::Event};
    let mut parser = Reader::from_str(text);
    let mut depth = 0usize;
    let mut count = 0usize;
    loop {
        let event = parser.read_event().map_err(invalid)?;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                count += 1;
                if count > limits.max_blocks.min(32768) {
                    return Err(unsupported("element budget exceeded"));
                }
                if e.attributes().with_checks(false).take(129).count() > 128 {
                    return Err(unsupported("too many attributes on one element"));
                }
                depth += usize::from(matches!(event, Event::Start(_)));
                if depth > 64 {
                    return Err(unsupported("nesting exceeds 64 levels"));
                }
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::DocType(d) if d.as_ref().contains('[') => {
                return Err(unsupported("DTD subsets and entities are disabled"));
            }
            Event::Eof => return Ok(()),
            _ => (),
        }
    }
}

fn validate(xml: &roxmltree::Document<'_>, limits: &Limits) -> Result<bool> {
    let root = xml.root_element();
    let mut ids = HashMap::new();
    let mut gradients = HashSet::new();
    for node in xml.descendants().filter(|n| n.is_element()) {
        let kind = node.tag_name().name();
        match kind {
            "svg" if node == root => (),
            "g" | "defs" | "use" | "path" | "circle" | "rect" | "ellipse" | "line" | "polyline"
            | "polygon" | "text" | "tspan" | "title" | "desc" | "metadata" | "stop"
            | "linearGradient" | "radialGradient" | "a" => (),
            _ => {
                return Err(unsupported(&format!(
                    "unsupported element {}",
                    kind.chars().take(48).collect::<String>()
                )));
            }
        }
        if let Some(id) = node.attribute("id") {
            if ids.insert(id, node).is_some() {
                return Err(unsupported("duplicate element identifier"));
            }
            if matches!(kind, "linearGradient" | "radialGradient") {
                gradients.insert(id);
            }
        }
    }
    let mut nodes = limits.max_blocks;
    let mut expanded = 16384usize;
    let mut path_bytes = 512usize << 10;
    let mut attrs = 4usize << 20;
    let mut glyphs = 8192usize;
    let mut stops = 128usize;
    let mut has_text = false;
    let mut runs = 1024usize;
    let mut work = vec![(root, 0)];
    while let Some((node, depth)) = work.pop() {
        expanded = expanded
            .checked_sub(1)
            .ok_or_else(|| unsupported("expanded element budget exceeded"))?;
        nodes = nodes
            .checked_sub(1)
            .ok_or(Error::Limit("max_blocks", limits.max_blocks))?;
        if depth > 64 {
            return Err(unsupported("recursive or deeply nested use"));
        }
        let kind = node.tag_name().name();
        if kind == "stop" {
            stops = stops
                .checked_sub(1)
                .ok_or_else(|| unsupported("gradient stop budget exceeded"))?;
        }
        if matches!(kind, "text" | "tspan") {
            has_text = true;
            runs = runs
                .checked_sub(1)
                .ok_or_else(|| unsupported("too many text spans"))?;
        }
        let mut target = None;
        for a in node.attributes() {
            let value = a.value().trim();
            attrs = attrs
                .checked_sub(value.len())
                .ok_or_else(|| unsupported("attribute budget exceeded"))?;
            match a.name() {
                "href" if kind == "use" => {
                    let item = value
                        .strip_prefix('#')
                        .and_then(|name| ids.get(name))
                        .ok_or_else(|| unsupported("unresolved use reference"))?;
                    if target.replace(*item).is_some() {
                        return Err(unsupported("ambiguous use reference"));
                    }
                }
                "href" if kind == "a" => (),
                "href" => return Err(unsupported("only local use references are allowed")),
                "font-family" if value.len() > 512 || value.matches(',').count() > 16 => {
                    return Err(unsupported("font family list too long"));
                }
                "d" | "points" => {
                    path_bytes = path_bytes
                        .checked_sub(value.len())
                        .ok_or_else(|| unsupported("path data budget exceeded"))?
                }
                "filter" | "clip-path" | "mask" | "marker" | "marker-start" | "marker-mid"
                | "marker-end" | "stroke-dasharray"
                    if value != "none" =>
                {
                    return Err(unsupported(
                        "effects, clipping and dash arrays are disabled",
                    ));
                }
                "style" => {
                    if value.len() > 4096 || value.contains(['{', '}', '@', '\\']) {
                        return Err(unsupported("unsupported style"));
                    }
                    if value.matches(',').count() > 32 {
                        return Err(unsupported("style list too long"));
                    }
                    for item in value.split(';').filter(|s| !s.trim().is_empty()) {
                        let (name, val) = item
                            .split_once(':')
                            .ok_or_else(|| unsupported("invalid inline style"))?;
                        match name.trim() {
                            "fill" | "stroke" | "color" | "opacity" | "fill-opacity"
                            | "stroke-opacity" | "stroke-width" | "fill-rule"
                            | "stroke-linecap" | "stroke-linejoin" | "font-family"
                            | "font-size" | "font-style" | "font-weight" | "text-anchor"
                            | "display" | "visibility" | "stop-color" | "stop-opacity"
                                if !val.contains("url(") => {}
                            _ => return Err(unsupported("unsupported inline style")),
                        }
                    }
                }
                "fill" | "stroke" if value.contains("url") => {
                    let id = value
                        .strip_prefix("url(#")
                        .and_then(|v| v.strip_suffix(')'))
                        .ok_or_else(|| unsupported("external paint"))?;
                    if !gradients.contains(id) {
                        return Err(unsupported("unresolved gradient"));
                    }
                }
                _ if a.name().starts_with("on") => return Err(unsupported("active content")),
                _ => (),
            }
        }
        if kind == "use" {
            let item = target.ok_or_else(|| unsupported("missing use reference"))?;
            if work.len() >= nodes {
                return Err(Error::Limit("max_blocks", limits.max_blocks));
            }
            work.push((item, depth + 1));
        }
        for child in node.children() {
            if child.is_element() {
                if work.len() >= nodes {
                    return Err(Error::Limit("max_blocks", limits.max_blocks));
                }
                work.push((child, depth + 1));
            } else if child.is_text() && matches!(kind, "text" | "tspan") {
                glyphs = glyphs
                    .checked_sub(child.text().unwrap_or_default().chars().count())
                    .ok_or_else(|| unsupported("text budget exceeded"))?;
            }
        }
    }
    Ok(has_text)
}

fn paint_cost(paint: &usvg::Paint) -> Result<u64> {
    match paint {
        usvg::Paint::Color(_) => Ok(1),
        usvg::Paint::LinearGradient(g) => Ok(1 + g.stops().len() as u64),
        usvg::Paint::RadialGradient(g) => Ok(1 + g.stops().len() as u64),
        usvg::Paint::Pattern(_) => Err(unsupported("pattern")),
    }
}

fn account(
    group: &usvg::Group,
    scale: f32,
    canvas: (u32, u32),
    work: &mut u64,
    depth: usize,
) -> Result<()> {
    if depth > 64 {
        return Err(unsupported("deep SVG tree"));
    }
    for node in group.children() {
        let b = node.abs_stroke_bounding_box();
        let area = (b.width() * scale + 1.) * (b.height() * scale + 1.);
        let mut amount = 1024;
        match node {
            Node::Group(g) => {
                if g.should_isolate() {
                    amount = (area as u64).saturating_mul(2);
                }
                account(g, scale, canvas, work, depth + 1)?;
            }
            Node::Text(t) => account(t.flattened(), scale, canvas, work, depth + 1)?,
            Node::Path(p) => {
                let segments = p.data().len() as u64;
                if segments > 32768 {
                    return Err(unsupported("path segment limit exceeded"));
                }
                let mut factor = 0;
                let t = p.abs_transform().post_scale(scale, scale);
                // A collapsed transform maps every point to one pixel
                // coordinate. There is no area or edge to scan.
                if t.sx == 0. && t.sy == 0. && t.kx == 0. && t.ky == 0. {
                    continue;
                }
                let mut complexity = super::vector::edge_cost(p.data(), t, canvas);
                if let Some(fill) = p.fill() {
                    factor += paint_cost(fill.paint())?;
                }
                if let Some(stroke) = p.stroke() {
                    if stroke.dasharray().is_some() {
                        return Err(unsupported("stroke dash array"));
                    }
                    factor += paint_cost(stroke.paint())?;
                    let style = stroke.to_tiny_skia();
                    let resolution = tiny_skia::PathStroker::compute_resolution_scale(&t);
                    complexity = complexity.saturating_add(super::vector::pen_cost(
                        p.data(),
                        style.width * resolution,
                    ));
                    if style.width * resolution <= 1. {
                        // A subpixel stroke blends each traversed pixel,
                        // even when the bounding box is just one row.
                        let length = super::vector::length(p.data(), t).ceil() as u64;
                        complexity = complexity.saturating_add(length.saturating_mul(8));
                    }
                    if complexity > *work {
                        return Err(unsupported("drawing work budget exceeded"));
                    }
                    if style.width * resolution > 1.
                        && let Some(outline) = p.data().stroke(&style, resolution)
                    {
                        complexity = complexity
                            .saturating_add(super::vector::edge_cost(&outline, t, canvas));
                    }
                }
                amount = (area as u64)
                    .saturating_mul(factor)
                    .saturating_add(complexity)
                    .saturating_add(256)
                    .saturating_mul(super::vector::tiles(canvas.0, canvas.1));
            }
            Node::Image(_) => return Err(unsupported("embedded image")),
        }
        *work = work
            .checked_sub(amount)
            .ok_or_else(|| unsupported("drawing work budget exceeded"))?;
    }
    Ok(())
}

/// Limit visits to the local catalogue across the entire drawing. A
/// missing glyph must not reopen every installed font for every span.
#[derive(Default)]
struct Fallback {
    useful: Vec<fontdb::ID>,
    probes: usize,
}
impl Fallback {
    fn select(
        &mut self,
        ch: char,
        used: &[fontdb::ID],
        db: &fontdb::Database,
    ) -> Option<fontdb::ID> {
        let covers = |id| {
            !used.contains(&id)
                && db
                    .with_face_data(id, |bytes, index| {
                        ttf_parser::Face::parse(bytes, index)
                            .is_ok_and(|face| face.glyph_index(ch).is_some())
                    })
                    .unwrap_or(false)
        };
        if self.probes >= 512 {
            return None;
        }
        for &id in &self.useful {
            self.probes += 1;
            if covers(id) {
                return Some(id);
            }
        }
        let preferred = [
            "Noto Sans CJK TC",
            "Noto Sans CJK SC",
            "Microsoft JhengHei",
            "PingFang TC",
            "WenQuanYi Zen Hei",
            "DejaVu Sans",
        ];
        let candidates = preferred
            .iter()
            .filter_map(|name| {
                db.query(&fontdb::Query {
                    families: &[fontdb::Family::Name(name)],
                    ..Default::default()
                })
            })
            .chain(db.faces().map(|f| f.id));
        for id in candidates {
            if self.probes >= 512 {
                break;
            }
            self.probes += 1;
            if covers(id) {
                if self.useful.len() < 8 {
                    self.useful.push(id);
                }
                return Some(id);
            }
        }
        None
    }
}

fn parse(bytes: &[u8], limits: &Limits) -> Result<(usvg::Tree, bool)> {
    // The fonts of the machine decide how a drawing looks and how large it is, and a browser gives none.
    if cfg!(target_family = "wasm") {
        return Err(unsupported("this build paints no drawings"));
    }
    let codec = encoding_rs::Encoding::for_bom(bytes)
        .map(|(e, _)| e)
        .or_else(|| crate::markup::declared(bytes))
        .unwrap_or(encoding_rs::UTF_8);
    let (text, _, errors) = codec.decode(bytes);
    if errors {
        return Err(unsupported("invalid character encoding"));
    }
    xml_bounds(&text, limits)?;
    let opts = roxmltree::ParsingOptions {
        allow_dtd: true,
        nodes_limit: limits.max_blocks.min(65536) as u32,
        ..Default::default()
    };
    let xml = roxmltree::Document::parse_with_options(&text, opts).map_err(invalid)?;
    let has_text = validate(&xml, limits)?;
    let missing = AtomicBool::new(false);
    let image_href_resolver = usvg::ImageHrefResolver {
        resolve_string: Box::new(|_, _| None),
        resolve_data: Box::new(|_, _, _| None),
    };
    let select = usvg::FontResolver::default_font_selector();
    let fallback = Mutex::new(Fallback::default());
    let font_resolver = usvg::FontResolver {
        select_font: Box::new(|request, db| {
            if let Some(usvg::FontFamily::Named(name)) = request.families().first()
                && let Some(substitute) = super::vector::equivalent(name)
                && let Some(id) = db.query(&fontdb::Query {
                    families: &[fontdb::Family::Name(name), fontdb::Family::Name(substitute)],
                    weight: fontdb::Weight(request.weight()),
                    style: match request.style() {
                        usvg::FontStyle::Italic => fontdb::Style::Italic,
                        usvg::FontStyle::Oblique => fontdb::Style::Oblique,
                        _ => fontdb::Style::Normal,
                    },
                    ..Default::default()
                })
            {
                return Some(id);
            }
            let chosen = select(request, db);
            if chosen.is_none()
                || matches!(request.families().first(),Some(usvg::FontFamily::Named(name))
                if !db.faces().any(|face|face.families.iter().any(|(n,_)|n.eq_ignore_ascii_case(name))))
            {
                missing.store(true, Ordering::Relaxed);
            }
            chosen
        }),
        select_fallback: Box::new(|ch, used, db| {
            let chosen = fallback.lock().ok()?.select(ch, used, db);
            if chosen.is_none() {
                missing.store(true, Ordering::Relaxed);
            }
            chosen
        }),
    };
    let fontdb = if has_text {
        Arc::clone(&FONTS)
    } else {
        Arc::default()
    };
    let opt = usvg::Options {
        image_href_resolver,
        font_resolver,
        fontdb,
        font_family: if has_text {
            FONTS.family_name(&fontdb::Family::Serif).to_string()
        } else {
            String::new()
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_xmltree(&xml, &opt).map_err(invalid)?;

    Ok((tree, missing.load(Ordering::Relaxed)))
}

/// Take complete runs with visible ink on a clear ground. A crossing shape, even a
/// background, can make a label unreadable. Leave such labels to the image reader.
pub(super) fn words(
    bytes: &[u8],
    limits: &Limits,
    stand: super::Stand<'_>,
) -> Result<super::Words> {
    if stand.crop.is_some() || !stand.covers.is_empty() || stand.dark {
        return Err(unsupported("uncertain picture bounds or background"));
    }
    let (tree, _) = parse(bytes, limits)?;
    let mut words = super::Words::default();
    let mut stack = vec![tree.root()];
    let mut nodes = Vec::new();
    while let Some(group) = stack.pop() {
        if group.opacity().get() < 1. || group.clip_path().is_some() || group.mask().is_some() {
            return Err(unsupported("uncertain group visibility"));
        }
        for node in group.children() {
            if let Node::Group(group) = node {
                stack.push(group);
            } else {
                nodes.push(node);
            }
        }
    }
    if nodes.len() > 1024 {
        return Err(unsupported("too many drawing elements"));
    }
    for node in &nodes {
        let Node::Text(t) = node else { continue };
        let area = t.abs_bounding_box();
        let visible = area.left() >= 0.
            && area.top() >= 0.
            && area.right() <= tree.size().width()
            && area.bottom() <= tree.size().height()
            && area.height() >= 3.
            && area.width() >= 1.
            && !nodes.iter().any(|other| {
                !std::ptr::eq(*node, *other)
                    && area.intersect(&other.abs_stroke_bounding_box()).is_some()
            });
        let [chunk] = t.chunks() else {
            words.hidden += 1;
            continue;
        };
        let [span] = chunk.spans() else {
            words.hidden += 1;
            continue;
        };
        let ink = span.fill().is_some_and(|f| {
            f.opacity().get() >= 0.8
                && matches!(f.paint(), usvg::Paint::Color(c) if c.red.max(c.green).max(c.blue)<190)
        });
        if visible
            && ink
            && span.is_visible()
            && span.stroke().is_none()
            && span.start() == 0
            && span.end() == chunk.text().len()
        {
            words.lines.push(chunk.text().to_owned());
        } else {
            words.hidden += 1;
        }
    }
    Ok(words)
}

pub(super) fn render(bytes: &[u8], limits: &Limits, dpi: Option<u32>) -> Result<Page> {
    let (tree, missing) = parse(bytes, limits)?;
    let mut warnings = Vec::new();
    if missing {
        warnings.push("SVG font or glyph unavailable on this machine. Text may be missing or use a substitute.".to_string());
    }
    let size = tree.size();
    let (mut map, transform) = canvas(
        size.width(),
        size.height(),
        smallest(tree.root()),
        dpi,
        limits,
    )?;
    let (sx, sy) = transform.get_scale();
    let mut work = super::vector::budget(limits);
    account(
        tree.root(),
        sx.max(sy),
        (map.width(), map.height()),
        &mut work,
        0,
    )?;
    resvg::render(&tree, transform, &mut map.as_mut());
    finish(map, warnings)
}
