//! The standard picture. Every picture-like object becomes one form before
//! OCR: upright, 8-bit sRGB, transparency laid on white, without metadata.
//! Each reader then gets it scaled and cut to what it accepts and can use,
//! written as PNG, or as JPEG only when a limit on bytes leaves no other way.
use crate::pictures::png;
use doctwill_core::{Error, Limits, Result, invalid};
use image::{
    DynamicImage, ImageEncoder, RgbImage,
    codecs::jpeg::JpegEncoder,
    imageops::{self, FilterType as Filter},
    metadata::Orientation,
};
use std::borrow::Cow;

/// Whether an Office alternative description is suitable for a passage.
/// Also used by the workbook reader in the Python binding.
#[doc(hidden)]
pub fn written_description(text: &str) -> bool {
    crate::office::pictures::written(text)
}

/// What one reader accepts and what it can use. Numbers come from the
/// reader's own documentation, read on 16 December 2026; `source` names it.
#[derive(Debug, PartialEq)]
pub struct Profile {
    pub name: &'static str,
    /// Media types it takes as pictures.
    pub types: &'static [&'static str],
    /// A longer side, more pixels or more encoded bytes are refused.
    pub max_side: u32,
    pub max_pixels: u64,
    pub max_bytes: usize,
    /// The reader scales a larger picture down to this before it reads it:
    /// more pixels cost bytes and show nothing more.
    pub useful_side: u32,
    pub useful_pixels: u64,
    /// A picture with a shorter side reads poorly.
    pub min_side: u32,
    /// The reader takes the pixels as they are, so small text is enlarged.
    pub enlarge: bool,
    pub source: &'static str,
}

const ANY: u32 = u32::MAX;
const MB: usize = 1_000_000;

const TESSERACT: Profile = Profile {
    name: "tesseract",
    types: &["image/png"],
    // Larger pictures fail with "Image too large" (measured with 5.3.4).
    max_side: 32_767,
    max_pixels: u64::MAX,
    max_bytes: usize::MAX,
    useful_side: ANY,
    useful_pixels: u64::MAX,
    min_side: 0,
    enlarge: true,
    source: "https://tesseract-ocr.github.io/tessdoc/ImproveQuality.html \
             (works best at 300 dpi or more)",
};

/// One row for each reader. `default` is a caller's own recognizer. Tesseract has one for each
/// group of scripts, whose letters need lines of different height.
pub static PROFILES: &[Profile] = &[
    Profile {
        name: "default",
        types: &["image/png"],
        max_side: ANY,
        max_pixels: u64::MAX,
        max_bytes: usize::MAX,
        useful_side: ANY,
        useful_pixels: u64::MAX,
        min_side: 0,
        enlarge: false,
        source: "A caller's own recognizer: no limit is known, the picture goes as it is.",
    },
    TESSERACT,
    Profile {
        name: "tesseract-cjk",
        ..TESSERACT
    },
    Profile {
        name: "tesseract-other",
        ..TESSERACT
    },
    Profile {
        name: "openai",
        types: &["image/png", "image/jpeg", "image/webp", "image/gif"],
        max_side: 65_535,
        // 30,000 patches of 32 x 32 pixels per picture.
        max_pixels: 30_000 * 32 * 32,
        // 512 MB for the whole request.
        max_bytes: 512 * MB,
        useful_side: 65_535,
        useful_pixels: 30_000 * 32 * 32,
        min_side: 0,
        enlarge: false,
        source: "https://developers.openai.com/api/docs/guides/images-vision \
                 (gpt-6-astra: detail auto keeps the size up to 65,535 px; 30,000 patches)",
    },
    Profile {
        name: "openai-compatible",
        types: &["image/png", "image/jpeg"],
        max_side: 65_535,
        max_pixels: 30_000 * 32 * 32,
        max_bytes: 20 * MB,
        // The high detail of the OpenAI models: 2048 pixels and 2,500 patches.
        useful_side: 2048,
        useful_pixels: 2_500 * 32 * 32,
        min_side: 0,
        enlarge: false,
        source: "https://developers.openai.com/api/docs/guides/images-vision \
                 (high detail: 2048 px, 2,500 patches; a compatible server may take more)",
    },
    Profile {
        name: "anthropic",
        types: &["image/png", "image/jpeg", "image/gif", "image/webp"],
        max_side: 8000,
        max_pixels: 8000 * 8000,
        // 10 MB once encoded in base64.
        max_bytes: 7_500_000,
        // Claude 4.7 and later: 2,576 px and 4,784 patches of 28 x 28 pixels.
        useful_side: 2576,
        useful_pixels: 4_784 * 28 * 28,
        min_side: 200,
        enlarge: false,
        source: "https://platform.claude.com/docs/en/build-with-claude/vision",
    },
    Profile {
        name: "vertex-anthropic",
        types: &["image/png", "image/jpeg", "image/gif", "image/webp"],
        max_side: 8000,
        max_pixels: 8000 * 8000,
        max_bytes: 7_500_000,
        useful_side: 2576,
        useful_pixels: 4_784 * 28 * 28,
        min_side: 200,
        enlarge: false,
        source: "https://platform.claude.com/docs/en/build-with-claude/vision \
                 (Claude Models on Google Cloud: 10 MB in base64)",
    },
    Profile {
        name: "gemini",
        types: &[
            "image/png",
            "image/jpeg",
            "image/webp",
            "image/heic",
            "image/heif",
        ],
        max_side: ANY,
        max_pixels: u64::MAX,
        // 20 MB for the whole request, prompt and base64 included.
        max_bytes: 14 * MB,
        useful_side: ANY,
        // Derived: 1,120 tokens for a picture (Gemini 3 and later, default),
        // at 258 tokens for each tile of 768 x 768 pixels.
        useful_pixels: 2_560_000,
        min_side: 0,
        enlarge: false,
        source: "https://aistudio.google.com/docs/image-understanding , \
                 https://aistudio.google.com/docs/media-resolution",
    },
    Profile {
        name: "vertex-gemini",
        types: &[
            "image/png",
            "image/jpeg",
            "image/webp",
            "image/heic",
            "image/heif",
        ],
        max_side: ANY,
        max_pixels: u64::MAX,
        // 256 MB for one inline part, in base64.
        max_bytes: 190 * MB,
        useful_side: ANY,
        useful_pixels: 2_560_000,
        min_side: 0,
        enlarge: false,
        source: "https://docs.cloud.google.com/vertex-ai/generative-ai/docs/multimodal/image-understanding",
    },
];

