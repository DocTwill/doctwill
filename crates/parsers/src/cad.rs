//! Separate definition geometry from placements. Each occurrence carries the full
//! local-to-world transform, so a shared block can appear under several parents.
mod assembly;
use acadrust::types::Matrix3;
use acadrust::{
    BlockRecord, CadDocument, DwgReadOptions, DwgReader, DxfReader, DxfReaderConfiguration, Entity,
    EntityType, Vector3 as V, entities::Insert, objects::ObjectType,
};
use assembly::{Assembly, Attribute};
use doctwill_core::{Builder, Error, Format, Kind, Merge, Result, Source, invalid};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    io::Cursor,
};

#[derive(Clone, Copy)]
struct Frame {
    axes: [V; 3],
    base: V,
}

fn xyz(p: V) -> [f64; 3] {
    [p.x, p.y, p.z]
}

impl Frame {
    fn identity() -> Self {
        Self {
            axes: [V::new(1., 0., 0.), V::new(0., 1., 0.), V::new(0., 0., 1.)],
            base: V::new(0., 0., 0.),
        }
    }
    fn direction(&self, v: V) -> V {
        self.axes[0] * v.x + self.axes[1] * v.y + self.axes[2] * v.z
    }
    fn point(&self, p: V) -> V {
        self.base + self.direction(p)
    }
    fn matrix(&self) -> [[f64; 4]; 4] {
        let [a, b, c] = self.axes;
        [
            [a.x, b.x, c.x, self.base.x],
            [a.y, b.y, c.y, self.base.y],
            [a.z, b.z, c.z, self.base.z],
            [0., 0., 0., 1.],
        ]
    }
    fn insert(&self, ins: &Insert, base: V, row: u16, column: u16) -> Self {
        let normal = if ins.normal.length() > 1e-12 {
            ins.normal.normalize()
        } else {
            V::new(0., 0., 1.)
        };
        let seed = if normal.x.abs() < 1. / 64. && normal.y.abs() < 1. / 64. {
            V::new(0., 1., 0.)
        } else {
            V::new(0., 0., 1.)
        };
        let x = seed.cross(&normal).normalize();
        let y = normal.cross(&x);
        let plane = Self {
            axes: [x, y, normal],
            base: V::new(0., 0., 0.),
        };
        let (sin, cos) = ins.rotation.sin_cos();
        let rx = x * cos + y * sin;
        let ry = y * cos - x * sin;
        // Array pitches are in the rotated plane but do not scale with the block.
        let location = plane.direction(ins.insert_point)
            + rx * (column as f64 * ins.column_spacing)
            + ry * (row as f64 * ins.row_spacing);
        let mut frame = Self {
            axes: [
                self.direction(rx * ins.x_scale()),
                self.direction(ry * ins.y_scale()),
                self.direction(normal * ins.z_scale()),
            ],
            base: self.point(location),
        };
        frame.base = frame.base - frame.direction(base);
        frame
    }
}

struct Drawing<'a> {
    doc: &'a CadDocument,
    out: &'a mut Builder,
    counts: BTreeMap<String, usize>,
    occurrences: Vec<Value>,
    assembly: Assembly,
    stack: HashSet<u64>,
    layouts: Vec<Value>,
    partial: bool,
}

fn handle(id: acadrust::Handle) -> String {
    format!("{:X}", id.value())
}

fn text_value(raw: &str) -> String {
    // Keep the diameter sign distinct from a literal Latin letter O with stroke.
    let decoded = raw.replace("%%c", "⌀").replace("%%C", "⌀");
    acadrust::entities::mtext_format::parse_mtext(&decoded, false)
        .to_plain_text()
        .trim()
        .to_owned()
}

