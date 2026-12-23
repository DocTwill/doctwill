//! Split MIME here. The dependency accepts a boundary *prefix* even in
//! mid-line, and can return a multipart that names itself. Keep its header,
//! charset and transfer decoders, but give them one bounded part at a time.
use super::{MAX_LEVEL, is, shown};
use doctwill_core::{Error, Limits, Result, invalid};
use mail_parser::{
    Message, MessageParser, MessagePart, MimeHeaders, PartType,
    decoders::{base64::base64_decode, charsets::map::charset_decoder},
    parsers::MessageStream,
};
use std::borrow::Cow;

/// Bounds the stack and how often a byte can be examined for an enclosing
/// delimiter. This includes multiparts as well as attached messages.
const MAX_DEPTH: usize = 32;

pub(super) fn parse(bytes: &[u8], limits: Limits) -> Result<(Message<'_>, bool, bool)> {
    let mut reader = Parts {
        parser: MessageParser::default(),
        limits,
        deep: false,
        left: limits.max_archive_bytes,
        cut: false,
    };
    let message = reader.message(headed(bytes), 1, 0)?;
    Ok((message, reader.cut, reader.deep))
}

/// The message without lines of blanks before its head, which one mail service writes. An empty line ends a
/// head, so all of the message was text. What follows such lines and is no head stays as it is.
fn headed(bytes: &[u8]) -> &[u8] {
    const HEAD: usize = 16 << 10;
    let mut rest = bytes;
    while let Some(end) = memchr::memchr(b'\n', &rest[..rest.len().min(HEAD)])
        && rest[..end].iter().all(u8::is_ascii_whitespace)
    {
        rest = &rest[end + 1..];
    }
    let near = &rest[..rest.len().min(HEAD)];
    let whole = memchr::memrchr(b'\n', near).map_or(near, |end| &near[..end]);
    let head = || crate::route::mail(&String::from_utf8_lossy(whole));
    match rest.len() < bytes.len() && head() {
        true => rest,
        false => bytes,
    }
}

struct Parts {
    parser: MessageParser,
    limits: Limits,
    deep: bool,
    left: usize,
    cut: bool,
}

