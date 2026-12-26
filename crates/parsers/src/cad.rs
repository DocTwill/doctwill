//! Separate definition geometry from placements. Each occurrence carries the full
//! local-to-world transform, so a shared block can appear under several parents.
mod annotation;
mod assembly;
mod binding;
mod compose;
mod grid;
mod leader;
pub mod lettering;
mod record;
mod repair;
mod shape;
use super::legacy_cad;
use acadrust::types::{DxfVersion, Matrix3};
use acadrust::{
    BlockRecord, CadDocument, DwgReadOptions, DwgReader, EntityType, Vector3 as V,
    entities::Insert, objects::ObjectType,
};
use annotation::Notes;
use assembly::{Assembly, Attribute};
#[cfg(test)]
use doctwill_core::Kind;
use doctwill_core::{Builder, Error, Format, Merge, Result, Source, invalid, quietly, silent};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap, HashSet},
    io::Cursor,
};

const EARLY: &str = "pre-R2";
const UNSTATED: &str = "UNKNOWN";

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

/// Array placements expanded cell by cell. A larger array is recorded once,
/// with its row and column counts.
const ARRAY_CELLS: usize = 10_000;
/// Objects measured in all for the sizes of blocks.
const MEASURED: usize = 2_000_000;
/// Objects a drawing keeps with their records, texts and occurrences. Past
/// it, objects are only counted: the counts, lengths and extents stay whole,
/// the text lists no more of them, and `doc.cad` keeps no native model.
const OBJECTS: usize = 100_000;
/// Placements of one block inside other blocks whose members a drawing
/// keeps. Such a block repeats the same members wherever its parents are
/// placed: past this, they add to the counts and extents only, so that blocks
/// placed in blocks cannot multiply what a drawing keeps. A placement the file
/// writes at the top is an object of its own and counts against `OBJECTS`.
const PLACEMENTS_KEPT: usize = 1_024;

/// Where an object inside a block is reached: its layout and layer, the
/// frame of its placement, the cell of its array, whether the cells of that
/// array are recorded once and how many there are, the occurrence of its
/// placement, and how many times this visit stands for.
#[derive(Clone, Copy)]
struct Place<'a> {
    layout: &'a str,
    layer: &'a str,
    frame: Frame,
    cell: (u16, u16),
    cells: (bool, usize),
    parent: usize,
    weight: usize,
}

/// Text a reader sees on a sheet, where it stands, and how large it is.
struct Reading {
    lines: Vec<(String, Source)>,
    table: Option<(Vec<Vec<String>>, Vec<Merge>, Source)>,
    /// Anchor in layout space, and the box around it.
    at: [f64; 2],
    offset: Option<[f64; 2]>,
    size: [f64; 2],
    height: f64,
    /// Short texts that can name the sheet, with their heights.
    titles: Vec<String>,
    title_heights: Vec<f64>,
    /// A list of numbered notes, one line per note; `Some(true)` when a head
    /// line comes before the notes.
    notes: Option<bool>,
    /// The texts of a placement that stand apart, each with its box in
    /// layout space: the values of its attributes.
    parts: Vec<(String, [f64; 4])>,
}

/// The lines of a text: one, or for a text of numbered notes its head and
/// then each note whole.
fn text_lines(
    e: &EntityType,
    text: &str,
    source: &Source,
) -> (Vec<(String, Source)>, Option<bool>) {
    if let (EntityType::MText(_), Some((head, list))) = (e, compose::notes(text)) {
        let first = (!head.is_empty()).then_some(head);
        let notes = Some(first.is_some());
        let lines = first.into_iter().chain(list);
        return (lines.map(|l| (l, source.clone())).collect(), notes);
    }
    (vec![(text.to_owned(), source.clone())], None)
}

impl Reading {
    /// Characters a reader sees.
    fn len(&self) -> usize {
        let table = self.table.as_ref().map_or(0, |(fields, _, _)| {
            fields.iter().flatten().map(String::len).sum::<usize>()
        });
        table + self.lines.iter().map(|(t, _)| t.len()).sum::<usize>()
    }
}

/// One placed object as the text of the drawing writes it.
struct Piece {
    occurrence: usize,
    layout: String,
    layer: String,
    kind: String,
    model: bool,
    source: Source,
    reading: Option<Reading>,
    /// The record lines of a top-level object (first cell of an array).
    record: Vec<String>,
    blocks: Option<[usize; 2]>,
    record_block: Option<usize>,
    /// A repeated array cell is written once, by its first cell.
    same_as: Option<usize>,
    /// What a top-level object draws, in layout space; a block placement
    /// spans all objects of its block.
    bbox: Option<[f64; 4]>,
}

/// Level and upright lines of a layout, for tables drawn with lines, each
/// with the handle of its layer.
#[derive(Default)]
struct Rules {
    lines: Vec<([f64; 4], Option<u64>)>,
    /// More than `grid::RULES`: the layout is not searched for tables.
    full: bool,
}

/// Widen a box to hold a point.
fn grow(b: &mut Option<[f64; 4]>, x: f64, y: f64) {
    if !(x.is_finite() && y.is_finite()) {
        return;
    }
    let e = b.get_or_insert([x, y, x, y]);
    *e = [e[0].min(x), e[1].min(y), e[2].max(x), e[3].max(y)];
}

/// Keys of a placed value that hold a point or a list of points; others hold
/// directions, parameters or sizes.
const POINTS: [&str; 9] = [
    "position",
    "start",
    "end",
    "center",
    "vertices",
    "corners",
    "control_points",
    "fit_points",
    "text_position",
];

/// The box of the points of a placed value; a radius widens the box around
/// its centre.
fn world_box(v: &Value, b: &mut Option<[f64; 4]>) {
    let Value::Object(map) = v else {
        return;
    };
    if let (Some(Value::Array(c)), Some(r)) =
        (map.get("center"), map.get("radius").and_then(Value::as_f64))
        && let (Some(x), Some(y)) = (
            c.first().and_then(Value::as_f64),
            c.get(1).and_then(Value::as_f64),
        )
    {
        grow(b, x - r, y - r);
        grow(b, x + r, y + r);
    }
    for (key, item) in map {
        if POINTS.contains(&key.as_str()) {
            points(item, b);
        }
    }
}

/// Widen a box by a point, or by every point of a list.
fn points(v: &Value, b: &mut Option<[f64; 4]>) {
    let Value::Array(items) = v else {
        return;
    };
    let xy = (items.len() == 2 || items.len() == 3).then(|| (items[0].as_f64(), items[1].as_f64()));
    if let Some((Some(x), Some(y))) = xy {
        grow(b, x, y);
    } else {
        for item in items {
            points(item, b);
        }
    }
}

/// Counts of one layout, from the stored objects.
#[derive(Default)]
struct Tally {
    stored: usize,
    shown: usize,
    types: BTreeMap<String, usize>,
    layers: BTreeMap<String, BTreeMap<String, usize>>,
    lengths: BTreeMap<(String, String), f64>,
    /// Objects whose length is known, by layer and type: one with a
    /// coordinate that is not a number has none.
    measured: BTreeMap<(String, String), usize>,
    /// Placements of each block (array cells each), and the inserts that make them.
    blocks: BTreeMap<String, usize>,
    inserts: BTreeMap<String, usize>,
    extent: Option<[f64; 4]>,
    /// How far what is drawn reaches, in all and by layer.
    drawn: Option<[f64; 4]>,
    layer_drawn: BTreeMap<String, Option<[f64; 4]>>,
    /// A spline was measured at points on it, in all and by layer.
    sampled: bool,
    sampled_layers: std::collections::BTreeSet<String>,
    /// Closed top-level shapes counted by layer, and equal ones together.
    shapes: BTreeMap<String, usize>,
    equal: BTreeMap<String, shape::Groups>,
}

