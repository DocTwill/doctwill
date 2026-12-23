//! Single pixels of a JPEG picture.
//!
//! A look at what lies behind the letters of a page asks for some hundred pixels of a picture that has
//! millions. Its stream must be read to the end, as nothing in it tells where a block of pixels begins.
//! But the values of a pixel are worked out of the cosines of its block (ITU-T T.81, A.3.3) only where it
//! is asked for, and so is its colour.
//!
//! Only sound pictures with one pass over their blocks are read. All others are left to the decoders that
//! make whole pictures.
use smallvec::SmallVec;
use std::f32::consts::{FRAC_1_SQRT_2, PI};

/// The places of the cosines of a block in the order of the stream (T.81, figure 5): row and column.
#[rustfmt::skip]
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5,
    12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
/// How many bits of a code are looked up at once.
const QUICK: u32 = 9;

pub(crate) struct JpegPoints {
    size: [usize; 2],
    parts: SmallVec<[Part; 4]>,
    /// The most samples that a part has for each step of the grid, from side to side and from top to bottom.
    most: [usize; 2],
    /// Where the values of each block begin. The first one, a mean of nothing, stands for blocks at the edge
    /// that the stream leaves out.
    blocks: Vec<u32>,
    values: Vec<Value>,
    /// What each cosine adds to each of eight samples.
    cosines: [[f32; 8]; 8],
    mix: Mix,
}

/// One of the colours that a picture is made of.
struct Part {
    name: u8,
    steps: [usize; 2],
    /// The place of its first block, and how many blocks lie side by side and one below the other.
    first: usize,
    grid: [usize; 2],
    table: usize,
    /// What the values are multiplied by, once they are read.
    scale: Option<[i32; 64]>,
}

/// The first value of a block is its mean, with the number of the values that follow. The others have their
/// place in the order of the stream.
#[derive(Clone, Copy)]
struct Value {
    place: u8,
    value: i16,
}

/// What the parts are.
#[derive(Clone, Copy, PartialEq)]
enum Mix {
    Gray,
    Rgb,
    /// Light and two differences of colour.
    Light,
    Inks,
    /// The same for the first three of four inks.
    LightInks,
}

impl JpegPoints {
    /// The pixels of a picture of this size, which takes no more than `room` bytes. `inks` says that the
    /// document takes its samples for four inks.
    pub fn read(data: &[u8], size: (u32, u32), inks: bool, room: usize) -> Option<Self> {
        let mut reader = Reader {
            data: data.strip_prefix(b"\xff\xd8")?,
            ..Reader::default()
        };
        let mut found = None;
        while found.as_ref().is_none_or(|found: &Self| !found.is_whole()) {
            let (marker, part) = reader.segment()?;
            match marker {
                0xc0 | 0xc1 => {
                    let new = Self::frame(part, size, room / 8)?;
                    if found.replace(new).is_some() {
                        return None;
                    }
                }
                0xc4 => reader.codes(part)?,
                0xdb => reader.scales(part)?,
                0xdd => reader.every = usize::from(number(part)?),
                0xda => reader.scan(part, found.as_mut()?, room / 4)?,
                0xee if part.starts_with(b"Adobe") => reader.adobe = Some(*part.get(11)?),
                // Another process, an end that comes too early or a height that is told later.
                0xc2..=0xcf | 0xd0..=0xd9 | 0xdc => return None,
                _ => {}
            }
        }
        let mut found = found?;
        found.mix = match (found.parts.len(), reader.adobe) {
            (1, _) => Mix::Gray,
            (3, Some(0)) => Mix::Rgb,
            (3, None | Some(1 | 2)) => Mix::Light,
            (4, None | Some(0)) => Mix::Inks,
            (4, Some(2)) => Mix::LightInks,
            _ => return None,
        };
        (inks == (found.parts.len() == 4)).then_some(found)
    }

