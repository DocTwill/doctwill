// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Object stream parsing (PDF 1.5+).
//!
//! Object streams (/Type /ObjStm) allow multiple objects to be compressed together
//! in a single stream for better compression ratios. This module handles parsing
//! these streams and extracting individual objects.
//!
//! # Format
//!
//! An object stream has this structure:
//!
//! The first part contains N pairs of integers (object number, byte offset relative
//! to /First). The second part contains the actual object data.

use crate::error::{Error, Result};
use crate::object::Object;
use crate::parser::parse_object;
use std::collections::HashMap;

/// Parse an object stream and extract all objects.
///
/// For reconstruction without an authoritative index, require distinct,
/// positive object numbers. In a normal file its table identifies the entry.
///
/// # Arguments
///
/// * `stream_obj` - The object stream object (must be a Stream with /Type /ObjStm)
///
/// # Returns
///
/// A HashMap mapping object numbers to their parsed objects.
pub fn parse_object_stream(stream_obj: &Object) -> Result<HashMap<u32, Object>> {
    let unpacked = unpack(stream_obj, None, 0, 0)?;
    let mut previous = 0;
    for id in unpacked.numbers() {
        if id <= previous {
            return Err(Error::InvalidPdf(
                "Ambiguous object stream directory".into(),
            ));
        }
        previous = id;
    }
    Ok(unpacked.objects())
}

/// Modified by DocTwill: the unpacked data of an object stream. Each of its
/// objects can be parsed without the others.
#[derive(Debug)]
pub(crate) struct Unpacked {
    data: Vec<u8>,
    /// Where the objects begin.
    first: usize,
    /// The number of each object and its place behind `first`, by number. Those
    /// with the same number stay in the order of the stream.
    places: Vec<(u32, usize)>,
}

impl Unpacked {
    /// The memory that this takes.
    pub(crate) fn bytes(&self) -> usize {
        self.data.capacity() + self.places.capacity() * std::mem::size_of::<(u32, usize)>()
    }

    fn parse(&self, (number, offset): (u32, usize)) -> Option<Object> {
        let objects_data = &self.data[self.first..];
        // The offset is relative to the start of objects_data
        if offset >= objects_data.len() {
            log::warn!(
                "Object {} offset {} is beyond stream data length {}",
                number,
                offset,
                objects_data.len()
            );
            return None;
        }
        match parse_object(&objects_data[offset..]) {
            Ok((_remaining, obj)) => Some(obj),
            Err(e) => {
                log::warn!(
                    "Failed to parse object {} from stream at offset {}: {:?}",
                    number,
                    offset,
                    e
                );
                None
            }
        }
    }

    /// The numbers of the objects.
    pub(crate) fn numbers(&self) -> impl Iterator<Item = u32> + '_ {
        self.places.iter().map(|place| place.0)
    }

    /// All objects by number. Of several with one number the last counts that
    /// can be parsed.
    pub(crate) fn objects(&self) -> HashMap<u32, Object> {
        let places = self.places.iter();
        places
            .filter_map(|&place| Some((place.0, self.parse(place)?)))
            .collect()
    }

    /// The object that [`Self::objects`] has under this number.
    pub(crate) fn object(&self, number: u32) -> Option<Object> {
        let end = self.places.partition_point(|place| place.0 <= number);
        let same = self.places[..end].iter().rev();
        let mut same = same.take_while(|place| place.0 == number);
        same.find_map(|&place| self.parse(place))
    }
}

/// Parse an object stream with optional decryption.
///
/// PDF Spec: Object streams (PDF 1.5+) can be encrypted like any other stream.
/// The encryption must be applied before decompression.
///
/// # Arguments
///
/// * `stream_obj` - The object stream object (must be a Stream with /Type /ObjStm)
/// * `decryption_fn` - Optional decryption function (from EncryptionHandler)
/// * `obj_num` - Object number (for encryption key derivation)
/// * `gen_num` - Generation number (for encryption key derivation)
///
/// # Returns
///
/// A HashMap mapping object numbers to their parsed objects.
///
/// # Errors
///
/// Returns an error if:
/// - The object is not a stream
/// - The stream is not a valid object stream (/Type /ObjStm)
/// - Required dictionary entries (/N, /First) are missing
/// - Stream decoding/decryption fails
/// - Object parsing fails
pub fn parse_object_stream_with_decryption(
    stream_obj: &Object,
    decryption_fn: Option<&dyn Fn(&[u8]) -> Result<Vec<u8>>>,
    obj_num: u32,
    gen_num: u32,
) -> Result<HashMap<u32, Object>> {
    Ok(unpack(stream_obj, decryption_fn, obj_num, gen_num)?.objects())
}

