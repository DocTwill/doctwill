//! DirectDraw surfaces (DDS), the textures of games and 3D programs: pixels as they are, or blocks
//! of 4 x 4 in the ways BC1 to BC7 of Direct3D. Only the first and largest level is read.
use super::{check, le32, light::shown, workstation::from_bytes};
use doctwill_core::{Error, Limits, Result, invalid};
use image::DynamicImage;

#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// Bytes a pixel, and the bits of red, green, blue and alpha
    Plain(usize, [u32; 4]),
    Colour,
    /// Four bits of alpha before the colours
    Alpha4,
    /// Alpha between two values before the colours
    Alpha8,
    One(bool),
    Two(bool),
    Bright(bool),
    Seven,
}

pub(super) fn dds(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let field = |at: usize| le32(bytes, at).ok_or_else(|| invalid("short DDS header"));
    let (h, w) = (field(12)?, field(16)?);
    check(limits, w, h)?;
    let (flags, four) = (field(80)?, [84, 85, 86, 87].map(|at| bytes[at]));
    let mut start = 128;
    let mut multiplied = matches!(&four, b"DXT2" | b"DXT4");
    // Red and alpha change places, or a normal vector lacks its third part.
    let (mut swapped, mut vector) = (&four == b"RXGB", &four == b"ATI2" || &four == b"BC5U");
    let mut grey = false;
    let way = if flags & 4 != 0 {
        match &four {
            b"DXT1" => Way::Colour,
            b"DXT2" | b"DXT3" => Way::Alpha4,
            b"DXT4" | b"DXT5" | b"RXGB" => Way::Alpha8,
            b"ATI1" | b"BC4U" => Way::One(false),
            b"BC4S" => Way::One(true),
            b"ATI2" | b"BC5U" => Way::Two(false),
            b"BC5S" => Way::Two(true),
            b"DX10" => {
                start = 148;
                let kind = field(128)?;
                multiplied = field(144)? & 7 == 2;
                vector = matches!(kind, 82..=84);
                grey = matches!(kind, 79..=81 | 60..=65);
                match kind {
                    27..=29 => Way::Plain(4, [0xff, 0xff00, 0xff_0000, 0xff00_0000]),
                    87 | 90 | 91 => Way::Plain(4, [0xff_0000, 0xff00, 0xff, 0xff00_0000]),
                    88 | 92 | 93 => Way::Plain(4, [0xff_0000, 0xff00, 0xff, 0]),
                    23..=25 => Way::Plain(4, [0x3ff, 0xf_fc00, 0x3ff0_0000, 0xc000_0000]),
                    85 => Way::Plain(2, [0xf800, 0x7e0, 0x1f, 0]),
                    86 => Way::Plain(2, [0x7c00, 0x3e0, 0x1f, 0x8000]),
                    60..=65 => Way::Plain(1, [0xff, 0xff, 0xff, 0]),
                    70..=72 => Way::Colour,
                    73..=75 => Way::Alpha4,
                    76..=78 => Way::Alpha8,
                    79 | 80 => Way::One(false),
                    81 => Way::One(true),
                    82 | 83 => Way::Two(false),
                    84 => Way::Two(true),
                    94 | 95 => Way::Bright(false),
                    96 => Way::Bright(true),
                    97..=99 => Way::Seven,
                    _ => {
                        return Err(Error::Unsupported(format!(
                            "a DDS picture of the DXGI kind {kind}"
                        )));
                    }
                }
            }
            _ => {
                let name = four.escape_ascii();
                return Err(Error::Unsupported(format!(
                    "a DDS picture of the kind {name}"
                )));
            }
        }
    } else if flags & 0x2_0060 != 0 {
        let size = field(88)? as usize;
        if !matches!(size, 8 | 16 | 24 | 32) {
            return Err(invalid("bad DDS pixels"));
        }
        let mut masks = [field(92)?, field(96)?, field(100)?, field(104)?];
        if flags & 1 == 0 {
            masks[3] = 0;
        }
        if flags & 0x2_0000 != 0 {
            // Light alone
            masks[1] = masks[0];
            masks[2] = masks[0];
        }
        if flags & 0x20 != 0 {
            return Err(Error::Unsupported("a DDS picture with a palette".into()));
        }
        Way::Plain(size / 8, masks)
    } else {
        return Err(invalid("bad DDS pixels"));
    };
    let data = bytes.get(start..).unwrap_or_default();
    let (wide, high) = (w as usize, h as usize);
    let mut out = vec![0; wide * high * 4];
    if let Way::Plain(size, masks) = way {
        let data = data
            .get(..wide * high * size)
            .ok_or_else(|| invalid("the data ends early"))?;
        for (to, from) in out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(data.chunks_exact(size))
        {
            let value = from.iter().rev().fold(0u32, |v, b| v << 8 | u32::from(*b));
            for (to, mask) in to.iter_mut().zip(masks) {
                *to = if mask == 0 {
                    0
                } else {
                    let top = u64::from(mask >> mask.trailing_zeros());
                    (u64::from((value & mask) >> mask.trailing_zeros()) * 255 / top) as u8
                };
            }
            if masks[3] == 0 {
                to[3] = 255;
            }
        }
        swapped = false;
    } else {
        let size = if matches!(way, Way::Colour | Way::One(_)) {
            8
        } else {
            16
        };
        let across = wide.div_ceil(4);
        let blocks = data
            .get(..across * high.div_ceil(4) * size)
            .ok_or_else(|| invalid("the data ends early"))?;
        for (i, block) in blocks.chunks_exact(size).enumerate() {
            let pixels = open(way, block);
            let (left, top) = (i % across * 4, i / across * 4);
            for (y, row) in pixels.as_chunks::<4>().0.iter().enumerate() {
                for (x, pixel) in row.iter().enumerate() {
                    if left + x < wide && top + y < high {
                        out[((top + y) * wide + left + x) * 4..][..4].copy_from_slice(pixel);
                    }
                }
            }
        }
    }
    for p in out.as_chunks_mut::<4>().0 {
        if swapped {
            p[0] = p[3];
            p[3] = 255;
        } else if vector {
            // The third part of a vector whose length is one
            let [x, y] = [p[0], p[1]].map(|v| f32::from(v) / 127.5 - 1.);
            p[2] = (((1. - x * x - y * y).max(0.).sqrt() + 1.) * 127.5) as u8;
        } else if grey || matches!(way, Way::One(_)) {
            (p[1], p[2]) = (p[0], p[0]);
        } else if multiplied && p[3] > 0 {
            let cover = u32::from(p[3]);
            for v in &mut p[..3] {
                *v = (u32::from(*v) * 255 / cover).min(255) as u8;
            }
        }
    }
    // A texture without any cover is one whose fourth part means something else.
    if out.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        out.as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|p| p[3] = 255);
    }
    from_bytes(w, h, 4, out)
}