    /// An empty picture, as the head of a frame describes it. It has `most` blocks at most.
    fn frame(head: &[u8], size: (u32, u32), most: usize) -> Option<Self> {
        let (&[8, h0, h1, w0, w1, count], parts) = head.split_first_chunk()? else {
            return None;
        };
        let wide = u16::from_be_bytes([w0, w1]);
        let high = u16::from_be_bytes([h0, h1]);
        if (u32::from(wide), u32::from(high)) != size || wide == 0 || high == 0 {
            return None;
        }
        let size = [usize::from(wide), usize::from(high)];
        let (parts, []) = parts.as_chunks::<3>() else {
            return None;
        };
        if parts.len() != usize::from(count) || !matches!(count, 1 | 3 | 4) {
            return None;
        }
        let steps = |part: &[u8; 3]| [usize::from(part[1] >> 4), usize::from(part[1] & 15)];
        // A picture in one colour has one step, whatever it says.
        let steps = |part: &[u8; 3]| if count == 1 { [1, 1] } else { steps(part) };
        let first = steps(&parts[0]);
        let mut blocks = 0;
        let mut all = SmallVec::new();
        for part in parts {
            let steps = steps(part);
            let usual = |i: usize| steps[i] == first[i] || 2 * steps[i] == first[i];
            if steps.contains(&0) || !usual(0) || !usual(1) || part[2] > 3 {
                return None;
            }
            let grid = [0, 1].map(|i| size[i].div_ceil(8 * first[i]) * steps[i]);
            all.push(Part {
                name: part[0],
                steps,
                first: blocks,
                grid,
                table: usize::from(part[2]),
                scale: None,
            });
            blocks += grid[0] * grid[1];
        }
        let angle = |sample: usize, cosine: usize| ((2 * sample + 1) * cosine) as f32 * PI / 16.0;
        let share = |cosine: usize| if cosine == 0 { FRAC_1_SQRT_2 } else { 1.0 } / 2.0;
        let cosines = std::array::from_fn(|sample| {
            std::array::from_fn(|cosine| share(cosine) * angle(sample, cosine).cos())
        });
        (blocks <= most).then(|| Self {
            size,
            parts: all,
            most: first,
            blocks: vec![0; blocks],
            values: vec![Value { place: 0, value: 0 }],
            cosines,
            mix: Mix::Gray,
        })
    }

    fn is_whole(&self) -> bool {
        self.parts.iter().all(|part| part.scale.is_some())
    }

    /// Whether the samples are four inks.
    pub fn has_inks(&self) -> bool {
        matches!(self.mix, Mix::Inks | Mix::LightInks)
    }

    /// What it takes in memory.
    pub fn bytes(&self) -> usize {
        4 * (self.blocks.len() + self.values.capacity())
    }

    /// A sample of a part.
    fn sample(&self, part: &Part, x: usize, y: usize) -> i32 {
        let scale = part.scale.as_ref().unwrap_or(&[0; 64]);
        let first = self.blocks[part.first + y / 8 * part.grid[0] + x / 8] as usize;
        let Value { place: more, value } = self.values[first];
        let mean = i32::from(value) * scale[0];
        if more == 0 {
            return (((mean + 4) >> 3) + 128).clamp(0, 255);
        }
        let (across, down) = (&self.cosines[x % 8], &self.cosines[y % 8]);
        let mut sum = mean as f32 / 8.0;
        for Value { place, value } in &self.values[first + 1..][..usize::from(more)] {
            let place = usize::from(*place);
            let own = (i32::from(*value) * scale[place]) as f32;
            let at = usize::from(ZIGZAG[place]);
            sum += own * across[at % 8] * down[at / 8];
        }
        (sum + 128.5).floor().clamp(0.0, 255.0) as i32
    }

    /// A part at a pixel. Between two samples the nearer one counts three times.
    fn part(&self, part: &Part, x: usize, y: usize) -> i32 {
        let near = |i: usize, at: usize| {
            if part.steps[i] == self.most[i] {
                return (at, at);
            }
            // The decoder for inks stops at the last sample of the picture, the other one goes on into what
            // fills up the last block.
            let last = match self.has_inks() {
                true => (self.size[i] - 1) / 2,
                false => 8 * part.grid[i] - 1,
            };
            let near = at / 2;
            let far = [near.saturating_sub(1), (near + 1).min(last)];
            (near, far[at % 2])
        };
        let between = |near: i32, far: i32| (3 * near + far + 2) >> 2;
        let ((x, beside), (y, below)) = (near(0, x), near(1, y));
        let column = |x: usize| match self.sample(part, x, y) {
            near if below == y => near,
            near => between(near, self.sample(part, x, below)),
        };
        match column(x) {
            near if beside == x => near,
            near => between(near, column(beside)),
        }
    }

