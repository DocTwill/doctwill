//! Avoid serializing an evidence packet solely to find out it has ample
//! room, and write the JSON of the others without Python objects. The
//! Python encoder still decides every uncertain case, including invalid input.
use pyo3::{
    prelude::*,
    types::{PyBool, PyDict, PyFloat, PyInt, PyList, PyString},
};
use std::fmt::Write;

/// Whether compact JSON with unescaped Unicode proves to fit. False proves nothing.
#[pyfunction]
pub(super) fn _fits_bytes(packet: &Bound<'_, PyDict>, limit: usize) -> bool {
    object(packet, limit, 0).is_some()
}

/// A value as `json.dumps` writes it with the separators `,` and `:` and every script as it is.
/// Nothing for a value that only this encoder can judge: a number that JSON does not have, a key
/// that is no text, text that UTF-8 cannot hold, a class of its own, or a value within itself.
#[pyfunction]
pub(super) fn _json(value: &Bound<'_, PyAny>) -> Option<String> {
    let mut out = String::new();
    write(value, &mut out, 0)?;
    Some(out)
}

pub(super) fn write(value: &Bound<'_, PyAny>, out: &mut String, depth: usize) -> Option<()> {
    if depth > 32 {
        return None;
    }
    if let Ok(text) = value.cast_exact::<PyString>() {
        quote(text, out)?;
    } else if let Ok(dict) = value.cast_exact::<PyDict>() {
        out.push('{');
        for (at, (key, value)) in dict.iter().enumerate() {
            out.push_str(if at == 0 { "" } else { "," });
            quote(key.cast_exact().ok()?, out)?;
            out.push(':');
            write(&value, out, depth + 1)?;
        }
        out.push('}');
    } else if let Ok(list) = value.cast_exact::<PyList>() {
        out.push('[');
        for (at, item) in list.iter().enumerate() {
            out.push_str(if at == 0 { "" } else { "," });
            write(&item, out, depth + 1)?;
        }
        out.push(']');
    } else if value.is_none() {
        out.push_str("null");
    } else if let Ok(flag) = value.cast_exact::<PyBool>() {
        out.push_str(if flag.is_true() { "true" } else { "false" });
    } else if value.is_exact_instance_of::<PyInt>() {
        write!(out, "{}", value.extract::<i64>().ok()?).ok()?;
    } else if let Ok(number) = value.cast_exact::<PyFloat>() {
        number.value().is_finite().then_some(())?;
        out.push_str(number.repr().ok()?.to_str().ok()?);
    } else {
        return None;
    }
    Some(())
}

fn quote(text: &Bound<'_, PyString>, out: &mut String) -> Option<()> {
    let text = text.to_str().ok()?;
    out.push('"');
    let mut from = 0;
    for (at, byte) in text.bytes().enumerate() {
        if byte >= 32 && byte != b'"' && byte != b'\\' {
            continue;
        }
        out.push_str(&text[from..at]);
        from = at + 1;
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            8 => out.push_str("\\b"),
            12 => out.push_str("\\f"),
            _ => write!(out, "\\u{byte:04x}").ok()?,
        }
    }
    out.push_str(&text[from..]);
    out.push('"');
    Some(())
}

fn object(dict: &Bound<'_, PyDict>, mut left: usize, depth: usize) -> Option<usize> {
    // Braces and a colon per entry, with commas between entries.
    left = left.checked_sub(2 + dict.len() * 2 - usize::from(!dict.is_empty()))?;
    for (key, value) in dict {
        left = string(key.cast_exact().ok()?, left)?;
        left = charge(&value, left, depth + 1)?;
    }
    Some(left)
}

fn string(text: &Bound<'_, PyString>, left: usize) -> Option<usize> {
    let text = text.to_str().ok()?;
    let mut left = left.checked_sub(text.len() + 2)?;
    for b in text.bytes() {
        if b < 32 {
            left = left.checked_sub(5)?; // at most \u00xx
        } else if matches!(b, b'"' | b'\\') {
            left = left.checked_sub(1)?;
        }
    }
    Some(left)
}

