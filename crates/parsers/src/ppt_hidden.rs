//! Shapes hidden by `[MS-ODRAW]` `fHidden` (`0x03BF`: `fHidden = 0x2` with `fUsefHidden = 0x20000`)
//! on slides, masters, layouts and notes of binary PowerPoint (`.ppt` / `.pps`) files.
//!
//! `office_oxide` reads shape text without checking `fHidden` on `OfficeArtSpContainer` (`0xF004`)
//! or on the leading shape of an `OfficeArtSpgrContainer` (`0xF003`). Here every hidden shape's
//! text, outline-reference, table-anchor, OLE-reference and `metroBlob` records are neutralized in
//! place (preserving exact byte offsets so `CurrentUserAtom`, `UserEditAtom` and
//! `PersistDirectoryAtom` stay valid, and preserving `FOPT` `pib` entries so `ppt_pictures` keeps
//! matching `slide.image_refs`). When a shape's property table or container is truncated, or when
//! hidden shapes cannot be safely rewritten, the affected container or deck fails closed with an
//! incomplete warning rather than leaking potentially hidden text.
use doctwill_core::Builder;
use office_oxide::cfb::CfbReader;
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Seek, SeekFrom, Write},
};

const DOCUMENT: u16 = 0x03E8;
const SLIDE: u16 = 0x03EE;
const SLIDE_ATOM: u16 = 0x03EF;
const NOTES: u16 = 0x03F0;
const SLIDE_PERSIST: u16 = 0x03F3;
const MAIN_MASTER: u16 = 0x03F8;
const SLIDE_SHOW_INFO: u16 = 0x03F9;
const EX_OBJ_REF: u16 = 0x0411;
const OE_PLACEHOLDER: u16 = 0x0BC3;
const OUTLINE_TEXT_REF: u16 = 0x0F9E;
const TEXT_CHARS: u16 = 0x0FA0;
const TEXT_BYTES: u16 = 0x0FA8;
const ROUND_TRIP_HF_PLACEHOLDER12: u16 = 0x0FD0;
const SLIDE_LIST: u16 = 0x0FF0;
const USER_EDIT: u16 = 0x0FF5;
const CURRENT_USER: u16 = 0x0FF6;
const PERSIST_DIRECTORY: u16 = 0x1772;

const GROUP: u16 = 0xF003;
const SHAPE: u16 = 0xF004;
const FOPT: u16 = 0xF00B;
const CLIENT_TEXTBOX: u16 = 0xF00D;
const CHILD_ANCHOR: u16 = 0xF00F;
const CLIENT_DATA: u16 = 0xF011;
const SECONDARY_FOPT: u16 = 0xF121;
const TERTIARY_FOPT: u16 = 0xF122;

/// `[MS-ODRAW]` §2.3.4.44 `GroupShapeBooleanProperties` (`0x03BF`).
const FLAGS: u16 = 0x03BF;
const F_HIDDEN: u32 = 0x0000_0002;
const F_USE_HIDDEN: u32 = 0x0002_0000;
/// `[MS-ODRAW]` §2.3.4.41 `metroBlob` (`0x03A9`) and §2.3.21.1 `gtextUNICODE` (`0x00C0`).
const METRO_BLOB: u16 = 0x03A9;
const GTEXT_UNICODE: u16 = 0x00C0;

/// `CurrentUserAtom.headerToken` of an encrypted deck, which `office_oxide` rejects itself.
const ENCRYPTED: u32 = 0xF3D1_C4DF;
const MAX_EDIT_CHAIN: usize = 4096;
const MAX_DEPTH: usize = 64;

