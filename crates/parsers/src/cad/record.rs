//! One record per object: the values the file stores, under the names DXF
//! gives them (ezdxf's `dxf` namespace uses the same ones), on one JSON line
//! together with the object's layout, layer, type and handle. A reader can
//! cite any value without looking elsewhere.
use acadrust::{
    EntityType, Vector3 as V,
    entities::{Dimension as D, Entity, EntityCommon},
    types::{Color, LineWeight},
};
use serde_json::{Map, Value, json};

/// Points listed on one line. A longer outline continues on further lines
/// that repeat the identity of the object.
pub(super) const POINTS_PER_LINE: usize = 64;
/// Points listed for one object. The rest stay in `doc.cad`.
pub(super) const POINTS_PER_OBJECT: usize = 1024;

/// Six decimals, the precision of a printed drawing value, and an integer
/// without a fraction. A number too large to round keeps its own form.
pub(super) fn num(x: f64) -> Value {
    if !x.is_finite() {
        return Value::Null;
    }
    if x.abs() >= 1e9 {
        return json!(x);
    }
    let r = (x * 1e6).round() / 1e6;
    if r == r.trunc() {
        json!(r as i64)
    } else {
        json!(r)
    }
}

pub(super) fn point(v: V) -> Value {
    json!([num(v.x), num(v.y), num(v.z)])
}

fn flat(x: f64, y: f64) -> Value {
    json!([num(x), num(y)])
}

fn degrees(radians: f64) -> Value {
    num(radians.to_degrees())
}

pub(super) fn color(c: &Color) -> Value {
    match c {
        Color::ByLayer => json!("ByLayer"),
        Color::ByBlock => json!("ByBlock"),
        Color::None => json!("None"),
        Color::Index(i) => json!(i),
        Color::Rgb { r, g, b } => json!(format!("#{r:02X}{g:02X}{b:02X}")),
    }
}

pub(super) fn lineweight(w: &LineWeight) -> Value {
    match w {
        LineWeight::ByLayer => json!("ByLayer"),
        LineWeight::ByBlock => json!("ByBlock"),
        LineWeight::Default => json!("Default"),
        LineWeight::Value(n) => json!(format!("{:.2} mm", f64::from(*n) / 100.)),
    }
}

pub(super) fn linetype(name: &str) -> Value {
    json!(if name.is_empty() { "ByLayer" } else { name })
}

/// Color, line type and line weight as stored on the object, named where
/// the code has a name.
pub(super) fn appearance(common: &EntityCommon, out: &mut Map<String, Value>) {
    out.insert("color".into(), color(&common.color));
    out.insert("linetype".into(), linetype(&common.linetype));
    out.insert("lineweight".into(), lineweight(&common.line_weight));
}

/// The length of a line, arc or polyline as drawn, unrounded: a total adds
/// these, never the rounded values of the records.
pub(super) fn length(e: &EntityType) -> Option<f64> {
    use EntityType::*;
    match e {
        Line(v) => Some((v.end - v.start).length()),
        Arc(v) => Some(v.radius * v.sweep_angle()),
        LwPolyline(v) => {
            let points: Vec<_> = v
                .vertices
                .iter()
                .map(|p| (p.location.x, p.location.y))
                .collect();
            let bulges: Vec<_> = v.vertices.iter().map(|p| p.bulge).collect();
            Some(outline_length(&points, &bulges, v.is_closed))
        }
        Polyline2D(v) => {
            let drawn = super::shape::drawn_2d(v);
            let points: Vec<_> = drawn.iter().map(|p| (p.location.x, p.location.y)).collect();
            let bulges: Vec<_> = drawn.iter().map(|p| p.bulge).collect();
            Some(outline_length(&points, &bulges, v.is_closed()))
        }
        Polyline3D(v) => {
            let drawn = super::shape::drawn_3d(v);
            let n = drawn.len();
            let open: f64 = drawn
                .windows(2)
                .map(|w| (w[1].position - w[0].position).length())
                .sum();
            let closing = if v.is_closed() && n > 1 {
                (drawn[0].position - drawn[n - 1].position).length()
            } else {
                0.
            };
            Some(open + closing)
        }
        _ => None,
    }
}