    /// The samples of a pixel: red, green and blue, or four inks.
    pub fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let [wide, high] = self.size;
        let (x, y) = ((x as usize).min(wide - 1), (y as usize).min(high - 1));
        let mut own = [0; 4];
        for (own, part) in own.iter_mut().zip(&self.parts) {
            *own = self.part(part, x, y);
        }
        let [a, b, c, d] = own;
        let light = || {
            // ITU-R BT.601.
            let (light, blue, red) = (a as f32, (b - 128) as f32, (c - 128) as f32);
            [
                light + 1.402 * red,
                light - 0.344_136 * blue - 0.714_136 * red,
                light + 1.772 * blue,
            ]
            .map(|part| (part + 0.5).floor().clamp(0.0, 255.0) as i32)
        };
        let all = match self.mix {
            Mix::Gray => [a, a, a, 0],
            Mix::Rgb | Mix::Inks => own,
            Mix::Light => {
                let [red, green, blue] = light();
                [red, green, blue, 0]
            }
            Mix::LightInks => {
                let [red, green, blue] = light();
                [255 - red, 255 - green, 255 - blue, d]
            }
        };
        all.map(|sample| sample as u8)
    }
}

fn number(bytes: &[u8]) -> Option<u16> {
    bytes.first_chunk().copied().map(u16::from_be_bytes)
}

/// The codes of a table (T.81, annex C).
struct Codes {
    /// What the next bits begin with: the length of a code and what it says. No length if it is longer.
    quick: Box<[(u8, u8); 1 << QUICK]>,
    /// For each length the first code behind those of this length, in 16 bits, and what leads from a
    /// code to its place.
    ends: [u32; 17],
    places: [i32; 17],
    says: Vec<u8>,
}

impl Codes {
    fn new(counts: &[u8; 16], says: &[u8]) -> Option<Self> {
        let mut codes = Self {
            quick: Box::new([(0, 0); 1 << QUICK]),
            ends: [0; 17],
            places: [0; 17],
            says: says.to_vec(),
        };
        let (mut code, mut place) = (0_u32, 0_usize);
        for (length, count) in (1_u32..).zip(counts.map(usize::from)) {
            codes.places[length as usize] = place as i32 - code as i32;
            for &says in says.get(place..place + count)? {
                if length <= QUICK {
                    let free = QUICK - length;
                    let from = (code << free) as usize;
                    let quick = codes.quick.get_mut(from..from + (1 << free))?;
                    quick.fill((length as u8, says));
                }
                code += 1;
            }
            place += count;
            if code > 1 << length {
                return None;
            }
            codes.ends[length as usize] = code << (16 - length);
            code <<= 1;
        }
        Some(codes)
    }
}

/// What the head of a picture says.
#[derive(Default)]
struct Reader<'a> {
    data: &'a [u8],
    /// The tables for the means and for the other values.
    codes: [[Option<Codes>; 4]; 2],
    scales: [Option<[i32; 64]>; 4],
    /// After so many steps the reading begins anew.
    every: usize,
    /// What Adobe's programs say about the colours.
    adobe: Option<u8>,
}

impl<'a> Reader<'a> {
    /// The next marker, and what belongs to it.
    fn segment(&mut self) -> Option<(u8, &'a [u8])> {
        let at = memchr::memchr(0xff, self.data)?;
        let rest = &self.data[at..];
        let at = rest.iter().position(|byte| *byte != 0xff)?;
        let (&marker, rest) = rest[at..].split_first()?;
        if matches!(marker, 0 | 0x01 | 0xd0..=0xd8) {
            // Bytes that belong to nothing.
            self.data = rest;
            return Some((1, &[]));
        }
        let (part, rest) = rest.split_at_checked(usize::from(number(rest)?))?;
        self.data = rest;
        Some((marker, part.get(2..)?))
    }

    fn codes(&mut self, mut part: &[u8]) -> Option<()> {
        while let Some(([kind, counts @ ..], rest)) = part.split_first_chunk::<17>() {
            let counts: &[u8; 16] = counts;
            let all = counts.iter().map(|count| usize::from(*count)).sum();
            let (says, rest) = rest.split_at_checked(all)?;
            let kinds = self.codes.get_mut(usize::from(kind >> 4))?;
            *kinds.get_mut(usize::from(kind & 15))? = Some(Codes::new(counts, says)?);
            part = rest;
        }
        part.is_empty().then_some(())
    }