/// Result of concealing hidden binary PPT shapes before `office_oxide` reads the deck.
pub(crate) struct Outcome {
    /// Rewritten compound-file bytes when any record was neutralized; `None` when unchanged.
    pub(crate) bytes: Option<Vec<u8>>,
    /// Fail closed: hidden shapes or damaged visibility records could not be safely removed,
    /// so the caller must withhold unverified text rather than risk leaking hidden shapes.
    pub(crate) withhold_all: bool,
    /// True when at least one container failed closed due to truncated visibility records.
    pub(crate) had_unreadable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HiddenState {
    Visible,
    Hidden,
    Unreadable,
}

fn read_u16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn read_u32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Strict record header inside `data[..limit]`: returns `(ver, inst, kind, body_start, body_end)`
/// only when the full header and declared body fit inside `limit`.
fn strict_rec(data: &[u8], at: usize, limit: usize) -> Option<(u16, u16, u16, usize, usize)> {
    let body_start = at.checked_add(8)?;
    if body_start > limit || limit > data.len() {
        return None;
    }
    let word = read_u16(data, at)?;
    let kind = read_u16(data, at + 2)?;
    let len = read_u32(data, at + 4)? as usize;
    let body_end = body_start.checked_add(len)?;
    if body_end > limit {
        return None;
    }
    Some((word & 0xF, word >> 4, kind, body_start, body_end))
}

/// Lenient record step (clamping body to `limit`), used only when neutralizing an already
/// damaged container so every reachable text atom inside it is scrubbed.
fn clamped_rec(data: &[u8], at: usize, limit: usize) -> Option<(u16, u16, u16, usize, usize)> {
    let body_start = at.checked_add(8)?;
    if body_start > limit || limit > data.len() {
        return None;
    }
    let word = read_u16(data, at)?;
    let kind = read_u16(data, at + 2)?;
    let len = read_u32(data, at + 4)? as usize;
    let body_end = body_start.saturating_add(len).min(limit);
    Some((word & 0xF, word >> 4, kind, body_start, body_end))
}

/// Inspect a `SHAPE` (`0xF004`) body for `[MS-ODRAW]` `0x03BF` (`fHidden` + `fUsefHidden`).
/// Returns `Unreadable` if any child record or property table is truncated or malformed.
fn shape_hidden_state(stream: &[u8], start: usize, end: usize) -> HiddenState {
    let mut hidden = false;
    let mut at = start;
    while at < end {
        let Some((_, inst, kind, bs, be)) = strict_rec(stream, at, end) else {
            return HiddenState::Unreadable;
        };
        at = be;
        if !matches!(kind, FOPT | SECONDARY_FOPT | TERTIARY_FOPT) {
            continue;
        }
        let entries = usize::from(inst);
        let Some(table_end) = entries.checked_mul(6).and_then(|n| bs.checked_add(n)) else {
            return HiddenState::Unreadable;
        };
        if table_end > be {
            return HiddenState::Unreadable;
        }
        for i in 0..entries {
            let off = bs + i * 6;
            let raw = u16::from_le_bytes([stream[off], stream[off + 1]]);
            let pid = raw & 0x3FFF;
            let complex = raw & 0x8000 != 0;
            let val = u32::from_le_bytes([
                stream[off + 2],
                stream[off + 3],
                stream[off + 4],
                stream[off + 5],
            ]);
            if pid == FLAGS {
                if complex {
                    return HiddenState::Unreadable;
                }
                if val & F_USE_HIDDEN != 0 {
                    hidden = (val & F_HIDDEN) != 0;
                }
            }
        }
    }
    if hidden {
        HiddenState::Hidden
    } else {
        HiddenState::Visible
    }
}

fn is_placeholder_only(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.is_empty() || trimmed == "*"
}

fn shape_is_placeholder(stream: &[u8], start: usize, end: usize) -> bool {
    let mut at = start;
    while let Some((ver, _, kind, bs, be)) = clamped_rec(stream, at, end) {
        at = be;
        if kind == CLIENT_DATA && ver == 0xF {
            let mut cat = bs;
            while let Some((_, _, ckind, _, cbe)) = clamped_rec(stream, cat, be) {
                cat = cbe;
                if matches!(ckind, OE_PLACEHOLDER | ROUND_TRIP_HF_PLACEHOLDER12) {
                    return true;
                }
            }
        }
    }
    false
}

/// Extract non-empty text summary of a shape (if it carries text/WordArt/metroBlob/outline ref).
/// Returns `None` for picture-only or empty shapes (and for master placeholders).
fn shape_text_key(stream: &[u8], start: usize, end: usize, is_master: bool) -> Option<String> {
    if is_master && shape_is_placeholder(stream, start, end) {
        return None;
    }
    let mut texts = Vec::new();
    let mut has_ref_or_blob = false;
    collect_shape_text(
        stream,
        start,
        end,
        0,
        is_master,
        &mut texts,
        &mut has_ref_or_blob,
    );
    if !texts.is_empty() {
        Some(texts.join("\n"))
    } else if has_ref_or_blob {
        Some(format!("@offset:{start}"))
    } else {
        None
    }
}

fn collect_shape_text(
    stream: &[u8],
    start: usize,
    end: usize,
    depth: usize,
    is_master: bool,
    texts: &mut Vec<String>,
    has_ref_or_blob: &mut bool,
) {
    if depth >= MAX_DEPTH {
        return;
    }
    let mut at = start;
    while let Some((ver, inst, kind, bs, be)) = clamped_rec(stream, at, end) {
        at = be;
        match kind {
            TEXT_CHARS => {
                let (pairs, _) = stream[bs..be].as_chunks::<2>();
                let units: Vec<u16> = pairs.iter().copied().map(u16::from_le_bytes).collect();
                let decoded = String::from_utf16_lossy(&units);
                if !is_placeholder_only(&decoded) {
                    texts.push(decoded.trim().to_owned());
                }
            }
            TEXT_BYTES => {
                let decoded: String = stream[bs..be].iter().map(|&b| char::from(b)).collect();
                if !is_placeholder_only(&decoded) {
                    texts.push(decoded.trim().to_owned());
                }
            }
            OUTLINE_TEXT_REF if !is_master && be - bs >= 4 => {
                *has_ref_or_blob = true;
            }
            FOPT | SECONDARY_FOPT | TERTIARY_FOPT => {
                let entries = usize::from(inst);
                if let Some(table_end) = entries.checked_mul(6).and_then(|n| bs.checked_add(n))
                    && table_end <= be
                {
                    for i in 0..entries {
                        let off = bs + i * 6;
                        let raw = u16::from_le_bytes([stream[off], stream[off + 1]]);
                        let pid = raw & 0x3FFF;
                        let complex = raw & 0x8000 != 0;
                        if complex
                            && ((kind == TERTIARY_FOPT && pid == METRO_BLOB)
                                || pid == GTEXT_UNICODE)
                        {
                            *has_ref_or_blob = true;
                        }
                    }
                }
            }
            _ if ver == 0xF => {
                collect_shape_text(stream, bs, be, depth + 1, is_master, texts, has_ref_or_blob);
            }
            _ => {}
        }
    }
}

/// Record offsets of every text/table/OLE/downrev record inside a hidden shape so they can be
/// neutralized in place without changing stream length or disturbing `FOPT` `pib` entries.
fn neutralize_shape(
    stream: &[u8],
    start: usize,
    end: usize,
    depth: usize,
    patches: &mut Vec<usize>,
) {
    if depth >= MAX_DEPTH {
        return;
    }
    let mut at = start;
    while let Some((ver, _, kind, bs, be)) = clamped_rec(stream, at, end) {
        match kind {
            CLIENT_TEXTBOX | TEXT_CHARS | TEXT_BYTES | OUTLINE_TEXT_REF | CHILD_ANCHOR
            | EX_OBJ_REF | TERTIARY_FOPT => {
                patches.push(at);
            }
            _ if ver == 0xF => {
                neutralize_shape(stream, bs, be, depth + 1, patches);
            }
            _ => {}
        }
        at = be;
    }
}

/// Neutralize every reachable text/table/OLE/downrev record in a container whose visibility
/// could not be established (fail closed).
fn neutralize_container(
    stream: &[u8],
    start: usize,
    end: usize,
    depth: usize,
    patches: &mut Vec<usize>,
) {
    if depth >= MAX_DEPTH {
        return;
    }
    let mut at = start;
    while let Some((ver, _, kind, bs, be)) = clamped_rec(stream, at, end) {
        match kind {
            SHAPE => neutralize_shape(stream, bs, be, depth + 1, patches),
            CLIENT_TEXTBOX | TEXT_CHARS | TEXT_BYTES | OUTLINE_TEXT_REF | CHILD_ANCHOR
            | EX_OBJ_REF | TERTIARY_FOPT => {
                patches.push(at);
            }
            _ if ver == 0xF => {
                neutralize_container(stream, bs, be, depth + 1, patches);
            }
            _ => {}
        }
        at = be;
    }
}

struct ContainerReport {
    truncated: bool,
    slide_shapes: usize,
    master_keys: Vec<String>,
}

/// Inspect a `Slide`, `MainMaster`, or `Notes` container body, recording patches for hidden
/// shapes/groups and counting hidden worded shapes when `count_visible` is true.
fn inspect_container(
    stream: &[u8],
    start: usize,
    end: usize,
    is_master: bool,
    count_visible: bool,
    patches: &mut Vec<usize>,
) -> ContainerReport {
    let mut report = ContainerReport {
        truncated: false,
        slide_shapes: 0,
        master_keys: Vec::new(),
    };
    walk_tree(
        stream,
        start,
        end,
        0,
        is_master,
        count_visible,
        false,
        patches,
        &mut report,
        &mut None,
    );
    if report.truncated && count_visible {
        neutralize_container(stream, start, end, 0, patches);
    }
    report
}

#[allow(clippy::too_many_arguments)]
fn walk_tree(
    stream: &[u8],
    start: usize,
    end: usize,
    depth: usize,
    is_master: bool,
    count_visible: bool,
    in_hidden_group: bool,
    patches: &mut Vec<usize>,
    report: &mut ContainerReport,
    group_text: &mut Option<Option<String>>,
) {
    if depth >= MAX_DEPTH {
        report.truncated = true;
        return;
    }
    let mut at = start;
    while at < end {
        let Some((ver, _, kind, bs, be)) = strict_rec(stream, at, end) else {
            report.truncated = true;
            return;
        };
        at = be;
        match kind {
            GROUP if ver == 0xF => {
                let mut g_hidden = in_hidden_group;
                let mut entered_hidden_group = false;
                if !in_hidden_group {
                    match leading_group_shape_state(stream, bs, be) {
                        HiddenState::Visible => {}
                        HiddenState::Hidden => {
                            g_hidden = true;
                            entered_hidden_group = true;
                        }
                        HiddenState::Unreadable => {
                            report.truncated = true;
                            g_hidden = true;
                            entered_hidden_group = true;
                        }
                    }
                }
                if entered_hidden_group {
                    let mut captured = Some(None);
                    walk_tree(
                        stream,
                        bs,
                        be,
                        depth + 1,
                        is_master,
                        count_visible,
                        true,
                        patches,
                        report,
                        &mut captured,
                    );
                    if count_visible && let Some(Some(key)) = captured {
                        if is_master {
                            report.master_keys.push(key);
                        } else {
                            report.slide_shapes += 1;
                        }
                    }
                } else {
                    walk_tree(
                        stream,
                        bs,
                        be,
                        depth + 1,
                        is_master,
                        count_visible,
                        g_hidden,
                        patches,
                        report,
                        group_text,
                    );
                }
            }
            SHAPE if ver == 0xF => {
                let state = if in_hidden_group {
                    HiddenState::Hidden
                } else {
                    shape_hidden_state(stream, bs, be)
                };
                if state == HiddenState::Unreadable {
                    report.truncated = true;
                }
                if state != HiddenState::Visible {
                    neutralize_shape(stream, bs, be, 0, patches);
                    if count_visible && let Some(key) = shape_text_key(stream, bs, be, is_master) {
                        if let Some(slot) = group_text.as_mut() {
                            if slot.is_none() {
                                *slot = Some(key);
                            }
                        } else if is_master {
                            report.master_keys.push(key);
                        } else {
                            report.slide_shapes += 1;
                        }
                    }
                }
            }
            _ if ver == 0xF => {
                walk_tree(
                    stream,
                    bs,
                    be,
                    depth + 1,
                    is_master,
                    count_visible,
                    in_hidden_group,
                    patches,
                    report,
                    group_text,
                );
            }
            _ => {}
        }
    }
}

/// Inspect the leading `SHAPE` (`0xF004`) inside an `OfficeArtSpgrContainer` (`0xF003`).
fn leading_group_shape_state(stream: &[u8], start: usize, end: usize) -> HiddenState {
    let mut at = start;
    while at < end {
        let Some((ver, _, kind, bs, be)) = strict_rec(stream, at, end) else {
            return HiddenState::Unreadable;
        };
        at = be;
        if kind == SHAPE && ver == 0xF {
            return shape_hidden_state(stream, bs, be);
        }
    }
    HiddenState::Visible
}

fn slide_hidden(stream: &[u8], start: usize, end: usize) -> bool {
    let mut at = start;
    while let Some((_, _, kind, bs, be)) = clamped_rec(stream, at, end) {
        at = be;
        if kind == SLIDE_SHOW_INFO {
            return stream
                .get(bs + 10)
                .filter(|_| bs + 10 < be)
                .is_some_and(|flags| flags & 0x04 != 0);
        }
    }
    false
}

fn slide_master_ref(stream: &[u8], start: usize, end: usize) -> Option<u32> {
    let mut at = start;
    while let Some((_, _, kind, bs, be)) = clamped_rec(stream, at, end) {
        at = be;
        if kind == SLIDE_ATOM && be - bs >= 22 {
            let master_id = read_u32(stream, bs + 12)?;
            let flags = read_u16(stream, bs + 20)?;
            return (flags & 0x0001 != 0 && master_id != 0).then_some(master_id);
        }
    }
    None
}

fn current_user_info(current_user: &[u8]) -> Option<(u32, usize)> {
    let (ver, _, kind, bs, be) = strict_rec(current_user, 0, current_user.len())?;
    if kind != CURRENT_USER || ver == 0xF || be - bs < 12 {
        return None;
    }
    let token = read_u32(current_user, bs + 4)?;
    let offset = read_u32(current_user, bs + 8)? as usize;
    Some((token, offset))
}

fn user_edit_at(stream: &[u8], off: usize) -> Option<(u32, u32, u32)> {
    let (ver, _, kind, bs, be) = strict_rec(stream, off, stream.len())?;
    if kind != USER_EDIT || ver == 0xF || be - bs < 20 {
        return None;
    }
    Some((
        read_u32(stream, bs + 8)?,
        read_u32(stream, bs + 12)?,
        read_u32(stream, bs + 16)?,
    ))
}

fn find_latest_user_edit(stream: &[u8]) -> Option<usize> {
    let mut at = 0usize;
    let mut latest = None;
    while let Some((ver, _, kind, _, next)) = clamped_rec(stream, at, stream.len()) {
        if kind == USER_EDIT && ver != 0xF {
            latest = Some(at);
        }
        if next <= at {
            break;
        }
        at = next;
    }
    latest
}

fn parse_persist_dir(
    stream: &[u8],
    current_user: Option<&[u8]>,
) -> Option<(HashMap<u32, usize>, u32, bool)> {
    let start = current_user
        .and_then(current_user_info)
        .map(|(_, off)| off)
        .filter(|&off| user_edit_at(stream, off).is_some())
        .or_else(|| find_latest_user_edit(stream))?;
    let mut map = HashMap::new();
    let mut seen = HashSet::new();
    let mut doc_pid = None;
    let mut cur = Some(start);
    let mut complete = true;
    for _ in 0..MAX_EDIT_CHAIN {
        let Some(off) = cur else {
            break;
        };
        if !seen.insert(off) {
            complete = false;
            break;
        }
        let Some((last_edit, persist_off, dpid)) = user_edit_at(stream, off) else {
            complete = false;
            break;
        };
        if doc_pid.is_none() {
            doc_pid = Some(dpid);
        }
        let p_off = persist_off as usize;
        let Some((ver, _, kind, bs, be)) = strict_rec(stream, p_off, stream.len()) else {
            complete = false;
            break;
        };
        if kind != PERSIST_DIRECTORY || ver == 0xF {
            complete = false;
            break;
        }
        let mut pos = bs;
        while pos + 4 <= be {
            let word = read_u32(stream, pos).unwrap();
            let pid = word & 0x000F_FFFF;
            let count = (word >> 20) as usize;
            pos += 4;
            for i in 0..count {
                if pos + 4 > be {
                    complete = false;
                    break;
                }
                let entry_off = read_u32(stream, pos).unwrap() as usize;
                map.entry(pid.wrapping_add(i as u32)).or_insert(entry_off);
                pos += 4;
            }
        }
        cur = (last_edit != 0).then_some(last_edit as usize);
    }
    Some((map, doc_pid.unwrap_or(1), complete))
}

fn has_slwt_slides(stream: &[u8]) -> bool {
    let mut stack = vec![(0usize, stream.len(), 0usize)];
    while let Some((start, end, depth)) = stack.pop() {
        if depth >= MAX_DEPTH {
            continue;
        }
        let mut at = start;
        while let Some((ver, inst, kind, bs, be)) = clamped_rec(stream, at, end) {
            if kind == SLIDE_LIST && ver == 0xF && inst == 0 {
                return true;
            }
            if ver == 0xF {
                stack.push((bs, be, depth + 1));
            }
            if be <= at {
                break;
            }
            at = be;
        }
    }
    false
}

struct StreamScan {
    patches: Vec<usize>,
    hidden_shapes: usize,
    had_unreadable: bool,
    withhold_all: bool,
}

fn scan_stream(stream: &[u8], current_user: Option<&[u8]>) -> StreamScan {
    let mut patches = Vec::new();
    let mut hidden_shapes = 0usize;
    let mut master_keys: HashSet<String> = HashSet::new();
    let mut had_unreadable = false;
    let mut visited = HashSet::new();

    if let Some((persist, doc_pid, chain_ok)) = parse_persist_dir(stream, current_user) {
        let mut doc_resolved = false;
        let mut live_slides: Vec<u32> = Vec::new();
        let mut live_masters: Vec<(u32, u32)> = Vec::new();
        let mut live_notes: Vec<u32> = Vec::new();

        if let Some(&doc_off) = persist.get(&doc_pid)
            && let Some((dver, _, dkind, dbs, dbe)) = strict_rec(stream, doc_off, stream.len())
            && dkind == DOCUMENT
            && dver == 0xF
        {
            doc_resolved = true;
            let mut at = dbs;
            while let Some((cver, cinst, ckind, cbs, cbe)) = clamped_rec(stream, at, dbe) {
                at = cbe;
                if ckind == SLIDE_LIST && cver == 0xF {
                    let mut rat = cbs;
                    while let Some((_, _, rkind, rbs, rbe)) = clamped_rec(stream, rat, cbe) {
                        rat = rbe;
                        if rkind == SLIDE_PERSIST && rbe - rbs >= 16 {
                            let pid = read_u32(stream, rbs).unwrap();
                            let sid = read_u32(stream, rbs + 12).unwrap();
                            match cinst {
                                0 => live_slides.push(pid),
                                1 => live_masters.push((pid, sid)),
                                2 => live_notes.push(pid),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }

        let mut active_masters = HashSet::new();
        for &pid in &live_slides {
            let Some(&off) = persist.get(&pid) else {
                continue;
            };
            if !visited.insert(off) {
                continue;
            }
            let Some((sver, _, skind, sbs, sbe)) = strict_rec(stream, off, stream.len()) else {
                had_unreadable = true;
                if let Some((cver, _, ckind, cbs, cbe)) = clamped_rec(stream, off, stream.len())
                    && cver == 0xF
                    && ckind == SLIDE
                {
                    neutralize_container(stream, cbs, cbe, 0, &mut patches);
                }
                continue;
            };
            if skind != SLIDE || sver != 0xF {
                had_unreadable = true;
                continue;
            }
            let visible = !slide_hidden(stream, sbs, sbe);
            if visible && let Some(mid) = slide_master_ref(stream, sbs, sbe) {
                active_masters.insert(mid);
            }
            let rep = inspect_container(stream, sbs, sbe, false, visible, &mut patches);
            hidden_shapes += rep.slide_shapes;
            if rep.truncated && visible {
                had_unreadable = true;
            }
        }

        // Transitive closure of active masters (title master -> main master).
        for _ in 0..live_masters.len() {
            let before = active_masters.len();
            for &(pid, sid) in &live_masters {
                if !active_masters.contains(&sid) {
                    continue;
                }
                if let Some(&off) = persist.get(&pid)
                    && let Some((_, _, _, mbs, mbe)) = strict_rec(stream, off, stream.len())
                    && let Some(parent_mid) = slide_master_ref(stream, mbs, mbe)
                {
                    active_masters.insert(parent_mid);
                }
            }
            if active_masters.len() == before {
                break;
            }
        }

        for &(pid, sid) in &live_masters {
            let Some(&off) = persist.get(&pid) else {
                continue;
            };
            if !visited.insert(off) {
                continue;
            }
            let active = active_masters.contains(&sid);
            let Some((mver, _, mkind, mbs, mbe)) = strict_rec(stream, off, stream.len()) else {
                if active {
                    had_unreadable = true;
                }
                if let Some((cver, _, ckind, cbs, cbe)) = clamped_rec(stream, off, stream.len())
                    && cver == 0xF
                    && matches!(ckind, MAIN_MASTER | SLIDE)
                {
                    neutralize_container(stream, cbs, cbe, 0, &mut patches);
                }
                continue;
            };
            if !matches!(mkind, MAIN_MASTER | SLIDE) || mver != 0xF {
                if active {
                    had_unreadable = true;
                }
                continue;
            }
            let rep = inspect_container(stream, mbs, mbe, true, active, &mut patches);
            for key in rep.master_keys {
                master_keys.insert(key);
            }
            if rep.truncated && active {
                had_unreadable = true;
            }
        }

        for &pid in &live_notes {
            let Some(&off) = persist.get(&pid) else {
                continue;
            };
            if !visited.insert(off) {
                continue;
            }
            if let Some((nver, _, nkind, nbs, nbe)) = strict_rec(stream, off, stream.len())
                && nkind == NOTES
                && nver == 0xF
            {
                inspect_container(stream, nbs, nbe, false, false, &mut patches);
            }
        }

        // Scrub hidden shapes in any remaining top-level containers as well (e.g. if office_oxide
        // falls back after an edit-chain problem).
        scan_top_level(
            stream,
            &mut visited,
            false,
            &mut patches,
            &mut hidden_shapes,
            &mut had_unreadable,
        );
        hidden_shapes += master_keys.len();

        let persist_broken = !chain_ok || !doc_resolved;
        let withhold_all =
            persist_broken && (!patches.is_empty() || had_unreadable) && has_slwt_slides(stream);
        return StreamScan {
            patches,
            hidden_shapes,
            had_unreadable,
            withhold_all,
        };
    }

    // No UserEditAtom / PersistDirectory: inspect top-level Slide/MainMaster/Notes containers.
    scan_top_level(
        stream,
        &mut visited,
        true,
        &mut patches,
        &mut hidden_shapes,
        &mut had_unreadable,
    );
    // If SlideListWithText(0) exists without a PersistDirectory, office_oxide may read the
    // SLWT text cache directly, bypassing shape flags — fail closed if hidden or damaged shapes exist.
    let withhold_all = (!patches.is_empty() || had_unreadable) && has_slwt_slides(stream);
    StreamScan {
        patches,
        hidden_shapes,
        had_unreadable,
        withhold_all,
    }
}

fn scan_top_level(
    stream: &[u8],
    visited: &mut HashSet<usize>,
    count_visible_slides: bool,
    patches: &mut Vec<usize>,
    hidden_shapes: &mut usize,
    had_unreadable: &mut bool,
) {
    let mut at = 0usize;
    while at + 8 <= stream.len() {
        // Trailing zero-padding at the end of minimal test streams.
        if stream[at..at + 8] == [0; 8] {
            break;
        }
        let Some((ver, _, kind, bs, be)) = clamped_rec(stream, at, stream.len()) else {
            break;
        };
        if ver == 0xF && matches!(kind, SLIDE | MAIN_MASTER | NOTES) && visited.insert(at) {
            let is_master = kind == MAIN_MASTER;
            let count = count_visible_slides && kind == SLIDE && !slide_hidden(stream, bs, be);
            let declared_ok = strict_rec(stream, at, stream.len()).is_some();
            if !declared_ok {
                if count {
                    *had_unreadable = true;
                }
                neutralize_container(stream, bs, be, 0, patches);
            } else {
                let rep = inspect_container(stream, bs, be, is_master, count, patches);
                *hidden_shapes += rep.slide_shapes;
                if rep.truncated && count {
                    *had_unreadable = true;
                }
            }
        }
        if be <= at {
            break;
        }
        at = be;
    }
}

/// Conceal hidden binary PPT shapes (`0x03BF` `fHidden` + `fUsefHidden`) before `office_oxide`
/// parses the deck. Fails closed when visibility cannot be verified or written back safely.
pub(crate) fn conceal(bytes: &[u8], out: &mut Builder) -> Outcome {
    let Ok(mut reader) = CfbReader::new(Cursor::new(bytes)) else {
        return Outcome {
            bytes: None,
            withhold_all: false,
            had_unreadable: false,
        };
    };
    let (stream_path, mut stream, current_user) =
        if let Ok(main) = reader.open_stream_by_path("PP97_DUALSTORAGE/PowerPoint Document") {
            let cu = reader
                .open_stream_by_path("PP97_DUALSTORAGE/Current User")
                .or_else(|_| reader.open_stream("Current User"))
                .ok();
            ("/PP97_DUALSTORAGE/PowerPoint Document", main, cu)
        } else if let Ok(main) = reader.open_stream("PowerPoint Document") {
            let cu = reader.open_stream("Current User").ok();
            ("/PowerPoint Document", main, cu)
        } else {
            return Outcome {
                bytes: None,
                withhold_all: false,
                had_unreadable: false,
            };
        };

    if current_user
        .as_deref()
        .and_then(current_user_info)
        .is_some_and(|(token, _)| token == ENCRYPTED)
    {
        return Outcome {
            bytes: None,
            withhold_all: false,
            had_unreadable: false,
        };
    }

    let scan = scan_stream(&stream, current_user.as_deref());
    if scan.withhold_all {
        out.field("incomplete", true);
        out.warn(
            "Left out PPT text: hidden shapes could not be separated from visible ones.".into(),
        );
        return Outcome {
            bytes: None,
            withhold_all: true,
            had_unreadable: true,
        };
    }
    if scan.patches.is_empty() {
        if scan.had_unreadable {
            out.field("incomplete", true);
            out.warn("Some PPT slide or master shapes could not be checked for visibility.".into());
        }
        return Outcome {
            bytes: None,
            withhold_all: false,
            had_unreadable: scan.had_unreadable,
        };
    }

    for pos in scan.patches {
        if pos + 4 <= stream.len() {
            stream[pos..pos + 4].fill(0);
        }
    }

    let rewritten = (|| -> Option<Vec<u8>> {
        let mut file = cfb::CompoundFile::open(Cursor::new(bytes.to_vec())).ok()?;
        let mut entry = file.open_stream(stream_path).ok()?;
        entry.set_len(stream.len() as u64).ok()?;
        entry.seek(SeekFrom::Start(0)).ok()?;
        entry.write_all(&stream).ok()?;
        entry.flush().ok()?;
        drop(entry);
        file.flush().ok()?;
        Some(file.into_inner().into_inner())
    })();

    let Some(clean) = rewritten else {
        out.field("incomplete", true);
        out.warn("Left out PPT text: hidden shapes could not be removed from the file.".into());
        return Outcome {
            bytes: None,
            withhold_all: true,
            had_unreadable: true,
        };
    };

    crate::visibility::left_out(out, "shapes", scan.hidden_shapes);
    if scan.had_unreadable {
        out.field("incomplete", true);
        out.warn(
            "Left out shapes of a PPT slide or master whose visibility could not be verified."
                .into(),
        );
    }
    Outcome {
        bytes: Some(clean),
        withhold_all: false,
        had_unreadable: scan.had_unreadable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(kind: u16, body: &[u8], inst: u16, ver: u16) -> Vec<u8> {
        let mut out = ((inst << 4) | (ver & 0xF)).to_le_bytes().to_vec();
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    fn holder(kind: u16, children: &[Vec<u8>]) -> Vec<u8> {
        rec(kind, &children.concat(), 0, 0xF)
    }

    fn fopt(kind: u16, props: &[(u16, u32)]) -> Vec<u8> {
        let body: Vec<u8> = props
            .iter()
            .flat_map(|&(id, val)| [id.to_le_bytes().as_slice(), &val.to_le_bytes()].concat())
            .collect();
        rec(kind, &body, props.len() as u16, 3)
    }

    fn text_shape(text: &str, props: &[(u16, u32)]) -> Vec<u8> {
        let mut children = Vec::new();
        if !props.is_empty() {
            children.push(fopt(FOPT, props));
        }
        let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        children.push(holder(
            CLIENT_TEXTBOX,
            &[
                rec(0x0F9F, &4u32.to_le_bytes(), 0, 0),
                rec(TEXT_CHARS, &units, 0, 0),
            ],
        ));
        holder(SHAPE, &children)
    }

    #[test]
    fn shape_hidden_state_respects_fusefhidden_and_overrides() {
        let hidden = text_shape("secret", &[(FLAGS, F_USE_HIDDEN | F_HIDDEN)]);
        assert_eq!(
            shape_hidden_state(&hidden, 8, hidden.len()),
            HiddenState::Hidden
        );

        // fHidden without fUsefHidden does not hide.
        let unused = text_shape("shown", &[(FLAGS, F_HIDDEN)]);
        assert_eq!(
            shape_hidden_state(&unused, 8, unused.len()),
            HiddenState::Visible
        );

        // fUsefHidden with fHidden=0 does not hide.
        let explicit_show = text_shape("shown", &[(FLAGS, F_USE_HIDDEN)]);
        assert_eq!(
            shape_hidden_state(&explicit_show, 8, explicit_show.len()),
            HiddenState::Visible
        );

        // Later property table overriding fHidden=1 -> fHidden=0 makes it visible.
        let overridden = holder(
            SHAPE,
            &[
                fopt(FOPT, &[(FLAGS, F_USE_HIDDEN | F_HIDDEN)]),
                fopt(TERTIARY_FOPT, &[(FLAGS, F_USE_HIDDEN)]),
            ],
        );
        assert_eq!(
            shape_hidden_state(&overridden, 8, overridden.len()),
            HiddenState::Visible
        );

        // Later property table setting an unrelated 0x03BF bit (fUsefHidden=0) keeps fHidden=1.
        let kept_hidden = holder(
            SHAPE,
            &[
                fopt(FOPT, &[(FLAGS, F_USE_HIDDEN | F_HIDDEN)]),
                fopt(TERTIARY_FOPT, &[(FLAGS, 0x0001_0001)]),
            ],
        );
        assert_eq!(
            shape_hidden_state(&kept_hidden, 8, kept_hidden.len()),
            HiddenState::Hidden
        );
    }

    #[test]
    fn truncated_fopt_fails_closed_as_unreadable() {
        // Claims 4 property entries (24 bytes) in a 6-byte body.
        let bad_fopt = rec(FOPT, &[0u8; 6], 4, 3);
        let sh = holder(SHAPE, &[bad_fopt]);
        assert_eq!(
            shape_hidden_state(&sh, 8, sh.len()),
            HiddenState::Unreadable
        );

        // Complex bit set on 0x03BF also fails closed.
        let complex_flag = holder(SHAPE, &[fopt(FOPT, &[(FLAGS | 0x8000, 0)])]);
        assert_eq!(
            shape_hidden_state(&complex_flag, 8, complex_flag.len()),
            HiddenState::Unreadable
        );
    }

    #[test]
    fn hidden_group_counts_once_and_neutralizes_all_children() {
        let group_head = holder(SHAPE, &[fopt(FOPT, &[(FLAGS, F_USE_HIDDEN | F_HIDDEN)])]);
        let g = holder(
            GROUP,
            &[
                group_head,
                text_shape("child one", &[]),
                text_shape("child two", &[]),
            ],
        );
        let slide = holder(SLIDE, &[holder(GROUP, &[holder(SHAPE, &[]), g])]);
        let scan = scan_stream(&slide, None);
        assert_eq!(scan.hidden_shapes, 1);
        assert_eq!(scan.patches.len(), 2);
        assert!(!scan.had_unreadable);
        assert!(!scan.withhold_all);
    }
}