impl Parts {
    fn message<'a>(&mut self, bytes: &'a [u8], level: u8, depth: usize) -> Result<Message<'a>> {
        let mut message = Message {
            raw_message: Cow::Borrowed(bytes),
            ..Message::default()
        };
        self.part(&mut message, bytes, false, level, depth)?;
        Ok(message)
    }

    fn part<'a>(
        &mut self,
        message: &mut Message<'a>,
        bytes: &'a [u8],
        digest: bool,
        level: u8,
        depth: usize,
    ) -> Result<u32> {
        // MIME delimiters and header bytes are already bounded by the
        // input, and displayed parts by max_blocks. They are not archive
        // entries. Never abandon the following siblings at the depth cap.
        let mut part = MessagePart::default();
        let mut stream = MessageStream::new(bytes);
        let mut complete = stream.parse_headers(&self.parser, &mut part.headers);
        if stream.offset() == bytes.len() && !bytes.is_empty() && !bytes.ends_with(b"\n") {
            let mut with_nl = Vec::with_capacity(bytes.len() + 1);
            with_nl.extend_from_slice(bytes);
            with_nl.push(b'\n');
            let mut retry_headers = Vec::new();
            let mut retry = MessageStream::new(&with_nl);
            let retry_complete = retry.parse_headers(&self.parser, &mut retry_headers);
            if !retry_headers.is_empty() {
                let cap = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
                part.headers = retry_headers
                    .into_iter()
                    .map(|mut h| {
                        h.offset_field = h.offset_field.min(cap);
                        h.offset_start = h.offset_start.min(cap);
                        h.offset_end = h.offset_end.min(cap);
                        h.into_owned()
                    })
                    .collect();
                complete = retry_complete;
            }
        }
        if !complete && part.headers.is_empty() && depth == 0 {
            return Err(invalid("invalid email"));
        }
        let body = &bytes[stream.offset()..];
        let id = message.parts.len() as u32;
        let kind = part.content_type();
        // Only the subject of an attached message below the heading limit
        // can be shown, so don't descend any further.
        if level > MAX_LEVEL {
            message.parts.push(part);
            return Ok(id);
        }
        let nested = is(&part, "message", "rfc822")
            || is(&part, "message", "global")
            || (digest && kind.is_none());
        let multipart = kind.filter(|kind| kind.ctype() == "multipart");
        if depth == MAX_DEPTH && (nested || multipart.is_some()) {
            self.deep = true;
            message.parts.push(part);
            return Ok(id);
        }
        if let Some(kind) = multipart {
            let digest = kind.subtype() == Some("digest");
            let boundary = kind.attribute("boundary").unwrap_or_default().as_bytes();
            // Reserve the parent first. Every edge then points to a strictly
            // later part, including when a closing delimiter is missing.
            let mut children = Vec::new();
            message.parts.push(MessagePart::default());
            let closed = split(body, boundary, |bytes| {
                if !bytes.is_empty() {
                    children.push(self.part(message, bytes, digest, level, depth + 1)?);
                }
                Ok(())
            })?;
            self.cut |= !closed || children.is_empty();
            part.body = PartType::Multipart(children);
            message.parts[id as usize] = part;
            return Ok(id);
        }

        let decoded = match part.content_transfer_encoding() {
            Some(s) if s.eq_ignore_ascii_case("base64") => {
                let text = kind.is_none_or(|kind| matches!(kind.ctype(), "text" | "message"));
                let charset = kind.and_then(|k| k.attribute("charset"));
                Some(base64(body, text, charset, &mut self.cut))
            }
            Some(s) if s.eq_ignore_ascii_case("quoted-printable") => {
                Some(quoted(body, &mut self.cut))
            }
            _ => None,
        };
        if !nested || decoded.is_some() {
            self.left = self
                .left
                .checked_sub(decoded.as_ref().map_or(body.len(), Vec::len))
                .ok_or(Error::Limit(
                    "max_archive_bytes",
                    self.limits.max_archive_bytes,
                ))?;
        }
        if nested {
            let child = match decoded {
                Some(data) => self.message(&data, level + 1, depth + 1)?.into_owned(),
                None => self.message(body, level + 1, depth + 1)?,
            };
            part.body = PartType::Message(child);
            message.attachments.push(id);
        } else if kind.is_none_or(|kind| kind.ctype() == "text")
            || is(&part, "message", "delivery-status")
            || is(&part, "message", "global-delivery-status")
            || is(&part, "message", "disposition-notification")
            || is(&part, "message", "global-disposition-notification")
            || is(&part, "message", "global-headers")
        {
            let decoder = kind
                .and_then(|kind| kind.attribute("charset"))
                .and_then(|s| charset_decoder(s.as_bytes()));
            let text = if let Some(decode) = decoder {
                Cow::Owned(decode(decoded.as_deref().unwrap_or(body)))
            } else if let Some(bytes) = decoded {
                Cow::Owned(
                    String::from_utf8(bytes)
                        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
                )
            } else {
                String::from_utf8_lossy(body)
            };
            part.body = if is(&part, "text", "html") {
                PartType::Html(text)
            } else {
                PartType::Text(text)
            };
            if !shown(&part) {
                message.attachments.push(id);
            }
        } else {
            part.body = PartType::Binary(decoded.map_or(Cow::Borrowed(body), Cow::Owned));
            message.attachments.push(id);
        }
        message.parts.push(part);
        Ok(id)
    }
}