fn open(way: Way, block: &[u8]) -> [[u8; 4]; 16] {
    let mut out = [[0, 0, 0, 255]; 16];
    match way {
        Way::Colour => colours(block, true, &mut out),
        Way::Alpha4 => {
            colours(&block[8..], false, &mut out);
            for (i, p) in out.iter_mut().enumerate() {
                p[3] = (block[i / 2] >> (i % 2 * 4) & 15) * 17;
            }
        }
        Way::Alpha8 => {
            colours(&block[8..], false, &mut out);
            between(block, false, 3, &mut out);
        }
        Way::One(signed) => between(block, signed, 0, &mut out),
        Way::Two(signed) => {
            between(block, signed, 0, &mut out);
            between(&block[8..], signed, 1, &mut out);
        }
        Way::Bright(signed) => bright(block, signed, &mut out),
        Way::Seven | Way::Plain(..) => seven(block, &mut out),
    }
    out
}

/// Two colours of 16 bits, and for each pixel one of four between them: BC1.
fn colours(block: &[u8], cut: bool, out: &mut [[u8; 4]; 16]) {
    let word = |at: usize| u16::from_le_bytes([block[at], block[at + 1]]);
    let (a, b) = (word(0), word(2));
    let rgb = |v: u16| {
        let part = |shift: u16, bits: u32| {
            let v = u32::from(v >> shift) & ((1 << bits) - 1);
            v << (8 - bits) | v >> (2 * bits - 8)
        };
        [part(11, 5), part(5, 6), part(0, 5)]
    };
    let (first, second) = (rgb(a), rgb(b));
    let mix = |x: u32, y: u32| {
        let part = |c: usize| ((first[c] * x + second[c] * y) / (x + y)) as u8;
        [part(0), part(1), part(2), 255]
    };
    let table = if a > b || !cut {
        [mix(1, 0), mix(0, 1), mix(2, 1), mix(1, 2)]
    } else {
        [mix(1, 0), mix(0, 1), mix(1, 1), [0; 4]]
    };
    for (i, p) in out.iter_mut().enumerate() {
        *p = table[usize::from(block[4 + i / 4] >> (i % 4 * 2) & 3)];
    }
}

