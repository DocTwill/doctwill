// Added by DocTwill to pdf_oxide 0.3.78.
//! How many bytes the packed data of a picture take that is written into the
//! commands of a page (ISO 32000-1, 8.9.7), as their packing tells.
//!
//! A viewer unpacks them and goes on behind them. So commands that stand in them
//! are none, however much they look like some: a packing can hold bytes as they
//! are.
use super::parser::is_whitespace;
use flate2::{Decompress, FlushDecompress, Status};

pub(super) struct Packing {
    /// The first filter that the data go through.
    pub name: String,
    /// Whether LZW codes grow one code later than usual (`/EarlyChange 0`).
    pub is_late: bool,
    /// How many bytes the points of the picture need.
    pub needed: Option<usize>,
}

impl Packing {
    /// How many bytes these data take. `None` if they are damaged or do not tell.
    /// `room` is how many bytes may be read and unpacked for it; once it is used
    /// up, the data take all.
    pub fn length(&self, data: &[u8], room: &mut usize) -> Option<usize> {
        let found = match self.name.as_str() {
            "Fl" | "FlateDecode" => inflated(data, room),
            "LZW" | "LZWDecode" => codes(data, usize::from(!self.is_late)),
            "RL" | "RunLengthDecode" => runs(data, self.needed.unwrap_or(usize::MAX)),
            "A85" | "ASCII85Decode" => letters(data),
            "DCT" | "DCTDecode" => segments(data),
            _ => return None,
        };
        let (Ok(read) | Err(read)) = found;
        *room = room.saturating_sub(read);
        match *room {
            0 => Some(data.len()),
            _ => found.ok(),
        }
    }
}

// Each gives the length of the data, or how much was read of damaged ones.

fn inflated(data: &[u8], room: &mut usize) -> Result<usize, usize> {
    let mut stream = Decompress::new(true);
    let mut points = [0; 1 << 12];
    loop {
        let (read, given) = (stream.total_in() as usize, stream.total_out());
        let status = stream.decompress(&data[read..], &mut points, FlushDecompress::None);
        let (more, given) = (stream.total_in() as usize, stream.total_out() - given);
        *room = room.saturating_sub(given as usize);
        match status {
            Ok(Status::StreamEnd) => return Ok(more),
            Ok(_) if *room > 0 && (more > read || given > 0) => {}
            _ => return Err(more),
        }
    }
}

fn codes(data: &[u8], early: usize) -> Result<usize, usize> {
    let (mut bit, mut width, mut next, mut is_first) = (0, 9, 258, true);
    loop {
        let bytes = data.get(bit / 8..).unwrap_or_default();
        let four = |i: usize| u32::from(bytes.get(i).copied().unwrap_or(0)) << (24 - 8 * i);
        let code = (four(0) | four(1) | four(2)) << (bit % 8) >> (32 - width);
        bit += width;
        if bit > 8 * data.len() {
            return Err(data.len());
        }
        match code as usize {
            256 => (width, next, is_first) = (9, 258, true),
            257 => return Ok(bit.div_ceil(8)),
            code if code > next => return Err(bit / 8),
            _ => {
                if !is_first && next < 4097 {
                    next += 1;
                }
                is_first = false;
                width = match next + early {
                    0..512 => 9,
                    512..1024 => 10,
                    1024..2048 => 11,
                    _ => 12,
                };
            }
        }
    }
}

fn runs(data: &[u8], needed: usize) -> Result<usize, usize> {
    let (mut at, mut points) = (0, 0);
    while points < needed {
        let Some(&length) = data.get(at) else {
            return Err(data.len());
        };
        let length = usize::from(length);
        let (bytes, more) = match length {
            0..128 => (length + 2, length + 1),
            128 => return Ok(at + 1),
            _ => (2, 257 - length),
        };
        (at, points) = (at + bytes, points + more);
    }
    Ok(at.min(data.len()))
}

fn letters(data: &[u8]) -> Result<usize, usize> {
    let is_letter = |b: &u8| matches!(b, b'!'..=b'u' | b'z') || is_whitespace(*b);
    let end = data
        .iter()
        .position(|b| !is_letter(b))
        .unwrap_or(data.len());
    match data[end..].starts_with(b"~>") {
        true => Ok(end + 2),
        false => Err(end),
    }
}

