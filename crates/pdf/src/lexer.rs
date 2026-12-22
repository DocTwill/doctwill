// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! PDF lexer (tokenizer).
//!
//! This module provides low-level tokenization of PDF byte streams.
//! It recognizes all PDF token types including numbers, strings, names,
//! keywords, and delimiters.
//!
//! # PDF Syntax Overview
//!
//! PDF uses a PostScript-like syntax with the following token types:
//! - Numbers: integers (42, -123) and reals (3.14, -2.5)
//! - Strings: literal ((Hello)) and hexadecimal (<48656C6C6F>)
//! - Names: identifiers starting with / (/Type, /Pages)
//! - Keywords: true, false, null
//! - Delimiters: `[`, `]`, `<<`, `>>`, `obj`, `endobj`, `stream`, `endstream`
//! - References: indirect object references (10 0 R)
//!
//! Whitespace (space, \t, \r, \n, \0, \f) and comments (% to EOL) are skipped.

use nom::{
    bytes::complete::take_while,
    character::complete::{char, digit1, one_of},
    combinator::{map, opt},
    sequence::{delimited, preceded},
    IResult, Parser,
};

/// Token types recognized by the PDF lexer.
///
/// Tokens are the atomic units of PDF syntax. The parser combines tokens
/// into higher-level objects (dictionaries, arrays, etc.).
#[derive(Debug, PartialEq, Clone)]
pub enum Token<'a> {
    /// Integer number (e.g., 42, -123)
    Integer(i64),

    /// Real (floating-point) number (e.g., 3.14, -2.5, .5)
    Real(f64),

    /// Literal string bytes (e.g., content of "(Hello)")
    /// Note: Escape sequences are NOT decoded at lexer level
    LiteralString(&'a [u8]),

    /// Hexadecimal string bytes (e.g., content of "<48656C6C6F>")
    /// Whitespace is preserved; decoding happens at parser level
    HexString(&'a [u8]),

    /// Name (e.g., "Type" from "/Type")
    /// Note: # escape sequences ARE decoded at lexer level per PDF spec
    Name(String),

    /// Boolean true keyword
    True,

    /// Boolean false keyword
    False,

    /// Null keyword
    Null,

    /// Array start delimiter [
    ArrayStart,

    /// Array end delimiter ]
    ArrayEnd,

    /// Dictionary start delimiter <<
    DictStart,

    /// Dictionary end delimiter >>
    DictEnd,

    /// Indirect object start keyword "obj"
    ObjStart,

    /// Indirect object end keyword "endobj"
    ObjEnd,

    /// Stream start keyword "stream"
    StreamStart,

    /// Stream end keyword "endstream"
    StreamEnd,

    /// Reference keyword "R" (used in "10 0 R")
    R,
}

/// Skip exactly the six PDF whitespace bytes and whole comments.
pub(crate) fn skip_ws(mut input: &[u8]) -> &[u8] {
    while let Some(&byte) = input.first() {
        match byte {
            b' ' | b'\t' | b'\r' | b'\n' | 0 | 12 => input = &input[1..],
            b'%' => {
                let Some(end) = memchr::memchr2(b'\n', b'\r', input) else {
                    return &[];
                };
                input = &input[end + 1..];
            }
            _ => break,
        }
    }
    input
}

/// Modified by DocTwill: a real number of up to 15 digits, by its digits before
/// and after the point. All of them make a whole number that a double holds
/// exactly, as it does the power of ten, so one division rounds as the standard
/// library does.
fn short_real(whole: &[u8], part: &[u8]) -> Option<f64> {
    const TENS: [f64; 16] = [
        1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
    ];
    if whole.len() + part.len() > 15 {
        return None;
    }
    let digits = whole.iter().chain(part);
    let digits = digits.fold(0, |all, digit| all * 10 + u64::from(digit - b'0'));
    Some(digits as f64 / TENS[part.len()])
}

#[test]
fn short_real_numbers_are_those_of_the_standard_library() {
    let mut state = 7u64;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        state >> 33
    };
    for _ in 0..200_000 {
        let digits = format!("{:010}{:010}", next(), next());
        let digits = &digits[..1 + next() as usize % 17];
        let (whole, part) = digits.split_at(next() as usize % (digits.len() + 1));
        for sign in ["", "-", "+"] {
            let text = format!("{sign}{whole}.{part}");
            let expected: f64 = format!("{sign}0{whole}.{part}0").parse().unwrap();
            let (rest, found) = parse_number(text.as_bytes()).unwrap();
            assert!(rest.is_empty());
            let Token::Real(found) = found else {
                panic!("{text} is a real number")
            };
            assert_eq!(found.to_bits(), expected.to_bits(), "{text}");
        }
    }
}

