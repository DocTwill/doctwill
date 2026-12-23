//! Picture signatures shared by the document router, mail and the decoders.
//! Weak signatures (in particular TGA and DIB) need a consistent header.
use super::{archive, be32, dicom, le16, le32, light, workstation};
use doctwill_core::Format;

pub(crate) fn identify(data: &[u8]) -> Option<Format> {
    use Format::*;
    for (magic, format) in [
        (&b"\x89PNG\r\n\x1a\n"[..], Png),
        (b"\xff\xd8\xff", Jpeg),
        (b"GIF87a", Gif),
        (b"GIF89a", Gif),
        (b"II*\0", Tiff),
        (b"MM\0*", Tiff),
        (b"II+\0", Tiff),
        (b"MM\0+", Tiff),
        (b"II\xbc", Jxr),
        (b"WMPHOTO\0", Jxr),
        (b"\xff\x4f\xff\x51", Jp2),
        (b"\0\0\0\x0cjP  \r\n\x87\n", Jp2),
        (b"\xff\x0a", Jxl),
        (b"\0\0\0\x0cJXL \r\n\x87\n", Jxl),
        (b"8BPS", Psd),
        (b"\xc5\xd0\xd3\xc6", Eps),
        (b"\xd7\xcd\xc6\x9a", Wmf),
        (b"\x59\xa6\x6a\x95", Ras),
        (b"\x76\x2f\x31\x01", Exr),
        (b"\x97JB2\r\n\x1a\n", Jbig2),
        (b"\x8aMNG\r\n\x1a\n", Png),
        (b"\x8bJNG\r\n\x1a\n", Png),
        (b"\xb1\x68\xde\x3a", Pcx),
    ] {
        if data.starts_with(magic) {
            return Some(format);
        }
    }
    if let Some(format) = with_header(data) {
        return Some(format);
    }
    if data.starts_with(&[0x1f, 0x8b, 8]) {
        use std::io::Read;
        // Identify the first element only. Full expansion is bounded again
        // by the caller's media budget in the decoder.
        let mut prefix = Vec::new();
        let _ = flate2::read::GzDecoder::new(data)
            .take(4096)
            .read_to_end(&mut prefix);
        if !prefix.starts_with(&[0x1f, 0x8b]) {
            return identify(&prefix).filter(|f| matches!(f, Emf | Wmf | Svg));
        }
    }
    let wide;
    let data = if let Some((codec, skip)) = encoding_rs::Encoding::for_bom(data)
        && codec != encoding_rs::UTF_8
    {
        wide = codec
            .decode_without_bom_handling(&data[skip..data.len().min(64 << 10)])
            .0;
        if wide.trim_start().starts_with('<') {
            wide.as_bytes()
        } else {
            data
        }
    } else {
        data
    };
    let text = data
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(data)
        .trim_ascii_start();
    if text.starts_with(b"<") {
        use quick_xml::{Reader, events::Event};
        let mut reader = Reader::from_reader(&text[..text.len().min(64 << 10)]);
        loop {
            match reader.read_event() {
                Ok(Event::Start(e) | Event::Empty(e)) if e.local_name().as_ref() == "svg" => {
                    return Some(Svg);
                }
                Ok(Event::Decl(_) | Event::Comment(_) | Event::PI(_) | Event::DocType(_)) => (),
                Ok(Event::Text(t)) if t.as_ref().trim_ascii().is_empty() => (),
                _ => break,
            }
        }
    }
    if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        return Some(Webp);
    }
    if data.len() >= 12 && &data[4..8] == b"ftyp" {
        return media_box(data);
    }
    if bitmap(data) {
        return Some(Bmp);
    }
    if data.starts_with(b"%!PS-Adobe-")
        && data
            .split(|&v| matches!(v, b'\r' | b'\n'))
            .any(|line| line.starts_with(b"%%BeginPreview:"))
    {
        return Some(Eps);
    }
    if data.starts_with(&[1, 0, 0, 0]) && data.get(40..44) == Some(b" EMF") {
        return Some(Emf);
    }
    if matches!(le16(data, 0), Some(1 | 2))
        && le16(data, 2) == Some(9)
        && matches!(le16(data, 4), Some(0x100 | 0x300))
    {
        return Some(Wmf);
    }
    // Icons, and the pointers that share their directory
    if data.starts_with(&[0, 0, 1, 0]) && icons(data)
        || data.starts_with(&[0, 0, 2, 0]) && icons(data) && first_icon(data)
    {
        return Some(Ico);
    }
    if matches!(le32(data, 0), Some(40 | 52 | 56 | 64 | 108 | 124))
        && le16(data, 12) == Some(1)
        && matches!(le16(data, 14), Some(1 | 2 | 4 | 8 | 16 | 24 | 32))
        && le32(data, 16).is_some_and(|n| n <= 6)
    {
        return Some(Dib);
    }
    if le32(data, 0) == Some(12)
        && le16(data, 8) == Some(1)
        && matches!(le16(data, 10), Some(1 | 4 | 8 | 24))
    {
        return Some(Dib);
    }
    if matches!(data, [10, 0 | 2 | 3 | 4 | 5, 0 | 1, 1 | 2 | 4 | 8, ..])
        && data.len() >= 128
        && (1..=4).contains(&data[65])
    {
        return Some(Pcx);
    }
    if matches!(data,[b'P',b'1'..=b'7',sep,..] if sep.is_ascii_whitespace()) && pnm(data).is_some()
        || data.starts_with(b"P") && workstation::floats(data).is_some()
    {
        return Some(Pnm);
    }
    if pict_start(data).is_some() {
        return Some(Pict);
    }
    if workstation::is_xwd(data) {
        return Some(Xwd);
    }
    if data.ends_with(b"TRUEVISION-XFILE.\0") || tga(data) {
        return Some(Tga);
    }
    if workstation::is_xpm(data) {
        return Some(Xpm);
    }
    if workstation::xbm_head(data).is_some() {
        return Some(Xbm);
    }
    if data.starts_with(&[0x34, 0x12]) && data.get(11) == Some(&255) {
        return Some(Pic);
    }
    if archive::is_gem(data) {
        return Some(Gem);
    }
    if workstation::wbmp_size(data).is_some() {
        return Some(Wbmp);
    }
    archive::is_pix(data).then_some(Pix)
}

