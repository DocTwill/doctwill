//! Avoid serializing an evidence packet solely to find out it has ample
//! room. Only prove that compact, unescaped-Unicode JSON fits. The Python
//! encoder still decides every uncertain case, including invalid input.
use pyo3::{
    prelude::*,
    types::{PyBool, PyDict, PyFloat, PyInt, PyList, PyString},
};

#[pyfunction]
pub(super) fn _fits_bytes(packet: &Bound<'_, PyDict>, limit: usize) -> bool {
    object(packet, limit, 0).is_some()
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