/// Parse an integer or real number.
///
/// PDF numbers can be:
/// - Integers: 42, -123, +17
/// - Reals: 3.14, -2.5, .5, 0., -.002
///
/// Note: PDF allows leading +/- signs and numbers starting with decimal point.
fn parse_number(input: &[u8]) -> IResult<&[u8], Token<'_>> {
    // Parse optional sign
    let (input, sign) = opt(one_of("+-")).parse(input)?;

    // Parse digits before decimal point (optional if starts with .)
    let (input, int_part) = opt(digit1).parse(input)?;

    // Parse optional decimal point and fractional part
    let (input, frac_part) = opt(preceded(char('.'), opt(digit1))).parse(input)?;

    // Must have either integer part or fractional part
    if int_part.is_none() && frac_part.is_none() {
        if sign.is_some() {
            // Bare sign (e.g., `-` or `+`) without digits — treat as integer 0.
            // This occurs in malformed TJ arrays like `(v)-(e)` where `-` is a bare offset.
            return Ok((input, Token::Integer(0)));
        }
        return Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::Digit,
        )));
    }

    // Determine if this is a real or integer
    if frac_part.is_some() {
        let whole = int_part.unwrap_or_default();
        if let Some(num) = short_real(whole, frac_part.flatten().unwrap_or_default()) {
            let num = if sign == Some('-') { -num } else { num };
            return Ok((input, Token::Real(num)));
        }
        // Real number - reconstruct the string and parse
        let mut num_str = String::new();
        if sign == Some('-') {
            num_str.push('-');
        }
        if let Some(int) = int_part {
            num_str.push_str(std::str::from_utf8(int).map_err(|_| {
                nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Digit))
            })?);
        } else {
            num_str.push('0'); // .5 becomes 0.5
        }
        num_str.push('.');
        if let Some(Some(frac)) = frac_part {
            num_str.push_str(std::str::from_utf8(frac).map_err(|_| {
                nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Digit))
            })?);
        } else {
            num_str.push('0'); // 5. becomes 5.0
        }

        let mut num: f64 = num_str.parse().map_err(|_| {
            nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Digit))
        })?;
        // PDF 32000-1:2008 Annex C.2, Table C.1: real values are bounded to
        // approximately ±3.403×10^38. `f64::from_str` saturates an
        // oversized all-digit literal to `f64::INFINITY` rather than
        // erroring, and that Infinity can poison downstream arithmetic
        // into NaN (e.g. combined with a degenerate CTM component,
        // `0.0 * Infinity`). Clamp to the spec's implementation limit
        // instead of propagating an out-of-spec magnitude.
        if num.is_infinite() {
            num = f64::from(f32::MAX).copysign(num);
        }
        Ok((input, Token::Real(num)))
    } else {
        // Integer - we know int_part exists here
        let int_bytes = int_part.ok_or_else(|| {
            nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Digit))
        })?;
        let int_str = std::str::from_utf8(int_bytes).map_err(|_| {
            nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Digit))
        })?;
        let mut num: i64 = int_str.parse().map_err(|_| {
            nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Digit))
        })?;
        if sign == Some('-') {
            num = -num;
        }
        Ok((input, Token::Integer(num)))
    }
}

/// Parse a literal string enclosed in parentheses.
///
/// Literal strings are enclosed in ( and ) (PDF Ref 1.7, Section 3.2.3).
/// They can contain balanced nested parentheses and escape sequences.
///
/// This implementation handles:
/// - Balanced nested parentheses: (Hello (World))
/// - Escape sequences: \n, \r, \t, \b, \f, \\, \(, \), \ddd (octal)
/// - Line continuation: backslash at end of line
///
/// Note: We return the raw bytes including escape sequences.
/// Decoding happens at the parser level.
fn parse_literal_string(input: &[u8]) -> IResult<&[u8], Token<'_>> {
    // Start with opening parenthesis
    let (mut remaining, _) = char('(')(input)?;
    let mut depth = 1;
    let mut pos = 0;

    // Scan through the string tracking parenthesis depth
    while depth > 0 && pos < remaining.len() {
        match remaining[pos] {
            b'\\' => {
                // Skip escape sequence
                pos += 1;
                if pos < remaining.len() {
                    // Check for octal escape \ddd
                    if remaining[pos].is_ascii_digit() {
                        pos += 1;
                        // Octal can be 1-3 digits
                        if pos < remaining.len() && remaining[pos].is_ascii_digit() {
                            pos += 1;
                        }
                        if pos < remaining.len() && remaining[pos].is_ascii_digit() {
                            pos += 1;
                        }
                    } else {
                        pos += 1; // Skip the escaped character
                    }
                }
            }
            b'(' => {
                depth += 1;
                pos += 1;
            }
            b')' => {
                depth -= 1;
                pos += 1;
            }
            _ => {
                pos += 1;
            }
        }
    }

    if depth != 0 {
        // Unbalanced parentheses
        return Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::Tag,
        )));
    }

    // Extract string content (excluding the closing parenthesis)
    let content = &remaining[..pos - 1];
    remaining = &remaining[pos..];

    Ok((remaining, Token::LiteralString(content)))
}

