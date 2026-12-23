//! What a pattern of tiles paints (ISO 32000-1, 8.7.3).
use super::scan::Scan;
use super::{cmyk, form_content, gray, near, rgb, Ink, Walk, BLACK, PAINTS};
use crate::document::PdfDocument;
use crate::object::ObjectRef;

/// How many bytes of the contents of patterns are read for a page. What any more of
/// them paint is unknown. A tile that is drawn by hand has some thousands.
pub(super) const MOST: usize = 16 << 20;

/// The ink of a pattern.
#[derive(Clone, Copy)]
pub(super) enum Tile {
    /// That of its content: nothing if it paints nothing, and a colour if it has no other one.
    Own(Ink),
    /// The colour that is given with its name.
    Given,
}

impl Tile {
    pub const UNKNOWN: Self = Self::Own(Ink::Unknown);

    /// None if it is no pattern of tiles, or if it cannot be read.
    fn of(doc: &PdfDocument, id: ObjectRef, may: impl Fn(usize) -> bool) -> Option<Self> {
        let pattern = doc.shared_object(id).ok()?;
        let entry = |key: &str| {
            let value = pattern.as_dict()?.get(key)?;
            doc.resolve_object(value).ok()?.as_integer()
        };
        let content =
            (entry("PatternType") == Some(1)).then(|| form_content(doc, &pattern, id))??;
        if !may(content.len()) {
            return None;
        }
        let own = inks(&content);
        Some(match entry("PaintType") {
            Some(2) if own != Ink::Nothing => Self::Given,
            _ => Self::Own(own),
        })
    }
}

impl Walk<'_> {
    /// What a pattern paints. Many names can stand for one.
    pub(super) fn tile(&self, id: ObjectRef) -> Tile {
        if let Some(known) = self.tiles.borrow().get(&id) {
            return *known;
        }
        let may = |count: usize| {
            self.tiled.set(self.tiled.get().saturating_sub(count));
            self.tiled.get() > 0
        };
        let read = || Tile::of(self.doc, id, may);
        let found = (self.tiled.get() > 0).then(read).flatten();
        let found = found.unwrap_or(Tile::UNKNOWN);
        self.tiles.borrow_mut().insert(id, found);
        found
    }
}

/// The only colour of all that a content stream paints, or what it is instead.
fn inks(content: &[u8]) -> Ink {
    let (mut now, mut saved) = ([BLACK; 2], Vec::new());
    let mut found = Ink::Nothing;
    let mut scan = Scan::new(content);
    while let Some((op, operands)) = scan.next() {
        let operands = &content[operands];
        let new = |read: fn(&[u8]) -> Option<Ink>| read(operands).unwrap_or(Ink::Unknown);
        match op {
            b"q" => saved.push(now),
            b"Q" => now = saved.pop().unwrap_or(now),
            b"g" => now[0] = new(gray),
            b"rg" => now[0] = new(rgb),
            b"k" => now[0] = new(cmyk),
            b"G" => now[1] = new(gray),
            b"RG" => now[1] = new(rgb),
            b"K" => now[1] = new(cmyk),
            b"cs" | b"sc" | b"scn" => now[0] = Ink::Unknown,
            b"CS" | b"SC" | b"SCN" => now[1] = Ink::Unknown,
            b"gs" => now = [Ink::Unknown; 2],
            _ if PAINTS.contains(&op) => {
                let painted = match op {
                    b"f" | b"F" | b"f*" => &now[..1],
                    b"S" | b"s" => &now[1..],
                    b"B" | b"B*" | b"b" | b"b*" => &now[..],
                    _ => return Ink::Unknown,
                };
                for ink in painted {
                    found = match (found, *ink) {
                        (Ink::Nothing, Ink::Colour(own)) => Ink::Dots(own),
                        (Ink::Dots(one), Ink::Colour(own)) if near(one, own) => found,
                        _ => return Ink::Unknown,
                    };
                }
            }
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_has_a_colour_if_it_has_no_other() {
        let white = Ink::Dots([1.0; 3]);
        for (content, ink) in [
            (&b""[..], Ink::Nothing),
            (b"1 g 0 0 9 9 re W n", Ink::Nothing),
            (b"0 0 9 9 re f", Ink::Dots([0.0; 3])),
            (b"1 g 0 0 9 9 re f 1 1 1 RG 0 0 m 9 9 l S", white),
            (b"1 g 0 0 9 9 re f 0 0 m 9 9 l S", Ink::Unknown),
            (b"1 g 0 0 9 9 re B", Ink::Unknown),
            (b"q 0 g Q 1 g 0 0 9 9 re f", white),
            (b"1 g q 0 g Q 0 0 9 9 re f", white),
            (b"1 g /G1 gs 0 0 9 9 re f", Ink::Unknown),
            (b"1 g 0 0 9 9 re f /X1 Do", Ink::Unknown),
        ] {
            let content_text = String::from_utf8_lossy(content);
            assert_eq!(inks(content), ink, "{content_text}");
        }
    }
}
