//! JPEG files that the usual decoder refuses: arithmetic coding, more than 8 bits a sample and the
//! lossless process of ITU-T T.81. Scanners, X-ray devices and old archives write them.
//! [`super::jpeg_ls`] reads the files of T.87, which share the markers.
use super::{be16, check, jpeg_ls};
use doctwill_core::{Error, Limits, Result, invalid};
use image::DynamicImage;

/// The samples of a picture before anything is done to its colours.
pub(super) struct Samples {
    pub width: u32,
    pub height: u32,
    pub channels: usize,
    /// The largest value that a sample can have.
    pub top: u32,
    pub data: Vec<u16>,
    pub colours: Colours,
    /// Whether the data ended before the picture did.
    pub short: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Colours {
    Plain,
    Ycc,
    /// Four inks, as they are or turned over as Adobe writes them.
    Inks,
    TurnedInks,
    /// Inks whose first three are kept as luminance and colour difference.
    YccInks,
    /// Red, green, blue and how much of the pixel they cover
    Covered,
}

impl Samples {
    pub fn picture(self) -> Result<DynamicImage> {
        let top = self.top.max(1);
        let byte = |v: u16| ((u32::from(v).min(top) * 255 + top / 2) / top) as u8;
        let (w, h) = (self.width, self.height);
        if self.channels == 1 {
            let grey = self.data.into_iter().map(byte).collect();
            return image::GrayImage::from_raw(w, h, grey)
                .map(DynamicImage::ImageLuma8)
                .ok_or_else(|| invalid("wrong JPEG size"));
        }
        if self.colours == Colours::Covered {
            let data = self.data.into_iter().map(byte).collect();
            return image::RgbaImage::from_raw(w, h, data)
                .map(DynamicImage::ImageRgba8)
                .ok_or_else(|| invalid("wrong JPEG size"));
        }
        let mut out = Vec::with_capacity(w as usize * h as usize * 3);
        for p in self.data.chunks_exact(self.channels) {
            let p: [f32; 4] = [0, 1, 2, 3].map(|i| f32::from(p.get(i).map_or(0, |&v| byte(v))));
            let rgb = match self.colours {
                Colours::Ycc | Colours::YccInks => upright(p),
                _ => [p[0], p[1], p[2]],
            };
            let ink = match self.colours {
                Colours::Inks => Some((rgb.map(|v| 255. - v), 255. - p[3])),
                // Adobe keeps the inks turned over, so that the values are those of light.
                Colours::TurnedInks => Some((rgb, p[3])),
                Colours::YccInks => Some((rgb.map(|v| 255. - v), p[3])),
                _ => None,
            };
            let rgb = ink.map_or(rgb, |(light, black)| light.map(|v| v * black / 255.));
            out.extend(rgb.map(|v| v.round() as u8));
        }
        image::RgbImage::from_raw(w, h, out)
            .map(DynamicImage::ImageRgb8)
            .ok_or_else(|| invalid("wrong JPEG size"))
    }
}

/// ITU-T T.871: from luminance and colour difference to red, green and blue.
fn upright([y, cb, cr, _]: [f32; 4]) -> [f32; 3] {
    let (cb, cr) = (cb - 128., cr - 128.);
    [
        y + 1.402 * cr,
        y - 0.344_136 * cb - 0.714_136 * cr,
        y + 1.772 * cb,
    ]
    .map(|v| v.clamp(0., 255.))
}

/// The kind of frame that the first frame header names, and its bits a sample.
fn kind(bytes: &[u8]) -> Option<(u8, u8)> {
    let mut at = 2;
    for _ in 0..65536 {
        at += memchr::memchr(255, bytes.get(at..)?)?;
        while bytes.get(at) == Some(&255) {
            at += 1;
        }
        let marker = *bytes.get(at)?;
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf | 0xf7) {
            return Some((marker, *bytes.get(at + 3)?));
        }
        if matches!(marker, 0xd9 | 0xda) {
            return None;
        }
        at += 1 + usize::from(be16(bytes, at + 1).ok()?);
    }
    None
}

/// Whether this file needs the readers of this module.
pub(super) fn rare(bytes: &[u8]) -> bool {
    kind(bytes).is_some_and(|(kind, bits)| !matches!(kind, 0xc0..=0xc2) || bits != 8)
}

pub(super) fn samples(bytes: &[u8], limits: &Limits) -> Result<Samples> {
    let kind = kind(bytes).ok_or_else(|| invalid("no frame header"))?.0;
    match kind {
        0xf7 => jpeg_ls::samples(bytes, limits),
        0xc0..=0xc3 | 0xc9 | 0xca => {
            let (w, h) = doctwill_pdf::decoders::jpeg_dimensions(bytes).map_err(invalid)?;
            check(limits, w, h)?;
            Reader::default().read(bytes)
        }
        _ => Err(Error::Unsupported(format!(
            "a JPEG picture of the {} kind",
            if kind == 0xcb {
                "lossless arithmetic"
            } else {
                "hierarchical"
            }
        ))),
    }
}

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// One component of the frame.
#[derive(Default)]
struct Part {
    id: u8,
    across: usize,
    down: usize,
    quantizer: usize,
    /// Blocks, or samples of the lossless process, in the grid that whole units fill.
    wide: usize,
    high: usize,
    /// Those that the picture itself needs. A scan of one component holds no others.
    needed: (usize, usize),
    blocks: Vec<[i16; 64]>,
    plane: Vec<u16>,
}

/// What a scan header says.
struct Scan {
    /// Index of the component, its DC table and its AC table.
    parts: Vec<(usize, usize, usize)>,
    start: usize,
    end: usize,
    high: u32,
    low: u32,
}