/// Two values, and for each pixel one of eight between them: BC4.
fn between(block: &[u8], signed: bool, part: usize, out: &mut [[u8; 4]; 16]) {
    let value = |v: u8| {
        if signed {
            i32::from(v as i8).max(-127) + 127
        } else {
            i32::from(v)
        }
    };
    let (a, b, top) = (
        value(block[0]),
        value(block[1]),
        if signed { 254 } else { 255 },
    );
    let codes = block[2..8]
        .iter()
        .rev()
        .fold(0u64, |v, b| v << 8 | u64::from(*b));
    for (i, p) in out.iter_mut().enumerate() {
        let code = (codes >> (3 * i) & 7) as i32;
        let v = match code {
            0 => a,
            1 => b,
            _ if a > b => ((8 - code) * a + (code - 1) * b) / 7,
            6 => 0,
            7 => top,
            _ => ((6 - code) * a + (code - 1) * b) / 5,
        };
        p[part] = (v * 255 / top) as u8;
    }
}

/// Bits of a block, the lowest first.
struct Bits(u128);

impl Bits {
    fn new(block: &[u8]) -> Self {
        Self(u128::from_le_bytes(block.try_into().unwrap_or([0; 16])))
    }

    fn take(&mut self, n: u32) -> u32 {
        let value = self.0 & ((1 << n) - 1);
        self.0 >>= n;
        value as u32
    }
}

