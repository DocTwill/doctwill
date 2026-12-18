//! What the patch lists of a JPEG XL picture cost. A list names pieces of an
//! earlier frame and the places where they go. The decoder adds the places up
//! in 32 bits and sets no limit to their area, and a list can name a place
//! without one bit in the file.
use jxl_bitstream::Bitstream;
use jxl_coding::Decoder;
use jxl_oxide::{Frame, JxlImage};

/// How often the pieces may cover the picture. Encoders use them for repeated
/// signs and put each where it is seen, so they cover a picture about once.
pub(super) const TIMES: u64 = 64;

/// Whether the frames up to the first whole picture put down more than that.
/// A list that cannot be read is the decoder's to tell.
pub(super) fn too_many(image: &JxlImage) -> bool {
    let extra = &image.image_header().metadata.ec_info;
    let picture = u64::from(image.width()) * u64::from(image.height());
    // Small pictures may repeat more: 64 million samples cost no time.
    let most = TIMES * picture + (1 << 26) / (3 + extra.len() as u64);
    let alphas = extra.iter().filter(|channel| channel.is_alpha()).count();
    let mut area = 0;
    // The last frame can be cut off. The decoder paints it all the same.
    for frame in (0..).map_while(|index| image.frame(index)) {
        if frame.header().flags.patches() {
            let blends = (extra.len() + 1, alphas);
            let _ = add(frame, picture, blends, most, &mut area);
            if area > most {
                return true;
            }
        }
        if frame.header().is_keyframe() {
            break;
        }
    }
    false
}

/// Adds what one frame puts down, and stops where it is past the limit. Reads
/// the list as the decoder does.
fn add(
    frame: &Frame,
    picture: u64,
    (blends, alphas): (usize, usize),
    most: u64,
    area: &mut u64,
) -> Option<()> {
    // The list comes first in the first group.
    let groups = frame.toc().iter_bitstream_order();
    let first = groups.map(|group| group.kind).min()?;
    let mut bits = Bitstream::new(frame.data(first)?);
    let mut list = Decoder::parse(&mut bits, 10).ok()?;
    list.begin(&mut bits).ok()?;
    let mut read = |context| list.read_varint(&mut bits, context).ok().map(u64::from);
    for _ in 0..read(0)? {
        for context in [1, 3, 3] {
            read(context)?;
        }
        let piece = (read(2)? + 1).saturating_mul(read(2)? + 1);
        let places = read(7)? + 1;
        // A place costs some work and memory of its own.
        let cost = places.saturating_mul(piece.min(picture) + 64);
        *area = area.saturating_add(cost);
        if *area > most {
            return None;
        }
        for place in 0..places {
            let context = if place == 0 { 4 } else { 6 };
            read(context)?;
            read(context)?;
            for _ in 0..blends {
                let mode = read(5)?;
                if mode >= 4 && alphas >= 2 {
                    read(8)?;
                }
                if mode >= 3 {
                    read(9)?;
                }
            }
        }
    }
    Some(())
}
