//! Write a drawing the way a reader meets it: what the drawing is, each sheet
//! with its texts in reading order, the objects with their stored values,
//! then layers and block definitions. Every statement is a count, a stored
//! value or a position rule stated here; nothing is inferred from meaning.
use super::{Drawing, Reading, grid, record, shape::measured};
use acadrust::{EntityType, entities::Viewport};
use doctwill_core::{Kind, Result, Source, marks};
use serde_json::{Map, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Objects and characters in one record section, which is about one passage.
const RECORDS_PER_SECTION: usize = 32;
const SECTION_BYTES: usize = 1_400;
/// Objects and texts the text of one drawing lists. All stay in `doc.cad`.
const LISTED: usize = 20_000;
/// Members listed per block definition and per drawing.
const MEMBERS_PER_BLOCK: usize = 64;
const MEMBERS_LISTED: usize = 4_096;
/// A block definition with more members than this gets a section of its own.
const SMALL_BLOCK: usize = 8;
/// Lines of layers and block definitions listed per drawing.
const TABLE_ROWS: usize = 2_000;
/// Length of the title line, and of one text in it.
const TITLE: usize = 60;
const LONG_TITLE: usize = 300;
const TITLE_ITEM: usize = 80;
/// Characters of a field of a title block that joins the title.
const TITLE_FIELD: usize = 40;
/// Nesting of the reading order before it falls back to rows.
const CUT_DEPTH: usize = 32;
/// Characters of text in one region of a sheet: about one search unit of the
/// index (384 tokens at about four characters a token), so that a unit ends
/// at a gap between texts rather than inside a group of them.
const REGION: usize = 1_536;
/// Drawn objects that shape the areas of one sheet; a sheet with more finds
/// its areas from its texts alone.
const SHAPES: usize = 100_000;
/// An empty band this many text heights wide separates two areas.
const AREA_GAP: f64 = 3.;
/// An object that covers this share of an area across a cut is a frame or a
/// rule there, not a barrier.
const SPANS: f64 = 0.6;
/// A text names its area when its letters are this much taller than the
/// middle height of the texts there.
const NAME_HEIGHT: f64 = 1.2;
/// A sheet with more views than this reads its texts as one group.
const VIEW_GROUPS: usize = 64;
/// Numbered notes are read in groups of about this many characters.
const NOTES: usize = 800;
/// How far apart two places of a drawn table may be and still be one, in
/// heights of the middle text of the sheet.
const TOLERANCE: f64 = 0.15;
/// Tests of a point against a view that all searches over the views of one
/// drawing may spend together. A search that would pass it is left out whole,
/// and a warning says what is not stated.
const VIEW_TESTS: usize = 20_000_000;
/// Places named for the texts a view shows that are read elsewhere; past it
/// the line counts them without naming them.
const PLACES_NAMED: usize = 16;
/// Objects that draw something in a place, rather than rule it or write in it.
const DRAWINGS: [&str; 19] = [
    "CIRCLE",
    "ARC",
    "ELLIPSE",
    "SPLINE",
    "HATCH",
    "DIMENSION",
    "LEADER",
    "MLEADER",
    "MULTILEADER",
    "SOLID",
    "TRACE",
    "POINT",
    "3DFACE",
    "REGION",
    "3DSOLID",
    "BODY",
    "MESH",
    "IMAGE",
    "OLE2FRAME",
];

/// A count of closed shapes in words. Their sizes stand in the record of each
/// shape, and those of equal ones in a section of their own: listed beside
/// the counts of a layer, they crowded the counts out of a search.
fn closed_shapes(count: usize) -> String {
    format!("{count} closed shape{}", if count == 1 { "" } else { "s" })
}

/// A paper-space view onto the model, and the model area it shows when the
/// view is a plain plan view: neither turned, tilted nor clipped.
pub(super) struct View {
    pub layout: String,
    pub handle: String,
    pub id: i16,
    pub center: [f64; 2],
    pub size: [f64; 2],
    pub scale: f64,
    pub window: Option<[f64; 4]>,
    pub limitation: Option<&'static str>,
    pub frozen: HashSet<u64>,
    /// The viewport itself is hidden (its layer is off or frozen, or its own
    /// flag): the border is not drawn, but the view still shows the model.
    pub border_hidden: bool,
}

impl View {
    pub fn new(v: &Viewport, layout: &str, handle: String) -> Option<Self> {
        // Viewport 1 is the sheet itself.
        if v.id < 2 {
            return None;
        }
        let sized = [v.width, v.height, v.view_height]
            .iter()
            .all(|x| x.is_finite() && *x > 0.);
        let scale = if sized { v.height / v.view_height } else { 0. };
        let d = v.view_direction;
        let plan = d.z > 0. && d.x.abs() <= d.z * 1e-9 && d.y.abs() <= d.z * 1e-9;
        let limitation = if !sized || !scale.is_finite() || scale <= 0. {
            Some("the view has no size")
        } else if v.status.is_off || v.dxf_status == Some(0) {
            Some("the view is switched off")
        } else if !plan || v.status.perspective {
            Some("the view is not a plan view")
        } else if v.twist_angle.abs() > 1e-9 {
            Some("the view is turned")
        } else if v.status.non_rectangular_clipping || v.clip_boundary_handle.value() != 0 {
            Some("the view is clipped by a boundary")
        } else {
            None
        };
        let window = limitation.is_none().then(|| {
            let cx = v.view_target.x + v.view_center.x;
            let cy = v.view_target.y + v.view_center.y;
            let (hw, hh) = (v.width / 2. / scale, v.view_height / 2.);
            [cx - hw, cy - hh, cx + hw, cy + hh]
        });
        Some(Self {
            layout: layout.to_owned(),
            handle,
            id: v.id,
            center: [v.center.x, v.center.y],
            size: [v.width, v.height],
            scale,
            window: window.filter(|w| w.iter().all(|x| x.is_finite())),
            limitation,
            frozen: v.frozen_layers.iter().map(|h| h.value()).collect(),
            border_hidden: false,
        })
    }

    fn shows(&self, p: [f64; 2], layer: Option<u64>) -> bool {
        let Some([x0, y0, x1, y1]) = self.window else {
            return false;
        };
        layer.is_none_or(|l| !self.frozen.contains(&l))
            && p[0] >= x0
            && p[0] <= x1
            && p[1] >= y0
            && p[1] <= y1
    }

    /// Where a model point appears on the sheet.
    fn place(&self, p: [f64; 2]) -> [f64; 2] {
        let w = self.window.unwrap_or_default();
        let (cx, cy) = ((w[0] + w[2]) / 2., (w[1] + w[3]) / 2.);
        [
            self.center[0] + (p[0] - cx) * self.scale,
            self.center[1] + (p[1] - cy) * self.scale,
        ]
    }
}

/// What the searches over the views of one drawing may still spend, and the
/// searches left out because they would have passed it.
pub(super) struct Tests {
    left: usize,
    dropped: Vec<&'static str>,
}

impl Tests {
    pub(super) fn new() -> Self {
        Self {
            left: VIEW_TESTS,
            dropped: vec![],
        }
    }

    /// The first view that shows a point; `None` when the drawing has no
    /// tests left, so that the search is left out whole.
    fn first(&mut self, views: &[View], p: [f64; 2], layer: Option<u64>) -> Option<Option<usize>> {
        for (k, v) in views.iter().enumerate() {
            self.left = self.left.checked_sub(1)?;
            if v.shows(p, layer) {
                return Some(Some(k));
            }
        }
        Some(None)
    }

    /// Spend the tests of one view; `None` when none are left.
    fn one(&mut self) -> Option<()> {
        self.left = self.left.checked_sub(1)?;
        Some(())
    }
}

/// Where a model text that a view shows is read instead.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    /// In another view of the same sheet.
    View(usize),
    /// On another sheet.
    Sheet(usize),
    Model,
}

/// The model texts one view shows, and how many of them are read elsewhere.
#[derive(Clone, Default)]
struct Shown {
    texts: usize,
    moved: usize,
    /// Up to `PLACES_NAMED` places with their counts; `more` when the texts
    /// are read in more places than that.
    places: BTreeMap<Place, usize>,
    more: bool,
}

/// `n` as a short decimal.
fn n(x: f64) -> String {
    record::num(x).to_string()
}

/// `1:24` for a plain ratio, otherwise the factor.
fn ratio(scale: f64) -> String {
    if scale >= 1. {
        let k = scale.round();
        if (scale - k).abs() <= 1e-6 * k {
            return format!("{k}:1");
        }
    } else if scale > 0. {
        let k = (1. / scale).round();
        if (1. / scale - k).abs() <= 1e-6 * k {
            return format!("1:{k}");
        }
    }
    n(scale)
}

fn release(version: &str) -> &'static str {
    match version {
        "AC1006" => "R10",
        "AC1009" => "R11/R12",
        "AC1012" => "R13",
        "AC1014" => "R14",
        "AC1015" => "AutoCAD 2000",
        "AC1018" => "AutoCAD 2004",
        "AC1021" => "AutoCAD 2007",
        "AC1024" => "AutoCAD 2010",
        "AC1027" => "AutoCAD 2013",
        "AC1032" => "AutoCAD 2018",
        _ => "",
    }
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.retain(|x| x.is_finite() && *x > 0.);
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[v.len() / 2])
}

/// The box around the finite boxes of a list; zero when there are none.
fn hull(boxes: &[[f64; 4]]) -> [f64; 4] {
    let finite = boxes.iter().filter(|b| b.iter().all(|v| v.is_finite()));
    finite
        .fold(None, |acc: Option<[f64; 4]>, b| {
            Some(acc.map_or(*b, |a| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            }))
        })
        .unwrap_or_default()
}

/// Split boxes along one axis at every empty band at least `gap` wide.
fn split(
    idx: &[usize],
    boxes: &[[f64; 4]],
    span: impl Fn(&[f64; 4]) -> (f64, f64),
    gap: f64,
) -> Vec<Vec<usize>> {
    let mut order: Vec<_> = idx
        .iter()
        .map(|&i| {
            let (a, b) = span(&boxes[i]);
            (a.min(b), a.max(b), i)
        })
        .collect();
    order.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut groups = vec![];
    let mut current: Vec<usize> = vec![];
    let mut reach = f64::NEG_INFINITY;
    for (lo, hi, i) in order {
        if !current.is_empty() && lo - reach >= gap {
            groups.push(std::mem::take(&mut current));
        }
        current.push(i);
        if hi > reach {
            reach = hi;
        }
    }
    if !current.is_empty() {
        groups.push(current);
    }
    groups
}

/// Rows from the top, each from the left: boxes whose tops lie within half
/// a text height of each other share a row.
fn rows(mut idx: Vec<usize>, boxes: &[[f64; 4]], h: f64, out: &mut Vec<usize>) {
    idx.sort_by(|&a, &b| boxes[b][3].total_cmp(&boxes[a][3]));
    let mut start = 0;
    while start < idx.len() {
        let top = boxes[idx[start]][3];
        let mut end = start + 1;
        while end < idx.len() && (top - boxes[idx[end]][3]).abs() <= h / 2. {
            end += 1;
        }
        idx[start..end].sort_by(|&a, &b| boxes[a][0].total_cmp(&boxes[b][0]));
        start = end;
    }
    out.extend(idx);
}

