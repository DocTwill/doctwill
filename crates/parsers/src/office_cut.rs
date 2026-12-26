//! Pictures that a Word or PowerPoint file crops, or draws at no size. Their own
//! text may stand in the part that is cut away, so a metafile among them gives only
//! the text of the part that is left, or none where that part cannot be told.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::office::{held::Drawings, joined::View};
use crate::tree::Node;
use zip::ZipArchive;

/// What is cut off a picture at the left, the top, the right and the bottom, in parts of
/// its width and height.
pub(crate) type Crop = [f32; 4];

/// Left, top, right and bottom of a cover in fractions of the whole frame.
pub(crate) type BoxArea = [f32; 4];

/// A picture used more than once must show the same words everywhere.
/// Combine the opaque rectangles of all placements. A very complex mask
/// withholds the drawing rather than trusting only some of the covers.
#[derive(Default)]
pub(crate) struct Covers(BTreeMap<String, Vec<BoxArea>>);

impl Covers {
    pub(crate) fn add(&mut self, file: String, mut areas: impl Iterator<Item = BoxArea>) {
        let Some(first) = areas.next() else { return };
        const ALL: BoxArea = [0., 0., 1., 1.];
        let masks = self.0.entry(file).or_default();
        for area in std::iter::once(first).chain(areas) {
            if masks.first() == Some(&ALL) {
                break;
            }
            if masks.contains(&area) {
                continue;
            }
            if masks.len() >= 16 || area == ALL {
                masks.clear();
                masks.push(ALL);
                break;
            }
            masks.push(area);
        }
    }

    pub(crate) fn extend(&mut self, others: Self) {
        for (name, areas) in others.0 {
            self.add(name, areas.into_iter());
        }
    }

    pub(crate) fn areas(&self, file: &str) -> &[BoxArea] {
        self.0.get(file).map_or(&[], Vec::as_slice)
    }
}

/// Pictures that some place of a document crops or draws at no size, by their digests.
#[derive(Default)]
pub(crate) struct Cut {
    pub pictures: HashSet<String>,
    /// What the places cut off together, for those that no place hides otherwise.
    pub crops: HashMap<String, Crop>,
    pub covers: Covers,
}

impl Cut {
    /// One more place cuts the picture. `None` is a place that may hide all of it.
    pub(crate) fn add(&mut self, digest: String, crop: Option<Crop>) {
        let known = self.pictures.contains(&digest);
        let before = self.crops.remove(&digest);
        let crop = if known { both(before, crop) } else { crop };
        if let Some(crop) = crop {
            self.crops.insert(digest.clone(), crop);
        }
        self.pictures.insert(digest);
    }
}

/// Pictures of which nothing is known but that some place hides part of them.
impl From<HashSet<String>> for Cut {
    fn from(pictures: HashSet<String>) -> Self {
        Self {
            pictures,
            ..Self::default()
        }
    }
}

/// What two places cut off together.
pub(crate) fn both(a: Option<Crop>, b: Option<Crop>) -> Option<Crop> {
    let (a, b) = (a?, b?);
    Some(std::array::from_fn(|i| a[i].max(b[i])))
}

/// The metafiles that some place of the package crops or draws at no size. `None` when a
/// part that shows pictures, or such a picture, cannot be read: then the file cannot say,
/// and no metafile of it gives its text. Few bytes are left in the package of those `drawings`.
pub(crate) fn cut(package: View<'_>, drawings: Option<&Drawings>, covers: &Covers) -> Option<Cut> {
    let mut zip = ZipArchive::new(package).ok()?;
    let mut parts = Vec::new();
    for name in zip.file_names() {
        let name = name.ok()?;
        if name.ends_with(".xml") && !name.contains("_rels/") {
            parts.push(name.into_owned());
        }
    }
    let mut pictures: BTreeMap<String, Option<Crop>> = BTreeMap::new();
    for name in covers.0.keys() {
        pictures.insert(name.clone(), Some([0.; 4]));
    }
    for part in parts {
        let xml = crate::tree::text(&mut zip, &part).ok()?;
        // Only a part that shows a picture can crop one or give it no size.
        if !(xml.contains("blip") || xml.contains("imagedata")) {
            continue;
        }
        let doc = crate::tree::parse(&xml).ok()?;
        let mut ids: BTreeMap<&str, Option<Crop>> = BTreeMap::new();
        for node in doc.descendants() {
            if let Some(crop) = cut_away(node)
                && let Some(id) = link(node)
            {
                (ids.entry(id).and_modify(|c| *c = both(*c, crop))).or_insert(crop);
            }
        }
        if ids.is_empty() {
            continue;
        }
        for target in crate::sheet_media::relations(&mut zip, &part).ok()? {
            if let Some(&crop) = ids.get(target.id.as_str()) {
                (pictures
                    .entry(target.part)
                    .and_modify(|c| *c = both(*c, crop)))
                .or_insert(crop);
            }
        }
    }
    let mut found = Cut::default();
    for (part, crop) in pictures {
        let bytes = crate::tree::bytes(&mut zip, &part).ok()?;
        let digest = if let Some(drawing) = drawings.and_then(|drawings| drawings.find(&bytes)) {
            // Nobody asks for one without words.
            drawing.words().map(|words| words.sha256.clone())
        } else {
            crate::pictures::may_say(&bytes).then(|| doctwill_core::sha256(&bytes))
        };
        if let Some(digest) = digest {
            if let Some(areas) = covers.0.get(&part) {
                found.covers.add(digest.clone(), areas.iter().copied());
            }
            found.add(digest, crop);
        }
    }
    Some(found)
}

