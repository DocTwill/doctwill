// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! PDF object parser.
//!
//! This module provides parsing of PDF objects by combining tokens from the lexer
//! into complete objects (arrays, dictionaries, indirect references, etc.).
//!
//! # Architecture
//!
//! The parser uses a recursive descent approach:
//! 1. Read token from lexer
//! 2. Based on token type, decide how to parse
//! 3. For composite types (arrays, dicts), recursively parse contents
//!
//! # Error Handling
//!
//! All parsing functions return `IResult` from nom. Parse errors contain
//! descriptive messages about what went wrong and where.

use crate::error::{Error, Result};
use crate::lexer::{token, token_lenient, Token};
use crate::object::{Object, ObjectRef};
use nom::IResult;
use std::collections::HashMap;

/// Decode escape sequences in PDF literal strings.
///
/// PDF literal strings (enclosed in parentheses) support escape sequences
/// per ISO 32000-1:2008, Section 7.3.4.2:
///
/// - `\n` → Line Feed (0x0A)
/// - `\r` → Carriage Return (0x0D)
/// - `\t` → Horizontal Tab (0x09)
/// - `\b` → Backspace (0x08)
/// - `\f` → Form Feed (0x0C)
/// - `\(` → Left Parenthesis
/// - `\)` → Right Parenthesis
/// - `\\` → Backslash
/// - `\ddd` → Character with octal code (1-3 digits)
/// - `\<newline>` → Line continuation (ignored)
pub fn decode_literal_string_escapes(raw: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(raw.len());
    let mut i = 0;

    while i < raw.len() {
        if raw[i] == b'\\' && i + 1 < raw.len() {
            match raw[i + 1] {
                // Single character escapes
                b'n' => {
                    result.push(b'\n');
                    i += 2;
                }
                b'r' => {
                    result.push(b'\r');
                    i += 2;
                }
                b't' => {
                    result.push(b'\t');
                    i += 2;
                }
                b'b' => {
                    result.push(8); // Backspace
                    i += 2;
                }
                b'f' => {
                    result.push(12); // Form feed
                    i += 2;
                }
                b'(' => {
                    result.push(b'(');
                    i += 2;
                }
                b')' => {
                    result.push(b')');
                    i += 2;
                }
                b'\\' => {
                    result.push(b'\\');
                    i += 2;
                }
                // Line continuation: \<newline> is ignored
                b'\n' => {
                    i += 2; // Skip backslash and newline
                }
                b'\r' => {
                    // Handle \r or \r\n
                    i += 2;
                    if i < raw.len() && raw[i] == b'\n' {
                        i += 1;
                    }
                }
                // Octal escape: \ddd (1-3 octal digits)
                c if c.is_ascii_digit() && c < b'8' => {
                    let start = i + 1;
                    let mut octal_value = 0u32;
                    let mut octal_len = 0;

                    // Read up to 3 octal digits
                    for j in 0..3 {
                        if start + j < raw.len() {
                            let digit = raw[start + j];
                            if (b'0'..b'8').contains(&digit) {
                                octal_value = octal_value * 8 + (digit - b'0') as u32;
                                octal_len += 1;
                            } else {
                                break;
                            }
                        } else {
                            break;
                        }
                    }

                    if octal_len > 0 {
                        // Octal value must fit in a byte
                        result.push((octal_value & 0xFF) as u8);
                        i += 1 + octal_len; // Skip backslash + digits
                    } else {
                        // Not a valid octal, keep backslash as-is
                        result.push(b'\\');
                        i += 1;
                    }
                }
                // Unknown escape: keep backslash literal (PDF spec allows this)
                _ => {
                    result.push(b'\\');
                    i += 1;
                }
            }
        } else {
            // Regular character
            result.push(raw[i]);
            i += 1;
        }
    }

    result
}

/// Parse a PDF object from input bytes.
///
/// This is the main entry point for parsing PDF objects. It handles all
/// PDF object types:
/// - Primitives: null, boolean, integer, real, string, name
/// - Composites: array, dictionary
/// - References: indirect object references (10 0 R)
///
/// # Errors
///
/// Returns `Err` if:
/// - Input is not a valid PDF object
/// - Nested structures are malformed (unclosed arrays/dicts)
/// - Hex strings contain invalid hex digits
pub fn parse_object(input: &[u8]) -> IResult<&[u8], Object> {
    parse_at_depth(input, 0)
}

