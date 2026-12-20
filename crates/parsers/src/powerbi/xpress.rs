//! Safe Rust decoding of the XPress9 block stream, following Microsoft's
//! Xpress9DecHuffman.c, Xpress9DecLz77.c, Xpress9Lz77Dec.i and Xpress9Misc.c
//! in Extensible-Storage-Engine/dev/ese/src/_xpress9 (MIT, Microsoft
//! Corporation, see THIRD-PARTY-NOTICES.txt). The surrounding size pairs
//! are Power BI's. An entire backup shares one history window.
/*
MIT License

Copyright (c) Microsoft Corporation.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE
*/
use doctwill_core::{Error, Result, cancel, invalid};
use std::io::Read;

fn bad() -> Error {
    invalid("invalid Power BI XPress9 stream")
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    end: usize,
}

impl Bits<'_> {
    // At most 24 bits plus an alignment of 0..7. Padding a peek at
    // the final byte does not make any additional bits consumable.
    fn peek(&self) -> usize {
        let p = self.at / 8;
        let mut bytes = [0u8; 4];
        let rest = &self.data[p..];
        let n = rest.len().min(4);
        bytes[..n].copy_from_slice(&rest[..n]);
        (u32::from_le_bytes(bytes) >> (self.at % 8)) as usize
    }

    fn get(&mut self, n: usize) -> Result<usize> {
        if n > 24 || n > self.end - self.at {
            return Err(bad());
        }
        let value = self.peek() & ((1 << n) - 1);
        self.at += n;
        Ok(value)
    }

    fn distance(&mut self, n: usize) -> Result<usize> {
        let low = self.get(n)?;
        Ok((1 << n) + low)
    }
}

// Canonical Huffman code, MSB of each code first in a low-bit-first
// stream. Use a 10-bit lookup for short codes and counts for long ones.
const MAX: usize = 27;
struct Codes {
    quick: Vec<u16>,
    first: [usize; MAX + 1],
    start: [usize; MAX + 2],
    symbols: Vec<usize>,
}
impl Codes {
    fn build(lengths: &[usize]) -> Result<Self> {
        let mut code = Self {
            quick: vec![0; 1024],
            first: [0; MAX + 1],
            start: [0; MAX + 2],
            symbols: Vec::new(),
        };
        let mut prefix = 0;
        for width in 1..=MAX {
            prefix *= 2;
            code.first[width] = prefix;
            code.start[width] = code.symbols.len();
            for (symbol, &n) in lengths.iter().enumerate() {
                if n != width {
                    continue;
                }
                if prefix >= 1 << width {
                    return Err(bad());
                }
                if width <= 10 {
                    let offset = prefix.reverse_bits() >> (usize::BITS as usize - width);
                    for slot in code.quick[offset..].iter_mut().step_by(1 << width) {
                        *slot = ((symbol << 4) | width) as u16;
                    }
                }
                code.symbols.push(symbol);
                prefix += 1;
            }
        }
        if prefix != 1 << MAX {
            return Err(bad());
        }
        code.start[MAX + 1] = code.symbols.len();
        Ok(code)
    }

    fn next(&self, bits: &mut Bits<'_>) -> Result<usize> {
        let hit = self.quick[bits.peek() & 1023] as usize;
        let n = hit & 15;
        if n > bits.end - bits.at {
            return Err(bad());
        }
        if n != 0 {
            bits.at += n;
            return Ok(hit >> 4);
        }
        let mut word = bits.get(10)?.reverse_bits() >> (usize::BITS - 10);
        for n in 11..=MAX {
            word = word * 2 + bits.get(1)?;
            if let Some(index) = word.checked_sub(self.first[n])
                && index < self.start[n + 1] - self.start[n]
            {
                return Ok(self.symbols[self.start[n] + index]);
            }
        }
        Err(bad())
    }

