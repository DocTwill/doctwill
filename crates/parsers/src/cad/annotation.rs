//! What a person reads on the drawing: decoded annotation codes, the text a
//! dimension shows, the name of an inserted dynamic block, and the files a
//! drawing refers to. Geometry stays in the parent module.
use super::{Frame, handle, xyz};
use acadrust::{
    BlockRecord, CadDocument, Entity, EntityType, Handle,
    entities::{
        AttributeEntity, CheckedProxyGraphicRecord as Record, CheckedProxyGraphics, Dimension,
        ExtendedEntity, ExtendedEntityData as Extended, Insert, MultiLeader,
        ProxyGraphicCommand as Command, Viewport,
        mtext_format::{StackingData, StackingType, parse_mtext},
    },
    objects::{BlockEvalValue, DynamicBlockData, ObjectType},
};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
};

// A dimension's own block holds a handful of lines, arrows and one or two
// texts. A larger block is not a dimension picture.
const DIMENSION_PARTS: usize = 256;
// Placements of one block share its dictionaries and proxy pictures, which are
// read again for each. This bounds the entries, nodes and bytes visited.
const WORK: usize = 200_000_000;

/// Symbols of the GD&T fonts and the characteristic a control frame opens with.
/// Letters a-u follow the ObjectARX reference for AcDbFcf::setText, v-x are the
/// counterbore, countersink and depth signs of hole notes.
const SYMBOLS: [(char, &str, &str); 22] = [
    ('a', "∠", "angularity"),
    ('b', "⟂", "perpendicularity"),
    ('c', "⏥", "flatness"),
    ('d', "⌓", "profile of a surface"),
    ('e', "○", "circularity"),
    ('f', "∥", "parallelism"),
    ('g', "⌭", "cylindricity"),
    ('h', "↗", "circular runout"),
    ('i', "⌯", "symmetry"),
    ('j', "⌖", "position"),
    ('k', "⌒", "profile of a line"),
    ('l', "Ⓛ", ""),
    ('m', "Ⓜ", ""),
    ('n', "⌀", ""),
    ('p', "Ⓟ", ""),
    ('r', "◎", "concentricity"),
    ('s', "Ⓢ", ""),
    ('t', "⌰", "total runout"),
    ('u', "⏤", "straightness"),
    ('v', "⌴", ""),
    ('w', "⌵", ""),
    ('x', "↧", ""),
];

/// In these fonts a letter selects a drawing symbol, so the font proves that an
/// `n` is a diameter sign and not a letter.
fn symbol_font(name: &str) -> bool {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = file.split('.').next().unwrap_or(file).trim();
    ["gdt", "gdt_iv25", "gdt_iv50", "aigdt", "amgdt"]
        .iter()
        .any(|font| stem.eq_ignore_ascii_case(font))
}

fn symbols(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match SYMBOLS.iter().find(|(letter, ..)| *letter == ch) {
            Some((_, sign, _)) => out.push_str(sign),
            None => out.push(ch),
        }
    }
    out
}

/// AutoCAD writes non-codepage characters in TEXT, ATTRIB, and ATTDEF as `\U+XXXX`
/// while leaving ordinary backslashes (such as `P:\Projects\Plan.dwg`) literal.
fn unicode_escapes(raw: &str) -> std::borrow::Cow<'_, str> {
    if !raw.contains("\\U+") && !raw.contains("\\u+") {
        return std::borrow::Cow::Borrowed(raw);
    }
    let bytes = raw.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    let mut copy_from = 0;
    while i + 7 <= bytes.len() {
        if bytes[i] == b'\\'
            && matches!(bytes[i + 1], b'U' | b'u')
            && bytes[i + 2] == b'+'
            && let Some(hex) = raw.get(i + 3..i + 7)
            && hex.bytes().all(|b| b.is_ascii_hexdigit())
            && let Ok(code) = u32::from_str_radix(hex, 16)
            && let Some(ch) = char::from_u32(code)
            && !ch.is_control()
        {
            if out.is_empty() {
                out.reserve(raw.len());
            }
            out.push_str(&raw[copy_from..i]);
            out.push(ch);
            i += 7;
            copy_from = i;
            continue;
        }
        i += 1;
    }
    if copy_from == 0 {
        return std::borrow::Cow::Borrowed(raw);
    }
    out.push_str(&raw[copy_from..]);
    std::borrow::Cow::Owned(out)
}