/// Signatures of a few bytes that need a header behind them which makes sense.
fn with_header(data: &[u8]) -> Option<Format> {
    use Format::*;
    let side = |at| be32(data, at).is_ok_and(|n| (1..1 << 20).contains(&n));
    let turned = |at| le32(data, at).is_some_and(|n| (1..1 << 20).contains(&n));
    match data {
        [0x01, 0xda, 0 | 1, 1 | 2, 0, 1..=3, ..] if data.len() > 512 => Some(Sgi),
        [b'D', b'D', b'S', b' ', 124, 0, 0, 0, ..] if turned(12) && turned(16) => Some(Dds),
        [b'q', b'o', b'i', b'f', ..] if side(4) && side(8) => Some(Qoi),
        [b'#', b'?', b'R', b'A' | b'G', ..] => light::is_hdr(data).then_some(Hdr),
        [b'S', b'D', b'P', b'X', ..] if side(772) && side(776) => Some(Dpx),
        [b'X', b'P', b'D', b'S', ..] if turned(772) && turned(776) => Some(Dpx),
        [0x80, 0x2a, 0x5f, 0xd7, ..] if side(200) && side(204) => Some(Cin),
        [0xd7, 0x5f, 0x2a, 0x80, ..] if turned(200) && turned(204) => Some(Cin),
        [b'F', b'O', b'R', b'M', ..] => {
            let kind = data.get(8..12)?;
            (kind == b"ILBM" || kind == b"PBM ").then_some(Iff)
        }
        [b's', b'r', b'c', b'd', b'o', b'c', b'i', b'd', ..] if data.len() > 2048 => Some(Cals),
        // The first card of the header is as wide as all others.
        [b'S', b'I', b'M', b'P', b'L', b'E', ..] if data.len() >= 2880 => {
            (data[8] == b'=' && data[29] == b'T' && data[30..80].is_ascii()).then_some(Fits)
        }
        [b'P', b'G', b' ', b'M' | b'L', ..] => archive::pgx_head(data).map(|_| Pgx),
        _ if dicom::is_dicom(data) => Some(Dcm),
        _ if data.get(2048..2055) == Some(b"PCD_IPI") => Some(Pcd),
        _ => None,
    }
}

fn icons(data: &[u8]) -> bool {
    le16(data, 4).is_some_and(|n| n > 0 && 6 + 16 * usize::from(n) <= data.len())
}

/// Whether the first entry of a directory of pointers names a picture behind the directory.
fn first_icon(data: &[u8]) -> bool {
    let count = le16(data, 4).map_or(0, u64::from);
    let (size, start) = (le32(data, 14), le32(data, 18));
    data.get(9) == Some(&0)
        && size.zip(start).is_some_and(|(size, start)| {
            size >= 40
                && u64::from(start) >= 6 + 16 * count
                && u64::from(start) + u64::from(size) <= data.len() as u64
        })
}

