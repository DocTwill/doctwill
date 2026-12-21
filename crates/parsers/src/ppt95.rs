//! PowerPoint 95 (version 7.0) binary `.ppt` parser.
//!
//! PowerPoint 95 wraps its `PowerPoint Document` stream in 16-byte record
//! headers `(rec_type: u32, ver: u32, rec_len: u32, inst: u32)` where
//! `ver == 0xFFFF` marks a container, alongside a `Header` stream starting
//! with `"Microsoft (R) PowerPoint (R)"` and a `PersistentStorage Directory`
//! stream. `office_oxide::ppt` only reads PowerPoint 97–2003 8-byte record
//! headers, returning an empty document for PowerPoint 95 decks.
use crate::services::Session;
use doctwill_core::{Builder, Kind, Result, Source};
use office_oxide::cfb::CfbReader;
use std::io::Cursor;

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
}

struct WalkFrame<'a> {
    buf: &'a [u8],
    at: usize,
    in_notes: bool,
    text_type: Option<u32>,
    depth: usize,
}

/// If `bytes` is a PowerPoint 95 CFB presentation, parse its slides and notes
/// into `out` and return `Ok(true)`. Returns `Ok(false)` for PowerPoint 97+
/// or any non-PPT95 file so the normal pipeline handles it untouched.
pub(crate) fn try_parse(out: &mut Builder, bytes: &[u8], session: &mut Session) -> Result<bool> {
    if memchr::memmem::find(bytes, b"Microsoft (R) PowerPoint").is_none()
        && memchr::memmem::find(bytes, b"P\0e\0r\0s\0i\0s\0t\0e\0n\0t\0S\0t\0o\0r\0a\0g\0e")
            .is_none()
    {
        return Ok(false);
    }
    let Ok(mut file) = CfbReader::new(Cursor::new(bytes)) else {
        return Ok(false);
    };
    // Dual-storage "PowerPoint 95 & 97" decks carry a richer PPT 97-2003 copy
    // under PP97_DUALSTORAGE; leave those to the PPT 97+ pipeline.
    if file
        .open_stream_by_path("PP97_DUALSTORAGE/PowerPoint Document")
        .is_ok()
    {
        return Ok(false);
    }
    let header = file.open_stream("Header").ok();
    let has_psd = file.has_stream("PersistentStorage Directory");
    let header_is_ppt = header
        .as_deref()
        .is_some_and(|h| h.starts_with(b"Microsoft (R) PowerPoint"));
    if !has_psd && !header_is_ppt {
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

    let encoding = if header
        .as_deref()
        .is_some_and(|h| memchr::memmem::find(h, b"Macintosh").is_some())
    {
        encoding_rs::MACINTOSH
    } else {
        encoding_rs::WINDOWS_1252
    };

    let slides = collect_slides(&stream, encoding);
    out.field("slide_count", slides.len());

    let mut notes_count = 0usize;
    let mut hidden_slides = 0usize;
    for (index, slide) in slides.into_iter().enumerate() {
        if slide.hidden {
            hidden_slides += 1;
            continue;
        }
        let note_text = join_notes(&slide.notes);
        if !note_text.is_empty() {
            notes_count += 1;
            if let Some(notes) = session.notes.as_mut() {
                notes.push((index + 1, note_text));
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
                let heading = format!("# {}", lines.join(" "));
                out.block(&heading, Kind::Heading, source.clone(), Some(1))?;
            } else {
                for line in lines {
                    out.block(line, Kind::Text, source.clone(), None)?;
                }
            }
        }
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
                let (decoded, _, _) = encoding.decode(body);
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