/// TEXT and single-line attributes know %% codes and `\U+XXXX` Unicode escapes.
/// Any other backslash stays literal, as in the path of a plot stamp. Codes 127
/// to 129 are the positions of the three signs in the fonts of early releases.
fn line(raw: &str, symbol_style: bool) -> String {
    let decoded = unicode_escapes(raw);
    let mut out = String::with_capacity(decoded.len());
    let put = |out: &mut String, text: &str| {
        if symbol_style {
            out.push_str(&symbols(text));
        } else {
            out.push_str(text);
        }
    };
    let mut rest = decoded.as_ref();
    while let Some(at) = rest.find("%%") {
        put(&mut out, &rest[..at]);
        rest = &rest[at + 2..];
        let digits = rest.bytes().take(3).take_while(u8::is_ascii_digit);
        let digits = digits.count();
        let (sign, used) = match rest.as_bytes() {
            [b'c' | b'C', ..] => ("⌀", 1),
            [b'd' | b'D', ..] => ("°", 1),
            [b'p' | b'P', ..] => ("±", 1),
            // Underline, overline and strikethrough switches.
            [b'u' | b'U' | b'o' | b'O' | b'k' | b'K', ..] => ("", 1),
            [b'%', b'%', ..] => ("%", 2),
            [b'%', ..] => ("%", 1),
            [b'1', b'2', b'7', ..] => ("°", 3),
            [b'1', b'2', b'8', ..] => ("±", 3),
            [b'1', b'2', b'9', ..] => ("⌀", 3),
            // A position in the font, up to 255. One that holds no sign stays
            // as stored, because its digits can be a value.
            _ => match rest[..digits].parse::<u8>().map(char::from) {
                Ok(sign) if !sign.is_control() => {
                    out.push(sign);
                    ("", digits)
                }
                _ => ("%%", 0),
            },
        };
        out.push_str(sign);
        rest = &rest[used..];
    }
    put(&mut out, rest);
    out
}

/// A fraction or tolerance written above and below a line. Directly after a
/// digit it is a mixed number such as 3 3/4, never more digits of the same one.
fn stacked(out: &mut String, stack: &StackingData) {
    let (top, bottom) = (stack.numerator.trim(), stack.denominator.trim());
    let bar = match stack.stacking_type {
        StackingType::Horizontal | StackingType::Diagonal => "/",
        StackingType::Limit | StackingType::Decimal => " ",
    };
    if out.ends_with(|ch: char| ch.is_ascii_digit()) {
        // One side alone is a raised or lowered text, for example 10 to the 6th.
        out.push(if bottom.is_empty() { '^' } else { ' ' });
    }
    out.push_str(top);
    if !top.is_empty() && !bottom.is_empty() {
        out.push_str(bar);
    }
    out.push_str(bottom);
}

/// MTEXT, with its stacked fractions and fonts. Keep the diameter sign distinct
/// from the letter O with stroke.
fn paragraphs(raw: &str, symbol_style: bool) -> String {
    let raw = raw.replace("%%c", "⌀").replace("%%C", "⌀");
    let mut out = String::new();
    for (index, paragraph) in parse_mtext(&raw, false).paragraphs.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        for span in &paragraph.spans {
            let font = span.properties.font.as_ref();
            if let Some(stack) = &span.stacking {
                stacked(&mut out, stack);
            } else if font.map_or(symbol_style, |font| symbol_font(&font.name)) {
                out.push_str(&symbols(&span.text));
            } else {
                out.push_str(&span.text);
            }
        }
    }
    out.trim().to_owned()
}

/// Plain text of an MTEXT, leader, table cell or multi-line attribute.
pub(super) fn formatted(raw: &str) -> String {
    paragraphs(raw, false)
}