/// Reading order by recursive cuts along empty bands (XY-cut): bands from
/// the top wherever a gap of one text height crosses the whole group, then
/// columns from the left at gaps of two text heights, then rows.
pub(super) fn reading_order(boxes: &[[f64; 4]], heights: &[f64]) -> Vec<usize> {
    let h = median(heights.to_vec()).unwrap_or(1.);
    let mut out = Vec::with_capacity(boxes.len());
    let mut todo = vec![((0..boxes.len()).collect::<Vec<_>>(), 0)];
    // Depth first, in order: the stack holds parts in reverse.
    while let Some((idx, depth)) = todo.pop() {
        if idx.len() <= 1 || depth >= CUT_DEPTH {
            rows(idx, boxes, h, &mut out);
            continue;
        }
        let bands = split(&idx, boxes, |b| (-b[3], -b[1]), h);
        let parts = if bands.len() > 1 {
            bands
        } else {
            split(&idx, boxes, |b| (b[0], b[2]), 2. * h)
        };
        if parts.len() > 1 {
            todo.extend(parts.into_iter().rev().map(|p| (p, depth + 1)));
        } else {
            rows(idx, boxes, h, &mut out);
        }
    }
    out
}

/// Regions of a sheet for search: the same cuts as the reading order, taken
/// only as far as a region holds more than `limit` characters. Consecutive
/// small regions are joined up to the same size. Each region lists its
/// texts in reading order.
pub(super) fn regions(
    boxes: &[[f64; 4]],
    heights: &[f64],
    lens: &[usize],
    limit: usize,
) -> Vec<Vec<usize>> {
    let h = median(heights.to_vec()).unwrap_or(1.);
    let mut parts: Vec<Vec<usize>> = vec![];
    let mut todo = vec![((0..boxes.len()).collect::<Vec<_>>(), 0)];
    while let Some((idx, depth)) = todo.pop() {
        let size: usize = idx.iter().map(|&i| lens[i]).sum();
        let cut = if idx.len() <= 1 || depth >= CUT_DEPTH || size <= limit {
            vec![]
        } else {
            let bands = split(&idx, boxes, |b| (-b[3], -b[1]), h);
            if bands.len() > 1 {
                bands
            } else {
                split(&idx, boxes, |b| (b[0], b[2]), 2. * h)
            }
        };
        if cut.len() > 1 {
            todo.extend(cut.into_iter().rev().map(|p| (p, depth + 1)));
        } else if size > limit && idx.len() > 1 {
            // No empty band divides it: runs of the reading order instead.
            let sub: Vec<[f64; 4]> = idx.iter().map(|&i| boxes[i]).collect();
            let hs: Vec<f64> = idx.iter().map(|&i| heights[i]).collect();
            let mut run: Vec<usize> = vec![];
            let mut used = 0;
            for k in reading_order(&sub, &hs) {
                let i = idx[k];
                if !run.is_empty() && used + lens[i] > limit {
                    parts.push(std::mem::take(&mut run));
                    used = 0;
                }
                used += lens[i];
                run.push(i);
            }
            parts.push(run);
        } else {
            parts.push(idx);
        }
    }
    let mut joined: Vec<Vec<usize>> = vec![];
    let mut size = 0;
    for part in parts {
        let n: usize = part.iter().map(|&i| lens[i]).sum();
        match joined.last_mut() {
            Some(last) if size + n <= limit => {
                last.extend(part);
                size += n;
            }
            _ => {
                joined.push(part);
                size = n;
            }
        }
    }
    for region in &mut joined {
        let sub: Vec<[f64; 4]> = region.iter().map(|&i| boxes[i]).collect();
        let hs: Vec<f64> = region.iter().map(|&i| heights[i]).collect();
        let order = reading_order(&sub, &hs);
        *region = order.into_iter().map(|k| region[k]).collect();
    }
    joined
}

/// Midpoints of the empty stretches at least `gap` wide between intervals.
fn gaps(mut spans: Vec<(f64, f64)>, gap: f64) -> Vec<f64> {
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = vec![];
    let mut reach = f64::NEG_INFINITY;
    for (lo, hi) in spans {
        if reach.is_finite() && lo - reach >= gap {
            out.push((reach + lo) / 2.);
        }
        reach = reach.max(hi);
    }
    out
}

/// Areas of a sheet that empty bands separate, found on its texts and its
/// drawn objects together. A cut runs along a band at least `AREA_GAP` text
/// heights wide that no box crosses: across the sheet first, giving bands
/// from the top, then along it, giving columns from the left, as far as
/// `CUT_DEPTH`. Two kinds of object are no barrier: a rule, at most one text
/// height thick, that runs along `SPANS` of the whole sheet (a side of a
/// border, a line across a title block) is none to a cut across it, and an
/// object whose box holds every text of the area (a frame) is none at all.
/// Each area lists the texts in it, and the areas come in reading order;
/// texts without a finite place come last.
pub(super) fn areas(texts: &[[f64; 4]], shapes: &[[f64; 4]], h: f64) -> Vec<Vec<usize>> {
    let ok = |b: &[f64; 4]| b.iter().all(|v| v.is_finite()) && b[0] <= b[2] && b[1] <= b[3];
    let (good, odd): (Vec<usize>, Vec<usize>) = (0..texts.len()).partition(|&i| ok(&texts[i]));
    let mut shapes: Vec<[f64; 4]> = shapes.iter().filter(|b| ok(b)).copied().collect();
    if shapes.len() > SHAPES {
        shapes.clear();
    }
    let union = |boxes: &mut dyn Iterator<Item = [f64; 4]>| {
        boxes.fold(
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            |a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            },
        )
    };
    let sheet = union(&mut good.iter().map(|&i| texts[i]).chain(shapes.iter().copied()));
    // A rule along one direction is thin across it and runs along most of the sheet.
    let rule = |b: &[f64; 4], lo: usize, hi: usize| {
        let across = if lo == 1 { b[2] - b[0] } else { b[3] - b[1] };
        across <= h && b[hi] - b[lo] >= SPANS * (sheet[hi] - sheet[lo])
    };
    let gap = AREA_GAP * h;
    let mut out = vec![];
    let mut todo = vec![(good, (0..shapes.len()).collect::<Vec<_>>(), 0)];
    while let Some((t, s, depth)) = todo.pop() {
        if t.is_empty() {
            continue;
        }
        if t.len() <= 1 || depth >= CUT_DEPTH || !(gap > 0. && gap.is_finite()) {
            out.push(t);
            continue;
        }
        let held = union(&mut t.iter().map(|&i| texts[i]));
        let frame =
            |b: &[f64; 4]| b[0] <= held[0] && b[1] <= held[1] && b[2] >= held[2] && b[3] >= held[3];
        let mut parts = vec![];
        // Across the sheet (bands from the top), then along it (columns).
        for (lo, hi, down) in [(1, 3, true), (0, 2, false)] {
            let barrier = |b: &[f64; 4]| !frame(b) && !rule(b, lo, hi);
            let spans = t.iter().map(|&i| (texts[i][lo], texts[i][hi]));
            let walls = s.iter().filter(|&&j| barrier(&shapes[j]));
            let spans = spans.chain(walls.map(|&j| (shapes[j][lo], shapes[j][hi])));
            let cuts = gaps(spans.collect(), gap);
            if cuts.is_empty() {
                continue;
            }
            let slot = |b: &[f64; 4]| {
                let mid = (b[lo] + b[hi]) / 2.;
                let k = cuts.partition_point(|&c| c < mid);
                if down { cuts.len() - k } else { k }
            };
            let mut split: Vec<(Vec<usize>, Vec<usize>)> = vec![(vec![], vec![]); cuts.len() + 1];
            for &i in &t {
                split[slot(&texts[i])].0.push(i);
            }
            for &j in s.iter().filter(|&&j| !frame(&shapes[j])) {
                split[slot(&shapes[j])].1.push(j);
            }
            parts = split.into_iter().filter(|(t, _)| !t.is_empty()).collect();
            break;
        }
        // A cut that leaves all texts on one side still drops the drawn
        // objects on the other, so the texts are cut again without them.
        if parts.is_empty() {
            out.push(t);
        } else {
            todo.extend(parts.into_iter().rev().map(|(t, s)| (t, s, depth + 1)));
        }
    }
    if !odd.is_empty() {
        out.push(odd);
    }
    out
}

/// The number that starts a numbered note: digits, more groups of a dot and
/// digits, then a dot or a closing parenthesis and a space (`3. `, `12.1.\t`,
/// `4) `).
pub(super) fn note_number(line: &str) -> Option<&str> {
    let t = line.trim_start();
    let b = t.as_bytes();
    let mut i = 0;
    loop {
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start || i - start > 3 {
            return None;
        }
        if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
            i += 1;
            continue;
        }
        break;
    }
    let end = i;
    if i < b.len() && (b[i] == b'.' || b[i] == b')') {
        i += 1;
    } else {
        return None;
    }
    (i < b.len() && (b[i] == b' ' || b[i] == b'\t')).then(|| &t[..end])
}

/// The numbered notes of a text: lines before the first numbered one are its
/// head, and each numbered line starts a note that runs to the next one.
/// `None` unless at least two notes are numbered.
pub(super) fn notes(text: &str) -> Option<(String, Vec<String>)> {
    let mut head = vec![];
    let mut list: Vec<Vec<&str>> = vec![];
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if note_number(line).is_some() {
            list.push(vec![line.trim()]);
        } else if let Some(last) = list.last_mut() {
            last.push(line.trim());
        } else {
            head.push(line.trim());
        }
    }
    (list.len() >= 2).then(|| {
        (
            head.join("\n"),
            list.into_iter().map(|l| l.join("\n")).collect(),
        )
    })
}

/// Where a box lies among all texts of its sheet, in thirds.
fn position(b: [f64; 4], all: [f64; 4]) -> &'static str {
    let third = |v: f64, lo: f64, hi: f64| {
        let span = hi - lo;
        if !(span.is_finite() && span > 0.) || !v.is_finite() {
            1
        } else {
            (((v - lo) / span * 3.).floor() as i64).clamp(0, 2) as usize
        }
    };
    let x = third((b[0] + b[2]) / 2., all[0], all[2]);
    let y = third((b[1] + b[3]) / 2., all[1], all[3]);
    [
        ["bottom left", "bottom", "bottom right"],
        ["left", "middle", "right"],
        ["top left", "top", "top right"],
    ][y][x]
}

/// Where the reader meets a placed text: on a sheet, through a view, or in
/// model space outside every view.
struct Seat {
    sheet: usize,
    view: Option<usize>,
    bbox: [f64; 4],
    height: f64,
}

/// What a layout holds: model space, a sheet, or objects whose space the
/// file does not prove.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Space {
    Model,
    Paper,
    NotStated,
}

struct Sheet {
    name: String,
    /// Its objects are read where they are written, not through a view:
    /// those of a sheet, and those whose space is not stated.
    paper: bool,
    /// The file proves the space of its objects.
    stated: bool,
    units: Vec<usize>,
    regions: Vec<Region>,
    /// Texts read in a drawn table, besides the first of each table.
    members: Vec<usize>,
}

impl Sheet {
    /// How headings name the place of its objects.
    fn place(&self) -> String {
        match (self.stated, self.paper) {
            (false, _) => "Sheet not stated".to_owned(),
            (true, true) => format!("Sheet {}", self.name),
            (true, false) => "Model space".to_owned(),
        }
    }
}

/// Texts of a sheet that are read together, with the name of their area.
#[derive(Clone)]
struct Region {
    name: Option<String>,
    units: Vec<usize>,
}

