//! PowerPoint 95 (version 7.0) binary `.ppt` parser.
//!
//! PowerPoint 95 wraps its `PowerPoint Document` stream in 16-byte record
//! headers `(rec_type: u32, ver: u32, rec_len: u32, inst: u32)` where
//! `ver == 0xFFFF` marks a container, alongside a `Header` stream starting
//! with `"Microsoft (R) PowerPoint (R)"` and a `PersistentStorage Directory`
//! stream. `office_oxide::ppt` only reads PowerPoint 97–2003 8-byte record
//! headers, returning an empty document for PowerPoint 95 decks.
use crate::services::{Beside, Session};
use crate::slide_titles::LEVEL;
use doctwill_core::{Builder, Kind, Result, Source, marks};
use office_oxide::cfb::CfbReader;
use std::io::{Read, Seek};

const CONTAINER: u32 = 0xFFFF;
const ROOT: u32 = 0x0003;
const DOCUMENT: u32 = 0x03E8;
const SLIDE: u32 = 0x03EE;
const NOTES: u32 = 0x03F0;
const MAIN_MASTER: u32 = 0x03F8;
const SLIDE_SHOW_INFO: u32 = 0x03F9;
const SLIDE_LIST: u32 = 0x07D0;
const SLIDE_LIST_USER_INST: u32 = 10;
const TEXT_BODY: u32 = 0x0FA2;
const TEXT_HEADER: u32 = 0x0FA3;
const TEXT_CONTAINER: u32 = 0x0FE0;
const TEXT_ATOM: u32 = 0x07EE;
const TEXT_ATOM_INST: u32 = 53;
const MAX_DEPTH: usize = 32;

struct SlideData {
    runs: Vec<(Option<u32>, String)>,
    notes: Vec<String>,
    hidden: bool,
    damaged: bool,
    uncertain: bool,
}

struct WalkFrame<'a> {
    buf: &'a [u8],
    at: usize,
    in_notes: bool,
    text_type: Option<u32>,
    depth: usize,
}

/// The code page of the SummaryInformation property set (MS-OLEPS,
/// PID_CODEPAGE). It is a hint for the deck. The text atoms still
/// have to corroborate it.
fn summary_page(data: &[u8]) -> Option<u16> {
    use crate::xls_records::{long, word};
    const SUMMARY: [u8; 16] = [
        0xe0, 0x85, 0x9f, 0xf2, 0xf9, 0x4f, 0x68, 0x10, 0xab, 0x91, 0x08, 0x00, 0x2b, 0x27, 0xb3,
        0xd9,
    ];
    if word(data, 0)? != 0xfffe
        || word(data, 2)? > 1
        || long(data, 24)? != 1
        || data.get(28..44)? != SUMMARY
    {
        return None;
    }
    let offset = long(data, 44)? as usize;
    if offset < 48 || !offset.is_multiple_of(4) {
        return None;
    }
    let set = data.get(offset..)?;
    let set = set.get(..long(set, 0)? as usize)?;
    let count = long(set, 4)? as usize;
    let end = count.checked_mul(8)?.checked_add(8)?;
    let mut pages = set
        .get(8..end)?
        .as_chunks::<8>()
        .0
        .iter()
        .filter(|&pair| long(pair, 0) == Some(1));
    let at = long(pages.next()?, 4)? as usize;
    if pages.next().is_some() || at < end || !at.is_multiple_of(4) {
        return None;
    }
    let value = set.get(at..)?;
    if long(value, 0)? != 2 || word(value, 6)? != 0 {
        return None;
    }
    word(value, 4)
}

fn east(ch: char) -> bool {
    matches!(ch, '\u{3040}'..='\u{30ff}'|'\u{3400}'..='\u{9fff}'|'\u{ac00}'..='\u{d7a3}'|'\u{ff66}'..='\u{ff9f}')
}

/// A caller should hear when several adjacent high bytes can represent
/// East Asian letters and no code page identifies them. Never choose a
/// language by guessing at a short label.
fn uncertain(raw: &[u8]) -> bool {
    if !raw.windows(2).any(|pair| pair.iter().all(|b| *b >= 0x80)) {
        return false;
    }
    [
        encoding_rs::SHIFT_JIS,
        encoding_rs::BIG5,
        encoding_rs::GBK,
        encoding_rs::EUC_KR,
    ]
    .iter()
    .any(|page| {
        page.decode_without_bom_handling_and_without_replacement(raw)
            .is_some_and(|text| text.contains(east))
    })
}

