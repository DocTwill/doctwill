//! JPEG-LS, ITU-T T.87: lossless or nearly so. Medical archives and some scanners write it. Each
//! sample is told by the ones around it, and rows of one value are counted.
use super::{
    be16, check,
    jpeg::{Colours, Samples},
};
use doctwill_core::{Error, Limits, Result, invalid};

/// Bits, where a zero bit follows each byte of ones.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u64,
    count: u32,
    last: u8,
    added: u32,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.count <= 48 {
            let byte = self.data.get(self.at).copied();
            self.at += 1;
            // Behind a byte of ones stands a zero bit.
            let size = if self.last == 255 { 7 } else { 8 };
            if byte.is_none() {
                self.added = self.added.saturating_add(size);
            }
            self.last = byte.unwrap_or(0);
            self.held |= u64::from(self.last) << (64 - size - self.count);
            self.count += size;
        }
    }

    fn take(&mut self, n: u32) -> i32 {
        if n == 0 {
            return 0;
        }
        if self.count < n {
            self.fill();
        }
        let value = self.held >> (64 - n);
        self.held <<= n;
        self.count -= n;
        value as i32
    }

    /// How many zero bits come before the next one, which is passed too.
    fn zeros(&mut self, most: u32) -> Option<u32> {
        let mut found = 0;
        loop {
            if self.count == 0 {
                self.fill();
            }
            let run = self.held.leading_zeros();
            if run < self.count {
                self.held <<= run;
                self.held <<= 1;
                self.count -= run + 1;
                return (found + run <= most).then_some(found + run);
            }
            found += self.count;
            (self.held, self.count) = (0, 0);
            if found > most || self.added > 64 {
                return None;
            }
        }
    }

    fn over(&self) -> bool {
        self.added > self.count
    }
}

/// How long a run each step of the run mode stands for, as a power of two: T.87, A.2.1.
const RUNS: [u32; 32] = [
    0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 9, 10, 11, 12, 13,
    14, 15,
];

/// The numbers of T.87, annex C.
#[derive(Clone, Copy)]
struct Rules {
    top: i32,
    bounds: [i32; 3],
    reset: i32,
    near: i32,
}

impl Rules {
    fn usual(top: i32, near: i32) -> Self {
        let clamp = |value: i32, low: i32| {
            if value > top || value < low {
                low
            } else {
                value
            }
        };
        let steps = if top >= 128 {
            let factor = (top.min(4095) + 128) / 256;
            [
                factor + 2 + 3 * near,
                factor * 4 + 3 + 5 * near,
                factor * 17 + 4 + 7 * near,
            ]
        } else {
            let factor = 256 / (top + 1);
            [
                (3 / factor + 3 * near).max(2),
                (7 / factor + 5 * near).max(3),
                (21 / factor + 7 * near).max(4),
            ]
        };
        let first = clamp(steps[0], near + 1);
        let second = clamp(steps[1], first);
        Self {
            top,
            bounds: [first, second, clamp(steps[2], second)],
            reset: 64,
            near,
        }
    }
}

struct Coder<'a> {
    bits: Bits<'a>,
    rules: Rules,
    range: i32,
    /// Bits of a difference that is written as it is
    whole: u32,
    limit: u32,
    /// Sum of the sizes, sum of the differences, correction, and count for each surrounding
    sizes: [i32; 367],
    sums: [i32; 365],
    shifts: [i32; 365],
    counts: [i32; 367],
    below: [i32; 2],
}

impl<'a> Coder<'a> {
    fn new(data: &'a [u8], rules: Rules) -> Self {
        let step = 2 * rules.near + 1;
        let range = (rules.top + 2 * rules.near) / step + 1;
        let bits_of = |values: i32| 32 - (values - 1).leading_zeros();
        let sample = bits_of(rules.top + 1).max(2);
        Self {
            bits: Bits {
                data,
                at: 0,
                held: 0,
                count: 0,
                last: 0,
                added: 0,
            },
            range,
            whole: bits_of(range),
            limit: 2 * (sample + sample.max(8)),
            sizes: [((range + 32) / 64).max(2); 367],
            sums: [0; 365],
            shifts: [0; 365],
            counts: [1; 367],
            below: [0; 2],
            rules,
        }
    }