/// What a picture is that no reader here takes, for the warning about it.
pub(crate) fn foreign(data: &[u8]) -> Option<&'static str> {
    const STARTS: [(&[u8], &str); 33] = [
        (b"AT&TFORM", "a DjVu document"),
        (b"gimp xcf", "an XCF picture of GIMP"),
        (b"VCLMTF", "a StarView metafile"),
        (b"id=ImageMagick", "a MIFF picture of ImageMagick"),
        (b"BPG\xfb", "a BPG picture"),
        (b"FLIF", "a FLIF picture"),
        (b"\0\0\0\x0cJXS \r\n\x87\n", "a JPEG XS picture"),
        (b"\xff\x10\xff\x50", "a JPEG XS picture"),
        (b"\x53\x80\xf6\x34", "a Softimage picture"),
        (b"\xf1\x0040\xbb", "a Maya picture"),
        (b"LBLSIZE=", "a VICAR picture"),
        (b"\xab\x01", "a VIFF picture of Khoros"),
        (b"\xabKTX", "a KTX texture"),
        (b"PVR\x03", "a PowerVR texture"),
        (b"\x13\xab\xa1\x5c", "an ASTC texture"),
        (
            b"\0\0\0\x12\0\0\0\x08\0\0\0\x02\0\0\0\x02",
            "a BRender picture",
        ),
        (b"\x52\xcc", "a Utah RLE picture"),
        (b"DVI \xb5\x9d", "a Cintel picture"),
        (b"\0MRM", "the raw data of a camera"),
        (b"FUJIFILMCCD-RAW", "the raw data of a camera"),
        (b"IIRO", "the raw data of a camera"),
        (b"IIRS", "the raw data of a camera"),
        (b"MMOR", "the raw data of a camera"),
        (b"IIU\0", "the raw data of a camera"),
        (b"FOVb", "the raw data of a camera"),
        (b"II\x1a\0\0\0HEAPCCDR", "the raw data of a camera"),
        (b"\xffWPC", "a WordPerfect picture"),
        (b"\x1bP", "a Sixel picture"),
        (b"%!PS", "a PostScript drawing"),
        (b"BEGMF", "a CGM drawing"),
        (b"FWS", "a Flash film"),
        (b"CWS", "a Flash film"),
        (b"%PDF-", "a PDF file"),
    ];
    if data.starts_with(b"RIFF") {
        return match data.get(8..12)? {
            b"ACON" => Some("an animated pointer"),
            [b'C', b'D', b'R' | b'T', ..] => Some("a CorelDRAW drawing"),
            b"AVI " => Some("a video"),
            _ => None,
        };
    }
    if data.get(4..8) == Some(b"ftyp") {
        return Some(match data.get(8..11)? {
            b"crx" => "the raw data of a camera",
            _ => "a video or a picture of a kind that DocTwill does not know",
        });
    }
    let known = STARTS.iter().find(|(start, _)| data.starts_with(start));
    known.map(|(_, name)| *name)
}

// "P1 3 open faults" and "P7 Washer" are ordinary text. A Netpbm
// magic must be followed by all the header fields and enough samples.
pub(super) struct Netpbm<'a> {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) cmyk: bool,
    pub(super) maximum: u32,
    pub(super) body: &'a [u8],
}