fn description(e: &EntityType, frame: Frame) -> (String, Value) {
    use EntityType::*;
    let point = |v| xyz(frame.point(v));
    let position = |v| json!({"position":point(v)});
    match e {
        Text(t) => (
            acadrust::entities::mtext_format::parse_plain_text(&t.value).to_plain_text(),
            position(Matrix3::arbitrary_axis(t.normal) * t.insertion_point),
        ),
        MText(t) => (text_value(&t.value), position(t.insertion_point)),
        Tolerance(t) => (t.text.clone(), position(t.insertion_point)),
        MultiLeader(t) => (
            text_value(&t.context.text_string),
            position(t.context.text_location),
        ),
        AttributeDefinition(t) if t.is_constant() && t.is_visible() => (
            format!("{} = {}", t.tag, t.default_value),
            position(t.insertion_point),
        ),
        AttributeEntity(t) if t.is_visible() => (
            format!("{} = {}", t.tag, t.value),
            position(t.insertion_point),
        ),
        Dimension(t) => {
            let base = t.base();
            let value = t.measurement();
            let label = base.text_override().unwrap_or("");
            let angular = base.is_angular();
            let display = if label.trim().is_empty() || label == "<>" {
                format!("Dimension {value}")
            } else {
                format!("Dimension {label} (geometry {value})")
            };
            (
                display,
                json!({"measurement":value,"stored":base.actual_measurement,"override":label,"angular":angular,
                "style":base.style_name,"text_position":point(base.text_middle_point),"measurement_space":"definition"}),
            )
        }
        Line(line) => {
            let a = frame.point(line.start);
            let b = frame.point(line.end);
            let length = (b - a).length();
            (
                format!("LINE {:?} → {:?} length {length}", xyz(a), xyz(b)),
                json!({"start":xyz(a),"end":xyz(b),"length":length}),
            )
        }
        Point(v) => (
            format!("POINT {:?}", point(v.location)),
            position(v.location),
        ),
        Circle(v) => {
            let center = point(v.center_wcs());
            let (a, b) = v.axes_wcs();
            let a = frame.direction(a * v.radius);
            let b = frame.direction(b * v.radius);
            let scale = a.length().max(b.length());
            let round = (a.length() - b.length()).abs() <= scale * 1e-10
                && a.dot(&b).abs() <= scale * scale * 1e-10;
            let shape = if round { "circle" } else { "ellipse" };
            let radius = round.then(|| a.length());
            (
                format!(
                    "CIRCLE center {center:?} local radius {} placed as {shape}",
                    v.radius
                ),
                json!({"center":center,"local_radius":v.radius,"radius":radius,"shape":shape,"u":xyz(a),"v":xyz(b)}),
            )
        }
        Arc(v) => {
            let center = point(v.center_wcs());
            let axes = Matrix3::arbitrary_axis(v.normal);
            let u = frame.direction(axes * V::new(v.radius, 0., 0.));
            let w = frame.direction(axes * V::new(0., v.radius, 0.));
            (
                format!("ARC center {center:?} local radius {}", v.radius),
                json!({"center":center,"local_radius":v.radius,"u":xyz(u),"v":xyz(w),"start":point(v.start_point_wcs()),"end":point(v.end_point_wcs()),"start_radians":v.start_angle,"sweep_radians":v.sweep_angle()}),
            )
        }
        Ellipse(v) => {
            let minor = v.normal.normalize().cross(&v.major_axis) * v.minor_axis_ratio;
            (
                format!("ELLIPSE center {:?}", point(v.center)),
                json!({"center":point(v.center),"u":xyz(frame.direction(v.major_axis)),"v":xyz(frame.direction(minor)),"start_radians":v.start_parameter,"end_radians":v.end_parameter}),
            )
        }
        LwPolyline(v) => {
            let axes = Matrix3::arbitrary_axis(v.normal);
            let points = v
                .vertices
                .iter()
                .map(|pt| point(axes * V::new(pt.location.x, pt.location.y, v.elevation)))
                .collect::<Vec<_>>();
            let bulges = v.vertices.iter().map(|pt| pt.bulge).collect::<Vec<_>>();
            (
                format!(
                    "LWPOLYLINE vertices {} closed {}",
                    points.len(),
                    v.is_closed
                ),
                json!({"vertices":points,"local_bulges":bulges,"closed":v.is_closed}),
            )
        }
        Polyline2D(v) => {
            let axes = Matrix3::arbitrary_axis(v.normal);
            let points = v
                .vertices
                .iter()
                .map(|pt| point(axes * V::new(pt.location.x, pt.location.y, v.elevation)))
                .collect::<Vec<_>>();
            (
                format!(
                    "POLYLINE vertices {} closed {}",
                    points.len(),
                    v.is_closed()
                ),
                json!({"vertices":points,"closed":v.is_closed(),"local_bulges":v.vertices.iter().map(|pt|pt.bulge).collect::<Vec<_>>()}),
            )
        }
        Polyline(v) => (
            format!("POLYLINE vertices {}", v.vertices.len()),
            json!({"vertices":v.vertices.iter().map(|pt|point(pt.location)).collect::<Vec<_>>(),"closed":v.is_closed()}),
        ),
        Polyline3D(v) => (
            format!("POLYLINE3D vertices {}", v.vertices.len()),
            json!({"vertices":v.vertices.iter().map(|pt|point(pt.position)).collect::<Vec<_>>(),"closed":v.is_closed()}),
        ),
        Spline(v) => (
            format!(
                "SPLINE degree {} control points {}",
                v.degree,
                v.control_points.len()
            ),
            json!({"degree":v.degree,"control_points":v.control_points.iter().copied().map(point).collect::<Vec<_>>(),"fit_points":v.fit_points.iter().copied().map(point).collect::<Vec<_>>(),"knots":v.knots,"weights":v.weights}),
        ),
        Mesh(v) => (
            format!("MESH vertices {} faces {}", v.vertices.len(), v.faces.len()),
            json!({"vertices":v.vertices.iter().copied().map(point).collect::<Vec<_>>(),"faces":v.faces.iter().map(|f|&f.vertices).collect::<Vec<_>>()}),
        ),
        Face3D(v) => (
            "3DFACE".to_owned(),
            json!({"corners":[point(v.first_corner),point(v.second_corner),point(v.third_corner),point(v.fourth_corner)]}),
        ),
        Solid(v) => {
            let axes = Matrix3::arbitrary_axis(v.normal);
            (
                "SOLID".to_owned(),
                json!({"corners":[point(axes*v.first_corner),point(axes*v.second_corner),point(axes*v.third_corner),point(axes*v.fourth_corner)]}),
            )
        }
        Leader(v) => (
            format!("LEADER vertices {}", v.vertices.len()),
            json!({"vertices":v.vertices.iter().copied().map(point).collect::<Vec<_>>()}),
        ),
        Hatch(v) => (
            format!("HATCH {} boundary paths {}", v.pattern.name, v.paths.len()),
            Value::Null,
        ),
        _ => (String::new(), Value::Null),
    }
}

