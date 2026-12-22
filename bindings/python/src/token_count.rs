//! Count the ordinary o200k tokens of structured text. A table or an evidence
//! packet repeats the same words and punctuation around different numbers.
//! Cache the counts of complete regex matches for this document or table only.
//! BPE never merges across those boundaries. The tokenizer itself measures
//! each unfamiliar piece.
use pyo3::{exceptions::PyValueError, prelude::*};
use regex_syntax::hir::{Class, HirKind};
use std::{collections::HashMap, sync::OnceLock};
use tiktoken_rs::o200k_base_singleton;

// Bound stored text independently of the input. A miss always uses the
// ordinary tokenizer, including when a document has filled the cache.
const KEY: usize = 96;
const ENTRIES: usize = 8192;

#[derive(Default)]
#[pyclass(module = "doctwill._native", name = "_TokenCounter")]
pub(super) struct Counter {
    counts: HashMap<String, usize>,
    rows: HashMap<Box<str>, usize>,
    retained: usize,
}

#[pymethods]
impl Counter {
    #[new]
    fn new() -> Self {
        Self::default()
    }

    fn __call__(&mut self, py: Python<'_>, text: &str) -> PyResult<usize> {
        py.detach(|| self.rows.get(text).copied().or_else(|| self.tokens(text)))
            .ok_or_else(|| PyValueError::new_err("Cannot tokenize this input"))
    }

    /// Whether the text fits. A text that cannot be measured does not.
    fn proves_fit(&mut self, py: Python<'_>, text: &str, limit: usize) -> bool {
        py.detach(|| self.within(text, limit) == Some(true))
    }

    fn fits(&mut self, py: Python<'_>, text: &str, limit: usize) -> PyResult<bool> {
        py.detach(|| self.within(text, limit))
            .ok_or_else(|| PyValueError::new_err("Cannot tokenize this input"))
    }
}

impl Counter {
    /// Whether the text has no more tokens than this. A large program can be far beyond a budget,
    /// and most packets are far below it, so the count ends where the answer is certain.
    fn within(&mut self, text: &str, limit: usize) -> Option<bool> {
        // No token is shorter than a byte.
        if text.len() <= limit {
            return Some(true);
        }
        doctwill::quietly(|| {
            let (mut rest, mut total) = (text, 0);
            while !rest.is_empty() && total <= limit && total + rest.len() > limit {
                let (size, count) = self.next(rest);
                (rest, total) = (&rest[size..], total + count);
            }
            total <= limit
        })
        .ok()
    }

    /// A row measured while cutting a table will be measured again when
    /// checking whether two passages fit together. Retain exact matches
    /// only. Never reuse a whole-row count for a fragment, or across a
    /// line break where ingestion charges one token regardless of BPE.
    pub(super) fn table(&mut self, text: &str) -> usize {
        if let Some(&n) = self.rows.get(text) {
            return n;
        }
        let Some(n) = self.tokens(text) else {
            return text.len();
        };
        // Bound both the storage for strings and the number of entries.
        if self.rows.len() < 65536
            && text.len() <= (32 << 20) - self.retained
            && !text.contains('\n')
        {
            self.retained += text.len();
            self.rows.insert(text.into(), n);
        }
        n
    }

    pub(super) fn tokens(&mut self, text: &str) -> Option<usize> {
        doctwill::quietly(|| {
            let (mut rest, mut total) = (text, 0);
            while !rest.is_empty() {
                let (size, count) = self.next(rest);
                (rest, total) = (&rest[size..], total + count);
            }
            total
        })
        .ok()
    }

    /// The bytes and the tokens of the first piece of a text, or of all digits at its start.
    fn next(&mut self, text: &str) -> (usize, usize) {
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        // The o200k vocabulary has every one-, two- and three-digit ASCII number. Its numeric
        // pattern takes three at a time. Digits of other scripts join those before them.
        if digits > 0 && kind(text, digits).0 & NUMBER == 0 {
            return (digits, digits.div_ceil(3));
        }
        let piece = &text[..boundary(text)];
        if piece.len() == 1 {
            return (1, 1);
        }
        let known = (piece.len() <= KEY).then(|| self.counts.get(piece).copied());
        let count = known.flatten().unwrap_or_else(|| {
            let count = o200k_base_singleton().count_ordinary(piece);
            if known.is_some() && self.counts.len() < ENTRIES {
                self.counts.insert(piece.to_owned(), count);
            }
            count
        });
        (piece.len(), count)
    }
}

// What the pattern of o200k asks about a character. One without any of these is a sign.
/// `[\p{Lu}\p{Lt}\p{Lm}\p{Lo}\p{M}]`: the first part of a word.
const UPPER: u8 = 1;
/// `[\p{Ll}\p{Lm}\p{Lo}\p{M}]`: the second part.
const LOWER: u8 = 2;
const LETTER: u8 = 4;
const NUMBER: u8 = 8;
const SPACE: u8 = 16;

const ASCII: [u8; 128] = {
    let mut kinds = [0; 128];
    let mut at = 0;
    while at < 128 {
        kinds[at] = match at as u8 {
            b'A'..=b'Z' => UPPER | LETTER,
            b'a'..=b'z' => LOWER | LETTER,
            b'0'..=b'9' => NUMBER,
            b' ' | b'\t'..=b'\r' => SPACE,
            _ => 0,
        };
        at += 1;
    }
    kinds
};

