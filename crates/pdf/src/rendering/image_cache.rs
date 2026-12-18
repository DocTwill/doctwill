//! Final premultiplied samples of indirect image XObjects. A cache belongs
//! to one open document, including when a fresh renderer draws each page.
//! Position, opacity, blend mode and clipping are applied on every paint.
use crate::object::{Object, ObjectRef};
use crate::PdfDocument;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use tiny_skia::{Pixmap, Transform};

/// Clip the actual parallelogram of an image placement to the page.
/// Charging its axis-aligned bounding box would make a diagonal one-row
/// strip cost almost as much as a complete page.
pub(super) fn covered_pixels(t: Transform, w: u32, h: u32) -> u64 {
    let (x, y) = (f64::from(t.tx), f64::from(t.ty));
    let (a, b, c, d) = (
        f64::from(t.sx),
        f64::from(t.ky),
        f64::from(t.kx),
        f64::from(t.sy),
    );
    let mut points = vec![
        [x, y],
        [x + a, y + b],
        [x + a + c, y + b + d],
        [x + c, y + d],
    ];
    let mut out = Vec::with_capacity(8);
    for (axis, edge, side) in [
        (0, 0., 1.),
        (1, 0., 1.),
        (0, f64::from(w), -1.),
        (1, f64::from(h), -1.),
    ] {
        let Some(&last) = points.last() else {
            return 0;
        };
        let mut from = last;
        for &to in &points {
            let inside = |p: [f64; 2]| (p[axis] - edge) * side >= 0.;
            if inside(from) != inside(to) {
                let ratio = (edge - from[axis]) / (to[axis] - from[axis]);
                let mut cross = to;
                cross[axis] = edge;
                cross[1 - axis] = from[1 - axis] + ratio * (to[1 - axis] - from[1 - axis]);
                out.push(cross);
            }
            if inside(to) {
                out.push(to);
            }
            from = to;
        }
        std::mem::swap(&mut points, &mut out);
        out.clear();
    }
    let mut area = 0.;
    let mut boundary = 0.;
    for (p, q) in points.iter().zip(points.iter().cycle().skip(1)) {
        area += p[0] * q[1] - q[0] * p[1];
        boundary += (p[0] - q[0]).hypot(p[1] - q[1]);
    }
    if area == 0. {
        return 0;
    }
    // A diagonal can touch an extra pixel on each side of its boundary.
    let extra = if b == 0. && c == 0. {
        0.
    } else {
        boundary * 0.5
    };
    ((area.abs() * 0.5 + extra).ceil() as u64).min(u64::from(w) * u64::from(h))
}