/// The transfer may have stopped just after the space following a
/// reference. Give the page walk the same prefix as for a cut at the
/// token itself. The walk checks whether the dictionary actually closed.
pub(crate) fn parse_at_cut(input: &[u8]) -> IResult<&[u8], Object> {
    let result = parse_object(input);
    if result.is_ok() || !input.last().is_some_and(u8::is_ascii_whitespace) {
        return result;
    }
    let Ok((rest, Token::DictStart)) = token(input.trim_ascii_end()) else {
        return result;
    };
    match parse_dictionary(rest, 1, true) {
        Ok(([], Object::Dictionary(dict)))
            if matches!(
                dict.get("Type").and_then(Object::as_name),
                Some("Page" | "Pages")
            ) =>
        {
            Ok((&input[input.len()..], Object::Dictionary(dict)))
        }
        _ => result,
    }
}

// Keep parsing, cloning, resolving and dropping a direct object within a
// 2 MiB worker stack. Arrays and dictionaries share this safety limit.
const MAX_DIRECT_DEPTH: usize = 64;

/// Look ahead only for the generation and R in an indirect reference.
/// Tokenizing an unrelated string here can scan to EOF for every number
/// before a bad opener. Keep the lexer's handling of signs and comments.
fn reference_tail(input: &[u8]) -> Option<(&[u8], i64)> {
    let generation = crate::lexer::skip_ws(input);
    if !matches!(generation.first(), Some(b'0'..=b'9' | b'+' | b'-')) {
        return None;
    }
    let (tail, Token::Integer(number)) = token(generation).ok()? else {
        return None;
    };
    let keyword = crate::lexer::skip_ws(tail);
    if !keyword.starts_with(b"R") {
        return None;
    }
    let (rest, Token::R) = token(keyword).ok()? else {
        return None;
    };
    Some((rest, number))
}

fn parse_at_depth(input: &[u8], depth: usize) -> IResult<&[u8], Object> {
    let (input, tok) = token(input)?;
    if depth == MAX_DIRECT_DEPTH && matches!(tok, Token::ArrayStart | Token::DictStart) {
        return skip_deep_object(input, tok);
    }

    match tok {
        Token::Null => Ok((input, Object::Null)),
        Token::True => Ok((input, Object::Boolean(true))),
        Token::False => Ok((input, Object::Boolean(false))),

        Token::Integer(i) => {
            if let Some((rest, generation)) = reference_tail(input) {
                return Ok((
                    rest,
                    Object::Reference(ObjectRef::new(i as u32, generation as u16)),
                ));
            }
            Ok((input, Object::Integer(i)))
        }

        Token::Real(r) => Ok((input, Object::Real(r))),

        Token::LiteralString(bytes) => {
            // Decode escape sequences per ISO 32000-1:2008, Section 7.3.4.2
            let decoded = decode_literal_string_escapes(bytes);
            Ok((input, Object::String(decoded)))
        }

        Token::HexString(hex_bytes) => {
            // Decode hex string to bytes
            match decode_hex(hex_bytes) {
                Ok(decoded) => Ok((input, Object::String(decoded))),
                Err(_) => Err(nom::Err::Failure(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::Fail,
                ))),
            }
        }

        Token::Name(name) => Ok((input, Object::Name(name))),

        Token::ArrayStart => parse_array(input, depth + 1),

        Token::DictStart => {
            // Parse dictionary, then check if it's followed by a stream
            let (remaining, dict_obj) = parse_dictionary(input, depth + 1, true)?;

            // Check if next token is 'stream' keyword
            if let Ok((stream_input, Token::StreamStart)) = token(remaining) {
                // This is a stream object
                // Extract the dictionary
                let dict = match dict_obj {
                    Object::Dictionary(d) => d,
                    _ => {
                        // parse_dictionary guarantees Dictionary return type
                        // This should never happen, but handle gracefully if it does
                        return Err(nom::Err::Error(nom::error::Error::new(
                            input,
                            nom::error::ErrorKind::Tag,
                        )));
                    }
                };

                // Parse the stream data
                let (final_input, stream_data) = parse_stream_data(stream_input, &dict)?;

                return Ok((
                    final_input,
                    Object::Stream {
                        dict,
                        data: bytes::Bytes::from(stream_data),
                    },
                ));
            }

            // Not a stream, just return the dictionary
            Ok((remaining, dict_obj))
        }

        _ => {
            // Unexpected token
            Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Tag,
            )))
        }
    }
}