impl Tally {
    fn reach(&mut self, x: f64, y: f64) {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        let e = self.extent.get_or_insert([x, y, x, y]);
        *e = [e[0].min(x), e[1].min(y), e[2].max(x), e[3].max(y)];
    }
}

struct Drawing<'a> {
    doc: &'a CadDocument,
    notes: Notes<'a>,
    out: &'a mut Builder,
    counts: BTreeMap<String, usize>,
    // Entities the drawing does not show, by layer.
    hidden: BTreeMap<String, usize>,
    occurrences: Vec<Value>,
    assembly: Assembly,
    stack: HashSet<u64>,
    layouts: Vec<Value>,
    partial: bool,
    // The file has no handles, and each one is the place of a record in it.
    positions: bool,
    pieces: Vec<Piece>,
    tallies: BTreeMap<String, Tally>,
    /// Where each block is drawn: once in each array cell. `inserts` counts
    /// the placing objects, `placed_on` the layer of the first placement.
    placements: BTreeMap<String, usize>,
    inserts: BTreeMap<String, usize>,
    placed_on: BTreeMap<String, String>,
    /// Blocks that any placement reaches, shown or hidden.
    reached: HashSet<String>,
    /// Objects drawn inside placed blocks.
    inside: usize,
    views: Vec<compose::View>,
    // Layout name, its space, tab order.
    layout_order: Vec<(String, compose::Space, i16)>,
    in_model: bool,
    /// The objects visited stand in a space the file proves.
    stated: bool,
    /// The pieces with records, by layout, while the text is composed.
    records_by_layout: HashMap<String, Vec<usize>>,
    /// The views of each layout, by their place in the list of views.
    views_by_layout: HashMap<String, Vec<usize>>,
    /// The layout object of each layout name: the one of the lowest handle
    /// where a name repeats.
    layout_objects: HashMap<String, acadrust::Handle>,
    /// The words of the drawing's lettering that its text writes.
    lettering: lettering::Tally,
    // The text reached the block limit and lists no more.
    stopped: bool,
    // The piece of the top-level placement whose block is being visited.
    top: Option<usize>,
    // What each block draws, in its own coordinates; unknown past the budget.
    sizes: BTreeMap<String, Option<[f64; 4]>>,
    budget: usize,
    // Objects visited, and those past `OBJECTS` that are only counted.
    visited: usize,
    counted: usize,
    /// Placements of each block whose members are kept, the members counted
    /// only past `PLACEMENTS_KEPT`, and whether the visit is inside such a
    /// placement.
    expanded: HashMap<String, usize>,
    unkept: BTreeMap<String, usize>,
    counting: bool,
    // Lines that can rule a table, by layout.
    rules: BTreeMap<String, Rules>,
    /// Parts of texts that the file stores as objects of their own.
    linked: Linked,
    /// The drawing is older than line weights.
    weightless: bool,
}

/// Parts of a text that the file stores as objects of their own. AutoCAD
/// 2007 to 2013 store each further column of an MTEXT set in columns as an
/// MTEXT, and the frame of a framed MTEXT as an LWPOLYLINE, both listed by
/// handle in the ACAD extended data of the text (`ACAD_MTEXT_COLUMNS`,
/// `ACAD_MTEXT_TEXT_BORDERS`). They are read as part of that text and are
/// not objects of the drawing; `doc.cad` keeps them as stored.
#[derive(Default)]
struct Linked {
    /// The further columns of each text, in order.
    columns: HashMap<acadrust::Handle, Vec<acadrust::Handle>>,
    /// Every part: columns and frames.
    parts: HashSet<acadrust::Handle>,
}

/// The handles a text lists between `NAME_BEGIN` and `NAME_END` in its ACAD
/// extended data.
fn listed(values: &[acadrust::xdata::XDataValue], name: &str) -> Vec<acadrust::Handle> {
    use acadrust::xdata::XDataValue;
    let (begin, end) = (format!("{name}_BEGIN"), format!("{name}_END"));
    let mut inside = false;
    let mut out = vec![];
    for v in values {
        match v {
            XDataValue::String(s) if *s == begin => inside = true,
            XDataValue::String(s) if *s == end => break,
            XDataValue::Handle(h) if inside => out.push(*h),
            _ => {}
        }
    }
    out
}

fn linked(doc: &CadDocument) -> Linked {
    let mut found = Linked::default();
    for e in doc.entities() {
        let EntityType::MText(t) = e else {
            continue;
        };
        let main = t.common.handle;
        let Some(acad) = t.common.extended_data.get_record("ACAD") else {
            continue;
        };
        if found.parts.contains(&main) {
            continue;
        }
        for (name, column) in [
            ("ACAD_MTEXT_COLUMNS", true),
            ("ACAD_MTEXT_TEXT_BORDERS", false),
        ] {
            for part in listed(&acad.values, name) {
                if part == main || found.parts.contains(&part) || found.columns.contains_key(&part)
                {
                    continue;
                }
                let fits = match doc.get_entity(part) {
                    Some(EntityType::MText(_)) => column,
                    Some(EntityType::LwPolyline(_)) => !column,
                    _ => false,
                };
                if fits {
                    found.parts.insert(part);
                    if column {
                        found.columns.entry(main).or_default().push(part);
                    }
                }
            }
        }
    }
    found
}

/// Line weights came with AutoCAD 2000 (AC1015): an older drawing stores
/// none, whatever a reader fills in.
fn weightless(version: &str) -> bool {
    version == EARLY
        || version
            .strip_prefix("AC")
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|v| v < 1015)
}

/// The layout object of each layout name; where a name repeats, the one of
/// the lowest handle.
fn layout_objects(doc: &CadDocument) -> HashMap<String, acadrust::Handle> {
    let mut out: HashMap<String, acadrust::Handle> = HashMap::new();
    for (&id, object) in &doc.objects {
        if let acadrust::objects::ObjectType::Layout(l) = object {
            out.entry(l.name.clone())
                .and_modify(|h| *h = (*h).min(id))
                .or_insert(id);
        }
    }
    out
}

/// "1 object" or "N objects", with the words that go with one or many.
fn counted(n: usize, many: &'static str, one: &'static str) -> (String, &'static str) {
    if n == 1 {
        ("1 object".to_owned(), one)
    } else {
        (format!("{n} objects"), many)
    }
}

fn handle(id: acadrust::Handle) -> String {
    format!("{:X}", id.value())
}

/// Whether an object is drawn where it stands, and the layer it is drawn on.
/// A member on layer 0 takes the layer of its placement (`inherited`). An
/// object hides when its own flag says so or when that layer is off or
/// frozen; an attribute definition also when it is marked invisible. Every
/// statement of the text about what is shown follows this test.
fn shown<'a>(doc: &CadDocument, e: &'a EntityType, inherited: &'a str) -> (bool, &'a str) {
    let common = e.common();
    let layer = if common.layer == "0" {
        inherited
    } else {
        common.layer.as_str()
    };
    let mut shown = !common.invisible && doc.layers.get(layer).is_none_or(|l| l.is_visible());
    if let EntityType::AttributeDefinition(a) = e {
        shown &= a.is_visible();
    }
    (shown, layer)
}

/// The same test for an attribute attached to a placement.
fn attribute_shown<'a>(
    doc: &CadDocument,
    attr: &'a acadrust::entities::AttributeEntity,
    inherited: &'a str,
) -> (bool, &'a str) {
    let layer = if attr.common.layer == "0" {
        inherited
    } else {
        attr.common.layer.as_str()
    };
    let shown = attr.is_visible()
        && !attr.common.invisible
        && doc.layers.get(layer).is_none_or(|l| l.is_visible());
    (shown, layer)
}

/// An attribute definition inside a placed block is not drawn: the
/// placement draws the values attached to it instead. A constant one is
/// drawn with its value.
fn template(e: &EntityType) -> bool {
    matches!(e, EntityType::AttributeDefinition(a) if !a.is_constant())
}