/// RFC 2045 §6.8. Ignore transport whitespace and skip nonalphabet
/// bytes with a warning. Padding ends the data. A cut final group of
/// two or three symbols still gives one or two bytes.
fn base64(raw: &[u8], text: bool, charset: Option<&str>, cut: &mut bool) -> Vec<u8> {
    let mut data = Vec::with_capacity(raw.len());
    let mut padding = 0;
    let mut bad = None;
    'lines: for line in lines(raw) {
        // Most lines hold nothing but the signs of the alphabet.
        let signs = without_break(line);
        if padding == 0 && signs.iter().fold(true, |all, byte| all & symbol(*byte)) {
            data.extend_from_slice(signs);
            continue;
        }
        for &byte in line {
            match byte {
                b' ' | b'\r' | b'\n' | b'\t' => {}
                b'=' if padding < 2 => padding += 1,
                _ if padding != 0 => {
                    *cut = true;
                    break 'lines;
                }
                _ if symbol(byte) => data.push(byte),
                _ => {
                    *cut = true;
                    bad.get_or_insert(data.len());
                }
            }
        }
    }
    *cut |= !(data.len() + padding).is_multiple_of(4);
    let mut decoded = base64_decode(&data).unwrap_or_default();
    if let Some(first) = bad.filter(|_| text) {
        // An invalid character may have replaced a symbol and shifted
        // every following bit. Keep only bytes known to be intact if the
        // result is not valid text in the declared encoding.
        let encoding = charset
            .and_then(|s| encoding_rs::Encoding::for_label(s.as_bytes()))
            .unwrap_or(encoding_rs::UTF_8);
        let valid = |bytes: &[u8]| {
            encoding
                .decode_without_bom_handling_and_without_replacement(bytes)
                .is_some_and(|s| !s.chars().any(|c| c.is_control() && !c.is_whitespace()))
        };
        if !valid(&decoded) {
            decoded.truncate(first * 3 / 4);
            if encoding == encoding_rs::UTF_8
                && let Err(error) = std::str::from_utf8(&decoded)
            {
                decoded.truncate(error.valid_up_to());
            }
        }
    }
    decoded
}

/// The letters, the digits, `+` and `/`.
fn symbol(byte: u8) -> bool {
    ((byte | 0x20).wrapping_sub(b'a') < 26)
        | (byte.wrapping_sub(b'0') < 10)
        | (byte == b'+')
        | (byte == b'/')
}

/// RFC 2045 §6.7. An equals sign starts a hex pair or a soft break,
/// including transport padding before the line end. Keep a stray equals
/// sign literally and resume decoding. Only a cut escape lacks a value.
fn quoted(raw: &[u8], cut: &mut bool) -> Vec<u8> {
    let mut data = Vec::with_capacity(raw.len());
    let mut at = 0;
    while at < raw.len() {
        let byte = raw[at];
        at += 1;
        if byte != b'=' {
            data.push(byte);
            continue;
        }
        let tail = &raw[at..];
        if let [a, b, ..] = tail
            && let (Some(high), Some(low)) =
                (char::from(*a).to_digit(16), char::from(*b).to_digit(16))
        {
            data.push((high * 16 + low) as u8);
            at += 2;
            continue;
        }
        let padding = tail
            .iter()
            .take_while(|&&b| matches!(b, b' ' | b'\t'))
            .count();
        match &tail[padding..] {
            [b'\r', b'\n', ..] => at += padding + 2,
            [b'\r' | b'\n', ..] => at += padding + 1,
            _ => {
                *cut = true;
                if tail.len() < 2 {
                    break;
                }
                data.push(b'=');
            }
        }
    }
    data
}