    fn read(bits: &mut Bits<'_>, size: usize) -> Result<Self> {
        let mut lengths = vec![0; size];
        match bits.get(3)? {
            0 => {
                let n = size.ilog2() as usize;
                let cut = (2 << n) - size;
                lengths[..cut].fill(n);
                lengths[cut..].fill(n + 1);
                return Self::build(&lengths);
            }
            1 => (),
            _ => return Err(bad()),
        }
        let mut small = [0; 33];
        let mut previous = 4;
        for n in &mut small {
            if bits.get(1)? != 0 {
                let raw = bits.get(3)?;
                previous = raw + usize::from(raw >= previous);
            }
            *n = previous;
        }
        let alphabet = Self::build(&small)?;
        previous = 8;
        let mut at = 0;
        while at < size {
            let n = match alphabet.next(bits)? {
                n @ 0..=MAX => n,
                28 => {
                    at = (at + 16) & !15;
                    continue;
                }
                29 => {
                    let mut n = bits.get(2)? + 5;
                    if n == 8 {
                        loop {
                            let extra = bits.get(3)?;
                            n += extra;
                            if n > 16 {
                                return Err(bad());
                            }
                            if extra != 7 {
                                break;
                            }
                        }
                    }
                    if at / 16 != (at + n) / 16 {
                        return Err(bad());
                    }
                    at += n;
                    continue;
                }
                30 => previous,
                n @ (31 | 32) if at >= 16 => {
                    let value = lengths[at - 16] + (n - 31);
                    if value == 0 || value > MAX {
                        return Err(bad());
                    }
                    value
                }
                _ => return Err(bad()),
            };
            lengths[at] = n;
            if n != 0 {
                previous = n;
            }
            at += 1;
        }
        Self::build(&lengths)
    }
}

fn crc(data: &[u8]) -> u32 {
    let mut v = !0u32;
    for &byte in data {
        v ^= u32::from(byte);
        for _ in 0..8 {
            v = (v >> 1) ^ if v & 1 == 0 { 0 } else { 0x82f63b78 };
        }
    }
    !v
}

fn block(bytes: &[u8], flags: usize, nbits: usize, out: &mut Vec<u8>, end: usize) -> Result<()> {
    let window = 16 + ((flags >> 13) & 7);
    let count = ((flags >> 16) & 3) * 2;
    if count > 4 || flags >> 20 != 0 {
        return Err(bad());
    }
    let mut bits = Bits {
        data: bytes,
        at: 256,
        end: nbits,
    };
    let mut recent = [0usize; 4];
    let mut after_match = count > 0 && bits.get(1)? != 0;
    for d in &mut recent[..count] {
        let n = bits.get(5)?;
        if n >= window {
            return Err(bad());
        }
        *d = bits.distance(n)?;
    }
    let symbols = Codes::read(&mut bits, 704)?;
    let lengths = Codes::read(&mut bits, 256)?;
    if bits.at != 256 + (flags & 8191) {
        return Err(bad());
    }
    while out.len() < end {
        let symbol = symbols.next(&mut bits)?;
        if symbol < 256 {
            out.push(symbol as u8);
            after_match = false;
            continue;
        }
        let offset = (symbol - 256) >> 4;
        let mut len = symbol & 15;
        if len == 15 {
            let long = lengths.next(&mut bits)?;
            len += if long < 232 {
                long
            } else {
                231 + bits.distance(long - 232)?
            };
        }
        let distance = if offset < count {
            len += 2 + ((flags >> 19) & 1);
            let index = offset + usize::from(after_match);
            if index >= count {
                return Err(bad());
            }
            recent[..=index].rotate_right(1);
            recent[0]
        } else {
            len += 3 + ((flags >> 18) & 1);
            if offset - count >= window {
                return Err(bad());
            }
            let d = bits.distance(offset - count)?;
            recent.rotate_right(1);
            recent[0] = d;
            d
        };
        if distance == 0 || distance > out.len() || len > end - out.len() {
            return Err(bad());
        }
        after_match = true;
        // Copies may overlap, including a run of one repeated byte.
        for _ in 0..len {
            out.push(out[out.len() - distance]);
        }
    }
    if bits.at != bits.end {
        return Err(bad());
    }
    Ok(())
}

fn word(data: &[u8], offset: usize) -> Result<usize> {
    let bytes = data.get(offset..offset + 4).ok_or_else(bad)?;
    Ok(u32::from_le_bytes(bytes.try_into().map_err(invalid)?) as usize)
}