    fn sort(&self, difference: i32) -> i32 {
        let [first, second, third] = self.rules.bounds;
        let size = difference.abs();
        let class = if size <= self.rules.near {
            0
        } else if size < first {
            1
        } else if size < second {
            2
        } else if size < third {
            3
        } else {
            4
        };
        class * difference.signum()
    }

    /// A Golomb code of `k` bits below the zeros, or the number itself behind `limit` zeros.
    fn number(&mut self, k: u32, limit: u32) -> Option<i32> {
        let escape = limit.checked_sub(self.whole + 1)?;
        let high = self.bits.zeros(escape)?;
        Some(if high < escape {
            (high << k) as i32 + self.bits.take(k)
        } else {
            self.bits.take(self.whole) + 1
        })
    }

    fn close(&self, guess: i32, difference: i32) -> i32 {
        let step = 2 * self.rules.near + 1;
        let (span, near) = (self.range * step, self.rules.near);
        let mut value = guess + difference * step;
        if value < -near {
            value += span;
        } else if value > self.rules.top + near {
            value -= span;
        }
        value.clamp(0, self.rules.top)
    }

    /// T.87, A.4 to A.6: a sample from the ones to the left, above, above left and above right.
    fn sample(&mut self, [a, b, c, d]: [i32; 4]) -> Option<i32> {
        let mut context = 81 * self.sort(d - b) + 9 * self.sort(b - c) + self.sort(c - a);
        let sign = if context < 0 { -1 } else { 1 };
        context *= sign;
        let q = context as usize;
        let guess = if c >= a.max(b) {
            a.min(b)
        } else if c <= a.min(b) {
            a.max(b)
        } else {
            a + b - c
        };
        let guess = (guess + sign * self.shifts[q]).clamp(0, self.rules.top);
        let count = self.counts[q];
        let k = (0..24).find(|&k| count << k >= self.sizes[q])?;
        let code = self.number(k, self.limit)?;
        let turned = self.rules.near == 0 && k == 0 && 2 * self.sums[q] <= -count;
        let half = code >> 1;
        let difference = if (code & 1 == 1) == turned {
            half
        } else {
            -half - 1
        };
        self.sums[q] += difference * (2 * self.rules.near + 1);
        self.sizes[q] += difference.abs();
        if count == self.rules.reset {
            self.sizes[q] >>= 1;
            self.sums[q] >>= 1;
            self.counts[q] >>= 1;
        }
        self.counts[q] += 1;
        let count = self.counts[q];
        if self.sums[q] <= -count {
            self.sums[q] = (self.sums[q] + count).max(1 - count);
            self.shifts[q] = (self.shifts[q] - 1).max(-128);
        } else if self.sums[q] > 0 {
            self.sums[q] = (self.sums[q] - count).min(0);
            self.shifts[q] = (self.shifts[q] + 1).min(127);
        }
        Some(self.close(guess, sign * difference))
    }

    /// T.87, A.7.2: the sample that ends a run.
    fn after_run(&mut self, a: i32, b: i32, step: usize) -> Option<i32> {
        let same = (a - b).abs() <= self.rules.near;
        let q = 365 + usize::from(same);
        let count = self.counts[q];
        let size = self.sizes[q] + if same { count >> 1 } else { 0 };
        let k = (0..24).find(|&k| count << k >= size)?;
        let code = self.number(k, self.limit - RUNS[step] - 1)?;
        let below = &mut self.below[usize::from(same)];
        let twice = code + i32::from(same);
        let odd = twice & 1 == 1;
        let mut difference = (twice + 1) >> 1;
        if odd == (k != 0 || 2 * *below >= count) {
            difference = -difference;
        }
        *below += i32::from(difference < 0);
        self.sizes[q] += (code + 1 - i32::from(same)) >> 1;
        if count == self.rules.reset {
            self.sizes[q] >>= 1;
            self.counts[q] >>= 1;
            *below >>= 1;
        }
        self.counts[q] += 1;
        let sign = if !same && a > b { -1 } else { 1 };
        Some(self.close(if same { a } else { b }, sign * difference))
    }