/// RFC 2046 §5.1.1: the entire line must be two dashes, the case-sensitive
/// token, an optional closing pair of dashes, and optional space or tab.
/// The CRLF just before the boundary belongs to it. Also accept LF mail.
fn split<'a>(
    body: &'a [u8],
    boundary: &[u8],
    mut visit: impl FnMut(&'a [u8]) -> Result<()>,
) -> Result<bool> {
    if boundary.is_empty() {
        return Ok(false);
    }
    let mut start = None;
    let mut at = 0;
    for line in lines(body) {
        let before = at;
        at += line.len();
        let Some(rest) = line
            .strip_prefix(b"--")
            .and_then(|s| s.strip_prefix(boundary))
        else {
            continue;
        };
        let rest = without_break(rest);
        let close = rest.strip_prefix(b"--");
        if !close
            .unwrap_or(rest)
            .iter()
            .all(|b| matches!(b, b' ' | b'\t'))
        {
            continue;
        }
        if let Some(start) = start {
            visit(without_break(&body[start..before]))?;
        }
        if close.is_some() {
            return Ok(true);
        }
        start = Some(at);
    }
    // A message cut short can still have a readable last part.
    if let Some(start) = start {
        visit(&body[start..])?;
    }
    Ok(false)
}

/// The lines of some bytes, each with its line feed.
fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = bytes;
    std::iter::from_fn(move || {
        let end = memchr::memchr(b'\n', rest).map_or(rest.len(), |at| at + 1);
        let (line, after) = rest.split_at(end);
        rest = after;
        (!line.is_empty()).then_some(line)
    })
}

fn without_break(bytes: &[u8]) -> &[u8] {
    bytes
        .strip_suffix(b"\r\n")
        .or_else(|| bytes.strip_suffix(b"\n"))
        .unwrap_or(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The signs of a part one by one: those of the alphabet, how much padding ends them, whether
    /// something is wrong, and how many stand before the first sign that is none.
    fn slowly(raw: &[u8]) -> (Vec<u8>, usize, bool, Option<usize>) {
        let (mut data, mut padding, mut wrong, mut bad) = (vec![], 0, false, None);
        for &byte in raw {
            match byte {
                b' ' | b'\r' | b'\n' | b'\t' => {}
                b'=' if padding < 2 => padding += 1,
                _ if padding != 0 => return (data, padding, true, bad),
                b'+' | b'/' => data.push(byte),
                _ if byte.is_ascii_alphanumeric() => data.push(byte),
                _ => {
                    wrong = true;
                    bad.get_or_insert(data.len());
                }
            }
        }
        (data, padding, wrong, bad)
    }

    #[test]
    fn whole_lines_of_base64_are_read_as_their_signs_are() {
        for byte in 0..=u8::MAX {
            let known = byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/');
            assert_eq!(symbol(byte), known, "{byte}");
        }
        let signs = b"QUJDabc019+/QUJDabc019+/QUJDabc019+/\n\r\n \t==-\xe9";
        let (mut seed, mut whole) = (11_u32, 0);
        for _ in 0..40_000 {
            let mut next = |below: usize| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (seed >> 16) as usize % below
            };
            // Most of these are right for a while.
            let length = next(40);
            let known = if next(3) == 0 { signs.len() } else { 38 };
            let raw: Vec<u8> = (0..length).map(|_| signs[next(known)]).collect();
            let (data, padding, wrong, bad) = slowly(&raw);
            let wrong = wrong || !(data.len() + padding).is_multiple_of(4);
            // Without a text the bytes stay as they are decoded.
            for text in [false, true] {
                let mut cut = false;
                let decoded = base64(&raw, text, Some("latin1"), &mut cut);
                assert_eq!(cut, wrong, "{raw:?}");
                if !text || bad.is_none() {
                    assert_eq!(decoded, base64_decode(&data).unwrap_or_default(), "{raw:?}");
                }
            }
            whole += usize::from(!wrong && data.len() > 8);
        }
        assert!(whole > 2_000, "{whole}");
    }

    #[test]
    fn lines_keep_their_ends() {
        for text in ["", "\n", "a", "a\n", "a\n\nb", "\n\n", "a\r\nb\r\n", "a\nb"] {
            let read: Vec<&[u8]> = lines(text.as_bytes()).collect();
            let wanted: Vec<&[u8]> = text.as_bytes().split_inclusive(|b| *b == b'\n').collect();
            assert_eq!(read, wanted, "{text:?}");
        }
    }
}