/// The profile of a reader by name; an unknown name is a caller's own recognizer.
pub fn profile(name: &str) -> &'static Profile {
    PROFILES
        .iter()
        .find(|p| p.name == name)
        .unwrap_or(&PROFILES[0])
}

/// Height in pixels that a line of the smallest text should have where a
/// page is rendered: 10 point at 300 dpi, below which Tesseract's accuracy
/// drops off, with lower-case letters about 20 pixels high
/// (<https://tesseract-ocr.github.io/tessdoc/tess3/FAQ-Old.html>, "Is there a
/// Minimum / Maximum Text Size?"; above about 30 they are read worse again).
pub(crate) const TARGET_LINE: f32 = 42.0;
/// Half of it. Smaller text is cut into pieces for a provider.
pub(crate) const FLOOR_LINE: f32 = 21.0;
/// Lower lines are enlarged to this height for Tesseract. Enlarging adds no
/// detail, unlike rendering, and makes a dot of every speck, so no further.
/// Measured with Tesseract 5.3.4 on 2,180 made-up scans and pictures of a
/// screen. Latin lines of 8 to 11 pixels give 66 to 72 % of their words as
/// they are and 88 to 90 % at one and a half times their size; from 17 pixels
/// on, enlarging gains nothing and costs whole cells of tables. Heights of 14
/// to 18 pixels give the same within the error, 10 and 24 give less.
/// Characters of Chinese, Japanese and Korean have many more strokes, and on
/// clean pages 24 to 42 pixels give more of them than 16. But enlarged that far,
/// some pages fall below the confidence at which Tesseract's answer is withheld,
/// and lose all their text: worse than fewer words. So they keep [`FLOOR_LINE`],
/// the height of all scripts before, as do the scripts that are not measured.
fn least_line(profile: &Profile) -> f32 {
    match profile.name {
        "tesseract-cjk" | "tesseract-other" => FLOOR_LINE,
        _ => 16.0,
    }
}
/// A mark of fewer rows is no letter: it is a speck, a dot or a thin rule.
const MARK: u32 = 4;
/// At most this many pieces of one picture are read.
const MAX_PIECES: usize = 16;

pub(crate) fn check(limits: &Limits, w: u32, h: u32) -> Result<()> {
    // Even a caller raising the pixel budget cannot allocate a Vec larger
    // than isize::MAX. The widest decoder has four 32-bit channels.
    let pixels = u64::from(w) * u64::from(h);
    if pixels == 0 || pixels > limits.max_pixels || pixels > isize::MAX as u64 / 16 {
        return Err(Error::Limit("max_pixels", limits.max_pixels as usize));
    }
    Ok(())
}