/// Whether a text can name something: short, with letters or digits, and
/// no field: neither a label that ends with a colon nor a label with its
/// value after a colon.
fn nameable(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty()
        && t.chars().count() <= TITLE_ITEM
        && t.chars().any(char::is_alphanumeric)
        && !t.ends_with(':')
        && !t.contains(": ")
}

fn joined(items: impl IntoIterator<Item = String>) -> String {
    items.into_iter().collect::<Vec<_>>().join(", ")
}

/// The inserts behind placements, when arrays make them differ.
fn by(placements: usize, inserts: usize) -> String {
    match inserts {
        i if i == placements => String::new(),
        1 => " by 1 insert".to_owned(),
        i => format!(" by {i} inserts"),
    }
}

fn counts(map: &BTreeMap<String, usize>) -> String {
    let mut v: Vec<_> = map.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    joined(v.into_iter().map(|(k, c)| format!("{k} {c}")))
}

impl Drawing<'_> {
    /// Whether the text may take `n` more blocks; past the limit the text
    /// stops and `doc.cad` keeps every object.
    fn room(&mut self, n: usize) -> bool {
        let fits = self.out.doc.blocks.len() + n <= self.out.limits.max_blocks;
        self.stopped |= !fits;
        fits
    }

    fn heading(&mut self, text: &str, level: u8) -> Result<()> {
        if !self.room(1) {
            return Ok(());
        }
        let mark = marks::own(&("#".repeat(level.into()) + " "));
        self.out.prose(
            &(mark + &text.replace('\n', " ")),
            Kind::Heading,
            Source::Document,
            Some(level),
        )
    }

    fn line(&mut self, text: &str) -> Result<()> {
        if !self.room(1) {
            return Ok(());
        }
        self.out.prose(text, Kind::Text, Source::Document, None)
    }

    fn unit_label(&self) -> String {
        let code = self.doc.header.insertion_units.to_string();
        let label = crate::dxf::units(&code);
        if label == "unitless" {
            String::new()
        } else {
            label.to_owned()
        }
    }

    /// The unit after a measure, with its space; empty when not stated.
    fn unit_suffix(&self) -> String {
        let unit = self.unit_label();
        if unit.is_empty() {
            unit
        } else {
            format!(" {unit}")
        }
    }

    /// Closed shapes of a layout counted per layer, and how far each such
    /// layer reaches; then, in a section of their own, the equal ones of
    /// each layer, so that a search unit of the counts does not hold them.
    fn shapes_section(&mut self, name: &str, place: &str) -> Result<()> {
        let Some(t) = self.tallies.get(name) else {
            return Ok(());
        };
        if t.shapes.is_empty() {
            return Ok(());
        }
        let unit = self.unit_suffix();
        let mut lines = vec![];
        for (layer, &count) in t.shapes.iter().take(TABLE_ROWS) {
            let mut text = format!("Layer {layer}: {}", closed_shapes(count));
            if let Some(Some([x0, y0, x1, y1])) = t.layer_drawn.get(layer) {
                text.push_str(&format!(
                    ". What is drawn on layer {layer} spans {}",
                    measured(&[x1 - x0, y1 - y0], &unit)
                ));
                if t.sampled_layers.contains(layer) {
                    text.push_str("; splines are measured at points on them");
                }
            }
            text.push('.');
            lines.push(text);
        }
        let equal: Vec<String> = t
            .shapes
            .keys()
            .take(TABLE_ROWS)
            .filter_map(|layer| {
                let text = t.equal.get(layer)?.equal(&unit)?;
                Some(format!("Layer {layer}: {text}."))
            })
            .collect();
        self.heading(&format!("{place} shapes"), 2)?;
        for line in lines {
            self.line(&line)?;
        }
        if !equal.is_empty() {
            self.heading(&format!("{place} equal shapes"), 2)?;
            for line in equal {
                self.line(&line)?;
            }
        }
        Ok(())
    }

    /// Seat every reading piece on a sheet; `None` when the drawing has no
    /// tests left for its views.
    fn seats(
        &self,
        sheets: &[Sheet],
        views: &[View],
        tests: &mut Tests,
    ) -> Option<HashMap<usize, Seat>> {
        let index: HashMap<&str, usize> = sheets
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.as_str(), i))
            .collect();
        let model = sheets.iter().position(|s| !s.paper);
        let mut out = HashMap::new();
        for (i, p) in self.pieces.iter().enumerate() {
            let Some(r) = &p.reading else { continue };
            let [x, y] = r.at;
            let [w, h] = r.size;
            let [x0, y0, x1, y1] = r.offset.map_or([x, y, x + w, y + h], |[dx, dy]| {
                [x + dx, y + dy, x + dx + w, y + dy + h]
            });
            if p.model {
                let layer = self.doc.layers.get(&p.layer).map(|l| l.handle.value());
                let seen = tests.first(views, [x, y], layer)?;
                if let Some(v) = seen.filter(|&v| index.contains_key(views[v].layout.as_str())) {
                    let view = &views[v];
                    let [a, b] = view.place([x0, y0]);
                    let [c, d] = view.place([x1, y1]);
                    out.insert(
                        i,
                        Seat {
                            sheet: index[view.layout.as_str()],
                            view: Some(v),
                            bbox: [a, b, c, d],
                            height: r.height * view.scale,
                        },
                    );
                    continue;
                }
                if let Some(m) = model {
                    out.insert(
                        i,
                        Seat {
                            sheet: m,
                            view: None,
                            bbox: [x0, y0, x1, y1],
                            height: r.height,
                        },
                    );
                }
            } else if let Some(&s) = index.get(p.layout.as_str()) {
                out.insert(
                    i,
                    Seat {
                        sheet: s,
                        view: None,
                        bbox: [x0, y0, x1, y1],
                        height: r.height,
                    },
                );
            }
        }
        Some(out)
    }

    /// What each sheet draws, as boxes on that sheet: model objects through
    /// the first view that shows their middle, cut to its window.
    fn shapes(
        &self,
        sheets: &[Sheet],
        views: &[View],
        tests: &mut Tests,
    ) -> Option<Vec<Vec<[f64; 4]>>> {
        let index: HashMap<&str, usize> = sheets
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.as_str(), i))
            .collect();
        let model = sheets.iter().position(|s| !s.paper);
        let mut out = vec![vec![]; sheets.len()];
        for p in &self.pieces {
            let Some(b) = p.bbox.filter(|_| p.kind != "VIEWPORT") else {
                continue;
            };
            if !p.model {
                if let Some(&s) = index.get(p.layout.as_str()) {
                    out[s].push(b);
                }
                continue;
            }
            let layer = self.doc.layers.get(&p.layer).map(|l| l.handle.value());
            let mid = [(b[0] + b[2]) / 2., (b[1] + b[3]) / 2.];
            let seen = tests.first(views, mid, layer)?;
            match seen.filter(|&v| index.contains_key(views[v].layout.as_str())) {
                Some(v) => {
                    let view = &views[v];
                    let w = view.window.unwrap_or(b);
                    let [a, c] = [
                        view.place([b[0].max(w[0]), b[1].max(w[1])]),
                        view.place([b[2].min(w[2]), b[3].min(w[3])]),
                    ];
                    out[index[view.layout.as_str()]].push([a[0], a[1], c[0], c[1]]);
                }
                None => {
                    if let Some(m) = model {
                        out[m].push(b);
                    }
                }
            }
        }
        Some(out)
    }

    /// The rules each sheet shows: those of its own layout, and model rules
    /// through the first view that shows their middle, cut to its window.
    fn sheet_rules(
        &self,
        sheets: &[Sheet],
        views: &[View],
        tests: &mut Tests,
    ) -> Option<Vec<Vec<[f64; 4]>>> {
        let index: HashMap<&str, usize> = sheets
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.as_str(), i))
            .collect();
        let mut out = vec![vec![]; sheets.len()];
        for (layout, rules) in &self.rules {
            let Some(&s) = index.get(layout.as_str()) else {
                continue;
            };
            if sheets[s].paper {
                out[s].extend(rules.lines.iter().map(|(r, _)| *r));
                continue;
            }
            for &([x0, y0, x1, y1], layer) in &rules.lines {
                let mid = [(x0 + x1) / 2., (y0 + y1) / 2.];
                let seen = tests.first(views, mid, layer)?;
                let Some(v) = seen.filter(|&v| index.contains_key(views[v].layout.as_str())) else {
                    out[s].push([x0, y0, x1, y1]);
                    continue;
                };
                let view = &views[v];
                let Some(w) = view.window else { continue };
                let cut = [
                    x0.min(x1).max(w[0]),
                    y0.min(y1).max(w[1]),
                    x0.max(x1).min(w[2]),
                    y0.max(y1).min(w[3]),
                ];
                if cut[0] <= cut[2] && cut[1] <= cut[3] {
                    let a = view.place([cut[0], cut[1]]);
                    let b = view.place([cut[2], cut[3]]);
                    out[index[view.layout.as_str()]].push([a[0], a[1], b[0], b[1]]);
                }
            }
        }
        Some(out)
    }

    /// The middle of each object that draws something in a place, on the
    /// sheet that shows it.
    fn marks(
        &self,
        sheets: &[Sheet],
        views: &[View],
        tests: &mut Tests,
    ) -> Option<Vec<Vec<[f64; 2]>>> {
        let index: HashMap<&str, usize> = sheets
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.as_str(), i))
            .collect();
        let model = sheets.iter().position(|s| !s.paper);
        let mut out = vec![vec![]; sheets.len()];
        for p in &self.pieces {
            let Some(b) = p.bbox.filter(|_| DRAWINGS.contains(&p.kind.as_str())) else {
                continue;
            };
            let mid = [(b[0] + b[2]) / 2., (b[1] + b[3]) / 2.];
            if !p.model {
                if let Some(&s) = index.get(p.layout.as_str()) {
                    out[s].push(mid);
                }
                continue;
            }
            let layer = self.doc.layers.get(&p.layer).map(|l| l.handle.value());
            let seen = tests.first(views, mid, layer)?;
            match seen.filter(|&v| index.contains_key(views[v].layout.as_str())) {
                Some(v) => out[index[views[v].layout.as_str()]].push(views[v].place(mid)),
                None => {
                    if let Some(m) = model {
                        out[m].push(mid);
                    }
                }
            }
        }
        Some(out)
    }

    /// The short fields of the title block of a sheet, in reading order: the
    /// cells of up to `TITLE_FIELD` characters with a letter, of the drawn
    /// table that holds the tallest text of the sheet. A bare number says
    /// nothing without its label.
    fn title_block(
        &self,
        sheet: &Sheet,
        seats: &HashMap<usize, Seat>,
        grids: &HashMap<usize, grid::Table>,
    ) -> Vec<String> {
        let tallest = sheet
            .units
            .iter()
            .chain(&sheet.members)
            .filter(|i| seats.contains_key(i))
            .max_by(|a, b| seats[a].height.total_cmp(&seats[b].height));
        let Some(table) = tallest.and_then(|t| grids.values().find(|g| g.units.contains_key(t)))
        else {
            return vec![];
        };
        table
            .fields
            .iter()
            .flatten()
            .filter(|c| c.chars().count() <= TITLE_FIELD && c.chars().any(char::is_alphabetic))
            .cloned()
            .collect()
    }

    /// The tables drawn with lines on a sheet.
    fn grids(
        &self,
        sheet: &Sheet,
        seats: &HashMap<usize, Seat>,
        views: &[View],
        rules: &[[f64; 4]],
        marks: &[[f64; 2]],
    ) -> Vec<grid::Table> {
        if rules.len() < 6 || sheet.units.len() < 3 {
            return vec![];
        }
        let heights: Vec<f64> = sheet
            .units
            .iter()
            .map(|i| seats[i].height)
            .filter(|h| h.is_finite() && *h > 0.)
            .collect();
        let Some(h) = median(heights) else {
            return vec![];
        };
        let mut texts = vec![];
        for &i in &sheet.units {
            let (Some(r), Some(seat)) = (&self.pieces[i].reading, seats.get(&i)) else {
                continue;
            };
            if r.table.is_some() || r.notes.is_some() {
                continue;
            }
            if r.parts.is_empty() {
                let b = seat.bbox;
                let lines: Vec<&str> = r.lines.iter().map(|(t, _)| t.as_str()).collect();
                texts.push(grid::Text {
                    unit: i,
                    at: [(b[0] + b[2]) / 2., (b[1] + b[3]) / 2.],
                    text: lines.join(" "),
                    height: seat.height,
                });
                continue;
            }
            let scale = seat.view.map_or(1., |v| views[v].scale);
            for (text, b) in &r.parts {
                let mid = [(b[0] + b[2]) / 2., (b[1] + b[3]) / 2.];
                texts.push(grid::Text {
                    unit: i,
                    at: seat.view.map_or(mid, |v| views[v].place(mid)),
                    text: text.clone(),
                    height: (b[3] - b[1]) * scale,
                });
            }
        }
        grid::tables(rules, &texts, marks, TOLERANCE * h)
    }

    /// The name of an area: its tallest text that can name something, when
    /// that text is `NAME_HEIGHT` times taller than the middle text there and
    /// no other text of the area is as tall.
    fn area_name(&self, units: &[usize], seats: &HashMap<usize, Seat>) -> Option<String> {
        let mut heights = vec![];
        let mut tall: Vec<(f64, &str)> = vec![];
        for i in units {
            let (Some(r), Some(seat)) = (&self.pieces[*i].reading, seats.get(i)) else {
                continue;
            };
            heights.push(seat.height);
            let scale = seat.height / r.height.max(f64::MIN_POSITIVE);
            for (k, title) in r.titles.iter().enumerate() {
                let h = r.title_heights.get(k).copied().unwrap_or(r.height) * scale;
                if h.is_finite() {
                    tall.push((h, title.trim()));
                }
            }
        }
        let mid = median(heights)?;
        tall.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (h, name) = *tall.first()?;
        let alone = tall.get(1).is_none_or(|&(next, _)| next < h * (1. - 1e-9));
        (alone && nameable(name) && h > NAME_HEIGHT * mid).then(|| name.to_owned())
    }

    /// Texts drawn on a sheet itself, largest first, as one line.
    fn title(
        &self,
        sheet: &Sheet,
        seats: &HashMap<usize, Seat>,
        drawn_only: bool,
        limit: usize,
    ) -> String {
        let mut items: Vec<(f64, usize, &str)> = vec![];
        for (order, &i) in sheet.units.iter().chain(&sheet.members).enumerate() {
            let p = &self.pieces[i];
            if drawn_only && seats[&i].view.is_some() {
                continue;
            }
            let Some(r) = &p.reading else { continue };
            for (k, title) in r.titles.iter().enumerate() {
                let height = r.title_heights.get(k).copied().unwrap_or(r.height) * seats[&i].height
                    / r.height.max(f64::MIN_POSITIVE);
                items.push((height, order, title));
            }
        }
        items.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut seen = HashSet::new();
        let mut parts: Vec<&str> = vec![];
        let mut size = 0;
        for (_, _, text) in items {
            let text = text.trim();
            if !nameable(text) || !seen.insert(text.to_lowercase()) {
                continue;
            }
            if size + text.len() > limit && !parts.is_empty() {
                break;
            }
            size += text.len() + 3;
            parts.push(text);
        }
        parts.join(" · ")
    }

    pub(super) fn compose(&mut self, version: &str, tables_only: Option<&[u8]>) -> Result<()> {
        self.join_leaders();
        // Sheets: paper layouts in tab order, then model space, then the
        // objects whose space is not stated.
        let mut layouts: Vec<(Space, i16, String)> = self
            .layout_order
            .iter()
            .map(|(name, space, tab)| (*space, *tab, name.clone()))
            .collect();
        let rank = |space: Space| match space {
            Space::Paper => 0,
            Space::Model => 1,
            Space::NotStated => 2,
        };
        layouts.sort_by_key(|(space, tab, _)| (rank(*space), *tab));
        let mut sheets: Vec<Sheet> = layouts
            .iter()
            .map(|(space, _, name)| Sheet {
                name: name.clone(),
                paper: *space != Space::Model,
                stated: *space != Space::NotStated,
                units: vec![],
                regions: vec![],
                members: vec![],
            })
            .collect();
        let views = std::mem::take(&mut self.views);
        self.views_by_layout = HashMap::new();
        for (k, v) in views.iter().enumerate() {
            self.views_by_layout
                .entry(v.layout.clone())
                .or_default()
                .push(k);
        }
        // All searches over the views share one budget; a search that would
        // pass it is left out whole, as if the drawing had no views.
        let mut tests = Tests::new();
        let (mut seats, through) = match self.seats(&sheets, &views, &mut tests) {
            Some(seats) => (seats, true),
            None => {
                tests.dropped.push(
                    "model texts are read in model space, not on the sheets whose views show them",
                );
                (
                    self.seats(&sheets, &[], &mut tests).unwrap_or_default(),
                    false,
                )
            }
        };
        let mut seated: Vec<usize> = seats.keys().copied().collect();
        seated.sort_unstable();
        for &i in &seated {
            sheets[seats[&i].sheet].units.push(i);
        }
        // Tables drawn with lines: their texts are read as one, in rows and
        // columns, in the place of the first of them.
        let mut grids: HashMap<usize, grid::Table> = HashMap::new();
        let none = sheets.len();
        let through_views = self
            .sheet_rules(&sheets, &views, &mut tests)
            .zip(self.marks(&sheets, &views, &mut tests))
            .zip(self.shapes(&sheets, &views, &mut tests));
        let ((mut rules, mut marks), mut shapes) = match through_views {
            Some(found) => found,
            None => {
                tests
                    .dropped
                    .push("drawn tables and areas are not looked for through the views");
                (
                    (
                        self.sheet_rules(&sheets, &[], &mut tests)
                            .unwrap_or_else(|| vec![vec![]; none]),
                        self.marks(&sheets, &[], &mut tests)
                            .unwrap_or_else(|| vec![vec![]; none]),
                    ),
                    self.shapes(&sheets, &[], &mut tests)
                        .unwrap_or_else(|| vec![vec![]; none]),
                )
            }
        };
        // Objects whose sheet is not stated may stand in model space and on a
        // sheet at once, each at the coordinates of its own space: no drawn
        // table, mark or outline joins them by position.
        for (s, sheet) in sheets.iter().enumerate() {
            if !sheet.stated {
                rules[s].clear();
                marks[s].clear();
                shapes[s].clear();
            }
        }
        let shown = self.view_counts(&sheets, &views, &seats, &mut tests);
        if shown.is_none() {
            tests
                .dropped
                .push("the model texts that each view shows are not counted");
        }
        if !tests.dropped.is_empty() {
            self.out.warn(format!(
                "Searches over the views of this drawing stop at {VIEW_TESTS} tests of a point against a view: {}.",
                tests.dropped.join("; ")
            ));
        }
        for (s, sheet) in sheets.iter_mut().enumerate() {
            for table in self.grids(sheet, &seats, &views, &rules[s], &marks[s]) {
                let Some(&lead) = table.units.keys().next() else {
                    continue;
                };
                if let Some(seat) = seats.get_mut(&lead) {
                    seat.bbox = table.bbox;
                }
                sheet
                    .units
                    .retain(|i| *i == lead || !table.units.contains_key(i));
                sheet
                    .members
                    .extend(table.units.keys().copied().filter(|i| *i != lead));
                grids.insert(lead, table);
            }
        }
        let mut listed = 0;
        for (s, sheet) in sheets.iter_mut().enumerate() {
            let boxes: Vec<_> = sheet.units.iter().map(|i| seats[i].bbox).collect();
            let heights: Vec<_> = sheet.units.iter().map(|i| seats[i].height).collect();
            let lens: Vec<_> = sheet
                .units
                .iter()
                .map(|&i| match grids.get(&i) {
                    Some(t) => t.fields.iter().flatten().map(String::len).sum(),
                    None => self.pieces[i].reading.as_ref().map_or(0, Reading::len),
                })
                .collect();
            // Texts seen through one view are read apart from those of other
            // views and from the texts on the sheet itself.
            let mut groups: BTreeMap<Option<usize>, Vec<usize>> = BTreeMap::new();
            for (k, i) in sheet.units.iter().enumerate() {
                groups.entry(seats[i].view).or_default().push(k);
            }
            if groups.len() > VIEW_GROUPS {
                groups = BTreeMap::from([(None, (0..sheet.units.len()).collect())]);
            }
            let keys: Vec<Option<usize>> = groups.keys().copied().collect();
            let group_boxes: Vec<[f64; 4]> = groups
                .values()
                .map(|g| hull(&g.iter().map(|&k| boxes[k]).collect::<Vec<_>>()))
                .collect();
            let group_heights: Vec<f64> = groups
                .values()
                .map(|g| median(g.iter().map(|&k| heights[k]).collect()).unwrap_or(1.))
                .collect();
            let mut found: Vec<(Option<usize>, Vec<Vec<usize>>)> = vec![];
            for g in reading_order(&group_boxes, &group_heights) {
                let group = &groups[&keys[g]];
                let sub: Vec<[f64; 4]> = group.iter().map(|&k| boxes[k]).collect();
                let b = group_boxes[g];
                let near: Vec<[f64; 4]> = shapes[s]
                    .iter()
                    .filter(|a| a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1])
                    .copied()
                    .collect();
                let mut list = vec![];
                for area in areas(&sub, &near, group_heights[g]) {
                    list.push(area.into_iter().map(|q| group[q]).collect());
                }
                found.push((keys[g], list));
            }
            // A view is named by its caption, the tallest text in it, when the
            // sheet has other views or texts of its own; an area within a
            // view or on the sheet by its own tallest text, when the sheet has
            // several areas. No area is named by the name of its sheet.
            let several = found.iter().map(|(_, a)| a.len()).sum::<usize>() > 1;
            let units_of = |a: &mut dyn Iterator<Item = usize>| -> Vec<usize> {
                a.map(|k| sheet.units[k]).collect()
            };
            let mut named: Vec<(Option<usize>, Option<String>, Vec<usize>)> = vec![];
            for (key, list) in found {
                let caption = (groups.len() > 1 && key.is_some())
                    .then(|| {
                        let all = units_of(&mut list.iter().flatten().copied());
                        self.area_name(&all, &seats)
                    })
                    .flatten();
                for area in list {
                    let own = (several && sheet.stated)
                        .then(|| self.area_name(&units_of(&mut area.iter().copied()), &seats))
                        .flatten();
                    let name = caption
                        .clone()
                        .or(own)
                        .filter(|n| !n.eq_ignore_ascii_case(sheet.name.trim()));
                    match named.last_mut() {
                        Some((_, last, units)) if last.is_some() && *last == name => {
                            units.extend(area);
                        }
                        _ => named.push((key, name, area)),
                    }
                }
            }
            // Unnamed areas of one view, or of the sheet itself, next to each
            // other are read together up to the size of a region, so that no
            // stray label stands alone.
            let mut joined: Vec<(Option<usize>, Option<String>, Vec<usize>)> = vec![];
            let mut size = 0;
            for (key, name, area) in named {
                let n: usize = area.iter().map(|&k| lens[k]).sum();
                match joined.last_mut() {
                    Some((last, None, units))
                        if name.is_none() && *last == key && size + n <= REGION =>
                    {
                        units.extend(area);
                        size += n;
                    }
                    _ => {
                        size = n;
                        joined.push((key, name, area));
                    }
                }
            }
            let mut parts: Vec<(Option<String>, Vec<usize>)> = vec![];
            for (_, name, area) in joined {
                let pick = |v: &[f64]| area.iter().map(|&k| v[k]).collect::<Vec<_>>();
                let sub: Vec<[f64; 4]> = area.iter().map(|&k| boxes[k]).collect();
                let sub_lens: Vec<usize> = area.iter().map(|&k| lens[k]).collect();
                for part in regions(&sub, &pick(&heights), &sub_lens, REGION) {
                    if !part.is_empty() {
                        parts.push((name.clone(), part.into_iter().map(|q| area[q]).collect()));
                    }
                }
            }
            let room = LISTED.saturating_sub(listed);
            let mut kept = 0;
            for (name, part) in parts {
                if kept >= room {
                    break;
                }
                let units: Vec<usize> = part
                    .into_iter()
                    .take(room - kept)
                    .map(|k| sheet.units[k])
                    .collect();
                kept += units.len();
                if !units.is_empty() {
                    sheet.regions.push(Region { name, units });
                }
            }
            if sheet.units.len() > kept {
                self.out.warn(format!(
                    "{} texts on {} not listed in the text; they are in doc.cad",
                    sheet.units.len() - kept,
                    sheet.name
                ));
            }
            sheet.units = sheet.regions.iter().flat_map(|r| r.units.clone()).collect();
            listed += kept;
        }
        let with_text: Vec<usize> = (0..sheets.len())
            .filter(|&s| !sheets[s].units.is_empty())
            .collect();
        let titled = |limit: usize| -> Vec<(usize, String)> {
            let paper: Vec<(usize, String)> = with_text
                .iter()
                .filter(|&&s| sheets[s].paper && sheets[s].stated)
                .map(|&s| (s, self.title(&sheets[s], &seats, true, limit)))
                .filter(|(_, t)| !t.is_empty())
                .collect();
            if !paper.is_empty() {
                return paper;
            }
            with_text
                .first()
                .map(|&s| (s, self.title(&sheets[s], &seats, false, limit)))
                .filter(|(_, t)| !t.is_empty())
                .into_iter()
                .collect()
        };
        let paper_titles: Vec<(usize, String)> = titled(TITLE)
            .into_iter()
            .filter(|(s, _)| sheets[*s].paper && sheets[*s].stated)
            .collect();
        let long = titled(LONG_TITLE)
            .first()
            .map(|(_, t)| t.clone())
            .unwrap_or_default();
        let stated = [&self.doc.summary_info.title, &self.doc.summary_info.subject]
            .into_iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        // The short fields of the title block of the first titled sheet name
        // the drawing too: its number, date and revision.
        let first = titled(TITLE).first().map(|(s, t)| {
            let mut title = t.clone();
            for field in self.title_block(&sheets[*s], &seats, &grids) {
                let known = title.to_lowercase().contains(&field.to_lowercase());
                if !known && title.len() + field.len() <= LONG_TITLE {
                    title.push_str(" · ");
                    title.push_str(&field);
                }
            }
            title
        });
        let format = match self.out.doc.metadata.format {
            doctwill_core::Format::Dwg => "DWG",
            _ => "DXF",
        };
        let title = match (stated.is_empty(), first) {
            (false, Some(t)) => format!("{stated} · {t}"),
            (false, None) => stated,
            (true, Some(t)) => t,
            (true, None) => self.untitled(format),
        };
        self.heading(&title, 1)?;
        if !long.is_empty() && long != title {
            self.line(&format!("Largest texts of the drawing: {long}."))?;
        }
        self.overview(format, version, &sheets)?;
        let several = paper_titles.len() > 1;
        let titles: HashMap<usize, String> = paper_titles.into_iter().collect();
        let mut done_records = 0;
        let mut later = vec![];
        self.records_by_layout = HashMap::new();
        for (i, p) in self.pieces.iter().enumerate() {
            if !p.record.is_empty() {
                self.records_by_layout
                    .entry(p.layout.clone())
                    .or_default()
                    .push(i);
            }
        }
        for (s, sheet) in sheets.iter().enumerate() {
            let name = sheet.name.clone();
            let paper = sheet.paper;
            let tally = self.tallies.get(&name);
            let empty = tally.is_none_or(|t| t.stored == 0) && sheet.units.is_empty();
            if empty {
                continue;
            }
            let head = match (sheet.stated, paper, several, titles.get(&s)) {
                (false, ..) => "Objects whose sheet is not stated".to_owned(),
                (true, true, true, Some(t)) => format!("Sheet {name}: {t}"),
                (true, true, ..) => format!("Sheet {name}"),
                (true, false, ..) => "Model space".to_owned(),
            };
            self.heading(&head, 2)?;
            self.layout_lines(&name, paper, (&views, shown.as_deref(), &sheets))?;
            let (records, bytes) = self.records_by_layout.get(&name).map_or((0, 0), |list| {
                list.iter().fold((0, 0), |(n, b), &i| {
                    let size: usize = self.pieces[i].record.iter().map(String::len).sum();
                    (n + 1, b + size)
                })
            });
            let few = records <= RECORDS_PER_SECTION && bytes <= SECTION_BYTES;
            if few {
                done_records = self.emit_records(&name, done_records, None)?;
            }
            let place = sheet.place();
            self.shapes_section(&name, &place)?;
            if !sheet.units.is_empty() {
                let place = if !paper && through && views.iter().any(|v| v.window.is_some()) {
                    "Model space outside the views".to_owned()
                } else {
                    sheet.place()
                };
                let all = sheet
                    .units
                    .iter()
                    .map(|i| seats[i].bbox)
                    .filter(|b| b.iter().all(|v| v.is_finite()))
                    .fold(None, |acc: Option<[f64; 4]>, b| {
                        Some(acc.map_or(b, |a| {
                            [
                                a[0].min(b[0]),
                                a[1].min(b[1]),
                                a[2].max(b[2]),
                                a[3].max(b[3]),
                            ]
                        }))
                    })
                    .unwrap_or_default();
                let parts = sheet.regions.clone();
                for part in &parts {
                    let label = match &part.name {
                        Some(name) => format!("{place}: {name}"),
                        None if parts.len() == 1 => format!("{place} texts"),
                        None => {
                            let bbox = part.units.iter().map(|i| seats[i].bbox).fold(
                                [
                                    f64::INFINITY,
                                    f64::INFINITY,
                                    f64::NEG_INFINITY,
                                    f64::NEG_INFINITY,
                                ],
                                |a, b| {
                                    [
                                        a[0].min(b[0]),
                                        a[1].min(b[1]),
                                        a[2].max(b[2]),
                                        a[3].max(b[3]),
                                    ]
                                },
                            );
                            let at = position(bbox, all);
                            let view = seats[&part.units[0]].view;
                            match view.filter(|_| part.units.iter().all(|i| seats[i].view == view))
                            {
                                Some(v) => format!("{place} texts in view {}, {at}", views[v].id),
                                None => format!("{place} texts, {at}"),
                            }
                        }
                    };
                    let mut open = false;
                    for &i in &part.units {
                        if let Some(table) = grids.remove(&i) {
                            if !open {
                                self.heading(&label, 2)?;
                                open = true;
                            }
                            self.emit_table(i, table)?;
                            continue;
                        }
                        let long = self.pieces[i]
                            .reading
                            .as_ref()
                            .is_some_and(|r| r.notes.is_some() && r.len() > NOTES);
                        if long {
                            self.emit_notes(i, &place, part.name.as_deref())?;
                            open = false;
                            continue;
                        }
                        if !open {
                            self.heading(&label, 2)?;
                            open = true;
                        }
                        self.emit_reading(i)?;
                    }
                }
            }
            if !few {
                later.push((name.clone(), sheet.place()));
            }
        }
        self.layers_section(version)?;
        if let Some(bytes) = tables_only {
            self.table_names(bytes)?;
        }
        self.blocks_section()?;
        // Objects of large layouts, apart from the texts a reader searches.
        if !later.is_empty() {
            self.heading("Drawing objects", 1)?;
        }
        for (name, place) in later {
            done_records = self.emit_records(&name, done_records, Some(&place))?;
        }
        self.views = views;
        // Lettering standards make capitals the convention of a drawing: there
        // they mark nothing, and the index text may write them in lower case.
        if self.lettering.capitals() {
            self.out.field("cad_lettering", "capitals");
        }
        if self.stopped {
            self.out.warn(format!(
                "The text of the drawing stops at max_blocks ({}); doc.cad holds every object.",
                self.out.limits.max_blocks
            ));
            self.partial = true;
        }
        Ok(())
    }

    /// A drawing without texts is named by the blocks it places, else by the
    /// layers that hold its objects.
    fn untitled(&self, format: &str) -> String {
        let mut blocks: Vec<(&String, &usize)> = self
            .placements
            .iter()
            .filter(|(b, _)| !b.starts_with('*'))
            .collect();
        blocks.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let layers: Vec<&str> = self
            .tallies
            .values()
            .flat_map(|t| t.layers.keys().map(String::as_str))
            .filter(|l| *l != "0" && !l.eq_ignore_ascii_case("defpoints"))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let (what, names): (&str, Vec<&str>) = if blocks.is_empty() {
            ("layers", layers)
        } else {
            ("blocks", blocks.iter().map(|(b, _)| b.as_str()).collect())
        };
        let mut list = String::new();
        for name in names {
            if !list.is_empty() && list.len() + name.len() > TITLE {
                break;
            }
            if !list.is_empty() {
                list.push_str(", ");
            }
            list.push_str(name);
        }
        if list.is_empty() {
            format!("{format} drawing")
        } else {
            format!("{format} drawing with {what} {list}")
        }
    }

    /// Count the words that a lettering block writes of the drawing's own.
    fn letter(&mut self, text: &str, source: &Source) {
        if let Source::Cad { entity, .. } = source {
            self.lettering.block(text, entity);
        }
    }

    fn emit_reading(&mut self, i: usize) -> Result<()> {
        let Some(r) = self.pieces[i].reading.take() else {
            return Ok(());
        };
        let table = r
            .table
            .as_ref()
            .map_or(0, |(fields, _, _)| fields.len() + 2);
        if !self.room(r.lines.len() + table) {
            return Ok(());
        }
        let start = self.out.doc.blocks.len();
        if let Some((fields, spans, source)) = r.table {
            self.occurrences[self.pieces[i].occurrence]["table_index"] =
                json!(self.out.doc.tables.len());
            fields
                .iter()
                .flatten()
                .for_each(|cell| self.lettering.text(cell));
            doctwill_renderers::grid(self.out, &fields, spans, source)?;
        }
        for (text, source) in r.lines {
            self.letter(&text, &source);
            self.out.prose(&text, Kind::Text, source, None)?;
        }
        self.pieces[i].blocks = Some([start, self.out.doc.blocks.len()]);
        Ok(())
    }

    /// A table drawn with lines, in the place of its first text: its size,
    /// then its rows. Each text read in it leads to the table and its cells.
    fn emit_table(&mut self, lead: usize, table: grid::Table) -> Result<()> {
        let rows = table.fields.len();
        let columns = table.fields.first().map_or(0, Vec::len);
        if !self.room(rows + 3) {
            return Ok(());
        }
        let start = self.out.doc.blocks.len();
        let index = self.out.doc.tables.len();
        let source = self.pieces[lead].source.clone();
        self.out.block(
            &format!("Table drawn with lines: {rows} rows, {columns} columns."),
            Kind::Text,
            source.clone(),
            None,
        )?;
        table
            .fields
            .iter()
            .flatten()
            .for_each(|cell| self.lettering.text(cell));
        doctwill_renderers::grid(self.out, &table.fields, table.merges, source)?;
        let end = self.out.doc.blocks.len();
        for (unit, cells) in table.units {
            let piece = &mut self.pieces[unit];
            piece.reading = None;
            piece.blocks = Some([start, end]);
            let occurrence = &mut self.occurrences[piece.occurrence];
            occurrence["table_index"] = json!(index);
            occurrence["table_cells"] = json!(cells);
        }
        Ok(())
    }

    /// A long list of numbered notes under a heading of its own, named by its
    /// head line or its area: the notes whole and in order, in groups of about
    /// one passage, each group headed by the numbers of its notes.
    fn emit_notes(&mut self, i: usize, place: &str, area: Option<&str>) -> Result<()> {
        let Some(r) = self.pieces[i].reading.take() else {
            return Ok(());
        };
        let mut lines = r.lines.into_iter();
        let head = if r.notes == Some(true) {
            lines.next().map(|(t, _)| t)
        } else {
            None
        };
        let title = head
            .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
            .map(|t| t.trim_end_matches(':').trim().to_owned())
            .filter(|t| nameable(t))
            .or_else(|| area.map(str::to_owned))
            .unwrap_or_else(|| "Notes".to_owned());
        let mut groups: Vec<Vec<(String, Source)>> = vec![];
        let mut size = 0;
        for note in lines {
            let n = note.0.chars().count();
            match groups.last_mut() {
                Some(group) if size + n <= NOTES => {
                    group.push(note);
                    size += n;
                }
                _ => {
                    size = n;
                    groups.push(vec![note]);
                }
            }
        }
        let count: usize = groups.iter().map(|g| g.len() + 1).sum();
        if !self.room(count + 1) {
            return Ok(());
        }
        self.heading(&format!("{place}: {title}"), 2)?;
        let start = self.out.doc.blocks.len();
        for group in groups {
            let number = |k: usize| note_number(&group[k].0).unwrap_or("").to_owned();
            let (first, last) = (number(0), number(group.len() - 1));
            let label = match (first == last, title == "Notes") {
                (true, true) => format!("Note {first}"),
                (false, true) => format!("Notes {first}–{last}"),
                (true, false) => format!("{title}, note {first}"),
                (false, false) => format!("{title}, notes {first}–{last}"),
            };
            self.heading(&label, 3)?;
            for (text, source) in group {
                self.letter(&text, &source);
                self.out.prose(&text, Kind::Text, source, None)?;
            }
        }
        self.pieces[i].blocks = Some([start, self.out.doc.blocks.len()]);
        Ok(())
    }

    /// Records of one layout, by layer and then by type, in sections of at
    /// most `RECORDS_PER_SECTION` objects and `SECTION_BYTES` characters. A
    /// layout with few objects keeps them under the sheet heading.
    fn emit_records(
        &mut self,
        layout: &str,
        mut done: usize,
        place: Option<&str>,
    ) -> Result<usize> {
        let listed = self
            .records_by_layout
            .get(layout)
            .cloned()
            .unwrap_or_default();
        let mut groups: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for i in listed {
            groups
                .entry(self.pieces[i].layer.as_str())
                .or_default()
                .push(i);
        }
        let groups: Vec<(String, Vec<usize>)> = groups
            .into_iter()
            .map(|(layer, mut members)| {
                members.sort_by(|&a, &b| {
                    self.pieces[a]
                        .kind
                        .cmp(&self.pieces[b].kind)
                        .then(a.cmp(&b))
                });
                (layer.to_owned(), members)
            })
            .collect();
        for (layer, members) in groups {
            let total = members.len();
            let room = LISTED.saturating_sub(done).min(total);
            let mut sections: Vec<&[usize]> = vec![];
            let (mut start, mut bytes) = (0, 0);
            for (k, &i) in members[..room].iter().enumerate() {
                let size: usize = self.pieces[i].record.iter().map(String::len).sum();
                if k > start && (k - start >= RECORDS_PER_SECTION || bytes + size > SECTION_BYTES) {
                    sections.push(&members[start..k]);
                    (start, bytes) = (k, 0);
                }
                bytes += size;
            }
            if start < room {
                sections.push(&members[start..room]);
            }
            let sections: Vec<Vec<usize>> = sections.into_iter().map(<[usize]>::to_vec).collect();
            let several = sections.len() > 1;
            let mut first = 1;
            for chunk in sections {
                if let Some(place) = place {
                    let mut kinds: Vec<&str> = chunk
                        .iter()
                        .map(|&i| self.pieces[i].kind.as_str())
                        .collect();
                    kinds.dedup();
                    let range = if several || total > chunk.len() {
                        format!(" ({}–{} of {total})", first, first + chunk.len() - 1)
                    } else {
                        String::new()
                    };
                    let head = format!(
                        "{place} objects on layer {layer}: {}{range}",
                        kinds.join(", ")
                    );
                    self.heading(&head, 2)?;
                }
                first += chunk.len();
                for &i in &chunk {
                    if !self.room(1) {
                        break;
                    }
                    let text = self.pieces[i].record.join("\n");
                    let at = self.out.doc.blocks.len();
                    self.out
                        .block(&text, Kind::Record, self.pieces[i].source.clone(), None)?;
                    self.pieces[i].record_block = Some(at);
                }
            }
            if room < total {
                if let (0, Some(place)) = (room, place) {
                    self.heading(&format!("{place} objects on layer {layer}"), 2)?;
                }
                self.line(&format!(
                    "{} more objects on layer {layer} in {layout} are not listed in the text; they are in doc.cad.",
                    total - room
                ))?;
            }
            done += room;
        }
        Ok(done)
    }

    fn overview(&mut self, format: &str, version: &str, sheets: &[Sheet]) -> Result<()> {
        let rel = release(version);
        let rel = if rel.is_empty() {
            String::new()
        } else {
            format!(" ({rel})")
        };
        let code = self.doc.header.insertion_units;
        let unit = self.unit_label();
        let units = if unit.is_empty() {
            format!("units not stated (code {code})")
        } else {
            format!("units {unit} (code {code})")
        };
        self.line(&format!(
            "{format} drawing, version {version}{rel}, {units}."
        ))?;
        let layouts = joined(sheets.iter().map(|s| {
            let stored = self.tallies.get(&s.name).map_or(0, |t| t.stored);
            if !s.stated {
                format!("{stored} top-level objects whose sheet is not stated")
            } else if s.paper {
                format!("{} (sheet, {stored} top-level objects)", s.name)
            } else {
                format!("{} (model space, {stored} top-level objects)", s.name)
            }
        }));
        if !sheets.is_empty() {
            self.line(&format!("Layouts: {layouts}."))?;
        }
        let top: usize = self.tallies.values().map(|t| t.shown).sum();
        let hidden: usize = self.tallies.values().map(|t| t.stored - t.shown).sum();
        // Each array cell draws the objects of its block once; objects past
        // the bound are counted too.
        let inside = self.inside;
        self.line(&format!(
            "Objects: {} placed, {top} of them top-level and shown, {inside} inside blocks; {hidden} top-level objects hidden.",
            top + inside
        ))?;
        let used: HashSet<&str> = self
            .tallies
            .values()
            .flat_map(|t| t.layers.keys().map(String::as_str))
            .collect();
        let defined = self.doc.layers.iter().count();
        let blocks: Vec<_> = self
            .doc
            .block_records
            .iter()
            .filter(|b| !b.is_model_space() && !b.is_paper_space() && !b.name.starts_with("*D"))
            .collect();
        let placements: usize = self.placements.values().sum();
        let inserts: usize = self.inserts.values().sum();
        self.line(&format!(
            "Layers: {defined} defined, {} with shown objects. Blocks: {} definitions, {placements} placements{}.",
            used.len(),
            blocks.len(),
            by(placements, inserts)
        ))?;
        let xrefs: Vec<String> = blocks
            .iter()
            .filter(|b| super::annotation::external(b))
            .map(|b| {
                if b.xref_path.is_empty() {
                    b.name.clone()
                } else {
                    format!("{} ({})", b.name, b.xref_path)
                }
            })
            .collect();
        self.line(&if xrefs.is_empty() {
            "External references: none.".to_owned()
        } else {
            format!("External references (not opened): {}.", xrefs.join(", "))
        })?;
        let info = &self.doc.summary_info;
        let props: Vec<String> = [
            ("title", &info.title),
            ("subject", &info.subject),
            ("keywords", &info.keywords),
            ("comments", &info.comments),
        ]
        .into_iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(k, v)| format!("{k} {}", v.trim()))
        .collect();
        if !props.is_empty() {
            self.line(&format!("Properties: {}.", props.join("; ")))?;
        }
        let h = &self.doc.header;
        let (a, b) = (h.model_space_extents_min, h.model_space_extents_max);
        if [a.x, a.y, b.x, b.y].iter().all(|v| v.is_finite()) && a.x <= b.x && a.y <= b.y {
            self.line(&format!(
                "Model extents in the header: ({}, {}) to ({}, {}).",
                n(a.x),
                n(a.y),
                n(b.x),
                n(b.y)
            ))?;
        }
        Ok(())
    }

    /// How many model texts each view shows, wherever they are read, and
    /// where those read elsewhere are; `None` when the drawing has no tests
    /// left for its views.
    fn view_counts(
        &self,
        sheets: &[Sheet],
        views: &[View],
        seats: &HashMap<usize, Seat>,
        tests: &mut Tests,
    ) -> Option<Vec<Shown>> {
        let index: HashMap<&str, usize> = sheets
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.as_str(), i))
            .collect();
        let mut out = vec![Shown::default(); views.len()];
        for (i, p) in self.pieces.iter().enumerate() {
            let Some(r) = p.reading.as_ref().filter(|_| p.model) else {
                continue;
            };
            let layer = self.doc.layers.get(&p.layer).map(|l| l.handle.value());
            let at = seats.get(&i).and_then(|s| s.view);
            for (k, v) in views.iter().enumerate() {
                tests.one()?;
                if !v.shows(r.at, layer) {
                    continue;
                }
                let shown = &mut out[k];
                shown.texts += 1;
                if at == Some(k) {
                    continue;
                }
                shown.moved += 1;
                let place = match at {
                    Some(j) if views[j].layout == v.layout => Place::View(j),
                    Some(j) => Place::Sheet(index.get(views[j].layout.as_str()).copied()?),
                    None => Place::Model,
                };
                if let Some(n) = shown.places.get_mut(&place) {
                    *n += 1;
                } else if shown.places.len() < PLACES_NAMED {
                    shown.places.insert(place, 1);
                } else {
                    shown.more = true;
                }
            }
        }
        Some(out)
    }

    fn layout_lines(
        &mut self,
        name: &str,
        paper: bool,
        (views, seen, sheets): (&[View], Option<&[Shown]>, &[Sheet]),
    ) -> Result<()> {
        let Some(t) = self.tallies.get(name) else {
            return Ok(());
        };
        let (stored, shown) = (t.stored, t.shown);
        let types = counts(&t.types);
        let layers: Vec<String> = t
            .layers
            .iter()
            .map(|(layer, kinds)| format!("Layout {name}, layer {layer}: {}.", counts(kinds)))
            .collect();
        let blocks: Vec<(String, usize, usize)> = t
            .blocks
            .iter()
            .map(|(b, c)| (b.clone(), *c, t.inserts.get(b).copied().unwrap_or(*c)))
            .collect();
        let extent = t.extent;
        let drawn = t.drawn;
        let sampled = t.sampled;
        let mut lines = vec![format!(
            "Layout {name}: {stored} top-level objects stored, {shown} shown, {} hidden.",
            stored - shown
        )];
        if paper
            && let Some(layout) = self.layout_object(name)
            && layout.paper_width > 0.
            && layout.paper_height > 0.
        {
            let size = if layout.paper_size.is_empty() {
                String::new()
            } else {
                format!(" ({})", layout.paper_size)
            };
            lines.push(format!(
                "Paper {} × {} mm{size}.",
                n(layout.paper_width),
                n(layout.paper_height)
            ));
        }
        let mine = self.views_by_layout.get(name).cloned().unwrap_or_default();
        for (k, v) in mine.into_iter().map(|k| (k, &views[k])) {
            // A view without a size has no scale.
            let scale = if v.scale.is_finite() && v.scale > 0. {
                format!("scale {}, ", ratio(v.scale))
            } else {
                String::new()
            };
            let border = if v.border_hidden {
                ", its border hidden"
            } else {
                ""
            };
            let place = format!(
                "View {} (handle {}): {scale}centre ({}, {}) on the sheet, {} × {}{border}",
                v.id,
                v.handle,
                n(v.center[0]),
                n(v.center[1]),
                n(v.size[0]),
                n(v.size[1])
            );
            // Every model text the view shows, and where it is read when
            // another view shows it first.
            let texts = seen.map(|s| &s[k]);
            let mut elsewhere: BTreeMap<String, usize> = BTreeMap::new();
            for (place, count) in texts.map(|s| &s.places).into_iter().flatten() {
                let place = match *place {
                    Place::View(j) => format!("view {} of this sheet", views[j].id),
                    Place::Sheet(s) => format!("sheet {}", sheets[s].name),
                    Place::Model => "model space".to_owned(),
                };
                *elsewhere.entry(place).or_default() += count;
            }
            let read = match texts {
                Some(t) if t.more => {
                    let them = if t.moved == t.texts {
                        "all of them".to_owned()
                    } else {
                        format!("{} of them", t.moved)
                    };
                    format!(", {them} read on more than {PLACES_NAMED} other views and sheets")
                }
                Some(t) if t.moved > 0 => {
                    let places = joined(elsewhere.into_keys());
                    if t.moved == t.texts {
                        format!(", read on {places}")
                    } else {
                        format!(", {} of them read on {places}", t.moved)
                    }
                }
                _ => String::new(),
            };
            lines.push(match (v.window, v.limitation, texts) {
                (Some(w), _, Some(t)) => format!(
                    "{place}; it shows model x {} to {}, y {} to {}, and {} model texts in that area{read}.",
                    n(w[0]),
                    n(w[2]),
                    n(w[1]),
                    n(w[3]),
                    t.texts
                ),
                (Some(w), _, None) => format!(
                    "{place}; it shows model x {} to {}, y {} to {}; the model texts in that area are not counted.",
                    n(w[0]),
                    n(w[2]),
                    n(w[1]),
                    n(w[3])
                ),
                (None, Some(why), _) => format!("{place}; the model area it shows is not stated because {why}."),
                (None, None, _) => format!("{place}."),
            });
        }
        if !types.is_empty() {
            lines.push(format!("Layout {name} objects shown: {types}."));
        }
        lines.extend(layers);
        if !blocks.is_empty() {
            let mut v = blocks;
            v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            for part in v.chunks(24) {
                lines.push(format!(
                    "Layout {name} block placements: {}.",
                    joined(
                        part.iter()
                            .map(|(b, c, i)| format!("{b}: {c}{}", by(*c, *i)))
                    )
                ));
            }
        }
        let unit = self.unit_suffix();
        if let Some([x0, y0, x1, y1]) = drawn {
            lines.push(format!(
                "Layout {name}: what is drawn spans {}, from ({}, {}) to ({}, {}){}.",
                measured(&[x1 - x0, y1 - y0], &unit),
                n(x0),
                n(y0),
                n(x1),
                n(y1),
                if sampled {
                    "; splines are measured at points on them"
                } else {
                    ""
                }
            ));
        } else if let Some([x0, y0, x1, y1]) = extent.filter(|[x0, y0, x1, y1]| x0 < x1 || y0 < y1)
        {
            lines.push(format!(
                "Layout {name} extents of stored points: ({}, {}) to ({}, {}).",
                n(x0),
                n(y0),
                n(x1),
                n(y1)
            ));
        }
        for line in lines {
            self.line(&line)?;
        }
        Ok(())
    }

    fn layout_object(&self, name: &str) -> Option<&acadrust::objects::Layout> {
        match self.doc.objects.get(self.layout_objects.get(name)?) {
            Some(acadrust::objects::ObjectType::Layout(l)) => Some(l),
            _ => None,
        }
    }

    fn layers_section(&mut self, version: &str) -> Result<()> {
        // An older drawing stores no line weights: each layer draws with the
        // default weight.
        let weightless = super::weightless(version);
        let mut rows = vec![];
        let unit = self.unit_label();
        let unit = if unit.is_empty() {
            String::new()
        } else {
            format!(" {unit}")
        };
        let mut layers: Vec<_> = self.doc.layers.iter().collect();
        layers.sort_by(|a, b| a.name.cmp(&b.name));
        for layer in layers.iter().take(TABLE_ROWS) {
            let mut state = vec![if layer.is_off() { "off" } else { "on" }];
            if layer.is_frozen() {
                state.push("frozen");
            }
            if layer.is_locked() {
                state.push("locked");
            }
            if !layer.is_plottable {
                state.push("not plotted");
            }
            let mut text = format!(
                "Layer {}: {}; color {}; linetype {}; lineweight {}",
                layer.name,
                state.join(", "),
                record::color(&layer.color).to_string().trim_matches('"'),
                layer.line_type,
                if weightless {
                    "Default".to_owned()
                } else {
                    record::lineweight(&layer.line_weight)
                        .to_string()
                        .trim_matches('"')
                        .to_owned()
                },
            );
            if !layer.description.trim().is_empty() {
                text.push_str(&format!("; {}", layer.description.trim()));
            }
            let mut uses = vec![];
            for (layout, t) in &self.tallies {
                if let Some(kinds) = t.layers.get(&layer.name) {
                    let parts = kinds
                        .iter()
                        .map(|(k, c)| {
                            let key = (layer.name.clone(), k.clone());
                            match t.lengths.get(&key) {
                                Some(l) if *l > 0. => {
                                    let total = measured(&[*l], &unit);
                                    // A total over fewer objects says so.
                                    match t.measured.get(&key).copied().unwrap_or(0) {
                                        m if m < *c => {
                                            format!("{k} {c}, total length {total} of {m} of them")
                                        }
                                        _ => format!("{k} {c}, total length {total}"),
                                    }
                                }
                                _ => format!("{k} {c}"),
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("; ");
                    uses.push(format!("in {layout} {parts}"));
                }
            }
            if uses.is_empty() {
                text.push_str("; no shown top-level objects.");
            } else {
                text.push_str(&format!("; objects {}.", uses.join("; ")));
            }
            rows.push(text);
        }
        if rows.is_empty() {
            return Ok(());
        }
        self.heading("Layers", 2)?;
        if layers.len() > TABLE_ROWS {
            rows.push(format!(
                "{} more layers are not listed.",
                layers.len() - TABLE_ROWS
            ));
        }
        for row in rows {
            self.line(&row)?;
        }
        Ok(())
    }

    /// When the file ends before the objects, their records cannot name their
    /// styles and blocks. The decoder supplies defaults even for absent tables,
    /// so only report names also written in group 2 of the matching table.
    #[cold]
    fn table_names(&mut self, bytes: &[u8]) -> Result<()> {
        let mut lines = bytes.split(|&b| b == b'\n').map(<[u8]>::trim_ascii);
        let mut kind = &b""[..];
        let mut table = &b""[..];
        let mut in_tables = false;
        let mut seen = HashSet::new();
        while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
            match code {
                b"0" => {
                    kind = value;
                    if kind == b"EOF" || (in_tables && matches!(kind, b"ENDSEC" | b"SECTION")) {
                        break;
                    }
                    if matches!(kind, b"TABLE" | b"ENDTAB") {
                        table = b"";
                    }
                }
                b"2" if kind == b"SECTION" => {
                    in_tables = value == b"TABLES";
                    kind = b"";
                }
                b"2" if in_tables && kind == b"TABLE" => table = value,
                b"2" if in_tables && kind == table && !value.is_empty() => {
                    let Ok(name) = std::str::from_utf8(value) else {
                        continue;
                    };
                    if name.chars().any(char::is_control) {
                        continue;
                    }
                    let label = match kind {
                        b"LTYPE" if self.doc.line_types.get(name).is_some() => "LTYPE",
                        b"STYLE" if self.doc.text_styles.get(name).is_some() => "STYLE",
                        b"DIMSTYLE" if self.doc.dim_styles.get(name).is_some() => "DIMSTYLE",
                        b"BLOCK_RECORD"
                            if !name.starts_with('*')
                                && self.doc.block_records.get(name).is_some() =>
                        {
                            "BLOCK_RECORD"
                        }
                        _ => continue,
                    };
                    if seen.insert((label, name)) {
                        if seen.len() > TABLE_ROWS {
                            self.warn(
                                "Some DXF table names were omitted at the drawing table limit."
                                    .into(),
                            );
                            break;
                        }
                        if seen.len() == 1 {
                            self.heading("DXF TABLES", 2)?;
                        }
                        self.line(&format!("{label} {name}"))?;
                    }
                }
                _ => (),
            }
        }
        Ok(())
    }

    fn blocks_section(&mut self) -> Result<()> {
        let mut defs: Vec<_> = self
            .doc
            .block_records
            .iter()
            .filter(|b| {
                !b.is_model_space()
                    && !b.is_paper_space()
                    && !b.name.starts_with("*D")
                    && (!b.entity_handles.is_empty() || self.placements.contains_key(&b.name))
            })
            .collect();
        defs.sort_by(|a, b| a.name.cmp(&b.name));
        if defs.is_empty() {
            return Ok(());
        }
        self.heading("Block definitions", 2)?;
        let mut members_left = MEMBERS_LISTED;
        let mut equal = vec![];
        let total = defs.len();
        defs.truncate(TABLE_ROWS);
        // Definitions with few members share one section; larger ones get a
        // section each, after them.
        let large = |d: &&acadrust::BlockRecord| d.entity_handles.len() > SMALL_BLOCK;
        defs.sort_by_key(|d| large(d));
        for def in defs {
            if large(&def) {
                self.heading(&format!("Block {}", def.name), 3)?;
            }
            // A definition shows what its placements draw; one that nothing
            // places shows what a placement would draw. One that only hidden
            // placements reach shows nothing.
            let placed = self.placements.get(&def.name).copied().unwrap_or(0);
            let concealed = placed == 0 && self.reached.contains(&def.name);
            let inherited = self
                .placed_on
                .get(&def.name)
                .cloned()
                .unwrap_or_else(|| "0".to_owned());
            let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
            let mut tags = vec![];
            let mut members = vec![];
            let mut ordinal = 0;
            let mut hidden = 0;
            let mut shapes = 0;
            let mut groups = super::shape::Groups::default();
            for &id in &def.entity_handles {
                let Some(e) = self.doc.get_entity(id) else {
                    continue;
                };
                if matches!(
                    e,
                    EntityType::Block(_) | EntityType::BlockEnd(_) | EntityType::Seqend(_)
                ) || self.linked.parts.contains(&id)
                {
                    continue;
                }
                ordinal += 1;
                let (visible, layer) = super::shown(self.doc, e, &inherited);
                if !visible {
                    hidden += 1;
                }
                if !visible || concealed {
                    continue;
                }
                if let Some(found) = super::shape::shape(e) {
                    shapes += 1;
                    groups.add(found);
                }
                let (kind, _) = super::annotation::names(e);
                let kind = if kind == "MINSERT" { "INSERT" } else { kind };
                *kinds.entry(kind.to_owned()).or_default() += 1;
                if let EntityType::AttributeDefinition(a) = e {
                    tags.push(a.tag.clone());
                }
                if members.len() < MEMBERS_PER_BLOCK && members.len() < members_left {
                    let mut id_map = Map::new();
                    id_map.insert("block".into(), json!(def.name));
                    id_map.insert("member".into(), json!(format!("#{ordinal}")));
                    id_map.insert("type".into(), json!(kind));
                    id_map.insert("handle".into(), json!(super::handle(id)));
                    id_map.insert("layer".into(), json!(layer));
                    // A text member also states the text as it is drawn, through
                    // the columns stored apart.
                    let drawn =
                        matches!(e, EntityType::Text(_) | EntityType::MText(_)).then(|| {
                            let frame = super::Frame::identity();
                            let mut text = super::description(&self.notes, e, "", true, frame).0;
                            for &part in self.linked.columns.get(&id).into_iter().flatten() {
                                if let Some(EntityType::MText(t)) = self.doc.get_entity(part) {
                                    text.push('\n');
                                    text.push_str(&self.notes.paragraph(&t.value, &t.style));
                                }
                            }
                            text
                        });
                    let fields = record::fields(e, drawn.as_deref());
                    members.push(record::lines(&id_map, fields).join("\n"));
                }
            }
            members_left -= members.len();
            let shown: usize = kinds.values().sum();
            let inserts = self.inserts.get(&def.name).copied().unwrap_or(placed);
            let mut where_ = vec![];
            for (layout, t) in &self.tallies {
                if let Some(c) = t.blocks.get(&def.name) {
                    let i = t.inserts.get(&def.name).copied().unwrap_or(*c);
                    where_.push(format!("{layout}: {c}{}", by(*c, i)));
                }
            }
            let at = if where_.is_empty() {
                String::new()
            } else {
                format!(", top-level {}", where_.join(", "))
            };
            let placements = if concealed {
                "placed only where it is hidden".to_owned()
            } else {
                format!("{placed} placements{}{at}", by(placed, inserts))
            };
            // Hidden members are counted, never described.
            let stored = match (ordinal, hidden) {
                (0, _) => "no objects stored directly".to_owned(),
                (_, _) if concealed => format!("{ordinal} objects stored directly, none shown"),
                (_, 0) => format!("{ordinal} objects stored directly: {}", counts(&kinds)),
                (_, h) if shown == 0 => {
                    format!("{ordinal} objects stored directly, all {h} hidden")
                }
                (_, h) => format!(
                    "{ordinal} objects stored directly, {h} of them hidden; shown: {}",
                    counts(&kinds)
                ),
            };
            let unit = self.unit_suffix();
            let size = if concealed {
                String::new()
            } else {
                self.block_size(&def.name)
                    .map(|[x0, y0, x1, y1]| {
                        format!(" size {};", measured(&[x1 - x0, y1 - y0], &unit))
                    })
                    .unwrap_or_default()
            };
            let mut text = format!(
                "Block {}:{size} {placements}; {stored}; base point {}",
                def.name,
                record::point(def.base_point)
            );
            if shapes > 0 {
                text.push_str(&format!("; {}", closed_shapes(shapes)));
            }
            if let Some(shapes) = groups.equal(&unit) {
                equal.push(format!("Block {}: {shapes}.", def.name));
            }
            if !tags.is_empty() {
                text.push_str(&format!("; attribute tags {}", tags.join(", ")));
            }
            if super::annotation::external(def) {
                text.push_str(&format!(
                    "; external reference {} (not opened)",
                    def.xref_path
                ));
            }
            if !def.description.trim().is_empty() {
                text.push_str(&format!("; {}", def.description.trim()));
            }
            text.push('.');
            self.line(&text)?;
            let listed = members.len();
            for m in members {
                self.line(&m)?;
            }
            if listed < shown {
                self.line(&format!(
                    "{} more shown members of block {} are not listed; they are in doc.cad.",
                    shown - listed,
                    def.name
                ))?;
            }
        }
        if total > TABLE_ROWS {
            self.line(&format!(
                "{} more block definitions are not listed.",
                total - TABLE_ROWS
            ))?;
        }
        // Equal shapes in a section of their own, as those of a layout.
        if !equal.is_empty() {
            self.heading("Equal shapes in blocks", 2)?;
            for line in equal {
                self.line(&line)?;
            }
        }
        Ok(())
    }
}

/// Seat a stored piece of text: its anchor and size before any view.
pub(super) fn text_box(
    lines: &[String],
    height: f64,
    width: Option<f64>,
    attachment: Option<u8>,
) -> ([f64; 2], [f64; 2]) {
    let rows = lines.len().max(1) as f64;
    let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f64;
    let w = width.filter(|w| *w > 0.).unwrap_or(longest * height * 0.6);
    let h = if attachment.is_some() {
        rows * height * 5. / 3.
    } else {
        height * rows
    };
    let (dx, dy) = match attachment {
        Some(a) => {
            let a = a.clamp(1, 9) - 1;
            let dx = match a % 3 {
                0 => 0.,
                1 => -w / 2.,
                _ => -w,
            };
            let dy = match a / 3 {
                0 => -h,
                1 => -h / 2.,
                _ => 0.,
            };
            (dx, dy)
        }
        None => (0., 0.),
    };
    ([dx, dy], [w, h])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_order_takes_bands_then_columns_then_rows() {
        // Two columns of notes under a title; a gap of three heights between.
        let boxes = [
            [0., 90., 50., 100.], // 0 title
            [0., 60., 20., 70.],  // 1 left, upper
            [0., 48., 20., 58.],  // 2 left, lower (gap 2 < one height 10? no: 60-58=2)
            [60., 60., 80., 70.], // 3 right, upper
            [60., 48., 80., 58.], // 4 right, lower
        ];
        let order = reading_order(&boxes, &[10.; 5]);
        assert_eq!(order, [0, 1, 2, 3, 4]);
        // Without the column gap the same boxes read row by row.
        let near = [
            [0., 60., 20., 70.],
            [0., 48., 20., 58.],
            [25., 60., 45., 70.],
            [25., 48., 45., 58.],
        ];
        assert_eq!(reading_order(&near, &[10.; 4]), [0, 2, 1, 3]);
    }

    #[test]
    fn reading_order_survives_hostile_coordinates() {
        let mut boxes = vec![
            [f64::NAN, 0., 1., 1.],
            [1e300, -1e300, f64::INFINITY, 1e300],
        ];
        boxes.extend((0..10_000).map(|i| [0., f64::from(i), 1., f64::from(i) + 0.5]));
        let order = reading_order(&boxes, &vec![1.; boxes.len()]);
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..boxes.len()).collect::<Vec<_>>());
        // Texts all at one place keep their stored order.
        let same = vec![[5., 5., 6., 6.]; 1000];
        assert_eq!(
            reading_order(&same, &[1.; 1000]),
            (0..1000).collect::<Vec<_>>()
        );
    }

    #[test]
    fn areas_follow_empty_bands_and_pass_frames() {
        // Two drawn views side by side, each with two labels, inside a border.
        let texts = [
            [0., 50., 30., 52.],
            [0., 10., 20., 12.],
            [300., 50., 330., 52.],
            [300., 10., 320., 12.],
        ];
        let mut shapes = vec![[0., 14., 100., 48.], [300., 14., 400., 48.]];
        shapes.push([-10., -10., 410., 210.]);
        assert_eq!(areas(&texts, &shapes, 2.), [vec![0, 1], vec![2, 3]]);
        // A gap narrower than three text heights does not part them, nor does
        // a gap that a drawn object bridges.
        let near = [[0., 50., 30., 52.], [35., 50., 60., 52.]];
        assert_eq!(areas(&near, &[], 2.), [vec![0, 1]]);
        let far = [[0., 50., 30., 52.], [100., 50., 130., 52.]];
        assert_eq!(areas(&far, &[], 2.), [vec![0], vec![1]]);
        assert_eq!(areas(&far, &[[30., 50.5, 100., 51.5]], 2.), [vec![0, 1]]);
        // Bands come from the top.
        let stacked = [[0., 0., 10., 2.], [0., 100., 10., 102.]];
        assert_eq!(areas(&stacked, &[], 2.), [vec![1], vec![0]]);
    }

    #[test]
    fn areas_stay_bounded_on_hostile_boxes() {
        let mut texts = vec![[f64::NAN, 0., 1., 1.], [1e300, -1e300, 1e300, 1e300]];
        texts.extend((0..10_000).map(|i| {
            let x = f64::from(i % 100) * 50.;
            let y = f64::from(i / 100) * 50.;
            [x, y, x + 1., y + 1.]
        }));
        let many = vec![[0., 0., 1., 1.]; SHAPES + 1];
        let found = areas(&texts, &many, 1.);
        let mut all: Vec<usize> = found.concat();
        all.sort_unstable();
        assert_eq!(all, (0..texts.len()).collect::<Vec<_>>());
        // The text without a finite place comes last.
        assert_eq!(found.last().unwrap(), &vec![0]);
        // A text height of zero cuts nothing.
        assert_eq!(areas(&texts[2..5], &[], 0.).len(), 1);
    }

    #[test]
    fn numbered_notes_stay_whole_and_in_order() {
        let text = "GENERAL NOTES:\n1. Basin depth\nnot over 18 in.\n2) Rock\n12.1.\tSee P-304";
        let (head, list) = notes(text).unwrap();
        assert_eq!(head, "GENERAL NOTES:");
        assert_eq!(
            list,
            [
                "1. Basin depth\nnot over 18 in.",
                "2) Rock",
                "12.1.\tSee P-304"
            ]
        );
        assert_eq!(note_number("12.1.\tSee"), Some("12.1"));
        // Near misses: no mark after the number, a year, a decimal, one note.
        for line in ["1 EA VALVE", "2020. Revised", "3.5 m deep", "A. Letter"] {
            assert_eq!(note_number(line), None, "{line}");
        }
        assert_eq!(notes("NOTES:\n1. Only one"), None);
        assert_eq!(notes("3.5 m\n2.5 m"), None);
    }

    #[test]
    fn ratios_are_plain_where_they_are_whole() {
        assert_eq!(ratio(1. / 24.), "1:24");
        assert_eq!(ratio(2.), "2:1");
        assert_eq!(ratio(0.3), "0.3");
    }
}