/// If `bytes` is a PowerPoint 95 CFB presentation, parse its slides and notes
/// into `out` and return `Ok(true)`. Returns `Ok(false)` for PowerPoint 97+
/// or any non-PPT95 file so the normal pipeline handles it untouched.
pub(crate) fn try_parse(
    out: &mut Builder,
    file: &mut CfbReader<impl Read + Seek>,
    session: &mut Session,
) -> Result<bool> {
    let header = file.open_stream("Header").ok();
    let has_psd = file.has_stream("PersistentStorage Directory");
    let header_is_ppt = header
        .as_deref()
        .is_some_and(|h| h.starts_with(b"Microsoft (R) PowerPoint"));
    if !has_psd && !header_is_ppt {
        return Ok(false);
    }
    // Dual-storage "PowerPoint 95 & 97" decks carry a richer PPT 97-2003 copy
    // under PP97_DUALSTORAGE; leave those to the PPT 97+ pipeline.
    if file
        .open_stream_by_path("PP97_DUALSTORAGE/PowerPoint Document")
        .is_ok()
    {
        return Ok(false);
    }
    let Ok(stream) = file.open_stream("PowerPoint Document") else {
        return Ok(false);
    };
    let Some((rt, ver, _, _, _)) = next_record(&stream, 0) else {
        return Ok(false);
    };
    if ver != CONTAINER || !matches!(rt, ROOT | DOCUMENT) {
        return Ok(false);
    }

    let declared = file
        .open_stream("\u{5}SummaryInformation")
        .ok()
        .and_then(|data| summary_page(&data));
    let encoding = if header
        .as_deref()
        .is_some_and(|h| memchr::memmem::find(h, b"Macintosh").is_some())
    {
        encoding_rs::MACINTOSH
    } else {
        match declared {
            Some(932) => encoding_rs::SHIFT_JIS,
            Some(936) => encoding_rs::GBK,
            Some(949) => encoding_rs::EUC_KR,
            Some(950) => encoding_rs::BIG5,
            _ => encoding_rs::WINDOWS_1252,
        }
    };

    let slides = collect_slides(&stream, encoding);
    out.field("slide_count", slides.len());

    let mut notes_count = 0usize;
    let mut hidden_slides = 0usize;
    let (mut damaged, mut possible) = (false, false);
    for (index, slide) in slides.into_iter().enumerate() {
        if slide.hidden {
            hidden_slides += 1;
            continue;
        }
        damaged |= slide.damaged;
        possible |= slide.uncertain;
        let note_text = join_notes(&slide.notes);
        if !note_text.is_empty() {
            notes_count += 1;
            if let Some(notes) = session.notes.as_mut() {
                notes.push((Beside::Slide(index + 1), note_text));
            }
        }
        if session.options.location_markers {
            out.mark("slide", index + 1);
        }
        let source = Source::Slide { slide: index + 1 };
        for (text_type, text) in slide.runs {
            let lines: Vec<&str> = text
                .split(['\r', '\n', '\u{000B}'])
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect();
            if lines.is_empty() {
                continue;
            }
            if matches!(text_type, Some(0 | 6)) {
                let heading = marks::own("## ") + &lines.join(" ");
                out.prose(&heading, Kind::Heading, source.clone(), Some(LEVEL))?;
            } else {
                for line in lines {
                    out.prose(line, Kind::Text, source.clone(), None)?;
                }
            }
        }
    }
    if damaged {
        out.warn("Some PowerPoint 95 letters are not valid in the indicated code page.".into());
    } else if possible && declared != Some(1252) {
        out.warn("The PowerPoint 95 code page could not be confirmed for some text. Those bytes were read as Windows-1252.".into());
    }
    crate::visibility::left_out(out, "slides", hidden_slides);
    crate::visibility::left_out(out, "notes", notes_count);
    Ok(true)
}

fn next_record(data: &[u8], at: usize) -> Option<(u32, u32, u32, &[u8], usize)> {
    let head = data.get(at..at.checked_add(16)?)?;
    let rt = u32::from_le_bytes(head[0..4].try_into().ok()?);
    let ver = u32::from_le_bytes(head[4..8].try_into().ok()?);
    let len = u32::from_le_bytes(head[8..12].try_into().ok()?) as usize;
    let inst = u32::from_le_bytes(head[12..16].try_into().ok()?);
    let start = at + 16;
    let end = start.checked_add(len)?.min(data.len());
    Some((rt, ver, inst, &data[start..end], end))
}

fn collect_slides(stream: &[u8], encoding: &'static encoding_rs::Encoding) -> Vec<SlideData> {
    let mut slides = Vec::new();
    let mut stack = vec![(stream, 0usize, 0usize)];
    while let Some((buf, at, depth)) = stack.pop() {
        let Some((rt, ver, inst, body, next)) = next_record(buf, at) else {
            continue;
        };
        stack.push((buf, next, depth));
        if depth >= MAX_DEPTH {
            continue;
        }
        match rt {
            SLIDE_LIST if ver == CONTAINER && inst == SLIDE_LIST_USER_INST => {
                let mut sat = 0;
                while let Some((srt, sver, _, sbody, snext)) = next_record(body, sat) {
                    sat = snext;
                    if srt == SLIDE && sver == CONTAINER {
                        slides.push(extract_slide(sbody, encoding));
                    }
                }
            }
            ROOT | DOCUMENT if ver == CONTAINER => {
                stack.push((body, 0, depth + 1));
            }
            _ => {}
        }
    }
    slides
}