    /// One line. Both lines have a place more at each end.
    fn line(&mut self, above: &[i32], line: &mut [i32], step: &mut usize) -> Option<()> {
        let end = line.len() - 1;
        line[0] = above[1];
        let mut x = 1;
        while x < end {
            let (a, b, c, d) = (line[x - 1], above[x], above[x - 1], above[x + 1]);
            let near = |x: i32, y: i32| (x - y).abs() <= self.rules.near;
            if !(near(d, b) && near(b, c) && near(c, a)) {
                line[x] = self.sample([a, b, c, d])?;
                x += 1;
                continue;
            }
            // A run of samples like the last one
            loop {
                if self.bits.take(1) == 0 {
                    let count = self.bits.take(RUNS[*step]) as usize;
                    let stop = x + count;
                    line.get_mut(x..stop).filter(|_| stop < end)?.fill(a);
                    line[stop] = self.after_run(a, above[stop], *step)?;
                    *step = step.saturating_sub(1);
                    x = stop + 1;
                    break;
                }
                let count = 1 << RUNS[*step];
                let stop = (x + count).min(end);
                if x + count <= end {
                    *step = (*step + 1).min(31);
                }
                line[x..stop].fill(a);
                x = stop;
                if x == end {
                    break;
                }
            }
            if self.bits.over() {
                return None;
            }
        }
        (!self.bits.over()).then_some(())
    }
}

