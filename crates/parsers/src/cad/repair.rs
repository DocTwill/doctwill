//! A second chance for a text DXF whose record stream stopped early.
//! Only the decoder's private input changes. File identity stays with the original bytes.

use acadrust::{
    CadDocument, DxfReader, DxfReaderConfiguration, EntityType, ReadOutcome, ReadStats,
};
use std::io::Cursor;

pub(super) fn decode(bytes: &[u8], label: Option<&str>) -> acadrust::Result<ReadOutcome> {
    DxfReader::from_reader(Cursor::new(bytes.to_vec()))?
        .with_configuration(DxfReaderConfiguration {
            failsafe: true,
            default_encoding: label.map(str::to_owned),
        })
        .read_with_stats()
}

pub(super) fn empty(outcome: &ReadOutcome) -> bool {
    !outcome.stats.stream_completed
        && outcome.stats.source_records == 0
        && outcome.document.entities().next().is_none()
}

pub(super) struct Repair {
    pub bytes: Vec<u8>,
    pub notice: String,
    pub partial: bool,
}

fn code(line: &[u8]) -> Option<i32> {
    // Group codes in a DXF run through 1071 (extended data).
    std::str::from_utf8(line.trim_ascii())
        .ok()?
        .parse::<i32>()
        .ok()
        .filter(|n| (0..=1071).contains(n))
}

/// In a mixed stream, a CR followed by LF usually forms one terminator.
/// It can also be two, with an empty string value between them. Split it
/// only if the normal pairing fails and the line after it can be a code.
fn lines(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    let mut expect_code = true;
    let mut blank = None;
    while !rest.is_empty() {
        let n = memchr::memchr2(b'\r', b'\n', rest).unwrap_or(rest.len());
        let (line, end) = rest.split_at(n);
        let crlf = end.starts_with(b"\r\n");
        rest = end.get(1 + usize::from(crlf)..).unwrap_or_default();
        let number = code(line);
        if expect_code {
            // Group 0 takes a record name, never a number. A non-numeric
            // value or a sound record marker confirms the pairing so far.
            let next_is_code = || {
                code(
                    rest.split(|&b| b == b'\r' || b == b'\n')
                        .next()
                        .unwrap_or_default(),
                )
                .is_some()
            };
            if number.is_none() || (number == Some(0) && next_is_code()) {
                if let Some(at) = blank.take() {
                    // Each insertion moves only bytes since the preceding insertion.
                    out.insert(at, b'\n');
                    expect_code = false;
                }
            } else if number == Some(0) {
                blank = None;
            } else if crlf
                && blank.is_none()
                && matches!(
                    number,
                    Some(1..=9 | 300..=309 | 410..=419 | 430..=439 | 470..=479 | 999..=1009)
                )
                && next_is_code()
            {
                blank = Some(out.len() + n + 1);
            }
        } else if number.is_none() {
            blank = None;
        }
        out.extend_from_slice(line);
        if end.is_empty() {
            break;
        }
        out.push(b'\n');
        expect_code = !expect_code;
    }
    out
}

/// Look for the first complete section marker after a damaged prologue.
/// A stray quote can be attached to the first code itself.
fn first_section(bytes: &[u8]) -> Option<usize> {
    let mut offset = 0;
    let mut lines = bytes.split(|&b| b == b'\n').peekable();
    while let Some(line) = lines.next() {
        let start = if offset == 0 && line.starts_with(b"\"") {
            1
        } else {
            0
        };
        if line[start..].trim_ascii() == b"0" && lines.peek()?.trim_ascii() == b"SECTION" {
            return Some(offset + start);
        }
        offset += line.len() + 1;
    }
    None
}

#[cold]
pub(super) fn prepare(mut bytes: &[u8]) -> Option<Repair> {
    let mut reasons = vec![];
    if bytes.starts_with(b"\xff\xfe") || bytes.starts_with(b"\xfe\xff") {
        bytes = &bytes[2..];
        // UTF-16 group codes contain zero bytes. A bounded prefix suffices to
        // distinguish them from a spurious byte order mark on single-byte text.
        if bytes[..bytes.len().min(4096)].contains(&0) {
            return None;
        }
        reasons.push("ignored a misplaced UTF-16 byte order mark");
    }
    let mut fixed = if bytes
        .iter()
        .enumerate()
        .any(|(i, b)| *b == b'\r' && bytes.get(i + 1) != Some(&b'\n'))
    {
        reasons.push("normalized mixed or CR line endings");
        lines(bytes)
    } else {
        bytes.to_vec()
    };
    let first = code(fixed.split(|&b| b == b'\n').next()?);
    // A malformed group 999 comment can end the stream before its first
    // section. Complete comments never place an entity or change its layer.
    let partial = first.is_none() || (first == Some(999) && !comments_only(&fixed));
    if partial {
        let start = first_section(&fixed)?;
        fixed.drain(..start);
        reasons.push("skipped a damaged prefix before the first section");
    }
    if reasons.is_empty() {
        return None;
    }
    Some(Repair {
        bytes: fixed,
        notice: format!("DXF recovery: {}.", reasons.join(", ")),
        partial,
    })
}

