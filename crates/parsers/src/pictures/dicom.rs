//! DICOM, the format of medical devices, PS3.5 and PS3.10: tagged values, then the pixels of one or
//! more frames, as they are or packed as JPEG, JPEG-LS, JPEG 2000 or runs. The first frame is read,
//! and of its values nothing but what the pixels need: names and dates of patients stay out.
use super::{
    Page, check,
    jpeg::{self, Colours, Samples},
    le16, le32, modern,
    workstation::from_bytes,
};
use doctwill_core::{Error, Limits, Result, invalid};
use image::metadata::Orientation;
use std::{borrow::Cow, str};

pub(super) fn is_dicom(bytes: &[u8]) -> bool {
    bytes.get(128..132) == Some(b"DICM")
}

/// The values that say what the pixels are.
#[derive(Default)]
struct Said<'a> {
    values: Vec<(u32, &'a [u8])>,
    pixels: Option<&'a [u8]>,
    /// Whether the pixels stand in items, each packed
    packed: bool,
    /// Whether they are written as words, whose bytes change places too
    words: bool,
    big: bool,
}

impl<'a> Said<'a> {
    fn value(&self, tag: u32) -> Option<&'a [u8]> {
        self.values.iter().find(|(t, _)| *t == tag).map(|(_, v)| *v)
    }

    fn whole(&self, tag: u32) -> Option<u16> {
        let value = le16(self.value(tag)?, 0)?;
        Some(if self.big { value.swap_bytes() } else { value })
    }

    fn text(&self, tag: u32) -> &'a str {
        let value = self.value(tag).unwrap_or_default();
        str::from_utf8(value)
            .unwrap_or("")
            .trim_matches(['\0', ' '])
    }

    /// The first number of a value written in digits.
    fn number(&self, tag: u32) -> Option<f32> {
        self.text(tag).split('\\').next()?.trim().parse().ok()
    }
}

/// Reads values until the pixels. `explicit` says whether each value names its kind.
fn values<'a>(
    mut rest: &'a [u8],
    explicit: bool,
    said: &mut Said<'a>,
    group: Option<u16>,
) -> Option<&'a [u8]> {
    let big = said.big;
    let word = |b: &[u8], at| le16(b, at).map(|v| if big { v.swap_bytes() } else { v });
    let long = |b: &[u8], at| le32(b, at).map(|v| if big { v.swap_bytes() } else { v });
    // Sequences are stepped into, so that their ends need no search. A sequence of its own may tell
    // about another picture, such as an icon.
    let mut depth = 0usize;
    for _ in 0..1 << 20 {
        let start = rest;
        let tag = u32::from(word(rest, 0)?) << 16 | u32::from(word(rest, 2)?);
        if group.is_some_and(|group| tag >> 16 != u32::from(group)) {
            return Some(start);
        }
        let ends = matches!(tag, 0xfffe_e000 | 0xfffe_e00d | 0xfffe_e0dd);
        let (size, head, kind) = if explicit && !ends {
            let kind = rest.get(4..6)?;
            if matches!(
                kind,
                b"OB"
                    | b"OW"
                    | b"OF"
                    | b"OD"
                    | b"OL"
                    | b"OV"
                    | b"SQ"
                    | b"UC"
                    | b"UR"
                    | b"UT"
                    | b"UN"
                    | b"SV"
                    | b"UV"
            ) {
                (long(rest, 8)?, 12, kind)
            } else {
                (u32::from(word(rest, 6)?), 8, kind)
            }
        } else {
            (long(rest, 4)?, 8, &b"  "[..])
        };
        rest = rest.get(head..)?;
        if tag == 0x7fe0_0010 && depth == 0 {
            said.packed = size == u32::MAX;
            said.words = kind == b"OW";
            said.pixels = Some(if said.packed {
                rest
            } else {
                &rest[..rest.len().min(size as usize)]
            });
            return Some(&[]);
        }
        if size == u32::MAX {
            depth += usize::from(tag != 0xfffe_e000);
            continue;
        }
        if tag == 0xfffe_e0dd {
            depth = depth.saturating_sub(1);
            continue;
        }
        if ends && depth > 0 {
            continue;
        }
        let value = rest.get(..size as usize)?;
        if depth == 0 && kind != b"SQ" && size < 1 << 20 {
            said.values.push((tag, value));
        }
        rest = &rest[size as usize..];
    }
    None
}