/// Blocks share only the history window. Deliver each new span once,
/// keeping the last window for the next block's distance references.
pub(super) fn stream(
    mut input: impl Read,
    mut left: usize,
    limit: usize,
    mut accept: impl FnMut(usize, &[u8]) -> Result<()>,
) -> Result<usize> {
    let mut history = Vec::new();
    let mut bytes = Vec::new();
    let mut index = 0;
    let mut session = None;
    let mut written = 0usize;
    while left != 0 {
        cancel::check()?;
        let mut header = [0; 40];
        input.read_exact(&mut header).map_err(|_| bad())?;
        let raw = word(&header, 0)?;
        let length = word(&header, 4)?;
        let end = written.checked_add(raw).ok_or_else(bad)?;
        if end > limit {
            return Err(Error::Limit("max_archive_bytes", limit));
        }
        // The format permits windows up to 2^23. Even all 27-bit
        // literals with both tables cannot exceed this payload bound.
        if raw == 0
            || raw > 2 << 20
            || (length != left.saturating_sub(8) && raw != 2 << 20)
            || length < 32
            || length > left.saturating_sub(8)
            || length > 1056 + 4 * raw
        {
            return Err(bad());
        }
        let h = &header[8..];
        let bits = word(h, 8)?;
        let flags = word(h, 12)?;
        let identity = (word(h, 20)?, flags >> 13);
        if word(h, 0)? != 0x4e86d72a
            || word(h, 4)? != raw
            || bits <= 256
            || bits.div_ceil(8) != length
            || word(h, 16)? != 0
            || word(h, 24)? != index
            || crc(&h[..28]) as usize != word(h, 28)?
            || session.is_some_and(|old| old != identity)
        {
            return Err(bad());
        }
        session = Some(identity);
        bytes.resize(length, 0);
        bytes[..32].copy_from_slice(h);
        input.read_exact(&mut bytes[32..]).map_err(|_| bad())?;
        let offset = history.len();
        history.try_reserve(raw).map_err(invalid)?;
        block(&bytes, flags, bits, &mut history, offset + raw)?;
        accept(written, &history[offset..])?;
        // Keep the shared history bounded across full-size blocks.
        let window = 1usize << (16 + ((flags >> 13) & 7));
        if history.len() >= window * 2 {
            let start = history.len() - window;
            history.copy_within(start.., 0);
            history.truncate(window);
        }
        written = end;
        index += 1;
        left -= 8 + length;
    }
    if written == 0 {
        return Err(bad());
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn unpack(data: &[u8], limit: usize) -> Result<Vec<u8>> {
        let mut result = Vec::new();
        stream(data, data.len(), limit, |_, part| {
            result.extend_from_slice(part);
            Ok(())
        })?;
        Ok(result)
    }

    fn sample() -> Vec<u8> {
        // Two fixed tables then a nine-bit literal A.
        let mut data = Vec::new();
        for val in [1u32, 34, 0x4e86d72a, 1, 271, 6, 0, 33, 0] {
            data.extend(val.to_le_bytes());
        }
        data.extend(crc(&data[8..]).to_le_bytes());
        data.extend(((65u16.reverse_bits() >> 7) << 6).to_le_bytes());
        data
    }
    #[test]
    fn a_short_block_can_only_end_the_stream() {
        let mut data = sample();
        let mut second = sample();
        second[32..36].copy_from_slice(&1u32.to_le_bytes());
        let checksum = crc(&second[8..36]).to_le_bytes();
        second[36..40].copy_from_slice(&checksum);
        data.extend(second);
        assert!(unpack(&data, 2).is_err());
    }

    #[test]
    fn bounds_signatures_and_tables() {
        let data = sample();
        assert_eq!(unpack(&data, 1).unwrap(), b"A");
        for n in 0..data.len() {
            assert!(unpack(&data[..n], 1).is_err());
        }
        for at in [0, 4, 8, 17, 29, 34, 40] {
            let mut corrupt = data.clone();
            corrupt[at] ^= 0xff;
            assert!(unpack(&corrupt, 1).is_err());
        }
        assert!(matches!(unpack(&data, 0), Err(Error::Limit(..))));
        assert!(Codes::build(&[1, 1, 1]).is_err());
    }
}