/// Which of two groups a pixel of a block belongs to, a bit for each: BC6H and BC7.
const TWO: [u16; 64] = [
    0xcccc, 0x8888, 0xeeee, 0xecc8, 0xc880, 0xfeec, 0xfec8, 0xec80, 0xc800, 0xffec, 0xfe80, 0xe800,
    0xffe8, 0xff00, 0xfff0, 0xf000, 0xf710, 0x008e, 0x7100, 0x08ce, 0x008c, 0x7310, 0x3100, 0x8cce,
    0x088c, 0x3110, 0x6666, 0x366c, 0x17e8, 0x0ff0, 0x718e, 0x399c, 0xaaaa, 0xf0f0, 0x5a5a, 0x33cc,
    0x3c3c, 0x55aa, 0x9696, 0xa55a, 0x73ce, 0x13c8, 0x324c, 0x3bdc, 0x6996, 0xc33c, 0x9966, 0x0660,
    0x0272, 0x04e4, 0x4e40, 0x2720, 0xc936, 0x936c, 0x39c6, 0x639c, 0x9336, 0x9cc6, 0x817e, 0xe718,
    0xccf0, 0x0fcc, 0x7744, 0xee22,
];
/// Which of three groups, two bits for each pixel: BC7.
const THREE: [u32; 64] = [
    0xaa685050, 0x6a5a5040, 0x5a5a4200, 0x5450a0a8, 0xa5a50000, 0xa0a05050, 0x5555a0a0, 0x5a5a5050,
    0xaa550000, 0xaa555500, 0xaaaa5500, 0x90909090, 0x94949494, 0xa4a4a4a4, 0xa9a59450, 0x2a0a4250,
    0xa5945040, 0x0a425054, 0xa5a5a500, 0x55a0a0a0, 0xa8a85454, 0x6a6a4040, 0xa4a45000, 0x1a1a0500,
    0x0050a4a4, 0xaaa59090, 0x14696914, 0x69691400, 0xa08585a0, 0xaa821414, 0x50a4a450, 0x6a5a0200,
    0xa9a58000, 0x5090a0a8, 0xa8a09050, 0x24242424, 0x00aa5500, 0x24924924, 0x24499224, 0x50a50a50,
    0x500aa550, 0xaaaa4444, 0x66660000, 0xa5a0a5a0, 0x50a050a0, 0x69286928, 0x44aaaa44, 0x66666600,
    0xaa444444, 0x54a854a8, 0x95809580, 0x96969600, 0xa85454a8, 0x80959580, 0xaa141414, 0x96960000,
    0xaaaa1414, 0xa05050a0, 0xa0a5a5a0, 0x96000000, 0x40804080, 0xa9a8a9a8, 0xaaaaaa44, 0x2a4a5254,
];
/// The pixel of the second of two groups whose index is one bit shorter.
const ANCHOR_TWO: [u8; 64] = [
    15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 2, 8, 2, 2, 8, 8, 15, 2, 8,
    2, 2, 8, 8, 2, 2, 15, 15, 6, 8, 2, 8, 15, 15, 2, 8, 2, 2, 2, 15, 15, 6, 6, 2, 6, 8, 15, 15, 2,
    2, 15, 15, 15, 15, 15, 2, 2, 15,
];
/// The same for the second and the third of three groups.
const ANCHOR_THREE: [[u8; 64]; 2] = [
    [
        3, 3, 15, 15, 8, 3, 15, 15, 8, 8, 6, 6, 6, 5, 3, 3, 3, 3, 8, 15, 3, 3, 6, 10, 5, 8, 8, 6,
        8, 5, 15, 15, 8, 15, 3, 5, 6, 10, 8, 15, 15, 3, 15, 5, 15, 15, 15, 15, 3, 15, 5, 5, 5, 8,
        5, 10, 5, 10, 8, 13, 15, 12, 3, 3,
    ],
    [
        15, 8, 8, 3, 15, 15, 3, 8, 15, 15, 15, 15, 15, 15, 15, 8, 15, 8, 15, 3, 15, 8, 15, 8, 3,
        15, 6, 10, 15, 15, 10, 8, 15, 3, 15, 10, 10, 8, 9, 10, 6, 15, 8, 15, 3, 6, 6, 8, 15, 3, 15,
        15, 15, 15, 15, 15, 15, 15, 15, 15, 3, 15, 15, 8,
    ],
];

/// How far an index of 2, 3 or 4 bits goes from the first colour to the second, of 64.
fn weight(bits: u32, index: u32) -> u32 {
    const TWO: [u32; 4] = [0, 21, 43, 64];
    const THREE: [u32; 8] = [0, 9, 18, 27, 37, 46, 55, 64];
    const FOUR: [u32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];
    let index = index as usize;
    match bits {
        2 => TWO[index],
        3 => THREE[index],
        _ => FOUR[index],
    }
}