/// Some DXF writers attach the ENTITIES stream to an anonymous block
/// record instead of the model block. Recover only explicit group-5 handles
/// in the model-space section, never all unreferenced block definitions.
fn declared_model(bytes: &[u8]) -> Vec<acadrust::Handle> {
    let mut handles = Vec::new();
    let mut seen = HashSet::new();
    let mut lines = bytes.split(|&ch| ch == b'\n');
    let mut section = false;
    let mut entities = false;
    let mut paper = false;
    let mut attached = false;
    let mut id = None;
    while let (Some(code), Some(raw)) = (lines.next(), lines.next()) {
        let val = raw.trim_ascii();
        match code.trim_ascii() {
            b"0" => {
                if entities
                    && !paper
                    && !attached
                    && let Some(h) = id.take()
                    && seen.insert(h)
                {
                    handles.push(h);
                }
                id = None;
                paper = false;
                attached = matches!(val, b"ATTRIB" | b"SEQEND" | b"VERTEX");
                section = val == b"SECTION";
                if val == b"ENDSEC" || section {
                    entities = false;
                }
            }
            b"2" if section => {
                entities = val == b"ENTITIES";
                section = false;
            }
            b"5" if entities => {
                id = std::str::from_utf8(val)
                    .ok()
                    .and_then(|s| u64::from_str_radix(s, 16).ok())
                    .map(acadrust::Handle::new);
            }
            b"67" if val == b"1" => paper = true,
            b"410" if !val.eq_ignore_ascii_case(b"Model") => paper = true,
            _ => (),
        }
    }
    handles
}