pub(super) fn read(bytes: &[u8], limits: &Limits) -> Result<Page> {
    let short = || invalid("the data ends early");
    let mut head = Said::default();
    // The first group always names the kinds of its values.
    let rest = values(&bytes[132..], true, &mut head, Some(2)).ok_or_else(short)?;
    let syntax = head.text(0x0002_0010).to_owned();
    let mut said = Said {
        big: syntax == "1.2.840.10008.1.2.2",
        ..Said::default()
    };
    let opened;
    let rest = if syntax == "1.2.840.10008.1.2.1.99" {
        opened = inflated(rest, limits)?;
        &opened
    } else {
        rest
    };
    if values(rest, syntax != "1.2.840.10008.1.2", &mut said, None).is_none() {
        return Err(short());
    }
    let whole = |tag| said.whole(tag).map(u32::from);
    let (Some(h), Some(w)) = (whole(0x0028_0010), whole(0x0028_0011)) else {
        return Err(Error::Unsupported("a DICOM file without a picture".into()));
    };
    check(limits, w, h)?;
    let channels = said.whole(0x0028_0002).unwrap_or(1).into();
    let room = whole(0x0028_0100).unwrap_or(16);
    let bits = whole(0x0028_0101).unwrap_or(room).min(room);
    let signed = said.whole(0x0028_0103) == Some(1);
    let photo = said.text(0x0028_0004).to_owned();
    let pixels = said
        .pixels
        .ok_or_else(|| Error::Unsupported("a DICOM file without a picture".into()))?;
    if !matches!(channels, 1 | 3) || !matches!(room, 1 | 8 | 16) || bits == 0 {
        return Err(Error::Unsupported("a DICOM picture of a rare kind".into()));
    }
    let count = w as usize * h as usize;
    let mut samples = if said.packed {
        let frame = first_frame(pixels, &said)?;
        match syntax.strip_prefix("1.2.840.10008.1.2.").unwrap_or("") {
            "5" => {
                let size = (room / 8) as usize;
                let data = runs(&frame, count, channels, size).ok_or_else(short)?;
                raw(&data, room, false, w, h, channels)
            }
            "4.50" | "4.51" | "4.57" | "4.70" | "4.80" | "4.81" => jpeg::samples(&frame, limits)?,
            "4.90" | "4.91" | "4.201" | "4.202" | "4.203" => {
                if channels != 1 || room <= 8 {
                    let image = modern::jp2(&frame, limits)?;
                    return Ok(Page::new(image, Orientation::NoTransforms));
                }
                let (width, height, data) = modern::jp2_grey(&frame, limits)?;
                Samples {
                    width,
                    height,
                    channels,
                    top: 65535,
                    data,
                    colours: Colours::Plain,
                    short: false,
                }
            }
            other => {
                return Err(Error::Unsupported(format!(
                    "a DICOM picture packed in the way {other}"
                )));
            }
        }
    } else {
        let size = (count * channels * room as usize).div_ceil(8);
        let data = pixels.get(..size).ok_or_else(short)?;
        let turned;
        let data = if room <= 8 && said.big && said.words {
            turned = data
                .chunks(2)
                .flat_map(|p| p.iter().rev().copied())
                .collect::<Vec<_>>();
            &turned
        } else {
            data
        };
        raw(data, room, said.big, w, h, channels)
    };
    let short = samples.short;
    let done = |image| {
        let mut page = Page::new(image, Orientation::NoTransforms);
        if short {
            page.warnings.push(crate::media::EARLY_JPEG.into());
        }
        Ok(page)
    };
    if (samples.width, samples.height) != (w, h) || samples.channels != channels {
        return Err(invalid("another size than the header says"));
    }
    if !said.packed && channels == 3 && said.whole(0x0028_0006) == Some(1) {
        // First all red, then all green, then all blue
        let from = samples.data.clone();
        for (i, v) in samples.data.iter_mut().enumerate() {
            *v = from[i % 3 * count + i / 3];
        }
    }
    if channels == 3 {
        // The file says better than the JPEG in it what its colours are.
        samples.colours =
            if photo.starts_with("YBR") && !photo.contains("RCT") && !photo.contains("ICT") {
                Colours::Ycc
            } else {
                Colours::Plain
            };
        return done(samples.picture()?);
    }
    if photo == "PALETTE COLOR" {
        let part = |tag| said.value(tag);
        let lists = [0x0028_1201, 0x0028_1202, 0x0028_1203].map(part);
        let [Some(r), Some(g), Some(b)] = lists else {
            return Err(Error::Unsupported(
                "a DICOM picture without its colours".into(),
            ));
        };
        let first = said.value(0x0028_1101);
        let start = first.and_then(|v| le16(v, 2)).unwrap_or(0);
        let wide = first.and_then(|v| le16(v, 4)).unwrap_or(16) > 8;
        let colour = |v: u16| {
            let i = usize::from(v.saturating_sub(start));
            [r, g, b].map(|list| {
                let last = list.len() / if wide { 2 } else { 1 };
                let i = i.min(last.saturating_sub(1));
                if wide {
                    (le16(list, 2 * i).unwrap_or(0) >> 8) as u8
                } else {
                    list.get(i).copied().unwrap_or(0)
                }
            })
        };
        let data = samples.data.iter().flat_map(|&v| colour(v)).collect();
        return done(from_bytes(w, h, 3, data)?);
    }
    let mask = ((1u32 << bits.min(16)) - 1) as u16;
    let value = |&v: &u16| {
        let v = v & mask;
        let sign = signed && u32::from(v) >> (bits.min(16) - 1) == 1;
        i32::from(v) - if sign { 1 << bits.min(16) } else { 0 }
    };
    // The window that the device chose for the screen, else all there is
    let (slope, zero) = (said.number(0x0028_1053), said.number(0x0028_1052));
    let (slope, zero) = (slope.unwrap_or(1.), zero.unwrap_or(0.));
    let window = (said.number(0x0028_1050)).zip(said.number(0x0028_1051));
    let (low, high) = if let Some((middle, size)) = window.filter(|w| w.1 >= 1.) {
        (middle - size / 2., middle + size / 2.)
    } else if room == 1 {
        (0., 1.)
    } else {
        let ends = samples.data.iter().map(value);
        let (a, b) = ends.fold((i32::MAX, i32::MIN), |(a, b), v| (a.min(v), b.max(v)));
        let (a, b) = (a as f32 * slope + zero, b as f32 * slope + zero);
        (a.min(b), a.max(b))
    };
    let turned = photo == "MONOCHROME1";
    let step = |v: &u16| {
        let v = value(v) as f32 * slope + zero;
        let share = ((v - low) / (high - low).max(f32::MIN_POSITIVE)).clamp(0., 1.);
        let step = (share * 255. + 0.5) as u8;
        if turned { 255 - step } else { step }
    };
    let data = samples.data.iter().map(step).collect();
    done(from_bytes(w, h, 1, data)?)
}

