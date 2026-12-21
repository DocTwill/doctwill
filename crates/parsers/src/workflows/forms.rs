//! MS-OFORMS UserForm designer metadata (`\x03VBFrame`, `f`, and `o` streams inside `vbaProject.bin`
//! and legacy `.xls` `_VBA_PROJECT_CUR/`).
//!
//! Reads only visible form titles and control captions (buttons, labels, check boxes, option
//! buttons, toggle buttons). Hidden controls (`SiteBitFlags` bit 5 == 0) and non-public text
//! values are skipped. Any malformed stream simply yields no designer metadata for that form.
use super::values::public;
use cfb::CompoundFile;
use std::io::{Cursor, Read};

const MAX_FORM_STREAM: usize = 512 << 10;
const MAX_CONTROLS: usize = 128;
const MAX_DEPTH: usize = 4;

/// Visible control metadata extracted from a UserForm's MS-OFORMS designer storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FormControl {
    pub name: String,
    pub caption: Option<String>,
}

/// Extracted form caption and visible controls for one UserForm module.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FormDesign {
    pub caption: Option<String>,
    pub controls: Vec<FormControl>,
}

/// Read the form caption (`\x03VBFrame`) and visible control captions (`f`/`o` streams) of a
/// UserForm storage `<prefix><form_name>`.
pub(super) fn read(
    file: &mut CompoundFile<Cursor<&[u8]>>,
    prefix: &str,
    form_name: &str,
    codepage: u16,
    left: &mut usize,
) -> FormDesign {
    let mut design = FormDesign::default();
    let root = format!("{prefix}{form_name}");
    if let Some(frame) = open_bounded(file, &format!("{root}/\x03VBFrame"), left) {
        design.caption = parse_vbframe_caption(&frame, codepage);
    }
    read_container(file, &root, 0, left, &mut design.controls);
    design
}

fn open_bounded(
    file: &mut CompoundFile<Cursor<&[u8]>>,
    path: &str,
    left: &mut usize,
) -> Option<Vec<u8>> {
    let cap = (*left).min(MAX_FORM_STREAM);
    if cap == 0 {
        return None;
    }
    let mut buf = Vec::new();
    file.open_stream(path)
        .ok()?
        .take(cap as u64 + 1)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() > cap {
        return None;
    }
    *left = left.saturating_sub(buf.len());
    Some(buf)
}

/// Parse `Caption = "..."` from a UserForm's `\x03VBFrame` text stream (MS-OVBA §2.3.5).
fn parse_vbframe_caption(bytes: &[u8], codepage: u16) -> Option<String> {
    let text = if codepage == 0 {
        bytes
            .iter()
            .map(|&b| if b.is_ascii() { b as char } else { '\u{fffd}' })
            .collect::<String>()
    } else {
        codepage::to_encoding_no_replacement(codepage)?
            .decode_without_bom_handling(bytes)
            .0
            .into_owned()
    };
    for line in text.lines() {
        let trimmed = line.trim();
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("Caption") {
            continue;
        }
        let raw = val.trim();
        let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
        let unescaped = inner.replace("\"\"", "\"");
        let clean = unescaped.trim();
        if !clean.is_empty() && public(clean) {
            return Some(clean.to_owned());
        }
        return None;
    }
    None
}