fn description(
    notes: &Notes<'_>,
    e: &EntityType,
    layout: &str,
    placed: bool,
    frame: Frame,
) -> (String, Value) {
    use EntityType::*;
    let point = |v| xyz(frame.point(v));
    let position = |v| json!({"position":point(v)});
    match e {
        Text(t) => (
            notes.text(&t.value, &t.style),
            position(Matrix3::arbitrary_axis(t.normal) * t.insertion_point),
        ),
        MText(t) => (
            notes.paragraph(&t.value, &t.style),
            position(t.insertion_point),
        ),
        Dimension(t) => notes.dimension(t, frame),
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
            // A spline drawn through points can be stored without its controls.
            if v.control_points.is_empty() && !v.fit_points.is_empty() {
                format!(
                    "SPLINE degree {} fit points {}",
                    v.degree,
                    v.fit_points.len()
                )
            } else {
                format!(
                    "SPLINE degree {} control points {}",
                    v.degree,
                    v.control_points.len()
                )
            },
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
                annotation::names(e).0.to_owned(),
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
        _ => notes.other(e, layout, placed, frame),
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

/// The version an ASCII DXF states in its header. The decoder knows no release
/// before R11 and assumes the newest one for a file without a header.
fn stated_version(bytes: &[u8]) -> Option<&str> {
    let mut lines = bytes
        .split(|&ch| ch == b'\n')
        .map(<[u8]>::trim_ascii)
        .take_while(|&line| line != b"ENDSEC");
    lines.find(|&line| line == b"$ACADVER")?;
    let value = std::str::from_utf8(lines.nth(1)?).ok()?;
    let known = value.starts_with("AC") && value.len() <= 8;
    known.then_some(value)
}

/// Entity handles became mandatory with R13. An older drawing can leave them
/// out, and the decoder then numbers the entities itself.
fn stored_handles(bytes: &[u8]) -> HashSet<u64> {
    let mut lines = bytes.split(|&ch| ch == b'\n');
    let mut handles = HashSet::new();
    while let (Some(code), Some(raw)) = (lines.next(), lines.next()) {
        if code.trim_ascii() == b"5"
            && let Ok(text) = std::str::from_utf8(raw.trim_ascii())
            && let Ok(id) = u64::from_str_radix(text, 16)
        {
            handles.insert(id);
        }
    }
    handles
}

/// Where a text stands, the offset of its box from that point, the size of
/// the box and the height of its letters, in layout space.
type TextBox = ([f64; 2], Option<[f64; 2]>, [f64; 2], f64);

/// Entities that carry text a reader sees. Geometry is written as records.
fn reads(e: &EntityType) -> bool {
    use EntityType::*;
    !matches!(
        e,
        Point(_)
            | Line(_)
            | Circle(_)
            | Arc(_)
            | Ellipse(_)
            | Polyline(_)
            | Polyline2D(_)
            | Polyline3D(_)
            | LwPolyline(_)
            | Spline(_)
            | Helix(_)
            | Hatch(_)
            | Solid(_)
            | Face3D(_)
            | Insert(_)
            | Ray(_)
            | XLine(_)
            | Viewport(_)
            | Leader(_)
            | MLine(_)
            | Mesh(_)
            | Solid3D(_)
            | Region(_)
            | PolyfaceMesh(_)
            | PolygonMesh(_)
    )
}

/// The first point a description gives for an object.
fn anchor(world: &Value) -> Option<[f64; 2]> {
    let p = ["position", "text_position", "center"]
        .iter()
        .find_map(|k| world.get(*k))?;
    Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?])
}