#[derive(Default)]
struct Reader {
    kind: u8,
    bits: u32,
    width: usize,
    height: usize,
    most: (usize, usize),
    parts: Vec<Part>,
    quantizers: [Option<[u16; 64]>; 4],
    dc: [Option<Huffman>; 4],
    ac: [Option<Huffman>; 4],
    /// The bounds that arithmetic coding sorts differences by, and its first high coefficient.
    dc_bounds: [(u32, u32); 4],
    ac_bound: [usize; 4],
    interval: usize,
    adobe: Option<u8>,
    jfif: bool,
    /// Whether ffmpeg wrote the file. It says nothing else about the colours of lossless files.
    lavc: bool,
    short: bool,
    /// Whether an arithmetic decoder asked for more than it got. By itself that is no fault: the
    /// zero bytes at the end of a piece may be left out.
    hungry: bool,
    shift: u32,
}

impl Reader {
    fn read(mut self, bytes: &[u8]) -> Result<Samples> {
        self.dc_bounds = [(0, 1); 4];
        self.ac_bound = [5; 4];
        let mut at = 2;
        let mut scans = 0;
        loop {
            let next = bytes.get(at..).and_then(|rest| memchr::memchr(255, rest));
            at = next.map_or(bytes.len(), |skip| at + skip);
            while bytes.get(at) == Some(&255) {
                at += 1;
            }
            let Some(&marker) = bytes.get(at) else {
                // Only the end marker may be missing. The scans have told whether more is.
                self.short |= self.hungry || matches!(self.kind, 0xc2 | 0xca);
                break;
            };
            at += 1;
            if marker == 0xd9 {
                break;
            }
            if matches!(marker, 0 | 1 | 0xd0..=0xd8) {
                continue;
            }
            let body = be16(bytes, at)
                .ok()
                .and_then(|n| bytes.get(at + 2..at + usize::from(n)));
            let Some(body) = body else {
                self.short = true;
                break;
            };
            at += body.len() + 2;
            match marker {
                0xc4 => self.huffman(body)?,
                0xcc => self.conditioning(body)?,
                0xc0..=0xcf => self.frame(marker, body)?,
                0xdb => self.quantizer(body)?,
                0xdd => self.interval = usize::from(be16(body, 0)?),
                0xe0 => self.jfif |= body.starts_with(b"JFIF"),
                0xfe => self.lavc |= body.starts_with(b"Lavc"),
                0xee if body.starts_with(b"Adobe") => self.adobe = body.get(11).copied(),
                0xda => {
                    let scan = self.scan(body)?;
                    let (pieces, used) = pieces(bytes.get(at..).unwrap_or_default());
                    at += used;
                    self.run(&scan, &pieces)?;
                    scans += 1;
                    if scans > 100 {
                        return Err(invalid("too many JPEG scans"));
                    }
                }
                _ => (),
            }
        }
        if scans == 0 {
            return Err(invalid("no JPEG scan"));
        }
        self.finish()
    }

    fn frame(&mut self, kind: u8, body: &[u8]) -> Result<()> {
        let bad = || invalid("bad JPEG frame header");
        if !self.parts.is_empty() || body.len() < 6 {
            return Err(bad());
        }
        (self.kind, self.bits) = (kind, u32::from(body[0]));
        self.height = usize::from(be16(body, 1)?);
        self.width = usize::from(be16(body, 3)?);
        let lossless = kind == 0xc3;
        if !(if lossless { 2..=16 } else { 8..=12 }).contains(&self.bits) {
            return Err(bad());
        }
        for c in body[6..].as_chunks::<3>().0 {
            self.parts.push(Part {
                id: c[0],
                across: usize::from(c[1] >> 4),
                down: usize::from(c[1] & 15),
                quantizer: usize::from(c[2] & 3),
                ..Part::default()
            });
        }
        let sides = |f: fn(&Part) -> usize| self.parts.iter().map(f).max().filter(|&n| n > 0);
        self.most = sides(|p| p.across).zip(sides(|p| p.down)).ok_or_else(bad)?;
        let side = if lossless { 1 } else { 8 };
        let across = self.width.div_ceil(side * self.most.0);
        let down = self.height.div_ceil(side * self.most.1);
        for part in &mut self.parts {
            if part.across == 0 || part.down == 0 {
                return Err(bad());
            }
            (part.wide, part.high) = (across * part.across, down * part.down);
            let needed = |size: usize, share: usize, most: usize| {
                (size * share).div_ceil(most).div_ceil(side)
            };
            part.needed = (
                needed(self.width, part.across, self.most.0),
                needed(self.height, part.down, self.most.1),
            );
            if lossless {
                part.plane = vec![0; part.wide * part.high];
            } else {
                part.blocks = vec![[0; 64]; part.wide * part.high];
            }
        }
        Ok(())
    }

    fn quantizer(&mut self, mut body: &[u8]) -> Result<()> {
        while let Some((&head, rest)) = body.split_first() {
            let wide = head >> 4 != 0;
            let size = if wide { 128 } else { 64 };
            let values = rest
                .get(..size)
                .ok_or_else(|| invalid("short JPEG table"))?;
            let mut table = [0; 64];
            for (i, &to) in ZIGZAG.iter().enumerate() {
                table[to] = if wide {
                    be16(values, 2 * i)?
                } else {
                    u16::from(values[i])
                };
            }
            self.quantizers[usize::from(head & 3)] = Some(table);
            body = &rest[size..];
        }
        Ok(())
    }

    fn huffman(&mut self, mut body: &[u8]) -> Result<()> {
        while body.len() >= 17 {
            let (head, rest) = body.split_at(17);
            let count: usize = head[1..].iter().map(|&n| usize::from(n)).sum();
            let values = rest
                .get(..count)
                .ok_or_else(|| invalid("short JPEG table"))?;
            let table =
                Huffman::new(&head[1..], values).ok_or_else(|| invalid("bad JPEG table"))?;
            let tables = if head[0] >> 4 == 0 {
                &mut self.dc
            } else {
                &mut self.ac
            };
            tables[usize::from(head[0] & 3)] = Some(table);
            body = &rest[count..];
        }
        Ok(())
    }