fn raw(data: &[u8], room: u32, big: bool, w: u32, h: u32, channels: usize) -> Samples {
    let data = match room {
        1 => (0..w as usize * h as usize * channels)
            .map(|i| u16::from(data[i / 8] >> (i % 8) & 1))
            .collect(),
        8 => data.iter().map(|&v| v.into()).collect(),
        _ => {
            let word = |b: &[u8; 2]| {
                if big {
                    u16::from_be_bytes(*b)
                } else {
                    u16::from_le_bytes(*b)
                }
            };
            data.as_chunks::<2>().0.iter().map(word).collect()
        }
    };
    Samples {
        width: w,
        height: h,
        channels,
        top: if room >= 16 { 65535 } else { (1 << room) - 1 },
        data,
        colours: Colours::Plain,
        short: false,
    }
}

fn inflated(data: &[u8], limits: &Limits) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::DeflateDecoder::new(data)
        .take(limits.max_media_bytes as u64 + 1)
        .read_to_end(&mut out)
        .map_err(invalid)?;
    if out.len() > limits.max_media_bytes {
        return Err(Error::Limit("max_media_bytes", limits.max_media_bytes));
    }
    Ok(out)
}

/// The packed data of the first frame, whose parts may stand in several items.
fn first_frame<'a>(mut rest: &'a [u8], said: &Said) -> Result<Cow<'a, [u8]>> {
    let short = || invalid("the data ends early");
    let mut items = Vec::new();
    let mut places = Vec::new();
    for i in 0..1 << 16 {
        if le32(rest, 0) != Some(0xe000_fffe) {
            break;
        }
        let size = le32(rest, 4).ok_or_else(short)? as usize;
        let item = rest.get(8..).ok_or_else(short)?;
        let item = &item[..size.min(item.len())];
        if i == 0 {
            // Where each frame begins, if the writer says so
            places = item
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| u32::from_le_bytes(*b))
                .collect();
        } else {
            items.push(item);
        }
        rest = rest.get(8 + size..).unwrap_or_default();
    }
    let frames = said.number(0x0028_0008).unwrap_or(1.);
    let count = if let Some(&second) = places.get(1) {
        let mut at = 0;
        items
            .iter()
            .take_while(|item| {
                let inside = at < u64::from(second);
                at += item.len() as u64 + 8;
                inside
            })
            .count()
    } else if frames > 1. {
        1
    } else {
        items.len()
    };
    match &items[..count.min(items.len())] {
        [] => Err(short()),
        [one] => Ok(Cow::Borrowed(one)),
        more => Ok(Cow::Owned(more.concat())),
    }
}

/// PS3.5, annex G: the bytes of each plane on their own, the high ones first, in runs.
fn runs(data: &[u8], count: usize, channels: usize, size: usize) -> Option<Vec<u8>> {
    let planes = channels * size;
    if le32(data, 0)? as usize != planes {
        return None;
    }
    let mut out = vec![0; count * planes];
    for plane in 0..planes {
        let start = le32(data, 4 + 4 * plane)? as usize;
        let mut rest = data.get(start..)?;
        // A little-endian sample again: the high byte comes last.
        let to = plane / size * size + size - 1 - plane % size;
        let mut at = 0;
        while at < count {
            let (&code, tail) = rest.split_first()?;
            rest = tail;
            if code == 128 {
                continue;
            }
            let same = code > 128;
            let length = if same {
                257 - usize::from(code)
            } else {
                usize::from(code) + 1
            };
            let from = rest.get(..if same { 1 } else { length })?;
            rest = &rest[from.len()..];
            for i in 0..length.min(count - at) {
                out[(at + i) * planes + to] = from[if same { 0 } else { i }];
            }
            at += length;
        }
    }
    Some(out)
}