/// Parse a hexadecimal string enclosed in angle brackets.
///
/// Hex strings are enclosed in < and > (PDF Ref 1.7, Section 3.2.3).
/// They contain pairs of hex digits representing bytes.
/// Whitespace is ignored. Odd number of digits is padded with 0.
///
/// Examples: <48656C6C6F> = "Hello", <901FA3> = bytes [0x90, 0x1F, 0xA3]
fn parse_hex_string(input: &[u8]) -> IResult<&[u8], Token<'_>> {
    // Must not be a dictionary start (<<)
    if input.len() >= 2 && input[0] == b'<' && input[1] == b'<' {
        return Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::Tag,
        )));
    }

    delimited(
        char('<'),
        // Only digits and white space stand in a hex string (7.3.4.3). One
        // without its '>' ends before the next opener, not at the next '>'.
        map(take_while(|c: u8| c != b'>' && c != b'<'), Token::HexString),
        char('>'),
    )
    .parse(input)
}

/// Decode #XX escape sequences in PDF names.
///
/// PDF Spec: ISO 32000-1:2008, Section 7.3.5 - Name Objects
///
/// Name objects can contain any characters encoded as #XX where XX is a
/// two-digit hexadecimal code. For example, /A#20B becomes "A B".
///
/// # Arguments
///
/// * `name` - The raw name string with potential #XX sequences
///
/// # Returns
///
/// The decoded name string
pub fn decode_name_escapes(name: &str) -> String {
    if !name.contains('#') {
        return name.to_owned();
    }
    let mut result = String::with_capacity(name.len());
    let mut chars = name.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '#' {
            // Try to read next two hex digits
            let hex1 = chars.next();
            let hex2 = chars.next();

            if let (Some(h1), Some(h2)) = (hex1, hex2) {
                // Try to parse as hex
                let hex_str = format!("{}{}", h1, h2);
                if let Ok(byte) = u8::from_str_radix(&hex_str, 16) {
                    // Valid hex escape - decode it
                    result.push(byte as char);
                    continue;
                }
                // Invalid hex - treat as literal characters
                result.push('#');
                result.push(h1);
                result.push(h2);
            } else if let Some(h1) = hex1 {
                // Only one character after # - invalid escape
                result.push('#');
                result.push(h1);
            } else {
                // # at end of string
                result.push('#');
            }
        } else {
            result.push(ch);
        }
    }

    result
}

/// The name that some bytes behind a slash stand for. The key of a resource
/// and the operand that asks for it are written apart, and the same name can be
/// `/A#20B` in one place and hold a byte beyond ASCII in the other: whoever
/// compares names takes this one.
pub fn name_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(name) => decode_name_escapes(name),
        // One character for each byte, as for the escaped ones.
        Err(_) => {
            let name: String = bytes.iter().copied().map(char::from).collect();
            decode_name_escapes(&name)
        }
    }
}

/// Parse a name starting with /.
///
/// Names are identifiers starting with / (PDF Ref 1.7, Section 3.2.4).
/// They can contain any characters except whitespace and delimiters.
/// Special characters can be encoded as #XX where XX is hex.
///
/// Examples: /Type, /FontName, /A;Name_With-Various***Characters, /A#20B (A B)
///
/// Note: # escape sequences ARE decoded at lexer level per PDF spec.
fn parse_name(input: &[u8]) -> IResult<&[u8], Token<'_>> {
    preceded(
        char('/'),
        map(
            take_while(|c: u8| {
                !matches!(
                    c,
                    b' ' | b'\t' | b'\r' | b'\n' | 0x00 | 0x0C | // Whitespace
                    b'/' | b'%' | // Start of name/comment
                    b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' // Delimiters
                )
            }),
            |bytes| {
                // SPEC COMPLIANCE: PDF Spec ISO 32000-1:2008, Section 7.3.5
                // requires decoding #XX escape sequences in names.
                //
                // Empty names (e.g., "/ ") are technically invalid per spec but
                // we allow them in lenient mode for compatibility with malformed PDFs.
                Token::Name(name_text(bytes))
            },
        ),
    )
    .parse(input)
}