impl Drawing<'_> {
    fn warn(&mut self, reason: String) {
        self.partial = true;
        self.out.warn(reason);
    }
    fn visit(
        &mut self,
        def: &BlockRecord,
        layout: &str,
        inherited: &str,
        parent: Option<usize>,
        frame: Frame,
    ) -> Result<()> {
        if self.stack.len() >= 64 || !self.stack.insert(def.handle.value()) {
            self.warn(format!("Recursive or excessively deep block {}", def.name));
            return Ok(());
        }
        for &id in &def.entity_handles {
            let Some(e) = self.doc.get_entity(id) else {
                self.warn(format!("Missing entity {}", handle(id)));
                continue;
            };
            if matches!(
                e,
                EntityType::Block(_) | EntityType::BlockEnd(_) | EntityType::Seqend(_)
            ) {
                continue;
            }
            let common = e.common();
            let layer = if common.layer == "0" {
                inherited
            } else {
                common.layer.as_str()
            };
            let visible =
                !common.invisible && !self.doc.layers.get(layer).is_some_and(|l| !l.is_visible());
            if let EntityType::AttributeDefinition(attr) = e
                && attr.is_constant()
            {
                self.assembly.attribute(
                    Attribute::Constant(attr),
                    layer,
                    visible && attr.is_visible(),
                    self.out.limits.max_blocks,
                );
            }
            if !visible {
                continue;
            }
            let kind = e.entity_type();
            let (rows, cols) = if let EntityType::Insert(ins) = e {
                (ins.row_count.max(1), ins.column_count.max(1))
            } else {
                (1, 1)
            };
            for r in 0..rows {
                for c in 0..cols {
                    let index = self.occurrences.len() + 1;
                    if index > self.out.limits.max_blocks {
                        return Err(Error::Limit("max_blocks", self.out.limits.max_blocks));
                    }
                    *self.counts.entry(kind.to_owned()).or_default() += 1;
                    let mut source = Source::Cad {
                        layout: layout.to_owned(),
                        layer: layer.to_owned(),
                        entity: match e {
                            EntityType::Insert(_) => "INSERT",
                            EntityType::Dimension(_) => "DIMENSION",
                            _ => kind,
                        }
                        .to_owned(),
                        handle: Some(handle(id)),
                        block: parent.map(|_| def.name.clone()),
                        insert: parent,
                        element: index,
                    };
                    let mut occurrence = json!({"id":index,"definition":def.name,"handle":handle(id),"kind":kind,
                    "parent":parent,"layout":layout,"layer":layer});
                    let before = self.out.doc.blocks.len();
                    if let EntityType::Insert(ins) = e {
                        let name = &ins.block_name;
                        let child = self.doc.block_records.get(name);
                        let origin = child.map_or(V::new(0., 0., 0.), |v| v.base_point);
                        let next = frame.insert(ins, origin, r, c);
                        occurrence["block"] = json!(name);
                        occurrence["transform"] = json!(next.matrix());
                        occurrence["array"] =
                            json!({"row":r+1,"column":c+1,"rows":rows,"columns":cols});
                        if let Source::Cad { block, insert, .. } = &mut source {
                            *block = Some(name.clone());
                            *insert = Some(index);
                        }
                        let label = if rows > 1 || cols > 1 {
                            format!("Block {name} [{}:{}]", r + 1, c + 1)
                        } else {
                            format!("Block {name}")
                        };
                        self.out.block(&label, Kind::Text, source.clone(), None)?;
                        let mut attributes = vec![];
                        self.assembly.begin(index, &occurrence, child);
                        for attr in &ins.attributes {
                            let actual = if attr.common.layer == "0" {
                                layer
                            } else {
                                attr.common.layer.as_str()
                            };
                            let visible = attr.is_visible()
                                && !attr.common.invisible
                                && !self.doc.layers.get(actual).is_some_and(|l| !l.is_visible());
                            self.assembly.attribute(
                                Attribute::Attached(attr),
                                actual,
                                visible,
                                self.out.limits.max_blocks,
                            );
                            if !visible {
                                continue;
                            }
                            let value = attr.get_value();
                            if value.trim().is_empty() {
                                continue;
                            }
                            let mut loc = source.clone();
                            if let Source::Cad {
                                handle: ref_id,
                                entity,
                                layer,
                                ..
                            } = &mut loc
                            {
                                *ref_id = Some(handle(attr.common.handle));
                                *entity = "ATTRIB".into();
                                *layer = actual.to_owned();
                            }
                            self.out.block(
                                &format!("{} = {}", attr.tag, value),
                                Kind::Text,
                                loc,
                                None,
                            )?;
                            attributes.push(json!({"handle":handle(attr.common.handle),"tag":attr.tag,"value":value,"layer":actual}));
                            *self.counts.entry("ATTRIB".into()).or_default() += 1;
                        }
                        occurrence["attributes"] = Value::Array(attributes);
                        occurrence["blocks"] = json!([before, self.out.doc.blocks.len()]);
                        self.occurrences.push(occurrence);
                        match child {
                            Some(rec) if rec.flags.is_xref || rec.flags.is_xref_overlay => {
                                self.warn(format!("External reference {name} not loaded"))
                            }
                            Some(rec) => self.visit(rec, layout, layer, Some(index), next)?,
                            None => self.warn(format!("Unresolved block {name}")),
                        }
                        self.assembly.end();
                        continue;
                    }
                    let (text, world) = description(e, frame);
                    if !world.is_null() {
                        occurrence["world"] = world;
                    }
                    if let EntityType::Table(t) = e {
                        let n = t.row_count();
                        let m = t.column_count();
                        if n.saturating_mul(m) > self.out.limits.max_cells {
                            return Err(Error::Limit("max_cells", self.out.limits.max_cells));
                        }
                        if n > 0 && m > 0 {
                            let mut spans = vec![];
                            for span in &t.merged_ranges {
                                if span.top_row > span.bottom_row
                                    || span.left_col > span.right_col
                                    || span.bottom_row >= n
                                    || span.right_col >= m
                                {
                                    self.warn("Invalid CAD table span".into());
                                    continue;
                                }
                                spans.push(Merge {
                                    row: span.top_row + 1,
                                    column: span.left_col + 1,
                                    rowspan: span.bottom_row - span.top_row + 1,
                                    colspan: span.right_col - span.left_col + 1,
                                });
                            }
                            let fields: Vec<Vec<_>> = (0..n)
                                .map(|y| {
                                    (0..m)
                                        .map(|x| text_value(t.cell_text(y, x).unwrap_or("")))
                                        .collect()
                                })
                                .collect();
                            occurrence["table_index"] = json!(self.out.doc.tables.len());
                            doctwill_renderers::grid(self.out, &fields, spans, source)?;
                        }
                    } else if !text.trim().is_empty() {
                        self.out.block(text.trim(), Kind::Text, source, None)?;
                    }
                    occurrence["blocks"] = json!([before, self.out.doc.blocks.len()]);
                    self.occurrences.push(occurrence);
                }
            }
        }
        self.stack.remove(&def.handle.value());
        Ok(())
    }

    fn collect(
        mut self,
        stats: &acadrust::ReadStats,
        encoding: &str,
        version: &str,
        bytes: &[u8],
    ) -> Result<()> {
        let mut roots: Vec<_> = self
            .doc
            .block_records
            .iter()
            .filter(|b| b.is_model_space() || b.is_paper_space())
            .collect();
        roots.sort_by_key(|b| (!b.is_model_space(), b.handle.value()));
        for def in roots {
            let layout = match self.doc.objects.get(&def.layout) {
                Some(ObjectType::Layout(l)) if !l.name.is_empty() => l.name.as_str(),
                _ if def.is_model_space() => "Model",
                _ => &def.name,
            };
            self.layouts.push(
                json!({"name":layout,"definition":def.name,"model_space":def.is_model_space()}),
            );
            if def.is_model_space() && def.entity_handles.is_empty() && encoding == "ascii_dxf" {
                let mut restored = def.clone();
                restored.entity_handles = declared_model(bytes)
                    .into_iter()
                    .filter(|h| self.doc.get_entity(*h).is_some())
                    .collect();
                if !restored.entity_handles.is_empty() {
                    self.out
                        .warn("Model placement recovered from explicit DXF entity handles.".into());
                    self.out.field("cad_placement_recovered", true);
                    self.visit(&restored, layout, "0", None, Frame::identity())?;
                    self.assembly.finish_layout(def, layout);
                    continue;
                }
            }
            self.visit(def, layout, "0", None, Frame::identity())?;
            self.assembly.finish_layout(def, layout);
        }
        if stats.skipped_source_records > 0 || stats.recovered_errors > 0 || !stats.stream_completed
        {
            self.warn(format!(
                "Partial CAD read: {} skipped records, {} recovered errors",
                stats.skipped_source_records, stats.recovered_errors
            ));
        }
        let units = self.doc.header.insertion_units.to_string();
        self.out.field("cad_units", super::dxf::units(&units));
        self.out.field("cad_unit_code", units);
        self.out.field("cad_version", version);
        self.out.field("cad_entities", json!(self.counts));
        self.out.field(
            "cad_scope",
            "drawing definitions and visible placements; external drawings are not opened",
        );
        if self.out.doc.content.is_empty() && !self.counts.is_empty() {
            let label = self
                .counts
                .iter()
                .map(|(k, n)| format!("{k}: {n}"))
                .collect::<Vec<_>>()
                .join(", ");
            self.out.block(&label, Kind::Text, Source::Document, None)?;
        }
        if self.out.doc.content.is_empty() {
            // Definition libraries and georeferencing records can exist without
            // a single placed entity. Do not fabricate a model-space placement.
            let mut unplaced: Vec<_> = self
                .doc
                .block_records
                .iter()
                .filter(|d| {
                    !d.is_model_space()
                        && !d.is_paper_space()
                        && !d.entity_handles.is_empty()
                        && !d.name.starts_with('*')
                        && !d.name.is_empty()
                })
                .collect();
            unplaced.sort_by_key(|d| d.handle.value());
            for def in unplaced {
                self.out.block(
                    &json!({"kind":"block_definition","name":def.name,"handle":handle(def.handle),
                       "entity_count":def.entity_handles.len(),"base_point":xyz(def.base_point)})
                    .to_string(),
                    Kind::Record,
                    Source::Document,
                    None,
                )?;
            }
            let mut geo: Vec<_> = self
                .doc
                .objects
                .iter()
                .filter_map(|(id, object)| match object {
                    ObjectType::GeoData(v) => Some((id, v)),
                    _ => None,
                })
                .collect();
            geo.sort_by_key(|(id, _)| id.value());
            for (id, v) in geo {
                let mut item = json!({"kind":"geodata","handle":handle(*id),"design_point":xyz(v.design_point)});
                if v.version >= 2 {
                    item["reference_point"] = json!(xyz(v.reference_point));
                }
                self.out
                    .block(&item.to_string(), Kind::Record, Source::Document, None)?;
            }
            if self.out.doc.content.is_empty() {
                self.out.warn(
                    "Drawing has no visible placements or readable definition records.".into(),
                );
            }
        }
        if self.assembly.truncated {
            self.warn("CAD assembly attributes truncated at max_blocks".into());
        }
        if self.partial {
            self.out.field("incomplete", true)
        }
        // Preserve the decoder model separately. Its coordinates are definition-local.
        let native = serde_json::to_value(self.doc).map_err(invalid)?;
        self.out.doc.cad = Some(
            json!({"schema":"doctwill.cad.v1","encoding":encoding,"version":version,
            "reader":"acadrust 0.6.9","diagnostics":stats,"layouts":self.layouts,"partial":self.partial}),
        );
        let cad = self.out.doc.cad.as_mut().unwrap();
        cad["occurrences"] = Value::Array(self.occurrences);
        cad["assembly"] = self.assembly.finish(self.doc, self.partial);
        cad["native"] = native;
        Ok(())
    }
}

