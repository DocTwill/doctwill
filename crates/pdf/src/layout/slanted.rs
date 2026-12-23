//! A diagonal run advances across rows as well as columns (ISO 32000-1
//! §9.4.4). Neither its origin nor its flattened box places it in a cell.
use super::TextSpan;
use crate::geometry::Rect;

/// Allow the same small skew as the page orientation check: about one
/// unit of drift in ten.
const SKEW: f32 = 6.0;

/// Quarter turns can be intentional table headings.
pub fn is_slanted(degrees: f32) -> bool {
    degrees.abs() > SKEW && (degrees - (degrees / 90.).round() * 90.).abs() > SKEW
}

/// The angle of a run that is painted over the lines of a page, as a stamp is. Its letters stand
/// upright, but it is read by itself as a diagonal run is. No text matrix has this angle.
pub(crate) const STAMP: f32 = 360.0;

impl TextSpan {
    pub fn is_slanted(&self) -> bool {
        is_slanted(self.rotation_degrees) || self.is_stamp()
    }

    pub fn is_stamp(&self) -> bool {
        self.rotation_degrees == STAMP
    }

    /// Whether the run goes up or down the page as a viewer shows it, or stands
    /// on its head.
    pub(crate) fn is_turned(&self) -> bool {
        let shown = self.rotation_degrees - self.page_rotation_applied as f32;
        (shown - (shown / 360.).round() * 360.).abs() > SKEW
    }
}

/// Extraction keeps these runs together at the end, including on pages
/// with annotations. Finding the boundary costs nothing per body span.
pub(crate) fn body_len(spans: &[TextSpan]) -> usize {
    spans
        .iter()
        .rposition(|s| !s.is_slanted())
        .map_or(0, |i| i + 1)
}

/// A line of a page that is not level.
#[derive(Clone, Debug)]
pub struct TurnedLine {
    /// The hull in the coordinates of the page.
    pub bbox: Rect,
    pub text: String,
    /// The size of its largest letters.
    pub size: f32,
    pub degrees: f32,
}

/// The lines of a stamp or chart, each with its hull.
pub fn slanted_lines(spans: Vec<TextSpan>) -> Vec<(Rect, String)> {
    let lines = turned_lines(spans).into_iter();
    lines.map(|line| (line.bbox, line.text)).collect()
}

/// Read the lines of a stamp or chart in its own frame. The text matrix
/// turns the origin, but the advance is already measured along the run.
/// Keep the hull in page coordinates for citations.
pub fn turned_lines(mut spans: Vec<TextSpan>) -> Vec<TurnedLine> {
    let mut lines = Vec::new();
    // As in order_rotated_blocks, nearly identical directions belong
    // together. Use the first angle in each group as the common frame.
    spans.sort_by(|a, b| a.rotation_degrees.total_cmp(&b.rotation_degrees));
    let mut groups = Vec::new();
    let mut rest = spans.as_slice();
    while let Some(first) = rest.first() {
        let n = rest.partition_point(|s| s.rotation_degrees - first.rotation_degrees < 0.5);
        let (group, next) = rest.split_at(n.max(1));
        groups.push((group.iter().map(|s| s.sequence).min(), group));
        rest = next;
    }
    groups.sort_by_key(|(sequence, _)| *sequence);
    for (_, group) in groups {
        let (sin, cos) = group[0].rotation_degrees.to_radians().sin_cos();
        let mut runs: Vec<_> = group
            .iter()
            .map(|s| {
                let b = s.bbox;
                (b.x * cos + b.y * sin, b.y * cos - b.x * sin, s)
            })
            .collect();
        runs.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut rest = runs.as_mut_slice();
        while let Some(&(_, y, first)) = rest.first() {
            // Use the same baseline and word gaps as upright side notes.
            let n = rest.partition_point(|r| r.1 > y - first.font_size * 0.3);
            let (line, below) = rest.split_at_mut(n.max(1));
            line.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut text = String::new();
            let mut bounds = first.page_bbox();
            let mut end = line[0].0;
            for &(x, _, s) in line.iter() {
                if !text.is_empty() && (x - end > s.font_size * 0.12 || s.split_boundary_before) {
                    text.push(' ');
                }
                text.push_str(&s.text);
                bounds = bounds.union(&s.page_bbox());
                end = x + s.bbox.width;
            }
            if !text.trim().is_empty() {
                let sizes = line.iter().map(|(_, _, s)| s.font_size);
                lines.push(TurnedLine {
                    bbox: bounds,
                    text: text.split_whitespace().collect::<Vec<_>>().join(" "),
                    size: sizes.fold(0., f32::max),
                    degrees: group[0].rotation_degrees,
                });
            }
            rest = below;
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::tree_tests::from_objects;

    #[test]
    fn skew_and_quarter_turns_stay_in_the_grid() {
        for axis in [-180., -90., 0., 90., 180., 270.] {
            for delta in [-2., 0., 2.] {
                assert!(!is_slanted(axis + delta));
            }
            for delta in [-45., -30., 30., 45.] {
                assert!(is_slanted(axis + delta));
            }
        }
        assert!(!is_slanted(f32::NAN));
    }

    #[test]
    fn tagged_text_and_table_words_share_the_same_body() {
        let stream = "/TD <</MCID 0>> BDC BT /F 10 Tf 42 200 Td (Left) Tj ET \
                      BT /F 22 Tf .7 .7 -.7 .7 42 200 Tm (Across) Tj ET EMC \
                      /TD <</MCID 1>> BDC BT /F 10 Tf 180 200 Td (Right) Tj ET EMC";
        let pdf = from_objects(&[
            "<</Type/Catalog/Pages 2 0 R/StructTreeRoot 6 0 R>>".into(),
            "<</Type/Pages/Count 1/Kids[3 0 R]>>".into(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 320 400]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>".into(),
            format!("<</Length {}>>\nstream\n{stream}\nendstream", stream.len()),
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".into(),
            "<</Type/StructTreeRoot/K[<</S/Table/Pg 3 0 R/K[<</S/TR/K[<</S/TD/Pg 3 0 R/K 0>><</S/TD/Pg 3 0 R/K 1>>]>>]>>]>>".into(),
        ]);
        for text in [
            pdf.extract_text(0).unwrap(),
            pdf.to_markdown(0, &Default::default()).unwrap(),
        ] {
            assert!(text.contains("Left") && text.contains("Right"), "{text}");
            assert_eq!(text.matches("Across").count(), 1);
            assert_eq!(text.lines().last(), Some("Across"));
        }
        let order = crate::pipeline::page_order::body_order(&pdf, 0).unwrap();
        assert_eq!(order.len(), 2);
        assert!(order.iter().all(|s| !s.span.is_slanted()));
    }
}