impl Drawing<'_> {
    fn warn(&mut self, reason: String) {
        self.partial = true;
        self.out.warn(reason);
    }

    /// Blocks that a placement reaches from a layout, shown or hidden.
    fn reach_blocks(&mut self) {
        let doc = self.doc;
        let mut todo: Vec<&BlockRecord> = doc
            .block_records
            .iter()
            .filter(|b| b.is_model_space() || b.is_paper_space())
            .collect();
        let mut seen: HashSet<u64> = todo.iter().map(|b| b.handle.value()).collect();
        while let Some(def) = todo.pop() {
            for &id in &def.entity_handles {
                if let Some(EntityType::Insert(ins)) = doc.get_entity(id)
                    && let Some(child) = doc.block_records.get(&ins.block_name)
                    && seen.insert(child.handle.value())
                {
                    self.reached.insert(child.name.clone());
                    todo.push(child);
                }
            }
        }
    }

    fn tally(&mut self, layout: &str) -> &mut Tally {
        if !self.tallies.contains_key(layout) {
            self.tallies.insert(layout.to_owned(), Tally::default());
        }
        self.tallies.get_mut(layout).unwrap()
    }

    /// What a block draws, in its own coordinates, measured once.
    fn block_size(&mut self, name: &str) -> Option<[f64; 4]> {
        if let Some(size) = self.sizes.get(name) {
            return *size;
        }
        let def = self.doc.block_records.get(name)?;
        let mut b = None;
        // Members on layer 0 take the layer of the block's first placement.
        let inherited = self.placed_on.get(name).map_or("0", String::as_str);
        let whole = shape::block(
            self.doc,
            def,
            &Frame::identity(),
            inherited,
            &self.linked.parts,
            &mut HashSet::new(),
            &mut self.budget,
            &mut b,
        );
        let size = b.filter(|_| whole);
        self.sizes.insert(name.to_owned(), size);
        size
    }

    /// The record of a top-level object, and what it adds to the counts.
    fn record(
        &mut self,
        e: &EntityType,
        (layout, layer): (&str, &str),
        shown: Option<&str>,
        world: &Value,
        extra: Vec<(String, Value)>,
    ) -> (Vec<String>, Option<[f64; 4]>) {
        let (kind, _) = annotation::names(e);
        let kind = if kind == "MINSERT" { "INSERT" } else { kind };
        let common = e.common();
        let mut identity = serde_json::Map::new();
        identity.insert("type".into(), json!(kind));
        identity.insert("handle".into(), json!(handle(common.handle)));
        identity.insert("layout".into(), json!(layout));
        identity.insert("layer".into(), json!(layer));
        record::appearance(common, &mut identity);
        if self.weightless {
            identity.remove("lineweight");
        }
        let mut fields = record::fields(e, shown);
        fields.scalars.extend(extra);
        if fields.scalars.is_empty()
            && fields.points.is_empty()
            && let Value::Object(map) = world
        {
            fields
                .scalars
                .extend(map.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        let radius = fields
            .scalars
            .iter()
            .find(|(k, _)| k == "radius")
            .and_then(|(_, v)| v.as_f64())
            .filter(|r| r.is_finite())
            .unwrap_or(0.);
        let mut bbox = None;
        let tally = self.tally(layout);
        // Totals add the unrounded lengths.
        if matches!(kind, "LINE" | "ARC" | "LWPOLYLINE" | "POLYLINE")
            && let Some(l) = record::length(e).filter(|l| l.is_finite())
        {
            let key = (layer.to_owned(), kind.to_owned());
            *tally.lengths.entry(key.clone()).or_default() += l;
            *tally.measured.entry(key).or_default() += 1;
        }
        for (key, value) in fields.scalars.iter().chain(fields.points.iter()) {
            if key == "length" {
                continue;
            }
            let point = matches!(
                key.as_str(),
                "start" | "end" | "center" | "insert" | "location" | "defpoint"
            ) || key.starts_with("vertex_")
                || key.starts_with("control_")
                || key.starts_with("fit_");
            if let (true, Value::Array(p), false) = (point, value, kind == "VIEWPORT")
                && let (Some(x), Some(y)) = (
                    p.first().and_then(Value::as_f64),
                    p.get(1).and_then(Value::as_f64),
                )
            {
                tally.reach(x, y);
                let r = if key == "center" { radius } else { 0. };
                grow(&mut bbox, x - r, y - r);
                grow(&mut bbox, x + r, y + r);
            }
        }
        (record::lines(&identity, fields), bbox)
    }

    /// Where a text stands and how large it is, in layout space.
    fn seat(&self, e: &EntityType, text: &str, world: &Value, frame: Frame) -> Option<TextBox> {
        let at = anchor(world)?;
        let scale = frame.direction(V::new(0., 1., 0.)).length();
        let (height, width, attach) = match e {
            EntityType::Text(t) => (t.height, None, None),
            EntityType::MText(t) => (
                t.height,
                Some(t.rectangle_width),
                Some(t.attachment_point as u8),
            ),
            EntityType::AttributeDefinition(t) => (t.height, None, None),
            _ => (0., None, None),
        };
        let height = height * scale;
        let lines: Vec<String> = text.lines().map(str::to_owned).collect();
        let (offset, size) = compose::text_box(&lines, height, width.map(|w| w * scale), attach);
        Some((at, Some(offset), size, height))
    }

    /// An object inside a block past `OBJECTS`: it adds to the counts, the
    /// placements and the extents as in `visit`, and nothing of it is kept.
    /// Nested placements multiply, so these are most of the objects a
    /// drawing of blocks in blocks reaches.
    fn count_only(&mut self, e: &EntityType, place: Place<'_>) -> Result<()> {
        let Place {
            layout,
            layer,
            frame,
            cell: (r, c),
            cells: (unexpanded, cells),
            parent,
            weight,
        } = place;
        if let EntityType::Insert(ins) = e {
            let name = &ins.block_name;
            let child = self.doc.block_records.get(name);
            let origin = child.map_or(V::new(0., 0., 0.), |v| v.base_point);
            let next = frame.insert(ins, origin, r, c);
            if r == 0 && c == 0 {
                *self.placements.entry(name.clone()).or_default() += weight.saturating_mul(cells);
                *self.inserts.entry(name.clone()).or_default() += weight;
                self.placed_on
                    .entry(name.clone())
                    .or_insert_with(|| layer.to_owned());
            }
            for attr in &ins.attributes {
                let (visible, _) = attribute_shown(self.doc, attr, layer);
                *self.counts.entry("ATTRIB".into()).or_default() += usize::from(visible);
            }
            let outer = self.top.take();
            match child {
                Some(rec) if annotation::external(rec) => {
                    self.warn(format!("External reference {name} not loaded"))
                }
                Some(rec) => {
                    let weight = weight.saturating_mul(if unexpanded { cells } else { 1 });
                    let was = std::mem::replace(&mut self.counting, true);
                    self.visit(rec, layout, layer, Some(parent), next, weight)?;
                    self.counting = was;
                }
                None => self.warn(format!("Unresolved block {name}")),
            }
            self.top = outer;
            return Ok(());
        }
        let mut exact = None;
        if shape::reach(e, &frame, &mut exact)
            && let Some([a, b, c, d]) = exact
        {
            let t = self.tally(layout);
            grow(&mut t.drawn, a, b);
            grow(&mut t.drawn, c, d);
            let on = t.layer_drawn.entry(layer.to_owned()).or_default();
            grow(on, a, b);
            grow(on, c, d);
            if matches!(e, EntityType::Spline(_)) {
                t.sampled = true;
                t.sampled_layers.insert(layer.to_owned());
            }
        }
        // A top-level placement spans what its block draws.
        if let Some(top) = self.top {
            let (_, world) = description(&self.notes, e, layout, true, frame);
            let mut drawn = None;
            world_box(&world, &mut drawn);
            if let Some([a, b, c, d]) = drawn {
                let bbox = &mut self.pieces[top].bbox;
                grow(bbox, a, b);
                grow(bbox, c, d);
            }
        }
        Ok(())
    }

    /// `weight` is how many times this visit stands for: the cells of the
    /// arrays around it that are recorded once instead of cell by cell.
    fn visit(
        &mut self,
        def: &BlockRecord,
        layout: &str,
        inherited: &str,
        parent: Option<usize>,
        frame: Frame,
        weight: usize,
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
            ) || self.linked.parts.contains(&id)
            {
                continue;
            }
            let (visible, layer) = shown(self.doc, e, inherited);
            if let EntityType::AttributeDefinition(attr) = e
                && attr.is_constant()
            {
                self.assembly.attribute(
                    Attribute::Constant(attr),
                    layer,
                    visible,
                    self.out.limits.max_blocks,
                );
            }
            let (kind, subtype) = annotation::names(e);
            let dxf = if kind == "MINSERT" { "INSERT" } else { kind };
            if parent.is_none() {
                self.tally(layout).stored += 1;
            }
            // A viewport shows the model whatever the state of its own layer:
            // drafters turn that layer off or freeze it to hide the border.
            if let (EntityType::Viewport(v), None) = (e, parent)
                && !self.in_model
                && self.stated
                && let Some(mut view) = compose::View::new(v, layout, handle(id))
            {
                view.border_hidden = !visible;
                self.views.push(view);
            }
            if !visible {
                *self.hidden.entry(layer.to_owned()).or_default() += 1;
                continue;
            }
            if parent.is_some() && !template(e) {
                self.inside = self.inside.saturating_add(weight);
            }
            if parent.is_none() {
                let t = self.tally(layout);
                t.shown += 1;
                *t.types.entry(dxf.to_owned()).or_default() += 1;
                *t.layers
                    .entry(layer.to_owned())
                    .or_default()
                    .entry(dxf.to_owned())
                    .or_default() += 1;
            }
            let (mut rows, mut cols) = if let EntityType::Insert(ins) = e {
                (ins.row_count.max(1), ins.column_count.max(1))
            } else {
                (1, 1)
            };
            let array = (rows, cols);
            let cells = usize::from(rows) * usize::from(cols);
            if cells > ARRAY_CELLS {
                self.warn(format!(
                    "Array {} of {rows} × {cols} placements is recorded once; its cells are not expanded",
                    handle(id)
                ));
                (rows, cols) = (1, 1);
            }
            let first = self.pieces.len();
            for r in 0..rows {
                for c in 0..cols {
                    let index = self.occurrences.len() + 1;
                    self.visited += 1;
                    if self.visited > self.out.limits.max_blocks {
                        return Err(Error::Limit("max_blocks", self.out.limits.max_blocks));
                    }
                    // Past `OBJECTS`, an object adds to the counts only.
                    let keep = index <= OBJECTS && !self.counting;
                    self.counted += usize::from(index > OBJECTS);
                    let repeat = r > 0 || c > 0;
                    *self.counts.entry(subtype.to_owned()).or_default() += 1;
                    if !keep && parent.is_some() {
                        let place = Place {
                            layout,
                            layer,
                            frame,
                            cell: (r, c),
                            cells: (array != (rows, cols), cells),
                            parent: index,
                            weight,
                        };
                        self.count_only(e, place)?;
                        continue;
                    }
                    let mut source = Source::Cad {
                        layout: layout.to_owned(),
                        layer: layer.to_owned(),
                        entity: match e {
                            EntityType::Insert(_) => "INSERT",
                            _ => kind,
                        }
                        .to_owned(),
                        handle: Some(handle(id)),
                        block: parent.map(|_| def.name.clone()),
                        insert: parent,
                        element: index,
                    };
                    let definition = (!def.name.is_empty()).then_some(def.name.as_str());
                    let mut occurrence = json!({"id":index,"definition":definition,"handle":handle(id),"kind":kind,
                    "parent":parent,"layout":layout,"layer":layer});
                    if subtype != kind {
                        occurrence["subtype"] = json!(subtype);
                    }
                    let mut piece = Piece {
                        occurrence: index - 1,
                        layout: layout.to_owned(),
                        layer: layer.to_owned(),
                        kind: dxf.to_owned(),
                        model: self.in_model,
                        source: source.clone(),
                        reading: None,
                        record: vec![],
                        blocks: None,
                        record_block: None,
                        same_as: repeat.then_some(first),
                        bbox: None,
                    };
                    if let EntityType::Insert(ins) = e {
                        let name = &ins.block_name;
                        let child = self.doc.block_records.get(name);
                        let origin = child.map_or(V::new(0., 0., 0.), |v| v.base_point);
                        let next = frame.insert(ins, origin, r, c);
                        occurrence["block"] = json!(name);
                        occurrence["transform"] = json!(next.matrix());
                        occurrence["array"] =
                            json!({"row":r+1,"column":c+1,"rows":rows,"columns":cols});
                        if array != (rows, cols) {
                            occurrence["array"]["stored_rows"] = json!(array.0);
                            occurrence["array"]["stored_columns"] = json!(array.1);
                        }
                        if let Source::Cad { block, insert, .. } = &mut source {
                            *block = Some(name.clone());
                            *insert = Some(index);
                        }
                        piece.source = source.clone();
                        let dynamic = self.notes.dynamic(ins);
                        if let Some(source) = &dynamic {
                            occurrence["dynamic"] = source.json();
                        }
                        if !repeat {
                            // An array places its block once in each cell.
                            let placed = weight.saturating_mul(cells);
                            *self.placements.entry(name.clone()).or_default() += placed;
                            *self.inserts.entry(name.clone()).or_default() += weight;
                            self.placed_on
                                .entry(name.clone())
                                .or_insert_with(|| layer.to_owned());
                            if parent.is_none() {
                                let t = self.tally(layout);
                                *t.blocks.entry(name.clone()).or_default() += placed;
                                *t.inserts.entry(name.clone()).or_default() += 1;
                            }
                        }
                        let mut attributes = vec![];
                        let mut shown_attributes = vec![];
                        let mut reading = Reading {
                            lines: vec![],
                            table: None,
                            at: [0., 0.],
                            offset: None,
                            size: [0., 0.],
                            height: 0.,
                            titles: vec![],
                            title_heights: vec![],
                            notes: None,
                            parts: vec![],
                        };
                        let scale = frame.direction(V::new(0., 1., 0.)).length();
                        if keep {
                            self.assembly.begin(index, &occurrence, child);
                        }
                        for attr in &ins.attributes {
                            let (visible, actual) = attribute_shown(self.doc, attr, layer);
                            if keep {
                                self.assembly.attribute(
                                    Attribute::Attached(attr),
                                    actual,
                                    visible,
                                    self.out.limits.max_blocks,
                                );
                            }
                            if !visible || !keep {
                                *self.counts.entry("ATTRIB".into()).or_default() +=
                                    usize::from(visible);
                                continue;
                            }
                            let value = attr.get_value();
                            let text = self.notes.attribute(attr);
                            if text.trim().is_empty() {
                                continue;
                            }
                            if !repeat {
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
                                let p = frame.point(attr.insertion_point);
                                let h = attr.height * scale;
                                let w = text.chars().count() as f64 * h * 0.6;
                                if reading.lines.is_empty() {
                                    reading.at = [p.x, p.y];
                                    reading.size = [w, h];
                                    reading.height = h;
                                } else {
                                    // The box of all attribute values of the placement.
                                    let [x0, y0] = reading.at;
                                    let [x1, y1] = [x0 + reading.size[0], y0 + reading.size[1]];
                                    let (a, b) = (x0.min(p.x), y0.min(p.y));
                                    let (c2, d) = (x1.max(p.x + w), y1.max(p.y + h));
                                    reading.at = [a, b];
                                    reading.size = [c2 - a, d - b];
                                    reading.height = reading.height.max(h);
                                }
                                reading
                                    .lines
                                    .push((format!("{} = {}", attr.tag, text), loc));
                                reading
                                    .parts
                                    .push((text.clone(), [p.x, p.y, p.x + w, p.y + h]));
                                reading.titles.push(text.clone());
                                reading.title_heights.push(h);
                            }
                            if !repeat {
                                shown_attributes.push((
                                    format!("attribute_{}", handle(attr.common.handle)),
                                    json!({"tag":attr.tag,"value":value}),
                                ));
                            }
                            attributes.push(json!({"handle":handle(attr.common.handle),"tag":attr.tag,"value":value,"layer":actual}));
                            if text != value {
                                attributes.last_mut().unwrap()["text"] = json!(text);
                            }
                            *self.counts.entry("ATTRIB".into()).or_default() += 1;
                        }
                        occurrence["attributes"] = Value::Array(attributes);
                        if !reading.lines.is_empty() {
                            // The values of one placement are one text under its block name,
                            // so that no search or chunk can part them.
                            let values = reading.lines.iter().map(|(t, _)| t.as_str());
                            let text = std::iter::once(format!("Block {name}"))
                                .chain(values.map(str::to_owned))
                                .collect::<Vec<_>>()
                                .join("\n");
                            reading.lines = vec![(text, source.clone())];
                            piece.reading = Some(reading);
                        }
                        if parent.is_none() && !repeat {
                            let mut extra = annotation::placement(child, dynamic.as_ref());
                            // The size of what the block draws, in its own axes, as placed.
                            if let Some([x0, y0, x1, y1]) = self.block_size(name) {
                                let w = (x1 - x0) * ins.x_scale().abs();
                                let h = (y1 - y0) * ins.y_scale().abs();
                                extra
                                    .push(("size".into(), json!([record::num(w), record::num(h)])));
                            }
                            extra.append(&mut shown_attributes);
                            (piece.record, piece.bbox) =
                                self.record(e, (layout, layer), None, &Value::Null, extra);
                        }
                        let outer = self.top;
                        if keep {
                            self.pieces.push(piece);
                            self.occurrences.push(occurrence);
                            // A top-level placement spans what its block draws.
                            if parent.is_none() {
                                self.top = Some(self.pieces.len() - 1);
                            }
                        } else {
                            self.top = None;
                        }
                        match child {
                            Some(rec) if annotation::external(rec) => {
                                self.warn(format!("External reference {name} not loaded"))
                            }
                            Some(rec) => {
                                // Cells that are not expanded are counted in the visit.
                                let unexpanded = if array == (rows, cols) { 1 } else { cells };
                                let weight = weight.saturating_mul(unexpanded);
                                // Only placements inside blocks multiply: a
                                // placement the file writes at the top is one
                                // object of its own, bound by `OBJECTS`.
                                let counting = parent.is_some() && {
                                    let placed = self.expanded.entry(name.clone()).or_default();
                                    *placed += 1;
                                    *placed > PLACEMENTS_KEPT
                                };
                                if counting {
                                    *self.unkept.entry(name.clone()).or_default() += 1;
                                }
                                let was = std::mem::replace(&mut self.counting, counting);
                                self.visit(rec, layout, layer, Some(index), next, weight)?;
                                self.counting = was;
                            }
                            None => self.warn(format!("Unresolved block {name}")),
                        }
                        self.top = outer;
                        if keep {
                            self.assembly.end();
                        }
                        continue;
                    }
                    let (mut text, world) =
                        description(&self.notes, e, layout, parent.is_some(), frame);
                    // A text set in columns reads on through the columns stored apart.
                    if let Some(columns) = self.linked.columns.get(&id) {
                        let mut handles = vec![];
                        for &part in columns {
                            if let Some(EntityType::MText(t)) = self.doc.get_entity(part) {
                                text.push('\n');
                                text.push_str(&self.notes.paragraph(&t.value, &t.style));
                                handles.push(handle(part));
                            }
                        }
                        occurrence["columns"] = json!(handles);
                    }
                    let text = text.trim();
                    let mut table = None;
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
                                        .map(|x| {
                                            annotation::formatted(t.cell_text(y, x).unwrap_or(""))
                                        })
                                        .collect()
                                })
                                .collect();
                            let p = frame.point(t.insertion_point);
                            table = Some(((fields, spans, source.clone()), [p.x, p.y]));
                        }
                    }
                    let shows_text = reads(e) && !text.is_empty();
                    if let Some((grid, at)) = table {
                        piece.reading = Some(Reading {
                            lines: vec![],
                            table: Some(grid),
                            at,
                            offset: None,
                            size: [0., 0.],
                            height: 0.,
                            titles: vec![],
                            title_heights: vec![],
                            notes: None,
                            parts: vec![],
                        });
                    } else if shows_text
                        && let Some((at, offset, size, height)) = self.seat(e, text, &world, frame)
                    {
                        let (lines, notes) = text_lines(e, text, &source);
                        piece.reading = Some(Reading {
                            lines,
                            table: None,
                            at,
                            offset,
                            size,
                            height,
                            titles: vec![text.split_whitespace().collect::<Vec<_>>().join(" ")],
                            title_heights: vec![height],
                            notes,
                            parts: vec![],
                        });
                    } else if shows_text {
                        // A text without a known place still reads, at the origin.
                        let (lines, notes) = text_lines(e, text, &source);
                        piece.reading = Some(Reading {
                            lines,
                            table: None,
                            at: [0., 0.],
                            offset: None,
                            size: [0., 0.],
                            height: 0.,
                            titles: vec![],
                            title_heights: vec![],
                            notes,
                            parts: vec![],
                        });
                    }
                    let mut exact = None;
                    if shape::reach(e, &frame, &mut exact)
                        && let Some([a, b, c, d]) = exact
                    {
                        let t = self.tally(layout);
                        grow(&mut t.drawn, a, b);
                        grow(&mut t.drawn, c, d);
                        let on = t.layer_drawn.entry(layer.to_owned()).or_default();
                        grow(on, a, b);
                        grow(on, c, d);
                        if matches!(e, EntityType::Spline(_)) {
                            t.sampled = true;
                            t.sampled_layers.insert(layer.to_owned());
                        }
                        if parent.is_none()
                            && !repeat
                            && let Some(found) = shape::shape(e)
                        {
                            *t.shapes.entry(layer.to_owned()).or_default() += 1;
                            t.equal.entry(layer.to_owned()).or_default().add(found);
                        }
                    }
                    if keep
                        && matches!(
                            e,
                            EntityType::Line(_)
                                | EntityType::LwPolyline(_)
                                | EntityType::Polyline2D(_)
                        )
                    {
                        let mut found = vec![];
                        grid::rules(e, &frame, &mut found);
                        let id = self.doc.layers.get(layer).map(|l| l.handle.value());
                        let rules = self.rules.entry(layout.to_owned()).or_default();
                        if !rules.full {
                            rules.lines.extend(found.into_iter().map(|r| (r, id)));
                            if rules.lines.len() > grid::RULES {
                                *rules = Rules {
                                    lines: vec![],
                                    full: true,
                                };
                            }
                        }
                    }
                    let mut drawn = None;
                    world_box(&world, &mut drawn);
                    if parent.is_none() && !repeat {
                        let shown = shows_text.then_some(text);
                        let (record, bbox) = self.record(e, (layout, layer), shown, &world, vec![]);
                        piece.record = record;
                        if let Some([a, b, c, d]) = bbox {
                            grow(&mut drawn, a, b);
                            grow(&mut drawn, c, d);
                        }
                        piece.bbox = drawn;
                    } else if let (Some(top), Some([a, b, c, d])) = (self.top, drawn) {
                        let bbox = &mut self.pieces[top].bbox;
                        grow(bbox, a, b);
                        grow(bbox, c, d);
                    }
                    if !keep {
                        continue;
                    }
                    if !world.is_null() {
                        occurrence["world"] = world;
                    }
                    self.pieces.push(piece);
                    self.occurrences.push(occurrence);
                }
            }
        }
        self.stack.remove(&def.handle.value());
        Ok(())
    }

    /// A drawing that places nothing: its georeference, and why nothing is
    /// shown. Its overview and definitions are composed like any drawing's.
    fn unplaced(&mut self, stats: &acadrust::ReadStats) -> Result<()> {
        let defined = self.doc.block_records.iter().any(|d| {
            !d.is_model_space()
                && !d.is_paper_space()
                && !d.entity_handles.is_empty()
                && !d.name.starts_with('*')
                && !d.name.is_empty()
        });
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
        let georeferenced = !geo.is_empty();
        for (id, v) in geo {
            let mut item =
                json!({"kind":"geodata","handle":handle(*id),"design_point":xyz(v.design_point)});
            if v.version >= 2 {
                item["reference_point"] = json!(xyz(v.reference_point));
            }
            crate::data::record(self.out, &item.to_string(), Source::Document, "json")?;
        }
        if !defined && !georeferenced {
            self.out.warn(annotation::nothing_shown(
                &self.hidden,
                self.partial || stats.skipped_source_records > 0,
            ));
        }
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
        // The file can bind its objects otherwise than the decoder places
        // them; then its own binding is read, and an object that nothing
        // binds is read without a sheet.
        let plan = self.plan(&roots, encoding, bytes);
        let Some(plan) = plan else {
            for def in roots {
                let (layout, tab) = match binding::held_layout(self.doc, def) {
                    Some((name, tab)) => (name, tab),
                    None if def.is_model_space() => ("Model".to_owned(), 0),
                    None => (def.name.clone(), i16::MAX),
                };
                let mut restored = None;
                if def.is_model_space() && def.entity_handles.is_empty() && encoding == "ascii_dxf"
                {
                    let mut model = def.clone();
                    model.entity_handles = declared_model(bytes)
                        .into_iter()
                        .filter(|h| self.doc.get_entity(*h).is_some())
                        .collect();
                    if !model.entity_handles.is_empty() {
                        self.out.warn(
                            "Model placement recovered from explicit DXF entity handles.".into(),
                        );
                        self.out.field("cad_placement_recovered", true);
                        restored = Some(model);
                    }
                }
                self.space(restored.as_ref().unwrap_or(def), &layout, tab)?;
            }
            return self.finish(stats, encoding, version, bytes);
        };
        // The first root of each name, by its name in lower case.
        let by_name: HashMap<String, &BlockRecord> = roots
            .iter()
            .rev()
            .map(|r| (r.name.to_ascii_lowercase(), *r))
            .collect();
        for placed in &plan.spaces {
            let held = by_name.get(&placed.space.to_ascii_lowercase()).copied();
            // A space the decoder does not hold is read under the name the
            // file gives its block.
            let mut def = match held {
                Some(def) => def.clone(),
                None => BlockRecord::new(placed.space.clone()),
            };
            let layout = placed
                .layout
                .clone()
                .or_else(|| held.and_then(|d| binding::held_layout(self.doc, d)));
            let (layout, tab) = match layout {
                Some(found) => found,
                None if def.is_model_space() => ("Model".to_owned(), 0),
                None => (def.name.clone(), i16::MAX),
            };
            def.entity_handles = placed.handles.clone();
            self.space(&def, &layout, tab)?;
        }
        if !plan.unplaced.is_empty() {
            let mut def = BlockRecord::new(String::new());
            def.entity_handles = plan.unplaced.clone();
            self.stated = false;
            self.space(&def, binding::NOT_STATED, i16::MAX)?;
            self.stated = true;
        }
        self.finish(stats, encoding, version, bytes)
    }

    /// How the file binds its objects, when that is not how the decoder
    /// places them, with a notice for each kind of difference.
    fn plan(
        &mut self,
        roots: &[&BlockRecord],
        encoding: &str,
        bytes: &[u8],
    ) -> Option<binding::Plan> {
        if encoding == "ascii_dxf" {
            let stored = binding::scan(bytes);
            if let Some(plan) = stored.plan(self.doc, roots) {
                let (n, them) = counted(plan.moved, "them", "it");
                self.out.warn(format!(
                    "The place of {n} is where the file binds {them}, not where the decoder holds {them}: read as the file binds {them}."
                ));
                if stored.unnamed > 0 {
                    let (n, flag) = counted(
                        stored.unnamed,
                        "their paper-space flags place them",
                        "its paper-space flag places it",
                    );
                    self.out.warn(format!(
                        "The owner of {n} is a handle that names no block record, not a space: read as {flag}."
                    ));
                }
                if !plan.unplaced.is_empty() {
                    let (n, what) = counted(
                        plan.unplaced.len(),
                        "objects whose sheet is",
                        "an object whose sheet is",
                    );
                    self.out.warn(format!(
                        "The owner of {n} is a space that the paper-space flag or the block contradicts, not one the file proves: read as {what} not stated."
                    ));
                }
                return Some(plan);
            }
            if stored.usable() {
                return None;
            }
        }
        // Without a binding of the file's own, as in a DWG, an object whose
        // owner is not the space that holds it stands in no proved space.
        let unfit = binding::unfitting(self.doc, roots);
        if unfit.is_empty() {
            return None;
        }
        let (n, what) = counted(
            unfit.len(),
            "objects whose sheet is",
            "an object whose sheet is",
        );
        let (_, them) = counted(unfit.len(), "them", "it");
        self.out.warn(format!(
            "The owner of {n} is another record, not the model space or sheet that the decoder places {them} in: read as {what} not stated."
        ));
        let spaces = roots
            .iter()
            .map(|def| binding::Placed {
                space: def.name.clone(),
                layout: binding::held_layout(self.doc, def),
                handles: def
                    .entity_handles
                    .iter()
                    .filter(|h| !unfit.contains(h))
                    .copied()
                    .collect(),
            })
            .collect();
        let mut unplaced: Vec<_> = roots
            .iter()
            .flat_map(|def| def.entity_handles.iter().filter(|h| unfit.contains(h)))
            .copied()
            .collect();
        let mut seen = HashSet::new();
        unplaced.retain(|h| seen.insert(*h));
        let moved = unplaced.len();
        Some(binding::Plan {
            spaces,
            unplaced,
            moved,
        })
    }

    /// Visit one space, model space or a sheet, as one layout.
    fn space(&mut self, def: &BlockRecord, layout: &str, tab: i16) -> Result<()> {
        let kind = if !self.stated {
            compose::Space::NotStated
        } else if def.is_model_space() {
            compose::Space::Model
        } else {
            compose::Space::Paper
        };
        let model = (kind != compose::Space::NotStated).then_some(def.is_model_space());
        let definition = (kind != compose::Space::NotStated).then_some(def.name.as_str());
        self.layouts
            .push(json!({"name":layout,"definition":definition,"model_space":model}));
        self.layout_order.push((layout.to_owned(), kind, tab));
        self.in_model = kind == compose::Space::Model;
        self.visit(def, layout, "0", None, Frame::identity(), 1)?;
        self.assembly.finish_layout(definition, model, layout);
        Ok(())
    }

    fn finish(
        mut self,
        stats: &acadrust::ReadStats,
        encoding: &str,
        version: &str,
        bytes: &[u8],
    ) -> Result<()> {
        if stats.skipped_source_records > 0 || stats.recovered_errors > 0 || !stats.stream_completed
        {
            self.warn(format!(
                "Partial CAD read: {} skipped records, {} recovered errors",
                stats.skipped_source_records, stats.recovered_errors
            ));
        }
        let assigned = if self.positions {
            self.occurrences.len()
        } else if encoding == "ascii_dxf"
            && version != EARLY
            && (version == UNSTATED || self.doc.version < DxfVersion::AC1012)
        {
            let stored = stored_handles(bytes);
            let assigned = self.occurrences.iter().filter(|item| {
                let id = item["handle"].as_str().unwrap_or_default();
                u64::from_str_radix(id, 16).is_ok_and(|id| !stored.contains(&id))
            });
            assigned.count()
        } else {
            0
        };
        if assigned > 0 {
            let source = if self.positions {
                "the hexadecimal positions of their records in the file"
            } else {
                "numbers assigned by the reader"
            };
            self.out.field("cad_assigned_handles", assigned);
            self.out.warn(format!(
                "{assigned} of {} placed entities have no handle in the file. Their handles are {source}.",
                self.occurrences.len()
            ));
        }
        let units = self.doc.header.insertion_units.to_string();
        self.out.field("cad_units", super::dxf::units(&units));
        self.out.field("cad_unit_code", units);
        self.out.field("cad_version", version);
        self.out.field("cad_entities", json!(self.counts));
        let hidden: usize = self.hidden.values().sum();
        if hidden > 0 {
            self.out.field("cad_hidden_entities", hidden);
        }
        self.out.field(
            "cad_scope",
            "drawing definitions and visible placements; external drawings are not opened",
        );
        self.reach_blocks();
        let tables_only = (encoding == "ascii_dxf"
            && stats.output_entities == 0
            && (stats.recovered_errors > 0 || !stats.stream_completed))
            .then_some(bytes);
        self.compose(version, tables_only)?;
        if self.occurrences.is_empty() {
            self.unplaced(stats)?;
        }
        // Each occurrence names the blocks that write it.
        for i in 0..self.pieces.len() {
            let p = &self.pieces[i];
            let own = p.blocks.or(p.record_block.map(|b| [b, b + 1]));
            let range = own.or_else(|| {
                p.same_as.and_then(|f| {
                    let f = &self.pieces[f];
                    f.blocks.or(f.record_block.map(|b| [b, b + 1]))
                })
            });
            let occurrence = &mut self.occurrences[p.occurrence];
            occurrence["blocks"] = json!(range.unwrap_or([0, 0]));
            if let (Some(record), Some(_)) = (p.record_block, p.blocks) {
                occurrence["record"] = json!(record);
            }
        }
        if self.assembly.truncated {
            self.warn("CAD assembly attributes truncated at max_blocks".into());
        }
        if self.notes.truncated.get() {
            self.warn("Dynamic block names and proxy text truncated at the work limit".into());
        }
        if self.counted > 0 {
            self.warn(format!(
                "{} objects past the first {OBJECTS} are counted, not listed; doc.cad keeps the first {OBJECTS} and no native model",
                self.counted
            ));
            self.partial = true;
        }
        if !self.unkept.is_empty() {
            let further: usize = self.unkept.values().sum();
            let mut names: Vec<&str> = self.unkept.keys().take(8).map(String::as_str).collect();
            if self.unkept.len() > names.len() {
                names.push("…");
            }
            self.warn(format!(
                "Blocks placed more than {PLACEMENTS_KEPT} times inside other blocks keep the members of their first {PLACEMENTS_KEPT} such placements; the members of {further} further placements are counted, not kept: {}",
                names.join(", ")
            ));
            self.partial = true;
        }
        if self.partial {
            self.out.field("incomplete", true)
        }
        self.pieces = vec![];
        // Preserve the decoder model separately. Its coordinates are definition-local.
        let limit = self.out.limits.max_output_bytes;
        let native = if self.counted > 0 {
            Value::Null
        } else if let Some(plain) = fits(self.doc, limit)? {
            self.out.doc.plain_model = plain;
            // The decoder keeps objects in randomly seeded hash maps. Their
            // keys must not change the bytes of a drawing between two reads.
            let mut native = serde_json::to_value(self.doc).map_err(invalid)?;
            order_maps(&mut native);
            native
        } else {
            self.warn(format!(
                "doc.cad keeps no native model: written as JSON it passes max_output_bytes ({limit})"
            ));
            Value::Null
        };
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

/// Whether the decoder's model of a drawing, written as JSON, stays within
/// `limit` bytes. The model holds the binary data of solids, pictures and
/// proxies as arrays of numbers, so its JSON can be many times the size of the
/// file and its value about ten times its JSON: 38 MB of DWG gave 297 MB and
/// then 2.6 GB. Like the text, it is output, and the same limit bounds it. The
/// count stops at the limit, so a large model costs no more than that.
///
/// A model that fits also tells whether it is plain: no name and no text in it
/// has a sign that no viewer shows.
fn fits(doc: &CadDocument, limit: usize) -> Result<Option<bool>> {
    use std::io::{Error, ErrorKind, Result, Write};
    struct Count(usize, usize);
    impl Write for Count {
        #[inline]
        fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
            self.0 += bytes.len();
            match self.0 > self.1 {
                true => Err(Error::from(ErrorKind::FileTooLarge)),
                false => Ok(()),
            }
        }
        fn write(&mut self, bytes: &[u8]) -> Result<usize> {
            self.write_all(bytes).map(|()| bytes.len())
        }
        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }
    /// Names and texts come here, but for the characters that JSON escapes, which are all ASCII.
    struct Look<'a>(&'a Cell<bool>);
    impl serde_json::ser::Formatter for Look<'_> {
        #[inline]
        fn write_string_fragment<W: ?Sized + Write>(
            &mut self,
            writer: &mut W,
            text: &str,
        ) -> Result<()> {
            if silent::may_have(text) {
                self.0.set(false);
            }
            writer.write_all(text.as_bytes())
        }
    }
    let mut count = Count(0, limit);
    let plain = Cell::new(true);
    let mut json = serde_json::Serializer::with_formatter(&mut count, Look(&plain));
    match doc.serialize(&mut json) {
        Ok(()) => Ok(Some(plain.get())),
        Err(_) if count.0 > limit => Ok(None),
        Err(e) => Err(invalid(e)),
    }
}

