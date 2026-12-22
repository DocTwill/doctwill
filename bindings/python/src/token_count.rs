//! Count the ordinary o200k tokens of structured text. A table or an evidence
//! packet repeats the same words and punctuation around different numbers.
//! Cache the counts of complete regex matches for this document or table only.
//! BPE never merges across those boundaries. The tokenizer itself measures
//! each unfamiliar piece and handles all non-ASCII input.
use pyo3::{exceptions::PyValueError, prelude::*};
use std::collections::HashMap;
use tiktoken_rs::o200k_base_singleton;

// Bound stored text independently of the input. A miss always uses the
// ordinary tokenizer, including when a document has filled the cache.
const KEY: usize = 32;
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

    /// Bound the token count by counting just the certain ASCII pieces.
    fn proves_fit(&mut self, py: Python<'_>, text: &str, limit: usize) -> bool {
        py.detach(|| self.bounds(text, limit) == Some(true))
    }

    /// Single-line serialized packets use the ordinary count. Large programs
    /// can exceed the budget on their ASCII fields alone.
    fn fits(&mut self, py: Python<'_>, text: &str, limit: usize) -> PyResult<bool> {
        py.detach(|| {
            self.bounds(text, limit)
                .or_else(|| self.tokens(text).map(|n| n <= limit))
        })
        .ok_or_else(|| PyValueError::new_err("Cannot tokenize this input"))
    }
}

impl Counter {
    fn bounds(&mut self, text: &str, limit: usize) -> Option<bool> {
        let bytes = text.as_bytes();
        if bytes.len() <= limit {
            return Some(true);
        }
        // Only count complete o200k regex matches. ASCII numbers do not
        // join non-digits. A space after a non-space starts a new piece.
        // Never cut after whitespace: its last character can be a prefix
        // of the next match. Charge the rest zero to one token per byte.
        let (mut low, mut high) = (0, bytes.len());
        let mut include = |part: &str| {
            let n = self.tokens(part)?;
            low += n;
            high -= part.len() - n;
            if low > limit {
                Some(false)
            } else if high <= limit {
                Some(true)
            } else {
                None
            }
        };
        let mut start = 0;
        let mut cut = 0;
        let mut ascii = true;
        for (i, &b) in bytes.iter().enumerate() {
            if !b.is_ascii() {
                if ascii {
                    if let Some(fits) = include(&text[start..cut]) {
                        return Some(fits);
                    }
                    ascii = false;
                }
            } else if i > 0 && bytes[i - 1].is_ascii() {
                let prev = bytes[i - 1];
                if !space(prev) && (prev.is_ascii_digit() != b.is_ascii_digit() || b == b' ') {
                    cut = i;
                    if !ascii {
                        start = i;
                        ascii = true;
                    }
                }
            }
        }
        if ascii { include(&text[start..]) } else { None }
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
        if !text.is_ascii() {
            return super::tokens(text);
        }
        doctwill::quietly(|| {
            let mut rest = text;
            let mut total = 0;
            while let Some(&first) = rest.as_bytes().first() {
                if first.is_ascii_digit() {
                    // The o200k vocabulary has every one-, two- and three-digit
                    // ASCII number. Its numeric pattern takes three at a time.
                    let n = rest.bytes().take_while(u8::is_ascii_digit).count();
                    total += n.div_ceil(3);
                    rest = &rest[n..];
                    continue;
                }
                let (piece, more) = rest.split_at(boundary(rest.as_bytes()));
                rest = more;
                if piece.len() == 1 {
                    total += 1;
                } else if let Some(count) = self.counts.get(piece) {
                    total += count;
                } else {
                    let count = o200k_base_singleton().count_ordinary(piece);
                    if piece.len() <= KEY && self.counts.len() < ENTRIES {
                        self.counts.insert(piece.to_owned(), count);
                    }
                    total += count;
                }
            }
            total
        })
        .ok()
    }
}

fn space(byte: u8) -> bool {
    byte == b' ' || (b'\t'..=b'\r').contains(&byte)
}

fn punctuation(byte: u8) -> bool {
    !space(byte) && !byte.is_ascii_alphanumeric()
}

/// Length of the first nonnumeric match of tiktoken-rs's O200K_BASE_PAT_STR
/// on ASCII. Order matters: a single punctuation mark can start a word,
/// whereas a run of marks belongs together.
fn boundary(bytes: &[u8]) -> usize {
    let first = bytes[0];
    let prefix = usize::from(!first.is_ascii_alphabetic());
    if !matches!(first, b'\r' | b'\n') && bytes.get(prefix).is_some_and(u8::is_ascii_alphabetic) {
        let mut i = prefix;
        while bytes.get(i).is_some_and(u8::is_ascii_uppercase) {
            i += 1;
        }
        while bytes.get(i).is_some_and(u8::is_ascii_lowercase) {
            i += 1;
        }
        if let Some(rest) = bytes[i..].strip_prefix(b"'") {
            match rest.first().map(u8::to_ascii_lowercase) {
                Some(b's' | b't' | b'm' | b'd') => return i + 2,
                Some(_) if rest.len() >= 2 => {
                    let end = &rest[..2];
                    if [b"re", b"ve", b"ll"]
                        .iter()
                        .any(|v| end.eq_ignore_ascii_case(*v))
                    {
                        return i + 3;
                    }
                }
                _ => {}
            }
        }
        return i;
    }
    let mut i = usize::from(first == b' ');
    if bytes.get(i).is_some_and(|&b| punctuation(b)) {
        while bytes.get(i).is_some_and(|&b| punctuation(b)) {
            i += 1;
        }
        while matches!(bytes.get(i), Some(b'\r' | b'\n' | b'/')) {
            i += 1;
        }
        return i;
    }
    // A whitespace run ends at its last line break. Otherwise it leaves
    // one space for the following word when the run has more than one.
    let mut end = 0;
    let mut line = None;
    while let Some(&b) = bytes.get(end).filter(|&&b| space(b)) {
        end += 1;
        if matches!(b, b'\r' | b'\n') {
            line = Some(end);
        }
    }
    line.unwrap_or_else(|| {
        if end < bytes.len() && end > 1 {
            end - 1
        } else {
            end
        }
    })
}