/// The length of an outline with arc segments, from its points and bulges.
pub(super) fn outline_length(points: &[(f64, f64)], bulges: &[f64], closed: bool) -> f64 {
    let n = points.len();
    if n < 2 {
        return 0.;
    }
    let segments = if closed { n } else { n - 1 };
    (0..segments)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            let chord = (b.0 - a.0).hypot(b.1 - a.1);
            let bulge = bulges.get(i).copied().unwrap_or(0.);
            if bulge.abs() < 1e-12 || !bulge.is_finite() {
                chord
            } else {
                // The included angle is 4·atan(bulge); the arc is chord·θ / (2·sin(θ/2)).
                let theta = 4. * bulge.atan();
                let half = (theta / 2.).sin();
                if half.abs() < 1e-12 {
                    chord
                } else {
                    (chord * theta / (2. * half)).abs()
                }
            }
        })
        .sum()
}

/// Points of an outline, as named fields `vertex_1` ... on lines of
/// [`POINTS_PER_LINE`]. The first line holds the scalar fields.
pub(super) struct Fields {
    pub scalars: Vec<(String, Value)>,
    pub points: Vec<(String, Value)>,
    /// Points the file stores beyond [`POINTS_PER_OBJECT`].
    pub omitted: usize,
}

impl Fields {
    fn new() -> Self {
        Self {
            scalars: vec![],
            points: vec![],
            omitted: 0,
        }
    }
    fn put(&mut self, key: &str, value: Value) {
        if !value.is_null() {
            self.scalars.push((key.to_owned(), value));
        }
    }
    fn list(&mut self, prefix: &str, values: impl ExactSizeIterator<Item = Value>) {
        let total = values.len();
        for (i, v) in values.take(POINTS_PER_OBJECT).enumerate() {
            self.points.push((format!("{prefix}_{}", i + 1), v));
        }
        self.omitted += total.saturating_sub(POINTS_PER_OBJECT);
    }
}

fn normal(f: &mut Fields, n: V) {
    if (n.x.abs() > 1e-12 || n.y.abs() > 1e-12) && n.length() > 0. {
        f.put("normal", point(n));
    }
}

