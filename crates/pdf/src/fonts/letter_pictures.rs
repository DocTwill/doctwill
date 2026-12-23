// Added by DocTwill to pdf_oxide 0.3.78.
//! Letters that are told by their pictures.
//!
//! Word and other programs write a text by the numbers of its glyphs, with a list that says
//! which character each of them is. Some leave the joined letters of a font out of that list,
//! as the ti of Calibri, or a second copy of a letter. Such a glyph shows letters that the
//! list has, side by side. A picture proves them if it is theirs, and less like that of any
//! others.
use super::font_dict::{expand_ligature_char, Encoding, FontInfo};
use super::glyph_order::is_pictures;
use super::outline_edges::{Outlines, Path};
use super::Allowance;

/// Dots of an em, across and upwards. The stem of a letter is eight dots wide.
const ACROSS: f32 = 96.;
const UPWARDS: f32 = 48.;
/// The rows of a picture, and how many dots lie before the origin and below the line.
const ROWS: usize = 64;
const BEFORE: f32 = 12.;
const BELOW: f32 = 15.;

/// The most characters of a font that a glyph is compared with. The letters come first.
const MOST: usize = 256;
/// The most places where the lines of a glyph cross the rows. A Chinese character has 2,000.
const CROSSINGS: usize = 1 << 13;
/// The most letters that are tried at each end of a glyph, those that are most like it.
const ENDS: usize = 12;
/// What it costs to compare two pictures, in the steps of the document.
const COMPARED: usize = 16;

/// How much of the ink of two pictures is in both, and by how much the second best text must
/// be less like the glyph: for a copy of a letter, which is at most a little narrower, and for
/// several letters, which have a common bar, or no dot.
const COPY: (f32, f32) = (0.94, 0.03);
const JOINED: (f32, f32) = (0.85, 0.005);
/// How far the corners of a glyph may lie from the lines of one letter, and from those of
/// several, in em. A mark is little ink, but its corners lie farther: the bar of a đ ends 0.05
/// beside the d, a cedilla 0.08 below its letter, and an accent mostly 0.09 above the dot of an i.
const CORNERS: [f32; 2] = [0.04, 0.06];
/// The same for an Arabic letter. Its joining stroke has more than one length, and its marks
/// are closed lines of their own.
const STROKE: f32 = 0.1;
/// How much of the first and of the last letter must be there by themselves, and which part
/// of its width is looked at. The other letter reaches into the rest.
const PART: f32 = 0.75;
const LOOKED_AT: f32 = 0.85;
/// How far the widths of one letter, and those of two and three, may be from the glyph's.
/// Joined letters stand closer than others.
const WIDE: [f32; 3] = [0.02, 0.08, 0.1];

/// How far two edges may lie apart that are one, in em.
const GRAIN: f32 = 0.002;

/// The rows of a glyph, a bit for each dot.
type Picture = [u128; ROWS];

/// Draw the inside of closed lines, moved to the right. `None` if they are too many.
fn draw(path: &Path, right: f32, picture: &mut Picture, steps: &Allowance) -> Option<()> {
    let place = |x: f32, y: f32| ((x + right) * ACROSS + BEFORE, y * UPWARDS + BELOW);
    let mut crossed: Vec<(usize, f32, i32)> = Vec::new();
    let mut follow = |(x, y): (f32, f32), (to_x, to_y): (f32, f32)| {
        // A row is crossed at the middle of its dots.
        let rows = ROWS as f32;
        let from = (y.min(to_y) - 0.5).ceil().clamp(0., rows) as usize;
        let until = (y.max(to_y) - 0.5).ceil().clamp(0., rows) as usize;
        for row in from..until {
            let at = (row as f32 + 0.5 - y) / (to_y - y);
            crossed.push((row, x + at * (to_x - x), if to_y > y { 1 } else { -1 }));
        }
        (crossed.len() <= CROSSINGS).then_some(())
    };
    let (mut first, mut last) = ((0., 0.), (0., 0.));
    for &(x, y, begins) in path {
        let next = place(x, y);
        if begins {
            follow(last, first)?;
            first = next;
        } else {
            follow(last, next)?;
        }
        last = next;
    }
    follow(last, first)?;
    steps.take(crossed.len())?;
    crossed.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut turns = 0;
    for pair in crossed.windows(2) {
        let [(row, x, turn), (_, to_x, _)] = pair else {
            continue;
        };
        turns += turn;
        // The lines are closed, so that no row leaves a turn over for the next one.
        if turns != 0 {
            let dot = |x: f32| (x - 0.5).ceil().clamp(0., 128.) as u32;
            picture[*row] |= below(dot(*to_x)) & !below(dot(*x));
        }
    }
    Some(())
}

