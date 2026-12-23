//! Soft masks (ISO 32000-1, 11.5). A text that is painted through one shows only where the mask lets
//! light through, and a mask can let none through at all.
use super::light::Shade;
use super::shape::{Area, Clip, Shape};
use super::{
    bits, entry, from_cmyk, parts, Colour, Drawn, Ground, Ink, Near, Paint, Point, State, Walk,
    ALL, BLACK, SAME,
};
use crate::content::graphics_state::Matrix;
use crate::document::PdfDocument;
use crate::object::{Object, ObjectRef};
use std::cell::OnceCell;
use std::rc::Rc;

/// The part of the work that is left for a page that one mask can take.
const SHARE: usize = 8;

/// A mask as a graphics state dictionary tells it.
pub(super) struct Soft {
    /// What it is taken from, if nothing else changes its values.
    group: Option<ObjectRef>,
    /// Whether the opacity of the group counts and not its light.
    opacity: bool,
    /// The colour under the group.
    back: Colour,
}

/// A mask at the place where it was set.
pub(super) struct Mask {
    soft: Rc<Soft>,
    matrix: Matrix,
    /// What its group paints, if that is known.
    paints: OnceCell<Option<Vec<(usize, Paint)>>>,
}

impl Soft {
    /// None if the entry takes away the mask that there is.
    pub fn of(doc: &PdfDocument, mask: &Object) -> Option<Rc<Self>> {
        if mask.as_name() == Some("None") {
            return None;
        }
        let kind = entry(doc, mask, "S");
        let kind = kind.as_ref().and_then(Object::as_name);
        let changed = entry(doc, mask, "TR").is_some_and(|way| way.as_name() != Some("Identity"));
        let told = !changed && matches!(kind, Some("Alpha" | "Luminosity"));
        let group = mask.as_dict().and_then(|mask| mask.get("G"));
        let back = mask.as_dict().and_then(|mask| mask.get("BC"));
        let back = back.and_then(|back| parts(doc, back));
        let back = match back.as_deref() {
            Some(&[light]) => Ink::Colour([light; 3]),
            Some(&[r, g, b]) => Ink::Colour([r, g, b]),
            Some(&[c, m, y, k]) => from_cmyk(c, m, y, k),
            Some(_) => Ink::Unknown,
            None => BLACK,
        };
        let (told, back) = match back {
            Ink::Colour(back) => (told, back),
            _ => (false, [0.0; 3]),
        };
        Some(Rc::new(Self {
            group: group.and_then(Object::as_reference).filter(|_| told),
            opacity: kind == Some("Alpha"),
            back,
        }))
    }

    /// How much light it can let through at a point.
    fn light(&self, ground: &Ground, point: Point) -> f32 {
        if !self.opacity {
            return ground.shade_over(Shade::of(self.back), point).light();
        }
        let over = ground.paints().filter(|paint| paint.holds(point));
        let left = over.map(|paint| match paint.mark.paints() {
            true => 1.0 - paint.mark.alpha,
            false => 1.0,
        });
        1.0 - left.product::<f32>()
    }
}

impl Walk<'_> {
    /// A mask that is set now. The same one at the same place is looked at once.
    pub(super) fn mask(&mut self, soft: &Rc<Soft>, matrix: &Matrix) -> Rc<Mask> {
        let at = [matrix.a, matrix.b, matrix.c, matrix.d, matrix.e, matrix.f].map(f32::to_bits);
        let new = || {
            Rc::new(Mask {
                soft: Rc::clone(soft),
                matrix: *matrix,
                paints: OnceCell::new(),
            })
        };
        let known = self.soft_masks.entry((Rc::as_ptr(soft), at));
        Rc::clone(known.or_insert_with(new))
    }

    /// The points of the glyphs of a text at which all its masks let light through,
    /// if one of them takes any away.
    pub(super) fn lit(
        &self,
        masks: &[Rc<Mask>],
        core: &Area,
        spots: &[[Point; 9]],
    ) -> Option<Vec<u16>> {
        let mut lit = vec![ALL; spots.len()];
        for mask in masks {
            let Some(paints) = mask.paints.get_or_init(|| self.group_paints(mask)) else {
                continue;
            };
            if !self.may(paints.len()) {
                break;
            }
            let near = paints.iter().rev().filter(|(_, paint)| paint.meets(core));
            let near = near.map(|(turn, paint)| (*turn, Near::of(paint, core)));
            let ground = Ground(near.collect());
            let points: usize = ground.paints().map(|paint| 1 + paint.points()).sum();
            if !self.may(9 * spots.len() * (1 + points)) {
                break;
            }
            for (lit, spots) in lit.iter_mut().zip(spots) {
                *lit &= bits(spots, |spot| mask.soft.light(&ground, spot) > SAME);
            }
        }
        lit.iter().any(|points| *points != ALL).then_some(lit)
    }

    /// What the group of a mask paints, the first one first. A text in it may leave
    /// every point of its place free.
    fn group_paints(&self, mask: &Mask) -> Option<Vec<(usize, Paint)>> {
        // A mask can be drawn through itself.
        let id = mask.soft.group.filter(|_| !self.in_mask)?;
        let form = self.doc.shared_object(id).ok()?;
        let given = self.patience.get() / SHARE;
        let mut walk = Walk::new(self.doc, self.page, self.unit);
        walk.in_mask = true;
        walk.patience.set(given);
        let mut state = State::new(self.page);
        state.matrix = mask.matrix;
        walk.form(id, &form, state, Drawn::Page, None, 0);
        let left = walk.patience.get();
        if !self.may(given - left) || left == 0 {
            return None;
        }
        let texts = walk.runs.iter().filter_map(|run| {
            let mut mark = *run.marks.first()?;
            if run.kind.coloured(self.doc) {
                mark = mark.unknown();
            }
            mark.partly = true;
            let paint = Paint {
                area: run.place(),
                shape: Shape::plain(run.place()),
                clip: Clip::new(self.page),
                mark,
                picture: None,
            };
            Some((Ground::after(run.above), paint))
        });
        let strips = walk.strips.iter().map(|strip| {
            let paint = strip.paint(&self.page);
            (Ground::after(strip.above), paint)
        });
        let mut found: Vec<_> = texts.chain(strips).collect();
        let paints = std::mem::take(&mut walk.paints).into_iter().enumerate();
        found.extend(paints.map(|(index, paint)| (Ground::turn(index), paint)));
        found.sort_by_key(|(turn, _)| *turn);
        Some(found)
    }
}