    fn conditioning(&mut self, body: &[u8]) -> Result<()> {
        for &[head, value] in body.as_chunks::<2>().0 {
            let table = usize::from(head & 3);
            if head >> 4 == 0 {
                let (low, high) = (u32::from(value & 15), u32::from(value >> 4));
                if low > high {
                    return Err(invalid("bad JPEG conditioning"));
                }
                self.dc_bounds[table] = (low, high);
            } else {
                self.ac_bound[table] = usize::from(value);
            }
        }
        Ok(())
    }

    fn scan(&self, body: &[u8]) -> Result<Scan> {
        let bad = || invalid("bad JPEG scan header");
        let count = usize::from(*body.first().ok_or_else(bad)?);
        if !(1..=4).contains(&count) || body.len() < 4 + 2 * count {
            return Err(bad());
        }
        let mut parts: Vec<(usize, usize, usize)> = Vec::new();
        for &[id, tables] in body[1..=2 * count].as_chunks::<2>().0 {
            let index = self.parts.iter().position(|p| p.id == id).ok_or_else(bad)?;
            if parts.iter().any(|&(other, ..)| other == index) {
                return Err(bad());
            }
            parts.push((index, usize::from(tables >> 4 & 3), usize::from(tables & 3)));
        }
        let tail = &body[1 + 2 * count..];
        let scan = Scan {
            parts,
            start: usize::from(tail[0]),
            end: usize::from(tail[1]),
            high: u32::from(tail[2] >> 4),
            low: u32::from(tail[2] & 15),
        };
        let progressive = matches!(self.kind, 0xc2 | 0xca);
        let fine = match (self.kind, progressive) {
            (0xc3, _) => (1..=7).contains(&scan.start) && scan.low < self.bits,
            (_, false) => true,
            (..) => {
                scan.start <= scan.end
                    && scan.end < 64
                    && scan.low < 14
                    && (scan.start > 0 || scan.end == 0)
                    && (scan.start == 0 || count == 1)
            }
        };
        fine.then_some(scan).ok_or_else(bad)
    }