/// The dots to the left of a place.
fn below(dot: u32) -> u128 {
    1u128.checked_shl(dot).map_or(u128::MAX, |bit| bit - 1)
}

/// The share of the ink of two pictures that is in both, within some dots of a row.
fn alike(one: &Picture, other: &Picture, dots: u128, steps: &Allowance) -> Option<f32> {
    steps.take(COMPARED)?;
    let (mut both, mut any) = (0, 0);
    for (a, b) in one.iter().zip(other) {
        both += (a & b & dots).count_ones();
        any += ((a | b) & dots).count_ones();
    }
    Some(both as f32 / any.max(1) as f32)
}

/// How far the corners of a glyph lie at most from the lines of some letters, which are moved to
/// the right.
fn distance(path: &Path, letters: &[(&Path, f32)], steps: &Allowance) -> Option<f32> {
    let mut lines = Vec::new();
    for (letter, right) in letters {
        let mut first = 0;
        for (at, &(x, y, begins)) in letter.iter().enumerate() {
            if begins {
                first = at;
            }
            let next = letter.get(at + 1).filter(|(_, _, begins)| !begins);
            let &(to_x, to_y, _) = next.unwrap_or(&letter[first]);
            lines.push(((x + right, y), (to_x + right, to_y)));
        }
    }
    steps.take(path.len() * lines.len() / COMPARED)?;
    let square = |x: f32, y: f32| x * x + y * y;
    let mut worst = 0f32;
    for &(x, y, _) in path {
        let least = lines.iter().map(|&((ax, ay), (bx, by))| {
            let (dx, dy) = (bx - ax, by - ay);
            let along = ((x - ax) * dx + (y - ay) * dy) / square(dx, dy).max(1e-9);
            let along = along.clamp(0., 1.);
            square(ax + along * dx - x, ay + along * dy - y)
        });
        worst = worst.max(least.fold(f32::MAX, f32::min));
    }
    Some(worst.sqrt())
}

/// Whether a character is a letter that stands beside others in a word. In other scripts a
/// joined glyph is no row of letters: the half of an Indic one looks like another letter.
fn stands_beside(c: char) -> bool {
    let is_near = matches!(c, '\0'..='\u{52f}' | '\u{1e00}'..='\u{1fff}' | '\u{fb00}'..='\u{fb06}');
    is_near && c.is_alphabetic()
}

/// Whether a character is an upright line, which is a letter, a figure or a sign.
fn is_line(c: char) -> bool {
    matches!(c, 'I' | 'l' | '1' | '|' | 'ı' | 'ا')
}

/// Whether fonts join a letter to the next one. The bar or the hook of an f or a t reaches over to
/// it, and some draw an arch from c and s to a t. Two others side by side are parts of one letter:
/// "II" those of a slab-serif H, "ce" those of an œ.
fn joins(c: char, next: char) -> bool {
    match c {
        'f' | 't' | 'T' | 'ſ' | '\u{fb00}' => true,
        'c' | 's' => next == 't',
        _ => false,
    }
}

/// How many closed lines a glyph has.
fn lines(path: &Path) -> usize {
    path.iter().filter(|(_, _, begins)| *begins).count()
}