/// Parse a bare identifier as a lenient fallback.
///
/// Some malformed PDFs use identifiers without a leading `/`, for example
/// `OBJR` instead of the spec-correct `/OBJR`. The PDF spec does not define
/// such bare words, but real-world parsers (poppler, pdfjs) treat them as
/// Name tokens to avoid failing on otherwise-recoverable documents. We do
/// the same as a last resort, consuming alphanumeric chars and `_-+*@.!^~`.
fn parse_bare_identifier(input: &[u8]) -> IResult<&[u8], Token<'_>> {
    let (rest, word) = take_while(|c: u8| {
        c.is_ascii_alphanumeric()
            || matches!(
                c,
                b'_' | b'-' | b'+' | b'*' | b'@' | b'.' | b'!' | b'^' | b'~'
            )
    })(input)?;
    if word.is_empty() {
        return Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::TakeWhile1,
        )));
    }
    let name = std::str::from_utf8(word).unwrap_or("");
    Ok((rest, Token::Name(name.to_string())))
}

/// Whitespace and comments may separate any two object tokens.
pub fn token(input: &[u8]) -> IResult<&[u8], Token<'_>> {
    token_at_start(skip_ws(input))
}

/// The first byte distinguishes each class of PDF token, except for a
/// hex string versus a dictionary and the two keywords beginning with e.
/// Keep prefix acceptance for joined keywords on damaged pages.
fn token_at_start(input: &[u8]) -> IResult<&[u8], Token<'_>> {
    let (n, tok) = match input.first() {
        Some(b'/') => return parse_name(input),
        Some(b'+' | b'-' | b'.' | b'0'..=b'9') => return parse_number(input),
        Some(b'(') => return parse_literal_string(input),
        Some(b'<') if input.get(1) == Some(&b'<') => (2, Token::DictStart),
        Some(b'<') => return parse_hex_string(input),
        Some(b'>') if input.get(1) == Some(&b'>') => (2, Token::DictEnd),
        Some(b'[') => (1, Token::ArrayStart),
        Some(b']') => (1, Token::ArrayEnd),
        Some(b'R') if !input.get(1).is_some_and(u8::is_ascii_alphabetic) => (1, Token::R),
        Some(b't') if input.starts_with(b"true") => (4, Token::True),
        Some(b'f') if input.starts_with(b"false") => (5, Token::False),
        Some(b'n') if input.starts_with(b"null") => (4, Token::Null),
        Some(b'o') if input.starts_with(b"obj") => (3, Token::ObjStart),
        Some(b'e') if input.starts_with(b"endobj") => (6, Token::ObjEnd),
        Some(b's') if input.starts_with(b"stream") => (6, Token::StreamStart),
        Some(b'e') if input.starts_with(b"endstream") => (9, Token::StreamEnd),
        _ => {
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Tag,
            )))
        }
    };
    Ok((&input[n..], tok))
}

/// Accept a bare identifier as a dictionary value only after all strict
/// token alternatives have failed. Content operators remain separate.
pub(crate) fn token_lenient(input: &[u8]) -> IResult<&[u8], Token<'_>> {
    let input = skip_ws(input);
    token_at_start(input).or_else(|_| parse_bare_identifier(input))
}

#[test]
fn token_dispatch_handles_comments_joined_keywords_and_references() {
    let mut rest =
        &b"\0\x0c\t% first\r% second\n<</A#42[+2 -.5 (t) <ab>] /C 9 0 R>>stream\nendstreamendobj"[..];
    for expected in [
        Token::DictStart,
        Token::Name("AB".into()),
        Token::ArrayStart,
        Token::Integer(2),
        Token::Real(-0.5),
        Token::LiteralString(b"t"),
        Token::HexString(b"ab"),
        Token::ArrayEnd,
        Token::Name("C".into()),
        Token::Integer(9),
        Token::Integer(0),
        Token::R,
        Token::DictEnd,
        Token::StreamStart,
        Token::StreamEnd,
        Token::ObjEnd,
    ] {
        let (after, got) = token(rest).unwrap();
        assert_eq!(got, expected);
        rest = after;
    }
    assert!(rest.is_empty());
    for bad in [&b"RG"[..], b"Re", b"end", b"% no eol", b">", b"OBJR"] {
        assert!(token(bad).is_err());
    }
    assert_eq!(
        token_lenient(b" OBJR>").unwrap(),
        (&b">"[..], Token::Name("OBJR".into()))
    );
    assert_eq!(token(b"truefalse").unwrap(), (&b"false"[..], Token::True));
    assert_eq!(token(b"null[").unwrap(), (&b"["[..], Token::Null));
}