    /// Reads one scan. What a damaged piece leaves out stays as it was.
    fn run(&mut self, scan: &Scan, pieces: &[&[u8]]) -> Result<()> {
        // The size of the grid, in units of this scan.
        let alone = scan.parts.len() == 1;
        let first = &self.parts[scan.parts[0].0];
        let (across, down) = if alone {
            first.needed
        } else {
            (first.wide / first.across, first.high / first.down)
        };
        if self.kind == 0xc3 {
            return self.lossless(scan, pieces, (across, down));
        }
        let total = across * down;
        let interval = if self.interval == 0 {
            total
        } else {
            self.interval
        };
        let arithmetic = matches!(self.kind, 0xc9 | 0xca);
        let progressive = matches!(self.kind, 0xc2 | 0xca);
        for (i, first) in (0..total).step_by(interval).enumerate() {
            let Some(piece) = pieces.get(i) else {
                self.short = true;
                break;
            };
            let mut coder = if arithmetic {
                Coder::Arithmetic(Box::new(Arithmetic::new(piece)))
            } else {
                Coder::Huffman(Bits::new(piece), 0)
            };
            let mut before = [0; 4];
            'units: for unit in first..total.min(first + interval) {
                let (x, y) = (unit % across, unit / across);
                for (slot, &(index, dc, ac)) in scan.parts.iter().enumerate() {
                    let part = &mut self.parts[index];
                    let (wide, high) = if alone {
                        (1, 1)
                    } else {
                        (part.across, part.down)
                    };
                    for n in 0..wide * high {
                        let at = (y * high + n / wide) * part.wide + x * wide + n % wide;
                        let block = &mut part.blocks[at];
                        let done = match &mut coder {
                            Coder::Huffman(bits, run) => huffman_block(
                                bits,
                                run,
                                (self.dc[dc].as_ref(), self.ac[ac].as_ref()),
                                scan,
                                progressive,
                                &mut before[slot],
                                block,
                            ),
                            Coder::Arithmetic(coder) => coder.block(
                                (dc, ac),
                                (self.dc_bounds[dc], self.ac_bound[ac]),
                                (scan, progressive),
                                (&mut before[slot], slot),
                                block,
                            ),
                        };
                        if done.is_none() {
                            self.short = true;
                            break 'units;
                        }
                    }
                }
            }
            if let Coder::Arithmetic(coder) = coder {
                self.hungry |= coder.added > 8;
            }
        }
        Ok(())
    }

    /// T.81, annex H: each sample is told by its neighbours and a difference.
    fn lossless(&mut self, scan: &Scan, pieces: &[&[u8]], grid: (usize, usize)) -> Result<()> {
        let (across, down) = grid;
        let alone = scan.parts.len() == 1;
        self.shift = scan.low;
        let start = 1i32 << (self.bits - scan.low - 1);
        // A restart may only stand at the end of a line.
        let lines = match self.interval {
            0 => down,
            n if n % across == 0 => n / across,
            _ => return Err(invalid("a JPEG restart within a line")),
        };
        for (i, first) in (0..down).step_by(lines).enumerate() {
            let Some(piece) = pieces.get(i) else {
                self.short = true;
                break;
            };
            let mut bits = Bits::new(piece);
            for unit in first * across..(first + lines).min(down) * across {
                let (x, y) = (unit % across, unit / across);
                for &(index, table, _) in &scan.parts {
                    let part = &mut self.parts[index];
                    let table = self.dc[table]
                        .as_ref()
                        .ok_or_else(|| invalid("missing JPEG table"))?;
                    let (wide, high) = if alone {
                        (1, 1)
                    } else {
                        (part.across, part.down)
                    };
                    for n in 0..wide * high {
                        let (x, y) = (x * wide + n % wide, y * high + n / wide);
                        let at = y * part.wide + x;
                        let top = y == first * high;
                        let value = |back: usize| i32::from(part.plane[at - back]);
                        let guess = match (x, top) {
                            (0, true) => start,
                            (_, true) => value(1),
                            (0, false) => value(part.wide),
                            _ => {
                                let (a, b) = (value(1), value(part.wide));
                                let c = value(part.wide + 1);
                                match scan.start {
                                    1 => a,
                                    2 => b,
                                    3 => c,
                                    4 => a + b - c,
                                    5 => a + ((b - c) >> 1),
                                    6 => b + ((a - c) >> 1),
                                    _ => (a + b) >> 1,
                                }
                            }
                        };
                        let more = table.read(&mut bits).and_then(|size| match size {
                            0..=15 => Some(bits.signed(u32::from(size))),
                            16 => Some(32768),
                            _ => None,
                        });
                        let Some(more) = more.filter(|_| !bits.over()) else {
                            self.short = true;
                            return Ok(());
                        };
                        part.plane[at] = (guess + more) as u16;
                    }
                }
            }
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Samples> {
        let lossless = self.kind == 0xc3;
        let channels = self.parts.len();
        for part in &mut self.parts {
            if lossless {
                part.plane.iter_mut().for_each(|v| *v <<= self.shift);
                continue;
            }
            let table = self.quantizers[part.quantizer]
                .as_ref()
                .ok_or_else(|| invalid("missing JPEG quantizer"))?;
            let stride = part.wide * 8;
            part.plane = vec![0; stride * part.high * 8];
            for (i, block) in part.blocks.iter().enumerate() {
                let at = i / part.wide * 8 * stride + i % part.wide * 8;
                let samples = transform(block, table, self.bits);
                for (row, line) in samples.as_chunks::<8>().0.iter().enumerate() {
                    part.plane[at + row * stride..][..8].copy_from_slice(line);
                }
            }
            part.wide = stride;
            part.blocks = Vec::new();
        }
        let ids: Vec<u8> = self.parts.iter().map(|p| p.id).collect();
        let colours = match (channels, self.adobe) {
            (3, Some(0)) => Colours::Plain,
            (3, None) if !self.jfif && (ids == *b"RGB" || lossless) => Colours::Plain,
            (3, _) => Colours::Ycc,
            (4, Some(2)) => Colours::YccInks,
            (4, Some(_)) => Colours::TurnedInks,
            (4, None) => Colours::Inks,
            (1, _) => Colours::Plain,
            _ => return Err(invalid("unsupported JPEG colours")),
        };
        // Colours of a coarser grid are no red, green and blue.
        let ffmpeg = self.lavc && lossless && channels >= 3;
        let colours = if ffmpeg && channels == 4 {
            Colours::Covered
        } else if lossless
            && channels == 3
            && self.adobe.is_none()
            && (ffmpeg && self.bits == 8 || self.parts[1].across < self.most.0)
        {
            Colours::Ycc
        } else {
            colours
        };
        let mut data = vec![0; self.width * self.height * channels];
        for (c, part) in self.parts.iter().enumerate() {
            part.spread(self.width, self.height, self.most, |at, value| {
                data[at * channels + c] = value;
            });
        }
        let mut top = (1 << self.bits) - 1;
        if ffmpeg && self.bits == 9 {
            // Green comes first, with a share of what blue and red are more than it.
            for p in data.chunks_exact_mut(channels) {
                let [mean, blue, red] = [p[0], p[1], p[2]].map(i32::from);
                let green = mean - ((blue + red - 0x200) >> 2);
                let step = |v: i32| (v & 255) as u16;
                (p[0], p[1], p[2]) = (step(red + green), step(green), step(blue + green));
            }
            top = 255;
        }
        Ok(Samples {
            width: self.width as u32,
            height: self.height as u32,
            channels,
            top,
            data,
            colours,
            short: self.short,
        })
    }
}

impl Part {
    /// Gives a value to each pixel. Components of a coarser grid are drawn between their centres.
    fn spread(&self, w: usize, h: usize, most: (usize, usize), mut put: impl FnMut(usize, u16)) {
        if (self.across, self.down) == most {
            for y in 0..h {
                for x in 0..w {
                    put(y * w + x, self.plane[y * self.wide + x]);
                }
            }
            return;
        }
        let places = |size: usize, share: usize, most: usize| -> Vec<(usize, usize, f32)> {
            let last = (size * share).div_ceil(most) - 1;
            let place = |i: usize| {
                let at = ((i as f32 + 0.5) * share as f32 / most as f32 - 0.5).max(0.);
                let low = (at as usize).min(last);
                (low, (low + 1).min(last), at - low as f32)
            };
            (0..size).map(place).collect()
        };
        let across = places(w, self.across, most.0);
        for (y, (up, below, part)) in places(h, self.down, most.1).into_iter().enumerate() {
            let line = |y: usize| &self.plane[y * self.wide..][..self.wide];
            let (up, below) = (line(up), line(below));
            for (x, &(left, right, share)) in across.iter().enumerate() {
                let mix = |line: &[u16]| {
                    let (a, b) = (f32::from(line[left]), f32::from(line[right]));
                    a + (b - a) * share.min(1.)
                };
                let (a, b) = (mix(up), mix(below));
                put(y * w + x, (a + (b - a) * part.min(1.) + 0.5) as u16);
            }
        }
    }
}

/// The entropy-coded data of a scan, cut at its restart markers, and how many bytes it takes.
fn pieces(data: &[u8]) -> (Vec<&[u8]>, usize) {
    let (mut found, mut start, mut at) = (Vec::new(), 0, 0);
    while let Some(next) = memchr::memchr(255, &data[at..]) {
        at += next;
        match data.get(at + 1) {
            Some(0 | 255) => at += 1,
            Some(0xd0..=0xd7) => {
                found.push(&data[start..at]);
                at += 2;
                start = at;
            }
            _ => {
                found.push(&data[start..at]);
                return (found, at);
            }
        }
    }
    found.push(&data[start..]);
    (found, data.len())
}

/// The inverse cosine transform of T.81, A.3.3, for samples of `bits` bits.
fn transform(block: &[i16; 64], table: &[u16; 64], bits: u32) -> [u16; 64] {
    // cos((2x + 1)uπ/16) / 2, and a further 1/√2 for u = 0
    const WAVES: [[f32; 8]; 8] = [
        [0.353_553_4; 8],
        [
            0.490_392_65,
            0.415_734_8,
            0.277_785_1,
            0.097_545_16,
            -0.097_545_16,
            -0.277_785_1,
            -0.415_734_8,
            -0.490_392_65,
        ],
        [
            0.461_939_78,
            0.191_341_71,
            -0.191_341_71,
            -0.461_939_78,
            -0.461_939_78,
            -0.191_341_71,
            0.191_341_71,
            0.461_939_78,
        ],
        [
            0.415_734_8,
            -0.097_545_16,
            -0.490_392_65,
            -0.277_785_1,
            0.277_785_1,
            0.490_392_65,
            0.097_545_16,
            -0.415_734_8,
        ],
        [
            0.353_553_4,
            -0.353_553_4,
            -0.353_553_4,
            0.353_553_4,
            0.353_553_4,
            -0.353_553_4,
            -0.353_553_4,
            0.353_553_4,
        ],
        [
            0.277_785_1,
            -0.490_392_65,
            0.097_545_16,
            0.415_734_8,
            -0.415_734_8,
            -0.097_545_16,
            0.490_392_65,
            -0.277_785_1,
        ],
        [
            0.191_341_71,
            -0.461_939_78,
            0.461_939_78,
            -0.191_341_71,
            -0.191_341_71,
            0.461_939_78,
            -0.461_939_78,
            0.191_341_71,
        ],
        [
            0.097_545_16,
            -0.277_785_1,
            0.415_734_8,
            -0.490_392_65,
            0.490_392_65,
            -0.415_734_8,
            0.277_785_1,
            -0.097_545_16,
        ],
    ];
    let middle = (1u32 << (bits - 1)) as f32;
    let top = ((1u32 << bits) - 1) as f32;
    let mut half = [[0f32; 8]; 8];
    for (v, line) in half.iter_mut().enumerate() {
        for (u, wave) in WAVES.iter().enumerate() {
            let value = block[v * 8 + u];
            if value != 0 {
                let value = f32::from(value) * f32::from(table[v * 8 + u]);
                line.iter_mut()
                    .zip(wave)
                    .for_each(|(to, w)| *to += value * w);
            }
        }
    }
    let mut out = [0; 64];
    for (y, line) in out.as_chunks_mut::<8>().0.iter_mut().enumerate() {
        let mut sums = [middle; 8];
        for (v, from) in half.iter().enumerate() {
            let w = WAVES[v][y];
            sums.iter_mut()
                .zip(from)
                .for_each(|(to, value)| *to += value * w);
        }
        *line = sums.map(|v| v.round().clamp(0., top) as u16);
    }
    out
}

/// Bits of a piece of a scan, where a zero byte follows each byte of ones.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u64,
    count: u32,
    /// Zero bits that were added behind the end
    added: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            at: 0,
            held: 0,
            count: 0,
            added: 0,
        }
    }

    fn peek(&mut self, n: u32) -> u32 {
        while self.count < n {
            let byte = match self.data.get(self.at) {
                Some(&byte) => {
                    let stuffed = byte == 255 && self.data.get(self.at + 1) == Some(&0);
                    self.at += 1 + usize::from(stuffed);
                    byte
                }
                None => {
                    self.added = self.added.saturating_add(8);
                    0
                }
            };
            self.held |= u64::from(byte) << (56 - self.count);
            self.count += 8;
        }
        (self.held >> (64 - n)) as u32
    }

    fn skip(&mut self, n: u32) {
        self.held <<= n;
        self.count -= n;
    }

    fn take(&mut self, n: u32) -> i32 {
        if n == 0 {
            return 0;
        }
        let value = self.peek(n);
        self.skip(n);
        value as i32
    }

    /// A number of `n` bits whose small half stands for the numbers below zero.
    fn signed(&mut self, n: u32) -> i32 {
        let value = self.take(n);
        if n > 0 && value < 1 << (n - 1) {
            value - (1 << n) + 1
        } else {
            value
        }
    }

    /// Whether bits behind the end were used.
    fn over(&self) -> bool {
        self.added > self.count
    }
}