/// Feature control frame: one line per row, cells in drawing order.
fn tolerance(raw: &str) -> String {
    let mut rows = Vec::new();
    for row in raw.lines().flat_map(|line| line.split("^J")) {
        let mut cells: Vec<_> = row.split("%%v").map(formatted).collect();
        while cells.last().is_some_and(String::is_empty) {
            cells.pop();
        }
        if cells.is_empty() {
            continue;
        }
        let name = SYMBOLS
            .iter()
            .find(|(_, sign, name)| !name.is_empty() && cells[0] == *sign)
            .map(|(_, _, name)| *name);
        let frame = cells.join(" | ");
        rows.push(match name {
            Some(name) => format!("{name} {frame}"),
            None => frame,
        });
    }
    if rows.is_empty() {
        return String::new();
    }
    format!("Tolerance {}", rows.join("\n"))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn ratio(scale: f64) -> String {
    let short = |v: f64| (v * 1e4).round() / 1e4;
    if scale < 1. {
        format!("1:{}", short(1. / scale))
    } else {
        format!("{}:1", short(scale))
    }
}

fn parameter(value: &BlockEvalValue) -> Option<Value> {
    match value {
        BlockEvalValue::Real(v) => Some(json!(v)),
        BlockEvalValue::Text(v) if !v.trim().is_empty() => Some(json!(v)),
        BlockEvalValue::Long(v) => Some(json!(v)),
        BlockEvalValue::Short(v) => Some(json!(v)),
        _ => None,
    }
}

/// The block a person inserted, behind the anonymous copy AutoCAD stores.
pub(super) struct Dynamic<'a> {
    pub block: &'a BlockRecord,
    pub parameters: Vec<(String, Value)>,
}

impl Dynamic<'_> {
    pub fn json(&self) -> Value {
        json!({"block":self.block.name,"handle":handle(self.block.handle),
            "parameters":self.parameters.iter().map(|(name, value)| json!({"name":name,"value":value})).collect::<Vec<_>>()})
    }
}

/// What a dimension measures: its type and, for a linear one drawn in the
/// plan, the direction of its dimension line. A dimension whose points
/// coincide measures nothing; its type is then only a default of the file.
pub(super) fn measures(t: &Dimension) -> Option<String> {
    let value = t.measurement();
    if !value.is_finite() || value == 0. {
        return None;
    }
    Some(match t {
        Dimension::Linear(d) => {
            let n = d.base.normal;
            let plan = n.x.abs() < 1e-9 && n.y.abs() < 1e-9 && n.z != 0.;
            let a = d.rotation.to_degrees().rem_euclid(180.);
            if !plan || !a.is_finite() {
                "distance".into()
            } else if a.min(180. - a) < 1e-6 {
                "horizontal distance".into()
            } else if (a - 90.).abs() < 1e-6 {
                "vertical distance".into()
            } else if n.z > 0. {
                format!("distance at {}°", super::record::num(a))
            } else {
                "distance".into()
            }
        }
        Dimension::Aligned(_) => "aligned distance".into(),
        Dimension::Radius(_) | Dimension::LargeRadial(_) => "radius".into(),
        Dimension::Diameter(_) => "diameter".into(),
        Dimension::Angular2Ln(_) | Dimension::Angular3Pt(_) => "angle in degrees".into(),
        Dimension::Ordinate(d) if d.is_ordinate_type_x => "X ordinate".into(),
        Dimension::Ordinate(_) => "Y ordinate".into(),
        Dimension::Arc(_) => "arc length".into(),
    })
}

/// Lookups shared by every placement of one drawing.
pub(super) struct Notes<'a> {
    doc: &'a CadDocument,
    blocks: HashMap<Handle, &'a BlockRecord>,
    // Evaluation nodes of each dynamic definition.
    nodes: HashMap<Handle, usize>,
    // Text in the picture of each dimension, read once.
    pictures: RefCell<HashMap<Handle, String>>,
    work: Cell<usize>,
    pub truncated: Cell<bool>,
}

impl<'a> Notes<'a> {
    pub fn new(doc: &'a CadDocument) -> Self {
        let blocks = doc.block_records.iter().map(|b| (b.handle, b)).collect();
        let mut nodes = HashMap::new();
        for object in doc.objects.values() {
            // Graph → extension dictionary → block record.
            if let ObjectType::DynamicBlock(graph) = object
                && let DynamicBlockData::EvaluationGraph(data) = &graph.data
                && let Some(ObjectType::Dictionary(owner)) = doc.objects.get(&graph.owner)
            {
                nodes.insert(owner.owner, data.nodes.len());
            }
        }
        Self {
            doc,
            blocks,
            nodes,
            pictures: RefCell::default(),
            work: Cell::new(WORK),
            truncated: Cell::default(),
        }
    }

    fn spend(&self, cost: usize) -> Option<()> {
        match self.work.get().checked_sub(cost) {
            Some(left) => self.work.set(left),
            None => self.truncated.set(true),
        }
        (!self.truncated.get()).then_some(())
    }