/// Stored values of an object, by type. Texts give the stored string
/// (`text`) and, where codes change it, what the drawing shows (`shown`).
pub(super) fn fields(e: &EntityType, shown: Option<&str>) -> Fields {
    use EntityType::*;
    let mut f = Fields::new();
    let text = |f: &mut Fields, raw: &str| {
        f.put("text", json!(raw));
        if let Some(s) = shown
            && s != raw
        {
            f.put("shown", json!(s));
        }
    };
    match e {
        Line(v) => {
            f.put("start", point(v.start));
            f.put("end", point(v.end));
            f.put("length", num(length(e).unwrap_or(0.)));
        }
        Point(v) => f.put("location", point(v.location)),
        Circle(v) => {
            f.put("center", point(v.center));
            f.put("radius", num(v.radius));
            normal(&mut f, v.normal);
        }
        Arc(v) => {
            f.put("center", point(v.center));
            f.put("radius", num(v.radius));
            f.put("start_angle", degrees(v.start_angle));
            f.put("end_angle", degrees(v.end_angle));
            f.put("length", num(length(e).unwrap_or(0.)));
            normal(&mut f, v.normal);
        }
        Ellipse(v) => {
            f.put("center", point(v.center));
            f.put("major_axis", point(v.major_axis));
            f.put("ratio", num(v.minor_axis_ratio));
            f.put("start_param", num(v.start_parameter));
            f.put("end_param", num(v.end_parameter));
        }
        LwPolyline(v) => {
            let points: Vec<_> = v
                .vertices
                .iter()
                .map(|p| (p.location.x, p.location.y))
                .collect();
            let bulges: Vec<_> = v.vertices.iter().map(|p| p.bulge).collect();
            f.put("closed", json!(v.is_closed));
            f.put("vertex_count", json!(points.len()));
            f.put("length", num(length(e).unwrap_or(0.)));
            if v.elevation != 0. {
                f.put("elevation", num(v.elevation));
            }
            if v.constant_width != 0. {
                f.put("const_width", num(v.constant_width));
            }
            normal(&mut f, v.normal);
            f.list("vertex", points.iter().map(|&(x, y)| flat(x, y)));
            if bulges.iter().any(|b| *b != 0.) {
                f.list("bulge", bulges.iter().map(|&b| num(b)));
            }
        }
        Polyline2D(v) => {
            // The vertices drawn: a polyline fitted to a spline lists its curve,
            // not the frame it was fitted to.
            let drawn = super::shape::drawn_2d(v);
            let bulges: Vec<_> = drawn.iter().map(|p| p.bulge).collect();
            f.put("closed", json!(v.is_closed()));
            f.put("vertex_count", json!(drawn.len()));
            f.put("length", num(length(e).unwrap_or(0.)));
            if drawn.len() < v.vertices.len() {
                f.put("frame_vertices", json!(v.vertices.len() - drawn.len()));
            }
            normal(&mut f, v.normal);
            f.list("vertex", drawn.iter().map(|p| point(p.location)));
            if bulges.iter().any(|b| *b != 0.) {
                f.list("bulge", bulges.iter().map(|&b| num(b)));
            }
        }
        Polyline(v) => {
            f.put("closed", json!(v.is_closed()));
            f.put("vertex_count", json!(v.vertices.len()));
            f.list("vertex", v.vertices.iter().map(|p| point(p.location)));
        }
        Polyline3D(v) => {
            let drawn = super::shape::drawn_3d(v);
            f.put("closed", json!(v.is_closed()));
            f.put("vertex_count", json!(drawn.len()));
            f.put("length", num(length(e).unwrap_or(0.)));
            if drawn.len() < v.vertices.len() {
                f.put("frame_vertices", json!(v.vertices.len() - drawn.len()));
            }
            f.list("vertex", drawn.iter().map(|p| point(p.position)));
        }
        // Meshes are stored as POLYLINE (polyface and polygon mesh) or MESH:
        // their counts, then their vertices like the points of an outline.
        PolyfaceMesh(v) => {
            f.put("vertex_count", json!(v.vertices.len()));
            f.put("face_count", json!(v.faces.len()));
            f.list("vertex", v.vertices.iter().map(|p| point(p.location)));
        }
        PolygonMesh(v) => {
            f.put("m_count", json!(v.m_vertex_count));
            f.put("n_count", json!(v.n_vertex_count));
            f.put("m_closed", json!(v.is_closed_m()));
            f.put("n_closed", json!(v.is_closed_n()));
            f.put("vertex_count", json!(v.vertices.len()));
            f.list("vertex", v.vertices.iter().map(|p| point(p.location)));
        }
        Mesh(v) => {
            f.put("subdivision_levels", json!(v.subdivision_level));
            f.put("vertex_count", json!(v.vertices.len()));
            f.put("face_count", json!(v.faces.len()));
            f.put("edge_count", json!(v.edges.len()));
            f.list("vertex", v.vertices.iter().map(|p| point(*p)));
        }
        Spline(v) => {
            f.put("degree", json!(v.degree));
            f.put("closed", json!(v.flags.closed));
            f.put("control_count", json!(v.control_points.len()));
            f.put("fit_count", json!(v.fit_points.len()));
            f.list("control", v.control_points.iter().map(|p| point(*p)));
            f.list("fit", v.fit_points.iter().map(|p| point(*p)));
        }
        Text(v) => {
            text(&mut f, &v.value);
            f.put("insert", point(v.insertion_point));
            f.put("height", num(v.height));
            f.put("rotation", degrees(v.rotation));
            f.put("style", json!(v.style));
            normal(&mut f, v.normal);
        }
        MText(v) => {
            text(&mut f, &v.value);
            f.put("insert", point(v.insertion_point));
            f.put("char_height", num(v.height));
            f.put("rotation", degrees(v.rotation));
            if v.rectangle_width > 0. {
                f.put("width", num(v.rectangle_width));
            }
            f.put("style", json!(v.style));
        }
        AttributeDefinition(v) => {
            f.put("tag", json!(v.tag));
            f.put("prompt", json!(v.prompt));
            f.put("default", json!(v.default_value));
            f.put("insert", point(v.insertion_point));
            f.put("height", num(v.height));
        }
        Insert(v) => {
            f.put("name", json!(v.block_name));
            f.put("insert", point(v.insert_point));
            f.put(
                "scale",
                json!([num(v.x_scale()), num(v.y_scale()), num(v.z_scale())]),
            );
            f.put("rotation", degrees(v.rotation));
            if v.row_count > 1 || v.column_count > 1 {
                f.put("rows", json!(v.row_count));
                f.put("columns", json!(v.column_count));
                f.put("row_spacing", num(v.row_spacing));
                f.put("column_spacing", num(v.column_spacing));
            }
            normal(&mut f, v.normal);
        }
        Dimension(v) => {
            let base = v.base();
            f.put("dimtype", json!(e.entity_type()));
            if let Some(what) = super::annotation::measures(v) {
                f.put("measures", json!(what));
            }
            // The points it measures, under their DXF names: defpoint (10),
            // defpoint2 (13), defpoint3 (14), defpoint4 (15), defpoint5 (16).
            let mut at = |key: &str, p: V| f.put(key, point(p));
            match v.as_ref() {
                D::Linear(d) => {
                    at("defpoint", d.definition_point);
                    at("defpoint2", d.first_point);
                    at("defpoint3", d.second_point);
                    f.put("angle", degrees(d.rotation));
                }
                D::Aligned(d) => {
                    at("defpoint", d.definition_point);
                    at("defpoint2", d.first_point);
                    at("defpoint3", d.second_point);
                }
                // The centre, then the point on the curve.
                D::Radius(d) => {
                    at("defpoint", d.angle_vertex);
                    at("defpoint4", d.definition_point);
                }
                // The two ends of the measured chord.
                D::Diameter(d) => {
                    at("defpoint", d.definition_point);
                    at("defpoint4", d.angle_vertex);
                }
                D::Angular2Ln(d) => {
                    at("defpoint", d.definition_point);
                    at("defpoint2", d.first_point);
                    at("defpoint3", d.second_point);
                    at("defpoint4", d.angle_vertex);
                    at("defpoint5", d.dimension_arc);
                }
                D::Angular3Pt(d) => {
                    at("defpoint", d.definition_point);
                    at("defpoint2", d.first_point);
                    at("defpoint3", d.second_point);
                    at("defpoint4", d.angle_vertex);
                }
                D::Ordinate(d) => {
                    at("defpoint", d.definition_point);
                    at("defpoint2", d.feature_location);
                    at("defpoint3", d.leader_endpoint);
                    f.put(
                        "ordinate",
                        json!(if d.is_ordinate_type_x { "x" } else { "y" }),
                    );
                }
                _ => at("defpoint", base.definition_point),
            }
            f.put("text_midpoint", point(base.text_middle_point));
            f.put("measurement", num(v.measurement()));
            if let Some(raw) = base.text_override().filter(|t| !t.is_empty()) {
                text(&mut f, raw);
            } else if let Some(s) = shown {
                f.put("shown", json!(s));
            }
            f.put("dimstyle", json!(base.style_name));
            f.put("geometry", json!(base.block_name));
        }
        Hatch(v) => {
            f.put("pattern_name", json!(v.pattern.name));
            f.put("solid_fill", json!(v.is_solid));
            f.put("paths", json!(v.paths.len()));
        }
        Leader(v) => {
            f.put("vertex_count", json!(v.vertices.len()));
            f.list("vertex", v.vertices.iter().map(|p| point(*p)));
        }
        Solid(v) => {
            f.list(
                "vertex",
                [
                    v.first_corner,
                    v.second_corner,
                    v.third_corner,
                    v.fourth_corner,
                ]
                .into_iter()
                .map(point),
            );
        }
        Face3D(v) => {
            f.list(
                "vertex",
                [
                    v.first_corner,
                    v.second_corner,
                    v.third_corner,
                    v.fourth_corner,
                ]
                .into_iter()
                .map(point),
            );
        }
        Viewport(v) => {
            f.put("id", json!(v.id));
            f.put("center", point(v.center));
            f.put("width", num(v.width));
            f.put("height", num(v.height));
            f.put("view_center", point(v.view_center));
            f.put("view_target", point(v.view_target));
            f.put("view_height", num(v.view_height));
        }
        _ => {
            if let Some(s) = shown {
                f.put("shown", json!(s));
            }
        }
    }
    f
}