/// Unpack an object stream without parsing its objects. See
/// [`parse_object_stream_with_decryption`] for the arguments and the errors.
pub(crate) fn unpack(
    stream_obj: &Object,
    decryption_fn: Option<&dyn Fn(&[u8]) -> Result<Vec<u8>>>,
    obj_num: u32,
    gen_num: u32,
) -> Result<Unpacked> {
    // Extract stream dictionary and data
    let dict = match stream_obj {
        Object::Stream { dict, .. } => dict,
        _ => {
            return Err(Error::InvalidPdf(
                "object stream is not a Stream object".to_string(),
            ))
        }
    };

    // Verify this is an object stream
    if let Some(type_obj) = dict.get("Type") {
        if let Some(type_name) = type_obj.as_name() {
            if type_name != "ObjStm" {
                return Err(Error::InvalidPdf(format!(
                    "expected /Type /ObjStm, got /Type /{}",
                    type_name
                )));
            }
        }
    }

    // Get required parameters
    let n = dict
        .get("N")
        .and_then(|o| o.as_integer())
        .ok_or_else(|| Error::InvalidPdf("object stream missing /N entry".to_string()))?;

    let first = dict
        .get("First")
        .and_then(|o| o.as_integer())
        .ok_or_else(|| Error::InvalidPdf("object stream missing /First entry".to_string()))?;

    // Validate parameters
    if !(0..=1_000_000).contains(&n) {
        return Err(Error::InvalidPdf(format!(
            "invalid object stream /N value: {}",
            n
        )));
    }

    if !(0..=10_000_000).contains(&first) {
        return Err(Error::InvalidPdf(format!(
            "invalid object stream /First value: {}",
            first
        )));
    }

    let n = n as usize;
    let first = first as usize;

    // Decode the stream data (with decryption if provided)
    let decoded_data =
        stream_obj.decode_stream_data_with_decryption(decryption_fn, obj_num, gen_num)?;

    // Validate decoded data size
    if decoded_data.len() < first {
        return Err(Error::InvalidPdf(format!(
            "object stream data too short: {} bytes, expected at least {}",
            decoded_data.len(),
            first
        )));
    }

    // Parse the pairs section (before /First)
    let pairs_data = &decoded_data[..first];
    let mut places = parse_object_number_pairs(pairs_data, n)?;
    places.sort_by_key(|place| place.0);
    Ok(Unpacked {
        data: decoded_data,
        first,
        places,
    })
}

/// Parse the pairs section of an object stream.
///
/// The pairs section contains N pairs of integers: (object_number, offset).
/// The offset is relative to the start of the objects data section.
///
/// # Arguments
///
/// * `data` - The pairs section data (before /First offset)
/// * `count` - Expected number of pairs (from /N)
///
/// # Returns
///
/// A vector of (object_number, offset) tuples.
fn parse_object_number_pairs(data: &[u8], count: usize) -> Result<Vec<(u32, usize)>> {
    let mut pairs = Vec::with_capacity(count);
    let mut remaining = data;

    for i in 0..count {
        // Skip whitespace
        remaining = skip_whitespace(remaining);

        // Parse object number
        let (rest, obj_num_str) =
            read_integer_string(remaining).ok_or_else(|| Error::ParseError {
                offset: 0,
                reason: format!("failed to parse object number for pair {}", i),
            })?;

        let obj_num: u32 = obj_num_str.parse().map_err(|_| Error::ParseError {
            offset: 0,
            reason: format!("invalid object number: {}", obj_num_str),
        })?;

        remaining = skip_whitespace(rest);

        // Parse offset
        let (rest, offset_str) =
            read_integer_string(remaining).ok_or_else(|| Error::ParseError {
                offset: 0,
                reason: format!("failed to parse offset for pair {}", i),
            })?;

        let offset: usize = offset_str.parse().map_err(|_| Error::ParseError {
            offset: 0,
            reason: format!("invalid offset: {}", offset_str),
        })?;

        pairs.push((obj_num, offset));
        remaining = rest;
    }

    Ok(pairs)
}

/// Skip PDF whitespace characters.
///
/// PDF whitespace: null (0), tab (9), LF (10), FF (12), CR (13), space (32)
fn skip_whitespace(data: &[u8]) -> &[u8] {
    let mut i = 0;
    while i < data.len() {
        match data[i] {
            0 | 9 | 10 | 12 | 13 | 32 => i += 1,
            _ => break,
        }
    }
    &data[i..]
}

/// Read an integer string from the input.
///
/// Reads consecutive digit characters (with optional leading sign).
/// Returns the remaining input and the integer string.
fn read_integer_string(data: &[u8]) -> Option<(&[u8], String)> {
    if data.is_empty() {
        return None;
    }

    let mut i = 0;

    // Optional sign
    if data[i] == b'+' || data[i] == b'-' {
        i += 1;
    }

    // Must have at least one digit
    let start = i;
    while i < data.len() && data[i].is_ascii_digit() {
        i += 1;
    }

    if i == start {
        return None; // No digits found
    }

    let int_str = String::from_utf8_lossy(&data[..i]).to_string();
    Some((&data[i..], int_str))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_object_is_the_same_as_among_all() {
        // The second 4 cannot be parsed, the second 5 can, and 7 lies behind
        // the end. The numbers are in no order.
        let data = "9 0 4 2 5 4 4 6 5 8 7 99 1 2 3 ) 8";
        let first = data.find("1 2").unwrap() as i64;
        let entries = [("N", 6), ("First", first)];
        let entries = entries.map(|(key, value)| (key.to_owned(), Object::Integer(value)));
        let stream = Object::Stream {
            dict: entries.into_iter().collect(),
            data: data.as_bytes().to_vec().into(),
        };
        let unpacked = unpack(&stream, None, 0, 0).unwrap();
        let all = unpacked.objects();
        let expected = [(4, 2), (5, 8), (9, 1)].map(|(id, value)| (id, Object::Integer(value)));
        assert_eq!(all, HashMap::from(expected));
        for id in 0..12 {
            assert_eq!(unpacked.object(id).as_ref(), all.get(&id), "{id}");
        }
    }
}