    fn entry(&self, dictionary: Handle, name: &str) -> Option<Handle> {
        let ObjectType::Dictionary(dictionary) = self.doc.objects.get(&dictionary)? else {
            return None;
        };
        self.spend(dictionary.entries.len())?;
        let mut entries = dictionary.entries.iter();
        entries
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, id)| *id)
    }

    fn style(&self, name: &str) -> bool {
        self.doc
            .text_styles
            .get(name)
            .is_some_and(|s| symbol_font(&s.font_file) || symbol_font(&s.true_type_font))
    }

    pub fn text(&self, raw: &str, style: &str) -> String {
        line(raw, self.style(style))
    }

    pub fn paragraph(&self, raw: &str, style: &str) -> String {
        paragraphs(raw, self.style(style))
    }

    pub fn attribute(&self, a: &AttributeEntity) -> String {
        if a.is_multiline {
            self.paragraph(a.get_value(), &a.text_style)
        } else {
            self.text(a.get_value(), &a.text_style)
        }
    }

    pub fn dynamic(&self, insert: &Insert) -> Option<Dynamic<'a>> {
        // Only an evaluated copy has an anonymous *U name of its own.
        if !insert.block_name.starts_with("*U") {
            return None;
        }
        let dictionary = insert.common.xdictionary_handle?;
        let representation = self.entry(dictionary, "AcDbBlockRepresentation")?;
        let data = self.entry(representation, "AcDbRepData")?;
        let id = *self.doc.block_representations.get(&data)?;
        let block = *self.blocks.get(&id)?;
        if block.name.starts_with('*') {
            return None;
        }
        let parameters = self.parameters(id, insert, representation);
        Some(Dynamic {
            block,
            parameters: parameters.unwrap_or_default(),
        })
    }

    /// The properties AutoCAD lists for one placement. Its cache holds what a
    /// person changed, and the rest keeps the default of the definition.
    fn parameters(
        &self,
        id: Handle,
        insert: &Insert,
        representation: Handle,
    ) -> Option<Vec<(String, Value)>> {
        let nodes = *self.nodes.get(&id)?;
        let cache = self.entry(representation, "AppDataCache")?;
        let cache = self.entry(cache, "ACAD_ENHANCEDBLOCKDATA")?;
        let ObjectType::Dictionary(saved) = self.doc.objects.get(&cache)? else {
            return None;
        };
        self.spend(nodes.saturating_mul(nodes.saturating_add(saved.entries.len())))?;
        if self.doc.dwg_source_version.is_none() {
            // The decoder walks every object of a DXF to find the definition.
            self.spend(self.doc.objects.len())?;
        }
        let values = self
            .doc
            .dynamic_block_properties(id, Some(insert.common.handle))
            .ok()?;
        let shown = values
            .into_iter()
            .filter(|v| v.show && v.visible && !v.name.trim().is_empty());
        Some(
            shown
                .filter_map(|v| Some((v.name, parameter(&v.value)?)))
                .collect(),
        )
    }

    /// One line of text that an entity writes on the drawing.
    fn written(&self, e: &EntityType) -> Option<String> {
        let text = match e {
            EntityType::MText(t) => self.paragraph(&t.value, &t.style),
            EntityType::Text(t) => self.text(&t.value, &t.style),
            _ => return None,
        };
        Some(one_line(&text)).filter(|text| !text.is_empty())
    }

    /// The measured value as the drawing shows it, from the picture AutoCAD
    /// keeps for the dimension. It carries the style's units and precision.
    fn displayed(&self, block: &str) -> Option<String> {
        let picture = self.doc.block_records.get(block)?;
        if !picture.name.starts_with("*D") || picture.entity_handles.len() > DIMENSION_PARTS {
            return None;
        }
        let mut pictures = self.pictures.borrow_mut();
        let text = pictures.entry(picture.handle).or_insert_with(|| {
            let parts = picture.entity_handles.iter();
            let parts = parts.filter_map(|&id| self.written(self.doc.get_entity(id)?));
            parts.collect::<Vec<_>>().join(" ")
        });
        Some(text.clone()).filter(|text| !text.is_empty())
    }

    pub fn dimension(&self, t: &Dimension, frame: Frame) -> (String, Value) {
        let base = t.base();
        let value = t.measurement();
        let label = base.text_override().unwrap_or("");
        // An override without <> replaces the measured value entirely.
        let own = !label.trim().is_empty() && !label.contains("<>");
        // The measured value at the six decimals of a record.
        let measured = super::record::num(value).to_string();
        let shown = if own {
            one_line(&formatted(label))
        } else {
            self.displayed(&base.block_name)
                .unwrap_or_else(|| one_line(&formatted(&label.replace("<>", &measured))))
        };
        let display = if shown.is_empty() || shown == value.to_string() || shown == measured {
            format!("Dimension {measured}")
        } else {
            format!("Dimension {shown} (measured {measured})")
        };
        (
            display,
            json!({"measurement":value,"stored":base.actual_measurement,"override":label,
            "text":(!shown.is_empty()).then_some(shown),"angular":base.is_angular(),
            "style":base.style_name,"text_position":xyz(frame.point(base.text_middle_point)),
            "measurement_space":"definition"}),
        )
    }

    fn leader(&self, t: &MultiLeader) -> String {
        let mut parts = Vec::new();
        let text = formatted(&t.context.text_string);
        if !text.is_empty() {
            parts.push(text);
        }
        let content = t.context.block_content_handle.or(t.block_content_handle);
        if let Some(block) = content.and_then(|id| self.blocks.get(&id)) {
            parts.push(format!("Block {}", block.name));
            for field in &t.block_attributes {
                let value = self.text(&field.text, "");
                if value.trim().is_empty() {
                    continue;
                }
                let definition = field
                    .attribute_definition_handle
                    .and_then(|id| self.doc.get_entity(id));
                parts.push(match definition {
                    Some(EntityType::AttributeDefinition(d)) => format!("{} = {value}", d.tag),
                    _ => value,
                });
            }
        }
        parts.join("\n")
    }

    fn viewport(&self, v: &Viewport, layout: &str, frame: Frame) -> (String, Value) {
        // Viewport 1 is the sheet itself, not a view placed on it.
        if v.id < 2 || v.status.is_off || !(v.height > 0. && v.view_height > 0.) {
            return Default::default();
        }
        let scale = v.height / v.view_height;
        (
            format!(
                "VIEWPORT {} on layout {layout} scale {}",
                v.id,
                ratio(scale)
            ),
            json!({"center":xyz(frame.point(v.center)),"width":v.width,"height":v.height,"scale":scale,
            "view_center":xyz(v.view_center),"view_target":xyz(v.view_target),"view_height":v.view_height}),
        )
    }

    /// Strings drawn by the picture that stands in for an unknown object.
    fn proxy(&self, data: &[u8]) -> String {
        if self.spend(data.len()).is_none() {
            return String::new();
        }
        // The stream opens with its own length. Padding can follow it.
        let length = data.first_chunk().map_or(0, |v| u32::from_le_bytes(*v));
        let data = data.get(..length as usize).unwrap_or(data);
        let Ok(picture) = CheckedProxyGraphics::decode_checked(data) else {
            return String::new();
        };
        let mut parts = Vec::new();
        for record in &picture.records {
            let text = match record {
                Record::UnicodeText(t) => t.text.clone(),
                Record::Command(Command::StyledUnicodeText(t)) => t.text.clone(),
                Record::Command(Command::LegacyText(t)) => {
                    // Single-byte text in the drawing's code page. Only ASCII
                    // is certain here.
                    match std::str::from_utf8(&t.text) {
                        Ok(text) if text.is_ascii() => text.trim_end_matches('\0').to_owned(),
                        _ => continue,
                    }
                }
                _ => continue,
            };
            let text = self.text(&text, "");
            if !text.trim().is_empty() {
                parts.push(text.trim().to_owned());
            }
        }
        parts.join("\n")
    }

    fn extended(&self, e: &ExtendedEntity, frame: Frame) -> (String, Value) {
        let name = e.class_name();
        let at = |p| json!({"position":xyz(frame.point(p))});
        match &e.data {
            Extended::ArcAlignedText(t) => (self.text(&t.text, &t.style_name), at(t.center)),
            Extended::RemoteText(t) => (formatted(&t.text), at(t.position)),
            Extended::GeoPositionMarker(t) => {
                let note = t.embedded_mtext.as_ref().map(|m| formatted(&m.value));
                let note = note.filter(|n| !n.is_empty()).unwrap_or(t.notes.clone());
                (format!("{name} {}", one_line(&note)), at(t.position))
            }
            Extended::SectionObject(t) => (
                format!("{name} {}", t.name),
                json!({"vertices":t.vertices.iter().map(|p| xyz(frame.point(*p))).collect::<Vec<_>>()}),
            ),
            Extended::PointCloud(t) => {
                (format!("{name} {}", t.source_files.join(", ")), Value::Null)
            }
            Extended::PointCloudEx(t) => (format!("{name} {}", t.name), Value::Null),
            Extended::Proxy(t) => {
                let mut classes = self.doc.classes.iter();
                let class = classes.find(|c| i32::from(c.class_number) == t.class_id);
                let class = match class {
                    _ if !t.dxf_subclass.is_empty() => &*t.dxf_subclass,
                    Some(class) => &*class.dxf_name,
                    None => "",
                };
                let text = self.proxy(&t.graphics.data());
                (format!("{name} {class}\n{text}"), Value::Null)
            }
            _ => (name.to_owned(), Value::Null),
        }
    }

    /// Entities whose content is a label, a name, a reference or an infinite
    /// line. Empty text means that there is nothing to read.
    pub fn other(
        &self,
        e: &EntityType,
        layout: &str,
        placed: bool,
        frame: Frame,
    ) -> (String, Value) {
        let point = |p| xyz(frame.point(p));
        match e {
            EntityType::AttributeDefinition(t) if t.is_visible() && t.is_constant() => (
                format!("{} = {}", t.tag, self.text(&t.default_value, &t.text_style)),
                json!({"position":point(t.insertion_point)}),
            ),
            // A definition that is drawn itself shows its tag. Inside a placed
            // block only the attached values are drawn.
            EntityType::AttributeDefinition(t) if t.is_visible() && !placed => (
                t.tag.clone(),
                json!({"position":point(t.insertion_point),"prompt":t.prompt,"default":t.default_value}),
            ),
            EntityType::AttributeEntity(t) if t.is_visible() => (
                format!("{} = {}", t.tag, self.attribute(t)),
                json!({"position":point(t.insertion_point)}),
            ),
            EntityType::Tolerance(t) => (
                tolerance(&t.text),
                json!({"position":point(t.insertion_point)}),
            ),
            EntityType::MultiLeader(t) => (
                self.leader(t),
                json!({"position":point(t.context.text_location)}),
            ),
            EntityType::Viewport(v) => self.viewport(v, layout, frame),
            EntityType::RasterImage(v) => {
                let file = match v.definition_handle.and_then(|id| self.doc.objects.get(&id)) {
                    Some(ObjectType::ImageDefinition(d)) if !d.file_name.is_empty() => &d.file_name,
                    _ => &v.file_path,
                };
                (
                    format!("IMAGE {file}"),
                    json!({"position":point(v.insertion_point),"file":file,
                    "width":frame.direction(v.u_vector * v.size.x).length(),
                    "height":frame.direction(v.v_vector * v.size.y).length()}),
                )
            }
            EntityType::Underlay(v) => {
                let (file, page) = match self.doc.objects.get(&v.definition_handle) {
                    Some(ObjectType::UnderlayDefinition(d)) => (&*d.file_path, &*d.page_name),
                    _ => ("", ""),
                };
                let sheet = if page.is_empty() {
                    String::new()
                } else {
                    format!(" page {page}")
                };
                (
                    format!("{} {file}{sheet}", e.entity_type()),
                    json!({"position":point(v.insertion_point),"file":file,"page":page}),
                )
            }
            EntityType::Ole2Frame(v) => (
                format!("OLE2FRAME {}", v.source_application),
                json!({"corners":[point(v.upper_left_corner),point(v.lower_right_corner)]}),
            ),
            EntityType::Shape(v) => {
                let name = if v.shape_name.is_empty() {
                    format!("number {}", v.shape_number)
                } else {
                    v.shape_name.clone()
                };
                (
                    format!("SHAPE {name}"),
                    json!({"position":point(v.insertion_point)}),
                )
            }
            EntityType::MLine(v) => {
                let vertices: Vec<_> = v.vertices.iter().map(|p| point(p.position)).collect();
                (
                    format!("MLINE {} vertices {}", v.style_name, vertices.len()),
                    json!({"vertices":vertices}),
                )
            }
            EntityType::XLine(v) => {
                let (base, direction) = (point(v.base_point), xyz(frame.direction(v.direction)));
                (
                    format!("XLINE through {base:?} direction {direction:?}"),
                    json!({"base":base,"direction":direction}),
                )
            }
            EntityType::Ray(v) => {
                let (base, direction) = (point(v.base_point), xyz(frame.direction(v.direction)));
                (
                    format!("RAY from {base:?} direction {direction:?}"),
                    json!({"base":base,"direction":direction}),
                )
            }
            EntityType::Helix(v) => (
                format!(
                    "HELIX turns {} local radius {} local height {}",
                    v.turns,
                    v.radius,
                    v.turns * v.turn_height
                ),
                json!({"axis_base":point(v.axis_base_point),"start":point(v.start_point),
                "axis":xyz(frame.direction(v.axis_vector)),"turns":v.turns,
                "local_radius":v.radius,"local_turn_height":v.turn_height}),
            ),
            EntityType::PolyfaceMesh(v) => (
                format!(
                    "POLYLINE polyface mesh vertices {} faces {}",
                    v.vertices.len(),
                    v.faces.len()
                ),
                json!({"vertices":v.vertices.iter().map(|p| point(p.location)).collect::<Vec<_>>()}),
            ),
            EntityType::PolygonMesh(v) => (
                format!(
                    "POLYLINE polygon mesh {} by {}",
                    v.m_vertex_count, v.n_vertex_count
                ),
                json!({"vertices":v.vertices.iter().map(|p| point(p.location)).collect::<Vec<_>>()}),
            ),
            EntityType::Extended(v) => self.extended(v, frame),
            EntityType::Unknown(v) => {
                let picture = v.common.graphic_data.as_deref().unwrap_or_default();
                (
                    format!("{}\n{}", v.dxf_name, self.proxy(picture)),
                    Value::Null,
                )
            }
            _ => Default::default(),
        }
    }
}