/// The relationship of a picture's bytes.
fn link<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    match node.tag_name().name() {
        "blip" => crate::sheet_media::attribute(node, "embed")
            .or_else(|| crate::sheet_media::attribute(node, "link")),
        _ => crate::sheet_media::attribute(node, "id").or_else(|| node.attribute("relid")),
    }
}

/// What is cut off a picture that is cropped, or drawn with no width or no height. `None`
/// inside when that cannot be told.
fn cut_away(node: Node<'_, '_>) -> Option<Option<Crop>> {
    let hidden = match node.tag_name().name() {
        "blip" => {
            if no_size(node) {
                return Some(None);
            }
            let rect = child(node.parent_element()?, "srcRect")?;
            let sides = ["l", "t", "r", "b"].map(|k| rect.attribute(k));
            let cropped = sides.iter().any(|side| positive(*side));
            return cropped.then(|| in_a_frame(node).then(|| crop(sides)).flatten());
        }
        "imagedata" => {
            let cropped = ["croptop", "cropbottom", "cropleft", "cropright"]
                .iter()
                .any(|k| positive(node.attribute(*k)));
            let style = node
                .parent_element()
                .and_then(|shape| shape.attribute("style"));
            cropped || style.is_some_and(no_style_size)
        }
        _ => false,
    };
    hidden.then_some(None)
}

/// A picture of its own that fills a plain rectangle, so that nothing but its crop hides
/// part of it.
fn in_a_frame(blip: Node<'_, '_>) -> bool {
    let fill = blip.parent_element();
    let whole = fill
        .and_then(|fill| child(fill, "stretch"))
        .is_some_and(|s| child(s, "fillRect").is_none_or(|r| r.attributes().len() == 0));
    let plain = fill
        .and_then(|fill| fill.parent_element())
        .filter(|pic| pic.tag_name().name() == "pic")
        .and_then(|pic| child(pic, "spPr"))
        .and_then(|shape| child(shape, "prstGeom"))
        .is_some_and(|shape| shape.attribute("prst") == Some("rect"));
    whole && plain
}

/// The sides of a DrawingML crop: thousandths of a percent, or a number with its sign.
pub(crate) fn crop(sides: [Option<&str>; 4]) -> Option<Crop> {
    let mut crop = Crop::default();
    for (cut, side) in crop.iter_mut().zip(sides) {
        let Some(side) = side.map(str::trim) else {
            continue;
        };
        let part = match side.strip_suffix('%') {
            Some(percent) => percent.trim().parse::<f32>().ok()? / 100.,
            None => side.parse::<f32>().ok()? / 100_000.,
        };
        if !part.is_finite() {
            return None;
        }
        // A negative number adds a margin.
        *cut = part.max(0.);
    }
    Some(crop)
}

/// A number above zero at the start of a value such as `6554f`, `0.1` or `5pt`.
fn positive(value: Option<&str>) -> bool {
    value.is_some_and(|v| number(v).is_some_and(|n| n > 0.))
}

fn number(value: &str) -> Option<f64> {
    let value = value.trim();
    let end = value
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(value.len());
    value[..end].parse().ok()
}

/// A DrawingML picture whose extent, or the extent of a shape or group around it,
/// has no width or no height.
fn no_size(blip: Node<'_, '_>) -> bool {
    for node in blip.ancestors().skip(1) {
        // The group of a whole slide says no size of its own: PowerPoint writes 0 by 0.
        if node.tag_name().name() == "spTree" {
            break;
        }
        let empty = |ext: Node<'_, '_>| {
            ["cx", "cy"]
                .iter()
                .any(|k| ext.attribute(*k).and_then(number) == Some(0.))
        };
        if child(node, "extent").is_some_and(empty) {
            return true;
        }
        let shape = child(node, "spPr").or_else(|| child(node, "grpSpPr"));
        if shape
            .and_then(|s| child(s, "xfrm"))
            .or_else(|| child(node, "xfrm"))
            .and_then(|x| child(x, "ext"))
            .is_some_and(empty)
        {
            return true;
        }
        if node.tag_name().name() == "drawing" {
            break;
        }
    }
    false
}

/// A VML shape whose style gives it no width or no height.
fn no_style_size(style: &str) -> bool {
    style.split(';').any(|item| {
        let Some((key, value)) = item.split_once(':') else {
            return false;
        };
        // The names in a style do not depend on case.
        let key = key.trim().to_ascii_lowercase();
        matches!(key.as_str(), "width" | "height") && number(value) == Some(0.)
    })
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_with_units_or_fractions_count_as_numbers() {
        assert!(positive(Some("6554f")) && positive(Some("0.1")) && positive(Some("5pt")));
        assert!(!positive(Some("0")) && !positive(Some("-3000")) && !positive(None));
        assert!(no_style_size("position:absolute;width:0;height:20pt"));
        assert!(no_style_size("WIDTH:0PT;HEIGHT:20pt"));
        assert!(!no_style_size("width:10pt;height:20pt"));
    }

    #[test]
    fn places_cut_a_picture_together() {
        assert_eq!(
            crop([Some("25000"), None, Some("12.5%"), Some("-3000")]),
            Some([0.25, 0., 0.125, 0.])
        );
        assert_eq!(crop([Some("25000"), Some("half"), None, None]), None);
        let mut cut = Cut::default();
        cut.add("a".into(), Some([0.25, 0., 0., 0.]));
        cut.add("a".into(), Some([0.1, 0., 0.5, 0.]));
        assert_eq!(cut.crops["a"], [0.25, 0., 0.5, 0.]);
        // One place that may hide all of it is enough, in either order.
        cut.add("a".into(), None);
        cut.add("a".into(), Some([0.1, 0., 0., 0.]));
        cut.add("b".into(), None);
        assert!(cut.crops.is_empty() && cut.pictures.len() == 2);
    }
}