/// Skip the oversized subtree only. Delimiters inside a literal string,
/// hex string, comment or name are data, so use the normal lexer. An
/// ambiguous closing delimiter fails the object instead of moving its
/// remaining entries into the parent dictionary.
fn skip_deep_object<'a>(mut input: &'a [u8], first: Token<'_>) -> IResult<&'a [u8], Object> {
    let mut arrays = vec![first == Token::ArrayStart];
    while !arrays.is_empty() {
        let (rest, next) = token(input)?;
        match next {
            Token::ArrayStart => arrays.push(true),
            Token::DictStart => arrays.push(false),
            Token::ArrayEnd | Token::DictEnd => {
                if arrays.pop() != Some(next == Token::ArrayEnd) {
                    return Err(nom::Err::Failure(nom::error::Error::new(
                        input,
                        nom::error::ErrorKind::Tag,
                    )));
                }
            }
            Token::StreamStart | Token::ObjStart | Token::ObjEnd | Token::StreamEnd => {
                return Err(nom::Err::Failure(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::Tag,
                )));
            }
            _ => {}
        }
        input = rest;
    }
    crate::extractors::warnings::push_global_warning(crate::extractors::Warning {
        category: crate::extractors::WarningCategory::SpecViolation,
        page: None,
        message: format!("Skipped a PDF object nested beyond {MAX_DIRECT_DEPTH} levels"),
        spec_section: Some("7.3"),
    });
    Ok((input, Object::Null))
}

/// Parse stream data after the `stream` keyword.
///
/// Stream data starts after a newline following `stream` and ends with `endstream`.
/// The Length entry in the dictionary tells us how many bytes to read.
///
/// PDF Spec: ISO 32000-1:2008, Section 7.3.8.1 - Stream Objects
/// The keyword stream must be followed by either a CRLF or LF sequence, but not CR alone.
fn parse_stream_data<'a>(
    input: &'a [u8],
    dict: &HashMap<String, Object>,
) -> IResult<&'a [u8], Vec<u8>> {
    // SPEC COMPLIANCE: PDF Spec ISO 32000-1:2008, Section 7.3.8.1 states that
    // the 'stream' keyword must be followed by either CRLF or LF, but NOT CR alone.
    //
    // We accept CR alone in lenient mode for compatibility with malformed PDFs,
    // but log a warning. In strict mode, this should be an error (requires ParserOptions).

    let input = if input.starts_with(b"\r\n") {
        // CRLF - correct per PDF spec
        &input[2..]
    } else if input.starts_with(b"\n") {
        // LF - correct per PDF spec
        &input[1..]
    } else if input.starts_with(b"\r") {
        // CR alone - SPEC VIOLATION
        // PDF Spec ISO 32000-1:2008, Section 7.3.8.1 requires CRLF or LF, not CR alone
        let msg = "SPEC VIOLATION: Stream keyword followed by CR alone (should be CRLF or LF). \
            Accepting in lenient mode for compatibility. \
            PDF Spec: ISO 32000-1:2008, Section 7.3.8.1";
        log::warn!("{}", msg);
        // push into the process-wide structured sink
        // so callers can retrieve via `flatten_warnings()` instead of
        // parsing stderr from `log::warn`.
        crate::extractors::warnings::push_global_warning(crate::extractors::warnings::Warning {
            category: crate::extractors::warnings::WarningCategory::SpecViolation,
            page: None,
            message: msg.to_string(),
            spec_section: Some("7.3.8.1"),
        });
        &input[1..]
    } else {
        // No newline after 'stream' - SPEC VIOLATION
        let msg = "SPEC VIOLATION: No newline after stream keyword (should be CRLF or LF). \
            PDF Spec: ISO 32000-1:2008, Section 7.3.8.1";
        log::warn!("{}", msg);
        crate::extractors::warnings::push_global_warning(crate::extractors::warnings::Warning {
            category: crate::extractors::warnings::WarningCategory::SpecViolation,
            page: None,
            message: msg.to_string(),
            spec_section: Some("7.3.8.1"),
        });
        input
    };

    // Get the length from the dictionary
    if let Some(length_obj) = dict.get("Length") {
        if let Some(length) = length_obj.as_integer() {
            let length = length as usize;
            // §7.3.8.1: a parseable token after /Length is not enough.
            // A short count can land just before another string, name or
            // number in the content. Only endstream confirms this boundary.
            if let Some(tail) = input.get(length..) {
                let keyword = crate::lexer::skip_ws(tail);
                // The next object may itself be damaged. A complete
                // stream terminator is sufficient in that case.
                if let Some(rest) = after_endstream(keyword).filter(|rest| {
                    matches!(rest.first(), Some(b'\r' | b'\n'))
                        || matches!(tail.first(), Some(b'\r' | b'\n'))
                        || crate::lexer::skip_ws(rest).starts_with(b"endobj")
                        || rest.is_empty()
                }) {
                    return Ok((rest, input[..length].to_vec()));
                }
            }

            // /Length was wrong — fall back to scanning for 'endstream'
            let msg = format!(
                "Stream /Length {} is incorrect, falling back to endstream scan",
                length
            );
            log::warn!("{}", msg);
            crate::extractors::warnings::push_global_warning(
                crate::extractors::warnings::Warning {
                    category: crate::extractors::warnings::WarningCategory::SpecViolation,
                    page: None,
                    message: msg,
                    spec_section: Some("7.3.8.2"),
                },
            );
        }
    }

    // Missing, indirect or invalid length. Use the same recovery and EOL
    // handling for all three cases.
    if let Some(pos) = find_endstream(input) {
        // Strip trailing CR/LF per PDF spec Section 7.3.8.1
        let mut end = pos;
        if end > 0 && input[end - 1] == b'\n' {
            end -= 1;
        }
        if end > 0 && input[end - 1] == b'\r' {
            end -= 1;
        }
        let stream_data = input[..end].to_vec();
        let remaining = &input[pos..];

        // Skip 'endstream' keyword
        let (remaining, _) = token(remaining)?;

        return Ok((remaining, stream_data));
    }

    Err(nom::Err::Error(nom::error::Error::new(
        input,
        nom::error::ErrorKind::Eof,
    )))
}