struct Huffman {
    /// Length and value of the codes that the first eight bits decide.
    fast: [u16; 256],
    /// The first code of each length, the number of codes, and where their values begin.
    lengths: [(u32, u32, usize); 17],
    values: Vec<u8>,
}

impl Huffman {
    fn new(counts: &[u8], values: &[u8]) -> Option<Self> {
        let mut table = Self {
            fast: [0; 256],
            lengths: [(0, 0, 0); 17],
            values: values.to_vec(),
        };
        let (mut code, mut at) = (0u32, 0);
        for (length, &count) in (1..=16).zip(counts) {
            let count = u32::from(count);
            table.lengths[length] = (code, count, at);
            if code + count > 1 << length {
                return None;
            }
            for n in 0..count {
                if length <= 8 {
                    let first = ((code + n) << (8 - length)) as usize;
                    let entry = (length as u16) << 8 | u16::from(*values.get(at + n as usize)?);
                    table.fast[first..first + (1 << (8 - length))].fill(entry);
                }
            }
            at += count as usize;
            code = (code + count) << 1;
        }
        Some(table)
    }

    fn read(&self, bits: &mut Bits) -> Option<u8> {
        let ahead = bits.peek(16);
        let fast = self.fast[(ahead >> 8) as usize];
        if fast != 0 {
            bits.skip(u32::from(fast >> 8));
            return Some(fast as u8);
        }
        for length in 9..=16 {
            let (first, count, at) = self.lengths[length as usize];
            let code = ahead >> (16 - length);
            if code >= first && code - first < count {
                bits.skip(length);
                return self.values.get(at + (code - first) as usize).copied();
            }
        }
        None
    }
}