pub(super) fn samples(bytes: &[u8], limits: &Limits) -> Result<Samples> {
    let bad = || invalid("bad JPEG-LS header");
    let mut at = 2;
    let mut frame = None;
    let mut ids = Vec::new();
    let mut own: Option<Rules> = None;
    let mut palette = Vec::new();
    let mut data = Vec::new();
    let (mut seen, mut short) = (0, false);
    let mut interval = 0;
    while let Some(next) = bytes.get(at..).and_then(|rest| memchr::memchr(255, rest)) {
        at += next;
        while bytes.get(at) == Some(&255) {
            at += 1;
        }
        let Some(&marker) = bytes.get(at) else { break };
        at += 1;
        if marker == 0xd9 {
            break;
        }
        if marker < 0xc0 || matches!(marker, 0xd0..=0xd8) {
            continue;
        }
        let size = usize::from(be16(bytes, at)?);
        let body = bytes.get(at + 2..at + size).ok_or_else(bad)?;
        at += size;
        match marker {
            0xf7 if frame.is_none() && body.len() >= 6 => {
                let (h, w) = (be16(body, 1)?, be16(body, 3)?);
                check(limits, w.into(), h.into())?;
                let channels = usize::from(body[5]);
                if !(2..=16).contains(&body[0])
                    || !matches!(channels, 1 | 3 | 4)
                    || body.len() < 6 + 3 * channels
                {
                    return Err(bad());
                }
                ids.extend(body[6..].as_chunks::<3>().0.iter().map(|c| c[0]));
                ids.truncate(channels);
                data = vec![0u16; usize::from(w) * usize::from(h) * channels];
                frame = Some((usize::from(w), usize::from(h), (1i32 << body[0]) - 1));
            }
            0xf8 => match body.first() {
                Some(1) if body.len() >= 11 => {
                    let value = |i: usize| be16(body, 1 + 2 * i).map(i32::from);
                    own = Some(Rules {
                        top: value(0)?,
                        bounds: [value(1)?, value(2)?, value(3)?],
                        reset: value(4)?,
                        near: 0,
                    });
                }
                // A table of colours: its number and the bytes of an entry
                Some(2) if body.get(2) == Some(&3) => palette = body[3..].to_vec(),
                _ => (),
            },
            // Hewlett-Packard's encoder can write differences between the colours.
            0xe8 if body.starts_with(b"mrfx") && body.get(4).is_some_and(|&kind| kind != 0) => {
                return Err(Error::Unsupported("JPEG-LS with mixed colours".into()));
            }
            0xdd => interval = usize::from(be16(body, 0)?),
            0xda => {
                let (w, h, top) = frame.ok_or_else(bad)?;
                let count = usize::from(*body.first().ok_or_else(bad)?);
                let tail = body.get(1 + 2 * count..).filter(|t| t.len() >= 3);
                let tail = tail.ok_or_else(bad)?;
                let channels = ids.len();
                let parts: Option<Vec<usize>> = (0..count)
                    .map(|i| ids.iter().position(|id| *id == body[1 + 2 * i]))
                    .collect();
                let parts = parts.filter(|p| !p.is_empty()).ok_or_else(bad)?;
                if count > 1 && tail[1] != 1 {
                    return Err(Error::Unsupported("JPEG-LS with mixed samples".into()));
                }
                let near = i32::from(tail[0]);
                let mut rules = Rules::usual(top, near);
                if let Some(own) = own {
                    rules = Rules::usual(if own.top == 0 { top } else { own.top }, near);
                    for (to, from) in rules.bounds.iter_mut().zip(own.bounds) {
                        *to = if from == 0 { *to } else { from };
                    }
                    rules.reset = if own.reset == 0 { 64 } else { own.reset };
                }
                if rules.top > 65535
                    || near > rules.top / 2
                    || !(3..=4096).contains(&rules.reset)
                    || interval != 0
                {
                    return Err(bad());
                }
                let piece = bytes.get(at..).unwrap_or_default();
                let end = memchr::memchr_iter(255, piece)
                    .find(|&i| piece.get(i + 1).is_none_or(|&next| next >= 128))
                    .unwrap_or(piece.len());
                at += end;
                let mut coder = Coder::new(&piece[..end], rules);
                let mut lines = vec![[vec![0; w + 2], vec![0; w + 2]]; count];
                let mut steps = vec![0; count];
                seen += count;
                'lines: for y in 0..h {
                    for (slot, &part) in parts.iter().enumerate() {
                        let [above, line] = &mut lines[slot];
                        above[w + 1] = above[w];
                        let done = coder.line(above, line, &mut steps[slot]);
                        let to = data[(y * w) * channels..][..w * channels].iter_mut();
                        for (to, &from) in to.skip(part).step_by(channels).zip(&line[1..=w]) {
                            *to = from as u16;
                        }
                        if done.is_none() {
                            short = true;
                            break 'lines;
                        }
                        std::mem::swap(above, line);
                    }
                }
                if seen > 64 {
                    return Err(bad());
                }
            }
            _ => (),
        }
    }
    let (w, h, top) = frame.ok_or_else(bad)?;
    if seen == 0 {
        return Err(invalid("no JPEG-LS scan"));
    }
    let mut channels = ids.len();
    let mut top = own.filter(|o| o.top > 0).map_or(top, |o| o.top);
    if channels == 1 && !palette.is_empty() {
        let colour = |v: &u16| {
            let from = 3 * usize::from(*v);
            [0, 1, 2].map(|c| u16::from(palette.get(from + c).copied().unwrap_or(0)))
        };
        data = data.iter().flat_map(colour).collect();
        (channels, top) = (3, 255);
    }
    Ok(Samples {
        width: w as u32,
        height: h as u32,
        channels,
        top: top as u32,
        data,
        colours: if channels == 4 {
            Colours::Inks
        } else {
            Colours::Plain
        },
        short: short || seen < ids.len(),
    })
}