fn charge(value: &Bound<'_, PyAny>, mut left: usize, depth: usize) -> Option<usize> {
    if depth > 32 {
        return None;
    }
    if let Ok(text) = value.cast_exact::<PyString>() {
        return string(text, left);
    }
    if let Ok(dict) = value.cast_exact::<PyDict>() {
        return object(dict, left, depth);
    }
    if let Ok(list) = value.cast_exact::<PyList>() {
        left = left.checked_sub(2 + list.len().saturating_sub(1))?;
        for item in list {
            left = charge(&item, left, depth + 1)?;
        }
        return Some(left);
    }
    if value.is_none() || value.is_exact_instance_of::<PyBool>() {
        left.checked_sub(5)
    } else if value.is_exact_instance_of::<PyInt>() {
        value.extract::<i64>().ok()?;
        left.checked_sub(20)
    } else if let Ok(number) = value.cast_exact::<PyFloat>() {
        // A finite binary64 needs at most 17 significant digits plus sign,
        // decimal point, leading zeros or a signed three-digit exponent.
        number.value().is_finite().then_some(())?;
        left.checked_sub(32)
    } else {
        None
    }
}

/// Whether the JSON of a value is at most this many characters long, by the fewest and the most that
/// each part of it can take. Nothing where they do not decide, or where JSON may not have the value.
#[pyfunction]
pub(super) fn _json_within(value: &Bound<'_, PyAny>, limit: usize) -> Option<bool> {
    let (mut least, mut most) = (0, 0);
    match bounds(value, limit, &mut least, &mut most, 0) {
        Some(true) => (most <= limit).then_some(true),
        found => found,
    }
}

/// True for a value that JSON has, false as soon as the least passes the limit.
fn bounds(
    value: &Bound<'_, PyAny>,
    limit: usize,
    least: &mut usize,
    most: &mut usize,
    depth: usize,
) -> Option<bool> {
    if depth > 32 {
        return None;
    }
    let (few, many) = if let Ok(text) = value.cast_exact::<PyString>() {
        letters(text, limit)?
    } else if let Ok(dict) = value.cast_exact::<PyDict>() {
        let marks = 1 + 2 * dict.len();
        (marks, marks + 1)
    } else if let Ok(list) = value.cast_exact::<PyList>() {
        let marks = 1 + list.len().max(1);
        (marks, marks)
    } else if value.is_none() || value.is_exact_instance_of::<PyBool>() {
        (4, 5)
    } else if value.is_exact_instance_of::<PyInt>() {
        value.extract::<i64>().ok()?;
        (1, 20)
    } else if let Ok(number) = value.cast_exact::<PyFloat>() {
        number.value().is_finite().then_some(())?;
        (3, 24)
    } else {
        return None;
    };
    *least += few;
    *most += many;
    if let Ok(dict) = value.cast_exact::<PyDict>() {
        for (key, value) in dict {
            let (few, many) = letters(key.cast_exact().ok()?, limit)?;
            *least += few;
            *most += many;
            if *least > limit || !bounds(&value, limit, least, most, depth + 1)? {
                return Some(false);
            }
        }
    } else if let Ok(list) = value.cast_exact::<PyList>() {
        for item in list {
            if *least > limit || !bounds(&item, limit, least, most, depth + 1)? {
                return Some(false);
            }
        }
    }
    Some(*least <= limit)
}

/// The fewest and the most characters of a string. What JSON escapes in one past the limit does not matter.
fn letters(text: &Bound<'_, PyString>, limit: usize) -> Option<(usize, usize)> {
    let least = text.len().ok()? + 2;
    if least > limit {
        return Some((least, least));
    }
    let escaped = |b: u8| match b {
        0..32 => 5,
        b'"' | b'\\' => 1,
        _ => 0,
    };
    Some((
        least,
        least + text.to_str().ok()?.bytes().map(escaped).sum::<usize>(),
    ))
}
