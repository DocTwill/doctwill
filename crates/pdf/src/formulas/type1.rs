//! How far the glyphs of a Type 1 font program reach (Adobe Type 1 Font Format).
use memchr::memmem;
use std::collections::HashMap;
use std::ops::Range;

/// The most operators that one glyph may run, and the deepest call.
const STEPS: usize = 20_000;
const DEPTH: usize = 10;

#[derive(Debug)]
pub(super) struct Type1 {
    /// The names of the glyphs by the code that the program gives them.
    pub names: HashMap<u8, String>,
    /// The private part, and in it the glyphs and the pieces that they share.
    data: Vec<u8>,
    glyphs: HashMap<String, Range<usize>>,
    pieces: HashMap<usize, Range<usize>>,
    /// The random bytes before each of them.
    skip: usize,
    /// The size of a unit of the outlines.
    unit: f32,
    /// Whether its letters lean to the right.
    pub slanted: bool,
}

fn decrypt(data: &[u8], mut key: u16) -> impl Iterator<Item = u8> + '_ {
    data.iter().map(move |&byte| {
        let plain = byte ^ (key >> 8) as u8;
        key = u16::from(byte)
            .wrapping_add(key)
            .wrapping_mul(52845)
            .wrapping_add(22719);
        plain
    })
}

/// The words of a program in PostScript.
struct Words<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Words<'a> {
    fn next(&mut self) -> Option<&'a [u8]> {
        let white = |b: &u8| b.is_ascii_whitespace() || *b == 0;
        while self.data.get(self.at).is_some_and(white) {
            self.at += 1;
        }
        let start = self.at;
        self.data.get(start)?;
        self.at += 1;
        let more = |b: &u8| !white(b) && !matches!(b, b'/' | b'[' | b']' | b'{' | b'}' | b'(');
        while self.data.get(self.at).is_some_and(more) {
            self.at += 1;
        }
        Some(&self.data[start..self.at])
    }

    fn number(&mut self) -> Option<usize> {
        std::str::from_utf8(self.next()?).ok()?.parse().ok()
    }

    /// The bytes after a length and the word that reads them.
    fn bytes(&mut self) -> Option<Range<usize>> {
        let length = self.number()?;
        self.next()?;
        let start = self.at + 1;
        let end = start.checked_add(length)?;
        self.data.get(start..end)?;
        self.at = end;
        Some(start..end)
    }
}

impl Type1 {
    pub fn read(program: &[u8]) -> Option<Self> {
        let start = memmem::find(program, b"eexec")? + 5;
        let (head, rest) = program.split_at(start);
        let white = rest.iter().take_while(|b| b.is_ascii_whitespace()).count();
        let rest = &rest[white..];
        let hex = rest.len() > 4 && rest[..4].iter().all(u8::is_ascii_hexdigit);
        let data: Vec<u8> = match hex {
            true => {
                let digit = |b: &u8| char::from(*b).to_digit(16).map(|d| d as u8);
                let digits: Vec<u8> = rest.iter().filter_map(digit).collect();
                let bytes: Vec<u8> = digits
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|d| d[0] << 4 | d[1])
                    .collect();
                decrypt(&bytes, 55665).skip(4).collect()
            }
            false => decrypt(rest, 55665).skip(4).collect(),
        };
        let after = |key: &[u8]| {
            let at = memmem::find(&data, key)? + key.len();
            Some(Words { data: &data, at })
        };
        let skip = after(b"/lenIV").and_then(|mut words| words.number());
        let mut pieces = HashMap::new();
        if let Some(mut words) = after(b"/Subrs") {
            while let Some(word) = words.next() {
                if word == b"dup" {
                    let Some(number) = words.number() else { break };
                    let Some(bytes) = words.bytes() else { break };
                    pieces.insert(number, bytes);
                } else if word.starts_with(b"/") {
                    break;
                }
            }
        }
        let mut glyphs = HashMap::new();
        let mut words = after(b"/CharStrings")?;
        while let Some(word) = words.next() {
            if let Some(name) = word.strip_prefix(b"/") {
                let Some(bytes) = words.bytes() else { break };
                glyphs.insert(String::from_utf8_lossy(name).into_owned(), bytes);
            } else if word == b"end" {
                break;
            }
        }
        let unit = memmem::find(head, b"/FontMatrix").and_then(|at| {
            let mut words = Words { data: head, at };
            words.at += b"/FontMatrix".len();
            let mut word = words.next()?;
            if matches!(word, b"[" | b"{") {
                word = words.next()?;
            }
            let word = word.strip_prefix(b"[").unwrap_or(word);
            std::str::from_utf8(word).ok()?.parse::<f32>().ok()
        });
        let names = names(head);
        let angle = memmem::find(head, b"/ItalicAngle").and_then(|at| {
            let mut words = Words { data: head, at };
            words.at += b"/ItalicAngle".len();
            std::str::from_utf8(words.next()?).ok()?.parse::<f32>().ok()
        });
        (!glyphs.is_empty()).then_some(Self {
            // Italic letters lean by 8 to 20 degrees.
            slanted: angle.is_some_and(|angle| (-45.0..-4.0).contains(&angle)),
            names,
            data,
            glyphs,
            pieces,
            skip: skip.unwrap_or(4).min(16),
            unit: unit
                .filter(|unit| *unit > 1e-6 && *unit < 1.0)
                .unwrap_or(0.001),
        })
    }

    /// Left, bottom, right and top of a glyph, for a font of size one. `None`
    /// for a glyph without ink.
    pub fn ink(&self, name: &str) -> Option<[f32; 4]> {
        let mut pen = Pen {
            font: self,
            at: [0.0; 2],
            ink: [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
            stack: Vec::new(),
            others: Vec::new(),
            bend: None,
            left: STEPS,
        };
        pen.run(self.glyphs.get(name)?, 0)?;
        let ink = pen.ink;
        (ink[0] <= ink[2]).then(|| ink.map(|v| v * self.unit))
    }
}

