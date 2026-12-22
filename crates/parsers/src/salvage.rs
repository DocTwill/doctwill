//! Keep literal source lines when a data parser can no longer give them structure.
use crate::room;
use doctwill_core::{
    Builder, Kind, Result, Source, invalid,
    marks::{Place, markdown},
};
use std::borrow::Cow;

fn position(prefix: &[u8]) -> (usize, usize) {
    let line = 1 + memchr::memchr_iter(b'\n', prefix).count();
    let last = prefix.rsplit(|&b| b == b'\n').next().unwrap_or_default();
    (line, 1 + String::from_utf8_lossy(last).chars().count())
}

pub(super) fn utf8<'a>(out: &mut Builder, bytes: &'a [u8], first_line: usize) -> Cow<'a, str> {
    let text = String::from_utf8_lossy(bytes);
    if matches!(text, Cow::Owned(_)) {
        let mut bad = 0;
        let mut first = 0;
        for chunk in bytes.utf8_chunks() {
            if bad == 0 {
                first = chunk.valid().len();
            }
            bad += chunk.invalid().len();
        }
        let (line, column) = position(&bytes[..first]);
        let line = first_line + line - 1;
        out.field("encoding", "utf-8");
        out.field("incomplete", true);
        out.warn(format!(
            "Invalid UTF-8 at line {line} column {column}. Replaced {bad} invalid byte(s) with the replacement character. Text may be missing."
        ));
    }
    text
}

/// Bound the input to a passage tokenizer even for one large, unfinished
/// string. The spans share a physical line, without separators in the text.
pub(super) fn line(out: &mut Builder, mut body: &str, first: usize) -> Result<()> {
    const WINDOW: usize = 8192;
    let mut place = Place::Lines;
    while !body.is_empty() {
        let start = out.start_block()?;
        let end = body.floor_char_boundary(WINDOW);
        let (part, rest) = body.split_at(end);
        // The blanks before its first words are those of the file.
        let lead = part.len() - part.trim_start().len();
        out.append(&part[..lead])?;
        out.append(&markdown(&part[lead..], place))?;
        place = Place::Inside;
        out.finish_block(
            start,
            Kind::Text,
            Source::Lines { first, last: first },
            None,
        )?;
        out.escaped();
        body = rest;
    }
    Ok(())
}

fn lines(out: &mut Builder, text: &str, first: usize) -> Result<()> {
    for (i, body) in text.split('\n').enumerate() {
        let full = room::whole(out, |out| {
            if i > 0 {
                out.append("\n")?;
            }
            if body.trim().is_empty() {
                return out.append(body);
            }
            line(out, body.strip_suffix('\r').unwrap_or(body), first + i)
        })?;
        if let Some(limit) = full {
            return room::ends_after(out, "line", first + i - 1, limit);
        }
    }
    Ok(())
}

#[cold]
pub(super) fn json(
    out: &mut Builder,
    text: &str,
    raw: Option<&[u8]>,
    error: serde_json::Error,
) -> Result<()> {
    // A bare opener or whitespace gives no value or key to retain.
    if !text.contains(|c: char| !c.is_whitespace() && !"{}[],:\"".contains(c))
        || (out
            .doc
            .metadata
            .fields
            .get("encoding")
            .and_then(|v| v.as_str())
            .is_some_and(|name| name.starts_with("utf-16"))
            && !text.trim_start().starts_with(['[', '{', '"']))
    {
        return Err(invalid(error));
    }
    // RFC 8259 §8.1. A failed guess at a legacy encoding is no evidence
    // for changing the letters in an otherwise UTF-8 JSON interchange.
    let decoded;
    let text = if let Some(bytes) = raw {
        decoded = utf8(out, bytes, 1);
        &decoded
    } else {
        text
    };
    // The decoder can advance past a newline (including up to four
    // bytes of a Unicode escape) before it diagnoses an invalid string.
    let (mut line, mut column) = (error.line(), error.column().max(1));
    if line > 1 && error.column() < 4 {
        let mut quoted = false;
        let mut escaped = false;
        for (i, b) in text.bytes().enumerate() {
            if quoted && b < b' ' {
                let at = position(&text.as_bytes()[..i]);
                if at.0 < line {
                    (line, column) = at;
                }
                break;
            }
            if b == b'"' && !escaped {
                quoted = !quoted;
            }
            escaped = !escaped && b == b'\\';
        }
    }
    out.field("incomplete", true);
    let mut message = format!(
        "Invalid JSON at line {line} column {column}. Read the source lines as text. Values or structure may be missing."
    );
    if let Some(warning) = out
        .doc
        .warnings
        .pop_if(|w| w.starts_with("Invalid UTF-8 at") || w.starts_with("Inferred UTF-8."))
    {
        message.push(' ');
        message.push_str(&warning);
    }
    if raw.is_some() {
        out.doc.warnings.retain(|w| {
            !w.starts_with("Inferred text encoding ")
                && !w.starts_with("Replaced bytes that are not valid in the inferred")
        });
    }
    out.warn(message);
    lines(out, text, 1)
}

/// A CSV quote can contain newlines, so after an unfinished field there
/// is no reliable way to infer where the next row would have begun.
#[cold]
pub(super) fn csv(
    out: &mut Builder,
    bytes: &[u8],
    offset: usize,
    delimiter: u8,
    infer: bool,
) -> Result<()> {
    let mut start = offset;
    while matches!(bytes.get(start), Some(b'\r' | b'\n')) {
        start += 1;
    }
    let tail = &bytes[start..];
    let (first, _) = position(&bytes[..start]);
    if !infer {
        std::str::from_utf8(tail).map_err(invalid)?;
    }
    let tail = utf8(out, tail, first);
    if matches!(tail, Cow::Borrowed(_)) {
        let mut quote = None;
        let mut chars = tail.as_bytes().iter().enumerate().peekable();
        while let Some((i, &b)) = chars.next() {
            if b != b'"' {
                continue;
            }
            if quote.is_some() {
                if chars.next_if(|(_, c)| **c == b'"').is_none() {
                    quote = None;
                }
            } else if i == 0 || tail.as_bytes()[i - 1] == delimiter {
                quote = Some(i);
            }
        }
        let (line, column) = position(&bytes[..start + quote.unwrap_or(0)]);
        out.warn(format!(
            "Unclosed CSV quote at line {line} column {column}. Read from line {first} as text. Rows or fields may be missing."
        ));
        out.field("incomplete", true);
    }
    if !out.doc.content.is_empty() {
        out.append("\n\n")?;
    }
    lines(out, &tail, first)
}