fn comments_only(bytes: &[u8]) -> bool {
    let mut lines = bytes.split(|&b| b == b'\n').map(<[u8]>::trim_ascii);
    while let (Some(key), Some(value)) = (lines.next(), lines.next()) {
        if key != b"999" {
            return key == b"0" && value == b"SECTION";
        }
    }
    false
}

/// A damaged code between sections can stop the stream although the next
/// section name survives. Require both sides of the boundary: never turn
/// block members into placements by inventing a missing ENTITIES section.
#[cold]
pub(super) fn boundary(bytes: &[u8], stats: &ReadStats) -> Option<Repair> {
    let error = stats.diagnostics.last()?;
    if error.code != "stream-read-failed" || error.record_type.as_deref() != Some("ENDSEC") {
        return None;
    }
    let offset = usize::try_from(error.source_offset?).ok()?;
    let (before, rest) = bytes.split_at_checked(offset)?;
    let mut lines = rest.split(|&b| b == b'\n').map(<[u8]>::trim_ascii);
    let damaged = lines.next()?;
    if !before.trim_ascii_end().ends_with(b"\nENDSEC")
        || !damaged.ends_with(b"0")
        || code(damaged).is_some()
        || lines.next()? != b"SECTION"
        || lines.next()? != b"2"
        || !matches!(
            lines.next()?,
            b"TABLES" | b"BLOCKS" | b"ENTITIES" | b"OBJECTS"
        )
    {
        return None;
    }
    // Leave the original zero and all byte and line offsets in place.
    let mut fixed = bytes.to_vec();
    let start = bytes.len() - rest.trim_ascii_start().len();
    fixed[start..start + damaged.len() - 1].fill(b' ');
    Some(Repair {
        bytes: fixed,
        notice: "DXF recovery: repaired a damaged section marker after ENDSEC.".into(),
        partial: true,
    })
}

/// DXF group 1 can precede the layer, the visibility group 60 or an
/// attribute's invisible bit (70). A string at physical EOF is not proof
/// that the unfinished record would have been visible.
#[cold]
pub(super) fn unfinished(doc: &mut CadDocument, stats: &ReadStats, bytes: &[u8]) {
    let Some(last) = stats
        .diagnostics
        .last()
        .filter(|d| d.code == "stream-ended-early")
    else {
        return;
    };
    let Some(kind @ ("ATTRIB" | "ATTDEF" | "TEXT" | "MTEXT")) = last.record_type.as_deref() else {
        return;
    };
    // The decoder appends entities in file order. ATTRIB belongs to the
    // last INSERT, including in older files without handles.
    let Some(entity) = doc.entities().last() else {
        return;
    };
    let id = entity.common().handle;
    let same = |handle: acadrust::Handle| last.record_handle.is_none_or(|h| h == handle.value());
    if kind == "ATTRIB" {
        if let Some(EntityType::Insert(insert)) = doc.get_entity_mut(id)
            && insert
                .attributes
                .last()
                .is_some_and(|a| same(a.common.handle))
        {
            insert.attributes.pop();
        }
    } else if super::annotation::names(entity).0 == kind && same(id) && !complete_text(bytes, kind)
    {
        doc.remove_entity_arc(id);
        for block in doc.block_records.iter_mut() {
            block.entity_handles.retain(|h| *h != id);
        }
    }
}

/// In a subclassed TEXT or MTEXT the layer and visibility belong to
/// AcDbEntity. Once that subclass ends and the text line is complete,
/// a cut in later alignment fields need not discard the lettering.
fn complete_text(bytes: &[u8], kind: &str) -> bool {
    let subclass = match kind {
        "TEXT" => b"AcDbText".as_slice(),
        "MTEXT" => b"AcDbMText",
        _ => return false,
    };
    let mut lines = bytes.split_inclusive(|&b| b == b'\n');
    let (mut common, mut layer, mut body, mut complete) = (false, false, false, false);
    while let (Some(key), Some(line)) = (lines.next(), lines.next()) {
        let value = line.trim_ascii();
        match key.trim_ascii() {
            b"0" => (common, layer, body, complete) = (false, false, false, false),
            b"100" if value == b"AcDbEntity" => common = true,
            b"8" if common => layer = !value.is_empty(),
            b"100" if layer && value == subclass => body = true,
            b"1" if body => complete = line.ends_with(b"\n"),
            _ => (),
        }
    }
    complete
}