enum Coder<'a> {
    /// The bits, and how many blocks to come have no more coefficients.
    Huffman(Bits<'a>, u32),
    Arithmetic(Box<Arithmetic<'a>>),
}

/// One block with Huffman codes: T.81, F.2.2 and G.1.2.
fn huffman_block(
    bits: &mut Bits,
    run: &mut u32,
    (dc, ac): (Option<&Huffman>, Option<&Huffman>),
    scan: &Scan,
    progressive: bool,
    before: &mut i32,
    block: &mut [i16; 64],
) -> Option<()> {
    let (start, end) = if progressive {
        (scan.start, scan.end)
    } else {
        (0, 63)
    };
    let low = if progressive { scan.low } else { 0 };
    let mut k = start;
    if start == 0 {
        if progressive && scan.high > 0 {
            block[0] |= (bits.take(1) << low) as i16;
        } else {
            let size = dc?.read(bits).filter(|&n| n <= 15)?;
            *before = before.wrapping_add(bits.signed(u32::from(size)));
            block[0] = (*before << low) as i16;
        }
        k = 1;
    }
    if k > end {
        return (!bits.over()).then_some(());
    }
    if progressive && scan.high > 0 {
        return refine(bits, run, ac?, (k, end, low), block);
    }
    if *run > 0 {
        *run -= 1;
        return Some(());
    }
    let ac = ac?;
    while k <= end {
        let code = ac.read(bits)?;
        let (zeros, size) = (usize::from(code >> 4), u32::from(code & 15));
        if size == 0 {
            if zeros < 15 {
                if progressive {
                    *run = (1 << zeros) + bits.take(zeros as u32) as u32 - 1;
                } else if zeros > 0 {
                    return None;
                }
                break;
            }
            k += 16;
            continue;
        }
        k += zeros;
        if k > end {
            return None;
        }
        block[ZIGZAG[k]] = (bits.signed(size) << low) as i16;
        k += 1;
    }
    (!bits.over()).then_some(())
}

/// One more bit for the coefficients of a block, and those that it makes new: T.81, G.1.2.3.
fn refine(
    bits: &mut Bits,
    run: &mut u32,
    ac: &Huffman,
    (mut k, end, low): (usize, usize, u32),
    block: &mut [i16; 64],
) -> Option<()> {
    let step = 1i16 << low;
    let correct = |bits: &mut Bits, value: &mut i16| {
        if bits.take(1) != 0 && *value & step == 0 {
            *value = value.wrapping_add(if *value < 0 { -step } else { step });
        }
    };
    if *run == 0 {
        while k <= end {
            let code = ac.read(bits)?;
            let (mut zeros, size) = (code >> 4, code & 15);
            let mut fresh = 0;
            if size != 0 {
                fresh = if bits.take(1) != 0 { step } else { -step };
            } else if zeros < 15 {
                *run = (1 << zeros) + bits.take(u32::from(zeros)) as u32;
                break;
            }
            while k <= end {
                let value = &mut block[ZIGZAG[k]];
                if *value != 0 {
                    correct(bits, value);
                } else if zeros == 0 {
                    *value = fresh;
                    k += 1;
                    break;
                } else {
                    zeros -= 1;
                }
                k += 1;
            }
            if bits.over() {
                return None;
            }
        }
    }
    if *run > 0 {
        for &at in &ZIGZAG[k.min(end + 1)..=end] {
            if block[at] != 0 {
                correct(bits, &mut block[at]);
            }
        }
        *run -= 1;
    }
    (!bits.over()).then_some(())
}

/// T.81, table D.3: the size of the less probable interval, the next state after the less and after
/// the more probable symbol, and whether the former turns the sense over. The last state stays.
const STATES: [(u16, u8, u8, u8); 114] = [
    (0x5a1d, 1, 1, 1),
    (0x2586, 14, 2, 0),
    (0x1114, 16, 3, 0),
    (0x080b, 18, 4, 0),
    (0x03d8, 20, 5, 0),
    (0x01da, 23, 6, 0),
    (0x00e5, 25, 7, 0),
    (0x006f, 28, 8, 0),
    (0x0036, 30, 9, 0),
    (0x001a, 33, 10, 0),
    (0x000d, 35, 11, 0),
    (0x0006, 9, 12, 0),
    (0x0003, 10, 13, 0),
    (0x0001, 12, 13, 0),
    (0x5a7f, 15, 15, 1),
    (0x3f25, 36, 16, 0),
    (0x2cf2, 38, 17, 0),
    (0x207c, 39, 18, 0),
    (0x17b9, 40, 19, 0),
    (0x1182, 42, 20, 0),
    (0x0cef, 43, 21, 0),
    (0x09a1, 45, 22, 0),
    (0x072f, 46, 23, 0),
    (0x055c, 48, 24, 0),
    (0x0406, 49, 25, 0),
    (0x0303, 51, 26, 0),
    (0x0240, 52, 27, 0),
    (0x01b1, 54, 28, 0),
    (0x0144, 56, 29, 0),
    (0x00f5, 57, 30, 0),
    (0x00b7, 59, 31, 0),
    (0x008a, 60, 32, 0),
    (0x0068, 62, 33, 0),
    (0x004e, 63, 34, 0),
    (0x003b, 32, 35, 0),
    (0x002c, 33, 9, 0),
    (0x5ae1, 37, 37, 1),
    (0x484c, 64, 38, 0),
    (0x3a0d, 65, 39, 0),
    (0x2ef1, 67, 40, 0),
    (0x261f, 68, 41, 0),
    (0x1f33, 69, 42, 0),
    (0x19a8, 70, 43, 0),
    (0x1518, 72, 44, 0),
    (0x1177, 73, 45, 0),
    (0x0e74, 74, 46, 0),
    (0x0bfb, 75, 47, 0),
    (0x09f8, 77, 48, 0),
    (0x0861, 78, 49, 0),
    (0x0706, 79, 50, 0),
    (0x05cd, 48, 51, 0),
    (0x04de, 50, 52, 0),
    (0x040f, 50, 53, 0),
    (0x0363, 51, 54, 0),
    (0x02d4, 52, 55, 0),
    (0x025c, 53, 56, 0),
    (0x01f8, 54, 57, 0),
    (0x01a4, 55, 58, 0),
    (0x0160, 56, 59, 0),
    (0x0125, 57, 60, 0),
    (0x00f6, 58, 61, 0),
    (0x00cb, 59, 62, 0),
    (0x00ab, 61, 63, 0),
    (0x008f, 61, 32, 0),
    (0x5b12, 65, 65, 1),
    (0x4d04, 80, 66, 0),
    (0x412c, 81, 67, 0),
    (0x37d8, 82, 68, 0),
    (0x2fe8, 83, 69, 0),
    (0x293c, 84, 70, 0),
    (0x2379, 86, 71, 0),
    (0x1edf, 87, 72, 0),
    (0x1aa9, 87, 73, 0),
    (0x174e, 72, 74, 0),
    (0x1424, 72, 75, 0),
    (0x119c, 74, 76, 0),
    (0x0f6b, 74, 77, 0),
    (0x0d51, 75, 78, 0),
    (0x0bb6, 77, 79, 0),
    (0x0a40, 77, 48, 0),
    (0x5832, 80, 81, 1),
    (0x4d1c, 88, 82, 0),
    (0x438e, 89, 83, 0),
    (0x3bdd, 90, 84, 0),
    (0x34ee, 91, 85, 0),
    (0x2eae, 92, 86, 0),
    (0x299a, 93, 87, 0),
    (0x2516, 86, 71, 0),
    (0x5570, 88, 89, 1),
    (0x4ca9, 95, 90, 0),
    (0x44d9, 96, 91, 0),
    (0x3e22, 97, 92, 0),
    (0x3824, 99, 93, 0),
    (0x32b4, 99, 94, 0),
    (0x2e17, 93, 86, 0),
    (0x56a8, 95, 96, 1),
    (0x4f46, 101, 97, 0),
    (0x47e5, 102, 98, 0),
    (0x41cf, 103, 99, 0),
    (0x3c3d, 104, 100, 0),
    (0x375e, 99, 93, 0),
    (0x5231, 105, 102, 0),
    (0x4c0f, 106, 103, 0),
    (0x4639, 107, 104, 0),
    (0x415e, 103, 99, 0),
    (0x5627, 105, 106, 1),
    (0x50e7, 108, 107, 0),
    (0x4b85, 109, 103, 0),
    (0x5597, 110, 109, 0),
    (0x504f, 111, 107, 0),
    (0x5a10, 110, 111, 1),
    (0x5522, 112, 109, 0),
    (0x59eb, 112, 111, 1),
    (0x5a1d, 113, 113, 0),
];
/// The state of a sign, whose two values are as probable as each other.
const EVEN: u8 = 113;

/// The adaptive decoder of T.81, annex D, with its statistics for one piece of a scan.
struct Arithmetic<'a> {
    data: &'a [u8],
    at: usize,
    code: u32,
    size: u32,
    count: u32,
    /// Zero bytes that were added behind the end
    added: u32,
    dc: [[u8; 64]; 4],
    ac: [[u8; 256]; 4],
    /// What the last difference of each component of the scan was like
    context: [usize; 4],
    sign: [u8; 1],
}