/// BC7: eight modes, told by the first bit that is one.
fn seven(block: &[u8], out: &mut [[u8; 4]; 16]) {
    // Groups, bits of the choice of groups, of the turn, of the swap of indices, of colour, of
    // alpha, whether each end or each group has a low bit of its own, and the bits of the indices
    const MODES: [[u32; 10]; 8] = [
        [3, 4, 0, 0, 4, 0, 1, 0, 3, 0],
        [2, 6, 0, 0, 6, 0, 0, 1, 3, 0],
        [3, 6, 0, 0, 5, 0, 0, 0, 2, 0],
        [2, 6, 0, 0, 7, 0, 1, 0, 2, 0],
        [1, 0, 2, 1, 5, 6, 0, 0, 2, 3],
        [1, 0, 2, 0, 7, 8, 0, 0, 2, 2],
        [1, 0, 0, 0, 7, 7, 1, 0, 4, 0],
        [2, 6, 0, 0, 5, 5, 1, 0, 2, 0],
    ];
    let mode = block[0].trailing_zeros() as usize;
    if mode > 7 {
        *out = [[0; 4]; 16];
        return;
    }
    let mut bits = Bits::new(block);
    bits.take(mode as u32 + 1);
    let [
        groups,
        choice,
        turn,
        swap,
        colour,
        alpha,
        own,
        shared,
        first,
        second,
    ] = MODES[mode];
    let choice = bits.take(choice) as usize;
    let turn = bits.take(turn);
    let swap = bits.take(swap) == 1;
    let count = 2 * groups as usize;
    let mut ends = [[0u32; 4]; 6];
    for part in 0..3 {
        ends[..count]
            .iter_mut()
            .for_each(|end| end[part] = bits.take(colour));
    }
    if alpha > 0 {
        ends[..count]
            .iter_mut()
            .for_each(|end| end[3] = bits.take(alpha));
    }
    let mut low = [0; 6];
    if own == 1 {
        low[..count].iter_mut().for_each(|bit| *bit = bits.take(1));
    } else if shared == 1 {
        let pair = [bits.take(1), bits.take(1)];
        low = [pair[0], pair[0], pair[1], pair[1], 0, 0];
    }
    let more = own | shared;
    for (end, low) in ends[..count].iter_mut().zip(low) {
        for (part, value) in end.iter_mut().enumerate() {
            let size = if part == 3 { alpha } else { colour };
            if size == 0 {
                *value = 255;
                continue;
            }
            let (v, size) = ((*value << more) | (low * more), size + more);
            *value = (v << (8 - size) | v >> (2 * size - 8)) & 255;
        }
    }
    let group = |i: usize| match groups {
        1 => 0,
        2 => usize::from(TWO[choice] >> i & 1),
        _ => (THREE[choice] >> (2 * i) & 3) as usize,
    };
    let anchor = |i: usize| {
        i == 0
            || groups == 2 && i == usize::from(ANCHOR_TWO[choice])
            || groups == 3 && ANCHOR_THREE.iter().any(|a| i == usize::from(a[choice]))
    };
    let mut indices = [[0; 2]; 16];
    for (i, index) in indices.iter_mut().enumerate() {
        index[0] = bits.take(first - u32::from(anchor(i)));
    }
    if second > 0 {
        for (i, index) in indices.iter_mut().enumerate() {
            index[1] = bits.take(second - u32::from(i == 0));
        }
    }
    for (i, p) in out.iter_mut().enumerate() {
        let (a, b) = (ends[2 * group(i)], ends[2 * group(i) + 1]);
        let mut weights = [weight(first, indices[i][0]); 2];
        if second > 0 {
            weights[1] = weight(second, indices[i][1]);
        }
        if swap {
            weights.swap(0, 1);
        }
        for (part, to) in p.iter_mut().enumerate() {
            let w = weights[usize::from(part == 3)];
            *to = ((a[part] * (64 - w) + b[part] * w + 32) >> 6) as u8;
        }
        if turn > 0 {
            p.swap(turn as usize - 1, 3);
        }
    }
}