/// The lines of one record. Each repeats the identity, so a line cut off a
/// long outline is still a complete statement about the same object.
pub(super) fn lines(identity: &Map<String, Value>, f: Fields) -> Vec<String> {
    let mut first = identity.clone();
    first.extend(f.scalars);
    let mut points = f.points.into_iter().peekable();
    let mut out = vec![];
    let mut line = first;
    let mut n = 0;
    while let Some((key, value)) = points.next() {
        line.insert(key, value);
        n += 1;
        if n == POINTS_PER_LINE && points.peek().is_some() {
            out.push(Value::Object(std::mem::replace(&mut line, identity.clone())).to_string());
            n = 0;
        }
    }
    if f.omitted > 0 {
        line.insert("points_not_listed".into(), json!(f.omitted));
    }
    out.push(Value::Object(line).to_string());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_keep_six_decimals_and_huge_values() {
        assert_eq!(num(1.0).to_string(), "1");
        assert_eq!(num(-0.0000001).to_string(), "0");
        assert_eq!(num(5821.14044208768).to_string(), "5821.140442");
        assert_eq!(num(1e300).to_string(), "1e+300");
        assert_eq!(num(f64::NAN), Value::Null);
        assert_eq!(num(f64::INFINITY), Value::Null);
    }

    #[test]
    fn bulges_measure_arcs() {
        // A half circle of radius 1 has bulge 1.
        let half = outline_length(&[(0., 0.), (2., 0.)], &[1.], false);
        assert!((half - std::f64::consts::PI).abs() < 1e-12);
        let square = outline_length(&[(0., 0.), (1., 0.), (1., 1.), (0., 1.)], &[], true);
        assert_eq!(square, 4.);
        assert_eq!(outline_length(&[(0., 0.)], &[], true), 0.);
    }

    #[test]
    fn long_outlines_continue_on_lines_with_the_same_identity() {
        let mut f = Fields::new();
        f.put("closed", json!(true));
        f.list("vertex", (0..POINTS_PER_OBJECT + 5).map(|i| json!(i)));
        let mut id = Map::new();
        id.insert("type".into(), json!("LWPOLYLINE"));
        id.insert("handle".into(), json!("A1"));
        let lines = lines(&id, f);
        assert_eq!(lines.len(), POINTS_PER_OBJECT / POINTS_PER_LINE);
        let last: Value = serde_json::from_str(lines.last().unwrap()).unwrap();
        assert_eq!(last["handle"], "A1");
        assert_eq!(last["points_not_listed"], 5);
        let first: Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(first["closed"], true);
        assert_eq!(first["vertex_64"], 63);
        assert!(first.get("vertex_65").is_none());
    }

    #[test]
    fn meshes_list_their_vertices_like_outlines() {
        use acadrust::entities::{
            Mesh, PolyfaceFace, PolyfaceMesh, PolyfaceVertex, PolygonMeshEntity, PolygonMeshFlags,
            PolygonMeshVertex,
        };
        let all = |f: Fields| -> (Map<String, Value>, usize) {
            (f.scalars.into_iter().chain(f.points).collect(), f.omitted)
        };
        let mut faces = PolyfaceMesh::new();
        faces.add_vertex(PolyfaceVertex::new(V::new(
            25.129904767571418,
            32.852809947,
            0.,
        )));
        for i in 1..POINTS_PER_OBJECT + 3 {
            faces.add_vertex_xyz(i as f64, 0., 0.);
        }
        faces.add_face(PolyfaceFace::triangle(1, 2, 3));
        let (record, omitted) = all(fields(&EntityType::PolyfaceMesh(faces), None));
        assert_eq!(record["vertex_count"], POINTS_PER_OBJECT + 3);
        assert_eq!(record["face_count"], 1);
        assert_eq!(record["vertex_1"], json!([25.129905, 32.85281, 0]));
        assert!(record.contains_key(&format!("vertex_{POINTS_PER_OBJECT}")));
        assert_eq!(omitted, 3);
        let mut grid = PolygonMeshEntity::new();
        grid.m_vertex_count = 2;
        grid.n_vertex_count = 2;
        grid.flags |= PolygonMeshFlags::CLOSED_M;
        grid.vertices = (0..4)
            .map(|i| PolygonMeshVertex::at(V::new(f64::from(i), 1., 0.)))
            .collect();
        let (record, _) = all(fields(&EntityType::PolygonMesh(grid), None));
        assert_eq!(record["m_count"], 2);
        assert_eq!(record["m_closed"], true);
        assert_eq!(record["n_closed"], false);
        assert_eq!(record["vertex_4"], json!([3, 1, 0]));
        let corners = vec![V::ZERO, V::new(1., 0., 0.), V::new(0., 1., 0.)];
        let mesh = Mesh::from_triangles(corners, &[(0, 1, 2)]);
        let (record, _) = all(fields(&EntityType::Mesh(mesh), None));
        assert_eq!(record["vertex_count"], 3);
        assert_eq!(record["face_count"], 1);
        assert_eq!(record["vertex_2"], json!([1, 0, 0]));
    }
}