fn read_container(
    file: &mut CompoundFile<Cursor<&[u8]>>,
    storage: &str,
    depth: usize,
    left: &mut usize,
    out: &mut Vec<FormControl>,
) {
    if depth >= MAX_DEPTH || out.len() >= MAX_CONTROLS {
        return;
    }
    let Some(f_bytes) = open_bounded(file, &format!("{storage}/f"), left) else {
        return;
    };
    let o_bytes = open_bounded(file, &format!("{storage}/o"), left).unwrap_or_default();
    let Some(sites) = parse_sites(&f_bytes) else {
        return;
    };
    let mut o_pos = 0usize;
    let mut nested = Vec::new();
    for site in sites {
        let size = site.object_stream_size;
        let ctrl_slice = if size > 0 {
            let end = o_pos.saturating_add(size);
            let slice = o_bytes.get(o_pos..end);
            o_pos = end;
            slice
        } else {
            None
        };
        if !site.visible {
            continue;
        }
        if let Some(name) = site.name {
            let caption = ctrl_slice
                .and_then(|body| crate::sheet_shapes::oforms_caption(site.clsid_index, body))
                .flatten()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty() && public(s));
            if out.len() < MAX_CONTROLS && !out.iter().any(|c| c.name.eq_ignore_ascii_case(&name)) {
                out.push(FormControl { name, caption });
            }
        }
        // Container controls (Frame = 0x0E, MultiPage = 0x39, Page = 0x07) store child sites in
        // substorage `i{id:02}` when not streamed into `o` (SiteBitFlags bit 4 == 0).
        if !site.streamed
            && let Some(id) = site.id
            && id >= 0
            && matches!(site.clsid_index, 0x0007 | 0x000e | 0x0039)
        {
            nested.push(format!("{storage}/i{id:02}"));
        }
    }
    for sub in nested {
        if file.is_storage(&sub) {
            read_container(file, &sub, depth + 1, left, out);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Site {
    name: Option<String>,
    id: Option<i32>,
    visible: bool,
    streamed: bool,
    object_stream_size: usize,
    clsid_index: u16,
}

fn u16_le(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_le(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Parse `FormControl` + `FormStreamData` + optional `ClassTable` + `FormSiteData` (`f` stream,
/// MS-OFORMS §2.2.10).
fn parse_sites(bytes: &[u8]) -> Option<Vec<Site>> {
    let version = u16_le(bytes, 0)?;
    if version != 0x0400 && version != 0x0200 {
        return None;
    }
    let cb_form = usize::from(u16_le(bytes, 2)?);
    let form_end = 4usize.checked_add(cb_form)?;
    if form_end > bytes.len() || cb_form < 4 {
        return None;
    }
    let mask = u32_le(bytes, 4)?;
    let has = |bit: u32| (mask >> bit) & 1 == 1;

    // Locate BooleanProperties (bit 6) in FormDataBlock (MS-OFORMS §2.2.10.3-4).
    // Bits 1..3 are u32 (BackColor, ForeColor, NextAvailableID); bits 4..5 are reserved.
    let mut dpos = 8usize;
    for bit in [1u32, 2, 3] {
        if has(bit) {
            dpos = dpos.next_multiple_of(4) + 4;
        }
    }
    let boolean_props = if has(6) {
        dpos = dpos.next_multiple_of(4);
        if dpos + 4 > form_end {
            return None;
        }
        u32_le(bytes, dpos)?
    } else {
        0x0000_0004
    };

    let mut at = form_end;
    // FormStreamData: MouseIcon (bit 15), Font (bit 20), Picture (bit 21).
    if has(15) {
        at = skip_guid_picture(bytes, at)?;
    }
    if has(20) {
        at = skip_guid_font(bytes, at)?;
    }
    if has(21) {
        at = skip_guid_picture(bytes, at)?;
    }

    // ClassTable is present unless FORM_FLAG_DONTSAVECLASSTABLE (bit 15 = 0x8000) is set.
    if boolean_props & 0x8000 == 0 {
        let count = usize::from(u16_le(bytes, at)?);
        at += 2;
        for _ in 0..count {
            let _ver = u16_le(bytes, at)?;
            let cb = usize::from(u16_le(bytes, at + 2)?);
            at = at.checked_add(4)?.checked_add(cb)?;
            if at > bytes.len() {
                return None;
            }
        }
    }

    // FormSiteData: CountOfSites (u32), CountOfBytes (u32), SiteData[CountOfBytes].
    if at + 8 > bytes.len() {
        return None;
    }
    let c_sites = u32_le(bytes, at)? as usize;
    let c_bytes = u32_le(bytes, at + 4)? as usize;
    if c_sites == 0 {
        return Some(Vec::new());
    }
    if c_sites > MAX_CONTROLS * 4 {
        return None;
    }
    let site_data = bytes.get(at + 8..at.checked_add(8)?.checked_add(c_bytes)?)?;

    // Walk FormObjectDepthTypeCount array until it accounts for c_sites entries.
    let mut pos = 0usize;
    let mut accounted = 0usize;
    while accounted < c_sites {
        let _depth = *site_data.get(pos)?;
        let type_or_count = *site_data.get(pos + 1)?;
        if type_or_count & 0x80 != 0 {
            let count = usize::from(type_or_count & 0x7f);
            let _kind = *site_data.get(pos + 2)?;
            if count == 0 {
                return None;
            }
            accounted = accounted.checked_add(count)?;
            pos += 3;
        } else {
            accounted += 1;
            pos += 2;
        }
    }
    pos = pos.next_multiple_of(4);

    let mut sites = Vec::with_capacity(c_sites);
    for _ in 0..c_sites {
        let ver = u16_le(site_data, pos)?;
        let cb_site = usize::from(u16_le(site_data, pos + 2)?);
        let body = site_data.get(pos + 4..pos.checked_add(4)?.checked_add(cb_site)?)?;
        pos += 4 + cb_site;
        if ver != 0x0000 {
            return None;
        }
        sites.push(parse_ole_site(body)?);
    }
    Some(sites)
}

fn skip_guid_picture(bytes: &[u8], at: usize) -> Option<usize> {
    // 16-byte CLSID_StdPicture + 4-byte magic (0x0000746C) + u32 size + payload.
    let p = at.checked_add(16)?;
    let _magic = u32_le(bytes, p)?;
    let size = u32_le(bytes, p + 4)? as usize;
    let end = p.checked_add(8)?.checked_add(size)?;
    (end <= bytes.len()).then_some(end)
}

fn skip_guid_font(bytes: &[u8], at: usize) -> Option<usize> {
    let guid = bytes.get(at..at.checked_add(16)?)?;
    let p = at + 16;
    // CLSID_StdFont = {0BE35203-8F91-11CE-9DE3-00AA004BB851}
    const STD_FONT: &[u8; 16] = b"\x03\x52\xe3\x0b\x91\x8f\xce\x11\x9d\xe3\x00\xaa\x00\x4b\xb8\x51";
    if guid == STD_FONT {
        // StdFont: version(1) + charset(2) + attrs(1) + weight(2) + size(4) + name_len(1) + name
        let name_len = usize::from(*bytes.get(p.checked_add(10)?)?);
        let end = p.checked_add(11)?.checked_add(name_len)?;
        (end <= bytes.len()).then_some(end)
    } else {
        // TextProps (MS-OFORMS §2.3.1): wVersion(2) + cbTextProps(2) + body
        let cb = usize::from(u16_le(bytes, p + 2)?);
        let end = p.checked_add(4)?.checked_add(cb)?;
        (end <= bytes.len()).then_some(end)
    }
}

/// Parse one `OleSiteConcrete` body (starts at `PropMask`, MS-OFORMS §2.2.10.12.2).
fn parse_ole_site(body: &[u8]) -> Option<Site> {
    let mask = u32_le(body, 0)?;
    let has = |bit: u32| (mask >> bit) & 1 == 1;
    let mut at = 4usize;

    let mut name_len = None;
    let mut id = None;
    let mut bit_flags = 0x0000_0033u32; // MS-OFORMS default: fTabStop | fStreamed | fVisible
    let mut object_stream_size = 0usize;
    let mut clsid_index = 0u16;

    // DataBlock fields in exact PropMask bit order with natural alignment.
    if has(0) {
        at = at.next_multiple_of(4);
        name_len = Some(u32_le(body, at)?);
        at += 4;
    }
    if has(1) {
        at = at.next_multiple_of(4);
        at += 4; // cbTag
    }
    if has(2) {
        at = at.next_multiple_of(4);
        id = Some(u32_le(body, at)? as i32);
        at += 4;
    }
    if has(3) {
        at = at.next_multiple_of(4);
        at += 4; // HelpContextID
    }
    if has(4) {
        at = at.next_multiple_of(4);
        bit_flags = u32_le(body, at)?;
        at += 4;
    }
    if has(5) {
        at = at.next_multiple_of(4);
        object_stream_size = u32_le(body, at)? as usize;
        at += 4;
    }
    if has(6) {
        at = at.next_multiple_of(2);
        at += 2; // TabIndex
    }
    if has(7) {
        at = at.next_multiple_of(2);
        clsid_index = u16_le(body, at)?;
        at += 2;
    }
    // Bit 8 (fPosition) lives in ExtraDataBlock, not DataBlock.
    if has(9) {
        at = at.next_multiple_of(2);
        at += 2; // GroupID
    }
    for bit in [11u32, 12, 13, 14] {
        if has(bit) {
            at = at.next_multiple_of(4);
            at += 4;
        }
    }
    at = at.next_multiple_of(4);

    // ExtraDataBlock begins with Name (if bit 0 is set).
    let name = if let Some(raw_len) = name_len {
        let compressed = (raw_len >> 31) == 1;
        let count = (raw_len & 0x7fff_ffff) as usize;
        let slice = body.get(at..at.checked_add(count)?)?;
        let decoded = if compressed {
            slice.iter().map(|&b| char::from(b)).collect::<String>()
        } else {
            let (pairs, rem) = slice.as_chunks::<2>();
            if !rem.is_empty() {
                return None;
            }
            String::from_utf16(
                &pairs
                    .iter()
                    .copied()
                    .map(u16::from_le_bytes)
                    .collect::<Vec<_>>(),
            )
            .ok()?
        };
        let trimmed = decoded.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    } else {
        None
    };

    Some(Site {
        name,
        id,
        visible: (bit_flags & 0x20) != 0,
        streamed: (bit_flags & 0x10) != 0,
        object_stream_size,
        clsid_index,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vbframe_caption_and_skips_private() {
        let frame = b"VERSION 5.00\r\nBegin {C62A69F0-16DC-11CE-9E98-00AA00574A4F} frmOrder\r\n   Caption         =   \"Order \"\"Entry\"\"\"\r\nEnd\r\n";
        assert_eq!(
            parse_vbframe_caption(frame, 1252).as_deref(),
            Some("Order \"Entry\"")
        );
    }

    #[test]
    fn parses_sites_and_commandbutton_caption_with_visibility_filter() {
        // Minimal FormControl (wVersion=0x0400, cbForm=8, PropMask=0x40 fBooleanProperties=0x8004)
        // + 2 OleSiteConcrete sites: visible CommandButton `cmdSubmit` (caption "Submit Order")
        // and hidden CommandButton `cmdSecret` (fVisible bit 5 = 0).
        let mut f = Vec::new();
        f.extend_from_slice(&0x0400u16.to_le_bytes());
        f.extend_from_slice(&8u16.to_le_bytes());
        f.extend_from_slice(&0x0000_0040u32.to_le_bytes()); // fBooleanProperties
        f.extend_from_slice(&0x0000_8004u32.to_le_bytes()); // DONTSAVECLASSTABLE

        // Build CommandButton `o` payload for "Submit Order" (12 compressed chars).
        let build_btn = |cap: &str| -> Vec<u8> {
            let mut body = Vec::new();
            body.extend_from_slice(&0x0000_0008u32.to_le_bytes()); // PropMask bit 3 = fCaption
            body.extend_from_slice(&(0x8000_0000u32 | cap.len() as u32).to_le_bytes());
            body.extend_from_slice(cap.as_bytes());
            while !body.len().is_multiple_of(4) {
                body.push(0);
            }
            let mut out = Vec::new();
            out.extend_from_slice(&0x0200u16.to_le_bytes());
            out.extend_from_slice(&(body.len() as u16).to_le_bytes());
            out.extend_from_slice(&body);
            out
        };
        let btn1 = build_btn("Submit Order");
        let btn2 = build_btn("Hidden Action");

        let build_site = |name: &str, flags: u32, obj_size: usize| -> Vec<u8> {
            let mut body = Vec::new();
            // bits: 0 (fName), 4 (fBitFlags), 5 (fObjectStreamSize), 7 (fClsidCacheIndex)
            let mask = (1u32 << 0) | (1 << 4) | (1 << 5) | (1 << 7);
            body.extend_from_slice(&mask.to_le_bytes());
            body.extend_from_slice(&(0x8000_0000u32 | name.len() as u32).to_le_bytes());
            body.extend_from_slice(&flags.to_le_bytes());
            body.extend_from_slice(&(obj_size as u32).to_le_bytes());
            body.extend_from_slice(&0x0011u16.to_le_bytes()); // CommandButton
            while !body.len().is_multiple_of(4) {
                body.push(0);
            }
            body.extend_from_slice(name.as_bytes());
            while !body.len().is_multiple_of(4) {
                body.push(0);
            }
            let mut out = Vec::new();
            out.extend_from_slice(&0x0000u16.to_le_bytes());
            out.extend_from_slice(&(body.len() as u16).to_le_bytes());
            out.extend_from_slice(&body);
            out
        };

        let s1 = build_site("cmdSubmit", 0x0000_0033, btn1.len());
        let s2 = build_site("cmdSecret", 0x0000_0013, btn2.len()); // bit 5 (0x20) cleared = hidden
        let mut site_data = vec![0x00, 0x82, 0x01, 0x00]; // depth=0, count=2, type=1, pad
        site_data.extend_from_slice(&s1);
        site_data.extend_from_slice(&s2);

        f.extend_from_slice(&2u32.to_le_bytes());
        f.extend_from_slice(&(site_data.len() as u32).to_le_bytes());
        f.extend_from_slice(&site_data);

        let sites = parse_sites(&f).expect("valid MS-OFORMS sites");
        assert_eq!(sites.len(), 2);
        assert_eq!(sites[0].name.as_deref(), Some("cmdSubmit"));
        assert!(sites[0].visible);
        assert_eq!(sites[1].name.as_deref(), Some("cmdSecret"));
        assert!(!sites[1].visible);

        assert_eq!(
            crate::sheet_shapes::oforms_caption(0x0011, &btn1),
            Some(Some("Submit Order".into()))
        );
    }
}