pub(super) fn pnm(data: &[u8]) -> Option<Netpbm<'_>> {
    let mut cmyk = false;
    let kind = *data.get(1)?;
    let prefix = &data[..data.len().min(64 << 10)];
    let mut rest = &prefix[2..];
    let mut number = || -> Option<u64> {
        loop {
            rest = rest.trim_ascii_start();
            if rest.first() != Some(&b'#') {
                break;
            }
            rest = rest.get(rest.iter().position(|&c| c == b'\n' || c == b'\r')? + 1..)?;
        }
        let end = rest.iter().position(u8::is_ascii_whitespace)?;
        if end > 10 || !rest[..end].iter().all(u8::is_ascii_digit) {
            return None;
        }
        let v = std::str::from_utf8(&rest[..end])
            .ok()?
            .parse::<u32>()
            .ok()?;
        rest = &rest[end + 1..];
        Some(u64::from(v))
    };
    let (w, h, depth, max) = if kind == b'7' {
        let mut values = [0; 4];
        loop {
            let end = rest.iter().position(|&v| v == b'\n')?;
            let line = rest[..end].trim_ascii();
            rest = &rest[end + 1..];
            if line == b"ENDHDR" {
                break;
            }
            if line.is_empty() || line[0] == b'#' {
                continue;
            }
            let field = std::str::from_utf8(line).ok()?;
            let mut fields = field.split_ascii_whitespace();
            let idx = match fields.next()? {
                "WIDTH" => 0,
                "HEIGHT" => 1,
                "DEPTH" => 2,
                "MAXVAL" => 3,
                "TUPLTYPE" => {
                    cmyk = fields.next() == Some("CMYK");
                    continue;
                }
                _ => return None,
            };
            values[idx] = u64::from(fields.next()?.parse::<u32>().ok()?);
        }
        (values[0], values[1], values[2], values[3])
    } else {
        (
            number()?,
            number()?,
            if matches!(kind, b'3' | b'6') { 3 } else { 1 },
            if matches!(kind, b'1' | b'4') {
                1
            } else {
                number()?
            },
        )
    };
    if w == 0 || h == 0 || !(1..=4).contains(&depth) || !(1..=65535).contains(&max) {
        return None;
    }
    let n = if kind == b'4' {
        w.div_ceil(8).checked_mul(h)?
    } else {
        w.checked_mul(h)?
            .checked_mul(depth)?
            .checked_mul(if max > 255 && kind > b'3' { 2 } else { 1 })?
    };
    let body = data.get(prefix.len() - rest.len()..)?;
    if n > body.len() as u64 {
        return None;
    }
    if cmyk && depth != 4 {
        return None;
    }
    let header = Netpbm {
        width: w as u32,
        height: h as u32,
        cmyk,
        maximum: max as u32,
        body: &body[..n as usize],
    };
    if kind <= b'3' {
        let mut count = 0u64;
        for line in body.split(|&b| matches!(b, b'\n' | b'\r')) {
            let line = line.split(|&b| b == b'#').next()?;
            for token in line
                .split(u8::is_ascii_whitespace)
                .filter(|v| !v.is_empty())
            {
                if kind == b'1' {
                    if !token.iter().all(|&b| matches!(b, b'0' | b'1')) {
                        return None;
                    }
                    count += token.len() as u64;
                } else {
                    if token.len() > 5
                        || std::str::from_utf8(token).ok()?.parse::<u64>().ok()? > max
                    {
                        return None;
                    }
                    count += 1;
                }
                if count >= n {
                    return Some(header);
                }
            }
        }
        return None;
    }
    Some(header)
}

// A PICT stored as a file has a 512-byte prefix. Resources have none.
pub(super) fn pict_start(data: &[u8]) -> Option<usize> {
    [0, 512].into_iter().find(|&n| {
        let Some(head) = data.get(n..n + 14) else {
            return false;
        };
        head[10..14] == [0, 17, 2, 255]
            || head[10..12] == [17, 1] && head[..10].iter().any(|&v| v != 0)
    })
}

fn tga(b: &[u8]) -> bool {
    if b.len() < 18 || b[17] & 0xc0 != 0 {
        return false;
    }
    let indexed = matches!(b[2], 1 | 9);
    if b[1] != u8::from(indexed)
        || !matches!(
            (b[2], b[16]),
            (1 | 9, 8 | 16) | (2 | 10, 15 | 16 | 24 | 32) | (3 | 11, 8 | 16)
        )
    {
        return false;
    }
    if !indexed && b[3..8] != [0; 5] {
        return false;
    }
    let pixels = u64::from(le16(b, 12).unwrap()) * u64::from(le16(b, 14).unwrap());
    let table = u64::from(le16(b, 5).unwrap()) * u64::from(b[7].div_ceil(8));
    let bytes = u64::from(b[16].div_ceil(8));
    let need = if b[2] > 8 {
        pixels.div_ceil(128) * (1 + bytes)
    } else {
        pixels * bytes
    };
    pixels != 0 && 18 + u64::from(b[0]) + table + need <= b.len() as u64
}

/// A Windows bitmap: `BM` alone is too short, so the header must agree.
fn bitmap(data: &[u8]) -> bool {
    if data.len() < 26 || !data.starts_with(b"BM") {
        return false;
    }
    let word = |at: usize| u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    (word(10) == 0 || word(10) >= 26) && matches!(word(14), 12 | 40 | 52 | 56 | 64 | 108 | 124)
}

/// HEIF and AVIF share one box layout. The brands say which.
fn media_box(data: &[u8]) -> Option<Format> {
    let size = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
    let end = size.clamp(16, 4096).min(data.len());
    let mut brands = vec![&data[8..12]];
    brands.extend(
        data[16.min(end)..end]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| &b[..]),
    );
    let any = |list: &[&[u8]]| brands.iter().any(|b| list.contains(b));
    if any(&[b"avif", b"avis"]) {
        Some(Format::Avif)
    } else if any(&[
        b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"hevm", b"hevs", b"mif1", b"msf1",
        b"miaf",
    ]) {
        // HEVC brands, and the general image brands that HEIC files carry.
        Some(Format::Heic)
    } else {
        None
    }
}