/// acadrust uses maps to index model records by their decimal handles.
/// Preserve the field order of the records themselves, including arrays.
fn order_maps(native: &mut Value) {
    let Some(fields) = native.as_object_mut() else {
        return;
    };
    for (name, field) in fields {
        let Some(map) = field.as_object_mut() else {
            continue;
        };
        if name == "classes" {
            if let Some(Value::Object(index)) = map.get_mut("name_index") {
                index.sort_keys();
            }
        } else if map
            .keys()
            .next()
            .is_some_and(|key| key.parse::<u64>().is_ok())
        {
            map.sort_keys();
            if name == "objects" {
                for object in map.values_mut() {
                    if let Some(Value::Object(entries)) = object
                        .get_mut("SortEntitiesTable")
                        .and_then(|table| table.get_mut("entry_map"))
                    {
                        entries.sort_keys();
                    }
                }
            }
        }
    }
}

pub(super) fn parse(out: &mut Builder, bytes: Vec<u8>, label: Option<&str>) -> Result<()> {
    let max = out.limits.max_archive_bytes;
    let from_dwg = out.doc.metadata.format == Format::Dwg;
    let signature = legacy_cad::version(&bytes);
    let early = !from_dwg && bytes.starts_with(b"EXTENTS,");
    let legacy = from_dwg && legacy_cad::pre_r10(&bytes);
    let dwg = from_dwg && !legacy;
    let normalized = if legacy {
        Some(legacy_cad::normalize(&bytes, label, max)?)
    } else if early {
        Some(legacy_cad::early_dxf(&bytes, max)?)
    } else {
        None
    };
    let (mut partial, mut positions) = (false, false);
    let mut bytes = match normalized {
        Some(drawing) => {
            out.field("cad_normalized_by", drawing.method);
            for warning in drawing.warnings {
                out.warn(warning);
            }
            (partial, positions) = (drawing.partial, drawing.positions);
            drawing.dxf
        }
        None => bytes,
    };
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
        return Err(legacy_cad::unreadable(&bytes));
    }
    let mut parsed = quietly(|| {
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
            repair::decode(&bytes, label)
        }
    });
    if !from_dwg
        && !early
        && !binary
        && let Some(fixed) = match &parsed {
            Ok(Ok(found)) if found.stats.stream_completed => None,
            Ok(Ok(found)) if found.stats.decoded_source_records > 0 => {
                repair::boundary(&bytes, &found.stats)
            }
            _ => repair::prepare(&bytes),
        }
        && let Ok(Ok(found)) = quietly(|| repair::decode(&fixed.bytes, label))
        && found.stats.has_usable_drawing_data()
    {
        out.warn(fixed.notice);
        partial = fixed.partial;
        bytes = fixed.bytes;
        parsed = Ok(Ok(found));
    }
    let parsed = parsed.map_err(|_| invalid("CAD decoder could not read drawing"))?;
    let outcome = match parsed {
        Ok(value) => value,
        Err(_) if !from_dwg && !early && !binary => {
            out.warn("DXF recovery: annotation stream only".to_string());
            out.field("incomplete", true);
            return super::dxf::parse(out, &bytes, label);
        }
        Err(e) if from_dwg => return Err(invalid(format!("DWG version {signature}: {e}"))),
        Err(e) => return Err(invalid(e)),
    };
    if !dwg && repair::empty(&outcome) {
        return Err(invalid("no DXF records decoded"));
    }
    let mut doc = outcome.document;
    if !from_dwg && !binary && !early && !outcome.stats.stream_completed {
        repair::unfinished(&mut doc, &outcome.stats, &bytes);
    }
    super::properties::drawing(out, &doc.summary_info);
    let version = if early {
        EARLY
    } else if from_dwg {
        &signature
    } else if binary {
        doc.version.as_str()
    } else {
        stated_version(&bytes).unwrap_or(UNSTATED)
    };
    let encoding = if from_dwg {
        "dwg"
    } else if binary {
        "binary_dxf"
    } else {
        "ascii_dxf"
    };
    let read = Read {
        encoding,
        version,
        bytes: &bytes,
        partial,
        positions,
    };
    read_document(out, &doc, &outcome.stats, read)
}