fn after_endstream(input: &[u8]) -> Option<&[u8]> {
    let tail = input.strip_prefix(b"endstream")?;
    // Keep the lexer’s tolerant handling of joined keywords.
    (tail.starts_with(b"endobj")
        || tail
            .first()
            .is_none_or(|b| b.is_ascii_whitespace() || *b == 0 || b"()<>[]{}/%".contains(b)))
    .then_some(tail)
}

/// An embedded word such as "(first endstream label)" cannot end the
/// stream. Recover at a line boundary (§7.3.8.1), or directly before
/// endobj if the producer left out the line break.
fn find_endstream(input: &[u8]) -> Option<usize> {
    for at in memchr::memmem::find_iter(input, b"endstream") {
        let Some(rest) = after_endstream(&input[at..]) else {
            continue;
        };
        if at == 0
            || matches!(input[at - 1], b'\r' | b'\n')
            || matches!(rest.first(), Some(b'\r' | b'\n'))
        {
            return Some(at);
        }
        let tail = rest.trim_ascii_start();
        if tail.starts_with(b"endobj") || tail.is_empty() {
            return Some(at);
        }
    }
    None
}

/// Parse a PDF array: `[ obj1 obj2 ... objN ]`
///
/// Arrays can contain any PDF objects, including nested arrays and dictionaries.
/// Empty arrays are valid: `[]`
///
/// # Errors
///
/// Returns `Err` if:
/// - Array is not properly closed with `]`
/// - Array contains malformed objects
fn parse_array(input: &[u8], depth: usize) -> IResult<&[u8], Object> {
    let mut objects = Vec::new();
    let mut remaining = input;

    loop {
        // Try to get next token
        let token_result = token(remaining);

        match token_result {
            Ok((inp, tok)) => {
                // Check for array end
                if tok == Token::ArrayEnd {
                    return Ok((inp, Object::Array(objects)));
                }

                // Otherwise, we need to parse this as an object
                // Put the token back by re-parsing from remaining
                match parse_at_depth(remaining, depth) {
                    Ok((inp, obj)) => {
                        objects.push(obj);
                        remaining = inp;
                    }
                    Err(e) => {
                        // If we can't parse an object, check if it's EOF
                        if remaining.is_empty() {
                            // Unclosed array, but return what we have
                            return Ok((remaining, Object::Array(objects)));
                        }
                        return Err(e);
                    }
                }
            }
            Err(nom::Err::Incomplete(_)) | Err(nom::Err::Error(_)) if remaining.is_empty() => {
                // Hit EOF before closing array - return what we have
                return Ok((remaining, Object::Array(objects)));
            }
            Err(e) => return Err(e),
        }
    }
}