    fn scales(&mut self, mut part: &[u8]) -> Option<()> {
        while let Some((kind, rest)) = part.split_first() {
            let size = 1 + usize::from(kind >> 4 != 0);
            let (scale, rest) = rest.split_at_checked(64 * size)?;
            let mut own = [0; 64];
            for (own, bytes) in own.iter_mut().zip(scale.chunks_exact(size)) {
                *own = bytes
                    .iter()
                    .fold(0, |sum, byte| sum << 8 | i32::from(*byte));
            }
            *self.scales.get_mut(usize::from(kind & 15))? = Some(own);
            part = rest;
        }
        Some(())
    }

    /// The blocks of one or more parts. There may be `most` values.
    fn scan(&mut self, head: &[u8], found: &mut JpegPoints, most: usize) -> Option<()> {
        let (count, rest) = head.split_first()?;
        let (names, [0, 63, 0]) = rest.split_at_checked(2 * usize::from(*count))? else {
            return None;
        };
        let mut scanned: SmallVec<[(usize, [&Codes; 2], i32); 4]> = SmallVec::new();
        for [name, tables] in names.as_chunks::<2>().0 {
            let part = found.parts.iter().position(|part| part.name == *name)?;
            let own = &mut found.parts[part];
            let scale = self.scales[own.table]?;
            if own.scale.replace(scale).is_some() {
                return None;
            }
            let codes = |kind: usize, table: u8| self.codes[kind].get(usize::from(table))?.as_ref();
            let codes = [codes(0, tables >> 4)?, codes(1, tables & 15)?];
            scanned.push((part, codes, 0));
        }
        let size = |i: usize| match scanned[..] {
            // A part alone has only the blocks that it needs.
            [(part, ..)] => {
                let own = found.size[i] * found.parts[part].steps[i];
                own.div_ceil(found.most[i]).div_ceil(8)
            }
            _ => found.size[i].div_ceil(8 * found.most[i]),
        };
        let (wide, high) = (size(0), size(1));
        let alone = scanned.len() == 1;
        let mut bits = Bits {
            data: self.data,
            ..Bits::default()
        };
        let mut left = self.every;
        for (row, column) in (0..high).flat_map(|row| (0..wide).map(move |column| (row, column))) {
            if self.every > 0 {
                if left == 0 {
                    bits.restart()?;
                    scanned.iter_mut().for_each(|(.., mean)| *mean = 0);
                    left = self.every;
                }
                left -= 1;
            }
            for (part, codes, mean) in &mut scanned {
                let part = &found.parts[*part];
                let [across, down] = if alone { [1, 1] } else { part.steps };
                for (y, x) in (0..down).flat_map(|y| (0..across).map(move |x| (y, x))) {
                    let block = (row * down + y) * part.grid[0] + column * across + x;
                    found.blocks[part.first + block] = u32::try_from(found.values.len()).ok()?;
                    bits.block(*codes, mean, &mut found.values)?;
                }
            }
            // Nothing that follows would count if more was read than there is.
            if found.values.len() > most || bits.end().is_none() {
                return None;
            }
        }
        self.data = bits.end()?;
        Some(())
    }
}

/// The bits of a scan.
#[derive(Default)]
struct Bits<'a> {
    data: &'a [u8],
    /// Those that were taken out of the data, the next one highest, and how many they are.
    bits: u64,
    count: u32,
    /// How many of them were lent: what lies behind the last byte before a marker is read as nothing.
    lent: u32,
}

impl<'a> Bits<'a> {
    fn fill(&mut self) {
        while self.count <= 56 {
            let byte = match self.data {
                [0xff, 0, rest @ ..] => {
                    self.data = rest;
                    0xff
                }
                [] | [0xff, ..] => {
                    self.lent += 8;
                    0
                }
                [byte, rest @ ..] => {
                    self.data = rest;
                    *byte
                }
            };
            self.bits |= u64::from(byte) << (56 - self.count);
            self.count += 8;
        }
    }