/// Reads one symbol with the state in `$bins[$at]`.
macro_rules! symbol {
    ($self:ident, $bins:expr, $at:expr) => {{
        let mut state = $bins[$at];
        let symbol = $self.symbol(&mut state);
        $bins[$at] = state;
        symbol
    }};
}

impl<'a> Arithmetic<'a> {
    fn new(data: &'a [u8]) -> Self {
        let mut coder = Self {
            data,
            at: 0,
            code: 0,
            size: 0x1_0000,
            count: 0,
            added: 0,
            dc: [[0; 64]; 4],
            ac: [[0; 256]; 4],
            context: [0; 4],
            sign: [EVEN],
        };
        for _ in 0..2 {
            coder.code |= coder.byte() << 8;
            coder.code <<= 8;
        }
        coder
    }

    fn byte(&mut self) -> u32 {
        let Some(&byte) = self.data.get(self.at) else {
            self.added = self.added.saturating_add(1);
            return 0;
        };
        let stuffed = byte == 255 && self.data.get(self.at + 1) == Some(&0);
        self.at += 1 + usize::from(stuffed);
        u32::from(byte)
    }

    /// The low seven bits of a state are its number, the high one the more probable symbol.
    fn symbol(&mut self, state: &mut u8) -> bool {
        let (less, after_less, after_more, turn) = STATES[usize::from(*state & 127)];
        let more = *state >> 7;
        let less = u32::from(less);
        self.size -= less;
        let (inside, small) = (self.code >> 16 < self.size, self.size < less);
        if inside && self.size >= 0x8000 {
            return more != 0;
        }
        // Where the interval of the more probable symbol is the smaller one, they change places.
        let expected = inside != small;
        if !inside {
            self.code -= self.size << 16;
            self.size = less;
        }
        let symbol = if expected {
            *state = after_more | more << 7;
            more
        } else {
            *state = after_less | (more ^ turn) << 7;
            1 - more
        };
        while self.size < 0x8000 {
            if self.count == 0 {
                self.code |= self.byte() << 8;
                self.count = 8;
            }
            self.size <<= 1;
            self.code <<= 1;
            self.count -= 1;
        }
        symbol != 0
    }

    /// The bits below the highest one of a number, and the number: figure F.24.
    fn magnitude(&mut self, table: usize, high: bool, at: usize, top: u32) -> i32 {
        let (mut value, mut bit) = (top, top >> 1);
        while bit != 0 {
            let more = if high {
                symbol!(self, self.ac[table], at)
            } else {
                symbol!(self, self.dc[table], at)
            };
            if more {
                value |= bit;
            }
            bit >>= 1;
        }
        value as i32 + 1
    }