/// Whether a glyph is a plain box, full or hollow. Fonts show it for any letter that they lack.
fn is_box(path: &Path) -> bool {
    let mut lines: Vec<[f32; 4]> = Vec::new();
    for &(x, y, begins) in path {
        if begins {
            lines.push([x, x, y, y]);
        }
        if let Some([left, right, low, high]) = lines.last_mut() {
            (*left, *right) = (left.min(x), right.max(x));
            (*low, *high) = (low.min(y), high.max(y));
        }
    }
    let mut at = 0;
    let has_corners = path.iter().enumerate().all(|(place, &(x, y, begins))| {
        at += usize::from(begins && place > 0);
        let Some(&[left, right, low, high]) = lines.get(at) else {
            return false;
        };
        let is_near = |a: f32, b: f32| (a - b).abs() < GRAIN;
        (is_near(x, left) || is_near(x, right)) && (is_near(y, low) || is_near(y, high))
    });
    let is_inside = |[left, right, low, high]: [f32; 4], outer: [f32; 4]| {
        left > outer[0] && right < outer[1] && low > outer[2] && high < outer[3]
    };
    has_corners
        && match lines[..] {
            [_] => true,
            [a, b] => is_inside(a, b) || is_inside(b, a),
            _ => false,
        }
}

/// A character that the font tells, with its picture.
#[derive(Clone, Debug)]
struct Known {
    c: char,
    width: f32,
    path: Path,
    picture: Picture,
}

/// The characters that a font tells, by their pictures.
#[derive(Clone, Debug)]
pub(super) struct Pictures(Vec<Known>);

impl Pictures {
    fn new(font: &FontInfo) -> Option<Self> {
        let steps = &font.glyph_steps;
        let mut outlines = Outlines::new(font.embedded_font_data.as_deref()?, steps)?;
        let mut known = Vec::new();
        for key in font.keys(&outlines) {
            let Some(c) = font.told_character(key).filter(|c| !c.is_whitespace()) else {
                continue;
            };
            let Some((path, width)) = font.path_of(key, &mut outlines) else {
                continue;
            };
            let mut picture = [0; ROWS];
            if draw(&path, 0., &mut picture, steps).is_some() {
                known.push(Known {
                    c,
                    width,
                    path,
                    picture,
                });
            }
            if known.len() == MOST {
                break;
            }
        }
        Some(Self(known))
    }