    fn take(&mut self, count: u32) {
        self.bits <<= count;
        self.count -= count;
    }

    /// The data behind the last bit, unless more was read than there is.
    fn end(&self) -> Option<&'a [u8]> {
        (self.lent <= self.count).then_some(self.data)
    }

    /// Go on behind the next marker, which must follow at once.
    fn restart(&mut self) -> Option<()> {
        let rest = self.end()?.strip_prefix(b"\xff")?;
        let rest = &rest[rest.iter().position(|byte| *byte != 0xff)?..];
        let ([0xd0..=0xd7], data) = rest.split_first_chunk()? else {
            return None;
        };
        *self = Self {
            data,
            ..Self::default()
        };
        Some(())
    }

    /// What the next code says. The number behind it is there as well then.
    fn code(&mut self, codes: &Codes) -> Option<u8> {
        if self.count < 32 {
            self.fill();
        }
        let (length, says) = codes.quick[(self.bits >> (64 - QUICK)) as usize];
        if length > 0 {
            self.take(length.into());
            return Some(says);
        }
        let next = (self.bits >> 48) as u32;
        let length = (QUICK + 1..=16).find(|length| next < codes.ends[*length as usize])?;
        let place = (next >> (16 - length)) as i32 + codes.places[length as usize];
        self.take(length);
        codes.says.get(usize::try_from(place).ok()?).copied()
    }

    /// The next number of so many bits. The lower half of them stands for those below zero (T.81, F.2.2.1).
    fn number(&mut self, bits: u8) -> i32 {
        if bits == 0 {
            return 0;
        }
        let number = (self.bits >> (64 - bits)) as i32;
        self.take(bits.into());
        match number < 1 << (bits - 1) {
            true => number + 1 - (1 << bits),
            false => number,
        }
    }

    /// The next block. Its values go behind the others.
    fn block(&mut self, codes: [&Codes; 2], mean: &mut i32, values: &mut Vec<Value>) -> Option<()> {
        let first = values.len();
        let size = self.code(codes[0]).filter(|size| *size < 16)?;
        *mean += self.number(size);
        let value = i16::try_from(*mean).ok()?;
        values.push(Value { place: 0, value });
        let mut place = 1;
        while place < 64 {
            let says = self.code(codes[1])?;
            let (skipped, size) = (says >> 4, says & 15);
            if size == 0 {
                if skipped < 15 {
                    break;
                }
                place += 16;
                continue;
            }
            place += skipped;
            let value = self.number(size) as i16;
            if place > 63 {
                return None;
            }
            values.push(Value { place, value });
            place += 1;
        }
        values[first].place = (values.len() - first - 1) as u8;
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far the pixels lie from those of the decoders that make a whole picture, at most. None if the
    /// picture is left to them.
    fn compare(data: &[u8]) -> Option<i32> {
        let size @ (wide, _) = crate::decoders::jpeg_dimensions(data).ok()?;
        let read = |inks| JpegPoints::read(data, size, inks, 1 << 30);
        let points = read(false).or_else(|| read(true))?;
        let (whole, count) = match points.has_inks() {
            true => (crate::extractors::images::cmyk_jpeg_samples(data).ok()?, 4),
            false => (
                image::load_from_memory(data).ok()?.into_rgb8().into_raw(),
                3,
            ),
        };
        // Some twenty thousand of the pixels of a large picture.
        let step = whole.len() / count / 20_000 + 1;
        let mut most = 0;
        for (at, pixel) in (0..).zip(whole.chunks_exact(count)).step_by(step) {
            let own = points.at(at % wide, at / wide);
            let differ = |(own, whole): (&u8, &u8)| i32::from(own.abs_diff(*whole));
            let here = own.iter().zip(pixel).map(differ).fold(0, i32::max);
            most = most.max(here);
        }
        Some(most)
    }

    /// Bits of a stream, and numbers that follow each other as if by chance.
    struct Writer {
        data: Vec<u8>,
        bits: u64,
        count: u32,
        seed: u32,
    }

    impl Writer {
        fn segment(&mut self, marker: u8, part: &[u8]) {
            self.data.extend([0xff, marker]);
            self.data.extend((part.len() as u16 + 2).to_be_bytes());
            self.data.extend(part);
        }

        fn bits(&mut self, bits: u32, count: u32) {
            self.bits = self.bits << count | u64::from(bits & ((1 << count) - 1));
            self.count += count;
            while self.count >= 8 {
                self.count -= 8;
                let byte = (self.bits >> self.count) as u8;
                self.data.push(byte);
                if byte == 0xff {
                    self.data.push(0);
                }
            }
        }

        fn chance(&mut self, below: u32) -> u32 {
            self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (self.seed >> 16) % below
        }

        /// The size of a number behind what stands in the higher half of a code, and the number.
        fn number(&mut self, high: u8, number: i32, codes: &[(u32, u32)]) {
            let size = 32 - number.unsigned_abs().leading_zeros();
            let (code, length) = codes[usize::from(high) << 4 | size as usize];
            self.bits(code, length);
            let low = if number < 0 { number - 1 } else { number };
            self.bits(low as u32, size);
        }
    }

    /// The codes of a table in which the first ones have eight bits and all others twelve.
    fn table(says: &[u8]) -> (Vec<u8>, Vec<(u32, u32)>) {
        let short = says.len().min(100);
        let mut head = vec![0; 16];
        (head[7], head[11]) = (short as u8, (says.len() - short) as u8);
        head.extend(says);
        let mut codes = vec![(0, 0); 256];
        for (i, says) in says.iter().enumerate() {
            let short = short as u32;
            codes[usize::from(*says)] = match i as u32 {
                i if i < short => (i, 8),
                i => ((short << 4) + i - short, 12),
            };
        }
        (head, codes)
    }

    /// A picture whose parts have these steps. Its blocks are taken by chance. Each part has a scan of its
    /// own if they are `apart`.
    fn picture(steps: &[[u8; 2]], adobe: Option<u8>, every: u8, apart: bool) -> Vec<u8> {
        let (wide, high) = (59_usize, 38_usize);
        let mut out = Writer {
            data: vec![0xff, 0xd8],
            bits: 0,
            count: 0,
            seed: 7,
        };
        if let Some(adobe) = adobe {
            out.segment(
                0xee,
                &[b"Adobe\0\x64\0\0\0\0".as_slice(), &[adobe]].concat(),
            );
        }
        let scale: Vec<u8> = (0..64).map(|place| 3 + place / 4).collect();
        out.segment(0xdb, &[&[0], &scale[..]].concat());
        let count = steps.len() as u8;
        let mut head = vec![8, 0, high as u8, 0, wide as u8, count];
        for (name, [across, down]) in (1..).zip(steps) {
            head.extend([name, across << 4 | down, 0]);
        }
        out.segment(0xc0, &head);
        let (means, mean_codes) = table(&(0..12).collect::<Vec<u8>>());
        let all: Vec<u8> = (0..=255).filter(|says| says % 16 < 11).collect();
        let (others, codes) = table(&all[..162]);
        out.segment(0xc4, &[&[0], &means[..], &[0x10], &others[..]].concat());
        out.segment(0xdd, &[0, every]);
        let most = [0, 1].map(|i| steps.iter().map(|part| usize::from(part[i])).max().unwrap());
        // The same blocks, whatever their order in the stream.
        let mut blocks = Vec::new();
        for [across, down] in steps {
            let grid = wide.div_ceil(8 * most[0]) * usize::from(*across);
            let lines = high.div_ceil(8 * most[1]) * usize::from(*down);
            let mut own = Vec::new();
            for _ in 0..grid * lines {
                let mut values = [0; 64];
                values[0] = out.chance(401) as i32 - 200;
                for _ in 0..out.chance(7) {
                    values[out.chance(64) as usize] = out.chance(61) as i32 - 30;
                }
                own.push(values);
            }
            blocks.push((grid, own));
        }
        let scans: Vec<Vec<usize>> = match apart {
            true => (0..steps.len()).map(|part| vec![part]).collect(),
            false => vec![(0..steps.len()).collect()],
        };
        for scan in scans {
            let mut head = vec![scan.len() as u8];
            scan.iter()
                .for_each(|part| head.extend([*part as u8 + 1, 0]));
            head.extend([0, 63, 0]);
            out.segment(0xda, &head);
            let mut means = [0; 4];
            let alone = scan.len() == 1;
            let size = |i: usize, size: usize| match alone {
                true => (size * usize::from(steps[scan[0]][i]))
                    .div_ceil(most[i])
                    .div_ceil(8),
                false => size.div_ceil(8 * most[i]),
            };
            let (columns, rows) = (size(0, wide), size(1, high));
            for step in 0..columns * rows {
                if every > 0 && step > 0 && step % usize::from(every) == 0 {
                    out.bits(0xff, (8 - out.count) % 8);
                    let marker = 0xd0 + ((step / usize::from(every) - 1) % 8) as u8;
                    out.data.extend([0xff, marker]);
                    (out.bits, means) = (0, [0; 4]);
                }
                for &part in &scan {
                    let [across, down] = if alone { [1, 1] } else { steps[part] };
                    for (y, x) in (0..down).flat_map(|y| (0..across).map(move |x| (y, x))) {
                        let row = step / columns * usize::from(down) + usize::from(y);
                        let column = step % columns * usize::from(across) + usize::from(x);
                        let values = blocks[part].1[row * blocks[part].0 + column];
                        out.number(0, values[0] - means[part], &mean_codes);
                        means[part] = values[0];
                        let mut skipped = 0;
                        for value in &values[1..] {
                            if *value == 0 {
                                skipped += 1;
                                continue;
                            }
                            while skipped > 9 {
                                // Sixteen of them have a code of their own that this table lacks.
                                out.number(9, 1, &codes);
                                skipped -= 10;
                            }
                            out.number(skipped, *value, &codes);
                            skipped = 0;
                        }
                        if skipped > 0 {
                            out.number(0, 0, &codes);
                        }
                    }
                }
            }
            out.bits(0xff, (8 - out.count) % 8);
            out.bits = 0;
        }
        out.data.extend([0xff, 0xd9]);
        out.data
    }

    #[test]
    fn pixels_are_those_of_whole_pictures() {
        let (one, two) = ([1, 1], [2, 2]);
        let kinds: [(&[[u8; 2]], _); 9] = [
            (&[one], None),
            (&[two], None),
            (&[one; 3], Some(0)),
            (&[one; 3], Some(1)),
            (&[two, one, one], None),
            (&[[2, 1], one, one], None),
            (&[[1, 2], one, one], Some(1)),
            (&[one; 4], Some(0)),
            (&[two, one, one, two], Some(2)),
        ];
        for (steps, adobe) in kinds {
            for every in [0, 1, 3] {
                let data = picture(steps, adobe, every, false);
                let most = compare(&data).expect("each of them can be read");
                assert!(most <= 4, "{steps:?} {adobe:?} {every}: {most}");
            }
        }
    }

    #[test]
    fn parts_may_have_scans_of_their_own() {
        for (steps, inks) in [(&[[2, 2], [1, 1], [1, 1]][..], false), (&[[1, 1]; 4], true)] {
            let read = |apart| {
                let data = picture(steps, None, 2, apart);
                JpegPoints::read(&data, (59, 38), inks, 1 << 20).unwrap()
            };
            let (one, more) = (read(false), read(true));
            for (x, y) in (0..38).flat_map(|y| (0..59).map(move |x| (x, y))) {
                assert_eq!(one.at(x, y), more.at(x, y), "{x} {y}");
            }
        }
    }

    #[test]
    fn others_are_left_to_the_decoders() {
        let whole = picture(&[[2, 2], [1, 1], [1, 1]], None, 0, false);
        let read = |data: &[u8], room| JpegPoints::read(data, (59, 38), false, room);
        assert!(read(&whole, 1 << 20).is_some());
        assert!(
            read(&whole, 1 << 10).is_none(),
            "more than there is room for"
        );
        assert!(JpegPoints::read(&whole, (38, 59), false, 1 << 20).is_none());
        assert!(JpegPoints::read(&whole, (59, 38), true, 1 << 20).is_none());
        for cut in 0..whole.len() - 3 {
            assert!(read(&whole[..cut], 1 << 20).is_none(), "cut at {cut}");
        }
        // No byte that is wrong leads to a fault.
        for at in 0..whole.len() {
            for wrong in [0, 1, 0x7f, 0xff] {
                let mut data = whole.clone();
                data[at] = wrong;
                if let Some(points) = read(&data, 1 << 20) {
                    points.at(58, 37);
                }
            }
        }
    }
}