    /// A difference of the first coefficient: T.81, F.1.4.4.1.
    fn difference(&mut self, table: usize, slot: usize, bounds: (u32, u32)) -> Option<i32> {
        let from = self.context[slot];
        if !symbol!(self, self.dc[table], from) {
            self.context[slot] = 0;
            return Some(0);
        }
        let negative = symbol!(self, self.dc[table], from + 1);
        let mut at = from + 2 + usize::from(negative);
        let mut top = u32::from(symbol!(self, self.dc[table], at));
        if top != 0 {
            at = 20;
            while symbol!(self, self.dc[table], at) {
                top <<= 1;
                at += 1;
                if top == 0x8000 {
                    return None;
                }
            }
        }
        self.context[slot] = if top < (1 << bounds.0) >> 1 {
            0
        } else if top > (1 << bounds.1) >> 1 {
            12 + 4 * usize::from(negative)
        } else {
            4 + 4 * usize::from(negative)
        };
        let value = self.magnitude(table, false, at + 14, top);
        Some(if negative { -value } else { value })
    }

    /// The other coefficients of a block: T.81, F.1.4.4.2.
    fn coefficients(
        &mut self,
        table: usize,
        bound: usize,
        (mut k, end, low): (usize, usize, u32),
        block: &mut [i16; 64],
    ) -> Option<()> {
        while k <= end {
            let mut at = 3 * (k - 1);
            if symbol!(self, self.ac[table], at) {
                break;
            }
            while !symbol!(self, self.ac[table], at + 1) {
                at += 3;
                k += 1;
                if k > end {
                    return None;
                }
            }
            let negative = symbol!(self, self.sign, 0);
            at += 2;
            let mut top = u32::from(symbol!(self, self.ac[table], at));
            if top != 0 && symbol!(self, self.ac[table], at) {
                top = 2;
                at = if k <= bound { 189 } else { 217 };
                while symbol!(self, self.ac[table], at) {
                    top <<= 1;
                    at += 1;
                    if top == 0x8000 {
                        return None;
                    }
                }
            }
            let value = if top > 1 {
                self.magnitude(table, true, at + 14, top)
            } else {
                top as i32 + 1
            };
            block[ZIGZAG[k]] = ((if negative { -value } else { value }) << low) as i16;
            k += 1;
        }
        Some(())
    }

    /// One more bit for each coefficient: T.81, G.1.3.3.
    fn refine(
        &mut self,
        table: usize,
        (mut k, end, low): (usize, usize, u32),
        block: &mut [i16; 64],
    ) -> Option<()> {
        let step = 1i16 << low;
        let known = (k..=end).rev().find(|&k| block[ZIGZAG[k]] != 0);
        while k <= end {
            let mut at = 3 * (k - 1);
            if known.is_none_or(|last| k > last) && symbol!(self, self.ac[table], at) {
                break;
            }
            loop {
                let value = &mut block[ZIGZAG[k]];
                if *value != 0 {
                    if symbol!(self, self.ac[table], at + 2) {
                        *value = value.wrapping_add(if *value < 0 { -step } else { step });
                    }
                    break;
                }
                if symbol!(self, self.ac[table], at + 1) {
                    *value = if symbol!(self, self.sign, 0) {
                        -step
                    } else {
                        step
                    };
                    break;
                }
                at += 3;
                k += 1;
                if k > end {
                    return None;
                }
            }
            k += 1;
        }
        Some(())
    }

    fn block(
        &mut self,
        (dc, ac): (usize, usize),
        (dc_bounds, ac_bound): ((u32, u32), usize),
        (scan, progressive): (&Scan, bool),
        (before, slot): (&mut i32, usize),
        block: &mut [i16; 64],
    ) -> Option<()> {
        let (start, end, low) = if progressive {
            (scan.start, scan.end, scan.low)
        } else {
            (0, 63, 0)
        };
        let finer = progressive && scan.high > 0;
        if start == 0 {
            if finer {
                if symbol!(self, self.sign, 0) {
                    block[0] |= 1 << low;
                }
            } else {
                *before = before.wrapping_add(self.difference(dc, slot, dc_bounds)?);
                block[0] = (*before << low) as i16;
            }
        }
        let rest = (start.max(1), end, low);
        if finer && end > 0 {
            self.refine(ac, rest, block)?;
        } else if end > 0 {
            self.coefficients(ac, ac_bound, rest, block)?;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lossless file of two rows of four samples with eight bits. The first code stands for a
    /// difference of no bits, the second for one of three.
    fn lossless(predictor: u8, codes: &[u8]) -> Vec<u8> {
        let mut file = b"\xff\xd8\xff\xc3\0\x0b\x08\0\x02\0\x04\x01\x01\x11\0".to_vec();
        file.extend(b"\xff\xc4\0\x15\0\x01\x01\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x03");
        file.extend([0xff, 0xda, 0, 8, 1, 1, 0, predictor, 0, 0]);
        file.extend(codes);
        file.extend([0xff, 0xd9]);
        file
    }

    #[test]
    fn a_lossless_sample_is_told_by_its_neighbours() {
        // 128 + 4, + 0, + 0, + 4 in the first row, and no differences in the second
        let codes = [0b1010_0001, 0b0100_0000];
        let read = |predictor| {
            let file = lossless(predictor, &codes);
            assert!(rare(&file));
            samples(&file, &Limits::default()).unwrap()
        };
        assert_eq!(read(1).data, [132, 132, 132, 136, 132, 132, 132, 132]);
        assert_eq!(read(2).data, [132, 132, 132, 136, 132, 132, 132, 136]);
        assert!(!read(2).short);
        // The rows that a cut file lacks are told.
        let cut = samples(&lossless(2, &codes[..1]), &Limits::default()).unwrap();
        assert!(cut.short && cut.data[..2] == [132, 132]);
    }

    #[test]
    fn a_file_of_the_usual_kind_keeps_its_reader() {
        let frame = |kind: u8, bits: u8| {
            let mut file = lossless(1, &[0]);
            (file[3], file[6]) = (kind, bits);
            rare(&file)
        };
        assert!(!frame(0xc0, 8) && !frame(0xc1, 8) && !frame(0xc2, 8));
        assert!(frame(0xc1, 12) && frame(0xc9, 8) && frame(0xca, 8) && frame(0xf7, 8));
        for end in 0..20 {
            assert!(!rare(&lossless(1, &[0])[..end]) || end > 6);
        }
    }
}