/// BC6H: colours of 16 bits a part, brighter than white. Each mode writes the bits of its ends in an
/// order of its own: part (red, green or blue), which of the four ends, its lowest bit, how many.
fn bright(block: &[u8], signed: bool, out: &mut [[u8; 4]; 16]) {
    /// Bits of an end, bits of the differences, and the order
    type Mode = (u32, [u32; 3], &'static str);
    // `r0:0+10` stands for ten bits of red of the first end, from bit 0 up; `-` counts down.
    const MODES: [(u32, Mode); 14] = [
        (
            0,
            (
                10,
                [5, 5, 5],
                "g2:4 b2:4 b3:4 r0:0+10 g0:0+10 b0:0+10 r1:0+5 g3:4 g2:0+4 g1:0+5 b3:0 g3:0+4 b1:0+5 b3:1 b2:0+4 r2:0+5 b3:2 r3:0+5 b3:3",
            ),
        ),
        (
            1,
            (
                7,
                [6, 6, 6],
                "g2:5 g3:4 g3:5 r0:0+7 b3:0 b3:1 b2:4 g0:0+7 b2:5 b3:2 g2:4 b0:0+7 b3:3 b3:5 b3:4 r1:0+6 g2:0+4 g1:0+6 g3:0+4 b1:0+6 b2:0+4 r2:0+6 r3:0+6",
            ),
        ),
        (
            2,
            (
                11,
                [5, 4, 4],
                "r0:0+10 g0:0+10 b0:0+10 r1:0+5 r0:10 g2:0+4 g1:0+4 g0:10 b3:0 g3:0+4 b1:0+4 b0:10 b3:1 b2:0+4 r2:0+5 b3:2 r3:0+5 b3:3",
            ),
        ),
        (
            6,
            (
                11,
                [4, 5, 4],
                "r0:0+10 g0:0+10 b0:0+10 r1:0+4 r0:10 g3:4 g2:0+4 g1:0+5 g0:10 g3:0+4 b1:0+4 b0:10 b3:1 b2:0+4 r2:0+4 b3:0 b3:2 r3:0+4 g2:4 b3:3",
            ),
        ),
        (
            10,
            (
                11,
                [4, 4, 5],
                "r0:0+10 g0:0+10 b0:0+10 r1:0+4 r0:10 b2:4 g2:0+4 g1:0+4 g0:10 b3:0 g3:0+4 b1:0+5 b0:10 b2:0+4 r2:0+4 b3:1 b3:2 r3:0+4 b3:4 b3:3",
            ),
        ),
        (
            14,
            (
                9,
                [5, 5, 5],
                "r0:0+9 b2:4 g0:0+9 g2:4 b0:0+9 b3:4 r1:0+5 g3:4 g2:0+4 g1:0+5 b3:0 g3:0+4 b1:0+5 b3:1 b2:0+4 r2:0+5 b3:2 r3:0+5 b3:3",
            ),
        ),
        (
            18,
            (
                8,
                [6, 5, 5],
                "r0:0+8 g3:4 b2:4 g0:0+8 b3:2 g2:4 b0:0+8 b3:3 b3:4 r1:0+6 g2:0+4 g1:0+5 b3:0 g3:0+4 b1:0+5 b3:1 b2:0+4 r2:0+6 r3:0+6",
            ),
        ),
        (
            22,
            (
                8,
                [5, 6, 5],
                "r0:0+8 b3:0 b2:4 g0:0+8 g2:5 g2:4 b0:0+8 g3:5 b3:4 r1:0+5 g3:4 g2:0+4 g1:0+6 g3:0+4 b1:0+5 b3:1 b2:0+4 r2:0+5 b3:2 r3:0+5 b3:3",
            ),
        ),
        (
            26,
            (
                8,
                [5, 5, 6],
                "r0:0+8 b3:1 b2:4 g0:0+8 b2:5 g2:4 b0:0+8 b3:5 b3:4 r1:0+5 g3:4 g2:0+4 g1:0+5 b3:0 g3:0+4 b1:0+6 b2:0+4 r2:0+5 b3:2 r3:0+5 b3:3",
            ),
        ),
        (
            30,
            (
                6,
                [6, 6, 6],
                "r0:0+6 g3:4 b3:0 b3:1 b2:4 g0:0+6 g2:5 b2:5 b3:2 g2:4 b0:0+6 g3:5 b3:3 b3:5 b3:4 r1:0+6 g2:0+4 g1:0+6 g3:0+4 b1:0+6 b2:0+4 r2:0+6 r3:0+6",
            ),
        ),
        (
            3,
            (
                10,
                [10, 10, 10],
                "r0:0+10 g0:0+10 b0:0+10 r1:0+10 g1:0+10 b1:0+10",
            ),
        ),
        (
            7,
            (
                11,
                [9, 9, 9],
                "r0:0+10 g0:0+10 b0:0+10 r1:0+9 r0:10 g1:0+9 g0:10 b1:0+9 b0:10",
            ),
        ),
        (
            11,
            (
                12,
                [8, 8, 8],
                "r0:0+10 g0:0+10 b0:0+10 r1:0+8 r0:11-2 g1:0+8 g0:11-2 b1:0+8 b0:11-2",
            ),
        ),
        (
            15,
            (
                16,
                [4, 4, 4],
                "r0:0+10 g0:0+10 b0:0+10 r1:0+4 r0:15-6 g1:0+4 g0:15-6 b1:0+4 b0:15-6",
            ),
        ),
    ];
    let mut bits = Bits::new(block);
    let mut mode = bits.take(2);
    if mode > 1 {
        mode |= bits.take(3) << 2;
    }
    let Some(&(_, (size, steps, order))) = MODES.iter().find(|(number, _)| *number == mode) else {
        *out = [[0, 0, 0, 255]; 16];
        return;
    };
    let mut ends = [[0i32; 3]; 4];
    for word in order.split(' ') {
        let word = word.as_bytes();
        let part = match word[0] {
            b'r' => 0,
            b'g' => 1,
            _ => 2,
        };
        let end = usize::from(word[1] - b'0');
        let digits = |from: &[u8]| from.iter().fold(0, |v, d| v * 10 + u32::from(d - b'0'));
        let sign = word.iter().position(|b| matches!(b, b'+' | b'-'));
        let low = digits(&word[3..sign.unwrap_or(word.len())]);
        let count = sign.map_or(1, |at| digits(&word[at + 1..]));
        for i in 0..count {
            let to = if sign.is_some_and(|at| word[at] == b'-') {
                low - i
            } else {
                low + i
            };
            ends[end][part] |= (bits.take(1) << to) as i32;
        }
    }
    let single = matches!(mode, 3 | 7 | 11 | 15);
    let choice = if single { 0 } else { bits.take(5) as usize };
    let extend = |v: i32, n: u32| v << (32 - n) >> (32 - n);
    let count = if single { 2 } else { 4 };
    let whole = mode == 3 || mode == 30;
    for part in 0..3 {
        if signed {
            ends[0][part] = extend(ends[0][part], size);
        }
        for end in 1..count {
            if signed || !whole {
                ends[end][part] = extend(ends[end][part], steps[part]);
            }
            if !whole {
                ends[end][part] = (ends[end][part] + ends[0][part]) & ((1 << size) - 1);
                if signed {
                    ends[end][part] = extend(ends[end][part], size);
                }
            }
        }
    }
    let full = |v: i32| -> i32 {
        if signed {
            let (size, top) = (size - 1, v.abs());
            let top = if size >= 15 || top == 0 {
                top
            } else if top >= (1 << size) - 1 {
                0x7fff
            } else {
                ((top << 15) + 0x4000) >> size
            };
            top * v.signum()
        } else if size >= 15 || v == 0 {
            v
        } else if v == (1 << size) - 1 {
            0xffff
        } else {
            ((v << 15) + 0x4000) >> (size - 1)
        }
    };
    let ends = ends.map(|end| end.map(full));
    let length = if single { 4 } else { 3 };
    for (i, p) in out.iter_mut().enumerate() {
        let anchor = i == 0 || !single && i == usize::from(ANCHOR_TWO[choice]);
        let w = weight(length, bits.take(length - u32::from(anchor))) as i32;
        let group = if single {
            0
        } else {
            usize::from(TWO[choice] >> i & 1)
        };
        for (part, to) in p[..3].iter_mut().enumerate() {
            let v = (ends[2 * group][part] * (64 - w) + ends[2 * group + 1][part] * w + 32) >> 6;
            let v = if signed {
                if v < 0 { 0 } else { (v * 31) >> 5 }
            } else {
                (v * 31) >> 6
            };
            *to = shown(super::tiff::half(v as u16));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One block of every mode, and a sum of the pixels that another decoder (bcdec_rs 0.2.1) makes of
    /// it. The two agree on 400,000 blocks of random bits for each of the seven ways.
    const BLOCKS: [(u8, u128, u32); 40] = [
        (5, 0x64f0eeb9026e6076dc1b77ae0bf34dad, 0xb6c511e1),
        (5, 0x305f050c368dcc747b07ce91e5906136, 0xd3960e98),
        (5, 0x97101dce4e7bfb792ceb16e0a1c54aec, 0x91573c76),
        (5, 0xd9aa792e1af470ea9ad2e144d6e8f2c8, 0xd8512611),
        (5, 0x8f8ea9d349428d8eddaa4e85b0d6e290, 0xd7ddfb9f),
        (5, 0x2ead854756d71f0308f474ffb8e8ab20, 0x391719fb),
        (5, 0x0e1fc49bd63b809e55bc79f8ada711c0, 0x2be88746),
        (5, 0xc5765079fc5d43ffb92199e83f5a1080, 0x590f8cb4),
        (6, 0xa32edabf5585bd75353cfc387dfae6b8, 0xa0a2c5f3),
        (6, 0x92fb2dcfc8ae9a19fc5639b16b714b4d, 0xbcb2db75),
        (6, 0xbcbb9b7e9a319aef544b0ec76d006162, 0x673697b9),
        (6, 0x80ae2120826571de0f1a50d59c0aa206, 0xa411ac10),
        (6, 0x0d0981e8c1fa7be40e1ecd02ed7c0caa, 0xdd465190),
        (6, 0x6d0844c269e7693fdc86b3d3cdbdf60e, 0x94db7c00),
        (6, 0x5b928e2c987d857d3681da7f69930832, 0x1dffdd46),
        (6, 0xccb870213498f7f56c716e1e6ced8136, 0x6188b170),
        (6, 0xb0ba91e47f6200ec9f07b27a78869b5a, 0x01c74641),
        (6, 0x35f305b0c0fc9252c72b4c36d0db7ffe, 0x4bf73edb),
        (6, 0x8e39b81de71b7d097ac78fb373ffbfe3, 0xb12b008b),
        (6, 0xbfcbffff0cbcbf2059a69ba126cd29a7, 0x0e09c066),
        (6, 0x572a15ed48b3fdc22d1ce28856d20e4b, 0xf9534c00),
        (6, 0x17a8ec88e0da0bac32b911499417aaaf, 0xefb0c340),
        (7, 0xbc3a5b419a43afd20cc88eab2f9ad4b8, 0x7ba17e00),
        (7, 0xe71a7567edb8c6756f0f3414c47c9c0d, 0xac28b837),
        (7, 0xe375837da840d9ec63674cf841ee8aa2, 0x824ea164),
        (7, 0x4efa582ee029dfd9578eb22e1ea5a346, 0x3fc7385d),
        (7, 0x2e3a4ef3496f4112f3b363e938295a2a, 0x73dd0bf0),
        (7, 0x46217f104eb30026b809d78e2a2f9b0e, 0xcac4cdd7),
        (7, 0x4a3ae29b2af0cb798947b5fefda6afb2, 0x8ac83c80),
        (7, 0xed0a00eb302b52c6bfd0273b10a6d4b6, 0xbe806ef5),
        (7, 0x5bec25a986aa6fc83c0a45ad6d0175fa, 0x73dd0bf0),
        (7, 0x459ae6d82ef0bb45904bc2dda0ebc91e, 0x5dd36b5f),
        (7, 0x7110b72632258de5d8f30b16630d2b63, 0x9c4d3a00),
        (7, 0xb3afb674d263f401543b14bc79e21fa7, 0x64a6dbe0),
        (7, 0x65950d0578f009ce992a5514fae813ab, 0x9c4d3a00),
        (7, 0xf58b6a5f9c786da95703572bfb805a4f, 0xa411ac10),
        (0, 0x50eabc7287dc4e1ca837793e9e8ad732, 0x1a955460),
        (0, 0x4899ff11c2f796634dca1d57ff03f180, 0x37be9977),
        (3, 0xcb74ca30b3d6894c16166c76ad45818f, 0xcafe5eec),
        (3, 0x28a1e2393381ed30217355871886f75e, 0x6f117223),
    ];

    #[test]
    fn every_mode_of_a_packed_block_gives_its_pixels() {
        for (kind, block, sum) in BLOCKS {
            let block = block.to_le_bytes();
            let (way, size) = match kind {
                0 => (Way::Colour, 8),
                3 => (Way::One(false), 8),
                5 => (Way::Seven, 16),
                kind => (Way::Bright(kind == 7), 16),
            };
            let pixels = open(way, &block[..size]);
            let add = |sum: u32, v: &u8| sum.wrapping_mul(31).wrapping_add(u32::from(*v));
            assert_eq!(
                pixels.as_flattened().iter().fold(0, add),
                sum,
                "{kind} {block:02x?}"
            );
        }
    }
}