/// Charge every attempted source decode, including every auxiliary plane.
/// This work is independent of how small a result will be painted.
pub(super) fn source_cost(doc: &PdfDocument, image: &Object) -> u64 {
    let area = |o: &Object| {
        let dim = |name: &str| {
            o.as_dict()?
                .get(name)
                .and_then(|v| doc.resolve_object(v).ok())?
                .as_integer()
                .and_then(|v| u64::try_from(v).ok())
        };
        dim("Width")
            .unwrap_or_default()
            .saturating_mul(dim("Height").unwrap_or_default())
            .clamp(1, crate::decoders::SCAN_PIXELS)
    };
    let mut cost = area(image);
    // A DCT thumbnail on a contact sheet costs about a quarter as
    // much per source pixel as expanding and compositing a raw plane.
    if image
        .as_dict()
        .and_then(|d| d.get("Filter"))
        .and_then(Object::as_name)
        == Some("DCTDecode")
    {
        cost = cost.div_ceil(4);
    }
    for key in ["Mask", "SMask"] {
        if let Some(plane) = image
            .as_dict()
            .and_then(|d| d.get(key))
            .and_then(|v| doc.resolve_object(v).ok())
        {
            if plane.as_dict().is_some() {
                cost += area(&plane);
            }
        }
    }
    cost
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Key {
    object: ObjectRef,
    target: Option<(u32, u32)>,
    basis: [u32; 4],
}

impl Key {
    pub(super) fn new(
        object: Option<ObjectRef>,
        image: &Object,
        spaces: &HashMap<String, Object>,
        t: Transform,
        target: Option<(u32, u32)>,
    ) -> Option<Self> {
        // Inline images have no identity. A resource name can refer to
        // different colour spaces in two forms or on two different pages.
        let object = object?;
        let dict = image.as_dict()?;
        if !spaces.is_empty() {
            if dict.contains_key("Mask") || dict.contains_key("SMask") {
                return None;
            }
            let name = dict.get("ColorSpace")?.as_name()?;
            if spaces.contains_key(name) {
                return None;
            }
        }
        Some(Self {
            object,
            target,
            basis: [t.sx, t.kx, t.ky, t.sy].map(f32::to_bits),
        })
    }
}

pub(super) struct Prepared {
    pub(super) pixels: Pixmap,
    pub(super) resized: bool,
}

// One complete 32 MP page, or many smaller figures. An object outside
// the allowance still paints, but is not retained. The entry limit
// independently bounds the cost of many tiny icons.
const MAX_BYTES: usize = 128 << 20;
const MAX_ENTRIES: usize = 256;

#[derive(Default)]
pub(crate) struct ImageCache {
    // None records a failed preparation. The same broken stream may
    // otherwise be decompressed on every one-pixel placement.
    entries: HashMap<Key, Option<Arc<Prepared>>>,
    order: VecDeque<Key>,
    bytes: usize,
    #[cfg(test)]
    hits: usize,
}

impl ImageCache {
    pub(super) fn get(&mut self, key: Key) -> Option<Option<Arc<Prepared>>> {
        let value = self.entries.get(&key)?.clone();
        if self.order.back() != Some(&key) {
            self.order.retain(|k| *k != key);
            self.order.push_back(key);
        }
        #[cfg(test)]
        {
            self.hits += 1;
        }
        Some(value)
    }
    pub(super) fn insert(&mut self, key: Key, image: Option<Arc<Prepared>>) {
        let bytes = image.as_ref().map_or(0, |v| v.pixels.data().len());
        if bytes > MAX_BYTES || self.entries.contains_key(&key) {
            return;
        }
        while self.bytes + bytes > MAX_BYTES || self.entries.len() >= MAX_ENTRIES {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some(Some(item)) = self.entries.remove(&old) {
                self.bytes -= item.pixels.data().len();
            }
        }
        self.entries.insert(key, image);
        self.order.push_back(key);
        self.bytes += bytes;
    }
}

// A full 32 MP blit took 0.18 CPU seconds at nearest and 1.63
// seconds at bicubic. Count ten units for a filtered sample and one
// for a direct copy. Keep up to 64 filtered layers at ordinary sizes.
pub(super) const FILTER_COST: u64 = 10;
pub(super) const PAGE_WORK: u64 = 64 * 4_000_000 * FILTER_COST;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::MutexExt;
    use crate::rendering::{PageRenderer, RenderOptions};
    use std::fmt::Write;

    fn two_pages(commands: &str) -> PdfDocument {
        sample(commands, 10)
    }

    fn sample(commands: &str, width: u32) -> PdfDocument {
        let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 10] /Resources << /XObject << /I 5 0 R >> >> /Contents 6 0 R >>";
        let mut bytes = "%PDF-1.7\n".to_owned();
        let mut offsets = Vec::new();
        for object in [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_owned(),
            page.to_owned(),
            page.to_owned(),
            format!("<< /Type /XObject /Subtype /Image /Width {width} /Height 10 /BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter /ASCIIHexDecode /Length 601 >>\nstream\n{}>\nendstream", "FF0000".repeat(100)),
            format!("<< /Length {} >>\nstream\n{commands}\nendstream",commands.len()),
        ] {
            offsets.push(bytes.len());
            writeln!(&mut bytes,"{} 0 obj\n{object}\nendobj", offsets.len()).unwrap();
        }
        let xref = bytes.len();
        bytes.push_str("xref\n0 7\n0000000000 65535 f \n");
        for offset in offsets {
            writeln!(&mut bytes, "{offset:010} 00000 n ").unwrap();
        }
        writeln!(
            &mut bytes,
            "trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
        )
        .unwrap();
        PdfDocument::from_bytes(bytes.into_bytes()).unwrap()
    }

    #[test]
    fn repeats_share_samples_but_each_position_and_clip_still_apply() {
        let doc = two_pages("q 6 0 0 6 2 2 cm /I Do Q q 10 2 3 6 re W n 6 0 0 6 10 2 cm /I Do Q");
        let render = |page, dpi| {
            let mut options = RenderOptions::default().as_raw();
            options.dpi = dpi;
            let mut painter = PageRenderer::new(options);
            let result = painter.render_page(&doc, page).unwrap();
            assert_eq!(painter.image_failures(), 0);
            result
        };
        for i in 0..2 {
            let page = render(i, 72);
            assert_eq!((page.width, page.height), (20, 10));
            let pixel = |x: usize| &page.data[(5 * 20 + x) * 4..(5 * 20 + x) * 4 + 3];
            assert_eq!(pixel(4), [255, 0, 0]);
            assert_eq!(pixel(11), [255, 0, 0]);
            assert_eq!(pixel(15), [255, 255, 255]);
        }
        {
            let cache = doc.rendered_images.lock_or_recover();
            assert_eq!(cache.hits, 3);
            assert_eq!(cache.entries.len(), 1);
        }
        render(1, 144);
        let cache = doc.rendered_images.lock_or_recover();
        assert_eq!(cache.entries.len(), 2);
        assert_eq!(cache.hits, 4);
    }

    #[test]
    fn repeated_full_page_paints_stop_but_later_marks_survive() {
        let mut commands = "q 20 0 0 10 0 0 cm /I Do Q ".repeat(1001);
        commands.push_str("0 0 1 rg 0 0 5 10 re f");
        let doc = two_pages(&commands);
        let mut options = RenderOptions::default().as_raw();
        options.dpi = 72;
        let mut painter = PageRenderer::new(options);
        for i in 0..2 {
            let page = painter.render_page(&doc, i).unwrap();
            assert_eq!(painter.skipped_image_paints(), 937);
            assert_eq!(painter.image_failures(), 0);
            assert_eq!(&page.data[0..3], &[0, 0, 255]);
            assert_eq!(&page.data[40..43], &[255, 0, 0]);
        }
        assert_eq!(doc.rendered_images.lock_or_recover().hits, 2001);
    }

    #[test]
    fn a_failed_decode_is_reused_and_counted_for_every_placement() {
        let commands = "q 1 0 0 1 1 1 cm /I Do Q ".repeat(1_000);
        let doc = sample(&commands, u32::MAX);
        let mut options = RenderOptions::default().as_raw();
        options.dpi = 72;
        let mut renderer = PageRenderer::new(options);
        renderer.render_page(&doc, 0).unwrap();
        assert_eq!(renderer.image_failures(), 1_000);
        assert_eq!(renderer.skipped_image_paints(), 0);
        let cache = doc.rendered_images.lock_or_recover();
        assert_eq!(cache.hits, 999);
        assert_eq!(cache.bytes, 0);
    }

    #[test]
    fn hundreds_of_adjacent_strips_do_not_exhaust_the_page_budget() {
        let mut commands = String::new();
        for i in 0..500 {
            writeln!(commands, "q 20 0 0 0.02 0 {} cm /I Do Q", i as f32 / 50.).unwrap();
        }
        let doc = two_pages(&commands);
        let mut options = RenderOptions::default().as_raw();
        options.dpi = 3600;
        let mut renderer = PageRenderer::new(options);
        let page = renderer.render_page(&doc, 0).unwrap();
        assert_eq!(renderer.image_failures(), 0);
        assert_eq!(renderer.skipped_image_paints(), 0);
        assert_eq!(page.height, 500);
        assert!(page
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [255, 0, 0, 255]));
    }

    #[test]
    fn inline_or_resource_dependent_images_cannot_alias() {
        let object = Object::Dictionary(HashMap::from([(
            "ColorSpace".into(),
            Object::Name("paint".into()),
        )]));
        let spaces = HashMap::from([("paint".into(), Object::Name("DeviceRGB".into()))]);
        assert!(Key::new(None, &object, &spaces, Transform::identity(), None).is_none());
        assert!(Key::new(
            Some(ObjectRef::new(1, 0)),
            &object,
            &spaces,
            Transform::identity(),
            None
        )
        .is_none());
    }

    #[test]
    fn invisible_placements_do_not_consume_source_or_paint_work() {
        let commands =
            "q 20 0 0 10 -90 -90 cm /I Do Q ".repeat(2000) + "q 20 0 0 10 0 0 cm /I Do Q";
        let doc = two_pages(&commands);
        let mut options = RenderOptions::default().as_raw();
        options.dpi = 72;
        let mut painter = PageRenderer::new(options);
        let page = painter.render_page(&doc, 0).unwrap();
        assert_eq!(painter.skipped_image_paints(), 0);
        assert_eq!(doc.rendered_images.lock_or_recover().hits, 0);
        assert_eq!(&page.data[..3], &[255, 0, 0]);
    }

    #[test]
    fn a_rotated_strip_costs_less_than_its_box() {
        let t = Transform::from_row(300., 300., -1., 1., 50., 10.);
        let covered = covered_pixels(t, 500, 500);
        assert!((600..1100).contains(&covered));
        assert!(covered_pixels(t, 100, 100) < covered);
        assert_eq!(covered_pixels(t, 10, 10), 0);
    }

    #[test]
    fn fully_clipped_images_do_not_consume_the_decode_allowance() {
        let commands =
            "q 0 0 2 2 re W n 5 0 0 5 10 4 cm /I Do Q ".repeat(80) + "q 5 0 0 5 10 4 cm /I Do Q";
        let doc = two_pages(&commands);
        let mut options = RenderOptions::default().as_raw();
        options.dpi = 72;
        let mut painter = PageRenderer::new(options);
        let page = painter.render_page(&doc, 0).unwrap();
        assert_eq!(painter.skipped_image_paints(), 0);
        assert_eq!(doc.rendered_images.lock_or_recover().hits, 0);
        let pos = (20 * 3 + 12) * 4;
        assert_eq!(&page.data[pos..pos + 3], &[255, 0, 0]);
    }

    #[test]
    fn many_tiny_images_evict_the_oldest() {
        let mut cache = ImageCache::default();
        let key = |i| Key {
            object: ObjectRef::new(i, 0),
            target: None,
            basis: [0; 4],
        };
        for n in 0..=MAX_ENTRIES {
            cache.insert(
                key(n as u32),
                Some(Arc::new(Prepared {
                    pixels: Pixmap::new(2, 3).unwrap(),
                    resized: false,
                })),
            );
        }
        assert!(cache.get(key(0)).is_none());
        assert!(cache.get(key(1)).is_some());
        assert_eq!(cache.bytes, MAX_ENTRIES * 24);
    }
}