/// The kinds of all characters, as the regular expressions of the tokenizer know them.
fn kinds() -> &'static [u8] {
    static KINDS: OnceLock<Vec<u8>> = OnceLock::new();
    KINDS.get_or_init(|| {
        let classes = [
            (r"[\p{Lu}\p{Lt}]", UPPER | LETTER),
            (r"\p{Ll}", LOWER | LETTER),
            (r"[\p{Lm}\p{Lo}]", UPPER | LOWER | LETTER),
            (r"\p{M}", UPPER | LOWER),
            (r"\p{N}", NUMBER),
            (r"\s", SPACE),
        ];
        let mut kinds = vec![0; char::MAX as usize + 1];
        for (class, kind) in classes {
            let class = regex_syntax::parse(class).expect("a class of characters");
            let HirKind::Class(Class::Unicode(class)) = class.kind() else {
                unreachable!("a class of characters");
            };
            for range in class.ranges() {
                kinds[range.start() as usize..=range.end() as usize].fill(kind);
            }
        }
        kinds
    })
}

/// The kind of the character at a place and its length. Behind the text there is a sign of no length.
fn kind(text: &str, at: usize) -> (u8, usize) {
    match text.as_bytes().get(at) {
        Some(&byte) if byte.is_ascii() => (ASCII[usize::from(byte)], 1),
        Some(_) => {
            let c = text[at..].chars().next().expect("a character");
            (kinds()[c as usize], c.len_utf8())
        }
        None => (0, 0),
    }
}

/// The end of the characters from here on that all have one of these kinds.
fn run(text: &str, mut at: usize, kinds: u8) -> usize {
    loop {
        match kind(text, at) {
            (kind, size) if kind & kinds != 0 => at += size,
            _ => return at,
        }
    }
}

/// The end of a word that starts here, capitals and then small letters, and that of its capitals.
/// Letters without case and combining marks stand for both.
fn word(text: &str, from: usize) -> (Option<usize>, usize) {
    let (mut at, mut both) = (from, None);
    loop {
        let (kind, size) = kind(text, at);
        if kind & UPPER == 0 {
            break;
        }
        at += size;
        if kind & LOWER != 0 {
            both = Some(at);
        }
    }
    let end = run(text, at, LOWER);
    // Without small letters the capitals give back what they took, up to one that can stand for both.
    (if end > at { Some(end) } else { both }, at)
}

/// Length of the first match of tiktoken-rs's O200K_BASE_PAT_STR. Order matters: a single
/// punctuation mark can start a word, whereas a run of marks belongs together.
fn boundary(text: &str) -> usize {
    let bytes = text.as_bytes();
    let line = |at: usize| matches!(bytes.get(at), Some(b'\r' | b'\n'));
    let (first, size) = kind(text, 0);
    if first & NUMBER != 0 {
        return (1..3).fold(size, |end, _| match kind(text, end) {
            (kind, size) if kind & NUMBER != 0 => end + size,
            _ => end,
        });
    }
    if !line(0) {
        // Anything but a letter can stand before a word. A mark is also a word of its own, and that
        // goes before capitals alone.
        let prefix = if first & LETTER == 0 { size } else { 0 };
        let (whole, capitals) = word(text, prefix);
        let mark = prefix > 0 && first & UPPER != 0;
        let end = whole.unwrap_or(if mark { size } else { capitals });
        if end > prefix || mark {
            return end + suffix(&text[end..]);
        }
    }
    let start = usize::from(bytes[0] == b' ');
    let mut end = start;
    loop {
        match kind(text, end) {
            (kind, size) if size > 0 && kind & (SPACE | LETTER | NUMBER) == 0 => end += size,
            _ => break,
        }
    }
    if end > start {
        while line(end) || bytes.get(end) == Some(&b'/') {
            end += 1;
        }
        return end;
    }
    // A whitespace run ends at its last line break. Otherwise it leaves
    // one space for the following word when the run has more than one.
    let end = run(text, 0, SPACE);
    let space = &text[..end];
    if let Some(last) = space.rfind(['\r', '\n']) {
        return last + 1;
    }
    let last = space.chars().next_back().map_or(0, char::len_utf8);
    if end < text.len() && end > last {
        end - last
    } else {
        end
    }
}

/// Length of `'s`, `'t`, `'re`, `'ve`, `'m`, `'ll` or `'d` in any case at the start of a text.
fn suffix(text: &str) -> usize {
    let Some(rest) = text.strip_prefix('\'') else {
        return 0;
    };
    // Without regard to case the long s is an s.
    if rest.starts_with('\u{17f}') {
        return 1 + '\u{17f}'.len_utf8();
    }
    let ends = ["s", "t", "re", "ve", "m", "ll", "d"];
    let end = ends.iter().find(|end| {
        (rest.as_bytes().get(..end.len())).is_some_and(|b| b.eq_ignore_ascii_case(end.as_bytes()))
    });
    end.map_or(0, |end| 1 + end.len())
}