fn extract_slide(slide_body: &[u8], encoding: &'static encoding_rs::Encoding) -> SlideData {
    let mut runs = Vec::new();
    let mut notes = Vec::new();
    let mut hidden = false;
    let (mut damaged, mut possible) = (false, false);
    let mut stack = vec![WalkFrame {
        buf: slide_body,
        at: 0,
        in_notes: false,
        text_type: None,
        depth: 0,
    }];
    while let Some(frame) = stack.pop() {
        let Some((rt, ver, inst, body, next)) = next_record(frame.buf, frame.at) else {
            continue;
        };
        stack.push(WalkFrame { at: next, ..frame });
        if frame.depth >= MAX_DEPTH {
            continue;
        }
        match rt {
            SLIDE_SHOW_INFO if frame.depth == 0 && body.len() >= 20 => {
                let flags = u32::from_le_bytes(body[16..20].try_into().unwrap());
                if flags & 0x04 != 0 {
                    hidden = true;
                }
            }
            NOTES if ver == CONTAINER => {
                stack.push(WalkFrame {
                    buf: body,
                    at: 0,
                    in_notes: true,
                    text_type: None,
                    depth: frame.depth + 1,
                });
            }
            MAIN_MASTER => {}
            TEXT_BODY if ver == CONTAINER => {
                let mut tt = frame.text_type;
                let mut children = Vec::new();
                let mut q = 0;
                while let Some((qrt, qver, _, qbody, qnext)) = next_record(body, q) {
                    q = qnext;
                    if qrt == TEXT_HEADER && qbody.len() >= 4 {
                        tt = Some(u32::from_le_bytes(qbody[0..4].try_into().unwrap()));
                    } else if qrt == TEXT_CONTAINER && qver == CONTAINER {
                        children.push(qbody);
                    }
                }
                for child in children.into_iter().rev() {
                    stack.push(WalkFrame {
                        buf: child,
                        at: 0,
                        in_notes: frame.in_notes,
                        text_type: tt,
                        depth: frame.depth + 1,
                    });
                }
            }
            TEXT_ATOM if ver == 0 && inst == TEXT_ATOM_INST && !body.is_empty() => {
                let (mut decoded, used, bad) = encoding.decode(body);
                if used == encoding_rs::WINDOWS_1252 {
                    possible = possible || uncertain(body);
                } else if used == encoding
                    && encoding != encoding_rs::MACINTOSH
                    && !body.is_ascii()
                    && !decoded.contains(east)
                {
                    // A different program may have updated the property set.
                    // A Western word alone is no reason to switch alphabets.
                    decoded = encoding_rs::WINDOWS_1252.decode(body).0;
                    possible = true;
                } else {
                    damaged |= bad;
                }
                let text = decoded.into_owned();
                if frame.in_notes {
                    notes.push(text);
                } else {
                    runs.push((frame.text_type, text));
                }
            }
            _ if ver == CONTAINER => {
                stack.push(WalkFrame {
                    buf: body,
                    at: 0,
                    in_notes: frame.in_notes,
                    text_type: frame.text_type,
                    depth: frame.depth + 1,
                });
            }
            _ => {}
        }
    }
    SlideData {
        runs,
        notes,
        hidden,
        damaged,
        uncertain: possible,
    }
}

fn join_notes(notes: &[String]) -> String {
    notes
        .iter()
        .flat_map(|s| s.split(['\r', '\n', '\u{000B}']))
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(rt: u32, ver: u32, inst: u32, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + body.len());
        out.extend(rt.to_le_bytes());
        out.extend(ver.to_le_bytes());
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(inst.to_le_bytes());
        out.extend(body);
        out
    }

    #[test]
    fn hidden_ppt95_slide_and_its_notes_are_omitted() {
        let text_atom = |s: &str| rec(TEXT_ATOM, 0, TEXT_ATOM_INST, s.as_bytes());
        let visible_slide = rec(
            SLIDE,
            CONTAINER,
            0,
            &[
                text_atom("SEEN95"),
                rec(NOTES, CONTAINER, 0, &text_atom("SEENnote95")),
            ]
            .concat(),
        );
        let mut ss_info = vec![0u8; 24];
        ss_info[16..20].copy_from_slice(&0x05u32.to_le_bytes()); // manual + hidden
        let hidden_slide = rec(
            SLIDE,
            CONTAINER,
            0,
            &[
                rec(SLIDE_SHOW_INFO, 1, 14, &ss_info),
                text_atom("LEAK95slide"),
                rec(NOTES, CONTAINER, 0, &text_atom("LEAK95note")),
            ]
            .concat(),
        );
        let stream = rec(
            DOCUMENT,
            CONTAINER,
            0,
            &rec(
                SLIDE_LIST,
                CONTAINER,
                SLIDE_LIST_USER_INST,
                &[visible_slide, hidden_slide].concat(),
            ),
        );
        let slides = collect_slides(&stream, encoding_rs::WINDOWS_1252);
        assert_eq!(slides.len(), 2);
        assert!(!slides[0].hidden);
        assert!(slides[1].hidden);
    }
}