/// How a drawing was read: its encoding, the version it states, its bytes,
/// whether the decoder left part of it out, and whether its handles are the
/// positions of its records.
struct Read<'b> {
    encoding: &'b str,
    version: &'b str,
    bytes: &'b [u8],
    partial: bool,
    positions: bool,
}

fn read_document(
    out: &mut Builder,
    doc: &CadDocument,
    stats: &acadrust::ReadStats,
    read: Read<'_>,
) -> Result<()> {
    let Read {
        encoding,
        version,
        bytes,
        partial,
        positions,
    } = read;
    Drawing {
        doc,
        notes: Notes::new(doc),
        out,
        counts: BTreeMap::new(),
        hidden: BTreeMap::new(),
        occurrences: vec![],
        assembly: Assembly::default(),
        stack: HashSet::new(),
        layouts: vec![],
        partial,
        positions,
        pieces: vec![],
        tallies: BTreeMap::new(),
        placements: BTreeMap::new(),
        inserts: BTreeMap::new(),
        placed_on: BTreeMap::new(),
        reached: HashSet::new(),
        inside: 0,
        views: vec![],
        layout_order: vec![],
        in_model: false,
        stated: true,
        records_by_layout: HashMap::new(),
        views_by_layout: HashMap::new(),
        layout_objects: layout_objects(doc),
        lettering: lettering::Tally::default(),
        sizes: BTreeMap::new(),
        budget: MEASURED,
        visited: 0,
        counted: 0,
        expanded: HashMap::new(),
        unkept: BTreeMap::new(),
        counting: false,
        rules: BTreeMap::new(),
        stopped: false,
        top: None,
        linked: linked(doc),
        weightless: weightless(version),
    }
    .collect(stats, encoding, version, bytes)
}

#[cfg(test)]
mod annotation_tests;
#[cfg(test)]
mod assembly_tests;
#[cfg(test)]
mod binding_tests;
#[cfg(test)]
mod compose_tests;
#[cfg(test)]
mod leader_tests;
#[cfg(test)]
mod parts_tests;
#[cfg(test)]
mod repair_tests;
#[cfg(test)]
mod silent_tests;
#[cfg(test)]
mod visibility_tests;