/// Why a drawing gave no text, record or placement.
pub(super) fn nothing_shown(hidden: &BTreeMap<String, usize>, incomplete: bool) -> String {
    if hidden.is_empty() {
        return if incomplete {
            "No entity could be read from the drawing.".into()
        } else {
            "The drawing is blank. No entity is placed in it.".into()
        };
    }
    let mut layers: Vec<_> = hidden.iter().take(10).map(|(layer, _)| &**layer).collect();
    if hidden.len() > layers.len() {
        layers.push("others");
    }
    format!(
        "Nothing in the drawing is visible. Entities that are invisible or on layers that are off or frozen: {} ({}).",
        hidden.values().sum::<usize>(),
        layers.join(", ")
    )
}

pub(super) fn external(block: &BlockRecord) -> bool {
    block.flags.is_xref || block.flags.is_xref_overlay
}

/// What a placement record adds to the stored values: the name a person gave
/// a dynamic block before the stored copy of its current shape, with the
/// parameters of that copy, and the drawing behind an external reference.
pub(super) fn placement(
    child: Option<&BlockRecord>,
    dynamic: Option<&Dynamic<'_>>,
) -> Vec<(String, Value)> {
    let mut out = vec![];
    if let Some(source) = dynamic {
        out.push(("dynamic_block".to_owned(), json!(source.block.name)));
        if !source.parameters.is_empty() {
            let values: serde_json::Map<String, Value> =
                source.parameters.iter().cloned().collect();
            out.push(("parameters".to_owned(), Value::Object(values)));
        }
    }
    if let Some(block) = child.filter(|b| external(b) && !b.xref_path.is_empty()) {
        out.push(("xref_path".to_owned(), json!(block.xref_path)));
    }
    out
}

/// The entity name in the file, and the decoder's finer class where it has one,
/// for example DIMENSION and DIMENSION_LINEAR.
pub(super) fn names(e: &EntityType) -> (&str, &str) {
    match e {
        EntityType::Dimension(_) => ("DIMENSION", e.entity_type()),
        EntityType::Solid(v) if v.is_trace => ("TRACE", "TRACE"),
        // A polygon of AutoCAD Map, read like a hatch but stored as its own class.
        EntityType::Hatch(v) if v.is_mpolygon => ("MPOLYGON", "MPOLYGON"),
        EntityType::Extended(v) => (v.class_name(), v.class_name()),
        EntityType::Unknown(v) if !v.dxf_name.is_empty() => (&v.dxf_name, &v.dxf_name),
        _ => (e.entity_type(), e.entity_type()),
    }
}