fn segments(data: &[u8]) -> Result<usize, usize> {
    let mut at = 2;
    if !data.starts_with(b"\xFF\xD8") {
        return Err(0);
    }
    while let Some(more) = memchr::memchr(0xFF, data.get(at..).unwrap_or_default()) {
        at += more;
        at += match data.get(at + 1) {
            // A point of the picture, marks without a length, and a filler.
            Some(0 | 1 | 0xD0..=0xD8) => 2,
            Some(0xFF) => 1,
            Some(0xD9) => return Ok(at + 2),
            _ => match data.get(at + 2..at + 4) {
                Some(&[high, low]) => 2 + usize::from(u16::from_be_bytes([high, low])),
                _ => break,
            },
        };
    }
    Err(data.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn length(name: &str, data: &[u8]) -> Option<usize> {
        let packing = Packing {
            name: name.into(),
            is_late: false,
            needed: Some(300),
        };
        packing.length(data, &mut 100_000)
    }

    #[test]
    fn packed_data_tell_their_length() {
        let text = b"\nEI Q BT (no command) Tj ET ".repeat(12);
        let behind = b"\nEI Q BT (one) Tj ET";
        let mut zlib = b"\x78\x01\x01".to_vec();
        zlib.extend((text.len() as u16).to_le_bytes());
        zlib.extend((!(text.len() as u16)).to_le_bytes());
        zlib.extend(&text);
        let sum = text.iter().fold((1u32, 0u32), |(a, b), byte| {
            let a = (a + u32::from(*byte)) % 65_521;
            (a, (a + b) % 65_521)
        });
        zlib.extend((sum.1 << 16 | sum.0).to_be_bytes());
        let mut runs = Vec::new();
        for part in text.chunks(128) {
            runs.push(part.len() as u8 - 1);
            runs.extend(part);
        }
        runs.push(128);
        let mut jpeg = b"\xFF\xD8\xFF\xFE".to_vec();
        jpeg.extend((text.len() as u16 + 2).to_be_bytes());
        jpeg.extend(&text);
        jpeg.extend(b"\xFF\xDA\x00\x02\x11\xFF\x00\x22\xFF\xD0\x33\xFF\xD9");
        let ascii = b"abc EI Q BT (none) Tj ET\n~>".to_vec();
        for (name, data) in [("Fl", zlib), ("DCT", jpeg), ("A85", ascii)] {
            let stream = [&data[..], behind].concat();
            assert_eq!(length(name, &stream), Some(data.len()), "{name}");
            assert_eq!(length(name, &data[..data.len() - 1]), None, "{name}");
        }
        // As soon as all points are there, the end mark is not needed.
        assert_eq!(length("RL", &runs), Some(runs.len() - 1));
        assert_eq!(length("RL", &runs[..200]), None);
        assert_eq!(length("CCF", &text), None);
    }

    #[test]
    fn lzw_codes_grow_up_to_the_end_mark() {
        let points: Vec<u8> = (0..60_000u32).map(|i| ((i * i) >> 7) as u8).collect();
        for (is_late, size) in [(false, 3_000), (true, 3_000), (false, 60_000)] {
            let order = weezl::BitOrder::Msb;
            let mut encoder = match is_late {
                true => weezl::encode::Encoder::new(order, 8),
                false => weezl::encode::Encoder::with_tiff_size_switch(order, 8),
            };
            let mut data = encoder.encode(&points[..size]).unwrap();
            let end = data.len();
            data.extend(b"\nEI Q BT (a) Tj ET");
            let packing = Packing {
                name: "LZWDecode".into(),
                is_late,
                needed: None,
            };
            assert_eq!(packing.length(&data, &mut 1_000_000), Some(end));
        }
    }

    #[test]
    fn a_reader_does_not_unpack_without_end() {
        let mut room = 1 << 14;
        let zeros = b"\x78\x01\x01\x00\x40\xFF\xBF"
            .iter()
            .chain([0; 1 << 14].iter());
        let data: Vec<u8> = zeros.copied().collect();
        let packing = Packing {
            name: "Fl".into(),
            is_late: false,
            needed: None,
        };
        assert_eq!(packing.length(&data, &mut room), Some(data.len()));
        assert_eq!(room, 0);
    }
}