pub(super) fn parse(out: &mut Builder, bytes: Vec<u8>, label: Option<&str>) -> Result<()> {
    let from_dwg = out.doc.metadata.format == Format::Dwg;
    let legacy = from_dwg && super::legacy_cad::pre_r10(&bytes);
    let early = !from_dwg && bytes.starts_with(b"EXTENTS,");
    let signature = String::from_utf8_lossy(bytes.get(..6).unwrap_or_default()).into_owned();
    let dwg = from_dwg && !legacy;
    let bytes = if legacy {
        super::legacy_cad::convert(&bytes, out.limits.max_archive_bytes)?
    } else if early {
        super::legacy_cad::early_dxf(&bytes, out.limits.max_archive_bytes)?
    } else {
        bytes
    };
    if legacy || early {
        let method = if legacy {
            "external dwg2dxf"
        } else {
            "early DXF subset"
        };
        out.field("cad_normalized_by", method);
        out.warn(format!("Partial legacy CAD read via {method}. Handles are local to the normalized DXF. Check unsupported records and placements against the original."));
    }
    let binary = bytes.starts_with(b"AutoCAD Binary DXF");
    if binary && bytes.len() <= 22 {
        return Err(Error::Unsupported("truncated binary DXF".into()));
    }
    if dwg
        && !matches!(
            signature.as_str(),
            "AC1006"
                | "AC1009"
                | "AC1012"
                | "AC1014"
                | "AC1015"
                | "AC1018"
                | "AC1021"
                | "AC1024"
                | "AC1027"
                | "AC1032"
        )
    {
        return Err(Error::Unsupported("unrecognized or pre-R10 DWG".into()));
    }
    let max = out.limits.max_archive_bytes;
    let parsed = std::panic::catch_unwind(|| {
        if dwg {
            let options = DwgReadOptions {
                max_decompressed_bytes: Some(max),
                max_section_bytes: Some(max),
                failsafe: true,
                ..Default::default()
            };
            DwgReader::from_stream_with_options(Cursor::new(bytes.clone()), options)
                .read_with_stats()
        } else {
            DxfReader::from_reader(Cursor::new(bytes.clone()))?
                .with_configuration(DxfReaderConfiguration {
                    failsafe: true,
                    default_encoding: label.map(str::to_owned),
                })
                .read_with_stats()
        }
    })
    .map_err(|_| invalid("CAD decoder could not read drawing"))?;
    let outcome = match parsed {
        Ok(value) => value,
        Err(_) if !from_dwg && !early && !binary => {
            out.warn("DXF recovery: annotation stream only".to_string());
            out.field("incomplete", true);
            return super::dxf::parse(out, &bytes, label);
        }
        Err(e) => return Err(invalid(e)),
    };
    let doc = outcome.document;
    if !dwg
        && doc.entities().next().is_none()
        && !outcome.stats.stream_completed
        && outcome.stats.source_records == 0
    {
        return Err(invalid("no DXF records decoded"));
    }
    let version = if early {
        "pre-R2"
    } else if from_dwg {
        &signature
    } else {
        doc.version.as_str()
    };
    let encoding = if from_dwg {
        "dwg"
    } else if binary {
        "binary_dxf"
    } else {
        "ascii_dxf"
    };
    Drawing {
        doc: &doc,
        out,
        counts: BTreeMap::new(),
        occurrences: vec![],
        assembly: Assembly::default(),
        stack: HashSet::new(),
        layouts: vec![],
        partial: early || legacy,
    }
    .collect(&outcome.stats, encoding, version, &bytes)
}

#[cfg(test)]
mod assembly_tests;
