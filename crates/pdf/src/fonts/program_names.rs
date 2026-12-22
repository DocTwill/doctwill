//! The names that an embedded font program gives its glyphs.
use ttf_parser::{Face, GlyphId};

/// The first places of the `post` table stand for the names of a common set.
const COMMON: u16 = 258;

/// The names of all glyphs, as `Face::glyph_name` finds them one by one. It
/// walks through the list of names again for each glyph, so that a font with
/// the characters of many scripts can take longer than a long report.
pub(crate) fn glyph_names<'a>(face: &'a Face<'_>) -> Vec<Option<&'a str>> {
    let glyphs = (0..face.number_of_glyphs()).map(GlyphId);
    let post = face.tables().post;
    // A place has two bytes, so the names after these have none.
    let listed = post.iter().flat_map(|post| post.names());
    let listed: Vec<&str> = listed.take(usize::from(u16::MAX)).collect();
    // Only a table of version 2, which the library has checked, lists names.
    let Some(places) = places(face).filter(|_| !listed.is_empty()) else {
        return glyphs.map(|glyph| face.glyph_name(glyph)).collect();
    };
    let name = |glyph: GlyphId| {
        let place = u16::from_be_bytes(*places.get(usize::from(glyph.0))?);
        match place.checked_sub(COMMON) {
            Some(place) => listed.get(usize::from(place)).copied(),
            None => post?.glyph_name(glyph),
        }
    };
    let outlines = |glyph| face.tables().cff.as_ref()?.glyph_name(glyph);
    let names = glyphs.map(|glyph| name(glyph).or_else(|| outlines(glyph)));
    names.collect()
}

/// The place of the name of each glyph. Their number follows the header.
fn places<'a>(face: &Face<'a>) -> Option<&'a [[u8; 2]]> {
    let raw = face.raw_face();
    // The library takes the last of several tables with this name.
    let tables = raw.table_records.into_iter();
    let table = tables.filter(|t| t.tag.to_bytes() == *b"post").last()?;
    let table = raw.data.get(table.offset as usize..)?.get(32..)?;
    let (count, places) = table.split_first_chunk()?;
    places
        .as_chunks()
        .0
        .get(..u16::from_be_bytes(*count).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A TrueType program without outlines, and the names that it lists. The
    /// first two glyphs have common names, the others the names of the list
    /// from its end.
    fn program(glyphs: u16, names: &[&str]) -> Vec<u8> {
        let mut head = vec![0; 54];
        head[..4].copy_from_slice(&[0, 1, 0, 0]);
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        let mut hhea = vec![0; 36];
        hhea[..4].copy_from_slice(&[0, 1, 0, 0]);
        let mut maxp = vec![0, 0, 0x50, 0];
        maxp.extend(glyphs.to_be_bytes());
        let mut post = vec![0; 32];
        post[..4].copy_from_slice(&[0, 2, 0, 0]);
        post.extend(glyphs.to_be_bytes());
        post.extend([0, 3, 0, 17]);
        post.extend((2..glyphs).flat_map(|glyph| (COMMON + glyphs - 1 - glyph).to_be_bytes()));
        for name in names {
            post.push(name.len() as u8);
            post.extend(name.as_bytes());
        }
        let tables = [
            (b"head", head),
            (b"hhea", hhea),
            (b"maxp", maxp),
            (b"post", post),
        ];
        let mut out = vec![0, 1, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0];
        let mut start = 12 + 16 * tables.len() as u32;
        for (tag, table) in &tables {
            out.extend(*tag);
            out.extend([0; 4]);
            out.extend(start.to_be_bytes());
            out.extend((table.len() as u32).to_be_bytes());
            start += table.len() as u32;
        }
        out.extend(tables.into_iter().flat_map(|(_, table)| table));
        out
    }

    #[test]
    fn glyphs_have_the_names_that_the_library_finds() {
        let all: Vec<_> = (0..300).map(|i| format!("uni{i:04X}")).collect();
        let mut names: Vec<_> = all.iter().map(String::as_str).collect();
        names[7] = ".notdef";
        let known = |names: &[&str]| {
            let data = program(300, names);
            let face = Face::parse(&data, 0).unwrap();
            let found = glyph_names(&face);
            let one_by_one = (0..300).map(|glyph| face.glyph_name(GlyphId(glyph)));
            assert!(found.iter().copied().eq(one_by_one));
            assert_eq!(found[1], Some("period"));
            let found: Vec<_> = found.iter().map(|name| name.map(str::to_owned)).collect();
            (
                found[299].clone(),
                found[200].clone(),
                found.iter().flatten().count(),
            )
        };
        let name = |i: usize| Some(all[i].clone());
        assert_eq!(known(&names), (name(0), name(99), 300));
        // An empty name ends the list, and glyphs beyond it have no name.
        names[50] = "";
        assert_eq!(known(&names), (name(0), None, 52));
        assert_eq!(known(&names[..20]), (name(0), None, 22));
        assert_eq!(known(&[]), (None, None, 2));
    }
}
