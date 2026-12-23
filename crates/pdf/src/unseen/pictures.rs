//! The small pictures and shadings of a page, and its faint shapes. The list of its paths has neither
//! the first ones nor the opacity of the others.
use super::notes::lies_over;
use super::shape::Area;
use super::{Drawn, Frame, Names, Paint, Scope, Source, State, Walk};
use crate::document::PdfDocument;
use crate::geometry::Rect;
use crate::object::Object;
use memchr::memmem;
use std::rc::Rc;
use std::sync::Arc;

/// How many of them are given back, at most.
const COUNT: usize = 1_000;

/// Where small things are painted that are no shapes in a colour of their own.
#[derive(Default)]
pub(crate) struct Small {
    /// Pictures, and colours that the drawing does not tell. A clip can leave a small part of a large
    /// picture. What lies below the ground of a box that was painted later is none.
    pub pictures: Vec<Rect>,
    /// What has less than half of its ink, as a watermark.
    pub faint: Vec<Rect>,
}

impl PdfDocument {
    /// The small things of a page whose sides are no longer than `most`.
    pub(crate) fn small_paints(&self, page: usize, most: f32) -> Small {
        let mut small = Small::default();
        let Ok(content) = self.cached_page_content(page) else {
            return small;
        };
        let has = |op: &[u8]| memmem::find(&content, op).is_some();
        if ![&b"Do"[..], b"sh", b"BI", b"gs"].into_iter().any(has) {
            return small;
        }
        let Ok((x0, y0, x1, y1)) = self.get_page_visible_box(page) else {
            return small;
        };
        let area = Area([x0, y0, x1, y1]);
        let resources = self.get_page_resources(page).unwrap_or(Object::Null);
        let mut walk = Walk::new(self, area, 1.0);
        let names = Names::of(&resources, self).unwrap_or_default();
        walk.frames.push(Frame {
            content: Arc::clone(&content),
            scope: Rc::new(Scope {
                names: Rc::new(names),
                outer: None,
            }),
            drawn: Drawn::Page,
        });
        walk.read(0, State::new(area), 0);
        let is_picture = |paint: &Paint| {
            let picture = paint.picture.as_ref();
            let known = paint.mark.is_told() && !paint.mark.is_mixed();
            picture.map_or(!known, |own| own.source != Source::Mask)
        };
        for (at, paint) in walk.paints.iter().enumerate() {
            let Area([x0, y0, x1, y1]) = paint.area;
            let covered = || {
                let later = &walk.paints[at + 1..];
                let over = |over: &Paint| over.opaque().is_some() && lies_over(over, paint.area);
                walk.may(later.len()) && later.iter().any(over)
            };
            let list = match paint {
                _ if (x1 - x0).max(y1 - y0) > most => continue,
                paint if paint.mark.alpha < 0.5 => &mut small.faint,
                paint if is_picture(paint) && !covered() => &mut small.pictures,
                _ => continue,
            };
            if list.len() < COUNT {
                list.push(Rect::new(x0, y0, x1 - x0, y1 - y0));
            }
        }
        small
    }
}