/// The encoding that the program gives itself.
fn names(head: &[u8]) -> HashMap<u8, String> {
    let mut found = HashMap::new();
    let Some(start) = memmem::find(head, b"/Encoding") else {
        return found;
    };
    let mut words = Words {
        data: head,
        at: start + 9,
    };
    while let Some(word) = words.next() {
        match word {
            b"dup" => {
                let code = words.number().and_then(|code| u8::try_from(code).ok());
                let name = words.next().and_then(|name| name.strip_prefix(b"/"));
                if let (Some(code), Some(name)) = (code, name) {
                    if name != b".notdef" {
                        found.insert(code, String::from_utf8_lossy(name).into_owned());
                    }
                }
            }
            b"def" | b"readonly" | b"StandardEncoding" => break,
            _ => {}
        }
    }
    found
}

/// Follows an outline.
struct Pen<'a> {
    font: &'a Type1,
    at: [f32; 2],
    ink: [f32; 4],
    stack: Vec<f32>,
    /// What a procedure of the program gives back.
    others: Vec<f32>,
    /// How many points of a flat curve were given.
    bend: Option<usize>,
    left: usize,
}

impl Pen<'_> {
    fn step(&mut self, x: f32, y: f32) {
        self.at[0] += x;
        self.at[1] += y;
    }

    fn mark(&mut self) {
        let [x, y] = self.at;
        let ink = &mut self.ink;
        *ink = [ink[0].min(x), ink[1].min(y), ink[2].max(x), ink[3].max(y)];
    }

    fn line(&mut self, x: f32, y: f32) {
        self.mark();
        self.step(x, y);
        self.mark();
    }

    fn curve(&mut self, [a, b, c, d, e, f]: [f32; 6]) {
        self.line(a, b);
        self.line(c, d);
        self.line(e, f);
    }

    /// The last operands.
    fn take<const N: usize>(&mut self) -> Option<[f32; N]> {
        let from = self.stack.len().checked_sub(N)?;
        let found = std::array::from_fn(|i| self.stack[from + i]);
        self.stack.clear();
        Some(found)
    }

    /// `Some(true)` at the end of the glyph.
    fn run(&mut self, bytes: &Range<usize>, depth: usize) -> Option<bool> {
        if depth > DEPTH {
            return None;
        }
        let font = self.font;
        let mut codes = decrypt(font.data.get(bytes.clone())?, 4330).skip(font.skip);
        while let Some(code) = codes.next() {
            self.left = self.left.checked_sub(1)?;
            let mut byte = || codes.next().map(f32::from);
            let value = match code {
                32..=246 => f32::from(code) - 139.0,
                247..=250 => (f32::from(code) - 247.0) * 256.0 + byte()? + 108.0,
                251..=254 => (251.0 - f32::from(code)) * 256.0 - byte()? - 108.0,
                255 => {
                    let bytes = [codes.next()?, codes.next()?, codes.next()?, codes.next()?];
                    i32::from_be_bytes(bytes) as f32
                }
                _ => {
                    let code = match code {
                        12 => 32 + u16::from(codes.next()?),
                        code => code.into(),
                    };
                    match self.apply(code, depth)? {
                        true => return Some(true),
                        false if code == 11 => return Some(false),
                        false => continue,
                    }
                }
            };
            if self.stack.len() >= 64 {
                return None;
            }
            self.stack.push(value);
        }
        Some(false)
    }

    /// `Some(true)` at the end of the glyph.
    fn apply(&mut self, code: u16, depth: usize) -> Option<bool> {
        match code {
            // hsbw, sbw
            13 => {
                let [x, _] = self.take()?;
                self.at = [x, 0.0];
            }
            39 => {
                let [x, y, _, _] = self.take()?;
                self.at = [x, y];
            }
            4 => {
                let [y] = self.take()?;
                self.step(0.0, y);
            }
            21 => {
                let [x, y] = self.take()?;
                self.step(x, y);
            }
            22 => {
                let [x] = self.take()?;
                self.step(x, 0.0);
            }
            5 => {
                let [x, y] = self.take()?;
                self.line(x, y);
            }
            6 => {
                let [x] = self.take()?;
                self.line(x, 0.0);
            }
            7 => {
                let [y] = self.take()?;
                self.line(0.0, y);
            }
            8 => {
                let points = self.take()?;
                self.curve(points);
            }
            30 => {
                let [b, c, d, e] = self.take()?;
                self.curve([0.0, b, c, d, e, 0.0]);
            }
            31 => {
                let [a, c, d, f] = self.take()?;
                self.curve([a, 0.0, c, d, 0.0, f]);
            }
            10 => {
                let number = self.stack.pop()?;
                let piece = self.font.pieces.get(&(number as usize))?;
                return self.run(piece, depth + 1);
            }
            // return
            11 => {}
            // div
            44 => {
                let (b, a) = (self.stack.pop()?, self.stack.pop()?);
                self.stack.push(if b != 0.0 { a / b } else { 0.0 });
            }
            // callothersubr
            48 => {
                let (number, count) = (self.stack.pop()?, self.stack.pop()?);
                let from = self.stack.len().checked_sub(count as usize)?;
                self.others = self.stack.split_off(from);
                match number as i32 {
                    0 => self.bend = None,
                    1 => self.bend = Some(0),
                    2 => {
                        if let Some(count) = &mut self.bend {
                            *count += 1;
                            // The first is no point of the curve.
                            if *count > 1 {
                                self.mark();
                            }
                        }
                    }
                    3 => self.others = vec![3.0],
                    _ => {}
                }
            }
            // pop
            49 => {
                let value = self.others.pop().unwrap_or(0.0);
                self.stack.push(value);
            }
            // endchar
            14 => return Some(true),
            // seac
            38 => return None,
            // closepath, the hints and the rest
            _ => self.stack.clear(),
        }
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encrypt(data: &[u8], mut key: u16) -> Vec<u8> {
        let cipher = data.iter().map(|&byte| {
            let cipher = byte ^ (key >> 8) as u8;
            key = u16::from(cipher)
                .wrapping_add(key)
                .wrapping_mul(52845)
                .wrapping_add(22719);
            cipher
        });
        cipher.collect()
    }

    fn program(glyph: &[u8]) -> Vec<u8> {
        let glyph = encrypt(&[&[0; 4], glyph].concat(), 4330);
        let mut inner = b"0000dup /Private 8 dict dup begin /lenIV 4 def\n".to_vec();
        inner.extend(b"2 index /CharStrings 1 dict dup begin\n/bar ");
        inner.extend(format!("{} RD ", glyph.len()).bytes());
        inner.extend(&glyph);
        inner.extend(b" ND\nend\n");
        let mut out =
            b"%!PS-AdobeFont-1.0\n/FontMatrix [0.001 0 0 0.001 0 0] readonly def\n".to_vec();
        out.extend(b"/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\n");
        out.extend(b"dup 106 /bar put\nreadonly def\ncurrentfile eexec\n");
        out.extend(encrypt(&inner, 55665));
        out
    }

    #[test]
    fn the_extent_and_the_name_of_a_glyph_come_from_the_program() {
        // 100 600 hsbw  50 -250 rmoveto  40 hlineto  1000 vlineto  endchar
        let number = |v: i32| [&[255u8][..], &v.to_be_bytes()].concat();
        let mut glyph = Vec::new();
        let code = [
            (vec![100, 600], 13),
            (vec![50, -250], 21),
            (vec![40], 6),
            (vec![1000], 7),
            (vec![], 14),
        ];
        for (values, op) in code {
            values.iter().for_each(|v| glyph.extend(number(*v)));
            glyph.push(op);
        }
        let font = Type1::read(&program(&glyph)).unwrap();
        assert_eq!(font.names[&106], "bar");
        let ink = font.ink("bar").unwrap().map(|v| (v * 1000.0).round());
        assert_eq!(ink, [150.0, -250.0, 190.0, 750.0]);
        assert_eq!(font.ink("other"), None);
    }

    #[test]
    fn a_damaged_program_gives_no_extent() {
        assert!(Type1::read(b"eexec").is_none());
        // A piece that calls nothing, and a stack that never ends.
        let font = Type1::read(&program(&[139 + 9, 10])).unwrap();
        assert_eq!(font.ink("bar"), None);
        let font = Type1::read(&program(&[139; 100])).unwrap();
        assert_eq!(font.ink("bar"), None);
    }
}