/// Upright, 8 bits for each of red, green and blue, transparency on white.
/// The pixels keep nothing of the file: no profile, no EXIF, no text chunk.
/// Colours are taken as sRGB; reading text does not depend on the gamut.
pub(crate) fn standard(mut image: DynamicImage, orientation: Orientation) -> RgbImage {
    image.apply_orientation(orientation);
    if !image.color().has_alpha() {
        // ImageBuffer::from_raw permits trailing bytes. A PDF stream
        // may carry a final newline. It is neither a pixel nor part of
        // the identity of the picture, and encoders require an exact slice.
        let (w, h) = (image.width(), image.height());
        let mut bytes = image.into_rgb8().into_raw();
        bytes.truncate(w as usize * h as usize * 3);
        return RgbImage::from_raw(w, h, bytes).expect("same complete RGB pixels");
    }
    let rgba = image.into_rgba8();
    let mut rgb = RgbImage::new(rgba.width(), rgba.height());
    for (to, from) in rgb.pixels_mut().zip(rgba.pixels()) {
        let alpha = u32::from(from[3]);
        for c in 0..3 {
            to[c] = ((u32::from(from[c]) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
        }
    }
    rgb
}

/// Identity of a standard picture: the same pixels in any file format.
pub(crate) fn digest(image: &RgbImage) -> String {
    let size = [image.width(), image.height()].map(u32::to_le_bytes);
    doctwill_core::sha256_of(&[&size[0], &size[1], image.as_raw()])
}

fn luma(p: &image::Rgb<u8>) -> u8 {
    ((u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000) as u8
}

/// Marks that differ from the paper by this much are ink.
const INK: u8 = 64;
/// A sharp edge: a step of this many greys over two pixels. Letters that a
/// file enlarged, or a soft scan, spread their edges over several pixels, so
/// that grey letters step by a few dozen greys; a gradient or the shading of
/// a photograph changes by a few greys a pixel. On the pictures of the
/// development files, 10, 20 and 40 hold back no picture that Tesseract reads
/// words in, and 80 holds back four.
const EDGE: u8 = 20;
/// Greys at most this far apart are one shade: a flat ground keeps a level
/// or two of rounding from lossy formats and colour conversion. Measured on
/// the pictures of the development files that no mark stands out on: 99
/// span 0 or 1 grey levels, none 2 or 3, and the first that holds words
/// spans 6 (a PDF picture whose shape is in its soft mask).
const ONE_SHADE: u8 = 2;

/// The colour of the paper: the most common grey.
fn paper(image: &RgbImage, step: u32) -> u8 {
    let mut histogram = [0u64; 256];
    for y in (0..image.height()).step_by(step as usize) {
        for x in (0..image.width()).step_by(step as usize) {
            histogram[usize::from(luma(image.get_pixel(x, y)))] += 1;
        }
    }
    (0..256).max_by_key(|&i| histogram[i]).unwrap_or(255) as u8
}

fn ink(value: u8, paper: u8) -> bool {
    value.abs_diff(paper) >= INK
}

/// A reason to be sure that a picture holds no text, from a cheap look at
/// its pixels: too small for a letter, one shade, nothing but thin straight
/// rules, or none of the sharp edges a letter needs. None when unsure.
pub(crate) fn no_text(image: &RgbImage) -> Option<&'static str> {
    let (w, h) = image.dimensions();
    if w < 8 || h < 8 {
        return Some("it is too small to hold a letter");
    }
    // Look at about a million pixels whatever the size.
    let step = ((u64::from(w) * u64::from(h) / 1_000_000) as f64)
        .sqrt()
        .max(1.0) as u32;
    let bg = paper(image, step);
    let rows: Vec<u32> = (0..h).step_by(step as usize).collect();
    let mut row_ink = vec![0u32; rows.len()];
    let mut column_ink = vec![0u32; w as usize];
    let mut total = 0u64;
    let (mut low, mut high) = (u8::MAX, 0u8);
    for (r, &y) in rows.iter().enumerate() {
        for x in 0..w {
            let value = luma(image.get_pixel(x, y));
            (low, high) = (low.min(value), high.max(value));
            if ink(value, bg) {
                row_ink[r] += 1;
                column_ink[x as usize] += 1;
                total += 1;
            }
        }
    }
    if total == 0 {
        // Low contrast is no proof: words a few shades from their ground
        // are still words. Only a picture of one shade is sure to be empty.
        return (high - low <= ONE_SHADE).then_some("it has one shade");
    }
    // Rules run across most of the picture and are thin; letters are
    // neither. Wide bands of such rows are areas, as in a gradient.
    let mut rule_row: Vec<bool> = row_ink.iter().map(|&n| n * 5 >= w * 3).collect();
    let mut rule_column: Vec<bool> = column_ink
        .iter()
        .map(|&n| n as usize * 5 >= rows.len() * 3)
        .collect();
    let thin = rule_row.iter().filter(|&&r| r).count() * 4 <= rule_row.len()
        && rule_column.iter().filter(|&&c| c).count() * 4 <= rule_column.len();
    if !thin {
        rule_row.fill(false);
        rule_column.fill(false);
    }
    let mut rest = 0u64;
    let mut edges = 0u64;
    for (r, &y) in rows.iter().enumerate() {
        if rule_row[r] {
            continue;
        }
        for x in 0..w {
            let value = luma(image.get_pixel(x, y));
            if ink(value, bg) && !rule_column[x as usize] {
                rest += 1;
            }
            // A step over two pixels, so that soft scans keep their edges.
            if x >= 2
                && !(x - 2..=x).any(|c| rule_column[c as usize])
                && value.abs_diff(luma(image.get_pixel(x - 2, y))) >= EDGE
            {
                edges += 1;
            }
        }
        // Both counts can only rise. Once both tests pass, later rows
        // cannot make this a picture of rules or without letter edges.
        if edges >= 12 && (!thin || rest > (total / 1000).max(2)) {
            return None;
        }
    }
    if thin && rest <= (total / 1000).max(2) {
        return Some("it has only straight lines");
    }
    // A letter crossed by a line of pixels gives at least two sharp edges,
    // and even one short word is crossed by several lines.
    if edges < 12 {
        return Some("it has none of the sharp edges a letter needs");
    }
    None
}

/// Height in pixels of the smallest lines of text, in strips so that columns
/// side by side do not merge their lines. A row belongs to a line when a mark
/// of [`MARK`] rows or more crosses it. The specks of a dirty scan stand in
/// nearly every row, so that ink alone would show lines of a few rows between
/// the real ones, or no end of a line at all. None when there are too few
/// lines to tell.
pub(crate) fn line_height(image: &RgbImage) -> Option<f32> {
    let (w, h) = image.dimensions();
    if w < 16 || h < 16 {
        return None;
    }
    let step = ((u64::from(w) * u64::from(h) / 4_000_000) as f64)
        .sqrt()
        .max(1.0) as u32;
    let bg = paper(image, step.max(2));
    let strips = (w / 300).clamp(1, 8);
    let width = w / strips;
    let mut heights = Vec::new();
    let mut rows = vec![false; h as usize];
    for s in 0..strips {
        let (x0, x1) = (s * width, if s + 1 == strips { w } else { (s + 1) * width });
        rows.fill(false);
        // The rows of ink that end here, for each column that is looked at.
        let mut marks = vec![0u32; (x1 - x0).div_ceil(step) as usize];
        for y in 0..h {
            for (mark, x) in marks.iter_mut().zip((x0..x1).step_by(step as usize)) {
                if !ink(luma(image.get_pixel(x, y)), bg) {
                    *mark = 0;
                    continue;
                }
                *mark += 1;
                if *mark == MARK {
                    rows[(y + 1 - MARK) as usize..=y as usize].fill(true);
                } else if *mark > MARK {
                    rows[y as usize] = true;
                }
            }
        }
        for line in rows.chunk_by(|a, b| a == b).filter(|line| line[0]) {
            let height = line.len() as u32;
            if height * 3 <= h {
                heights.push(height);
            }
        }
    }
    if heights.len() < 3 {
        return None;
    }
    heights.sort_unstable();
    Some(heights[heights.len() / 4] as f32)
}

/// A piece of a picture for one reader, ready to send.
pub(crate) struct Piece {
    pub bytes: Vec<u8>,
    pub media_type: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Scale and cut a standard picture for one reader. `line` is the height of
/// its smallest lines of text, when known. Text that would end up smaller
/// than the reader can use is kept by cutting the picture into pieces of the
/// useful size, which overlap where no blank row or column divides them.
#[cfg(test)]
fn pieces(
    image: &RgbImage,
    line: Option<f32>,
    profile: &Profile,
    limits: &Limits,
) -> Result<Vec<Piece>> {
    prepared(image, line, profile, limits, None)
}

pub(crate) fn prepared(
    image: &RgbImage,
    line: Option<f32>,
    profile: &Profile,
    limits: &Limits,
    encoded: Option<Vec<u8>>,
) -> Result<Vec<Piece>> {
    let (w, h) = (f64::from(image.width()), f64::from(image.height()));
    let mut scale = 1.0f64;
    if profile.enlarge
        && let Some(line) = line
    {
        let height = f64::from(least_line(profile) / line);
        scale = height.clamp(1.0, 4.0);
    }
    let short = w.min(h);
    if short * scale < f64::from(profile.min_side) {
        scale = (f64::from(profile.min_side) / short).min(4.0).max(scale);
    }
    // Never more pixels than the reader's own limits and ours allow.
    let cap = (limits.max_pixels.min(profile.max_pixels) as f64 / (w * h)).sqrt();
    scale = scale.min(cap.max(f64::MIN_POSITIVE));
    let fit = (f64::from(profile.useful_side) / w.max(h))
        .min((profile.useful_pixels as f64 / (w * h)).sqrt())
        .min(f64::from(profile.max_side) / w.max(h));
    let mut tiles = false;
    if scale > fit {
        let readable = match line {
            Some(line) => f64::from(line) * fit >= f64::from(FLOOR_LINE),
            // Unknown text: only a long strip is cut, so that its text is
            // not shrunk with its length.
            None => w.max(h) <= 3.0 * w.min(h),
        };
        if readable {
            scale = fit;
        } else {
            tiles = true;
            if let Some(line) = line {
                scale = scale.min((f64::from(FLOOR_LINE) / f64::from(line)).max(fit));
            } else {
                scale = scale.min((f64::from(profile.useful_side) / w.min(h)).max(fit));
            }
        }
    }
    let (mut width, mut height) = (
        ((w * scale).round() as u32).max(1),
        ((h * scale).round() as u32).max(1),
    );
    // Independent rounding can put the scaled page just above its budget.
    let budget = limits.max_pixels.min(profile.max_pixels);
    if u64::from(width) * u64::from(height) > budget {
        if width >= height {
            width = (budget / u64::from(height)) as u32;
        } else {
            height = (budget / u64::from(width)) as u32;
        }
    }
    check(limits, width, height)?;
    let scaled = if width == image.width() && height == image.height() {
        if !tiles {
            return Ok(vec![encode(image, profile, encoded)?]);
        }
        Cow::Borrowed(image)
    } else {
        let filter = if scale < 1.0 {
            Filter::Triangle
        } else {
            Filter::CatmullRom
        };
        Cow::Owned(imageops::resize(image, width, height, filter))
    };
    if !tiles {
        return Ok(vec![encode(&scaled, profile, None)?]);
    }
    let boxes = {
        let line = line.map(|l| (f64::from(l) * scale) as u32);
        layout(&scaled, profile, line)
    };
    let mut pieces = Vec::with_capacity(boxes.len());
    for (x, y, tw, th) in boxes {
        let view = imageops::crop_imm(scaled.as_ref(), x, y, tw, th).to_image();
        pieces.push(encode(&view, profile, None)?);
    }
    Ok(pieces)
}

/// The height of the smallest lines of a picture where `prepared` makes use of it: only enlargement and tiling do.
pub(crate) fn wanted_line(image: &RgbImage, profile: &Profile) -> Option<f32> {
    let (w, h) = image.dimensions();
    let wanted = profile.enlarge
        || w.min(h) < profile.min_side
        || w.max(h) > profile.useful_side.min(profile.max_side)
        || u64::from(w) * u64::from(h) > profile.useful_pixels;
    wanted.then(|| line_height(image)).flatten()
}

/// The same picture in another size, for a second look: larger where the reader can use that, else
/// smaller. Where a model guessed, it often guesses in another way then.
pub(crate) fn other_size(bytes: &[u8], profile: &Profile) -> Option<Vec<u8>> {
    let image = image::load_from_memory(bytes).ok()?.into_rgb8();
    let (w, h) = image.dimensions();
    let room = |scale: f64| {
        let (w, h) = (f64::from(w) * scale, f64::from(h) * scale);
        let pixels = profile
            .useful_pixels
            .min(profile.max_pixels)
            .min(32_000_000);
        w.max(h) <= f64::from(profile.useful_side.min(profile.max_side)) && w * h <= pixels as f64
    };
    let small = f64::from(w.min(h)) * 0.75 < f64::from(profile.min_side.max(28));
    let (scale, filter) = match room(1.4) || small {
        true => (1.4, Filter::CatmullRom),
        false => (0.75, Filter::Lanczos3),
    };
    let size = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    let other = imageops::resize(&image, size(w), size(h), filter);
    encode(&other, profile, None).ok().map(|piece| piece.bytes)
}

/// Rectangles that cover the picture, each within the reader's useful size,
/// in reading order: bands from the top, and left to right within a band.
fn layout(image: &RgbImage, profile: &Profile, line: Option<u32>) -> Vec<(u32, u32, u32, u32)> {
    let (w, h) = image.dimensions();
    let side = profile.useful_side.min(profile.max_side);
    let mut tile_w = w.min(side);
    let area = profile.useful_pixels.min(profile.max_pixels);
    // A band as wide as the picture keeps lines whole when it can still be
    // a few lines high; otherwise the picture is cut into columns as well.
    let floor = line.map_or(256, |l| (l * 4).max(64));
    if u64::from(tile_w) * u64::from(floor) > area {
        tile_w = ((area as f64).sqrt() as u32).min(side);
    }
    let tile_h = (area / u64::from(tile_w.max(1)))
        .min(u64::from(side))
        .max(1) as u32;
    let overlap = line.map_or(48, |l| (l * 2).max(16));
    let mut columns = cuts(image, w, tile_w, overlap, true);
    let mut bands = cuts(image, h, tile_h, overlap, false);
    // Bound the number of pieces; the last ones grow beyond the useful size
    // and the reader scales them down.
    while columns.len() * bands.len() > MAX_PIECES {
        if bands.len() >= columns.len() && bands.len() > 1 {
            bands = merge(bands);
        } else {
            columns = merge(columns);
        }
    }
    let mut boxes = Vec::new();
    for &(y, th) in &bands {
        for &(x, tw) in &columns {
            boxes.push((x, y, tw, th));
        }
    }
    boxes
}

fn merge(spans: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    spans
        .chunks(2)
        .map(|pair| {
            let (start, _) = pair[0];
            let (last, length) = pair[pair.len() - 1];
            (start, last + length - start)
        })
        .collect()
}

/// Spans along one axis of at most `size`, cut at a blank row or column near
/// the end of each span when there is one, else overlapping by `overlap`. A
/// row is blank when no grey in it is `INK` from another, whatever the
/// colour of the paper.
fn cuts(image: &RgbImage, length: u32, size: u32, overlap: u32, columns: bool) -> Vec<(u32, u32)> {
    let size = size.max(1);
    if length <= size {
        return vec![(0, length)];
    }
    let blank = |at: u32| -> bool {
        let shades = |values: &mut dyn Iterator<Item = u8>| {
            let (low, high) = values.fold((255u8, 0u8), |(l, h), v| (l.min(v), h.max(v)));
            high.saturating_sub(low) < INK
        };
        if columns {
            shades(
                &mut (0..image.height())
                    .step_by(2)
                    .map(|y| luma(image.get_pixel(at, y))),
            )
        } else {
            shades(
                &mut (0..image.width())
                    .step_by(2)
                    .map(|x| luma(image.get_pixel(x, at))),
            )
        }
    };
    let overlap = overlap.min(size / 4);
    let mut spans = Vec::new();
    let mut start = 0u32;
    while start < length {
        let end = (start + size).min(length);
        if end == length {
            spans.push((start, end - start));
            break;
        }
        // The last blank line in the final quarter of the span.
        let search = (end - size / 4).max(start + 1);
        let found = (search..end).rev().find(|&at| blank(at));
        match found {
            Some(at) => {
                spans.push((start, at - start));
                start = at;
            }
            None => {
                spans.push((start, end - start));
                start = end - overlap;
            }
        }
    }
    spans
}

/// PNG; JPEG only when the reader's byte limit leaves no other way, and
/// smaller pixels when even JPEG is too large.
fn encode(image: &RgbImage, profile: &Profile, mut original: Option<Vec<u8>>) -> Result<Piece> {
    let mut image = Cow::Borrowed(image);
    for _ in 0..8 {
        let (width, height) = image.dimensions();
        let png = png::fit(&image, original.take(), profile.max_bytes)?;
        if png.len() <= profile.max_bytes {
            return Ok(Piece {
                bytes: png,
                media_type: "image/png",
                width,
                height,
            });
        }
        if profile.types.contains(&"image/jpeg") {
            for quality in [92, 85] {
                let mut jpeg = Vec::new();
                JpegEncoder::new_with_quality(&mut jpeg, quality)
                    .write_image(
                        image.as_raw(),
                        width,
                        height,
                        image::ExtendedColorType::Rgb8,
                    )
                    .map_err(invalid)?;
                if jpeg.len() <= profile.max_bytes {
                    return Ok(Piece {
                        bytes: jpeg,
                        media_type: "image/jpeg",
                        width,
                        height,
                    });
                }
            }
        }
        let (w, h) = (width * 4 / 5, height * 4 / 5);
        if w == 0 || h == 0 {
            break;
        }
        image = Cow::Owned(imageops::resize(image.as_ref(), w, h, Filter::Triangle));
    }
    Err(invalid("the picture is too large for the OCR provider"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, Rgba, RgbaImage};

    fn page(w: u32, h: u32, lines: &[(u32, u32)]) -> RgbImage {
        let mut image = RgbImage::from_pixel(w, h, Rgb([255, 255, 255]));
        for &(top, height) in lines {
            // Letters: dark blocks with gaps, like words on a line.
            for x in (10..w.saturating_sub(10)).filter(|x| x % 12 < 7) {
                for y in top..(top + height).min(h) {
                    image.put_pixel(x, y, Rgb([0, 0, 0]));
                }
            }
        }
        image
    }

    #[test]
    fn a_trailing_stream_byte_is_not_a_pixel() {
        let mut raw = vec![240; 13 * 11 * 3];
        raw.push(b'\n');
        let source = RgbImage::from_raw(13, 11, raw).unwrap();
        let image = standard(source.into(), Orientation::NoTransforms);
        assert_eq!(image.as_raw().len(), 13 * 11 * 3);
        let png = png::fit(&image, None, 0).unwrap();
        assert_eq!(image::load_from_memory(&png).unwrap().into_rgb8(), image);
    }

    #[test]
    fn transparency_lies_on_white_and_orientation_is_applied() {
        let mut rgba = RgbaImage::from_pixel(3, 2, Rgba([0, 0, 0, 0]));
        rgba.put_pixel(0, 0, Rgba([0, 0, 0, 255]));
        let image = standard(DynamicImage::ImageRgba8(rgba), Orientation::Rotate90);
        assert_eq!(image.dimensions(), (2, 3));
        assert_eq!(image.get_pixel(1, 0), &Rgb([0, 0, 0]));
        assert_eq!(image.get_pixel(0, 0), &Rgb([255, 255, 255]));
    }

    #[test]
    fn blank_rules_and_tiny_pictures_are_not_sent() {
        let white = RgbImage::from_pixel(400, 300, Rgb([250, 250, 250]));
        assert_eq!(no_text(&white), Some("it has one shade"));
        // Lossy formats and colour conversion leave a ground a shade or two apart.
        let grainy = RgbImage::from_fn(400, 300, |x, y| {
            Rgb([[119, 120, 121][((x + y) % 3) as usize]; 3])
        });
        assert_eq!(no_text(&grainy), Some("it has one shade"));
        // Words a few shades from their ground are still words, as in a PDF
        // picture whose shape is in its mask: low contrast is no proof.
        let words = page(400, 300, &[(40, 20), (80, 20)]);
        let faint = RgbImage::from_fn(400, 300, |x, y| {
            Rgb([if words.get_pixel(x, y)[0] == 0 { 6 } else { 0 }; 3])
        });
        assert_eq!(no_text(&faint), None);
        assert_eq!(
            no_text(&RgbImage::new(5, 400)),
            Some("it is too small to hold a letter")
        );
        let mut ruled = white.clone();
        for x in 0..400 {
            ruled.put_pixel(x, 100, Rgb([0, 0, 0]));
            ruled.put_pixel(x, 200, Rgb([0, 0, 0]));
        }
        for y in 0..300 {
            ruled.put_pixel(50, y, Rgb([0, 0, 0]));
        }
        assert_eq!(no_text(&ruled), Some("it has only straight lines"));
        assert_eq!(no_text(&page(400, 300, &[(40, 20), (80, 20)])), None);
        // A gradient has no edges; words on it have.
        let gradient = RgbImage::from_fn(400, 300, |_, y| {
            let v = (y * 255 / 299) as u8;
            Rgb([v, v, v])
        });
        assert_eq!(
            no_text(&gradient),
            Some("it has none of the sharp edges a letter needs")
        );
        let mut poster = gradient.clone();
        for (x, y, p) in page(400, 300, &[(120, 30)]).enumerate_pixels() {
            if p[0] == 0 {
                poster.put_pixel(x, y, Rgb([255, 255, 255]));
            }
        }
        assert_eq!(no_text(&poster), None);
        // Soft letters: strokes that fade over three pixels.
        let soft = RgbImage::from_fn(400, 300, |x, y| {
            let v = if (100..140).contains(&y) {
                [255u8, 200, 150, 120, 150, 200, 255, 255][(x % 8) as usize]
            } else {
                255
            };
            Rgb([v, v, v])
        });
        assert_eq!(no_text(&soft), None);
        // Grey letters that the file enlarged: their edges spread over six
        // pixels, so a step over two pixels is 35 greys.
        let spread = RgbImage::from_fn(400, 300, |x, y| {
            let into = match x % 24 {
                p @ 0..6 => p + 1,
                6..10 => 6,
                p @ 10..16 => 15 - p,
                _ => 0,
            };
            let v = if (100..160).contains(&y) {
                255 - 105 * into / 6
            } else {
                255
            };
            Rgb([v as u8; 3])
        });
        assert_eq!(no_text(&spread), None);
    }

    #[test]
    fn line_height_finds_the_smallest_lines() {
        let image = page(
            900,
            600,
            &[(20, 30), (80, 14), (120, 14), (160, 14), (200, 14)],
        );
        assert_eq!(line_height(&image), Some(14.0));
        assert_eq!(
            line_height(&RgbImage::from_pixel(900, 600, Rgb([255, 255, 255]))),
            None
        );
    }

    #[test]
    fn specks_are_no_lines() {
        let lines: Vec<_> = (0..12).map(|i| (60 + i * 70, 30)).collect();
        let clean = page(1_200, 900, &lines);
        assert_eq!(line_height(&clean), Some(30.0));
        // Dirty scans: a speck on every 150th, 300th or 600th pixel. Then many rows between the
        // lines hold a speck and others do not, and a few rows of specks in a row looked like a
        // small line.
        for every in [150, 300, 600] {
            let mut dirty = clean.clone();
            let mut at = 7u64;
            for _ in 0..1_200 * 900 / every {
                at ^= at << 13;
                at ^= at >> 7;
                at ^= at << 17;
                let (x, y) = (at % 1_200, (at >> 32) % 900);
                dirty.put_pixel(x as u32, y as u32, Rgb([90; 3]));
            }
            let found = line_height(&dirty).unwrap();
            assert!((30.0..=32.0).contains(&found), "{every}: {found}");
            let limits = Limits::default();
            let sent = pieces(&dirty, Some(found), profile("tesseract"), &limits).unwrap();
            assert_eq!((sent[0].width, sent[0].height), (1_200, 900));
        }
    }

    #[test]
    fn the_scripts_of_tesseract_choose_the_height_of_its_lines() {
        use crate::services::{Recognizer, Tesseract};
        for (languages, name) in [
            ("eng", "tesseract"),
            ("deu+rus+ell", "tesseract"),
            ("eng+chi_tra", "tesseract-cjk"),
            ("jpn_vert", "tesseract-cjk"),
            ("ara+eng", "tesseract-other"),
            ("script/Devanagari", "tesseract-other"),
        ] {
            let reader = Tesseract {
                languages: languages.into(),
                ..Tesseract::default()
            };
            assert_eq!(reader.profile(), name, "{languages}");
            assert_eq!(profile(name).name, name);
        }
    }

    #[test]
    fn small_text_is_enlarged_for_tesseract_only() {
        let image = page(300, 200, &[(20, 10), (50, 10), (80, 10), (110, 10)]);
        let limits = Limits::default();
        // Lines of 10 pixels reach the 16 below which Tesseract reads less.
        let local = pieces(&image, Some(10.0), profile("tesseract"), &limits).unwrap();
        assert_eq!((local[0].width, local[0].height), (480, 320));
        // Text that is large enough is left as it is. Some scripts need more room.
        for (name, line, width) in [
            ("tesseract", 16.0, 300),
            ("tesseract", 30.0, 300),
            ("tesseract-cjk", 14.0, 450),
            ("tesseract-cjk", 21.0, 300),
            ("tesseract-other", 14.0, 450),
            ("tesseract-other", 21.0, 300),
        ] {
            let large = pieces(&image, Some(line), profile(name), &limits).unwrap();
            assert_eq!(large[0].width, width, "{name} {line}");
        }
        let hosted = pieces(&image, Some(10.0), profile("openai"), &limits).unwrap();
        assert_eq!((hosted[0].width, hosted[0].height), (300, 200));
        assert_eq!(hosted[0].media_type, "image/png");
        // Claude reads small pictures poorly: the short side reaches 200 pixels.
        let strip = page(300, 120, &[(20, 10), (50, 10), (80, 10)]);
        let claude = pieces(&strip, Some(10.0), profile("anthropic"), &limits).unwrap();
        assert_eq!((claude[0].width, claude[0].height), (500, 200));
    }

    #[test]
    fn a_long_page_is_cut_at_blank_rows_and_each_piece_fits() {
        let lines: Vec<(u32, u32)> = (0..150).map(|i| (20 + i * 40, 24)).collect();
        let image = page(2000, 6100, &lines);
        let claude = profile("anthropic");
        let parts = pieces(&image, Some(24.0), claude, &Limits::default()).unwrap();
        assert!(parts.len() > 1, "{}", parts.len());
        for part in &parts {
            assert!(part.width.max(part.height) <= claude.useful_side);
            assert!(u64::from(part.width) * u64::from(part.height) <= claude.useful_pixels);
        }
        // A page whose text stays large enough when it fits goes in one piece.
        let larger: Vec<(u32, u32)> = (0..60).map(|i| (20 + i * 40, 30)).collect();
        let one = pieces(
            &page(2000, 2600, &larger),
            Some(30.0),
            claude,
            &Limits::default(),
        )
        .unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!((one[0].width, one[0].height), (1699, 2208));
    }

    #[test]
    fn the_rounded_dimensions_stay_inside_the_pixel_budget() {
        let limits = Limits {
            max_pixels: 9999,
            ..Limits::default()
        };
        let image = page(100, 100, &[(20, 16)]);
        let sent = pieces(&image, None, profile("default"), &limits).unwrap();
        assert!(u64::from(sent[0].width) * u64::from(sent[0].height) <= limits.max_pixels);
    }

    #[test]
    fn cuts_fall_on_blank_rows_or_overlap() {
        let image = page(100, 1000, &[(0, 1000)]);
        let spans = cuts(&image, 1000, 300, 40, false);
        assert_eq!(spans[0], (0, 300));
        assert_eq!(spans[1].0, 260);
        let gaps = page(100, 1000, &[(0, 280), (290, 700)]);
        assert_eq!(cuts(&gaps, 1000, 300, 40, false)[1].0, 289);
    }

    #[test]
    fn jpeg_only_when_the_png_is_too_large() {
        // A photograph: smooth shades with grain, which PNG keeps badly.
        let mut photo = RgbImage::new(512, 512);
        let mut state = 1u64;
        for (x, y, p) in photo.enumerate_pixels_mut() {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let grain = (state >> 61) as u32;
            let v = ((x + y) / 4 + grain) as u8;
            *p = Rgb([v, v / 2 + 60, 255 - v]);
        }
        let png = encode(&photo, profile("anthropic"), None).unwrap();
        assert_eq!(png.media_type, "image/png");
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 92)
            .write_image(photo.as_raw(), 512, 512, image::ExtendedColorType::Rgb8)
            .unwrap();
        assert!(
            jpeg.len() < png.bytes.len(),
            "{} {}",
            jpeg.len(),
            png.bytes.len()
        );
        let small = Profile {
            max_bytes: (jpeg.len() + png.bytes.len()) / 2,
            ..*profile("anthropic")
        };
        let piece = encode(&photo, &small, None).unwrap();
        assert_eq!(piece.media_type, "image/jpeg");
        assert_eq!((piece.width, piece.height), (512, 512));
        // A reader that takes no JPEG gets smaller pixels instead.
        let png_only = Profile {
            types: &["image/png"],
            ..small
        };
        let piece = encode(&photo, &png_only, None).unwrap();
        assert_eq!(piece.media_type, "image/png");
        assert!(piece.width < 512 && piece.bytes.len() <= small.max_bytes);
    }
}
