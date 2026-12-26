//! Last-resort recovery of a damaged page index. Keep complete
//! dictionaries at explicit, strictly ordered offsets. Never look
//! for a page by scanning the contents of an arbitrary stream.
use crate::decoders::{FlateDecoder, StreamDecoder};
use crate::object::Object;
use crate::parser::parse_object;
use std::collections::{HashMap, HashSet};

/// An interrupted transfer can end between the last entry of a
/// trailer and its closing delimiter. Keep the complete access
/// information for the normal authentication path.
pub(super) fn trailer(input: &[u8]) -> Option<Object> {
    if input.len() > 64 << 10
        || !input.trim_ascii_start().starts_with(b"<<")
        || !input.windows(8).any(|s| s == b"/Encrypt")
    {
        return None;
    }
    let mut closed = input.to_vec();
    closed.extend_from_slice(b"\n>>");
    let (tail, object) = parse_object(&closed).ok()?;
    if !tail.trim_ascii().is_empty() {
        return None;
    }
    let dict = object.as_dict()?;
    dict.get("Root")?.as_reference()?;
    dict.get("Encrypt")?.as_reference()?;
    if !matches!(
        dict.get("ID")?.as_array()?.as_slice(),
        [Object::String(_), Object::String(_)]
    ) {
        return None;
    }
    Some(object)
}

/// The original length is an upper bound if the stream ends at
/// physical EOF. No guessed terminator and no bytes of another object.
pub(super) fn last(bytes: &[u8]) -> Option<Object> {
    if bytes.len() > 1 << 20 {
        return None;
    }
    let start = memchr::memmem::find(bytes, b"obj")? + 3;
    let input = bytes.get(start..)?;
    let at = memchr::memmem::find(input, b"stream")?;
    let (tail, object) = parse_object(input.get(..at)?).ok()?;
    let Object::Dictionary(dict) = object else {
        return None;
    };
    if !tail.trim_ascii().is_empty() || dict.get("Type")?.as_name()? != "ObjStm" {
        return None;
    }
    let rest = input.get(at + 6..)?;
    let data = rest
        .strip_prefix(b"\r\n")
        .or_else(|| rest.strip_prefix(b"\n"))?;
    let length = usize::try_from(dict.get("Length")?.as_integer()?).ok()?;
    if data.len() > length
        || memchr::memmem::find(data, b"endstream").is_some()
        || memchr::memmem::find(data, b"endobj").is_some()
    {
        return None;
    }
    Some(Object::Stream {
        dict,
        data: bytes::Bytes::copy_from_slice(data),
    })
}

fn number(bytes: &[u8]) -> Option<u32> {
    if bytes.len() > 10 || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

/// Read only the index prefix that leads to well-formed page
/// dictionaries. A broken index tail must not shift earlier entries.
pub(super) fn pages(container: &Object, room: &mut usize) -> Option<HashMap<u32, Object>> {
    let Object::Stream { dict, data } = container else {
        return None;
    };
    let n = usize::try_from(dict.get("N")?.as_integer()?).ok()?;
    let first = usize::try_from(dict.get("First")?.as_integer()?).ok()?;
    if !(1..=4096).contains(&n)
        || first > 128 << 10
        || dict.contains_key("DecodeParms")
        || dict.get("Filter")?.as_name()? != "FlateDecode"
    {
        return None;
    }
    *room = room.checked_sub(data.len())?;
    // A failing inflater can spend its whole allowance. Reserve that
    // amount up front, then return only the portion known to be unused.
    let limit = (*room).min(data.len().saturating_mul(128).clamp(64 << 10, 4 << 20));
    if limit == 0 {
        return None;
    }
    *room -= limit;
    let raw = FlateDecoder::with_limit(limit as u64).decode(data).ok()?;
    *room += limit.checked_sub(raw.len())?;
    // Only infer a damaged First when every pair fits and the
    // dictionary immediately follows a purely numeric directory.
    let start = memchr::memmem::find(&raw[..raw.len().min(128 << 10)], b"<<")?;
    let (index, body) = raw.split_at(start);
    let mut words = index
        .split(u8::is_ascii_whitespace)
        .filter(|p| !p.is_empty());
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    for _ in 0..n {
        let Some((id, offset)) = words
            .next()
            .and_then(number)
            .zip(words.next().and_then(number))
        else {
            break;
        };
        let offset = offset as usize;
        if id == 0
            || !seen.insert(id)
            || entries
                .last()
                .map_or(offset != 0, |&(_, last)| offset <= last)
        {
            return None;
        }
        entries.push((id, offset));
    }
    if start != first && (entries.len() != n || words.next().is_some()) {
        return None;
    }
    let mut out = HashMap::new();
    for (at, &(id, from)) in entries.iter().enumerate() {
        if from >= body.len() {
            break;
        }
        let end = entries
            .get(at + 1)
            .map_or(body.len(), |entry| entry.1.min(body.len()));
        let bytes = body.get(from..end)?.trim_ascii();
        if !bytes.starts_with(b"<<") {
            continue;
        }
        let Ok((rest, Object::Dictionary(obj))) = parse_object(bytes) else {
            continue;
        };
        if at + 1 < entries.len() && !rest.trim_ascii().is_empty() {
            continue;
        }
        let consistent = match obj.get("Type").and_then(Object::as_name) {
            Some("Page") => obj.get("Parent").and_then(Object::as_reference).is_some(),
            Some("Pages") => obj
                .get("Kids")
                .and_then(Object::as_array)
                .is_some_and(|kids| {
                    !kids.is_empty() && kids.iter().all(|s| s.as_reference().is_some())
                }),
            Some("Catalog") => obj.get("Pages").and_then(Object::as_reference).is_some(),
            _ => false,
        };
        if consistent {
            out.insert(id, Object::Dictionary(obj));
        }
    }
    out.values()
        .any(|o| {
            o.as_dict()
                .and_then(|d| d.get("Type"))
                .and_then(Object::as_name)
                == Some("Page")
        })
        .then_some(out)
}