/// A non-finite coordinate is not a PDF number. Discard just this
/// rectangle, so the normal inherited page box (or Letter) applies.
/// Only recover a complete four-coordinate box, never a nested object.
fn invalid_box(mut input: &[u8]) -> Option<&[u8]> {
    let (rest, Token::ArrayStart) = token(input).ok()? else {
        return None;
    };
    input = rest;
    let mut invalid = false;
    for _ in 0..4 {
        input = input.trim_ascii_start();
        let end = input
            .iter()
            .take(32)
            .position(|c| c.is_ascii_whitespace() || *c == b']')?;
        let value = std::str::from_utf8(&input[..end])
            .ok()?
            .parse::<f64>()
            .ok()?;
        invalid |= !value.is_finite();
        input = &input[end..];
    }
    let tail = input.trim_ascii_start().strip_prefix(b"]")?;
    invalid.then_some(tail)
}

/// Verify the closing delimiter of the outer page dictionary, even
/// when the file ends at the closing delimiter of a nested dictionary.
pub(crate) fn complete_dictionary(input: &[u8]) -> bool {
    let Ok((rest, Token::DictStart)) = token(input) else {
        return false;
    };
    parse_dictionary(rest, 1, false).is_ok()
}

/// Parse a PDF dictionary: `<< /Key1 value1 /Key2 value2 ... >>`
///
/// Dictionary keys must be names (starting with /). Values can be any PDF object.
/// Empty dictionaries are valid: `<< >>`
///
/// # Errors
///
/// Returns `Err` if:
/// - Dictionary is not properly closed with `>>`
/// - A key is not a name
/// - Values are malformed
fn parse_dictionary(input: &[u8], depth: usize, partial: bool) -> IResult<&[u8], Object> {
    let mut dict = HashMap::new();
    let mut remaining = input;

    loop {
        // Try to get next token
        let token_result = token(remaining);

        match token_result {
            Ok((inp, tok)) => {
                // Check for dictionary end
                if tok == Token::DictEnd {
                    return Ok((inp, Object::Dictionary(dict.into())));
                }

                // Otherwise, expect a name as key
                match tok {
                    Token::Name(key) => {
                        // Parse the value; fall back to lenient token for bare words
                        // (e.g. `OBJR` without a `/` prefix in malformed PDFs)
                        let value_result = parse_at_depth(inp, depth).or_else(|_| {
                            token_lenient(inp).and_then(|(inp2, tok)| {
                                if let Token::Name(name) = tok {
                                    Ok((inp2, Object::Name(name)))
                                } else {
                                    Err(nom::Err::Error(nom::error::Error::new(
                                        inp,
                                        nom::error::ErrorKind::Alt,
                                    )))
                                }
                            })
                        });
                        match value_result {
                            Ok((inp, value)) => {
                                dict.insert(key, value);
                                remaining = inp;
                            }
                            Err(e) => {
                                if matches!(key.as_str(), "MediaBox" | "CropBox") {
                                    if let Some(rest) = invalid_box(inp) {
                                        remaining = rest;
                                        continue;
                                    }
                                }
                                // If we can't parse the value, check if it's EOF
                                if partial && inp.is_empty() {
                                    // Incomplete dictionary, return what we have
                                    return Ok((inp, Object::Dictionary(dict.into())));
                                }
                                return Err(e);
                            }
                        }
                    }
                    _ => {
                        // Invalid dictionary - key must be a name
                        // But if we hit EOF, return what we have
                        if partial && remaining.is_empty() {
                            return Ok((remaining, Object::Dictionary(dict.into())));
                        }
                        return Err(nom::Err::Error(nom::error::Error::new(
                            remaining,
                            nom::error::ErrorKind::Tag,
                        )));
                    }
                }
            }
            Err(nom::Err::Incomplete(_)) | Err(nom::Err::Error(_))
                if partial && remaining.is_empty() =>
            {
                // Hit EOF before closing dictionary - return what we have
                return Ok((remaining, Object::Dictionary(dict.into())));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Decode a hex string to bytes.
///
/// PDF hex strings contain pairs of hexadecimal digits representing bytes.
/// Whitespace is ignored. If there's an odd number of hex digits, the last
/// digit is padded with 0.
///
/// # Errors
///
/// Returns `Err` if:
/// - Input contains non-hex, non-whitespace characters
/// - Hex digit parsing fails
pub fn decode_hex(hex_bytes: &[u8]) -> Result<Vec<u8>> {
    // Filter out whitespace
    let hex_str: Vec<u8> = hex_bytes
        .iter()
        .filter(|&&c| !c.is_ascii_whitespace())
        .copied()
        .collect();

    // Handle empty hex string
    if hex_str.is_empty() {
        return Ok(Vec::new());
    }

    // Per PDF spec ISO 32000-1:2008 §7.3.4.3: non-hex characters are treated as 0
    fn hex_val(b: u8) -> u8 {
        match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => 0, // Non-hex chars treated as 0 per spec
        }
    }

    let mut result = Vec::with_capacity(hex_str.len() / 2 + 1);

    // Process pairs of hex digits
    for chunk in hex_str.chunks(2) {
        match chunk.len() {
            2 => {
                let byte = (hex_val(chunk[0]) << 4) | hex_val(chunk[1]);
                result.push(byte);
            }
            1 => {
                // Odd number of hex digits - pad last digit with 0
                let byte = hex_val(chunk[0]) << 4;
                result.push(byte);
            }
            _ => {
                // chunks(2) guarantees max 2 elements, this should never execute
                return Err(Error::ParseError {
                    offset: 0,
                    reason: "Invalid hex string chunk size".to_string(),
                });
            }
        }
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_lookahead_respects_comments_and_leaves_other_tokens_alone() {
        let (rest, obj) = parse_object(b"12 % number\n+3\x0c% generation\rR next").unwrap();
        assert_eq!(obj, Object::Reference(ObjectRef::new(12, 3)));
        assert_eq!(rest, b" next");
        for tail in [" <4 ", " 0 (", " 1 RG", " (word)", " -1.2 R"] {
            let input = format!("12{tail}");
            let (rest, obj) = parse_object(input.as_bytes()).unwrap();
            assert_eq!(obj, Object::Integer(12));
            assert_eq!(rest, tail.as_bytes());
        }
    }

    #[test]
    fn a_broken_endobj_does_not_hide_a_complete_stream() {
        for sep in ["", "\n", "\r\n"] {
            let data = format!("<</Length 3>>\nstream\nabc{sep}endstream\nendob7");
            let (rest, object) = parse_object(data.as_bytes()).unwrap();
            assert_eq!(rest, b"\nendob7");
            assert!(matches!(object, Object::Stream { data, .. } if data.as_ref() == b"abc"));
        }
    }

    #[test]
    fn nested_containers_share_the_same_stack_budget() {
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(|| {
                for (left, right) in [("[", "]"), ("<</V ", ">>"), ("[<</Key ", ">>]")] {
                    let count = 32_000;
                    let input = format!(
                        "<</Private {}(]>>){} /Width 789>> next",
                        left.repeat(count),
                        right.repeat(count)
                    );
                    let (rest, value) = parse_object(input.as_bytes()).unwrap();
                    assert_eq!(rest, b" next");
                    assert_eq!(value.as_dict().unwrap()["Width"].as_integer(), Some(789));
                    let _ = value.clone();
                    let broken = format!("{} 9", left.repeat(count));
                    assert!(parse_object(broken.as_bytes()).is_err());
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn the_last_allowed_container_keeps_its_value() {
        let chain = |n: usize| format!("{}42{}", "[".repeat(n), "]".repeat(n));
        for (depth, expected) in [
            (MAX_DIRECT_DEPTH, Object::Integer(42)),
            (MAX_DIRECT_DEPTH + 1, Object::Null),
        ] {
            let raw = chain(depth);
            let (_, root) = parse_object(raw.as_bytes()).unwrap();
            let mut value = &root;
            for _ in 0..MAX_DIRECT_DEPTH {
                value = &value.as_array().unwrap()[0];
            }
            assert_eq!(*value, expected);
        }
        let mismatched = format!("{} >>", "[".repeat(MAX_DIRECT_DEPTH + 1));
        assert!(parse_object(mismatched.as_bytes()).is_err());
    }
}