    /// The letters that a glyph shows.
    fn read<'a>(&'a self, path: &'a Path, width: f32, steps: &Allowance) -> Option<String> {
        let mut glyph = [0; ROWS];
        draw(path, 0., &mut glyph, steps)?;
        let fits = |sum: f32, letters: usize| (sum - width).abs() <= WIDE[letters - 1] * width;
        let mut found: Vec<(f32, String, Vec<(&Path, f32)>)> = Vec::new();
        let mut note = |letters: &[(&'a Known, f32)], share: f32| {
            let mut text = String::new();
            for (letter, _) in letters {
                match expand_ligature_char(letter.c) {
                    Some(several) => text.push_str(several),
                    None => text.push(letter.c),
                }
            }
            let places = letters.iter().map(|(letter, right)| (&letter.path, *right));
            found.push((share, text, places.collect()));
        };
        let count = lines(path);
        for one in self.0.iter().filter(|one| fits(one.width, 1)) {
            if !is_line(one.c) && lines(&one.path) == count {
                note(&[(one, 0.)], alike(&glyph, &one.picture, u128::MAX, steps)?);
            }
        }
        // The first and the last letter must be there by themselves.
        let dot = |x: f32| below((x * ACROSS + BEFORE).clamp(0., 128.) as u32);
        let letters = || self.0.iter().filter(|one| stands_beside(one.c));
        let ends = |is_last: bool| {
            let mut ends = Vec::new();
            let could_be = |one: &&Known| is_last || joins(one.c, 't');
            let narrow = letters().filter(|one| one.width < LOOKED_AT * width);
            for one in narrow.filter(could_be) {
                let share = if is_last {
                    let mut picture = [0; ROWS];
                    draw(&one.path, width - one.width, &mut picture, steps)?;
                    let dots = !dot(width - LOOKED_AT * one.width);
                    alike(&glyph, &picture, dots, steps)?
                } else {
                    alike(&glyph, &one.picture, dot(LOOKED_AT * one.width), steps)?
                };
                if share >= PART {
                    ends.push((share, one));
                }
            }
            ends.sort_by(|a, b| b.0.total_cmp(&a.0));
            ends.truncate(ENDS);
            Some(ends)
        };
        // Few glyphs begin with a letter that reaches over to the next one.
        let firsts = ends(false)?;
        let lasts = if firsts.is_empty() {
            vec![]
        } else {
            ends(true)?
        };
        for (_, first) in &firsts {
            // No font joins a small letter to a capital.
            for (_, last) in lasts
                .iter()
                .filter(|(_, last)| !first.c.is_lowercase() || !last.c.is_uppercase())
            {
                let mut both = first.picture;
                draw(&last.path, width - last.width, &mut both, steps)?;
                if joins(first.c, last.c) && fits(first.width + last.width, 2) {
                    let share = alike(&glyph, &both, u128::MAX, steps)?;
                    note(&[(first, 0.), (last, width - last.width)], share);
                }
                let rest = width - first.width - last.width;
                let middles = letters().filter(|one| fits(width - rest + one.width, 3));
                let between = |one: &&Known| joins(first.c, one.c) && joins(one.c, last.c);
                for middle in middles.filter(between) {
                    let mut all = both;
                    let at = first.width + (rest - middle.width) / 2.;
                    draw(&middle.path, at, &mut all, steps)?;
                    let share = alike(&glyph, &all, u128::MAX, steps)?;
                    note(
                        &[(first, 0.), (middle, at), (last, width - last.width)],
                        share,
                    );
                }
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (share, text, letters) = found.first()?;
        let second = found.iter().find(|other| other.1 != *text);
        let second = second.map_or(0., |other| other.0);
        let (least, clear) = if letters.len() == 1 { COPY } else { JOINED };
        if *share < least || share - second < clear {
            return None;
        }
        let mut corners = distance(path, letters, steps)?;
        // Joined letters lose a dot or the end of a bar, but a copy has all that its letter has.
        if let [(letter, _)] = letters[..] {
            corners = corners.max(distance(letter, &[(path, 0.)], steps)?);
        }
        let most = match text.chars().next()? {
            _ if letters.len() > 1 => CORNERS[1],
            '\u{600}'..='\u{6ff}' | '\u{fb50}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}' => STROKE,
            _ => CORNERS[0],
        };
        (corners <= most).then(|| text.clone())
    }
}

impl FontInfo {
    /// The text of a glyph by its picture. For use only after all other ways have failed.
    pub(super) fn text_by_picture(&self, code: u32, width: usize) -> Option<String> {
        let is_composite = self.subtype == "Type0";
        let is_number = self.code_to_cid.is_none() && matches!(self.encoding, Encoding::Identity);
        if is_composite && !is_number || !is_composite && width > 1 || is_pictures(&self.base_font)
        {
            return None;
        }
        let key = u16::try_from(code).ok()?;
        let known = self.pictures.get();
        if known.is_some_and(|known| known.as_ref().is_none_or(|known| known.0.is_empty())) {
            return None;
        }
        // The program is opened again for each glyph.
        let program = self.embedded_font_data.as_deref()?;
        let Some(mut outlines) = Outlines::new(program, &self.glyph_steps) else {
            let _ = self.pictures.set(None);
            return None;
        };
        self.glyph_steps.take(usize::from(outlines.count()) / 8)?;
        let (path, width) = self.path_of(key, &mut outlines)?;
        // Most glyphs without a letter are boxes. The letters are drawn for the others only.
        if is_box(&path) {
            return None;
        }
        let pictures = self.pictures.get_or_init(|| Pictures::new(self));
        pictures.as_ref()?.read(&path, width, &self.glyph_steps)
    }
}
